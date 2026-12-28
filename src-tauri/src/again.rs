//! Sessions come back. What runs in Tether is written down while it runs. When Tether, or the
//! whole computer, went down without the person ending a session, the next Tether resumes it, and
//! one that was in the middle of its work is told to go on.
//!
//! A session leaves the list when the person closes its tab, stops it at a quit, or it ends by
//! itself. Nothing is resumed that runs somewhere already, or that has no conversation yet.
//!
//! The same look finds the ones that a usage limit has stopped; `carry` says what comes of them.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::carry::{At, Carry};
use crate::pty::{Doing, PtyManager};
use crate::types::PtySpec;
use crate::{machines, peer, remote, sessions};

/// Of the window, and of the service: both can run on one machine, each with terminals of its own.
pub const WINDOW: &str = "running.json";
pub const SERVICE: &str = "running-service.json";
const LOOK: Duration = Duration::from_secs(2);
/// Between two that come back: all at once is what a small computer went down with.
const APART: Duration = Duration::from_secs(4);
/// So often it is brought back without having run for `STEADY` in between.
pub(crate) const TRIES: u32 = 3;
pub(crate) const STEADY: u64 = 10 * 60;

/// What an interrupted session is told. It is Tether's own sentence and says so.
pub const GO_ON: &str = include_str!("../../src/go-on.txt");

/// What a session is told whose last answer broke off.
pub(crate) const REACHED: &str = "[From Tether, not typed by the person] Your last answer broke off because Claude's service could not be reached. It can be reached again. \
Go on where you stopped, and check first what was already done. This is no go-ahead for anything that still waits for the person.";

/// What a session is told that goes on after a limit.
pub(crate) fn moved_on(how: &str) -> String {
    include_str!("../../src/moved-on.txt").trim().replace("{how}", how)
}

/// What a session is told whose limit is over.
pub(crate) fn freed() -> String {
    moved_on("The limit is over.")
}

/// Sessions whose last answer broke off: how often they were told to go on, and when last.
#[derive(Default)]
struct Cut(HashMap<String, (usize, u64)>);

impl Cut {
    /// After so many seconds it is tried again; the last one holds from then on.
    const AFTER: [u64; 4] = [15, 60, 180, 600];
    /// About a day.
    const MOST: usize = 140;

    /// Whether to look at this one now.
    fn due(&mut self, id: &str, doing: Option<Doing>, at: u64) -> bool {
        match doing {
            Some(Doing::Failed) => {
                let (n, since) = *self.0.entry(id.into()).or_insert((0, at));
                n < Self::MOST && at.saturating_sub(since) >= Self::AFTER[n.min(Self::AFTER.len() - 1)]
            }
            // It tries: whether that helps shows in a moment.
            Some(Doing::Works) => false,
            _ => {
                self.0.remove(id);
                false
            }
        }
    }

    fn tried(&mut self, id: &str, at: u64) {
        let e = self.0.entry(id.into()).or_insert((0, at));
        *e = (e.0 + 1, at);
    }
}

/// Sessions that were seen at a limit: when they met it, and when it ends, in milliseconds.
#[derive(Default)]
struct Limited(HashMap<String, (u64, u64)>);

impl Limited {
    /// Over long enough that the account has room again, whatever the clocks say.
    const AFTER: u64 = 30_000;

    /// `now` stops where the last answer is a limit. True once, when one that was seen here has ended:
    /// one that was over before Tether looked may have been left on purpose.
    fn over(&mut self, id: &str, stop: Option<(u64, u64)>, now: u64) -> bool {
        match stop {
            Some((hit, ends)) if now < ends + Self::AFTER => {
                if now < ends {
                    self.0.insert(id.into(), (hit, ends));
                }
                false
            }
            Some(stop) => self.0.get(id) == Some(&stop),
            None => {
                self.0.remove(id);
                false
            }
        }
    }
}

/// What the page or the log hears of.
pub enum News {
    /// This terminal is there again.
    Back(String),
    /// The session in this terminal was at its limit, and goes on.
    Carried(String),
    /// One could not, and why.
    Stuck(String),
    /// One does not come back by itself: which, why, and what the person can do.
    Lost(String),
    /// One over ssh is not back yet, and its tab says why, see `ssh_back::stands`.
    Stands,
}

/// What of that the window has not shown yet: its page may not be there when it is said.
#[cfg(feature = "gui")]
static UNSAID: Mutex<Vec<String>> = Mutex::new(Vec::new());

#[cfg(feature = "gui")]
pub fn say_lost(line: String) {
    UNSAID.lock().unwrap_or_else(|e| e.into_inner()).push(line);
}

#[cfg(feature = "gui")]
#[tauri::command]
pub fn not_back(ptys: tauri::State<'_, PtyManager>) -> NotBack {
    NotBack { lines: std::mem::take(&mut *UNSAID.lock().unwrap_or_else(|e| e.into_inner())), stands: crate::ssh_back::stands(&ptys) }
}

/// `lines`: each is said once. `stands`: all there are.
#[cfg(feature = "gui")]
#[derive(serde::Serialize)]
pub struct NotBack {
    lines: Vec<String>,
    stands: Vec<crate::ssh_back::Stand>,
}

/// How often the ends of the conversations are read for a limit.
const LIMITS: Duration = Duration::from_secs(30);

/// The name of Claude's service can be found again. Nothing is sent to it.
fn online() -> bool {
    use std::net::ToSocketAddrs;
    ("api.anthropic.com", 443).to_socket_addrs().is_ok_and(|mut a| a.next().is_some())
}

/// The same asked on another machine, in sh. Where nothing there can say it, it counts as found.
pub(crate) fn online_in() -> &'static str {
    "o=yes
if command -v getent >/dev/null 2>&1; then getent hosts api.anthropic.com >/dev/null 2>&1 || o=no
elif command -v dscacheutil >/dev/null 2>&1; then [ -n \"$(dscacheutil -q host -a name api.anthropic.com 2>/dev/null)\" ] || o=no; fi
printf '@@N\\t%s\\n' \"$o\""
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Running {
    pub(crate) session: String,
    /// The name of its terminal. It comes back under it, so that a tab on another device finds it again.
    #[serde(default)]
    pub(crate) tab: String,
    /// The tab, as the page describes it.
    pub(crate) note: String,
    pub(crate) works: bool,
    #[serde(default)]
    pub(crate) tries: u32,
    /// When it was brought back last, in seconds since 1970.
    #[serde(default)]
    pub(crate) since: u64,
}

/// Why one cannot come back at this moment, though it may soon.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Waits {
    /// It is on its way to another machine, or was when the connection broke.
    Moves,
    /// Its old Claude runs outside of any terminal here. That one, or the Tether before, went a moment
    /// ago, and it may only be ending.
    Ends,
}

/// Longer than Claude takes to end. After that it is somebody's who goes on with it.
const ENDING: Duration = Duration::from_secs(10);

fn waits(ptys: &PtyManager, id: &str, later: &Later) -> Option<Waits> {
    if crate::moving::on_its_way(id) == Some(true) {
        return Some(Waits::Moves);
    }
    let ends = !sessions::local_live_pids(id).is_empty() && !ptys.has_session(id);
    (ends && later.since(id, Waits::Ends) < ENDING).then_some(Waits::Ends)
}

/// Those that wait, since when, and when they were looked at last. They hold up nothing: others come
/// back meanwhile, and the limits are looked after.
#[derive(Default)]
struct Later(HashMap<String, (Waits, Instant, Instant)>);

impl Later {
    /// The first whose turn it is.
    fn next(&self, lost: &[Running]) -> Option<usize> {
        let every = |why: &Waits| if *why == Waits::Moves { Duration::from_secs(30) } else { LOOK };
        lost.iter().position(|r| self.0.get(&r.session).is_none_or(|(why, _, looked)| looked.elapsed() >= every(why)))
    }

    /// Nobody else is left.
    fn all(&self, lost: &[Running]) -> bool {
        lost.iter().all(|r| self.0.contains_key(&r.session))
    }

    fn since(&self, id: &str, why: Waits) -> Duration {
        self.0.get(id).filter(|w| w.0 == why).map_or(Duration::ZERO, |w| w.1.elapsed())
    }

    /// True: it did not wait for this yet.
    fn put(&mut self, id: &str, why: Waits) -> bool {
        let now = Instant::now();
        let since = self.0.get(id).filter(|w| w.0 == why).map(|w| w.1);
        self.0.insert(id.into(), (why, since.unwrap_or(now), now));
        since.is_none()
    }
}

pub(crate) struct End {
    /// Tether ends, and the terminals with it: that they go now says nothing about what the person wants.
    pub(crate) closing: bool,
    /// Those that are still to come back.
    pub(crate) left: Vec<Running>,
}

impl End {
    pub(crate) const fn new() -> End {
        End { closing: false, left: Vec::new() }
    }
}

/// Held while the list is written, so that nothing is written after the end.
static END: Mutex<End> = Mutex::new(End::new());

static FILE: OnceLock<PathBuf> = OnceLock::new();

pub(crate) fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

pub(crate) fn read(at: &Path) -> Vec<Running> {
    std::fs::read(at).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Lists of a Tether that this one took the place of, still to be taken in, and what stood there.
static INHERITED: Mutex<Vec<(PathBuf, Vec<Running>)>> = Mutex::new(Vec::new());

/// This Tether has the terminals of the one that wrote the list `name`, and looks after its
/// sessions from now on. Left there, one that the person closes here would come back with it.
/// Called before anybody can ask for one of them.
pub fn inherit(ptys: &PtyManager, name: &str) {
    let from = machines::config_dir().join(name);
    let all = coming(ptys, &from);
    INHERITED.lock().unwrap_or_else(|e| e.into_inner()).push((from, all));
    crate::ssh_back::inherit(ptys, if name == WINDOW { crate::ssh_back::WINDOW } else { crate::ssh_back::SERVICE });
}

/// The list in `at`. Its terminals are expected from now on: only one that is comes back.
pub(crate) fn coming(ptys: &PtyManager, at: &Path) -> Vec<Running> {
    let all = read(at);
    all.iter().filter(|r| !r.tab.is_empty()).for_each(|r| ptys.expect(&r.tab));
    all
}

/// Adds what `more` has besides `lost`. Those that run are left out later, by `bring`.
pub(crate) fn take_in(ptys: &PtyManager, more: Vec<Running>, lost: &mut Vec<Running>) {
    for r in more {
        match lost.iter().find(|l| l.session == r.session) {
            None => lost.push(r),
            // It comes back once, in the other terminal.
            Some(l) if l.tab != r.tab => ptys.give_up(&r.tab),
            Some(_) => {}
        }
    }
}

/// Takes out those that run by now: the person opened them, or they were kept over a quit. From
/// here on they end like any other, and one that the person ends does not come back.
pub(crate) fn leave_out(ptys: &PtyManager, known: &HashMap<String, Running>, lost: &mut Vec<Running>) {
    lost.retain(|l| {
        let runs = known.values().any(|k| k.session == l.session);
        if runs {
            ptys.give_up(&l.tab);
        }
        !runs
    });
}

pub(crate) fn lock(m: &Mutex<End>) -> MutexGuard<'_, End> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// What is still to come back now.
fn wait_for(lost: &[Running]) {
    let mut end = lock(&END);
    if !end.closing {
        end.left = lost.to_vec();
    }
}

/// `write`, unless Tether is closing. False: it is.
fn note(end: &Mutex<End>, at: &Path, all: &[Running]) -> Result<bool, String> {
    let end = lock(end);
    if end.closing {
        return Ok(false);
    }
    write(at, all).map(|()| true)
}

/// Of the list only those that had not come back yet and that `stays` keeps are left.
pub(crate) fn close(end: &Mutex<End>, at: Option<&Path>, stays: impl Fn(&Running) -> bool) {
    let mut end = lock(end);
    end.closing = true;
    end.left.retain(stays);
    let Some(at) = at else { return };
    if end.left.is_empty() {
        let _ = std::fs::remove_file(at);
    } else if let Err(e) = write(at, &end.left) {
        eprintln!("sessions that were still to come back could not be written down: {e}");
    }
}

/// Whole or not at all: this file matters most when the power goes.
pub(crate) fn write(at: &Path, all: &[Running]) -> Result<(), String> {
    crate::peer::store::write_private(at, &serde_json::to_vec(all).map_err(|e| e.to_string())?)
}

/// The person stops everything: what ran does not come back. Those that had not come back yet were not
/// there to be stopped, and wait for the next Tether.
pub fn forget(ptys: &PtyManager) {
    // One may run though its turn has not come: the person was quicker.
    let stays = |r: &Running| !ptys.has_session(&r.session) && sessions::local_live_pids(&r.session).is_empty();
    close(&END, FILE.get().map(PathBuf::as_path), stays);
    crate::ssh_back::forget(ptys);
}

/// Tether goes down for another reason: what ran comes back.
pub fn closing() {
    lock(&END).closing = true;
    crate::ssh_back::closing();
}

/// The arguments that bring this session back: those of its tab, without what chose or started
/// the conversation then.
fn resume_args(args: &[String], id: &str) -> Vec<String> {
    let mut out = vec!["--resume".to_string(), id.to_string()];
    let mut it = args.iter().take_while(|a| *a != "--").peekable();
    while let Some(a) = it.next() {
        let name = a.split_once('=').map_or(a.as_str(), |(n, _)| n);
        match name {
            "--fork-session" | "--continue" | "-c" => {}
            // With `--teleport` a cloud session came here; it is a conversation of this machine since.
            "--resume" | "-r" | "--session-id" | "--teleport" => {
                if name == a && it.peek().is_some_and(|v| !v.starts_with('-')) {
                    it.next();
                }
            }
            _ => out.push(a.clone()),
        }
    }
    out
}

/// A session from the description of its tab: what resumes it, and the description it has then.
/// None: a description this build cannot read.
pub(crate) fn resumed(note: &str, session: &str) -> Option<(PtySpec, Value)> {
    let mut note: Value = serde_json::from_str(note).ok()?;
    let mut spec: PtySpec = {
        let mut s = note["spec"].clone();
        // A paired device that opened it here calls this machine by its key.
        s["machine"] = "local".into();
        s["cols"] = 120.into();
        s["rows"] = 36.into();
        serde_json::from_value(s).ok()?
    };
    let args = resume_args(spec.args.as_deref().unwrap_or_default(), session);
    note["spec"]["args"] = serde_json::to_value(&args).ok()?;
    // Also what it may do without asking: the person wants it to go on as it was opened.
    spec.args = Some(args);
    Some((spec, note))
}

/// The session is told this as it starts. Its tab does not remember it.
pub(crate) fn told(spec: &mut PtySpec, words: &str) {
    spec.args.get_or_insert_default().extend(["--".to_string(), words.trim().to_string()]);
    spec.by = Some(crate::guard::By::Nobody);
}

fn back(r: &Running) -> Option<(PtySpec, String)> {
    let (mut spec, note) = resumed(&r.note, &r.session)?;
    if r.works {
        told(&mut spec, GO_ON);
    }
    Some((spec, note.to_string()))
}

/// Claude in a terminal of this machine, whoever opened it. Over ssh it runs on another one.
fn runs_here(note: &str) -> bool {
    let machine = |n: Value| n["spec"]["machine"].as_str().is_some_and(|m| m == "local" || peer::id_of(m).is_some());
    crate::pty::claude_title(note).is_some() && serde_json::from_str(note).is_ok_and(machine)
}

/// The tab was opened to resume this session here.
pub(crate) fn resumes(note: &str, session: &str) -> bool {
    let args = |n: Value| serde_json::from_value::<Vec<String>>(n["spec"]["args"].clone()).ok();
    runs_here(note) && serde_json::from_str(note).ok().and_then(args).is_some_and(|a| remote::resumed_id(&a) == Some(session))
}

/// What runs now, from what the terminals say. `before` keeps what a look alone does not tell.
fn seen(ptys: &PtyManager, before: &HashMap<String, Running>, at: u64) -> Option<HashMap<String, Running>> {
    // None: the terminals are on their way to the next Tether.
    let there = ptys.list_settled()?;
    let live = sessions::running_here();
    let mut out = HashMap::new();
    for t in there {
        if !runs_here(&t.note) {
            continue;
        }
        let was = before.get(&t.id);
        let doing = ptys.doing(&t.id);
        if doing == Some(Doing::Ended) {
            // By itself: the person left it, or the page brings it back in its own tab.
            continue;
        }
        let own = HashSet::from([t.pid.unwrap_or(0)]);
        let session = live.iter().find(|(pid, _)| Some(*pid) == t.pid).or_else(|| live.iter().find(|(pid, _)| t.pid.is_some() && remote::descends_from(*pid, &own))).map(|(_, s)| s.clone());
        // Not in the registry for a moment, as at the very start: what is known stays.
        let Some(session) = session.or_else(|| was.map(|w| w.session.clone())) else { continue };
        let old = was.filter(|w| w.session == session);
        let steady = old.is_some_and(|o| at.saturating_sub(o.since) > STEADY);
        // What runs beside its prompt would be lost with it, and so counts as work.
        let beside = ptys.beside(&t.id) == Some(true);
        out.insert(
            t.id.clone(),
            Running {
                tab: t.id,
                works: beside || doing.map_or(old.is_some_and(|o| o.works), |d| matches!(d, Doing::Works | Doing::Failed)),
                tries: old.filter(|_| !steady).map_or(0, |o| o.tries),
                since: old.map_or(at, |o| o.since),
                session,
                note: t.note,
            },
        );
    }
    Some(out)
}

/// Words that make a session work again go to one at a time: all at once is too much for a small computer.
#[derive(Default)]
struct Turn(Option<Instant>);

impl Turn {
    fn free(&self) -> bool {
        self.0.is_none_or(|t| t.elapsed() >= APART)
    }

    /// `told`: this one was given words just now.
    fn took(&mut self, told: bool) -> bool {
        if told {
            self.0 = Some(Instant::now());
        }
        told
    }
}

/// Writes down what runs for as long as Tether does, and first brings back what the last one lost.
pub fn keep(ptys: PtyManager, name: &str, tell: impl Fn(News) + Send + 'static) {
    let at = FILE.get_or_init(|| machines::config_dir().join(name)).clone();
    // Now, before a tab on another device asks for one.
    let mut lost = coming(&ptys, &at);
    wait_for(&lost);
    let _ = std::thread::Builder::new().name("again".into()).spawn(move || {
        // Work under way first.
        lost.sort_by_key(|r| !r.works);
        let mut known: HashMap<String, Running> = HashMap::new();
        let mut written: Option<Vec<Running>> = None;
        let mut wait = Duration::ZERO;
        let mut cut = Cut::default();
        let mut limited = Limited::default();
        let mut carry = Carry::default();
        let mut looked = Instant::now();
        let mut pause = LIMITS;
        let mut taken: Vec<PathBuf> = Vec::new();
        let mut turn = Turn::default();
        let mut later = Later::default();
        loop {
            for (from, more) in std::mem::take(&mut *INHERITED.lock().unwrap_or_else(|e| e.into_inner())) {
                take_in(&ptys, more, &mut lost);
                taken.push(from);
            }
            wait_for(&lost);
            // Those still to come stay on the list: this Tether may go down too.
            if let Some(next) = later.next(&lost).filter(|_| wait.is_zero()) {
                let mut r = lost.remove(next);
                if let Some(why) = waits(&ptys, &r.session, &later) {
                    if later.put(&r.session, why) {
                        eprintln!("session {} comes back later: {}", r.session, if why == Waits::Moves { "it is on its way to another machine" } else { "it may still be ending" });
                    }
                    lost.push(r);
                    continue;
                }
                later.0.remove(&r.session);
                let tries = r.tries;
                match bring(&ptys, &mut r, &at, known.values().chain(&lost)) {
                    Ok(Some(id)) => {
                        tell(News::Back(id.clone()));
                        known.insert(id, r);
                        wait = APART;
                    }
                    // It is nobody's to wait for any more.
                    Ok(None) => ptys.give_up(&r.tab),
                    Err(e) => {
                        eprintln!("session {} did not come back: {e}", r.session);
                        // It was tried: again after the others, until it has been too often.
                        if r.tries > tries && r.tries < TRIES {
                            lost.push(r);
                            wait = APART;
                        } else {
                            ptys.give_up(&r.tab);
                            tell(News::Lost(lost_line(&r, &e)));
                        }
                    }
                }
                wait_for(&lost);
                if wait.is_zero() {
                    continue;
                }
            }
            std::thread::sleep(LOOK);
            wait = wait.saturating_sub(LOOK);
            if lock(&END).closing {
                return;
            }
            let Some(all) = seen(&ptys, &known, now()) else { continue };
            // Again: they may have been ended while it looked.
            if lock(&END).closing {
                return;
            }
            known = all;
            leave_out(&ptys, &known, &mut lost);
            later.0.retain(|id, _| lost.iter().any(|r| r.session == *id));
            for (id, r) in &known {
                if cut.due(id, ptys.doing(id), now()) && turn.free() {
                    // Not where a draft stands, and not after a limit or a sign-in.
                    if ptys.held(id).is_none() && sessions::cut_off(&r.session) && online() {
                        turn.took(ptys.nudge(id, REACHED));
                    }
                    cut.tried(id, now());
                }
            }
            cut.0.retain(|id, _| known.contains_key(id));
            // What was lost comes back first.
            if looked.elapsed() >= pause && later.all(&lost) {
                (looked, pause) = (Instant::now(), LIMITS);
                let mut stopped = Vec::new();
                for (id, r) in known.iter().filter(|(id, _)| ptys.doing(id) != Some(Doing::Works)) {
                    let stop = sessions::stopped(&r.session);
                    // One where a draft stands, or that asks something, is left to the person.
                    let over = limited.over(id, stop.and_then(|(hit, ends)| Some((hit, ends?))), now() * 1000);
                    if over && !turn.free() {
                        // The next one soon, but not at once.
                        pause = APART;
                    } else if over && turn.took(ptys.nudge(id, &freed())) {
                        limited.0.remove(id);
                    } else if let Some(stop) = stop {
                        stopped.push(At { tab: id, session: &r.session, note: &r.note, stop });
                    }
                }
                limited.0.retain(|id, _| known.contains_key(id));
                if let Some(c) = carry.round(&ptys, &stopped, now() * 1000) {
                    // The next one soon, but not at once.
                    (pause, wait) = (APART, APART);
                    if let Some(why) = c.failed {
                        tell(News::Stuck(why));
                        // It had ended by then, and nothing took its place: it comes back like one that was lost.
                        if let Some(r) = known.get(&c.tab).filter(|_| ptys.pid(&c.tab).is_none()) {
                            ptys.expect(&c.tab);
                            lost.push(Running { note: c.note, works: true, ..r.clone() });
                        }
                    } else {
                        tell(News::Carried(c.tab));
                    }
                }
            }
            let mut list: Vec<Running> = known.values().cloned().chain(lost.iter().cloned()).collect();
            list.sort_by(|a, b| a.session.cmp(&b.session));
            if written.as_ref() != Some(&list) {
                match note(&END, &at, &list) {
                    Ok(true) => written = Some(list),
                    // It looked and exchanged for a while, and the person has stopped everything since.
                    Ok(false) => return,
                    Err(e) => {
                        eprintln!("what runs could not be written down: {e}");
                        continue;
                    }
                }
            }
            // Not before it stands here.
            for from in taken.drain(..) {
                let _ = std::fs::remove_file(from);
            }
        }
    });
}

/// What the person can do about one that does not come back.
const BY_HAND: &str = "To go on with it, open it from the list of sessions.";

pub(crate) fn lost_line(r: &Running, why: &str) -> String {
    let title = crate::pty::claude_title(&r.note).unwrap_or_else(|| r.session.clone());
    format!("\"{title}\" did not come back: {why}")
}

/// Ok(None): it is not to come back, and nothing is lost by that. An error says why, and what to do.
fn bring<'a>(ptys: &PtyManager, r: &mut Running, at: &Path, rest: impl Iterator<Item = &'a Running>) -> Result<Option<String>, String> {
    // Kept over an update or a quit, or opened somewhere else meanwhile, or moved to another machine.
    if !sessions::local_live_pids(&r.session).is_empty() || crate::moving::went(&r.session) || !sessions::has_conversation(&r.session) {
        return Ok(None);
    }
    // Exchanged just before the Tether before this one let go of it: it runs, and has not said so yet.
    if ptys.has_session(&r.session) {
        return Ok(None);
    }
    if crate::moving::on_its_way(&r.session).is_some() {
        // Never by itself: it may go on over there.
        return Err("it was on its way to another machine, and nobody has said whether it arrived. Look there first. Only if it is not there, open it here from the list of sessions.".into());
    }
    if r.tries >= TRIES {
        return Err(format!("it went down {TRIES} times in a row. {BY_HAND}"));
    }
    let Some((spec, tab)) = back(r) else { return Err(format!("the description of its tab cannot be read. {BY_HAND}")) };
    if !Path::new(&spec.cwd).is_dir() {
        return Err(format!("its folder {} is gone. When the folder is there again, open it from the list of sessions.", spec.cwd));
    }
    let by_hand = |e: String| format!("{}. {BY_HAND}", e.trim_end_matches('.'));
    r.tries += 1;
    r.since = now();
    r.note.clone_from(&tab);
    // Before it starts, so that one which takes the computer down is counted.
    let all: Vec<Running> = std::iter::once(r.clone()).chain(rest.cloned()).collect();
    if !note(&END, at, &all)? {
        return Ok(None);
    }
    if r.tab.is_empty() {
        // Written down by a Tether that did not note it.
        r.tab = ptys.open_unseen(spec, tab).map_err(by_hand)?;
        return Ok(Some(r.tab.clone()));
    }
    let id = ptys.open_expected(&r.tab, spec, tab).map_err(by_hand)?;
    if let Some(id) = &id {
        r.tab.clone_from(id);
    }
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn a_tab_comes_back_as_its_own_session() {
        assert_eq!(resume_args(&words("--model opus --session-id x -c -- do this"), "me"), words("--resume me --model opus"));
        assert_eq!(resume_args(&words("--resume old --fork-session --effort high"), "me"), words("--resume me --effort high"));
        assert_eq!(resume_args(&words("--resume=old -r"), "me"), words("--resume me"));
        assert_eq!(resume_args(&words("--teleport session_01X --model opus"), "me"), words("--resume me --model opus"));
        assert_eq!(resume_args(&[], "me"), words("--resume me"));
    }

    #[test]
    fn one_that_another_device_opened_comes_back_here() {
        let note = r#"{"v":1,"pane":"claude","key":"k","title":"T","spec":{"machine":"peer:abc","kind":"claude","cwd":"/w","envConfigDir":null,"args":[]}}"#;
        let (spec, kept) = back(&Running { session: "me".into(), tab: "pty-1".into(), note: note.into(), works: false, tries: 0, since: 0 }).unwrap();
        assert_eq!(spec.machine, "local");
        assert!(kept.contains("peer:abc"), "the page here still knows that it is not a tab of its own");
    }

    #[test]
    fn it_goes_on_with_the_permissions_it_was_opened_with() {
        for mode in ["--dangerously-skip-permissions", "--permission-mode=acceptEdits", "--permission-mode auto", "--permission-mode plan"] {
            let mode = words(mode);
            let note = serde_json::json!({ "pane": "claude", "key": "k", "title": "T", "spec": { "machine": "local", "kind": "claude", "cwd": "/w", "args": mode } }).to_string();
            let (spec, after) = resumed(&note, "me").unwrap();
            let args = spec.args.unwrap();
            assert_eq!(args, [words("--resume me"), mode].concat());
            assert_eq!(after["spec"]["args"], serde_json::json!(args));
        }
    }

    #[test]
    fn the_list_of_another_tether_is_taken_in_once() {
        let dir = std::env::temp_dir().join(format!("tether-inherit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let one = |id: &str, tab: &str| Running { session: id.into(), tab: tab.into(), note: String::new(), works: false, tries: 0, since: 0 };
        write(&dir.join(WINDOW), &[one("b", "pty-1-1"), one("c", "")]).unwrap();
        write(&dir.join(SERVICE), &[one("a", "pty-2-1"), one("b", "pty-2-2"), one("d", "pty-2-3")]).unwrap();
        let ptys = PtyManager::default();
        let mut lost = coming(&ptys, &dir.join(WINDOW));
        let more = coming(&ptys, &dir.join(SERVICE));
        let tabs = ["pty-1-1", "pty-2-1", "pty-2-2", "pty-2-3"];
        assert!(tabs.iter().all(|t| ptys.expected(t)), "or it would not come back");
        // Closed from another device before its turn.
        ptys.kill("pty-2-3").unwrap();
        take_in(&ptys, more, &mut lost);
        assert!(coming(&ptys, &dir.join("none.json")).is_empty());
        assert_eq!(lost.iter().map(|r| r.session.as_str()).collect::<Vec<_>>(), ["b", "c", "a", "d"]);
        assert_eq!(tabs.map(|t| ptys.expected(t)), [true, true, false, false]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn one_that_was_opened_by_hand_waits_no_more() {
        let one = |id: &str, tab: &str| Running { session: id.into(), tab: tab.into(), note: String::new(), works: true, tries: 0, since: 0 };
        let ptys = PtyManager::default();
        let mut lost = vec![one("a", "pty-1-1"), one("b", "pty-1-2")];
        lost.iter().for_each(|r| ptys.expect(&r.tab));
        leave_out(&ptys, &HashMap::from([("pty-9-1".to_string(), one("b", "pty-9-1"))]), &mut lost);
        assert_eq!(lost, [one("a", "pty-1-1")]);
        assert!(ptys.expected("pty-1-1") && !ptys.expected("pty-1-2"));
    }

    #[test]
    fn one_that_waits_holds_up_nobody() {
        let one = |id: &str| Running { session: id.into(), tab: String::new(), note: r#"{"title":"Gate","spec":{"kind":"claude"}}"#.into(), works: true, tries: 0, since: 0 };
        let (lost, mut later) = (vec![one("a"), one("b")], Later::default());
        assert!(later.next(&lost) == Some(0) && !later.all(&lost));
        assert!(later.put("a", Waits::Moves) && !later.put("a", Waits::Moves), "it is said once");
        assert!(later.next(&lost) == Some(1) && !later.all(&lost));
        assert!(later.put("b", Waits::Ends));
        // Nobody's turn, and what else is to be done goes on.
        assert!(later.next(&lost).is_none() && later.all(&lost) && later.all(&[]));
        std::thread::sleep(LOOK);
        assert_eq!(later.next(&lost), Some(1), "one that ends is looked at soon, one that moves seldom");
        assert!(later.since("b", Waits::Ends) >= LOOK && later.since("b", Waits::Moves).is_zero());
        assert!(later.put("b", Waits::Moves) && later.since("b", Waits::Moves) < LOOK);
        assert_eq!(lost_line(&lost[0], "why."), "\"Gate\" did not come back: why.");
    }

    #[test]
    fn only_one_that_worked_is_told_to_go_on() {
        let note = r#"{"v":1,"pane":"claude","key":"k","title":"T","calls":true,"spec":{"machine":"local","kind":"claude","cwd":"/w","envConfigDir":"/a","args":["--","Build it"]}}"#;
        let mut r = Running { session: "me".into(), tab: String::new(), note: note.into(), works: true, tries: 0, since: 0 };
        let (spec, after) = back(&r).unwrap();
        // After a crash or an update it is known again who started it.
        let (d, g) = (std::env::temp_dir().join(format!("tether-again-began-{}", std::process::id())), crate::guard::Guard::default());
        std::fs::create_dir_all(&d).unwrap();
        g.at_home_in(&d);
        assert!(!g.first(&spec).kept);
        std::fs::write(d.join("began.json"), r#"{"sessions":["me"]}"#).unwrap();
        assert!(g.first(&spec).kept);
        std::fs::remove_dir_all(&d).unwrap();
        assert_eq!(spec.args.unwrap(), ["--resume", "me", "--", GO_ON.trim_end()]);
        assert_eq!((spec.cwd.as_str(), spec.env_config_dir.as_deref()), ("/w", Some("/a")));
        // The next start of the same tab does not say it again.
        let after: Value = serde_json::from_str(&after).unwrap();
        assert_eq!(after["spec"]["args"], serde_json::json!(["--resume", "me"]));
        assert_eq!((&after["key"], &after["calls"]), (&Value::from("k"), &Value::from(true)));
        r.works = false;
        assert_eq!(back(&r).unwrap().0.args.unwrap(), ["--resume", "me"]);
        r.note = "x".into();
        assert!(back(&r).is_none());
    }

    #[test]
    fn one_that_a_paired_device_opened_is_one_of_this_machine() {
        let key = iroh::SecretKey::generate().public();
        let note = |machine: &str| format!(r#"{{"v":1,"pane":"claude","key":"k","title":"T","spec":{{"machine":"{machine}","kind":"claude","cwd":"/w","args":[]}}}}"#);
        let far = note(&peer::machine_id(&key));
        assert!(runs_here(&note("local")) && runs_here(&far) && !runs_here(&note("devvm")) && !runs_here("x"));
        assert!(!runs_here(&far.replace("\"args\":[]", "\"args\":[\"auth\",\"login\"]")), "a sign-in is no session");
        let r = Running { session: "me".into(), tab: String::new(), note: far.clone(), works: false, tries: 0, since: 0 };
        let (spec, after) = back(&r).unwrap();
        assert_eq!(spec.machine, "local");
        // Its opener finds its own name for this machine again.
        let of = |n: &str| serde_json::from_str::<Value>(n).unwrap()["spec"]["machine"].clone();
        assert_eq!(of(&after), of(&far));
    }

    #[test]
    fn a_cut_off_session_is_tried_again_ever_more_slowly() {
        let mut c = Cut::default();
        let f = Some(Doing::Failed);
        assert!(!c.due("a", f, 100) && !c.due("a", f, 114) && c.due("a", f, 115));
        c.tried("a", 115);
        assert!(!c.due("a", Some(Doing::Works), 116) && !c.due("a", f, 174) && c.due("a", f, 175));
        for _ in 0..9 {
            c.tried("a", 1000);
        }
        assert!(!c.due("a", f, 1599) && c.due("a", f, 1600));
        // An answer that came through ends it.
        assert!(!c.due("a", Some(Doing::Rests), 1601) && !c.due("a", f, 1602) && c.due("a", f, 1617));
    }

    #[test]
    fn a_limit_that_was_seen_ends_once() {
        let mut l = Limited::default();
        let stop = Some((5_000, 100_000));
        assert!(!l.over("a", stop, 200_000), "over before Tether looked");
        assert!(!l.over("a", stop, 50_000) && !l.over("a", stop, 100_001) && l.over("a", stop, 130_000));
        assert!(l.over("a", stop, 131_000), "until it could be told");
        assert!(!l.over("a", Some((140_000, 900_000)), 150_000) && !l.over("a", None, 160_000));
        assert!(!l.over("a", Some((140_000, 900_000)), 950_000), "it was answered since");
        assert!(freed().contains("The limit is over.") && !freed().contains('{'));
    }

    #[test]
    fn nothing_is_written_down_once_the_person_has_stopped_everything() {
        let d = crate::machines::tests::temp_dir("again-stopped");
        let (at, end) = (d.join(WINDOW), Mutex::new(End { closing: false, left: Vec::new() }));
        let r = Running { session: "me".into(), tab: String::new(), note: "{}".into(), works: true, tries: 0, since: 5 };
        assert_eq!(note(&end, &at, std::slice::from_ref(&r)), Ok(true));
        close(&end, Some(&at), |_| true);
        assert_eq!(note(&end, &at, &[r]), Ok(false));
        assert!(!at.exists(), "they would come back");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn one_that_was_exchanged_is_known_by_its_tab() {
        let note = |args: &str| format!(r#"{{"v":1,"pane":"claude","key":"k","title":"T","spec":{{"machine":"local","kind":"claude","cwd":"/w","args":{args}}}}}"#);
        assert!(resumes(&note(r#"["--resume","me","--model","opus"]"#), "me"));
        assert!(!resumes(&note(r#"["--resume","other"]"#), "me") && !resumes(&note(r#"["--session-id","me"]"#), "me") && !resumes("x", "me"));
    }

    #[test]
    fn one_that_had_not_come_back_yet_outlives_a_quit() {
        let d = crate::machines::tests::temp_dir("again-left");
        let at = d.join(WINDOW);
        let r = |id: &str| Running { session: id.into(), tab: String::new(), note: "{}".into(), works: true, tries: 1, since: 5 };
        let end = Mutex::new(End { closing: false, left: vec![r("me"), r("opened by hand")] });
        assert_eq!(note(&end, &at, &[r("ran"), r("me"), r("opened by hand")]), Ok(true));
        close(&end, Some(&at), |r| r.session == "me");
        assert_eq!(read(&at), [r("me")]);
        close(&end, Some(&at), |_| false);
        assert!(!at.exists());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn one_at_a_time_is_told_to_go_on() {
        let mut t = Turn::default();
        assert!(t.free() && !t.took(false) && t.free(), "nobody was told");
        assert!(t.took(true) && !t.free());
        t.0 = std::time::Instant::now().checked_sub(APART);
        assert!(t.free());
    }

    #[test]
    fn a_broken_or_missing_list_is_an_empty_one() {
        let d = crate::machines::tests::temp_dir("again");
        let at = d.join(WINDOW);
        assert!(read(&at).is_empty());
        std::fs::write(&at, "[{").unwrap();
        assert!(read(&at).is_empty());
        let r = Running { session: "me".into(), tab: String::new(), note: "{}".into(), works: true, tries: 2, since: 5 };
        write(&at, std::slice::from_ref(&r)).unwrap();
        assert_eq!(read(&at), [r]);
    }
}
