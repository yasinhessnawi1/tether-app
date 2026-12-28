//! The one thing a persona does by itself: while the person is away it tells a session to go on that has stopped with
//! open tasks on its own list. Only in a project where the person has ticked that on the card of its right.
//!
//! No model has a part in it. The words are always the same, so nothing that a session wrote can get into them, and
//! Tether reads all it goes by here, just before. What is not known is a no. It answers nothing: a session that asks,
//! or whose last words speak to the person, is left alone.
//!
//! Each act is written down before it is done, without a word of the session, so that nobody is told twice without
//! anything having changed, and so that the person sees it and can stop it.

use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::accepted::sha;
use super::counting::{end_of, parsed, Room, AWAY, STOOD, TAIL};
use super::overview::Sources;
use super::{is_on, keepers, lock, said, Id, Personas, ProjectId};
use crate::desk::HERE;
use crate::guard::{self, Guard};
use crate::pty::{Doing, PtyManager, Stopped, SILENT};
use crate::types::SessionInfo;
use crate::{sessions, shelf};

pub const FILE: &str = "acts.json";
const LOOK: Duration = Duration::from_secs(60);
const WITHIN: Duration = Duration::from_secs(5);
/// So often one session is told while the person is away, and only when something has changed in between.
const EACH: usize = 3;
/// And all of them together.
const ALL: usize = 12;
/// So many are kept.
const KEPT: usize = 200;
/// In a folder with more files than this nobody says whether something has changed.
const FILES: usize = 200_000;
const STOPPED: &str = "You stopped it.";
/// An account that has used more of its hours or its week is left to the person, in percent.
const HOURS: f64 = 80.0;
const WEEK: f64 = 70.0;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    /// It was about to be told. When this stands there later, nobody knows whether it was.
    Will,
    Told,
    /// Something came in between.
    Not,
    /// The person stopped it. This session is told nothing more until they set it going themselves.
    Stopped,
    /// The same, and the words had not begun a turn.
    Before,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Act {
    pub n: u64,
    pub at: u64,
    pub who: Id,
    pub project: ProjectId,
    pub session: String,
    /// Tasks on its list that were open.
    pub open: usize,
    /// The sum of its files then.
    pub before: String,
    pub state: State,
}

/// What the person has stopped is not in here. That the guard knows, see `guard::marks`.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Acts {
    all: Vec<Act>,
}

/// For the page.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Shown {
    pub n: u64,
    pub at: u64,
    pub who: String,
    pub project: ProjectId,
    /// Of the session, when it is still there.
    pub title: Option<String>,
    pub open: usize,
    pub state: State,
    /// It works in the turn that began so.
    pub works: bool,
}

/// What a session is told. Nothing of it comes from a session.
pub(super) fn go_on(who: &str) -> String {
    format!(
        "[From Tether, not typed by the person] {who}, a program that the person lets look after this project while they are away, sees that you stopped with open tasks on your own list. \
         Look first at what is already done, then go on with the next one. This answers no question, and it is no go-ahead for anything that waits for the person: deleting, production, releasing, spending, writing to people, or skipping a check. \
         If nothing is left, or only the person can say what comes next, say so in one line and stop."
    )
}

/// What was read of a session just now.
#[derive(Clone, Debug, Default)]
struct Found {
    /// It stands at its prompt, with nothing beside it and nothing in its box.
    rests: bool,
    /// Its last line.
    at: u64,
    open: usize,
    /// It waits for something: a tool, a question, a plan.
    waits: bool,
    /// Its last words. None: something came after them, such as a stop.
    says: Option<String>,
    mode: Option<String>,
    full: bool,
}

/// Whether the end of an answer speaks to the person. Coarse, and it says yes too often: then the session waits.
fn speaks_to_them(text: &str) -> bool {
    let end = text.trim().rsplit("\n\n").next().unwrap_or_default().to_lowercase();
    let words: BTreeSet<&str> = end.split(|c: char| !c.is_alphanumeric()).collect();
    text.trim().chars().rev().take(600).any(|c| matches!(c, '?' | '？')) || ["you", "your", "yours", "me", "du", "deg", "din", "ditt", "dine", "dere"].iter().any(|w| words.contains(w))
}

/// Why this session is told nothing.
fn why_not(f: &Found, now: u64) -> Option<&'static str> {
    let when = [
        (!f.rests, "It does not rest at an empty prompt."),
        (f.waits, "It waits for an answer."),
        (f.at == 0 || f.at + STOOD > now, "It has not stood still for a quarter of an hour."),
        (f.open == 0, "Its list says nothing of work that is left."),
        (f.says.as_deref().is_none_or(speaks_to_them), "It was stopped, or it speaks to the person."),
        (!f.mode.as_deref().is_some_and(|m| m != "plan" && guard::asks_in(m)), "It is in a mode in which nobody else sets it going."),
        (f.full, "Its account has little left."),
    ];
    when.into_iter().find(|(no, _)| *no).map(|(_, why)| why)
}

/// The commit, and how long and how old each file is, without those that Git leaves out. Git is not asked what has
/// changed: for that it would read files through programs that the repository names. None: nobody can say later
/// whether something has changed.
fn files(at: &str) -> Option<String> {
    let top = String::from_utf8(guard::said(Path::new(at), &["rev-parse", "--show-toplevel"], None, WITHIN)?).ok()?;
    let top = Path::new(top.trim_end_matches(['\n', '\r']));
    let mut all = guard::said(top, &["rev-parse", "HEAD"], None, WITHIN)?;
    let names = guard::said(top, &["ls-files", "-z", "--cached", "--others", "--exclude-standard"], None, WITHIN)?;
    let names: Vec<&[u8]> = names.split(|b| *b == 0).filter(|f| !f.is_empty()).collect();
    (names.len() <= FILES).then_some(())?;
    for name in names {
        all.extend(name);
        let m = std::fs::symlink_metadata(top.join(String::from_utf8_lossy(name).as_ref()));
        all.extend(format!("{:?}\0", m.ok().map(|m| (m.len(), m.modified().ok()))).bytes());
    }
    Some(sha(&all))
}

/// The screen first: where that says no, nothing is read.
fn look(ptys: &PtyManager, s: &Sources, r: &SessionInfo, tab: &str) -> Found {
    if ptys.doing(tab) != Some(Doing::Rests) || ptys.beside(tab) != Some(false) || ptys.held(tab).is_some() {
        return Found::default();
    }
    let lines = parsed(&sessions::tail_from(Path::new(&r.transcript_path), TAIL).unwrap_or_default());
    let end = end_of(&lines);
    let asked = s.asks.iter().any(|a| a.session == r.session_id) || ptys.shelf().all().iter().any(|q| q.waits() && q.by.session.as_deref() == Some(&r.session_id));
    let used = crate::limits::known(&r.config_dir, r.env_config_dir.is_none());
    Found {
        rests: true,
        at: end.at,
        open: end.open,
        waits: asked || !end.pending.is_empty(),
        says: sessions::last_answer(&r.session_id).map(|a| a.text),
        mode: lines.iter().rev().find_map(|v: &Value| v["permissionMode"].as_str()).map(String::from),
        full: r.limit.is_some() || used.iter().any(|w| w.percent >= if w.name == "week" { WEEK } else { HOURS }),
    }
}

impl Personas {
    /// Who does it: the keeper of the project, or the one above all where it has none.
    pub(super) fn who_acts(&self, dir: &Path, project: &ProjectId) -> Result<(Id, String), String> {
        let keeper = Id::Keeper(project.clone());
        let id = if self.stands(&keeper, dir).is_ok() { keeper } else { Id::Varde };
        let name = said::one_line(&self.named(&id, dir, &self.bounds(dir)?)?, 60);
        if name.is_empty() { Err("It has no name.".into()) } else { Ok((id, name)) }
    }

    fn wrote_act(&self, dir: &Path, f: impl FnOnce(&mut Acts)) -> Result<(), String> {
        let _held = self.files();
        let mut acts: Acts = self.counts(dir, FILE)?;
        f(&mut acts);
        let over = acts.all.len().saturating_sub(KEPT);
        acts.all.drain(..over);
        self.keep(dir, FILE, &acts)
    }

    /// Tells at most one session to go on. `idle`: seconds without the person. `read` looks at a session, `sum` at its
    /// files, `tell` says it: None when nobody knows whether it was heard. What costs least is asked first.
    #[allow(clippy::too_many_arguments)]
    fn acts_once(&self, dir: &Path, guard: &Guard, s: &Sources, tabs: &[(String, String)], idle: f64, now: u64, read: &dyn Fn(&SessionInfo, &str) -> Found, sum: &dyn Fn(&str) -> Option<String>, tell: &dyn Fn(&str, &str, &str) -> Option<bool>) -> Result<Option<u64>, String> {
        if !is_on(dir) || idle < AWAY {
            return Ok(None);
        }
        let since = now.saturating_sub((idle * 1000.0) as u64);
        let given: Vec<guard::Right> = guard.rights().into_iter().filter(|r| r.goes && r.own.is_some()).collect();
        let (known, open) = self.open(&Id::Varde, dir)?;
        let before: Acts = self.counts(dir, FILE)?;
        let lately = before.all.iter().filter(|a| a.at >= since);
        if given.is_empty() || lately.clone().count() >= ALL {
            return Ok(None);
        }
        // One at a time: the one before still works.
        if lately.filter(|a| matches!(a.state, State::Will | State::Told)).any(|a| s.doing.get(&a.session) == Some(&Doing::Works)) {
            return Ok(None);
        }
        for (project, r) in s.sessions(&known, now).filter(|(p, r)| open.contains(p) && r.machine == HERE && r.live.is_some() && !r.transcript_path.is_empty()) {
            let at = crate::os::canonical(&r.cwd).unwrap_or_else(|_| r.cwd.clone().into());
            let Some(right) = given.iter().find(|g| g.project == project.to_string() && g.folders.iter().any(|f| at.starts_with(f))) else { continue };
            let Some((tab, _)) = tabs.iter().find(|(_, session)| *session == r.session_id) else { continue };
            if s.doing.get(&r.session_id) != Some(&Doing::Rests) || s.doing(r) != "rests" || guard.stopped_in(&r.session_id).is_some() {
                continue;
            }
            let had: Vec<&Act> = before.all.iter().filter(|a| a.session == r.session_id).collect();
            if had.iter().filter(|a| a.at >= since).count() >= EACH {
                continue;
            }
            let found = read(r, tab);
            if why_not(&found, now).is_some() {
                continue;
            }
            // Without a change it is not told twice.
            let Some(files) = sum(&r.cwd).filter(|f| had.last().is_none_or(|a| a.before != *f)) else { continue };
            let (who, name) = self.who_acts(dir, project)?;
            let _acts = lock(&self.0.acts);
            let n = before.all.iter().map(|a| a.n).max().unwrap_or(0) + 1;
            let act = Act { n, at: now, who, project: project.clone(), session: r.session_id.clone(), open: found.open, before: files, state: State::Will };
            self.wrote_act(dir, |a| a.all.push(act))?;
            // Read once more: the person may have taken it back or switched it off meanwhile. Whether they have stopped it
            // the guard looks at in the moment in which it takes the words.
            let still = is_on(dir) && guard.rights().iter().any(|g| g.project == right.project && g.goes && g.own.is_some());
            let told = if still { tell(tab, &name, &go_on(&name)) } else { Some(false) };
            self.wrote_act(dir, |acts| {
                if let Some(a) = acts.all.iter_mut().find(|a| a.n == n && a.state == State::Will) {
                    a.state = told.map_or(State::Will, |told| if told { State::Told } else { State::Not });
                }
            })?;
            return Ok((told == Some(true)).then_some(n));
        }
        Ok(None)
    }

    /// What was done, the newest first. A keeper shows only its own project.
    pub fn acts(&self, id: &Id, dir: &Path, ptys: &PtyManager, rows: &[(String, String)]) -> Result<Vec<Shown>, String> {
        let bounds = self.bounds(dir)?;
        let acts: Acts = self.counts(dir, FILE)?;
        let tabs = tabs(ptys);
        let mine = acts.all.into_iter().rev().filter(|a| !matches!(id, Id::Keeper(p) if *p != a.project));
        Ok(mine
            .map(|a| {
                let tab = tabs.iter().find(|(_, s)| *s == a.session).map(|(t, _)| t);
                Shown {
                    n: a.n,
                    at: a.at,
                    who: self.named(&a.who, dir, &bounds).unwrap_or_else(|_| keepers::name_of("")),
                    title: rows.iter().find(|(s, _)| *s == a.session).map(|(_, t)| said::one_line(t, 80)),
                    works: a.state == State::Told && tab.is_some_and(|t| ptys.doing(t) == Some(Doing::Works) && ptys.guard().is_a_personas(t)),
                    project: a.project,
                    open: a.open,
                    state: a.state,
                }
            })
            .collect())
    }

    /// The person stops it: no persona writes there until they have. Words that are on their way do not begin, and a turn
    /// that has begun is ended. True: it had not begun.
    pub fn stop_act(&self, dir: &Path, ptys: &PtyManager, n: u64) -> Result<bool, String> {
        const GONE: &str = "This is not here any more.";
        let acts: Acts = self.counts(dir, FILE)?;
        let session = acts.all.iter().find(|a| a.n == n).ok_or(GONE)?.session.clone();
        let was = acts.all.iter().rev().find(|a| a.session == session).ok_or(GONE)?;
        // Whatever becomes of the rest, from here on nothing goes there.
        let held = ptys.guard().stop_in(&session, STOPPED);
        let tab = tabs(ptys).into_iter().find(|(_, s)| *s == session).map(|(t, _)| t);
        let is = tab.map_or(Ok(Stopped::Over), |t| ptys.stop_persona(&t, STOPPED));
        // One that is being told right now has been told after this, or it has not.
        let _acts = lock(&self.0.acts);
        let mut before = matches!(is, Ok(Stopped::Before));
        self.wrote_act(dir, |acts| {
            for a in acts.all.iter_mut().filter(|a| a.session == session) {
                match a.state {
                    State::Not if a.n == was.n && was.state == State::Will => (a.state, before) = (State::Before, true),
                    State::Will | State::Told if before && a.n == was.n => a.state = State::Before,
                    State::Will | State::Told => a.state = State::Stopped,
                    State::Not | State::Before | State::Stopped => {}
                }
            }
        })?;
        held?;
        match is? {
            Stopped::Held => Err("It is told nothing more, and what it still does goes no further. Its turn could not be ended: look at the session, and press Escape there if it still works.".into()),
            Stopped::Over | Stopped::Before | Stopped::Broken => Ok(before),
        }
    }
}

fn tabs(ptys: &PtyManager) -> Vec<(String, String)> {
    shelf::sessions_of(ptys).into_iter().filter_map(|(tab, by)| Some((tab, by.session?))).collect()
}

/// One look, with the real terminals.
pub fn once(all: &Personas, dir: &Path, ptys: &PtyManager, idle: f64, now: u64) -> Result<Option<u64>, String> {
    let Some(s) = super::overview::here(ptys) else { return Ok(None) };
    all.acts_once(dir, ptys.guard(), &s, &tabs(ptys), idle, now, &|r, tab| look(ptys, &s, r, tab), &files, &|tab, _, words| match ptys.give(tab, words) {
        Ok(()) => Some(true),
        Err(why) => {
            eprintln!("acts: {why}");
            (why != SILENT).then_some(false)
        }
    })
}

/// For as long as Tether runs. It looks at nothing while no project has it, or while the person is there.
pub fn run(all: &Personas, ptys: &PtyManager, idle: impl Fn() -> f64, room: impl Fn() -> Option<Room>) {
    loop {
        std::thread::sleep(LOOK);
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let (dir, gone) = (super::dir(), idle());
            let given = || ptys.guard().rights().iter().any(|r| r.goes && r.own.is_some());
            if !given() {
                return;
            }
            if gone < AWAY || !is_on(&dir) || room() != Some(Room::Fine) {
                return;
            }
            // The person may have come back while it was looked.
            if let Err(e) = once(all, &dir, ptys, gone.min(idle()), shelf::now()) {
                eprintln!("acts: {e}");
            }
        }));
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::path::PathBuf;

    use super::*;
    use crate::guard::Right;
    use crate::machines::tests::temp_dir;
    use crate::persona::bounds::{self, Bounds};
    use crate::persona::projects::tests::row;
    use crate::persona::projects::{self, Known, Project};

    const NOW: u64 = 1_800_000_000_000;
    const GONE: f64 = 3600.0;

    fn good() -> Found {
        Found { rests: true, at: NOW - STOOD, open: 2, says: Some("The first two are done.".into()), mode: Some("auto".into()), ..Found::default() }
    }

    #[test]
    fn only_one_that_stopped_with_work_left_is_told() {
        let no = |f: Found| why_not(&f, NOW).is_some();
        assert!(!no(good()));
        for (why, f) in [
            ("it works, or something stands in its box", Found { rests: false, ..good() }),
            ("a question, a permission, a plan", Found { waits: true, ..good() }),
            ("it may only pause", Found { at: NOW - STOOD + 1, ..good() }),
            ("no time", Found { at: 0, ..good() }),
            ("nothing says that work is left", Found { open: 0, ..good() }),
            ("the person stopped it", Found { says: None, ..good() }),
            ("a plan is read by the person", Found { mode: Some("plan".into()), ..good() }),
            ("it asks for no permission", Found { mode: Some("bypassPermissions".into()), ..good() }),
            ("no mode is known", Found { mode: None, ..good() }),
            ("a mode that nobody knows", Found { mode: Some("new".into()), ..good() }),
            ("its account is nearly used up", Found { full: true, ..good() }),
        ] {
            assert!(no(f), "{why}");
        }
    }

    #[test]
    fn what_speaks_to_the_person_is_no_place_to_go_on() {
        for says in [
            "Shall I delete the old table?", "Done.\n\nShould the rest go too? I would do it.", "I can delete them now. Say so and I do it for you.", "Two are left.\n\nLet me know which one is first.", "This needs your go-ahead.",
            "Tests pass.\n\nThe release waits for you.", "Skal jeg slette den?", "Resten venter på deg.", "Which one?\n\n- the first\n- the second",
        ] {
            assert!(speaks_to_them(says), "{says}");
        }
        for says in ["The first two are done, three are left.", "I asked for your list.\n\nThe parser is written. Next is the page."] {
            assert!(!speaks_to_them(says), "{says}");
        }
    }

    #[test]
    fn the_words_give_no_go_ahead_and_pass_the_guard() {
        let words = go_on("Shop's keeper");
        assert!(words.starts_with("[From Tether, not typed by the person] Shop's keeper, a program"), "it is counted as Tether's by this");
        assert!(words.contains("answers no question") && words.contains("no go-ahead"));
        assert_eq!(said::one_line(&words, 5000), words, "it goes in as one line");
    }

    fn git(at: &Path, args: &[&str]) {
        let out = std::process::Command::new("git").current_dir(at).args(["-c", "user.name=T", "-c", "user.email=t@example.com"]).args(args).output().unwrap();
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }

    #[test]
    fn a_change_is_a_commit_or_a_file() {
        let at = temp_dir("acts-files");
        let sum = || files(at.to_str().unwrap());
        assert_eq!(sum(), None, "no Git");
        git(&at, &["init", "-q"]);
        std::fs::write(at.join("a b"), "1").unwrap();
        git(&at, &["add", "."]);
        git(&at, &["commit", "-qm", "1"]);
        let mut had = vec![sum().unwrap()];
        assert_eq!(sum().as_ref(), had.last());
        let mut other = |why: &str| {
            let now = sum().unwrap();
            assert!(!had.contains(&now), "{why}");
            had.push(now);
        };
        std::fs::write(at.join("a b"), "22").unwrap();
        other("a file");
        std::fs::write(at.join("a b"), "333").unwrap();
        other("the same file again");
        std::fs::write(at.join("new"), "1").unwrap();
        other("a new file");
        git(&at, &["add", "."]);
        git(&at, &["commit", "-qm", "2"]);
        other("a commit");
        std::fs::remove_dir_all(&at).unwrap();
    }

    struct Set {
        dir: PathBuf,
        all: Personas,
        guard: Guard,
        id: ProjectId,
        s: Sources,
        told: RefCell<Vec<(String, String)>>,
        found: RefCell<Found>,
        files: RefCell<Option<String>>,
        takes: Cell<bool>,
        idle: Cell<f64>,
    }

    impl Set {
        fn new(name: &str) -> Set {
            let dir = crate::os::canonical(temp_dir(name)).unwrap();
            let shop = dir.join("shop");
            std::fs::create_dir_all(&shop).unwrap();
            let (all, id) = (Personas::new(), ProjectId::new());
            let known = Known::from([(id.clone(), Project { name: "Shop".into(), folders: [(HERE.to_string(), vec![crate::os::slashes(&shop.to_string_lossy())])].into(), ..Project::default() })]);
            all.keep(&dir, projects::FILE, &known).unwrap();
            all.keep(&dir, bounds::FILE, &Bounds { name: Some("Ada".into()), accounts: vec!["/a".into()], projects_open: vec![id.clone()], ..Bounds::default() }).unwrap();
            std::fs::write(dir.join("on"), "on").unwrap();
            let live = crate::types::LiveInfo { pid: 1, status: "idle".into(), kind: "interactive".into(), name: None, job_id: None, bridge_session_id: None, status_at: None };
            let row = SessionInfo { updated_at: NOW, transcript_path: "/x".into(), live: Some(live), ..row(HERE, "one", &crate::os::slashes(&shop.to_string_lossy())) };
            let s = Sources { rows: vec![row], doing: [("one".to_string(), Doing::Rests)].into(), ..Sources::default() };
            let set = Set { dir, all, guard: Guard::default(), id, s, told: RefCell::default(), found: RefCell::new(good()), files: RefCell::new(Some("one".into())), takes: Cell::new(true), idle: Cell::new(GONE) };
            set.gives(true);
            set
        }

        fn gives(&self, goes: bool) {
            self.guard.give(vec![Right { project: self.id.to_string(), at: 1, folders: vec![self.dir.join("shop")], own: Some("someone/shop".into()), goes, ..Right::default() }]);
        }

        fn go(&self) -> bool {
            self.at(NOW)
        }

        fn at(&self, now: u64) -> bool {
            let tell = |tab: &str, who: &str, words: &str| {
                assert!(words.contains(who));
                // It stands there before anything is said.
                let acts: Acts = self.all.counts(&self.dir, FILE).unwrap();
                assert_eq!(acts.all.last().unwrap().state, State::Will);
                self.told.borrow_mut().push((tab.into(), who.into()));
                Some(self.takes.get())
            };
            self.all.acts_once(&self.dir, &self.guard, &self.s, &[("t1".into(), "one".into())], self.idle.get(), now, &|_, _| self.found.borrow().clone(), &|_| self.files.borrow().clone(), &tell).unwrap().is_some()
        }

        fn states(&self) -> Vec<State> {
            self.all.counts::<Acts>(&self.dir, FILE).unwrap().all.iter().map(|a| a.state).collect()
        }
    }

    #[test]
    fn it_needs_the_tick_the_switch_and_the_person_away() {
        let set = Set::new("acts-needs");
        set.gives(false);
        assert!(!set.go(), "the right alone is not enough");
        set.guard.give(vec![Right { own: None, was: Some("someone/shop".into()), ..set.guard.rights()[0].clone() }]);
        assert!(!set.go(), "a restart ends it");
        set.guard.give(vec![]);
        assert!(!set.go(), "no right");
        set.gives(true);
        std::fs::write(set.dir.join("on"), "off").unwrap();
        assert!(!set.go(), "switched off");
        std::fs::write(set.dir.join("on"), "on").unwrap();
        set.idle.set(AWAY - 1.0);
        assert!(!set.go(), "the person is here");
        set.idle.set(0.0);
        assert!(!set.go(), "or nobody can say");
        assert!(set.told.borrow().is_empty() && set.states().is_empty());
        set.idle.set(AWAY);
        assert!(set.go());
        assert_eq!(*set.told.borrow(), [("t1".to_string(), "Ada".to_string())]);
        assert_eq!(set.states(), [State::Told]);
        assert!(!set.go(), "and not again without a change");
        *set.files.borrow_mut() = None;
        assert!(!set.go(), "nobody can say whether something has changed");
        std::fs::remove_dir_all(&set.dir).unwrap();
    }

    #[test]
    fn a_session_elsewhere_or_of_no_ticked_project_is_left_alone() {
        let mut set = Set::new("acts-elsewhere");
        let one = set.s.rows[0].clone();
        let other = crate::os::slashes(&set.dir.join("other").to_string_lossy());
        for (why, r) in [
            ("another machine", SessionInfo { machine: "m1".into(), ..one.clone() }),
            ("another folder", SessionInfo { cwd: other, ..one.clone() }),
            ("a program started it", SessionInfo { program: true, ..one.clone() }),
            ("in no terminal of Tether", SessionInfo { session_id: "two".into(), ..one.clone() }),
            ("it does not run", SessionInfo { live: None, ..one.clone() }),
        ] {
            set.s.rows = vec![r];
            assert!(!set.go(), "{why}");
        }
        set.s.rows = vec![one];
        for doing in [Doing::Works, Doing::Asks, Doing::Failed, Doing::Ended] {
            set.s.doing.insert("one".into(), doing);
            assert!(!set.go(), "{doing:?}");
        }
        set.s.doing.insert("one".into(), Doing::Rests);
        let bounds = Bounds { projects_open: vec![], ..set.all.bounds(&set.dir).unwrap() };
        set.all.keep(&set.dir, bounds::FILE, &bounds).unwrap();
        assert!(!set.go(), "its tick is gone");
        assert!(set.told.borrow().is_empty());
        std::fs::remove_dir_all(&set.dir).unwrap();
    }

    #[test]
    fn in_one_absence_there_is_an_end_to_it() {
        let set = Set::new("acts-many");
        let mut told = 0;
        for n in 0..40u64 {
            *set.files.borrow_mut() = Some(n.to_string());
            told += usize::from(set.go());
        }
        assert_eq!(told, EACH);
        // What did not go in counts as well.
        let set = Set::new("acts-not");
        set.takes.set(false);
        for n in 0..40u64 {
            *set.files.borrow_mut() = Some(n.to_string());
            assert!(!set.go());
        }
        assert_eq!(set.states(), [State::Not; EACH]);
        assert!(!set.at(NOW + 1), "and without a change not again either");
        // The person was here, and is gone again.
        let later = NOW + 2 * 3_600_000;
        set.takes.set(true);
        *set.files.borrow_mut() = Some("new".into());
        assert!(set.at(later));
        std::fs::remove_dir_all(&set.dir).unwrap();
    }

    #[test]
    fn off_in_the_middle_of_an_act() {
        let set = Set::new("acts-off");
        let read = |_: &SessionInfo, _: &str| {
            set.guard.give(vec![]);
            good()
        };
        let did = set.all.acts_once(&set.dir, &set.guard, &set.s, &[("t1".into(), "one".into())], GONE, NOW, &read, &|_| Some("one".into()), &|_, _, _| panic!("it was taken back")).unwrap();
        assert_eq!((did, set.states()), (None, vec![State::Not]));
        std::fs::remove_dir_all(&set.dir).unwrap();
    }

    #[test]
    fn the_journal_is_written_first() {
        let set = Set::new("acts-journal");
        let accepted = set.dir.join("accepted.json");
        // The disk takes nothing any more.
        let read = |_: &SessionInfo, _: &str| {
            std::fs::remove_file(&accepted).unwrap();
            std::fs::create_dir(&accepted).unwrap();
            std::fs::write(accepted.join("x"), "").unwrap();
            good()
        };
        let did = set.all.acts_once(&set.dir, &set.guard, &set.s, &[("t1".into(), "one".into())], GONE, NOW, &read, &|_| Some("one".into()), &|_, _, _| panic!("nobody could see it later"));
        assert!(did.is_err());
        std::fs::remove_dir_all(&set.dir).unwrap();
    }

    #[test]
    fn a_stop_counts_for_all_that_the_session_was_told() {
        let set = Set::new("acts-stop");
        assert!(set.go());
        *set.files.borrow_mut() = Some("two".into());
        assert!(set.go());
        let ptys = PtyManager::default();
        guards(&set, &ptys);
        assert!(set.all.stop_act(&set.dir, &ptys, 9).is_err());
        assert_eq!(set.all.stop_act(&set.dir, &ptys, 1), Ok(false));
        assert_eq!(set.states(), [State::Stopped; 2]);
        *set.files.borrow_mut() = Some("three".into());
        assert!(ptys.guard().stopped_in("one").is_some());
        let shown = set.all.acts(&Id::Varde, &set.dir, &ptys, &[("one".into(), "Write the\nparser".into())]).unwrap();
        assert_eq!((shown.len(), shown[0].n, shown[0].who.as_str(), shown[0].works), (2, 2, "Ada", false));
        assert_eq!(shown[0].title.as_deref(), Some("Write the parser"));
        assert!(set.all.acts(&Id::Keeper(ProjectId::new()), &set.dir, &ptys, &[]).unwrap().is_empty(), "a keeper shows its own project");
        let file = std::fs::read_to_string(set.dir.join(FILE)).unwrap();
        assert!(!file.contains("parser") && !file.contains("From Tether"), "no word of the session: {file}");
        std::fs::remove_dir_all(&set.dir).unwrap();
    }

    /// A guard that keeps what it knows, and has the session in a terminal.
    fn guards(set: &Set, ptys: &PtyManager) {
        ptys.guard().begin(&set.dir.join("files"));
        let file = set.dir.join("one.jsonl");
        ptys.guard().answer(Some("t1"), &serde_json::json!({ "starts": true, "session": "one", "file": file }), guard::Rest::default());
    }

    /// A Stop is over once the person writes there, also over a new start.
    #[test]
    fn a_stop_outlives_a_new_start_until_the_person_writes() {
        let set = Set::new("acts-again");
        assert!(set.go());
        let ptys = PtyManager::default();
        guards(&set, &ptys);
        assert_eq!(set.all.stop_act(&set.dir, &ptys, 1), Ok(false));
        let next = PtyManager::default();
        guards(&set, &next);
        for n in 0..2 {
            for guard in [ptys.guard(), next.guard()] {
                assert!(guard.stopped_in("one").is_some() && guard.gives("t1", "Go on.").is_err(), "{n}");
            }
            // Then Claude goes on by itself.
            let line = serde_json::json!({ "type": "user", "promptId": "a", "origin": { "kind": "task-notification" }, "timestamp": sessions::iso(shelf::now()), "message": { "content": "x" } });
            std::fs::write(set.dir.join("one.jsonl"), format!("{line}\n")).unwrap();
        }
        std::thread::sleep(Duration::from_millis(5));
        next.guard().entered("t1", false, guard::Key::Sends);
        next.guard().answer(Some("t1"), &serde_json::json!({ "prompt": "Mine.", "id": "b", "session": "one" }), guard::Rest::default());
        let line = serde_json::json!({ "type": "user", "promptId": "b", "origin": { "kind": "human" }, "timestamp": sessions::iso(shelf::now()), "message": { "content": "Mine." } });
        let had = std::fs::read_to_string(set.dir.join("one.jsonl")).unwrap();
        std::fs::write(set.dir.join("one.jsonl"), format!("{had}{line}\n")).unwrap();
        // Nothing asked the guard in that turn.
        assert!(next.guard().stopped_in("one").is_none() && next.guard().gives("t1", "Go on.").is_ok());
        std::fs::remove_dir_all(&set.dir).unwrap();
    }

    /// The Stop comes at each point of the way of one go-on. It is never lost, and it says which of the two came first.
    #[test]
    fn a_stop_at_every_point_of_the_way() {
        #[derive(Clone, Copy, Debug, PartialEq)]
        enum At {
            Look,
            Told,
            Given,
        }
        for at in [At::Look, At::Told, At::Given] {
            let set = Set::new("acts-way");
            // It has an older one to be stopped by.
            assert!(set.go());
            let ptys = PtyManager::default();
            guards(&set, &ptys);
            let guard = ptys.guard();
            guard.give(set.guard.rights());
            let did = std::thread::scope(|threads| {
                let stop = |now: At| {
                    if now == at {
                        threads.spawn(|| set.all.stop_act(&set.dir, &ptys, 1).unwrap());
                        while guard.stopped_in("one").is_none() {
                            std::thread::sleep(Duration::from_millis(1));
                        }
                        // It waits for what is under way here, however long that takes.
                        std::thread::sleep(Duration::from_millis(30));
                    }
                };
                let tell = |tab: &str, _: &str, words: &str| {
                    stop(At::Told);
                    let went = guard.gives(tab, words).is_ok();
                    assert_eq!(went, at == At::Given, "{at:?}");
                    stop(At::Given);
                    Some(went)
                };
                let sum = |_: &str| {
                    stop(At::Look);
                    Some("two".to_string())
                };
                set.all.acts_once(&set.dir, guard, &set.s, &[("t1".into(), "one".into())], GONE, NOW, &|_, _| good(), &sum, &tell).unwrap()
            });
            assert_eq!(did.is_some(), at == At::Given, "{at:?}");
            // What had gone does not begin, and nothing more is told.
            if at == At::Given {
                let mut what = serde_json::json!({ "prompt": go_on("Ada"), "id": "new", "session": "one" });
                assert_eq!(guard.answer(Some("t1"), &what, guard::Rest::default())["record"], true);
                what["seen"] = Value::Null;
                assert_eq!(guard.answer(Some("t1"), &what, guard::Rest::default())["block"], true);
            }
            let more = set.all.acts_once(&set.dir, guard, &set.s, &[("t1".into(), "one".into())], GONE, NOW, &|_, _| good(), &|_| Some("three".into()), &|_, _, _| panic!("it was stopped")).unwrap();
            assert_eq!(more, None);
            // Here no terminal says what became of the last one.
            let last = match at { At::Look => State::Not, At::Told => State::Before, At::Given => State::Stopped };
            assert_eq!(set.states(), [State::Stopped, last], "{at:?}");
            std::fs::remove_dir_all(&set.dir).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_look_at_the_files_runs_nothing() {
        let dir = temp_dir("acts-programs");
        let (at, program, ran) = (dir.join("work"), dir.join("program"), dir.join("program.ran"));
        std::fs::create_dir(&at).unwrap();
        git(&at, &["init", "-q"]);
        std::fs::write(at.join(".gitattributes"), "* filter=some.one\n").unwrap();
        std::fs::write(at.join("a"), "1").unwrap();
        git(&at, &["add", "."]);
        git(&at, &["commit", "-qm", "1"]);
        guard::leaves_a_mark(&program);
        guard::names_programs(&at, &program);
        std::fs::write(at.join("a"), "2").unwrap();
        let _ = std::process::Command::new("git").current_dir(&at).arg("status").output().unwrap();
        assert!(ran.exists(), "it runs where nothing is in the way");
        std::fs::remove_file(&ran).unwrap();
        std::fs::write(at.join("a"), "3").unwrap();
        assert!(files(at.to_str().unwrap()).is_some() && !ran.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
