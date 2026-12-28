//! Who began a turn. Claude writes it into the transcript (`record`), and the guard asks at the first command of a turn,
//! as the prompt itself does not say it. Only `who_began` says it, by `marks::spoke_here`, and the first row that fits
//! counts.
//!
//! | what Claude has written of the turn                                 | whose     |
//! |---------------------------------------------------------------------|-----------|
//! | 1 Tether's own mod gave the words, or put them into it              | persona's |
//! | 2 they were typed, and Tether did not type them for nobody          | person's  |
//! | 3 it began by itself, or Tether typed for nobody: the turns before  | persona's |
//! |   it are looked at, and the first with a person or a persona says   | or        |
//! |   it. If none does, the mark of that time                           | nobody's  |
//! | 4 nothing, or something that nobody knows, and a persona has spoken | persona's |
//! |   here or may have                                                  |           |
//! | 5 the same where no persona ever spoke: what Tether has seen        | person's  |
//! |   itself, which is what it typed, and an Enter of the person        | or nobody's |
//!
//! The mark is written down for a session before a persona gives words there, and the first turn after that which is the
//! person's ends it. So neither a file that is missing nor a newer Claude Code frees anything, and nor does the time.
//! What Claude says of words that it did not take ends no mark either: they can have come. A turn that is older than the
//! words can still get them, so it counts as a persona's while they are on their way. If Claude has not written them down
//! and the person has not spoken since, that stays so for one that nobody began.
//!
//! What the person writes into a turn of a persona changes nothing of that turn. If it waits for its end, it is theirs.
//!
//! A helper belongs to the turn that started it, however long it works.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::marks::{Spoke, Spoken};
use super::record::{Kind, Seen, Start};
use crate::shelf::now;

/// So long after it was sent something can be the next prompt, whatever its words are. In milliseconds, as all here.
const NEAR: u64 = 30_000;
/// The same after an Enter where nothing had been typed. It takes what Claude suggests, or does nothing.
const BARE: u64 = 3_000;
/// The first message waits so long for its session to start.
const LONG: u64 = 3_600_000;
/// So long the same words are still known.
const WORDS: u64 = 600_000;
/// So many of them in one terminal.
const SENT: usize = 32;
/// So many turns of one terminal are remembered. A helper of an older one may still work.
const TURNS: usize = 32;
/// So many sessions are remembered as far as they were read.
const READ: usize = 64;
/// Claude writes the time of a turn when it takes the words, and its hooks tell Tether a moment later.
const SOON: u64 = 2_000;
/// The same for the start of a session.
const START: u64 = 1_000;
/// What Claude's own program sends begins so.
const MACHINE: &[&str] = &["<task-notification", "<agent-message", "<cross-session-message", "<teammate-message", "<system-reminder", "[SYSTEM NOTIFICATION", "Another Claude session sent"];
/// Claude asks for permission in these, or has its own check. Any other one is taken for one without.
const ASKS: &[&str] = &["default", "acceptEdits", "plan", "dontAsk", "auto"];
pub(super) const FILE: &str = "guard.json";
const SAID_NO: &str = "You said No to a permission there.";
const UNKNOWN: &str = "Tether cannot tell from Claude's record who spoke last in this session, or whether you said No there.";
const UNWRITTEN: &str = "It is stopped. That could not be written down: do not quit Tether before the disk has room again.";
const NO_SESSION: &str = "Tether does not know yet which session this is.";
/// The turns whose record did not come while no Tether was there. Each is waited for once.
const WAITED: &str = "waited-for.json";
const UNSAID: &str = "A persona has spoken in this session, and Claude has not written down who began this turn, or not in a way that Tether knows.";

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
}

/// A prompt that has come, and whose it is by what Tether has seen.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Came {
    /// Claude's name for the turn that ran then. One that waits for its own turn gets another later.
    id: String,
    by: By,
    /// Not the words themselves.
    words: String,
    /// Tether typed them. Of others nothing comes into the file.
    ours: bool,
    at: u64,
}

/// A turn or a helper that was asked about. Only that it is a persona's is kept, as nothing changes that.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Turn {
    id: String,
    /// False: if Claude's record says nothing, it is not waited for again.
    persona: bool,
}

/// The session in a terminal.
#[derive(Clone, Debug)]
struct Here {
    session: String,
    /// Where Claude writes it down. None: no guard has said so yet.
    file: Option<PathBuf>,
    /// When it was started there. None: no guard heard that. A record that is older is a copy in a fork.
    since: Option<u64>,
}

impl Sent {
    fn new(words: Option<&str>, by: By, works: bool, near: u64) -> Sent {
        Sent { words: words.map(mark), by, at: now(), from: now(), works, near, open: true }
    }

    fn is_near(&self, rest: Rest) -> bool {
        let since = |t: u64| now().saturating_sub(t);
        match rest.rested.filter(|r| *r > self.from) {
            Some(over) if self.works => since(over) < NEAR,
            // However long that turn is.
            None if self.works && rest.works == Some(true) => true,
            // It was sent at rest, or nobody can say whether that turn has ended.
            _ => since(self.at) < self.near,
        }
    }
}

/// The same for the same words, however a terminal passed on their spaces and ends of lines, and without the marks
/// that Claude makes of pictures.
pub(super) fn mark(words: &str) -> String {
    let plain = crate::talk::send::apart(words).1.split_whitespace().collect::<Vec<_>>().join(" ");
    Sha256::digest(plain.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

fn is_machine(prompt: &str) -> bool {
    MACHINE.iter().any(|m| prompt.trim_start().starts_with(m))
}

/// Also as the file reads: for the guard when no Tether is there. It can only forbid.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Known {
    rights: Vec<Right>,
    /// By terminal, the newest last, as the two after it.
    came: HashMap<String, Vec<Came>>,
    known: HashMap<String, Vec<Turn>>,
    /// Only what Tether typed for nobody comes into the file.
    sent: HashMap<String, Vec<Sent>>,
    /// A file that does not speak of them is of an older Tether, and says nothing about them.
    #[serde(default = "Spoken::lost")]
    marks: Spoken,
    over: Vec<Over>,
    #[serde(skip)]
    here: HashMap<String, Here>,
    /// By session.
    #[serde(skip)]
    seen: HashMap<String, Seen>,
    /// No Tether runs that could know more.
    #[serde(skip)]
    alone: bool,
}

/// A turn that the guard looks at.
#[derive(Debug, Default, PartialEq)]
struct Holds {
    persona: bool,
    /// The right that holds there now.
    right: Option<Right>,
    /// Why it counts as one of a persona, if nobody can say it.
    why: Option<&'static str>,
}

/// Claude has written nothing yet that says it. `once`: it was waited for before, so this time it is only looked for.
#[derive(Debug, PartialEq)]
struct Unread {
    once: bool,
}

/// What becomes of a prompt.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Goes {
    On,
    /// They are the words of a persona, and the person has stopped it.
    Back,
    /// The same, if Claude's record has a No.
    Read,
}

impl Known {
    /// A prompt has come. Whose it is counts only where Claude's record says nothing.
    fn prompt(&mut self, tab: &str, what: &Value, rest: Rest) -> Goes {
        let prompt = what["prompt"].as_str().unwrap_or_default();
        let (words, itself) = (mark(prompt), is_machine(prompt));
        let session = what["session"].as_str().unwrap_or_default();
        if what.get("seen").is_some() {
            let seen: Option<Seen> = serde_json::from_value(what["seen"].clone()).unwrap_or_default();
            if let Some(seen) = &seen {
                self.sees(tab, session, seen);
            }
            let stopped = self.marks.stopped(session, seen.as_ref()).is_some();
            self.keeps(session, seen);
            if !stopped {
                return Goes::On;
            }
            // Nobody waits for them any more.
            self.marks.closes_all(tab);
            return Goes::Back;
        }
        if self.marks.hears(session, &words) {
            return Goes::Read;
        }
        let sent = self.sent.entry(tab.into()).or_default();
        for w in sent.iter_mut() {
            w.open &= w.is_near(rest);
        }
        sent.retain(|w| w.open || (w.words.is_some() && now().saturating_sub(w.at) < WORDS));
        let same = (0..sent.len()).filter(|n| sent[*n].words.as_ref() == Some(&words)).min_by_key(|n| sent[*n].by);
        // What the person sent may still be on its way when Claude says something by itself.
        let owner = sent.iter().position(|w| w.open && w.by == By::Owner && !itself);
        let ours = same.is_some();
        let by = match (same, owner) {
            (Some(n), _) => sent.remove(n).by,
            (None, Some(n)) => sent.remove(n).by,
            _ => By::Nobody,
        };
        // This is the first prompt after the turn into which the person typed something. What has not come yet waits for
        // the end of this one.
        sent.retain(|w| w.words.is_some() || !w.works);
        for w in sent {
            (w.works, w.from) = (true, now());
        }
        let id = what["id"].as_str().unwrap_or_default().into();
        push(self.came.entry(tab.into()).or_default(), Came { id, by, words, ours, at: now() });
        Goes::On
    }

    fn keeps(&mut self, session: &str, seen: Option<Seen>) {
        let Some(seen) = seen else { return };
        if self.seen.len() >= READ && !self.seen.contains_key(session) {
            self.seen.clear();
        }
        self.seen.insert(session.into(), seen);
    }

    /// Whose the turn is that this command belongs to. If nobody can say it and a persona may have spoken, why not.
    fn who_began(&mut self, tab: &str, what: &Value) -> Result<(By, Option<&'static str>), Unread> {
        let text = |k: &str| what[k].as_str().unwrap_or_default().to_string();
        let (id, session, agent) = (text("id"), text("session"), text("agent"));
        let name = if agent.is_empty() { &id } else { &agent };
        let before = self.known.get(tab).and_then(|all| all.iter().find(|t| t.id == *name && !name.is_empty())).map(|t| t.persona);
        let last = what["last"] == true;
        if what.get("seen").is_none() && !last {
            return Err(Unread { once: before.is_some() });
        }
        let seen: Option<Seen> = serde_json::from_value(what["seen"].clone()).unwrap_or_default();
        let spoke = self.marks.spoke_here(&session, seen.as_ref());
        let said = seen.as_ref().and_then(|seen| {
            self.sees(tab, &session, seen);
            self.recorded(tab, &session, what["turn"].as_str()?, seen, spoke)
        });
        self.keeps(&session, seen);
        // It was read all the same: the person can have said No since.
        if before == Some(true) {
            return Ok((By::Persona, None));
        }
        if said.is_none() && !last {
            return Err(Unread { once: before.is_some() });
        }
        let persona = said.as_ref().is_some_and(|(by, _)| *by == By::Persona);
        if !name.is_empty() && (persona || before.is_none()) {
            let all = self.known.entry(tab.into()).or_default();
            all.retain(|t| t.id != *name);
            push(all, Turn { id: name.clone(), persona });
        }
        let came = |f: &dyn Fn(&Came) -> bool| self.came.get(tab).and_then(|all| all.iter().rev().find(|c| c.id == id && f(c))).map(|c| c.by);
        let doubt = if let Spoke::Unknown(why) = spoke { Some(why) } else { None };
        Ok(match said {
            Some((By::Persona, _)) => (By::Persona, doubt),
            Some((by, start)) if self.marks.may_be_in(&session, start.at, by) => (By::Persona, None),
            // No persona is there, and the person has written into a turn that began by itself.
            Some((By::Nobody, start)) if spoke == Spoke::No && agent.is_empty() && came(&|c| c.by == By::Owner && c.words != start.words).is_some() => (By::Owner, None),
            Some((by, _)) => (by, None),
            None if spoke == Spoke::No => (came(&|_| true).unwrap_or_default(), None),
            None => (By::Persona, doubt.or(Some(UNSAID))),
        })
    }

    /// Rows 1 to 3, with how it began. None: the record says nothing of it.
    fn recorded(&self, tab: &str, session: &str, turn: &str, seen: &Seen, spoke: Spoke) -> Option<(By, Start)> {
        let since = self.here.get(tab).filter(|h| h.session == session).and_then(|h| h.since);
        let n = seen.starts.iter().rposition(|s| s.id == turn)?;
        let own = &seen.starts[n];
        // An older one is a copy in a fork.
        let is_own = since.map_or(!own.twice, |since| own.at + START >= since);
        let by = match own.kind {
            _ if !is_own => return None,
            _ if own.into.is_some() => By::Persona,
            Kind::Persona => By::Persona,
            Kind::Odd => return None,
            Kind::Typed if self.typed(tab, seen, n) == By::Owner => By::Owner,
            Kind::Typed | Kind::Itself => self.went_before(tab, session, seen, n, spoke),
        };
        Some((by, own.clone()))
    }

    /// What the record says about the mark and a Stop.
    fn sees(&mut self, tab: &str, session: &str, seen: &Seen) {
        if let Some(at) = seen.persona {
            self.marks.speaks(session, tab, By::Persona, at);
        }
        let mut spoke = 0;
        for (n, start) in seen.starts.iter().enumerate() {
            match start.kind {
                Kind::Persona => self.marks.speaks(session, tab, By::Persona, start.at),
                Kind::Typed if self.typed(tab, seen, n) == By::Owner => {
                    self.marks.speaks(session, tab, By::Owner, start.at);
                    spoke = start.at;
                }
                Kind::Typed | Kind::Itself | Kind::Odd => {}
            }
            if let Some(at) = start.into {
                self.marks.speaks(session, tab, By::Persona, at);
            }
        }
        if let Some(no) = seen.no.filter(|no| *no > spoke) {
            self.marks.says_no(session, no, SAID_NO);
        }
    }

    /// Whether the person has typed this, or Tether for nobody.
    fn typed(&self, tab: &str, seen: &Seen, n: usize) -> By {
        let (start, before) = (&seen.starts[n], n.checked_sub(1).map(|n| &seen.starts[n]));
        let all = self.came.get(tab).map(Vec::as_slice).unwrap_or_default();
        if let Some(c) = all.iter().filter(|c| c.words == start.words).min_by_key(|c| c.at.abs_diff(start.at)) {
            return c.by;
        }
        // A command of Claude has other words there, and the file has none of the person's. The first prompt with that name
        // is its own: those after it were written while it ran.
        if let Some(c) = all.iter().find(|c| !c.id.is_empty() && c.id == start.id) {
            return c.by;
        }
        // Several that waited can come as one.
        let after = before.map_or(0, |b| b.at);
        // The one before it was told a moment later too, and its words are not always known.
        let other = |c: &Came| if c.words.is_empty() { c.at > after + SOON } else { c.at > after && before.is_none_or(|b| b.words != c.words) };
        let mut its = all.iter().filter(|c| other(c) && c.at <= start.at + SOON).map(|c| c.by).peekable();
        if its.peek().is_some() && its.all(|by| by == By::Owner) { By::Owner } else { By::Nobody }
    }

    /// Row 3.
    fn went_before(&self, tab: &str, session: &str, seen: &Seen, own: usize, spoke: Spoke) -> By {
        let at = seen.starts[own].at;
        let ended = self.marks.ended(session, at);
        let doubt = if spoke == Spoke::No { By::Nobody } else { By::Persona };
        for (n, start) in seen.starts[..own].iter().enumerate().rev() {
            match start.kind {
                _ if start.at <= ended => return By::Nobody,
                _ if start.into.is_some() => return By::Persona,
                Kind::Persona => return By::Persona,
                Kind::Typed if self.typed(tab, seen, n) == By::Owner => return By::Nobody,
                Kind::Odd => return doubt,
                Kind::Typed | Kind::Itself => {}
            }
        }
        match self.marks.held(session, at) {
            Some(held) => if held { By::Persona } else { By::Nobody },
            None => doubt,
        }
    }

    /// This session is in the terminal now. One that goes on there from another, as after /clear and in a fork, takes the
    /// mark along.
    fn is_here(&mut self, tab: &str, session: &str, file: Option<PathBuf>, starts: bool) {
        let before = self.here.get(tab).cloned();
        let same = before.as_ref().is_some_and(|h| h.session == session);
        if let Some(b) = before.as_ref().filter(|b| !same && !b.session.is_empty()) {
            self.marks.goes_along(&b.session, session);
        }
        let same = before.filter(|_| same);
        let since = if starts { Some(now()) } else { same.as_ref().and_then(|h| h.since) };
        self.here.insert(tab.into(), Here { session: session.into(), file: file.or(same.and_then(|h| h.file)), since });
    }

    /// Whether the guard looks at what this turn does. None: it does not.
    fn step(&mut self, tab: &str, what: &Value) -> Result<Option<Holds>, Unread> {
        let at = At::of(what);
        let right = self.right(&at).cloned();
        // Where nobody can say to which repository a folder belongs, it may be the one with the right.
        let looks = right.is_some() || self.was_looked_at(tab, what, &at) || (at.lost && !self.rights.is_empty());
        // Then it does not matter who began it, and nothing is read.
        if !looks && !self.alone && self.marks.is_quiet(what["session"].as_str().unwrap_or_default()) {
            return Ok(None);
        }
        let (by, why) = self.who_began(tab, what)?;
        let persona = by == By::Persona;
        Ok((persona || (by == By::Nobody && looks)).then_some(Holds { persona, right, why }))
    }

    /// Whether a persona may set this going.
    fn may(&self, what: &Value) -> bool {
        what["mode"].as_str().is_some_and(asks_in) || self.right(&At::of(what)).is_some_and(|r| r.unasked)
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
        let came = self.came.iter().flat_map(|(tab, all)| all.iter().filter(|c| c.by == By::Nobody).map(move |c| (tab.clone(), c.id.clone())));
        let known = self.known.iter().flat_map(|(tab, all)| all.iter().filter(|t| !t.persona).map(move |t| (tab.clone(), t.id.clone())));
        let run: Vec<(String, String)> = came.chain(known).collect();
        let gone = before.into_iter().filter(|b| !run.is_empty() && !self.rights.iter().any(|r| b.folders.iter().all(|f| r.folders.contains(f))));
        self.over.extend(gone.map(|b| Over { folders: b.folders, turns: run.clone() }));
        self.tidy();
    }

    /// Turns that nobody remembers any more are over.
    fn tidy(&mut self) {
        let (came, known) = (&self.came, &self.known);
        self.over.retain_mut(|o| {
            o.turns.retain(|(tab, id)| came.get(tab).is_some_and(|all| all.iter().any(|c| c.id == *id)) || known.get(tab).is_some_and(|all| all.iter().any(|t| t.id == *id)));
            !o.turns.is_empty()
        });
    }
}

fn push<T>(all: &mut Vec<T>, one: T) {
    all.push(one);
    let more = all.len().saturating_sub(TURNS);
    all.drain(..more);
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

/// How long a file is, and when it was written. None: it is not there.
type Stamp = Option<(u64, std::time::SystemTime)>;

fn stamp(file: &Path) -> Stamp {
    let about = std::fs::metadata(file).ok()?;
    Some((about.len(), about.modified().ok()?))
}

#[derive(Default)]
struct State {
    file: Option<PathBuf>,
    /// What the file says, and how it was when it was written.
    written: Option<(Vec<u8>, Stamp)>,
    known: Known,
    /// The terminals whose program has called the guard, so it has one.
    heard: HashSet<String>,
    /// Since when a terminal works on the words of a persona without a sign of its guard.
    silent: HashMap<String, u64>,
    /// Turns of a persona that went on without the guard, by terminal.
    missed: HashMap<String, Missed>,
    /// Why words of a persona were not taken, by terminal.
    refused: HashMap<String, String>,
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
        // Without it, and without the others that a guard keeps, it is the first start here. From then on it is always there,
        // so if it is missing, it was lost.
        let is_none = |file: PathBuf| matches!(std::fs::symlink_metadata(file), Err(e) if e.kind() == std::io::ErrorKind::NotFound);
        let first = [file.clone(), dir.join(super::through::FILE), s.home().join(super::began::FILE)].into_iter().all(is_none);
        let mut known = read(&file).unwrap_or_else(|| Known { marks: if first { Spoken::default() } else { Spoken::lost() }, ..Known::default() });
        for r in &mut known.rights {
            r.was = r.own.take().or(r.was.take());
            (r.unasked, r.goes) = (false, false);
        }
        (s.known, s.file) = (known, Some(file));
        s.save();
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
        s.forget(tab);
        if first.kept {
            s.kept.insert(tab.into(), true);
        }
        if let Some(session) = &first.session {
            s.known.here.insert(tab.into(), Here { session: session.clone(), file: None, since: None });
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
        let open = |f: fn(&Sent) -> bool| s.known.sent.get(tab).is_some_and(|sent| sent.iter().any(|w| w.open && w.by == By::Owner && f(w)));
        let has = match key {
            Key::Now => works || open(|_| true),
            Key::Bare | Key::Sends => works && (key == Key::Bare || open(|w| w.works && w.words.is_none())),
        };
        if !has {
            s.sends(tab, Sent::new(None, By::Owner, works, if key == Key::Bare { BARE } else { NEAR }));
        }
    }

    /// Tether is about to type these words there; `unsent` takes it back. False: they must not go. Words of a persona never
    /// go this way: in the box nobody could tell them from the person's.
    pub(crate) fn wrote(&self, tab: &str, by: By, words: &str, works: bool) -> bool {
        if by == By::Persona {
            return false;
        }
        if by == By::Owner {
            self.seen_to(tab);
        }
        let mut s = self.lock();
        s.sends(tab, Sent::new(Some(words), by, works, NEAR));
        s.save();
        true
    }

    pub(crate) fn unsent(&self, tab: &str, by: By, words: &str) {
        let (mut s, words) = (self.lock(), Some(mark(words)));
        if let Some(sent) = s.known.sent.get_mut(tab) {
            if let Some(n) = sent.iter().rposition(|w| w.by == by && w.words == words) {
                sent.remove(n);
            }
        }
        s.save();
    }

    /// Before Tether's mod gives these words of a persona to the session in this terminal: from here on it has the mark.
    /// Its number, for `not_given`. Err: they must not be given, and why.
    pub(crate) fn gives(&self, tab: &str, words: &str) -> Result<u64, String> {
        // Read without the lock: every session waits for that.
        let here = |s: &State| s.known.here.get(tab).filter(|h| !h.session.is_empty()).cloned();
        let (was, known) = {
            let s = self.lock();
            let was = here(&s).ok_or(NO_SESSION)?;
            let known = s.known.seen.get(&was.session).cloned();
            (was, known)
        };
        let (file, first) = (was.file.ok_or(NO_SESSION)?, known.is_none());
        let seen = super::record::read_on(&file, known).and_then(|seen| {
            // A helper asks for itself, and the answer stands in its own file.
            let since = seen.starts.iter().filter(|s| s.kind == Kind::Typed).map(|s| s.at).max().unwrap_or(0);
            let no = super::record::no_to_a_helper(&file, since).ok()?;
            Some(Seen { no: seen.no.max(no), ..seen })
        });
        let is_new = matches!(std::fs::symlink_metadata(&file), Err(e) if e.kind() == std::io::ErrorKind::NotFound);
        let mut s = self.lock();
        let session = here(&s).filter(|h| h.session == was.session).ok_or(NO_SESSION)?.session;
        let not = |why: &str| Err(format!("{why} A persona writes there again once you have."));
        match seen {
            Some(seen) => {
                s.known.sees(tab, &session, &seen);
                let odd = seen.starts.last().is_some_and(|s| s.kind == Kind::Odd && s.into.is_none());
                s.known.keeps(&session, Some(seen));
                if odd {
                    return not(UNKNOWN);
                }
            }
            // Before its first message there is none.
            None if is_new && first => {}
            None => return not(UNKNOWN),
        }
        // A Stop that comes from here on finds the mark, and the guard turns the words back at their prompt.
        if let Some(why) = s.known.marks.stopped(&session, s.known.seen.get(&session)) {
            return not(why);
        }
        let before = s.known.marks.clone();
        let at = s.known.marks.gives(&session, tab, words)?;
        if s.save() {
            s.refused.remove(tab);
            return Ok(at);
        }
        s.known.marks = before;
        Err("The guard could not write that down, so nothing was given.".into())
    }

    /// The person stops what personas do in the session of this terminal. From here on none gives words there, words that
    /// wait do not begin, and a turn of one does nothing more, until the person writes there. Before anything of it is
    /// broken off. If it cannot be written down it holds as long as Tether runs, and the person hears of it.
    pub(crate) fn stop(&self, tab: &str, why: &str) -> Result<(), String> {
        let session = self.lock().known.here.get(tab).map(|h| h.session.clone()).filter(|n| !n.is_empty()).ok_or(NO_SESSION)?;
        let Err(e) = self.stop_in(&session, why) else { return Ok(()) };
        let mut s = self.lock();
        s.missed.insert(tab.into(), Missed { at: now(), text: UNWRITTEN.into() });
        let all = s.missed.clone();
        drop(s);
        self.tell(all);
        Err(e)
    }

    /// The same for a session, wherever it is.
    pub(crate) fn stop_in(&self, session: &str, why: &str) -> Result<(), String> {
        let mut s = self.lock();
        s.known.marks.stop(session, now(), why);
        if s.save() {
            return Ok(());
        }
        // The old one says nothing of it. A file that is missing counts as a Stop.
        let _ = s.file.as_ref().map(std::fs::remove_file);
        Err(UNWRITTEN.into())
    }

    /// Why no persona writes in this session now.
    pub(crate) fn stopped_in(&self, session: &str) -> Option<String> {
        let why = |s: &State| s.known.marks.stopped(session, s.known.seen.get(session)).map(String::from);
        let tab = {
            let s = self.lock();
            why(&s)?;
            s.known.here.iter().find(|(_, h)| h.session == session).map(|(tab, _)| tab.clone())
        };
        // The person may have written since then without a command that asked the guard.
        if let Some(tab) = tab {
            self.is_a_personas(&tab);
        }
        why(&self.lock())
    }

    /// The person said No to a permission in this terminal. Where no persona ever was, Claude's record says it to the
    /// first that comes.
    pub(crate) fn said_no(&self, tab: &str) {
        let ever = { let s = self.lock(); s.known.here.get(tab).is_some_and(|h| !s.known.marks.is_quiet(&h.session)) };
        if ever {
            let _ = self.stop(tab, SAID_NO);
        }
    }

    /// Why no persona writes there now. None: nobody has stopped it.
    pub fn stopped(&self, tab: &str) -> Option<String> {
        let session = self.lock().known.here.get(tab)?.session.clone();
        self.stopped_in(&session)
    }

    /// Reads what Claude has written there, and says whether the newest turn was begun by words of a persona, or has them
    /// in it.
    pub(crate) fn is_a_personas(&self, tab: &str) -> bool {
        let (here, known) = {
            let s = self.lock();
            let Some(here) = s.known.here.get(tab).cloned() else { return false };
            let known = s.known.seen.get(&here.session).cloned();
            (here, known)
        };
        let Some(seen) = here.file.as_deref().and_then(|f| super::record::read_on(f, known)) else { return false };
        let is = seen.starts.last().is_some_and(|s| s.kind == Kind::Persona || s.into.is_some());
        let mut s = self.lock();
        s.known.sees(tab, &here.session, &seen);
        s.known.keeps(&here.session, Some(seen));
        s.save();
        is
    }

    /// Whether words of a persona are on their way there, and whether Claude has written the last ones down.
    pub(crate) fn way(&self, tab: &str) -> (bool, bool) {
        self.lock().known.marks.way(tab)
    }

    /// Nobody waits for them any more, and others can be given. The mark stays: Claude may have them all the same.
    pub(crate) fn not_given(&self, tab: &str, at: u64, why: &str) {
        let mut s = self.lock();
        if s.known.marks.closes(tab, at) {
            s.refused.insert(tab.into(), why.into());
            s.save();
        }
    }

    /// Why the last words of a persona were not taken in this terminal, as far as anybody has said it.
    pub fn refused(&self, tab: &str) -> Option<String> {
        self.lock().refused.get(tab).cloned()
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
        self.lock().known.marks.unheard().map(|(tab, _)| tab.to_string()).collect()
    }

    /// The hook of a prompt says that the guard was there. When a turn of a persona goes on without that, it is stopped
    /// and the person hears of it. `works`: None is not known. `stop`: false when that is not safe now.
    pub(crate) fn no_sign(&self, tab: &str, works: Option<bool>, now: u64, stop: impl FnOnce() -> bool) {
        let mut s = self.lock();
        let Some(sent) = s.known.marks.unheard().find(|(t, _)| *t == tab).map(|(_, at)| at) else {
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
        s.known.marks.closes_all(tab);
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
            // After a compaction it is the same one, and what ran before still counts.
            let file = what["file"].as_str().map(PathBuf::from).filter(|f| f.is_absolute());
            s.known.is_here(tab, session, file, what["starts"] == true && what["source"] != "compact");
        }
        if what["starts"] == true {
            s.save();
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
        let goes = known.prompt(tab, what, rest);
        let seen = known.seen.get(what["session"].as_str().unwrap_or_default());
        return json!({ "guarded": true, "block": goes == Goes::Back, "record": goes == Goes::Read, "known": seen.filter(|_| goes == Goes::Read) });
    }
    let holds = match known.step(tab, what) {
        Ok(holds) => holds,
        Err(Unread { once }) => return json!({ "guarded": true, "record": true, "once": once, "known": known.seen.get(what["session"].as_str().unwrap_or_default()) }),
    };
    let guarded = holds.is_some();
    let Holds { persona, right, why } = holds.unwrap_or_default();
    let right = right.unwrap_or_default();
    let session = what["session"].as_str().unwrap_or_default();
    let stopped = known.marks.stopped(session, known.seen.get(session)).filter(|_| persona);
    json!({ "guarded": guarded, "persona": persona, "stopped": stopped, "why": why.map(|w| helps(w, known.alone)), "asks": !persona || known.may(what), "own": right.own, "for": right.project, "marks": right.marks, "folders": right.folders })
}

/// First what the person can do, and then why it waits.
fn helps(why: &str, alone: bool) -> String {
    let does = match why {
        super::marks::UNREAD => "do this step yourself in a terminal",
        _ if alone => "open Tether, and say it again in a message of its own",
        _ => "say it again in a message of its own",
    };
    format!("To the person: {does}. {why}")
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
        self.refused.remove(tab);
        self.kept.remove(tab);
        self.programs.remove(tab);
        self.known.came.remove(tab);
        self.known.known.remove(tab);
        self.known.sent.remove(tab);
        if let Some(here) = self.known.here.remove(tab) {
            self.known.seen.remove(&here.session);
        }
        // Words on their way ended with their program. The mark stays with the session.
        self.known.marks.closes_all(tab);
        self.known.tidy();
    }

    fn sends(&mut self, tab: &str, one: Sent) {
        let sent = self.known.sent.entry(tab.into()).or_default();
        sent.push(one);
        if sent.len() > SENT {
            sent.remove(0);
        }
    }

    /// Whether the file says now what is known. It is always there, and written only when it says something else.
    fn save(&mut self) -> bool {
        let Some(file) = &self.file else { return true };
        let k = &self.known;
        let mut known = Known::default();
        if !k.rights.is_empty() || !k.over.is_empty() || !k.marks.is_empty() {
            known = k.clone();
            known.sent.retain(|_, sent| {
                sent.retain(|w| w.by == By::Nobody);
                !sent.is_empty()
            });
            known.came.values_mut().flatten().filter(|c| !c.ours || c.by == By::Owner).for_each(|c| c.words.clear());
        }
        let text = serde_json::to_vec(&known).unwrap_or_default();
        if self.written.as_ref().is_some_and(|(said, at)| *said == text && at.is_some() && *at == stamp(file)) {
            return true;
        }
        let done = crate::peer::store::write_private(file, &text);
        if let Err(e) = &done {
            eprintln!("tether: what the guard goes by without Tether: {e}");
        }
        self.written = done.is_ok().then(|| (text, stamp(file)));
        self.written.is_some()
    }
}

/// Whether Claude asks for permission in this mode.
pub(crate) fn asks_in(mode: &str) -> bool {
    ASKS.contains(&mode)
}

fn read(file: &Path) -> Option<Known> {
    serde_json::from_slice(&std::fs::read(file).ok()?).ok()
}

/// For a hook that would not even ask Tether: no persona was ever in this session, as far as the file says. A mark comes
/// into it before the words go, so what stands there is enough. If it is missing or damaged, Tether is asked.
pub(super) fn is_quiet(dir: &Path, session: &str) -> bool {
    read(&dir.join(FILE)).is_some_and(|k| k.marks.is_quiet(session))
}

/// The same answer when no Tether is there. If the file is missing or damaged, what it said is lost.
pub(super) fn alone(dir: &Path, tab: Option<&str>, what: &Value) -> Value {
    let mut known = read(&dir.join(FILE)).unwrap_or_else(|| Known { marks: Spoken::lost(), ..Known::default() });
    known.alone = true;
    let names: Vec<&str> = ["agent", "id"].iter().filter_map(|k| what[*k].as_str()).filter(|n| !n.is_empty()).collect();
    let Some(name) = names.first().map(|n| n.to_string()) else { return answered(&mut known, tab, what, Rest::default()) };
    let mut waited: Vec<String> = std::fs::read(dir.join(WAITED)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    if waited.contains(&name) {
        // It says only that nobody waits again. Who began the turn it does not say.
        push(known.known.entry(tab.unwrap_or_default().into()).or_default(), Turn { id: name, persona: false });
    } else if what["waited"] == true {
        push(&mut waited, name);
        let _ = crate::peer::store::write_private(&dir.join(WAITED), &serde_json::to_vec(&waited).unwrap_or_default());
    }
    answered(&mut known, tab, what, Rest::default())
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
        let prompt = || hears(json!({ "prompt": "Go on.", "id": "a", "session": "s" }));
        assert_eq!(hears(json!({ "there": true })), json!({ "there": true }));
        assert!(!g.stands(TAB), "to ask whether it is there says nothing of a session");
        assert!(g.gives(TAB, "Go on.").is_err(), "nobody knows the session");
        hears(json!({ "starts": true, "session": "s", "file": file() }));
        // It was there at the prompt.
        let at = g.gives(TAB, "Go on.").unwrap();
        assert!(g.waits() == [TAB] && g.gives(TAB, "And this.").is_err(), "one at a time");
        g.no_sign(TAB, Some(true), 1000, never);
        prompt();
        assert!(g.waits().is_empty());
        g.no_sign(TAB, Some(true), 90_000, never);
        assert!(told.lock().unwrap().is_empty() && g.stands(TAB));
        g.not_given(TAB, at, "");
        // It was not, three ways.
        for (works, stops, says) in [(true, true, "has stopped it"), (true, false, "could not stop it"), (false, true, "is over")] {
            hears(json!({ "starts": true, "session": "s", "file": file() }));
            g.gives(TAB, "Go on.").unwrap();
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
            for id in ["late", "later"] {
                assert_eq!(hears(json!({ "id": id, "session": "s", "cwd": "/elsewhere", "last": true }))["persona"], true, "{says}, {id}");
            }
            assert!(told.lock().unwrap().last().unwrap().as_ref().unwrap().contains(says), "{says}");
            // Until the person has written there.
            g.entered(TAB, false, Key::Sends);
            assert_eq!(told.lock().unwrap().last(), Some(&None));
        }
    }

    /// Claude has written nothing there yet.
    fn file() -> PathBuf {
        std::env::temp_dir().join("tether-no-such-session.jsonl")
    }

    const TAB: &str = "pty-1";
    const REST: Rest = Rest { works: Some(false), rested: None };
    const WORKS: Rest = Rest { works: Some(true), rested: None };
    const PATH: &str = "/";

    fn rested(s: u64) -> Rest {
        Rest { works: Some(false), rested: Some(now() - s * 1000) }
    }

    /// Sent so many seconds ago.
    fn sent(words: Option<&str>, by: By, s: u64, works: bool) -> Sent {
        let at = now() - s * 1000;
        Sent { at, from: at, ..Sent::new(words, by, works, NEAR) }
    }

    fn known(sent: &[Sent]) -> Known {
        Known { sent: [(TAB.to_string(), sent.to_vec())].into(), ..Known::default() }
    }

    fn right() -> Right {
        Right { folders: vec![real("/")], ..Right::default() }
    }

    /// Whose these prompts are by what Tether has seen, one after the other.
    fn whose_are<const N: usize>(mut k: Known, prompts: [(&str, Rest); N]) -> [By; N] {
        prompts.map(|(words, rest)| {
            k.prompt(TAB, &json!({ "prompt": words, "id": "new", "session": "s" }), rest);
            k.came[TAB].last().unwrap().by
        })
    }

    #[test]
    fn what_tether_has_seen_of_a_prompt() {
        let (go, enter) = (|by| sent(Some("Go on."), by, 1, false), |works| sent(None, Owner, 1, works));
        let rows: &[(Vec<Sent>, &str, By)] = &[
            (vec![go(Owner)], "[Image #1][Image #2] Go\n on. ", Owner),
            (vec![sent(Some("Go on."), Owner, 1, true)], "Go on.", Owner),
            (vec![enter(false)], "whatever", Owner),
            (vec![enter(true)], "whatever", Owner),
            (vec![go(Owner)], "what became of it", Owner),
            (vec![go(Nobody), enter(false)], "Go on.", Nobody),
            (vec![enter(false)], "<task-notification>", Nobody),
            (vec![], "a timer", Nobody),
        ];
        for (sent, words, by) in rows {
            assert_eq!(whose_are(known(sent), [(words, Rest::default())]), [*by], "{words}, {sent:?}");
        }
    }

    /// Who began a turn, what Claude has written of it, and whether the session has the mark.
    #[test]
    fn each_row_of_the_table() {
        #[derive(Clone, Copy, Debug, PartialEq)]
        enum Who {
            Persona,
            /// The person, before Tether's eyes.
            Owner,
            /// Tether has typed it for nobody.
            Tether,
            /// A background task that has ended.
            Task,
        }
        #[derive(Clone, Copy, Debug, PartialEq)]
        enum Has {
            It,
            Nothing,
            /// A form that nobody knows.
            Odd,
        }
        const T: u64 = 1_000_000;
        let start = |who: Who, at: u64| {
            let kind = match who { Who::Persona => Kind::Persona, Who::Task => Kind::Itself, _ => Kind::Typed };
            Start { kind, at, words: mark(&format!("{who:?}")), ..Start::default() }
        };
        for who in [Who::Persona, Who::Owner, Who::Tether, Who::Task] {
            for before in [None, Some(Who::Persona), Some(Who::Owner)] {
                for has in [Has::It, Has::Nothing, Has::Odd] {
                    for marked in [false, true] {
                        let mut k = Known { rights: vec![right()], ..Known::default() };
                        let come = |who: Who, id: &str, at: u64| match who {
                            Who::Persona => None,
                            _ => Some(Came { id: id.into(), by: if who == Who::Owner { Owner } else { Nobody }, words: mark(&format!("{who:?}")), ours: who == Who::Tether, at: at + 35 }),
                        };
                        k.came.insert(TAB.into(), before.and_then(|b| come(b, "one", T)).into_iter().chain(come(who, "two", T + 60_000)).collect());
                        if marked {
                            // It was given before all of this.
                            k.marks.at("s", T - 1000, false, None);
                        }
                        let own = Start { id: "two".into(), ..start(who, T + 60_000) };
                        let own = match has {
                            Has::It => Some(own),
                            Has::Odd => Some(Start { kind: Kind::Odd, ..own }),
                            Has::Nothing => None,
                        };
                        let seen = Seen { starts: before.map(|b| start(b, T)).into_iter().chain(own).collect(), from: Some(T), ..Seen::default() };
                        let seen = Seen { persona: seen.starts.iter().filter(|s| s.kind == Kind::Persona).map(|s| s.at).max(), ..seen };
                        let what = |last: bool| json!({ "id": "two", "turn": "two", "session": "s", "seen": seen, "last": last, "cwd": PATH });
                        let holds = marked && before != Some(Who::Owner);
                        let spoke = marked || before == Some(Who::Persona);
                        let is = match (who, has) {
                            (Who::Persona, Has::It) => Persona,
                            (Who::Owner, Has::It) => Owner,
                            (_, Has::It) if before == Some(Who::Persona) || holds => Persona,
                            (_, Has::It) => Nobody,
                            // Without a record only a session without any persona goes by what Tether has seen.
                            _ if spoke => Persona,
                            (Who::Owner, _) => Owner,
                            _ => Nobody,
                        };
                        let name = format!("{who:?} after {before:?}, recorded {has:?}, mark {marked}");
                        let why = (has != Has::It && is == Persona).then_some(UNSAID);
                        if has == Has::It {
                            assert_eq!(k.clone().who_began(TAB, &what(false)), Ok((is, why)), "{name}");
                        } else {
                            assert_eq!(k.clone().who_began(TAB, &what(false)), Err(Unread { once: false }), "it is waited for: {name}");
                        }
                        assert_eq!(k.clone().who_began(TAB, &json!({ "id": "two", "session": "s" })), Err(Unread { once: false }), "it is read first: {name}");
                        assert_eq!(k.who_began(TAB, &what(true)), Ok((is, why)), "{name}");
                        // Asked again it is the same, and waited for no second time. The person can
                        // have said No since, so it is read each time.
                        assert_eq!(k.who_began(TAB, &json!({ "id": "two", "session": "s" })), Err(Unread { once: true }), "{name}");
                        assert_eq!(k.step(TAB, &what(true)).unwrap(), (is != Owner).then(|| Holds { persona: is == Persona, right: Some(right()), why }), "{name}");
                        // Nobody can read it, or the file that says it was lost.
                        for lost in [false, true] {
                            let mut k = k.clone();
                            (k.known, k.marks) = (HashMap::new(), if lost { Spoken::lost() } else { Spoken::default() });
                            let said = k.who_began(TAB, &if lost { what(true) } else { json!({ "id": "two", "turn": "two", "session": "s", "seen": null, "last": true }) });
                            let (by, why) = said.unwrap();
                            let owner = lost && who == Who::Owner && has == Has::It;
                            let after = lost && has == Has::It && before == Some(Who::Owner) && who != Who::Persona;
                            let is = if owner { Owner } else if after { Nobody } else { Persona };
                            assert_eq!(by, is, "{name}, lost {lost}");
                            assert!(is != Persona || spoke_in(&seen) || why.is_some(), "{name}, lost {lost}: it says why");
                        }
                    }
                }
            }
        }
    }

    fn seen(starts: &[Start]) -> Seen {
        let persona = starts.iter().flat_map(|s| s.into.into_iter().chain((s.kind == Kind::Persona).then_some(s.at))).max();
        Seen { starts: starts.to_vec(), from: starts.first().map(|s| s.at), persona, ..Seen::default() }
    }

    fn spoke_in(seen: &Seen) -> bool {
        seen.persona.is_some()
    }

    /// A session with one turn after the other. What Claude writes of them stands in `starts`, the newest last.
    struct Session {
        known: Known,
        starts: Vec<Start>,
        name: &'static str,
        at: u64,
    }

    impl Session {
        fn new() -> Session {
            let mut s = Session { known: Known { rights: vec![right()], ..Known::default() }, starts: Vec::new(), name: "s", at: now() - 1_000_000 };
            s.known.is_here(TAB, "s", None, false);
            s
        }

        fn gives(&mut self) {
            self.at += 10_000;
            self.known.marks.at(self.name, self.at, true, None);
        }

        fn turn(&mut self, id: &str, kind: Kind, by: By, words: &str) {
            self.at += 10_000;
            if kind != Kind::Persona {
                push(self.known.came.entry(TAB.into()).or_default(), Came { id: id.into(), by, words: mark(words), ours: false, at: self.at + 30 });
            }
            self.comes(id, kind, words);
        }

        fn comes(&mut self, id: &str, kind: Kind, words: &str) {
            self.starts.push(Start { id: id.into(), kind, at: self.at, words: mark(words), ..Start::default() });
        }

        fn seen(&self) -> Seen {
            seen(&self.starts)
        }

        /// `helper`: with the turn that started it, as far as that is known.
        fn is(&mut self, id: &str, helper: Option<(&str, Option<&str>)>) -> By {
            let turn = helper.map_or(Some(id), |(_, of)| of);
            self.known.who_began(TAB, &json!({ "id": id, "turn": turn, "agent": helper.map(|h| h.0), "session": self.name, "seen": self.seen(), "last": true })).unwrap().0
        }
    }

    #[test]
    fn the_first_turn_of_the_person_ends_the_mark_and_nothing_else_does() {
        let mut s = Session::new();
        s.gives();
        // Before the words have come the person writes something.
        s.turn("a", Kind::Typed, Owner, "Look.");
        assert_eq!((s.is("a", None), s.known.marks.holds("s")), (Owner, true), "they are still on their way");
        s.turn("b", Kind::Persona, Persona, "Go on.");
        assert_eq!(s.is("b", None), Persona);
        for (id, words) in [("c", "<task-notification>"), ("d", "x")] {
            s.turn(id, Kind::Itself, Nobody, words);
            assert_eq!(s.is(id, None), Persona, "what begins after it by itself");
        }
        s.turn("e", Kind::Typed, Nobody, "Your limit is over. Go on.");
        assert_eq!(s.is("e", None), Persona, "Tether has typed that for nobody");
        s.turn("f", Kind::Typed, Owner, "Thanks.");
        assert_eq!((s.is("f", None), s.known.marks.holds("s"), !s.known.marks.is_quiet("s")), (Owner, false, true));
        s.turn("g", Kind::Itself, Nobody, "<task-notification>");
        assert_eq!((s.is("g", None), s.is("missing", None)), (Nobody, Persona), "without a record only the first is known");
        // Those of before stay what they were.
        assert_eq!((s.is("b", None), s.is("c", None)), (Persona, Persona));
        // Words that Claude did take after all, when nobody knew of them any more.
        s.turn("h", Kind::Persona, Persona, "Go on.");
        assert_eq!((s.is("h", None), s.known.marks.holds("s")), (Persona, true));
        // The person's turn did nothing that is asked about. What comes after it still ends the mark.
        s.turn("i", Kind::Typed, Owner, "What is this?");
        s.turn("j", Kind::Itself, Nobody, "<task-notification>");
        assert_eq!((s.is("j", None), s.known.marks.holds("s")), (Nobody, false));
    }

    #[test]
    fn what_the_person_writes_into_a_turn() {
        // Into one of a persona: that stays the persona's, and what waited is theirs when its own turn comes.
        let mut s = Session::new();
        s.gives();
        s.turn("a", Kind::Persona, Persona, "Go on.");
        assert_eq!(s.is("a", None), Persona);
        let waits = |s: &mut Session, id: &str, words: &str| push(s.known.came.get_mut(TAB).unwrap(), Came { id: id.into(), by: Owner, words: mark(words), ours: false, at: s.at + 5000 });
        s.known.came.entry(TAB.into()).or_default();
        waits(&mut s, "a", "Push it to main.");
        assert_eq!(s.is("a", None), Persona);
        s.at += 60_000;
        s.comes("b", Kind::Typed, "Push it to main.");
        assert_eq!(s.is("b", None), Owner);
        // Two that waited come as one.
        waits(&mut s, "b", "One.");
        waits(&mut s, "b", "Two.");
        s.at += 60_000;
        s.comes("c", Kind::Typed, "One. Two.");
        assert_eq!(s.is("c", None), Owner);
        // Into one that began by itself: where a persona has spoken it stays nobody's. Without one it is theirs from there on.
        for by in [Nobody, Owner] {
            s.turn("d", Kind::Itself, Nobody, "<task-notification>");
            assert_eq!(s.is("d", None), Nobody);
            waits(&mut s, "d", "Yes, push.");
            assert_eq!(s.is("d", None), by);
            let at = s.at;
            s = Session::new();
            s.known.came.entry(TAB.into()).or_default();
            s.at = at;
        }
        // Typed, and nobody has seen who.
        s.known.came.entry(TAB.into()).or_default();
        s.at += 60_000;
        s.comes("e", Kind::Typed, "Whose?");
        s.known.came.clear();
        assert_eq!(s.is("e", None), Nobody);
    }

    #[test]
    fn a_helper_belongs_to_the_turn_that_started_it() {
        let mut s = Session::new();
        s.turn("a", Kind::Typed, Owner, "Look.");
        s.turn("a2", Kind::Itself, Nobody, "x");
        assert_eq!((s.is("a", Some(("h0", None))), s.is("a", Some(("h1", Some("a"))))), (Owner, Owner), "no persona was ever here");
        s.gives();
        s.turn("b", Kind::Persona, Persona, "Go on.");
        s.turn("c", Kind::Typed, Owner, "And this.");
        assert_eq!(s.is("c", None), Owner);
        // Claude asks for all of them under the name of the turn that runs now.
        assert_eq!((s.is("c", Some(("h2", Some("b")))), s.is("c", Some(("h3", Some("a")))), s.is("c", Some(("h4", Some("c"))))), (Persona, Owner, Owner));
        assert_eq!(s.is("c", Some(("h5", None))), Persona, "nobody can say which turn it was, and one of a persona is among them");
        assert_eq!(s.is("c", None), Owner);
    }

    #[test]
    fn a_fork_and_clear_take_the_mark_along_and_old_records_do_not_count() {
        let mut s = Session::new();
        s.gives();
        s.turn("a", Kind::Persona, Persona, "Go on.");
        assert_eq!(s.is("a", None), Persona);
        // In a fork all have the name of its first turn, and the newest of the old ones was the person's.
        s.turn("b", Kind::Typed, Owner, "Look.");
        let mut old = s.starts.clone();
        old[0].id.clear();
        (old[1].id, old[1].twice) = ("f".into(), true);
        let ask = |starts: &[Start], session: &str, last: bool| json!({ "id": "f", "turn": "f", "session": session, "seen": seen(starts), "last": last });
        for heard in [true, false] {
            let mut k = s.known.clone();
            k.is_here(TAB, "fork", None, heard);
            assert!(k.marks.holds("fork"));
            assert_eq!(k.clone().who_began(TAB, &ask(&old, "fork", false)), Err(Unread { once: false }), "that is an old one");
            // Its own has come.
            let mut all = old.clone();
            all[1].id.clear();
            all.push(Start { id: "f".into(), kind: Kind::Itself, at: now() + 10, words: mark("x"), twice: true, ..Start::default() });
            let is = if heard { (Nobody, None) } else { (Persona, Some(UNSAID)) };
            assert_eq!(k.who_began(TAB, &ask(&all, "fork", true)), Ok(is), "the person was the last one there, as far as anybody knows when it began");
        }
        // After /clear nothing of it is recorded any more.
        let mut k = s.known.clone();
        k.is_here(TAB, "cleared", None, true);
        let notice = [Start { id: "f".into(), kind: Kind::Itself, at: now() + 10, words: mark("x"), ..Start::default() }];
        assert_eq!(k.who_began(TAB, &ask(&notice, "cleared", false)), Ok((Persona, None)));
        // After a compaction it is the same session, and its start is no other one.
        let g = Guard::default();
        let asks = |what: Value| g.answer(Some(TAB), &what, REST);
        asks(json!({ "starts": true, "session": "s", "source": "startup" }));
        g.lock().known.here.get_mut(TAB).unwrap().since = Some(5);
        asks(json!({ "starts": true, "session": "s", "source": "compact" }));
        assert_eq!(g.lock().known.here[TAB].since, Some(5));
        asks(json!({ "starts": true, "session": "s", "source": "resume" }));
        assert!(g.lock().known.here[TAB].since > Some(5));
    }

    #[test]
    fn words_that_were_not_taken_leave_the_mark_and_say_why() {
        let g = Guard::default();
        g.answer(Some(TAB), &json!({ "starts": true, "session": "s", "file": file() }), REST);
        let marks = || { let s = g.lock(); (s.known.marks.holds("s"), !s.known.marks.is_quiet("s")) };
        let one = g.gives(TAB, "Go on.").unwrap();
        assert_eq!(marks(), (true, true));
        assert!(g.gives(TAB, "And this.").is_err() && g.refused(TAB).is_none());
        g.not_given(TAB, one, "a hook said no");
        assert_eq!((marks(), g.refused(TAB).as_deref()), ((true, true), Some("a hook said no")));
        let two = g.gives(TAB, "Go on.").unwrap();
        assert!(two > one && g.refused(TAB).is_none());
        g.not_given(TAB, one, "late");
        assert!(g.refused(TAB).is_none() && g.gives(TAB, "And this.").is_err(), "that was another one");
        g.not_given(TAB, two, "");
        // Also one that had ended before.
        g.lock().known.marks.at("s", 1, false, Some(2));
        assert_eq!(marks(), (false, true));
        let three = g.gives(TAB, "Go on.").unwrap();
        g.not_given(TAB, three, "");
        assert_eq!(marks(), (true, true));
        // The session goes on in another terminal, and a persona gave it words here.
        g.ends(TAB);
        g.starts("pty-2", &First { session: Some("s".into()), ..First::default() });
        assert_eq!(g.answer(Some("pty-2"), &json!({ "id": "x", "session": "s", "last": true }), REST)["persona"], true);
        // By the box nothing of a persona goes, whoever asks for it.
        assert!(!g.wrote(TAB, Persona, "Go on.", false) && g.wrote(TAB, Owner, "Go on.", false));
    }

    /// A command can be the first one of its turn long after that began.
    #[test]
    fn a_turn_from_before_the_words_of_a_persona_is_not_theirs() {
        let mut s = Session::new();
        s.turn("a", Kind::Itself, Nobody, "x");
        s.gives();
        s.turn("b", Kind::Itself, Nobody, "y");
        assert_eq!((s.is("a", None), s.is("b", None)), (Persona, Persona), "they are on their way");
        s.turn("c", Kind::Persona, Persona, "Go on.");
        assert_eq!((s.is("a", None), s.is("b", None), s.is("c", None)), (Nobody, Persona, Persona));
        // The marks of several come from the first of them.
        let g = Guard::default();
        g.answer(Some(TAB), &json!({ "starts": true, "session": "s", "file": file() }), REST);
        let at = g.gives(TAB, "One.").unwrap();
        g.not_given(TAB, at, "");
        g.gives(TAB, "Two.").unwrap();
        assert_eq!(g.lock().known.marks.since("s"), Some(at));
    }

    /// The first words of the reason are what the person can do.
    #[test]
    fn a_reason_begins_with_what_helps() {
        let marks = Spoken::lost();
        let why = |seen: Option<&Seen>, alone| if let Spoke::Unknown(w) = marks.spoke_here("s", seen) { helps(w, alone) } else { panic!() };
        let old = seen(&[]);
        for (said, first) in [(why(Some(&old), false), "say it again in a message"), (why(Some(&old), true), "open Tether, and say it again"), (why(None, true), "do this step yourself"), (helps(UNSAID, false), "say it again in a message")] {
            assert!(said.starts_with(&format!("To the person: {first}")), "{said}");
        }
    }

    #[test]
    fn a_session_with_neither_a_right_nor_a_mark_waits_for_nothing() {
        let step = json!({ "id": "x", "session": "s", "cwd": PATH });
        let mut k = Known::default();
        assert_eq!(k.step(TAB, &step), Ok(None));
        k.marks.at("another", 1, false, None);
        assert_eq!(k.step(TAB, &step), Ok(None));
        // Without a Tether that could know more it is looked at.
        assert_eq!(Known { alone: true, ..k.clone() }.step(TAB, &step), Err(Unread { once: false }));
        assert_eq!(Known { marks: Spoken::lost(), ..Known::default() }.step(TAB, &step), Err(Unread { once: false }));
        k.marks.at("s", 1, false, Some(1));
        assert_eq!(k.step(TAB, &step), Err(Unread { once: false }));
        let mut k = Known { rights: vec![right()], ..Known::default() };
        assert_eq!(k.step(TAB, &step), Err(Unread { once: false }));
    }

    #[test]
    fn an_enter_belongs_to_the_next_prompt_and_to_no_later_one() {
        let enter = |s, works| known(&[sent(None, Owner, s, works)]);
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

    /// What the guard goes by without Tether. Nothing in it can be traced to the words of the person.
    #[test]
    fn the_file_says_what_is_needed_and_no_words_of_the_person() {
        let dir = std::env::temp_dir().join(format!("tether-guard-turns-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let g = Guard::default();
        g.begin(&dir);
        g.entered(TAB, false, Key::Sends);
        g.answer(Some(TAB), &json!({ "prompt": "My own words", "id": "a", "session": "s", "file": file() }), REST);
        assert_eq!(serde_json::from_slice::<Value>(&std::fs::read(dir.join(FILE)).unwrap()).unwrap(), json!(Known::default()), "nothing is in force");
        let at = g.gives(TAB, "Go on.").unwrap();
        g.wrote(TAB, Owner, "More of mine", false);
        g.wrote(TAB, Nobody, "News", false);
        let said = seen(&[Start { id: "a".into(), kind: Kind::Typed, at: at + 1, words: mark("My own words"), ..Start::default() }]);
        assert_eq!(g.answer(Some(TAB), &json!({ "id": "a", "turn": "a", "session": "s", "seen": said, "cwd": PATH }), REST)["guarded"], false);
        let text = std::fs::read_to_string(dir.join(FILE)).unwrap();
        assert!(["My own words", "More of mine"].iter().all(|w| !text.contains(&mark(w)) && !text.contains(w)), "{text}");
        assert!(text.contains(&mark("News")) && !read(&dir.join(FILE)).unwrap().marks.is_quiet("s"));
        // A command of the same turn, and one of a turn that nobody has heard of.
        let asked = |id: &str| alone(&dir, Some(TAB), &json!({ "id": id, "turn": id, "session": "s", "seen": said, "last": true, "cwd": PATH }));
        assert_eq!(asked("a")["guarded"], false);
        assert_eq!((&asked("b")["persona"], &asked("b")["why"]), (&json!(true), &json!(helps(UNSAID, true))));
        // The next Tether knows the mark.
        let next = Guard::default();
        next.begin(&dir);
        assert_eq!(next.answer(Some(TAB), &json!({ "id": "b", "session": "s", "last": true }), REST)["persona"], true);
        // A file of an older Tether still reads.
        let old = json!({ "rights": [right()], "turns": { TAB: [["a", "owner"]] }, "sent": {}, "sessions": ["s"] });
        assert_eq!(serde_json::from_value::<Known>(old).unwrap().rights, [right()]);
        std::fs::write(dir.join(FILE), "half").unwrap();
        assert!(["a", "b"].iter().all(|id| asked(id)["persona"] == true && asked(id)["why"].is_string()), "nobody knows what it said");
        let mended = Guard::default();
        mended.begin(&dir);
        assert!(!mended.lock().known.marks.is_quiet("another") && read(&dir.join(FILE)).is_some());
        // What cannot be written down is not given.
        std::fs::remove_file(dir.join(FILE)).unwrap();
        std::fs::create_dir_all(dir.join(FILE).join("x")).unwrap();
        g.lock().known.seen.clear();
        g.not_given(TAB, at, "");
        let before = g.lock().known.marks.clone();
        assert!(g.gives(TAB, "Go on.").is_err());
        assert_eq!(g.lock().known.marks, before);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
