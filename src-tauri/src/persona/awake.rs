//! One that is awake: how it starts and ends, what it says through the door, and what the tab shows
//! of it. Nothing here starts one by itself.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
#[cfg(unix)]
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{json, Value};

use super::budget::{Meter, Used};
use super::overview::Sources;
use super::tab::Account;
#[cfg(unix)]
use super::talk::Do;
use super::talk::{self, By, End};
use super::speak::Event;
use super::{lock, Id, Means, Personas, ProjectId};
use crate::limits::{self, Limits};
use crate::pty::{self, Doing, OnEvent};
use crate::shelf;

/// So long nothing has to be said about what it does.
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
    /// The name of the account it thinks on.
    account: String,
    /// What it was started with, to go on in a new process.
    accounts: Vec<Account>,
    with: With,
    /// Claude still has the last talk.
    goes_on: bool,
    meter: Meter,
    since: Instant,
    /// When it stood at its prompt for the first time.
    at_prompt: Option<Instant>,
    /// Claude has asked for its tools.
    tools: bool,
    /// Letters went to it before it said what it does. They may stand at its prompt.
    typed: bool,
    usd: Option<f64>,
    tokens: Option<u64>,
    /// The door and the lock. They go with it, in this order.
    _held: Box<dyn std::any::Any + Send>,
}

/// What the person had chosen when it was started.
#[derive(Clone, Default, PartialEq)]
#[cfg_attr(windows, allow(dead_code))]
struct With {
    account: String,
    /// The sum of its instructions, which hold its name.
    sum: String,
    model: String,
    effort: String,
    open: Vec<ProjectId>,
}

/// For the tab.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub state: &'static str,
    /// Words wait, or an answer is under way.
    pub busy: bool,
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
        // Claude asks for the tools after every question of its own at the start. So it stands at one
        // that says nothing of itself, or the computer is slow.
        None if !tools && age >= SILENT => "slow",
        None => "starts",
        Some(_) if !tools => if prompt.is_some_and(|p| p >= TOOLS_WITHIN) { "noTools" } else { "starts" },
        Some(Doing::Works) => "works",
        Some(Doing::Rests | Doing::Failed) => "ready",
    }
}

/// When the limit is over that an account has reached, in milliseconds: the last of its full windows.
fn until(all: &[Limits], account: &str, now: u64) -> Option<u64> {
    let own = all.iter().find(|l| l.account == account)?;
    own.windows.iter().filter(|w| w.percent >= 95.0).filter_map(|w| w.resets_at).map(|s| s * 1000).filter(|t| *t > now).max()
}

/// A talk that Claude can take up again has a transcript in its account.
#[cfg(unix)]
fn has_transcript(account: &str, session: &str) -> bool {
    let file = format!("{session}.jsonl");
    let projects = std::fs::read_dir(Path::new(account).join("projects")).into_iter().flatten().flatten();
    crate::sessions::is_uuid(session) && projects.into_iter().any(|p| std::fs::metadata(p.path().join(&file)).is_ok_and(|m| m.len() > 0))
}

impl Personas {
    /// `exe`: this program. `look`: everything an overview is made of.
    pub fn set_up(&self, exe: String, look: impl Fn() -> Sources + Send + Sync + 'static) {
        let _ = self.0.means.set(Means { exe, look: Box::new(look) });
    }

    /// Only at a click or a word of the person. When it is awake already this does nothing.
    pub fn start(&self, id: &Id, dir: &Path, accounts: &[Account], cols: u16, rows: u16) -> Result<(), String> {
        self.start_after(self.0.ends.load(Ordering::SeqCst), id, dir, accounts, cols, rows)
    }

    #[cfg(windows)]
    pub(super) fn start_after(&self, _: u64, _: &Id, dir: &Path, accounts: &[Account], _: u16, _: u16) -> Result<(), String> {
        super::tab::may_start(dir, &self.bounds(dir)?, accounts).map(drop)
    }

    /// `ends`: how often something was ended when the person asked for this. One end more, and it
    /// does not start.
    #[cfg(unix)]
    pub(super) fn start_after(&self, ends: u64, id: &Id, dir: &Path, accounts: &[Account], cols: u16, rows: u16) -> Result<(), String> {
        let _one = lock(&self.0.starting);
        while !self.start_once(ends, id, dir, accounts, cols, rows)? {}
        Ok(())
    }

    #[cfg(unix)]
    fn with(&self, id: &Id, dir: &Path, b: &super::bounds::Bounds) -> Result<With, String> {
        let instructions = self.character(dir, id)?.instructions(b.name.as_deref().unwrap_or_default());
        Ok(With { account: b.account.clone().unwrap_or_default(), sum: super::accepted::sha(instructions.as_bytes()), model: b.model.clone(), effort: b.effort.clone(), open: self.open(id, dir)?.1 })
    }

    /// False: the person has chosen something else meanwhile. Under `starting`.
    #[cfg(unix)]
    fn start_once(&self, ends: u64, id: &Id, dir: &Path, accounts: &[Account], cols: u16, rows: u16) -> Result<bool, String> {
        use super::{door, start, who, KIND};
        use crate::types::PtySpec;

        if *id != Id::Varde {
            return Err("There is only one persona yet.".into());
        }
        let bounds = self.bounds(dir)?;
        let account = super::tab::may_start(dir, &bounds, accounts)?;
        let name = bounds.name.clone().unwrap_or_default();
        let with = self.with(id, dir, &bounds)?;
        let instructions = self.character(dir, id)?.instructions(&name);
        let exe = self.0.means.get().ok_or("Tether is not ready yet.")?.exe.clone();
        if lock(&self.0.awake).contains_key(id) {
            return Ok(true);
        }
        start::claude_is_new_enough(account.env.as_deref())?;
        let home = dir.join("home");
        start::empty_home(&home)?;
        let held = start::only_here(dir)?;
        let file = dir.join(format!("instructions-{}.txt", id.file()));
        super::write_private(&file, instructions.as_bytes())?;

        // The last talk goes on when that is worth it, else a new one begins.
        let sum = with.sum.clone();
        let (last, _) = self.talk(id, dir, |t| t.goes_on(&account.config_dir, &sum, &with.open, shelf::now()).cloned())?;
        let last = last.filter(|l| has_transcript(&account.config_dir, &l.session));
        let goes_on = last.is_some();
        let meter = Meter::new(goes_on, last.as_ref().and_then(|l| l.usd));
        let session = last.map_or_else(who::uuid, |l| l.session);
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
            args: Some(start::argv(!goes_on, &session, &name, &bounds, &exe, &sock, &file.to_string_lossy())),
            cols,
            rows,
        };
        let watched;
        {
            // Whoever ends it waits for this, or has raised the count before.
            let mut awake = lock(&self.0.awake);
            if self.0.ends.load(Ordering::SeqCst) != ends {
                return Err("It was switched off meanwhile.".into());
            }
            if self.bounds(dir).and_then(|b| self.with(id, dir, &b)).ok().as_ref() != Some(&with) {
                return Ok(false);
            }
            let tab = self.0.hidden.open_unseen(spec, String::new())?;
            let Some(pid) = self.0.hidden.pid(&tab) else {
                let _ = self.0.hidden.kill(&tab);
                return Err("It ended at once.".into());
            };
            watched = tab.clone();
            let one = Awake {
                tab,
                pid,
                session: session.clone(),
                dir: dir.into(),
                account: account.name.clone(),
                accounts: accounts.to_vec(),
                with: with.clone(),
                goes_on,
                meter,
                since: Instant::now(),
                at_prompt: None,
                tools: false,
                typed: false,
                usd: None,
                tokens: None,
                _held: Box::new((door, held)),
            };
            // Its first hook waits at the door until `awake` is free.
            let _ = self.talk(id, dir, |t| {
                t.begin(&session, &account.config_dir, &sum, goes_on, shelf::now());
                t.sees(&with.open, shelf::now());
            });
            awake.insert(id.clone(), one);
        }
        // The terminal of the last one.
        if let Some(old) = lock(&self.0.gone).remove(id) {
            let _ = self.0.hidden.kill(&old);
        }
        self.tell(id, Event::State);
        self.watch(id.clone(), watched).map(|()| true)
    }

    /// After the person has changed something. One that runs with another choice ends, and starts anew
    /// with the next message: else it would go on where they do not want it any more.
    #[cfg(unix)]
    pub(super) fn fits(&self, id: &Id, dir: &Path) {
        let ended = {
            let mut awake = lock(&self.0.awake);
            let Some(a) = awake.get_mut(id).filter(|a| a.dir == *dir) else { return };
            if let Ok(now) = self.bounds(dir).and_then(|b| self.with(id, dir, &b)) {
                let same = With { open: Vec::new(), ..now.clone() } == With { open: Vec::new(), ..a.with.clone() };
                // One more project may be open to it at once. One less, and it has seen too much.
                if same && a.with.open.iter().all(|p| now.open.contains(p)) {
                    if now.open.len() > a.with.open.len() {
                        let _ = self.talk(id, dir, |t| t.sees(&now.open, shelf::now()));
                        a.with = now;
                    }
                    return;
                }
            }
            self.0.ends.fetch_add(1, Ordering::SeqCst);
            let _ = self.0.hidden.kill(&a.tab);
            awake.remove(id)
        };
        self.has_ended(id, ended, By::Settings);
    }

    #[cfg(windows)]
    pub(super) fn fits(&self, _: &Id, _: &Path) {}

    /// At a click: ends it when it is awake and starts it anew. Words that wait go on waiting.
    pub fn again(&self, id: &Id, dir: &Path, accounts: &[Account], cols: u16, rows: u16) -> Result<(), String> {
        let ends = self.take_down(id, By::Tether);
        self.start_after(ends, id, dir, accounts, cols, rows).inspect_err(|why| {
            let _ = self.talk(id, dir, |t| t.hold_all(End::Failed { why: why.clone() }));
        })
    }

    /// Looks after it until it ends: what waits goes out in its turn, and what has been quiet for long
    /// ends. One process is watched by one of these, known by its terminal: a talk that goes on has the
    /// same id in the next one.
    #[cfg(unix)]
    fn watch(&self, id: Id, tab: String) -> Result<(), String> {
        let inner = Arc::downgrade(&self.0);
        let mut n = 0_u32;
        let started = std::thread::Builder::new().name("persona-watch".into()).spawn(move || loop {
            std::thread::sleep(Duration::from_millis(200));
            let Some(inner) = inner.upgrade() else { return };
            n = n.wrapping_add(1);
            if !Personas(inner).look_after(&id, &tab, n.is_multiple_of(5)) {
                return;
            }
        });
        started.map(drop).map_err(|e| {
            self.end(&Id::Varde);
            e.to_string()
        })
    }

    /// False: it has ended. `switch`: the switch is looked at too.
    #[cfg(unix)]
    fn look_after(&self, id: &Id, tab: &str, switch: bool) -> bool {
        let (session, dir, doing, tools) = {
            let mut awake = lock(&self.0.awake);
            let Some(a) = awake.get_mut(id).filter(|a| a.tab == tab) else { return false };
            if !self.0.hidden.live_here().contains(&a.tab) {
                let ended = awake.remove(id);
                // Under the lock, so that the next start clears it away.
                lock(&self.0.gone).insert(id.clone(), tab.into());
                drop(awake);
                self.has_ended(id, ended, By::Itself);
                return false;
            }
            let doing = self.0.hidden.doing(&a.tab);
            if matches!(doing, Some(Doing::Rests | Doing::Failed)) {
                a.at_prompt.get_or_insert_with(Instant::now);
                if std::mem::take(&mut a.typed) {
                    // Ctrl+U takes them away, or they would go out with the next message.
                    let _ = self.0.hidden.write(&a.tab, b"\x15");
                }
            }
            (a.session.clone(), a.dir.clone(), doing, a.tools)
        };
        // Somebody may have switched it off without this tab.
        if switch && !super::is_on(&dir) {
            self.end(id);
            return false;
        }
        let Ok(((), mut todo)) = self.talk(id, &dir, |t| t.tick(&session, shelf::now(), doing, tools)) else { return true };
        while let Some(d) = todo.pop() {
            match d {
                Do::Hand { n, text } => {
                    let went = self.0.hidden.hand(tab, &text);
                    if let Ok(((), more)) = self.talk(id, &dir, |t| t.handed(n, went, shelf::now())) {
                        todo.extend(more);
                    }
                }
                // When it does not work any more there is nothing to stop. Its end is heard, or the time runs out.
                Do::Escape => drop(self.0.hidden.escape(tab)),
                Do::End => {
                    self.end_and_go_on(id, tab);
                    return false;
                }
                _ => {}
            }
        }
        true
    }

    /// Ends the process. When words wait, the talk goes on in a new one.
    #[cfg(unix)]
    fn end_and_go_on(&self, id: &Id, tab: &str) {
        let (ended, ends) = {
            let mut awake = lock(&self.0.awake);
            if awake.get(id).is_none_or(|a| a.tab != tab) {
                return;
            }
            let ends = self.0.ends.fetch_add(1, Ordering::SeqCst) + 1;
            let _ = self.0.hidden.kill(tab);
            (awake.remove(id), ends)
        };
        let Some(a) = ended else { return };
        let (dir, session, accounts) = (a.dir.clone(), a.session.clone(), a.accounts.clone());
        let waits = self.talk(id, &dir, |t| {
            t.ended(&session, By::Tether, shelf::now());
            t.waits()
        });
        // Its door and its lock, for the next one.
        drop(a);
        self.tell(id, Event::State);
        if waits.is_ok_and(|(w, _)| w) {
            if let Err(why) = self.start_after(ends, id, &dir, &accounts, 100, 30) {
                let _ = self.talk(id, &dir, |t| t.hold_all(End::Failed { why }));
            }
        }
    }

    /// Ends it, also in the middle of its start. The talk so far stays in Claude's own files.
    pub fn end(&self, id: &Id) {
        self.take_down(id, By::Person);
    }

    /// Gives the count of the ends with this one.
    fn take_down(&self, id: &Id, by: By) -> u64 {
        let (ended, ends) = {
            let mut awake = lock(&self.0.awake);
            let ends = self.0.ends.fetch_add(1, Ordering::SeqCst) + 1;
            let ended = awake.remove(id);
            for tab in ended.as_ref().map(|a| a.tab.clone()).into_iter().chain(lock(&self.0.gone).remove(id)) {
                let _ = self.0.hidden.kill(&tab);
            }
            (ended, ends)
        };
        self.has_ended(id, ended, by);
        ends
    }

    fn has_ended(&self, id: &Id, ended: Option<Awake>, by: By) {
        if let Some(a) = ended {
            let _ = self.talk(id, &a.dir, |t| t.ended(&a.session, by, shelf::now()));
            // Its door and its lock too, before the page asks.
            drop(a);
            self.tell(id, Event::State);
        }
    }

    /// Tether ends, and whoever is awake with it. They are never handed to the next Tether, and none
    /// comes back by itself; what was under way can be sent again there.
    pub fn end_all(&self) {
        self.end_each(By::Quit);
    }

    pub(super) fn end_each(&self, by: By) {
        let all = {
            let mut awake = lock(&self.0.awake);
            self.0.ends.fetch_add(1, Ordering::SeqCst);
            self.0.hidden.kill_all();
            lock(&self.0.gone).clear();
            std::mem::take(&mut *awake)
        };
        for (id, a) in all {
            self.has_ended(&id, Some(a), by);
        }
    }

    pub fn state(&self, id: &Id) -> State {
        let busy = self.busy(id);
        let awake = lock(&self.0.awake);
        let Some(a) = awake.get(id) else {
            return State { state: "asleep", busy, tab: lock(&self.0.gone).get(id).cloned(), usd: None, tokens: None };
        };
        let doing = if self.0.hidden.live_here().contains(&a.tab) { self.0.hidden.doing(&a.tab) } else { Some(Doing::Ended) };
        let state = word(doing, a.tools, a.since.elapsed(), a.at_prompt.map(|t| t.elapsed()));
        State { state, busy, tab: Some(a.tab.clone()), usd: a.usd, tokens: a.tokens }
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
        self.0.hidden.write(&tab, bytes)?;
        // Before it says what it does, nobody knows whether they answer a question or stand at its
        // prompt. After Enter nothing stands there.
        let keys = pty::keys(bytes);
        if !keys.is_empty() && self.0.hidden.doing(&tab).is_none() {
            if let Some(a) = lock(&self.0.awake).get_mut(id).filter(|a| a.tab == tab) {
                a.typed = !keys.ends_with(b"\r");
            }
        }
        Ok(())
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
        let (dir, account, goes_on) = {
            let awake = lock(&self.0.awake);
            let a = awake.get(id).filter(|a| a.session == talk).ok_or("It is asleep.")?;
            (a.dir.clone(), a.account.clone(), a.goes_on)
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
            (Some("tools"), Some("call")) => {
                let out = self.tool(id, &dir, &self.0.refs, what["name"].as_str().unwrap_or_default(), &what["args"]);
                if let Ok((_, open)) = self.open(id, &dir) {
                    self.call(id, &open);
                }
                Ok(out)
            }
            (Some("status"), _) => {
                own()?;
                let (usd, tokens) = (what["in"]["cost"].as_f64(), what["in"]["tokens"].as_u64());
                let (unused, _) = self.talk(id, &dir, |t| {
                    t.used(usd, tokens);
                    t.unused()
                })?;
                let mut new = 0.0;
                if let Some(a) = lock(&self.0.awake).get_mut(id).filter(|a| a.session == talk) {
                    new = usd.map_or(0.0, |u| a.meter.heard(u, unused));
                    (a.usd, a.tokens) = (usd.or(a.usd), tokens.or(a.tokens));
                }
                if new > 0.0 {
                    self.count(id, &dir, Used { usd: new, turns: 0 });
                }
                Ok(Value::Null)
            }
            (Some("hook"), _) => {
                own()?;
                let word = |key: &str| what["in"][key].as_str().unwrap_or_default();
                let now = shelf::now();
                let event = word("hook_event_name");
                let text = match event {
                    // After Claude has put its own talk together, it has lost what stood before it.
                    "SessionStart" => self.before_talk(id, &dir, goes_on && word("source") == "resume")?,
                    "UserPromptSubmit" => {
                        let (label, _) = self.talk(id, &dir, |t| t.prompt(word("prompt"), now))?;
                        self.before_turn(id, &dir, &label)
                    }
                    // Nothing is said at the others: a word at the end of an answer would make it go on.
                    _ => {
                        let limit = event == "StopFailure" && word("error") == "rate_limit";
                        let until = if limit { until(&limits::all(), &account, now) } else { None };
                        self.talk(id, &dir, |t| match event {
                            "MessageDisplay" => t.display(word("message_id"), what["in"]["index"].as_u64().unwrap_or(0), word("delta")),
                            "Stop" => t.stopped(word("last_assistant_message"), now),
                            "Interrupt" => t.interrupted(now),
                            "StopFailure" if limit => t.at_limit(until, now),
                            "StopFailure" => t.broke(talk::why_failed(word("error"), word("error_details")), now),
                            _ => {}
                        })?;
                        return Ok(Value::Null);
                    }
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
        assert_eq!(word(None, false, s(8), None), "slow", "it may stand at a question that says nothing of itself, or not");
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

    #[test]
    fn a_limit_ends_when_its_last_full_window_does() {
        let window = |name, percent, resets_at| limits::Window { name, percent, resets_at };
        let of = |windows| vec![Limits { account: "Main".into(), windows: vec![window("week", 100.0, Some(900))], at: 1 }, Limits { account: "Work".into(), windows, at: 1 }];
        assert_eq!(until(&of(vec![window("5 hours", 100.0, Some(50)), window("week", 40.0, Some(700))]), "Work", 10_000), Some(50_000));
        assert_eq!(until(&of(vec![window("5 hours", 99.0, Some(50)), window("week", 100.0, Some(700))]), "Work", 10_000), Some(700_000));
        // Old numbers and unknown accounts say nothing.
        assert_eq!(until(&of(vec![window("5 hours", 100.0, Some(5))]), "Work", 10_000), None);
        assert_eq!(until(&of(vec![window("5 hours", 100.0, None)]), "Work", 0), None);
        assert_eq!(until(&of(vec![]), "Other", 0), None);
    }

    #[cfg(unix)]
    impl Personas {
        /// A small program in place of Claude.
        pub(in crate::persona) fn awake_for_test(&self, script: &str, talk: &str, dir: &Path) -> String {
            let tab = self.0.hidden.run_sh(script);
            let pid = self.0.hidden.pid(&tab).unwrap();
            let one = Awake {
                tab: tab.clone(),
                pid,
                session: talk.into(),
                dir: dir.into(),
                account: "Work".into(),
                accounts: Vec::new(),
                with: With::default(),
                goes_on: false,
                meter: Meter::new(false, None),
                since: Instant::now(),
                at_prompt: None,
                tools: false,
                typed: false,
                usd: None,
                tokens: None,
                _held: Box::new(()),
            };
            let _ = self.talk(&Id::Varde, dir, |t| t.begin(talk, "/a", "sum", false, shelf::now()));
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
        assert!(out["hookSpecificOutput"]["hookEventName"] == "UserPromptSubmit" && text.starts_with("tether\n  turn: 1\n  speaker: unknown\n"), "{out}");
        assert!(!out.to_string().contains("Hello"));
        assert!(heard("one", hook("one", "SessionStart")).unwrap()["hookSpecificOutput"]["additionalContext"].as_str().unwrap().starts_with("tether\n  now: "));
        for event in ["MessageDisplay", "Stop", "Interrupt", "StopFailure", "x"] {
            assert_eq!(heard("one", hook("one", event)), Ok(Value::Null), "{event}");
        }
        assert_eq!(all.page(&Id::Varde, &dir, None, 9).unwrap().turns[0].end, Some(End::Answered));
        assert_eq!(heard("one", hook("two", "UserPromptSubmit")), Err("This is another talk.".into()));
        assert_eq!(heard("two", hook("two", "UserPromptSubmit")), Err("It is asleep.".into()));

        assert_eq!(heard("one", json!({ "from": "status", "in": { "session_id": "one", "cost": 0.12, "tokens": 18000 } })), Ok(Value::Null));
        assert!(heard("one", json!({ "from": "status", "in": { "cost": 9.0 } })).is_err());
        assert_eq!((all.state(&Id::Varde).usd, all.state(&Id::Varde).tokens), (Some(0.12), Some(18000)));
        assert_eq!(super::super::budget::today(&dir, &Id::Varde, shelf::now()), Ok(Used { usd: 0.12, turns: 1 }));
        assert!(heard("one", json!({ "from": "x" })).is_err());
        assert_eq!(heard("one", json!({ "from": "tools", "op": "call", "name": "act" })).unwrap()["ok"], false);
        all.end_all();
        assert!(heard("one", hook("one", "UserPromptSubmit")).is_err());
        assert_eq!(all.state(&Id::Varde), State { state: "asleep", busy: false, tab: None, usd: None, tokens: None });
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
