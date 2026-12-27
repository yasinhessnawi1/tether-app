//! Whether a key may go into the terminal of a session now, and which one. All that Tether presses there by itself
//! or for the person asks here, right before the bytes are written. What the person types in the terminal does not.
//!
//! Three words for what goes: `Its` are the bytes themselves, `Safe` is the key that sends and that no question
//! takes for an answer (Ctrl+X Enter), `Enter` says yes to a question, so it goes only where none can come.
//!
//! | way               | first the words                          | then the key                                       |
//! |-------------------|------------------------------------------|----------------------------------------------------|
//! | itself, handed    | at the prompt, box empty, a key can go   | Safe; Enter only at rest with no agent beside it   |
//! | said              | anywhere but in a menu; at rest a key    | the same, and never where a turn ran before        |
//! | message           | at the prompt, box not touched           | Safe, also while Claude works                      |
//! | shell             | at the prompt, nothing beside it         | the same, Safe                                     |
//! | stands            | at the prompt, box not touched           | never: Enter is the person's                       |
//! | mode              |                                          | at the prompt, nothing beside it                   |
//! | digit 1 to 9      |                                          | at the prompt, no agent beside it                  |
//! | digit 0           |                                          | at the prompt                                      |
//! | voice             | at the prompt, no agent beside it        | the same, for each time that a held key comes      |
//! | stop, now         |                                          | only while it works                                |
//! | clear             |                                          | at the prompt, for what stands in the box          |
//!
//! In every row: nothing where the session has ended or asks, nothing where a menu is open, and "not known" never
//! counts as "nothing beside it". Where nobody can say whether a menu is open, only Stop, Now and the key behind
//! words that Claude itself has taken into its box may go.

use crate::pty::Doing;
use crate::standing::Beside;

/// Claude's own file about a session, as it was found.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Paper {
    /// There has never been one for this program: an older Claude Code, one on another machine, or it has just begun.
    #[default]
    Never,
    Whole,
    /// It is there, and Claude does not write it any more, or nobody can make anything of it.
    Damaged,
    /// There was one, and now it cannot be read.
    Gone,
}

/// Whether a menu or a dialog is open, as that file says.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Menu {
    #[default]
    No,
    Open,
    /// Nobody can say it, since then. ms since 1970.
    Maybe(u64),
    /// Nobody can say it, but a turn has ended since, so none of before is open.
    Past,
}

impl Menu {
    /// `turned`: a turn has ended after this time, and it rests.
    pub fn seen(self, paper: Paper, waits: bool, turned: impl Fn(u64) -> bool, now: u64) -> Menu {
        match (paper, self) {
            (Paper::Whole, _) => if waits { Menu::Open } else { Menu::No },
            // Nothing was ever said about a menu there, so there is nothing to doubt.
            (Paper::Never, _) => Menu::No,
            (Paper::Gone, Menu::No) => Menu::No,
            (_, Menu::Maybe(from)) if turned(from) => Menu::Past,
            (_, Menu::No | Menu::Open) => Menu::Maybe(now),
            (_, is) => is,
        }
    }

    pub fn shut(self) -> bool {
        matches!(self, Menu::No | Menu::Past)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way {
    /// Tether by itself, and words written elsewhere: the shelf, the room, a persona, Telegram.
    Itself,
    /// From the notch, typed or spoken.
    Said,
    /// From the page of the session.
    Message,
    Shell,
    Stands,
    Mode,
    Digit(u8),
    /// The key of Claude's own dictation, while the person holds theirs. In a dialog the same key chooses.
    Voice,
    Stop,
    Now,
    /// Takes away what stands in the box of a persona's session.
    Clear,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Put,
    Go,
}

/// All that counts, looked at now.
#[derive(Clone, Copy, Debug)]
pub struct Sees {
    pub turn: Option<Doing>,
    /// The terminal itself says that it rests.
    pub rests: bool,
    pub menu: Menu,
    pub beside: Beside,
    /// Something of the person may stand in the box.
    pub typed: bool,
    /// There is a key that sends and answers nothing.
    pub safe: bool,
    /// It was at its prompt when the words were put there.
    pub was: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Press {
    Its,
    Safe,
    Enter,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum No {
    Ended,
    Asks,
    Works,
    /// There is nothing to stop.
    Rests,
    Menu,
    Typed,
    Beside,
    NoKey,
}

impl No {
    pub fn words(self) -> &'static str {
        match self {
            No::Ended => "This session has ended.",
            No::Asks => "This session waits for an answer first.",
            No::Works => "This session works now.",
            No::Rests => "It does not work now.",
            No::Menu => "Claude Code does not say whether a menu is open in this session. Look in its terminal.",
            No::Typed => "Something may stand at its prompt already. Look in its terminal.",
            No::Beside => "Something may still run beside this session and could ask you something just then. Do it in its terminal.",
            No::NoKey => "An agent may still run beside this session, and Tether has no key there that could not answer a question. Send it in its terminal.",
        }
    }
}

pub fn may(way: Way, step: Step, s: &Sees) -> Result<Press, No> {
    let rests = match s.turn {
        Some(Doing::Ended) => return Err(No::Ended),
        Some(Doing::Asks) => return Err(No::Asks),
        t => matches!(t, Some(Doing::Rests | Doing::Failed)),
    };
    if s.menu == Menu::Open {
        return Err(No::Asks);
    }
    let known = || if s.menu.shut() { Ok(()) } else { Err(No::Menu) };
    let mine = || if s.typed { Err(No::Typed) } else { Ok(()) };
    let prompt = || {
        if !rests {
            return Err(No::Works);
        }
        known()?;
        mine()
    };
    let safe = || if s.safe { Ok(Press::Safe) } else { Err(No::NoKey) };
    let calm = matches!(s.beside, Beside::Nothing | Beside::Commands);
    let sends = || safe().or(if s.rests && calm { Ok(Press::Enter) } else { Err(No::NoKey) });
    let only = |yes| if yes { Ok(Press::Its) } else { Err(No::Beside) };
    match (way, step) {
        (Way::Itself, Step::Put) => {
            prompt()?;
            sends().map(|_| Press::Its)
        }
        (Way::Said, Step::Put) => {
            known()?;
            // Where a turn runs or a draft stands, Enter is the person's in any case.
            if rests && !s.typed { sends().map(|_| Press::Its) } else { Ok(Press::Its) }
        }
        (Way::Itself | Way::Said, Step::Go) => {
            known()?;
            mine()?;
            // Something from the background may just have begun a turn: then it reads this next.
            if rests { sends() } else if s.was { safe() } else { Err(No::Works) }
        }
        (Way::Message, Step::Put) => {
            prompt()?;
            safe().map(|_| Press::Its)
        }
        (Way::Message, Step::Go) => {
            mine()?;
            safe()
        }
        (Way::Shell, _) => {
            prompt()?;
            only(s.beside == Beside::Nothing)?;
            let key = safe()?;
            Ok(if step == Step::Go { key } else { Press::Its })
        }
        (Way::Stands, _) => prompt().map(|()| Press::Its),
        (Way::Mode, _) => {
            prompt()?;
            only(s.beside == Beside::Nothing)
        }
        (Way::Digit(n), _) => {
            prompt()?;
            only(n == 0 || calm)
        }
        (Way::Voice, _) => {
            // After the first one its own spaces stand there, and then the words.
            if step == Step::Put { prompt()? } else if !rests { return Err(No::Works) } else { known()? }
            only(calm)
        }
        (Way::Clear, _) => {
            if !rests {
                return Err(No::Works);
            }
            known().map(|()| Press::Its)
        }
        (Way::Stop | Way::Now, _) => if rests { Err(No::Rests) } else { Ok(Press::Its) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::standing::{self, Says};
    use crate::status::State;

    const T: u64 = 1_767_225_600_000;

    /// How Claude's own file stands there.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum F {
        Never,
        Idle,
        Shell,
        /// An agent runs, and the turn is over.
        Agent,
        /// A turn runs.
        Busy,
        Waits,
        /// "idle", and a turn was over long after it was written.
        Old,
        Damaged,
        Broken,
        Gone,
        /// Damaged, and a turn was over since.
        Later,
    }
    use F::*;

    const FILES: [F; 11] = [Never, Idle, Shell, Agent, Busy, Waits, Old, Damaged, Broken, Gone, Later];
    const TERMINALS: [Option<State>; 5] = [None, Some(State::Idle), Some(State::Failed), Some(State::Busy), Some(State::Asks)];
    const WAYS: [Way; 12] = [Way::Itself, Way::Said, Way::Message, Way::Shell, Way::Stands, Way::Mode, Way::Digit(0), Way::Digit(1), Way::Stop, Way::Now, Way::Clear, Way::Voice];

    fn sees(own: Option<State>, file: F, typed: bool, safe: bool, was: bool) -> Sees {
        let over = |t| serde_json::json!({ "type": "system", "subtype": "turn_duration", "timestamp": crate::sessions::iso(t), "pendingBackgroundAgentCount": 1 }).to_string();
        let (status, status_at) = match file {
            Never | Broken | Gone | Damaged | Later => (None, 0),
            Idle => (Some("idle"), T),
            Old => (Some("idle"), T - 60_000),
            Shell => (Some("shell"), T),
            Agent => (Some("busy"), T - 9000),
            Busy => (Some("busy"), T),
            Waits => (Some("waiting"), T),
        };
        let end = match file {
            Never | Busy | Waits | Broken | Gone => String::new(),
            _ => over(T - 10),
        };
        let says = Says { own, own_at: T - 20, status: status.map(String::from), status_at, waits_for: (file == Waits).then(|| "permission prompt".into()), damaged: matches!(file, Damaged | Later), end: standing::end_of(end.as_bytes()), ..Says::default() };
        let stand = standing::stand(&says, T + 100);
        let turn = match own {
            Some(State::Idle) => Some(Doing::Rests),
            Some(State::Failed) => Some(Doing::Failed),
            Some(State::Asks) => Some(Doing::Asks),
            Some(State::Busy) => stand.turn.or(Some(Doing::Works)),
            None => stand.turn,
        };
        let paper = match file {
            Never => Paper::Never,
            Damaged | Broken | Later => Paper::Damaged,
            Gone => Paper::Gone,
            _ => Paper::Whole,
        };
        // Before it was gone a menu was open: the worst case.
        let before = if file == Gone { Menu::Open } else { Menu::No };
        let mut menu = before.seen(paper, file == Waits, |_| false, T);
        if file == Later {
            menu = menu.seen(paper, false, |_| true, T);
        }
        Sees { turn, rests: matches!(own, Some(State::Idle | State::Failed)), menu, beside: standing::beside(&says, T + 100), typed, safe, was }
    }

    /// What the table says for a session whose terminal says that it rests: itself, said, message, "!", stands,
    /// mode, 0, 1. Each first for the words and then for the key. S: the safe key, E: Enter, x: the bytes, -: nothing.
    const RESTS: [(F, bool, &str); 22] = [
        (Idle, true, "xS xS xS xS xx xx xx xx"),
        (Idle, false, "xE xE -- -- xx xx xx xx"),
        (Shell, true, "xS xS xS -- xx -- xx xx"),
        (Shell, false, "xE xE -- -- xx -- xx xx"),
        (Agent, true, "xS xS xS -- xx -- xx --"),
        (Agent, false, "-- -- -- -- xx -- xx --"),
        (Busy, true, "xS xS xS -- xx -- xx --"),
        (Busy, false, "-- -- -- -- xx -- xx --"),
        (Old, true, "xS xS xS -- xx -- xx --"),
        (Old, false, "-- -- -- -- xx -- xx --"),
        (Never, true, "xS xS xS -- xx -- xx --"),
        (Never, false, "-- -- -- -- xx -- xx --"),
        (Later, true, "xS xS xS -- xx -- xx --"),
        (Later, false, "-- -- -- -- xx -- xx --"),
        (Damaged, true, "-- -- -S -- -- -- -- --"),
        (Damaged, false, "-- -- -- -- -- -- -- --"),
        (Broken, true, "-- -- -S -- -- -- -- --"),
        (Broken, false, "-- -- -- -- -- -- -- --"),
        (Gone, true, "-- -- -S -- -- -- -- --"),
        (Gone, false, "-- -- -- -- -- -- -- --"),
        (Waits, true, "-- -- -- -- -- -- -- --"),
        (Waits, false, "-- -- -- -- -- -- -- --"),
    ];

    fn row(s: &Sees) -> String {
        let one = |way, step| match may(way, step, s) {
            Ok(Press::Its) => 'x',
            Ok(Press::Safe) => 'S',
            Ok(Press::Enter) => 'E',
            Err(_) => '-',
        };
        WAYS[..8].iter().map(|w| format!("{}{}", one(*w, Step::Put), one(*w, Step::Go))).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn the_whole_table() {
        for own in [State::Idle, State::Failed] {
            for (file, safe, want) in RESTS {
                let s = sees(Some(own), file, false, safe, true);
                assert_eq!(row(&s), want, "{own:?}, {file:?}, a safe key: {safe}");
                for way in [Way::Stop, Way::Now] {
                    assert!(may(way, Step::Go, &s).is_err(), "there is nothing to stop");
                }
            }
        }
        // The terminal says that it works, or nothing at all. With an agent or a command beside it, it stands at its prompt.
        for (own, file, safe, want) in [
            (Some(State::Busy), Agent, true, "xS xS xS -- xx -- xx --"),
            (Some(State::Busy), Agent, false, "-- -- -- -- xx -- xx --"),
            (Some(State::Busy), Shell, true, "xS xS xS -- xx -- xx xx"),
            (Some(State::Busy), Shell, false, "-- -- -- -- xx -- xx xx"),
            (Some(State::Busy), Busy, true, "-S xS -S -- -- -- -- --"),
            (Some(State::Busy), Busy, false, "-- x- -- -- -- -- -- --"),
            (Some(State::Busy), Never, true, "-S xS -S -- -- -- -- --"),
            (Some(State::Busy), Damaged, true, "-- -- -S -- -- -- -- --"),
            (None, Idle, true, "xS xS xS xS xx xx xx xx"),
            (None, Idle, false, "-- -- -- -- xx xx xx xx"),
            (None, Shell, true, "xS xS xS -- xx -- xx xx"),
            (None, Agent, true, "xS xS xS -- xx -- xx --"),
            (None, Busy, true, "-S xS -S -- -- -- -- --"),
            (None, Never, false, "-- x- -- -- -- -- -- --"),
        ] {
            assert_eq!(row(&sees(own, file, false, safe, true)), want, "{own:?}, {file:?}, a safe key: {safe}");
        }
    }

    /// What holds in every cell, whatever the rows above say.
    #[test]
    fn what_is_true_everywhere() {
        let mut cells = 0;
        for (own, file) in TERMINALS.into_iter().flat_map(|o| FILES.map(|f| (o, f))) {
            for n in 0..8 {
                let (typed, safe, was) = (n & 1 > 0, n & 2 > 0, n & 4 > 0);
                let s = sees(own, file, typed, safe, was);
                for (way, step) in WAYS.into_iter().flat_map(|w| [(w, Step::Put), (w, Step::Go)]) {
                    cells += 1;
                    let got = may(way, step, &s);
                    let here = format!("{own:?}, {file:?}, {way:?} {step:?}, {s:?}: {got:?}");
                    let quiet = matches!(file, Idle | Shell) && own != Some(State::Asks);
                    if own == Some(State::Asks) || file == Waits {
                        assert!(got.is_err(), "it asks. {here}");
                    }
                    if way == Way::Voice {
                        let digit = may(Way::Digit(1), Step::Go, &Sees { typed: typed && step == Step::Put, ..s });
                        assert_eq!(got, digit, "a dialog takes both. {here}");
                    }
                    if got == Ok(Press::Enter) {
                        assert!(quiet && !typed && matches!(own, Some(State::Idle | State::Failed)), "Enter says yes. {here}");
                    }
                    if got == Ok(Press::Safe) {
                        assert!(safe && !typed, "{here}");
                    }
                    if got.is_ok() && matches!(way, Way::Digit(1) | Way::Mode | Way::Shell) {
                        assert!(quiet && !typed, "a question could take it. {here}");
                    }
                    if got.is_ok() && matches!(file, Damaged | Broken | Gone) {
                        assert!(matches!((way, step), (Way::Stop | Way::Now, _) | (Way::Message, Step::Go)), "a menu may be open. {here}");
                    }
                    if typed && got.is_ok() {
                        assert!(matches!((way, step), (Way::Stop | Way::Now | Way::Clear, _) | (Way::Said, Step::Put) | (Way::Voice, Step::Go)), "it would go along. {here}");
                    }
                }
            }
        }
        assert_eq!(cells, 5 * 11 * 8 * 24);
        let ended = Sees { turn: Some(Doing::Ended), ..sees(Some(State::Idle), Idle, false, true, true) };
        for way in WAYS {
            assert_eq!((may(way, Step::Put, &ended), may(way, Step::Go, &ended)), (Err(No::Ended), Err(No::Ended)));
        }
    }

    #[test]
    fn only_a_whole_file_ends_a_doubt() {
        let (no, yes) = (|_: u64| false, |_: u64| true);
        let maybe = Menu::No.seen(Paper::Damaged, false, no, 5);
        assert_eq!(maybe, Menu::Maybe(5));
        for paper in [Paper::Damaged, Paper::Gone] {
            assert_eq!(maybe.seen(paper, false, no, 9), Menu::Maybe(5), "{paper:?} keeps what was");
            assert_eq!(maybe.seen(paper, false, yes, 9), Menu::Past);
            assert_eq!(Menu::Past.seen(paper, false, no, 9), Menu::Past);
            assert_eq!(Menu::Open.seen(paper, false, no, 9), Menu::Maybe(9), "it was open, and nobody saw it close");
        }
        assert_eq!(maybe.seen(Paper::Whole, false, no, 9), Menu::No);
        assert_eq!(maybe.seen(Paper::Whole, true, yes, 9), Menu::Open);
        assert_eq!(Menu::No.seen(Paper::Gone, false, no, 9), Menu::No);
        // One that never had a file is in no doubt, now or later.
        assert_eq!(Menu::No.seen(Paper::Never, false, no, 9), Menu::No);
    }
}
