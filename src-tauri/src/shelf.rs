//! What sessions want to know from the person and can work without for a while.
//!
//! A question that stops the work is asked with Claude's own tool, and none of this is needed.
//! Everything else goes on the shelf: the session gets a number at once and works on, the person
//! answers when there is time, and the session is told with one line that says nothing itself.
//!
//! The shelf lies on the machine where the session runs, so it is there while no window is. An
//! answer comes from a window alone: the tools of a session can ask, look and withdraw.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::{mpsc::RecvTimeoutError, Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::pty::{Held, PtyManager};

pub const FILE: &str = "shelf.json";
pub const NEWS: &str = "Something you put on the shelf in Tether has news. Read it with the shelf_read tool of tether.";
/// So long an answer can be taken back; until then the session does not hear it.
pub const UNDO_MS: u64 = 5000;
/// Closed ones that stay for the history.
const KEPT: usize = 1000;
/// An answer that no session has read for so long counts as closed too.
const UNREAD_MS: u64 = 30 * 24 * 3600 * 1000;
/// How often the file is looked at for what another Tether on this machine did.
const LOOK: Duration = Duration::from_millis(500);
/// How often a session that has not read its answer yet is tried again.
const RING: Duration = Duration::from_secs(2);
/// How often one is looked for that has no transcript yet: there is none before its first message.
const YOUNG: Duration = Duration::from_secs(10);
/// The most that goes to another machine at once. The rest comes with the next answer.
const MOST_SENT: usize = 512 * 1024;
/// Waiting ones of one session. More are a loop somewhere.
const MOST: usize = 25;
const LINE: usize = 400;
const TEXT: usize = 6000;
const LABEL: usize = 80;
const OPTIONS: usize = 6;
const LIST: usize = 12;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// A decision, with choices.
    Question,
    /// No fixed answers, or something that only the person can do.
    Open,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Choice {
    pub(crate) label: String,
    /// What happens then.
    #[serde(default)]
    pub(crate) what: String,
}

/// What stands behind "More".
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct More {
    problem: String,
    fix: String,
    effect: String,
    pros: Vec<String>,
    cons: Vec<String>,
    alternatives: Vec<String>,
    pub(crate) steps: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Answer {
    pub(crate) choice: Option<String>,
    pub(crate) comment: String,
    /// The person has done what was asked.
    pub(crate) done: bool,
    /// The person does not want to answer this.
    pub(crate) dropped: bool,
    pub(crate) at: u64,
}

impl Answer {
    pub fn choice(label: &str) -> Answer {
        Answer { choice: Some(label.into()), ..Answer::default() }
    }

    pub fn words(text: &str) -> Answer {
        Answer { comment: text.into(), ..Answer::default() }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Asked {
    /// Of this shelf.
    pub(crate) uid: u64,
    /// "Q3" or "O1", counted for each project; "S2" for one that stopped its session.
    pub(crate) id: String,
    pub(crate) kind: Kind,
    pub(crate) ask: String,
    pub(crate) options: Vec<Choice>,
    /// One of `options`.
    pub(crate) recommended: Option<usize>,
    /// Why that one.
    pub(crate) because: String,
    pub(crate) more: More,
    /// The folder of the project.
    pub(crate) project: String,
    pub(crate) by: By,
    pub(crate) at: u64,
    answer: Option<Answer>,
    /// The session took it back, and why.
    withdrawn: Option<String>,
    /// The session has read the answer.
    heard: bool,
}

/// The session that asked.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct By {
    /// Its process then, and when that began: numbers of processes come back.
    pid: u32,
    born: Option<i64>,
    /// Its id, for when it is opened again. Only one that is sure, see `confirmed`.
    pub(crate) session: Option<String>,
    pub(crate) title: String,
    /// The folder its account lives in; null for the usual one.
    account: Option<String>,
    pub(crate) cwd: String,
}

impl By {
    /// Where only this much is known.
    pub fn of(session: &str, cwd: &str) -> By {
        By { session: Some(session.into()).filter(|s: &String| !s.is_empty()), cwd: cwd.into(), title: "A session".into(), ..By::default() }
    }

    /// The same process, or the same conversation opened again.
    pub(crate) fn same(&self, who: &By) -> bool {
        (self.pid != 0 && self.pid == who.pid && self.born == who.born) || (self.session.is_some() && self.session == who.session)
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Data {
    all: Vec<Asked>,
    uid: u64,
    /// The last number of each kind in each project.
    counts: BTreeMap<String, u32>,
    /// Processes whose tools know the shelf.
    ready: BTreeSet<u32>,
    /// Those that were told of the news they have now.
    rung: BTreeSet<u32>,
}

type OnChange = Box<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct Inner {
    data: Mutex<(Option<(SystemTime, u64)>, Data)>,
    file: Mutex<Option<PathBuf>>,
    changed: Mutex<Vec<OnChange>>,
    problem: Mutex<Option<String>>,
    /// Which conversation was looked at for which question, see `inherit`. When, where it had none yet.
    looked: Mutex<HashMap<(u64, String), Option<Instant>>>,
    /// Counts the changes, for those who wait for one.
    news: (Mutex<u64>, Condvar),
}

#[derive(Clone, Default)]
pub struct Shelf(Arc<Inner>);

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Shown {
    pub all: Vec<Seen>,
    pub problem: Option<String>,
}

/// The shelf of a machine for one that waited there until it was another than it knew.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Watched {
    /// Number and print of all, newest first.
    pub all: Vec<(u64, u64)>,
    /// Those it did not know like that.
    pub new: Vec<Seen>,
    pub problem: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Seen {
    #[serde(flatten)]
    pub asked: Asked,
    /// Its session runs in this terminal now.
    pub tab: Option<String>,
    /// Why the session cannot be told of the answer now.
    pub held: Option<Held>,
}

/// The print of what is said about it now, and how long that is.
fn print(seen: &Seen) -> (u64, usize) {
    use std::hash::{Hash, Hasher};
    let text = serde_json::to_string(seen).unwrap_or_default();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    (h.finish(), text.len())
}

fn stamp(file: &Path) -> Option<(SystemTime, u64)> {
    let m = std::fs::metadata(file).ok()?;
    Some((m.modified().ok()?, m.len()))
}

/// The folder of the project that `dir` belongs to; a worktree belongs to its main checkout.
pub(crate) fn project_of(dir: &str, home: &str) -> String {
    let start = dir.replace('\\', "/");
    let start = start.trim_end_matches('/');
    let home = home.replace('\\', "/");
    let mut d = start;
    while d != home && !d.is_empty() {
        let git = Path::new(d).join(".git");
        if git.is_dir() {
            return d.into();
        }
        if let Ok(text) = std::fs::read_to_string(&git) {
            let to = text.trim().strip_prefix("gitdir: ").unwrap_or_default().replace('\\', "/");
            // Git can write it as seen from this folder.
            let to = if to.starts_with("../") { crate::os::canonical(Path::new(d).join(&to)).map_or(to, |p| crate::os::slashes(&p.to_string_lossy())) } else { to };
            return to.split_once("/.git/worktrees/").map_or(d, |(m, _)| m).into();
        }
        let Some((up, _)) = d.rsplit_once('/') else { break };
        d = up;
    }
    start.into()
}

/// One line of plain text.
fn line(v: &Value, name: &str, most: usize) -> Result<String, String> {
    let text = v.as_str().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
    let text: String = text.chars().filter(|c| !c.is_control()).collect();
    match text.chars().count() {
        n if n > most => Err(format!("\"{name}\" has {n} characters, and {most} is the most.")),
        _ => Ok(text),
    }
}

fn text(v: &Value, name: &str) -> Result<String, String> {
    let t = v.as_str().unwrap_or_default().trim();
    match t.chars().count() {
        n if n > TEXT => Err(format!("\"{name}\" has {n} characters, and {TEXT} is the most. Put the rest in a file and say where it is.")),
        _ => Ok(t.into()),
    }
}

fn list(v: &Value, name: &str) -> Result<Vec<String>, String> {
    let all: Vec<&Value> = match v {
        Value::Array(a) => a.iter().collect(),
        Value::String(_) => vec![v],
        _ => vec![],
    };
    if all.len() > LIST {
        return Err(format!("\"{name}\" has {} entries, and {LIST} is the most.", all.len()));
    }
    all.into_iter().map(|t| text(t, name)).filter(|t| t.as_ref().map_or(true, |t| !t.is_empty())).collect()
}

/// A question as a session wrote it, without who asked and its number.
fn read_question(what: &Value) -> Result<Asked, String> {
    let kind = match what["kind"].as_str() {
        Some("question") => Kind::Question,
        Some("open") => Kind::Open,
        _ => return Err("\"kind\" is \"question\" or \"open\". What stops your work is asked with your own question tool instead.".into()),
    };
    let ask = line(&what["question"], "question", LINE)?;
    if ask.is_empty() {
        return Err("\"question\" is missing: one straight question, or what you want the person to do.".into());
    }
    let mut options = Vec::new();
    for o in what["options"].as_array().into_iter().flatten() {
        let label = line(if o.is_string() { o } else { &o["label"] }, "label", LABEL)?;
        if label.is_empty() || options.iter().any(|c: &Choice| c.label == label) {
            return Err("Each option needs a label of its own.".into());
        }
        options.push(Choice { label, what: line(&o["what"], "what", LINE)? });
    }
    if options.len() > OPTIONS {
        return Err(format!("{} options are too many; {OPTIONS} is the most. The person can always write something else.", options.len()));
    }
    if kind == Kind::Question && options.len() < 2 {
        return Err("A question needs at least two options, such as Yes and No. Without fixed answers it is an open question: kind \"open\".".into());
    }
    let recommended = match line(&what["recommended"], "recommended", LABEL)? {
        r if r.is_empty() => None,
        r => Some(options.iter().position(|o| o.label == r).ok_or("\"recommended\" must be the label of one of the options.")?),
    };
    let more = More {
        problem: text(&what["problem"], "problem")?,
        fix: text(&what["fix"], "fix")?,
        effect: text(&what["effect"], "effect")?,
        pros: list(&what["pros"], "pros")?,
        cons: list(&what["cons"], "cons")?,
        alternatives: list(&what["alternatives"], "alternatives")?,
        steps: list(&what["steps"], "steps")?,
    };
    Ok(Asked {
        uid: 0,
        id: String::new(),
        kind,
        ask,
        options,
        recommended,
        because: line(&what["because"], "because", LINE)?,
        more,
        project: String::new(),
        by: By::default(),
        at: now(),
        answer: None,
        withdrawn: None,
        heard: false,
    })
}

/// All that is known of a question that was not answered through Tether.
const IN_ITS_TAB: &str = "Answered or closed in its tab";

impl Asked {
    /// What `Shelf::answer` calls it.
    pub fn uid(&self) -> u64 {
        self.uid
    }

    /// How it ended, in a few words.
    pub fn ended(&self) -> String {
        match (&self.answer, &self.withdrawn) {
            (Some(a), _) => {
                let what = if a.dropped { "Not answered" } else { a.choice.as_deref().unwrap_or(if a.done { "Done" } else { "" }) };
                [what, &a.comment].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(": ")
            }
            (None, Some(_)) if self.id.starts_with('S') => IN_ITS_TAB.into(),
            (None, Some(_)) => "The session took this question back.".into(),
            _ => String::new(),
        }
    }

    /// Taken back by its session, and not answered.
    pub fn withdrawn_now(&self) -> bool {
        self.answer.is_none() && self.withdrawn.is_some()
    }

    pub fn waits(&self) -> bool {
        self.answer.is_none() && self.withdrawn.is_none()
    }

    /// What its machine has just taken, before that says so itself.
    pub(crate) fn takes(&mut self, answer: Option<Answer>) {
        self.answer = answer.map(|a| Answer { at: now(), ..a });
    }

    /// Of the session that runs as `who` now.
    fn of(&self, who: &By) -> bool {
        (self.by.pid == who.pid && self.by.born == who.born) || (self.by.session.is_some() && self.by.session == who.session)
    }

    /// Answered, the person cannot take it back any more, and the session does not know.
    fn news(&self, at: u64) -> bool {
        !self.heard && self.answer.as_ref().is_some_and(|a| a.at + UNDO_MS <= at)
    }

    fn told(&self) -> Value {
        let mut v = json!({ "id": self.id, "question": self.ask });
        if let Some(a) = &self.answer {
            v["answer"] = match (a.dropped, a.done, &a.choice) {
                (true, ..) => json!("The person does not want to answer this. Decide yourself where you may, or leave it."),
                (_, true, None) => json!("Done."),
                (_, _, Some(c)) => json!(c),
                _ => json!("See the comment."),
            };
            if !a.comment.is_empty() {
                v["comment"] = json!(a.comment);
            }
        }
        v
    }
}

impl Shelf {
    pub fn on_change(&self, f: impl Fn() + Send + Sync + 'static) {
        lock(&self.0.changed).push(Box::new(f));
    }

    /// Goes on with the shelf in this file, if there is one.
    pub fn load(&self, file: PathBuf) {
        *lock(&self.0.file) = Some(file);
    }

    /// `f` says whether it changed something. A second Tether on this machine may use the same
    /// file, so it is read again when it is not as it was left, and whoever listens hears of that.
    fn with<T>(&self, f: impl FnOnce(&mut Data) -> (T, bool)) -> T {
        let file = lock(&self.0.file).clone();
        let (out, changed) = {
            let mut d = lock(&self.0.data);
            let mut again = false;
            // One Tether at a time, from reading to writing: the other one's change would be lost.
            let _turn = file.as_ref().and_then(|f| std::fs::File::options().create(true).truncate(false).write(true).open(f.with_extension("lock")).ok()).filter(|t| t.lock().is_ok());
            if let Some(file) = &file {
                let there = stamp(file);
                if there.is_some() && there != d.0 {
                    let read = std::fs::read(file).map_err(|e| e.to_string());
                    match read.and_then(|b| serde_json::from_slice(&b).map_err(|e| e.to_string())) {
                        Ok(data) => d.1 = data,
                        Err(e) => {
                            // What cannot be read is kept beside it, not written over.
                            let aside = file.with_extension("damaged");
                            let _ = std::fs::rename(file, &aside);
                            *lock(&self.0.problem) = Some(format!("The questions from before could not be read ({e}). They are kept in {}.", aside.display()));
                        }
                    }
                    d.0 = there;
                    again = true;
                }
            }
            let (out, changed) = f(&mut d.1);
            if let (true, Some(file)) = (changed, &file) {
                let saved = serde_json::to_vec(&d.1).map_err(|e| e.to_string()).and_then(|b| crate::peer::store::write_private(file, &b));
                if let Err(e) = saved {
                    *lock(&self.0.problem) = Some(format!("The questions could not be saved, so an update of Tether would lose them ({e})."));
                }
                d.0 = stamp(file);
            }
            (out, changed || again)
        };
        if changed {
            *lock(&self.0.news.0) += 1;
            self.0.news.1.notify_all();
            for f in lock(&self.0.changed).iter() {
                f();
            }
        }
        out
    }

    /// Another Tether on this machine has written to the file.
    fn stale(&self) -> bool {
        let there = lock(&self.0.file).as_deref().and_then(stamp);
        there.is_some() && there != lock(&self.0.data).0
    }

    /// The tools of this process know the shelf.
    fn ready(&self, pid: u32) {
        self.with(|d| ((), d.ready.insert(pid)));
    }

    /// What a tool of a session asks for. Text for Claude, and whether it is an error.
    fn serve(&self, who: &By, what: &Value, at: u64) -> (String, bool) {
        let got: Result<String, String> = match what["op"].as_str() {
            Some("shelf_ask") => read_question(what).and_then(|mut q| {
                q.project = project_of(if who.cwd.is_empty() { "/" } else { &who.cwd }, &crate::util::home());
                q.by = who.clone();
                self.with(|d| match d.put(q) {
                    Ok(t) => (Ok(t), true),
                    Err(e) => (Err(e), false),
                })
            }),
            Some("shelf_read") => Ok(self.with(|d| d.read(who, what["all"] == true, at))),
            Some("shelf_withdraw") => {
                let project = project_of(&who.cwd, &crate::util::home());
                self.with(|d| match d.withdraw(who, &project, what) {
                    Ok(t) => (Ok(t), true),
                    Err(e) => (Err(e), false),
                })
            }
            _ => Err("The shelf does not know this.".into()),
        };
        got.map_or_else(|e| (e, true), |t| (t, false))
    }

    /// The person's own answer.
    pub fn answer(&self, uid: u64, answer: Answer) -> Result<(), String> {
        self.answer_of(uid, None, answer)
    }

    /// Only the question that was asked `at`, where that is known.
    pub fn answer_of(&self, uid: u64, at: Option<u64>, answer: Answer) -> Result<(), String> {
        self.with(|d| match d.answer(uid, at, answer) {
            Ok(()) => (Ok(()), true),
            Err(e) => (Err(e), false),
        })
    }

    /// Back on the shelf, while the session does not know the answer.
    pub fn undo(&self, uid: u64) -> Result<(), String> {
        self.with(|d| match d.all.iter_mut().find(|q| q.uid == uid) {
            Some(q) if q.answer.is_some() && !q.heard => {
                q.answer = None;
                (Ok(()), true)
            }
            _ => (Err("The session has read this answer already.".into()), false),
        })
    }

    pub fn all(&self) -> Vec<Asked> {
        self.with(|d| (d.all.clone(), false))
    }

    /// Keeps a question that stopped its session, once it is over. `answer` is None when it was
    /// answered or closed in its terminal: what was said there, Tether does not know.
    pub fn stopped(&self, by: By, asked: Vec<(String, Vec<Choice>)>, answer: Option<Vec<String>>, at: u64) {
        let project = project_of(if by.cwd.is_empty() { "/" } else { &by.cwd }, &crate::util::home());
        let one = asked.len() == 1;
        let answer = answer.map(|a| Answer {
            at: now(),
            ..if one { Answer::choice(&a.join(", ")) } else { Answer::words(&a.join("; ")) }
        });
        let options = if one { asked[0].1.clone() } else { Vec::new() };
        self.with(|d| {
            let n = d.counts.entry(format!("stop {project}")).or_default();
            *n += 1;
            let id = format!("S{n}");
            d.uid += 1;
            d.all.push(Asked {
                uid: d.uid,
                id,
                kind: Kind::Question,
                ask: asked.into_iter().map(|q| q.0).collect::<Vec<_>>().join("\n"),
                options,
                recommended: None,
                because: String::new(),
                more: More::default(),
                project,
                by,
                at,
                // The session has it already.
                heard: answer.is_some(),
                withdrawn: answer.is_none().then(|| IN_ITS_TAB.into()),
                answer,
            });
            d.trim();
            ((), true)
        });
    }

    #[cfg(test)]
    pub fn put_for_test(&self, ask: &str, at: u64) {
        let mut q = read_question(&json!({ "kind": "question", "question": "Which?", "options": [{ "label": "a", "what": "one" }, { "label": "b" }], "recommended": "a", "because": "it is" })).unwrap();
        (q.at, q.project, q.ask) = (at, "/w/shop".into(), ask.into());
        q.by.title = "The shop".into();
        self.with(|d| (d.put(q).unwrap(), true));
    }

    /// Everything on this machine, newest first.
    pub fn show(&self, ptys: &PtyManager) -> Shown {
        let here = sessions_of(ptys);
        let all = self.with(|d| (d.all.clone(), false));
        let all = all.into_iter().rev().map(|asked| {
            let (tab, held) = place(ptys, &here, &asked);
            Seen { asked, tab, held }
        });
        Shown { all: all.collect(), problem: lock(&self.0.problem).clone() }
    }

    /// Waits while all is exactly as in `known`.
    fn watch(&self, ptys: &PtyManager, known: &[(u64, u64)], wait: Duration) -> Watched {
        let until = Instant::now() + wait.min(crate::ask::VISIT);
        loop {
            let before = *lock(&self.0.news.0);
            let shown = self.show(ptys);
            let prints: Vec<(u64, usize)> = shown.all.iter().map(print).collect();
            let all: Vec<(u64, u64)> = shown.all.iter().zip(&prints).map(|(s, p)| (s.asked.uid, p.0)).collect();
            let left = until.saturating_duration_since(Instant::now());
            if all != known || left.is_zero() {
                let had: BTreeSet<_> = known.iter().collect();
                let (mut new, mut room) = (Vec::new(), MOST_SENT);
                for ((seen, (_, size)), key) in shown.all.into_iter().zip(prints).zip(&all) {
                    if had.contains(key) {
                        continue;
                    }
                    if size > room && !new.is_empty() {
                        break;
                    }
                    room = room.saturating_sub(size);
                    new.push(seen);
                }
                return Watched { all, new, problem: shown.problem };
            }
            // Why a session cannot be told of its answer changes without a word to the shelf.
            let way: Vec<&Seen> = shown.all.iter().filter(|s| s.asked.answer.is_some() && !s.asked.heard && s.asked.withdrawn.is_none()).collect();
            let some = way.iter().any(|s| s.tab.is_some());
            loop {
                let left = until.saturating_duration_since(Instant::now());
                let n = lock(&self.0.news.0);
                let (n, _) = self.0.news.1.wait_timeout_while(n, if some { left.min(RING) } else { left }, |n| *n == before).unwrap_or_else(|p| p.into_inner());
                if *n != before || left.is_zero() {
                    break;
                }
                drop(n);
                let here = sessions_of(ptys);
                if way.iter().any(|s| (s.tab.clone(), s.held) != place(ptys, &here, &s.asked)) {
                    break;
                }
            }
        }
    }

    /// Processes with news they were not told of, and whether more will be news in a moment.
    fn waiting(&self, here: &[(String, By)], at: u64) -> (Vec<(String, u32)>, bool) {
        self.with(|d| {
            let to_tell = |w: &By| d.ready.contains(&w.pid) && !d.rung.contains(&w.pid) && d.all.iter().any(|q| q.news(at) && q.of(w));
            let now: Vec<_> = here.iter().filter(|(_, w)| to_tell(w)).map(|(t, w)| (t.clone(), w.pid)).collect();
            let soon = d.all.iter().any(|q| !q.heard && q.answer.is_some() && !q.news(at));
            ((now, soon), false)
        })
    }

    /// A conversation that was branched or resumed as a copy has another id, and carries over what was said
    /// before. So where the one that asked is not open, its answer goes to the open one that has the very
    /// question in its own transcript, and to no other. True while one has no transcript yet. `heir`: only for
    /// this one, which looks at its shelf, and also what has no answer yet: it would think that it is gone.
    fn inherit(&self, here: &[(String, By)], heir: Option<&By>, transcript: impl Fn(&str) -> Option<PathBuf>) -> bool {
        let alone = |q: &&Asked| (q.answer.is_some() || heir.is_some()) && q.withdrawn.is_none() && !q.heard && q.by.session.is_some() && !here.iter().any(|(_, w)| q.of(w));
        let alone: Vec<Asked> = self.with(|d| (d.all.iter().filter(alone).cloned().collect(), false));
        let mut young = false;
        for q in alone {
            for (_, who) in here.iter().filter(|(_, w)| heir.is_none_or(|h| h.pid == w.pid)) {
                // Only one that is sure, see `confirmed`.
                let Some(session) = &who.session else { continue };
                let key = (q.uid, session.clone());
                match lock(&self.0.looked).get(&key) {
                    Some(None) => continue,
                    Some(Some(at)) if at.elapsed() < YOUNG => {
                        young = true;
                        continue;
                    }
                    _ => {}
                }
                let Some(file) = transcript(session) else {
                    lock(&self.0.looked).insert(key, Some(Instant::now()));
                    young = true;
                    continue;
                };
                lock(&self.0.looked).insert(key, None);
                if std::fs::File::open(file).is_ok_and(|f| asked_in(BufReader::new(f), &q)) {
                    self.with(|d| {
                        let it = d.all.iter_mut().find(|o| o.uid == q.uid && o.at == q.at);
                        let there = it.is_some();
                        it.into_iter().for_each(|o| o.by = who.clone());
                        ((), there)
                    });
                    break;
                }
            }
        }
        young
    }

    /// Tells each session with news, once. True while somebody is still to be told.
    fn ring(&self, ptys: &PtyManager) -> bool {
        let unheard = self.with(|d| (d.all.iter().any(|q| q.answer.is_some() && !q.heard), false));
        if !unheard {
            return false;
        }
        let Some(there) = ptys.list_settled() else { return true };
        let here = sessions_in(there);
        let young = self.inherit(&here, None, |session| crate::sessions::transcript(session));
        let (now, mut left) = self.waiting(&here, crate::shelf::now());
        left |= young;
        for (tab, pid) in now {
            if ptys.nudge(&tab, NEWS) {
                self.with(|d| ((), d.rung.insert(pid)));
            } else {
                left = true;
            }
        }
        left
    }

    /// Whether an answer waits for the session in this terminal that it was not told of. It counts as told then.
    pub(crate) fn tells(&self, ptys: &PtyManager, tab: &str) -> bool {
        let Some(pid) = ptys.pid(tab) else { return false };
        let at = now();
        // Which session it is takes a look at files, and most of the time there is nothing for anybody.
        if !self.with(|d| (d.ready.contains(&pid) && !d.rung.contains(&pid) && d.all.iter().any(|q| q.news(at)), false)) {
            return false;
        }
        let Some(who) = by_tab(ptys, tab) else { return false };
        let news = !self.waiting(&[(tab.to_string(), who)], at).0.is_empty();
        if news {
            self.with(|d| ((), d.rung.insert(pid)));
        }
        news
    }

    /// The person says that nothing stands at the prompt of the session that asked this.
    pub fn wake(&self, ptys: &PtyManager, uid: u64) -> Result<(), String> {
        let asked = self.with(|d| (d.all.iter().find(|q| q.uid == uid).cloned(), false)).ok_or("This question is not here any more.")?;
        let here = sessions_of(ptys);
        let (tab, who) = here.iter().find(|(_, w)| asked.of(w)).ok_or("This session is not open. It reads the answer when it is opened again.")?;
        if !ptys.nudge_empty(tab, NEWS) {
            return Err("It could not be told now. Look at its tab.".into());
        }
        self.with(|d| ((), d.rung.insert(who.pid)));
        Ok(())
    }

    /// Serves for as long as Tether runs.
    pub fn open(&self, ptys: &PtyManager, file: PathBuf) {
        self.load(file);
        self.with(|d| {
            let n = d.ready.len() + d.rung.len();
            d.ready.retain(|p| crate::os::alive(*p));
            d.rung.retain(|p| crate::os::alive(*p));
            ((), n != d.ready.len() + d.rung.len())
        });
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let first = tx.clone();
        self.on_change(move || {
            let _ = tx.send(());
        });
        let (shelf, ptys) = (self.clone(), ptys.clone());
        std::thread::spawn(move || {
            let (mut left, mut rang) = (false, Instant::now());
            loop {
                match rx.recv_timeout(LOOK) {
                    Err(RecvTimeoutError::Disconnected) => return,
                    Err(RecvTimeoutError::Timeout) => {
                        // What another Tether changed comes back here as news.
                        if shelf.stale() {
                            shelf.with(|_| ((), false));
                        } else if left && rang.elapsed() >= RING {
                            left = shelf.ring(&ptys);
                            rang = Instant::now();
                        }
                        continue;
                    }
                    Ok(()) => {}
                }
                while rx.try_recv().is_ok() {}
                left = shelf.ring(&ptys);
                rang = Instant::now();
            }
        });
        let _ = first.send(());
    }
}

impl Data {
    fn put(&mut self, mut q: Asked) -> Result<String, String> {
        if self.all.iter().filter(|o| o.waits() && o.of(&q.by)).count() >= MOST {
            return Err(format!("{MOST} of yours wait already. Withdraw what has settled, and go on without the rest."));
        }
        // Another session's is no answer to this one: each is told only of its own.
        if let Some(same) = self.all.iter().find(|o| o.waits() && o.of(&q.by) && o.project == q.project && o.ask == q.ask) {
            return Err(format!("This waits already, as {}.", same.id));
        }
        let (letter, name) = if q.kind == Kind::Question { ("Q", "question") } else { ("O", "open") };
        let n = self.counts.entry(format!("{name} {}", q.project)).or_default();
        *n += 1;
        self.uid += 1;
        (q.uid, q.id) = (self.uid, format!("{letter}{n}"));
        let id = q.id.clone();
        self.all.push(q);
        self.trim();
        Ok(format!("{id} is on the shelf. Go on with what does not need it; you are told when it is answered. Do not wait for it in a loop."))
    }

    /// Only so many that are closed are kept.
    fn trim(&mut self) {
        let old = now().saturating_sub(UNREAD_MS);
        let closed = |q: &Asked| q.heard || q.withdrawn.is_some() || q.answer.as_ref().is_some_and(|a| a.at < old);
        let mut over = self.all.iter().filter(|q| closed(q)).count().saturating_sub(KEPT);
        self.all.retain(|q| {
            let go = over > 0 && closed(q);
            over -= go as usize;
            !go
        });
    }

    fn read(&mut self, who: &By, all: bool, at: u64) -> (String, bool) {
        let mut new = Vec::new();
        for q in self.all.iter_mut().filter(|q| q.of(who) && q.news(at)) {
            q.heard = true;
            new.push(q.told());
        }
        let was = self.rung.remove(&who.pid);
        let mine = self.all.iter().filter(|q| q.of(who));
        // An answer that can still be taken back counts as none.
        let waiting: Vec<_> = mine.clone().filter(|q| q.withdrawn.is_none() && !q.heard).map(|q| json!({ "id": q.id, "question": q.ask })).collect();
        let mut out = json!({ "answers_from_the_person": new, "still_waiting": waiting });
        if all {
            out["earlier"] = mine.filter(|q| q.heard && !new.iter().any(|n| n["id"] == q.id)).map(Asked::told).collect();
        }
        let changed = was || !new.is_empty();
        (out.to_string(), changed)
    }

    /// Numbers count for each project, and a session may have asked in several: what waits is
    /// meant, and first what lies in the `project` it is in now.
    fn withdraw(&mut self, who: &By, project: &str, what: &Value) -> Result<String, String> {
        let why = line(&what["why"], "why", LINE)?;
        let id = what["id"].as_str().unwrap_or_default().trim();
        let mine = self.all.iter_mut().filter(|q| q.of(who) && q.id.eq_ignore_ascii_case(id));
        let q = mine.min_by_key(|q| (!q.waits(), q.project != project)).ok_or_else(|| format!("You have nothing on the shelf called \"{id}\"."))?;
        if !q.waits() {
            return Err(format!("{} is closed already. See shelf_read.", q.id));
        }
        q.withdrawn = Some(why);
        Ok(format!("{} is off the shelf.", q.id))
    }

    fn answer(&mut self, uid: u64, at: Option<u64>, mut a: Answer) -> Result<(), String> {
        let q = self.all.iter_mut().find(|q| q.uid == uid && at.is_none_or(|at| q.at == at)).ok_or("This question is not here any more.")?;
        if !q.waits() {
            return Err("This question is closed already.".into());
        }
        a.comment = a.comment.trim().into();
        if a.comment.chars().count() > TEXT {
            return Err(format!("{TEXT} characters is the most."));
        }
        if a.choice.as_ref().is_some_and(|c| !q.options.iter().any(|o| o.label == *c)) {
            return Err("This is not one of the choices.".into());
        }
        if a.choice.is_none() && a.comment.is_empty() && !a.done && !a.dropped {
            return Err("Choose or write something first.".into());
        }
        a.at = now();
        // One that was told of an earlier answer and has not read it is told again of this one.
        q.answer = Some(a);
        self.rung.clear();
        Ok(())
    }
}

/// Whether this conversation has put the question on the shelf, or one that it came from.
fn asked_in(transcript: impl BufRead, q: &Asked) -> bool {
    let tool = format!("mcp__{}__shelf_ask", crate::room::NAME);
    // The call is written just before the question is taken.
    let then = |v: &Value| v["timestamp"].as_str().and_then(crate::sessions::parse_iso_ms).is_some_and(|t| t <= q.at + 5_000 && q.at <= t + 600_000);
    let is = |b: &Value| b["type"] == "tool_use" && b["name"] == tool.as_str() && line(&b["input"]["question"], "question", LINE).is_ok_and(|a| a == q.ask);
    transcript.split(b'\n').map_while(Result::ok).filter(|l| l.windows(9).any(|w| w == b"shelf_ask")).any(|l| {
        serde_json::from_slice::<Value>(&l).is_ok_and(|v| v["type"] == "assistant" && then(&v) && v["message"]["content"].as_array().is_some_and(|c| c.iter().any(is)))
    })
}

/// The terminal its session runs in, and why that cannot be told of the answer now.
fn place(ptys: &PtyManager, here: &[(String, By)], asked: &Asked) -> (Option<String>, Option<Held>) {
    let tab = here.iter().find(|(_, w)| asked.of(w)).map(|(t, _)| t.clone());
    let held = tab.as_ref().filter(|_| asked.answer.is_some() && !asked.heard).and_then(|t| ptys.held(t));
    (tab, held)
}

/// The Claude sessions in these terminals.
fn sessions_in(all: Vec<crate::types::PtyInfo>) -> Vec<(String, By)> {
    all.into_iter().filter_map(|p| Some((p.id.clone(), who(&p.note, p.pid?)?))).collect()
}

pub(crate) fn sessions_of(ptys: &PtyManager) -> Vec<(String, By)> {
    sessions_in(ptys.list_here())
}

/// Answers go by this, and are typed by it. So only a record that Claude still writes counts: a damaged one
/// may name the conversation from before a /clear, as may what the terminal was started with.
fn confirmed(r: &crate::sessions::RegistryEntry) -> Option<String> {
    r.whole.then(|| r.session_id.clone())
}

/// The session a terminal runs. None for one that is no Claude session of this machine.
fn who(note: &str, pid: u32) -> Option<By> {
    let title = crate::pty::claude_title(note)?;
    let n: Value = serde_json::from_str(note).ok()?;
    let account = n["spec"]["envConfigDir"].as_str().map(String::from);
    let dir = account.clone().unwrap_or_else(|| crate::util::home() + "/.claude");
    // Its own record knows where it is now, and who, after a /clear.
    let one = std::collections::HashSet::from([pid]);
    let record = crate::sessions::local_registry(&dir).into_iter().find(|e| e.alive && (e.pid == pid || crate::remote::descends_from(e.pid, &one)));
    let (session, cwd) = record.map_or((None, None), |r| (confirmed(&r), Some(r.cwd)));
    let cwd = cwd.filter(|c| !c.is_empty()).or_else(|| n["spec"]["cwd"].as_str().map(String::from)).unwrap_or_default();
    Some(By { pid, born: crate::sessions::proc_start_secs(pid), session, title, account, cwd })
}

/// The session in a terminal of this machine.
pub fn by_tab(ptys: &PtyManager, tab: &str) -> Option<By> {
    who(&ptys.list_here().into_iter().find(|p| p.id == tab)?.note, ptys.pid(tab)?)
}

/// Questions that stopped a session here go to the history once they are over.
pub fn keep_stopped(ptys: &PtyManager) {
    let p = ptys.clone();
    ptys.asks().on_over(move |(ask, answers)| {
        // On its own: which session runs in a terminal takes a look at files.
        let ptys = p.clone();
        std::thread::spawn(move || {
            let by = ask.tab.as_deref().and_then(|t| by_tab(&ptys, t)).unwrap_or_else(|| By::of(&ask.session, &ask.cwd));
            let choices = |all: Vec<(String, String)>| all.into_iter().map(|(label, what)| Choice { label, what }).collect();
            let asked = crate::ask::questions(&ask).into_iter().map(|(q, o)| (q, choices(o))).collect();
            ptys.shelf().stopped(by, asked, answers, ask.at);
        });
    });
}

/// Whether a request of a session is for the shelf, and what it hears.
pub fn take(ptys: &PtyManager, tab: Option<&str>, what: &Value) -> Option<(String, bool)> {
    let op = what["op"].as_str()?;
    let pid = tab.and_then(|t| ptys.pid(t));
    if op == "hello" && what["shelf"] == true {
        if let Some(pid) = pid {
            ptys.shelf().ready(pid);
        }
        return None;
    }
    if !op.starts_with("shelf_") {
        return None;
    }
    let me = tab.and_then(|t| by_tab(ptys, t));
    Some(match me {
        Some(me) => {
            // While Tether starts, the one that asked may only not be there yet.
            if let Some(there) = ptys.list_settled().filter(|_| op != "shelf_ask") {
                ptys.shelf().inherit(&sessions_in(there), Some(&me), |session| crate::sessions::transcript(session));
            }
            ptys.shelf().serve(&me, what, now())
        }
        None => ("Tether does not know this session, so it has no shelf. Ask in your reply instead.".into(), true),
    })
}

// ---------------------------------------------------------------- for windows, here and on other machines

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase")]
pub enum Step {
    Show,
    /// Waits while all is exactly as in `known`: number and print of each.
    Watch { known: Vec<(u64, u64)>, wait_ms: u64 },
    /// `at`: when the question was asked. A new shelf counts from the start again, and the number
    /// alone may mean another one by now. An older Tether does not say it, and takes no notice of it.
    Answer {
        uid: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<u64>,
        answer: Answer,
    },
    Undo { uid: u64 },
    Wake { uid: u64 },
}

pub fn step(ptys: &PtyManager, step: Step) -> Result<Value, String> {
    let shelf = ptys.shelf();
    match step {
        Step::Show => serde_json::to_value(shelf.show(ptys)).map_err(|e| e.to_string()),
        Step::Watch { known, wait_ms } => serde_json::to_value(shelf.watch(ptys, &known, Duration::from_millis(wait_ms))).map_err(|e| e.to_string()),
        Step::Answer { uid, at, answer } => shelf.answer_of(uid, at, answer).map(|()| Value::Null),
        Step::Undo { uid } => shelf.undo(uid).map(|()| Value::Null),
        Step::Wake { uid } => shelf.wake(ptys, uid).map(|()| Value::Null),
    }
}

/// The shelf of a machine, for the window.
#[cfg(feature = "gui")]
#[tauri::command]
pub async fn shelf_step(app: tauri::AppHandle, ptys: tauri::State<'_, PtyManager>, machine: String, what: Step) -> Result<Value, String> {
    let ptys = ptys.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        if machine == crate::desk::HERE {
            return step(&ptys, what);
        }
        // The same list as at the top of the screen and on the phone.
        tauri::Manager::try_state::<crate::desk::Desk>(&app).ok_or("Tether is still starting.")?.step(&machine, what)
    })
    .await
    .map_err(|e| e.to_string())?
}

// ---------------------------------------------------------------- the tools of a session

pub fn tools() -> Vec<Value> {
    let s = |d: &str| json!({ "type": "string", "description": d });
    let l = |d: &str| json!({ "type": "array", "items": { "type": "string" }, "description": d });
    vec![
        json!({
            "name": "shelf_ask",
            "description": "Puts a question or a task for the person on the shelf in Tether and returns at once with its number. For everything you can work without for now. What stops your work, and every go-ahead (May I, Shall I: release, run something on the person's files, merge, delete, send, spend, skip a check), is asked with your own question tool instead.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "kind": { "type": "string", "enum": ["question", "open"], "description": "question: a decision with fixed answers. open: no fixed answers, or something only the person can do." },
                    "question": s("One straight question, or what the person should do, in plain words. It is read without this conversation."),
                    "options": {
                        "type": "array",
                        "description": "The answers to choose from, such as Yes and No. The person can always write something else.",
                        "items": { "type": "object", "properties": { "label": s("Short"), "what": s("What happens then, in one line") }, "required": ["label"], "additionalProperties": false }
                    },
                    "recommended": s("The label of the option you would take"),
                    "because": s("Why that one, in one line"),
                    "problem": s("What is wrong or undecided"),
                    "fix": s("What you would do about it"),
                    "effect": s("What happens then, and what changes for the person"),
                    "pros": l("What speaks for it"),
                    "cons": l("What speaks against it"),
                    "alternatives": l("Other ways"),
                    "steps": l("For something the person does: step by step, each complete in itself")
                },
                "required": ["kind", "question"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "shelf_read",
            "description": "The person's answers that have come since the last time, and what of yours still waits. An answer here is the person's own.",
            "inputSchema": { "type": "object", "properties": { "all": { "type": "boolean", "description": "Also the ones you have read before" } }, "additionalProperties": false }
        }),
        json!({
            "name": "shelf_withdraw",
            "description": "Takes something of yours off the shelf that has settled itself.",
            "inputSchema": { "type": "object", "properties": { "id": s("Its number, such as Q3"), "why": s("What settled it") }, "required": ["id"], "additionalProperties": false }
        }),
    ]
}

pub const RULES: &str = "You run in Tether, the person's app for all their Claude sessions. \
There are three kinds of questions to the person. \
1. Urgent, a stopping question: the work cannot go on without the answer, or you ask for a go-ahead. Every \"May I\", \"Shall I\" or \"Want me to\" is one: release to production, run a script on the person's files, merge, delete, send, spend, skip a check. Ask it with your own question tool (AskUserQuestion), which stops; never on the shelf, and never only as text at the end of a reply. \
2. A question: a decision with fixed answers that you can work around for now. shelf_ask, kind question, with the options and the one you recommend. \
3. An open question: no fixed answers, or something only the person can do. shelf_ask, kind open, with steps where they help. \
2 and 3 give you a number (Q3, O1) and you go on: with other work, or with your recommendation where it can be undone. Name the numbers that wait at the end of your reply. When you are told that the shelf has news, read it with shelf_read. Never put secrets there.";

#[cfg(test)]
mod tests {
    use super::*;

    fn by(pid: u32, session: &str) -> By {
        By { pid, born: Some(1), session: Some(session.into()), title: "Shop".into(), account: None, cwd: "/nowhere/shop".into() }
    }

    /// Started with `a`, moved on by /clear, and its record can no longer be read.
    #[test]
    fn a_guess_of_the_conversation_gets_no_answer() {
        let r = |whole| crate::sessions::RegistryEntry { pid: 2, session_id: "a".into(), cwd: "/w".into(), bridge_session_id: None, alive: true, updated_ms: None, whole };
        assert_eq!((confirmed(&r(true)).as_deref(), confirmed(&r(false))), (Some("a"), None));
        let s = Shelf::default();
        ask(&s, &by(1, "a"), "Which?");
        s.answer(1, Answer::choice("Yes")).unwrap();
        let q = s.all().remove(0);
        let later = By { session: None, ..by(2, "") };
        assert!(!q.of(&later) && q.of(&by(2, "a")) && q.of(&By { session: None, ..by(1, "") }), "its own process still hears it");
        assert!(!s.serve(&later, &json!({ "op": "shelf_read" }), now() + 2 * UNDO_MS).0.contains("Yes"));
        let note = json!({ "title": "Shop", "spec": { "kind": "claude", "cwd": "/", "envConfigDir": "/nowhere", "args": ["--resume", "0b0f6c1e-7a52-4d0e-9a51-3f0a8f0e1c11"] } }).to_string();
        assert_eq!(who(&note, std::process::id()).unwrap().session, None, "what it was started with is a guess");
    }

    fn ask(s: &Shelf, who: &By, q: &str) -> (String, bool) {
        s.serve(who, &json!({ "op": "shelf_ask", "kind": "question", "question": q, "options": [{ "label": "Yes" }, "No"], "recommended": "Yes" }), now())
    }

    fn read(s: &Shelf, who: &By, at: u64) -> Value {
        serde_json::from_str(&s.serve(who, &json!({ "op": "shelf_read" }), at).0).unwrap()
    }

    fn yes() -> Answer {
        Answer { choice: Some("Yes".into()), ..Answer::default() }
    }

    fn later() -> u64 {
        now() + UNDO_MS + 1000
    }

    #[test]
    fn a_question_waits_and_its_answer_reaches_who_asked() {
        let (s, a, b) = (Shelf::default(), by(1, "a"), by(2, "b"));
        assert!(ask(&s, &a, "Blue?").0.starts_with("Q1 "));
        assert!(ask(&s, &b, "Red?").0.starts_with("Q2 "), "numbers count for the project");
        assert_eq!(ask(&s, &a, "Blue?"), ("This waits already, as Q1.".into(), true));
        let open = s.serve(&a, &json!({ "op": "shelf_ask", "kind": "open", "question": "Sign in there", "steps": ["Open it", " "] }), now());
        assert!(open.0.starts_with("O1 "), "{open:?}");
        s.answer(1, Answer { comment: " but dark ".into(), ..yes() }).unwrap();
        assert_eq!(read(&s, &a, now())["answers_from_the_person"], json!([]), "the person can still take it back");
        assert_eq!(read(&s, &b, later())["answers_from_the_person"], json!([]), "it is not for this one");
        let got = read(&s, &a, later());
        assert_eq!(got["answers_from_the_person"], json!([{ "id": "Q1", "question": "Blue?", "answer": "Yes", "comment": "but dark" }]));
        assert_eq!(got["still_waiting"], json!([{ "id": "O1", "question": "Sign in there" }]));
        assert_eq!(read(&s, &a, later())["answers_from_the_person"], json!([]), "told once");
        let all: Value = serde_json::from_str(&s.serve(&a, &json!({ "op": "shelf_read", "all": true }), later()).0).unwrap();
        assert_eq!(all["earlier"][0]["id"], "Q1");
    }

    #[test]
    fn an_answer_finds_the_session_when_it_is_opened_again() {
        let (s, a) = (Shelf::default(), by(1, "a"));
        ask(&s, &a, "Blue?");
        s.answer(1, yes()).unwrap();
        let (again, other) = (by(9, "a"), by(8, "c"));
        let here = [("pty-1".to_string(), other), ("pty-2".to_string(), again.clone())];
        assert_eq!(s.waiting(&here, later()).0, [], "its tools are not there yet");
        s.ready(9);
        s.ready(8);
        assert_eq!(s.waiting(&here, now()), (vec![], true), "not before it is settled");
        assert_eq!(s.waiting(&here, later()), (vec![("pty-2".into(), 9)], false));
        assert_eq!(read(&s, &again, later())["answers_from_the_person"][0]["answer"], "Yes");
        assert_eq!(s.waiting(&here, later()).0, []);
        // After /clear it has another id, and is still the one that asked.
        ask(&s, &again, "Red?");
        assert_eq!(read(&s, &by(9, "new"), later())["still_waiting"][0]["id"], "Q2");
        let stranger = By { born: Some(2), ..by(9, "new") };
        assert_eq!(read(&s, &stranger, later())["still_waiting"], json!([]), "the number of a process came back");
    }

    /// `b` was branched from `a`, `c` is another conversation in the same project that even asks the same.
    #[test]
    fn an_answer_goes_to_the_conversation_that_came_from_the_one_that_asked() {
        let dir = std::env::temp_dir().join(format!("tether-inherit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let s = Shelf::default();
        ask(&s, &by(1, "a"), "Blue?");
        let at = s.all()[0].at;
        let row = |t: i64, name: &str, kind: &str| {
            let mut v = json!({ "type": kind, "timestamp": crate::sessions::iso(at.saturating_add_signed(t)), "message": { "content": [{ "type": "tool_use", "name": name, "input": { "kind": "question", "question": " Blue? " } }] } });
            v["forkedFrom"] = json!({ "sessionId": "a" });
            format!("{v}\n")
        };
        let (mine, call) = (dir.join("b"), "mcp__tether__shelf_ask");
        std::fs::write(dir.join("c"), row(-3_600_000, call, "assistant") + &row(-10, "Bash", "assistant") + &row(-10, call, "user") + "{\"shelf_ask\n").unwrap();
        let find = |id: &str| Some(dir.join(id)).filter(|p| p.is_file());
        let unsure = By { session: None, ..by(4, "") };
        let here = [("pty-1".to_string(), by(3, "c")), ("pty-2".to_string(), by(2, "b")), ("pty-3".to_string(), unsure)];
        [2, 3, 4].into_iter().for_each(|p| s.ready(p));
        // It has no answer yet, and waits for whoever has the question when that one looks.
        std::fs::write(&mine, row(-10, call, "assistant")).unwrap();
        for (heir, whose) in [(None, "a"), (Some(&here[0].1), "a"), (Some(&here[1].1), "b")] {
            s.inherit(&here, heir, find);
            assert_eq!(s.all()[0].by.session.as_deref(), Some(whose));
        }
        assert_eq!(read(&s, &by(2, "b"), later())["still_waiting"][0]["question"], "Blue?");
        std::fs::remove_file(&mine).unwrap();
        s.with(|d| ((), { d.all[0].by = by(1, "a"); true }));
        lock(&s.0.looked).clear();
        s.answer(1, yes()).unwrap();
        assert!(s.inherit(&here, None, find), "it has no transcript before its first message");
        assert_eq!(s.waiting(&here, later()).0, []);
        std::fs::write(&mine, row(-10, call, "assistant")).unwrap();
        lock(&s.0.looked).clear();
        // The one that asked is open: it is for that one.
        let both = [here[1].clone(), ("pty-4".to_string(), by(9, "a"))];
        assert!(!s.inherit(&both, None, find));
        assert_eq!(s.all()[0].by.session.as_deref(), Some("a"));
        assert!(!s.inherit(&here, None, find));
        assert_eq!(s.waiting(&here, later()).0, [("pty-2".to_string(), 2)]);
        assert_eq!(read(&s, &by(3, "c"), later())["answers_from_the_person"], json!([]));
        assert_eq!(read(&s, &by(2, "b"), later())["answers_from_the_person"][0]["answer"], "Yes");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_answer_can_be_taken_back_until_it_is_read() {
        let (s, a) = (Shelf::default(), by(1, "a"));
        ask(&s, &a, "Blue?");
        assert!(s.undo(1).is_err());
        s.answer(1, yes()).unwrap();
        assert!(s.answer(1, yes()).is_err(), "answered already");
        s.undo(1).unwrap();
        s.answer(1, Answer { dropped: true, ..Answer::default() }).unwrap();
        assert!(read(&s, &a, later())["answers_from_the_person"][0]["answer"].as_str().unwrap().contains("does not want"));
        assert!(s.undo(1).is_err());
    }

    #[test]
    fn what_is_no_answer_is_refused() {
        let (s, a) = (Shelf::default(), by(1, "a"));
        ask(&s, &a, "Blue?");
        for bad in [Answer::default(), Answer { choice: Some("Maybe".into()), ..Answer::default() }, Answer { comment: " ".into(), ..Answer::default() }] {
            assert!(s.answer(1, bad).is_err());
        }
        assert!(s.answer(7, yes()).is_err());
        assert!(s.serve(&a, &json!({ "op": "shelf_answer", "uid": 1 }), now()).1, "no session answers");
        s.answer(1, Answer { comment: "Green".into(), ..Answer::default() }).unwrap();
        assert_eq!(read(&s, &a, later())["answers_from_the_person"][0]["comment"], "Green");
    }

    #[test]
    fn a_question_that_is_none_is_refused_with_what_to_do() {
        let (s, a) = (Shelf::default(), by(1, "a"));
        let try_it = |v: Value| {
            let mut v = v;
            v["op"] = json!("shelf_ask");
            let (t, wrong) = s.serve(&a, &v, now());
            assert!(wrong, "{t}");
            t
        };
        assert!(try_it(json!({ "kind": "urgent", "question": "x" })).contains("your own question tool"));
        assert!(try_it(json!({ "kind": "question", "question": "x", "options": ["Yes"] })).contains("at least two"));
        assert!(try_it(json!({ "kind": "question", "question": " ", "options": ["Yes", "No"] })).contains("missing"));
        assert!(try_it(json!({ "kind": "question", "question": "x", "options": ["Yes", "Yes"] })).contains("of its own"));
        assert!(try_it(json!({ "kind": "question", "question": "x", "options": ["Yes", "No"], "recommended": "Maybe" })).contains("one of the options"));
        assert!(try_it(json!({ "kind": "open", "question": "é".repeat(LINE + 1) })).contains("most"));
        assert!(s.with(|d| (d.all.is_empty(), false)));
    }

    #[test]
    fn a_session_withdraws_only_its_own() {
        let (s, a, b) = (Shelf::default(), by(1, "a"), by(2, "b"));
        ask(&s, &a, "Blue?");
        let off = |who| s.serve(who, &json!({ "op": "shelf_withdraw", "id": "q1", "why": "found it" }), now());
        assert!(off(&b).1);
        assert_eq!(off(&a), ("Q1 is off the shelf.".into(), false));
        assert!(off(&a).1 && s.answer(1, yes()).is_err());
        assert!(ask(&s, &a, "Blue?").0.starts_with("Q2 "), "a number is used once");
    }

    #[test]
    fn two_sessions_that_ask_the_same_both_hear_the_answer() {
        let (s, a, b) = (Shelf::default(), by(1, "a"), by(2, "b"));
        ask(&s, &a, "Blue?");
        assert!(ask(&s, &b, "Blue?").0.starts_with("Q2 "));
        s.answer(2, yes()).unwrap();
        assert_eq!(read(&s, &b, later())["answers_from_the_person"][0]["id"], "Q2");
    }

    #[test]
    fn a_session_that_moved_on_withdraws_what_it_asked_there() {
        let (s, shop, cafe) = (Shelf::default(), by(1, "a"), By { cwd: "/nowhere/cafe".into(), ..by(1, "a") });
        let off = |who| s.serve(who, &json!({ "op": "shelf_withdraw", "id": "Q1" }), now()).1;
        let left = || s.all().into_iter().filter(Asked::waits).map(|q| q.project).collect::<Vec<_>>();
        assert!(ask(&s, &shop, "Blue?").0.starts_with("Q1 ") && ask(&s, &cafe, "Red?").0.starts_with("Q1 "));
        assert!(!off(&cafe));
        assert_eq!(left(), ["/nowhere/shop"]);
        assert!(!off(&cafe), "the only one that still waits");
        assert!(left().is_empty() && off(&cafe));
    }

    #[test]
    fn a_loop_ends_somewhere() {
        let (s, a) = (Shelf::default(), by(1, "a"));
        for i in 0..MOST {
            assert!(!ask(&s, &a, &format!("{i}?")).1);
        }
        assert!(ask(&s, &a, "more?").1);
        assert!(!ask(&s, &by(2, "b"), "more?").1);
    }

    #[test]
    fn the_shelf_outlives_an_update_and_a_second_tether() {
        let dir = std::env::temp_dir().join(format!("tether-shelf-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("shelf.json");
        let (one, two, a) = (Shelf::default(), Shelf::default(), by(1, "a"));
        one.load(file.clone());
        two.load(file.clone());
        ask(&one, &a, "Blue?");
        two.answer(1, yes()).unwrap();
        assert_eq!(read(&one, &a, later())["answers_from_the_person"][0]["answer"], "Yes");
        // Whoever listens in the first one hears of what the second did, at the next look.
        let heard = Arc::new(Mutex::new(0));
        let h = Arc::clone(&heard);
        one.on_change(move || *lock(&h) += 1);
        two.undo(1).unwrap_err();
        ask(&two, &a, "Red?");
        one.all();
        one.all();
        assert_eq!(*lock(&heard), 1);
        // Both write at once, and nothing of either is lost.
        std::thread::scope(|t| {
            for (s, n) in [(&one, 3), (&two, 4)] {
                t.spawn(move || (0..20).for_each(|i| assert!(!ask(s, &by(n, &n.to_string()), &format!("{n} {i}?")).1)));
            }
        });
        let all = one.all();
        let numbers: BTreeSet<_> = all.iter().map(|q| q.uid).collect();
        assert_eq!((all.len(), numbers.len()), (42, 42));
        std::fs::write(&file, "{").unwrap();
        let broken = Shelf::default();
        broken.load(file.clone());
        broken.with(|_| ((), false));
        assert!(lock(&broken.0.problem).as_ref().unwrap().contains("damaged"));
        assert_eq!(std::fs::read_to_string(dir.join("shelf.damaged")).unwrap(), "{");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_worktree_belongs_to_its_project() {
        let home = std::env::temp_dir().join(format!("tether-shelf-p-{}", std::process::id()));
        let at = |p: &str| home.join(p).to_string_lossy().replace('\\', "/");
        std::fs::create_dir_all(home.join("shop/.git/worktrees/x")).unwrap();
        std::fs::create_dir_all(home.join("shop/src/a")).unwrap();
        std::fs::create_dir_all(home.join("shop-x")).unwrap();
        std::fs::create_dir_all(home.join("plain/a")).unwrap();
        std::fs::write(home.join("shop-x/.git"), format!("gitdir: {}\n", at("shop/.git/worktrees/x"))).unwrap();
        let h = at("").trim_end_matches('/').to_string();
        assert_eq!(project_of(&at("shop/src/a/"), &h), at("shop"));
        assert_eq!(project_of(&at("shop-x"), &h), at("shop"));
        assert_eq!(project_of(&at("plain/a"), &h), at("plain/a"));
        std::fs::write(home.join("shop-x/.git"), "gitdir: ../shop/.git/worktrees/x\n").unwrap();
        assert_eq!(crate::os::canonical(project_of(&at("shop-x"), &h)).unwrap(), crate::os::canonical(at("shop")).unwrap());
        assert_eq!(project_of(&h, &h), h);
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn the_rules_fit_where_claude_reads_them() {
        // Claude reads the first 2 KB of what a server says of itself.
        assert!(RULES.len() < 1900, "{}", RULES.len());
        assert!(RULES.contains("Shall I") && RULES.contains("AskUserQuestion"), "a go-ahead stops");
    }

    #[test]
    fn a_question_that_stopped_a_session_is_kept_with_its_answer() {
        let shelf = Shelf::default();
        let by = || By::of("s", "/w/shop");
        let choices = || vec![Choice { label: "Yes".into(), what: String::new() }];
        shelf.stopped(by(), vec![("Release?".into(), choices())], Some(vec!["Yes".into()]), 5);
        shelf.stopped(by(), vec![("A?".into(), choices()), ("B?".into(), choices())], Some(vec!["Yes".into(), "mine".into()]), 6);
        shelf.stopped(by(), vec![("Merge?".into(), choices())], None, 7);
        let all = shelf.all();
        assert!(all.iter().all(|q| !q.waits() && !q.news(u64::MAX)), "nobody is told again, and nothing waits");
        let is: Vec<_> = all.iter().map(|q| (q.id.as_str(), q.ask.as_str(), q.ended())).collect();
        assert_eq!(is, [("S1", "Release?", "Yes".into()), ("S2", "A?\nB?", "Yes; mine".into()), ("S3", "Merge?", IN_ITS_TAB.to_string())]);
    }
}
