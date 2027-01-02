//! A session that ends its answer with "Shall I merge it?" rests like one that is done, and nobody
//! hears it. When such an answer has come to rest in a terminal here, its question goes to the
//! others that stop a session: beside the files, at the top of the screen and on the phone.
//!
//! The answer is the person's own words, typed at the prompt of that session. It is only read what
//! Claude said last, and only once it rests.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::ask::{Ask, Asks};
use crate::pty::{claude_title, Doing, Held, PtyManager};
use crate::sessions::{self, LastAnswer};
use crate::{goahead, shelf};

const LOOK: Duration = Duration::from_secs(1);
/// So long it has to rest. Less than `call` waits, which says then that it asks.
const RESTS: Duration = Duration::from_secs(2);
/// The transcript may be written a moment after the session has said that it rests.
const TRIES: u8 = 4;
/// So long after it has come to rest, its question is known if there is one.
pub const LOOKED: Duration = Duration::from_secs(5);
/// How often to see whether an open question is still the last thing said there.
const STILL: Duration = Duration::from_secs(30);
/// What an older answer asked is not brought up when Tether starts.
const YOUNG: u64 = 12 * 3600 * 1000;
/// So many that were put away are remembered. Older ones are not young any more.
const MOST_AWAY: usize = 500;

/// The answers whose question the person has put away. In a file: the sessions rest on while Tether
/// starts anew, and would ask again. The window and the service of one machine share it.
#[derive(Clone)]
pub struct Away(Arc<(PathBuf, Mutex<Vec<String>>)>);

impl Away {
    pub fn open(dir: &Path) -> Away {
        let file = dir.join("ask.away.json");
        Away(Arc::new((file, Mutex::default())))
    }

    /// What stands in the file goes before what is known here: the other one may have added to it.
    fn all(&self) -> std::sync::MutexGuard<'_, Vec<String>> {
        let mut known = self.0.1.lock().unwrap_or_else(|p| p.into_inner());
        let mut all: Vec<String> = std::fs::read(&self.0.0).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        all.extend(known.iter().filter(|a| !all.contains(a)).cloned().collect::<Vec<_>>());
        *known = all;
        known
    }

    fn has(&self, answer: &str) -> bool {
        self.all().iter().any(|a| a == answer)
    }

    pub fn add(&self, ask: &Ask) {
        let Some(answer) = ask.input["answer"].as_str() else { return };
        let mut all = self.all();
        all.push(answer.into());
        let over = all.len().saturating_sub(MOST_AWAY);
        all.drain(..over);
        // Without it the question comes once more after a restart, and no more.
        if let Ok(b) = serde_json::to_vec(&*all) {
            let _ = crate::peer::store::write_private(&self.0.0, &b);
        }
    }
}

#[derive(Debug, PartialEq)]
enum Do {
    Nothing,
    Read,
    /// Is the question still the last thing said?
    See,
    /// The same after a turn that nobody may have seen. One that was answered or put away is over then.
    Anew,
    Withdraw,
}

#[derive(Default)]
struct Tab {
    rests: Option<Instant>,
    /// What `PtyManager::rested` said at the last look.
    came: Option<(Option<Instant>, u64)>,
    tries: u8,
    /// The last answer that was read. The same one does not ask twice.
    read: Option<String>,
    ask: Option<u64>,
    seen: Option<Instant>,
}

impl Tab {
    fn step(&mut self, doing: Option<Doing>, came: Option<(Option<Instant>, u64)>, at: Instant) -> Do {
        if doing != Some(Doing::Rests) {
            (self.rests, self.tries) = (None, 0);
            return if self.ask.is_some() { Do::Withdraw } else { Do::Nothing };
        }
        // It may have worked and come to rest again between two looks.
        if came != self.came {
            (self.came, self.rests, self.tries) = (came, Some(at), 0);
            return if self.ask.is_some() { Do::Anew } else { Do::Nothing };
        }
        let since = *self.rests.get_or_insert(at);
        if self.ask.is_some() {
            let due = at.duration_since(*self.seen.get_or_insert(at)) >= STILL;
            if due {
                self.seen = Some(at);
            }
            return if due { Do::See } else { Do::Nothing };
        }
        if self.tries < TRIES && at.duration_since(since) >= RESTS + LOOK * self.tries.into() {
            self.tries += 1;
            return Do::Read;
        }
        Do::Nothing
    }

    /// What the last answer asks, when it is a new one that asks for a go-ahead.
    fn asks(&mut self, last: Option<LastAnswer>, now: u64, away: &Away) -> Option<(String, LastAnswer)> {
        let last = last.filter(|l| self.read.as_ref() != Some(&l.id))?;
        self.tries = TRIES;
        self.read = Some(last.id.clone());
        let question = goahead::go_ahead(&last.text).filter(|_| now.saturating_sub(last.at_ms) < YOUNG && !away.has(&last.id))?;
        Some((question, last))
    }
}

/// Their questions come, and the person's words go to them. Once in each Tether.
pub fn open(ptys: &PtyManager, dir: &Path) {
    let p = ptys.clone();
    ptys.asks().on_words(move |ask, text, by| tell(&p, ask, text, by));
    let away = Away::open(dir);
    let a = away.clone();
    ptys.asks().on_away(move |ask| a.add(ask));
    watch(ptys.clone(), ptys.asks().clone(), away);
}

/// Looks at the sessions in the terminals of this computer for as long as Tether runs.
fn watch(ptys: PtyManager, asks: Asks, away: Away) {
    let _ = std::thread::Builder::new().name("written".into()).spawn(move || {
        let mut all: HashMap<String, Tab> = HashMap::new();
        loop {
            // One that stands there goes from every place as soon as its session goes on.
            let open = all.values().any(|t| t.ask.is_some());
            std::thread::sleep(if open { LOOK / 4 } else { LOOK });
            // None: the terminals are on their way to the next Tether, which asks again.
            let Some(there) = ptys.list_settled() else { continue };
            let there: Vec<String> = there.into_iter().filter(|p| claude_title(&p.note).is_some()).map(|p| p.id).collect();
            for id in &there {
                all.entry(id.clone()).or_default();
            }
            all.retain(|id, tab| there.contains(id) || !tab.ask.is_none_or(|a| asks.withdraw(a)));
            for id in &there {
                let Some(tab) = all.get_mut(id) else { continue };
                match tab.step(ptys.doing(id), ptys.rested(id), Instant::now()) {
                    Do::Nothing => {}
                    Do::Read => {
                        let Some((session, cwd)) = shelf::by_tab(&ptys, id).and_then(|b| Some((b.session?, b.cwd))) else { continue };
                        if let Some((question, answer)) = tab.asks(sessions::last_answer(&session), shelf::now(), &away) {
                            tab.ask = asks.put_written(id, &session, &cwd, &question, &answer);
                            tab.seen = None;
                        }
                    }
                    Do::See => {
                        // Not there: it was answered or put away.
                        let open = asks.written_in(id);
                        if open.is_some_and(|a| stands(&ptys, &a) == Some(false)) && tab.ask.is_some_and(|a| asks.withdraw(a)) {
                            // Another conversation runs there now, or something was said to this one.
                            (tab.ask, tab.tries) = (None, 0);
                        }
                    }
                    Do::Anew => {
                        let open = asks.written_in(id);
                        if open.is_none_or(|a| stands(&ptys, &a) == Some(false)) && tab.ask.is_some_and(|a| asks.withdraw(a)) {
                            tab.ask = None;
                        }
                    }
                    Do::Withdraw => {
                        // Its answer may be on its way at this moment: then it is asked again.
                        if tab.ask.is_some_and(|a| asks.withdraw(a)) {
                            tab.ask = None;
                        }
                    }
                }
            }
        }
    });
}

/// Whether the question is still the last thing said, in the conversation that this terminal shows.
/// None when nobody can tell which one that is.
fn stands(ptys: &PtyManager, ask: &Ask) -> Option<bool> {
    let session = shelf::by_tab(ptys, ask.tab.as_deref()?)?.session?;
    Some(session == ask.session && sessions::last_answer(&session).is_some_and(|l| ask.input["answer"] == l.id.as_str()))
}

/// The words as they may be typed: a first sign of these makes a command of them.
fn sayable(text: &str) -> Result<&str, String> {
    let text = text.trim_matches(|c: char| c.is_whitespace() || c.is_control());
    if text.is_empty() {
        return Err("Write your answer first.".into());
    }
    if text.starts_with(['/', '!', '#', '&']) {
        return Err("An answer cannot begin with /, !, # or &. Open its tab for that.".into());
    }
    Ok(text)
}

/// Types the person's answer into its session, and only as an answer to this question. `by`: whose the turn is
/// that begins with it.
pub fn tell(ptys: &PtyManager, ask: &Ask, text: &str, by: crate::guard::By) -> Result<(), String> {
    const ON: &str = "The session has gone on. Look at its tab.";
    let text = sayable(text)?;
    let tab = ask.tab.as_deref().ok_or(ON)?;
    match ptys.held(tab) {
        Some(Held::Typed) => return Err("Something may stand at its prompt. Open its tab.".into()),
        None if ptys.doing(tab) == Some(Doing::Rests) && stands(ptys, ask) == Some(true) => {}
        _ => return Err(ON.into()),
    }
    if ptys.nudge_for(by, tab, text) { Ok(()) } else { Err("It could not be sent. Open its tab: your words may stand at its prompt.".into()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Seconds, and what the session does; what is to be done then.
    fn run(tab: &mut Tab, from: Instant, steps: &[(u64, Doing)]) -> Vec<(u64, Do)> {
        steps.iter().map(|(s, d)| (*s, tab.step(Some(*d), None, from + Duration::from_secs(*s)))).filter(|(_, d)| *d != Do::Nothing).collect()
    }

    fn last(id: &str, at_ms: u64, text: &str) -> Option<LastAnswer> {
        Some(LastAnswer { id: id.into(), at_ms, text: text.into() })
    }

    #[test]
    fn it_is_read_a_few_times_after_it_has_come_to_rest() {
        use Doing::*;
        let from = Instant::now();
        let mut t = Tab::default();
        assert_eq!(run(&mut t, from, &[(0, Works), (1, Rests), (2, Works), (3, Rests), (4, Rests)]), [], "a pause between two steps");
        assert_eq!(run(&mut t, from, &[(5, Rests), (6, Rests), (7, Rests), (8, Rests), (9, Rests), (99, Rests)]), [5, 6, 7, 8].map(|s| (s, Do::Read)));
        assert_eq!(run(&mut t, from, &[(100, Works), (101, Rests), (103, Rests)]), [(103, Do::Read)], "after its next work again");
        let mut t = Tab::default();
        let often = (0..40).filter(|i| t.step(Some(Rests), None, from + LOOK / 4 * *i) == Do::Read).collect::<Vec<_>>();
        assert_eq!(often, [8, 12, 16, 20], "not sooner when it is looked at more often");
        assert_eq!(t.step(None, None, from), Do::Nothing, "it has said nothing about itself");
        for other in [Works, Asks, Failed, Ended] {
            assert_eq!(run(&mut Tab { ask: Some(1), ..Tab::default() }, from, &[(0, Rests), (1, Rests), (2, other)]), [(2, Do::Withdraw)]);
        }
        let mut t = Tab { ask: Some(1), ..Tab::default() };
        assert_eq!(run(&mut t, from, &[(0, Rests), (29, Rests), (30, Rests), (31, Rests), (60, Rests)]), [(30, Do::See), (60, Do::See)]);
    }

    #[test]
    fn a_turn_between_two_looks_counts_too() {
        let from = Instant::now();
        let after = |s: u64| from + Duration::from_secs(s);
        let mut t = Tab::default();
        let look = |t: &mut Tab, came: u64, s: std::ops::Range<u64>| -> Vec<(u64, Do)> {
            s.map(|s| (s, t.step(Some(Doing::Rests), Some((None, came)), after(s)))).filter(|(_, d)| *d != Do::Nothing).collect()
        };
        assert_eq!(look(&mut t, 1, 0..9), [2, 3, 4, 5].map(|s| (s, Do::Read)));
        assert_eq!(look(&mut t, 2, 10..20), [12, 13, 14, 15].map(|s| (s, Do::Read)), "nobody saw it work");
        // The question of the turn before is looked at once more, and goes only when it is over.
        t.ask = Some(1);
        assert_eq!(look(&mut t, 3, 20..30), [(20, Do::Anew)]);
        t.ask = None;
        assert_eq!(look(&mut t, 3, 30..32), [(30, Do::Read), (31, Do::Read)]);
        assert_eq!(t.step(Some(Doing::Rests), Some((Some(from), 3)), after(32)), Do::Nothing, "its terminal says so too");
        assert_eq!(t.step(Some(Doing::Rests), Some((Some(from), 3)), after(34)), Do::Read);
    }

    #[test]
    fn one_answer_asks_once() {
        let now = 100 * YOUNG;
        let dir = crate::machines::tests::temp_dir("away");
        let away = Away::open(&dir);
        let mut t = Tab::default();
        assert_eq!(t.asks(None, now, &away), None);
        assert_eq!(t.tries, 0, "it is not written yet");
        let green = "Green. Shall I merge the branch into main right away?";
        assert_eq!(t.asks(last("a", now - 5, green), now, &away), last("a", now - 5, green).map(|l| ("Shall I merge the branch into main right away?".into(), l)));
        assert_eq!(t.tries, TRIES);
        assert_eq!(t.asks(last("a", now - 5, green), now, &away), None, "it was answered or put away");
        assert_eq!(t.asks(last("b", now, "Merged."), now, &away), None);
        assert!(t.asks(last("c", now, "Shall I delete the branch?"), now, &away).is_some());
        // The first look after a start of Tether.
        assert!(Tab::default().asks(last("d", now - YOUNG + 1, "Shall I?"), now, &away).is_some());
        assert_eq!(Tab::default().asks(last("d", now - YOUNG, "Shall I?"), now, &away), None, "a session that rests since yesterday");
        // Put away, and Tether starts anew while the session rests on.
        away.add(&Ask { id: 1, tab: None, session: "s".into(), cwd: "/".into(), tool: crate::ask::WRITTEN.into(), input: serde_json::json!({ "answer": "d" }), at: 0, machine: String::new(), label: String::new(), ..Ask::default() });
        let away = Away::open(&dir);
        assert_eq!(Tab::default().asks(last("d", now - 5, "Shall I?"), now, &away), None);
        assert!(Tab::default().asks(last("e", now - 5, "Shall I?"), now, &away).is_some(), "another answer");
        // The service beside the window: what the one puts away is put away for the other, and neither loses its own.
        let put = |a: &Away, id: &str| a.add(&Ask { input: serde_json::json!({ "answer": id }), ..Ask::default() });
        let beside = Away::open(&dir);
        put(&away, "e");
        put(&beside, "f");
        for a in [&away, &beside, &Away::open(&dir)] {
            assert!(["d", "e", "f"].iter().all(|id| a.has(id)) && !a.has("g"));
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_command_is_no_answer() {
        assert_eq!(sayable(" yes, merge it\n"), Ok("yes, merge it"));
        assert_eq!(sayable("1/2 of it"), Ok("1/2 of it"));
        for no in ["", " \n", "/exit", " !rm x", "\u{1b}/exit", "# note", "&later"] {
            assert!(sayable(no).is_err(), "{no:?}");
        }
    }

    /// A real terminal that rests, but no conversation that Tether can read: nothing is typed there.
    #[cfg(unix)]
    #[test]
    fn words_are_only_typed_where_the_question_still_stands() {
        // It was started with this one. After a /clear another one runs there, and no record says so.
        const SESSION: &str = "0b0f6c1e-7a52-4d0e-9a51-3f0a8f0e1c11";
        let ptys = PtyManager::default();
        let spec: crate::types::PtySpec = serde_json::from_value(serde_json::json!({ "machine": "local", "kind": "shell", "cwd": "/", "cols": 80, "rows": 24 })).unwrap();
        let note = serde_json::json!({ "title": "Shop", "spec": { "kind": "claude", "cwd": "/", "envConfigDir": "/nowhere", "args": ["--resume", SESSION] } }).to_string();
        let id = ptys.open(spec, note, Box::new(|_| {})).unwrap();
        ptys.write(&id, b"printf '\\033]7501;state=idle\\007'\n").unwrap();
        for _ in 0..200 {
            if ptys.doing(&id) == Some(Doing::Rests) {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(ptys.doing(&id), Some(Doing::Rests));
        let ask = |tab: &str| Ask { id: 1, tab: Some(tab.into()), session: SESSION.into(), cwd: "/".into(), tool: crate::ask::WRITTEN.into(), input: serde_json::json!({ "answer": "a" }), at: 0, machine: String::new(), label: String::new(), ..Ask::default() };
        assert_eq!(stands(&ptys, &ask(&id)), None);
        assert!(tell(&ptys, &ask(&id), "yes", crate::guard::By::Owner).unwrap_err().contains("gone on"));
        assert!(tell(&ptys, &ask("pty-none"), "yes", crate::guard::By::Owner).is_err());
        ptys.typed(&id, b"x");
        assert!(tell(&ptys, &ask(&id), "yes", crate::guard::By::Owner).unwrap_err().contains("prompt"));
        let _ = ptys.kill(&id);
    }
}
