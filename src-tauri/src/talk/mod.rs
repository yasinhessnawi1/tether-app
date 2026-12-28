//! A session as a page beside its terminal: what was said, from the transcript, and what Claude does now.
//!
//! Off until the person switches it on. Nothing here runs by itself: the page asks while it shows a
//! session, and each look reads what is new. Claude's files are only read, and only `send` writes to a
//! terminal, when the person has pressed for it. Every session of this machine has a page, whenever it began. A session that began while this was on has a mod that
//! passes on what Claude writes while it is written (`door`); any other goes by its transcript.

pub mod back;
pub mod beside;
pub mod door;
pub mod far;
pub(crate) mod keys;
pub mod lists;
pub mod map;
pub mod plugins;
pub mod read;
pub mod rows;
mod seal;
pub mod send;
mod voice;
pub use voice::page_gone;
pub mod work;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;

use crate::machines;
use crate::pty::{Doing, PtyManager};
use crate::sessions::{self, RegistryEntry};
use crate::standing::Beside;
use read::Reader;
use rows::Row;

/// The most of one text the page gets when the person opens it.
const WHOLE: usize = 4 * 1024 * 1024;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn is_on() -> bool {
    machines::load_config_or_default().session_view
}

pub fn switch(on: bool) -> Result<(), String> {
    machines::update_config(|cfg| Ok((std::mem::replace(&mut cfg.session_view, on) != on, ())))
}

/// What Claude does, from all who say something about it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// Nobody has said anything yet.
    Starting,
    Prompt,
    Answers,
    Asks,
    /// The last answer broke off. It takes a prompt.
    Failed,
    Ended,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Facts {
    pub state: State,
    /// A command or a watcher runs on beside the prompt.
    pub background: bool,
    /// An agent or a workflow may run beside it, which can ask something at any moment.
    pub agents: bool,
    /// What it waits for, in Claude's words.
    pub waits_for: Option<String>,
    /// A card can answer that. None: Claude does not say what it is.
    pub card: Option<bool>,
    pub session: Option<String>,
    pub cwd: Option<String>,
    pub branch: Option<String>,
    pub model: Option<String>,
    pub context: Option<u64>,
    pub mode: Option<String>,
    pub version: Option<String>,
    /// This Claude Code is newer than the one Tether was made for.
    pub newer: bool,
    /// The mod is there: text comes as it is written, and a message can go while Claude works.
    pub live: bool,
    /// Nobody confirms that this conversation is the one that runs there: it may be an older one.
    pub guessed: bool,
    /// Why nothing can be read, if so.
    pub broken: Option<String>,
    /// Why the page of a session has nothing of what was said in it, if it should have.
    pub missing: Option<String>,
    /// Why text comes only once it is finished, if so.
    pub blocks: Option<Blocks>,
    /// What Claude suggests to say next.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggests: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Blocks {
    pub why: String,
    /// The same session started again would show its text live.
    pub restart: bool,
}

/// The mod needs so long to say that it is there, and Claude to write down what it does.
const COMES: Duration = Duration::from_secs(15);

/// `since`: how long this session has had a door for the mod. None: it began without one.
/// `tells`: its terminal says when it rests.
fn blocks_of(version: Option<&str>, live: bool, refused: bool, since: Option<Duration>, tells: bool) -> Option<Blocks> {
    // Before Claude has said which one it is nobody knows.
    let version = version.filter(|_| !live)?;
    let (why, restart) = if !map::live(Some(version)) {
        (format!("Tether cannot show text while it is written with this version of Claude Code ({version})."), false)
    } else if refused {
        ("Claude Code refuses the mod of Tether under this account. An organisation can set that.".into(), false)
    } else {
        match since {
            Some(t) if t < COMES => return None,
            Some(_) => ("The mod of Tether does not answer in this session.".into(), true),
            None => ("This session started without the mod of Tether, which passes Claude's words on while they are written.".into(), true),
        }
    };
    if restart && !tells {
        // On Windows, where nobody can end it without a risk.
        return Some(Blocks { why: format!("{why} Its terminal does not say when it rests, so Tether does not restart it: close its tab and open the same session again."), restart: false });
    }
    Some(Blocks { why, restart })
}

/// What `standing` says, and Claude's file where that one knows more: a menu the person has opened, and the
/// first moment. That the file says "busy" is no turn: it goes on saying so beside a prompt.
pub(crate) fn state_of(terminal: Option<Doing>, status: Option<&str>) -> State {
    use State::*;
    match (terminal, status) {
        (Some(Doing::Ended), _) => Ended,
        // Who says that it asks is right, whoever else has not noticed yet.
        (Some(Doing::Asks), _) | (_, Some("waiting")) => Asks,
        (_, Some("shell")) => Prompt,
        (Some(Doing::Works), _) => Answers,
        (Some(Doing::Failed), _) => Failed,
        (Some(Doing::Rests), _) | (None, Some("idle")) => Prompt,
        // Busy, or a word nobody knows: not free, and no question that is known.
        (None, Some(_)) => Answers,
        (None, None) => Starting,
    }
}

/// What Claude writes down about a process of its own.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct File {
    pub session: String,
    pub cwd: String,
    pub status: Option<String>,
    /// Since when, in ms since 1970; 0 when it does not say.
    pub status_at: u64,
    pub waits_for: Option<String>,
    pub version: Option<String>,
    /// The file is damaged: Claude does not write it any more, and another conversation may run by now.
    pub damaged: bool,
}

pub(crate) fn file_of(text: &str) -> Option<File> {
    let (v, whole) = sessions::first_json(text)?;
    let s = |k: &str| v[k].as_str().map(str::trim).filter(|s| !s.is_empty()).map(String::from);
    // It becomes a part of a path.
    let session = s("sessionId").filter(|id| sessions::is_uuid(id))?;
    let status = s("status");
    let waits_for = s("waitingFor").filter(|_| status.as_deref() == Some("waiting"));
    Some(File { session, cwd: crate::os::slashes(&s("cwd").unwrap_or_default()), status, status_at: v["statusUpdatedAt"].as_u64().unwrap_or(0), waits_for, version: s("version"), damaged: !whole })
}

impl File {
    /// What it says of now, for who wants to press a key. A damaged one is not written any more, and opens nothing.
    fn now(&self, terminal: Option<Doing>) -> Option<&str> {
        let status = self.status.as_deref()?;
        (!self.damaged || (terminal.is_none() && !matches!(status, "idle" | "shell"))).then_some(status)
    }
}

/// The account that a terminal was started with.
fn account(ptys: &PtyManager, tab: &str) -> Option<String> {
    let note: Value = serde_json::from_str(&ptys.note(tab)?).ok()?;
    note["spec"]["envConfigDir"].as_str().map(String::from)
}

/// Which of Claude's processes is the one in this terminal: one that is not started by another of them.
fn topmost(root: u32, all: &[RegistryEntry], under: impl Fn(u32, u32) -> bool) -> Option<u32> {
    let mine: Vec<u32> = all.iter().filter(|e| e.alive && under(e.pid, root)).map(|e| e.pid).collect();
    mine.iter().copied().find(|p| *p == root).or_else(|| mine.iter().copied().find(|p| !mine.iter().any(|q| q != p && under(*p, *q))))
}

fn under(pid: u32, root: u32) -> bool {
    crate::remote::descends_from(pid, &[root].into())
}

/// Claude's own file, and the process that it was found for. It speaks for no other one.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Its {
    pub file: PathBuf,
    pid: u32,
    /// When that process began. The number alone is given to another one later.
    began: Option<i64>,
}

impl Its {
    #[cfg(test)]
    pub fn at(file: PathBuf) -> Its {
        Its { file, pid: std::process::id(), began: None }
    }

    pub fn runs(&self) -> bool {
        // Linux counts it from its own clock, which can be off by a second.
        let same = self.began.zip(sessions::proc_start_secs(self.pid)).is_none_or(|(a, b)| (a - b).abs() <= 2);
        crate::os::alive(self.pid) && same
    }
}

/// The file of the session in this terminal now. As long as the process of `had` runs there is no other one: its file may
/// be gone or damaged, and a Claude that it has started itself has a whole one. After its end a new one may have come.
pub(crate) fn its_file(had: Option<Its>, root: Option<u32>) -> Option<Its> {
    let dirs = crate::profiles::profile_dirs("local").unwrap_or_default();
    its_file_in(had, root, &dirs.iter().map(|d| d.dir.as_str()).collect::<Vec<_>>())
}

fn its_file_in(had: Option<Its>, root: Option<u32>, dirs: &[&str]) -> Option<Its> {
    let found = root.and_then(|r| find_file(r, dirs));
    let other = |h: &Its| found.as_ref().is_none_or(|f| f.pid != h.pid);
    match had {
        Some(h) if h.runs() && other(&h) => Some(h),
        _ => found,
    }
}

/// In all of the folders at once: one that Claude has started may have its file in another one.
fn find_file(root: u32, dirs: &[&str]) -> Option<Its> {
    let mut all: Vec<(RegistryEntry, PathBuf)> = Vec::new();
    for d in dirs {
        let folder = Path::new(d).join("sessions");
        let known = sessions::local_registry(d);
        for e in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let p = e.path();
            let pid = p.file_stem().and_then(|s| s.to_str()?.parse::<u32>().ok()).filter(|_| p.extension().is_some_and(|e| e == "json"));
            let Some(pid) = pid.filter(|pid| !known.iter().any(|e| e.pid == *pid)) else { continue };
            // Nobody can read it, and it counts all the same, if it is not from before this process.
            let wrote = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|t| t.as_secs() as i64);
            let old = wrote.zip(sessions::proc_start_secs(pid)).is_some_and(|(w, s)| w + 2 < s);
            all.push((RegistryEntry { pid, session_id: String::new(), cwd: String::new(), bridge_session_id: None, alive: crate::os::alive(pid) && !old, updated_ms: None, whole: false }, p));
        }
        all.extend(known.into_iter().map(|e| {
            let p = folder.join(format!("{}.json", e.pid));
            (e, p)
        }));
    }
    let pid = topmost(root, &all.iter().map(|(e, _)| e.clone()).collect::<Vec<_>>(), under)?;
    let file = all.into_iter().find(|(e, _)| e.pid == pid && e.alive)?.1;
    Some(Its { file, pid, began: sessions::proc_start_secs(pid) })
}

/// The transcript of a session: where its folder says, or wherever it is.
pub(crate) fn find_transcript(file: &std::path::Path, of: &File) -> Option<PathBuf> {
    let name = format!("{}.jsonl", of.session);
    let near = file.parent()?.parent()?.join("projects").join(sessions::encode_cwd(&of.cwd)).join(&name);
    if near.is_file() {
        return Some(near);
    }
    sessions::transcript(&of.session)
}

fn args_of(note: &str) -> Vec<String> {
    let n: Value = serde_json::from_str(note).unwrap_or_default();
    n["spec"]["args"].as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect()
}

/// Why a terminal has no page. None: it has one.
pub fn unfit(note: &str) -> Option<&'static str> {
    let n: Value = serde_json::from_str(note).unwrap_or_default();
    let args = args_of(note);
    if n["spec"]["kind"] != "claude" || crate::remote::is_subcommand(&args) {
        return Some("No session runs in this tab.");
    }
    // A paired machine that opened it here calls this one by its key.
    if n["spec"]["machine"].as_str().is_some_and(|m| m != "local" && crate::peer::id_of(m).is_none()) {
        return Some("This session runs over ssh. A page needs Tether on that computer: pair the two, and open it there.");
    }
    if args.iter().any(|a| a == "--settings" || a.starts_with("--settings=")) {
        return Some("This session was started with settings of its own, so its questions come only in the terminal.");
    }
    None
}

/// Tether took the talk of this session back to before `to`, when its transcript was `at` long. Claude's process that
/// did it has its own file: another one reads the talk from the transcript, and has all of it.
#[derive(Clone)]
struct Went {
    file: PathBuf,
    session: String,
    to: String,
    at: u64,
}

/// A session that the page shows.
#[derive(Default)]
struct View {
    /// Until Claude has written it down itself.
    went: Option<Went>,
    /// What its terminal was started with. Counts only while Claude's own file names no session.
    started: Option<String>,
    file: Option<Its>,
    session: Option<String>,
    reader: Option<Reader>,
    /// What Claude has said last, as the transcript has it. A text can come through the door after it.
    lately: Vec<Row>,
    /// Since when there is something to show, and it cannot be found.
    lost: Option<Instant>,
    /// What the transcript says of what runs beside it. Read only for the panel of that.
    work: Arc<Mutex<work::Scan>>,
}

/// This text stands in the transcript now. The row may be cut, and the text may lack its beginning.
fn stands_in(text: &door::Text, row: &Row) -> bool {
    let (t, r) = (text.text.trim(), row.text.trim());
    text.done && (t.is_empty() || r.ends_with(t) || (row.whole > 0 && t.starts_with(r)))
}

/// What no transcript has yet, and what of the rest can go.
fn unsaid(texts: Vec<door::Text>, lately: &[Row]) -> (Vec<door::Text>, HashSet<u64>) {
    // They come in order: what stands before one that is there is there too.
    let known = texts.iter().rposition(|t| t.done && lately.iter().any(|r| stands_in(t, r))).map_or(0, |n| n + 1);
    let gone = texts[..known].iter().map(|t| t.id).collect();
    (texts.into_iter().skip(known).collect(), gone)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Seen {
    pub rows: Vec<Row>,
    pub gone: Vec<String>,
    /// Everything shown so far is void: another conversation runs there now.
    pub anew: bool,
    /// There is more before the first row.
    pub earlier: bool,
    /// What Claude writes now, as much of it as the page does not have.
    pub live: Vec<door::Part>,
    pub facts: Facts,
}

impl View {
    /// What is new since the last look.
    fn look(&mut self, pid: Option<u32>, terminal: Option<Doing>) -> Seen {
        let read = |p: &PathBuf| std::fs::read_to_string(p).ok().and_then(|t| file_of(&t));
        // Claude writes it a moment after its start, and removes it at its end.
        let mut its = self.file.as_ref().and_then(|f| read(&f.file));
        if terminal != Some(Doing::Ended) && (its.is_none() || self.file.as_ref().is_some_and(|f| !f.runs())) {
            self.file = its_file(self.file.take(), pid);
            its = self.file.as_ref().and_then(|f| read(&f.file));
        }
        let mut news = read::News::default();
        let mut broken = None;
        if let Some(f) = &its {
            // After /clear, /branch and /resume another session runs in the same process.
            if self.session.as_ref() != Some(&f.session) {
                news.anew = self.session.is_some();
                (self.session, self.reader) = (Some(f.session.clone()), None);
            }
        } else if self.session.is_none() {
            self.session = self.started.clone();
        }
        let same = |w: &Went| Some(&w.session) == self.session.as_ref() && self.file.as_ref().is_none_or(|f| f.file == w.file);
        if let Some(w) = self.went.take_if(|w| !same(w)) {
            if self.reader.as_ref().is_some_and(|r| r.left(w.at)) {
                self.reader = None;
                news.anew = true;
            }
        }
        let fresh = news.anew;
        let got = if let Some(r) = &mut self.reader {
            Some(r.more())
        } else {
            // Before the first message there is none.
            let path = match self.file.as_ref().zip(its.as_ref()) {
                Some((file, f)) => find_transcript(&file.file, f),
                None => self.session.as_deref().and_then(sessions::transcript),
            };
            path.map(|path| {
                Reader::open(path).map(|(r, news)| {
                    self.reader = Some(r);
                    news
                })
            })
        };
        match got {
            Some(Ok(n)) => news = n,
            Some(Err(e)) => broken = Some(format!("The transcript could not be read: {e}")),
            None => {}
        }
        if let Some((r, w)) = self.reader.as_mut().zip(self.went.as_ref()) {
            if let Err(e) = r.leave(&w.to, w.at, &mut news) {
                broken = Some(format!("The transcript could not be read: {e}"));
            }
        }
        news.anew |= fresh;
        let r = self.reader.as_ref();
        if r.is_some_and(Reader::broken) {
            broken = Some("This transcript is written in a way that Tether does not know.".into());
        }
        let says = r.map(|r| r.says.clone()).unwrap_or_default();
        // A damaged file is not written any more: what it says of now is old.
        let status = its.as_ref().filter(|f| !f.damaged || terminal.is_none()).and_then(|f| f.status.as_deref());
        let state = state_of(terminal, status);
        let background = status == Some("shell");
        let guessed = self.session.is_some() && terminal != Some(Doing::Ended) && its.as_ref().is_none_or(|f| f.damaged);
        let its = its.unwrap_or_default();
        let facts = Facts {
            state,
            background,
            agents: false,
            card: its.waits_for.as_deref().map(map::card_for),
            waits_for: its.waits_for,
            session: self.session.clone(),
            cwd: Some(its.cwd).filter(|c| !c.is_empty()),
            branch: says.branch,
            model: says.model,
            context: says.context,
            mode: says.mode,
            newer: its.version.as_deref().is_some_and(map::newer),
            version: its.version,
            guessed,
            live: false,
            broken,
            missing: None,
            blocks: None,
            suggests: None,
        };
        if news.anew {
            self.lately.clear();
        }
        self.lately.extend(news.rows.iter().filter(|r| r.kind == rows::Kind::Claude).cloned());
        self.lately.drain(..self.lately.len().saturating_sub(8));
        Seen { rows: news.rows, gone: news.gone, anew: news.anew, earlier: r.is_some_and(Reader::earlier), live: Vec::new(), facts }
    }
}

impl View {
    /// Why there is nothing to show although something was said. Not at once: Claude writes a moment later.
    fn missing(&mut self, facts: &Facts, resumed: bool) -> Option<String> {
        let why = match &self.session {
            _ if self.reader.is_some() || matches!(facts.state, State::Starting | State::Ended) => None,
            None => Some("Claude's own file about this session is not there, or cannot be read.".to_string()),
            // Before the first message there is no transcript.
            Some(_) if facts.state == State::Prompt && !resumed => None,
            Some(id) => Some(format!("There is no transcript of the session {id} on the computer that runs it.")),
        };
        if why.is_none() {
            self.lost = None;
        }
        why.filter(|_| self.lost.get_or_insert_with(Instant::now).elapsed() >= LOST)
    }
}

/// So long what Claude writes about itself may be missing.
const LOST: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 5 });

/// What the page says to a session. An older Tether knows the first three.
#[derive(Clone, Debug, Default, Serialize, serde::Deserialize)]
pub struct Message {
    pub text: String,
    #[serde(default)]
    pub empty: bool,
    #[serde(default)]
    pub later: bool,
    /// A command may run at once; with true Claude has named it as none of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<bool>,
    /// Names from `lists::keep`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pictures: Vec<String>,
}

/// What a page hears that asks for a session it has not opened, or that was closed.
pub(crate) const NOT_SHOWN: &str = "this session is not shown";

/// Whose page it is: empty for this window, else the paired machine that shows it. Two of them would each take
/// a part of what is new.
fn key(who: &str, tab: &str) -> String {
    if who.is_empty() { tab.into() } else { format!("{who}\n{tab}") }
}

/// The sessions that are shown, by who shows them and terminal, and the talks that went back, by terminal.
#[derive(Default)]
pub struct Views(Mutex<HashMap<String, Arc<Mutex<View>>>>, Mutex<HashMap<String, Went>>);

impl Views {
    fn get(&self, who: &str, tab: &str) -> Result<Arc<Mutex<View>>, String> {
        lock(&self.0).get(&key(who, tab)).cloned().ok_or_else(|| NOT_SHOWN.into())
    }

    pub(crate) fn shows(&self, who: &str, tab: &str) -> bool {
        lock(&self.0).contains_key(&key(who, tab))
    }

    /// Shows a session from the end of what was said in it.
    pub fn open(&self, ptys: &PtyManager, tab: &str) -> Result<Seen, String> {
        self.open_for(ptys, "", tab)
    }

    pub fn open_for(&self, ptys: &PtyManager, who: &str, tab: &str) -> Result<Seen, String> {
        let note = ptys.note(tab).ok_or("this session has ended")?;
        if let Some(why) = unfit(&note) {
            return Err(why.into());
        }
        let started = crate::remote::started_id(&args_of(&note)).filter(|id| sessions::is_uuid(id)).map(String::from);
        {
            let mut all = lock(&self.0);
            // A machine has one page in front. That it left the one before may not have arrived.
            if !who.is_empty() {
                let its = key(who, "");
                all.retain(|k, _| !k.starts_with(&its));
            }
            all.insert(key(who, tab), Arc::new(Mutex::new(View { started, ..View::default() })));
        }
        self.look_for(ptys, who, tab, None)
    }

    /// What is new. `has`: the last text the page has of what Claude writes now, and how much of it.
    pub fn look(&self, ptys: &PtyManager, tab: &str, has: Option<(u64, usize)>) -> Result<Seen, String> {
        self.look_for(ptys, "", tab, has)
    }

    pub fn look_for(&self, ptys: &PtyManager, who: &str, tab: &str, has: Option<(u64, usize)>) -> Result<Seen, String> {
        let view = self.get(who, tab)?;
        // One look at a time: two would each take a part of what is new.
        let mut v = lock(&view);
        // Also after the terminals were to go to another Tether, and stayed.
        ptys.doors().again(&machines::config_dir(), tab);
        ptys.doors().front(tab, true);
        // Before the transcript: what is in neither would be missing for a moment.
        let texts = ptys.doors().texts(tab);
        // As new as the rows below it, also on Windows, where the terminal says nothing of itself.
        ptys.look_if_unclear(tab);
        let note = ptys.note(tab);
        // Its terminal is gone altogether.
        let doing = if note.is_none() { Some(Doing::Ended) } else { ptys.doing(tab) };
        v.went = lock(&self.1).get(tab).cloned();
        let went = v.went.is_some();
        let mut seen = v.look(ptys.pid(tab), doing);
        if went && v.went.is_none() {
            lock(&self.1).remove(tab);
        }
        let (texts, gone) = unsaid(texts, &v.lately);
        // Another page of the same session finds the same: what stands in the transcript is of no use to it.
        ptys.doors().drop_texts(tab, &gone);
        if map::live(seen.facts.version.as_deref()) {
            seen.live = door::parts(&texts, has);
            seen.facts.live = ptys.doors().live(tab);
            if seen.facts.live && seen.facts.state == State::Prompt {
                seen.facts.suggests = ptys.doors().suggests(tab);
            }
        }
        seen.facts.background |= ptys.beside(tab) == Some(true);
        seen.facts.agents = matches!(ptys.gate(tab), Beside::Agents | Beside::Unknown);
        if let Some(note) = note {
            let refused = ptys.refuses_mod(&note);
            seen.facts.blocks = blocks_of(seen.facts.version.as_deref(), seen.facts.live, refused, ptys.doors().since(tab), ptys.tells(tab));
            let resumed = v.session.as_deref().is_some_and(|s| crate::again::resumes(&note, s));
            seen.facts.missing = v.missing(&seen.facts, resumed);
        }
        Ok(seen)
    }

    /// The messages before the first one.
    pub fn before(&self, tab: &str) -> Result<(Vec<Row>, bool), String> {
        self.before_for("", tab)
    }

    pub fn before_for(&self, who: &str, tab: &str) -> Result<(Vec<Row>, bool), String> {
        let view = self.get(who, tab)?;
        let mut v = lock(&view);
        let r = v.reader.as_mut().ok_or("nothing was said yet")?;
        let rows = r.before().map_err(|e| e.to_string())?;
        Ok((rows, r.earlier()))
    }

    pub fn whole(&self, tab: &str, row: &str) -> Result<Row, String> {
        self.whole_for("", tab, row)
    }

    pub fn whole_for(&self, who: &str, tab: &str, row: &str) -> Result<Row, String> {
        let view = self.get(who, tab)?;
        let v = lock(&view);
        let r = v.reader.as_ref().ok_or("nothing was said yet")?;
        r.whole(row, WHOLE).map_err(|e| e.to_string())?.ok_or_else(|| "it is no longer in the transcript".into())
    }

    /// Says something to a session, or stops it, for the person who has just pressed for that.
    pub fn press(&self, ptys: &PtyManager, tab: &str, what: send::Do) -> Result<send::Outcome, String> {
        self.press_for(ptys, "", tab, what)
    }

    pub fn press_for(&self, ptys: &PtyManager, who: &str, tab: &str, what: send::Do) -> Result<send::Outcome, String> {
        // Before its file is there Claude is still starting.
        self.its_file(ptys, who, tab)?.map_or(Ok(send::Outcome::Works), |f| send::press(ptys, tab, f, what))
    }

    fn its_file(&self, ptys: &PtyManager, who: &str, tab: &str) -> Result<Option<PathBuf>, String> {
        let note = ptys.note(tab).ok_or("this session has ended")?;
        if unfit(&note).is_some() {
            return Err("this session has no page".into());
        }
        // One that is not in front has no view now, but a message may still wait for its end.
        let known = self.get(who, tab).ok().and_then(|v| lock(&v).file.clone());
        let its = match known {
            Some(k) if k.runs() && k.file.is_file() => Some(k),
            k => its_file(k, ptys.pid(tab)),
        };
        Ok(its.map(|f| f.file))
    }

    /// Steps to another permission mode, for the person who has just chosen it. The one it is in then.
    pub fn mode_for(&self, ptys: &PtyManager, who: &str, tab: &str, want: &str) -> Result<String, String> {
        let file = self.its_file(ptys, who, tab)?.ok_or("Claude is still starting.")?;
        send::set_mode(ptys, tab, file, want)
    }

    /// A digit for a note that stands on Claude's screen, see `send::digit`.
    pub fn digit_for(&self, ptys: &PtyManager, who: &str, tab: &str, n: u8, at: Option<u64>) -> Result<send::Digit, String> {
        let file = self.its_file(ptys, who, tab)?.ok_or("Claude is still starting.")?;
        send::press_digit(ptys, tab, file, n, at)
    }

    /// Claude's own dictation, see `voice`. `act`: "can", "on", or "hold", which lasts as long as the person speaks.
    pub fn voice_for(&self, ptys: &PtyManager, who: &str, tab: &str, act: &str) -> Result<Value, String> {
        let file = self.its_file(ptys, who, tab)?.ok_or("Claude is still starting.")?;
        let its = || std::fs::read_to_string(&file).ok().and_then(|t| file_of(&t)).ok_or("Claude is still starting.");
        Ok(match act {
            "can" => its().map(|f| voice::can(ptys, tab, &file, &f.cwd, f.version.as_deref()))?,
            "on" => serde_json::json!(send::voice_on(ptys, tab, file)),
            "hold" => serde_json::json!(voice::hold(ptys, tab, &file)?),
            _ => return Err("nobody knows that".into()),
        })
    }

    /// One of the lists for the box, see `lists`.
    pub fn list_for(&self, ptys: &PtyManager, who: &str, tab: &str, what: &str) -> Result<Value, String> {
        if what == "work" {
            return self.work(ptys, who, tab, |here, scan| here.list(scan));
        }
        let file = self.its_file(ptys, who, tab)?.ok_or("Claude is still starting.")?;
        let its = std::fs::read_to_string(&file).ok().and_then(|t| file_of(&t)).ok_or("Claude is still starting.")?;
        if what == "plugins" || what == "plugins offered" {
            return plugins::list(&plugins::Here { account: account(ptys, tab), cwd: its.cwd }, what != "plugins");
        }
        lists::list(ptys, tab, &file, &its.cwd, what)
    }

    /// Switches, updates or installs a plugin, for the person who has just pressed for that.
    pub fn plugin_for(&self, ptys: &PtyManager, who: &str, tab: &str, change: &plugins::Change) -> Result<Value, String> {
        let file = self.its_file(ptys, who, tab)?.ok_or("Claude is still starting.")?;
        let its = std::fs::read_to_string(&file).ok().and_then(|t| file_of(&t)).ok_or("Claude is still starting.")?;
        plugins::change(&plugins::Here { account: account(ptys, tab), cwd: its.cwd }, change)
    }

    /// Going back to an earlier message, for the person who has pressed for it, see `back`.
    pub fn back_for(&self, ptys: &PtyManager, who: &str, tab: &str, act: &back::Act) -> Result<Value, String> {
        let file = self.its_file(ptys, who, tab)?.ok_or("Claude is still starting.")?;
        let its = std::fs::read_to_string(&file).ok().and_then(|t| file_of(&t)).ok_or("Claude is still starting.")?;
        let script = find_transcript(&file, &its).ok_or("Nothing was said in this session yet.")?;
        let rests = || ptys.rests(tab).map_err(|why| if why == crate::gate::No::Beside { back::BESIDE.to_string() } else { why.words().to_string() });
        let at = std::fs::metadata(&script).map_err(|e| e.to_string())?.len();
        let session = its.session.clone();
        let out = back::act(&back::Session { here: plugins::Here { account: account(ptys, tab), cwd: its.cwd }, id: its.session, tab, script, doors: ptys.doors(), rests: &rests }, act)?;
        if let (back::Act::Go { to, .. }, Some(true)) = (act, out["talk"].as_bool()) {
            lock(&self.1).insert(tab.into(), Went { file, session, to: to.clone(), at });
        }
        Ok(out)
    }

    fn work<T>(&self, ptys: &PtyManager, who: &str, tab: &str, f: impl FnOnce(work::Here, &Mutex<work::Scan>) -> Result<T, String>) -> Result<T, String> {
        let file = self.its_file(ptys, who, tab)?.ok_or("Claude is still starting.")?;
        let view = self.get(who, tab)?;
        // Not held meanwhile: the page goes on.
        let (script, scan) = {
            let v = lock(&view);
            (v.reader.as_ref().map(|r| r.path.clone()), Arc::clone(&v.work))
        };
        f(work::Here { ptys, tab, file: &file, script }, &scan)
    }

    /// Reads, stops or writes to one of what runs beside a session, for the person who has just pressed for that.
    pub fn task_for(&self, ptys: &PtyManager, who: &str, tab: &str, id: &str, act: &work::Act) -> Result<Value, String> {
        self.work(ptys, who, tab, |here, scan| here.act(scan, id, act))
    }

    /// Runs a command, sends pictures with a message, or says it as it is.
    pub fn send_for(&self, ptys: &PtyManager, who: &str, tab: &str, m: &Message) -> Result<send::Outcome, String> {
        let files = m.pictures.iter().map(|p| lists::picture(p)).collect::<Result<Vec<_>, _>>()?;
        let (text, empty) = (m.text.as_str(), m.empty);
        let what = match m.run {
            _ if !files.is_empty() => send::Do::Show { text, empty, files: &files },
            Some(known) => send::Do::Run { text, empty, known },
            None => send::Do::Say { text, empty, later: m.later },
        };
        self.press_for(ptys, who, tab, what)
    }

    /// Ends the program of a session that rests and resumes the same session with the mod, in the same
    /// terminal and with everything it was allowed before. Only for the person who has just pressed for that.
    pub fn restart(&self, ptys: &PtyManager, tab: &str) -> Result<(), String> {
        let note = ptys.note(tab).ok_or("This session has ended.")?;
        if let Some(why) = unfit(&note) {
            return Err(why.into());
        }
        // Nothing else is said to it meanwhile.
        let _turn = ptys.turn(tab).ok_or("This session has ended.")?.ok_or("Something is just being said to this session. Try it again.")?;
        ptys.look_if_unclear(tab);
        let mut seen = View::default().look(ptys.pid(tab), ptys.doing(tab));
        seen.facts.background |= ptys.beside(tab) == Some(true);
        let session = may_restart(&seen.facts, seen.rows.is_empty())?;
        if !ptys.leavable(tab, false) {
            return Err("Something may stand in Claude's own box, and would be lost. Send it or delete it in the terminal first.".into());
        }
        let (mut spec, mut note) = crate::again::resumed(&note, session).ok_or("The description of its tab cannot be read.")?;
        // After /cd its transcript is with the other folder.
        if let Some(cwd) = seen.facts.cwd.clone().filter(|c| std::path::Path::new(c).is_dir()) {
            note["spec"]["cwd"] = cwd.clone().into();
            spec.cwd = cwd;
        }
        // A paired machine that opened it here calls this one by its key.
        spec.machine = "local".into();
        note[RESTARTED] = true.into();
        match ptys.change_with_mod(tab, spec, note.to_string(), || sessions::local_live_pids(session).is_empty()) {
            Ok(true) => Ok(()),
            Ok(false) => Err("It could not be restarted at this moment. Try it again.".into()),
            Err(e) => Err(e),
        }
    }

    pub fn close(&self, ptys: &PtyManager, tab: &str) {
        self.close_for(ptys, "", tab);
    }

    pub fn close_for(&self, ptys: &PtyManager, who: &str, tab: &str) {
        let mut all = lock(&self.0);
        all.remove(&key(who, tab));
        let other = format!("\n{tab}");
        if !all.keys().any(|k| k == tab || k.ends_with(&other)) {
            ptys.doors().front(tab, false);
        }
    }
}

/// In the description of a tab: its program was exchanged for its page, and for nothing else.
pub const RESTARTED: &str = "restarted";

/// The session that can be ended and resumed now without a loss.
fn may_restart(f: &Facts, empty: bool) -> Result<&str, String> {
    match f.state {
        State::Prompt | State::Failed => {}
        State::Ended => return Err("This session has ended.".into()),
        State::Asks => return Err("Claude asks something. Answer it first.".into()),
        State::Starting | State::Answers => return Err("Claude works. It can be restarted when it has finished.".into()),
    }
    if f.background {
        return Err("Something still runs in the background of this session, and would stop.".into());
    }
    let session = f.session.as_deref().ok_or("Tether cannot find this conversation.")?;
    if f.guessed {
        return Err("Claude's own note of this session is damaged, so another conversation could come back.".into());
    }
    if empty {
        return Err("Nothing was said in this session yet, so there is nothing to resume. Say something first.".into());
    }
    Ok(session)
}

/// How often the terminal had to come up, by reason, and the names of what was not known. No content.
const COUNTS: &str = "view-counts.json";

fn count_in(old: &str, why: &str, unknown: &[String]) -> Value {
    let mut all: Value = serde_json::from_str(old).ok().filter(Value::is_object).unwrap_or_else(|| serde_json::json!({}));
    let name = |s: &str| -> String { s.chars().filter(|c| c.is_ascii_alphanumeric() || " _-/:.".contains(*c)).take(80).collect() };
    let mut add = |part: &str, what: String| {
        if what.is_empty() {
            return;
        }
        if !all[part].is_object() {
            all[part] = serde_json::json!({});
        }
        // A list of names, not a book of everything that ever came.
        if all[part].get(&what).is_some() || all[part].as_object().is_some_and(|o| o.len() < 200) {
            all[part][&what] = (all[part][&what].as_u64().unwrap_or(0) + 1).into();
        }
    };
    add("terminal", name(why));
    for u in unknown {
        add("unknown", name(u));
    }
    all
}

fn count(why: &str, unknown: &[String]) -> Result<(), String> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = lock(&ONE);
    let path = machines::config_dir().join(COUNTS);
    let all = count_in(&std::fs::read_to_string(&path).unwrap_or_default(), why, unknown);
    crate::peer::store::write_private(&path, all.to_string().as_bytes())
}

#[cfg(feature = "gui")]
pub mod commands {
    use super::far::{Far, Step};
    use super::*;
    use crate::peer::term::is_far;
    use tauri::{Emitter, State as Kept};

    const OFF: &str = "sessions are not shown as pages";

    async fn away<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
        tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
    }

    #[tauri::command]
    pub async fn talk_on() -> Result<bool, String> {
        away(|| Ok(is_on())).await
    }

    #[tauri::command]
    pub async fn talk_switch(ptys: Kept<'_, PtyManager>, on: bool) -> Result<(), String> {
        let p = ptys.inner().clone();
        away(move || {
            switch(on)?;
            if !on {
                p.doors().shut();
            }
            Ok(())
        })
        .await
    }

    #[tauri::command]
    pub async fn talk_open(app: tauri::AppHandle, ptys: Kept<'_, PtyManager>, views: Kept<'_, Arc<Views>>, far: Kept<'_, Arc<Far>>, tab: String) -> Result<Value, String> {
        let (p, v, f) = (ptys.inner().clone(), views.inner().clone(), far.inner().clone());
        away(move || {
            if !is_far(&tab) {
                return plain(v.open(&p, &tab));
            }
            f.open(&p, &tab).inspect(|seen| listen(&app, &p, &f, &tab, seen))
        })
        .await
    }

    fn plain<T: Serialize>(r: Result<T, String>) -> Result<Value, String> {
        serde_json::to_value(r?).map_err(|_| "it could not be passed on".into())
    }

    /// The page hears that something was written there, as it does from a session of this machine.
    fn listen(app: &tauri::AppHandle, ptys: &PtyManager, far: &Arc<Far>, tab: &str, seen: &Value) {
        if seen["facts"]["live"] == true {
            let (app, name) = (app.clone(), tab.to_string());
            far.listen(ptys, tab, move || drop(app.emit_to(crate::app::MAIN_WINDOW, "tether://talk", &name)));
        }
    }

    #[tauri::command]
    pub async fn talk_look(app: tauri::AppHandle, ptys: Kept<'_, PtyManager>, views: Kept<'_, Arc<Views>>, far: Kept<'_, Arc<Far>>, tab: String, has: Option<(u64, usize)>) -> Result<Value, String> {
        let (p, v, f) = (ptys.inner().clone(), views.inner().clone(), far.inner().clone());
        away(move || {
            if !is_far(&tab) {
                return plain(v.look(&p, &tab, has));
            }
            f.look(&p, &tab, has).inspect(|seen| listen(&app, &p, &f, &tab, seen))
        })
        .await
    }

    #[tauri::command]
    pub async fn talk_page(ptys: Kept<'_, PtyManager>, views: Kept<'_, Arc<Views>>, far: Kept<'_, Arc<Far>>, tab: String) -> Result<Value, String> {
        let (p, v, f) = (ptys.inner().clone(), views.inner().clone(), far.inner().clone());
        away(move || if is_far(&tab) { f.before(&p, &tab) } else { plain(v.before(&tab)) }).await
    }

    #[tauri::command]
    pub async fn talk_row(ptys: Kept<'_, PtyManager>, views: Kept<'_, Arc<Views>>, far: Kept<'_, Arc<Far>>, tab: String, row: String) -> Result<Value, String> {
        let (p, v, f) = (ptys.inner().clone(), views.inner().clone(), far.inner().clone());
        away(move || if is_far(&tab) { f.whole(&p, &tab, row) } else { plain(v.whole(&tab, &row)) }).await
    }

    #[tauri::command]
    pub async fn talk_send(ptys: Kept<'_, PtyManager>, views: Kept<'_, Arc<Views>>, far: Kept<'_, Arc<Far>>, tab: String, message: Message) -> Result<Value, String> {
        let (p, v, f) = (ptys.inner().clone(), views.inner().clone(), far.inner().clone());
        away(move || {
            if !is_on() {
                Err(OFF.into())
            } else if is_far(&tab) {
                f.press(&p, &tab, |tab| Step::Send { tab, message })
            } else {
                plain(v.send_for(&p, "", &tab, &message))
            }
        })
        .await
    }

    #[tauri::command]
    pub async fn talk_list(ptys: Kept<'_, PtyManager>, views: Kept<'_, Arc<Views>>, far: Kept<'_, Arc<Far>>, tab: String, what: String) -> Result<Value, String> {
        let (p, v, f) = (ptys.inner().clone(), views.inner().clone(), far.inner().clone());
        away(move || {
            if !is_on() {
                Err(OFF.into())
            } else if is_far(&tab) {
                f.more(&p, &tab, |tab| Step::List { tab, what })
            } else {
                v.list_for(&p, "", &tab, &what)
            }
        })
        .await
    }

    #[tauri::command]
    pub async fn talk_task(ptys: Kept<'_, PtyManager>, views: Kept<'_, Arc<Views>>, far: Kept<'_, Arc<Far>>, tab: String, id: String, act: work::Act) -> Result<Value, String> {
        let (p, v, f) = (ptys.inner().clone(), views.inner().clone(), far.inner().clone());
        away(move || {
            if !is_on() {
                Err(OFF.into())
            } else if is_far(&tab) {
                f.more(&p, &tab, |tab| Step::Task { tab, id, act })
            } else {
                v.task_for(&p, "", &tab, &id, &act)
            }
        })
        .await
    }

    #[tauri::command]
    pub async fn talk_plugin(ptys: Kept<'_, PtyManager>, views: Kept<'_, Arc<Views>>, far: Kept<'_, Arc<Far>>, tab: String, change: plugins::Change) -> Result<Value, String> {
        let (p, v, f) = (ptys.inner().clone(), views.inner().clone(), far.inner().clone());
        away(move || {
            if !is_on() {
                Err(OFF.into())
            } else if is_far(&tab) {
                f.slow(&p, &tab, |tab| Step::Plugin { tab, change })
            } else {
                v.plugin_for(&p, "", &tab, &change)
            }
        })
        .await
    }

    /// Only the page of a session calls it, when the person has pressed there.
    #[tauri::command]
    pub async fn talk_back(ptys: Kept<'_, PtyManager>, views: Kept<'_, Arc<Views>>, far: Kept<'_, Arc<Far>>, tab: String, act: back::Act) -> Result<Value, String> {
        let (p, v, f) = (ptys.inner().clone(), views.inner().clone(), far.inner().clone());
        away(move || {
            if !is_on() {
                Err(OFF.into())
            } else if is_far(&tab) {
                f.slow(&p, &tab, |tab| Step::Back { tab, act })
            } else {
                v.back_for(&p, "", &tab, &act)
            }
        })
        .await
    }

    #[tauri::command]
    pub async fn talk_mode(ptys: Kept<'_, PtyManager>, views: Kept<'_, Arc<Views>>, far: Kept<'_, Arc<Far>>, tab: String, mode: String) -> Result<Value, String> {
        let (p, v, f) = (ptys.inner().clone(), views.inner().clone(), far.inner().clone());
        away(move || {
            if !is_on() {
                Err(OFF.into())
            } else if is_far(&tab) {
                f.more(&p, &tab, |tab| Step::Mode { tab, mode })
            } else {
                plain(v.mode_for(&p, "", &tab, &mode))
            }
        })
        .await
    }

    #[tauri::command]
    pub async fn talk_digit(ptys: Kept<'_, PtyManager>, views: Kept<'_, Arc<Views>>, far: Kept<'_, Arc<Far>>, tab: String, digit: u8, at: Option<u64>) -> Result<Value, String> {
        let (p, v, f) = (ptys.inner().clone(), views.inner().clone(), far.inner().clone());
        away(move || {
            if !is_on() {
                Err(OFF.into())
            } else if is_far(&tab) {
                f.more(&p, &tab, |tab| Step::Digit { tab, digit, at })
            } else {
                plain(v.digit_for(&p, "", &tab, digit, at))
            }
        })
        .await
    }

    /// A question beside the talk, see `beside`. Without one: the answer to `id`, or null when it has not come yet.
    #[tauri::command]
    pub async fn talk_beside(ptys: Kept<'_, PtyManager>, far: Kept<'_, Arc<Far>>, tab: String, id: String, question: Option<String>) -> Result<Value, String> {
        let (p, f) = (ptys.inner().clone(), far.inner().clone());
        away(move || {
            if !is_on() {
                Err(OFF.into())
            } else if is_far(&tab) {
                f.more(&p, &tab, |tab| Step::Beside { tab, id, question })
            } else {
                beside::step(p.doors(), &tab, &id, question.as_deref())
            }
        })
        .await
    }

    /// Whether the person sees the page of this session: only then a form of a tool server stands on it.
    #[tauri::command]
    pub async fn talk_forms(ptys: Kept<'_, PtyManager>, far: Kept<'_, Arc<Far>>, tab: String, on: bool) -> Result<(), String> {
        let (p, f) = (ptys.inner().clone(), far.inner().clone());
        away(move || {
            if is_far(&tab) {
                f.more(&p, &tab, |tab| Step::Forms { tab, on }).map(|_| ())
            } else {
                p.asks().page("", &tab, on);
                Ok(())
            }
        })
        .await
    }

    /// The microphone is at this computer: a session elsewhere has none of it. "held", "go", "quiet" and "unsure" are what the
    /// page says while another call holds the key.
    #[tauri::command]
    pub async fn talk_voice(ptys: Kept<'_, PtyManager>, views: Kept<'_, Arc<Views>>, tab: String, act: String) -> Result<Value, String> {
        let (p, v) = (ptys.inner().clone(), views.inner().clone());
        if ["held", "go", "quiet", "unsure"].contains(&act.as_str()) {
            return Ok(voice::says(&tab, &act).into());
        }
        away(move || {
            if !is_on() {
                Err(OFF.into())
            } else if act == "can" && (is_far(&tab) || p.over_ssh().iter().any(|t| t.id == tab)) {
                Ok(serde_json::json!({ "can": "far", "own": voice::OWN }))
            } else {
                v.voice_for(&p, "", &tab, &act)
            }
        })
        .await
    }

    /// Lays a picture where the session can read it, on its own machine.
    #[tauri::command]
    pub async fn talk_picture(ptys: Kept<'_, PtyManager>, far: Kept<'_, Arc<Far>>, tab: String, data: String) -> Result<Value, String> {
        let (p, f) = (ptys.inner().clone(), far.inner().clone());
        away(move || {
            if !is_on() {
                Err(OFF.into())
            } else if is_far(&tab) {
                f.more(&p, &tab, |tab| Step::Picture { tab, data })
            } else {
                plain(lists::keep(&data))
            }
        })
        .await
    }

    /// A file for the session: `path` on this computer, or what the person has pasted, with its name.
    #[tauri::command]
    pub async fn talk_file(ptys: Kept<'_, PtyManager>, far: Kept<'_, Arc<Far>>, tab: String, path: Option<String>, name: Option<String>, data: Option<String>) -> Result<Value, String> {
        let (p, f) = (ptys.inner().clone(), far.inner().clone());
        away(move || {
            if !is_on() {
                return Err(OFF.into());
            }
            let text = |v: Value| v.as_str().map(String::from).ok_or_else(|| "The other computer did not say where it is.".to_string());
            let copy = |name: String, data: String| if is_far(&tab) { f.more(&p, &tab, |tab| Step::File { tab, name, data }).and_then(text) } else { lists::copy(&name, &data) };
            let picture = |data: String| if is_far(&tab) { f.more(&p, &tab, |tab| Step::Picture { tab, data }).and_then(text) } else { lists::keep(&data) };
            match path {
                Some(path) => plain(lists::give(&path, is_far(&tab).then_some(&copy as _), &picture)),
                None => plain(copy(name.unwrap_or_default(), data.unwrap_or_default()).map(|p| lists::Given { path: Some(p), picture: None, data: None })),
            }
        })
        .await
    }

    /// Lays words at the prompt of a session, also where it has no page. An error says why they are not there.
    #[tauri::command]
    pub async fn talk_lay(ptys: Kept<'_, PtyManager>, far: Kept<'_, Arc<Far>>, tab: String, text: String) -> Result<(), String> {
        let (p, f) = (ptys.inner().clone(), far.inner().clone());
        away(move || if is_far(&tab) { f.more(&p, &tab, |tab| Step::Lay { tab, text }).map(drop) } else { p.lay(&tab, &text) }).await
    }

    #[tauri::command]
    pub async fn talk_stop(ptys: Kept<'_, PtyManager>, views: Kept<'_, Arc<Views>>, far: Kept<'_, Arc<Far>>, tab: String) -> Result<Value, String> {
        let (p, v, f) = (ptys.inner().clone(), views.inner().clone(), far.inner().clone());
        away(move || {
            if !is_on() {
                Err(OFF.into())
            } else if is_far(&tab) {
                f.press(&p, &tab, |tab| Step::Stop { tab })
            } else {
                plain(v.press(&p, &tab, send::Do::Stop))
            }
        })
        .await
    }

    #[tauri::command]
    pub async fn talk_now(ptys: Kept<'_, PtyManager>, views: Kept<'_, Arc<Views>>, far: Kept<'_, Arc<Far>>, tab: String) -> Result<Value, String> {
        let (p, v, f) = (ptys.inner().clone(), views.inner().clone(), far.inner().clone());
        away(move || {
            if !is_on() {
                Err(OFF.into())
            } else if is_far(&tab) {
                f.more(&p, &tab, |tab| Step::Now { tab })
            } else {
                plain(v.press(&p, &tab, send::Do::Now))
            }
        })
        .await
    }

    #[tauri::command]
    pub async fn talk_restart(ptys: Kept<'_, PtyManager>, views: Kept<'_, Arc<Views>>, far: Kept<'_, Arc<Far>>, tab: String) -> Result<(), String> {
        let (p, v, f) = (ptys.inner().clone(), views.inner().clone(), far.inner().clone());
        away(move || {
            if !is_on() {
                Err(OFF.into())
            } else if is_far(&tab) {
                f.restart(&p, &tab)
            } else {
                v.restart(&p, &tab)
            }
        })
        .await
    }

    #[tauri::command]
    pub async fn talk_close(ptys: Kept<'_, PtyManager>, views: Kept<'_, Arc<Views>>, far: Kept<'_, Arc<Far>>, tab: String) -> Result<(), String> {
        let (p, v, f) = (ptys.inner().clone(), views.inner().clone(), far.inner().clone());
        away(move || {
            if is_far(&tab) {
                f.close(&p, &tab);
            } else {
                v.close(&p, &tab);
            }
            Ok(())
        })
        .await
    }

    #[tauri::command]
    pub async fn talk_count(why: String, unknown: Vec<String>) -> Result<(), String> {
        away(move || count(&why, &unknown)).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn who_is_believed_about_what_claude_does() {
        use State::*;
        for (terminal, file, want) in [
            (None, None, Starting),
            (Some(Doing::Rests), Some("idle"), Prompt),
            // a dialog: the terminal says that it is done
            (Some(Doing::Rests), Some("waiting"), Asks),
            (Some(Doing::Asks), Some("busy"), Asks),
            (Some(Doing::Asks), None, Asks),
            // the file is a moment behind
            (Some(Doing::Works), Some("idle"), Answers),
            // or was not written any more, or an agent runs beside the prompt
            (Some(Doing::Rests), Some("busy"), Prompt),
            // a command in the background
            (Some(Doing::Works), Some("shell"), Prompt),
            (Some(Doing::Failed), Some("idle"), Failed),
            // Windows: the terminal says nothing
            (None, Some("idle"), Prompt),
            (None, Some("busy"), Answers),
            (None, Some("something new"), Answers),
            (Some(Doing::Ended), Some("busy"), Ended),
        ] {
            assert_eq!(state_of(terminal, file), want, "{terminal:?} {file:?}");
        }
    }

    #[test]
    fn claudes_file_is_read_with_care() {
        let id = "0b0f6c1e-7a52-4d0e-9a51-3f0a8f0e1c11";
        let f = file_of(&json!({ "sessionId": id, "cwd": "/w", "status": "waiting", "waitingFor": "dialog open", "version": "2.1.358" }).to_string()).unwrap();
        assert_eq!((f.session.as_str(), f.waits_for.as_deref(), f.version.as_deref()), (id, Some("dialog open"), Some("2.1.358")));
        // what it waited for once is no news
        assert_eq!(file_of(&json!({ "sessionId": id, "status": "busy", "waitingFor": "input needed" }).to_string()).unwrap().waits_for, None);
        // one brace too many, as such a file was found
        assert_eq!(file_of(&format!("{}}}", json!({ "sessionId": id, "cwd": "/w", "status": "busy" }))).unwrap().session, id);
        assert!(file_of(&json!({ "sessionId": "../../x" }).to_string()).is_none() && file_of("half {").is_none());
        // A damaged one can close a way for keys, and opens none.
        for status in ["idle", "shell", "busy", "waiting"] {
            let whole = json!({ "sessionId": id, "status": status }).to_string();
            let (whole, damaged) = (file_of(&whole).unwrap(), file_of(&format!("{whole}}}")).unwrap());
            for terminal in [None, Some(Doing::Rests)] {
                assert_eq!(whole.now(terminal), Some(status));
                let closes = terminal.is_none() && !["idle", "shell"].contains(&status);
                assert_eq!(damaged.now(terminal), closes.then_some(status), "{terminal:?} {status}");
            }
        }
    }

    #[test]
    fn a_claude_that_claude_started_is_not_the_one() {
        let e = |pid, alive| RegistryEntry { pid, session_id: String::new(), cwd: String::new(), bridge_session_id: None, alive, updated_ms: None, whole: true };
        // 1 is the terminal's program, 2 runs under it, 3 under 2, 9 elsewhere
        let under = |p: u32, q: u32| p == q || matches!((p, q), (2, 1) | (3, 1) | (3, 2));
        assert_eq!(topmost(1, &[e(3, true), e(2, true), e(9, true)], under), Some(2));
        assert_eq!(topmost(1, &[e(3, true), e(1, true)], under), Some(1));
        assert_eq!(topmost(1, &[e(2, false), e(9, true)], under), None);
    }

    /// With real processes: a session, one that it has started, and the next one in the same terminal.
    #[cfg(unix)]
    #[test]
    fn a_file_speaks_only_for_the_process_it_was_found_for() {
        use std::io::BufRead;
        let dir = std::env::temp_dir().join(format!("tether-its-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sessions")).unwrap();
        let dirs = [dir.to_str().unwrap()];
        let script = r#"echo $$; sh -c 'echo $$; sleep 60 & echo $!; wait'; sh -c 'echo $$; exec sleep 60'; :"#;
        let mut child = std::process::Command::new("/bin/sh").args(["-c", script]).stdout(std::process::Stdio::piped()).spawn().unwrap();
        let mut lines = std::io::BufReader::new(child.stdout.take().unwrap()).lines();
        let mut next = || lines.next().unwrap().unwrap().trim().parse::<u32>().unwrap();
        let (root, parent, nested) = (next(), next(), next());
        let file = |pid: u32| dir.join("sessions").join(format!("{pid}.json"));
        let whole = |pid: u32| std::fs::write(file(pid), json!({ "pid": pid, "sessionId": "0b0f6c1e-7a52-4d0e-9a51-3f0a8f0e1c17", "cwd": "/w", "status": "idle" }).to_string()).unwrap();
        let now = |had: Option<&Its>| its_file_in(had.cloned(), Some(root), &dirs);

        // The file of the session is damaged in one way or another, and the one below it is whole.
        whole(nested);
        for text in ["{\"sess", "", "{}"] {
            std::fs::write(file(parent), text).unwrap();
            assert_eq!(now(None).map(|i| i.pid), Some(parent), "{text:?}");
        }
        whole(parent);
        let its = now(None).unwrap();
        assert_eq!((its.pid, its.runs()), (parent, true));
        // It is gone, and the session is not.
        std::fs::remove_file(file(parent)).unwrap();
        assert_eq!(now(Some(&its)), Some(its.clone()), "the one below does not speak for it");
        // The number is that of another process now: what was found for it before is void.
        let before = Its { began: its.began.map(|t| t - 5000), ..its.clone() };
        assert!(!before.runs());
        whole(parent);
        assert!(now(Some(&before)).is_some_and(|i| i.pid == parent && i.runs()));

        // The session has ended, and the next one stands in the same terminal.
        for pid in [nested, parent] {
            // SAFETY: both are children of the program that was started above.
            unsafe { libc::kill(pid as i32, libc::SIGKILL) };
        }
        let new = next();
        let end = Instant::now() + Duration::from_secs(5);
        while its.runs() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(now(Some(&its)), None, "what is left behind is nobody's");
        whole(new);
        assert_eq!(now(Some(&its)).map(|i| i.pid), Some(new));
        // SAFETY: as above.
        unsafe { libc::kill(new as i32, libc::SIGKILL) };
        let _ = child.wait();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn which_terminals_have_a_page() {
        let note = |spec: Value| json!({ "spec": spec }).to_string();
        assert_eq!(unfit(&note(json!({ "kind": "claude", "machine": "local", "args": ["--resume", "x"] }))), None);
        assert_eq!(unfit(&note(json!({ "kind": "claude", "machine": "local" }))), None);
        for spec in [
            json!({ "kind": "shell", "machine": "local" }),
            json!({ "kind": "claude", "machine": "local", "args": ["auth", "login"] }),
            json!({ "kind": "claude", "machine": "local", "args": ["attach", "ab12"] }),
            json!({ "kind": "claude", "machine": "box", "args": [] }),
            json!({ "kind": "claude", "machine": "local", "args": ["--settings", "x.json"] }),
            json!({}),
        ] {
            assert!(unfit(&note(spec.clone())).is_some(), "{spec}");
        }
        assert!(unfit("no note").is_some());
        // opened here from a paired machine
        assert_eq!(unfit(&note(json!({ "kind": "claude", "machine": "peer:0f", "args": [] }))), None);
        assert!(unfit(&note(json!({ "kind": "claude", "machine": "box" }))).unwrap().contains("ssh"));
    }

    fn facts(state: State) -> Facts {
        let mut v = View::default();
        Facts { state, session: Some("s".into()), ..v.look(None, Some(Doing::Ended)).facts }
    }

    #[test]
    fn why_text_comes_in_blocks() {
        let v = Some("2.1.358");
        let of = |version, live, refused, since: Option<u64>| blocks_of(version, live, refused, since.map(Duration::from_secs), true).map(|b| b.restart);
        assert_eq!(of(v, false, false, None), Some(true), "it began before");
        assert_eq!(of(v, true, false, Some(1)), None, "it is live");
        assert_eq!(of(v, false, false, Some(3)), None, "the mod is still on its way");
        assert_eq!(of(v, false, false, Some(60)), Some(true));
        // where a restart changes nothing it is not offered
        assert_eq!(of(v, false, true, None), Some(false));
        assert_eq!(of(Some("2.0.1"), false, false, None), Some(false));
        assert_eq!(of(None, false, false, None), None);
        assert!(blocks_of(v, false, false, None, false).is_some_and(|b| !b.restart && b.why.contains("close its tab")));
    }

    #[test]
    fn only_a_session_that_rests_is_restarted() {
        for state in [State::Prompt, State::Failed] {
            assert_eq!(may_restart(&facts(state), false), Ok("s"));
            assert!(may_restart(&facts(state), true).unwrap_err().contains("Nothing was said"));
            assert!(may_restart(&Facts { background: true, ..facts(state) }, false).is_err());
            assert!(may_restart(&Facts { session: None, ..facts(state) }, false).is_err());
        }
        for state in [State::Starting, State::Answers, State::Asks, State::Ended] {
            assert!(may_restart(&facts(state), false).is_err(), "{state:?}");
        }
        // Another conversation than the one that runs there would come back.
        assert!(may_restart(&Facts { guessed: true, ..facts(State::Prompt) }, false).unwrap_err().contains("damaged"));
    }

    #[test]
    fn a_page_without_words_says_why() {
        let mut v = View::default();
        // Claude works, and its own file is damaged or gone
        assert!(v.missing(&facts(State::Answers), false).unwrap().contains("own file"));
        assert_eq!(v.missing(&facts(State::Starting), false), None);
        v.session = Some("s".into());
        assert_eq!(v.missing(&facts(State::Prompt), false), None, "a new one");
        assert!(v.missing(&facts(State::Prompt), true).unwrap().contains("transcript"));
        assert!(v.missing(&facts(State::Answers), false).unwrap().contains("transcript"));
    }

    #[test]
    fn a_text_stands_on_the_page_once() {
        let row = |text: &str, whole| Row { whole, ..rows::line(&json!({ "type": "assistant", "uuid": "a", "timestamp": "2026-01-01T00:00:00Z", "message": { "role": "assistant", "content": [{ "type": "text", "text": text }] } }), WHOLE).unwrap().rows.remove(0) };
        let text = |id, text: &str, done| door::Text { id, text: text.into(), done };
        let ids = |(left, gone): (Vec<door::Text>, HashSet<u64>)| (left.iter().map(|t| t.id).collect::<Vec<_>>(), gone.len());
        let all = || vec![text(1, "First.", true), text(2, "Second, longer.", true), text(3, "Sec", false)];
        assert_eq!(ids(unsaid(all(), &[])), (vec![1, 2, 3], 0));
        assert_eq!(ids(unsaid(all(), &[row("First.", 0)])), (vec![2, 3], 1));
        // what grows stays, whatever it looks like now
        assert_eq!(ids(unsaid(all(), &[row("Second, longer.", 0)])), (vec![3], 2));
        // it was heard from the middle on, and one that the page has cut
        assert_eq!(ids(unsaid(vec![text(1, "d of it.", true)], &[row("The end of it.", 0)])), (vec![], 1));
        assert_eq!(ids(unsaid(vec![text(1, "A long one", true)], &[row("A long", 10)])), (vec![], 1));
    }

    #[test]
    fn a_view_follows_its_session() {
        let root = std::env::temp_dir().join(format!("tether-talk-view-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (a, b) = ("0b0f6c1e-7a52-4d0e-9a51-3f0a8f0e1c11", "0b0f6c1e-7a52-4d0e-9a51-3f0a8f0e1c12");
        let project = root.join("projects").join("-w");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(root.join("sessions")).unwrap();
        let file = root.join("sessions/7.json");
        let runs = |id: &str, status: &str, waits: &str| std::fs::write(&file, json!({ "sessionId": id, "cwd": "/w", "status": status, "waitingFor": waits, "version": "99.0.0" }).to_string()).unwrap();
        let says = |id: &str, uuid: &str, text: &str| {
            use std::io::Write;
            let line = json!({ "type": "user", "uuid": uuid, "parentUuid": null, "gitBranch": "main", "message": { "content": text } }).to_string() + "\n";
            std::fs::OpenOptions::new().create(true).append(true).open(project.join(format!("{id}.jsonl"))).unwrap().write_all(line.as_bytes()).unwrap();
        };
        let mut v = View { file: Some(Its::at(file.clone())), ..View::default() };
        runs(a, "idle", "");
        let s = v.look(None, Some(Doing::Rests));
        assert_eq!((s.rows.len(), s.anew, s.facts.state, s.facts.newer, s.facts.broken), (0, false, State::Prompt, true, None));
        says(a, "1", "Hi");
        let s = v.look(None, Some(Doing::Works));
        assert_eq!((s.rows.len(), s.anew, s.facts.state, s.facts.branch.as_deref()), (1, false, State::Answers, Some("main")));
        runs(a, "waiting", "dialog open");
        let s = v.look(None, Some(Doing::Rests));
        assert_eq!((s.rows.len(), s.facts.state, s.facts.card), (0, State::Asks, Some(false)));
        // /clear: another session, whose transcript comes with its first message
        runs(b, "idle", "");
        let s = v.look(None, Some(Doing::Rests));
        assert_eq!((s.rows.len(), s.anew, s.facts.session.as_deref()), (0, true, Some(b)));
        says(b, "2", "Anew");
        let s = v.look(None, Some(Doing::Rests));
        assert_eq!((s.rows[0].text.as_str(), s.anew, s.facts.guessed), ("Anew", false, false));
        // its file ends in one brace too many: the page is that of a tab that is shown for the first time
        let whole = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, whole.clone() + "}\n").unwrap();
        let s = View { file: Some(Its::at(file.clone())), ..View::default() }.look(None, Some(Doing::Rests));
        assert_eq!((s.rows[0].text.as_str(), s.facts.session.as_deref(), s.facts.state, s.facts.guessed), ("Anew", Some(b), State::Prompt, true));
        // no file names a session: the one its terminal was started with
        let s = View { started: Some(a.into()), ..View::default() }.look(None, Some(Doing::Rests));
        assert_eq!((s.facts.session.as_deref(), s.facts.state, s.facts.guessed), (Some(a), State::Prompt, true));
        std::fs::write(&file, whole).unwrap();
        // the end: the file is gone, what was said stays
        std::fs::remove_file(&file).unwrap();
        let s = v.look(None, Some(Doing::Ended));
        assert_eq!((s.rows.len(), s.anew, s.facts.state, s.facts.broken), (0, false, State::Ended, None));
        std::fs::remove_dir_all(&root).unwrap();
        assert!(v.look(None, Some(Doing::Ended)).facts.broken.is_some());
    }

    #[test]
    fn a_talk_that_went_back_is_whole_again_for_another_claude() {
        let root = std::env::temp_dir().join(format!("tether-talk-went-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let a = "0b0f6c1e-7a52-4d0e-9a51-3f0a8f0e1c13";
        std::fs::create_dir_all(root.join("projects/-w")).unwrap();
        std::fs::create_dir_all(root.join("sessions")).unwrap();
        let line = |id: &str, up: Option<&str>| json!({ "type": "user", "uuid": id, "parentUuid": up, "message": { "content": id } }).to_string() + "\n";
        let script = root.join(format!("projects/-w/{a}.jsonl"));
        std::fs::write(&script, line("1", None) + &line("2", Some("1")) + &line("3", Some("2"))).unwrap();
        let file = |n: u8| {
            let f = root.join(format!("sessions/{n}.json"));
            std::fs::write(&f, json!({ "sessionId": a, "cwd": "/w", "status": "idle", "version": "99.0.0" }).to_string()).unwrap();
            f
        };
        let mut v = View { file: Some(Its::at(file(7))), ..View::default() };
        assert_eq!(v.look(None, Some(Doing::Rests)).rows.len(), 3);
        let went = Went { file: file(7), session: a.into(), to: "2".into(), at: std::fs::metadata(&script).unwrap().len() };
        v.went = Some(went.clone());
        assert_eq!(v.look(None, Some(Doing::Rests)).gone, ["2", "3"]);
        // A page that is opened now.
        let mut other = View { file: Some(Its::at(file(7))), went: Some(went), ..View::default() };
        assert_eq!(other.look(None, Some(Doing::Rests)).rows.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), ["1"]);
        // The person has ended Claude and returned.
        v.file = Some(Its::at(file(8)));
        let s = v.look(None, Some(Doing::Rests));
        assert_eq!((s.rows.len(), s.anew, v.went.is_none()), (3, true, true));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn counted_are_names_and_never_words() {
        let one = count_in("", "dialog open", &["attachment/smell".into(), "<b>\"x\"\n".into()]);
        assert_eq!(one, json!({ "terminal": { "dialog open": 1 }, "unknown": { "attachment/smell": 1, "bx": 1 } }));
        let two = count_in(&one.to_string(), "dialog open", &[]);
        assert_eq!(two["terminal"]["dialog open"], 2);
        assert_eq!(count_in("[broken", "", &[]), json!({}));
    }
}
