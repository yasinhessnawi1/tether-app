//! Who began a turn. Claude does not say it, so Tether goes by what it has seen itself: what it typed, and
//! for whom, and an Enter of the person. Everything about it stands in this table; the first row that fits counts.
//!
//! | what is known of a prompt                                      | whose     |
//! |----------------------------------------------------------------|-----------|
//! | 1 it has words of a persona, also with others around them      | persona's |
//! |   (`laid` says how those are known, and until when)            |           |
//! | 2 it has words that the person sent                            | person's  |
//! | 3 words of a persona are on their way                          | persona's |
//! | 4 the person has sent something, not into a persona's turn,    | person's  |
//! |   and it has no words that Tether sent for nobody              |           |
//! | 5 the turn before it was a persona's                           | persona's |
//! | 6 nothing of this: a background task, a timer, another session | nobody's  |
//!
//! One of a persona does not begin where nobody is asked for permission. One that begins is remembered with its
//! session, so row 5 holds wherever that goes on. A command whose prompt nobody has heard of, as when no Tether
//! was there, goes by rows 3, 5 and 6.
//!
//! Known not to be seen: the person writes in a terminal, Claude takes it into the turn that runs, and the next
//! turn starts itself within moments after that one. Its words do not say so, and by row 4 it is the person's.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::laid::{is_machine, Laid};
use crate::shelf::now;

/// So long after it was sent something can be the next prompt, whatever its words are. In milliseconds, as all here.
const NEAR: u64 = 30_000;
/// The same after an Enter where nothing had been typed. It takes what Claude suggests, or does nothing.
const BARE: u64 = 3_000;
/// The first message waits so long for its session to start, and one of a persona for the end of a turn of which
/// nobody knows whether it runs.
const LONG: u64 = 3_600_000;
/// So long the same words are still known.
const WORDS: u64 = 600_000;
/// After so long at its prompt nothing waits in Claude any more.
const QUIET: u64 = 2_000;
/// So many of them in one terminal.
const SENT: usize = 32;
/// So many turns of one session are remembered. A helper of an older one may still work.
const TURNS: usize = 16;
/// So many sessions are remembered whose last turn was a persona's.
const SESSIONS: usize = 200;
/// Claude asks for permission in these, or has its own check. Any other one is taken for one without.
const ASKS: &[&str] = &["default", "acceptEdits", "plan", "dontAsk", "auto"];
const FILE: &str = "guard.json";

/// The one with the least rights first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum By {
    Persona,
    #[default]
    Nobody,
    Owner,
}

/// What a program is started with.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct First {
    pub words: Option<String>,
    pub by: By,
    /// The session that goes on in it.
    pub session: Option<String>,
    /// A persona started that session, now or before.
    pub kept: bool,
}

impl First {
    pub(crate) fn of(spec: &crate::types::PtySpec) -> First {
        let args = spec.args.as_deref().unwrap_or_default();
        let words = args.iter().position(|a| a == "--").map(|n| args[n + 1..].join(" "));
        let by = spec.by.unwrap_or_default();
        First { words, by, session: crate::remote::resumed_id(args).map(String::from), kept: by == By::Persona }
    }
}

/// How the person sent what they typed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Key {
    Sends,
    /// Nothing had been typed.
    Bare,
    /// What waits in Claude already goes at once.
    Now,
}

/// What a terminal says of its turns.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Rest {
    /// None: not known.
    pub works: Option<bool>,
    /// When it came to rest last.
    pub rested: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mark {
    /// Test or dev.
    Test,
    Production,
}

/// By the words of the command, or "branch main".
pub type Marks = BTreeMap<String, Mark>;

/// What the person has given for a project.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Right {
    pub project: String,
    /// When.
    pub at: u64,
    /// Worktrees of what lies here belong to it wherever they are.
    pub folders: Vec<PathBuf>,
    /// Their repository of it, see `git::Place`.
    pub own: Option<String>,
    /// A persona may set sessions going that ask for no permission.
    pub unasked: bool,
    /// A persona may tell a session here to go on while the person is away, see `persona::acts`.
    #[serde(default)]
    pub goes: bool,
    /// Where each branch and each deploy goes, as the person has said it. What does not stand here waits.
    pub marks: Marks,
    /// It ended because Tether started again, and this was the repository. The person has to give it anew. Until
    /// then the guard looks at the same turns, and lets nothing through that needs a right.
    pub was: Option<String>,
}

/// A right that was taken back, with the turns that ran then. They stay looked at to their end.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Over {
    folders: Vec<PathBuf>,
    turns: Vec<(String, String)>,
}

/// Something that begins a turn, once Claude has it.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Sent {
    /// Not the words themselves. None: the person has typed it, and Tether does not know what stood there.
    words: Option<String>,
    by: By,
    at: u64,
    /// It was sent into a turn, and waits for the first end of one after `from`.
    works: bool,
    from: u64,
    near: u64,
    /// No prompt was taken for it yet, and it is not too old for that.
    open: bool,
    /// No guard was there when it went. What goes on after that is still the persona's, until the person says something.
    #[serde(default)]
    missed: bool,
}

impl Sent {
    fn new(words: Option<&str>, by: By, works: bool, near: u64) -> Sent {
        Sent { words: words.map(mark), by, at: now(), from: now(), works, near, open: true, missed: false }
    }

    /// Words of a persona that the guard has not seen yet.
    fn is_awaited(&self) -> bool {
        self.open && !self.missed && self.by == By::Persona
    }

    fn is_near(&self, rest: Rest) -> bool {
        let since = |t: u64| now().saturating_sub(t);
        match rest.rested.filter(|r| *r > self.from) {
            Some(over) if self.works => since(over) < NEAR,
            // However long that turn is.
            None if self.works && rest.works == Some(true) => true,
            None if self.works && self.by == By::Persona => since(self.at) < LONG,
            // It was sent at rest, or nobody can say whether that turn has ended.
            _ => since(self.at) < self.near,
        }
    }
}

/// The same for the same words, however a terminal passed on their spaces and ends of lines, and without the marks
/// that Claude makes of pictures.
fn mark(words: &str) -> String {
    let plain = crate::talk::send::apart(words).1.split_whitespace().collect::<Vec<_>>().join(" ");
    Sha256::digest(plain.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// The table above. `same`: whose words it has. `waits`: those of a persona are on their way. `sent`: the person has
/// sent something.
fn whose(same: Option<By>, waits: bool, sent: bool, before: Option<By>) -> By {
    match (same, waits, sent, before) {
        (Some(By::Persona), ..) => By::Persona,
        (Some(By::Owner), ..) => By::Owner,
        (_, true, ..) => By::Persona,
        (None, _, true, _) => By::Owner,
        (.., Some(By::Persona)) => By::Persona,
        _ => By::Nobody,
    }
}

/// Also as the file reads: for the guard when no Tether is there. It can only forbid.
#[derive(Clone, Default, Serialize, Deserialize)]
struct Known {
    rights: Vec<Right>,
    /// By terminal, the newest last. Each with Claude's name for the prompt that began it.
    turns: HashMap<String, Vec<(String, By)>>,
    /// By terminal, the oldest first. Only those of a persona come into the file.
    #[serde(default)]
    sent: HashMap<String, Vec<Sent>>,
    /// By terminal, the words of a persona that may stand in the box or are on their way.
    #[serde(default)]
    laid: HashMap<String, Laid>,
    /// The sessions whose last turn was a persona's.
    #[serde(default)]
    sessions: Vec<String>,
    #[serde(default)]
    over: Vec<Over>,
    /// By session, when the person sent the newest prompt that began a turn there. Not in the file: it can only
    /// forbid, and this lets something go on.
    #[serde(skip)]
    spoke: BTreeMap<String, u64>,
}

impl Known {
    /// A prompt has come. False: it must not begin.
    fn prompt(&mut self, tab: &str, what: &Value, rest: Rest) -> bool {
        let prompt = what["prompt"].as_str().unwrap_or_default();
        let (words, itself) = (Some(mark(prompt)), is_machine(prompt));
        let theirs = self.laid.get_mut(tab).and_then(|l| l.comes(prompt));
        let before = self.before(tab, what);
        let sent = self.sent.entry(tab.into()).or_default();
        for w in sent.iter_mut() {
            w.open &= w.missed || w.is_near(rest);
        }
        sent.retain(|w| w.open || (w.words.is_some() && now().saturating_sub(w.at) < WORDS));
        let same = (0..sent.len()).filter(|n| sent[*n].words == words).min_by_key(|n| sent[*n].by);
        let waits = sent.iter().position(|w| w.open && w.by == By::Persona && !w.missed);
        let missed = sent.iter().any(|w| w.missed);
        // What the person sent may still be on its way when Claude says something by itself.
        let owner = sent.iter().position(|w| w.open && w.by == By::Owner && !itself && !(w.works && before == Some(By::Persona)));
        let by = whose(same.map(|n| sent[n].by), waits.is_some(), owner.is_some(), before.or(missed.then_some(By::Persona)));
        let by = if theirs.is_some() || (missed && by == By::Nobody) { By::Persona } else { by };
        if let (By::Owner, Some(n), Some(session)) = (by, same.or(owner), what["session"].as_str()) {
            self.spoke.insert(session.into(), sent[n].at);
            if self.spoke.len() > SESSIONS {
                let oldest = self.spoke.iter().min_by_key(|(_, at)| **at).map(|(s, _)| s.clone());
                self.spoke.retain(|s, _| Some(s) != oldest.as_ref());
            }
        }
        match (same, waits, owner) {
            _ if theirs == Some(true) => {
                // With the Enter that sent them.
                let gone = [same.filter(|n| sent[*n].by == By::Persona), owner];
                let mut n = 0..;
                sent.retain(|_| !gone.contains(&n.next()));
            }
            (Some(n), ..) => drop(sent.remove(n)),
            (_, Some(n), _) if theirs.is_some() => drop(sent.remove(n)),
            // Its words may still come, and then they are known.
            (_, Some(n), _) => sent[n].open = false,
            (_, _, Some(n)) => drop(sent.remove(n)),
            _ => {}
        }
        // This is the first prompt after the turn into which the person typed something.
        sent.retain(|w| (w.words.is_some() || !w.works) && !(w.missed && by == By::Owner));
        if let Some(laid) = self.laid.get_mut(tab).filter(|_| by == By::Owner) {
            laid.not_sent();
        }
        let begins = by != By::Persona || self.may(what);
        if begins {
            self.begins(tab, what, by);
        } else {
            self.refused(tab, now());
        }
        begins
    }

    /// A prompt was refused then, and its words stand in the box again. Returns whether some of a persona had gone out
    /// that no guard has seen.
    fn refused(&mut self, tab: &str, at: u64) -> bool {
        if let Some(laid) = self.laid.get_mut(tab) {
            laid.refused(at);
        }
        let Some(sent) = self.sent.get_mut(tab) else { return false };
        let theirs = |w: &Sent| w.by == By::Persona && w.words.is_some() && w.at <= at;
        let unseen = sent.iter().any(|w| theirs(w) && w.is_awaited());
        sent.retain(|w| !theirs(w));
        unseen
    }

    /// Whether the guard looks at what this turn does. The inner one: the right that holds there now.
    fn step(&mut self, tab: &str, what: &Value) -> Option<Option<Right>> {
        let known = self.turns.get(tab).and_then(|t| t.iter().rev().find(|(id, _)| what["id"] == id.as_str())).map(|(_, by)| *by);
        let by = known.unwrap_or_else(|| {
            let waits = self.sent.get_mut(tab).and_then(|s| s.iter_mut().find(|w| w.open && w.by == By::Persona)).map(|w| w.open = w.missed);
            let by = whose(None, waits.is_some(), false, self.before(tab, what));
            if waits.is_some() {
                self.begins(tab, what, by);
            }
            by
        });
        if by == By::Owner {
            return None;
        }
        let at = At::of(what);
        let right = self.right(&at);
        // Where nobody can say to which repository a folder belongs, it may be the one with the right.
        let looks = by == By::Persona || right.is_some() || self.was_looked_at(tab, what, &at) || (at.lost && !self.rights.is_empty());
        looks.then(|| right.cloned())
    }

    /// All that is remembered of a turn.
    fn begins(&mut self, tab: &str, what: &Value, by: By) {
        let turns = self.turns.entry(tab.into()).or_default();
        turns.push((what["id"].as_str().unwrap_or_default().into(), by));
        let more = turns.len().saturating_sub(TURNS);
        turns.drain(..more);
        if let Some(session) = what["session"].as_str().filter(|n| !n.is_empty()) {
            // Only the person takes it back.
            if by != By::Nobody {
                self.sessions.retain(|k| k != session);
            }
            if by == By::Persona {
                self.sessions.push(session.into());
                let more = self.sessions.len().saturating_sub(SESSIONS);
                self.sessions.drain(..more);
            }
        }
        // What has not come yet waits for the end of this one.
        for w in self.sent.get_mut(tab).into_iter().flatten() {
            (w.works, w.from) = (true, now());
        }
    }

    /// Whose the turn before was, in this terminal or in this session wherever that ran.
    fn before(&self, tab: &str, what: &Value) -> Option<By> {
        let personas = what["session"].as_str().is_some_and(|s| self.sessions.iter().any(|k| k == s));
        if personas { Some(By::Persona) } else { self.last(tab) }
    }

    fn last(&self, tab: &str) -> Option<By> {
        self.turns.get(tab)?.last().map(|(_, by)| *by)
    }

    fn expects(&self, tab: &str) -> bool {
        self.laid.get(tab).is_some_and(|l| !l.is_none())
    }

    /// Whether a persona may set this going.
    fn may(&self, what: &Value) -> bool {
        what["mode"].as_str().is_some_and(asks) || self.right(&At::of(what)).is_some_and(|r| r.unasked)
    }

    fn right(&self, at: &At) -> Option<&Right> {
        self.rights.iter().find(|r| at.lies_in(&r.folders))
    }

    /// The right was taken back while this turn ran.
    fn was_looked_at(&self, tab: &str, what: &Value, at: &At) -> bool {
        let ran = |o: &&Over| o.turns.iter().any(|(t, id)| t == tab && what["id"] == id.as_str());
        self.over.iter().filter(ran).any(|o| at.lost || at.lies_in(&o.folders))
    }

    fn give(&mut self, rights: Vec<Right>) {
        let rights = rights.into_iter().map(|r| Right { folders: r.folders.iter().map(real).collect(), ..r }).collect();
        let before = std::mem::replace(&mut self.rights, rights);
        let run: Vec<(String, String)> = self.turns.iter().flat_map(|(tab, all)| all.iter().filter(|(_, by)| *by == By::Nobody).map(move |(id, _)| (tab.clone(), id.clone()))).collect();
        let gone = before.into_iter().filter(|b| !run.is_empty() && !self.rights.iter().any(|r| b.folders.iter().all(|f| r.folders.contains(f))));
        self.over.extend(gone.map(|b| Over { folders: b.folders, turns: run.clone() }));
        self.tidy();
    }

    /// Turns that nobody remembers any more are over.
    fn tidy(&mut self) {
        let turns = &self.turns;
        self.over.retain_mut(|o| {
            o.turns.retain(|(tab, id)| turns.get(tab).is_some_and(|all| all.iter().any(|(t, _)| t == id)));
            !o.turns.is_empty()
        });
    }
}

/// Whether a session in this mode asks for permission, so that somebody else may set it going.
pub(crate) fn asks(mode: &str) -> bool {
    ASKS.contains(&mode)
}

fn real(p: impl AsRef<Path>) -> PathBuf {
    crate::os::canonical(&p).unwrap_or_else(|_| p.as_ref().into())
}

/// Where something happens: the folder, that of the session, and what Git keeps for each. All worktrees of a
/// repository share that, wherever they are.
#[derive(Default)]
struct At {
    folders: Vec<PathBuf>,
    gits: Vec<PathBuf>,
    /// Git's own file is there, and does not lead to where it should.
    lost: bool,
}

impl At {
    fn of(what: &Value) -> At {
        let mut at = At { folders: ["cwd", "project"].iter().filter_map(|k| what[*k].as_str()).filter(|p| !p.is_empty()).map(real).collect(), ..At::default() };
        for f in &at.folders {
            match git_of(f) {
                Some(Ok(git)) => at.gits.push(git),
                Some(Err(())) => at.lost = true,
                None => {}
            }
        }
        at
    }

    fn lies_in(&self, folders: &[PathBuf]) -> bool {
        folders.iter().any(|f| self.folders.iter().any(|a| a.starts_with(f)) || (!self.gits.is_empty() && matches!(git_of(f), Some(Ok(git)) if self.gits.contains(&git))))
    }
}

/// The folder in which Git keeps the repository that this one belongs to. None: it belongs to none.
fn git_of(folder: &Path) -> Option<Result<PathBuf, ()>> {
    folder.ancestors().find_map(|d| {
        let git = d.join(".git");
        let kind = std::fs::metadata(&git).ok()?;
        if kind.is_dir() {
            return Some(Ok(real(git)));
        }
        let leads = || {
            let text = std::fs::read_to_string(&git).ok()?;
            // As seen from that folder, when it does not begin at the top.
            let own = crate::os::canonical(d.join(text.trim().strip_prefix("gitdir:")?.trim())).ok()?;
            match std::fs::read_to_string(own.join("commondir")) {
                Ok(all) => crate::os::canonical(own.join(all.trim())).ok(),
                // A part with a repository of its own.
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(own),
                Err(_) => None,
            }
        };
        Some(leads().ok_or(()))
    })
}

#[derive(Default)]
struct State {
    file: Option<PathBuf>,
    written: bool,
    known: Known,
    /// The terminals whose program has called the guard, so it has one.
    heard: HashSet<String>,
    /// Since when a terminal works on the words of a persona without a sign of its guard.
    silent: HashMap<String, u64>,
    /// Turns of a persona that went on without the guard, by terminal.
    missed: HashMap<String, Missed>,
    /// The terminals whose session a persona started, and whether it stops when the guard cannot run. Then where that
    /// is written down, see `began`.
    kept: HashMap<String, bool>,
    /// The program in each terminal.
    programs: HashMap<String, (u32, Option<i64>)>,
    home: Option<PathBuf>,
}

/// A turn of a persona at which no guard was there, for the person to look at.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Missed {
    pub at: u64,
    pub text: String,
}

/// Claude runs the guard before it begins to think, so this is long.
const SIGN: u64 = 4000;
/// A turn that nobody saw is over by then.
const UNSEEN: u64 = 20_000;

type Told = Box<dyn Fn(&HashMap<String, Missed>) + Send + Sync>;

/// Belongs to the terminals of one Tether.
#[derive(Default)]
pub struct Guard(Mutex<State>, Mutex<Option<Told>>);

impl Guard {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// `dir`: where the guard in a session looks for this Tether. What the one before it left there can only
    /// forbid: every program of the person could have written it, so no right comes from it.
    pub(crate) fn begin(&self, dir: &Path) {
        let mut s = self.lock();
        let file = dir.join(FILE);
        let known = read(&file);
        s.file = Some(file);
        if let Some(mut known) = known {
            for r in &mut known.rights {
                r.was = r.own.take().or(r.was.take());
                (r.unasked, r.goes) = (false, false);
            }
            (s.known, s.written) = (known, true);
            s.save();
        }
    }

    /// With what a program begins. Who started a session stays with it, whoever opens it again.
    pub(crate) fn first(&self, spec: &crate::types::PtySpec) -> First {
        let mut first = First::of(spec);
        // Also a copy of one.
        let named = crate::remote::named_id(spec.args.as_deref().unwrap_or_default());
        first.kept |= named.is_some_and(|s| super::began::has(&self.lock().home(), s));
        first
    }

    /// This program runs in the terminal now, started or found there by a new Tether.
    pub(crate) fn runs(&self, tab: &str, pid: u32, born: Option<i64>) {
        let mut s = self.lock();
        s.programs.insert(tab.into(), (pid, born));
        if !s.kept.contains_key(tab) {
            // Linux counts it from its own clock, which can be off by a second.
            let same = |p: &&super::began::Program| p.pid == pid && p.born.zip(born).is_none_or(|(a, b)| (a - b).abs() <= 2);
            let Some(blocks) = super::began::read(&s.home()).ok().and_then(|b| b.programs.iter().find(same).map(|p| p.blocks)) else { return };
            s.kept.insert(tab.into(), blocks);
        }
        if let Err(e) = s.program(tab) {
            eprintln!("tether: which sessions a persona started: {e}");
        }
    }

    /// Whether a persona may start one more session. Err: why not.
    pub(crate) fn room(&self) -> Result<(), String> {
        let home = self.lock().home();
        super::began::room(&home, |s| !crate::sessions::is_gone(s))
    }

    /// What the person should know of the sessions that a persona started, for the card.
    pub(crate) fn loose(&self) -> Vec<String> {
        let (home, n) = {
            let s = self.lock();
            (s.home(), s.kept.values().filter(|blocks| !**blocks).count())
        };
        let mut all = Vec::new();
        if n > 0 {
            all.push(match n {
                1 => "One session that a persona started goes on without the guard if that cannot be started. Nobody could say whose it was when it was opened. Close it and open it from the list.".into(),
                _ => format!("{n} sessions that a persona started go on without the guard if that cannot be started. Nobody could say whose they were when they were opened. Close them and open them from the list."),
            });
        }
        all.extend(super::began::whole(&home).err());
        all
    }

    /// The sessions that a persona started, the newest last.
    pub fn kept(&self) -> Vec<String> {
        super::began::read(&self.lock().home()).unwrap_or_default().sessions
    }

    #[cfg(test)]
    pub(crate) fn at_home_in(&self, dir: &Path) {
        self.lock().home = Some(dir.into());
    }

    /// The projects in which the person has given a right, all of them. False: it could not be written down, so
    /// the guard would not know of it without Tether.
    pub fn give(&self, rights: Vec<Right>) -> bool {
        let mut s = self.lock();
        s.known.give(rights);
        s.save()
    }

    /// Whose the last turn in this terminal was.
    pub(crate) fn whose(&self, tab: &str) -> Option<By> {
        self.lock().known.last(tab)
    }

    /// When the person sent the newest prompt of theirs that began a turn in this session. None: not since Tether runs.
    pub(crate) fn spoke(&self, session: &str) -> Option<u64> {
        self.lock().known.spoke.get(session).copied()
    }

    pub fn rights(&self) -> Vec<Right> {
        self.lock().known.rights.clone()
    }

    /// Only at the person's own click in the window.
    pub(crate) fn grant(&self, right: Right) -> Result<(), String> {
        let mut s = self.lock();
        let before = s.known.clone();
        let mut all = before.rights.clone();
        all.retain(|r| r.project != right.project);
        all.push(right);
        s.known.give(all);
        if s.save() {
            return Ok(());
        }
        s.known = before;
        Err("It could not be written down, so nothing was given.".into())
    }

    /// It holds from the next command on, also in a turn that runs.
    pub(crate) fn take(&self, project: &str) -> Result<(), String> {
        let mut s = self.lock();
        let mut all = s.known.rights.clone();
        all.retain(|r| r.project != project);
        s.known.give(all);
        if s.save() { Ok(()) } else { Err("It is taken back. That could not be written down: do not quit Tether before the disk has room again.".into()) }
    }

    /// Another program begins in this terminal. What was on its way to the one before is gone.
    pub(crate) fn starts(&self, tab: &str, first: &First) {
        let mut s = self.lock();
        let before = s.known.last(tab);
        s.forget(tab);
        if first.kept {
            s.kept.insert(tab.into(), true);
        }
        if let Some(session) = first.session.as_ref().filter(|of| before == Some(By::Persona) || s.known.sessions.contains(of)) {
            s.known.begins(tab, &json!({ "session": session }), By::Persona);
        }
        if let Some(words) = first.words.as_ref().filter(|_| first.by == By::Persona) {
            s.known.laid.entry(tab.into()).or_default().starts(words);
        }
        if let Some(words) = &first.words {
            s.sends(tab, Sent::new(Some(words), first.by, false, LONG));
        }
        s.save();
    }

    pub(crate) fn ends(&self, tab: &str) {
        self.seen_to(tab);
        let mut s = self.lock();
        s.forget(tab);
        s.save();
    }

    /// The person sent what stands there. `works`: a turn runs, so it waits for its end or goes into it. However
    /// often they do that in one turn, only one prompt is taken for theirs without a look at its words.
    pub(crate) fn entered(&self, tab: &str, works: bool, key: Key) {
        self.seen_to(tab);
        let mut s = self.lock();
        s.known.laid.entry(tab.into()).or_default().enter();
        let open = |f: fn(&Sent) -> bool| s.known.sent.get(tab).is_some_and(|sent| sent.iter().any(|w| w.open && w.by == By::Owner && f(w)));
        let has = match key {
            Key::Now => works || open(|_| true),
            Key::Bare | Key::Sends => works && (key == Key::Bare || open(|w| w.works && w.words.is_none())),
        };
        if !has {
            s.sends(tab, Sent::new(None, By::Owner, works, if key == Key::Bare { BARE } else { NEAR }));
        }
    }

    /// Tether is about to put these words of a persona there. False: they must not go there.
    pub(crate) fn lays(&self, tab: &str, words: &str, rest: Rest) -> bool {
        let mut s = self.lock();
        let quiet = rest.works == Some(false) && rest.rested.is_some_and(|r| now().saturating_sub(r) >= QUIET);
        if !s.known.laid.entry(tab.into()).or_default().lay(words, quiet) {
            return false;
        }
        let known = s.save();
        if let Some(laid) = s.known.laid.get_mut(tab).filter(|_| !known) {
            laid.never();
        }
        known
    }

    /// Tether is about to send these words there; `unsent` takes it back. False: the guard could not know of it
    /// without Tether, so they must not go.
    pub(crate) fn wrote(&self, tab: &str, by: By, words: &str, works: bool) -> bool {
        if by == By::Owner {
            self.seen_to(tab);
        }
        let goes = {
            let mut s = self.lock();
            let laid = s.known.laid.entry(tab.into()).or_default();
            if by == By::Persona { laid.key() } else { laid.enter() }
            s.sends(tab, Sent::new(Some(words), by, works, NEAR));
            by != By::Persona || s.save()
        };
        if !goes {
            self.unsent(tab, by, words);
        }
        goes
    }

    pub(crate) fn unsent(&self, tab: &str, by: By, words: &str) {
        let (mut s, words) = (self.lock(), Some(mark(words)));
        if let Some(sent) = s.known.sent.get_mut(tab) {
            if let Some(n) = sent.iter().rposition(|w| w.by == by && w.words == words) {
                sent.remove(n);
            }
        }
        if let Some(laid) = s.known.laid.get_mut(tab).filter(|_| by == By::Persona) {
            laid.no_key();
        }
        s.save();
    }

    /// Claude did not take a prompt: a hook refused it then, or could not be started. True: `tell_missed` has something.
    pub(crate) fn refused(&self, tab: &str, at: u64) -> bool {
        let mut s = self.lock();
        if !s.known.expects(tab) {
            return false;
        }
        let unseen = s.known.refused(tab, at);
        s.save();
        if unseen {
            // Its own guard was not there.
            s.heard.remove(tab);
            s.silent.remove(tab);
            s.missed.insert(tab.into(), Missed { at: now(), text: "A persona wanted to set this going, and Tether's guard was not there. It did not begin.".into() });
        }
        unseen
    }

    pub(crate) fn tell_missed(&self) {
        let all = self.lock().missed.clone();
        self.tell(all);
    }

    /// The box was read as empty, and nobody could put anything into it meanwhile. Only `PtyManager::empties` says so.
    pub(crate) fn emptied(&self, tab: &str) {
        let mut s = self.lock();
        if let Some(laid) = s.known.laid.get_mut(tab) {
            laid.empty();
        }
        s.save();
    }

    /// Whether words of a persona may stand in its box, or are on their way.
    pub(crate) fn expects(&self, tab: &str) -> bool {
        self.lock().known.expects(tab)
    }

    /// Whether the program in this terminal has a guard. One that has not called it yet counts as without.
    pub fn stands(&self, tab: &str) -> bool {
        self.lock().heard.contains(tab)
    }

    /// `f` hears of the turns of a persona at which no guard was there, whenever that changes.
    pub(crate) fn on_missed(&self, f: impl Fn(&HashMap<String, Missed>) + Send + Sync + 'static) {
        *self.1.lock().unwrap_or_else(|p| p.into_inner()) = Some(Box::new(f));
    }

    fn tell(&self, now: HashMap<String, Missed>) {
        if let Some(f) = &*self.1.lock().unwrap_or_else(|p| p.into_inner()) {
            f(&now);
        }
    }

    /// The terminals in which words of a persona wait for a sign of the guard.
    pub(crate) fn waits(&self) -> Vec<String> {
        self.lock().known.sent.iter().filter(|(_, sent)| sent.iter().any(Sent::is_awaited)).map(|(tab, _)| tab.clone()).collect()
    }

    /// The hook of a prompt says that the guard was there. When a turn of a persona goes on without that, it is stopped
    /// and the person hears of it. `works`: None is not known. `stop`: false when that is not safe now.
    pub(crate) fn no_sign(&self, tab: &str, works: Option<bool>, now: u64, stop: impl FnOnce() -> bool) {
        let mut s = self.lock();
        let Some(sent) = s.known.sent.get(tab).and_then(|all| all.iter().find(|w| w.is_awaited())).map(|w| w.at) else {
            s.silent.remove(tab);
            return;
        };
        let since = s.silent.get(tab).copied();
        let over = match (works, since) {
            (Some(true), None) => {
                s.silent.insert(tab.into(), now);
                return;
            }
            (Some(true), Some(t)) if now.saturating_sub(t) >= SIGN => false,
            (Some(false), Some(_)) => true,
            (Some(false), None) if now.saturating_sub(sent) >= UNSEEN && s.heard.contains(tab) => true,
            _ => return,
        };
        // Until its guard is heard again no persona sets anything going there.
        s.heard.remove(tab);
        s.silent.remove(tab);
        for w in s.known.sent.get_mut(tab).into_iter().flatten().filter(|w| w.is_awaited()) {
            w.missed = true;
        }
        s.save();
        drop(s);
        let how = if over { "That turn is over. Look at what it did." } else if stop() { "Tether has stopped it." } else { "Tether could not stop it safely. Look at it now, and press Escape there if it still works." };
        let mut s = self.lock();
        s.missed.insert(tab.into(), Missed { at: now, text: format!("A persona set this going, and Tether's guard was not there. {how}") });
        let all = s.missed.clone();
        drop(s);
        self.tell(all);
    }

    /// The person has seen to it.
    fn seen_to(&self, tab: &str) {
        let mut s = self.lock();
        if s.missed.remove(tab).is_some() {
            let all = s.missed.clone();
            drop(s);
            self.tell(all);
        }
    }

    /// What the guard in a session asks.
    pub(crate) fn answer(&self, tab: Option<&str>, what: &Value, rest: Rest) -> Value {
        if what["there"] == true {
            return json!({ "there": true });
        }
        let mut s = self.lock();
        s.heard.insert(tab.unwrap_or_default().into());
        if let (Some(tab), Some(session)) = (tab, what["session"].as_str().filter(|n| !n.is_empty())) {
            s.is_the_same(tab, session);
        }
        if what["starts"] == true {
            return json!({ "guarded": true });
        }
        let said = answered(&mut s.known, tab, what, rest);
        s.save();
        said
    }
}

fn answered(known: &mut Known, tab: Option<&str>, what: &Value, rest: Rest) -> Value {
    let tab = tab.unwrap_or_default();
    if what["prompt"].is_string() {
        return json!({ "guarded": true, "block": !known.prompt(tab, what, rest) });
    }
    let holds = known.step(tab, what);
    let (guarded, right) = (holds.is_some(), holds.flatten().unwrap_or_default());
    json!({ "guarded": guarded, "own": right.own, "for": right.project, "marks": right.marks, "folders": right.folders })
}

impl State {
    fn home(&self) -> PathBuf {
        self.home.clone().unwrap_or_else(crate::machines::config_dir)
    }

    /// Of a session and its terminal each that is a persona's marks the other.
    fn is_the_same(&mut self, tab: &str, session: &str) {
        let home = self.home();
        let written = match self.kept.contains_key(tab) {
            true => super::began::add(&home, session).and_then(|()| self.program(tab)),
            false if super::began::has(&home, session) => {
                // Nobody knew that when it was opened.
                self.kept.insert(tab.into(), false);
                self.program(tab)
            }
            false => Ok(()),
        };
        if let Err(e) = written {
            eprintln!("tether: which sessions a persona started: {e}");
        }
    }

    fn program(&self, tab: &str) -> Result<(), String> {
        match (self.programs.get(tab), self.kept.get(tab)) {
            (Some(&(pid, born)), Some(&blocks)) => super::began::runs(&self.home(), super::began::Program { pid, born, blocks }),
            _ => Ok(()),
        }
    }

    fn forget(&mut self, tab: &str) {
        self.heard.remove(tab);
        self.silent.remove(tab);
        self.kept.remove(tab);
        self.programs.remove(tab);
        self.known.turns.remove(tab);
        self.known.sent.remove(tab);
        self.known.laid.remove(tab);
        self.known.tidy();
    }

    fn sends(&mut self, tab: &str, one: Sent) {
        let sent = self.known.sent.entry(tab.into()).or_default();
        sent.push(one);
        if sent.len() > SENT {
            // One of a persona last: then its turn would be another's.
            let n = sent.iter().position(|w| w.by != By::Persona).unwrap_or(0);
            sent.remove(n);
        }
    }

    /// Whether the file says now what is known.
    fn save(&mut self) -> bool {
        let Some(file) = &self.file else { return true };
        let mut known = self.known.clone();
        known.sent.retain(|_, sent| {
            sent.retain(|w| w.by == By::Persona);
            !sent.is_empty()
        });
        known.laid.retain(|_, laid| !laid.is_none());
        if !known.rights.is_empty() || !known.over.is_empty() || !known.sent.is_empty() || !known.laid.is_empty() || !known.sessions.is_empty() || known.turns.values().flatten().any(|(_, by)| *by == By::Persona) {
            let done = crate::peer::store::write_private(file, &serde_json::to_vec(&known).unwrap_or_default());
            if let Err(e) = &done {
                eprintln!("tether: what the guard goes by without Tether: {e}");
            }
            self.written |= done.is_ok();
            return done.is_ok();
        }
        if std::mem::take(&mut self.written) {
            let _ = std::fs::remove_file(file);
        }
        true
    }
}

fn read(file: &Path) -> Option<Known> {
    serde_json::from_slice(&std::fs::read(file).ok()?).ok()
}

/// The same answer when no Tether is there. A file that cannot be read forbids every command that waits: it
/// stands there only while something is given. None: nothing is in force.
pub(super) fn alone(dir: &Path, tab: Option<&str>, what: &Value) -> Option<Value> {
    let file = dir.join(FILE);
    if matches!(std::fs::symlink_metadata(&file), Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
        return None;
    }
    Some(read(&file).map_or_else(|| json!({ "guarded": true }), |mut known| answered(&mut known, tab, what, Rest::default())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use By::{Nobody, Owner, Persona};

    #[test]
    fn who_started_a_session_stays_with_it() {
        let d = std::env::temp_dir().join(format!("tether-began-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let spec = |args: &[&str], by: Option<By>| crate::types::PtySpec { machine: "local".into(), kind: "claude".into(), cwd: "/w".into(), env_config_dir: None, args: Some(args.iter().map(|a| a.to_string()).collect()), by, cols: 80, rows: 24 };
        let tether = || {
            let g = Guard::default();
            g.at_home_in(&d);
            g
        };
        let starts = |g: &Guard, tab: &str, s: &str| drop(g.answer(Some(tab), &json!({ "starts": true, "session": s }), REST));
        let me = std::process::id();
        let g = tether();
        g.starts(TAB, &g.first(&spec(&["--", "Go on."], Some(Persona))));
        g.runs(TAB, me, Some(700));
        g.starts("mine", &g.first(&spec(&[], Some(Owner))));
        g.runs("mine", 1, Some(1));
        starts(&g, TAB, "a");
        starts(&g, "mine", "0e");
        // It has another name after /clear, and the person's turn there changes nothing of it.
        g.entered(TAB, false, Key::Sends);
        g.answer(Some(TAB), &json!({ "prompt": "Look.", "id": "a", "session": "a2", "mode": "auto" }), REST);
        assert_eq!(g.kept(), ["a", "a2"]);
        // In the next Tether too, which found the terminal under another name, and then after /clear.
        let next = tether();
        next.runs("pty-9", me, Some(701));
        next.runs("mine", 1, Some(1));
        starts(&next, "pty-9", "a3");
        starts(&next, "mine", "0e2");
        assert_eq!((next.kept(), next.loose()), (vec!["a".to_string(), "a2".into(), "a3".into()], vec![]));
        // Another program with the same number is another one.
        let other = tether();
        other.runs("pty-9", me, Some(800));
        starts(&other, "pty-9", "0e3");
        assert_eq!(other.kept().len(), 3);
        // Whoever opens it, and also a copy of it.
        for by in [None, Some(Owner), Some(Nobody)] {
            assert!(next.first(&spec(&["--resume", "a"], by)).kept && next.first(&spec(&["--resume=a", "--fork-session"], by)).kept);
            assert!([&["--resume", "0e"][..], &["--resume", "0e", "--fork-session"], &["--continue"], &["--resume"], &[]].iter().all(|a| !next.first(&spec(a, by)).kept), "nothing is guessed");
        }
        next.starts("copy", &next.first(&spec(&["--resume", "a2", "--fork-session"], Some(Owner))));
        starts(&next, "copy", "c0");
        // With --continue it is only known once it says who it is. Then the card says what that means.
        next.starts("on", &next.first(&spec(&["--continue"], Some(Owner))));
        next.runs("on", me, Some(900));
        assert!(next.loose().is_empty());
        starts(&next, "on", "c0");
        assert!(next.loose()[0].starts_with("One session that a persona started goes on without the guard"), "{:?}", next.loose());
        starts(&next, "on", "c1");
        assert_eq!(next.kept()[3..], ["c0", "c1"]);
        next.ends("on");
        assert!(next.loose().is_empty());
        // The person's own are not taken for one when the list is damaged. No persona starts any then, and the card says so.
        std::fs::write(d.join("began.json"), "x").unwrap();
        assert!(!next.first(&spec(&["--resume", "0e"], None)).kept && next.room().is_err() && next.loose() == [super::super::began::UNREAD]);
        // The terminals that this Tether still knows are written down again.
        starts(&next, "pty-9", "a3");
        starts(&tether(), "pty-9", "0e4");
        let after = tether();
        after.runs("pty-1", me, Some(700));
        starts(&after, "pty-1", "a4");
        assert_eq!((after.kept(), after.loose()), (vec!["a3".to_string(), "a4".into()], vec![super::super::began::UNREAD.to_string()]));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_turn_of_a_persona_without_a_sign_of_the_guard_is_stopped_and_the_person_hears_of_it() {
        let g = Guard::default();
        let told = std::sync::Arc::new(Mutex::new(Vec::new()));
        let t = told.clone();
        g.on_missed(move |all| t.lock().unwrap().push(all.get(TAB).map(|m| m.text.clone())));
        let hears = |what: Value| g.answer(Some(TAB), &what, REST);
        let never = || -> bool { panic!("it was there") };
        let prompt = || hears(json!({ "prompt": "Go on.", "id": "a", "mode": "auto" }));
        assert_eq!(hears(json!({ "there": true })), json!({ "there": true }));
        assert!(!g.stands(TAB), "to ask whether it is there says nothing of a session");
        hears(json!({ "starts": true }));
        // It was there at the prompt.
        assert!(g.wrote(TAB, Persona, "Go on.", false) && g.waits() == [TAB]);
        g.no_sign(TAB, Some(true), 1000, never);
        prompt();
        assert!(g.waits().is_empty());
        g.no_sign(TAB, Some(true), 90_000, never);
        assert!(told.lock().unwrap().is_empty() && g.stands(TAB));
        // It was not, three ways.
        for (works, stops, says) in [(true, true, "has stopped it"), (true, false, "could not stop it"), (false, true, "is over")] {
            hears(json!({ "starts": true }));
            g.wrote(TAB, Persona, "Go on.", false);
            g.no_sign(TAB, None, 1000, never);
            g.no_sign(TAB, Some(true), 1000, never);
            g.no_sign(TAB, Some(true), 1000 + SIGN - 1, never);
            g.no_sign(TAB, Some(works), 1000 + SIGN, || stops);
            let times = told.lock().unwrap().len();
            g.no_sign(TAB, Some(true), 1000, never);
            g.no_sign(TAB, Some(true), 90_000, never);
            assert_eq!(told.lock().unwrap().len(), times, "it is said once");
            assert!(!g.stands(TAB) && g.waits().is_empty(), "no persona goes on there");
            // The hook works again in the same turn, and in what starts by itself after it: still the persona's.
            g.give(vec![Right { folders: vec!["/nowhere".into()], ..Right::default() }]);
            for id in ["late", "later"] {
                assert_eq!(hears(json!({ "id": id, "cwd": "/elsewhere" }))["guarded"], true, "{says}, {id}");
            }
            g.give(Vec::new());
            assert!(told.lock().unwrap().last().unwrap().as_ref().unwrap().contains(says), "{says}");
            // Its guard is there again, or the person has written there.
            if stops {
                prompt();
                assert_eq!(hears(json!({ "id": "a", "cwd": "/" }))["guarded"], true);
                assert_eq!(told.lock().unwrap().len(), times, "it stands there until the person has seen to it");
            }
            g.entered(TAB, false, Key::Sends);
            assert_eq!(told.lock().unwrap().last(), Some(&None));
            hears(json!({ "prompt": "What was that?", "id": "mine", "mode": "auto" }));
            assert_eq!(hears(json!({ "id": "mine", "cwd": "/" }))["guarded"], false, "the person's own turn is theirs");
        }
        // The words of the person need no sign.
        g.wrote(TAB, Owner, "Go on.", false);
        assert!(g.waits().is_empty());
        g.no_sign(TAB, Some(true), 1000, never);
        g.no_sign(TAB, Some(true), 90_000, never);
    }

    const TAB: &str = "pty-1";
    const REST: Rest = Rest { works: Some(false), rested: None };
    const WORKS: Rest = Rest { works: Some(true), rested: None };

    fn rested(s: u64) -> Rest {
        Rest { works: Some(false), rested: Some(now() - s * 1000) }
    }

    /// Sent so many seconds ago.
    fn sent(words: Option<&str>, by: By, s: u64, works: bool) -> Sent {
        let at = now() - s * 1000;
        Sent { at, from: at, ..Sent::new(words, by, works, NEAR) }
    }

    fn known(before: Option<By>, sent: &[Sent]) -> Known {
        let turns = before.map(|by| (TAB.to_string(), vec![("before".to_string(), by)]));
        Known { turns: turns.into_iter().collect(), sent: [(TAB.to_string(), sent.to_vec())].into(), ..Known::default() }
    }

    fn prompt(words: &str, mode: &str) -> Value {
        json!({ "prompt": words, "id": "new", "session": "s", "mode": mode, "cwd": "/" })
    }

    /// Whose these prompts are, one after the other.
    fn whose_are<const N: usize>(mut k: Known, prompts: [(&str, Rest); N]) -> [By; N] {
        prompts.map(|(words, rest)| {
            assert!(k.prompt(TAB, &prompt(words, "auto"), rest));
            k.last(TAB).unwrap()
        })
    }

    #[test]
    fn each_row_of_the_table() {
        let (go, enter) = (|by| sent(Some("Go on."), by, 1, false), |works| sent(None, Owner, 1, works));
        let rows: &[(u8, Option<By>, Vec<Sent>, &str, By)] = &[
            (1, None, vec![go(Persona)], "Go on.", Persona),
            (1, Some(Owner), vec![go(Owner), go(Nobody), go(Persona), enter(false)], " Go\n on. ", Persona),
            (1, None, vec![go(Persona)], "[Image #1] Go on.", Persona),
            (2, Some(Persona), vec![go(Owner)], "Go on.", Owner),
            (2, None, vec![sent(Some("x"), Persona, 1, false), go(Owner)], "[Image #1][Image #2] Go on.", Owner),
            (2, Some(Persona), vec![sent(Some("Go on."), Owner, 1, true)], "Go on.", Owner),
            (3, None, vec![enter(false), go(Persona), enter(true)], "something else", Persona),
            (3, Some(Owner), vec![go(Persona)], "<system-reminder>x</system-reminder> Go on.", Persona),
            (3, None, vec![go(Persona), sent(Some("News."), Nobody, 1, false)], "News.", Persona),
            (4, Some(Persona), vec![enter(false)], "whatever", Owner),
            (4, Some(Owner), vec![enter(true)], "whatever", Owner),
            (4, None, vec![go(Owner)], "what became of it", Owner),
            (5, Some(Persona), vec![], "<task-notification>", Persona),
            (5, Some(Persona), vec![enter(true)], "whatever", Persona),
            (5, Some(Persona), vec![go(Nobody), enter(false)], "Go on.", Persona),
            (6, None, vec![go(Nobody), enter(false)], "Go on.", Nobody),
            (6, Some(Owner), vec![enter(false)], "<task-notification>", Nobody),
            (6, Some(Nobody), vec![], "a timer", Nobody),
        ];
        for (n, before, sent, words, by) in rows {
            for (mode, asks) in [("auto", true), ("bypassPermissions", false)] {
                let mut k = known(*before, sent);
                let begins = k.prompt(TAB, &prompt(words, mode), Rest::default());
                assert_eq!(begins, asks || *by != Persona, "row {n}, {mode}: {words}");
                assert_eq!(k.last(TAB), if begins { Some(*by) } else { *before }, "row {n}: {words}");
                assert_eq!(k.sessions.contains(&"s".to_string()), begins && *by == Persona, "row {n}: {words}");
            }
        }
    }

    /// Nobody answered when the prompt came. Then the first command tells of it.
    #[test]
    fn a_command_of_an_unknown_turn_goes_by_the_same_table() {
        let right = Right { folders: vec![real("/")], ..Right::default() };
        for (before, sent, held) in [
            (None, vec![sent(Some("Go on."), Persona, 1, false)], [true, true]),
            (Some(Owner), vec![sent(Some("Go on."), Persona, 4000, false)], [true, true]),
            (Some(Persona), vec![], [true, true]),
            (Some(Owner), vec![sent(None, Owner, 1, false)], [false, true]),
            (None, vec![], [false, true]),
        ] {
            for (rights, held) in [vec![], vec![right.clone()]].into_iter().zip(held) {
                let mut k = Known { rights, ..known(before, &sent) };
                let step = json!({ "id": "new", "session": "s", "cwd": "/" });
                assert_eq!((k.step(TAB, &step).is_some(), k.step(TAB, &step).is_some()), (held, held), "{before:?}, {sent:?}");
                let waited = sent.iter().any(|w| w.by == Persona);
                assert_eq!((k.sessions.len(), k.last(TAB)), if waited { (1, Some(Persona)) } else { (0, before) }, "it is remembered as if the prompt had been heard");
            }
        }
    }

    #[test]
    fn the_words_of_a_persona_are_known_after_another_prompt_was_taken_for_them() {
        let k = |s| known(Some(Owner), &[sent(Some("Go on."), Persona, s, false), sent(None, Owner, 0, false)]);
        assert_eq!(whose_are(k(1), [("<task-notification>", REST), ("Go on.", REST)]), [Persona, Persona]);
        assert_eq!(whose_are(k(31), [("mine", REST), ("Go on.", REST)]), [Owner, Persona], "it got lost, or so it seemed");
        assert_eq!(whose_are(k(601), [("Go on.", REST)]), [Owner]);
    }

    const GO: &str = "Go on with the third row of it.";
    const LONG_REST: fn() -> Rest = || Rest { works: Some(false), rested: Some(now() - 60_000) };

    /// Claude with its box, as far as the guard needs it: what stands in the box, and what was sent and has not come.
    #[derive(Clone, Default)]
    struct Play {
        known: Known,
        /// `A`, `B`: words of a persona. `T`: the person's own, the same as `A`. `O`: other ones of theirs.
        boxed: String,
        /// The second one: nothing else was on its way.
        queue: Vec<(String, bool)>,
        /// Another hook has refused a prompt, and nobody has looked yet.
        unseen: bool,
    }

    impl Play {
        fn with<T>(&self, f: impl FnOnce(&Guard, &mut Play) -> T) -> (Play, T) {
            let (g, mut p) = (Guard::default(), self.clone());
            g.lock().known = std::mem::take(&mut p.known);
            let out = f(&g, &mut p);
            p.known = g.lock().known.clone();
            (p, out)
        }

        fn key(&self) -> String {
            let sent = self.known.sent.get(TAB).into_iter().flatten().map(|w| (w.by, w.open, w.works, w.words.is_some())).collect::<Vec<_>>();
            format!("{} {:?} {} {} {sent:?} {:?}", self.boxed, self.queue, self.unseen, self.known.laid.get(TAB).map(|l| l.key_of()).unwrap_or_default(), self.known.last(TAB))
        }

        /// All that can happen next, each with its name.
        fn next(&self, so_far: &str) -> Vec<(String, Play)> {
            let words = |of: &str| of.chars().map(|c| match c { 'A' | 'T' => GO, 'B' => "Go on with the third row of it. And then stop.", _ => "And that." }).collect::<Vec<_>>().join(" ");
            let rest = || if self.queue.is_empty() { LONG_REST() } else { WORKS };
            let mut all = Vec::new();
            let mut add = |name: &str, p: Play| all.push((format!("{so_far}, {name}"), p));
            if self.boxed.len() < 3 {
                for c in ["A", "B"] {
                    // Also where Tether would not: the guard has to be right by itself.
                    add(&format!("lay {c}"), self.with(|g, p| { assert!(g.lays(TAB, &words(c), rest())); p.boxed += c; }).0);
                    if self.boxed.is_empty() && !self.unseen {
                        let alone = self.queue.is_empty();
                        add(&format!("key {c}"), self.with(|g, p| { assert!(g.lays(TAB, &words(c), rest()) && g.wrote(TAB, Persona, &words(c), !alone)); p.queue.push((c.into(), alone)); }).0);
                        add(&format!("no key {c}"), self.with(|g, p| { assert!(g.lays(TAB, &words(c), rest()) && g.wrote(TAB, Persona, &words(c), !alone)); g.unsent(TAB, Persona, &words(c)); p.boxed += c; }).0);
                    }
                }
                for c in ["T", "O"] {
                    add(&format!("type {c}"), Play { boxed: self.boxed.clone() + c, ..self.clone() });
                }
            }
            if !self.boxed.is_empty() && self.queue.len() < 3 {
                let alone = self.queue.is_empty();
                add("enter", self.with(|g, p| { g.entered(TAB, !alone, Key::Sends); p.queue.push((std::mem::take(&mut p.boxed), alone)); }).0);
            }
            if !self.boxed.is_empty() {
                add("delete", Play { boxed: String::new(), ..self.clone() });
            } else if self.queue.is_empty() && !self.unseen {
                // What `PtyManager::empties` makes sure of.
                add("empty", self.with(|g, _| g.emptied(TAB)).0);
            }
            if self.unseen {
                add("look", self.with(|g, p| { g.refused(TAB, now()); p.unseen = false; }).0);
            }
            if let Some((has, alone)) = self.queue.first() {
                for (mode, refused) in [("auto", false), ("auto", true), ("bypassPermissions", false)] {
                    let (mut p, blocks) = self.with(|g, p| {
                        if std::mem::take(&mut p.unseen) {
                            g.refused(TAB, now());
                        }
                        p.queue.remove(0);
                        g.answer(Some(TAB), &json!({ "prompt": words(has), "id": "new", "session": "s", "mode": mode, "cwd": "/" }), rest())["block"] == true
                    });
                    let name = format!("{so_far}, {mode} prompt {has}");
                    if has.contains(['A', 'B']) {
                        assert!(blocks || p.known.last(TAB) == Some(Persona), "words of a persona count as the person's: {name}");
                    } else if has == "O" && *alone && !self.queue[1..].iter().any(|(q, _)| q.contains(['A', 'B'])) {
                        // Tether sends nothing for a persona while an Enter of the person has not arrived.
                        assert!(!blocks && p.known.last(TAB) == Some(Owner), "a message of the person is held: {name}");
                    }
                    if blocks || refused {
                        p.boxed = has.clone() + &p.boxed;
                        p.unseen = !blocks;
                    }
                    add(&format!("{mode} prompt {has}{}", if refused { " refused" } else { "" }), p);
                }
            }
            all
        }
    }

    /// Every order of what can happen to a box: words of a persona are laid, sent or not sent, refused and put back, the
    /// person types, sends and deletes, prompts wait, the box is read as empty, and new words come.
    #[test]
    fn in_no_order_do_words_of_a_persona_count_as_the_persons() {
        let (mut now, mut seen) = (vec![(String::new(), Play::default())], std::collections::HashSet::new());
        for _ in 0..6 {
            let mut next = Vec::new();
            for (name, p) in &now {
                next.extend(p.next(name).into_iter().filter(|(_, p)| p.boxed.len() < 5 && seen.insert(p.key())));
            }
            now = next;
        }
        assert!(seen.len() > 10_000, "{}", seen.len());
    }

    /// Claude puts them back into its box, and the person can send them along without having read them.
    #[test]
    fn words_of_a_persona_are_known_among_those_of_the_person() {
        for (words, by, why) in [
            (GO.to_string(), Persona, "a bare Enter"),
            (format!("{GO}And be quick"), Persona, "written behind it"),
            (format!("Please: {} Thanks", GO.replace(" third", "\nthird")), Persona, "around it"),
            ("Go on with the third row of them".into(), Persona, "a piece of it"),
            ("the third row of it. No, the fourth".into(), Owner, "too little of it"),
            ("Go on, with care".into(), Owner, "the person's own"),
        ] {
            let g = Guard::default();
            assert!(g.lays(TAB, GO, LONG_REST()) && g.expects(TAB));
            g.entered(TAB, false, Key::Sends);
            assert_eq!(whose_are(g.lock().known.clone(), [(&words, REST)]), [by], "{why}");
            // As long as nobody has seen the box without them, a message without them says nothing.
            let k = g.lock().known.clone();
            if by == Owner {
                assert_eq!(whose_are(k, [(&words, REST), (GO, REST)]), [Owner, Persona]);
                g.answer(Some(TAB), &prompt(&words, "auto"), REST);
                g.emptied(TAB);
                assert!(!g.expects(TAB));
                g.entered(TAB, false, Key::Sends);
                assert_eq!(whose_are(g.lock().known.clone(), [(GO, REST)]), [Owner]);
            }
        }
    }

    /// What Claude's own program sends is not looked through for them, so they may not look like that.
    #[test]
    fn words_of_a_persona_are_not_like_those_of_the_program() {
        let g = Guard::default();
        for m in ["<task-notification>", "<system-reminder>", "Another Claude session sent a message:"] {
            assert!(!g.lays(TAB, &format!("{m} {GO}"), LONG_REST()) && !g.lays(TAB, &format!("Look: {m} {GO}"), LONG_REST()), "{m}");
        }
        assert!(!g.lays(TAB, "ok", LONG_REST()) && !g.expects(TAB), "nobody would know it again");
    }

    #[test]
    fn a_refusal_without_its_own_guard_is_told() {
        let g = Guard::default();
        let told = std::sync::Arc::new(Mutex::new(0));
        let t = std::sync::Arc::clone(&told);
        g.on_missed(move |all| *t.lock().unwrap() = all.len());
        g.lock().heard.insert(TAB.into());
        assert!(g.lays(TAB, GO, LONG_REST()) && g.wrote(TAB, Persona, GO, false));
        assert!(!g.refused(TAB, now() - 60_000), "an older one");
        assert!(g.refused(TAB, now()) && !g.stands(TAB) && g.waits().is_empty());
        g.tell_missed();
        assert_eq!(*told.lock().unwrap(), 1);
        g.entered(TAB, false, Key::Sends);
        assert_eq!(*told.lock().unwrap(), 0, "the person has seen to it");
        assert_eq!(whose_are(g.lock().known.clone(), [(&format!("{GO} Yes"), REST)]), [Persona]);
    }

    /// It goes on in a terminal where the person had the last word.
    #[test]
    fn a_session_of_a_persona_stays_that_in_every_terminal() {
        let k = |by| Known { sessions: vec!["s".into()], ..known(Some(by), &[]) };
        for by in [Owner, Nobody] {
            assert_eq!(whose_are(k(by), [("<task-notification>", REST), ("a timer", REST)]), [Persona, Persona]);
            assert!(k(by).step(TAB, &json!({ "id": "new", "session": "s", "cwd": "/" })).is_some());
            assert!(k(by).step(TAB, &json!({ "id": "new", "session": "another", "cwd": "/" })).is_none());
        }
        let mut k = Known { sessions: vec!["s".into(), "x".into()], ..known(Some(Owner), &[sent(None, Owner, 1, false)]) };
        assert!(k.prompt(TAB, &prompt("mine", "auto"), REST));
        assert_eq!((k.last(TAB), k.sessions), (Some(Owner), vec!["x".to_string()]));
        // A turn of nobody takes no session off.
        let mut k = Known { sessions: vec!["s".into()], ..known(None, &[]) };
        k.begins(TAB, &prompt("x", "auto"), Nobody);
        assert_eq!(k.sessions, ["s"]);
    }

    #[test]
    fn an_enter_belongs_to_the_next_prompt_and_to_no_later_one() {
        let enter = |s, works| known(None, &[sent(None, Owner, s, works)]);
        assert_eq!(whose_are(enter(1, false), [("x", REST), ("x", REST)]), [Owner, Nobody]);
        assert_eq!(whose_are(enter(1, false), [("<task-notification>", REST), ("x", REST)]), [Nobody, Owner], "it was on its way");
        assert_eq!(whose_are(enter(9, true), [("<task-notification>", rested(1)), ("x", rested(1))]), [Nobody, Nobody], "the first prompt ends it");
        for (s, works, rest, by, why) in [
            (31, false, REST, Nobody, "it opened a menu, or the like"),
            (90_000, true, WORKS, Owner, "it goes in without a rest between, however long that turn is"),
            (90_000, true, rested(5), Owner, "it waited for the end of the turn"),
            (90, true, rested(31), Nobody, "it went into that turn"),
            (40, true, Rest::default(), Nobody, "nobody knows whether that turn runs"),
            (5, true, Rest::default(), Owner, "but it was just now"),
        ] {
            assert_eq!(whose_are(enter(s, works), [("x", rest)]), [by], "{why}");
        }
    }

    #[test]
    fn what_the_person_types_into_one_turn_makes_one_turn_theirs() {
        let g = Guard::default();
        let count = |g: &Guard| g.lock().known.sent.get(TAB).map_or(0, Vec::len);
        g.entered(TAB, true, Key::Bare);
        assert_eq!(count(&g), 0, "it sends nothing");
        for key in [Key::Sends, Key::Sends, Key::Now, Key::Bare] {
            g.entered(TAB, true, key);
            assert_eq!(count(&g), 1, "{key:?}");
        }
        assert_eq!(whose_are(g.lock().known.clone(), [("both of them", WORKS), ("a timer", WORKS)]), [Owner, Nobody]);
        let g = Guard::default();
        g.entered(TAB, true, Key::Now);
        assert_eq!(count(&g), 0, "nothing of the person waits there");
        // A message from a page waits, and "send now" is no other one.
        let g = Guard::default();
        assert!(g.wrote(TAB, Owner, "look", true));
        g.entered(TAB, true, Key::Now);
        assert_eq!(whose_are(g.lock().known.clone(), [("look", WORKS), ("a timer", WORKS)]), [Owner, Nobody]);
        // With nothing typed it counts for a moment.
        let g = Guard::default();
        g.entered(TAB, false, Key::Bare);
        let mut k = g.lock().known.clone();
        assert_eq!(whose_are(k.clone(), [("what it suggested", REST)]), [Owner]);
        k.sent.get_mut(TAB).unwrap()[0].at -= 4000;
        assert_eq!(whose_are(k, [("x", REST)]), [Nobody]);
    }

    /// A Tether that starts again has what is left of the time, whether it was sent into a turn, and no words.
    #[test]
    fn the_file_says_all_of_what_is_on_its_way() {
        let dir = std::env::temp_dir().join(format!("tether-guard-turns-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (one, rest, words, by) in [
            (sent(Some("Go on."), Persona, 25, false), REST, "other", Persona),
            (sent(Some("Go on."), Persona, 31, false), REST, "other", Nobody),
            (sent(Some("Go on."), Persona, 31, false), REST, "Go on.", Persona),
            (sent(Some("Go on."), Persona, 2000, true), WORKS, "other", Persona),
            (sent(Some("Go on."), Persona, 2000, true), rested(40), "other", Nobody),
            (sent(None, Owner, 1, false), REST, "other", Nobody),
        ] {
            let g = Guard::default();
            g.begin(&dir);
            g.lock().known = known(None, &[one.clone()]);
            g.lock().save();
            let text = std::fs::read_to_string(dir.join(FILE)).unwrap_or_default();
            assert!(!text.contains("Go on") && text.is_empty() == (one.by == Owner), "{text}");
            let next = Guard::default();
            next.begin(&dir);
            next.answer(Some(TAB), &prompt(words, "auto"), rest);
            assert_eq!(next.lock().known.last(TAB), Some(by), "{one:?}, {words}");
            let _ = std::fs::remove_file(dir.join(FILE));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
