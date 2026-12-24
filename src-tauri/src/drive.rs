//! Sessions that use the window of Tether.
//!
//! A session hands in a list of steps with one tool, or with `tether app` in a script. The steps
//! wait here, on the machine where the session runs, until a window that shows its terminal
//! fetches them, does them and brings back what came of it. What a session may do, and what the
//! person is asked first, is decided in that window: nothing here is trusted to say so.

use std::collections::BTreeMap;
use std::io::Read;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::pty::PtyManager;

/// So long a window may take to notice that something waits.
const FETCH_WITHIN: Duration = Duration::from_secs(8);
/// So long the steps may take, with a question to the person among them.
const DONE_WITHIN: Duration = Duration::from_secs(170);
/// More than both, for the one that asked.
pub const ANSWER_WITHIN: Duration = Duration::from_secs(185);
const MOST_STEPS: usize = 40;
const MOST_OPEN: usize = 16;

const NOBODY: &str = "No window of Tether shows this session now, so there is nothing to use. The person has to open its tab first.";
const SLOW: &str = "The window did not finish in time. Look at it again before you repeat anything: some of it may have been done.";

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Wanted {
    id: u64,
    /// The terminal of the session, on its machine, and its process.
    tab: String,
    pid: u32,
    title: String,
    steps: Value,
}

#[derive(Default)]
struct State {
    next: u64,
    open: Vec<Wanted>,
    /// Fetched and not finished: what came of it, once it is known.
    away: BTreeMap<u64, Option<(String, bool)>>,
}

#[derive(Default)]
struct Inner {
    state: Mutex<State>,
    news: Condvar,
}

#[derive(Clone, Default)]
pub struct Drive(Arc<Inner>);

impl Drive {
    fn ask(&self, tab: &str, pid: u32, title: String, steps: Value, fetch: Duration, done: Duration) -> (String, bool) {
        let mut s = lock(&self.0.state);
        if s.open.len() + s.away.len() >= MOST_OPEN {
            return ("Too much waits for the window already.".into(), true);
        }
        s.next += 1;
        let id = s.next;
        s.open.push(Wanted { id, tab: tab.into(), pid, title, steps });
        self.0.news.notify_all();
        let (mut s, _) = self.0.news.wait_timeout_while(s, fetch, |s| s.open.iter().any(|w| w.id == id)).unwrap_or_else(|p| p.into_inner());
        if s.open.iter().any(|w| w.id == id) {
            s.open.retain(|w| w.id != id);
            return (NOBODY.into(), true);
        }
        let (mut s, _) = self.0.news.wait_timeout_while(s, done, |s| matches!(s.away.get(&id), Some(None))).unwrap_or_else(|p| p.into_inner());
        s.away.remove(&id).flatten().unwrap_or_else(|| (SLOW.into(), true))
    }

    /// The next of the sessions in `tabs`, or of all. Waits for one.
    fn fetch(&self, tabs: Option<&[String]>, wait: Duration) -> Option<Wanted> {
        let ours = |w: &Wanted| tabs.is_none_or(|t| t.contains(&w.tab));
        let until = Instant::now() + wait;
        let mut s = lock(&self.0.state);
        loop {
            if let Some(at) = s.open.iter().position(ours) {
                let w = s.open.remove(at);
                s.away.insert(w.id, None);
                self.0.news.notify_all();
                return Some(w);
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            s = self.0.news.wait_timeout(s, left).unwrap_or_else(|p| p.into_inner()).0;
        }
    }

    fn done(&self, id: u64, text: String, wrong: bool) {
        if let Some(a) = lock(&self.0.state).away.get_mut(&id) {
            *a = Some((text, wrong));
            self.0.news.notify_all();
        }
    }
}

/// Whether a request of a session is for the window, and what it hears.
pub fn take(ptys: &PtyManager, tab: Option<&str>, what: &Value) -> Option<(String, bool)> {
    if what["op"] != "app" {
        return None;
    }
    let steps = match &what["steps"] {
        Value::Array(a) if !a.is_empty() && a.len() <= MOST_STEPS => what["steps"].clone(),
        Value::Array(a) if a.is_empty() => json!([{ "do": "help" }]),
        Value::Array(_) => return Some((format!("{MOST_STEPS} steps in one call is the most."), true)),
        Value::Null => json!([{ "do": "help" }]),
        _ => return Some(("\"steps\" is a list, such as [{\"do\": \"look\"}].".into(), true)),
    };
    let known = tab.and_then(|t| Some((t, ptys.pid(t)?, ptys.list_here().into_iter().find(|p| p.id == t)?)));
    let Some((tab, pid, info)) = known else { return Some(("Tether does not know this terminal.".into(), true)) };
    // Asked from a shell it is no session, and the person sees that.
    let title = crate::pty::claude_title(&info.note).unwrap_or_else(|| "A shell".into());
    Some(ptys.drive().ask(tab, pid, title, steps, FETCH_WITHIN, DONE_WITHIN))
}

// ---------------------------------------------------------------- for windows, here and on other machines

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Step {
    /// `tabs`: the terminals of that machine which this window shows. None: all.
    Fetch { #[serde(default)] tabs: Option<Vec<String>>, wait_ms: u64 },
    Done { id: u64, text: String, wrong: bool },
}

pub fn step(ptys: &PtyManager, step: Step) -> Result<Value, String> {
    match step {
        Step::Fetch { tabs, wait_ms } => {
            let got = ptys.drive().fetch(tabs.as_deref(), Duration::from_millis(wait_ms.min(25_000)));
            serde_json::to_value(got).map_err(|e| e.to_string())
        }
        Step::Done { id, text, wrong } => {
            ptys.drive().done(id, text, wrong);
            Ok(Value::Null)
        }
    }
}

/// What the sessions of a machine want of this window. Null when there is nothing, and false when
/// this window shows no terminal of that machine.
#[cfg(feature = "gui")]
#[tauri::command]
pub async fn drive_step(ptys: tauri::State<'_, PtyManager>, machine: String, what: Step) -> Result<Value, String> {
    let ptys = ptys.inner().clone();
    let run = move || {
        let mut what = what;
        if let (Step::Fetch { tabs, .. }, true) = (&mut what, machine.starts_with("peer:")) {
            let shown: Vec<String> = ptys.far_places().unwrap_or_default().into_iter().filter(|(_, m, _)| *m == machine).map(|(.., t)| t).collect();
            if shown.is_empty() {
                return Ok(Value::Bool(false));
            }
            *tabs = Some(shown);
        }
        crate::peer::ask_within(&machine, "drive_step", json!(what), Duration::from_secs(40)).unwrap_or_else(|| step(&ptys, what))
    };
    tauri::async_runtime::spawn_blocking(run).await.map_err(|e| e.to_string())?
}

// ---------------------------------------------------------------- the tool of a session

pub fn tool() -> Value {
    json!({
        "name": "tether_app",
        "description": "Uses the Tether window as the person does: show a tab or view, open a session or a file, start an idea, move a session to another account or machine, use any button or right-click menu. Takes a list of steps, done in order until one fails, so chain them in one call. \
Start with [{\"do\":\"help\"}] for all steps, or [{\"do\":\"look\"}] to read the window as text with numbers to press; {\"do\":\"picture\"} shows it as an image. \
Example: [{\"do\":\"show\",\"what\":\"accounts\"},{\"do\":\"menu\",\"name\":\"Fix login\"},{\"do\":\"press\",\"name\":\"Continue with Work\"}]. \
The person is asked in the window before anything that changes something; answers to questions and permissions are the person's alone.",
        "inputSchema": {
            "type": "object",
            "properties": { "steps": { "type": "array", "items": { "type": "object", "properties": { "do": { "type": "string" } }, "required": ["do"], "additionalProperties": true } } },
            "required": ["steps"],
            "additionalProperties": false
        }
    })
}

/// A picture travels at the end of the text, behind this.
const PICTURE: &str = "\n\u{1}jpeg:";

/// The text, and the picture in base64 when one came with it.
pub fn split(text: &str) -> (&str, Option<&str>) {
    match text.rsplit_once(PICTURE) {
        Some((t, p)) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b)) => (t, Some(p)),
        _ => (text, None),
    }
}

pub const RULES: &str = "tether_app uses the window of Tether for you, when the person asks for something there.";

/// `tether app`: the same from a shell. Steps as JSON, one step or a list, as argument or as input.
pub fn run(given: Option<String>) -> i32 {
    let text = given.unwrap_or_else(|| {
        let mut t = String::new();
        let _ = std::io::stdin().take(1024 * 1024).read_to_string(&mut t);
        t
    });
    let steps = match serde_json::from_str::<Value>(text.trim()) {
        Ok(Value::Array(a)) => Value::Array(a),
        Ok(one @ Value::Object(_)) => json!([one]),
        // One word is a step without anything else: `tether app look`.
        _ if !text.trim().is_empty() && text.trim().chars().all(char::is_alphanumeric) => json!([{ "do": text.trim() }]),
        _ => {
            eprintln!("Steps are JSON, such as '[{{\"do\":\"look\"}}]'. See: tether app help");
            return 2;
        }
    };
    let Ok(tab) = std::env::var(crate::ask::TAB) else {
        eprintln!("This works in a terminal of Tether only.");
        return 1;
    };
    let dir = crate::machines::config_dir();
    let doors = [dir.clone(), dir.join(crate::lent::PLACE), dir.join(crate::lent::ALONE)];
    let what = json!({ "op": "app", "steps": steps });
    match doors.iter().find_map(|d| crate::room::carry(d, Some(tab.clone()), what.clone())) {
        Some((text, wrong)) => {
            let (text, picture) = split(&text);
            println!("{text}");
            if let Some(bytes) = picture.and_then(|p| base64::engine::general_purpose::STANDARD.decode(p).ok()) {
                let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
                let file = std::env::temp_dir().join(format!("tether-picture-{ms}.jpg"));
                match std::fs::write(&file, bytes) {
                    Ok(()) => println!("{}", file.display()),
                    Err(e) => eprintln!("The picture could not be written: {e}"),
                }
            }
            wrong as i32
        }
        None => {
            eprintln!("Tether is not running.");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: Duration = Duration::from_secs(5);
    const SHORT: Duration = Duration::from_millis(60);

    fn asked(d: &Drive, tab: &'static str, fetch: Duration, done: Duration) -> std::thread::JoinHandle<(String, bool)> {
        let d = d.clone();
        std::thread::spawn(move || d.ask(tab, 7, "Shop".into(), json!([{ "do": "look" }]), fetch, done))
    }

    #[test]
    fn steps_reach_the_window_that_shows_the_session_and_come_back() {
        let d = Drive::default();
        let t = asked(&d, "pty-2", LONG, LONG);
        assert_eq!(d.fetch(Some(&["pty-1".into()]), SHORT), None, "that one shows another session");
        let w = d.fetch(Some(&["pty-2".into()]), LONG).unwrap();
        assert_eq!((w.title.as_str(), w.pid, &w.steps[0]["do"]), ("Shop", 7, &json!("look")));
        assert_eq!(d.fetch(None, SHORT), None, "nobody does it twice");
        d.done(w.id + 1, "x".into(), false);
        d.done(w.id, "seen".into(), false);
        assert_eq!(t.join().unwrap(), ("seen".into(), false));
        d.done(w.id, "late".into(), false);
        assert!(lock(&d.0.state).away.is_empty());
    }

    #[test]
    fn without_a_window_or_an_answer_it_ends_and_says_so() {
        let d = Drive::default();
        assert_eq!(asked(&d, "pty-1", SHORT, LONG).join().unwrap(), (NOBODY.into(), true));
        assert_eq!(d.fetch(None, SHORT), None, "it does not happen afterwards");
        let t = asked(&d, "pty-1", LONG, SHORT);
        assert!(d.fetch(None, LONG).is_some());
        assert_eq!(t.join().unwrap(), (SLOW.into(), true));
    }

    #[test]
    fn a_picture_is_told_from_the_text() {
        assert_eq!(split("1. Here it is.\n\u{1}jpeg:/9j/4AAQ=="), ("1. Here it is.", Some("/9j/4AAQ==")));
        assert_eq!(split("no picture"), ("no picture", None));
        assert_eq!(split("x\n\u{1}jpeg:not one"), ("x\n\u{1}jpeg:not one", None));
    }

    #[test]
    fn who_is_no_terminal_of_this_tether_does_nothing() {
        let p = PtyManager::default();
        assert!(take(&p, Some("pty-1"), &json!({ "op": "app", "steps": [{ "do": "look" }] })).unwrap().1);
        assert!(take(&p, None, &json!({ "op": "app" })).unwrap().1);
        assert!(take(&p, None, &json!({ "op": "app", "steps": "look" })).unwrap().0.contains("list"));
        assert!(take(&p, None, &json!({ "op": "read" })).is_none());
    }
}
