//! Embedded terminals: the real `claude` TUI or a login shell, locally or over `ssh -tt`.

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use base64::Engine;
use portable_pty::{CommandBuilder, PtySize};
use serde::{Deserialize, Serialize};

use crate::guard::{By, First, Key, Rest};
use crate::peer::term::{is_far, FarTerms};
use crate::replay::History;
use crate::tty::{self, Reader, Stop, Tty, Writer};
use crate::types::{PtyEvent, PtyInfo, PtySpec};
use crate::gate::{may, Menu, No, Press, Sees, Step, Way};
use crate::standing::{Beside, Stand};
use crate::status::{Scanner, State, Waiting};
use crate::{machines, os, peer, profiles, remote, ssh, util};

/// One read from the PTY master. macOS hands out 1,024 bytes at a time.
const READ_CHUNK: usize = 32 * 1024;
/// Chunks waiting between the reader and the sender. When the page falls
/// behind, this fills, the reader stops and the kernel stops the program.
const QUEUE_CHUNKS: usize = 32;
/// Output is gathered for this long, or up to this size, into one event.
const BATCH_WAIT: Duration = Duration::from_millis(2);
const BATCH_BYTES: usize = 64 * 1024;
/// No more is sent while this many bytes are unacknowledged by the page.
pub(crate) const HIGH_WATER: u64 = 512 * 1024;
/// For a page behind a line on which little fits: so much at once, and so much more read from the
/// program before it waits. Every key stands behind that.
const NARROW_BYTES: usize = 8 * 1024;
/// How long a closed tab's process gets to leave after SIGHUP.
const KILL_GRACE: Duration = Duration::from_secs(3);
/// How long whoever opens its session again waits for that.
const ENDS_WITHIN: Duration = Duration::from_secs(4);

type SharedWriter = Arc<Mutex<Writer>>;
pub type OnEvent = Box<dyn Fn(PtyEvent) + Send + 'static>;

/// Bytes sent to the page against bytes the page has written to its terminal.
#[derive(Default)]
struct Flow {
    state: Mutex<FlowState>,
    changed: Condvar,
}

#[derive(Default)]
struct FlowState {
    sent: u64,
    acked: u64,
    /// Read from the program and not yet with the sender.
    queued: usize,
    /// Little fits on the line to the page.
    narrow: bool,
    /// The tab is gone: nothing waits for it and nothing more is sent.
    closed: bool,
    /// Closed because another page took over, not because the program ended.
    replaced: bool,
    /// That page belongs to somebody else, so this one has to say so.
    taken: bool,
    /// How the program ended that fed it last.
    ended: Option<Ended>,
    /// The description of a program that has just taken the place of the one before.
    anew: Option<String>,
}

impl Flow {
    /// Waits until the page has caught up, then counts `bytes` as sent.
    /// False when the tab was closed meanwhile.
    fn admit(&self, bytes: u64) -> bool {
        let mut s = lock(&self.state);
        while !s.closed && s.sent - s.acked >= HIGH_WATER {
            s = self.changed.wait(s).unwrap_or_else(|p| p.into_inner());
        }
        if s.closed {
            return false;
        }
        s.sent += bytes;
        true
    }

    /// Before `bytes` go to the sender: waits while enough is there for a narrow line.
    fn queue(&self, bytes: usize) {
        let mut s = lock(&self.state);
        while !s.closed && s.narrow && s.queued >= NARROW_BYTES {
            s = self.changed.wait(s).unwrap_or_else(|p| p.into_inner());
        }
        s.queued += bytes;
    }

    fn unqueue(&self, bytes: usize) {
        let mut s = lock(&self.state);
        s.queued = s.queued.saturating_sub(bytes);
        self.changed.notify_all();
    }

    fn narrow(&self, on: bool) {
        lock(&self.state).narrow = on;
        self.changed.notify_all();
    }

    /// The longest batch for this page.
    fn batch(&self) -> usize {
        if lock(&self.state).narrow { NARROW_BYTES } else { BATCH_BYTES }
    }

    fn ack(&self, bytes: u64) {
        let mut s = lock(&self.state);
        s.acked = s.acked.saturating_add(bytes).min(s.sent);
        self.changed.notify_all();
    }

    fn close(&self) {
        lock(&self.state).closed = true;
        self.changed.notify_all();
    }

    /// The page this fed is gone; whatever comes next goes to another one.
    fn replace(&self) {
        lock(&self.state).replaced = true;
        self.close();
    }

    fn take_over(&self) {
        lock(&self.state).taken = true;
        self.replace();
    }

    fn taken(&self) -> bool {
        lock(&self.state).taken
    }

    fn replaced(&self) -> bool {
        lock(&self.state).replaced
    }

    fn ended(&self) -> Option<Ended> {
        lock(&self.state).ended.clone()
    }

    fn anew(&self) -> Option<String> {
        lock(&self.state).anew.take()
    }

    fn unacked(&self) -> u64 {
        let s = lock(&self.state);
        s.sent - s.acked
    }
}

/// Names one page of a terminal, for `leave`.
pub struct Page(Arc<Flow>);

/// How a tab's program ended.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Ended {
    pub code: Option<i32>,
    pub signal: Option<String>,
}

impl Ended {
    /// A signal as a shell names it, 128 and its number, so that a page can tell a crash from an end
    /// somebody wanted.
    pub fn of(code: u32, signal: Option<&str>) -> Ended {
        const NAMES: [(&str, i32); 6] = [("Hangup", 1), ("Interrupt", 2), ("Quit", 3), ("Abort", 6), ("Killed", 9), ("Terminated", 15)];
        let number = signal.map(|s| NAMES.iter().find(|(n, _)| s.starts_with(n)).map_or(11, |(_, n)| *n));
        Ended { code: Some(number.map_or(code as i32, |n| 128 + n)), signal: signal.map(str::to_string) }
    }
}

/// What a person typed, without what a terminal says by itself: where the mouse is, whether it
/// has the focus, and its answers to a program's questions.
pub(crate) fn keys(mut b: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    while !b.is_empty() {
        let n = report(b);
        if n == 0 {
            out.push(b[0]);
        }
        b = &b[n.max(1)..];
    }
    out
}

/// A text as it can be pasted into a terminal: its lines stay, and no other control character does. An
/// escape in it would end the paste, and the rest would count as typed.
pub(crate) fn pasteable(words: &str) -> String {
    let lines = words.replace("\r\n", "\n").replace('\r', "\n").replace('\t', "    ");
    lines.chars().filter(|c| *c == '\n' || !c.is_control()).collect()
}

/// Words without what a terminal would take for keys.
fn one_line(words: &str) -> String {
    words.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().trim().into()
}

/// An Enter that comes with a paste is taken for a part of it.
fn before_enter() {
    std::thread::sleep(Duration::from_millis(150));
}

/// The messages that these keys send, each with whether it only sends what waits in Claude already, and whether there
/// is anything else among them. `sends`: the keys that do, the longer ones first. A paste has its own ends of lines,
/// and "\\" before Enter makes one.
fn enters(keys: &[u8], sends: &[(Vec<u8>, bool)]) -> (Vec<bool>, bool) {
    let (mut sent, mut more, mut at) = (Vec::new(), false, 0);
    while at < keys.len() {
        let from = &keys[at..];
        if let Some((key, now)) = sends.iter().find(|(k, _)| from.starts_with(k)) {
            if key != b"\r" || at == 0 || keys[at - 1] != b'\\' {
                sent.push(*now);
            }
            at += key.len();
            continue;
        }
        more = true;
        at += match from {
            _ if from.starts_with(b"\x1b[200~") => from.windows(6).position(|w| w == b"\x1b[201~").map_or(from.len(), |e| e + 6),
            [0x1b, b'\r', ..] => 2,
            _ => 1,
        };
    }
    (sent, more)
}

/// The length of the terminal's own report at the start of `b`; 0 when there is none.
fn report(b: &[u8]) -> usize {
    match b {
        // A colour, a name: up to BEL or ESC \\.
        [0x1b, b']' | b'P', rest @ ..] => rest.iter().position(|c| *c == 7).into_iter().chain(rest.windows(2).position(|w| w == b"\x1b\\").map(|n| n + 1)).min().map_or(0, |n| n + 3),
        // The mouse as old programs know it: three bytes follow.
        [0x1b, b'[', b'M', _, _, _, ..] => 6,
        [0x1b, b'[', rest @ ..] => {
            let Some(n) = rest.iter().position(|c| (0x40..=0x7e).contains(c)) else { return 0 };
            let (args, last) = (&rest[..n], rest[n]);
            let own = match last {
                b'I' | b'O' => args.is_empty(),
                b'M' | b'm' => args.first() == Some(&b'<'),
                b'u' => args.first() == Some(&b'?'),
                b'R' | b'c' | b'n' | b'y' | b't' => !args.is_empty(),
                _ => false,
            };
            if own { n + 3 } else { 0 }
        }
        _ => 0,
    }
}

/// The output side of a terminal: what it has shown, and the page it goes to now.
#[derive(Default)]
struct Line {
    history: History,
    /// None while no page shows the terminal; its program runs on. The queue goes when the
    /// program ends; the flow stays, because the page still acknowledges what is under way.
    out: Option<(Option<SyncSender<Vec<u8>>>, Arc<Flow>)>,
    ended: Option<Ended>,
    waits: bool,
    /// What it said last about itself, seen by the person or not. None: nothing yet.
    state: Option<State>,
    /// The form of a tool server waits for the person. Claude itself says that it works, all the while.
    form: bool,
    /// Something was typed or put there that no Enter has sent: a draft may stand there, or a
    /// menu may be open.
    touched: bool,
    /// The last thing typed was Enter at a prompt. What stood there is gone once it works.
    sent: bool,
    /// Its program is being exchanged: that it ends is no end of the terminal.
    changing: bool,
    /// When `state` became what it is.
    since: Option<Instant>,
    /// When it came to rest last. It stays while it works again.
    rested: Option<Instant>,
    /// The last sign of a turn in Claude's own files. ms since 1970; 0: none yet.
    wrote: u64,
    /// With what the person sends a message here, and when that was read.
    sends: Option<(Instant, Vec<(Vec<u8>, bool)>)>,
    /// The first keys of one that is several after each other, and whether something stood at the prompt before.
    begun: Option<(Vec<u8>, bool)>,
    /// How often it has stopped asking.
    left: u64,
    /// Words are on their way to its prompt, and the Enter that sends them is not pressed yet.
    saying: bool,
    /// How often the person has typed something.
    typed: u64,
    /// When the person last pressed Enter, if nothing was typed since. ms since 1970. What stood there is
    /// gone once something of theirs has arrived after it, see `standing::arrived`.
    entered: Option<u64>,
    /// What Tether put there last without the person, until it is known what became of it.
    ours: Option<Ours>,
    /// The last refusal of a prompt that was seen, or when this terminal came here. ms since 1970.
    refused: u64,
    /// When it has said something of itself last. ms since 1970; 0 before.
    said: u64,
    /// When it went from rest to work last, as it says itself. ms since 1970; 0 before.
    began: u64,
    /// What `standing` has found out since then, where `state` does not tell.
    stand: Stand,
    /// The same for whoever wants to press a key, see `standing::beside`.
    gate: Beside,
    /// Whether a menu or a dialog is open there, as Claude's own file says.
    menu: Menu,
    /// Over ssh: what the start has still to say about the Claude there, and then the key that sends and answers nothing.
    tells: Option<crate::talk::keys::Tells>,
    key: Option<Vec<u8>>,
    /// Its process there.
    there: Option<u32>,
    /// What the window was told last, and of which program. None: it is told again.
    told: Option<(Option<u32>, crate::talk::State, bool)>,
}

impl Line {
    /// Words and Enter go to its prompt, and to nothing else.
    fn at_prompt(&self) -> bool {
        !self.changing && matches!(self.turn(), Some(Doing::Rests | Doing::Failed))
    }

    /// For the guard: what it goes by when a prompt comes. When nobody knows whether a turn runs, one does.
    fn for_guard(&self) -> Rest {
        let works = match self.turn() {
            Some(Doing::Rests | Doing::Failed) => Some(false),
            Some(Doing::Works | Doing::Asks) => Some(true),
            _ => None,
        };
        Rest { works, rested: self.rested.map(|at| crate::shelf::now().saturating_sub(at.elapsed().as_millis() as u64)) }
    }

    /// Whether a turn runs, and not whether anything does. None: not known.
    fn turn(&self) -> Option<Doing> {
        if self.ended.is_some() {
            return Some(Doing::Ended);
        }
        if self.form {
            return Some(Doing::Asks);
        }
        match self.state {
            Some(State::Idle) => Some(Doing::Rests),
            Some(State::Asks) => Some(Doing::Asks),
            Some(State::Failed) => Some(Doing::Failed),
            Some(State::Busy) => self.stand.turn.or(Some(Doing::Works)),
            None => self.stand.turn,
        }
    }

    fn becomes(&mut self, stand: Stand) {
        let before = self.turn();
        self.stand = stand;
        if self.turn() != before {
            self.since = Some(Instant::now());
            self.rested = self.since.filter(|_| self.at_prompt()).or(self.rested);
        }
    }

    /// What `gate::may` goes by. `safe`: there is a key that sends and answers nothing.
    fn sees(&self, claude: bool, safe: bool, typed: bool, was: bool) -> Sees {
        Sees {
            // Another program is about to stand there.
            turn: if self.changing { Some(Doing::Ended) } else { self.turn() },
            rests: matches!(self.state, Some(State::Idle | State::Failed)),
            menu: self.menu,
            // Any other program has no agents.
            beside: if claude { self.gate } else { Beside::Nothing },
            typed,
            safe,
            was,
        }
    }

    /// A prompt was refused: its words stand in the box again (seen with the real Claude Code), whoever sent them.
    fn is_refused(&mut self, at: u64) {
        self.refused = at;
        let ours = self.ours.as_mut().filter(|o| o.at <= at).map(|o| {
            o.back = Some(at);
            o.at
        });
        // Unless the person has sent what stands there since.
        if self.entered.is_none_or(|e| e <= at || ours == Some(e)) {
            (self.touched, self.sent, self.entered) = (true, false, None);
        }
    }

    /// Its terminal does not tell what it does, or whether its box is empty.
    fn unclear(&self) -> bool {
        self.ended.is_none() && (matches!(self.state, None | Some(State::Busy)) || !self.menu.shut() || (self.touched && self.entered.is_some()) || self.ours.as_ref().is_some_and(|o| o.back.is_none()))
    }

    /// `beside`: also when something of it runs in the background, which ends with it.
    /// A terminal that waits may stand at the menu of a limit. What waits by Claude's own file is a question.
    fn leavable(&self, beside: bool) -> bool {
        let rests = match self.turn() {
            Some(Doing::Rests | Doing::Failed) => true,
            Some(Doing::Asks) => self.state == Some(State::Asks),
            _ => false,
        };
        rests && self.ended.is_none() && !self.changing && !self.touched && (beside || self.stand.beside != Some(true))
    }

    /// Nothing more comes. The queue closes, which tells the sender to look at how it ended.
    fn close(&mut self, ended: Ended) {
        if let Some((tx, flow)) = &mut self.out {
            lock(&flow.state).ended.get_or_insert(ended);
            *tx = None;
        }
    }
}

/// Words at a prompt that the person did not write.
#[derive(Clone, Debug)]
struct Ours {
    words: String,
    /// What the person had typed then.
    typed: u64,
    at: u64,
    /// When Claude refused them and put them back into its box.
    back: Option<u64>,
}

/// So long Claude may take to put refused words back into its box. Until then it only looks empty.
const PUT_BACK: u64 = 1500;
/// So long Tether tries to take its own words out again. After that the person is told.
const TAKES: u64 = 6000;
/// So long it is looked at what became of its words.
const FOLLOWS: u64 = 60_000;

/// One text at a time goes to a prompt: two at once would be sent as one.
struct Saying(Arc<Mutex<Line>>);

impl Drop for Saying {
    fn drop(&mut self) {
        lock(&self.0).saying = false;
    }
}

/// The only one who may press keys at this prompt now, see `talk::send`.
pub struct Turn {
    line: Arc<Mutex<Line>>,
    /// What the person had typed when this began.
    typed: u64,
    _saying: Saying,
}

impl Turn {
    /// Something may stand at the prompt.
    pub fn touched(&self) -> bool {
        lock(&self.line).touched
    }

    /// The last thing the person did there was Enter, at this time. What it sent is no longer there.
    pub fn entered(&self) -> Option<u64> {
        lock(&self.line).entered
    }

    /// Something stands there now, and only `false` takes that back. Also over an update.
    pub fn touch(&self, stands: bool) {
        let mut l = lock(&self.line);
        // What the person has typed meanwhile stands there whatever became of ours.
        if stands || l.typed == self.typed {
            (l.touched, l.sent, l.entered) = (stands, false, None);
            if !stands && l.ours.as_ref().is_some_and(|o| o.back.is_some()) {
                l.ours = None;
            }
        }
    }
}

/// Who sees a terminal as it is put in the table.
enum Shows {
    Nobody,
    New(OnEvent),
    /// Whoever sees the program that ran in it until now.
    Same(Arc<Mutex<Line>>),
}

/// The terminal's place in the table was given up while its program was being started.
const GIVEN_UP: &str = "the page was reloaded";

/// The config folder of the session in a terminal.
fn config_of(note: &str) -> PathBuf {
    let n = serde_json::from_str::<serde_json::Value>(note).unwrap_or_default();
    n["spec"]["envConfigDir"].as_str().map_or_else(|| Path::new(&crate::util::home()).join(".claude"), PathBuf::from)
}

/// The name of a terminal that runs Claude; None for a shell or a sign-in.
pub(crate) fn claude_title(note: &str) -> Option<String> {
    let n = serde_json::from_str::<serde_json::Value>(note).ok()?;
    let signs_in = n["spec"]["args"][0] == "auth";
    (n["spec"]["kind"] == "claude" && !signs_in).then(|| n["title"].as_str().unwrap_or("A session").to_string())
}

/// Another machine opened this terminal here: its note calls this one by the key of the pairing.
/// Such a note gets no tab when a window starts.
fn opened_elsewhere(note: &str) -> bool {
    let note = serde_json::from_str::<serde_json::Value>(note).unwrap_or_default();
    note["spec"]["machine"].as_str().is_some_and(|m| peer::id_of(m).is_some())
}

/// What a program does now, as it says itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Doing {
    Works,
    Rests,
    Asks,
    /// Its last answer broke off, and it waits at its prompt.
    Failed,
    Ended,
}

/// So long the keys of the person are not read again.
const KEYS_KNOWN: Duration = Duration::from_secs(20);

/// Why a session cannot be told something now.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Held {
    Works,
    /// It waits for the person's answer.
    Asks,
    /// Something may stand at its prompt.
    Typed,
}

/// The program a terminal runs: one started from here, or one taken over from another Tether.
enum Leader {
    Child(tty::Program),
    #[cfg(unix)]
    Adopted { pid: u32, born: Option<u64> },
}

struct Entry {
    master: Tty,
    writer: SharedWriter,
    pid: Option<u32>,
    /// The first program of the conversation in it, see `PtyManager::seat`.
    seat: Option<u32>,
    line: Arc<Mutex<Line>>,
    /// True once the child has been waited for. Held while reaping and while
    /// signalling the pid, so a signal never reaches a reused pid.
    reaped: Arc<Mutex<bool>>,
    cols: u16,
    rows: u16,
    /// What the page wants to know when it shows this terminal again. Not read here.
    note: String,
    #[cfg_attr(not(unix), allow(dead_code))]
    stop: Stop,
    reader: Option<JoinHandle<()>>,
}

/// A terminal on its way to another process. The descriptor is the terminal itself: the
/// program does not notice who holds it, as long as somebody does.
#[derive(Serialize, Deserialize)]
pub struct Handed {
    id: String,
    pid: Option<u32>,
    #[serde(default)]
    seat: Option<u32>,
    /// When the program started, so that a reused pid is not taken for it.
    born: Option<u64>,
    cols: u16,
    rows: u16,
    note: String,
    waits: bool,
    #[serde(default)]
    state: Option<State>,
    #[serde(default)]
    touched: bool,
    #[serde(default)]
    entered: Option<u64>,
    /// See `Line`. The program stays the same, and so does its key.
    #[serde(default)]
    key: Option<Vec<u8>>,
    #[serde(default)]
    there: Option<u32>,
    #[serde(skip)]
    tells: Option<crate::talk::keys::Tells>,
    ended: Option<Ended>,
    #[serde(skip)]
    pub history: Vec<u8>,
    #[serde(skip)]
    pub master: Option<Tty>,
}

type Entries = Arc<Mutex<HashMap<String, Entry>>>;
type OnDoing = Box<dyn Fn(&str, crate::talk::State, bool) + Send + Sync>;

#[derive(Default)]
struct Inner {
    entries: Entries,
    counter: Counter,
    /// Terminals of the Tether before this one whose sessions are still to come back.
    coming: Mutex<HashSet<String>>,
    /// Sessions that are being resumed and have no terminal yet.
    resuming: Mutex<HashSet<String>>,
    /// Raised by every `kill_all`. A tab whose open began before the raise
    /// belongs to a page that is gone and is not kept.
    epoch: AtomicU64,
    /// Raised only when everything is ended. A terminal that no page asked for looks at this one.
    ends: AtomicU64,
    /// Pid of every program a tab started, for the life of the app: a session
    /// whose registry names one of these (or a child of one) is Tether's own,
    /// also while it is still on its way out after its tab was closed.
    started: Mutex<HashSet<u32>>,
    /// Tabs whose program waits for the person; the Dock badge counts them.
    waiting: Arc<Waiting>,
    /// The terminal the person looked at last.
    looked_at: Mutex<Option<String>>,
    /// Terminals that run on a paired machine and are shown here.
    far: OnceLock<FarTerms>,
    /// The program that carries Claude's questions here, once somebody shows them.
    /// And where that one finds this Tether, when it is not the usual place.
    ask_hook: OnceLock<(String, Option<String>)>,
    /// The tools of the room, for `--mcp-config`.
    room: OnceLock<String>,
    /// Accounts that refused these tools since Tether has started.
    refused: Mutex<HashSet<Option<String>>>,
    /// Sessions here that are in the room of another machine.
    lent: crate::lent::Lent,
    /// What stops the sessions here until the person answers.
    asks: crate::ask::Asks,
    /// What the sessions here want to know from the person.
    shelf: crate::shelf::Shelf,
    /// What they tell the person by themselves.
    news: crate::news::News,
    /// Who began what they do, for the guard in each of them.
    guard: crate::guard::Guard,
    /// What they want of the window.
    drive: crate::drive::Drive,
    /// Where the sessions here that are shown as pages say what they write.
    doors: crate::talk::door::Doors,
    /// What runs beside them, as Claude says at the end of each turn.
    work: crate::talk::work::Works,
    /// The sessions of this machine whose pages paired machines show.
    views: crate::talk::Views,
    /// Where to look for the session in each of them, see `standing`.
    places: Mutex<HashMap<String, Arc<Mutex<crate::standing::Place>>>>,
    on_doing: Arc<OnceLock<OnDoing>>,
    /// The terminals were handed over: they are elsewhere for a moment, not gone.
    moving: AtomicBool,
    /// Held while a program is exchanged. In the middle of it there is nothing to hand over.
    exchange: Mutex<()>,
    /// These are the personas' own, see `PtyManager::hidden`.
    hidden: bool,
    /// Terminals of other machines that no tab here has shown. Who quits here is not asked
    /// about them.
    others: Mutex<HashSet<String>>,
}

/// Cheap to clone; the PTYs end when the last clone is dropped.
#[derive(Default, Clone)]
pub struct PtyManager {
    inner: Arc<Inner>,
}

/// Names for terminals. A paired device asks for one by its name, also when Tether has started anew
/// here meanwhile. So no name is given twice: they count on from the time.
struct Counter(AtomicU64);

impl Default for Counter {
    fn default() -> Self {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        Counter(AtomicU64::new(now.map_or(0, |d| d.as_millis() as u64)))
    }
}

impl Inner {
    /// The next name. A program that copies the name of a hidden one names no tab with it.
    fn name(&self) -> String {
        let kind = if self.hidden { crate::persona::KIND } else { "pty" };
        format!("{kind}-{}", self.counter.next())
    }
}

impl Counter {
    fn next(&self) -> u64 {
        self.0.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// This name is taken.
    fn past(&self, id: &str) {
        self.0.fetch_max(number(id), Ordering::SeqCst);
    }
}

/// "pty-12" is 12.
fn number(id: &str) -> u64 {
    id.rsplit('-').next().and_then(|n| n.parse().ok()).unwrap_or(0)
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

fn size(cols: u16, rows: u16) -> PtySize {
    PtySize {
        rows: rows.max(1),
        cols: cols.max(1),
        pixel_width: 0,
        pixel_height: 0,
    }
}

fn missing_folder(cwd: &str) -> String {
    format!("the session's folder no longer exists: {cwd}")
}

/// Where a local tab starts. A shell tab falls back to home; a Claude tab does
/// not, because claude would start in, or resume into, the wrong project.
fn local_cwd(cwd: &str, is_claude: bool) -> Result<String, String> {
    let expanded = util::expand_tilde(cwd);
    if expanded.is_empty() {
        Ok(util::home())
    } else if Path::new(&expanded).is_dir() {
        Ok(expanded)
    } else if is_claude {
        Err(missing_folder(cwd))
    } else {
        Ok(util::home())
    }
}

/// `cd` target for a remote sh: quoted, except a leading `~` which must stay expandable.
pub(crate) fn remote_cd_target(cwd: &str) -> String {
    if cwd.is_empty() || cwd == "~" {
        "\"$HOME\"".to_string()
    } else if let Some(rest) = cwd.strip_prefix("~/") {
        format!("\"$HOME\"/{}", ssh::sh_quote(rest))
    } else {
        ssh::sh_quote(cwd)
    }
}

fn say(text: &str) -> String {
    format!("printf '%s\\n' {}", ssh::sh_quote(text))
}

/// The sh script a remote tab runs. One line, without `!`, so that the login
/// shell that receives it inside `sh -c '...'` has nothing to interpret.
fn remote_script(
    host: &str,
    is_claude: bool,
    cwd: &str,
    config_dir: Option<&str>,
    args: &[String],
    tells: Option<&str>,
) -> String {
    // ssh forwards TERM only.
    let colour = "COLORTERM=truecolor TERM_PROGRAM=Tether FORCE_HYPERLINK=1; export COLORTERM TERM_PROGRAM FORCE_HYPERLINK; ";
    if !is_claude {
        return format!(
            "cd {} 2>/dev/null || cd; {colour}exec \"${{SHELL:-sh}}\" -l",
            remote_cd_target(cwd)
        );
    }

    let mut s = if cwd.is_empty() || cwd == "~" {
        "cd; ".to_string()
    } else {
        format!(
            "cd {} 2>/dev/null || {{ {}; exit 1; }}; ",
            remote_cd_target(cwd),
            say(&missing_folder(cwd))
        )
    };
    s.push_str(colour);
    s.push_str(ssh::REMOTE_PATH_PREFIX);
    let profile = match config_dir {
        Some(dir) => format!(
            "CLAUDE_CONFIG_DIR={}; export CLAUDE_CONFIG_DIR; ",
            remote_cd_target(dir)
        ),
        None => "unset CLAUDE_CONFIG_DIR; ".to_string(),
    };
    s.push_str(&profile);
    let quoted_args: String = args.iter().map(|a| format!(" {}", ssh::sh_quote(a))).collect();
    let asks = tells.map(crate::talk::keys::asks).unwrap_or_default();
    let not_found = say(&format!("claude not found on {host}"));

    s.push_str(&format!(
        "command -v claude >/dev/null 2>&1 && {{ {asks}exec claude{quoted_args}; }}; "
    ));
    // Not on the usual folders: ask the login shell, which knows nvm, volta
    // and the like. Its start-up files may export another account, so the
    // profile is set again inside. Not `exec claude`: it may be an alias.
    let inner = format!(
        "{profile}command -v claude >/dev/null 2>&1 || {{ {not_found}; exit 127; }}; {asks}claude \"$@\""
    );
    // fish and csh do not take `"$@"`.
    s.push_str(&format!(
        "case \"${{SHELL:-}}\" in \"\"|*fish|*csh) ;; *) exec \"$SHELL\" -lic {} claude{quoted_args} ;; esac; ",
        ssh::sh_quote(&inner)
    ));
    s.push_str(&format!("{not_found}; exit 127"));
    s
}

fn build_command(spec: &PtySpec) -> Result<CommandBuilder, String> {
    build_telling(spec, None)
}

/// `tells`: over ssh it says first which Claude it is, under this mark.
fn build_telling(spec: &PtySpec, tells: Option<&str>) -> Result<CommandBuilder, String> {
    let is_claude = match spec.kind.as_str() {
        "claude" => true,
        crate::persona::KIND if ssh::is_local(&spec.machine) => true,
        crate::persona::KIND => return Err("A persona runs on this computer only.".into()),
        "shell" => false,
        other => return Err(format!("unknown pty kind: {other}")),
    };
    let args: Vec<String> = spec.args.clone().unwrap_or_default();
    let config_dir = spec
        .env_config_dir
        .as_deref()
        .filter(|d| !d.trim().is_empty());

    if ssh::is_local(&spec.machine) {
        let cwd = local_cwd(&spec.cwd, is_claude)?;
        let mut cmd;
        let env;
        if is_claude {
            cmd = CommandBuilder::new(os::native(&util::claude_bin()));
            for a in &args {
                cmd.arg(a);
            }
            env = util::claude_env(config_dir);
        } else {
            env = util::base_env();
            let (shell, arg) = util::shell(&env);
            cmd = CommandBuilder::new(shell);
            cmd.arg(arg);
        }
        cmd.env_clear();
        for (k, v) in env {
            cmd.env(k, v);
        }
        cmd.cwd(os::native(&cwd));
        return Ok(cmd);
    }

    let host = ssh::valid_host(&spec.machine)?;
    let mut cmd = CommandBuilder::new("ssh");
    cmd.arg("-tt");
    for a in ssh::ssh_args(host, true) {
        cmd.arg(a);
    }
    // Through sh, as run_remote does: the account's login shell may be fish.
    // No second `--`: ssh_args already ends with one before the host.
    cmd.arg("sh");
    cmd.arg("-c");
    cmd.arg(ssh::sh_quote(&remote_script(
        host, is_claude, &spec.cwd, config_dir, &args, tells,
    )));
    cmd.env_clear();
    for (k, v) in util::base_env() {
        cmd.env(k, v);
    }
    cmd.cwd(util::home());
    Ok(cmd)
}

fn write_all(writer: &SharedWriter, data: &[u8]) -> Result<(), String> {
    lock(writer).write_all(data).map_err(|e| e.to_string())
}

/// Bytes for the PTY. A binary string carries one byte per character (legacy
/// mouse reports), which UTF-8 encoding would turn into two above 0x7F.
#[cfg(any(test, feature = "gui"))]
pub(crate) fn input_bytes(data: String, binary: bool) -> Vec<u8> {
    if binary {
        data.chars().map(|c| c as u8).collect()
    } else {
        data.into_bytes()
    }
}

/// When this pid's program started; None when there is no such program (a zombie included).
#[cfg(target_os = "macos")]
fn started_at(pid: u32) -> Option<u64> {
    // SAFETY: plain data, filled in by the kernel up to the size it is given.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as i32;
    // SAFETY: as above.
    let n = unsafe { libc::proc_pidinfo(pid as i32, libc::PROC_PIDTBSDINFO, 0, (&mut info as *mut libc::proc_bsdinfo).cast(), size) };
    (n == size).then_some(info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec)
}

/// Field 22 of /proc/<pid>/stat, counted after the name, which may hold spaces.
#[cfg(target_os = "linux")]
fn started_at(pid: u32) -> Option<u64> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let mut rest = stat.rsplit_once(')')?.1.split_whitespace();
    (rest.next()? != "Z").then_some(())?;
    rest.nth(18)?.parse().ok()
}

impl Leader {
    /// Some once the program is gone.
    fn try_wait(&mut self) -> Option<Ended> {
        match self {
            Leader::Child(child) => tty::ended(child),
            #[cfg(unix)]
            Leader::Adopted { pid, born } => {
                let now = started_at(*pid);
                if now.is_some() && (born.is_none() || now == *born) {
                    return None;
                }
                // After a handover that was taken back it is this process's own child, and has
                // to be collected. 0 says that it is one and is still on its way out, which the
                // system stops describing a moment before it can be collected.
                // SAFETY: only takes numbers, and no status is asked for.
                if unsafe { libc::waitpid(*pid as i32, std::ptr::null_mut(), libc::WNOHANG) } == 0 {
                    return None;
                }
                // Its parent was another process: how it ended is not known.
                Some(Ended::default())
            }
        }
    }
}

/// Waits for the program once the PTY has closed and records that it is gone.
fn reap(leader: &mut Leader, reaped: &Mutex<bool>) -> Ended {
    let mut pause = Duration::from_millis(2);
    loop {
        {
            // try_wait under the lock: reaping and the flag change together.
            let mut done = lock(reaped);
            if let Some(ended) = leader.try_wait() {
                *done = true;
                return ended;
            }
        }
        // The PTY can close before its leader has exited.
        std::thread::sleep(pause);
        pause = (pause * 2).min(Duration::from_millis(50));
    }
}

/// Ends a tab's processes: SIGHUP now, as a closing terminal gives, SIGKILL
/// after the grace period for what ignored it.
fn end(entry: Entry) {
    if let Some((_, flow)) = &lock(&entry.line).out {
        flow.close();
    }
    {
        let done = lock(&entry.reaped);
        if *done {
            // Already gone; its pid may belong to something else by now.
            entry.master.over();
            return;
        }
        entry.master.hang_up(entry.pid);
    }
    let _ = std::thread::Builder::new()
        .name("tether-pty-kill".into())
        .spawn(move || {
            let deadline = Instant::now() + KILL_GRACE;
            while Instant::now() < deadline {
                if *lock(&entry.reaped) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            let done = lock(&entry.reaped);
            if !*done {
                entry.master.kill(entry.pid);
            }
        });
}

/// A terminal is open in which this account is signed in.
fn signing_in(entries: &Entries, env: &str) -> bool {
    lock(entries).values().any(|e| lock(&e.line).ended.is_none() && profiles::signs_in(&e.note).as_deref() == Some(env))
}

/// What a terminal is started with.
struct Start {
    cmd: CommandBuilder,
    plain: Option<Plain>,
    /// It has the mod, so it is given a door, see `talk::door`.
    view: bool,
    first: First,
    /// The mark by which a start over ssh says which Claude it is, see `talk::keys::asks`.
    tells: Option<String>,
}

/// The same start without the tools of Tether, for an account whose organization refuses them.
struct Plain {
    account: Option<String>,
    first: First,
    cmd: CommandBuilder,
}

impl From<CommandBuilder> for Start {
    fn from(cmd: CommandBuilder) -> Start {
        Start { cmd, plain: None, view: false, first: First::default(), tells: None }
    }
}

/// Claude ended at once because it may not be given tools (`disableSideloadFlags`). Its line may be
/// broken anywhere, and coloured.
fn refused_tools(ended: &Ended, shown: &[u8]) -> bool {
    let letters: Vec<u8> = shown[shown.len().saturating_sub(4096)..].iter().copied().filter(u8::is_ascii_alphabetic).collect();
    let says = |word: &[u8]| letters.windows(word.len()).any(|w| w == word);
    ended.code == Some(1) && (says(b"mcpconfig") || says(b"plugindir")) && says(b"disableSideloadFlags")
}

/// Holds the place of a session until its terminal stands in the table.
struct Resuming(Arc<Inner>, String);

impl Drop for Resuming {
    fn drop(&mut self) {
        lock(&self.0.resuming).remove(&self.1);
    }
}

/// What an open that takes seconds began under: it is not kept when that is over.
enum Since {
    Page(u64),
    End(u64),
}

impl PtyManager {
    /// Terminals that only their owner knows: they are in no list, count or update, and no paired
    /// device can reach them. They run personas and nothing else.
    pub fn hidden() -> PtyManager {
        let mut inner = Inner::default();
        inner.hidden = true;
        PtyManager { inner: Arc::new(inner) }
    }

    /// A persona runs among the hidden terminals, and nothing else runs there or in its folder.
    /// Paired devices end here too.
    fn may_open(&self, spec: &PtySpec) -> Result<(), String> {
        match (self.inner.hidden, spec.kind == crate::persona::KIND) {
            (true, false) => Err("Only a persona runs here.".into()),
            (false, true) => Err("A persona is opened in its own tab only.".into()),
            (false, false) if crate::persona::leads_home(&spec.machine, &spec.cwd) => Err("This folder belongs to the persona.".into()),
            _ => Ok(()),
        }
    }

    pub fn open(
        &self,
        spec: PtySpec,
        note: String,
        on_event: OnEvent,
    ) -> Result<String, String> {
        self.may_open(&spec)?;
        if let Some(id) = peer::id_of(&spec.machine) {
            return self.far()?.open(id?, spec, note, on_event);
        }
        self.open_page(spec, note, on_event).map(|(id, _)| id)
    }

    /// Terminals on paired machines are shown through `far` from now on.
    pub fn set_far(&self, far: FarTerms) {
        let _ = self.inner.far.set(far);
    }

    fn far(&self) -> Result<&FarTerms, String> {
        self.inner.far.get().ok_or_else(|| peer::OFFLINE.to_string())
    }

    /// `open` for a program on this machine.
    pub fn open_page(&self, spec: PtySpec, note: String, on_event: OnEvent) -> Result<(String, Page), String> {
        self.may_open(&spec)?;
        // Read before build_command, which can wait seconds for the login environment.
        let epoch = self.inner.epoch.load(Ordering::SeqCst);
        let _place = self.place(&spec)?;
        let size = size(spec.cols, spec.rows);
        self.spawn(self.command(spec)?, size, note, on_event, epoch)
    }

    /// A Claude tab's final arguments. One host per conversation: a resume of a
    /// session that a process Tether did not start runs on this Mac is refused,
    /// whatever the page asked for. Then Remote Control, unless the account has
    /// it switched off in Tether's settings.
    fn command(&self, spec: PtySpec) -> Result<Start, String> {
        self.command_for(spec, machines::load_config_or_default().session_view)
    }

    /// `view`: with the mod for its page.
    fn command_for(&self, mut spec: PtySpec, view: bool) -> Result<Start, String> {
        if spec.kind != "claude" {
            return build_command(&spec).map(Start::from);
        }
        let args = spec.args.clone().unwrap_or_default();
        let first = self.inner.guard.first(&spec);
        if let Some(pid) = remote::live_elsewhere(&spec.machine, &args, |p| self.is_ours(p)) {
            return Err(remote::live_elsewhere_error(pid));
        }
        if ssh::is_local(&spec.machine) {
            crate::moving::opens_here(&args)?;
        }
        let cfg = machines::load_config_or_default();
        let rc = remote::rc_enabled(&cfg, &spec.machine, spec.env_config_dir.as_deref());
        // On another machine the helper would look for a Tether there.
        let local = ssh::is_local(&spec.machine);
        let hook = self.inner.ask_hook.get().filter(|_| local);
        if first.by == By::Persona && first.words.is_some() {
            return Err("a persona starts a session without words: Claude would take them for the person's".into());
        }
        if first.kept && (local || first.by == By::Persona) {
            let (exe, place) = hook.ok_or("a persona starts a session only where Tether can look at it")?;
            crate::guard::is_there(exe, place.as_deref(), None)?;
            // One that is there already comes back in any case.
            if first.by == By::Persona && remote::resumed_id(&args).is_none() {
                self.inner.guard.room()?;
            }
        }
        let mut asks = hook.map(|(exe, place)| crate::ask::hooks(exe, place.as_deref()));
        let account = spec.env_config_dir.clone();
        let room = self.inner.room.get().filter(|_| local && !lock(&self.inner.refused).contains(&account));
        if let Some(hooks) = asks.as_mut().filter(|_| room.is_some()) {
            if crate::talk::map::hears(crate::hears::claude_version(account.as_deref()).ok().as_deref()) {
                crate::hears::with(hooks);
            }
        }
        if let (Some(hooks), Some((exe, place))) = (asks.as_mut(), hook) {
            crate::guard::with(hooks, exe, place.as_deref(), first.kept);
        }
        // Claude runs it in a shell, and on Windows that may be one of several. Only where the
        // limits are shown: a Tether without a place of its own is a Mac's.
        let status = hook.filter(|(_, place)| cfg!(unix) && place.is_none()).map(|(exe, _)| {
            let account = spec.env_config_dir.clone().unwrap_or_else(|| crate::util::home() + "/.claude");
            crate::limits::status_line(exe, crate::limits::theirs(Path::new(&account), Some(Path::new(&spec.cwd))))
        });
        // Only for sessions that are shown as pages, and not where the person gave settings of their own.
        let ear = (local && view && !lock(&self.inner.refused).contains(&account) && !args.iter().any(|a| a == "--settings" || a.starts_with("--settings=")))
            .then(|| crate::talk::door::unpacked(&machines::config_dir()).map_err(|e| eprintln!("tether: the mod could not be written: {e}")).ok())
            .flatten();
        let tells = (!local && !remote::is_subcommand(&args)).then(|| crate::ask::new_key()[..24].to_string());
        let mut with = |room: Option<&str>, ear: Option<&Path>| {
            let argv = remote::claude_argv(&args, rc, asks.clone(), room, status.clone());
            spec.args = Some(match ear {
                Some(ear) => remote::with_mod(argv, ear),
                None => argv,
            });
            let cmd = build_telling(&spec, tells.as_deref())?;
            Ok::<_, String>((cmd, spec.args.clone()))
        };
        let (cmd, given) = with(room.map(String::as_str), ear.as_deref())?;
        let view = given.iter().flatten().any(|a| a == "--plugin-dir") && ear.is_some();
        let (plain, bare) = if room.is_some() || view { with(None, None)? } else { return Ok(Start { first, tells, ..cmd.into() }) };
        Ok(Start { cmd, plain: (bare != given).then(|| Plain { account, first: first.clone(), cmd: plain }), view, first, tells })
    }

    fn place(&self, spec: &PtySpec) -> Result<Option<Resuming>, String> {
        match &spec.args {
            Some(args) if spec.kind == "claude" => self.reserve(&spec.machine, args),
            _ => Ok(None),
        }
    }

    /// A session that a terminal here has is not resumed a second time: a click here, one on a paired
    /// device and its own return can come together, and whoever clicks may look at an older list.
    fn reserve(&self, machine: &str, args: &[String]) -> Result<Option<Resuming>, String> {
        let place = self.hold(machine, args)?;
        if place.as_ref().is_some_and(|p| self.has_session(&p.1)) {
            return Err("This session runs in a terminal of Tether already. In a moment the list shows it, and opens it there.".into());
        }
        // Its terminal was closed a moment ago, and the old Claude may still write.
        if place.as_ref().is_some_and(|p| !self.has_ended(|| crate::sessions::local_live_pids(&p.1), ENDS_WITHIN)) {
            return Err("This session is still ending. Try again in a moment.".into());
        }
        Ok(place)
    }

    /// Waits until none of these is a program of this app any more. One of somebody else is not waited
    /// for: `claude_spec` refuses beside it.
    fn has_ended(&self, live: impl Fn() -> Vec<u32>, most: Duration) -> bool {
        let begun = Instant::now();
        while live().into_iter().any(|p| self.is_ours(p)) {
            if begun.elapsed() >= most {
                return false;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        true
    }

    /// Nobody else resumes this session meanwhile.
    fn hold(&self, machine: &str, args: &[String]) -> Result<Option<Resuming>, String> {
        let Some(session) = remote::resumed_id(args).filter(|_| ssh::is_local(machine)) else { return Ok(None) };
        if !lock(&self.inner.resuming).insert(session.into()) {
            return Err("This session is being opened already.".into());
        }
        Ok(Some(Resuming(Arc::clone(&self.inner), session.into())))
    }

    /// This session runs in a terminal here, or begins to.
    pub(crate) fn has_session(&self, session: &str) -> bool {
        self.has(session, crate::sessions::running_here)
    }

    /// `running`: what Claude says of its processes. That counts, since a terminal can go on with
    /// another session. Until it has said something, what the terminal was opened for does.
    fn has(&self, session: &str, running: impl FnOnce() -> Vec<(u32, String)>) -> bool {
        let there: Vec<(u32, bool)> = lock(&self.inner.entries)
            .values()
            .filter(|e| lock(&e.line).ended.is_none())
            .filter_map(|e| Some((e.pid?, crate::again::resumes(&e.note, session))))
            .collect();
        if there.is_empty() {
            return false;
        }
        let all: HashSet<u32> = there.iter().map(|(p, _)| *p).collect();
        let mut unsaid: HashSet<u32> = there.into_iter().filter(|(_, resumes)| *resumes).map(|(p, _)| p).collect();
        for (pid, runs) in running() {
            if runs == session && remote::descends_from(pid, &all) {
                return true;
            }
            unsaid.retain(|p| !remote::descends_from(pid, &HashSet::from([*p])));
        }
        !unsaid.is_empty()
    }

    /// The pid is a program a tab of this app started, or runs under one.
    pub fn is_ours(&self, pid: u32) -> bool {
        let started = lock(&self.inner.started).clone();
        remote::descends_from(pid, &started)
    }

    /// Who is told that the session in front has said something, by the name of its terminal.
    pub fn hear_pages(&self, f: impl Fn(&str) + Send + Sync + 'static) {
        self.inner.doors.on_heard(f);
    }

    pub(crate) fn views(&self) -> &crate::talk::Views {
        &self.inner.views
    }

    pub fn work(&self) -> &crate::talk::work::Works {
        &self.inner.work
    }

    pub fn doors(&self) -> &crate::talk::door::Doors {
        &self.inner.doors
    }

    fn spawn(
        &self,
        cmd: impl Into<Start>,
        size: PtySize,
        note: String,
        on_event: OnEvent,
        epoch: u64,
    ) -> Result<(String, Page), String> {
        let (id, page) = self.spawn_for(cmd, size, note, Shows::New(on_event), Since::Page(epoch))?;
        Ok((id, page.ok_or("the terminal has no page")?))
    }

    /// Starts a terminal that no page shows yet; its output is kept for the one that will.
    pub fn open_unseen(&self, spec: PtySpec, note: String) -> Result<String, String> {
        self.open_as(self.inner.name(), spec, note)
    }

    fn open_as(&self, id: String, spec: PtySpec, note: String) -> Result<String, String> {
        self.may_open(&spec)?;
        // Not the page's count: the first load of a window comes while this is under way.
        let since = Since::End(self.inner.ends.load(Ordering::SeqCst));
        let _place = self.place(&spec)?;
        let size = size(spec.cols, spec.rows);
        self.start(&id, self.command(spec)?, size, note, Shows::Nobody, Some(since)).map(|_| id)
    }

    /// The session of this terminal, which another Tether had, comes back in a moment. Until then
    /// whoever shows it from another device waits for it, and may close it.
    pub fn expect(&self, id: &str) {
        lock(&self.inner.coming).insert(id.into());
    }

    pub fn expected(&self, id: &str) -> bool {
        lock(&self.inner.coming).contains(id)
    }

    /// It does not come back after all.
    pub fn give_up(&self, id: &str) {
        lock(&self.inner.coming).remove(id);
    }

    /// Starts a terminal under the name that was expected, for the tabs that still show it.
    /// None: it was closed meanwhile.
    pub fn open_expected(&self, id: &str, spec: PtySpec, note: String) -> Result<Option<String>, String> {
        if !self.expected(id) {
            return Ok(None);
        }
        if lock(&self.inner.entries).contains_key(id) {
            // Something else has the name.
            self.give_up(id);
            return self.open_unseen(spec, note).map(Some);
        }
        let id = self.open_as(id.into(), spec, note)?;
        if lock(&self.inner.coming).remove(&id) {
            return Ok(Some(id));
        }
        self.kill(&id)?;
        Ok(None)
    }

    fn spawn_for(
        &self,
        cmd: impl Into<Start>,
        size: PtySize,
        note: String,
        shows: Shows,
        since: Since,
    ) -> Result<(String, Option<Page>), String> {
        let id = self.inner.name();
        let page = self.start(&id, cmd, size, note, shows, Some(since))?;
        Ok((id, page))
    }

    fn start(&self, id: &str, cmd: impl Into<Start>, size: PtySize, note: String, shows: Shows, since: Option<Since>) -> Result<Option<Page>, String> {
        let Start { mut cmd, plain, view, first, tells } = cmd.into();
        self.inner.guard.starts(id, &first);
        cmd.env(crate::ask::TAB, id);
        if view {
            // Without a door the mod says nothing, and the page goes by the transcript.
            match self.inner.doors.open(&machines::config_dir(), id) {
                Ok(at) => cmd.env(crate::talk::door::VIEW, at),
                Err(e) => eprintln!("tether: no door for a page: {e}"),
            }
        } else {
            self.inner.doors.end(id);
        }
        let seat = if matches!(shows, Shows::Same(_)) { self.seat(id) } else { None };
        let (master, pid, child) = tty::start(cmd, size, id, &note, seat)?;
        let handed = Handed {
            id: id.into(),
            pid,
            seat,
            born: None,
            cols: size.cols,
            rows: size.rows,
            note,
            waits: false,
            state: None,
            touched: false,
            entered: None,
            key: None,
            there: None,
            tells: tells.as_deref().map(crate::talk::keys::Tells::new),
            ended: None,
            history: Vec::new(),
            master: Some(master),
        };
        self.install(handed, Some(Leader::Child(child)), shows, since, plain)
    }

    /// Ends the program of a terminal that can be left, and starts another in its place. Whoever
    /// shows the terminal keeps it, and sees the new one on a clear screen. False: it could not be
    /// left after all, or the person closed it meanwhile. `gone`: nothing of the old one is left.
    pub fn change(&self, id: &str, spec: PtySpec, note: String, gone: impl Fn() -> bool) -> Result<bool, String> {
        self.change_for(id, spec, note, gone, machines::load_config_or_default().session_view)
    }

    /// The same for the page of this session, which the person looks at.
    pub fn change_with_mod(&self, id: &str, spec: PtySpec, note: String, gone: impl Fn() -> bool) -> Result<bool, String> {
        self.change_for(id, spec, note, gone, true)
    }

    fn change_for(&self, id: &str, spec: PtySpec, note: String, gone: impl Fn() -> bool, view: bool) -> Result<bool, String> {
        self.may_open(&spec)?;
        // Between the old program and the new one nothing of the session runs, and a click opens no second one.
        let Ok(_place) = self.hold(&spec.machine, spec.args.as_deref().unwrap_or_default()) else { return Ok(false) };
        // First: these can wait seconds for the login environment.
        let cmd = self.command_for(spec, view)?;
        self.change_to(id, cmd, note, gone)
    }

    fn change_to(&self, id: &str, cmd: impl Into<Start>, note: String, gone: impl Fn() -> bool) -> Result<bool, String> {
        let _whole = lock(&self.inner.exchange);
        if self.inner.moving.load(Ordering::SeqCst) {
            return Ok(false);
        }
        self.look_now(id, false);
        let (line, reaped) = {
            let entries = lock(&self.inner.entries);
            let Some(e) = entries.get(id) else { return Ok(false) };
            {
                let mut l = lock(&e.line);
                // Whoever asks for this has weighed what runs beside it.
                if !l.leavable(true) {
                    return Ok(false);
                }
                l.changing = true;
            }
            let done = lock(&e.reaped);
            if !*done {
                e.master.hang_up(e.pid);
            }
            (Arc::clone(&e.line), Arc::clone(&e.reaped))
        };
        // Runs `f` on the terminal while it is still the one that is being changed.
        let with = |f: &dyn Fn(&Entry)| lock(&self.inner.entries).get(id).filter(|e| Arc::ptr_eq(&e.line, &line)).map(f).is_some();

        let since = Instant::now();
        let mut killed = false;
        // On Windows the terminal can be over before its program is.
        let pid = self.pid(id).filter(|_| cfg!(windows));
        while !*lock(&reaped) || pid.is_some_and(os::alive) || !gone() {
            if !with(&|_| ()) {
                return Ok(false);
            }
            if since.elapsed() > KILL_GRACE && !std::mem::replace(&mut killed, true) {
                with(&|e| {
                    let done = lock(&e.reaped);
                    if !*done {
                        e.master.kill(e.pid);
                    }
                });
            }
            if since.elapsed() > KILL_GRACE * 2 {
                let mut l = lock(&line);
                l.changing = false;
                if let Some(ended) = l.ended.clone() {
                    l.close(ended);
                }
                return Err("the program before it did not end".into());
            }
            std::thread::sleep(Duration::from_millis(50));
        }

        self.put_in_place(id, cmd.into(), note, &line)
    }

    /// Claude has refused the tools of Tether: once more without them, before anybody has seen it fail.
    fn start_plain(&self, id: &str, plain: Plain, line: &Arc<Mutex<Line>>) {
        lock(&self.inner.refused).insert(plain.account);
        let _whole = lock(&self.inner.exchange);
        let note = lock(&self.inner.entries).get(id).filter(|e| Arc::ptr_eq(&e.line, line)).map(|e| e.note.clone());
        match note.filter(|_| !self.inner.moving.load(Ordering::SeqCst)) {
            Some(note) => drop(self.put_in_place(id, Start { first: plain.first, ..plain.cmd.into() }, note, line)),
            None => {
                let mut l = lock(line);
                l.changing = false;
                let ended = l.ended.clone().unwrap_or_default();
                l.close(ended);
            }
        }
    }

    /// Another program in a terminal whose own is gone, as long as it still is that one.
    fn put_in_place(&self, id: &str, cmd: Start, note: String, line: &Arc<Mutex<Line>>) -> Result<bool, String> {
        let Some(size) = lock(&self.inner.entries).get(id).map(|e| size(e.cols, e.rows)) else { return Ok(false) };
        match self.start(id, cmd, size, note, Shows::Same(Arc::clone(line)), None) {
            Ok(_) => Ok(true),
            Err(e) if e == GIVEN_UP => Ok(false),
            Err(e) => {
                // Nothing runs in it any more. The page hears of an end that nobody can explain.
                let mut entries = lock(&self.inner.entries);
                if entries.get(id).is_some_and(|e| Arc::ptr_eq(&e.line, line)) {
                    entries.remove(id);
                }
                drop(entries);
                lock(line).close(Ended::default());
                Err(e)
            }
        }
    }

    /// Puts a terminal in the table and starts reading it. With a page, output goes there
    /// from the first byte on; without one it is kept until a page attaches.
    fn install(&self, h: Handed, leader: Option<Leader>, shows: Shows, since: Option<Since>, plain: Option<Plain>) -> Result<Option<Page>, String> {
        let Handed { id, pid, seat, cols, rows, note, waits, state, touched, entered, key, there, tells, ended, history, master, .. } = h;
        let master = master.ok_or("the terminal came without its descriptor")?;
        if let Some(p) = pid.filter(|_| ended.is_none()) {
            self.inner.guard.runs(&id, p, crate::sessions::proc_start_secs(p));
        }
        let (writer, (reader, stop)) = (master.writer()?, master.reader(pid)?);

        let mut line = Line { waits, state, touched, entered, key, there, tells, ended, since: Some(Instant::now()), refused: crate::shelf::now(), ..Line::default() };
        line.history.push(&history);
        let line = Arc::new(Mutex::new(line));
        let reaped = Arc::new(Mutex::new(leader.is_none()));
        let elsewhere = opened_elsewhere(&note);
        if let (Some(p), Some(_)) = (pid, &leader) {
            lock(&self.inner.started).insert(p);
        }
        let mut entry = Entry {
            master,
            writer: Arc::new(Mutex::new(writer)),
            pid,
            seat: seat.or(pid),
            line: Arc::clone(&line),
            reaped: Arc::clone(&reaped),
            cols,
            rows,
            note,
            stop,
            reader: None,
        };
        {
            // Checked under the lock kill_all drains with: either it sees this
            // entry, or this sees its raised epoch.
            let mut entries = lock(&self.inner.entries);
            let before = match &shows {
                Shows::Same(old) => entries.get(&id).filter(|e| Arc::ptr_eq(&e.line, old)),
                _ => None,
            };
            let given_up = matches!(shows, Shows::Same(_)) && before.is_none();
            let over = match since {
                Some(Since::Page(e)) => self.inner.epoch.load(Ordering::SeqCst) != e,
                Some(Since::End(e)) => self.inner.ends.load(Ordering::SeqCst) != e,
                None => false,
            };
            if given_up || over {
                drop(entries);
                end(entry);
                // No reader thread reaps this child: do it here, so the leader
                // does not linger as a zombie and `end` sees it go.
                if let Some(mut leader) = leader {
                    std::thread::spawn(move || reap(&mut leader, &reaped));
                }
                return Err(GIVEN_UP.into());
            }
            if let Some(old) = before {
                if (old.cols, old.rows) != (entry.cols, entry.rows) {
                    let _ = entry.master.resize(size(old.cols, old.rows));
                    (entry.cols, entry.rows) = (old.cols, old.rows);
                }
                let out = lock(&old.line).out.take();
                if let Some((_, flow)) = &out {
                    lock(&flow.state).anew = Some(entry.note.clone());
                }
                lock(&line).out = out;
            }
            let before = entries.insert(id.clone(), entry);
            drop(entries);
            if let Some(old) = before {
                old.master.over();
            }
        }
        if waits {
            self.inner.waiting.set(&id, true);
        }
        // Exchanged for another program it stays whose it was: a tab here may have shown it.
        if elsewhere && !matches!(shows, Shows::Same(_)) {
            self.is_of_another(&id);
        }
        let clear = matches!(shows, Shows::Same(_));
        let started = match shows {
            Shows::New(on_event) => self.feed_page(&id, &line, on_event, None).map(Some),
            _ => Ok(None),
        };
        let started = started.and_then(|page| {
            if let Some(leader) = leader {
                self.read(&id, reader, leader, line, reaped, clear, plain)?;
            }
            Ok(page)
        });
        if started.is_err() {
            if let Some(entry) = lock(&self.inner.entries).remove(&id) {
                end(entry);
            }
        }
        started
    }

    /// Reader: PTY to history, and to the page's queue. Blocks on the queue when the sender
    /// waits for the page, which is what stops a flooding program. Without a page it reads on:
    /// a program nobody looks at must not stop. `clear`: the page still shows another program.
    fn read(
        &self,
        id: &str,
        mut reader: Reader,
        mut leader: Leader,
        line: Arc<Mutex<Line>>,
        reaped: Arc<Mutex<bool>>,
        clear: bool,
        plain: Option<Plain>,
    ) -> Result<(), String> {
        let (terminals, asks) = (Arc::downgrade(&self.inner), self.inner.asks.clone());
        let waiting = Arc::clone(&self.inner.waiting);
        let on_doing = Arc::clone(&self.inner.on_doing);
        let reader_id = id.to_string();
        let signs_in = lock(&self.inner.entries).get(id).and_then(|e| profiles::signs_in(&e.note));
        // Only such a one holds on to the table.
        let signs_in = signs_in.map(|env| (env, Arc::clone(&self.inner.entries)));
        // Not held: the terminals end with the manager, and this thread with them.
        let (inner, hidden) = (Arc::downgrade(&self.inner), self.inner.hidden);
        let handle = std::thread::Builder::new()
            .name(format!("tether-{id}-read"))
            .spawn(move || {
                let mut buf = vec![0u8; READ_CHUNK];
                let mut scanner = Scanner::default();
                // A Windows console asks where the cursor is, once, and starts no program before the answer.
                let mut begins = cfg!(windows);
                let page = |l: &Line| l.out.as_ref().and_then(|(tx, flow)| Some((tx.clone()?, Arc::clone(flow))));
                let first = page(&lock(&line)).filter(|_| clear);
                if let Some((tx, flow)) = first {
                    flow.queue(2);
                    let _ = tx.send(b"\x1bc".to_vec());
                }
                loop {
                    match reader.read(&mut buf) {
                        None => return,
                        Some(0) => break,
                        Some(n) => {
                            let waits = scanner.feed(&buf[..n]);
                            let stirs;
                            let tx = {
                                let mut l = lock(&line);
                                l.history.push(&buf[..n]);
                                if let Some(told) = l.tells.as_mut().and_then(|t| t.feed(&buf[..n])) {
                                    (l.tells, l.key, l.there) = (None, told.key, told.pid);
                                }
                                l.waits = waits.unwrap_or(l.waits);
                                // Nothing said yet: what it said before the last update holds.
                                let state = scanner.state().or(l.state);
                                let worked = scanner.worked();
                                // Also when it asks the next thing before anybody has looked.
                                let left = l.state == Some(State::Asks) && (worked || state != l.state);
                                l.left += u64::from(left);
                                stirs = left || state != l.state;
                                if scanner.said() {
                                    l.said = crate::shelf::now();
                                    (l.stand, l.gate) = (Stand::default(), Beside::Unknown);
                                }
                                if state == Some(State::Busy) && matches!(l.state, Some(State::Idle | State::Failed)) {
                                    l.began = crate::shelf::now();
                                }
                                // At once, and the next look says whether it is only something beside the prompt.
                                if let (true, Some(tell)) = (state == Some(State::Busy) && l.state != state, on_doing.get()) {
                                    l.told = Some((None, crate::talk::State::Answers, false));
                                    tell(&reader_id, crate::talk::State::Answers, false);
                                }
                                if state != l.state {
                                    (l.state, l.since) = (state, Some(Instant::now()));
                                    if matches!(state, Some(State::Idle | State::Failed)) {
                                        l.rested = l.since;
                                    }
                                }
                                if worked && std::mem::take(&mut l.sent) {
                                    l.touched = false;
                                }
                                // The last words of one that makes room for another are not waited for.
                                page(&l).filter(|_| !l.changing)
                            };
                            if let Some(waits) = waits {
                                waiting.set(&reader_id, waits);
                            }
                            // A page answers this itself. Where nobody looks nobody would, and Claude
                            // would never say what it does.
                            if scanner.asked() && (hidden || tx.is_none()) {
                                if let Some(inner) = inner.upgrade() {
                                    let _ = PtyManager { inner }.write(&reader_id, crate::status::UNDERSTOOD);
                                }
                            }
                            if begins && buf[..n].windows(4).any(|w| w == b"\x1b[6n") {
                                begins = false;
                                // The page answers it, but not when it finds the question in the history.
                                if hidden || tx.is_none() {
                                    if let Some(inner) = inner.upgrade() {
                                        let _ = PtyManager { inner }.write(&reader_id, b"\x1b[1;1R");
                                    }
                                }
                            }
                            if stirs {
                                asks.stir();
                            }
                            // Outside the lock: this may wait. It fails when the page is gone,
                            // and the next page finds these bytes in the history.
                            if let Some((tx, flow)) = tx {
                                flow.queue(n);
                                let _ = tx.send(buf[..n].to_vec());
                            }
                        }
                    }
                }
                waiting.set(&reader_id, false);
                let ended = reap(&mut leader, &reaped);
                let mut l = lock(&line);
                l.waits = false;
                l.ended = Some(ended.clone());
                let again = plain.filter(|_| !l.changing && refused_tools(&ended, &l.history.replay()));
                if let (Some(plain), Some(inner)) = (again, terminals.upgrade()) {
                    l.changing = true;
                    drop(l);
                    // Not here: whoever hands the terminals over waits for this thread.
                    std::thread::spawn(move || PtyManager { inner }.start_plain(&reader_id, plain, &line));
                    return;
                }
                let over = !l.changing;
                if over {
                    l.close(ended);
                }
                drop(l);
                if let Some(inner) = terminals.upgrade().filter(|_| over) {
                    inner.doors.end(&reader_id);
                }
                if let Some((env, entries)) = signs_in {
                    // Not here: it takes seconds, and whoever hands the terminals over waits for this thread.
                    std::thread::spawn(move || profiles::sign_in_over(&env, || signing_in(&entries, &env)));
                }
            })
            .map_err(|e| format!("reader thread failed: {e}"))?;
        if let Some(entry) = lock(&self.inner.entries).get_mut(id) {
            entry.reader = Some(handle);
        }
        Ok(())
    }

    /// Sender: queue to page, in batches, never more than the page has room for. `had` asks for
    /// everything shown so far first, for a terminal of that size, and for its description.
    fn feed_page(&self, id: &str, line: &Arc<Mutex<Line>>, on_event: OnEvent, had: Option<(u16, u16, String)>) -> Result<Page, String> {
        let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(QUEUE_CHUNKS);
        let flow = Arc::new(Flow::default());
        let first = {
            // One lock for both: no byte is in the replay and in the queue, or in neither.
            let mut l = lock(line);
            // A new page has heard nothing yet.
            l.told = None;
            let first = had.map(|(cols, rows, note)| (l.history.replay(), cols, rows, note));
            let ended = l.ended.clone().filter(|_| !l.changing);
            let out = (ended.is_none().then_some(tx), Arc::clone(&flow));
            lock(&flow.state).ended = ended;
            if let Some((_, old)) = l.out.replace(out) {
                old.take_over();
            }
            first
        };

        let page = Page(Arc::clone(&flow));
        let entries = Arc::clone(&self.inner.entries);
        let thread_id = id.to_string();
        std::thread::Builder::new()
            .name(format!("tether-{id}-send"))
            .spawn(move || {
                let engine = base64::engine::general_purpose::STANDARD;
                let send = |bytes: &[u8]| {
                    if flow.admit(bytes.len() as u64) {
                        on_event(PtyEvent::Data {
                            data: engine.encode(bytes),
                        });
                    }
                };
                if let Some((bytes, cols, rows, note)) = first {
                    if flow.admit(bytes.len() as u64) {
                        on_event(PtyEvent::Replay { data: engine.encode(&bytes), cols, rows });
                        // Another program may run in it than when this page saw it last.
                        on_event(PtyEvent::Runs { note, anew: false });
                    }
                }
                let mut open = true;
                while open && !flow.replaced() {
                    let Ok(mut batch) = rx.recv() else { break };
                    let deadline = Instant::now() + BATCH_WAIT;
                    let most = flow.batch();
                    while batch.len() < most {
                        let left = deadline.saturating_duration_since(Instant::now());
                        match rx.recv_timeout(left) {
                            Ok(more) => batch.extend_from_slice(&more),
                            Err(RecvTimeoutError::Timeout) => break,
                            Err(RecvTimeoutError::Disconnected) => {
                                open = false;
                                break;
                            }
                        }
                    }
                    flow.unqueue(batch.len());
                    if let Some(note) = flow.anew() {
                        on_event(PtyEvent::Runs { note, anew: true });
                    }
                    send(&batch);
                }
                // The program did not end; another page or another Tether has it now.
                if flow.replaced() {
                    if flow.taken() {
                        on_event(PtyEvent::Taken);
                    }
                    return;
                }
                let ended = flow.ended().unwrap_or_default();
                // An exit code alone cannot tell a crash from an error exit.
                if let Some(sig) = &ended.signal {
                    send(format!("\r\n\x1b[2mkilled by signal: {sig}\x1b[0m\r\n").as_bytes());
                }
                // Drop the entry outside the lock so closing the master never blocks others.
                let removed = lock(&entries).remove(&thread_id);
                if let Some(e) = removed {
                    e.master.over();
                }
                on_event(PtyEvent::Exit { code: ended.code });
            })
            .map(|_| page)
            .map_err(|e| format!("sender thread failed: {e}"))
    }

    /// Shows a running terminal in a page: everything it has shown, then what comes next.
    /// A page that had it before gets nothing more.
    pub fn attach(&self, id: &str, on_event: OnEvent) -> Result<(), String> {
        if is_far(id) {
            return self.far()?.attach(id, on_event);
        }
        self.attach_page(id, on_event).map(drop)?;
        lock(&self.inner.others).remove(id);
        Ok(())
    }

    /// Another machine opened this terminal here.
    pub fn is_of_another(&self, id: &str) {
        lock(&self.inner.others).insert(id.to_string());
    }

    pub fn attach_page(&self, id: &str, on_event: OnEvent) -> Result<Page, String> {
        // Held to the end: its program may be exchanged, and the page belongs to the new one then.
        let map = lock(&self.inner.entries);
        let Some(e) = map.get(id) else {
            // Whoever shows it from another machine asks again, instead of giving it up.
            let moving = self.inner.moving.load(Ordering::SeqCst) || self.expected(id);
            return Err(if moving { "Tether is starting again there.".into() } else { format!("no such pty: {id}") });
        };
        self.feed_page(id, &e.line, on_event, Some((e.cols, e.rows, e.note.clone())))
    }

    /// One page is gone, unless another took its place already. The program runs on.
    pub fn leave(&self, id: &str, page: &Page) {
        let map = lock(&self.inner.entries);
        let Some(e) = map.get(id) else { return };
        let mut l = lock(&e.line);
        // Said before the queue closes: whoever empties that would take it for the end of the program, and
        // nobody would find the terminal again.
        page.0.replace();
        if l.out.as_ref().is_some_and(|(_, flow)| Arc::ptr_eq(flow, &page.0)) {
            l.out = None;
        }
    }

    /// The page is gone. Its programs run on, and the next page can attach to them. An open
    /// that is still under way belongs to nobody and is not kept.
    pub fn detach_all(&self) {
        if let Some(far) = self.inner.far.get() {
            far.detach_all();
        }
        let entries = lock(&self.inner.entries);
        self.inner.epoch.fetch_add(1, Ordering::SeqCst);
        for e in entries.values() {
            if let Some((_, flow)) = lock(&e.line).out.take() {
                flow.replace();
            }
        }
    }

    /// Every terminal, oldest first, also one whose program ended while no page was there.
    pub fn list(&self) -> Vec<PtyInfo> {
        let mut all = self.list_here();
        all.extend(self.inner.far.get().map(FarTerms::list).unwrap_or_default());
        all
    }

    /// Those whose program is on this machine, whoever shows them.
    /// As `list_here`; None while the terminals are on their way to another Tether, and the
    /// list says nothing.
    pub fn list_settled(&self) -> Option<Vec<PtyInfo>> {
        let all = self.list_here();
        // After the list: the flag goes up before the first one leaves.
        (!self.inner.moving.load(Ordering::SeqCst)).then_some(all)
    }

    pub fn list_here(&self) -> Vec<PtyInfo> {
        let mut all: Vec<PtyInfo> = lock(&self.inner.entries)
            .iter()
            .map(|(id, e)| PtyInfo { id: id.clone(), note: e.note.clone(), shown: lock(&e.line).out.is_some(), pid: e.pid })
            .collect();
        all.sort_by_key(|i| number(&i.id));
        all
    }

    /// The description of a terminal of this machine.
    pub fn note(&self, id: &str) -> Option<String> {
        lock(&self.inner.entries).get(id).map(|e| e.note.clone())
    }

    /// Claude has refused what Tether loads into it, under the account of this tab.
    pub fn refuses_mod(&self, note: &str) -> bool {
        let n: serde_json::Value = serde_json::from_str(note).unwrap_or_default();
        lock(&self.inner.refused).contains(&n["spec"]["envConfigDir"].as_str().map(String::from))
    }

    /// What runs on `machine` under Tether.
    pub fn running_on(&self, machine: &str) -> Result<Vec<PtyInfo>, String> {
        peer::ask(machine, "pty_list", serde_json::json!({})).unwrap_or_else(|| Ok(self.list_here()))
    }

    /// Ends a program on `machine`, by its id there.
    pub fn kill_on(&self, machine: &str, id: &str) -> Result<(), String> {
        peer::ask(machine, "pty_kill", serde_json::json!({ "id": id })).unwrap_or_else(|| self.kill(id))
    }

    /// An id here for a terminal that runs on a paired machine; `attach` then shows it.
    pub fn adopt_far(&self, machine: &str, id: &str, note: String) -> Result<String, String> {
        let peer = peer::id_of(machine).ok_or("not a paired machine")??;
        Ok(self.far()?.adopt(peer, id, note))
    }

    /// The tab is closed and the program is not: another device shows it.
    pub fn let_go(&self, id: &str) {
        if let (true, Ok(far)) = (is_far(id), self.far()) {
            far.let_go(id);
        }
    }

    /// Forgets the terminals on a machine that is no longer paired.
    pub fn forget_machine(&self, peer: iroh::EndpointId) {
        if let Some(far) = self.inner.far.get() {
            far.forget_peer(peer);
        }
    }

    pub fn set_note(&self, id: &str, note: String) {
        if let (true, Ok(far)) = (is_far(id), self.far()) {
            return far.set_note(id, note);
        }
        if let Some(e) = lock(&self.inner.entries).get_mut(id) {
            e.master.note(&note);
            e.note = note;
        }
    }

    #[cfg(unix)]
    /// Lets go of every terminal without ending its program, for another process to take.
    /// The programs live as long as somebody holds the descriptors in the result.
    pub fn hand_over(&self) -> Vec<Handed> {
        // First: a page that is let go asks for its terminal again at once.
        self.inner.moving.store(true, Ordering::SeqCst);
        self.inner.doors.shut();
        // One whose program is being exchanged goes with the new one. No other exchange begins.
        drop(lock(&self.inner.exchange));
        self.detach_all();
        let drained: Vec<(String, Entry)> = lock(&self.inner.entries).drain().collect();
        let mut all: Vec<Handed> = drained
            .into_iter()
            .map(|(id, mut e)| {
                e.stop.now();
                if let Some(reader) = e.reader.take() {
                    let _ = reader.join();
                }
                self.inner.waiting.set(&id, false);
                let l = lock(&e.line);
                Handed {
                    id,
                    pid: e.pid,
                    seat: e.seat,
                    born: e.pid.filter(|_| l.ended.is_none()).and_then(started_at),
                    cols: e.cols,
                    rows: e.rows,
                    note: e.note,
                    waits: l.waits,
                    state: l.state,
                    touched: l.touched,
                    entered: l.entered,
                    key: l.key.clone(),
                    there: l.there,
                    tells: None,
                    ended: l.ended.clone(),
                    history: l.history.replay(),
                    master: Some(e.master),
                }
            })
            .collect();
        all.sort_by_key(|h| number(&h.id));
        all
    }

    /// The id a terminal from another Tether has here: its own, or a new one where that is taken
    /// because the two counted on their own.
    fn free_id(&self, id: String) -> String {
        self.inner.counter.past(&id);
        if !lock(&self.inner.entries).contains_key(&id) {
            return id;
        }
        self.inner.name()
    }

    #[cfg(unix)]
    /// Takes over terminals from `hand_over`, here or in another process, under their old ids.
    /// Older versions all counted from 1. Where two have the same id, the one that another
    /// machine opened keeps it: that machine asks for it by this id, and must not get the other.
    pub fn adopt(&self, mut all: Vec<Handed>) {
        all.sort_by_key(|h| !opened_elsewhere(&h.note));
        for mut h in all {
            h.id = self.free_id(h.id);
            let leader = match (&h.ended, h.pid) {
                (None, Some(pid)) => Some(Leader::Adopted { pid, born: h.born }),
                _ => None,
            };
            let id = h.id.clone();
            if let Err(e) = self.install(h, leader, Shows::Nobody, None, None) {
                eprintln!("terminal {id} could not be taken over: {e}");
            }
        }
        self.inner.moving.store(false, Ordering::SeqCst);
    }

    /// Lets go of every terminal. The programs run on in their holders.
    #[cfg(windows)]
    pub fn leave_all(&self) {
        // First: a page that is let go asks for its terminal again at once.
        self.inner.moving.store(true, Ordering::SeqCst);
        self.inner.doors.shut();
        // One whose program is being exchanged goes with the new one. No other exchange begins.
        drop(lock(&self.inner.exchange));
        self.detach_all();
        let drained: Vec<(String, Entry)> = lock(&self.inner.entries).drain().collect();
        for (_, mut e) in drained {
            e.master.leave(lock(&e.line).touched);
            if let Some(reader) = e.reader.take() {
                let _ = reader.join();
            }
        }
    }

    /// Takes terminals in from their holders, under their old ids. As `adopt`.
    #[cfg(windows)]
    pub fn adopt_held(&self, mut all: Vec<(crate::hold::Held, crate::hold::About)>) {
        all.sort_by_key(|(_, about)| !opened_elsewhere(&about.note));
        for (held, about) in all {
            let (master, program, history) = Tty::back(held, &about);
            let state = Scanner::last(&history);
            let id = self.free_id(about.id);
            let leader = about.ended.is_none().then_some(Leader::Child(program));
            let h = Handed {
                id: id.clone(),
                pid: about.pid,
                seat: about.seat,
                born: None,
                cols: about.cols,
                rows: about.rows,
                note: about.note,
                waits: about.waits,
                state,
                // Not known after a crash, and from a holder of an older Tether: a draft may stand there.
                touched: about.touched.unwrap_or(true),
                entered: None,
                key: None,
                there: None,
                tells: None,
                ended: about.ended,
                history,
                master: Some(master),
            };
            if let Err(e) = self.install(h, leader, Shows::Nobody, None, None) {
                eprintln!("terminal {id} could not be taken over: {e}");
            }
        }
        self.inner.moving.store(false, Ordering::SeqCst);
    }

    fn writer(&self, id: &str) -> Result<SharedWriter, String> {
        lock(&self.inner.entries)
            .get(id)
            .map(|e| Arc::clone(&e.writer))
            .ok_or_else(|| format!("no such pty: {id}"))
    }

    /// Blocks while the program does not read its input.
    pub fn write(&self, id: &str, data: &[u8]) -> Result<(), String> {
        if is_far(id) {
            return self.far()?.write(id, data);
        }
        write_all(&self.writer(id)?, data)
    }

    pub fn resize(&self, id: &str, cols: u16, rows: u16) -> Result<(), String> {
        if is_far(id) {
            return self.far()?.resize(id, cols, rows);
        }
        let mut map = lock(&self.inner.entries);
        let entry = map.get_mut(id).ok_or_else(|| format!("no such pty: {id}"))?;
        let s = size(cols, rows);
        entry.master.resize(s)?;
        (entry.cols, entry.rows) = (s.cols, s.rows);
        Ok(())
    }

    pub fn kill(&self, id: &str) -> Result<(), String> {
        if is_far(id) {
            self.far()?.kill(id);
            return Ok(());
        }
        self.give_up(id);
        self.inner.guard.ends(id);
        let removed = lock(&self.inner.entries).remove(id);
        if let Some(entry) = removed {
            // Somebody wants it to end. Whoever still shows it must not take that for a breakdown,
            // whatever it ends with.
            if let Some((_, flow)) = &lock(&entry.line).out {
                lock(&flow.state).ended = Some(Ended::of(1, Some("Hangup")));
            }
            end(entry);
        }
        Ok(())
    }

    /// Whether the person looks at this terminal now. Only one on another machine wants to know.
    pub fn say_looks(&self, id: &str, on: bool) {
        if let (true, Ok(far)) = (is_far(id), self.far()) {
            far.look(id, on);
        }
    }

    /// The page has written `bytes` of this PTY's output to its terminal, or
    /// dropped them. A PTY that is already gone needs no acknowledgement.
    pub fn ack(&self, id: &str, bytes: u64) {
        if let (true, Ok(far)) = (is_far(id), self.far()) {
            return far.ack(id, bytes);
        }
        if let Some(flow) = self.flow(id) {
            flow.ack(bytes);
        }
    }

    /// Whether little fits on the line to the page that shows it.
    pub fn narrow(&self, id: &str, on: bool) {
        if let Some(flow) = self.flow(id) {
            flow.narrow(on);
        }
    }

    /// Bytes sent to the page and not yet acknowledged.
    pub fn unacked(&self, id: &str) -> Option<u64> {
        self.flow(id).map(|f| f.unacked())
    }

    fn flow(&self, id: &str) -> Option<Arc<Flow>> {
        let line = lock(&self.inner.entries).get(id).map(|e| Arc::clone(&e.line))?;
        let l = lock(&line);
        l.out.as_ref().map(|(_, flow)| Arc::clone(flow))
    }

    /// The pid of the program the tab started (for a remote tab, of ssh).
    pub fn pid(&self, id: &str) -> Option<u32> {
        lock(&self.inner.entries).get(id).and_then(|e| e.pid)
    }

    /// By this a room knows the session in a terminal. It is the pid of its first program, and stays
    /// when that is exchanged for another one that goes on with the conversation.
    pub fn seat(&self, id: &str) -> Option<u32> {
        lock(&self.inner.entries).get(id).and_then(|e| e.seat)
    }

    /// Those of all terminals here. None as in `list_settled`.
    pub fn seats(&self) -> Option<HashMap<String, u32>> {
        let all = lock(&self.inner.entries).iter().filter_map(|(id, e)| Some((id.clone(), e.seat?))).collect();
        (!self.inner.moving.load(Ordering::SeqCst)).then_some(all)
    }

    /// The person looks at this tab: it no longer counts as waiting for them.
    pub fn seen(&self, id: &str) {
        *lock(&self.inner.looked_at) = Some(id.to_string());
        if let (true, Ok(far)) = (is_far(id), self.far()) {
            return far.seen(id);
        }
        if let Some(e) = lock(&self.inner.entries).get(id) {
            lock(&e.line).waits = false;
            e.master.seen();
        }
        self.inner.waiting.set(id, false);
    }

    /// `f` gets the number of tabs that wait for the person each time it changes.
    pub fn on_waiting(&self, f: impl Fn(usize) + Send + Sync + 'static) {
        self.inner.waiting.on_count(f);
    }

    /// The terminals that wait for the person.
    pub fn waiting(&self) -> std::collections::HashSet<String> {
        self.inner.waiting.ids()
    }

    pub fn looked_at(&self) -> Option<String> {
        lock(&self.inner.looked_at).clone()
    }

    /// Puts words in front of a program as if they were pasted, and presses Enter where nothing
    /// but a prompt can take it. False: Enter is the person's. An error while it asks something:
    /// the words would answer that.
    pub fn say(&self, id: &str, words: &str) -> Result<bool, String> {
        // On its own: an Enter that comes with a paste is taken for a part of it.
        self.say_and(id, words, before_enter)
    }

    /// Presses the key that sends what the person has written elsewhere, and that stands at the prompt now.
    #[cfg(test)]
    pub(crate) fn send_for_person(&self, id: &str, words: &str, key: &[u8]) -> Result<(), String> {
        self.send_for(By::Owner, id, words, key)
    }

    /// The guard hears of it before the program can. What did not go is taken back.
    fn send_for(&self, by: By, id: &str, words: &str, key: &[u8]) -> Result<(), String> {
        let line = lock(&self.inner.entries).get(id).map(|e| Arc::clone(&e.line));
        let works = line.is_none_or(|l| lock(&l).for_guard().works != Some(false));
        if !self.inner.guard.wrote(id, by, words, works) {
            return Err("the guard of this session could not be told".into());
        }
        self.write(id, key).inspect_err(|_| self.inner.guard.unsent(id, by, words))
    }

    /// Who began what the sessions here do.
    pub fn guard(&self) -> &crate::guard::Guard {
        &self.inner.guard
    }

    /// What stands on the screen of a terminal, with all that moves it: for a test that failed.
    #[doc(hidden)]
    pub fn screen(&self, id: &str) -> Vec<u8> {
        let line = lock(&self.inner.entries).get(id).map(|e| Arc::clone(&e.line));
        line.map(|l| lock(&l).history.replay()).unwrap_or_default()
    }

    /// Tells a session something without the person: only where nothing stands in the way.
    pub fn nudge(&self, id: &str, words: &str) -> bool {
        self.nudge_for(By::Nobody, id, words)
    }

    /// The same for the person. Of a persona nothing goes this way.
    pub fn nudge_for(&self, by: By, id: &str, words: &str) -> bool {
        self.look_now(id, false);
        self.box_is_empty(id);
        self.put(by, id, &one_line(words), Way::Itself, before_enter) == Ok(true)
    }

    /// Whether a persona can set this session going: its guard stands and answers now. Err: why not, for the persona.
    pub fn guard_of(&self, id: &str) -> Result<(), String> {
        if !self.inner.guard.stands(id) {
            return Err("Tether's guard has not been heard in this session, so nothing is set going there.".into());
        }
        let (exe, place) = self.inner.ask_hook.get().ok_or("Tether cannot look at this session")?;
        crate::guard::is_there(exe, place.as_deref(), Some(id))
    }

    /// Gives a session words of a persona, through Tether's mod. Claude says there from whom they are, and never takes them
    /// for the person's. Nothing goes through the box, and where the mod is not there nothing goes at all. Err: why not.
    pub fn give(&self, id: &str, words: &str) -> Result<(), String> {
        const NOT_TAKEN: &str = "This session did not take the words.";
        const SILENT: &str = "This session has not answered. Look whether it goes on.";
        const NO_REST: &str = "This session is not at rest, or something of the person stands at its prompt.";
        let words = one_line(words);
        let words = words.trim();
        if words.is_empty() || words.starts_with('/') {
            return Err("There is nothing to say, or it is a command. A persona gives none.".into());
        }
        self.guard_of(id)?;
        if !self.inner.doors.live(id) {
            return Err("Tether's part in this session is not there, so a persona cannot write to it.".into());
        }
        self.look_now(id, false);
        self.box_is_empty(id);
        if self.held(id).is_some() {
            return Err(NO_REST.into());
        }
        // Nobody else says something there meanwhile.
        let Some(Some(turn)) = self.turn(id) else { return Err("This session is being told something else.".into()) };
        let at = self.inner.guard.gives(id, words)?;
        // The last look comes after the mark, so no turn can begin before the one and be missed by the other.
        let safe = self.look_now(id, true).is_some();
        let theirs = { let l = lock(&turn.line); l.touched || l.typed != turn.typed };
        if !self.sees(id, safe, theirs, false).is_some_and(|s| may(Way::Itself, Step::Put, &s).is_ok()) {
            self.inner.guard.not_given(id, at, NO_REST);
            return Err(NO_REST.into());
        }
        let said = self.inner.doors.order(id, serde_json::json!({ "do": "give", "text": words, "n": at }), Duration::from_secs(3));
        match said {
            Some(v) if v["given"] == true => Ok(()),
            // An older mod, which knows no such order.
            Some(_) => {
                self.inner.guard.not_given(id, at, NOT_TAKEN);
                Err(NOT_TAKEN.into())
            }
            None => {
                self.inner.guard.not_given(id, at, SILENT);
                Err(SILENT.into())
            }
        }
    }

    /// Turns that a persona set going need a sign of the guard.
    pub(crate) fn look_for_signs(&self) {
        for id in self.inner.guard.waits() {
            let line = lock(&self.inner.entries).get(&id).map(|e| Arc::clone(&e.line));
            let Some(works) = line.as_ref().map(|l| lock(l).for_guard().works) else { continue };
            self.inner.guard.no_sign(&id, works, crate::shelf::now(), || {
                // In a dialog, and with a draft at the prompt, Escape means something else.
                let safe = line.is_some_and(|l| {
                    let l = lock(&l);
                    l.menu.shut() && !l.touched && !l.saying
                });
                safe && self.escape(&id).is_ok()
            });
        }
    }

    /// Takes words out of a box that Tether put there and Claude refused. Only where the mod reads the box, and only when
    /// exactly those stand in it and the person has pressed no key since. Anything else stays for the person.
    pub(crate) fn take_back(&self) {
        let now = crate::shelf::now();
        // Refused words of the mod never stand there, and those of the person do. Only a look into the box tells.
        let looks = |l: &Line| l.touched && !l.saying && l.ours.is_none() && (PUT_BACK..TAKES).contains(&now.saturating_sub(l.refused));
        let unsure: Vec<_> = lock(&self.inner.entries).iter().filter(|(_, e)| looks(&lock(&e.line))).map(|(id, _)| id.clone()).collect();
        for id in unsure.iter().filter(|id| self.inner.doors.live(id)) {
            self.box_is_empty(id);
        }
        let due = |l: &Line| l.touched && !l.saying && l.ours.as_ref().is_some_and(|o| o.typed == l.typed && o.back.is_some_and(|b| (PUT_BACK..TAKES).contains(&now.saturating_sub(b))));
        let all: Vec<_> = lock(&self.inner.entries).iter().filter(|(_, e)| due(&lock(&e.line))).map(|(id, _)| id.clone()).collect();
        for id in all.iter().filter(|id| self.inner.doors.live(id)) {
            let Some(Some(turn)) = self.turn(id) else { continue };
            let Some(o) = lock(&turn.line).ours.clone().filter(|o| o.typed == turn.typed) else { continue };
            self.look_now(id, false);
            if !self.may_clear(id) {
                continue;
            }
            let said = self.inner.doors.order(id, serde_json::json!({ "do": "take", "text": o.words }), Duration::from_millis(1500));
            // Also when an earlier try has taken them.
            if said.is_some_and(|v| v["taken"] == true || v["empty"] == true) {
                self.empties(id, &turn);
            }
        }
    }

    /// Whose words stand in the box that the person did not write. None: nobody's, or they are just being taken out.
    pub(crate) fn theirs(&self, id: &str) -> Option<String> {
        let line = lock(&self.inner.entries).get(id).map(|e| Arc::clone(&e.line))?;
        let l = lock(&line);
        let o = l.ours.as_ref().filter(|_| l.touched)?;
        let takes = o.typed == l.typed && self.inner.doors.live(id);
        let back = o.back.filter(|b| !takes || crate::shelf::now().saturating_sub(*b) >= TAKES)?;
        (back > 0).then(|| "Tether".into())
    }

    /// What keeps `nudge` from telling this session something.
    pub fn held(&self, id: &str) -> Option<Held> {
        let line = lock(&self.inner.entries).get(id).map(|e| Arc::clone(&e.line))?;
        // One that rests is not looked at all the while.
        let rests = lock(&line).at_prompt();
        let safe = rests && self.look_now(id, true).is_some();
        let sees = self.sees(id, safe, false, false)?;
        let l = lock(&line);
        match (l.turn(), may(Way::Itself, Step::Put, &sees)) {
            (Some(Doing::Asks), _) => Some(Held::Asks),
            (Some(Doing::Rests | Doing::Failed), Err(No::Menu)) => Some(Held::Works),
            (Some(Doing::Rests | Doing::Failed), _) if l.touched || l.menu == Menu::Open => Some(Held::Typed),
            (Some(Doing::Rests | Doing::Failed), may) => may.err().map(|_| Held::Works),
            _ => Some(Held::Works),
        }
    }

    /// Whether something runs beside its prompt, for who shows it. None: not known. A key goes by `gate`.
    pub fn beside(&self, id: &str) -> Option<bool> {
        let line = lock(&self.inner.entries).get(id).map(|e| Arc::clone(&e.line))?;
        // One that rests is not looked at all the while.
        if matches!(lock(&line).state, Some(State::Idle | State::Failed)) {
            self.look_now(id, false);
        }
        let beside = lock(&line).stand.beside;
        beside
    }

    /// See `gate::may`. `typed`: something of the person may stand in its box.
    fn sees(&self, id: &str, safe: bool, typed: bool, was: bool) -> Option<Sees> {
        let (line, claude) = lock(&self.inner.entries).get(id).map(|e| (Arc::clone(&e.line), claude_title(&e.note).is_some()))?;
        let l = lock(&line);
        Some(l.sees(claude, safe, typed, was))
    }

    /// Presses a key for the page of a session, or puts words there, if that may be now. `safe`: these keys send, or there is
    /// a key that will. `says`: what goes with it as the person's own words.
    ///
    /// The last look is the first line here, and the bytes go at its end, with nothing in between that waits. That counts
    /// most for a digit: a dialog takes one from about 100 ms after it has come up (measured with the real Claude Code).
    /// `the_look_before_a_digit_is_young` says how long it takes.
    pub(crate) fn press(&self, id: &str, turn: &Turn, way: Way, step: Step, keys: &[u8], safe: bool, says: Option<(By, &str)>) -> Result<(), No> {
        self.look_now(id, true);
        let typed = lock(&turn.line).typed != turn.typed;
        may(way, step, &self.sees(id, safe, typed, true).ok_or(No::Ended)?)?;
        match says {
            Some((by, words)) => self.send_for(by, id, words, keys),
            None => self.write(id, keys),
        }.map_err(|_| No::Ended)
    }

    /// It is at its prompt, asks nothing, and nothing runs beside it. For what is no key and still must not come in between.
    pub(crate) fn rests(&self, id: &str) -> Result<(), No> {
        self.look_now(id, true);
        may(Way::Mode, Step::Go, &self.sees(id, false, false, true).ok_or(No::Ended)?).map(|_| ())
    }

    /// What runs beside its prompt, looked at now, for whoever wants to press a key that a question could take.
    pub fn gate(&self, id: &str) -> Beside {
        self.look_now(id, false);
        let line = lock(&self.inner.entries).get(id).map(|e| Arc::clone(&e.line));
        line.map_or(Beside::Unknown, |l| lock(&l).gate)
    }

    /// The Claude sessions here whose terminal does not tell what they do, or whether their box is empty.
    /// None as in `list_settled`.
    pub(crate) fn unclear(&self) -> Option<Vec<String>> {
        let all = lock(&self.inner.entries).iter().filter(|(_, e)| claude_title(&e.note).is_some() && lock(&e.line).unclear()).map(|(id, _)| id.clone()).collect();
        (!self.inner.moving.load(Ordering::SeqCst)).then_some(all)
    }

    /// The same for one of them, for who shows it: not only when `standing::watch` comes by.
    pub(crate) fn look_if_unclear(&self, id: &str) {
        let line = lock(&self.inner.entries).get(id).map(|e| Arc::clone(&e.line));
        if line.is_some_and(|l| lock(&l).unclear()) {
            self.look_now(id, false);
        }
    }

    /// Finds out what a session does, from all who say something about it. `keys`: returns the key that
    /// sends what stands in its box and never answers a question.
    pub(crate) fn look_now(&self, id: &str, keys: bool) -> Option<Vec<u8>> {
        let (line, pid) = lock(&self.inner.entries).get(id).filter(|e| claude_title(&e.note).is_some()).map(|e| (Arc::clone(&e.line), e.pid))?;
        let place = {
            let mut all = lock(&self.inner.places);
            all.retain(|id, _| lock(&self.inner.entries).contains_key(id));
            Arc::clone(all.entry(id.into()).or_default())
        };
        let (typed, said, began) = { let l = lock(&line); (l.typed, l.said, l.began) };
        let mut seen = lock(&place).look(pid, keys);
        let mut l = lock(&line);
        // It has said something meanwhile: that is newer than what was read.
        if l.said == said {
            (seen.says.own, seen.says.own_at, seen.says.began) = (l.state, said, began);
            let now = crate::shelf::now();
            l.becomes(crate::standing::stand(&seen.says, now));
            l.gate = crate::standing::beside(&seen.says, now);
            l.wrote = crate::standing::wrote(&seen.says);
            let status = seen.says.status.as_deref();
            let now = (pid, crate::talk::state_of(l.turn(), status), status == Some("shell") || l.stand.beside == Some(true));
            // Under the lock, so that two looks cannot tell it in the wrong order.
            if let Some(tell) = self.inner.on_doing.get().filter(|_| l.told != Some(now)) {
                l.told = Some(now);
                tell(id, now.1, now.2);
            }
        }
        let (waits, began, rests) = (seen.says.status.as_deref() == Some("waiting"), l.began, l.at_prompt());
        let own = l.state == Some(State::Idle);
        l.menu = l.menu.seen(seen.paper, waits, |from| rests && (seen.turned.is_some_and(|t| t > from) || (own && began > from)), crate::shelf::now());
        if l.touched && l.menu != Menu::Open && l.typed == typed && crate::standing::arrived(l.entered, &seen.says.end) {
            (l.touched, l.sent, l.entered) = (false, false, None);
        }
        if let Some(at) = seen.says.end.refused.filter(|at| *at > l.refused) {
            l.is_refused(at);
        }
        let now = crate::shelf::now();
        // It has arrived, or something else became of it.
        if l.ours.as_ref().is_some_and(|o| if o.back.is_some() { !l.touched && crate::standing::arrived(o.back, &seen.says.end) } else { now.saturating_sub(o.at) > FOLLOWS || (seen.says.end.refused.is_none() && crate::standing::arrived(Some(o.at), &seen.says.end)) }) {
            l.ours = None;
        }
        // Over ssh there is no file of it here, and the start has said it.
        seen.key.or_else(|| l.key.clone().filter(|_| keys))
    }

    /// Whether the box of this session is empty, from the one who sees it: the ear that a session has that
    /// is shown as a page. It clears what was only guessed from the keys.
    fn box_is_empty(&self, id: &str) -> bool {
        match self.turn(id) {
            Some(Some(turn)) => self.empties(id, &turn),
            _ => false,
        }
    }

    /// The same for whoever has the turn there, so nobody else puts words into the box meanwhile.
    pub(crate) fn empties(&self, id: &str, turn: &Turn) -> bool {
        let line = &turn.line;
        let ready = |l: &Line| l.menu.shut() && l.at_prompt() && crate::shelf::now().saturating_sub(l.refused) >= PUT_BACK;
        let before = {
            let l = lock(line);
            if !l.touched || !ready(&l) {
                return !l.touched;
            }
            (l.typed, l.refused)
        };
        if !self.inner.doors.live(id) {
            return !lock(line).touched;
        }
        let said = self.inner.doors.order(id, serde_json::json!({ "do": "read" }), Duration::from_millis(1500));
        let empty = said.is_some_and(|v| v["text"].as_str() == Some(""));
        self.look_now(id, false);
        let mut l = lock(line);
        if empty && ready(&l) && (l.typed, l.refused) == before {
            (l.touched, l.sent, l.entered) = (false, false, None);
            l.ours = None;
        }
        !l.touched
    }

    /// Waits until Claude has put back what it refused last.
    pub(crate) fn put_back(&self, id: &str) {
        self.look_now(id, false);
        let since = lock(&self.inner.entries).get(id).map(|e| {
            let l = lock(&e.line);
            crate::shelf::now().saturating_sub(l.refused).min(l.rested.map_or(PUT_BACK, |r| r.elapsed().as_millis() as u64))
        });
        std::thread::sleep(Duration::from_millis(PUT_BACK.saturating_sub(since.unwrap_or(PUT_BACK))));
    }

    /// What keeps news of others from this session. A question at the end of its answer does too: once
    /// the session works again, nobody could answer that any more.
    pub fn held_from_news(&self, id: &str) -> Option<Held> {
        let held = self.held(id);
        if held.is_some() {
            return held;
        }
        if self.inner.asks.written_in(id).is_some() {
            return Some(Held::Asks);
        }
        // It has only just come to rest, and nobody has looked yet whether it asks something.
        let line = lock(&self.inner.entries).get(id).map(|e| Arc::clone(&e.line))?;
        let l = lock(&line);
        let new = l.turn() == Some(Doing::Rests) && l.since.is_some_and(|at| at.elapsed() < crate::written::LOOKED);
        new.then_some(Held::Works)
    }

    /// As `nudge`, for what can wait until the person has answered.
    pub fn nudge_news(&self, id: &str, words: &str) -> bool {
        self.held_from_news(id).is_none() && self.nudge(id, words)
    }

    /// Its session may be ended and opened again without a loss: it does not work, nothing was typed, and
    /// nothing of it runs in the background, unless that may end (`beside`).
    pub fn leavable(&self, id: &str, beside: bool) -> bool {
        self.look_now(id, false);
        let Some(line) = lock(&self.inner.entries).get(id).map(|e| Arc::clone(&e.line)) else { return false };
        let l = lock(&line);
        l.leavable(beside)
    }

    /// Whether its terminal itself says what it does. Without that nobody can end it without a risk.
    pub fn tells(&self, id: &str) -> bool {
        let line = lock(&self.inner.entries).get(id).map(|e| Arc::clone(&e.line));
        line.is_some_and(|l| lock(&l).state.is_some())
    }

    /// `f` hears what a session here does, each time that is something else: from all who say something about it.
    pub fn on_doing(&self, f: impl Fn(&str, crate::talk::State, bool) + Send + Sync + 'static) {
        let _ = self.inner.on_doing.set(Box::new(f));
    }

    /// Every session over ssh, as this side knows it.
    pub(crate) fn over_ssh(&self) -> Vec<crate::over_ssh::Tab> {
        lock(&self.inner.entries).iter().filter_map(|(id, e)| {
            let (machine, dir) = crate::over_ssh::place(&e.note)?;
            let l = lock(&e.line);
            Some(crate::over_ssh::Tab { id: id.clone(), machine, dir, pid: l.there, doing: l.turn(), since: l.since, key: l.key.is_some(), told: l.tells.is_none() })
        }).collect()
    }

    /// Whether a turn runs there, see `standing`. None: not known yet, or it is not on this machine.
    pub fn doing(&self, id: &str) -> Option<Doing> {
        let line = lock(&self.inner.entries).get(id).map(|e| Arc::clone(&e.line))?;
        let l = lock(&line);
        l.turn()
    }

    /// What changes with every turn of its session, also with one that nobody saw: when it came to rest last, and
    /// what Claude's own files say, for on Windows the terminal says nothing. They may change without a turn too.
    pub(crate) fn rested(&self, id: &str) -> Option<(Option<Instant>, u64)> {
        let line = lock(&self.inner.entries).get(id).map(|e| Arc::clone(&e.line))?;
        let l = lock(&line);
        Some((l.rested, l.wrote))
    }

    /// The code it ended with. None: it runs, or a signal ended it.
    pub(crate) fn ended_with(&self, id: &str) -> Option<i32> {
        let line = lock(&self.inner.entries).get(id).map(|e| Arc::clone(&e.line))?;
        let l = lock(&line);
        l.ended.as_ref()?.code
    }

    /// The session itself has just made a step, so a turn runs. `standing` hears of it here, where no file says it.
    pub(crate) fn steps(&self, id: &str) {
        if let Some(e) = lock(&self.inner.entries).get(id) {
            // The word of it takes a moment, and must not come after the end of the same turn.
            let mut line = lock(&e.line);
            line.began = line.began.max(crate::shelf::now().saturating_sub(1500));
        }
    }

    /// It counts as waiting for the person until they look at it.
    pub fn wants_you(&self, id: &str) {
        if let Some(e) = lock(&self.inner.entries).get(id) {
            lock(&e.line).waits = true;
        }
        self.inner.waiting.set(id, true);
    }

    /// As `nudge`, once the person has said that nothing stands at the prompt.
    pub fn nudge_empty(&self, id: &str, words: &str) -> bool {
        if self.held(id) == Some(Held::Typed) {
            if let Some(e) = lock(&self.inner.entries).get(id) {
                let mut l = lock(&e.line);
                (l.touched, l.sent, l.entered) = (false, false, None);
            }
        }
        self.nudge(id, words)
    }

    /// The person typed this here.
    pub fn typed(&self, id: &str, bytes: &[u8]) {
        self.typed_by(id, bytes, true);
    }

    /// The same on a paired machine. To the guard an Enter from there is nobody's, see `talk::send`.
    pub(crate) fn typed_afar(&self, id: &str, bytes: &[u8]) {
        self.typed_by(id, bytes, false);
    }

    fn typed_by(&self, id: &str, bytes: &[u8], here: bool) {
        let keys = keys(bytes);
        if keys.is_empty() {
            return;
        }
        if let Some(e) = lock(&self.inner.entries).get(id) {
            let mut l = lock(&e.line);
            if l.state == Some(State::Asks) {
                // An answer to what it asks: at the prompt stands what stood there before.
                return;
            }
            let enter = keys.ends_with(b"\r") && !keys.ends_with(b"\x1b\r");
            if l.sends.as_ref().is_none_or(|(at, _)| at.elapsed() > KEYS_KNOWN) {
                l.sends = Some((Instant::now(), crate::talk::keys::sends(&config_of(&e.note))));
            }
            let sends = &l.sends.as_ref().unwrap().1;
            // What stood there was sent by the Enter before, unless something says that it stands there.
            let (first, stood) = l.begun.clone().unwrap_or((Vec::new(), l.touched && l.entered.is_none()));
            let all = [first, keys.clone()].concat();
            let (sent, more) = enters(&all, sends);
            let begun = sends.iter().any(|(k, _)| k.len() > all.len() && k.starts_with(&all));
            let bare = !more && !stood;
            l.begun = begun.then_some((all, stood));
            // Enter while it works sends what stands there only later, or not at all.
            l.sent = l.at_prompt() && enter;
            l.touched = true;
            l.typed += 1;
            l.entered = enter.then(crate::shelf::now);
            let works = l.for_guard().works != Some(false);
            for now in sent.into_iter().filter(|_| here) {
                self.inner.guard.entered(id, works, if now { Key::Now } else if bare { Key::Bare } else { Key::Sends });
            }
        }
    }

    /// None: there is no such terminal here. The inner one: something else is being said there.
    pub fn turn(&self, id: &str) -> Option<Option<Turn>> {
        let line = lock(&self.inner.entries).get(id).map(|e| Arc::clone(&e.line))?;
        let typed = {
            let mut l = lock(&line);
            if l.ended.is_some() {
                return None;
            }
            if l.changing || std::mem::replace(&mut l.saying, true) {
                return Some(None);
            }
            l.typed
        };
        Some(Some(Turn { _saying: Saying(Arc::clone(&line)), line, typed }))
    }

    fn say_and(&self, id: &str, words: &str, pause: impl FnOnce()) -> Result<bool, String> {
        self.put(By::Owner, id, &one_line(words), Way::Said, pause)
    }

    /// Like `say`, for a message that was written elsewhere: its lines stay lines, and it goes to an
    /// empty prompt or nowhere. False: it stands there now, and nothing has sent it.
    pub fn hand(&self, id: &str, words: &str) -> Result<bool, String> {
        self.put(By::Owner, id, pasteable(words).trim_end(), Way::Itself, before_enter)
    }

    /// Puts words at its prompt for the person to read and send. An error says why not: then nothing was written.
    pub fn lay(&self, id: &str, words: &str) -> Result<(), String> {
        self.put(By::Owner, id, pasteable(words).trim_end(), Way::Stands, || {}).map(drop)
    }

    /// Takes away what stands at its prompt. False: not now.
    pub fn clear(&self, id: &str) -> bool {
        self.look_now(id, false);
        self.may_clear(id) && self.write(id, b"\x15").is_ok()
    }

    fn may_clear(&self, id: &str) -> bool {
        self.sees(id, false, true, false).is_some_and(|s| may(Way::Clear, Step::Go, &s).is_ok())
    }

    /// Presses Escape in a program that works. An error when it does not: there Escape means something else.
    pub fn escape(&self, id: &str) -> Result<(), String> {
        if self.doing(id) != Some(Doing::Works) {
            return Err(No::Rests.words().into());
        }
        may(Way::Stop, Step::Go, &self.sees(id, false, false, false).ok_or("this session has ended")?).map_err(No::words)?;
        self.write(id, b"\x1b")
    }

    /// `by`: whose words these are. Twice it is looked at what may be done there: before the words, and before the key.
    fn put(&self, by: By, id: &str, words: &str, way: Way, pause: impl FnOnce()) -> Result<bool, String> {
        if words.is_empty() {
            return Err("nothing was said".into());
        }
        if by == By::Persona {
            return Err("words of a persona do not go into the box".into());
        }
        const GONE: &str = "this session has ended";
        let line = lock(&self.inner.entries).get(id).map(|e| Arc::clone(&e.line)).ok_or(GONE)?;
        let safe = self.look_now(id, true).is_some();
        let (typed, touched) = { let l = lock(&line); (l.typed, l.touched) };
        let sees = self.sees(id, safe, touched, false).ok_or(GONE)?;
        may(way, Step::Put, &sees).map_err(No::words)?;
        let was = matches!(sees.turn, Some(Doing::Rests | Doing::Failed));
        if std::mem::replace(&mut lock(&line).saying, true) {
            return Err("this session is being told something else".into());
        }
        let _saying = Saying(Arc::clone(&line));
        let ours = |back: Option<u64>| (by != By::Owner).then(|| Ours { words: words.into(), typed, at: crate::shelf::now(), back });
        if let Err(e) = self.write(id, format!("\x1b[200~{words}\x1b[201~").as_bytes()) {
            let mut l = lock(&line);
            (l.touched, l.ours) = (true, ours(Some(crate::shelf::now())));
            return Err(e);
        }
        pause();
        // Anything may have come up while the words went in.
        let safe = self.look_now(id, true);
        let theirs = { let l = lock(&line); l.touched || l.typed != typed };
        let key = match self.sees(id, safe.is_some(), theirs, was).map(|s| may(way, Step::Go, &s)) {
            Some(Ok(Press::Enter)) => Some(b"\r".to_vec()),
            Some(Ok(Press::Safe)) => safe,
            _ => None,
        };
        {
            let mut l = lock(&line);
            // The words stand there now. With the key they are gone once it works, and not before; without it, that is
            // the person's.
            let now = crate::shelf::now();
            (l.touched, l.sent, l.entered) = (true, key.is_some(), key.as_ref().map(|_| now));
            l.ours = ours(key.is_none().then_some(now)).map(|o| Ours { at: now, ..o });
        }
        let Some(key) = key else { return Ok(false) };
        self.send_for(by, id, words, &key).inspect_err(|_| {
            let mut l = lock(&line);
            (l.sent, l.entered) = (false, None);
            if let Some(o) = &mut l.ours {
                o.back = Some(crate::shelf::now());
            }
        })?;
        Ok(true)
    }

    /// Sessions started from now on also ask through `exe --ask`, which looks in `place`.
    pub fn ask_through(&self, exe: String, place: Option<&str>) {
        let _ = self.inner.ask_hook.set((exe, place.map(String::from)));
        self.inner.guard.begin(&crate::ask::door(place));
        let terminals = Arc::downgrade(&self.inner);
        let guard = Arc::downgrade(&self.inner);
        self.inner.doors.on_given(move |tab, given| {
            if let (Some(inner), Some(why)) = (guard.upgrade(), &given.why) {
                inner.guard.not_given(tab, given.n, why);
            }
        });
        self.inner.asks.on_guard(move |tab, what| {
            let Some(inner) = terminals.upgrade() else { return serde_json::Value::Null };
            let line = tab.and_then(|t| lock(&inner.entries).get(t).map(|e| Arc::clone(&e.line)));
            let rest = line.as_ref().map(|l| lock(l).for_guard()).unwrap_or_default();
            inner.guard.answer(tab, what, rest)
        });
        self.look_after_asks();
    }

    /// The questions learn from here whether their sessions still ask.
    fn look_after_asks(&self) {
        let terminals = Arc::downgrade(&self.inner);
        self.inner.asks.on_look(move |ask| terminals.upgrade().map_or(Default::default(), |inner| PtyManager { inner }.look(ask)));
        let terminals = Arc::downgrade(&self.inner);
        self.inner.asks.on_form(move |tab| {
            if let Some(inner) = terminals.upgrade() {
                PtyManager { inner }.formed(tab);
            }
        });
    }

    /// A form came or went in this terminal. While it is there, no key goes in.
    fn formed(&self, id: &str) {
        let Some(line) = lock(&self.inner.entries).get(id).map(|e| Arc::clone(&e.line)) else { return };
        {
            let mut l = lock(&line);
            let before = l.turn();
            // Asked under this lock: of two that come at once, the last one here is right.
            l.form = self.inner.asks.form_in(id);
            if l.turn() != before {
                l.since = Some(Instant::now());
            }
        }
        self.look_now(id, false);
    }

    /// Whether the session of a question asks its person now, by its terminal and by Claude's own file.
    /// One of them is enough: on Windows the terminal does not say it, and the file comes later.
    fn look(&self, ask: &crate::ask::Ask) -> crate::ask::Look {
        let line = ask.tab.as_ref().and_then(|t| lock(&self.inner.entries).get(t).map(|e| Arc::clone(&e.line)));
        let Some(line) = line else { return Default::default() };
        let (state, left) = {
            let l = lock(&line);
            if l.ended.is_some() {
                return crate::ask::Look { asks: Some(false), left: l.left };
            }
            (l.state, l.left)
        };
        let asks = match state {
            Some(State::Asks) => Some(true),
            None => {
                // Nothing counts there how often it has stopped asking, but the file has a time.
                let its = crate::sessions::asks_person(&ask.session);
                return crate::ask::Look { asks: its.map(|a| a.0), left: its.map_or(0, |a| a.1) };
            }
            Some(_) => crate::sessions::asks_person(&ask.session).map(|a| a.0).or(Some(false)),
        };
        crate::ask::Look { asks, left }
    }

    /// Sessions started from now on have the tools of the room.
    pub fn room_through(&self, server: serde_json::Value) {
        let _ = self.inner.room.set(server.to_string());
    }

    pub fn drive(&self) -> &crate::drive::Drive {
        &self.inner.drive
    }

    pub fn asks(&self) -> &crate::ask::Asks {
        &self.inner.asks
    }

    pub fn shelf(&self) -> &crate::shelf::Shelf {
        &self.inner.shelf
    }

    pub fn news(&self) -> &crate::news::News {
        &self.inner.news
    }

    pub fn lent(&self) -> &crate::lent::Lent {
        &self.inner.lent
    }

    /// The terminals of paired machines that are shown here: their id here, the machine and
    /// their id there. None when that cannot be said now.
    pub fn far_places(&self) -> Option<Vec<(String, String, String)>> {
        self.inner.far.get()?.places()
    }

    /// Tabs whose program is still running.
    /// The terminals on this machine whose program runs, also those no tab here shows.
    pub fn live_here(&self) -> Vec<String> {
        lock(&self.inner.entries).iter().filter(|(_, e)| !*lock(&e.reaped)).map(|(id, _)| id.clone()).collect()
    }

    /// Those of them that end with this Tether, when the ones of other machines go back to the service.
    pub fn live_own(&self) -> Vec<String> {
        let mut all = self.live_here();
        let others = lock(&self.inner.others);
        all.retain(|id| !others.contains(id));
        all
    }

    pub fn live_count(&self) -> usize {
        lock(&self.inner.entries)
            .values()
            .filter(|e| !*lock(&e.reaped))
            .count()
            + self.inner.far.get().map_or(0, |f| f.list().len())
    }

    /// This Tether quits and the programs on paired machines run on.
    pub fn keep_far(&self) {
        if let Some(far) = self.inner.far.get() {
            far.keep();
        }
    }

    /// Its door is a port meanwhile. An ordinary quit leaves neither that nor its key.
    #[cfg(test)]
    fn quits_with_a_port<T>(&self, id: &str, quit: impl FnOnce() -> T) -> T {
        let dir = std::env::temp_dir().join(format!("quits-{}-{}", std::process::id(), "x".repeat(90)));
        let door = self.doors().open(&dir, id).unwrap();
        assert!(std::fs::read_to_string(&door).unwrap().contains("port"));
        let out = quit();
        assert_eq!(std::fs::read_to_string(&door).unwrap(), "{}");
        let _ = std::fs::remove_dir_all(&dir);
        out
    }

    /// Claude's own file for this one, which says that nothing runs.
    #[cfg(test)]
    pub(crate) fn quiet_file(&self, id: &str, dir: &Path) {
        let file = dir.join("sessions").join(format!("{id}.json"));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, serde_json::json!({ "sessionId": "0b0f6c1e-7a52-4d0e-9a51-3f0a8f0e1c16", "cwd": "/", "status": "idle", "statusUpdatedAt": crate::shelf::now() }).to_string()).unwrap();
        lock(&self.inner.places).insert(id.into(), Arc::new(Mutex::new(crate::standing::Place::at(self.pid(id), file))));
    }

    #[cfg(test)]
    pub(crate) fn rests_long(&self, id: &str) {
        lock(&lock(&self.inner.entries)[id].line).since = None;
    }

    /// A small program in place of Claude.
    #[cfg(all(test, unix))]
    pub(crate) fn run_sh(&self, script: &str) -> String {
        let mut cmd = CommandBuilder::new("/bin/sh");
        cmd.args(["-c", script]);
        cmd.env_clear();
        cmd.env("PATH", "/usr/bin:/bin");
        cmd.cwd("/");
        let since = Since::End(self.inner.ends.load(Ordering::SeqCst));
        self.spawn_for(cmd, size(80, 24), String::new(), Shows::Nobody, since).unwrap().0
    }

    /// Ends every tab's program and leaves the terminals that other machines opened here.
    /// Returns whether there are any.
    pub fn kill_own(&self) -> bool {
        let others = lock(&self.inner.others).clone();
        self.inner.kill(|id| !others.contains(id));
        if let Some(far) = self.inner.far.get() {
            far.kill_all();
        }
        !lock(&self.inner.entries).is_empty()
    }

    /// Ends every tab's program, for a page that can no longer show them.
    pub fn kill_all(&self) {
        self.inner.kill(|_| true);
        if let Some(far) = self.inner.far.get() {
            far.kill_all();
        }
    }
}

impl Inner {
    fn kill(&self, which: impl Fn(&str) -> bool) {
        self.epoch.fetch_add(1, Ordering::SeqCst);
        self.ends.fetch_add(1, Ordering::SeqCst);
        let drained: Vec<(String, Entry)> = lock(&self.entries).extract_if(|id, _| which(id)).collect();
        for (id, entry) in drained {
            // Here too: nobody waits for the readers when Tether quits.
            self.doors.end(&id);
            self.guard.ends(&id);
            end(entry);
        }
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.kill(|_| true);
    }
}

#[cfg(feature = "gui")]
pub use commands::*;

/// What the page calls.
#[cfg(feature = "gui")]
mod commands {
    use super::*;

    #[tauri::command]
    pub async fn pty_open(
        state: tauri::State<'_, PtyManager>,
        spec: PtySpec,
        note: String,
        on_event: tauri::ipc::Channel<PtyEvent>,
    ) -> Result<String, String> {
        let mgr = state.inner().clone();
        // The first open may wait for the login shell's environment.
        tokio::task::spawn_blocking(move || {
            mgr.open(
                spec,
                note,
                Box::new(move |e| {
                    let _ = on_event.send(e);
                }),
            )
        })
        .await
        .map_err(|e| e.to_string())?
    }

    /// The terminals that run without a page: after a reload, or from the Tether before this one.
    #[tauri::command]
    pub async fn pty_list(state: tauri::State<'_, PtyManager>) -> Result<Vec<PtyInfo>, String> {
        Ok(state.list())
    }

    #[tauri::command]
    pub async fn pty_attach(
        state: tauri::State<'_, PtyManager>,
        id: String,
        on_event: tauri::ipc::Channel<PtyEvent>,
    ) -> Result<(), String> {
        state.attach(
            &id,
            Box::new(move |e| {
                let _ = on_event.send(e);
            }),
        )
    }

    #[tauri::command]
    pub async fn pty_running(state: tauri::State<'_, PtyManager>, machine: String) -> Result<Vec<PtyInfo>, String> {
        let mgr = state.inner().clone();
        tokio::task::spawn_blocking(move || mgr.running_on(&machine)).await.map_err(|e| e.to_string())?
    }

    #[tauri::command]
    pub async fn pty_live(state: tauri::State<'_, PtyManager>) -> Result<Vec<String>, String> {
        Ok(if crate::app::others_run_on() { state.live_own() } else { state.live_here() })
    }

    #[tauri::command]
    pub async fn pty_kill_on(state: tauri::State<'_, PtyManager>, machine: String, id: String) -> Result<(), String> {
        let mgr = state.inner().clone();
        tokio::task::spawn_blocking(move || mgr.kill_on(&machine, &id)).await.map_err(|e| e.to_string())?
    }

    #[tauri::command]
    pub async fn pty_adopt(state: tauri::State<'_, PtyManager>, machine: String, id: String, note: String) -> Result<String, String> {
        state.adopt_far(&machine, &id, note)
    }

    #[tauri::command]
    pub async fn pty_let_go(state: tauri::State<'_, PtyManager>, id: String) -> Result<(), String> {
        state.let_go(&id);
        Ok(())
    }

    #[tauri::command]
    pub async fn pty_note(state: tauri::State<'_, PtyManager>, id: String, note: String) -> Result<(), String> {
        state.set_note(&id, note);
        Ok(())
    }

    #[tauri::command]
    pub async fn pty_write(
        state: tauri::State<'_, PtyManager>,
        id: String,
        data: String,
        binary: Option<bool>,
    ) -> Result<(), String> {
        let bytes = input_bytes(data, binary.unwrap_or(false));
        state.typed(&id, &bytes);
        if is_far(&id) {
            return state.write(&id, &bytes);
        }
        let writer = state.writer(&id)?;
        // A program that does not read its input blocks the write; that must not
        // hold one of the few async workers every other command needs.
        tokio::task::spawn_blocking(move || write_all(&writer, &bytes))
            .await
            .map_err(|e| e.to_string())?
    }

    #[tauri::command]
    pub async fn pty_resize(
        state: tauri::State<'_, PtyManager>,
        id: String,
        cols: u16,
        rows: u16,
    ) -> Result<(), String> {
        state.resize(&id, cols, rows)
    }

    #[tauri::command]
    pub async fn pty_kill(state: tauri::State<'_, PtyManager>, id: String) -> Result<(), String> {
        state.kill(&id)
    }

    #[tauri::command]
    pub async fn pty_ack(
        state: tauri::State<'_, PtyManager>,
        id: String,
        bytes: u64,
    ) -> Result<(), String> {
        state.ack(&id, bytes);
        Ok(())
    }

    #[tauri::command]
    pub async fn pty_seen(state: tauri::State<'_, PtyManager>, id: String) -> Result<(), String> {
        state.seen(&id);
        Ok(())
    }

    #[tauri::command]
    pub async fn pty_look(state: tauri::State<'_, PtyManager>, id: String, on: bool) -> Result<(), String> {
        state.say_looks(&id, on);
        Ok(())
    }

    /// Puts text a program sent (OSC 52) on the clipboard. WebKit only lets a page
    /// write it during a click or key press, which is not when a program copies.
    #[tauri::command]
    pub async fn clipboard_write(text: String) -> Result<(), String> {
        const MAX: usize = 1024 * 1024;
        if text.len() > MAX {
            return Err("the text is too large".into());
        }
        tokio::task::spawn_blocking(move || {
            let mut cmd = std::process::Command::new(if cfg!(windows) { "clip" } else { "pbcopy" });
            os::quiet(&mut cmd);
            let mut child = cmd
                .env("LC_CTYPE", "UTF-8")
                .stdin(std::process::Stdio::piped())
                .spawn()
                .map_err(|e| format!("clipboard: {e}"))?;
            // `clip` knows UTF-16 by its mark, and takes anything else for an old code page.
            let bytes = if cfg!(windows) { "\u{feff}".encode_utf16().chain(text.encode_utf16()).flat_map(u16::to_le_bytes).collect() } else { text.into_bytes() };
            if let Some(mut stdin) = child.stdin.take() {
                stdin.write_all(&bytes).map_err(|e| format!("clipboard: {e}"))?;
            }
            let status = child.wait().map_err(|e| format!("clipboard: {e}"))?;
            status.success().then_some(()).ok_or_else(|| format!("clipboard: {status}"))
        })
        .await
        .map_err(|e| e.to_string())?
    }

    #[tauri::command]
    pub async fn pty_pid(
        state: tauri::State<'_, PtyManager>,
        id: String,
    ) -> Result<Option<u32>, String> {
        Ok(state.pid(&id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(kind: &str, cwd: &str) -> PtySpec {
        PtySpec {
            machine: "local".into(),
            kind: kind.into(),
            cwd: cwd.into(),
            env_config_dir: None,
            args: None,
            by: None,
            cols: 80,
            rows: 24,
        }
    }

    #[test]
    fn a_missing_folder_stops_claude_but_not_a_shell() {
        let gone = "/nonexistent/tether-test/worktree";
        assert_eq!(
            local_cwd(gone, true),
            Err("the session's folder no longer exists: /nonexistent/tether-test/worktree".to_string())
        );
        assert_eq!(local_cwd(gone, false), Ok(util::home()));
        assert_eq!(local_cwd("", true), Ok(util::home()));
        assert_eq!(local_cwd("/", true), Ok("/".to_string()));
        // A file is not a folder.
        assert!(local_cwd("/etc/hosts", true).is_err());
        // Refused before anything is looked up or started.
        let err = build_command(&spec("claude", gone)).err();
        assert_eq!(err, Some(missing_folder(gone)));
    }

    #[test]
    fn unknown_kind_and_bad_host_are_refused() {
        assert!(build_command(&spec("python", "/")).is_err());
        let mut s = spec("shell", "/");
        s.machine = "-oProxyCommand=touch /tmp/x".into();
        let err = build_command(&s).err().expect("refused");
        assert!(err.starts_with("invalid ssh host"), "{err}");
    }

    #[test]
    fn binary_input_is_one_byte_per_character() {
        // A legacy mouse report at column 200: 32 + 200 = 0xE8.
        let report = "\u{1b}[M \u{e8}!".to_string();
        assert_eq!(input_bytes(report.clone(), true), [0x1b, b'[', b'M', b' ', 0xe8, b'!']);
        assert_eq!(input_bytes(report, false), [0x1b, b'[', b'M', b' ', 0xc3, 0xa8, b'!']);
        assert_eq!(input_bytes("blå".into(), false), "blå".as_bytes());
    }

    #[test]
    fn remote_shell_script() {
        let s = remote_script("devvm", false, "/srv/app", None, &[], None);
        assert_eq!(
            s,
            "cd '/srv/app' 2>/dev/null || cd; COLORTERM=truecolor TERM_PROGRAM=Tether FORCE_HYPERLINK=1; export COLORTERM TERM_PROGRAM FORCE_HYPERLINK; exec \"${SHELL:-sh}\" -l"
        );
    }

    #[test]
    fn remote_claude_script() {
        let args = vec!["--resume".to_string(), "it's".to_string()];
        let s = remote_script("devvm", true, "~/work/my app", Some("~/.claude-b"), &args, None);
        // The folder must exist; no fallback to home.
        assert!(s.starts_with(
            "cd \"$HOME\"/'work/my app' 2>/dev/null || { printf '%s\\n' 'the session'\\''s folder no longer exists: ~/work/my app'; exit 1; }; "
        ), "{s}");
        assert!(s.contains("COLORTERM=truecolor TERM_PROGRAM=Tether "));
        assert!(s.contains("$HOME/.claude/local"));
        assert!(s.contains("CLAUDE_CONFIG_DIR=\"$HOME\"/'.claude-b'; export CLAUDE_CONFIG_DIR; command -v claude >/dev/null 2>&1 && { exec claude '--resume' 'it'\\''s'; }; "));
        // The login-shell fallback sets the profile again and is skipped for fish and csh.
        assert!(s.contains("case \"${SHELL:-}\" in \"\"|*fish|*csh) ;; *) exec \"$SHELL\" -lic "));
        assert!(s.contains(" claude '--resume' 'it'\\''s' ;; esac; "));
        assert!(s.ends_with("printf '%s\\n' 'claude not found on devvm'; exit 127"));
        // Nothing for csh or a history-expanding shell to trip over.
        assert!(!s.contains('\n') && !s.contains('!'));

        let s = remote_script("devvm", true, "", None, &[], None);
        assert!(s.starts_with("cd; "));
        assert!(s.contains("unset CLAUDE_CONFIG_DIR; command -v claude"));
    }

    #[cfg(unix)]
    #[test]
    fn remote_claude_script_runs_in_sh() {
        // A missing folder: the message, exit 1, and claude is never looked for.
        let s = remote_script("devvm", true, "/nonexistent/tether-test", None, &[], None);
        let out = std::process::Command::new("/bin/sh").args(["-c", &s]).output().unwrap();
        assert_eq!(out.status.code(), Some(1));
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "the session's folder no longer exists: /nonexistent/tether-test\n"
        );

        // No claude anywhere and no usable login shell: exit 127 with the host named.
        // The script looks in two system folders; never start a real claude from a test.
        if ["/opt/homebrew/bin/claude", "/usr/local/bin/claude"].iter().any(|p| Path::new(p).exists()) {
            return;
        }
        let s = remote_script("devvm", true, "/", None, &[], None);
        let out = std::process::Command::new("/bin/sh")
            .args(["-c", &s])
            .env_clear()
            .env("HOME", "/nonexistent/tether-test-home")
            .env("PATH", "/nonexistent/bin")
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(127));
        assert_eq!(String::from_utf8_lossy(&out.stdout), "claude not found on devvm\n");
    }

    #[cfg(unix)]
    mod programs {
    use super::*;

    /// A PTY running `sh -c script` with a small fixed environment, and what it sends.
    struct Run {
        mgr: PtyManager,
        id: String,
        rx: mpsc::Receiver<PtyEvent>,
        out: Vec<u8>,
        exit: Option<Option<i32>>,
        /// what it was told about the program in the terminal
        runs: Vec<(String, bool)>,
    }

    fn sh(script: &str) -> CommandBuilder {
        let mut cmd = CommandBuilder::new("/bin/sh");
        cmd.arg("-c");
        cmd.arg(script);
        cmd.env_clear();
        cmd.env("PATH", "/usr/bin:/bin");
        cmd.env("TERM", "xterm-256color");
        cmd.cwd("/");
        cmd
    }

    impl Run {
        /// Whether the guard takes a prompt for the person's, in a project with rights.
        fn is_the_persons(&self, prompt: &str) -> bool {
            let ask = |what: serde_json::Value| self.mgr.guard().answer(Some(&self.id), &what, lock(&lock(&self.mgr.inner.entries)[&self.id].line).for_guard());
            self.mgr.guard().give(vec![crate::guard::Right { folders: vec!["/".into()], ..Default::default() }]);
            ask(serde_json::json!({ "prompt": prompt, "id": "a", "cwd": "/", "mode": "auto" }));
            ask(serde_json::json!({ "id": "a", "cwd": "/", "seen": {}, "last": true }))["guarded"] == false
        }

        fn start(script: &str) -> Run {
            let cmd = sh(script);
            let mgr = PtyManager::default();
            let (tx, rx) = mpsc::channel();
            let (id, _) = mgr
                .spawn(cmd, size(80, 24), String::new(), Box::new(move |e| drop(tx.send(e))), 0)
                .expect("spawn");
            Run { mgr, id, rx, out: Vec::new(), exit: None, runs: Vec::new() }
        }

        /// Takes events for up to `wait`, acknowledging data when `ack` is set.
        /// Returns early on Exit or when `until` holds.
        fn pump(&mut self, wait: Duration, ack: bool, until: impl Fn(&Run) -> bool) {
            let engine = base64::engine::general_purpose::STANDARD;
            let deadline = Instant::now() + wait;
            while self.exit.is_none() && !until(self) {
                let left = deadline.saturating_duration_since(Instant::now());
                match self.rx.recv_timeout(left) {
                    Ok(PtyEvent::Data { data }) => {
                        let bytes = engine.decode(data).expect("base64");
                        if ack {
                            self.mgr.ack(&self.id, bytes.len() as u64);
                        }
                        self.out.extend_from_slice(&bytes);
                    }
                    Ok(PtyEvent::Replay { .. }) => panic!("a replay nobody asked for"),
                    Ok(PtyEvent::Exit { code }) => self.exit = Some(code),
                    Ok(PtyEvent::Runs { note, anew }) => self.runs.push((note, anew)),
                    Ok(PtyEvent::Taken) => panic!("taken by nobody"),
                    Err(_) => break,
                }
            }
        }

        fn text(&self) -> String {
            String::from_utf8_lossy(&self.out).to_string()
        }
    }

    fn alive(pid: u32) -> bool {
        // SAFETY: signal 0 only asks whether the pid exists.
        unsafe { libc::kill(pid as i32, 0) == 0 }
    }

    fn wait_gone(pid: u32, within: Duration) -> bool {
        let deadline = Instant::now() + within;
        while Instant::now() < deadline {
            if !alive(pid) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        !alive(pid)
    }

    #[test]
    fn exit_code_and_output_arrive() {
        let mut run = Run::start("printf 'one\\ntwo\\n'; exit 7");
        run.pump(Duration::from_secs(10), true, |_| false);
        assert_eq!(run.exit, Some(Some(7)));
        assert!(run.text().contains("one\r\ntwo\r\n"), "{:?}", run.text());
        // The entry is gone once Exit was sent.
        assert_eq!(run.mgr.pid(&run.id), None);
        assert_eq!(run.mgr.live_count(), 0);
        assert!(run.mgr.write(&run.id, b"x").is_err());
    }

    #[test]
    fn a_program_that_waits_is_counted_until_seen_or_gone() {
        let counts = Arc::new(Mutex::new(Vec::new()));
        let blocked = "printf '\\033]7501;state=blocked:app=x\\007'; echo up; read x; printf '\\033]7501;state=blocked\\007'; echo again; read x";
        let mut r = Run::start(&format!("read x; {blocked}"));
        let c = Arc::clone(&counts);
        r.mgr.on_waiting(move |n| c.lock().unwrap().push(n));
        r.mgr.write(&r.id, b"\n").unwrap();
        r.pump(Duration::from_secs(5), true, |r| r.text().contains("up"));
        assert_eq!(*counts.lock().unwrap(), [1]);
        r.mgr.seen(&r.id);
        r.mgr.write(&r.id, b"\n").unwrap();
        r.pump(Duration::from_secs(5), true, |r| r.text().contains("again"));
        assert_eq!(*counts.lock().unwrap(), [1, 0, 1]);
        r.mgr.write(&r.id, b"\n").unwrap();
        r.pump(Duration::from_secs(5), true, |_| false);
        assert!(r.exit.is_some());
        assert_eq!(*counts.lock().unwrap(), [1, 0, 1, 0]);
    }

    /// Claude says what it does only after somebody has answered.
    #[test]
    fn a_program_that_nobody_looks_at_learns_that_its_reports_are_understood() {
        let asks = "stty raw -echo; printf '\\033]7501;?\\033\\134'; dd bs=1 count=10 2>/dev/null | od -An -c; printf '\\033]7501;state=idle\\007'; exec sleep 1000";
        for mgr in [PtyManager::default(), PtyManager::hidden()] {
            let id = mgr.run_sh(asks);
            let end = Instant::now() + Duration::from_secs(10);
            while mgr.doing(&id) != Some(Doing::Rests) {
                assert!(Instant::now() < end, "nobody answered");
                std::thread::sleep(Duration::from_millis(20));
            }
            mgr.kill_all();
        }
        // With a page the page answers, and nobody else does.
        let mut r = Run::start(asks);
        r.pump(Duration::from_secs(1), true, |_| false);
        assert_eq!(r.mgr.doing(&r.id), None);
    }

    #[test]
    fn one_turn_at_a_time_and_a_draft_of_the_person_stays_marked() {
        let mgr = PtyManager::hidden();
        let id = mgr.run_sh("printf '\\033]7501;state=idle\\007'; exec sleep 1000");
        let end = Instant::now() + Duration::from_secs(10);
        while mgr.doing(&id) != Some(Doing::Rests) {
            assert!(Instant::now() < end, "it said nothing");
            std::thread::sleep(Duration::from_millis(20));
        }
        let t = mgr.turn(&id).unwrap().unwrap();
        assert!(!t.touched());
        t.touch(true);
        assert!(mgr.turn(&id).unwrap().is_none(), "somebody has the turn");
        assert_eq!((mgr.held(&id), mgr.nudge(&id, "news")), (Some(Held::Typed), false));
        t.touch(false);
        assert_eq!((mgr.held(&id), mgr.nudge(&id, "news")), (None, false), "still not between a paste and its key");
        t.touch(true);
        mgr.typed(&id, b"a");
        t.touch(false);
        assert!(t.touched(), "the person's own letter stands there");
        drop(t);
        assert!(mgr.turn(&id).unwrap().is_some());
        assert!(mgr.turn("none").is_none());
        mgr.kill_all();
    }

    /// A session whose turn is over while an agent works on: its terminal and its file say "working" all
    /// the while. One is told by a key that answers no question, and what was sent stands there no more.
    #[cfg(unix)]
    #[test]
    fn a_session_with_work_in_the_background_is_told_at_its_prompt() {
        let root = std::env::temp_dir().join(format!("tether-beside-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let session = "0b0f6c1e-7a52-4d0e-9a51-3f0a8f0e1c11";
        let (file, script) = (root.join("sessions/7.json"), root.join(format!("projects/-w/{session}.jsonl")));
        for f in [&file, &script] {
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        }
        // One brace too many, as such a file was found.
        std::fs::write(&file, format!("{}}}", serde_json::json!({ "sessionId": session, "cwd": "/w", "status": "busy", "version": "2.1.358" }))).unwrap();
        let row = |v: serde_json::Value| {
            use std::io::Write;
            writeln!(std::fs::OpenOptions::new().create(true).append(true).open(&script).unwrap(), "{v}").unwrap();
        };
        let time = || crate::sessions::iso(crate::shelf::now());
        let person = |n: u32, text: &str| serde_json::json!({ "type": "user", "uuid": format!("p{n}"), "timestamp": time(), "message": { "role": "user", "content": text } });
        let over = || serde_json::json!({ "type": "system", "subtype": "turn_duration", "uuid": "o", "timestamp": time(), "pendingBackgroundAgentCount": 1 });

        let mgr = PtyManager::default();
        let told = Arc::new(Mutex::new(Vec::new()));
        let t = Arc::clone(&told);
        mgr.on_doing(move |_, state, beside| lock(&t).push((state, beside)));
        let spec: PtySpec = serde_json::from_value(serde_json::json!({ "machine": "local", "kind": "shell", "cwd": "/", "cols": 200, "rows": 24 })).unwrap();
        let note = serde_json::json!({ "title": "Shop", "spec": { "kind": "claude", "cwd": "/w" } }).to_string();
        let shown = Arc::new(Mutex::new(String::new()));
        let s = Arc::clone(&shown);
        let id = mgr.open(spec, note, Box::new(move |e| {
            if let PtyEvent::Data { data } = e {
                use base64::Engine;
                lock(&s).push_str(&String::from_utf8_lossy(&base64::engine::general_purpose::STANDARD.decode(data).unwrap()));
            }
        })).unwrap();
        let until = |what: &dyn Fn() -> bool, name: &str| {
            for _ in 0..400 {
                if what() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            panic!("{name}: {:?}", lock(&shown));
        };
        mgr.write(&id, b"stty raw -echo; printf '\\033]7501;state=working:app=claude-code\\007'; exec od -An -c -v\r").unwrap();
        until(&|| mgr.doing(&id) == Some(Doing::Works), "it works");
        lock(&mgr.inner.places).insert(id.clone(), Arc::new(Mutex::new(crate::standing::Place::at(mgr.pid(&id), file.clone()))));
        row(person(1, "go"));
        mgr.look_now(&id, false);
        assert_eq!((mgr.doing(&id), mgr.held(&id), mgr.nudge(&id, "too early")), (Some(Doing::Works), Some(Held::Works), false), "a turn runs");
        // What the person typed while it worked, and sent.
        mgr.typed(&id, b"and that\r");
        std::thread::sleep(Duration::from_millis(5));
        row(serde_json::json!({ "type": "attachment", "uuid": "q", "timestamp": time(), "attachment": { "type": "queued_command", "prompt": "and that", "humanTurn": true } }));
        row(over());
        mgr.look_now(&id, false);
        assert_eq!((mgr.doing(&id), mgr.beside(&id), mgr.held(&id)), (Some(Doing::Rests), Some(true), None));
        assert!(!mgr.leavable(&id, false) && mgr.leavable(&id, true), "the agent would be lost");
        // The window hears it although the terminal goes on saying "working"; before that from the terminal and from the first look.
        assert_eq!(*lock(&told), [(crate::talk::State::Answers, false), (crate::talk::State::Answers, false), (crate::talk::State::Prompt, true)]);
        std::thread::sleep(Duration::from_millis(5));
        row(person(3, "and now"));
        mgr.look_now(&id, false);
        assert_eq!(lock(&told).last(), Some(&(crate::talk::State::Answers, false)), "a new turn beside the agent");
        std::thread::sleep(Duration::from_millis(5));
        row(over());
        mgr.look_now(&id, false);
        assert_eq!(mgr.held_from_news(&id), Some(Held::Works), "its last answer may ask something");
        mgr.rests_long(&id);
        // A draft is not sent along.
        mgr.typed(&id, b"h");
        assert_eq!((mgr.held(&id), mgr.nudge(&id, "news")), (Some(Held::Typed), false));
        assert!(mgr.nudge_empty(&id, "news"));
        // `od` shows what is pressed, 16 at a time.
        mgr.write(&id, b"................").unwrap();
        let keys = |s: &str| s.split_whitespace().collect::<String>();
        until(&|| keys(&lock(&shown)).contains("news033[201~030\\r"), "Ctrl+X Enter, and not Enter alone");
        assert_eq!(mgr.held(&id), Some(Held::Typed), "nothing says yet that it went");
        std::thread::sleep(Duration::from_millis(5));
        row(person(2, "news"));
        row(over());
        mgr.look_now(&id, false);
        assert_eq!(mgr.held(&id), None);
        // Words that a hook refused stand in the box again, and nothing goes after them until the person has sent them.
        assert!(mgr.nudge(&id, "more"));
        std::thread::sleep(Duration::from_millis(5));
        row(serde_json::json!({ "type": "system", "subtype": "informational", "uuid": "r", "timestamp": time(), "content": "UserPromptSubmit operation blocked by hook:\nNo." }));
        assert_eq!((mgr.held(&id), mgr.nudge(&id, "and more")), (Some(Held::Typed), false));
        let line = Arc::clone(&lock(&mgr.inner.entries)[&id].line);
        assert!({ let l = lock(&line); l.touched && l.entered.is_none() });
        std::thread::sleep(Duration::from_millis(5));
        mgr.typed(&id, b"\r");
        mgr.look_now(&id, false);
        assert!(lock(&line).entered.is_some(), "that one is seen");
        std::thread::sleep(Duration::from_millis(5));
        row(person(4, "more"));
        row(over());
        mgr.look_now(&id, false);
        assert_eq!(mgr.held(&id), None);
        // The person types while words of Tether go in. No key is pressed behind those, and then the person sends all.
        const GO: &str = "Go on with the third row.";
        assert_eq!(mgr.put(By::Nobody, &id, GO, Way::Itself, || mgr.typed(&id, b"x")), Ok(false));
        assert_eq!(mgr.theirs(&id).as_deref(), Some("Tether"));
        mgr.typed(&id, b"\r");
        // They stand there again. Only a box that was seen without them says that they are gone, and not one that Claude
        // has not put them back into yet.
        std::thread::sleep(Duration::from_millis(5));
        row(serde_json::json!({ "type": "system", "subtype": "informational", "uuid": "r2", "timestamp": time(), "content": "UserPromptSubmit operation blocked by hook:\nNo." }));
        mgr.look_now(&id, false);
        let at = mgr.inner.doors.open(&root, &id).unwrap();
        let comes = Arc::new(AtomicBool::new(false));
        let (c, l) = (Arc::clone(&comes), Arc::clone(&line));
        let reads = std::thread::spawn(move || loop {
            let said = crate::talk::door::tests::mod_calls(&at, "/orders", "").1;
            let Ok(order) = serde_json::from_str::<serde_json::Value>(&said) else { break };
            if c.swap(false, Ordering::SeqCst) {
                lock(&l).refused = crate::shelf::now();
            }
            crate::talk::door::tests::mod_calls(&at, "/in", &serde_json::json!([{ "what": "answer", "id": order["id"], "value": { "text": "" } }]).to_string());
        });
        until(&|| mgr.inner.doors.live(&id), "the mod");
        let empties = || mgr.box_is_empty(&id);
        assert!(!empties(), "they come back in a moment");
        mgr.put_back(&id);
        comes.store(true, Ordering::SeqCst);
        assert!(!empties(), "a refusal came while it was read");
        mgr.put_back(&id);
        until(&|| mgr.inner.doors.live(&id), "the mod again");
        assert!(empties() && mgr.theirs(&id).is_none());
        // Words that the mod gave never stood there. That is found out without anybody saying something.
        std::thread::sleep(Duration::from_millis(5));
        row(serde_json::json!({ "type": "system", "subtype": "informational", "uuid": "r3", "timestamp": time(), "content": "UserPromptSubmit operation blocked by hook:\nNo." }));
        mgr.look_now(&id, false);
        assert!(lock(&line).touched);
        mgr.take_back();
        assert!(lock(&line).touched, "they could still come back");
        mgr.put_back(&id);
        until(&|| mgr.inner.doors.live(&id), "the mod once more");
        mgr.take_back();
        assert!(!lock(&line).touched);
        mgr.inner.doors.end(&id);
        let _ = reads.join();
        mgr.kill_all();
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Nobody can say then whether a menu is open. Nothing is typed there by itself until somebody can.
    #[cfg(unix)]
    #[test]
    fn what_waits_for_a_session_with_a_damaged_file_goes_once_it_is_known() {
        let root = std::env::temp_dir().join(format!("tether-doubt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let session = "0b0f6c1e-7a52-4d0e-9a51-3f0a8f0e1c13";
        let (file, script) = (root.join("sessions/7.json"), root.join(format!("projects/-w/{session}.jsonl")));
        for f in [&file, &script] {
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        }
        let whole = serde_json::json!({ "sessionId": session, "cwd": "/w", "status": "idle", "statusUpdatedAt": 1, "version": "2.1.358" }).to_string();
        let over = || {
            use std::io::Write;
            let row = serde_json::json!({ "type": "system", "subtype": "turn_duration", "uuid": "o", "timestamp": crate::sessions::iso(crate::shelf::now()) });
            writeln!(std::fs::OpenOptions::new().create(true).append(true).open(&script).unwrap(), "{row}").unwrap();
        };
        over();
        let mgr = PtyManager::default();
        let spec: PtySpec = serde_json::from_value(serde_json::json!({ "machine": "local", "kind": "shell", "cwd": "/", "cols": 80, "rows": 24 })).unwrap();
        let note = serde_json::json!({ "title": "Shop", "spec": { "kind": "claude", "cwd": "/w" } }).to_string();
        let id = mgr.open(spec, note, Box::new(|_| {})).unwrap();
        std::fs::write(&file, &whole).unwrap();
        mgr.write(&id, b"stty -echo; printf '\\033]7501;state=idle:app=claude-code\\007'; exec cat\r").unwrap();
        for _ in 0..400 {
            if mgr.doing(&id) == Some(Doing::Rests) {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        lock(&mgr.inner.places).insert(id.clone(), Arc::new(Mutex::new(crate::standing::Place::at(mgr.pid(&id), file.clone()))));
        assert_eq!((mgr.doing(&id), mgr.held(&id)), (Some(Doing::Rests), None));
        std::thread::sleep(Duration::from_millis(5));
        let damage = || std::fs::write(&file, format!("{whole}}}")).unwrap();
        damage();
        assert_eq!((mgr.doing(&id), mgr.held(&id), mgr.nudge_news(&id, "news")), (Some(Doing::Rests), Some(Held::Works), false), "a menu may be open");
        // Nobody else gets by, whatever has become of the file. `cat` would show it.
        let nobody = |why: &str| {
            assert!(!mgr.nudge(&id, "bad") && !mgr.nudge_empty(&id, "bad") && mgr.hand(&id, "bad").is_err() && mgr.say(&id, "bad").is_err(), "{why}");
            std::thread::sleep(Duration::from_millis(100));
            let shown = String::from_utf8_lossy(&lock(&lock(&mgr.inner.entries)[&id].line).history.replay()).into_owned();
            assert!(!shown.contains("bad"), "{why}: {shown:?}");
        };
        nobody("damaged");
        std::fs::write(&file, "{\"sess").unwrap();
        nobody("half a file");
        std::fs::remove_file(&file).unwrap();
        nobody("no file any more");
        assert_eq!(mgr.held(&id), Some(Held::Works));
        // The file is whole again.
        std::fs::write(&file, &whole).unwrap();
        assert_eq!(mgr.held(&id), None);
        damage();
        assert_eq!(mgr.held(&id), Some(Held::Works));
        // Or a new turn is over, and it rests.
        std::thread::sleep(Duration::from_millis(5));
        over();
        assert_eq!((mgr.held(&id), mgr.held(&id)), (None, None));
        mgr.rests_long(&id);
        assert!(mgr.nudge_news(&id, "news"), "it is not lost");
        mgr.kill_all();
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// What another part of Tether wants the person to send never goes into a menu, a draft or a turn.
    #[cfg(unix)]
    #[test]
    fn words_are_laid_only_at_an_empty_prompt() {
        let root = std::env::temp_dir().join(format!("tether-lay-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mgr = PtyManager::default();
        let id = mgr.run_sh("stty raw -echo; exec cat -v");
        lock(&mgr.inner.entries).get_mut(&id).unwrap().note = serde_json::json!({ "title": "Shop", "spec": { "kind": "claude", "cwd": "/" } }).to_string();
        mgr.quiet_file(&id, &root);
        let file = root.join("sessions").join(format!("{id}.json"));
        let whole = std::fs::read_to_string(&file).unwrap();
        for (is, why) in [("waiting", No::Asks), ("busy", No::Works)] {
            std::fs::write(&file, whole.replace("\"idle\"", &format!("\"{is}\""))).unwrap();
            assert_eq!(mgr.lay(&id, "bad"), Err(why.words().into()), "{is}");
        }
        std::fs::write(&file, &whole).unwrap();
        mgr.look_now(&id, false);
        mgr.lay(&id, "one\ntwo\x1b\r").unwrap();
        assert_eq!(mgr.lay(&id, "bad"), Err(No::Typed.words().into()), "something stands there now");
        std::thread::sleep(Duration::from_millis(300));
        let shown = String::from_utf8_lossy(&lock(&lock(&mgr.inner.entries)[&id].line).history.replay()).into_owned();
        assert!(shown.contains("^[[200~one") && shown.contains("two^[[201~") && !shown.contains("bad") && !shown.contains("^M"), "{shown:?}");
        mgr.kill_all();
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// From the beginning of the last look until the digit is written, also when the conversation has grown since.
    #[cfg(unix)]
    #[test]
    fn the_look_before_a_digit_is_young() {
        let root = std::env::temp_dir().join(format!("tether-digit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mgr = PtyManager::default();
        let id = mgr.run_sh("stty raw -echo; printf '\\033]7501;state=idle:app=claude-code\\007'; exec cat >/dev/null");
        lock(&mgr.inner.entries).get_mut(&id).unwrap().note = serde_json::json!({ "title": "Shop", "spec": { "kind": "claude", "cwd": "/" } }).to_string();
        mgr.quiet_file(&id, &root);
        let script = root.join("projects").join(crate::sessions::encode_cwd("/")).join("0b0f6c1e-7a52-4d0e-9a51-3f0a8f0e1c16.jsonl");
        std::fs::create_dir_all(script.parent().unwrap()).unwrap();
        let line = |text: &str| serde_json::json!({ "type": "assistant", "timestamp": "2026-01-01T00:00:00.000Z", "message": { "role": "assistant", "content": [{ "type": "text", "text": text }], "stop_reason": "end_turn" } }).to_string() + "\n";
        // Nothing of the person is in there, so the look reads as far back as it ever does.
        std::fs::write(&script, line(&"x".repeat(1000)).repeat(3000)).unwrap();
        let turn = mgr.turn(&id).flatten().unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let mut took: Vec<Duration> = (0..60).map(|_| {
            use std::io::Write;
            std::fs::OpenOptions::new().append(true).open(&script).unwrap().write_all(line("more").as_bytes()).unwrap();
            let from = Instant::now();
            assert_eq!(mgr.press(&id, &turn, Way::Digit(1), Step::Go, b"1", false, None), Ok(()));
            from.elapsed()
        }).collect();
        took.sort();
        let (usual, most) = (took[30], took[59]);
        // Past the test's own catching of what is printed: the number is what this is for.
        let _ = std::io::Write::write_all(&mut std::io::stderr(), format!("from the look to the digit: usually {usual:?}, at most {most:?}\n").as_bytes());
        assert!(usual < Duration::from_millis(50), "{usual:?}, at most {most:?}");
        mgr.kill_all();
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// A question of an agent comes up between the words and the key, and before anybody has heard of it.
    #[cfg(unix)]
    #[test]
    fn enter_never_goes_where_an_agent_could_ask() {
        let root = std::env::temp_dir().join(format!("tether-enter-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let session = "0b0f6c1e-7a52-4d0e-9a51-3f0a8f0e1c15";
        std::fs::create_dir_all(root.join("sessions")).unwrap();
        let file = root.join("sessions/7.json");
        let says = |status: &str, version: &str| std::fs::write(&file, serde_json::json!({ "sessionId": session, "cwd": "/w", "status": status, "statusUpdatedAt": crate::shelf::now(), "version": version }).to_string()).unwrap();
        let mgr = PtyManager::default();
        let note = serde_json::json!({ "title": "Shop", "spec": { "kind": "claude", "cwd": "/w" } }).to_string();
        // `od` shows what came in, 16 at a time.
        let open = || {
            let id = mgr.open(spec("shell", "local", "/"), note.clone(), Box::new(|_| {})).unwrap();
            mgr.write(&id, b"stty raw -echo; printf '\\033]7501;state=idle:app=claude-code\\007'; exec od -An -c -v\r").unwrap();
            let end = Instant::now() + Duration::from_secs(10);
            while mgr.doing(&id) != Some(Doing::Rests) {
                assert!(Instant::now() < end, "it said nothing");
                std::thread::sleep(Duration::from_millis(20));
            }
            lock(&mgr.inner.places).insert(id.clone(), Arc::new(Mutex::new(crate::standing::Place::at(mgr.pid(&id), file.clone()))));
            id
        };
        let keys = |id: &str| {
            mgr.write(id, b"................").unwrap();
            // Only `od` writes them apart, after all that came before them. It takes its time on a busy machine.
            let end = Instant::now() + Duration::from_secs(10);
            loop {
                let shown = String::from_utf8_lossy(&lock(&lock(&mgr.inner.entries)[id].line).history.replay()).into_owned();
                if shown.contains(".   .   .") || Instant::now() > end {
                    return shown.split_whitespace().collect::<String>();
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        const NEW: &str = "2.1.358";
        const OLD: &str = "2.0.1";
        for (at_first, meanwhile, version, want, sent) in [
            ("idle", "idle", NEW, Ok(true), "030\\r"),
            ("idle", "idle", OLD, Ok(true), "~\\r"),
            ("shell", "shell", OLD, Ok(true), "~\\r"),
            // The agent runs already: only the key that no question takes, or nothing at all.
            ("busy", "busy", NEW, Ok(true), "030\\r"),
            ("busy", "busy", OLD, Err(()), ""),
            // It has begun meanwhile.
            ("idle", "busy", NEW, Ok(true), "030\\r"),
            ("idle", "busy", OLD, Ok(false), ""),
            // Its question is there.
            ("idle", "waiting", NEW, Ok(false), ""),
            ("idle", "waiting", OLD, Ok(false), ""),
            ("busy", "waiting", NEW, Ok(false), ""),
        ] {
            for way in [Way::Itself, Way::Said] {
                says(at_first, version);
                let id = open();
                let got = mgr.put(By::Owner, &id, "words", way, || {
                    before_enter();
                    says(meanwhile, version);
                });
                let why = format!("{at_first}, then {meanwhile}, {version}, {way:?}: {got:?}");
                assert_eq!(got.map_err(|_| ()), want, "{why}");
                let shown = keys(&id);
                assert_eq!(shown.contains("words"), want.is_ok(), "{why}: {shown}");
                assert!(shown.contains(&format!("{sent}....")) || !sent.is_empty() && shown.contains(sent), "{why}: {shown}");
                if sent.is_empty() {
                    assert!(!shown.contains("~\\r") && !shown.contains("030"), "{why}: {shown}");
                }
                mgr.kill(&id).unwrap();
            }
        }
        mgr.kill_all();
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn only_what_a_person_types_counts() {
        for own in ["\x1b[I", "\x1b[O", "\x1b[<35;10;20M", "\x1b[<0;1;1m", "\x1b[M #!", "\x1b[12;40R", "\x1b[?62;4c", "\x1b[?0u", "\x1b[?2026;2$y", "\x1b]11;rgb:1e/1f/22\x07", "\x1b]11;rgb:1e/1f/22\x1b\\", "\x1b[I\x1b[<35;1;1M"] {
            assert!(keys(own.as_bytes()).is_empty(), "{own:?}");
        }
        for typed in ["a", "\r", "\x1b", "\x1b[A", "\x1bOA", "\x1b\r", "\x1bb", "\x1b[1;5C", "\x1b[13;2u", "\x1b[200~x\x1b[201~", "\x1b[", "\x1b]x"] {
            assert_eq!(keys(typed.as_bytes()), typed.as_bytes(), "{typed:?}");
        }
        assert_eq!(keys(b"\x1b[Ihi\x1b[O"), b"hi");
    }

    #[test]
    fn spoken_words_are_sent_only_where_a_prompt_is_taken() {
        let says = |state: &str| format!("printf '\\033]7501;state={state}\\007'");
        let mut r = Run::start(&format!("stty -echo; echo up; read a; {}; echo idle; read b; echo \"got-$b.\"; {}; echo asks; read c; echo \"bad-$c\"", says("idle"), says("blocked")));
        r.pump(Duration::from_secs(5), true, |r| r.text().contains("up"));
        assert_eq!(r.mgr.say(&r.id, "one"), Ok(false), "it has not said what it does");
        assert!(!r.text().contains("idle"), "no Enter yet");
        assert_eq!(lock(&lock(&r.mgr.inner.entries)[&r.id].line).touched, true, "they stand there, and Enter is the person's");
        r.mgr.write(&r.id, b"\r").unwrap();
        r.pump(Duration::from_secs(5), true, |r| r.text().contains("idle"));
        assert!(!r.mgr.nudge(&r.id, "news"));

        let mut r = Run::start(&format!("stty -echo; echo up; read a; {}; echo idle; read b; echo \"got-$b.\"; {}; echo asks; read c; echo \"bad-$c\"", says("idle"), says("blocked")));
        r.pump(Duration::from_secs(5), true, |r| r.text().contains("up"));
        r.mgr.write(&r.id, b"\r").unwrap();
        r.pump(Duration::from_secs(5), true, |r| r.text().contains("idle"));
        assert_eq!(r.mgr.say(&r.id, " two\n\x1b[201~words "), Ok(true));
        let words = one_line(" two\n\x1b[201~words ");
        assert!(r.is_the_persons(&words) && !r.is_the_persons(&words), "one turn, and not the next one");
        r.pump(Duration::from_secs(5), true, |r| r.text().contains("asks"));
        assert!(r.text().contains("two") && r.text().contains("words"), "{:?}", r.text());
        r.mgr.seen(&r.id);
        assert_eq!(r.mgr.looked_at().as_deref(), Some(r.id.as_str()));
        assert!(r.mgr.say(&r.id, "yes").is_err(), "it asks something, also when that was seen");
        assert!(r.mgr.say(&r.id, " \n ").is_err() && r.mgr.say("pty-none", "x").is_err());
        assert!(!r.text().contains("bad-"));

        // A draft of the person's, or a menu they opened, is not sent along.
        let mut r = Run::start(&format!("stty -echo; {0}; echo idle; read a; {1}; {0}; echo again; read b; echo \"got-$b.\"; read c", says("idle"), says("working")));
        r.pump(Duration::from_secs(5), true, |r| r.text().contains("idle\r"));
        r.mgr.typed(&r.id, b"\x1b[I");
        r.mgr.typed(&r.id, b"h");
        assert!(!r.mgr.nudge(&r.id, "news"));
        assert_eq!(r.mgr.say(&r.id, "x"), Ok(false));
        assert!(!r.is_the_persons("h"), "no Enter yet");
        r.mgr.typed(&r.id, b"\r");
        // Until it works, nothing goes in behind an Enter of the person, and words of a persona never do.
        for (by, why) in [(By::Persona, "words of a persona do not go into the box"), (By::Nobody, No::Typed.words())] {
            assert_eq!((r.mgr.put(by, &r.id, "Go on.", Way::Itself, || panic!("nothing goes in")), r.mgr.held(&r.id)), (Err(why.into()), Some(Held::Typed)));
        }
        assert!(r.is_the_persons("h") && !r.is_the_persons("h"));
        // Nobody here can say who sits at a paired machine.
        r.mgr.typed_afar(&r.id, b"\r");
        assert!(!r.is_the_persons("h"));
        r.mgr.write(&r.id, b"\r").unwrap();
        r.pump(Duration::from_secs(5), true, |r| r.text().contains("again"));
        assert!(r.mgr.nudge(&r.id, "news"), "it was sent, and it has worked since");
        r.pump(Duration::from_secs(5), true, |r| r.text().contains("got-"));
        assert!(r.text().contains("news"));

        // The answer to a question, such as whether the folder is trusted, is no draft. And after
        // an answer of its own Claude is "done", not "idle".
        let mut r = Run::start(&format!("stty -echo; {0}; echo asks; read a; {1}; echo idle; read b; echo \"got-$b.\"; {2}; {3}; echo again; read c; echo \"then-$c.\"; read d", says("blocked"), says("idle"), says("working"), says("done")));
        r.pump(Duration::from_secs(5), true, |r| r.text().contains("asks"));
        assert_eq!(r.mgr.held(&r.id), Some(Held::Asks));
        r.mgr.typed(&r.id, b"\x1b[B");
        r.mgr.typed(&r.id, b"\r");
        r.mgr.write(&r.id, b"\r").unwrap();
        r.pump(Duration::from_secs(5), true, |r| r.text().contains("idle"));
        assert_eq!(r.mgr.held(&r.id), None);
        assert!(r.mgr.nudge(&r.id, "one"));
        r.pump(Duration::from_secs(5), true, |r| r.text().contains("again"));
        r.mgr.typed(&r.id, b"\x1b");
        assert_eq!(r.mgr.held(&r.id), Some(Held::Typed));
        assert!(!r.mgr.leavable(&r.id, true), "what was typed would be lost");
        assert!(!r.mgr.nudge(&r.id, "two"));
        assert!(r.mgr.nudge_empty(&r.id, "two"), "the person says that nothing stands there");
        r.pump(Duration::from_secs(5), true, |r| r.text().contains("then-"));
        assert!(r.text().contains("one") && r.text().contains("two"), "{:?}", r.text());

        // Typed while it worked, and not sent: it still stands there when it is idle again.
        let mut r = Run::start(&format!("stty -echo; {1}; echo works; read a; {0}; {1}; {0}; echo idle; read b; echo \"bad-$b\"", says("idle"), says("working")));
        r.pump(Duration::from_secs(5), true, |r| r.text().contains("works"));
        r.mgr.typed(&r.id, b"draft");
        r.mgr.write(&r.id, b"\r").unwrap();
        r.pump(Duration::from_secs(5), true, |r| r.text().contains("idle"));
        assert!(!r.mgr.nudge(&r.id, "news"));
        assert!(!r.text().contains("bad-"));

        let mut r = Run::start(&format!("stty -echo; {}; echo works; read a; echo \"bad-$a\"", says("working")));
        r.pump(Duration::from_secs(5), true, |r| r.text().contains("works"));
        assert_eq!(r.mgr.say(&r.id, "go on"), Ok(false), "a dialog may come any moment");
        let mut r2 = Run::start(&format!("stty -echo; {}; echo idle; sleep 0.3; {}; read a; echo \"bad-$a\"", says("idle"), says("blocked")));
        r2.pump(Duration::from_secs(5), true, |r| r.text().contains("idle"));
        let asks = || lock(&lock(&r2.mgr.inner.entries)[&r2.id].line).state == Some(State::Asks);
        let dialog = || while !asks() { std::thread::sleep(Duration::from_millis(5)) };
        assert_eq!(r2.mgr.say_and(&r2.id, "go on", dialog), Ok(false), "the dialog came while the words went in");
        for r in [&mut r, &mut r2] {
            r.pump(Duration::from_millis(300), true, |r| r.text().contains("bad-"));
            assert!(!r.text().contains("bad-"), "nobody pressed Enter: {:?}", r.text());
        }
    }

    #[test]
    fn no_key_goes_in_while_a_form_waits() {
        let says = |state: &str| format!("printf '\\033]7501;state={state}\\007'");
        for (state, was) in [("working", Doing::Works), ("idle", Doing::Rests)] {
            let mut r = Run::start(&format!("stty -echo; {}; echo up; read a; echo \"bad-$a\"", says(state)));
            r.pump(Duration::from_secs(5), true, |r| r.text().contains("up"));
            assert_eq!(r.mgr.doing(&r.id), Some(was));
            let dir = std::env::temp_dir().join(format!("tether-form-{state}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            r.mgr.asks().listen(&dir, "k".into()).unwrap();
            r.mgr.look_after_asks();
            r.mgr.asks().page("", &r.id, true);
            let (d, id) = (dir.clone(), r.id.clone());
            let hook = r#"{"hook_event_name":"Elicitation","mcp_server_name":"garden","message":"?","mode":"form","requested_schema":{"type":"object","properties":{}}}"#;
            let helper = std::thread::spawn(move || crate::ask::put(&d, Some(id), hook));
            let is = |d: Doing| (0..200).any(|_| { std::thread::sleep(Duration::from_millis(10)); r.mgr.doing(&r.id) == Some(d) });
            assert!(is(Doing::Asks), "{state}");
            assert!(!r.mgr.nudge(&r.id, "news") && r.mgr.escape(&r.id).is_err() && r.mgr.hand(&r.id, "words").is_err());
            assert_eq!(r.mgr.say(&r.id, "go on").ok().filter(|sent| *sent), None);
            for (way, step) in [(Way::Itself, Step::Go), (Way::Said, Step::Put), (Way::Message, Step::Go), (Way::Mode, Step::Go), (Way::Digit(0), Step::Go), (Way::Voice, Step::Go), (Way::Stop, Step::Go), (Way::Now, Step::Go), (Way::Clear, Step::Go)] {
                assert_eq!(may(way, step, &r.mgr.sees(&r.id, true, false, true).unwrap()), Err(No::Asks), "{way:?}");
            }
            r.mgr.asks().page("", &r.id, false);
            assert_eq!(helper.join().unwrap().as_deref(), Some("\n"));
            assert!(is(was), "{state}: as before");
            r.pump(Duration::from_millis(300), true, |r| r.text().contains("bad-"));
            assert!(!r.text().contains("bad-"), "{:?}", r.text());
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn hand_keeps_lines_and_drops_escapes() {
        assert_eq!(pasteable("a\r\nb\rc\n\td\x1b[201~\x07\u{9b}e"), "a\nb\nc\n    d[201~e");
        let says = |state: &str| format!("printf '\\033]7501;state={state}\\007'");
        // Each line is read alone, so what arrived can be told apart.
        let mut r = Run::start(&format!("stty -echo; {}; echo idle; read a; read b; read c; echo \"got-$a|$b|$c.\"; {}; echo works; read d", says("idle"), says("working")));
        r.pump(Duration::from_secs(5), true, |r| r.text().contains("idle"));
        assert!(r.mgr.escape(&r.id).is_err(), "at a prompt Escape opens something");
        assert_eq!(r.mgr.hand(&r.id, "one\r\n\x1b[201~/clear\n!ls\n\n"), Ok(true));
        r.pump(Duration::from_secs(5), true, |r| r.text().contains("works"));
        let text = r.text();
        let (one, rest) = (text.find("one").unwrap(), text.find("|[201~/clear|!ls").unwrap());
        assert!(one < rest, "{text:?}");
        assert!(r.mgr.hand(&r.id, "two").is_err(), "not while it works");
        assert_eq!(r.mgr.escape(&r.id), Ok(()));
        assert!(r.mgr.hand(&r.id, " \n").is_err() && r.mgr.hand("pty-none", "x").is_err());
        assert!(!r.text().contains("two"));

        // What the person has typed there is not sent along, and nothing is put beside it.
        let mut r = Run::start(&format!("stty -echo; {}; echo idle; read a; echo \"bad-$a\"", says("idle")));
        r.pump(Duration::from_secs(5), true, |r| r.text().contains("idle"));
        r.mgr.typed(&r.id, b"h");
        assert!(r.mgr.hand(&r.id, "x").is_err());
        r.pump(Duration::from_millis(300), true, |r| r.text().contains("bad-"));
        assert!(!r.text().contains("bad-"));
    }

    #[test]
    fn a_message_is_counted_by_its_enter() {
        let key = |k: &[u8]| (k.to_vec(), k == b"\x18\x13");
        let own = [key(b"\x18\r"), key(b"\x18\x13"), key(b"\r")];
        for (keys, n, more) in [
            (&b"fix it\r"[..], 1, true), (b"\r", 1, false), (b"one\rtwo\r", 2, true), (b"one\rtw", 1, true), (b"\x1b[A\r", 1, true), (b"\x18\r", 1, false), (b"h", 0, true), (b"\x1b\r", 0, true),
            (b"one\\\r", 0, true), (b"\x1b[200~one\rtwo\r\x1b[201~", 0, true), (b"\x1b[200~one\rtwo\x1b[201~\r", 1, true), (b"\x1b[200~the first half\r", 0, true), (b"", 0, false),
        ] {
            assert_eq!(enters(keys, &own), (vec![false; n], more), "{:?}", String::from_utf8_lossy(keys));
        }
        assert_eq!(enters(b"\x18\x13", &own), (vec![true], false));
        // Enter makes a new line there, and another key sends.
        let other = [key(b"\x1b\r"), key(b"\x07")];
        assert_eq!([&b"a\r"[..], b"a\x07", b"a\x1b\r"].map(|k| enters(k, &other).0.len()), [0, 1, 1]);
    }

    /// Each way in which the person can send something.
    #[test]
    fn what_the_person_sends_is_theirs_however_they_send_it() {
        let r = Run::start("stty raw -echo; exec cat > /dev/null");
        let now = |state: State| {
            let all = lock(&r.mgr.inner.entries);
            let mut l = lock(&all[&r.id].line);
            (l.touched, l.entered, l.state) = (false, None, Some(state));
        };
        let keys: &[(&str, &[&[u8]])] = &[
            ("typed", &[b"m", b"e", b"\r"]),
            ("a paste with Enter", &[b"\x1b[200~one\rtwo\x1b[201~", b"\r"]),
            ("a paste and Enter at once", &[b"\x1b[200~one\rtwo\x1b[201~\r"]),
            ("arrow up and Enter", &[b"\x1b[A", b"\r"]),
            ("what Claude suggests", &[b"\r"]),
        ];
        for (how, keys) in keys {
            for works in [false, true] {
                if works && *how == "what Claude suggests" {
                    continue;
                }
                now(if works { State::Busy } else { State::Idle });
                keys.iter().for_each(|k| r.mgr.typed(&r.id, k));
                assert!(r.is_the_persons("whatever it became") && !r.is_the_persons("a timer"), "{how}, in a turn: {works}");
            }
        }
        now(State::Busy);
        r.mgr.typed(&r.id, b"\r");
        assert!(!r.is_the_persons("a timer"), "nothing was sent");
        // With a key of their own, and with two after each other.
        for (own, keys) in [(b"\x07".to_vec(), &[&b"me"[..], b"\x07"][..]), (b"\x18\r".to_vec(), &[b"me", b"\x18", b"\r"])] {
            now(State::Idle);
            lock(&lock(&r.mgr.inner.entries)[&r.id].line).sends = Some((Instant::now(), vec![(own, false)]));
            keys.iter().for_each(|k| r.mgr.typed(&r.id, k));
            assert!(r.is_the_persons("look") && !r.is_the_persons("a timer"));
        }
        lock(&lock(&r.mgr.inner.entries)[&r.id].line).sends = None;
        // One message into a turn, and then "send now", in two pieces.
        for typed in [true, false] {
            now(State::Busy);
            if typed {
                r.mgr.typed(&r.id, b"me\r");
            } else {
                r.mgr.send_for_person(&r.id, "look", b"\x18\r").unwrap();
            }
            [b"\x18", b"\x13"].iter().for_each(|k| r.mgr.typed(&r.id, *k));
            assert!(r.is_the_persons("look") && !r.is_the_persons("a timer"), "{typed}");
        }
        // The first piece of a key is nothing typed, and what stood there before still does.
        for (stands, theirs) in [(&b"me"[..], true), (b"", false)] {
            now(State::Busy);
            [stands, b"\x18", b"\r"].iter().filter(|k| !k.is_empty()).for_each(|k| r.mgr.typed(&r.id, k));
            assert_eq!(r.is_the_persons("x"), theirs);
        }
        // Claude's own dictation: the page holds its key and sends nothing. What stays in Claude's box is the person's once
        // they press Enter there, and what Claude would send by itself is nobody's.
        now(State::Idle);
        r.mgr.turn(&r.id).unwrap().unwrap().touch(true);
        assert!(!r.is_the_persons("what was spoken"));
        r.mgr.typed(&r.id, b"\r");
        assert!(r.is_the_persons("what was spoken") && !r.is_the_persons("a timer"));
        // The notch and speech, a message written elsewhere, and Telegram. News of Tether is nobody's.
        let ways: [(&str, &dyn Fn() -> bool); 4] = [
            ("say", &|| r.mgr.say(&r.id, "Merge it") == Ok(true)),
            ("hand", &|| r.mgr.hand(&r.id, "Merge it") == Ok(true)),
            ("tell", &|| r.mgr.nudge_for(By::Owner, &r.id, "Merge it")),
            ("news", &|| r.mgr.nudge(&r.id, "Merge it")),
        ];
        for (how, send) in ways {
            now(State::Idle);
            assert!(send(), "{how}");
            assert_eq!((r.is_the_persons("Merge it"), r.is_the_persons("a timer")), (how != "news", false), "{how}");
        }
        // From a page, also with a picture before it.
        for prompt in ["look", "[Image #1] look"] {
            r.mgr.send_for_person(&r.id, "look", b"\x18\r").unwrap();
            assert!(r.is_the_persons(prompt) && !r.is_the_persons("a timer"));
        }
    }

    #[test]
    fn say_still_makes_one_line() {
        let mut r = Run::start("stty -echo; printf '\\033]7501;state=idle\\007'; echo idle; read a; echo \"got-$a.\"");
        r.pump(Duration::from_secs(5), true, |r| r.text().contains("idle"));
        assert_eq!(r.mgr.say(&r.id, " one\ntwo\tthree\x1b "), Ok(true));
        r.pump(Duration::from_secs(5), true, |r| r.text().contains("got-"));
        assert!(r.text().contains("one two three"), "{:?}", r.text());
    }

    /// Tests that measure or produce a lot of output take turns: side by side they slow each
    /// other down, and what they check is how output is paced.
    fn much_output() -> MutexGuard<'static, ()> {
        static L: Mutex<()> = Mutex::new(());
        lock(&L)
    }

    /// Lets a page attach to a terminal of `run`'s manager, which then feeds `run`.
    fn attach(run: &mut Run) -> (u16, u16) {
        let (tx, rx) = mpsc::channel();
        run.mgr.attach(&run.id, Box::new(move |e| drop(tx.send(e)))).expect("attach");
        run.rx = rx;
        run.exit = None;
        match run.rx.recv_timeout(Duration::from_secs(5)) {
            Ok(PtyEvent::Replay { data, cols, rows }) => {
                run.out = base64::engine::general_purpose::STANDARD.decode(data).unwrap();
                run.mgr.ack(&run.id, run.out.len() as u64);
                (cols, rows)
            }
            other => panic!("no replay first: {other:?}"),
        }
    }

    #[test]
    fn a_new_page_gets_everything_once_and_in_order() {
        let mut run = Run::start("i=0; while [ $i -lt 4000 ]; do echo line-$i; i=$((i+1)); done; read x; echo got-$x");
        let old = {
            run.pump(Duration::from_secs(5), true, |r| r.text().contains("line-50\r"));
            std::mem::replace(&mut run.rx, mpsc::channel().1)
        };
        run.mgr.resize(&run.id, 91, 33).unwrap();
        // In the middle of the output, several times.
        for _ in 0..5 {
            assert_eq!(attach(&mut run), (91, 33));
            std::thread::sleep(Duration::from_millis(3));
        }
        run.pump(Duration::from_secs(10), true, |r| r.text().contains("line-3999\r"));
        run.mgr.write(&run.id, b"hei\n").unwrap();
        run.pump(Duration::from_secs(5), true, |_| false);
        assert_eq!(run.exit, Some(Some(0)));
        let text = run.text();
        let lines: Vec<&str> = text.lines().filter(|l| l.starts_with("line-")).collect();
        assert_eq!(lines.len(), 4000);
        // Once in a hundred runs a Mac ends one line with "\r\r\n", also without Tether: measured.
        let wrong = lines.iter().enumerate().find(|(i, l)| l.trim_end_matches('\r') != format!("line-{i}"));
        assert_eq!(wrong, None);
        assert!(text.ends_with("got-hei\r\n"), "{:?}", &text[text.len() - 40..]);
        // The page that lost it is not told that the program ended.
        assert!(!old.try_iter().any(|e| matches!(e, PtyEvent::Exit { .. })));
    }

    #[test]
    fn a_program_without_a_page_runs_on_and_its_end_is_told_later() {
        let _turn = much_output();
        // Far more than the page would be sent without acknowledging it.
        let mut run = Run::start("seq 1 300000; exit 3");
        run.mgr.detach_all();
        let deadline = Instant::now() + Duration::from_secs(20);
        while run.mgr.live_count() > 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(run.mgr.live_count(), 0, "it stopped although nobody was looking");
        assert_eq!(run.mgr.list().len(), 1);
        attach(&mut run);
        run.pump(Duration::from_secs(5), true, |_| false);
        assert!(run.text().ends_with("300000\r\n"));
        assert_eq!(run.exit, Some(Some(3)));
        assert!(run.mgr.list().is_empty());
    }

    #[test]
    fn much_output_right_before_the_end_all_arrives() {
        let _turn = much_output();
        let mut run = Run::start("seq 1 200000");
        // The program is done long before the page has taken it all.
        run.pump(Duration::from_millis(300), false, |_| false);
        let got = run.out.len() as u64;
        run.mgr.ack(&run.id, got);
        run.pump(Duration::from_secs(20), true, |_| false);
        assert_eq!(run.exit, Some(Some(0)));
        assert!(run.text().ends_with("200000\r\n"));
    }

    #[test]
    fn a_handover_keeps_the_program_its_history_and_its_note() {
        let mut run = Run::start("trap 'echo hup' HUP; v=secret; echo ready; while read x; do echo $v-$x; stty size; done; exit 4");
        run.pump(Duration::from_secs(5), true, |r| r.text().contains("ready"));
        let pid = run.mgr.pid(&run.id).unwrap();
        run.mgr.resize(&run.id, 77, 22).unwrap();
        let note = r#"{"title":"Shop","calls":true,"spec":{"kind":"claude"}}"#;
        run.mgr.set_note(&run.id, note.into());
        // Twice: as to the keeper, and back.
        for round in 0..2 {
            let all = run.mgr.hand_over();
            assert_eq!((all.len(), run.mgr.list().len(), run.mgr.live_count()), (1, 0, 0));
            assert!(alive(pid));
            run.mgr = PtyManager::default();
            run.mgr.adopt(all);
            assert_eq!(run.mgr.list()[0].note, note, "with the tick to call");
            assert_eq!((run.mgr.pid(&run.id), run.mgr.live_count()), (Some(pid), 1));
            assert!(run.mgr.is_ours(pid));
            assert_eq!(attach(&mut run), (77, 22));
            run.mgr.write(&run.id, format!("{round}\n").as_bytes()).unwrap();
            run.pump(Duration::from_secs(5), true, |r| r.text().matches("22 77").count() > round);
            assert!(run.text().contains(&format!("secret-{round}")), "{:?}", run.text());
        }
        assert!(run.text().contains("ready") && !run.text().contains("hup"));
        // A new tab does not get the id of one that came back.
        let mut cmd = CommandBuilder::new("/usr/bin/true");
        cmd.cwd("/");
        let epoch = run.mgr.inner.epoch.load(Ordering::SeqCst);
        assert_ne!(run.mgr.spawn(cmd, size(80, 24), String::new(), Box::new(|_| {}), epoch).unwrap().0, run.id);
        // Its end is noticed, and closing works, although it is not a child of this manager.
        run.mgr.write(&run.id, b"\x04").unwrap();
        run.pump(Duration::from_secs(5), true, |_| false);
        assert!(run.exit.is_some());
        assert!(wait_gone(pid, Duration::from_secs(5)));
    }

    #[test]
    fn who_quits_ends_only_what_a_tab_here_has_shown() {
        let (mut run, other) = (Run::start("read x"), Run::start("read x"));
        run.mgr.adopt(other.mgr.hand_over());
        let theirs = run.mgr.list_here().into_iter().find(|t| t.id != run.id).unwrap();
        let (own, pid) = (run.mgr.pid(&run.id).unwrap(), theirs.pid.unwrap());
        run.mgr.is_of_another(&theirs.id);
        assert_eq!(run.mgr.live_own(), [run.id.clone()], "the question before the end names only what ends");
        assert!(run.mgr.kill_own());
        assert!(wait_gone(own, Duration::from_secs(5)));
        assert_eq!(run.mgr.list_here().into_iter().map(|t| t.id).collect::<Vec<_>>(), [theirs.id.clone()]);
        assert!(!wait_gone(pid, Duration::from_millis(300)), "nobody was asked about this one");
        // Once it has a tab here, the question before the end counts it.
        run.id = theirs.id;
        attach(&mut run);
        assert!(!run.mgr.kill_own());
        assert!(wait_gone(pid, Duration::from_secs(5)));
    }

    #[test]
    fn terminals_of_two_tethers_come_together() {
        let (mine, mut other) = (Run::start("read x"), Run::start("printf theirs; read x"));
        other.pump(Duration::from_secs(5), true, |r| r.text().contains("theirs"));
        let (pid, own) = (other.mgr.pid(&other.id).unwrap(), mine.mgr.pid(&mine.id).unwrap());
        // As when both counted from 1.
        let mut theirs = other.mgr.hand_over();
        theirs[0].id = mine.id.clone();
        mine.mgr.adopt(theirs);
        let ids: Vec<String> = mine.mgr.list().into_iter().map(|t| t.id).collect();
        assert_eq!(ids.len(), 2, "{ids:?}");
        assert_eq!(mine.mgr.pid(&mine.id), Some(own), "the one that was here keeps its id");
        let new = ids.iter().find(|i| **i != mine.id).unwrap();
        assert_eq!(mine.mgr.pid(new), Some(pid));
        mine.mgr.kill(new).unwrap();
        assert!(wait_gone(pid, Duration::from_secs(5)));

        // Real ones count from their start, so there nothing has to change.
        let far = PtyManager::default();
        let mut cmd = CommandBuilder::new("/usr/bin/true");
        cmd.cwd("/");
        let (id, _) = far.spawn(cmd, size(80, 24), String::new(), Box::new(|_| {}), 0).unwrap();
        assert!(number(&id) > 1_700_000_000_000, "{id}");
        assert_eq!(mine.mgr.free_id(id.clone()), id);
        assert_eq!(mine.mgr.free_id(mine.id.clone()), format!("pty-{}", number(&id) + 1));
    }

    const FROM_THERE: &str = r#"{"v":1,"spec":{"machine":"peer:ab","kind":"shell","cwd":"/"}}"#;
    const FROM_HERE: &str = r#"{"v":1,"spec":{"machine":"local","kind":"shell","cwd":"/"}}"#;

    #[test]
    fn a_restart_of_the_window_does_not_forget_whose_a_terminal_is() {
        assert!(opened_elsewhere(FROM_THERE));
        assert!(![FROM_HERE, r#"{"spec":{"machine":"box"}}"#, "", "a note"].iter().any(|n| opened_elsewhere(n)));
        let (mine, theirs) = (Run::start("read x"), Run::start("read x"));
        mine.mgr.set_note(&mine.id, FROM_HERE.into());
        theirs.mgr.set_note(&theirs.id, FROM_THERE.into());
        let (own, pid) = (mine.mgr.pid(&mine.id).unwrap(), theirs.mgr.pid(&theirs.id).unwrap());
        // As for an update: into the keeper, and out again in a new process.
        let window = PtyManager::default();
        window.adopt(mine.mgr.hand_over().into_iter().chain(theirs.mgr.hand_over()).collect());
        // Both were pty-1. The other machine still asks for that one, and gets its own.
        assert_eq!(window.pid(&theirs.id), Some(pid));
        assert_eq!(window.list_here().len(), 2);
        assert!(window.kill_own(), "nobody was asked about the other machine's");
        assert!(wait_gone(own, Duration::from_secs(5)));
        assert!(!wait_gone(pid, Duration::from_millis(300)));
        window.kill_all();
        assert!(wait_gone(pid, Duration::from_secs(5)));
    }

    #[test]
    fn a_waiting_program_still_counts_after_a_handover() {
        let mut run = Run::start("printf '\\033]7501;state=blocked\\007up'; read x");
        run.pump(Duration::from_secs(5), true, |r| r.text().contains("up"));
        let all = run.mgr.quits_with_a_port(&run.id, || run.mgr.hand_over());
        run.mgr = PtyManager::default();
        run.mgr.adopt(all);
        let counts = Arc::new(Mutex::new(Vec::new()));
        let c = Arc::clone(&counts);
        run.mgr.on_waiting(move |n| c.lock().unwrap().push(n));
        run.mgr.seen(&run.id);
        assert_eq!(*counts.lock().unwrap(), [1, 0]);
        // Closing a tab that was taken over ends its program.
        let pid = run.mgr.pid(&run.id).unwrap();
        run.mgr.kill(&run.id).unwrap();
        assert!(wait_gone(pid, Duration::from_secs(5)));
    }

    /// A program that can be left: it rests at its prompt.
    const RESTS: &str = "printf '\\033]7501;state=idle\\007'; echo one; read x; echo \"bad-$x\"";

    #[test]
    fn a_program_is_exchanged_under_the_eyes_of_its_page() {
        let mut run = Run::start(RESTS);
        run.pump(Duration::from_secs(5), true, |r| r.text().contains("one\r"));
        run.mgr.resize(&run.id, 70, 21).unwrap();
        let old = run.mgr.pid(&run.id).unwrap();
        assert_eq!(run.mgr.change_to(&run.id, sh("stty size; echo \"tab-$TETHER_TAB\"; read x; exit 7"), "second".into(), || !alive(old)), Ok(true));
        run.pump(Duration::from_secs(5), true, |r| r.text().contains("tab-"));
        let text = run.text();
        assert!(run.exit.is_none() && text.contains("one\r\n") && !text.contains("bad-"), "{text:?}");
        let after = text.split("\x1bc").nth(1).expect("the screen is cleared");
        assert!(after.contains("21 70") && !after.contains("one"), "{text:?}");
        assert_eq!(run.runs, [("second".to_string(), true)]);
        let pid = run.mgr.pid(&run.id).unwrap();
        assert!(pid != old && run.mgr.is_ours(pid) && run.mgr.live_count() == 1);
        assert_eq!(run.mgr.seats().unwrap()[&run.id], old, "the same conversation");
        assert_eq!((run.mgr.list().len(), run.mgr.list()[0].note.as_str(), run.mgr.list()[0].shown), (1, "second", true));
        // Another page finds the new one only, and is told what it is.
        run.runs.clear();
        assert_eq!(attach(&mut run), (70, 21));
        assert!(run.text().contains("tab-") && !run.text().contains("one"), "{:?}", run.text());
        run.mgr.write(&run.id, b"\n").unwrap();
        run.pump(Duration::from_secs(5), true, |_| false);
        // How the new one ended, not the one before.
        assert_eq!((run.exit, run.runs.as_slice()), (Some(Some(7)), &[("second".to_string(), false)][..]));
        assert!(run.mgr.list().is_empty());
    }

    #[test]
    fn a_program_is_exchanged_while_nobody_looks() {
        let mut run = Run::start(RESTS);
        run.pump(Duration::from_secs(5), true, |r| r.text().contains("one\r"));
        run.mgr.detach_all();
        assert_eq!(run.mgr.change_to(&run.id, sh("echo two; exit 3"), String::new(), || true), Ok(true));
        let end = Instant::now() + Duration::from_secs(5);
        while run.mgr.live_count() > 0 && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
        attach(&mut run);
        run.pump(Duration::from_secs(5), true, |_| false);
        assert!(run.text().contains("two") && !run.text().contains("one"), "{:?}", run.text());
        assert_eq!(run.exit, Some(Some(3)));
    }

    #[test]
    fn only_one_that_can_be_left_is_exchanged() {
        let never = || -> CommandBuilder { sh("echo bad-start; read x") };
        let mut works = Run::start("printf '\\033]7501;state=working\\007'; echo up; read x; echo done");
        works.pump(Duration::from_secs(5), true, |r| r.text().contains("up"));
        let mut draft = Run::start(&RESTS.replace("bad-", "done-"));
        draft.pump(Duration::from_secs(5), true, |r| r.text().contains("one\r"));
        draft.mgr.typed(&draft.id, b"h");
        for run in [&mut works, &mut draft] {
            assert_eq!(run.mgr.change_to(&run.id, never(), String::new(), || true), Ok(false));
            run.mgr.write(&run.id, b"\n").unwrap();
            run.pump(Duration::from_secs(5), true, |_| false);
            assert!(run.text().contains("done") && !run.text().contains("bad-start"), "{:?}", run.text());
        }
        assert_eq!(works.mgr.change_to("pty-none", never(), String::new(), || true), Ok(false));
    }

    #[test]
    fn one_that_is_closed_while_it_is_exchanged_stays_closed() {
        let file = std::env::temp_dir().join(format!("tether-change-{}", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let mut run = Run::start(RESTS);
        run.pump(Duration::from_secs(5), true, |r| r.text().contains("one\r"));
        let next = sh(&format!("echo started > '{}'; read x", file.display()));
        let changed = std::thread::scope(|s| {
            let t = s.spawn(|| run.mgr.change_to(&run.id, next, String::new(), || false));
            std::thread::sleep(Duration::from_millis(300));
            run.mgr.kill(&run.id).unwrap();
            t.join().unwrap()
        });
        assert_eq!((changed, run.mgr.live_count(), run.mgr.list().len()), (Ok(false), 0, 0));
        std::thread::sleep(Duration::from_millis(300));
        assert!(!file.exists(), "it started for nobody");
    }

    #[test]
    fn a_handover_waits_for_an_exchange_and_takes_the_new_one_along() {
        let mut run = Run::start(RESTS);
        run.pump(Duration::from_secs(5), true, |r| r.text().contains("one\r"));
        let old = run.mgr.pid(&run.id).unwrap();
        let (mgr, id) = (run.mgr.clone(), run.id.clone());
        let t = std::thread::spawn(move || {
            let began = Instant::now();
            mgr.change_to(&id, sh("read x; exit 5"), "second".into(), || began.elapsed() > Duration::from_millis(700))
        });
        std::thread::sleep(Duration::from_millis(300));
        let all = run.mgr.hand_over();
        assert_eq!(t.join().unwrap(), Ok(true));
        assert_eq!(run.mgr.change_to(&run.id, sh("echo bad"), String::new(), || true), Ok(false));
        run.mgr = PtyManager::default();
        run.mgr.adopt(all);
        let there = run.mgr.list().remove(0);
        assert!(there.note == "second" && there.pid.is_some_and(|p| p != old && alive(p)), "{:?}", there.pid);
        assert_eq!(run.mgr.seat(&run.id), Some(old), "also for the next Tether");
        run.mgr.kill(&run.id).unwrap();
    }

    #[test]
    fn news_waits_for_a_question_at_the_end_of_an_answer() {
        let mut run = Run::start(RESTS);
        run.pump(Duration::from_secs(5), true, |r| r.text().contains("one\r"));
        let (mgr, id) = (run.mgr.clone(), run.id.clone());
        assert_eq!((mgr.held(&id), mgr.held_from_news(&id)), (None, Some(Held::Works)), "nobody has looked yet");
        mgr.rests_long(&id);
        assert_eq!(mgr.held_from_news(&id), None);
        let answer = crate::sessions::LastAnswer { id: "a".into(), at_ms: 1, text: "Green. Shall I merge it?".into() };
        let ask = mgr.asks().put_written(&id, "s", "/w", "Shall I merge it?", &answer).unwrap();
        assert_eq!(mgr.held_from_news(&id), Some(Held::Asks));
        assert!(!mgr.nudge_news(&id, "news"));
        run.pump(Duration::from_millis(300), true, |r| r.text().contains("bad-"));
        assert!(!run.text().contains("news"), "{:?}", run.text());
        assert!(mgr.asks().withdraw(ask) && mgr.nudge_news(&id, "news"));
        run.pump(Duration::from_secs(5), true, |r| r.text().contains("bad-"));
        assert!(run.text().contains("news"));
    }

    #[test]
    fn a_page_that_comes_in_the_middle_of_an_exchange_gets_the_new_one() {
        let mut run = Run::start(RESTS);
        run.pump(Duration::from_secs(5), true, |r| r.text().contains("one\r"));
        let (mgr, id) = (run.mgr.clone(), run.id.clone());
        let free = Arc::new(AtomicBool::new(false));
        let f = Arc::clone(&free);
        let t = std::thread::spawn(move || mgr.change_to(&id, sh("echo two; read x; exit 5"), "second".into(), move || f.load(Ordering::SeqCst)));
        std::thread::sleep(Duration::from_millis(400));
        attach(&mut run);
        free.store(true, Ordering::SeqCst);
        assert_eq!(t.join().unwrap(), Ok(true));
        run.pump(Duration::from_secs(5), true, |r| r.text().contains("two"));
        assert!(run.exit.is_none() && run.runs.contains(&("second".to_string(), true)), "{:?}", run.runs);
        run.mgr.write(&run.id, b"\n").unwrap();
        run.pump(Duration::from_secs(5), true, |_| false);
        assert_eq!(run.exit, Some(Some(5)));
    }

    #[test]
    fn one_that_does_not_listen_is_ended_and_what_cannot_start_is_told() {
        let mut run = Run::start(&format!("trap '' HUP; {}", RESTS.replace("read x", "while :; do read x; sleep 0.1; done")));
        run.pump(Duration::from_secs(5), true, |r| r.text().contains("one\r"));
        let old = run.mgr.pid(&run.id).unwrap();
        let since = Instant::now();
        let mut missing = CommandBuilder::new("/nonexistent/tether-test");
        missing.cwd("/");
        assert!(run.mgr.change_to(&run.id, missing, String::new(), || true).is_err());
        assert!(since.elapsed() >= KILL_GRACE - Duration::from_millis(200) && !alive(old));
        run.pump(Duration::from_secs(5), true, |_| false);
        assert_eq!((run.exit, run.mgr.list().len()), (Some(None), 0));

        // What keeps the session elsewhere: nothing is started beside it.
        let mut run = Run::start(RESTS);
        run.pump(Duration::from_secs(5), true, |r| r.text().contains("one\r"));
        assert!(run.mgr.change_to(&run.id, sh("echo bad-start"), String::new(), || false).is_err());
        run.pump(Duration::from_secs(5), true, |_| false);
        assert!(run.exit.is_some() && !run.text().contains("bad-start"), "{:?}", run.text());
    }

    #[test]
    fn a_signal_death_is_named() {
        let mut run = Run::start("kill -SEGV $$");
        run.pump(Duration::from_secs(10), true, |_| false);
        assert!(run.exit.is_some());
        assert!(run.text().contains("killed by signal: "), "{:?}", run.text());
    }

    #[test]
    fn a_flood_stops_at_the_limit_and_resumes_on_acknowledgement() {
        let _turn = much_output();
        let mut run = Run::start("exec yes 0123456789012345678901234567890123456789");
        let pid = run.mgr.pid(&run.id).expect("pid");
        assert_eq!(run.mgr.live_count(), 1);
        // Nothing is acknowledged: the sender must park.
        let limit = HIGH_WATER + (BATCH_BYTES + READ_CHUNK) as u64;
        run.pump(Duration::from_millis(1500), false, |_| false);
        let got = run.out.len() as u64;
        assert!(got >= HIGH_WATER && got <= limit, "{got} bytes sent without acknowledgement");
        assert_eq!(run.mgr.unacked(&run.id), Some(got));
        // Parked means parked: no more arrives.
        run.pump(Duration::from_millis(300), false, |_| false);
        assert_eq!(run.out.len() as u64, got);
        // Acknowledging lets it run again, and the count never passes the limit.
        run.mgr.ack(&run.id, got);
        let until = Instant::now() + Duration::from_millis(500);
        while Instant::now() < until {
            run.pump(Duration::from_millis(50), true, |_| false);
            assert!(run.mgr.unacked(&run.id).unwrap_or(0) <= limit);
        }
        assert!(run.out.len() as u64 > got + HIGH_WATER, "did not resume");
        // Closing the tab ends the program although the page stopped listening.
        run.mgr.kill(&run.id).unwrap();
        assert!(wait_gone(pid, Duration::from_secs(5)));
        assert_eq!(run.mgr.live_count(), 0);
    }

    #[test]
    fn bulk_output_is_batched_and_complete() {
        let _turn = much_output();
        // About 2 MB in 300,000 lines; the last line must arrive.
        let mut run = Run::start("seq 1 300000");
        let engine = base64::engine::general_purpose::STANDARD;
        let mut events = 0usize;
        let deadline = Instant::now() + Duration::from_secs(60);
        while run.exit.is_none() && Instant::now() < deadline {
            match run.rx.recv_timeout(Duration::from_secs(5)) {
                Ok(PtyEvent::Data { data }) => {
                    let bytes = engine.decode(data).unwrap();
                    run.mgr.ack(&run.id, bytes.len() as u64);
                    run.out.extend_from_slice(&bytes);
                    events += 1;
                }
                Ok(PtyEvent::Replay { .. }) => panic!("a replay nobody asked for"),
                Ok(PtyEvent::Exit { code }) => run.exit = Some(code),
                Ok(PtyEvent::Runs { .. }) => {}
                Ok(PtyEvent::Taken) => panic!("taken by nobody"),
                Err(_) => break,
            }
        }
        assert_eq!(run.exit, Some(Some(0)));
        let text = run.text();
        assert!(text.ends_with("299999\r\n300000\r\n"), "tail {:?}", &text[text.len().saturating_sub(40)..]);
        assert_eq!(text.lines().count(), 300_000);
        // One event per 1,024-byte read would be about 2,300.
        assert!(events < 600, "{events} events for {} bytes", run.out.len());
    }

    #[test]
    fn closing_a_tab_kills_what_ignores_hangup_and_types_nothing() {
        let file = std::env::temp_dir().join(format!("tether-pty-close-{}", std::process::id()));
        let _ = std::fs::remove_file(&file);
        // A raw-mode program that ignores SIGHUP and records every byte it is sent.
        let script = format!(
            "trap '' HUP; stty raw -echo; echo ready; exec dd bs=1 of={} 2>/dev/null",
            ssh::sh_quote(&file.to_string_lossy())
        );
        let mut run = Run::start(&script);
        let pid = run.mgr.pid(&run.id).expect("pid");
        run.pump(Duration::from_secs(10), true, |r| r.text().contains("ready"));
        assert!(run.text().contains("ready"), "{:?}", run.text());
        run.mgr.write(&run.id, b"a").unwrap();
        let wrote = Instant::now();
        while std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0) < 1 {
            assert!(wrote.elapsed() < Duration::from_secs(5), "input never arrived");
            std::thread::sleep(Duration::from_millis(20));
        }

        let closed = Instant::now();
        run.mgr.kill(&run.id).unwrap();
        // Still there right after SIGHUP, gone after the grace period.
        assert!(alive(pid));
        // Another device may show it: for that one it was hung up, not killed.
        run.pump(KILL_GRACE + Duration::from_secs(3), true, |_| false);
        assert_eq!(run.exit, Some(Some(129)));
        assert!(wait_gone(pid, KILL_GRACE + Duration::from_secs(3)), "still running");
        assert!(closed.elapsed() >= KILL_GRACE - Duration::from_millis(200));
        // portable-pty's own writer would have added "\n\x04" on close.
        assert_eq!(std::fs::read(&file).unwrap(), b"a");
        let _ = std::fs::remove_file(&file);
    }

    fn spec(kind: &str, machine: &str, cwd: &str) -> PtySpec {
        PtySpec { machine: machine.into(), kind: kind.into(), cwd: cwd.into(), env_config_dir: None, args: None, by: None, cols: 80, rows: 24 }
    }

    #[test]
    fn what_tether_has_sent_counts_as_typed_until_the_program_works() {
        let mut r = Run::start("stty -echo; printf '\\033]7501;state=idle\\007'; echo idle; read a; echo sent; read b; printf '\\033]7501;state=working\\007\\033]7501;state=done\\007'; echo over; read c");
        r.pump(Duration::from_secs(5), true, |r| r.text().contains("idle"));
        assert!(r.mgr.nudge(&r.id, "one"));
        r.pump(Duration::from_secs(5), true, |r| r.text().contains("sent"));
        // Nothing proves yet that the Enter was taken: the words may still stand there.
        assert_eq!(r.mgr.held(&r.id), Some(Held::Typed));
        assert!(!r.mgr.nudge(&r.id, "two") && !r.mgr.leavable(&r.id, true));
        r.mgr.write(&r.id, b"\r").unwrap();
        r.pump(Duration::from_secs(5), true, |r| r.text().contains("over"));
        assert!(r.mgr.held(&r.id).is_none() && r.mgr.leavable(&r.id, false));
    }

    #[test]
    fn a_session_that_may_not_have_tools_starts_without_them() {
        let refuses = |code: u8| Start {
            cmd: sh(&format!("printf '\\033[31m--mcp-config is disabled by your organization, see (disableSide\\r\\nloadFlags)'; exit {code}")),
            plain: Some(Plain { account: Some("/work".into()), first: First::default(), cmd: sh("echo plain; read x; exit 5") }),
            view: false,
            first: First::default(),
            tells: None,
        };
        let mut run = Run::start("exit 0");
        let mut start = |cmd: Start| {
            let (tx, rx) = mpsc::channel();
            let (id, _) = run.mgr.spawn(cmd, size(80, 24), "note".into(), Box::new(move |e| drop(tx.send(e))), 0).unwrap();
            (run.id, run.rx, run.exit) = (id, rx, None);
            run.out.clear();
            run.runs.clear();
            run.pump(Duration::from_secs(10), true, |r| r.text().contains("plain"));
            (run.exit, run.text())
        };
        // Another end is the end, whatever stood there.
        let (exit, text) = start(refuses(2));
        assert!(exit == Some(Some(2)) && !text.contains("plain"), "{text:?}");
        assert_eq!(start(sh("echo 'disableSideloadFlags --mcp-config'; exit 1").into()).0, Some(Some(1)), "it had none of ours");
        let (exit, text) = start(refuses(1));
        assert!(exit.is_none() && text.contains("plain"), "{text:?}");
        assert!(lock(&run.mgr.inner.refused).contains(&Some("/work".to_string())), "the next one is not refused first");
        run.mgr.write(&run.id, b"\n").unwrap();
        run.pump(Duration::from_secs(5), true, |_| false);
        assert_eq!((run.exit, run.mgr.live_count()), (Some(Some(5)), 0));
    }

    #[test]
    fn a_terminal_of_the_next_tether_has_no_name_of_an_old_one() {
        let old = PtyManager::default();
        let names: Vec<String> = (0..3).map(|_| old.inner.name()).collect();
        std::thread::sleep(Duration::from_millis(20));
        assert!(!names.contains(&PtyManager::default().inner.name()));
    }

    #[test]
    fn a_terminal_tells_that_it_has_stopped_asking() {
        let says = |state: &str| format!("printf '\\033]7501;state={state}\\007'");
        let mut r = Run::start(&format!("stty -echo; {0}; echo first; read a; {1}; {0}; echo second; read b; {1}; echo over; read c", says("blocked"), says("working")));
        let ask = crate::ask::Ask { tab: Some(r.id.clone()), session: "none".into(), ..Default::default() };
        let look = |r: &Run| { let l = r.mgr.look(&ask); (l.asks, l.left) };
        r.pump(Duration::from_secs(5), true, |r| r.text().contains("first"));
        assert_eq!(look(&r), (Some(true), 0));
        r.mgr.write(&r.id, b"\r").unwrap();
        r.pump(Duration::from_secs(5), true, |r| r.text().contains("second"));
        assert_eq!(look(&r), (Some(true), 1), "it asks again, but that is another question");
        r.mgr.write(&r.id, b"\r").unwrap();
        r.pump(Duration::from_secs(5), true, |r| r.text().contains("over"));
        assert_eq!(look(&r), (Some(false), 2));
        assert_eq!(r.mgr.look(&crate::ask::Ask::default()), Default::default(), "nobody knows without a terminal");
    }

    #[test]
    fn two_texts_at_once_do_not_become_one() {
        let mut r = Run::start("stty -echo; printf '\\033]7501;state=idle\\007'; echo idle; read a; echo \"got-$a.\"");
        r.pump(Duration::from_secs(5), true, |r| r.text().contains("idle"));
        let other = || assert!(!r.mgr.nudge(&r.id, "two") && r.mgr.hand(&r.id, "three").is_err() && r.mgr.say(&r.id, "four").is_err());
        assert_eq!(r.mgr.say_and(&r.id, "one", other), Ok(true));
        assert!(!lock(&lock(&r.mgr.inner.entries)[&r.id].line).saying);
        r.pump(Duration::from_secs(5), true, |r| r.text().contains("got-"));
        assert!(r.text().contains("one") && !["two", "three", "four"].iter().any(|w| r.text().contains(w)), "{:?}", r.text());
    }

    #[test]
    fn a_session_that_is_being_opened_is_not_opened_twice() {
        let mgr = PtyManager::default();
        let args = |s: &str| s.split(' ').map(String::from).collect::<Vec<_>>();
        let (one, other) = ("0c0c0c0c-0000-4000-8000-000000000001", "0c0c0c0c-0000-4000-8000-000000000002");
        let resume = |id: &str| args(&format!("--resume {id}"));
        let first = mgr.reserve("local", &resume(one)).unwrap();
        assert!(first.is_some() && mgr.reserve("local", &resume(one)).is_err());
        assert_eq!(mgr.change("pty-none", PtySpec { args: Some(resume(one)), ..spec("claude", "local", "/") }, String::new(), || true), Ok(false));
        assert!(mgr.reserve("local", &resume(other)).unwrap().is_some());
        for free in [mgr.reserve("vm", &resume(one)), mgr.reserve("local", &args(&format!("--resume {one} --fork-session"))), mgr.reserve("local", &args("--model opus"))] {
            assert!(free.unwrap().is_none());
        }
        drop(first);
        // It has its terminal now, and Claude has not said yet that it runs.
        let id = mgr.run_sh("exec sleep 1000");
        let note = |args: &[String]| serde_json::json!({ "v": 1, "pane": "claude", "key": "k", "title": "T", "spec": { "machine": "local", "kind": "claude", "cwd": "/", "args": args } }).to_string();
        mgr.set_note(&id, note(&resume(one)));
        assert!(mgr.reserve("local", &resume(one)).is_err());
        // Now it has, and whoever clicks may not know yet. Also where it was opened as a new one.
        let pid = mgr.pid(&id).unwrap();
        let says = |s: &str| vec![(1, other.to_string()), (pid, s.to_string())];
        assert!(mgr.has(one, || says(one)) && !mgr.has(one, || says(other)), "it can go on with another one");
        mgr.set_note(&id, note(&args("--model opus")));
        assert!(mgr.has(one, || says(one)) && !mgr.has(one, Vec::new));
        mgr.set_note(&id, note(&resume(other)));
        assert!(mgr.reserve("local", &resume(one)).unwrap().is_some());
        mgr.kill_all();
        assert!(!mgr.has(one, || says(one)), "one that was closed holds nothing up");
        assert!(mgr.reserve("local", &resume(other)).unwrap().is_some());
    }

    #[test]
    fn a_session_waits_for_its_old_program_to_end() {
        let mgr = PtyManager::default();
        let id = mgr.run_sh("exec sleep 1000");
        let pid = mgr.pid(&id).unwrap();
        mgr.kill(&id).unwrap();
        // What Claude says of its processes, for so many looks.
        let left = std::cell::Cell::new(3);
        let live = || {
            left.set(left.get() - 1);
            if left.get() > 0 { vec![pid] } else { vec![] }
        };
        assert!(!mgr.has_ended(|| vec![pid], Duration::from_millis(150)), "it is still there");
        assert!(mgr.has_ended(live, Duration::from_secs(20)) && left.get() == 0);
        assert!(mgr.has_ended(|| vec![1], Duration::ZERO), "somebody else's is not waited for");
    }

    #[test]
    fn a_sign_in_that_is_still_open_somewhere_is_not_given_up() {
        let mgr = PtyManager::default();
        let id = mgr.run_sh("exec sleep 1000");
        mgr.set_note(&id, serde_json::json!({ "spec": { "machine": "local", "kind": "claude", "envConfigDir": "/w", "args": ["auth", "login"] } }).to_string());
        assert!(signing_in(&mgr.inner.entries, "/w") && !signing_in(&mgr.inner.entries, ""));
        mgr.kill(&id).unwrap();
        assert!(!signing_in(&mgr.inner.entries, "/w"));
    }

    /// The terminal stays open for what the program left behind, and the tab must not.
    #[test]
    fn a_program_ends_though_something_it_started_runs_on() {
        let mgr = PtyManager::default();
        let id = mgr.run_sh("trap '' HUP; sleep 20 & echo last; exit 0");
        let end = Instant::now() + Duration::from_secs(6);
        while mgr.doing(&id) != Some(Doing::Ended) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(mgr.doing(&id), Some(Doing::Ended));
        let shown = String::from_utf8_lossy(&lock(&lock(&mgr.inner.entries)[&id].line).history.replay()).into_owned();
        assert!(shown.contains("last"), "{shown:?}");
    }

    /// The three ways to open one, all refused with the same words.
    fn refused(mgr: &PtyManager, spec: PtySpec) -> String {
        let all = [
            mgr.open(spec.clone(), String::new(), Box::new(|_| {})).unwrap_err(),
            mgr.open_page(spec.clone(), String::new(), Box::new(|_| {})).err().unwrap(),
            mgr.open_unseen(spec, String::new()).unwrap_err(),
        ];
        assert!(all.iter().all(|e| *e == all[0]), "{all:?}");
        assert_eq!(mgr.live_count(), 0);
        all[0].clone()
    }

    #[test]
    fn a_shared_terminal_refuses_a_persona() {
        for machine in ["local", "vm"] {
            assert_eq!(refused(&PtyManager::default(), spec("persona", machine, "/")), "A persona is opened in its own tab only.");
        }
    }

    #[test]
    fn a_session_in_its_home_is_refused() {
        let root = crate::machines::tests::temp_dir("pty-persona");
        let home = root.join("tether/persona/home");
        std::fs::create_dir_all(&home).unwrap();
        std::os::unix::fs::symlink(&home, root.join("link")).unwrap();
        let at = |p: &str| root.join(p).to_string_lossy().into_owned();
        for kind in ["claude", "shell"] {
            for cwd in [at("tether/persona/home"), at("tether/persona/home/"), at("link"), at("tether/persona/../persona/home")] {
                assert_eq!(refused(&PtyManager::default(), spec(kind, "local", &cwd)), "This folder belongs to the persona.", "{cwd}");
            }
            assert_eq!(refused(&PtyManager::default(), spec(kind, "vm", "/home/me/.config/tether/persona/home")), "This folder belongs to the persona.");
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn the_hidden_terminals_take_only_a_persona() {
        for kind in ["claude", "shell", "other"] {
            assert_eq!(refused(&PtyManager::hidden(), spec(kind, "local", "/")), "Only a persona runs here.");
        }
        // Not over ssh either.
        assert_eq!(PtyManager::hidden().open_unseen(spec("persona", "vm", "/"), String::new()).unwrap_err(), "A persona runs on this computer only.");
    }

    #[test]
    fn a_hidden_terminal_is_in_no_list() {
        let (shared, hidden) = (PtyManager::default(), PtyManager::hidden());
        let counts = Arc::new(Mutex::new(Vec::new()));
        let c = Arc::clone(&counts);
        shared.on_waiting(move |n| lock(&c).push(n));
        let id = hidden.run_sh("printf '\\033]7501;state=blocked:app=x\\007'; exec sleep 1000");
        let pid = hidden.pid(&id).unwrap();
        let end = Instant::now() + Duration::from_secs(10);
        while !hidden.waiting().contains(&id) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
        // It is there, it asks something, and it has no name that a tab could have.
        assert!(hidden.waiting().contains(&id));
        assert!(id.starts_with("persona-"), "{id}");
        assert_eq!(hidden.live_here(), [id.clone()]);

        assert!(shared.list().is_empty() && shared.list_here().is_empty() && shared.running_on("local").unwrap().is_empty());
        assert!(shared.live_here().is_empty() && shared.waiting().is_empty() && lock(&counts).is_empty());
        assert_eq!((shared.live_count(), shared.doing(&id), shared.pid(&id)), (0, None, None));
        assert!(crate::shelf::by_tab(&shared, &id).is_none());
        // Nor can it be shown, typed to, told something, handed on or ended from there.
        assert!(shared.attach(&id, Box::new(|_| {})).is_err());
        assert!(shared.write(&id, b"x").is_err());
        assert!(shared.say(&id, "x").is_err() && !shared.nudge(&id, "x"));
        assert!(shared.hand_over().is_empty());
        let _ = shared.kill(&id);
        shared.kill_all();
        std::thread::sleep(Duration::from_millis(200));
        assert!(alive(pid));
        hidden.kill_all();
        assert!(wait_gone(pid, Duration::from_secs(5)));
    }

    /// The line of a paired machine breaks just as the sender looks whether anybody is there.
    #[cfg(unix)]
    #[test]
    fn a_page_that_goes_never_takes_the_terminal_with_it() {
        let mgr = PtyManager::default();
        let mut cmd = CommandBuilder::new("/bin/cat");
        cmd.env_clear();
        cmd.cwd("/");
        let (id, _) = mgr.spawn(cmd, size(80, 24), String::new(), Box::new(|_| {}), mgr.inner.epoch.load(Ordering::SeqCst)).unwrap();
        for n in 0..10 {
            // Its sender has shown what there was, and waits here.
            let (shown, waits) = mpsc::channel();
            let (go, goes) = mpsc::channel::<()>();
            let goes = Mutex::new(goes);
            let page = mgr
                .attach_page(&id, Box::new(move |e| {
                    if matches!(e, PtyEvent::Runs { .. }) {
                        let _ = shown.send(());
                        let _ = lock(&goes).recv();
                    }
                }))
                .unwrap_or_else(|e| panic!("after {n} pages: {e}"));
            waits.recv_timeout(Duration::from_secs(10)).unwrap();
            // It comes to ask whether the page is still there, and only then the page goes. Both wait for this.
            let held = lock(&page.0.state);
            go.send(()).unwrap();
            std::thread::sleep(Duration::from_millis(20));
            std::thread::scope(|s| {
                s.spawn(|| mgr.leave(&id, &page));
                std::thread::sleep(Duration::from_millis(20));
                drop(held);
            });
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(mgr.live_here(), [id]);
        mgr.kill_all();
    }

    #[test]
    fn kill_all_ends_every_tab() {
        let mgr = PtyManager::default();
        let mut pids = Vec::new();
        for _ in 0..3 {
            let mut cmd = CommandBuilder::new("/bin/sh");
            cmd.args(["-c", "sleep 1000"]);
            cmd.env_clear();
            cmd.env("PATH", "/usr/bin:/bin");
            cmd.cwd("/");
            let (id, _) = mgr.spawn(cmd, size(80, 24), String::new(), Box::new(|_| {}), mgr.inner.epoch.load(Ordering::SeqCst)).unwrap();
            pids.push(mgr.pid(&id).expect("pid"));
        }
        assert_eq!(mgr.live_count(), 3);
        mgr.kill_all();
        assert_eq!(mgr.live_count(), 0);
        for pid in pids {
            assert!(wait_gone(pid, Duration::from_secs(5)), "{pid} survived kill_all");
        }
    }

    #[cfg(unix)]
    #[test]
    fn one_without_a_page_outlives_a_reload_but_not_the_end() {
        let mgr = PtyManager::default();
        let open = |since| {
            let mut cmd = CommandBuilder::new("/bin/sh");
            cmd.args(["-c", "sleep 1000"]);
            cmd.env_clear();
            cmd.env("PATH", "/usr/bin:/bin");
            cmd.cwd("/");
            mgr.spawn_for(cmd, size(80, 24), String::new(), Shows::Nobody, Since::End(since)).map(|(id, _)| id)
        };
        let since = mgr.inner.ends.load(Ordering::SeqCst);
        mgr.detach_all();
        let id = open(since).unwrap();
        assert_eq!(mgr.live_here(), [id]);
        mgr.kill_all();
        assert!(open(since).is_err());
        assert_eq!(mgr.live_count(), 0);
    }

    #[test]
    fn an_open_that_began_before_kill_all_is_not_kept() {
        let mgr = PtyManager::default();
        let before = mgr.inner.epoch.load(Ordering::SeqCst);
        // The page reloads while this open is still building its command.
        mgr.kill_all();
        let pid_file = std::env::temp_dir().join(format!("tether-epoch-{}", std::process::id()));
        let _ = std::fs::remove_file(&pid_file);
        let mut cmd = CommandBuilder::new("/bin/sh");
        cmd.args(["-c", &format!("echo $$ > '{}'; exec sleep 1000", pid_file.display())]);
        cmd.env_clear();
        cmd.env("PATH", "/usr/bin:/bin");
        cmd.cwd("/");
        let got = mgr.spawn(cmd, size(80, 24), String::new(), Box::new(|_| {}), before);
        assert_eq!(got.err().as_deref(), Some("the page was reloaded"));
        assert_eq!(mgr.live_count(), 0);
        let deadline = Instant::now() + Duration::from_secs(5);
        let pid = loop {
            if let Some(p) = std::fs::read_to_string(&pid_file).ok().and_then(|t| t.trim().parse::<u32>().ok()) {
                break Some(p);
            }
            if Instant::now() > deadline {
                break None;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let _ = std::fs::remove_file(&pid_file);
        // The child may be ended before it got to write its pid; then nothing is left to check.
        if let Some(pid) = pid {
            assert!(wait_gone(pid, Duration::from_secs(5)), "{pid} survived");
        }
    }
    }

    #[test]
    fn flow_parks_the_sender_until_the_page_acknowledges() {
        let flow = Arc::new(Flow::default());
        assert!(flow.admit(HIGH_WATER));
        assert_eq!(flow.unacked(), HIGH_WATER);

        let (tx, rx) = mpsc::channel();
        let f = Arc::clone(&flow);
        let t = std::thread::spawn(move || {
            tx.send(f.admit(10)).unwrap();
        });
        assert!(rx.recv_timeout(Duration::from_millis(100)).is_err(), "sent past the limit");
        flow.ack(1);
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(true));
        t.join().unwrap();
        assert_eq!(flow.unacked(), HIGH_WATER + 9);

        // More acknowledged than sent does not go negative.
        flow.ack(u64::MAX);
        assert_eq!(flow.unacked(), 0);
    }

    #[test]
    fn closing_releases_a_parked_sender() {
        let flow = Arc::new(Flow::default());
        assert!(flow.admit(HIGH_WATER));
        let f = Arc::clone(&flow);
        let t = std::thread::spawn(move || f.admit(10));
        std::thread::sleep(Duration::from_millis(50));
        flow.close();
        assert!(!t.join().unwrap());
        assert!(!flow.admit(1));
    }
}

/// Real programs in a pseudoconsole.
#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;

    struct Run {
        mgr: PtyManager,
        id: String,
        rx: mpsc::Receiver<PtyEvent>,
        out: Vec<u8>,
        exit: Option<Option<i32>>,
    }

    impl Run {
        fn start(line: &str) -> Run {
            Run::of("cmd.exe", &["/d", "/q", "/c", line])
        }

        fn of(program: &str, args: &[&str]) -> Run {
            let mut cmd = CommandBuilder::new(program);
            cmd.args(args);
            cmd.env_clear();
            for (k, v) in util::base_env() {
                cmd.env(k, v);
            }
            cmd.cwd(util::home());
            let mgr = PtyManager::default();
            let (tx, rx) = mpsc::channel();
            let (id, _) = mgr.spawn(cmd, size(80, 24), String::new(), Box::new(move |e| drop(tx.send(e))), 0).unwrap();
            Run { mgr, id, rx, out: Vec::new(), exit: None }
        }

        fn pump(&mut self, secs: u64, until: impl Fn(&Run) -> bool) {
            let deadline = Instant::now() + Duration::from_secs(secs);
            while self.exit.is_none() && !until(self) {
                match self.rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                    Ok(PtyEvent::Data { data }) => {
                        let bytes = base64::engine::general_purpose::STANDARD.decode(data).unwrap();
                        self.mgr.ack(&self.id, bytes.len() as u64);
                        self.out.extend(bytes);
                        // The console asks where the cursor is and waits for the page's answer.
                        if self.out.ends_with(b"\x1b[6n") {
                            self.mgr.write(&self.id, b"\x1b[1;1R").unwrap();
                        }
                    }
                    Ok(PtyEvent::Exit { code }) => self.exit = Some(code),
                    Ok(PtyEvent::Runs { .. }) => {}
                    Ok(_) => panic!("not asked for"),
                    Err(_) => break,
                }
            }
        }

        fn text(&self) -> String {
            String::from_utf8_lossy(&self.out).into_owned()
        }
    }

    /// As after a crash, or when it goes on at a limit while its tab is closed.
    #[test]
    fn a_program_that_nobody_shows_begins_all_the_same() {
        for mgr in [PtyManager::default(), PtyManager::hidden()] {
            let file = std::env::temp_dir().join(format!("tether-unseen-{}-{}", std::process::id(), mgr.inner.hidden));
            let _ = std::fs::remove_file(&file);
            let mut cmd = CommandBuilder::new("cmd.exe");
            cmd.args(["/d", "/q", "/c", &format!("echo began> {}", file.display())]);
            cmd.env_clear();
            for (k, v) in util::base_env() {
                cmd.env(k, v);
            }
            cmd.cwd(util::home());
            mgr.spawn_for(cmd, size(80, 24), String::new(), Shows::Nobody, Since::Page(0)).unwrap();
            let began = (0..200).any(|_| {
                std::thread::sleep(Duration::from_millis(50));
                std::fs::read_to_string(&file).is_ok_and(|t| t.contains("began"))
            });
            assert!(began, "it still waits for somebody to say where the cursor is");
            mgr.kill_all();
            let _ = std::fs::remove_file(&file);
        }
    }

    fn gone(pid: u32) -> bool {
        (0..160).any(|_| {
            std::thread::sleep(Duration::from_millis(50));
            !crate::os::alive(pid)
        })
    }

    /// Claude has never been seen to report there what it does, so only its own file speaks.
    #[test]
    fn the_window_hears_of_a_session_whose_terminal_says_nothing() {
        use crate::talk::State;
        let root = std::env::temp_dir().join(format!("tether-silent-{}", std::process::id()));
        let file = root.join("sessions/7.json");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let mut run = Run::start("echo up& set /p x=");
        run.pump(20, |r| r.text().contains("up"));
        run.mgr.set_note(&run.id, serde_json::json!({ "title": "Shop", "spec": { "kind": "claude", "cwd": "/w" } }).to_string());
        let told = Arc::new(Mutex::new(Vec::new()));
        let t = Arc::clone(&told);
        run.mgr.on_doing(move |_, state, beside| lock(&t).push((state, beside)));
        lock(&run.mgr.inner.places).insert(run.id.clone(), Arc::new(Mutex::new(crate::standing::Place::at(run.mgr.pid(&run.id), file.clone()))));
        for status in ["busy", "busy", "waiting", "shell", "idle"] {
            std::fs::write(&file, serde_json::json!({ "sessionId": "0b0f6c1e-7a52-4d0e-9a51-3f0a8f0e1c12", "cwd": "/w", "status": status, "version": "2.1.358" }).to_string()).unwrap();
            assert!(run.mgr.unclear().unwrap().contains(&run.id), "it is looked at all the while");
            run.mgr.look_now(&run.id, false);
        }
        assert_eq!(*lock(&told), [(State::Answers, false), (State::Asks, false), (State::Prompt, true), (State::Prompt, false)]);
        run.mgr.kill(&run.id).unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The page makes "finished" of a turn that was told to answer and then to be at its prompt. Here the
    /// program in the console writes its file by itself, as Claude does, and nobody else says anything.
    #[test]
    fn a_turn_that_ends_is_told_once_although_the_terminal_says_nothing() {
        use crate::talk::State;
        let root = std::env::temp_dir().join(format!("tether-turn-{}", std::process::id()));
        std::fs::create_dir_all(root.join("sessions")).unwrap();
        for status in ["busy", "idle"] {
            std::fs::write(root.join(status), serde_json::json!({ "sessionId": "0b0f6c1e-7a52-4d0e-9a51-3f0a8f0e1c13", "cwd": "/w", "status": status, "version": "2.1.358" }).to_string()).unwrap();
        }
        let at = root.display();
        let says = |status: &str| format!("copy /y {at}\\{status} {at}\\new >nul& move /y {at}\\new {at}\\sessions\\7.json >nul");
        let mut run = Run::start(&format!("{}& echo up& set /p x=& {}& ping -n 4 127.0.0.1 >nul& {}& echo over& set /p y=", says("idle"), says("busy"), says("idle")));
        run.pump(20, |r| r.text().contains("up"));
        run.mgr.set_note(&run.id, serde_json::json!({ "title": "Shop", "spec": { "kind": "claude", "cwd": "/w" } }).to_string());
        let told = Arc::new(Mutex::new(Vec::new()));
        let t = Arc::clone(&told);
        run.mgr.on_doing(move |_, state, beside| lock(&t).push((state, beside)));
        let place = crate::standing::Place::at(run.mgr.pid(&run.id), root.join("sessions/7.json"));
        lock(&run.mgr.inner.places).insert(run.id.clone(), Arc::new(Mutex::new(place)));
        run.mgr.look_now(&run.id, false);
        run.mgr.write(&run.id, b"go\r").unwrap();
        let end = Instant::now() + Duration::from_secs(30);
        while !run.text().contains("over") && Instant::now() < end {
            run.pump(1, |r| r.text().contains("over"));
            run.mgr.look_now(&run.id, false);
        }
        for _ in 0..3 {
            run.mgr.look_now(&run.id, false);
        }
        assert_eq!(*lock(&told), [(State::Prompt, false), (State::Answers, false), (State::Prompt, false)], "{:?}", run.text());
        assert_eq!(run.mgr.unclear().map(|all| all.contains(&run.id)), Some(true), "its terminal has said nothing");
        run.mgr.kill(&run.id).unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn output_and_exit_code_arrive() {
        let mut run = Run::start("echo one-%OS%& exit 7");
        run.pump(20, |_| false);
        assert!(run.text().contains("one-Windows_NT"), "{:?}", run.text());
        assert_eq!(run.exit, Some(Some(7)));
        assert_eq!(run.mgr.live_count(), 0);
    }

    #[test]
    fn typing_reaches_the_program_and_its_children_are_ours() {
        let mut run = Run::start("set /p x=ready& call echo got-%^x%& ping -n 60 127.0.0.1 >nul");
        run.pump(20, |r| r.text().contains("ready"));
        run.mgr.resize(&run.id, 100, 30).unwrap();
        run.mgr.write(&run.id, b"abc\r").unwrap();
        run.pump(20, |r| r.text().contains("got-abc"));
        assert!(run.text().contains("got-abc"), "{:?}", run.text());
        let pid = run.mgr.pid(&run.id).unwrap();
        assert!(run.mgr.is_ours(pid) && !run.mgr.is_ours(std::process::id()));
        assert_eq!(remote::parent_pid(pid), Some(std::process::id()));
        // Closing the tab ends what runs in it.
        run.mgr.kill(&run.id).unwrap();
        assert!(gone(pid));
    }

    /// Whether Ctrl+C counts belongs to the whole process, and a program takes it over as it starts. So one test
    /// must not switch it off while the other one starts its program.
    fn without_ctrl_c() -> MutexGuard<'static, ()> {
        static ALONE: Mutex<()> = Mutex::new(());
        let alone = lock(&ALONE);
        // SAFETY: only takes numbers. As in a program that `os::spawn_free` has started.
        unsafe { windows_sys::Win32::System::Console::SetConsoleCtrlHandler(None, 1) };
        alone
    }

    #[test]
    fn ctrl_c_stops_a_program_also_in_a_tether_that_was_started_without_it() {
        let _alone = without_ctrl_c();
        let mut run = Run::start("ping -n 60 127.0.0.1");
        run.pump(20, |r| r.text().contains("TTL="));
        assert!(run.text().contains("TTL="), "{:?}", run.text());
        run.mgr.write(&run.id, b"\x03").unwrap();
        run.pump(20, |_| false);
        assert!(run.exit.is_some(), "it goes on: {:?}", run.text());
    }

    #[test]
    fn ctrl_c_stops_what_a_shell_runs_and_what_that_runs_and_the_shell_stays() {
        let _alone = without_ctrl_c();
        let mut run = Run::of("powershell.exe", &["-NoLogo", "-NoProfile"]);
        run.pump(60, |r| r.text().contains("PS "));
        for (n, line) in ["ping -n 60 127.0.0.1", "cmd /d /c cmd /d /c ping -n 60 127.0.0.1"].into_iter().enumerate() {
            let from = run.text().len();
            run.mgr.write(&run.id, format!("{line}\r").as_bytes()).unwrap();
            run.pump(30, |r| r.text()[from..].contains("TTL="));
            assert!(run.text()[from..].contains("TTL="), "{line} did not start: {:?}", run.text());
            let at = run.text().len();
            run.mgr.write(&run.id, b"\x03").unwrap();
            // What is typed before its prompt is back, a shell of Windows throws away with the rest.
            run.pump(20, |r| r.text()[at..].contains("PS "));
            assert!(run.text()[at..].contains("PS "), "{line} goes on: {:?}", run.text());
            // As a sum: what is typed is on the screen too.
            run.mgr.write(&run.id, format!("echo stands-$({n}+40)-\r").as_bytes()).unwrap();
            let want = format!("stands-{}-", n + 40);
            run.pump(20, |r| r.text().contains(&want));
            assert!(run.exit.is_none() && run.text().contains(&want), "{line}: {:?}, {:?}", run.exit, run.text());
        }
        run.mgr.kill(&run.id).unwrap();
    }

    #[test]
    fn everything_shown_right_before_the_end_arrives() {
        let mut run = Run::start("(for /l %i in (1,1,3000) do @echo line-%i)");
        run.pump(60, |_| false);
        assert_eq!(run.exit, Some(Some(0)));
        assert!(run.text().contains("line-3000"));
    }

    #[test]
    fn a_new_page_sees_what_was_shown() {
        let mut run = Run::start("echo before& set /p x=");
        run.pump(20, |r| r.text().contains("before"));
        run.mgr.detach_all();
        let (tx, rx) = mpsc::channel();
        run.mgr.attach(&run.id, Box::new(move |e| drop(tx.send(e)))).unwrap();
        let Ok(PtyEvent::Replay { data, .. }) = rx.recv_timeout(Duration::from_secs(10)) else { panic!("no replay") };
        let shown = base64::engine::general_purpose::STANDARD.decode(data).unwrap();
        assert!(String::from_utf8_lossy(&shown).contains("before"));
        run.mgr.kill(&run.id).unwrap();
    }

    #[test]
    fn a_program_is_exchanged_under_the_eyes_of_its_page() {
        let mut run = Run::start("echo before& set /p x=");
        run.pump(20, |r| r.text().contains("before"));
        lock(&lock(&run.mgr.inner.entries)[&run.id].line).state = Some(State::Idle);
        let old = run.mgr.pid(&run.id).unwrap();
        let mut cmd = CommandBuilder::new("cmd.exe");
        cmd.args(["/d", "/q", "/c", "echo after& exit 7"]);
        cmd.env_clear();
        for (k, v) in util::base_env() {
            cmd.env(k, v);
        }
        cmd.cwd(util::home());
        assert_eq!(run.mgr.change_to(&run.id, cmd, "second".into(), || true), Ok(true));
        assert!(!crate::os::alive(old));
        assert_eq!(run.mgr.seat(&run.id), Some(old));
        run.pump(20, |_| false);
        assert!(run.text().contains("after"), "{:?}", run.text());
        assert_eq!(run.exit, Some(Some(7)));
    }

    #[test]
    fn terminals_outlive_the_tether_that_started_them() {
        let mut run = Run::start("echo before& set /p x=& call echo got-%^x%& set /p y=");
        run.pump(20, |r| r.text().contains("before"));
        run.mgr.set_note(&run.id, "the note".into());
        let pid = run.mgr.pid(&run.id).unwrap();
        run.mgr.quits_with_a_port(&run.id, || run.mgr.leave_all());
        assert_eq!(run.mgr.live_count(), 0);

        let next = PtyManager::default();
        let until = Instant::now() + Duration::from_secs(5);
        while next.live_count() == 0 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(50));
            // The other tests' terminals are busy.
            let found = crate::hold::all(&crate::hold::tests::dir()).into_iter().filter_map(|a| crate::hold::Held::attach(a).ok());
            let (mine, others): (Vec<_>, Vec<_>) = found.partition(|(_, about)| about.pid == Some(pid));
            others.iter().for_each(|(h, _)| h.leave());
            next.adopt_held(mine);
        }
        let all = next.list_here();
        assert_eq!((all.len(), all[0].note.as_str(), all[0].pid), (1, "the note", Some(pid)));
        assert!(next.is_ours(pid));
        assert!(!lock(&lock(&next.inner.entries)[&all[0].id].line).touched, "nothing was typed");
        let (tx, rx) = mpsc::channel();
        next.attach(&all[0].id, Box::new(move |e| drop(tx.send(e)))).unwrap();
        let mut again = Run { mgr: next, id: all[0].id.clone(), rx, out: Vec::new(), exit: None };
        let Ok(PtyEvent::Replay { data, .. }) = again.rx.recv_timeout(Duration::from_secs(10)) else { panic!("no replay") };
        let shown = base64::engine::general_purpose::STANDARD.decode(data).unwrap();
        assert!(String::from_utf8_lossy(&shown).contains("before"));
        again.mgr.write(&again.id, b"abc\r").unwrap();
        again.pump(20, |r| r.text().contains("got-abc"));
        assert!(again.text().contains("got-abc"), "{:?}", again.text());
        again.mgr.kill(&again.id).unwrap();
        assert!(gone(pid));
    }

    #[test]
    fn the_usual_shell_starts() {
        let (shell, arg) = util::shell(&util::base_env());
        assert!(Path::new(&shell).is_file(), "{shell}");
        assert_eq!(arg, "-NoLogo");
        assert!(crate::util::login_env_captured());
    }
}
