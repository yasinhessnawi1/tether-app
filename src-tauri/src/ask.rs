//! What Claude asks the person, for everywhere they can answer it outside the terminal.
//!
//! Claude runs `tether --ask` as a hook when it asks for permission or has a question, and shows
//! the same thing in its terminal. The helper hands the question to the Tether that is running
//! and waits. Whichever is answered first counts: Claude ends the helper when the person answers
//! in the terminal, and that withdraws the question here.
//!
//! Nothing here decides anything. Without a click, without Tether, or when anything goes wrong,
//! the helper says nothing, and Claude waits in its terminal as it always did.
//!
//! One kind comes without a helper: a session that ends its answer with "Shall I ...?" rests like
//! one that is done, and `written` puts its question here. It takes the person's own words only,
//! and they are typed at its prompt.
//!
//! An answer that was sent is not yet one that was taken: Claude can ignore a yes, as for the removal
//! of an important folder in auto mode. So the card stays, marked as sent, until nobody says any more
//! that Claude asks. When Claude still asks, the card says that too (`follow`).
//!
//! The form of a tool server (`form`) is another hook, and Claude's own form is not there while it waits. So it is held only
//! while a page of its session shows it, and let go the moment that ends: then the form comes in the terminal.
//!
//! The way in only takes questions. An answer comes from the person's own click, here or on a
//! paired machine that may control this one (`Step`), so that no program, and no session, can
//! answer itself through it. A machine tells the others of its own questions alone.

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::guard::By;
use crate::desk::HERE;
use crate::form;
use crate::pty::PtyManager;
use crate::sessions::LastAnswer;

/// The terminal a program runs in, for the programs in it.
pub const TAB: &str = "TETHER_TAB";
/// How long an answered question is looked at. In the bench Claude had stopped asking 34 ms after a
/// yes that it took, and asked in its terminal within 100 ms after one that it did not.
const QUIET: Duration = Duration::from_millis(300);
/// The same where nobody had seen it ask before: it may only begin to.
const UNSEEN: Duration = Duration::from_millis(if cfg!(test) { 500 } else { 1500 });
/// Still asked after this long, the answer was not taken.
const STILL: Duration = Duration::from_millis(if cfg!(test) { 700 } else { 2000 });
/// The terminal says it at once when a session stops asking. Claude's file is looked at this often, and
/// less often once the card only waits for the person.
const LOOK: Duration = Duration::from_millis(200);
const LOOK_CALMLY: Duration = Duration::from_secs(2);
/// In auto mode the terminal asks at the same time as the hook, or the hook is not heard.
const CONFIRMED: Duration = Duration::from_millis(if cfg!(test) { 200 } else { 700 });
/// More than any question; a file that Claude wants to write comes along in full.
/// Where a Tether says how it is asked.
pub(crate) const FILE: &str = "ask.json";
const MAX_ASK: u64 = 16 * 1024 * 1024;
const HELLO_WITHIN: Duration = Duration::from_secs(5);
const ROOM_WITHIN: Duration = Duration::from_secs(15);
/// Less than Claude waits, see `hears`.
pub(crate) const HOOK_WITHIN: Duration = Duration::from_secs(2);
/// So many open questions are a mistake somewhere.
pub(crate) const MOST: usize = 64;
/// As long as a hook may take, in seconds: until the person is back.
const PATIENCE: u32 = 7 * 24 * 3600;
/// A line that was open for this long had a question on it. A shorter one was refused.
const HELD: Duration = Duration::from_millis(if cfg!(test) { 200 } else { 5000 });
/// So long a Tether may take to start again, as after an update.
const RESTART: Duration = Duration::from_secs(30);
/// So long the page of a paired machine counts as there without a word from it. It says so every 30 seconds, and later when
/// its window is hidden.
const PAGED: Duration = Duration::from_secs(150);
/// A paired machine that asks for the questions hears of a new one within this call.
pub const VISIT: Duration = Duration::from_secs(20);
/// What is larger goes to a paired machine without its text. No more than this goes at once.
const MOST_SENT: usize = 512 * 1024;
/// The words around it: folder, tool and the like.
const MOST_NAMES: usize = 64 * 1024;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

#[derive(Serialize, Deserialize)]
struct Address {
    port: u16,
    key: String,
}

#[derive(Serialize, Deserialize)]
struct Hello {
    key: String,
    tab: Option<String>,
    /// Null when it is no question but something for the room.
    hook: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    room: Option<Value>,
}

/// A new secret, for `listen`.
pub fn new_key() -> String {
    iroh::SecretKey::generate().to_bytes().iter().map(|b| format!("{b:02x}")).collect()
}

fn address_file(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

/// Where the helpers of a session find their Tether: `place` is for one without a room of its own.
pub fn door(place: Option<&str>) -> PathBuf {
    match place {
        Some(p @ (crate::lent::PLACE | crate::lent::ALONE)) => crate::machines::config_dir().join(p),
        _ => crate::machines::config_dir(),
    }
}

/// The part of `claude --settings` that has Claude call the helper.
pub fn hooks(exe: &str, place: Option<&str>) -> Value {
    hooks_on(cfg!(windows), exe, place)
}

/// On Windows without a shell: which one Claude would take there is not known, and a line that it
/// cannot read stops the session's step. Elsewhere one line, which an old Claude Code knows too.
fn hooks_on(windows: bool, exe: &str, place: Option<&str>) -> Value {
    let args: Vec<&str> = std::iter::once("--ask").chain(place).collect();
    let mut hook = command(windows, exe, &args);
    hook["timeout"] = json!(PATIENCE);
    json!({ "PermissionRequest": [{ "hooks": [&hook] }], (form::EVENT): [{ "hooks": [&hook] }] })
}

/// A hook that runs this program.
pub(crate) fn command(windows: bool, exe: &str, args: &[&str]) -> Value {
    if windows {
        json!({ "type": "command", "command": exe, "args": args })
    } else {
        json!({ "type": "command", "command": format!("{} {}", crate::ssh::sh_quote(exe), args.join(" ")) })
    }
}

// ---------------------------------------------------------------------------
// The helper
// ---------------------------------------------------------------------------

/// `tether --ask`. Always ends well: a failure must not reach Claude.
pub fn run(place: Option<&str>) -> i32 {
    let mut hook = String::new();
    if std::io::stdin().take(MAX_ASK).read_to_string(&mut hook).is_ok() {
        leave_with_claude();
        // An empty one: the person answers in the terminal.
        if let Some(answer) = put(&door(place), std::env::var(TAB).ok(), &hook).filter(|a| !a.trim().is_empty()) {
            let _ = std::io::stdout().write_all(answer.as_bytes());
        }
    }
    0
}

/// Claude ends its hooks, but not when it is killed itself.
fn leave_with_claude() {
    #[cfg(unix)]
    std::thread::spawn(|| {
        // SAFETY: a plain getter.
        let parent = || unsafe { libc::getppid() };
        let claude = parent();
        while parent() == claude {
            std::thread::sleep(Duration::from_secs(2));
        }
        std::process::exit(0);
    });
    #[cfg(windows)]
    if let Some(claude) = crate::os::parent_pid(std::process::id()) {
        std::thread::spawn(move || {
            while crate::os::alive(claude) {
                std::thread::sleep(Duration::from_secs(2));
            }
            std::process::exit(0);
        });
    }
}

/// Hands a question to the Tether that runs and waits for the answer. When that one ends, the
/// question still stands in the terminal, so the next one gets it. None: nobody answers here.
pub(crate) fn put(dir: &Path, tab: Option<String>, hook: &str) -> Option<String> {
    let text = hook;
    let mut hook: Value = serde_json::from_str(text).ok()?;
    let is_form = hook["hook_event_name"] == form::EVENT;
    if is_form {
        hook[form::ORDER] = json!(form::order(text));
    }
    let mut broke: Option<Instant> = None;
    loop {
        if let Some(line) = hand_over(dir, tab.clone(), hook.clone(), None) {
            let since = Instant::now();
            if let Some(answer) = hear(line) {
                return Some(answer);
            }
            // Claude's own form does not stand there yet, so nobody waits for the next Tether.
            if since.elapsed() >= HELD && !is_form {
                broke = Some(Instant::now());
            }
        }
        if broke.is_none_or(|b| b.elapsed() > RESTART) {
            return None;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// What a session asks of the room, and what it hears.
pub(crate) fn room(dir: &Path, tab: Option<String>, what: Value) -> Option<String> {
    hear(hand_over(dir, tab, Value::Null, Some(what))?)
}

/// None: no Tether is there.
fn hand_over(dir: &Path, tab: Option<String>, hook: Value, room: Option<Value>) -> Option<TcpStream> {
    let at: Address = serde_json::from_str(&std::fs::read_to_string(address_file(dir)).ok()?).ok()?;
    let to = SocketAddr::from((Ipv4Addr::LOCALHOST, at.port));
    let mut line = TcpStream::connect_timeout(&to, HELLO_WITHIN).ok()?;
    let hello = Hello { key: at.key, tab, hook, room };
    line.write_all(format!("{}\n", serde_json::to_string(&hello).ok()?).as_bytes()).ok()?;
    // A question waits for the person; the room answers at once or not at all.
    let _ = line.set_read_timeout(hello.room.as_ref().map(|w| match w["op"].as_str() {
        Some("app") => crate::drive::ANSWER_WITHIN,
        Some("check" | "join" | "settings") => crate::peer::check::WITHIN,
        Some(crate::hears::TOOL | crate::guard::OP) => HOOK_WITHIN,
        _ => ROOM_WITHIN,
    }));
    Some(line)
}

fn hear(mut line: TcpStream) -> Option<String> {
    let mut answer = String::new();
    line.read_to_string(&mut answer).ok()?;
    // Cut off half way it is no answer.
    answer.ends_with('\n').then_some(answer)
}

// ---------------------------------------------------------------------------
// Tether
// ---------------------------------------------------------------------------

/// One answer that a card offers.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Way {
    /// What `Answer::Way` names.
    pub id: String,
    pub label: String,
    /// What it changes beyond this one time, and where that is kept.
    #[serde(default)]
    pub what: String,
    /// The person's own words can go along.
    #[serde(default)]
    pub words: bool,
    /// The plain one, that stands out.
    #[serde(default)]
    pub main: bool,
}

/// A question as the window shows it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ask {
    pub id: u64,
    /// The terminal its session runs in.
    pub tab: Option<String>,
    pub session: String,
    pub cwd: String,
    pub tool: String,
    pub input: Value,
    /// Milliseconds since 1970.
    pub at: u64,
    /// `HERE`, or the paired machine it stands on. `Desk` says which: what a machine calls
    /// itself does not count.
    #[serde(default)]
    pub machine: String,
    /// The name of that machine; empty for this one.
    #[serde(default)]
    pub label: String,
    /// `input` was too large to send and is missing.
    #[serde(default)]
    pub long: bool,
    /// Its machine does not answer now, so nobody can say here whether it still stands.
    #[serde(default)]
    pub away: bool,
    /// The answers it offers, as the Tether beside its session has worked them out. Empty: an older
    /// one, which knows yes and no.
    #[serde(default)]
    pub ways: Vec<Way>,
    /// The agent of the session that asks; empty when it is the session itself.
    #[serde(default)]
    pub agent: String,
    /// The answer that was sent. Whether Claude has taken it is not known yet.
    #[serde(default)]
    pub sent: Option<String>,
    /// Claude still asks after it: only its terminal takes an answer now.
    #[serde(default)]
    pub ignored: bool,
    /// Claude may not listen to an answer from here.
    #[serde(default)]
    pub doubt: bool,
    /// Counts its changes, for paired machines.
    #[serde(default)]
    pub turn: u64,
}

impl Ask {
    /// It waits for the person: nothing was sent yet, or that was not taken.
    pub fn waits(&self) -> bool {
        self.sent.is_none() || self.ignored
    }


    /// One of this machine that came now. It has no number yet.
    fn here(session: String, cwd: String, tool: String) -> Ask {
        Ask { id: 0, tab: None, session, cwd, tool, input: Value::Null, at: crate::shelf::now(), machine: HERE.into(), ..Ask::default() }
    }
}

/// The questions of an ask with their choices, and what was answered to each.
type Over = (Ask, Option<Vec<String>>);

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Answer {
    Allow,
    Deny,
    /// The chosen label of each question; several joined with commas.
    Choose { answers: BTreeMap<String, String> },
    /// The person's own words, for a question that stands at the end of an answer.
    Words { text: String },
    /// One of its `ways`.
    Way {
        way: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        words: Option<String>,
    },
    /// A form as the person has filled it in, or their yes to an address, which they have opened.
    Form { content: Value },
}

/// What is said of a session now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    /// It asks the person something. None: nobody can tell.
    pub asks: Option<bool>,
    /// Another one once it has stopped asking, also when it asks again already.
    pub left: u64,
}

struct Open {
    ask: Ask,
    /// What Claude Code suggests to allow from now on, as it has said it.
    offers: Vec<Value>,
    /// The helper that waits. None for a question that nobody handed in.
    line: Option<TcpStream>,
    /// An answer to it is on its way.
    taken: bool,
}

type OnChange = Box<dyn Fn() + Send + Sync>;
type OnOver = Box<dyn Fn(Over) + Send + Sync>;
type OnWords = Arc<dyn Fn(&Ask, &str, By) -> Result<(), String> + Send + Sync>;
type OnAway = Box<dyn Fn(&Ask) + Send + Sync>;
type OnLook = Arc<dyn Fn(&Ask) -> Look + Send + Sync>;
type OnGuard = Arc<dyn Fn(Option<&str>, &Value) -> Value + Send + Sync>;
type OnForm = Arc<dyn Fn(&str) + Send + Sync>;
type OnRoom = Arc<dyn Fn(Option<&str>, &Value) -> (String, bool) + Send + Sync>;

#[derive(Default)]
struct Inner {
    /// The last number that was given out, and what is open.
    open: Mutex<(u64, Vec<Open>)>,
    /// Something came or went.
    news: Condvar,
    changed: Mutex<Option<OnChange>>,
    room: Mutex<Option<OnRoom>>,
    guard: Mutex<Option<OnGuard>>,
    over: Mutex<Option<OnOver>>,
    words: Mutex<Option<OnWords>>,
    away: Mutex<Option<OnAway>>,
    /// Where it listens already: the folder, and what stands there.
    doors: Mutex<HashMap<PathBuf, String>>,
    look: Mutex<Option<OnLook>>,
    form: Mutex<Option<OnForm>>,
    /// Who shows which terminal as a page: "" for this window, which says when it ends, or a paired machine, and when it
    /// has said so last.
    pages: Mutex<HashMap<(String, String), Instant>>,
    /// Counts what may have changed for an answer that was sent.
    stirred: Mutex<u64>,
    stir: Condvar,
}

/// The questions that are open now.
#[derive(Clone, Default)]
pub struct Asks(Arc<Inner>);

/// What the person is asked can only be answered with a yes where a yes is enough: a question
/// needs its choice, and a plan is read in the terminal.
const QUESTION: &str = "AskUserQuestion";
pub const PLAN: &str = "ExitPlanMode";
pub(crate) const GONE: &str = "This question is already answered.";
/// The tool of a question at the end of an answer. Only Tether itself puts one here.
pub const WRITTEN: &str = "WrittenQuestion";
/// The tool of a form that a tool server asks for.
pub const FORM: &str = "Elicitation";

impl Asks {
    pub fn on_change(&self, f: impl Fn() + Send + Sync + 'static) {
        *lock(&self.0.changed) = Some(Box::new(f));
    }

    /// A question, not a permission, is over: with the answers that were given through here, or
    /// None when it ended in its terminal.
    pub fn on_over(&self, f: impl Fn(Over) + Send + Sync + 'static) {
        *lock(&self.0.over) = Some(Box::new(f));
    }

    fn over(&self, ask: Ask, answers: Option<Vec<String>>) {
        if ask.tool == QUESTION || ask.tool == WRITTEN {
            if let Some(f) = &*lock(&self.0.over) {
                f((ask, answers));
            }
        }
    }

    /// `f` tells a session the person's words, or says why it cannot. It also hears whose they are to the guard.
    pub fn on_words(&self, f: impl Fn(&Ask, &str, By) -> Result<(), String> + Send + Sync + 'static) {
        *lock(&self.0.words) = Some(Arc::new(f));
    }

    /// The person has put a question at the end of an answer away.
    pub fn on_away(&self, f: impl Fn(&Ask) + Send + Sync + 'static) {
        *lock(&self.0.away) = Some(Box::new(f));
    }

    /// `f` says whether the session of a question asks its person now.
    pub fn on_look(&self, f: impl Fn(&Ask) -> Look + Send + Sync + 'static) {
        *lock(&self.0.look) = Some(Arc::new(f));
    }

    /// `f` hears that a form has come to a terminal, or that one went.
    pub fn on_form(&self, f: impl Fn(&str) + Send + Sync + 'static) {
        *lock(&self.0.form) = Some(Arc::new(f));
    }

    /// Whether a form waits in this terminal.
    pub fn form_in(&self, tab: &str) -> bool {
        lock(&self.0.open).1.iter().any(|o| o.ask.tool == FORM && o.ask.tab.as_deref() == Some(tab))
    }

    fn formed(&self, tool: &str, tab: Option<&str>) {
        let f = lock(&self.0.form).clone();
        if let (FORM, Some(tab), Some(f)) = (tool, tab, f) {
            f(tab);
        }
    }

    /// The page of this terminal is what `who` sees there, or no more.
    pub fn page(&self, who: &str, tab: &str, on: bool) {
        {
            let mut all = lock(&self.0.pages);
            all.retain(|(who, _), at| who.is_empty() || at.elapsed() < PAGED);
            if on {
                all.insert((who.into(), tab.into()), Instant::now());
            } else {
                all.remove(&(who.into(), tab.into()));
            }
        }
        self.stir();
    }

    /// The window begins anew: whatever it showed, it shows no more.
    pub fn pages_gone(&self) {
        lock(&self.0.pages).retain(|(who, _), _| !who.is_empty());
        self.stir();
    }

    fn paged(&self, tab: &str) -> bool {
        lock(&self.0.pages).iter().any(|((who, t), at)| t == tab && (who.is_empty() || at.elapsed() < PAGED))
    }

    /// Lets a form go once no page shows it, so that Claude's own comes.
    fn while_paged(&self, id: u64, tab: &str) {
        loop {
            let stirred = *lock(&self.0.stirred);
            if !lock(&self.0.open).1.iter().any(|o| o.ask.id == id) {
                return;
            }
            if !self.paged(tab) {
                let _ = self.answer(id, &Answer::Way { way: TERMINAL.into(), words: None });
                return;
            }
            let stood = lock(&self.0.stirred);
            let _ = self.0.stir.wait_timeout_while(stood, LOOK_CALMLY, |s| *s == stirred);
        }
    }

    fn look(&self, ask: &Ask) -> Look {
        let f = lock(&self.0.look).clone();
        f.map_or(Look::default(), |f| f(ask))
    }

    /// A session has begun or stopped to ask.
    pub fn stir(&self) {
        *lock(&self.0.stirred) += 1;
        self.0.stir.notify_all();
    }

    /// `f` serves the room: the terminal that asks, and what.
    pub fn on_room(&self, f: impl Fn(Option<&str>, &Value) -> (String, bool) + Send + Sync + 'static) {
        *lock(&self.0.room) = Some(Arc::new(f));
    }

    /// `f` answers the guard of a session, see `guard`.
    pub(crate) fn on_guard(&self, f: impl Fn(Option<&str>, &Value) -> Value + Send + Sync + 'static) {
        *lock(&self.0.guard) = Some(Arc::new(f));
    }

    fn changed(&self) {
        self.0.news.notify_all();
        self.stir();
        if let Some(f) = &*lock(&self.0.changed) {
            f();
        }
    }

    /// Oldest first. A question at the end of an answer comes after those that hold a session in the
    /// middle of its work: it may rest there for hours.
    pub fn list(&self) -> Vec<Ask> {
        let mut all: Vec<Ask> = lock(&self.0.open).1.iter().map(|o| o.ask.clone()).collect();
        all.sort_by_key(|a| a.tool == WRITTEN);
        all
    }

    /// A number for a question that stands on another machine: no two in one list are the same.
    pub(crate) fn number(&self) -> u64 {
        let mut open = lock(&self.0.open);
        open.0 += 1;
        open.0
    }

    /// Lets helpers in from now on. `key` is written beside the port, readable for this user only.
    /// One door for each folder: asked again, it only says anew where that is, since another Tether
    /// may have written there meanwhile.
    pub fn listen(&self, dir: &Path, key: String) -> std::io::Result<()> {
        let say = |at: &str| crate::peer::store::write_private(&address_file(dir), at.as_bytes()).map_err(std::io::Error::other);
        let mut doors = lock(&self.0.doors);
        if let Some(at) = doors.get(dir) {
            return say(at);
        }
        let door = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let at = serde_json::to_string(&Address { port: door.local_addr()?.port(), key: key.clone() })?;
        say(&at)?;
        let asks = self.clone();
        std::thread::Builder::new().name("asks".into()).spawn(move || {
            for line in door.incoming().flatten() {
                let (asks, key) = (asks.clone(), key.clone());
                let _ = std::thread::Builder::new().name("ask".into()).spawn(move || asks.take(line, &key));
            }
        })?;
        doors.insert(dir.into(), at);
        Ok(())
    }

    /// One helper, from its question to its end.
    fn take(&self, line: TcpStream, key: &str) {
        let Ok(mut reading) = line.try_clone() else { return };
        let _ = line.set_read_timeout(Some(HELLO_WITHIN));
        let mut text = String::new();
        if BufReader::new((&mut reading).take(MAX_ASK + 4096)).read_line(&mut text).is_err() {
            return;
        }
        let Ok(hello) = serde_json::from_str::<Hello>(&text) else { return };
        if hello.key != key {
            return;
        }
        if let Some(what) = hello.room.as_ref().filter(|w| w["op"] == crate::guard::OP) {
            let answers = lock(&self.0.guard).clone();
            if let Some(answer) = answers.map(|f| f(hello.tab.as_deref(), what)) {
                let _ = (&line).write_all(format!("{answer}\n").as_bytes());
            }
            let _ = line.shutdown(Shutdown::Both);
            return;
        }
        if let Some(what) = &hello.room {
            // Not under the lock: a room on another machine takes a moment.
            let serve = lock(&self.0.room).clone();
            if let Some((text, wrong)) = serve.map(|f| f(hello.tab.as_deref(), what)) {
                let _ = (&line).write_all(format!("{}\n", json!({ "text": text, "wrong": wrong })).as_bytes());
            }
            let _ = line.shutdown(Shutdown::Both);
            return;
        }
        let said = |k: &str| hello.hook[k].as_str().unwrap_or_default().to_string();
        // Words are typed at a prompt only for what Tether has read itself.
        if [WRITTEN, FORM].contains(&said("tool_name").as_str()) {
            return;
        }
        if hello.hook["hook_event_name"] == form::EVENT {
            return self.take_form(hello, line, reading);
        }
        let mut ask = Ask { tab: hello.tab, input: hello.hook["tool_input"].clone(), ..Ask::here(said("session_id"), said("cwd"), said("tool_name")) };
        if !hello.hook["agent_id"].is_null() {
            ask.agent = Some(said("agent_type")).filter(|a| !a.is_empty()).unwrap_or("agent".into());
        }
        let mode = said("permission_mode");
        let offers = hello.hook["permission_suggestions"].as_array().cloned().unwrap_or_default();
        ask.ways = ways(&ask, &mode, &offers, mode == "auto" || had_auto(Path::new(&said("transcript_path"))));
        let unheard = matches!(mode.as_str(), "auto" | "bypassPermissions") && ask.agent.is_empty() && ask.tool != QUESTION && ask.tool != PLAN;
        let Some(id) = self.add(ask, offers, Some(line)) else { return };
        if unheard {
            let asks = self.clone();
            std::thread::spawn(move || asks.doubt(id));
        }
        self.until_let_go(id, reading);
    }

    fn take_form(&self, hello: Hello, mut line: TcpStream, reading: TcpStream) {
        let said = |k: &str| hello.hook[k].as_str().unwrap_or_default().to_string();
        let form = form::read(&hello.hook);
        let tab = hello.tab.clone().filter(|t| !form.hidden && self.paged(t));
        let Some(tab) = tab else {
            // Nobody would see it, or not all of it: Claude's own form comes at once.
            let _ = line.write_all(b"\n");
            let _ = line.shutdown(Shutdown::Both);
            return;
        };
        let way = |id: &str, label: &str| Way { id: id.into(), label: label.into(), ..Way::default() };
        let ways = vec![way(NO, "Decline"), way(STOP, "Cancel"), way(TERMINAL, "Answer in the terminal")];
        let ask = Ask { tab: Some(tab.clone()), input: json!(form), ways, ..Ask::here(said("session_id"), said("cwd"), FORM.into()) };
        let Some(id) = self.add(ask, Vec::new(), Some(line)) else { return };
        let asks = self.clone();
        std::thread::spawn(move || asks.while_paged(id, &tab));
        self.until_let_go(id, reading);
    }

    /// Until the helper ends: Claude has ended it, or it has its answer.
    fn until_let_go(&self, id: u64, mut reading: TcpStream) {
        // Nothing more is said on this line: reading ends when the helper does.
        let _ = reading.set_read_timeout(None);
        let _ = std::io::copy(&mut reading, &mut std::io::sink());
        // One that was answered here is over when Claude has stopped asking.
        if let Some(o) = self.remove_if(id, |o| o.ask.sent.is_none()) {
            self.formed(&o.ask.tool, o.ask.tab.as_deref());
            self.changed();
            self.over(o.ask, None);
        }
    }

    /// Its number. None: there are too many.
    fn add(&self, ask: Ask, offers: Vec<Value>, line: Option<TcpStream>) -> Option<u64> {
        let (tool, tab) = (ask.tool.clone(), ask.tab.clone());
        let id = {
            let mut open = lock(&self.0.open);
            if open.1.len() >= MOST {
                return None;
            }
            open.0 += 1;
            let id = open.0;
            open.1.push(Open { ask: Ask { id, ..ask }, offers, line, taken: false });
            id
        };
        self.formed(&tool, tab.as_deref());
        self.changed();
        Some(id)
    }

    /// A question at the end of an answer. All of the answer comes along: what a yes would allow may
    /// stand above it, or in the code below it.
    pub(crate) fn put_written(&self, tab: &str, session: &str, cwd: &str, question: &str, answer: &LastAnswer) -> Option<u64> {
        let input = json!({ "questions": [{ "question": question, "options": [] }], "answer": answer.id, "text": answer.text.trim() });
        self.add(Ask { tab: Some(tab.into()), input, ..Ask::here(session.into(), cwd.into(), WRITTEN.into()) }, Vec::new(), None)
    }

    /// Its session has gone on. False while an answer to it is on its way: ask again.
    pub fn withdraw(&self, id: u64) -> bool {
        // Looked at and taken off under one lock: an answer may begin at this moment.
        let gone = {
            let mut open = lock(&self.0.open);
            match open.1.iter().position(|o| o.ask.id == id) {
                Some(at) if open.1[at].taken => return false,
                Some(at) => Some(open.1.remove(at)),
                None => None,
            }
        };
        if let Some(o) = gone {
            self.changed();
            self.over(o.ask, None);
        }
        true
    }

    /// The question at the end of the answer that this terminal shows.
    pub fn written_in(&self, tab: &str) -> Option<Ask> {
        self.list().into_iter().find(|a| a.tool == WRITTEN && a.tab.as_deref() == Some(tab))
    }

    fn remove(&self, id: u64) -> Option<Open> {
        self.remove_if(id, |_| true)
    }

    fn remove_if(&self, id: u64, f: impl Fn(&Open) -> bool) -> Option<Open> {
        let mut open = lock(&self.0.open);
        let at = open.1.iter().position(|o| o.ask.id == id && f(o))?;
        Some(open.1.remove(at))
    }

    /// Changes one that is there, and says so everywhere.
    fn change(&self, id: u64, f: impl FnOnce(&mut Ask) -> bool) {
        let changed = lock(&self.0.open).1.iter_mut().find(|o| o.ask.id == id).is_some_and(|o| {
            let changed = f(&mut o.ask);
            o.ask.turn += u64::from(changed);
            changed
        });
        if changed {
            self.changed();
        }
    }

    /// In auto mode Claude asks in its terminal too when it will take an answer from here. When it does
    /// not, only the terminal counts, and that asks once the hook is out of its way.
    fn doubt(&self, id: u64) {
        std::thread::sleep(CONFIRMED);
        let Some(ask) = self.list().into_iter().find(|a| a.id == id && a.sent.is_none()) else { return };
        if self.look(&ask).asks == Some(false) {
            self.change(id, |a| {
                if a.sent.is_some() {
                    return false;
                }
                a.doubt = true;
                a.ways.iter_mut().for_each(|w| w.main = w.id == TERMINAL);
                true
            });
        }
    }

    /// Looks after an answer that was sent until Claude has stopped asking, or says that it has not.
    fn follow(&self, id: u64, before: Look) {
        let mut quiet: Option<Instant> = None;
        // Since when nothing but this one can be what its terminal asks.
        let mut alone = Instant::now();
        loop {
            let stirred = *lock(&self.0.stirred);
            let all = self.list();
            let Some(ask) = all.iter().find(|a| a.id == id) else { return };
            // While another card of this session is open, that one may be what its terminal asks.
            let others = all.iter().any(|a| a.id != id && a.sent.is_none() && a.tool != WRITTEN && (&a.tab, &a.session) == (&ask.tab, &ask.session));
            if others {
                alone = Instant::now();
            }
            let now = self.look(ask);
            if now.asks == Some(true) {
                quiet = None;
            } else {
                quiet.get_or_insert_with(Instant::now);
            }
            let long = if ask.ignored || before.asks == Some(true) { QUIET } else { UNSEEN };
            // It has stopped, and asks the next thing already.
            let next = others && (ask.tool == QUESTION || (before.asks == Some(true) && now.left != before.left));
            if next || quiet.is_some_and(|q| q.elapsed() >= long) {
                self.remove(id);
                return self.changed();
            }
            let calm = ask.ignored || others;
            if !calm && quiet.is_none() && alone.elapsed() >= STILL {
                self.change(id, |a| {
                    a.ignored = true;
                    true
                });
                continue;
            }
            let wait = if calm && quiet.is_none() { LOOK_CALMLY } else { LOOK };
            let stood = lock(&self.0.stirred);
            let _ = self.0.stir.wait_timeout_while(stood, wait, |s| *s == stirred);
        }
    }

    /// The person's own answer. An error leaves the question open.
    pub fn answer(&self, id: u64, answer: &Answer) -> Result<(), String> {
        self.answer_by(By::Owner, id, answer)
    }

    fn answer_by(&self, by: By, id: u64, answer: &Answer) -> Result<(), String> {
        let ask = self.list().into_iter().find(|a| a.id == id).ok_or(GONE)?;
        if ask.tool == WRITTEN {
            return self.answer_written(by, ask, answer);
        }
        if ask.tool == FORM {
            return self.answer_form(ask, answer);
        }
        let before = self.look(&ask);
        let (mut line, reply) = {
            let mut open = lock(&self.0.open);
            let at = open.1.iter().position(|o| o.ask.id == id && o.ask.sent.is_none()).ok_or(GONE)?;
            let reply = reply(&ask, answer, &open.1[at].offers)?;
            let line = open.1[at].line.take().ok_or(GONE)?;
            // Where nobody can say whether Claude has stopped asking, it is over with the answer.
            if reply.is_none() || before.asks.is_none() {
                open.1.remove(at);
            } else {
                let ask = &mut open.1[at].ask;
                (ask.sent, ask.turn) = (Some(said(&ask.ways, answer)), ask.turn + 1);
            }
            (line, reply)
        };
        self.changed();
        // Without a word the helper ends, and Claude asks in its terminal alone.
        let out = reply.as_ref().map(|d| json!({ "hookSpecificOutput": { "hookEventName": "PermissionRequest", "decision": d } }).to_string()).unwrap_or_default();
        let sent = line.write_all(format!("{out}\n").as_bytes());
        let _ = line.shutdown(Shutdown::Both);
        let sent = sent.map_err(|_| GONE.to_string());
        if sent.is_err() {
            if self.remove(id).is_some() {
                self.changed();
            }
        } else if reply.is_some() && before.asks.is_some() {
            let asks = self.clone();
            std::thread::spawn(move || asks.follow(id, before));
        }
        if let Answer::Choose { answers } = answer {
            // In the order they were asked.
            let said = questions(&ask).into_iter().filter_map(|(q, _)| answers.get(&q).cloned()).collect();
            self.over(ask, sent.is_ok().then_some(said));
        } else if ask.tool == QUESTION {
            self.over(ask, None);
        }
        sent
    }

    /// It is over with the answer: Claude asks nothing after it.
    fn answer_form(&self, ask: Ask, answer: &Answer) -> Result<(), String> {
        let form: form::Form = serde_json::from_value(ask.input.clone()).map_err(|e| e.to_string())?;
        let out = match answer {
            Answer::Form { .. } if form.url.is_some() => Some(form::reply("accept", None)),
            Answer::Form { content } => Some(form::reply("accept", Some(form::check(&form, content)?))),
            Answer::Way { way, words: None } if way == TERMINAL => None,
            Answer::Way { way, words: None } if way == STOP => Some(form::reply("cancel", None)),
            Answer::Way { way, words: None } if way == NO => Some(form::reply("decline", None)),
            Answer::Deny => Some(form::reply("decline", None)),
            _ => return Err(NOT_OFFERED.into()),
        };
        // Two answers at once: the first one counts.
        let mut line = self.remove(ask.id).and_then(|o| o.line).ok_or(GONE)?;
        let sent = line.write_all(format!("{}\n", out.map(|o| o.to_string()).unwrap_or_default()).as_bytes());
        let _ = line.shutdown(Shutdown::Both);
        self.formed(&ask.tool, ask.tab.as_deref());
        self.changed();
        sent.map_err(|_| GONE.into())
    }

    /// Words go to its prompt. "No" only takes it off the list, and a yes is never made up here.
    fn answer_written(&self, by: By, ask: Ask, answer: &Answer) -> Result<(), String> {
        let text = match answer {
            Answer::Words { text } => text,
            Answer::Deny => {
                self.remove(ask.id).ok_or(GONE)?;
                if let Some(f) = &*lock(&self.0.away) {
                    f(&ask);
                }
                self.changed();
                return Ok(());
            }
            _ => return Err("This question takes your own words.".into()),
        };
        let mark = |taken: bool| {
            let mut open = lock(&self.0.open);
            // Two answers at once: the first one counts.
            let o = open.1.iter_mut().find(|o| o.ask.id == ask.id && o.taken != taken).ok_or(GONE)?;
            o.taken = taken;
            Ok::<_, String>(())
        };
        mark(true)?;
        let tell = lock(&self.0.words).clone();
        // Not under the lock: typing takes a moment. It stays on the list until it is told.
        let told = tell.map_or(Err("This cannot be answered here.".into()), |f| f(&ask, text, by));
        if let Err(why) = told {
            let _ = mark(false);
            return Err(why);
        }
        self.remove(ask.id);
        self.changed();
        self.over(ask, Some(vec![text.trim().into()]));
        Ok(())
    }
}

// ---------------------------------------------------------------- for paired machines

/// What a paired machine may do that controls this one. It could as well open the terminal and
/// answer there.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Step {
    /// What is open. Waits while that is exactly `known`: the number and the time of each.
    Show {
        known: Vec<(u64, u64)>,
        wait_ms: u64,
        /// The number and the `turn` of each. None: an older Tether, which would take one that was
        /// answered for one that waits.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        turns: Option<Vec<(u64, u64)>>,
    },
    /// The person's own answer, given there. Numbers begin anew with a new Tether; the time
    /// tells such two apart.
    Answer { id: u64, at: u64, answer: Answer },
}

/// What it hears.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Standing {
    /// The number and the time of all that is open, oldest first.
    pub open: Vec<(u64, u64)>,
    /// Those it did not know, or not as they are now, in full. When they are too much for one answer, the rest comes
    /// with the next one.
    pub new: Vec<Ask>,
}

impl Asks {
    fn show(&self, known: &[(u64, u64)], turns: Option<&[(u64, u64)]>, wait: Duration) -> Standing {
        let key = |o: &Open| (o.ask.id, o.ask.at);
        let told = |o: &&Open| turns.is_some() || o.ask.sent.is_none();
        let same = |o: &Open| known.contains(&key(o)) && turns.is_none_or(|t| t.contains(&(o.ask.id, o.ask.turn)));
        let open = lock(&self.0.open);
        let as_known = |o: &mut (u64, Vec<Open>)| o.1.iter().filter(told).map(key).eq(known.iter().copied()) && o.1.iter().filter(told).all(same);
        let (open, _) = self.0.news.wait_timeout_while(open, wait.min(VISIT), as_known).unwrap_or_else(|p| p.into_inner());
        let all = open.1.iter().filter(told).map(key).collect();
        let unknown: Vec<Ask> = open.1.iter().filter(told).filter(|o| !same(o)).map(|o| o.ask.clone()).collect();
        drop(open);
        let (mut new, mut left) = (Vec::new(), MOST_SENT);
        for ask in unknown.into_iter().map(short) {
            let size = size(&ask);
            if size > left && !new.is_empty() {
                break;
            }
            left = left.saturating_sub(size);
            new.push(ask);
        }
        Standing { open: all, new }
    }

    fn answer_from_afar(&self, id: u64, at: u64, answer: &Answer) -> Result<(), String> {
        let ask = self.list().into_iter().find(|a| (a.id, a.at) == (id, at)).ok_or(GONE)?;
        // Nobody could read there what this is about. No is always safe.
        let no = match answer {
            Answer::Deny => true,
            Answer::Way { way, .. } => UNREAD.contains(&way.as_str()),
            _ => false,
        };
        if size(&ask) > MOST_SENT && !no {
            return Err("Read it in its tab first.".into());
        }
        // Nobody here can say who sat there.
        self.answer_by(By::Nobody, id, answer)
    }
}

fn size(ask: &Ask) -> usize {
    serde_json::to_vec(&ask.input).map_or(usize::MAX, |b| b.len())
}

fn short(ask: Ask) -> Ask {
    if size(&ask) <= MOST_SENT {
        return ask;
    }
    let ways = ask.ways.into_iter().filter(|w| UNREAD.contains(&w.id.as_str())).collect();
    Ask { input: Value::Null, long: true, ways, ..ask }
}

/// One that another machine hands over. It should keep to the same measure; one that does not
/// must not fill this one. None: no session asks like that.
pub(crate) fn from_afar(ask: Ask) -> Option<Ask> {
    let ways = ask.ways.iter().flat_map(|w| [&w.id, &w.label, &w.what]);
    let names: usize = [&ask.session, &ask.cwd, &ask.tool, &ask.agent].into_iter().chain(&ask.tab).chain(&ask.sent).chain(ways).map(String::len).sum();
    (names <= MOST_NAMES).then(|| short(ask))
}

pub fn step(ptys: &PtyManager, step: Step) -> Result<Value, String> {
    match step {
        Step::Show { known, wait_ms, turns } => serde_json::to_value(ptys.asks().show(&known, turns.as_deref(), Duration::from_millis(wait_ms))).map_err(|e| e.to_string()),
        Step::Answer { id, at, answer } => ptys.asks().answer_from_afar(id, at, &answer).map(|()| Value::Null),
    }
}

/// Each question of an ask, with the labels of its choices and what is said about them.
pub fn questions(ask: &Ask) -> Vec<(String, Vec<(String, String)>)> {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let options = |q: &Value| q["options"].as_array().into_iter().flatten().map(|o| (text(&o["label"]), text(&o["description"]))).collect();
    ask.input["questions"].as_array().into_iter().flatten().map(|q| (text(&q["question"]), options(q))).collect()
}

/// For the questions tab of the window.
#[cfg(feature = "gui")]
pub mod commands {
    use tauri::{State, Webview};

    use super::{Answer, Ask};
    use crate::desk::Desk;

    fn own(webview: &Webview) -> Result<(), String> {
        if webview.label() == crate::app::MAIN_WINDOW { Ok(()) } else { Err("not from here".into()) }
    }

    #[tauri::command]
    pub async fn ask_show(webview: Webview, desk: State<'_, Desk>) -> Result<Vec<Ask>, String> {
        own(&webview)?;
        Ok(desk.asks())
    }

    #[tauri::command]
    pub async fn ask_answer(webview: Webview, desk: State<'_, Desk>, id: u64, answer: Answer) -> Result<(), String> {
        own(&webview)?;
        // Another machine takes a moment.
        let desk = desk.inner().clone();
        tauri::async_runtime::spawn_blocking(move || desk.answer_ask(id, &answer)).await.map_err(|e| e.to_string())?
    }
}

// ---------------------------------------------------------------- what a card offers

/// The hook lets go, and the person answers in the terminal.
pub const TERMINAL: &str = "terminal";
const NO: &str = "no";
const STOP: &str = "stop";
const KEEP_PLANNING: &str = "keep";
/// What can be said without having read it all.
pub(crate) const UNREAD: [&str; 4] = [NO, STOP, KEEP_PLANNING, TERMINAL];
const NOT_OFFERED: &str = "This answer is not offered here.";
/// A longer rule is one that nobody reads on a card.
const MOST_RULE: usize = 1000;
/// So many of Claude Code's suggestions, and characters of the person's words.
const MOST_OFFERS: usize = 6;
const MOST_WORDS: usize = 10_000;
/// Of a transcript, to see whether the session has ever been in auto mode.
const MOST_LOOKED: u64 = 4 * 1024 * 1024;

/// A mode for this session alone. Never one that stops asking altogether.
fn set_mode(mode: &str) -> Value {
    json!([{ "type": "setMode", "mode": mode, "destination": "session" }])
}

/// Where a suggestion is kept. None: a place this Tether does not know.
fn kept(offer: &Value) -> Option<&'static str> {
    Some(match offer["destination"].as_str()? {
        "session" => "Until this session ends.",
        "localSettings" => "Kept for you in this project (.claude/settings.local.json).",
        "projectSettings" => "Kept for everybody in this project (.claude/settings.json).",
        "userSettings" => "Kept for all your projects (settings.json of this account).",
        _ => return None,
    })
}

/// The button for one of Claude Code's suggestions. It says what it allows, word for word; what this
/// Tether does not know is left to the terminal.
///
/// `edits`: Claude suggests to accept edits too. Then both go together, as in its own terminal: the
/// folder alone lets no command through, and Claude asks the same again.
fn offered(offer: &Value, cwd: &str, edits: bool) -> Option<(String, String)> {
    let kept = kept(offer)?;
    let (label, what) = match offer["type"].as_str()? {
        "addRules" if offer["behavior"] == "allow" => {
            let rule = |r: &Value| {
                let tool = r["toolName"].as_str().filter(|t| !t.is_empty())?;
                Some(match &r["ruleContent"] {
                    Value::Null => format!("{tool} (whatever it does)"),
                    c => format!("{tool}({})", c.as_str()?),
                })
            };
            ("Yes, and always allow this", offer["rules"].as_array()?.iter().map(rule).collect::<Option<Vec<_>>>()?)
        }
        "addDirectories" => {
            let folders = offer["directories"].as_array()?.iter().map(|d| d.as_str().map(String::from)).collect::<Option<Vec<_>>>()?;
            let real = |d: &str| std::fs::canonicalize(d).unwrap_or(d.into());
            // The session's own folder: that is only to accept edits.
            if folders.iter().all(|f| real(f) == real(cwd)) {
                return None;
            }
            (if edits { "Yes, accept edits and use this folder" } else { "Yes, and let it use this folder" }, folders)
        }
        _ => return None,
    };
    let what = what.join("\n");
    // A rule for always is only offered when all of it can be read.
    (!what.is_empty() && crate::unseen::visible(&what) == what && what.len() <= MOST_RULE).then(|| (label.into(), format!("{what}\n{kept}")))
}

fn with_edits(offers: &[Value]) -> bool {
    offers.iter().any(|o| o["type"] == "setMode" && o["mode"] == "acceptEdits")
}

/// The answers that a card offers. `auto`: this session has auto mode.
fn ways(ask: &Ask, mode: &str, offers: &[Value], auto: bool) -> Vec<Way> {
    let way = |id: &str, label: &str, what: &str| Way { id: id.into(), label: label.into(), what: what.into(), ..Way::default() };
    let words = |w: Way| Way { words: true, ..w };
    let session = "Only in this session.";
    let mut all = Vec::new();
    match ask.tool.as_str() {
        QUESTION => {}
        PLAN => {
            if ask.input["plan"].as_str().is_some_and(|p| !p.trim().is_empty()) {
                if auto {
                    all.push(way("plan-auto", "Start, in auto mode", ""));
                }
                all.push(way("plan-edits", "Start, and accept edits", ""));
                all.push(Way { main: true, ..way("plan-ask", "Start, ask me before edits", "") });
            }
            all.push(words(way(KEEP_PLANNING, "Keep planning", "")));
        }
        tool => {
            all.push(Way { main: true, ..way("yes", "Allow once", "") });
            for (i, offer) in offers.iter().enumerate().take(MOST_OFFERS) {
                if let Some((label, what)) = offered(offer, &ask.cwd, with_edits(offers)) {
                    all.push(way(&format!("always:{i}"), &label, &what));
                }
            }
            // A plan is still being made, or nothing is asked before edits any more.
            let asks = matches!(mode, "" | "default");
            let edits = matches!(tool, "Write" | "Edit" | "MultiEdit" | "NotebookEdit") && ask.agent.is_empty();
            if asks && (edits || offers.iter().any(|o| o["type"] == "setMode" && o["mode"] == "acceptEdits")) {
                all.push(way("edits", "Yes, and accept edits from now on", session));
            }
            if auto && ask.agent.is_empty() && matches!(mode, "" | "default" | "acceptEdits") {
                all.push(way("auto", "Yes, and go on in auto mode", session));
            }
            all.push(words(way(NO, "No", "")));
            all.push(way(STOP, "No, and stop", ""));
        }
    }
    all.push(way(TERMINAL, "Answer in the terminal", ""));
    all
}

/// Whether this session was in auto mode before, by its transcript. What is said in it cannot look like
/// that: there the quotes are written with a backslash.
fn had_auto(transcript: &Path) -> bool {
    const AUTO: &[u8] = br#""permissionMode":"auto""#;
    let read = || {
        use std::io::{Seek, SeekFrom};
        let mut f = std::fs::File::open(transcript).ok()?;
        let len = f.metadata().ok().filter(|m| m.is_file())?.len();
        f.seek(SeekFrom::Start(len.saturating_sub(MOST_LOOKED))).ok()?;
        let mut b = Vec::new();
        f.take(MOST_LOOKED).read_to_end(&mut b).ok()?;
        Some(b)
    };
    transcript.extension().is_some_and(|e| e == "jsonl") && read().is_some_and(|b| b.windows(AUTO.len()).any(|w| w == AUTO))
}

/// What was answered, for the card.
pub(crate) fn said(ways: &[Way], answer: &Answer) -> String {
    match answer {
        Answer::Allow => "Allow once".into(),
        Answer::Deny => "No".into(),
        Answer::Choose { answers } => answers.values().cloned().collect::<Vec<_>>().join("; "),
        Answer::Words { text } => text.clone(),
        Answer::Form { .. } => "Sent".into(),
        Answer::Way { way, words } => {
            let label = ways.iter().find(|w| w.id == *way).map(|w| w.label.clone()).unwrap_or_default();
            match words.as_deref().map(str::trim).filter(|w| !w.is_empty()) {
                Some(w) => format!("{label}: {}", w.chars().take(200).collect::<String>()),
                None => label,
            }
        }
    }
}

/// What the hook says to Claude. None: nothing, so that the terminal alone asks.
fn reply(ask: &Ask, answer: &Answer, offers: &[Value]) -> Result<Option<Value>, String> {
    let Answer::Way { way, words } = answer else { return decision(ask, answer).map(Some) };
    // Only what the card has offered: nothing can be made up on the way here.
    let offered = ask.ways.iter().find(|w| w.id == *way).ok_or(NOT_OFFERED)?;
    let words = words.as_deref().map(|w| crate::pty::pasteable(w).trim().to_string()).filter(|w| !w.is_empty());
    if words.as_ref().is_some_and(|w| !offered.words || w.chars().count() > MOST_WORDS) {
        return Err(if offered.words { "These are too many words." } else { "This does not take words." }.into());
    }
    let plan = |mode: &str| json!({ "behavior": "allow", "updatedInput": ask.input, "updatedPermissions": set_mode(mode) });
    let deny = |message: &str| json!({ "behavior": "deny", "message": words.as_deref().unwrap_or(message) });
    Ok(Some(match way.as_str() {
        TERMINAL => return Ok(None),
        "yes" => json!({ "behavior": "allow" }),
        "edits" => json!({ "behavior": "allow", "updatedPermissions": set_mode("acceptEdits") }),
        "auto" => json!({ "behavior": "allow", "updatedPermissions": set_mode("auto") }),
        "plan-auto" => plan("auto"),
        "plan-edits" => plan("acceptEdits"),
        "plan-ask" => plan("default"),
        NO => deny("The user said no."),
        KEEP_PLANNING => deny("The user wants you to keep planning. Do not start yet."),
        STOP => json!({ "behavior": "deny", "message": "The user said no, and wants you to stop.", "interrupt": true }),
        always => {
            let offer = always.strip_prefix("always:").and_then(|i| i.parse::<usize>().ok()).and_then(|i| offers.get(i)).ok_or(NOT_OFFERED)?;
            let mut all = vec![offer.clone()];
            if offer["type"] == "addDirectories" && with_edits(offers) {
                all.extend(set_mode("acceptEdits").as_array().into_iter().flatten().cloned());
            }
            json!({ "behavior": "allow", "updatedPermissions": all })
        }
    }))
}

fn decision(ask: &Ask, answer: &Answer) -> Result<Value, String> {
    match answer {
        Answer::Words { .. } => Err("This does not take words.".into()),
        Answer::Form { .. } => Err(NOT_OFFERED.into()),
        Answer::Way { .. } => Err(NOT_OFFERED.into()),
        Answer::Deny => Ok(json!({ "behavior": "deny", "message": "The user said no." })),
        Answer::Allow if ask.tool == QUESTION || ask.tool == PLAN => Err("This needs an answer in the terminal.".into()),
        Answer::Allow => Ok(json!({ "behavior": "allow" })),
        Answer::Choose { answers } => {
            let questions = ask.input["questions"].as_array().filter(|_| ask.tool == QUESTION).ok_or("This is not a question.")?;
            let asked: Vec<&str> = questions.iter().filter_map(|q| q["question"].as_str()).collect();
            let full = |q: &&str| answers.get(*q).is_some_and(|a| !a.trim().is_empty());
            if asked.is_empty() || !asked.iter().all(full) || answers.len() != asked.len() {
                return Err("Answer every question first.".into());
            }
            let mut input = ask.input.clone();
            input["answers"] = json!(answers);
            Ok(json!({ "behavior": "allow", "updatedInput": input }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    const KEY: &str = "k";

    fn place(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tether-ask-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn until(what: impl Fn() -> bool) {
        for _ in 0..500 {
            if what() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("it did not come");
    }

    fn hook(tool: &str, input: Value) -> String {
        json!({ "session_id": "s", "cwd": "/w", "tool_name": tool, "tool_input": input }).to_string()
    }

    /// A Tether that listens, and a helper with one question.
    fn asked(name: &str, hook: String) -> (Asks, PathBuf, mpsc::Receiver<Option<String>>) {
        let (dir, asks) = (place(name), Asks::default());
        asks.listen(&dir, KEY.into()).unwrap();
        let (tx, rx) = mpsc::channel();
        let d = dir.clone();
        std::thread::spawn(move || tx.send(put(&d, Some("pty-1".into()), &hook)));
        until(|| asks.list().len() == 1);
        (asks, dir, rx)
    }

    fn said(rx: &mpsc::Receiver<Option<String>>) -> Value {
        let text = rx.recv_timeout(Duration::from_secs(5)).unwrap().expect("no answer");
        serde_json::from_str::<Value>(&text).unwrap()["hookSpecificOutput"]["decision"].clone()
    }

    #[test]
    fn a_yes_reaches_claude_once() {
        let (asks, _dir, rx) = asked("yes", hook("Bash", json!({ "command": "ls" })));
        let ask = &asks.list()[0];
        assert_eq!((ask.tab.as_deref(), ask.cwd.as_str(), ask.tool.as_str()), (Some("pty-1"), "/w", "Bash"));
        asks.answer(ask.id, &Answer::Allow).unwrap();
        assert_eq!(said(&rx), json!({ "behavior": "allow" }));
        assert!(asks.answer(ask.id, &Answer::Allow).is_err());
        assert!(asks.list().is_empty());
    }

    #[test]
    fn a_question_takes_a_full_answer_only() {
        let input = json!({ "questions": [{ "question": "Which?", "options": [{ "label": "Red" }] }] });
        let (asks, _dir, rx) = asked("choose", hook(QUESTION, input.clone()));
        let id = asks.list()[0].id;
        let choose = |q: &str, a: &str| Answer::Choose { answers: BTreeMap::from([(q.to_string(), a.to_string())]) };
        for wrong in [Answer::Allow, choose("Which?", " "), choose("Other?", "Red"), Answer::Choose { answers: BTreeMap::new() }] {
            assert!(asks.answer(id, &wrong).is_err(), "{wrong:?}");
        }
        asks.answer(id, &choose("Which?", "Red")).unwrap();
        let mut full = input;
        full["answers"] = json!({ "Which?": "Red" });
        assert_eq!(said(&rx), json!({ "behavior": "allow", "updatedInput": full }));
    }

    #[test]
    fn an_answer_in_the_terminal_withdraws_it_here() {
        let (dir, asks) = (place("gone"), Asks::default());
        asks.listen(&dir, KEY.into()).unwrap();
        let at: Address = serde_json::from_str(&std::fs::read_to_string(address_file(&dir)).unwrap()).unwrap();
        let send = |key: &str| {
            let mut line = TcpStream::connect((Ipv4Addr::LOCALHOST, at.port)).unwrap();
            let hello = Hello { key: key.into(), tab: None, hook: json!({ "tool_name": "Bash" }), room: None };
            line.write_all(format!("{}\n", serde_json::to_string(&hello).unwrap()).as_bytes()).unwrap();
            line
        };
        // Without the key it is let go of at once.
        assert_eq!(send("other").read(&mut [0u8; 8]).unwrap_or(0), 0);
        assert!(asks.list().is_empty());
        let line = send(KEY);
        until(|| asks.list().len() == 1);
        drop(line);
        until(|| asks.list().is_empty());
    }

    fn words(text: &str) -> Answer {
        Answer::Words { text: text.into() }
    }

    /// Tells what was typed, and what was over with which answers.
    #[allow(clippy::type_complexity)]
    fn written() -> (Asks, u64, Arc<Mutex<Vec<String>>>, Arc<Mutex<Vec<Option<Vec<String>>>>>) {
        let (asks, typed, over) = (Asks::default(), Arc::new(Mutex::new(Vec::new())), Arc::new(Mutex::new(Vec::new())));
        let (t, o) = (Arc::clone(&typed), Arc::clone(&over));
        asks.on_words(move |ask, text, by| {
            assert_eq!(by, By::Owner);
            assert_eq!(ask.tab.as_deref(), Some("pty-1"));
            std::thread::sleep(Duration::from_millis(50));
            if text == "refused" {
                return Err("not now".into());
            }
            lock(&t).push(text.into());
            Ok(())
        });
        asks.on_over(move |(_, answers)| lock(&o).push(answers));
        let answer = LastAnswer { id: "answer-1".into(), at_ms: 0, text: "Shall I merge it?".into() };
        let id = asks.put_written("pty-1", "s", "/w", "Shall I merge it?", &answer).unwrap();
        (asks, id, typed, over)
    }

    #[test]
    fn a_written_question_takes_own_words_once() {
        let (asks, id, typed, over) = written();
        let ask = &asks.list()[0];
        assert_eq!((ask.tool.as_str(), questions(ask)), (WRITTEN, vec![("Shall I merge it?".to_string(), vec![])]));
        assert_eq!(asks.written_in("pty-1").map(|a| a.id), Some(id));
        assert!(asks.written_in("pty-2").is_none());
        for no in [Answer::Allow, Answer::Choose { answers: BTreeMap::from([("Shall I merge it?".into(), "yes".into())]) }] {
            assert!(asks.answer(id, &no).is_err(), "a yes that nobody wrote: {no:?}");
        }
        assert_eq!(asks.answer(id, &words("refused")), Err("not now".into()));
        assert_eq!(asks.list().iter().map(|a| a.id).collect::<Vec<_>>(), [id], "it still waits");
        assert!(lock(&typed).is_empty() && lock(&over).is_empty());

        let two: Vec<_> = ["yes, merge it", "no"].map(|t| { let asks = asks.clone(); std::thread::spawn(move || asks.answer(id, &words(t)).is_ok()) }).into_iter().map(|t| t.join().unwrap()).collect();
        assert_eq!(two.iter().filter(|ok| **ok).count(), 1, "the first answer counts");
        // Taken out first: one lock held twice in one line waits for itself.
        let told = lock(&typed).clone();
        assert_eq!((told.len(), lock(&over).clone()), (1, vec![Some(told)]));
        assert!(asks.list().is_empty() && asks.answer(id, &words("again")).is_err());
    }

    #[test]
    fn a_written_question_goes_with_its_session_or_is_put_away() {
        let (asks, id, typed, over) = written();
        assert!(asks.withdraw(id) && asks.withdraw(id));
        assert_eq!((asks.list().len(), lock(&over).clone()), (0, vec![None]), "answered in its tab");

        let (asks, id, _, over) = written();
        let away = Arc::new(Mutex::new(Vec::new()));
        let a = Arc::clone(&away);
        asks.on_away(move |ask| lock(&a).push(ask.id));
        asks.answer(id, &Answer::Deny).unwrap();
        assert_eq!(*lock(&away), [id]);
        assert!(asks.list().is_empty() && lock(&typed).is_empty() && lock(&over).is_empty(), "the session hears nothing");

        // The words that are being typed make it work: that does not count as answered elsewhere.
        let (asks, id, _, over) = written();
        let a = asks.clone();
        asks.on_words(move |ask, _, _| if a.withdraw(ask.id) { Err("withdrawn".into()) } else { Ok(()) });
        asks.answer(id, &words(" yes ")).unwrap();
        assert!(asks.list().is_empty() && asks.withdraw(id));
        assert_eq!(lock(&over).clone(), [Some(vec!["yes".to_string()])]);
    }

    #[test]
    fn what_holds_a_session_comes_before_a_question_that_rests() {
        let (asks, _, _, _) = written();
        let dir = place("order");
        asks.listen(&dir, KEY.into()).unwrap();
        for (n, tool) in ["Bash", QUESTION].into_iter().enumerate() {
            let d = dir.clone();
            std::thread::spawn(move || put(&d, Some("pty-2".into()), &hook(tool, json!({}))));
            until(|| asks.list().len() == n + 2);
        }
        assert_eq!(asks.list().iter().map(|a| a.tool.as_str()).collect::<Vec<_>>(), ["Bash", QUESTION, WRITTEN]);
    }

    #[test]
    fn a_helper_cannot_pass_for_a_written_question() {
        let (dir, asks) = (place("written"), Asks::default());
        asks.listen(&dir, KEY.into()).unwrap();
        assert_eq!(put(&dir, Some("pty-1".into()), &hook(WRITTEN, json!({ "questions": [{ "question": "Shall I?" }] }))), None);
        assert!(asks.list().is_empty());
        let (asks, _dir, _rx) = asked("words", hook("Bash", json!({ "command": "ls" })));
        assert!(asks.answer(asks.list()[0].id, &words("yes")).is_err(), "words are no yes to a command");
        assert_eq!(asks.list().len(), 1);
    }

    #[test]
    fn without_tether_the_helper_says_nothing() {
        let dir = place("none");
        assert_eq!(put(&dir, None, "{}"), None);
        // A Tether that is gone leaves its file behind.
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap().local_addr().unwrap().port();
        std::fs::write(address_file(&dir), json!({ "port": port, "key": KEY }).to_string()).unwrap();
        assert_eq!(put(&dir, None, "{}"), None);
    }

    #[test]
    fn one_that_listens_already_opens_no_second_door() {
        let (dir, asks) = (place("once"), Asks::default());
        let said = || std::fs::read_to_string(address_file(&dir)).unwrap();
        asks.listen(&dir, KEY.into()).unwrap();
        let first = said();
        // Another Tether was here between two tries to go online.
        Asks::default().listen(&dir, "other".into()).unwrap();
        assert_ne!(said(), first);
        asks.listen(&dir, "new".into()).unwrap();
        assert_eq!((said(), lock(&asks.0.doors).len()), (first, 1));
        let d = dir.clone();
        std::thread::spawn(move || put(&d, None, &hook("Bash", json!({ "command": "ls" }))));
        until(|| asks.list().len() == 1);
    }

    #[test]
    fn the_next_tether_gets_a_question_that_still_stands() {
        let (old, dir, rx) = asked("next", hook("Bash", json!({ "command": "ls" })));
        std::thread::sleep(HELD * 2);
        let next = Asks::default();
        next.listen(&dir, "new".into()).unwrap();
        // The first one ends in the middle of it.
        let id = old.list()[0].id;
        old.remove(id).unwrap().line.unwrap().shutdown(Shutdown::Both).unwrap();
        until(|| next.list().len() == 1);
        assert_eq!(next.list()[0].tab.as_deref(), Some("pty-1"));
        next.answer(next.list()[0].id, &Answer::Allow).unwrap();
        assert_eq!(said(&rx), json!({ "behavior": "allow" }));

        // One that lets go at once does not want it: no loop.
        let door = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        std::fs::write(address_file(&dir), json!({ "port": door.local_addr().unwrap().port(), "key": KEY }).to_string()).unwrap();
        let times = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let t = Arc::clone(&times);
        // Not by looking now and then: on a busy machine that alone holds the line for long enough.
        std::thread::spawn(move || {
            for line in door.incoming() {
                t.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                drop(line);
            }
        });
        assert_eq!(put(&dir, None, "{}"), None);
        assert_eq!(times.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    /// A step as it comes over the link.
    fn far(ptys: &PtyManager, what: Value) -> Result<Value, String> {
        step(ptys, serde_json::from_value(what).unwrap())
    }

    #[test]
    fn a_paired_machine_waits_for_news_and_gives_the_answer() {
        let (dir, ptys) = (place("far"), PtyManager::default());
        let asks = ptys.asks().clone();
        asks.listen(&dir, KEY.into()).unwrap();
        let ask = |hook: String| {
            let (tx, rx) = mpsc::channel();
            let d = dir.clone();
            std::thread::spawn(move || tx.send(put(&d, Some("pty-1".into()), &hook)));
            rx
        };
        let show = |known: Value, wait: u64| {
            let p = ptys.clone();
            std::thread::spawn(move || far(&p, json!({ "do": "show", "known": known, "waitMs": wait })).unwrap())
        };
        assert_eq!(show(json!([]), 50).join().unwrap(), json!({ "open": [], "new": [] }), "nothing came");
        // It hears of a question while it waits.
        let first = show(json!([]), 20_000);
        std::thread::sleep(Duration::from_millis(50));
        assert!(!first.is_finished());
        let rx = ask(hook("Bash", json!({ "command": "ls" })));
        let all = first.join().unwrap();
        let got = &all["new"];
        assert_eq!((&got[0]["input"]["command"], &got[0]["tab"], &got[0]["long"]), (&json!("ls"), &json!("pty-1"), &json!(false)));
        let (id, at) = (got[0]["id"].clone(), got[0]["at"].as_u64().unwrap());
        assert_eq!(show(json!([[id, at + 1]]), 20_000).join().unwrap(), all, "the same number of an older Tether is news");
        assert_eq!(all["open"], json!([[id, at]]));
        assert_eq!(show(json!([[id, at]]), 50).join().unwrap(), json!({ "open": [[id, at]], "new": [] }), "what is known is not sent again");

        // And that it is gone.
        let next = show(json!([[id, at]]), 20_000);
        std::thread::sleep(Duration::from_millis(50));
        assert!(!next.is_finished());
        let answer = |id: &Value, at: u64, kind: &str| far(&ptys, json!({ "do": "answer", "id": id, "at": at, "answer": { "kind": kind } }));
        assert_eq!(answer(&id, at + 1, "allow").unwrap_err(), GONE);
        assert_eq!(asks.list().len(), 1, "it still stands");
        assert_eq!(answer(&id, at, "allow"), Ok(Value::Null));
        assert_eq!(said(&rx), json!({ "behavior": "allow" }));
        assert_eq!(next.join().unwrap(), json!({ "open": [], "new": [] }));
        assert_eq!(answer(&id, at, "deny").unwrap_err(), GONE, "the first answer counts");

        // What is too large comes without its text, and nobody says yes to that.
        let rx = ask(hook("Write", json!({ "file_path": "/f", "content": "x".repeat(MOST_SENT) })));
        let got = show(json!([]), 20_000).join().unwrap()["new"].clone();
        assert_eq!((&got[0]["input"], &got[0]["long"], &got[0]["tool"]), (&Value::Null, &json!(true), &json!("Write")));
        let (id, at) = (got[0]["id"].clone(), got[0]["at"].as_u64().unwrap());
        assert_eq!(answer(&id, at, "allow").unwrap_err(), "Read it in its tab first.");
        assert_eq!(asks.list().len(), 1);
        answer(&id, at, "deny").unwrap();
        assert_eq!(said(&rx)["behavior"], "deny");

        // Two that are large come one after the other, and neither comes twice.
        let _large = ["a", "b"].map(|name| {
            let (n, rx) = (asks.list().len(), ask(hook("Write", json!({ "file_path": name, "content": "x".repeat(MOST_SENT * 2 / 3) }))));
            until(|| asks.list().len() > n);
            rx
        });
        let one = show(json!([]), 20_000).join().unwrap();
        assert_eq!((one["open"].as_array().unwrap().len(), one["new"].as_array().unwrap().len()), (2, 1));
        assert_eq!(one["new"][0]["input"]["file_path"], "a");
        let two = show(json!([one["open"][0]]), 20_000).join().unwrap();
        assert_eq!((two["new"].as_array().unwrap().len(), &two["new"][0]["input"]["file_path"]), (1, &json!("b")));
    }

    fn way(id: &str) -> Answer {
        Answer::Way { way: id.into(), words: None }
    }

    /// What Claude Code suggested in the bench, and what it must never get from here.
    fn suggested() -> Vec<Value> {
        vec![
            json!({ "type": "addRules", "rules": [{ "toolName": "Bash", "ruleContent": "npm run *" }], "behavior": "allow", "destination": "localSettings" }),
            json!({ "type": "addDirectories", "directories": ["/w/other"], "destination": "session" }),
            json!({ "type": "setMode", "mode": "bypassPermissions", "destination": "session" }),
            json!({ "type": "addRules", "rules": [{ "toolName": "Bash" }], "behavior": "deny", "destination": "session" }),
            json!({ "type": "addRules", "rules": [{ "toolName": "Bash" }], "behavior": "allow", "destination": "somewhere" }),
            json!({ "type": "setMode", "mode": "acceptEdits", "destination": "session" }),
        ]
    }

    fn a_card(tool: &str, input: Value, mode: &str, auto: bool) -> Ask {
        let mut ask = Ask { input, ..Ask::here("s".into(), "/w".into(), tool.into()) };
        ask.ways = ways(&ask, mode, &suggested(), auto);
        ask
    }

    fn ids(ask: &Ask) -> Vec<&str> {
        ask.ways.iter().map(|w| w.id.as_str()).collect()
    }

    #[test]
    fn a_card_offers_what_claude_takes_and_names_all_of_it() {
        let bash = || json!({ "command": "npm run x" });
        let ask = a_card("Bash", bash(), "default", true);
        assert_eq!(ids(&ask), ["yes", "always:0", "always:1", "edits", "auto", NO, STOP, TERMINAL]);
        assert_eq!(ask.ways[1].what, "Bash(npm run *)\nKept for you in this project (.claude/settings.local.json).");
        assert_eq!(ask.ways[2].what, "/w/other\nUntil this session ends.");
        assert_eq!(ids(&a_card("Bash", bash(), "auto", true)), ["yes", "always:0", "always:1", NO, STOP, TERMINAL], "it has that mode already");
        assert!(!ids(&a_card("Bash", bash(), "default", false)).contains(&"auto"), "nobody has seen that it has this mode");
        let plan = json!({ "plan": "1. Dig", "planFilePath": "/p.md" });
        assert_eq!(ids(&a_card(PLAN, plan.clone(), "plan", true)), ["plan-auto", "plan-edits", "plan-ask", KEEP_PLANNING, TERMINAL]);
        assert_eq!(ids(&a_card(PLAN, json!({}), "plan", true)), [KEEP_PLANNING, TERMINAL], "nobody starts what cannot be read");
        assert_eq!(ids(&a_card(QUESTION, json!({ "questions": [] }), "default", true)), [TERMINAL]);
        let folder = |d: &str, edits| offered(&json!({ "type": "addDirectories", "directories": [d], "destination": "session" }), "/w", edits).map(|o| o.0);
        assert_eq!(folder("/w", true), None, "it works there already");
        assert_eq!(folder("/w/other", true).as_deref(), Some("Yes, accept edits and use this folder"));
        assert_eq!(folder("/w/other", false).as_deref(), Some("Yes, and let it use this folder"));
        let mut long = suggested();
        long[0]["rules"][0]["ruleContent"] = json!("x".repeat(MOST_RULE));
        assert!(offered(&long[0], "/w", false).is_none(), "nobody reads that on a card");
        for hidden in ["a\u{202e}b", "a\u{e0100}b", "a\u{34f}b", "a\u{a0}b"] {
            long[0]["rules"][0]["ruleContent"] = json!(hidden);
            assert!(offered(&long[0], "/w", false).is_none(), "{hidden:?}");
        }
        long[0]["rules"][0]["ruleContent"] = json!("cat bær*");
        assert!(offered(&long[0], "/w", false).unwrap().1.starts_with("Bash(cat bær*)"));
    }

    /// The bench gives the real Claude Code what stands in this file.
    #[test]
    fn each_button_says_to_claude_what_the_bench_has_tried() {
        let tried: BTreeMap<String, Value> = serde_json::from_str(include_str!("../../bench/cards.json")).unwrap();
        let offers = suggested();
        let mut seen = std::collections::BTreeSet::new();
        for ask in [a_card("Bash", json!({ "command": "x" }), "default", true), a_card(PLAN, json!({ "plan": "1. Dig" }), "plan", true)] {
            for w in &ask.ways {
                for words in [None, Some(" the heron\nsleeps ".to_string())] {
                    let because = words.is_some();
                    let said = reply(&ask, &Answer::Way { way: w.id.clone(), words }, &offers);
                    if because && !w.words {
                        assert!(said.is_err(), "{} takes no words", w.id);
                        continue;
                    }
                    let Some(said) = said.unwrap() else {
                        assert_eq!(w.id, TERMINAL);
                        continue;
                    };
                    let name = match w.id.as_str() {
                        "always:0" => "always, a rule".into(),
                        "always:1" => "always, a folder".into(),
                        id if because => format!("{id}, because"),
                        id => id.to_string(),
                    };
                    let text = tried.get(&name).unwrap_or_else(|| panic!("the bench has not tried {name}")).to_string();
                    let text = text.replace("\"INPUT\"", &ask.input.to_string()).replace("\"RULE\"", &offers[0].to_string()).replace("\"FOLDER\"", &offers[1].to_string()).replace("WORDS", "the heron\\nsleeps");
                    assert_eq!(said, serde_json::from_str::<Value>(&text).unwrap(), "{name}");
                    seen.insert(name);
                }
            }
        }
        assert!(seen.iter().eq(tried.keys()), "{seen:?}");
    }

    #[test]
    fn nothing_can_be_answered_that_the_card_does_not_offer() {
        let (ask, offers) = (a_card("Bash", json!({ "command": "x" }), "default", false), suggested());
        for not in ["always:2", "always:3", "always:4", "always:9", "always:", "auto", "bypassPermissions", "plan-ask", ""] {
            assert!(reply(&ask, &way(not), &offers).is_err(), "{not}");
        }
        assert!(!ask.ways.iter().any(|w| reply(&ask, &way(&w.id), &offers).unwrap().is_some_and(|r| r.to_string().contains("bypass"))));
        // What it could be read as is taken out before Claude sees it.
        let no = reply(&ask, &Answer::Way { way: NO.into(), words: Some("\x1b[2Jlater".into()) }, &offers).unwrap().unwrap();
        assert_eq!(no["message"], "[2Jlater");
        assert!(reply(&ask, &Answer::Way { way: NO.into(), words: Some("x".repeat(MOST_WORDS + 1)) }, &offers).is_err());
        // Too large to be read on another machine: no yes goes there, and none comes back.
        let large = short(a_card("Write", json!({ "content": "x".repeat(MOST_SENT) }), "default", true));
        assert_eq!((ids(&large), large.long), (vec![NO, STOP, TERMINAL], true));
    }

    #[test]
    fn auto_mode_is_known_from_the_transcript() {
        let file = place("auto").join("s.jsonl");
        let said = r#"{"type":"user","message":{"content":"\"permissionMode\":\"auto\""},"permissionMode":"default"}"#;
        std::fs::write(&file, said).unwrap();
        assert!(!had_auto(&file), "somebody only wrote of it");
        std::fs::write(&file, format!("{said}\n{}\n{said}", r#"{"type":"permission-mode","permissionMode":"auto","sessionId":"s"}"#)).unwrap();
        assert!(had_auto(&file));
        assert!(!had_auto(Path::new("")) && !had_auto(&file.with_extension("txt")));
    }

    /// A session whose state the test says.
    fn seen(asks: &Asks, first: Option<bool>) -> Arc<Mutex<Look>> {
        let now = Arc::new(Mutex::new(Look { asks: first, left: 0 }));
        let n = Arc::clone(&now);
        asks.on_look(move |_| *lock(&n));
        now
    }

    fn says(asks: &Asks, now: &Mutex<Look>, look: Look) {
        *lock(now) = look;
        asks.stir();
    }

    #[test]
    fn a_card_stays_as_sent_until_claude_has_stopped_asking() {
        let (asks, _dir, rx) = asked("sent", hook("Bash", json!({ "command": "ls" })));
        let now = seen(&asks, Some(true));
        let id = asks.list()[0].id;
        asks.answer(id, &way("yes")).unwrap();
        assert_eq!(said(&rx), json!({ "behavior": "allow" }));
        std::thread::sleep(Duration::from_millis(100));
        let ask = asks.list().remove(0);
        assert_eq!((ask.sent.as_deref(), ask.ignored, ask.waits()), (Some("Allow once"), false, false), "the helper is gone, and that is no answer");
        assert_eq!(asks.answer(id, &way(NO)).unwrap_err(), GONE, "the first answer counts");
        says(&asks, &now, Look { asks: Some(false), left: 1 });
        until(|| asks.list().is_empty());
    }

    #[test]
    fn a_yes_that_claude_ignores_is_told() {
        let (asks, _dir, rx) = asked("ignored", hook("Bash", json!({ "command": "rm -rf /w" })));
        // As in auto mode: it asks in its terminal only once the hook has spoken.
        let now = seen(&asks, Some(false));
        let id = asks.list()[0].id;
        asks.answer(id, &way("yes")).unwrap();
        said(&rx);
        says(&asks, &now, Look { asks: Some(true), left: 0 });
        until(|| asks.list()[0].ignored);
        let ask = asks.list().remove(0);
        assert!(ask.waits() && ask.sent.is_some() && ask.turn == 2);
        assert!(asks.answer(id, &way("yes")).is_err(), "only the terminal helps now");
        says(&asks, &now, Look { asks: Some(false), left: 1 });
        until(|| asks.list().is_empty());
    }

    #[test]
    fn a_session_that_asks_the_next_thing_has_taken_the_answer() {
        let (asks, dir, rx) = asked("then", hook("Bash", json!({ "command": "one" })));
        let now = seen(&asks, Some(true));
        let first = asks.list()[0].id;
        asks.answer(first, &way("yes")).unwrap();
        said(&rx);
        // Nobody has looked in the moment between the two.
        says(&asks, &now, Look { asks: Some(true), left: 1 });
        std::thread::spawn(move || put(&dir, Some("pty-1".into()), &hook("Bash", json!({ "command": "two" }))));
        until(|| asks.list().iter().all(|a| a.id != first) && !asks.list().is_empty());
        std::thread::sleep(STILL + QUIET);
        let all = asks.list();
        assert_eq!((all.len(), &all[0].input["command"], all[0].ignored), (1, &json!("two"), false));
    }

    #[test]
    fn the_terminal_gets_a_question_back() {
        let (asks, _dir, rx) = asked("back", hook(QUESTION, json!({ "questions": [{ "question": "Which?", "options": [{ "label": "Red" }] }] })));
        let _now = seen(&asks, Some(false));
        let over = Arc::new(Mutex::new(Vec::new()));
        let o = Arc::clone(&over);
        asks.on_over(move |(_, answers)| lock(&o).push(answers));
        asks.answer(asks.list()[0].id, &way(TERMINAL)).unwrap();
        // Not None: then the helper would hand it over again.
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap().as_deref(), Some("\n"));
        assert!(asks.list().is_empty());
        until(|| *lock(&over) == [None]);
    }

    #[test]
    fn in_auto_mode_a_card_that_no_terminal_confirms_says_so() {
        for (name, mode, asks_there, doubt) in [("doubt", "auto", false, true), ("sure", "auto", true, false), ("plain", "default", false, false)] {
            let (dir, asks) = (place(name), Asks::default());
            let _now = seen(&asks, Some(asks_there));
            asks.listen(&dir, KEY.into()).unwrap();
            let hook = json!({ "session_id": "s", "cwd": "/w", "permission_mode": mode, "tool_name": "Bash", "tool_input": { "command": "rm" } }).to_string();
            std::thread::spawn(move || put(&dir, Some("pty-1".into()), &hook));
            until(|| asks.list().len() == 1);
            std::thread::sleep(CONFIRMED * 3);
            let ask = asks.list().remove(0);
            let main: Vec<_> = ask.ways.iter().filter(|w| w.main).map(|w| w.id.as_str()).collect();
            assert_eq!((ask.doubt, main), (doubt, vec![if doubt { TERMINAL } else { "yes" }]), "{name}");
        }
    }

    #[test]
    fn an_older_tether_elsewhere_does_not_see_a_sent_card_as_an_open_one() {
        let (dir, ptys) = (place("older"), PtyManager::default());
        let asks = ptys.asks().clone();
        asks.listen(&dir, KEY.into()).unwrap();
        let now = seen(&asks, Some(true));
        std::thread::spawn(move || put(&dir, Some("pty-1".into()), &hook("Bash", json!({ "command": "ls" }))));
        until(|| asks.list().len() == 1);
        let ask = asks.list().remove(0);
        let show = |known: Value, turns: Value| {
            let mut step = json!({ "do": "show", "known": known, "waitMs": 50 });
            if !turns.is_null() {
                step["turns"] = turns;
            }
            far(&ptys, step).unwrap()
        };
        asks.answer(ask.id, &way("yes")).unwrap();
        let known = json!([[ask.id, ask.at]]);
        assert_eq!(show(known.clone(), Value::Null)["open"], json!([]));
        let new = show(known.clone(), json!([[ask.id, 0]]));
        assert_eq!((&new["open"], &new["new"][0]["sent"]), (&known, &json!("Allow once")));
        assert_eq!(show(known.clone(), json!([[ask.id, 1]]))["new"], json!([]), "what is known is not said again");
        says(&asks, &now, Look { asks: Some(false), left: 1 });
        until(|| asks.list().is_empty());
    }

    fn form_hook(schema: Value) -> String {
        json!({ "hook_event_name": form::EVENT, "session_id": "s", "cwd": "/w", "mcp_server_name": "garden", "message": "Which bed?", "mode": "form", "requested_schema": schema }).to_string()
    }
    fn bed() -> String {
        form_hook(json!({ "type": "object", "properties": { "bed": { "type": "string", "minLength": 2 } }, "required": ["bed"] }))
    }
    /// A Tether that listens, whose window shows the page of this terminal, and a helper with a form.
    fn form_on(name: &str, who: &str, hook: String) -> (Asks, mpsc::Receiver<Option<String>>) {
        let (dir, asks) = (place(name), Asks::default());
        asks.listen(&dir, KEY.into()).unwrap();
        asks.page(who, "pty-1", true);
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || tx.send(put(&dir, Some("pty-1".into()), &hook)));
        until(|| asks.list().len() == 1);
        (asks, rx)
    }
    /// What Claude hears. Null: nothing, so its own form comes.
    fn heard(rx: &mpsc::Receiver<Option<String>>) -> Value {
        let text = rx.recv_timeout(Duration::from_secs(5)).unwrap().unwrap_or_default();
        serde_json::from_str::<Value>(&text).map(|v| v["hookSpecificOutput"].clone()).unwrap_or_default()
    }

    #[test]
    fn a_form_goes_as_the_person_has_filled_it_in_and_only_when_it_fits() {
        let (asks, rx) = form_on("form", "", bed());
        let ask = asks.list().remove(0);
        assert_eq!((ask.tool.as_str(), &ask.input["server"], &ask.input["fields"][0]["key"]), (FORM, &json!("garden"), &json!("bed")));
        assert!(asks.form_in("pty-1") && !asks.form_in("pty-2"));
        let content = |v: Value| Answer::Form { content: v };
        for wrong in [content(json!({})), content(json!({ "bed": "x" })), content(json!({ "bed": 12 })), content(json!({ "bed": "north", "more": 1 })), Answer::Allow, words("north"), way("yes"), Answer::Choose { answers: BTreeMap::new() }, Answer::Way { way: NO.into(), words: Some("why".into()) }] {
            assert!(asks.answer(ask.id, &wrong).is_err(), "{wrong:?}");
            assert_eq!(asks.list().len(), 1, "it stays open");
        }
        asks.answer(ask.id, &content(json!({ "bed": "north" }))).unwrap();
        assert_eq!(heard(&rx), json!({ "hookEventName": "Elicitation", "action": "accept", "content": { "bed": "north" } }));
        assert!(asks.list().is_empty() && !asks.form_in("pty-1") && asks.answer(ask.id, &Answer::Deny).is_err());
    }

    #[test]
    fn a_form_is_declined_or_cancelled_without_filling_it_in() {
        for (i, (answer, action)) in [(way(NO), "decline"), (Answer::Deny, "decline"), (way(STOP), "cancel")].into_iter().enumerate() {
            let (asks, rx) = form_on(&format!("form-no-{i}"), "", bed());
            asks.answer(asks.list()[0].id, &answer).unwrap();
            assert_eq!(heard(&rx), json!({ "hookEventName": "Elicitation", "action": action }));
        }
        let hook = json!({ "hook_event_name": form::EVENT, "mcp_server_name": "garden", "message": "Sign in.", "mode": "url", "url": "https://garden.example/in" }).to_string();
        let (asks, rx) = form_on("form-url", "", hook);
        assert_eq!(asks.list()[0].input["url"], "https://garden.example/in");
        asks.answer(asks.list()[0].id, &Answer::Form { content: json!({}) }).unwrap();
        assert_eq!(heard(&rx), json!({ "hookEventName": "Elicitation", "action": "accept" }));
    }

    #[test]
    fn claudes_own_form_comes_when_no_page_shows_it() {
        // From the start: nobody looks, another tab is looked at, or it cannot be shown whole.
        let odd = form_hook(json!({ "type": "object", "properties": { "a": { "type": "string", "pattern": "x" } } }));
        for (name, page, hook) in [("form-none", None, bed()), ("form-other", Some("pty-2"), bed()), ("form-odd", Some("pty-1"), odd)] {
            let (dir, asks) = (place(name), Asks::default());
            asks.listen(&dir, KEY.into()).unwrap();
            if let Some(tab) = page {
                asks.page("", tab, true);
            }
            assert_eq!(put(&dir, Some("pty-1".into()), &hook).as_deref(), Some("\n"), "{name}");
            assert!(asks.list().is_empty());
        }
        // The person goes to the terminal or closes the page, the window begins anew, or the person asks for it.
        let ends: [(&str, &str, fn(&Asks)); 4] = [
            ("form-shut", "", |a| a.page("", "pty-1", false)),
            ("form-anew", "", |a| a.pages_gone()),
            ("form-asked", "", |a| a.answer(a.list()[0].id, &way(TERMINAL)).unwrap()),
            ("form-far", "a paired one", |a| a.page("a paired one", "pty-1", false)),
        ];
        for (name, who, end) in ends {
            let (asks, rx) = form_on(name, who, bed());
            std::thread::sleep(Duration::from_millis(100));
            assert_eq!(asks.list().len(), 1, "{name}: it waits as long as the page is there");
            end(&asks);
            assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap().as_deref(), Some("\n"), "{name}");
            until(|| asks.list().is_empty());
        }
        // One of two pages goes, and the other still shows it.
        let (asks, rx) = form_on("form-two", "", bed());
        asks.page("a paired one", "pty-1", true);
        asks.pages_gone();
        std::thread::sleep(Duration::from_millis(100));
        assert!(rx.try_recv().is_err() && asks.list().len() == 1);
        // A paired machine that says nothing any more shows nothing.
        *lock(&asks.0.pages).values_mut().next().unwrap() = Instant::now().checked_sub(PAGED).unwrap();
        asks.stir();
        assert_eq!(heard(&rx), Value::Null);
    }

    #[test]
    fn claudes_own_form_comes_when_tether_ends_or_claude_takes_it_back() {
        // A Tether that takes the form, and ends without an answer after a while.
        let (dir, door) = (place("form-end"), TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap());
        std::fs::write(address_file(&dir), json!({ "port": door.local_addr().unwrap().port(), "key": KEY }).to_string()).unwrap();
        std::thread::spawn(move || {
            let (line, _) = door.accept().unwrap();
            let mut text = String::new();
            BufReader::new(&line).read_line(&mut text).unwrap();
            std::thread::sleep(HELD * 2);
        });
        let began = Instant::now();
        assert_eq!(put(&dir, Some("pty-1".into()), &bed()), None);
        assert!(began.elapsed() < HELD * 2 + Duration::from_secs(3), "it does not wait for the next Tether");

        // The turn was stopped: Claude ends its hook, and the card goes.
        let (dir, asks) = (place("form-back"), Asks::default());
        asks.listen(&dir, KEY.into()).unwrap();
        asks.page("", "pty-1", true);
        let formed = Arc::new(Mutex::new(Vec::new()));
        let (f, a) = (Arc::clone(&formed), asks.clone());
        asks.on_form(move |tab| lock(&f).push((tab.to_string(), a.form_in(tab))));
        let line = hand_over(&dir, Some("pty-1".into()), serde_json::from_str(&bed()).unwrap(), None).unwrap();
        until(|| asks.list().len() == 1);
        drop(line);
        until(|| asks.list().is_empty());
        until(|| *lock(&formed) == [("pty-1".to_string(), true), ("pty-1".to_string(), false)]);
    }

    #[test]
    fn a_permission_cannot_look_like_a_form() {
        let (dir, asks) = (place("form-false"), Asks::default());
        asks.listen(&dir, KEY.into()).unwrap();
        asks.page("", "pty-1", true);
        assert_eq!(put(&dir, Some("pty-1".into()), &hook(FORM, json!({ "server": "garden", "message": "?", "fields": [], "url": null, "hidden": false }))), None);
        assert!(asks.list().is_empty());
    }

    #[test]
    fn on_windows_no_shell_is_needed() {
        let h = &hooks_on(true, r"C:\My Tether\tether.exe", Some(crate::lent::PLACE))["PermissionRequest"][0]["hooks"][0];
        assert_eq!((&h["command"], &h["args"]), (&json!(r"C:\My Tether\tether.exe"), &json!(["--ask", "lent"])));
        assert_eq!(hooks_on(true, "t", None)["PermissionRequest"][0]["hooks"][0]["args"], json!(["--ask"]));
    }

    #[test]
    fn the_command_survives_a_folder_with_a_space() {
        let h = hooks_on(false, "/Applications/My Tether.app/tether", None);
        assert_eq!(h["PermissionRequest"][0]["hooks"][0]["command"], "'/Applications/My Tether.app/tether' --ask");
        // On a server it finds its Tether in another place.
        let h = hooks_on(false, "/t", Some(crate::lent::PLACE));
        assert_eq!(h["PermissionRequest"][0]["hooks"][0]["command"], "'/t' --ask lent");
        assert!(door(Some("lent")).ends_with("lent") && door(Some("alone")).ends_with("alone"));
        assert_eq!(door(Some("../elsewhere")), door(None));
    }
}
