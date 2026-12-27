//! Who began a turn. Claude does not say it, so Tether goes by what it has seen itself: the words that it
//! typed, and for whom, and an Enter of the person. What began in no such way was begun by nobody: a
//! background task that ended, a timer, another session. After a turn of a persona that is still the persona's.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// So long after it was sent a prompt may come that has other words, or whose words Tether does not know.
const NEAR: Duration = Duration::from_secs(30);
/// The same after an Enter where nothing had been typed. It takes what Claude suggests, or does nothing.
const BARE: Duration = Duration::from_secs(3);
/// The same after the end of the turn in which it was sent: it has waited for that.
const AFTER: Duration = Duration::from_secs(10);
/// So long the first message may wait for its session to start, and one of a persona for the end of a turn when no
/// Tether is there to say how that stands.
const LONG: Duration = Duration::from_secs(3600);
/// So long the same words are still known.
const WORDS: Duration = Duration::from_secs(600);
/// So many of them in one terminal.
const SENT: usize = 32;
/// So many sessions are remembered whose last turn was a persona's.
const SESSIONS: usize = 200;
/// So many turns of one session are remembered. A helper of an older one may still work.
const TURNS: usize = 16;
/// How Claude begins what it writes at a prompt by itself.
const MACHINE: &[&str] = &["<task-notification", "<agent-message", "<cross-session-message", "<teammate-message", "<system-reminder", "[SYSTEM NOTIFICATION", "Another Claude session sent"];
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
}

impl First {
    pub(crate) fn of(spec: &crate::types::PtySpec) -> First {
        let args = spec.args.as_deref().unwrap_or_default();
        let words = args.iter().position(|a| a == "--").map(|n| args[n + 1..].join(" "));
        First { words, by: spec.by.unwrap_or_default(), session: crate::remote::resumed_id(args).map(String::from) }
    }
}

/// What a terminal says of its turns.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Rest {
    /// None: not known.
    pub works: Option<bool>,
    /// When it came to rest last.
    pub rested: Option<Instant>,
}

/// What the person has given for a project.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Right {
    pub folders: Vec<PathBuf>,
    /// Their repository of it, see `git::Place`.
    pub own: Option<String>,
    /// A persona may set sessions going that ask for no permission.
    pub unasked: bool,
}

/// Something that begins a turn, once Claude has it.
#[derive(Clone, Debug)]
struct Sent {
    id: u64,
    /// None: the person has typed it, and Tether does not know what stood there.
    words: Option<String>,
    by: By,
    at: Instant,
    /// The end of the first turn after this is what it waits for, when it was sent into one.
    from: Instant,
    works: bool,
    near: Duration,
    /// The next prompt can be this one, whatever its words are.
    loose: bool,
}

impl Sent {
    fn new(words: Option<&str>, by: By, works: bool, near: Duration) -> Sent {
        let now = Instant::now();
        Sent { id: 0, words: words.map(plain), by, at: now, from: now, works, near, loose: true }
    }

    fn is_near(&self, rest: Rest) -> bool {
        match rest.rested.filter(|r| *r > self.from) {
            Some(over) if self.works => over.elapsed() < AFTER,
            // However long that turn is.
            None if self.works && rest.works == Some(true) => true,
            // It was sent at rest, or nobody can say whether that turn has ended.
            _ => self.at.elapsed() < self.near,
        }
    }

    /// For the guard when no Tether is there. In the time of the clock.
    fn until(&self) -> u64 {
        let more = if self.works { LONG } else { self.near };
        crate::shelf::now().saturating_sub(ms(self.at.elapsed())) + ms(more)
    }
}

fn ms(d: Duration) -> u64 {
    d.as_millis() as u64
}

#[derive(Default)]
struct Tab {
    /// Its program has called the guard, so it has one.
    heard: bool,
    /// What has not arrived yet, the oldest first.
    sent: Vec<Sent>,
}

/// Also as the file reads: for the guard when no Tether is there. It can only forbid.
#[derive(Default, Serialize, Deserialize)]
struct Known {
    rights: Vec<Right>,
    /// By terminal, the newest last. Each with Claude's name for the prompt that began it.
    turns: HashMap<String, Vec<(String, By)>>,
    /// The terminals where words of a persona are on their way, and until when any prompt can be them.
    #[serde(default)]
    coming: HashMap<String, u64>,
    /// The sessions whose last turn was a persona's, wherever they go on.
    #[serde(default)]
    sessions: Vec<String>,
}

impl Known {
    /// Whether the guard looks at what this turn does. The inner one: the person's repository.
    fn holds(&self, tab: &str, id: &str, folders: &[PathBuf]) -> Option<Option<String>> {
        let right = self.right(folders);
        let turns = self.turns.get(tab).map(Vec::as_slice).unwrap_or_default();
        // One that nobody has heard of: not the person's, and maybe a part of the one before.
        let new = if self.coming.contains_key(tab) || self.last(tab) == Some(By::Persona) { By::Persona } else { By::Nobody };
        let by = turns.iter().rev().find(|(t, _)| t == id).map_or(new, |(_, by)| *by);
        (by == By::Persona || (by == By::Nobody && right.is_some())).then(|| right.and_then(|r| r.own.clone()))
    }

    fn last(&self, tab: &str) -> Option<By> {
        self.turns.get(tab)?.last().map(|(_, by)| *by)
    }

    fn begins(&mut self, tab: &str, id: &str, by: By) {
        let turns = self.turns.entry(tab.into()).or_default();
        turns.push((id.into(), by));
        if turns.len() > TURNS {
            turns.remove(0);
        }
    }

    /// Whether a persona may set this going.
    fn may(&self, what: &Value) -> bool {
        what["mode"].as_str().is_some_and(|m| ASKS.contains(&m)) || self.right(&folders(what)).is_some_and(|r| r.unasked)
    }

    fn right(&self, folders: &[PathBuf]) -> Option<&Right> {
        self.rights.iter().find(|r| r.folders.iter().any(|f| folders.iter().any(|at| at.starts_with(f))))
    }

    /// Something in it forbids.
    fn counts(&self) -> bool {
        !self.rights.is_empty() || !self.coming.is_empty() || !self.sessions.is_empty() || self.turns.values().flatten().any(|(_, by)| *by == By::Persona)
    }
}

#[derive(Default)]
struct State {
    file: Option<PathBuf>,
    written: bool,
    known: Known,
    tabs: HashMap<String, Tab>,
    count: u64,
}

/// Belongs to the terminals of one Tether.
#[derive(Default)]
pub struct Guard(Mutex<State>);

/// Without the breaks of lines and the spaces that a terminal makes of them.
fn plain(words: &str) -> String {
    words.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn folders(what: &Value) -> Vec<PathBuf> {
    ["cwd", "project"].iter().filter_map(|k| what[k].as_str()).filter(|p| !p.is_empty()).map(real).collect()
}

fn real(p: impl AsRef<Path>) -> PathBuf {
    crate::os::canonical(&p).unwrap_or_else(|_| p.as_ref().into())
}

impl Guard {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// `dir`: where the guard in a session looks for this Tether. What the one before it left there holds until
    /// `give` says something else.
    pub(crate) fn begin(&self, dir: &Path) {
        let mut s = self.lock();
        let file = dir.join(FILE);
        if let Some(known) = read(&file) {
            for (tab, until) in &known.coming {
                // An old one still says whose a prompt is that nobody has answered.
                let near = if *until > crate::shelf::now() { NEAR } else { Duration::ZERO };
                s.tabs.entry(tab.clone()).or_default().sent.push(Sent::new(None, By::Persona, false, near));
            }
            (s.known, s.written) = (known, true);
        }
        s.file = Some(file);
    }

    /// The projects in which the person has given a right, all of them. Nothing in the window calls this yet.
    pub fn give(&self, rights: Vec<Right>) {
        let mut s = self.lock();
        s.known.rights = rights.into_iter().map(|r| Right { folders: r.folders.iter().map(real).collect(), ..r }).collect();
        s.save();
    }

    /// Another program begins in this terminal. What was on its way to the one before is gone.
    pub(crate) fn starts(&self, tab: &str, first: &First) {
        let mut s = self.lock();
        let had = s.known.turns.remove(tab);
        let same = had.as_ref().and_then(|t| t.last()).is_some_and(|(_, by)| *by == By::Persona);
        if first.session.as_ref().is_some_and(|of| same || s.known.sessions.contains(of)) {
            s.known.begins(tab, "", By::Persona);
        }
        s.tabs.insert(tab.into(), Tab::default());
        if let Some(words) = &first.words {
            s.sends(tab, Sent::new(Some(words), first.by, false, LONG));
        }
        s.save();
    }

    pub(crate) fn ends(&self, tab: &str) {
        let mut s = self.lock();
        let words = s.tabs.remove(tab).is_some_and(|t| t.sent.iter().any(|w| w.by == By::Persona));
        if s.known.turns.remove(tab).is_some() || words {
            s.save();
        }
    }

    /// The person pressed Enter there. `works`: a turn runs, so what they wrote waits for its end or goes into
    /// it. `bare`: they had typed nothing.
    pub(crate) fn entered(&self, tab: &str, works: bool, bare: bool) {
        if !(works && bare) {
            self.lock().sends(tab, Sent::new(None, By::Owner, works, if bare { BARE } else { NEAR }));
        }
    }

    /// Tether is about to send these words there; `unsent` takes it back. None: the guard could not know of
    /// it without Tether, so they must not go.
    pub(crate) fn wrote(&self, tab: &str, by: By, words: &str, works: bool) -> Option<u64> {
        let mut s = self.lock();
        let id = s.sends(tab, Sent::new(Some(words), by, works, NEAR));
        if by == By::Persona && !s.save() {
            s.tabs.get_mut(tab)?.sent.retain(|w| w.id != id);
            return None;
        }
        Some(id)
    }

    pub(crate) fn unsent(&self, tab: &str, id: u64) {
        let mut s = self.lock();
        if let Some(t) = s.tabs.get_mut(tab) {
            t.sent.retain(|w| w.id != id);
        }
        s.save();
    }

    /// Whether the program in this terminal has a guard. One that has not called it yet counts as without.
    pub fn stands(&self, tab: &str) -> bool {
        self.lock().tabs.get(tab).is_some_and(|t| t.heard)
    }

    /// What the guard in a session asks.
    pub(crate) fn answer(&self, tab: Option<&str>, what: &Value, rest: Rest) -> Value {
        let tab = tab.unwrap_or_default();
        let id = what["id"].as_str().unwrap_or_default();
        let mut s = self.lock();
        let State { tabs, known, .. } = &mut *s;
        let its = tabs.entry(tab.into()).or_default();
        its.heard = true;
        let Some(prompt) = what["prompt"].as_str() else {
            let new = !known.turns.get(tab).is_some_and(|t| t.iter().any(|(i, _)| i == id));
            if let Some(n) = its.sent.iter().position(|w| w.by == By::Persona).filter(|_| new) {
                // Its prompt came while nobody answered.
                its.sent.remove(n);
                known.begins(tab, id, By::Persona);
                s.save();
            }
            let holds = s.known.holds(tab, id, &folders(what));
            return json!({ "guarded": holds.is_some(), "own": holds.flatten() });
        };
        let mut by = its.began_by(prompt, rest);
        if by == By::Persona && !known.may(what) {
            s.save();
            return json!({ "guarded": true, "block": true });
        }
        if by == By::Nobody && known.last(tab) == Some(By::Persona) {
            by = By::Persona;
        }
        known.begins(tab, id, by);
        if let Some(session) = what["session"].as_str().filter(|n| !n.is_empty()) {
            if by != By::Nobody {
                known.sessions.retain(|k| k != session);
            }
            if by == By::Persona {
                known.sessions.push(session.into());
                let more = known.sessions.len().saturating_sub(SESSIONS);
                known.sessions.drain(..more);
            }
        }
        s.save();
        json!({ "guarded": by == By::Persona })
    }
}

impl Tab {
    fn began_by(&mut self, prompt: &str, rest: Rest) -> By {
        let prompt = plain(prompt);
        for w in &mut self.sent {
            w.loose &= w.is_near(rest);
        }
        self.sent.retain(|w| w.loose || (w.words.is_some() && w.at.elapsed() < WORDS));
        let is = |w: &Sent| w.words.as_ref() == Some(&prompt);
        let same = (0..self.sent.len()).filter(|n| is(&self.sent[*n])).min_by_key(|n| self.sent[*n].by);
        let find = |f: &dyn Fn(&Sent) -> bool| self.sent.iter().position(|w| w.loose && f(w));
        let joined = || find(&|w| w.by == By::Persona && w.words.as_ref().is_some_and(|t| prompt.contains(t.as_str())));
        // What was sent may still be on its way when Claude says something at the prompt by itself.
        let itself = MACHINE.iter().any(|m| prompt.starts_with(m));
        let next = || find(&|w| w.by == By::Persona).or_else(|| find(&|w| w.by == By::Owner)).filter(|_| !itself);
        let by = same.or_else(joined).or_else(next).map_or(By::Nobody, |n| self.sent.remove(n).by);
        // A turn begins now, and the others wait for its end.
        for w in &mut self.sent {
            (w.works, w.from) = (true, Instant::now());
        }
        by
    }
}

impl State {
    fn sends(&mut self, tab: &str, mut one: Sent) -> u64 {
        self.count += 1;
        one.id = self.count;
        let sent = &mut self.tabs.entry(tab.into()).or_default().sent;
        sent.push(one);
        if sent.len() > SENT {
            // Never one of a persona: then its turn would be another's.
            let n = sent.iter().position(|w| w.by != By::Persona).unwrap_or(0);
            sent.remove(n);
        }
        self.count
    }

    /// Whether the file says now what is known.
    fn save(&mut self) -> bool {
        let coming = |t: &Tab| t.sent.iter().filter(|w| w.by == By::Persona).map(Sent::until).max();
        self.known.coming = self.tabs.iter().filter_map(|(tab, t)| Some((tab.clone(), coming(t)?))).collect();
        let Some(file) = &self.file else { return true };
        if self.known.counts() {
            let text = serde_json::to_vec(&self.known).unwrap_or_default();
            match crate::peer::store::write_private(file, &text) {
                Ok(()) => self.written = true,
                Err(e) => {
                    eprintln!("tether: what the guard goes by without Tether: {e}");
                    return false;
                }
            }
        } else if std::mem::take(&mut self.written) {
            let _ = std::fs::remove_file(file);
        }
        true
    }
}

fn read(file: &Path) -> Option<Known> {
    serde_json::from_slice(&std::fs::read(file).ok()?).ok()
}

/// The same answer when no Tether is there. A file that cannot be read forbids everything that waits: it
/// stands there only while something is given.
pub(super) fn alone(dir: &Path, tab: Option<&str>, what: &Value) -> Option<Option<String>> {
    let file = dir.join(FILE);
    if matches!(std::fs::symlink_metadata(&file), Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
        return None;
    }
    let Some(known) = read(&file) else { return Some(None) };
    known.holds(tab.unwrap_or_default(), what["id"].as_str().unwrap_or_default(), &folders(what))
}

/// Whether this prompt is stopped when no Tether is there: words of a persona are on their way to a session that
/// asks for no permission.
pub(super) fn stops(dir: &Path, tab: Option<&str>, what: &Value) -> bool {
    let Some(known) = read(&dir.join(FILE)) else { return false };
    known.coming.get(tab.unwrap_or_default()).is_some_and(|until| *until > crate::shelf::now()) && !known.may(what)
}

#[cfg(test)]
mod tests {
    use super::*;

    use By::{Nobody, Owner, Persona};

    fn ago(s: u64) -> Instant {
        Instant::now().checked_sub(Duration::from_secs(s)).expect("this machine runs for longer than that")
    }

    fn sent(words: Option<&str>, by: By, s: u64, works: bool) -> Sent {
        Sent { at: ago(s), from: ago(s), ..Sent::new(words, by, works, NEAR) }
    }

    fn tab(sent: &[Sent]) -> Tab {
        Tab { sent: sent.to_vec(), ..Tab::default() }
    }

    const REST: Rest = Rest { works: Some(false), rested: None };
    const WORKS: Rest = Rest { works: Some(true), rested: None };

    fn rested(s: u64) -> Rest {
        Rest { works: Some(false), rested: Some(ago(s)) }
    }

    #[test]
    fn an_enter_belongs_to_the_next_prompt_and_to_no_later_one() {
        let enter = |s, works| tab(&[sent(None, Owner, s, works)]);
        let mut t = enter(1, false);
        assert_eq!((t.began_by("fix it", REST), t.began_by("fix it", REST)), (Owner, Nobody));
        assert_eq!(enter(31, false).began_by("x", REST), Nobody, "it opened a menu, or the like");
        assert_eq!(enter(40, true).began_by("x", WORKS), Owner, "it goes in without a rest between");
        assert_eq!(enter(40, true).began_by("x", rested(5)), Owner, "it waited for the end of the turn");
        assert_eq!(enter(90, true).began_by("x", rested(11)), Nobody, "it went into that turn");
        assert_eq!(enter(40, true).began_by("x", Rest::default()), Nobody, "nobody knows whether that turn runs");
        assert_eq!(enter(5, true).began_by("x", Rest::default()), Owner);
        assert_eq!(enter(4000, true).began_by("x", WORKS), Owner, "however long that turn is");
        assert_eq!(enter(4000, true).began_by("x", rested(5)), Owner);
        // What comes by itself does not take the place of what is on its way.
        let mut t = enter(1, false);
        assert_eq!((t.began_by("<task-notification>\n done", REST), t.began_by("x", REST)), (Nobody, Owner));
        // It went into a turn, and the next one is not the person's because of it.
        let mut t = enter(500, true);
        assert_eq!((t.began_by("<task-notification>", rested(60)), t.began_by("x", rested(1))), (Nobody, Nobody));
    }

    #[test]
    fn two_messages_in_one_turn_are_both_the_persons() {
        let mut t = tab(&[sent(None, Owner, 300, true), sent(None, Owner, 299, true)]);
        assert_eq!(t.began_by("one", rested(1)), Owner);
        // The turn of the first one takes its time, too.
        for w in &mut t.sent {
            w.from = ago(200);
        }
        assert_eq!((t.began_by("two", rested(2)), t.began_by("three", rested(2))), (Owner, Nobody));
    }

    #[test]
    fn of_the_same_words_those_with_the_least_rights_count() {
        let mut t = tab(&[sent(Some("go"), Owner, 3, false), sent(Some("go"), Nobody, 2, false), sent(Some("go"), Persona, 1, false)]);
        assert_eq!([(); 4].map(|()| t.began_by("go", REST)), [Persona, Nobody, Owner, Nobody]);
        let mut t = tab(&[sent(Some("go"), Owner, 500, false)]);
        assert_eq!((t.began_by("x", REST), t.began_by(" go\n", REST)), (Nobody, Owner), "its words are known for longer");
        assert_eq!(tab(&[sent(Some("go"), Owner, 601, false)]).began_by("go", REST), Nobody);
    }

    #[test]
    fn what_claude_makes_of_the_words_of_a_persona_is_the_personas() {
        for prompt in ["Go on with it.", "[Image #1] Go on.", "<system-reminder>x</system-reminder> Go on.", "something else"] {
            let mut t = tab(&[sent(Some("Go on."), Persona, 1, false), sent(None, Owner, 1, false)]);
            assert_eq!((t.began_by(prompt, REST), t.began_by("and me", REST)), (Persona, Owner), "{prompt}");
        }
        let mut t = tab(&[sent(Some("Go on."), Persona, 1, false)]);
        assert_eq!((t.began_by("<task-notification>", REST), t.began_by("Go on. ", REST)), (Nobody, Persona), "it is still to come");
        // The words got lost. What the person says through Tether is known, and soon everything else is too.
        assert_eq!(tab(&[sent(Some("Go on."), Persona, 1, false), sent(Some("No"), Owner, 0, false)]).began_by("No", REST), Owner);
        assert_eq!(tab(&[sent(Some("Go on."), Persona, 31, false), sent(None, Owner, 0, false)]).began_by("No", REST), Owner);
    }

    #[test]
    fn an_enter_with_nothing_typed_counts_only_for_a_moment() {
        let g = Guard::default();
        g.entered("a", true, true);
        assert!(g.lock().tabs.is_empty(), "nothing waits for the end of the turn");
        g.entered("a", false, true);
        let mut s = g.lock();
        let t = s.tabs.get_mut("a").unwrap();
        t.sent[0].at = ago(4);
        assert_eq!(t.began_by("x", REST), Nobody);
        drop(s);
        g.entered("a", false, true);
        assert_eq!(g.lock().tabs.get_mut("a").unwrap().began_by("what it suggested", REST), Owner);
    }
}
