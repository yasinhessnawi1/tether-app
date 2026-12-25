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

use crate::desk::HERE;
use crate::pty::PtyManager;
use crate::sessions::LastAnswer;

/// The terminal a program runs in, for the programs in it.
pub const TAB: &str = "TETHER_TAB";
/// More than any question; a file that Claude wants to write comes along in full.
const MAX_ASK: u64 = 16 * 1024 * 1024;
const HELLO_WITHIN: Duration = Duration::from_secs(5);
const ROOM_WITHIN: Duration = Duration::from_secs(15);
/// So many open questions are a mistake somewhere.
pub(crate) const MOST: usize = 64;
/// As long as a hook may take, in seconds: until the person is back.
const PATIENCE: u32 = 7 * 24 * 3600;
/// A line that was open for this long had a question on it. A shorter one was refused.
const HELD: Duration = Duration::from_millis(if cfg!(test) { 200 } else { 5000 });
/// So long a Tether may take to start again, as after an update.
const RESTART: Duration = Duration::from_secs(30);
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
    dir.join("ask.json")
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
    let command = format!("{} --ask{}", crate::ssh::sh_quote(exe), place.map(|p| format!(" {p}")).unwrap_or_default());
    json!({ "PermissionRequest": [{ "hooks": [{ "type": "command", "command": command, "timeout": PATIENCE }] }] })
}

// ---------------------------------------------------------------------------
// The helper
// ---------------------------------------------------------------------------

/// `tether --ask`. Always ends well: a failure must not reach Claude.
pub fn run(place: Option<&str>) -> i32 {
    let mut hook = String::new();
    if std::io::stdin().take(MAX_ASK).read_to_string(&mut hook).is_ok() {
        leave_with_claude();
        if let Some(answer) = put(&door(place), std::env::var(TAB).ok(), &hook) {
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
}

/// Hands a question to the Tether that runs and waits for the answer. When that one ends, the
/// question still stands in the terminal, so the next one gets it. None: nobody answers here.
pub(crate) fn put(dir: &Path, tab: Option<String>, hook: &str) -> Option<String> {
    let hook: Value = serde_json::from_str(hook).ok()?;
    let mut broke: Option<Instant> = None;
    loop {
        if let Some(line) = hand_over(dir, tab.clone(), hook.clone(), None) {
            let since = Instant::now();
            if let Some(answer) = hear(line) {
                return Some(answer);
            }
            if since.elapsed() >= HELD {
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
        Some("check" | "join") => crate::peer::check::WITHIN,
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

/// A question as the window shows it.
#[derive(Clone, Debug, Serialize, Deserialize)]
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
}

impl Ask {
    /// One of this machine that came now. It has no number yet.
    fn here(session: String, cwd: String, tool: String) -> Ask {
        Ask { id: 0, tab: None, session, cwd, tool, input: Value::Null, at: crate::shelf::now(), machine: HERE.into(), label: String::new(), long: false, away: false }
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
}

struct Open {
    ask: Ask,
    /// The helper that waits. None for a question that nobody handed in.
    line: Option<TcpStream>,
    /// An answer to it is on its way.
    taken: bool,
}

type OnChange = Box<dyn Fn() + Send + Sync>;
type OnOver = Box<dyn Fn(Over) + Send + Sync>;
type OnWords = Arc<dyn Fn(&Ask, &str) -> Result<(), String> + Send + Sync>;
type OnAway = Box<dyn Fn(&Ask) + Send + Sync>;
type OnRoom = Arc<dyn Fn(Option<&str>, &Value) -> (String, bool) + Send + Sync>;

#[derive(Default)]
struct Inner {
    /// The last number that was given out, and what is open.
    open: Mutex<(u64, Vec<Open>)>,
    /// Something came or went.
    news: Condvar,
    changed: Mutex<Option<OnChange>>,
    room: Mutex<Option<OnRoom>>,
    over: Mutex<Option<OnOver>>,
    words: Mutex<Option<OnWords>>,
    away: Mutex<Option<OnAway>>,
    /// Where it listens already: the folder, and what stands there.
    doors: Mutex<HashMap<PathBuf, String>>,
}

/// The questions that are open now.
#[derive(Clone, Default)]
pub struct Asks(Arc<Inner>);

/// What the person is asked can only be answered with a yes where a yes is enough: a question
/// needs its choice, and a plan is read in the terminal.
const QUESTION: &str = "AskUserQuestion";
const PLAN: &str = "ExitPlanMode";
const GONE: &str = "This question is already answered.";
/// The tool of a question at the end of an answer. Only Tether itself puts one here.
pub const WRITTEN: &str = "WrittenQuestion";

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

    /// `f` tells a session the person's words, or says why it cannot.
    pub fn on_words(&self, f: impl Fn(&Ask, &str) -> Result<(), String> + Send + Sync + 'static) {
        *lock(&self.0.words) = Some(Arc::new(f));
    }

    /// The person has put a question at the end of an answer away.
    pub fn on_away(&self, f: impl Fn(&Ask) + Send + Sync + 'static) {
        *lock(&self.0.away) = Some(Box::new(f));
    }

    /// `f` serves the room: the terminal that asks, and what.
    pub fn on_room(&self, f: impl Fn(Option<&str>, &Value) -> (String, bool) + Send + Sync + 'static) {
        *lock(&self.0.room) = Some(Arc::new(f));
    }

    fn changed(&self) {
        self.0.news.notify_all();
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
        if said("tool_name") == WRITTEN {
            return;
        }
        let ask = Ask { tab: hello.tab, input: hello.hook["tool_input"].clone(), ..Ask::here(said("session_id"), said("cwd"), said("tool_name")) };
        let Some(id) = self.add(ask, Some(line)) else { return };
        // Nothing more is said on this line: reading ends when the helper does.
        let _ = reading.set_read_timeout(None);
        let _ = std::io::copy(&mut reading, &mut std::io::sink());
        if let Some(o) = self.remove(id) {
            self.changed();
            self.over(o.ask, None);
        }
    }

    /// Its number. None: there are too many.
    fn add(&self, ask: Ask, line: Option<TcpStream>) -> Option<u64> {
        let id = {
            let mut open = lock(&self.0.open);
            if open.1.len() >= MOST {
                return None;
            }
            open.0 += 1;
            let id = open.0;
            open.1.push(Open { ask: Ask { id, ..ask }, line, taken: false });
            id
        };
        self.changed();
        Some(id)
    }

    /// A question at the end of an answer. All of the answer comes along: what a yes would allow may
    /// stand above it, or in the code below it.
    pub(crate) fn put_written(&self, tab: &str, session: &str, cwd: &str, question: &str, answer: &LastAnswer) -> Option<u64> {
        let input = json!({ "questions": [{ "question": question, "options": [] }], "answer": answer.id, "text": answer.text.trim() });
        self.add(Ask { tab: Some(tab.into()), input, ..Ask::here(session.into(), cwd.into(), WRITTEN.into()) }, None)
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
        let mut open = lock(&self.0.open);
        let at = open.1.iter().position(|o| o.ask.id == id)?;
        Some(open.1.remove(at))
    }

    /// The person's own answer. An error leaves the question open.
    pub fn answer(&self, id: u64, answer: &Answer) -> Result<(), String> {
        let ask = self.list().into_iter().find(|a| a.id == id).ok_or(GONE)?;
        if ask.tool == WRITTEN {
            return self.answer_written(ask, answer);
        }
        let decision = decision(&ask, answer)?;
        let mut open = self.remove(id).ok_or(GONE)?;
        self.changed();
        let out = json!({ "hookSpecificOutput": { "hookEventName": "PermissionRequest", "decision": decision } });
        let line = open.line.as_mut().ok_or(GONE)?;
        let sent = line.write_all(format!("{out}\n").as_bytes());
        let _ = line.shutdown(Shutdown::Both);
        let sent = sent.map_err(|_| GONE.to_string());
        if let Answer::Choose { answers } = answer {
            // In the order they were asked.
            let said = questions(&ask).into_iter().filter_map(|(q, _)| answers.get(&q).cloned()).collect();
            self.over(ask, sent.is_ok().then_some(said));
        }
        sent
    }

    /// Words go to its prompt. "No" only takes it off the list, and a yes is never made up here.
    fn answer_written(&self, ask: Ask, answer: &Answer) -> Result<(), String> {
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
        let told = tell.map_or(Err("This cannot be answered here.".into()), |f| f(&ask, text));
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
    Show { known: Vec<(u64, u64)>, wait_ms: u64 },
    /// The person's own answer, given there. Numbers begin anew with a new Tether; the time
    /// tells such two apart.
    Answer { id: u64, at: u64, answer: Answer },
}

/// What it hears.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Standing {
    /// The number and the time of all that is open, oldest first.
    pub open: Vec<(u64, u64)>,
    /// Those it did not know, in full. When they are too much for one answer, the rest comes
    /// with the next one.
    pub new: Vec<Ask>,
}

impl Asks {
    fn show(&self, known: &[(u64, u64)], wait: Duration) -> Standing {
        let key = |o: &Open| (o.ask.id, o.ask.at);
        let open = lock(&self.0.open);
        let (open, _) = self.0.news.wait_timeout_while(open, wait.min(VISIT), |o| o.1.iter().map(key).eq(known.iter().copied())).unwrap_or_else(|p| p.into_inner());
        let all = open.1.iter().map(key).collect();
        let unknown: Vec<Ask> = open.1.iter().filter(|o| !known.contains(&key(o))).map(|o| o.ask.clone()).collect();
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
        if size(&ask) > MOST_SENT && !matches!(answer, Answer::Deny) {
            return Err("Read it in its tab first.".into());
        }
        self.answer(id, answer)
    }
}

fn size(ask: &Ask) -> usize {
    serde_json::to_vec(&ask.input).map_or(usize::MAX, |b| b.len())
}

fn short(ask: Ask) -> Ask {
    if size(&ask) > MOST_SENT { Ask { input: Value::Null, long: true, ..ask } } else { ask }
}

/// One that another machine hands over. It should keep to the same measure; one that does not
/// must not fill this one. None: no session asks like that.
pub(crate) fn from_afar(ask: Ask) -> Option<Ask> {
    let names = [&ask.session, &ask.cwd, &ask.tool].map(String::len).iter().sum::<usize>() + ask.tab.as_ref().map_or(0, String::len);
    (names <= MOST_NAMES).then(|| short(ask))
}

pub fn step(ptys: &PtyManager, step: Step) -> Result<Value, String> {
    match step {
        Step::Show { known, wait_ms } => serde_json::to_value(ptys.asks().show(&known, Duration::from_millis(wait_ms))).map_err(|e| e.to_string()),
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

fn decision(ask: &Ask, answer: &Answer) -> Result<Value, String> {
    match answer {
        Answer::Words { .. } => Err("This does not take words.".into()),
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
        asks.on_words(move |ask, text| {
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
        asks.on_words(move |ask, _| if a.withdraw(ask.id) { Err("withdrawn".into()) } else { Ok(()) });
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

    #[test]
    fn the_command_survives_a_folder_with_a_space() {
        let h = hooks("/Applications/My Tether.app/tether", None);
        assert_eq!(h["PermissionRequest"][0]["hooks"][0]["command"], "'/Applications/My Tether.app/tether' --ask");
        // On a server it finds its Tether in another place.
        let h = hooks("/t", Some(crate::lent::PLACE));
        assert_eq!(h["PermissionRequest"][0]["hooks"][0]["command"], "'/t' --ask lent");
        assert!(door(Some("lent")).ends_with("lent") && door(Some("alone")).ends_with("alone"));
        assert_eq!(door(Some("../elsewhere")), door(None));
    }
}
