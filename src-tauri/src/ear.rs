//! Who holds the button of Tether's own dictation, and when the microphone must go off whatever the page says, see
//! `dictate`.

use std::time::{Duration, Instant};

/// Without a sign of life from the page for so long it is gone.
const GONE: Duration = Duration::from_millis(1500);
const LONGEST: Duration = Duration::from_secs(120);
/// So long the last words may take once the microphone is off.
const LAST_WORDS: Duration = Duration::from_secs(3);

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Act {
    /// The microphone goes off, and what was said still comes.
    Stop,
    Cancel,
}

pub struct Held {
    /// The number that the page gave it. A later one is higher.
    id: u64,
    since: Instant,
    heard: Instant,
    let_go: Option<Instant>,
}

/// Who holds the button.
pub struct Ear {
    now: Option<Held>,
    /// Up to here all are let go, also one whose beginning comes only now.
    over: u64,
}

impl Ear {
    pub const fn new() -> Ear {
        Ear { now: None, over: 0 }
    }

    /// False: it was let go before this came.
    pub fn start(&mut self, id: u64, at: Instant) -> bool {
        if id <= self.over {
            return false;
        }
        self.now = Some(Held { id, since: at, heard: at, let_go: None });
        true
    }

    pub fn is(&self, id: u64) -> bool {
        self.now.as_ref().is_some_and(|h| h.id == id)
    }

    pub fn alive(&mut self, id: u64, at: Instant) {
        if let Some(h) = self.now.as_mut().filter(|h| h.id == id) {
            h.heard = at;
        }
    }

    /// True: the microphone goes off now.
    pub fn let_go(&mut self, id: u64, at: Instant) -> bool {
        self.over = self.over.max(id);
        self.now.as_mut().filter(|h| h.id == id && h.let_go.is_none()).map(|h| h.let_go = Some(at)).is_some()
    }

    /// What must be done now, whatever the page says.
    pub fn due(&mut self, at: Instant) -> Option<Act> {
        let h = self.now.as_mut()?;
        match h.let_go {
            Some(t) => (at.duration_since(t) >= LAST_WORDS).then_some(Act::Cancel),
            None if at.duration_since(h.heard) >= GONE => Some(Act::Cancel),
            None if at.duration_since(h.since) >= LONGEST => {
                h.let_go = Some(at);
                Some(Act::Stop)
            }
            None => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(t: Instant, ms: u64) -> Instant {
        t + Duration::from_millis(ms)
    }

    #[test]
    fn a_page_that_says_nothing_turns_it_off() {
        let t = Instant::now();
        let mut e = Ear::new();
        assert_eq!(e.due(t), None);
        assert!(e.start(7, t) && e.is(7));
        for ms in (0..9000).step_by(300) {
            e.alive(7, after(t, ms));
            assert_eq!(e.due(after(t, ms + 299)), None);
        }
        e.alive(6, after(t, 9999));
        assert_eq!((e.due(after(t, 8700 + 1499)), e.due(after(t, 8700 + 1500))), (None, Some(Act::Cancel)), "another one's word counts for nothing");
    }

    #[test]
    fn not_for_ever_and_not_for_the_last_words() {
        let t = Instant::now();
        let mut e = Ear::new();
        e.start(1, t);
        e.alive(1, after(t, 120_000));
        assert_eq!(e.due(after(t, 119_999)), None);
        assert_eq!(e.due(after(t, 120_000)), Some(Act::Stop));
        assert_eq!((e.due(after(t, 122_999)), e.due(after(t, 123_000))), (None, Some(Act::Cancel)));
        assert!(!e.let_go(1, after(t, 120_100)), "it is off already");
        let mut e = Ear::new();
        e.start(1, t);
        assert!(e.let_go(1, after(t, 500)));
        assert_eq!((e.due(after(t, 3499)), e.due(after(t, 3500))), (None, Some(Act::Cancel)));
    }

    #[test]
    fn let_go_before_it_began() {
        let t = Instant::now();
        let mut e = Ear::new();
        assert!(!e.let_go(5, t));
        assert!(!e.start(5, t) && !e.start(4, t) && e.now.is_none());
        assert!(e.start(6, t));
        assert!(!e.let_go(5, t) && e.now.as_ref().unwrap().let_go.is_none(), "the end of an old one is not the end of this one");
    }
}
