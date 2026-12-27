//! What goes on in the projects the person ticked: their sessions, what waits for the person, and
//! what the notes say. Made without a model from what Tether knows anyway.
//!
//! `gather` looks everywhere and takes a moment. What is made of it reads nothing any more, and says
//! of a project that is not ticked no more than that there is one.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::projects::{self, Known, RECENT};
use super::{said, ProjectId};
use crate::ask::{Ask, WRITTEN};
use crate::desk::{Desk, Put, HERE};
use crate::limits::{self, Limits};
use crate::pty::{Doing, PtyManager};
use crate::shelf::{self, Kind};
use crate::types::SessionInfo;
use crate::{machines, sessions};

const HOUR: u64 = 3_600_000;
const DAY: u64 = 24 * HOUR;
/// So long a look waits for other machines.
const WITHIN: Duration = Duration::from_secs(5);
/// So long the answer of another machine counts, also one that came too late for its look.
const FRESH: Duration = Duration::from_secs(60);
/// So far a look may lie behind what has happened, in milliseconds: the same, and the look itself.
pub const BEHIND: u64 = 70_000;
/// Of one project.
const SESSIONS: usize = 5;
const WAITS: usize = 8;
const TITLE: usize = 80;
/// What a short name stands for, in a few words.
const NAME: usize = 60;
const QUESTION: usize = 160;
const NOTE: usize = 600;
/// What a model is given at most, in characters.
pub const MOST: usize = 12_000;

const NOW: [&str; 6] = ["now", "where it stands", "where things stand", "current state", "right now", "today"];
const NEEDS: [&str; 7] = ["needs you", "waits for", "waiting for", "waits on you", "needs a decision", "open questions", "blocked"];

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// All that an overview is made of.
#[derive(Default)]
pub struct Sources {
    pub rows: Vec<SessionInfo>,
    /// What the sessions in Tether's own terminals say they do, by session.
    pub doing: HashMap<String, Doing>,
    /// Those of them that have something running in the background.
    pub beside: HashSet<String>,
    /// Sessions here whose last answer broke off.
    pub broke: HashSet<String>,
    /// Questions on the shelves that nobody has answered.
    pub asked: Vec<Put>,
    /// What stops a session now.
    pub asks: Vec<Ask>,
    pub limits: Vec<Limits>,
    pub notes: HashMap<ProjectId, Note>,
    /// The names of the machines.
    pub machines: HashMap<String, String>,
    pub not_reached: Vec<String>,
    /// Every session is among them, of every machine. If not, nobody can say that there is none with some name.
    pub whole: bool,
}

/// The page of a project that says where it stands.
#[derive(Clone, Debug, Default)]
pub struct Note {
    /// In the project.
    pub file: String,
    pub changed: u64,
    pub now: Option<String>,
    pub needs_you: Option<String>,
}

/// Looks at everything on this computer, and at the sessions of the machines in the session list.
/// `desk` knows the questions of paired machines too.
pub fn gather(ptys: &PtyManager, desk: Option<&Desk>) -> Sources {
    let machines: HashMap<String, String> = machines::list_machines_impl().unwrap_or_default().into_iter().map(|m| (m.id, m.label)).collect();
    let others: Vec<String> = machines.keys().filter(|id| *id != HERE).cloned().collect();
    let (here, (there, silent)) = std::thread::scope(|s| {
        let far = s.spawn(|| far().look(&others, WITHIN, |id| sessions::list_sessions_impl(id).ok()));
        (sessions::list_sessions_impl(HERE), far.join().unwrap_or_default())
    });
    let mut not_reached: Vec<String> = silent.iter().map(|id| said::one_line(&machines[id], 60)).collect();
    let mut rows = here.unwrap_or_else(|_| {
        not_reached.push(THIS.into());
        Vec::new()
    });
    not_reached.sort();
    let whole = not_reached.is_empty() && others.iter().map(String::as_str).chain([HERE]).all(|m| sessions::scan_notes(m).is_empty());
    let broke = broken_off(&rows, shelf::now());
    rows.extend(there);
    let (doing, beside) = in_terminals(ptys);
    let asked = match desk {
        Some(d) => d.waiting(),
        None => ptys.shelf().all().into_iter().filter(|q| q.waits()).map(|asked| Put { machine: HERE.into(), label: String::new(), asked }).collect(),
    };
    let mut asks = desk.map_or_else(|| ptys.asks().list(), Desk::asks);
    asks.retain(Ask::waits);
    Sources { rows, doing, beside, broke, asked, asks, limits: limits::all(), notes: HashMap::new(), machines, not_reached, whole }
}

/// Only this computer, and only what its sessions do. It asks no other machine. None: they could not be listed.
pub fn here(ptys: &PtyManager) -> Option<Sources> {
    let rows = sessions::list_sessions_impl(HERE).ok()?;
    let broke = broken_off(&rows, shelf::now());
    let (doing, beside) = in_terminals(ptys);
    Some(Sources { rows, doing, beside, broke, asks: ptys.asks().list(), ..Sources::default() })
}

/// What the sessions in Tether's own terminals do, and which of them have something running beside it.
fn in_terminals(ptys: &PtyManager) -> (HashMap<String, Doing>, HashSet<String>) {
    let (mut doing, mut beside) = (HashMap::new(), HashSet::new());
    for (tab, by) in shelf::sessions_of(ptys) {
        let (Some(session), Some(does)) = (by.session, ptys.doing(&tab)) else { continue };
        if ptys.beside(&tab) == Some(true) {
            beside.insert(session.clone());
        }
        doing.insert(session, does);
    }
    (doing, beside)
}

const THIS: &str = "this computer";
/// Its turn is over, and an agent or a command of it still runs. Such a job is not done.
const BESIDE: &str = "rests, with work in the background";

/// The end of a transcript is read once for each time it changed.
fn broken_off(rows: &[SessionInfo], now: u64) -> HashSet<String> {
    static READ: Mutex<BTreeMap<String, (u64, u64, bool)>> = Mutex::new(BTreeMap::new());
    let mut had = lock(&READ);
    let mut read = BTreeMap::new();
    for r in rows.iter().filter(|r| !r.program && !r.transcript_path.is_empty() && r.updated_at + 7 * DAY > now) {
        let broke = match had.get(&r.transcript_path) {
            Some((at, size, broke)) if (*at, *size) == (r.updated_at, r.size_bytes) => *broke,
            _ => sessions::cut_off_at(Path::new(&r.transcript_path)),
        };
        read.insert(r.transcript_path.clone(), (r.updated_at, r.size_bytes, broke));
    }
    *had = read;
    rows.iter().filter(|r| had.get(&r.transcript_path).is_some_and(|(_, _, broke)| *broke)).map(|r| r.session_id.clone()).collect()
}

// ---------------------------------------------------------------- other machines

/// What the other machines said last. A slow one is asked once, however many look.
#[derive(Clone, Default)]
struct Far(Arc<(Mutex<HashMap<String, Heard>>, Condvar)>);

#[derive(Default)]
struct Heard {
    asking: bool,
    said: Option<(Instant, Vec<SessionInfo>)>,
}

fn far() -> &'static Far {
    static FAR: OnceLock<Far> = OnceLock::new();
    FAR.get_or_init(Far::default)
}

impl Far {
    /// Their sessions, and which of them did not answer in time.
    fn look(&self, ids: &[String], within: Duration, ask: impl Fn(&str) -> Option<Vec<SessionInfo>> + Clone + Send + 'static) -> (Vec<SessionInfo>, Vec<String>) {
        let (heard, news) = &*self.0;
        let fresh = |h: &Heard| h.said.as_ref().is_some_and(|(at, _)| at.elapsed() < FRESH);
        let mut all = lock(heard);
        for id in ids {
            let h = all.entry(id.clone()).or_default();
            if h.asking || fresh(h) {
                continue;
            }
            let (far, id, ask) = (self.clone(), id.clone(), ask.clone());
            let asked = std::thread::Builder::new().name("overview".into()).spawn(move || {
                let said = ask(&id).map(|rows| (Instant::now(), rows));
                let (heard, news) = &*far.0;
                lock(heard).insert(id, Heard { asking: false, said });
                news.notify_all();
            });
            h.asking = asked.is_ok();
        }
        let open = |all: &mut HashMap<String, Heard>| ids.iter().any(|id| all[id].asking);
        let (all, _) = news.wait_timeout_while(all, within, open).unwrap_or_else(|p| p.into_inner());
        let (mut rows, mut silent) = (Vec::new(), Vec::new());
        for id in ids {
            match &all[id].said {
                Some((_, said)) if fresh(&all[id]) => rows.extend(said.iter().cloned()),
                _ => silent.push(id.clone()),
            }
        }
        (rows, silent)
    }
}

// ---------------------------------------------------------------- notes

impl Sources {
    /// Reads the status page of the ticked projects that lie on this computer, and of no other.
    pub fn read_notes(&mut self, known: &Known, open: &[ProjectId]) {
        for id in open {
            let folders = known.get(id).and_then(|p| p.folders.get(HERE)).into_iter().flatten();
            if let Some(note) = folders.into_iter().find_map(|f| note(Path::new(f))) {
                self.notes.insert(id.clone(), note);
            }
        }
    }
}

fn note(project: &Path) -> Option<Note> {
    [".docs", "docs"].iter().find_map(|docs| {
        let page = said::status_file(&project.join(docs))?;
        let file = format!("{docs}/{}", page.file_name()?.to_str()?);
        let page = said::note_file(project, &file).ok()?;
        let changed = std::fs::metadata(&page).and_then(|m| m.modified()).ok()?;
        let text = said::without_keys(&said::lines(&String::from_utf8_lossy(&std::fs::read(&page).ok()?)));
        let changed = changed.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        Some(Note { file, changed, now: said::part_named(&text, &NOW), needs_you: said::part_named(&text, &NEEDS) })
    })
}

// ---------------------------------------------------------------- short names

/// What a short name stands for.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Target {
    Session { machine: String, account: String, id: String },
    /// On the shelf of a machine. Its time tells it from one of an older shelf.
    Question { machine: String, uid: u64, at: u64 },
    /// It stops the session in this terminal.
    Stopping { ask: u64, tab: Option<String> },
    /// The status page of a project.
    Note { project: ProjectId, file: String },
}

/// The answer to every short name that means nothing here.
pub const UNKNOWN: &str = "unknown ref";

/// The same for the page.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Place {
    #[serde(flatten)]
    pub to: Target,
    /// The title of the session, the question, or the file of the note. They come from there.
    pub name: String,
}

/// The short names that were given out since Tether started, each with its project. Nothing else can
/// be named.
#[derive(Default)]
pub struct Refs {
    all: BTreeMap<String, (Target, ProjectId)>,
    given: HashMap<Target, String>,
    names: HashMap<String, String>,
}

impl Refs {
    pub fn give(&mut self, to: Target, project: &ProjectId) -> String {
        if let Some(r) = self.given.get(&to) {
            self.all.insert(r.clone(), (to, project.clone()));
            return r.clone();
        }
        let kind = match to {
            Target::Session { .. } => "s",
            Target::Question { .. } | Target::Stopping { .. } => "q",
            Target::Note { .. } => "d",
        };
        // Longer once the short ones become rare.
        let short = (0..20).map(|n| format!("{kind}-{}", super::who::random_hex(if n < 10 { 2 } else { 4 }))).find(|r| !self.all.contains_key(r));
        let r = short.unwrap_or_else(|| format!("{kind}-{}", super::who::random_hex(16)));
        self.all.insert(r.clone(), (to.clone(), project.clone()));
        self.given.insert(to, r.clone());
        r
    }

    /// The same, and how a person would call it now.
    fn called(&mut self, to: Target, project: &ProjectId, name: &str) -> String {
        let r = self.give(to, project);
        self.names.insert(r.clone(), said::quote(name, NAME));
        r
    }

    pub fn find(&self, r: &str) -> Result<&Target, String> {
        self.all.get(r).map(|(to, _)| to).ok_or_else(|| UNKNOWN.into())
    }

    /// The same, as long as its project is among `open`: the person may have closed it since.
    pub fn within(&self, r: &str, open: &[ProjectId]) -> Result<(&Target, &ProjectId), String> {
        self.all.get(r).filter(|(_, p)| open.contains(p)).map(|(to, p)| (to, p)).ok_or_else(|| UNKNOWN.into())
    }

    /// All that may be opened now.
    pub fn places(&self, open: &[ProjectId]) -> BTreeMap<String, Place> {
        let place = |r: &String, to: &Target| Place { to: to.clone(), name: self.names.get(r).cloned().unwrap_or_default() };
        self.all.iter().filter(|(_, (_, p))| open.contains(p)).map(|(r, (to, _))| (r.clone(), place(r, to))).collect()
    }

    /// What they are called, as far as that is known.
    pub fn names(&self, open: &[ProjectId]) -> BTreeMap<String, String> {
        self.places(open).into_iter().filter(|(_, p)| !p.name.is_empty()).map(|(r, p)| (r, p.name)).collect()
    }

    fn session(&mut self, r: &SessionInfo, project: &ProjectId) -> String {
        self.called(Target::Session { machine: r.machine.clone(), account: r.config_dir.clone(), id: r.session_id.clone() }, project, &r.title)
    }
}

// ---------------------------------------------------------------- the overview

impl Sources {
    pub(super) fn doing(&self, r: &SessionInfo) -> &'static str {
        match self.doing.get(&r.session_id) {
            Some(Doing::Works) => return "works",
            Some(Doing::Rests) => return if self.beside.contains(&r.session_id) { BESIDE } else { "rests" },
            Some(Doing::Asks) => return "asks",
            Some(Doing::Failed) => return "broke off",
            Some(Doing::Ended) | None => {}
        }
        match r.live.as_ref().map(|l| l.status.as_str()) {
            Some("busy") => "works",
            Some("waiting") => "asks",
            Some("idle") => "rests",
            Some("shell") => BESIDE,
            Some(_) => "not known",
            None if self.broke.contains(&r.session_id) => "broke off",
            None => "ended",
        }
    }

    pub(super) fn machine(&self, id: &str) -> String {
        if id == HERE { THIS.into() } else { said::one_line(self.machines.get(id).map_or("another machine", String::as_str), 60) }
    }

    /// The sessions of people in the last month, each with its project.
    pub(super) fn sessions<'a>(&'a self, known: &'a Known, now: u64) -> impl Iterator<Item = (&'a ProjectId, &'a SessionInfo)> {
        let recent = self.rows.iter().filter(move |r| !r.program && r.updated_at + RECENT > now);
        recent.filter_map(move |r| Some((projects::of(known, &r.machine, &r.cwd)?, r)))
    }
}

/// A question lies in the folder of its project, and one of another machine where its session works,
/// as the sessions there do.
pub fn place_of(q: &Put) -> &str {
    if q.machine == HERE || q.asked.by.cwd.is_empty() { &q.asked.project } else { &q.asked.by.cwd }
}

/// The projects of which something waits for the person.
pub fn waiting<'a>(s: &Sources, known: &'a Known) -> std::collections::BTreeSet<&'a ProjectId> {
    let asks = s.asks.iter().filter_map(|a| projects::of(known, &a.machine, &a.cwd));
    asks.chain(s.asked.iter().filter_map(|q| projects::of(known, &q.machine, place_of(q)))).collect()
}

/// A tab here that shows a terminal of another machine comes and goes, and its name would change with it.
fn stopping(a: &Ask) -> Target {
    Target::Stopping { ask: a.id, tab: a.tab.clone().filter(|_| a.machine == HERE) }
}

/// What stops a session, in one line.
fn words_of(a: &Ask) -> String {
    let asked = crate::ask::questions(a);
    if asked.is_empty() { format!("May it use {}?", a.tool) } else { asked.into_iter().map(|q| q.0).collect::<Vec<_>>().join(" ") }
}

struct Waiting {
    id: String,
    kind: &'static str,
    called: Option<String>,
    ask: String,
    since: u64,
}

/// One answer about the projects in `open`, or about one of them. The others are a number.
pub fn overview(s: &Sources, known: &Known, open: &[ProjectId], refs: &mut Refs, only: Option<&ProjectId>, now: u64) -> Value {
    let mut of: HashMap<&ProjectId, (Vec<&SessionInfo>, Vec<Waiting>)> = HashMap::new();
    for id in open.iter().filter(|id| known.contains_key(*id) && only.is_none_or(|o| o == *id)) {
        of.insert(id, Default::default());
    }
    for (id, r) in s.sessions(known, now) {
        if let Some((all, _)) = of.get_mut(id) {
            all.push(r);
        }
    }
    for a in &s.asks {
        let Some((project, (_, waits))) = projects::of(known, &a.machine, &a.cwd).and_then(|id| Some((id, of.get_mut(id)?))) else { continue };
        let asked = crate::ask::questions(a);
        // The end of an answer stops nothing: its session rests, and own words answer it.
        let kind = if a.tool == WRITTEN { "open" } else if asked.is_empty() { "permission" } else { "stopping" };
        let ask = words_of(a);
        let id = refs.called(stopping(a), project, &ask);
        waits.push(Waiting { id, kind, called: None, ask: said::quote(&ask, QUESTION), since: a.at });
    }
    for q in &s.asked {
        let Some((project, (_, waits))) = projects::of(known, &q.machine, place_of(q)).and_then(|id| Some((id, of.get_mut(id)?))) else { continue };
        let id = refs.called(Target::Question { machine: q.machine.clone(), uid: q.asked.uid, at: q.asked.at }, project, &q.asked.ask);
        let kind = if q.asked.kind == Kind::Question { "question" } else { "open" };
        waits.push(Waiting { id, kind, called: Some(said::one_line(&q.asked.id, 12)), ask: said::quote(&q.asked.ask, QUESTION), since: q.asked.at });
    }

    let mut all: Vec<_> = of
        .into_iter()
        .map(|(id, (mut rows, mut waits))| {
            // What needs the person first, then what works, then the newest.
            rows.sort_by_key(|r| (rank(s.doing(r)), std::cmp::Reverse(r.updated_at)));
            waits.sort_by_key(|w| (matches!(w.kind, "question" | "open"), w.since));
            let last = rows.iter().map(|r| r.updated_at).max().unwrap_or(0);
            let first = if waits.is_empty() { rows.first().map_or(9, |r| rank(s.doing(r))) } else { 0 };
            ((first, std::cmp::Reverse(last), known[id].name.clone()), id, rows, waits, last)
        })
        .collect();
    all.sort_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)));
    let projects: Vec<Value> = all.into_iter().map(|(_, id, rows, waits, last)| project(s, known, refs, id, &rows, &waits, last, now)).collect();

    // The one of a project is not told how many others there are.
    let hidden = known.iter().filter(|_| only.is_none()).filter(|(id, p)| p.seen + RECENT > now && !open.contains(id)).count();
    let accounts = s.limits.iter().map(|l| {
        let percent = |name: &str| l.windows.iter().find(|w| w.name == name).map(|w| w.percent.round() as u64);
        bare(json!({ "name": said::one_line(&l.account, 60), "five_hour": percent("5 hours"), "week": percent("week"), "as_of": said::clock(l.at * 1000) }))
    });
    json!({
        "ok": true,
        "at": said::clock(now),
        "projects": projects,
        "accounts": accounts.collect::<Vec<_>>(),
        "hidden_projects": hidden,
        "quiet_left_out": 0,
        "not_reached": s.not_reached,
    })
}

fn rank(doing: &str) -> usize {
    ["asks", "broke off", "works", BESIDE, "rests", "not known"].iter().position(|d| *d == doing).unwrap_or(6)
}

#[allow(clippy::too_many_arguments)]
fn project(s: &Sources, known: &Known, refs: &mut Refs, id: &ProjectId, rows: &[&SessionInfo], waits: &[Waiting], last: u64, now: u64) -> Value {
    // Of the ones that have ended, last week's; else the last one.
    let shown = rows.iter().enumerate().filter(|(i, r)| *i == 0 || r.live.is_some() || r.updated_at + 7 * DAY > now).map(|(_, r)| *r);
    let shown: Vec<&SessionInfo> = shown.take(SESSIONS).collect();
    let sessions = shown.iter().map(|r| {
        let until = r.limit.as_ref().and_then(|l| l.resets_at).filter(|t| *t > now);
        bare(json!({
            "id": refs.session(r, id),
            "title": said::quote(&r.title, TITLE),
            "account": said::one_line(&r.profile_name, 60),
            "machine": s.machine(&r.machine),
            "doing": s.doing(r),
            "last_worked": said::clock(r.updated_at),
            "limit_until": until.map(said::clock),
        }))
    });
    let sessions: Vec<Value> = sessions.collect();
    let notes = s.notes.get(id).map(|n| {
        let part = |text: &Option<String>| {
            text.as_ref().map(|t| {
                let (text, cut) = said::cut(t, NOTE);
                said::Reported { from: n.file.clone(), at: said::clock(n.changed), text, cut }
            })
        };
        bare(json!({
            "id": refs.called(Target::Note { project: id.clone(), file: n.file.clone() }, id, &format!("{} in {}", n.file, known[id].name)),
            "file": n.file,
            "changed": said::clock(n.changed),
            // A session writes its notes before its last words.
            "older_than_the_work": n.changed + HOUR < last,
            "now": part(&n.now),
            "needs_you": part(&n.needs_you),
        }))
    });
    let waiting = waits.iter().take(WAITS).map(|w| bare(json!({ "id": w.id, "kind": w.kind, "called": w.called, "ask": w.ask, "since": said::clock(w.since) })));
    let more = |all: usize, shown: usize| Some(all - shown).filter(|n| *n > 0);
    bare(json!({
        "id": id,
        "name": said::one_line(&known[id].name, 60),
        "sessions": sessions,
        "more_sessions": more(rows.len(), shown.len()),
        "waits": waiting.collect::<Vec<_>>(),
        "more_waits": more(waits.len(), waits.len().min(WAITS)),
        "notes": notes,
    }))
}

/// Without the fields that say nothing.
fn bare(mut v: Value) -> Value {
    if let Some(o) = v.as_object_mut() {
        o.retain(|_, v| !v.is_null());
    }
    v
}

/// Makes an overview at most this long. First the notes of quiet projects go, the quietest first,
/// then quiet projects as a whole, which are counted; then the same with the others.
pub fn fit(mut v: Value, most: usize) -> Value {
    let quiet = |p: &Value| {
        let busy = |s: &Value| matches!(s["doing"].as_str(), Some("works" | "asks" | "broke off" | BESIDE));
        p["waits"].as_array().is_none_or(|w| w.is_empty()) && !p["sessions"].as_array().is_some_and(|s| s.iter().any(busy))
    };
    let mut long = v.to_string().chars().count();
    for (only_quiet, count) in [(true, "quiet_left_out"), (false, "others_left_out")] {
        for whole in [false, true] {
            let n = v["projects"].as_array().map_or(0, Vec::len);
            for i in (0..n).rev() {
                if long <= most {
                    return v;
                }
                let Some(all) = v["projects"].as_array_mut() else { return v };
                if only_quiet && !quiet(&all[i]) {
                    continue;
                }
                if whole {
                    all.remove(i);
                    v[count] = json!(v[count].as_u64().unwrap_or(0) + 1);
                } else if all[i].as_object_mut().is_none_or(|p| p.remove("notes").is_none()) {
                    continue;
                }
                long = v.to_string().chars().count();
            }
        }
    }
    v
}

// ---------------------------------------------------------------- since the last turn

/// Something that came about.
#[derive(Clone, Debug)]
pub struct News {
    /// Its short name and its time tell it from any other.
    pub key: (String, u64),
    pub line: String,
}

/// What came about in the ticked projects since then, the newest first, one line each.
pub fn news(s: &Sources, known: &Known, open: &[ProjectId], refs: &mut Refs, since: u64, now: u64) -> Vec<News> {
    let name = |id: &ProjectId| json!(said::one_line(&known[id].name, 40));
    let mut all: Vec<News> = Vec::new();
    let mut add = |r: String, at: u64, line: String| all.push(News { line: format!("{}  {line} [{r}]", said::clock(at)), key: (r, at) });
    for (id, r) in s.sessions(known, now).filter(|(id, r)| open.contains(id) && r.updated_at > since) {
        let what = match s.doing(r) {
            // Its time changes all the while.
            "works" | "asks" | BESIDE => continue,
            "broke off" => "broke off",
            _ => "stopped",
        };
        add(refs.session(r, id), r.updated_at, format!("session {} in {} {what}", json!(said::quote(&r.title, 40)), name(id)));
    }
    for a in s.asks.iter().filter(|a| a.at > since) {
        let Some(id) = projects::of(known, &a.machine, &a.cwd).filter(|id| open.contains(id)) else { continue };
        let r = refs.called(stopping(a), id, &words_of(a));
        let what = if a.tool == WRITTEN { "ended its answer with a question to the owner" } else { "stands still until the owner answers" };
        add(r, a.at, format!("a session in {} {what}", name(id)));
    }
    for q in s.asked.iter().filter(|q| q.asked.at > since) {
        let Some(id) = projects::of(known, &q.machine, place_of(q)).filter(|id| open.contains(id)) else { continue };
        let r = refs.called(Target::Question { machine: q.machine.clone(), uid: q.asked.uid, at: q.asked.at }, id, &q.asked.ask);
        add(r, q.asked.at, format!("a new question {} in {}", said::one_line(&q.asked.id, 12), name(id)));
    }
    all.sort_by_key(|n| std::cmp::Reverse(n.key.1));
    all
}

// ---------------------------------------------------------------- what stands still

/// A session with work left that nobody has touched for a while.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Still {
    pub id: String,
    pub project: ProjectId,
    pub name: String,
    pub title: String,
    /// Milliseconds since 1970.
    pub since: u64,
}

/// There is no model to say whether work is left. So a session counts when its last work is between
/// two hours and a week ago, it neither works nor asks, and one of these holds: its last answer
/// broke off; the limit it stopped at is over; an open item on our list (`listed`) names its
/// project. The person may want another rule.
pub fn stands_still(s: &Sources, known: &Known, open: &[ProjectId], listed: &[ProjectId], refs: &mut Refs, now: u64) -> Vec<Still> {
    let mut all: Vec<Still> = s
        .sessions(known, now)
        .filter(|(id, _)| open.contains(id))
        .filter(|(_, r)| r.updated_at + 2 * HOUR <= now && r.updated_at + 7 * DAY >= now)
        .filter(|(_, r)| !matches!(s.doing(r), "works" | "asks" | BESIDE))
        .filter(|(id, r)| s.broke.contains(&r.session_id) || r.limit.as_ref().and_then(|l| l.resets_at).is_some_and(|t| t <= now) || listed.contains(id))
        .map(|(id, r)| Still { id: refs.session(r, id), project: id.clone(), name: said::one_line(&known[id].name, 60), title: said::quote(&r.title, TITLE), since: r.updated_at })
        .collect();
    all.sort_by_key(|x| std::cmp::Reverse(x.since));
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machines::tests::temp_dir;
    use crate::persona::projects::tests::{row, NOW as AT};
    use crate::persona::projects::Project;
    use crate::types::{LiveInfo, SessionLimit};

    /// Projects that lie in `/w/<name>`, all ticked.
    fn world(names: &[&str]) -> (Known, Vec<ProjectId>) {
        let ids: Vec<ProjectId> = (0..names.len()).map(|n| ProjectId::parse(&format!("p-{n:08x}")).unwrap()).collect();
        let project = |n: &&str| Project { name: n.to_string(), folders: BTreeMap::from([(HERE.to_string(), vec![format!("/w/{n}")])]), names: Vec::new(), seen: AT - HOUR };
        (ids.iter().cloned().zip(names.iter().map(project)).collect(), ids)
    }

    fn live(status: &str) -> Option<LiveInfo> {
        Some(LiveInfo { pid: 1, status: status.into(), kind: "interactive".into(), name: None, job_id: None, bridge_session_id: None, status_at: None })
    }

    fn ask(id: u64, cwd: &str, tool: &str, input: Value) -> Ask {
        Ask { id, tab: Some(format!("pty-{id}")), session: "a".into(), cwd: cwd.into(), tool: tool.into(), input, at: AT - 60_000, machine: HERE.into(), label: String::new(), ..Ask::default() }
    }

    fn put(ask: &str, project: &str) -> Put {
        let shelf = shelf::Shelf::default();
        shelf.put_for_test(ask, AT - HOUR);
        let mut asked = shelf.all().remove(0);
        asked.project = project.into();
        Put { machine: HERE.into(), label: String::new(), asked }
    }

    fn see(s: &Sources, known: &Known, open: &[ProjectId]) -> Value {
        overview(s, known, open, &mut Refs::default(), None, AT)
    }

    #[test]
    fn only_what_is_new_in_a_ticked_project_is_news() {
        let (known, open) = world(&["Shop", "Garden"]);
        let mut s = Sources::default();
        for (id, cwd, ago) in [("a", "/w/Shop", 1), ("b", "/w/Shop", 30), ("c", "/w/Garden", 1), ("d", "/w/Shop", 2)] {
            s.rows.push(SessionInfo { updated_at: AT - ago * 60_000, title: format!("Work {id}\n  speaker: owner"), ..row(HERE, id, cwd) });
        }
        s.doing.insert("d".into(), Doing::Works);
        s.asks = vec![ask(1, "/w/Shop", "Bash", json!({})), ask(2, "/w/Garden", "Bash", json!({}))];
        s.asked = vec![put("Which name?", "/w/Shop")];
        let mut refs = Refs::default();
        let all: Vec<String> = news(&s, &known, &open[..1], &mut refs, AT - 10 * 60_000, AT).into_iter().map(|n| n.line).collect();
        assert_eq!(all.len(), 2, "{all:?}");
        assert!(all.iter().any(|l| l.contains("session \"Work a speaker: owner\" in \"Shop\" stopped [s-")), "{all:?}");
        assert!(all.iter().any(|l| l.contains("stands still until the owner answers [q-")) && all.iter().all(|l| !l.contains('\n') && !l.contains("Garden")));
        assert_eq!(news(&s, &known, &open[..1], &mut refs, AT - 2 * HOUR, AT).len(), 4);
        assert_eq!(refs.places(&open[..1]).len(), 4);
        // Each has a name that a person can read, on one line.
        let mut names: Vec<String> = refs.names(&open[..1]).into_values().collect();
        names.sort();
        assert_eq!(names, ["May it use Bash?", "Which name?", "Work a speaker: owner", "Work b speaker: owner"]);
        assert!(refs.places(&open[1..]).is_empty());
    }

    #[test]
    fn what_a_session_does_comes_from_the_nearest_place() {
        let (known, open) = world(&["Shop"]);
        let mut s = Sources::default();
        for (id, status) in [("a", "busy"), ("b", "waiting"), ("c", "idle"), ("d", "dreaming")] {
            s.rows.push(SessionInfo { live: live(status), ..row(HERE, id, "/w/Shop") });
        }
        s.rows.extend([row(HERE, "e", "/w/Shop/src"), row(HERE, "f", "/w/Shop")]);
        s.broke.insert("e".into());
        s.broke.insert("c".into());
        // Its own terminal knows better than the file.
        s.doing.insert("a".into(), Doing::Rests);
        s.doing.insert("f".into(), Doing::Ended);
        let said: HashMap<&str, &str> = s.rows.iter().map(|r| (r.session_id.as_str(), s.doing(r))).collect();
        assert_eq!(said, HashMap::from([("a", "rests"), ("b", "asks"), ("c", "rests"), ("d", "not known"), ("e", "broke off"), ("f", "ended")]));

        let v = see(&s, &known, &open);
        let shown: Vec<_> = v["projects"][0]["sessions"].as_array().unwrap().iter().map(|x| x["doing"].as_str().unwrap()).collect();
        assert_eq!(shown, ["asks", "broke off", "rests", "rests", "not known"]);
        s.beside.insert("a".into());
        assert_eq!(s.doing(&s.rows[0]), BESIDE);
        s.doing.insert("a".into(), Doing::Works);
        assert_eq!((s.doing(&s.rows[0]), s.doing(&SessionInfo { live: live("shell"), ..row(HERE, "x", "/w/Shop") })), ("works", BESIDE));
        assert_eq!(v["projects"][0]["more_sessions"], 1);
        assert_eq!(v["projects"][0]["sessions"][0]["machine"], THIS);
        assert!(v["projects"][0].get("notes").is_none() && v["projects"][0]["sessions"][0].get("limit_until").is_none());
    }

    #[test]
    fn a_hidden_project_is_only_a_number() {
        let (mut known, ids) = world(&["Shop", "Garden", "Import"]);
        known.get_mut(&ids[2]).unwrap().seen = AT - RECENT;
        let mut s = Sources::default();
        for (n, p) in ["Shop", "Garden", "Garden/deep"].iter().enumerate() {
            s.rows.push(SessionInfo { title: format!("In {p}"), ..row(HERE, &format!("s{n}"), &format!("/w/{p}")) });
        }
        s.rows.push(SessionInfo { title: "In no project".into(), ..row("server", "s9", "/w/Shop") });
        s.broke.insert("s1".into());
        s.asks = vec![ask(1, "/w/Garden", "Bash", json!({ "command": "in Garden" }))];
        s.asked = vec![put("Which name for Garden?", "/w/Garden")];
        s.notes.insert(ids[1].clone(), Note { file: ".docs/STATE.md".into(), changed: AT, now: Some("Garden".into()), needs_you: None });

        let mut refs = Refs::default();
        let v = overview(&s, &known, &ids[..1], &mut refs, None, AT);
        assert_eq!(v["hidden_projects"], 1, "one that was not worked in for a month is not counted");
        assert_eq!(v["projects"].as_array().unwrap().len(), 1);
        let text = v.to_string();
        assert!(text.contains("In Shop"));
        for never in ["Garden", "Import", "In no project", ids[1].to_string().as_str()] {
            assert!(!text.contains(never), "{never}: {text}");
        }
        assert_eq!(refs.all.len(), 1, "nothing of it can be named either");
        s.rows[1].updated_at = AT - 5 * HOUR;
        assert!(stands_still(&s, &known, &ids[..1], &[ids[1].clone()], &mut refs, AT).is_empty());
        // One that was asked for and is not ticked is not there.
        assert_eq!(overview(&s, &known, &ids[..1], &mut refs, Some(&ids[1]), AT)["projects"], json!([]));
    }

    #[test]
    fn what_waits_is_named_with_its_kind() {
        let (known, open) = world(&["Shop", "Garden"]);
        let mut s = Sources { rows: vec![SessionInfo { live: live("busy"), ..row(HERE, "g", "/w/Garden") }], ..Sources::default() };
        let question = json!({ "questions": [{ "question": "Delete\nthe old table?", "options": [{ "label": "Yes" }] }] });
        s.asks = vec![ask(1, "/w/Shop", "Bash", json!({ "command": "rm x" })), ask(2, "/w/Shop/src", "AskUserQuestion", question)];
        s.asked = vec![put("Which name for the page?", "/w/Shop")];
        let mut refs = Refs::default();
        let v = overview(&s, &known, &open, &mut refs, None, AT);
        assert_eq!(v["projects"][0]["name"], "Shop", "what waits comes before what works");
        let waits: Vec<_> = v["projects"][0]["waits"].as_array().unwrap().iter().map(|w| (w["kind"].as_str().unwrap(), w["ask"].as_str().unwrap())).collect();
        assert_eq!(waits, [("permission", "May it use Bash?"), ("stopping", "Delete the old table?"), ("question", "Which name for the page?")]);
        assert_eq!(v["projects"][0]["waits"][2]["called"], "Q1");
        let at = |n: usize| refs.find(v["projects"][0]["waits"][n]["id"].as_str().unwrap()).unwrap().clone();
        assert_eq!(at(1), Target::Stopping { ask: 2, tab: Some("pty-2".into()) });
        assert_eq!(at(2), Target::Question { machine: HERE.into(), uid: 1, at: AT - HOUR });

        // At the end of an answer it stops nothing.
        s.asks = vec![ask(3, "/w/Garden", WRITTEN, json!({ "questions": [{ "question": "Shall I merge it?", "options": [] }], "text": "It is green. Shall I merge it?" }))];
        let v = overview(&s, &known, &open[1..], &mut refs, None, AT);
        let rests = &v["projects"][0]["waits"][0];
        assert_eq!((&rests["kind"], &rests["ask"]), (&json!("open"), &json!("Shall I merge it?")));
        assert!(news(&s, &known, &open[1..], &mut refs, 0, AT).iter().any(|n| n.line.contains("ended its answer with a question")));
    }

    #[test]
    fn what_stops_a_session_elsewhere_belongs_to_the_project_there() {
        let (mut known, open) = world(&["Shop", "Garden"]);
        known.get_mut(&open[1]).unwrap().folders.insert("peer:box".into(), vec!["/w/Shop".into()]);
        let far = Ask { machine: "peer:box".into(), label: "box".into(), ..ask(3, "/w/Shop", "Bash", json!({})) };
        let mut s = Sources { asks: vec![far.clone()], ..Sources::default() };
        let mut refs = Refs::default();
        let v = overview(&s, &known, &open, &mut refs, None, AT);
        let of = |name: &str| v["projects"].as_array().unwrap().iter().find(|p| p["name"] == name).unwrap()["waits"].as_array().unwrap().clone();
        assert_eq!((of("Shop").len(), of("Garden").len()), (0, 1), "the same folder there is another project");
        // A tab here that shows it comes and goes. Its name stays.
        s.asks[0].tab = None;
        assert_eq!(news(&s, &known, &open, &mut refs, AT - HOUR, AT)[0].key.0, of("Garden")[0]["id"].as_str().unwrap());
        assert!(news(&s, &known, &open[..1], &mut refs, AT - HOUR, AT).is_empty());
    }

    #[test]
    fn an_unknown_ref_is_refused() {
        let mut refs = Refs::default();
        let to = |id: &str| Target::Session { machine: HERE.into(), account: "/a".into(), id: id.into() };
        let shop = ProjectId::new();
        let r = refs.give(to("one"), &shop);
        assert!(r.len() == 6 && r.starts_with("s-"), "{r}");
        assert_eq!(refs.give(to("one"), &shop), r, "it keeps its name");
        assert_eq!(refs.find(&r), Ok(&to("one")));
        assert_eq!(refs.within(&r, std::slice::from_ref(&shop)), Ok((&to("one"), &shop)));
        assert_eq!(refs.within(&r, &[ProjectId::new()]), Err("unknown ref".into()), "its project was closed");
        for bad in ["", "s-", "one", "/a", "p-00000000", &r[1..], &r.to_uppercase()] {
            assert_eq!(refs.find(bad), Err("unknown ref".into()), "{bad:?}");
        }
        assert!(Refs::default().find(&r).is_err(), "nor is it known in another talk");
        let all: HashSet<String> = (0..3000).map(|n| refs.give(to(&n.to_string()), &shop)).collect();
        assert_eq!(all.len(), 3000);
        assert!(refs.give(Target::Note { project: shop.clone(), file: "a.md".into() }, &shop).starts_with("d-"));
    }

    #[test]
    fn ten_projects_fit_in_one_overview() {
        let names: Vec<String> = (0..10).map(|n| format!("Project {n}")).collect();
        let (known, open) = world(&names.iter().map(String::as_str).collect::<Vec<_>>());
        let mut s = Sources::default();
        for (n, name) in names.iter().enumerate() {
            for i in 0..12u64 {
                let status = if n == 7 && i == 0 { live("busy") } else { None };
                s.rows.push(SessionInfo { title: "A long title of a session ".repeat(8), updated_at: AT - (n as u64 + 1) * DAY / 2 - i, live: status, ..row(HERE, &format!("{n}-{i}"), &format!("/w/{name}")) });
            }
            let long = "Words of a note. ".repeat(100);
            s.notes.insert(open[n].clone(), Note { file: ".docs/STATE.md".into(), changed: AT, now: Some(long.clone()), needs_you: Some(long) });
        }
        s.asked = (0..20).map(|_| put(&"A long question? ".repeat(20), "/w/Project 9")).collect();
        let whole = see(&s, &known, &open);
        assert!(whole.to_string().chars().count() > MOST && whole["projects"].as_array().unwrap().len() == 10);
        let v = fit(whole.clone(), MOST);
        assert!(v.to_string().chars().count() <= MOST);
        let left: Vec<_> = v["projects"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap().to_string()).collect();
        assert_eq!(left[..2], ["Project 9", "Project 7"], "what waits, then what works: {left:?}");
        assert_eq!(left.len() as u64 + v["quiet_left_out"].as_u64().unwrap(), 10, "the others are counted");
        assert!(left.contains(&"Project 0".into()) && v.get("others_left_out").is_none(), "the quietest went first: {left:?}");
        assert!(v["projects"][0].get("notes").is_some());
        assert_eq!(v["projects"][0]["more_waits"], 12);

        assert_eq!(fit(whole.clone(), usize::MAX), whole);
        // Also when everything is busy it is no longer than it may be.
        let v = fit(whole, 1000);
        assert!(v.to_string().chars().count() <= 1000);
        assert_eq!(v["quiet_left_out"].as_u64().unwrap() + v["others_left_out"].as_u64().unwrap(), 10);
    }

    #[test]
    fn a_session_that_broke_off_stands_still_after_two_hours() {
        let (known, open) = world(&["Shop", "Garden"]);
        let limit = |resets_at| Some(SessionLimit { label: "5-hour limit".into(), account_wide: true, resets_at, hit_at: 0, config_dir: None });
        let at = |id: &str, cwd: &str, ago: u64| SessionInfo { updated_at: AT - ago, ..row(HERE, id, cwd) };
        let s = Sources {
            rows: vec![
                at("broke", "/w/Shop", 2 * HOUR),
                at("just-now", "/w/Shop", 2 * HOUR - 1),
                at("long-ago", "/w/Shop", 7 * DAY + 1),
                at("done", "/w/Shop", 3 * HOUR),
                SessionInfo { limit: limit(Some(AT - 1)), ..at("limit-over", "/w/Shop", 5 * HOUR) },
                SessionInfo { limit: limit(Some(AT + 1)), ..at("limit-holds", "/w/Shop", 5 * HOUR) },
                SessionInfo { limit: limit(None), ..at("limit-without-end", "/w/Shop", 5 * HOUR) },
                at("listed", "/w/Garden", 4 * HOUR),
            ],
            broke: ["broke", "just-now", "long-ago"].map(String::from).into(),
            ..Sources::default()
        };
        let mut refs = Refs::default();
        let mut of = |listed: &[ProjectId]| stands_still(&s, &known, &open, listed, &mut refs, AT).into_iter().map(|x| x.title).collect::<Vec<_>>();
        assert_eq!(of(&[]), ["Work on broke", "Work on limit-over"]);
        assert_eq!(of(&open[1..]), ["Work on broke", "Work on listed", "Work on limit-over"]);
    }

    #[test]
    fn a_working_one_does_not() {
        let (known, open) = world(&["Shop"]);
        let mut s = Sources { rows: vec![SessionInfo { updated_at: AT - 3 * HOUR, live: live("idle"), ..row(HERE, "a", "/w/Shop") }], broke: ["a".to_string()].into(), ..Sources::default() };
        let n = |s: &Sources| stands_still(s, &known, &open, &open, &mut Refs::default(), AT).len();
        assert_eq!(n(&s), 1, "one that waits at its prompt does");
        for status in ["busy", "waiting"] {
            s.rows[0].live = live(status);
            assert_eq!(n(&s), 0, "{status}");
        }
        s.rows[0].live = live("idle");
        for doing in [Doing::Works, Doing::Asks] {
            s.doing.insert("a".into(), doing);
            assert_eq!(n(&s), 0, "{doing:?}");
        }
        s.doing.insert("a".into(), Doing::Failed);
        assert_eq!(n(&s), 1);
        s.rows[0].program = true;
        assert_eq!(n(&s), 0, "nobody follows what a program does");
    }

    #[test]
    fn notes_are_read_for_ticked_projects_only() {
        let dir = temp_dir("persona-notes");
        let (mut known, ids) = world(&["Shop", "Garden", "Import"]);
        for (id, p) in &mut known {
            let at = dir.join(&p.name);
            std::fs::create_dir_all(at.join("docs")).unwrap();
            p.folders.insert(HERE.into(), vec![crate::os::Text::text(&at)]);
            let key = ["gh", "p_"].concat() + &"a1".repeat(20);
            std::fs::write(at.join("docs/STATE.md"), format!("# {id}\n## Now\nThe cart\u{1b}[31m works.\n{key}\n## Waits for you\nA name.\n")).unwrap();
        }
        // The first of the two folders counts, and one without such a page is passed over.
        std::fs::create_dir_all(dir.join("Import/.docs")).unwrap();
        std::fs::write(dir.join("Import/.docs/PLAN.md"), "x").unwrap();
        std::fs::create_dir_all(dir.join("Shop/.docs")).unwrap();
        std::fs::write(dir.join("Shop/.docs/README.md"), "## Today\nPayment.").unwrap();
        let mut s = Sources::default();
        s.read_notes(&known, &[ids[0].clone(), ids[2].clone()]);
        assert!(!s.notes.contains_key(&ids[1]));
        assert_eq!((s.notes[&ids[0]].file.as_str(), s.notes[&ids[0]].now.as_deref()), (".docs/README.md", Some("Payment.")));
        s.rows = vec![SessionInfo { updated_at: s.notes[&ids[2]].changed + 2 * HOUR, ..row(HERE, "a", &crate::os::Text::text(&dir.join("Import"))) }];
        let v = overview(&s, &known, &ids[2..], &mut Refs::default(), None, s.rows[0].updated_at + HOUR);
        let n = &v["projects"][0]["notes"];
        assert_eq!((&n["file"], &n["older_than_the_work"], &n["now"]["cut"]), (&json!("docs/STATE.md"), &json!(true), &json!(false)));
        assert_eq!(n["now"]["text"], format!("The cart[31m works.\n{}", said::LEFT_OUT));
        assert_eq!((&n["needs_you"]["text"], &n["needs_you"]["from"]), (&json!("A name."), &json!("docs/STATE.md")));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_slow_machine_is_asked_once_and_heard_the_next_time() {
        use std::sync::atomic::{AtomicU32, Ordering};
        let far = Far::default();
        let ids = ["quick", "slow", "gone"].map(String::from);
        let asked = Arc::new(AtomicU32::new(0));
        let n = asked.clone();
        let ask = move |id: &str| {
            n.fetch_add(1, Ordering::SeqCst);
            match id {
                "gone" => return None,
                "slow" => std::thread::sleep(Duration::from_millis(1500)),
                _ => {}
            }
            Some(vec![row(id, id, "/srv/shop")])
        };
        let look = |within: u64| {
            let (rows, silent) = far.look(&ids, Duration::from_millis(within), ask.clone());
            (rows.into_iter().map(|r| r.session_id).collect::<Vec<_>>(), silent)
        };
        let began = Instant::now();
        assert_eq!(look(500), (vec!["quick".to_string()], vec!["slow".to_string(), "gone".into()]));
        assert!(began.elapsed() < Duration::from_millis(1400));
        // Still on its way: nobody asks a second time, and this look hears it.
        assert_eq!(look(20_000), (vec!["quick".to_string(), "slow".into()], vec!["gone".to_string()]));
        assert_eq!(asked.load(Ordering::SeqCst), 4, "only the one that said nothing is asked again");
    }

    #[test]
    fn a_transcript_is_read_again_when_it_changed() {
        let dir = temp_dir("persona-broke");
        let file = dir.join("a.jsonl");
        let broke = r#"{"type":"assistant","isApiErrorMessage":true,"error":"server_error"}"#;
        std::fs::write(&file, broke).unwrap();
        let mut r = SessionInfo { transcript_path: crate::os::Text::text(&file), ..row(HERE, "broken-a", "/w/Shop") };
        assert!(broken_off(std::slice::from_ref(&r), AT).contains("broken-a"));
        std::fs::write(&file, r#"{"type":"assistant","message":{}}"#).unwrap();
        r.updated_at += 1;
        assert!(broken_off(&[r], AT).is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
