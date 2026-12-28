//! In which sessions a persona has spoken. Only this file knows the marks. Whoever has to know it asks `spoke_here`.
//!
//! | what is known                                                         | answer  |
//! |-----------------------------------------------------------------------|---------|
//! | the session has the mark, or had it once                              | Yes     |
//! | Claude's record of the session has words of a persona                 | Yes     |
//! | that was read from its beginning and has none, and no marks were lost | No      |
//! | everything else                                                       | Unknown |
//!
//! Unknown counts as Yes, and the session is told why.
//!
//! Beside them stands what the person has stopped. That holds until they write there again. If it was lost, it holds in
//! each session in which a persona had spoken.

use serde::{Deserialize, Serialize};

use super::record::Seen;
use super::turns::{mark, By};
use crate::shelf::now;

/// So many sessions are remembered. Those with the person's own turn after it go first.
const SESSIONS: usize = 400;
pub(super) const UNREAD: &str = "Tether could not read the file in which Claude writes down this session, so this turn counts as one of a persona.";
const LOST: &str = "The file in which Tether keeps who spoke in which session was lost, so this turn counts as one of a persona.";
const STOP_LOST: &str = "The file in which Tether keeps what you stopped was lost.";

/// The person has stopped what personas do in a session.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Stop {
    at: u64,
    why: String,
    /// When the person's own turn began that ended it.
    over: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Spoke {
    Yes,
    No,
    /// Why nobody can say it.
    Unknown(&'static str),
}

/// The mark of a session in which a persona gives words.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Given {
    at: u64,
    /// The first of all that were given since the person's last turn.
    since: u64,
    tab: String,
    words: String,
    /// They are on their way.
    open: bool,
    /// Claude has written them down.
    seen: bool,
    /// The hook of their prompt was there.
    heard: bool,
    /// When the person's own turn began that ended it. A session that had the mark is remembered.
    ended: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Spoken {
    /// By session, the newest last.
    given: Vec<(String, Given)>,
    stops: Vec<(String, Stop)>,
    /// What was known until then is gone. It says nothing of a session that began later.
    lost: Option<u64>,
}

impl Spoken {
    pub fn lost() -> Spoken {
        Spoken { lost: Some(now()), ..Spoken::default() }
    }

    /// Whether a persona has ever spoken in this session. `seen`: what Claude's record says, None if nobody can read it.
    pub fn spoke_here(&self, session: &str, seen: Option<&Seen>) -> Spoke {
        match seen {
            _ if self.of(session).is_some() => Spoke::Yes,
            None => Spoke::Unknown(UNREAD),
            Some(seen) if seen.persona.is_some() => Spoke::Yes,
            Some(seen) if self.lost.is_some_and(|at| seen.from.is_none_or(|from| from <= at)) => Spoke::Unknown(LOST),
            Some(_) => Spoke::No,
        }
    }

    /// Nothing is known of a persona here, and nothing was lost. Where no right holds either, a Tether that runs reads
    /// nothing, so that the sessions of the person cost nothing.
    pub fn is_quiet(&self, session: &str) -> bool {
        self.lost.is_none() && self.of(session).is_none()
    }

    pub fn is_empty(&self) -> bool {
        *self == Spoken::default()
    }

    fn of(&self, session: &str) -> Option<&Given> {
        self.given.iter().find(|(s, _)| s == session).map(|(_, g)| g)
    }

    fn of_mut(&mut self, session: &str) -> Option<&mut Given> {
        self.given.iter_mut().find(|(s, _)| s == session).map(|(_, g)| g)
    }

    fn put(&mut self, session: &str, given: Given) {
        self.given.retain(|(s, _)| s != session);
        self.given.push((session.into(), given));
        if self.given.len() > SESSIONS {
            let n = self.given.iter().position(|(_, g)| g.ended.is_some()).unwrap_or(0);
            self.given.remove(n);
        }
    }

    /// Words of a persona are about to go there. Their number, which no other ones have.
    pub fn gives(&mut self, session: &str, tab: &str, words: &str) -> Result<u64, String> {
        let old = self.of(session);
        if old.is_some_and(|g| g.open) {
            return Err("Other words of a persona are on their way there.".into());
        }
        let at = now().max(old.map_or(0, |g| g.at + 1));
        let since = old.filter(|g| g.ended.is_none()).map_or(at, |g| g.since);
        self.put(session, Given { at, since, tab: tab.into(), words: mark(words), open: true, ..Given::default() });
        Ok(at)
    }

    /// Nobody waits for these any more. The mark stays: Claude may have them all the same.
    pub fn closes(&mut self, tab: &str, at: u64) -> bool {
        self.given.iter_mut().find(|(_, g)| g.tab == tab && g.open && g.at == at).is_some_and(|(_, g)| std::mem::take(&mut g.open))
    }

    /// The same for all in a terminal.
    pub fn closes_all(&mut self, tab: &str) {
        self.given.iter_mut().filter(|(_, g)| g.tab == tab).for_each(|(_, g)| g.open = false);
    }

    pub fn stop(&mut self, session: &str, at: u64, why: &str) {
        self.puts(session, Stop { at, why: why.into(), over: None });
    }

    fn puts(&mut self, session: &str, stop: Stop) {
        self.stops.retain(|(s, _)| s != session);
        self.stops.push((session.into(), stop));
        if self.stops.len() > SESSIONS {
            let n = self.stops.iter().position(|(_, s)| s.over.is_some()).unwrap_or(0);
            self.stops.remove(n);
        }
    }

    fn stop_of(&self, session: &str) -> Option<&Stop> {
        self.stops.iter().find(|(s, _)| s == session).map(|(_, s)| s)
    }

    /// Claude's record has a No of the person that is newer than their last turn.
    pub fn says_no(&mut self, session: &str, at: u64, why: &str) {
        if self.stop_of(session).is_none_or(|s| s.over.is_some_and(|over| at > over)) {
            self.stop(session, at, why);
        }
    }

    /// Why nothing of a persona goes there now. `seen`: None if nobody can read it.
    pub fn stopped(&self, session: &str, seen: Option<&Seen>) -> Option<&str> {
        match self.stop_of(session) {
            Some(stop) => stop.over.is_none().then_some(stop.why.as_str()),
            None => self.lost.filter(|lost| seen.is_none_or(|s| s.persona.is_some_and(|at| at <= *lost))).map(|_| STOP_LOST),
        }
    }

    /// The hook of a prompt with these words. True: they are those that were given.
    pub fn hears(&mut self, session: &str, words: &str) -> bool {
        self.of_mut(session).filter(|g| g.open && !g.heard && g.words == words).is_some_and(|g| {
            g.heard = true;
            true
        })
    }

    /// By terminal, the words that were given and whose hook has not been there.
    pub fn unheard(&self) -> impl Iterator<Item = (&str, u64)> {
        self.given.iter().filter(|(_, g)| g.open && !g.heard).map(|(_, g)| (g.tab.as_str(), g.at))
    }

    /// Whether words of a persona are on their way in this terminal, and whether Claude has written the last ones down.
    pub fn way(&self, tab: &str) -> (bool, bool) {
        let last = self.given.iter().filter(|(_, g)| g.tab == tab).max_by_key(|(_, g)| g.at);
        last.map_or((false, false), |(_, g)| (g.open, g.seen))
    }

    /// Another session goes on where this one was, as after /clear and in a fork.
    pub fn goes_along(&mut self, from: &str, to: &str) {
        let has = self.of(from).filter(|g| g.ended.is_none()).map(|g| Given { open: false, ..g.clone() });
        if let Some(given) = has.filter(|_| self.of(to).is_none_or(|g| g.ended.is_some())) {
            self.put(to, given);
        }
        if let Some(stop) = self.stop_of(from).filter(|s| s.over.is_none()).cloned() {
            self.puts(to, stop);
        }
    }

    /// Claude's record has words of a persona, or a turn of the person.
    pub fn speaks(&mut self, session: &str, tab: &str, by: By, at: u64) {
        if by == By::Owner {
            match self.stops.iter_mut().find(|(s, _)| s == session) {
                Some((_, stop)) if stop.over.is_none() && at > stop.at => stop.over = Some(at),
                None if self.lost.is_some_and(|lost| at > lost) => self.puts(session, Stop { over: Some(at), ..Stop::default() }),
                _ => {}
            }
        }
        match (by, self.of_mut(session)) {
            (By::Persona, Some(g)) => {
                if at >= g.at {
                    (g.open, g.seen) = (false, true);
                }
                if g.ended.is_some_and(|e| at > e) {
                    (g.at, g.since, g.ended) = (at, at, None);
                }
            }
            // Nobody knew of it, as when the file was lost.
            (By::Persona, None) if !session.is_empty() => self.put(session, Given { at, tab: tab.into(), heard: true, seen: true, ..Given::default() }),
            (By::Owner, Some(g)) if !g.open && at > g.at && g.ended.is_none() => g.ended = Some(at),
            _ => {}
        }
    }

    /// Whether the words may be in a turn that began at `at`, before them, and of which Claude's record says `by`.
    pub fn may_be_in(&self, session: &str, at: u64, by: By) -> bool {
        self.of(session).is_some_and(|g| g.ended.is_none() && at <= g.at && (g.open || (by == By::Nobody && !g.seen)))
    }

    /// When the person ended the mark, as far as that was before `at`.
    pub fn ended(&self, session: &str, at: u64) -> u64 {
        self.of(session).and_then(|g| g.ended).filter(|e| *e <= at).unwrap_or(0)
    }

    /// Whether it held at that time. None: there is none.
    pub fn held(&self, session: &str, at: u64) -> Option<bool> {
        self.of(session).map(|g| g.ended.is_none_or(|e| at < e) && at >= g.since)
    }
}

#[cfg(test)]
impl Spoken {
    /// Whether it holds now.
    pub fn holds(&self, session: &str) -> bool {
        self.of(session).is_some_and(|g| g.ended.is_none())
    }

    pub fn since(&self, session: &str) -> Option<u64> {
        self.of(session).map(|g| g.since)
    }

    pub fn at(&mut self, session: &str, at: u64, open: bool, ended: Option<u64>) {
        self.put(session, Given { at, since: at, tab: "pty-1".into(), words: mark("Go on."), open, ended, ..Given::default() });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every row of the table above.
    #[test]
    fn whether_a_persona_spoke_here() {
        let seen = |persona: Option<u64>, from: Option<u64>| Seen { persona, from, ..Seen::default() };
        let whole = Spoken::default();
        let mut marked = Spoken::default();
        marked.at("s", 50, false, None);
        let mut ended = Spoken::default();
        ended.at("s", 50, false, Some(60));
        let lost = Spoken { lost: Some(100), ..Spoken::default() };
        for (name, marks, seen, is) in [
            ("the mark", &marked, Some(seen(None, Some(1))), Spoke::Yes),
            ("the mark, and nobody can read", &marked, None, Spoke::Yes),
            ("one that has ended", &ended, Some(seen(None, Some(1))), Spoke::Yes),
            ("words in the record", &whole, Some(seen(Some(5), Some(1))), Spoke::Yes),
            ("words in the record, and the file was lost", &lost, Some(seen(Some(5), Some(1))), Spoke::Yes),
            ("read from its beginning", &whole, Some(seen(None, Some(1))), Spoke::No),
            ("nobody has said anything yet", &whole, Some(seen(None, None)), Spoke::No),
            ("nobody can read", &whole, None, Spoke::Unknown(UNREAD)),
            ("the file was lost", &lost, Some(seen(None, Some(1))), Spoke::Unknown(LOST)),
            ("lost, and nothing says when it began", &lost, Some(seen(None, None)), Spoke::Unknown(LOST)),
            ("it began after the loss", &lost, Some(seen(None, Some(101))), Spoke::No),
        ] {
            assert_eq!(marks.spoke_here("s", seen.as_ref()), is, "{name}");
            assert_eq!(marks.is_quiet("s"), marks.of("s").is_none() && marks.lost.is_none(), "{name}");
        }
        assert_eq!(marked.spoke_here("another", Some(&seen(None, Some(1)))), Spoke::No);
    }

    #[test]
    fn a_stop_holds_until_the_person_writes_and_when_it_was_lost_too() {
        let seen = |persona: Option<u64>| Seen { persona, from: Some(1), ..Seen::default() };
        let mut m = Spoken::default();
        assert_eq!(m.stopped("s", None), None, "nothing was lost");
        m.stop("s", 50, "Stop.");
        m.speaks("s", "pty-1", By::Owner, 49);
        m.speaks("s", "pty-1", By::Persona, 60);
        assert_eq!(m.stopped("s", None), Some("Stop."));
        m.goes_along("s", "next");
        m.speaks("s", "pty-1", By::Owner, 70);
        m.says_no("s", 65, "No.");
        assert_eq!((m.stopped("s", None), m.stopped("next", None)), (None, Some("Stop.")));
        m.says_no("s", 71, "No.");
        assert_eq!(m.stopped("s", None), Some("No."));
        let mut lost = Spoken { lost: Some(100), ..Spoken::default() };
        for (seen, holds) in [(None, true), (Some(seen(Some(99))), true), (Some(seen(Some(101))), false), (Some(seen(None)), false)] {
            assert_eq!(lost.stopped("s", seen.as_ref()).is_some(), holds, "{seen:?}");
        }
        lost.speaks("s", "pty-1", By::Owner, 100);
        assert!(lost.stopped("s", None).is_some());
        lost.speaks("s", "pty-1", By::Owner, 101);
        assert_eq!(lost.stopped("s", None), None);
    }

    /// Nobody else decides by a mark. The compiler keeps the fields in here, and this the two questions about them.
    #[test]
    fn no_other_place_reads_the_marks() {
        let all = [include_str!("mod.rs"), include_str!("turns.rs"), include_str!("record.rs"), include_str!("judge.rs"), include_str!("git.rs"), include_str!("line.rs"), include_str!("through.rs"), include_str!("began.rs"), include_str!("filter.rs")];
        let code: String = all.iter().map(|s| s.split("#[cfg(test)]\nmod tests").next().unwrap()).collect();
        for (what, times) in [(".spoke_here(", 1), ("fn who_began(", 1), (".is_quiet(", 3)] {
            assert_eq!(code.matches(what).count(), times, "{what}");
        }
        assert!(!code.contains("Given {") && !code.contains(".given"));
    }

    #[test]
    fn one_that_has_ended_makes_room_first() {
        let mut m = Spoken::default();
        m.at("old", 1, false, None);
        m.at("over", 2, false, Some(3));
        for n in 0..SESSIONS - 1 {
            m.at(&format!("s{n}"), 5, false, None);
        }
        assert!(m.of("old").is_some() && m.of("over").is_none() && m.given.len() == SESSIONS);
    }
}
