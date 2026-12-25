//! What Claude asks the person, for the mark at the top of the screen.
//!
//! Claude runs `tether --ask` as a hook when it asks for permission or has a question, and shows
//! the same thing in its terminal. The helper hands the question to the Tether that is running
//! and waits. Whichever is answered first counts: Claude ends the helper when the person answers
//! in the terminal, and that withdraws the question here.
//!
//! Nothing here decides anything. Without a click, without Tether, or when anything goes wrong,
//! the helper says nothing, and Claude waits in its terminal as it always did.
//!
//! The way in only takes questions. An answer comes from the window alone, so that no program,
//! and no session, can answer itself through it.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// The terminal a program runs in, for the programs in it.
pub const TAB: &str = "TETHER_TAB";
/// More than any question; a file that Claude wants to write comes along in full.
const MAX_ASK: u64 = 16 * 1024 * 1024;
const HELLO_WITHIN: Duration = Duration::from_secs(5);
const ROOM_WITHIN: Duration = Duration::from_secs(15);
/// So many open questions are a mistake somewhere.
const MOST: usize = 64;
/// As long as a hook may take, in seconds: until the person is back.
const PATIENCE: u32 = 7 * 24 * 3600;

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

/// The part of `claude --settings` that has Claude call the helper.
pub fn hooks(exe: &str) -> Value {
    let command = format!("{} --ask", crate::ssh::sh_quote(exe));
    json!({ "PermissionRequest": [{ "hooks": [{ "type": "command", "command": command, "timeout": PATIENCE }] }] })
}

// ---------------------------------------------------------------------------
// The helper
// ---------------------------------------------------------------------------

/// `tether --ask`. Always ends well: a failure must not reach Claude.
pub fn run() -> i32 {
    let mut hook = String::new();
    if std::io::stdin().take(MAX_ASK).read_to_string(&mut hook).is_ok() {
        leave_with_claude();
        if let Some(answer) = put(&crate::machines::config_dir(), std::env::var(TAB).ok(), &hook) {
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

/// Hands a question to the Tether that runs and waits for the answer. None: nobody answers here.
pub(crate) fn put(dir: &Path, tab: Option<String>, hook: &str) -> Option<String> {
    hand_over(dir, tab, serde_json::from_str(hook).ok()?, None)
}

/// What a session asks of the room, and what it hears.
pub(crate) fn room(dir: &Path, tab: Option<String>, what: Value) -> Option<String> {
    hand_over(dir, tab, Value::Null, Some(what))
}

fn hand_over(dir: &Path, tab: Option<String>, hook: Value, room: Option<Value>) -> Option<String> {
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
    let mut answer = String::new();
    line.read_to_string(&mut answer).ok()?;
    // Cut off half way it is no answer.
    answer.ends_with('\n').then_some(answer)
}

// ---------------------------------------------------------------------------
// Tether
// ---------------------------------------------------------------------------

/// A question as the window shows it.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Ask {
    pub id: u64,
    pub tab: Option<String>,
    pub session: String,
    pub cwd: String,
    pub tool: String,
    pub input: Value,
    /// Milliseconds since 1970.
    pub at: u64,
}

/// The questions of an ask with their choices, and what was answered to each.
type Over = (Ask, Option<Vec<String>>);

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Answer {
    Allow,
    Deny,
    /// The chosen label of each question; several joined with commas.
    Choose { answers: BTreeMap<String, String> },
}

struct Open {
    ask: Ask,
    line: TcpStream,
}

type OnChange = Box<dyn Fn() + Send + Sync>;
type OnOver = Box<dyn Fn(Over) + Send + Sync>;
type OnRoom = Arc<dyn Fn(Option<&str>, &Value) -> (String, bool) + Send + Sync>;

#[derive(Default)]
struct Inner {
    open: Mutex<(u64, Vec<Open>)>,
    changed: Mutex<Option<OnChange>>,
    room: Mutex<Option<OnRoom>>,
    over: Mutex<Option<OnOver>>,
}

/// The questions that are open now, oldest first.
#[derive(Clone, Default)]
pub struct Asks(Arc<Inner>);

/// What the person is asked can only be answered with a yes where a yes is enough: a question
/// needs its choice, and a plan is read in the terminal.
const QUESTION: &str = "AskUserQuestion";
const PLAN: &str = "ExitPlanMode";

impl Asks {
    pub fn on_change(&self, f: impl Fn() + Send + Sync + 'static) {
        *lock(&self.0.changed) = Some(Box::new(f));
    }

    /// `f` serves the room: the terminal that asks, and what.
    /// A question, not a permission, is over: with the answers that were given through here, or
    /// None when it ended in its terminal.
    pub fn on_over(&self, f: impl Fn(Over) + Send + Sync + 'static) {
        *lock(&self.0.over) = Some(Box::new(f));
    }

    fn over(&self, ask: Ask, answers: Option<Vec<String>>) {
        if ask.tool == QUESTION {
            if let Some(f) = &*lock(&self.0.over) {
                f((ask, answers));
            }
        }
    }

    pub fn on_room(&self, f: impl Fn(Option<&str>, &Value) -> (String, bool) + Send + Sync + 'static) {
        *lock(&self.0.room) = Some(Arc::new(f));
    }

    fn changed(&self) {
        if let Some(f) = &*lock(&self.0.changed) {
            f();
        }
    }

    pub fn list(&self) -> Vec<Ask> {
        lock(&self.0.open).1.iter().map(|o| o.ask.clone()).collect()
    }

    /// Lets helpers in from now on. `key` is written beside the port, readable for this user only.
    pub fn listen(&self, dir: &Path, key: String) -> std::io::Result<()> {
        let door = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let at = Address { port: door.local_addr()?.port(), key: key.clone() };
        crate::peer::store::write_private(&address_file(dir), serde_json::to_string(&at)?.as_bytes()).map_err(std::io::Error::other)?;
        let asks = self.clone();
        std::thread::Builder::new().name("asks".into()).spawn(move || {
            for line in door.incoming().flatten() {
                let (asks, key) = (asks.clone(), key.clone());
                let _ = std::thread::Builder::new().name("ask".into()).spawn(move || asks.take(line, &key));
            }
        })?;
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
        let id = {
            let mut open = lock(&self.0.open);
            if open.1.len() >= MOST {
                return;
            }
            open.0 += 1;
            let id = open.0;
            let ask = Ask {
                id,
                tab: hello.tab,
                session: said("session_id"),
                cwd: said("cwd"),
                tool: said("tool_name"),
                input: hello.hook["tool_input"].clone(),
                at: crate::shelf::now(),
            };
            open.1.push(Open { ask, line });
            id
        };
        self.changed();
        // Nothing more is said on this line: reading ends when the helper does.
        let _ = reading.set_read_timeout(None);
        let _ = std::io::copy(&mut reading, &mut std::io::sink());
        if let Some(o) = self.remove(id) {
            self.changed();
            self.over(o.ask, None);
        }
    }

    fn remove(&self, id: u64) -> Option<Open> {
        let mut open = lock(&self.0.open);
        let at = open.1.iter().position(|o| o.ask.id == id)?;
        Some(open.1.remove(at))
    }

    /// The person's own answer. An error leaves the question open.
    pub fn answer(&self, id: u64, answer: &Answer) -> Result<(), String> {
        const GONE: &str = "This question is already answered.";
        let ask = self.list().into_iter().find(|a| a.id == id).ok_or(GONE)?;
        let decision = decision(&ask, answer)?;
        let mut open = self.remove(id).ok_or(GONE)?;
        self.changed();
        let out = json!({ "hookSpecificOutput": { "hookEventName": "PermissionRequest", "decision": decision } });
        let sent = open.line.write_all(format!("{out}\n").as_bytes());
        let _ = open.line.shutdown(Shutdown::Both);
        let sent = sent.map_err(|_| GONE.to_string());
        if let Answer::Choose { answers } = answer {
            // In the order they were asked.
            let said = questions(&ask).into_iter().filter_map(|(q, _)| answers.get(&q).cloned()).collect();
            self.over(ask, sent.is_ok().then_some(said));
        }
        sent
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

    use super::{Answer, Ask, Asks};

    fn own(webview: &Webview) -> Result<(), String> {
        if webview.label() == crate::app::MAIN_WINDOW { Ok(()) } else { Err("not from here".into()) }
    }

    #[tauri::command]
    pub async fn ask_show(webview: Webview, asks: State<'_, Asks>) -> Result<Vec<Ask>, String> {
        own(&webview)?;
        Ok(asks.list())
    }

    #[tauri::command]
    pub async fn ask_answer(webview: Webview, asks: State<'_, Asks>, id: u64, answer: Answer) -> Result<(), String> {
        own(&webview)?;
        asks.answer(id, &answer)
    }
}

fn decision(ask: &Ask, answer: &Answer) -> Result<Value, String> {
    match answer {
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
    fn the_command_survives_a_folder_with_a_space() {
        let h = hooks("/Applications/My Tether.app/tether");
        assert_eq!(h["PermissionRequest"][0]["hooks"][0]["command"], "'/Applications/My Tether.app/tether' --ask");
    }
}
