//! A session as a page beside its terminal: what was said, from the transcript, and what Claude does now.
//!
//! Off until the person switches it on. Nothing here runs by itself: the page asks while it shows a
//! session, and each look reads what is new. Claude's files are only read, and only `send` writes to a
//! terminal, when the person has pressed for it. A session that began while this was on has a mod that
//! passes on what Claude writes while it is written (`door`); any other goes by its transcript.

pub mod door;
pub(crate) mod keys;
pub mod map;
pub mod read;
pub mod rows;
mod seal;
pub mod send;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use serde::Serialize;
use serde_json::Value;

use crate::machines;
use crate::pty::{Doing, PtyManager};
use crate::sessions::{self, RegistryEntry};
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

fn switch(on: bool) -> Result<(), String> {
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
}

/// What `standing` says, and Claude's file where that one knows more: a menu the person has opened, and the
/// first moment. That the file says "busy" is no turn: it goes on saying so beside a prompt.
fn state_of(terminal: Option<Doing>, status: Option<&str>) -> State {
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

/// Which of Claude's processes is the one in this terminal: one that is not started by another of them.
fn topmost(root: u32, all: &[RegistryEntry], under: impl Fn(u32, u32) -> bool) -> Option<u32> {
    let mine: Vec<u32> = all.iter().filter(|e| e.alive && under(e.pid, root)).map(|e| e.pid).collect();
    mine.iter().copied().find(|p| *p == root).or_else(|| mine.iter().copied().find(|p| !mine.iter().any(|q| q != p && under(*p, *q))))
}

fn under(pid: u32, root: u32) -> bool {
    crate::remote::descends_from(pid, &[root].into())
}

/// Claude's own file for the process in this terminal.
pub(crate) fn find_file(root: u32) -> Option<PathBuf> {
    for d in crate::profiles::profile_dirs("local").unwrap_or_default() {
        if let Some(pid) = topmost(root, &sessions::local_registry(&d.dir), under) {
            return Some(PathBuf::from(&d.dir).join("sessions").join(format!("{pid}.json")));
        }
    }
    None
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
    if n["spec"]["machine"].as_str().is_some_and(|m| m != "local") {
        return Some("This session runs on another computer. The view shows sessions on this one.");
    }
    if args.iter().any(|a| a == "--settings" || a.starts_with("--settings=")) {
        return Some("This session was started with settings of its own, so its questions come only in the terminal.");
    }
    None
}

/// A session that the page shows.
#[derive(Default)]
struct View {
    /// What its terminal was started with. Counts only while Claude's own file names no session.
    started: Option<String>,
    file: Option<PathBuf>,
    session: Option<String>,
    reader: Option<Reader>,
    /// What Claude has said last, as the transcript has it. A text can come through the door after it.
    lately: Vec<Row>,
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
        let mut its = self.file.as_ref().and_then(read);
        if its.is_none() && terminal != Some(Doing::Ended) {
            self.file = pid.and_then(find_file);
            its = self.file.as_ref().and_then(read);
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
        let fresh = news.anew;
        let got = if let Some(r) = &mut self.reader {
            Some(r.more())
        } else {
            // Before the first message there is none.
            let path = match self.file.as_ref().zip(its.as_ref()) {
                Some((file, f)) => find_transcript(file, f),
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
        };
        if news.anew {
            self.lately.clear();
        }
        self.lately.extend(news.rows.iter().filter(|r| r.kind == rows::Kind::Claude).cloned());
        self.lately.drain(..self.lately.len().saturating_sub(8));
        Seen { rows: news.rows, gone: news.gone, anew: news.anew, earlier: r.is_some_and(Reader::earlier), live: Vec::new(), facts }
    }
}

/// The sessions that are shown, by terminal.
#[derive(Default)]
pub struct Views(Mutex<HashMap<String, Arc<Mutex<View>>>>);

impl Views {
    fn get(&self, tab: &str) -> Result<Arc<Mutex<View>>, String> {
        lock(&self.0).get(tab).cloned().ok_or_else(|| "this session is not shown".into())
    }

    /// Shows a session from the end of what was said in it.
    pub fn open(&self, ptys: &PtyManager, tab: &str) -> Result<Seen, String> {
        let note = ptys.list_here().into_iter().find(|t| t.id == tab).map(|t| t.note).ok_or("this session has ended")?;
        if let Some(why) = unfit(&note) {
            return Err(why.into());
        }
        let started = crate::remote::started_id(&args_of(&note)).filter(|id| sessions::is_uuid(id)).map(String::from);
        lock(&self.0).insert(tab.into(), Arc::new(Mutex::new(View { started, ..View::default() })));
        self.look(ptys, tab, None)
    }

    /// What is new. `has`: the last text the page has of what Claude writes now, and how much of it.
    pub fn look(&self, ptys: &PtyManager, tab: &str, has: Option<(u64, usize)>) -> Result<Seen, String> {
        let view = self.get(tab)?;
        // One look at a time: two would each take a part of what is new.
        let mut v = lock(&view);
        // Also after the terminals were to go to another Tether, and stayed.
        ptys.doors().again(&machines::config_dir(), tab);
        ptys.doors().front(tab, true);
        // Before the transcript: what is in neither would be missing for a moment.
        let texts = ptys.doors().texts(tab);
        // As new as the rows below it, also on Windows, where the terminal says nothing of itself.
        ptys.look_if_unclear(tab);
        let mut seen = v.look(ptys.pid(tab), ptys.doing(tab));
        let (texts, gone) = unsaid(texts, &v.lately);
        ptys.doors().drop_texts(tab, &gone);
        if map::live(seen.facts.version.as_deref()) {
            seen.live = door::parts(&texts, has);
            seen.facts.live = ptys.doors().live(tab);
        }
        seen.facts.background |= ptys.beside(tab) == Some(true);
        Ok(seen)
    }

    /// The messages before the first one.
    pub fn before(&self, tab: &str) -> Result<(Vec<Row>, bool), String> {
        let view = self.get(tab)?;
        let mut v = lock(&view);
        let r = v.reader.as_mut().ok_or("nothing was said yet")?;
        let rows = r.before().map_err(|e| e.to_string())?;
        Ok((rows, r.earlier()))
    }

    pub fn whole(&self, tab: &str, row: &str) -> Result<Row, String> {
        let view = self.get(tab)?;
        let v = lock(&view);
        let r = v.reader.as_ref().ok_or("nothing was said yet")?;
        r.whole(row, WHOLE).map_err(|e| e.to_string())?.ok_or_else(|| "it is no longer in the transcript".into())
    }

    /// Says something to a session, or stops it, for the person who has just pressed for that.
    pub fn press(&self, ptys: &PtyManager, tab: &str, what: send::Do) -> Result<send::Outcome, String> {
        let note = ptys.list_here().into_iter().find(|t| t.id == tab).map(|t| t.note).ok_or("this session has ended")?;
        if unfit(&note).is_some() {
            return Err("this session has no page".into());
        }
        // One that is not in front has no view now, but a message may still wait for its end.
        let known = self.get(tab).ok().and_then(|v| lock(&v).file.clone());
        let file = known.filter(|f| f.is_file()).or_else(|| ptys.pid(tab).and_then(find_file));
        // Before its file is there Claude is still starting.
        Ok(file.map_or(send::Outcome::Works, |f| send::press(ptys, tab, f, what)))
    }

    pub fn close(&self, ptys: &PtyManager, tab: &str) {
        lock(&self.0).remove(tab);
        ptys.doors().front(tab, false);
    }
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
    std::fs::create_dir_all(machines::config_dir()).map_err(|e| e.to_string())?;
    std::fs::write(&path, all.to_string()).map_err(|e| e.to_string())
}

#[cfg(feature = "gui")]
pub mod commands {
    use super::*;
    use tauri::State as Kept;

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
    pub async fn talk_open(ptys: Kept<'_, PtyManager>, views: Kept<'_, Arc<Views>>, tab: String) -> Result<Seen, String> {
        let (p, v) = (ptys.inner().clone(), views.inner().clone());
        away(move || v.open(&p, &tab)).await
    }

    #[tauri::command]
    pub async fn talk_look(ptys: Kept<'_, PtyManager>, views: Kept<'_, Arc<Views>>, tab: String, has: Option<(u64, usize)>) -> Result<Seen, String> {
        let (p, v) = (ptys.inner().clone(), views.inner().clone());
        away(move || v.look(&p, &tab, has)).await
    }

    #[tauri::command]
    pub async fn talk_page(views: Kept<'_, Arc<Views>>, tab: String) -> Result<(Vec<Row>, bool), String> {
        let v = views.inner().clone();
        away(move || v.before(&tab)).await
    }

    #[tauri::command]
    pub async fn talk_row(views: Kept<'_, Arc<Views>>, tab: String, row: String) -> Result<Row, String> {
        let v = views.inner().clone();
        away(move || v.whole(&tab, &row)).await
    }

    #[tauri::command]
    pub async fn talk_send(ptys: Kept<'_, PtyManager>, views: Kept<'_, Arc<Views>>, tab: String, text: String, empty: bool, later: bool) -> Result<send::Outcome, String> {
        let (p, v) = (ptys.inner().clone(), views.inner().clone());
        away(move || if is_on() { v.press(&p, &tab, send::Do::Say { text: &text, empty, later }) } else { Err(OFF.into()) }).await
    }

    #[tauri::command]
    pub async fn talk_stop(ptys: Kept<'_, PtyManager>, views: Kept<'_, Arc<Views>>, tab: String) -> Result<send::Outcome, String> {
        let (p, v) = (ptys.inner().clone(), views.inner().clone());
        away(move || if is_on() { v.press(&p, &tab, send::Do::Stop) } else { Err(OFF.into()) }).await
    }

    #[tauri::command]
    pub fn talk_close(ptys: Kept<'_, PtyManager>, views: Kept<'_, Arc<Views>>, tab: String) {
        views.close(&ptys, &tab);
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
        let mut v = View { file: Some(file.clone()), ..View::default() };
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
        let s = View { file: Some(file.clone()), ..View::default() }.look(None, Some(Doing::Rests));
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
    fn counted_are_names_and_never_words() {
        let one = count_in("", "dialog open", &["attachment/smell".into(), "<b>\"x\"\n".into()]);
        assert_eq!(one, json!({ "terminal": { "dialog open": 1 }, "unknown": { "attachment/smell": 1, "bx": 1 } }));
        let two = count_in(&one.to_string(), "dialog open", &[]);
        assert_eq!(two["terminal"]["dialog open"], 2);
        assert_eq!(count_in("[broken", "", &[]), json!({}));
    }
}
