//! Who began a turn. Claude does not say it, so Tether goes by what it has seen itself: the words that it
//! typed, and for whom, and an Enter of the person. What began in no such way was begun by nobody: a
//! background task that ended, a timer, another session.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// So long after an Enter, or after the end of the turn in which it was pressed, a prompt is still the person's.
const ENTER: Duration = Duration::from_secs(30);
/// So long words that Tether typed may take to arrive.
const WORDS: Duration = Duration::from_secs(600);
/// So many turns of one session are remembered. A helper of an older one may still work.
const TURNS: usize = 16;
/// How Claude begins what it writes at a prompt by itself.
const MACHINE: &[&str] = &["<task-notification", "<agent-message", "<cross-session-message", "<teammate-message", "<system-reminder", "[SYSTEM NOTIFICATION", "Another Claude session sent"];
/// Claude asks for permission in these, or has its own check. Any other one is taken for one without.
const ASKS: &[&str] = &["default", "acceptEdits", "plan", "dontAsk", "auto"];
const FILE: &str = "guard.json";

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum By {
    Owner,
    Persona,
    Nobody,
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

#[derive(Default)]
struct Tab {
    /// Its program has called the guard, so it has one.
    heard: bool,
    /// What Tether has typed there and what has not arrived yet.
    words: Vec<(String, By, Instant)>,
    /// When the person pressed Enter, and whether a turn ran then.
    enter: Option<(Instant, bool)>,
}

/// Also as the file reads: for the guard when no Tether is there. It can only forbid.
#[derive(Default, Serialize, Deserialize)]
struct Known {
    rights: Vec<Right>,
    /// By terminal, the newest last. Each with Claude's name for the prompt that began it.
    turns: HashMap<String, Vec<(String, By)>>,
}

impl Known {
    /// Whether the guard looks at what this turn does. The inner one: the person's repository.
    fn holds(&self, tab: &str, id: &str, folders: &[PathBuf]) -> Option<Option<String>> {
        let right = self.right(folders);
        let turns = self.turns.get(tab).map(Vec::as_slice).unwrap_or_default();
        // One that nobody has heard of: not the person's, and maybe a part of the one before.
        let new = if turns.last().is_some_and(|(_, by)| *by == By::Persona) { By::Persona } else { By::Nobody };
        let by = turns.iter().rev().find(|(t, _)| t == id).map_or(new, |(_, by)| *by);
        (by == By::Persona || (by == By::Nobody && right.is_some())).then(|| right.and_then(|r| r.own.clone()))
    }

    fn right(&self, folders: &[PathBuf]) -> Option<&Right> {
        self.rights.iter().find(|r| r.folders.iter().any(|f| folders.iter().any(|at| at.starts_with(f))))
    }

    /// Something in it forbids.
    fn counts(&self) -> bool {
        !self.rights.is_empty() || self.turns.values().flatten().any(|(_, by)| *by == By::Persona)
    }
}

#[derive(Default)]
struct State {
    file: Option<PathBuf>,
    written: bool,
    known: Known,
    tabs: HashMap<String, Tab>,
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

    /// Another program begins in this terminal. `first`: the words that the person starts it with.
    pub(crate) fn starts(&self, tab: &str, first: Option<&str>) {
        let mut s = self.lock();
        let had = s.known.turns.remove(tab).is_some();
        let t = s.tabs.entry(tab.into()).or_default();
        (t.heard, t.enter) = (false, None);
        if let Some(first) = first {
            t.words.push((plain(first), By::Owner, Instant::now()));
        }
        if had {
            s.save();
        }
    }

    pub(crate) fn ends(&self, tab: &str) {
        let mut s = self.lock();
        s.tabs.remove(tab);
        if s.known.turns.remove(tab).is_some() {
            s.save();
        }
    }

    /// The person pressed Enter there. `works`: a turn runs, so what they wrote may wait for its end.
    pub(crate) fn entered(&self, tab: &str, works: bool) {
        self.lock().tabs.entry(tab.into()).or_default().enter = Some((Instant::now(), works));
    }

    /// Tether types these words there and sends them.
    pub(crate) fn wrote(&self, tab: &str, by: By, words: &str) {
        let mut s = self.lock();
        let t = s.tabs.entry(tab.into()).or_default();
        t.words.retain(|(_, _, at)| at.elapsed() < WORDS);
        t.words.push((plain(words), by, Instant::now()));
    }

    /// Whether the program in this terminal has a guard. One that has not called it yet counts as without.
    pub fn stands(&self, tab: &str) -> bool {
        self.lock().tabs.get(tab).is_some_and(|t| t.heard)
    }

    /// What the guard in a session asks. `rested`: when its terminal came to rest last.
    pub(crate) fn answer(&self, tab: Option<&str>, what: &Value, rested: Option<Instant>) -> Value {
        let tab = tab.unwrap_or_default();
        let id = what["id"].as_str().unwrap_or_default();
        let mut s = self.lock();
        s.tabs.entry(tab.into()).or_default().heard = true;
        let Some(prompt) = what["prompt"].as_str() else {
            let holds = s.known.holds(tab, id, &folders(what));
            return json!({ "guarded": holds.is_some(), "own": holds.flatten() });
        };
        let by = s.tabs.entry(tab.into()).or_default().began_by(prompt, rested);
        if by == By::Persona {
            let asks = what["mode"].as_str().is_some_and(|m| ASKS.contains(&m));
            if !asks && !s.known.right(&folders(what)).is_some_and(|r| r.unasked) {
                return json!({ "guarded": true, "block": true });
            }
        }
        let turns = s.known.turns.entry(tab.into()).or_default();
        turns.push((id.into(), by));
        if turns.len() > TURNS {
            turns.remove(0);
        }
        s.save();
        json!({ "guarded": by == By::Persona })
    }
}

impl Tab {
    fn began_by(&mut self, prompt: &str, rested: Option<Instant>) -> By {
        let prompt = plain(prompt);
        self.words.retain(|(_, _, at)| at.elapsed() < WORDS);
        if let Some(n) = self.words.iter().position(|(w, ..)| *w == prompt) {
            let by = self.words.remove(n).1;
            if by == By::Owner {
                self.enter = None;
            }
            return by;
        }
        // What the person has sent may still be on its way.
        if MACHINE.iter().any(|m| prompt.starts_with(m)) {
            return By::Nobody;
        }
        let Some((at, works)) = self.enter.take() else { return By::Nobody };
        let since = if works { rested.filter(|r| *r > at) } else { Some(at) };
        if since.is_none_or(|s| s.elapsed() < ENTER) { By::Owner } else { By::Nobody }
    }
}

impl State {
    fn save(&mut self) {
        let Some(file) = &self.file else { return };
        if self.known.counts() {
            let text = serde_json::to_vec(&self.known).unwrap_or_default();
            match crate::peer::store::write_private(file, &text) {
                Ok(()) => self.written = true,
                Err(e) => eprintln!("tether: what the guard goes by without Tether: {e}"),
            }
        } else if std::mem::take(&mut self.written) {
            let _ = std::fs::remove_file(file);
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(enter: Option<(u64, bool)>) -> Tab {
        Tab { enter: enter.map(|(ago, works)| (Instant::now().checked_sub(Duration::from_secs(ago)).unwrap(), works)), ..Tab::default() }
    }

    #[test]
    fn an_enter_belongs_to_the_next_prompt_and_to_no_later_one() {
        let ago = |s| Instant::now().checked_sub(Duration::from_secs(s));
        let mut t = tab(Some((1, false)));
        assert_eq!((t.began_by("fix it", None), t.began_by("fix it", None)), (By::Owner, By::Nobody));
        assert_eq!(tab(Some((31, false))).began_by("x", None), By::Nobody, "it opened a menu, or the like");
        assert_eq!(tab(Some((31, true))).began_by("x", None), By::Owner, "the turn still runs");
        assert_eq!(tab(Some((40, true))).began_by("x", ago(5)), By::Owner, "it waited for the end of the turn");
        assert_eq!(tab(Some((90, true))).began_by("x", ago(60)), By::Nobody);
        assert_eq!(tab(Some((40, true))).began_by("x", ago(50)), By::Owner, "that was an earlier rest");
        // Sent from a page: the words are known, or Claude has put a picture before them. Never both.
        for (prompt, next) in [("look", By::Nobody), ("[Image #1] look", By::Nobody)] {
            let mut t = tab(Some((1, false)));
            t.words.push(("look".into(), By::Owner, Instant::now()));
            assert_eq!((t.began_by(prompt, None), t.began_by("x", None)), (By::Owner, next), "{prompt}");
        }
        // What comes by itself does not take the place of what is on its way.
        let mut t = tab(Some((1, false)));
        assert_eq!((t.began_by("<task-notification>\n done", None), t.began_by("x", None)), (By::Nobody, By::Owner));
    }
}
