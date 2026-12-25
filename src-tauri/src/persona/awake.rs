//! One that is awake: how it starts and ends, what it says through the door, and what the tab shows
//! of it. Nothing here starts one by itself.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{json, Value};

use super::overview::{Refs, Sources};
use super::tab::Account;
use super::{block, lock, Id, Means, Personas};
use crate::pty::{self, Doing, OnEvent};
use crate::shelf;

/// So long nothing has to be said about what it does. After that it probably asks something.
const SILENT: Duration = Duration::from_secs(8);
/// So long after its first prompt its tools may take.
const TOOLS_WITHIN: Duration = Duration::from_secs(10);

#[cfg_attr(windows, allow(dead_code))]
pub struct Awake {
    /// Its hidden terminal.
    tab: String,
    /// Its Claude. Only what runs under it gets an answer at the door.
    pid: u32,
    /// The id of its talk for Claude.
    session: String,
    dir: PathBuf,
    /// The short names of this talk.
    refs: Arc<Mutex<Refs>>,
    since: Instant,
    /// When it stood at its prompt for the first time.
    at_prompt: Option<Instant>,
    /// Claude has asked for its tools.
    tools: bool,
    usd: Option<f64>,
    tokens: Option<u64>,
    /// The door and the lock. They go with it, in this order.
    _held: Box<dyn std::any::Any + Send>,
}

/// For the tab.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub state: &'static str,
    /// Its terminal, also after it ended by itself: the last words may say why.
    pub tab: Option<String>,
    /// Of this talk, by list price.
    pub usd: Option<f64>,
    pub tokens: Option<u64>,
}

/// `age`: since it was started. `prompt`: since it first stood at its prompt.
fn word(doing: Option<Doing>, tools: bool, age: Duration, prompt: Option<Duration>) -> &'static str {
    match doing {
        Some(Doing::Ended) => "asleep",
        Some(Doing::Asks) => "asks",
        // Claude asks for the tools after every question of its own at the start.
        None if !tools && age >= SILENT => "asks",
        None => "starts",
        Some(_) if !tools => if prompt.is_some_and(|p| p >= TOOLS_WITHIN) { "noTools" } else { "starts" },
        Some(Doing::Works) => "works",
        Some(Doing::Rests | Doing::Failed) => "ready",
    }
}

impl Personas {
    /// `exe`: this program. `look`: everything an overview is made of.
    pub fn set_up(&self, exe: String, look: impl Fn() -> Sources + Send + Sync + 'static) {
        let _ = self.0.means.set(Means { exe, look: Box::new(look) });
    }

    /// Only at a click of the person. When it is awake already this does nothing.
    #[cfg(windows)]
    pub fn start(&self, _: &Id, dir: &Path, accounts: &[Account], _: u16, _: u16) -> Result<(), String> {
        super::tab::may_start(dir, &self.bounds(dir)?, accounts).map(drop)
    }

    /// Only at a click of the person. When it is awake already this does nothing.
    #[cfg(unix)]
    pub fn start(&self, id: &Id, dir: &Path, accounts: &[Account], cols: u16, rows: u16) -> Result<(), String> {
        use super::{door, start, who, KIND};
        use crate::types::PtySpec;

        if *id != Id::Varde {
            return Err("There is only one persona yet.".into());
        }
        let _one = lock(&self.0.starting);
        let ends = self.0.ends.load(Ordering::SeqCst);
        let bounds = self.bounds(dir)?;
        let account = super::tab::may_start(dir, &bounds, accounts)?;
        let name = bounds.name.clone().unwrap_or_default();
        let instructions = self.character(dir, id)?.instructions(&name);
        let exe = self.0.means.get().ok_or("Tether is not ready yet.")?.exe.clone();
        if lock(&self.0.awake).contains_key(id) {
            return Ok(());
        }
        start::claude_is_new_enough(account.env.as_deref())?;
        let home = dir.join("home");
        start::empty_home(&home)?;
        let held = start::only_here(dir)?;
        let file = dir.join(format!("instructions-{}.txt", id.file()));
        super::write_private(&file, instructions.as_bytes())?;

        let session = who::uuid();
        let refs = Arc::<Mutex<Refs>>::default();
        let inside = || (Arc::downgrade(&self.0), id.clone(), session.clone());
        let door = {
            let ((one, who, talk), (inner, whose, this)) = (inside(), inside());
            let may = move |pid: u32| {
                let Some(inner) = one.upgrade() else { return false };
                // Held through the start: who comes early waits here until it is known who is who.
                let claude = lock(&inner.awake).get(&who).filter(|a| a.session == talk).map(|a| a.pid);
                claude.is_some_and(|c| crate::remote::descends_from(pid, &[c].into()))
            };
            let answer = move |what: &Value| match inner.upgrade() {
                Some(inner) => Personas(inner).heard(&whose, &this, what),
                None => Err("Tether ends.".into()),
            };
            door::open(dir, may, answer)?
        };
        let sock = door::path_in(dir).to_string_lossy().into_owned();
        let spec = PtySpec {
            machine: crate::desk::HERE.into(),
            kind: KIND.into(),
            cwd: home.to_string_lossy().into_owned(),
            env_config_dir: account.env.clone(),
            args: Some(start::argv(true, &session, &name, &bounds, &exe, &sock, &file.to_string_lossy())),
            cols,
            rows,
        };
        {
            // Whoever ends it waits for this, or has raised the count before.
            let mut awake = lock(&self.0.awake);
            if self.0.ends.load(Ordering::SeqCst) != ends {
                return Err("It was switched off meanwhile.".into());
            }
            let tab = self.0.hidden.open_unseen(spec, String::new())?;
            let Some(pid) = self.0.hidden.pid(&tab) else {
                let _ = self.0.hidden.kill(&tab);
                return Err("It ended at once.".into());
            };
            let one = Awake { tab, pid, session: session.clone(), dir: dir.into(), refs, since: Instant::now(), at_prompt: None, tools: false, usd: None, tokens: None, _held: Box::new((door, held)) };
            awake.insert(id.clone(), one);
        }
        // The terminal of the last one.
        if let Some(old) = lock(&self.0.gone).remove(id) {
            let _ = self.0.hidden.kill(&old);
        }
        self.watch(id.clone(), session)
    }

    /// Notices when it ends by itself, and when it first stands at its prompt.
    #[cfg(unix)]
    fn watch(&self, id: Id, session: String) -> Result<(), String> {
        let inner = Arc::downgrade(&self.0);
        let started = std::thread::Builder::new().name("persona-watch".into()).spawn(move || loop {
            std::thread::sleep(Duration::from_millis(200));
            let Some(inner) = inner.upgrade() else { return };
            let mut awake = lock(&inner.awake);
            let Some(a) = awake.get_mut(&id).filter(|a| a.session == session) else { return };
            if inner.hidden.live_here().contains(&a.tab) {
                if matches!(inner.hidden.doing(&a.tab), Some(Doing::Rests | Doing::Failed)) {
                    a.at_prompt.get_or_insert_with(Instant::now);
                }
                continue;
            }
            let ended = awake.remove(&id);
            // Under the lock, so that the next start clears it away.
            if let Some(a) = &ended {
                lock(&inner.gone).insert(id.clone(), a.tab.clone());
            }
            drop(awake);
            return;
        });
        started.map(drop).map_err(|e| {
            self.end(&Id::Varde);
            e.to_string()
        })
    }

    /// Ends it, also in the middle of its start. The talk so far stays in Claude's own files.
    pub fn end(&self, id: &Id) {
        self.0.ends.fetch_add(1, Ordering::SeqCst);
        let ended = {
            let mut awake = lock(&self.0.awake);
            let ended = awake.remove(id);
            for tab in ended.as_ref().map(|a| a.tab.clone()).into_iter().chain(lock(&self.0.gone).remove(id)) {
                let _ = self.0.hidden.kill(&tab);
            }
            ended
        };
        drop(ended);
    }

    /// Ends whoever is awake. They are never handed to the next Tether, and none comes back by itself.
    pub fn end_all(&self) {
        self.0.ends.fetch_add(1, Ordering::SeqCst);
        let all = {
            let mut awake = lock(&self.0.awake);
            self.0.hidden.kill_all();
            lock(&self.0.gone).clear();
            std::mem::take(&mut *awake)
        };
        drop(all);
    }

    pub fn state(&self, id: &Id) -> State {
        let awake = lock(&self.0.awake);
        let Some(a) = awake.get(id) else {
            return State { state: "asleep", tab: lock(&self.0.gone).get(id).cloned(), usd: None, tokens: None };
        };
        let doing = if self.0.hidden.live_here().contains(&a.tab) { self.0.hidden.doing(&a.tab) } else { Some(Doing::Ended) };
        let state = word(doing, a.tools, a.since.elapsed(), a.at_prompt.map(|t| t.elapsed()));
        State { state, tab: Some(a.tab.clone()), usd: a.usd, tokens: a.tokens }
    }

    // ------------------------------------------------------------ its terminal

    /// Shows its terminal in the page. The page that had it before gets nothing more.
    pub fn attach(&self, id: &Id, on_event: OnEvent) -> Result<String, String> {
        let tab = self.state(id).tab.ok_or("It is asleep.")?;
        self.0.hidden.attach(&tab, on_event)?;
        Ok(tab)
    }

    /// Keys of the person. They pass only while Claude itself asks something, such as whether it may
    /// trust its folder: words in a talk would arrive without anybody knowing whose they are. What
    /// the terminal itself answers always passes.
    pub fn type_in(&self, id: &Id, bytes: &[u8]) -> Result<(), String> {
        let tab = lock(&self.0.awake).get(id).map(|a| a.tab.clone()).ok_or("It is asleep.")?;
        if !pty::keys(bytes).is_empty() && !matches!(self.0.hidden.doing(&tab), None | Some(Doing::Asks)) {
            return Err("Here you can only answer what Claude itself asks.".into());
        }
        self.0.hidden.write(&tab, bytes)
    }

    pub fn resize(&self, tab: &str, cols: u16, rows: u16) -> Result<(), String> {
        self.0.hidden.resize(tab, cols, rows)
    }

    pub fn ack(&self, tab: &str, bytes: u64) {
        self.0.hidden.ack(tab, bytes);
    }

    // ------------------------------------------------------------ what comes through the door

    /// `talk`: the one the door was opened for.
    pub fn heard(&self, id: &Id, talk: &str, what: &Value) -> Result<Value, String> {
        let (dir, refs) = {
            let awake = lock(&self.0.awake);
            let a = awake.get(id).filter(|a| a.session == talk).ok_or("It is asleep.")?;
            (a.dir.clone(), Arc::clone(&a.refs))
        };
        let own = || if what["in"]["session_id"] == *talk { Ok(()) } else { Err("This is another talk.".to_string()) };
        let change = |f: &dyn Fn(&mut Awake)| {
            if let Some(a) = lock(&self.0.awake).get_mut(id).filter(|a| a.session == talk) {
                f(a);
            }
            Ok(Value::Null)
        };
        match (what["from"].as_str(), what["op"].as_str()) {
            (Some("tools"), Some("list")) => change(&|a| a.tools = true),
            (Some("tools"), Some("call")) => Ok(self.tool(id, &dir, &refs, what["name"].as_str().unwrap_or_default(), &what["args"])),
            (Some("status"), _) => {
                own()?;
                change(&|a| {
                    a.usd = what["in"]["cost"].as_f64().or(a.usd);
                    a.tokens = what["in"]["tokens"].as_u64().or(a.tokens);
                })
            }
            (Some("hook"), _) => {
                own()?;
                let event = what["in"]["hook_event_name"].as_str().unwrap_or_default();
                let text = match event {
                    "SessionStart" => block::start(self.last_note(id, &dir, &refs).as_ref(), shelf::now()),
                    "UserPromptSubmit" => block::turn(shelf::now()),
                    // Nothing is said at the others: a word at the end of an answer would make it go on.
                    _ => return Ok(Value::Null),
                };
                Ok(json!({ "hookSpecificOutput": { "hookEventName": event, "additionalContext": text } }))
            }
            _ => Err("not known here".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_state_says_what_the_person_can_do() {
        let s = Duration::from_secs;
        assert_eq!(word(None, false, s(7), None), "starts");
        assert_eq!(word(None, false, s(8), None), "asks", "it may stand at a question that says nothing of itself");
        assert_eq!(word(None, true, s(60), None), "starts");
        assert_eq!(word(Some(Doing::Asks), false, s(1), None), "asks");
        // Its tools have ten seconds from its first prompt on, however long a question took before.
        assert_eq!(word(Some(Doing::Rests), false, s(90), Some(s(9))), "starts");
        assert_eq!(word(Some(Doing::Rests), false, s(90), Some(s(10))), "noTools");
        assert_eq!(word(Some(Doing::Asks), false, s(90), Some(s(10))), "asks");
        for (doing, is) in [(Doing::Rests, "ready"), (Doing::Failed, "ready"), (Doing::Works, "works"), (Doing::Asks, "asks"), (Doing::Ended, "asleep")] {
            assert_eq!(word(Some(doing), true, s(90), Some(s(60))), is);
        }
    }

    #[cfg(unix)]
    impl Personas {
        /// A small program in place of Claude.
        pub(in crate::persona) fn awake_for_test(&self, script: &str, talk: &str, dir: &Path) -> String {
            let tab = self.0.hidden.run_sh(script);
            let pid = self.0.hidden.pid(&tab).unwrap();
            let one = Awake { tab: tab.clone(), pid, session: talk.into(), dir: dir.into(), refs: Arc::default(), since: Instant::now(), at_prompt: None, tools: false, usd: None, tokens: None, _held: Box::new(()) };
            lock(&self.0.awake).insert(Id::Varde, one);
            tab
        }
    }

    #[cfg(unix)]
    #[test]
    fn what_comes_through_the_door_belongs_to_this_talk() {
        let dir = crate::machines::tests::temp_dir("persona-heard");
        let all = Personas::new();
        all.awake_for_test("exec sleep 1000", "one", &dir);
        let heard = |talk: &str, what: Value| all.heard(&Id::Varde, talk, &what);
        let hook = |session: &str, event: &str| json!({ "from": "hook", "in": { "session_id": session, "hook_event_name": event, "prompt": "Hello" } });

        let out = heard("one", hook("one", "UserPromptSubmit")).unwrap();
        let text = out["hookSpecificOutput"]["additionalContext"].as_str().unwrap();
        assert!(out["hookSpecificOutput"]["hookEventName"] == "UserPromptSubmit" && text.starts_with("tether\n  speaker: unknown\n"), "{out}");
        assert!(!out.to_string().contains("Hello"));
        assert!(heard("one", hook("one", "SessionStart")).unwrap()["hookSpecificOutput"]["additionalContext"].as_str().unwrap().starts_with("tether\n  now: "));
        for event in ["Stop", "MessageDisplay", "Interrupt", "StopFailure", "x"] {
            assert_eq!(heard("one", hook("one", event)), Ok(Value::Null), "{event}");
        }
        assert_eq!(heard("one", hook("two", "UserPromptSubmit")), Err("This is another talk.".into()));
        assert_eq!(heard("two", hook("two", "UserPromptSubmit")), Err("It is asleep.".into()));

        assert_eq!(heard("one", json!({ "from": "status", "in": { "session_id": "one", "cost": 0.12, "tokens": 18000 } })), Ok(Value::Null));
        assert!(heard("one", json!({ "from": "status", "in": { "cost": 9.0 } })).is_err());
        assert_eq!((all.state(&Id::Varde).usd, all.state(&Id::Varde).tokens), (Some(0.12), Some(18000)));
        assert!(heard("one", json!({ "from": "x" })).is_err());
        assert_eq!(heard("one", json!({ "from": "tools", "op": "call", "name": "act" })).unwrap()["ok"], false);
        all.end_all();
        assert!(heard("one", hook("one", "UserPromptSubmit")).is_err());
        assert_eq!(all.state(&Id::Varde), State { state: "asleep", tab: None, usd: None, tokens: None });
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
