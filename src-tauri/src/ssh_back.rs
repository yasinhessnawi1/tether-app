//! What ran over ssh comes back after a restart of Tether, or of this computer, as `again` does it for what ran here.
//! The old Claude may still run over there, and it is never ended and never gets a second one beside it: it is waited for.
//! The words that make a session go on come with its start, so no key is needed.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::again::{self, End, News, Running, STEADY, TRIES};
use crate::over_ssh::place;
use crate::pty::{Doing, PtyManager};
use crate::{machines, remote, sessions};

pub const WINDOW: &str = "running-ssh.json";
pub const SERVICE: &str = "running-ssh-service.json";
const LOOK: Duration = Duration::from_secs(2);
/// What ssh ends with when its line broke. The tab waits for the line then, and a Tether that restarts meanwhile goes on with that.
const LINE_BROKE: i32 = 255;
/// Between two looks at a machine, in seconds; the last one holds from then on.
const PAUSES: [u64; 8] = [3, 5, 10, 20, 40, 60, 120, 300];
/// The other computer notices a dead line within about a quarter of an hour, and ends Claude then.
const ENDS: Duration = Duration::from_secs(20 * 60);

static END: Mutex<End> = Mutex::new(End::new());
static FILE: OnceLock<PathBuf> = OnceLock::new();
/// Those that were started again: how often, and when. For the first look at them.
static TRIED: Mutex<Vec<(String, u32, u64)>> = Mutex::new(Vec::new());
static INHERITED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// The session of a tab over ssh: as the list saw it last, or as it was opened.
fn session_of(note: &str) -> Option<String> {
    let n: Value = serde_json::from_str(note).ok()?;
    let args: Vec<String> = serde_json::from_value(n["spec"]["args"].clone()).unwrap_or_default();
    let id = n["extra"]["far"]["id"].as_str().or_else(|| remote::started_id(&args)).or_else(|| remote::resumed_id(&args))?;
    sessions::is_uuid(id).then(|| id.to_string())
}

/// What runs over ssh now. `before` keeps what a look alone does not tell.
fn seen(ptys: &PtyManager, before: &HashMap<String, Running>, at: u64) -> Option<HashMap<String, Running>> {
    // None: the terminals are on their way to the next Tether.
    let there = ptys.list_settled()?;
    let mut out = HashMap::new();
    for t in there.into_iter().filter(|t| place(&t.note).is_some()) {
        let Some(session) = session_of(&t.note) else { continue };
        let old = before.get(&t.id).filter(|w| w.session == session);
        let doing = ptys.doing(&t.id);
        if doing == Some(Doing::Ended) {
            // By itself, or the person left it. Only a line that broke is no end.
            if let Some(old) = old.filter(|_| ptys.ended_with(&t.id) == Some(LINE_BROKE)) {
                out.insert(t.id.clone(), old.clone());
            }
            continue;
        }
        let tried = {
            let mut all = TRIED.lock().unwrap_or_else(|e| e.into_inner());
            all.iter().position(|(tab, ..)| *tab == t.id).map(|n| all.remove(n))
        };
        let steady = old.is_some_and(|o| at.saturating_sub(o.since) > STEADY);
        let r = Running {
            tab: t.id.clone(),
            works: doing.map_or(old.is_some_and(|o| o.works), |d| matches!(d, Doing::Works | Doing::Failed)),
            tries: tried.as_ref().map(|t| t.1).or(old.filter(|_| !steady).map(|o| o.tries)).unwrap_or(0),
            since: tried.map(|t| t.2).or(old.map(|o| o.since)).unwrap_or(at),
            session,
            note: t.note,
        };
        out.insert(t.id, r);
    }
    Some(out)
}

/// What a look at the other machine says of a session.
#[derive(Clone, Copy, Debug, PartialEq)]
enum There {
    Runs,
    /// It is there, and nothing runs it.
    Free,
    /// It has no conversation there.
    None,
}

fn look(r: &Running) -> Result<There, String> {
    let (machine, _) = place(&r.note).ok_or("the description of its tab cannot be read")?;
    crate::ssh::knock(&machine)?;
    let row = sessions::list_sessions_impl(&machine)?.into_iter().find(|s| s.session_id == r.session);
    Ok(row.map_or(There::None, |s| if s.live.is_some() { There::Runs } else { There::Free }))
}

/// It asks for a sign-in, and that is the person's.
fn wants_person(why: &str) -> bool {
    ["Permission denied", "Host key verification failed", "Too many authentication failures"].iter().any(|w| why.contains(w))
}

/// One that waits for its machine.
#[derive(Default)]
struct Wait {
    n: usize,
    /// Only the person can go on with it.
    theirs: bool,
    next: Option<Instant>,
    /// What its tab says.
    told: Option<&'static str>,
    /// Since when the old Claude is seen there.
    runs: Option<Instant>,
}

#[derive(Debug, PartialEq)]
enum Do {
    Later,
    Start,
    Drop,
    /// Its tab stands there and says why. It is still waited for.
    Tell(&'static str),
    /// The same, and nothing is tried any more.
    Theirs(String),
}

const AWAY: &str = "Its computer cannot be reached. It goes on by itself when it can.";
const ENDING: &str = "Its old Claude still runs there. It goes on here when that one has ended.";
const RUNS: &str = "Its old Claude still runs there, and a second one beside it would disturb it. It goes on here when that one has ended. You can end it there, or close this tab.";
const SIGN_IN: &str = "Its computer asks for a sign-in, or is not known here yet.";

/// A tab for one that is not back yet.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Stand {
    pub tab: String,
    pub note: String,
    pub why: String,
    /// The person has to do something.
    pub asks: bool,
    /// They can start it from the tab. Not beside an old one.
    pub starts: bool,
    pub works: bool,
}

static STANDS: Mutex<Vec<Stand>> = Mutex::new(Vec::new());

fn stand(r: &Running, why: String) {
    let mut all = STANDS.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|s| s.tab != r.tab);
    // As it starts again: a click in the tab does just that.
    let Some((_, note)) = back(r) else { return };
    all.push(Stand { tab: r.tab.clone(), note, asks: why != AWAY && why != ENDING, starts: why != ENDING && why != RUNS, why, works: r.works });
}

/// Those that are not back yet.
pub fn stands(ptys: &PtyManager) -> Vec<Stand> {
    STANDS.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|s| ptys.expected(&s.tab)).cloned().collect()
}

impl Wait {
    fn due(&self, now: Instant) -> bool {
        !self.theirs && self.next.is_none_or(|at| now >= at)
    }

    fn saw(&mut self, there: Result<There, String>, tries: u32, now: Instant) -> Do {
        self.next = Some(now + Duration::from_secs(PAUSES[self.n.min(PAUSES.len() - 1)]));
        self.n += 1;
        match there {
            Err(why) if wants_person(&why) => self.theirs(SIGN_IN.into()),
            Err(_) => self.tell(AWAY),
            Ok(There::None) => Do::Drop,
            Ok(There::Runs) if now.duration_since(*self.runs.get_or_insert(now)) >= ENDS => self.tell(RUNS),
            Ok(There::Runs) => self.tell(ENDING),
            Ok(There::Free) if tries >= TRIES => self.theirs(format!("It went down {TRIES} times in a row.")),
            Ok(There::Free) => Do::Start,
        }
    }

    fn tell(&mut self, why: &'static str) -> Do {
        if self.told == Some(why) {
            return Do::Later;
        }
        self.told = Some(why);
        Do::Tell(why)
    }

    fn theirs(&mut self, why: String) -> Do {
        self.theirs = true;
        Do::Theirs(why)
    }
}

/// This Tether has the terminals of the one that wrote the list `name`, see `again::inherit`.
pub(crate) fn inherit(ptys: &PtyManager, name: &str) {
    let from = machines::config_dir().join(name);
    again::coming(ptys, &from);
    INHERITED.lock().unwrap_or_else(|e| e.into_inner()).push(from);
}

/// See `again::forget`.
pub(crate) fn forget(ptys: &PtyManager) {
    let runs: HashSet<String> = ptys.over_ssh().iter().filter_map(|t| session_of(&ptys.note(&t.id)?)).collect();
    again::close(&END, FILE.get().map(PathBuf::as_path), |r| !runs.contains(&r.session));
}

/// See `again::closing`.
pub(crate) fn closing() {
    again::lock(&END).closing = true;
}

/// Writes down what runs over ssh for as long as Tether does, and brings back what the last one lost.
pub fn keep(ptys: PtyManager, name: &str, tell: impl Fn(News) + Send + 'static) {
    let at = FILE.get_or_init(|| machines::config_dir().join(name)).clone();
    let mut lost = again::coming(&ptys, &at);
    // Work under way first.
    lost.sort_by_key(|r| !r.works);
    again::lock(&END).left = lost;
    let (list, file) = (ptys.clone(), at.clone());
    let page = name == WINDOW;
    let _ = std::thread::Builder::new().name("ssh-list".into()).spawn(move || write_down(&list, &file));
    // A machine that does not answer holds up only the others that are to come back.
    let _ = std::thread::Builder::new().name("ssh-back".into()).spawn(move || {
        let mut waits: HashMap<String, Wait> = HashMap::new();
        loop {
            std::thread::sleep(LOOK);
            if !bring_one(&ptys, page, &mut waits, &look, &tell) {
                return;
            }
        }
    });
}

fn write_down(ptys: &PtyManager, at: &std::path::Path) {
    let mut known = HashMap::new();
    let mut written: Option<Vec<Running>> = None;
    loop {
        std::thread::sleep(LOOK);
        let taken = std::mem::take(&mut *INHERITED.lock().unwrap_or_else(|e| e.into_inner()));
        let Some(all) = seen(ptys, &known, again::now()) else { continue };
        known = all;
        let mut end = again::lock(&END);
        if end.closing {
            return;
        }
        for from in &taken {
            again::take_in(ptys, again::read(from), &mut end.left);
        }
        again::leave_out(ptys, &known, &mut end.left);
        let mut list: Vec<Running> = known.values().chain(&end.left).cloned().collect();
        list.sort_by(|a, b| a.session.cmp(&b.session));
        if written.as_ref() != Some(&list) {
            if let Err(e) = again::write(at, &list) {
                eprintln!("what runs over ssh could not be written down: {e}");
                INHERITED.lock().unwrap_or_else(|e| e.into_inner()).extend(taken);
                continue;
            }
            written = Some(list);
        }
        for from in taken {
            let _ = std::fs::remove_file(from);
        }
    }
}

/// Looks after the first whose turn it is. False: Tether ends.
/// `page`: somebody can show a tab that is not back.
fn bring_one(ptys: &PtyManager, page: bool, waits: &mut HashMap<String, Wait>, look: &dyn Fn(&Running) -> Result<There, String>, tell: &dyn Fn(News)) -> bool {
    let next = {
        let mut end = again::lock(&END);
        if end.closing {
            return false;
        }
        // Closed from another device meanwhile.
        end.left.retain(|r| r.tab.is_empty() || ptys.expected(&r.tab));
        waits.retain(|id, _| end.left.iter().any(|r| r.session == *id));
        STANDS.lock().unwrap_or_else(|e| e.into_inner()).retain(|s| end.left.iter().any(|r| r.tab == s.tab));
        end.left.iter().find(|r| waits.get(&r.session).is_none_or(|w| w.due(Instant::now()))).cloned()
    };
    let Some(mut r) = next else { return true };
    let does = match waits.entry(r.session.clone()).or_default().saw(look(&r), r.tries, Instant::now()) {
        // Without a page nobody could say why it stands there, and a paired device would wait for it in vain.
        Do::Theirs(_) if !page => Do::Drop,
        does => does,
    };
    if does == Do::Later {
        return true;
    }
    {
        let mut end = again::lock(&END);
        if end.closing {
            return false;
        }
        // The person was quicker, while it looked.
        let Some(n) = end.left.iter().position(|l| l.session == r.session) else { return true };
        if does == Do::Start {
            // Counted before it starts, and it stays on the list until it runs.
            r.tries += 1;
            r.since = again::now();
            end.left[n] = r.clone();
        } else if does == Do::Drop {
            end.left.remove(n);
        }
    }
    match does {
        Do::Start => match start(ptys, &r) {
            Ok(Some(id)) => {
                TRIED.lock().unwrap_or_else(|e| e.into_inner()).push((id.clone(), r.tries, r.since));
                tell(News::Back(id));
            }
            Ok(None) => gone(&r),
            Err(e) if r.tries < TRIES => eprintln!("session {} did not come back: {e}", r.session),
            Err(_) if !page => {
                gone(&r);
                ptys.give_up(&r.tab);
            }
            Err(e) => {
                waits.entry(r.session.clone()).or_default().theirs = true;
                stand(&r, format!("{}.", e.trim_end_matches('.')));
                tell(News::Stands);
            }
        },
        Do::Tell(why) => {
            stand(&r, why.into());
            tell(News::Stands);
        }
        Do::Theirs(why) => {
            stand(&r, why);
            tell(News::Stands);
        }
        _ => ptys.give_up(&r.tab),
    }
    true
}

fn gone(r: &Running) {
    again::lock(&END).left.retain(|l| l.session != r.session);
}

/// What starts it again, and the description of its tab then.
fn back(r: &Running) -> Option<(crate::types::PtySpec, String)> {
    let (machine, _) = place(&r.note)?;
    let (mut spec, mut note) = again::resumed(&r.note, &r.session)?;
    spec.machine = machine;
    // Its old process there: another one may have that number now.
    if let Some(far) = note["extra"]["far"].as_object_mut() {
        far.remove("pid");
    }
    if r.works {
        again::told(&mut spec, again::GO_ON);
    }
    Some((spec, note.to_string()))
}

fn start(ptys: &PtyManager, r: &Running) -> Result<Option<String>, String> {
    let (spec, note) = back(r).ok_or("the description of its tab cannot be read")?;
    if r.tab.is_empty() { ptys.open_unseen(spec, note).map(Some) } else { ptys.open_expected(&r.tab, spec, note) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "bbbbbbbb-0000-4000-8000-000000000001";

    fn one(works: bool) -> Running {
        let note = serde_json::json!({ "v": 1, "pane": "claude", "key": "k", "title": "App", "extra": { "far": { "id": ID, "pid": 7 } },
            "spec": { "machine": "devvm", "kind": "claude", "cwd": "/srv", "envConfigDir": "/alt", "args": ["--session-id", "aaaaaaaa-0000-4000-8000-000000000001", "--permission-mode", "plan"] } });
        Running { session: ID.into(), tab: "pty-1-1".into(), note: note.to_string(), works, tries: 0, since: 0 }
    }

    #[test]
    fn it_comes_back_as_it_was_opened_on_its_machine() {
        assert_eq!(session_of(&one(true).note).as_deref(), Some(ID), "it went on with another one since");
        let (spec, note) = back(&one(true)).unwrap();
        assert_eq!((spec.machine.as_str(), spec.cwd.as_str(), spec.env_config_dir.as_deref()), ("devvm", "/srv", Some("/alt")));
        assert_eq!(spec.args.unwrap(), ["--resume", ID, "--permission-mode", "plan", "--", again::GO_ON.trim()]);
        let note: Value = serde_json::from_str(&note).unwrap();
        assert_eq!(note["extra"]["far"], serde_json::json!({ "id": ID }));
        assert_eq!(note["spec"]["machine"], "devvm");
        assert_eq!(back(&one(false)).unwrap().0.args.unwrap().len(), 4, "one at rest is told nothing");
    }

    #[test]
    fn the_old_one_is_waited_for() {
        let (mut w, t) = (Wait::default(), Instant::now());
        assert!(w.due(t));
        assert_eq!(w.saw(Err("Connection refused".into()), 0, t), Do::Tell(AWAY));
        assert!(!w.due(t + Duration::from_secs(2)) && w.due(t + Duration::from_secs(3)));
        for n in 0..500 {
            assert_eq!(w.saw(Err("timed out after 45 s".into()), 0, t + Duration::from_secs(300 * n)), Do::Later);
        }
        assert_eq!(w.saw(Ok(There::Runs), 0, t), Do::Tell(ENDING));
        assert_eq!(w.saw(Ok(There::Runs), 0, t + ENDS - LOOK), Do::Later);
        assert_eq!(w.saw(Ok(There::Runs), 0, t + ENDS), Do::Tell(RUNS));
        assert_eq!(w.saw(Ok(There::Runs), 0, t + ENDS + LOOK), Do::Later, "said once");
        assert!(w.due(t + ENDS * 2), "it is still waited for");
        assert_eq!(w.saw(Ok(There::Free), 0, t), Do::Start);
        assert_eq!(w.saw(Ok(There::None), 0, t), Do::Drop);
        for (there, tries) in [(Ok(There::Free), TRIES), (Err("devvm: Permission denied (publickey)".into()), 0), (Err("Host key verification failed.".into()), 0)] {
            let mut w = Wait::default();
            assert!(matches!(w.saw(there, tries, t), Do::Theirs(_)));
            assert!(!w.due(t + ENDS * 9), "nothing is tried without the person");
        }
    }
}
