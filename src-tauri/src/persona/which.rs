//! On which of the accounts with a tick the next turn goes out. The choice knows no clock and no
//! files, so every case of it is a row of a table in the tests.

use std::collections::{HashMap, HashSet};

use super::said;
use super::tab::Account;
use crate::limits::{Window, NEAR};

/// From so many percent on the next turn goes out on another account. A turn weighs little, but other
/// sessions use the same account, and its numbers are from its last answer. Until a window starts anew
/// they only grow: so an account that is said to be here is here for certain, and one that is said to be
/// below may be fuller by now, which a limit in the middle of a turn then shows. Lower, and a talk would
/// move while much is left, and Claude would have to read all of it anew. Higher, and there would be no
/// room for what the numbers do not know yet.
const LEAVE: f64 = NEAR;
/// So long after a limit is over there is room for certain, whatever the clocks say.
const AFTER: u64 = 10_000;
/// A limit that does not say when it ends is tried again after this.
const UNKNOWN: u64 = 60 * 60_000;
/// When a limit was met and no number says 100%, it can only be one of the windows from here on.
const CLOSE: f64 = 95.0;
/// Claude has said that an account is signed out: while the persona is awake, words of the person try it
/// again after this. Sooner, and each of them would go there first.
const TRY_AGAIN: u64 = 10 * 60_000;

/// When an account that is full has room again, in milliseconds. `known`: Claude has said so.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Free {
    pub at: u64,
    pub known: bool,
    /// It may be the limit of the model alone.
    pub model: bool,
}

/// A limit was met just now. `said`: when it ends as Claude wrote it down, and whether it is that of the
/// whole account. Gives when it is over, if anybody says so.
pub fn met(said: Option<(u64, bool)>, windows: &[Window], now: u64) -> (Option<u64>, Free) {
    let until = said.map(|(ends, _)| ends).or_else(|| until(windows, now));
    let free = match until {
        Some(t) => Free { at: t.max(now) + AFTER, known: true, model: said.is_some_and(|(_, whole)| !whole) },
        // Nobody knows which one it was. The first that ends is tried: too early costs nothing.
        None => {
            let first = windows.iter().filter(|w| w.percent >= CLOSE).filter_map(|w| w.resets_at).map(|s| s * 1000 + AFTER).filter(|t| *t > now).min();
            Free { at: first.unwrap_or(u64::MAX).min(now + UNKNOWN), ..Free::default() }
        }
    };
    (until, free)
}

/// An account with a tick, as far as anybody knows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Room {
    pub dir: String,
    pub name: String,
    pub signed_out: bool,
    /// Of its fullest window, in percent. None: nobody has said, so it is not a full one.
    pub used: Option<(f64, &'static str)>,
    /// It takes nothing before then.
    pub full: Option<Free>,
    /// Claude asks something there first, such as whether it may trust the folder.
    pub asks: bool,
    /// Nobody has answered that for long, so it is left alone until the person wants something.
    pub alone: bool,
}

impl Room {
    pub fn takes(&self) -> bool {
        !self.signed_out && self.full.is_none() && !self.alone
    }
}

/// What is known besides the numbers. It is forgotten when Tether ends.
#[derive(Default)]
pub struct Marks {
    /// Accounts that met a limit.
    pub met: HashMap<String, Free>,
    /// Claude has said that they are signed out, and when.
    pub out: HashMap<String, u64>,
    /// Claude asks something there first, and whether that was said in the talk.
    pub asks: HashMap<String, bool>,
    /// Nobody has answered it there for long.
    pub alone: HashSet<String>,
    /// The person wants it there, to answer such a question.
    pub wanted: Option<String>,
}

impl Marks {
    /// The person wants something of it. They may have logged in again meanwhile, and they are here to
    /// answer. `awake`: it runs, and goes nowhere just for this.
    pub fn anew(&mut self, awake: bool, now: u64) {
        self.out.retain(|_, at| awake && *at + TRY_AGAIN > now);
        self.alone.clear();
    }

    /// Its process on this account ended. `ready`: it stood at its prompt there. Else what the person
    /// wanted to answer still stands there, and it goes there again only when they want that anew.
    pub fn ended(&mut self, on: &str, ready: bool) {
        if !ready && self.wanted.take_if(|w| w == on).is_some() {
            self.asks.entry(on.into()).or_insert(true);
        }
    }

    /// The person has chosen something, perhaps another model, which has limits of its own. `ticked`: the
    /// accounts, when that can be read.
    pub fn chosen(&mut self, ticked: Option<&[String]>) {
        self.met.clear();
        self.out.clear();
        if let Some(on) = ticked {
            self.asks.retain(|a, _| on.contains(a));
            self.wanted.take_if(|a| !on.contains(a));
        }
    }

    pub fn room(&self, a: &Account, windows: &[Window], now: u64) -> Room {
        let fullest = windows.iter().max_by(|a, b| a.percent.total_cmp(&b.percent));
        let used_up = windows.iter().filter(|w| w.percent >= 100.0).map(|w| w.resets_at.map_or(Free { at: now + UNKNOWN, ..Free::default() }, |s| Free { at: s * 1000, known: true, model: false }));
        let full = used_up.chain(self.met.get(&a.config_dir).copied()).filter(|f| f.at > now).max_by_key(|f| (f.known, f.at));
        Room {
            dir: a.config_dir.clone(),
            name: a.name.clone(),
            signed_out: !a.logged_in || self.out.contains_key(&a.config_dir),
            used: fullest.map(|w| (w.percent, w.name)),
            full,
            asks: self.asks.contains_key(&a.config_dir),
            alone: self.alone.contains(&a.config_dir),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pick {
    On(usize),
    /// All are full. This one has room again first.
    Until(usize),
    /// All are signed out, or wait for an answer of the person.
    Nobody,
}

/// `all`: in the order of the person. `here`: where the talk is. It stays there for as long as there is
/// room, so it never goes to and fro between two; then it takes the first one that has room. When none
/// has, it stays up to the limit itself.
pub fn pick(all: &[Room], here: Option<&str>) -> Pick {
    let part = |r: &Room| r.used.map_or(0.0, |(p, _)| p);
    let room = |r: &Room| part(r) < LEAVE;
    let here = all.iter().position(|r| Some(r.dir.as_str()) == here && r.takes() && !r.asks);
    if let Some(i) = here.filter(|i| room(&all[*i])) {
        return Pick::On(i);
    }
    let each = || all.iter().enumerate().filter(|(_, r)| r.takes());
    let next = each().find(|(_, r)| !r.asks && room(r)).map(|(i, _)| i);
    let least = || each().filter(|(_, r)| !r.asks).min_by(|(_, a), (_, b)| part(a).total_cmp(&part(b))).map(|(i, _)| i);
    // What Claude asks is for the person, so that comes last.
    let asks = || each().next().map(|(i, _)| i);
    if let Some(i) = next.or(here).or_else(least).or_else(asks) {
        return Pick::On(i);
    }
    let first = all.iter().enumerate().filter(|(_, r)| !r.signed_out && !r.alone).filter_map(|(i, r)| Some((r.full?.at, i))).min();
    first.map_or(Pick::Nobody, |(_, i)| Pick::Until(i))
}

/// When the limit is over that an account has reached, in milliseconds: the last of its full windows. One
/// that is nearly full is no limit yet.
fn until(windows: &[Window], now: u64) -> Option<u64> {
    windows.iter().filter(|w| w.percent >= 100.0).filter_map(|w| w.resets_at).map(|s| s * 1000).filter(|t| *t > now).max()
}

// ---------------------------------------------------------------- in words

fn list(all: &[&str]) -> String {
    match all {
        [] => String::new(),
        [one] => one.to_string(),
        [most @ .., last] => format!("{} and {last}", most.join(", ")),
    }
}

/// Why it is not there any more. None: it has room there.
fn why_left(name: &str, was: Option<&Room>) -> Option<String> {
    let Some(r) = was else { return Some(format!("{name} has no tick any more")) };
    if r.signed_out {
        return Some(format!("{name} is signed out"));
    }
    match (r.full, r.used) {
        (Some(Free { at, known: true, .. }), _) => Some(format!("{name} is at its limit until {}", said::clock(at))),
        (Some(_), _) => Some(format!("{name} is at a usage limit")),
        (None, Some((p, window))) if p >= LEAVE => Some(format!("{name} has used {p:.0}% of its {} limit", if window == "week" { "weekly" } else { "5-hour" })),
        _ => None,
    }
}

const ONLY_YOU: &str = "Claude asks something first, which only you can answer";

/// The line in the talk about an account that is another one now. `was`: the folder and the name of the
/// one before.
pub fn moved(all: &[Room], to: usize, was: (&str, &str)) -> String {
    let why = why_left(was.1, all.iter().find(|r| r.dir == was.0));
    let mut out = format!("Went on with {}{}.", all[to].name, why.map_or(", as you asked".into(), |w| format!(", because {w}")));
    let passed = |f: fn(&Room) -> bool| all[..to].iter().filter(|r| r.dir != was.0 && f(r)).map(|r| r.name.as_str()).collect::<Vec<_>>();
    let gone = passed(|r| r.signed_out);
    if !gone.is_empty() {
        out += &format!(" Signed out, so passed over: {}.", list(&gone));
    }
    let asks = passed(|r| !r.signed_out && r.asks);
    if !asks.is_empty() {
        out += &format!(" On {} {ONLY_YOU}.", list(&asks));
    }
    out
}

/// Claude cannot take the conversation up there.
pub const ANEW: &str = " Claude's own record of the talk could not come along, so this is a new conversation with what Tether kept of it.";

/// The line about an account that it did not go to.
pub fn stays(on: &str, asks: &[&str]) -> String {
    format!("Stays with {on} while that has room: on {} {ONLY_YOU}.", list(asks))
}

/// Why nothing goes out now. `first`: the one that has room again first.
pub fn full(all: &[Room], first: usize) -> String {
    let r = &all[first];
    let of = |f: fn(&Room) -> bool| all.iter().filter(|r| f(r)).map(|r| r.name.as_str()).collect::<Vec<_>>();
    let (at_limit, alone) = (of(|r| !r.signed_out && !r.alone && r.full.is_some()), of(|r| !r.signed_out && r.alone));
    let whose = match at_limit[..] {
        [one] => format!("{one} is at a limit"),
        _ if alone.is_empty() => "All its accounts are at a limit".into(),
        _ => format!("{} are at a limit", list(&at_limit)),
    };
    let mut out = match r.full {
        Some(Free { at, known: true, .. }) if at_limit.len() == 1 => format!("{whose} until {}.", said::clock(at)),
        Some(Free { at, known: true, .. }) => format!("{whose}. {} has room again first, on {}.", r.name, said::clock(at)),
        f => format!("{whose}, and Claude does not say until when. It is tried again on {}.", said::clock(f.map_or(0, |f| f.at))),
    };
    if all.iter().any(|r| !r.signed_out && r.full.is_some_and(|f| f.model)) {
        out += " It may be the limit of the model alone. Then another one, in the settings, has room.";
    }
    out + &left_out(&alone, &of(|r| r.signed_out))
}

fn left_out(alone: &[&str], gone: &[&str]) -> String {
    let mut out = String::new();
    if !alone.is_empty() {
        out += &format!(" On {} {ONLY_YOU}.", list(alone));
    }
    if !gone.is_empty() {
        out += &format!(" Signed out: {}.", list(gone));
    }
    out
}

/// Why it can go to none of them.
pub fn none(all: &[Room]) -> String {
    let names = |out: bool| all.iter().filter(|r| r.signed_out == out).map(|r| r.name.as_str()).collect::<Vec<_>>();
    let (gone, asks) = (names(true), names(false));
    if asks.is_empty() { nobody(gone.into_iter()) } else { left_out(&asks, &gone).trim_start().into() }
}

/// None of them can be used before the person logs in.
pub fn nobody<'a>(names: impl Iterator<Item = &'a str>) -> String {
    let names: Vec<&str> = names.collect();
    match names[..] {
        [one] => format!("{one} is signed out. In the settings you can log in to it, or choose another one."),
        _ => format!("{} are signed out. In the settings you can log in to them, or choose another one.", list(&names)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_798_231_200_000;

    /// "a 92": used so much of it. "a -": nothing is known. "out", "asks", "alone" and "full 5": free in so
    /// many minutes, "model": as far as Claude says for the model.
    fn rooms(text: &str) -> Vec<Room> {
        let one = |t: &str| {
            let w: Vec<&str> = t.split_whitespace().collect();
            let after = |key: &str| w.iter().position(|x| *x == key).map(|i| w[i + 1].parse::<u64>().unwrap());
            Room {
                dir: w[0].into(),
                name: w[0].to_uppercase(),
                signed_out: w.contains(&"out"),
                used: w[1].parse().ok().map(|p| (p, "5 hours")),
                full: after("full").map(|m| Free { at: NOW + m * 60_000, known: true, model: w.contains(&"model") }),
                asks: w.contains(&"asks"),
                alone: w.contains(&"alone"),
            }
        };
        text.split(',').map(one).collect()
    }

    #[test]
    fn the_next_turn_goes_where_there_is_room() {
        use Pick::{Nobody, On, Until};
        for (all, here, is, why) in [
            ("a -, b -", "", On(0), "the first one at the beginning"),
            ("a 95, b 10", "", On(1), "also at the beginning not on one that is nearly full"),
            ("a out -, b -", "", On(1), "a signed-out one is passed over"),
            ("a 10, b 10", "b", On(1), "it stays where it is"),
            ("a 0, b 89.9", "b", On(1), "also when another one has more room"),
            ("a 90, b 10, c 0", "a", On(1), "the first with room, and not the emptiest"),
            ("a 10, b 90, c 0", "b", On(0), "the order of the person counts, not the place after it"),
            ("a 90, b -", "a", On(1), "one without numbers is not a full one"),
            ("a 95, b 91", "a", On(0), "none has room, so it stays up to the limit"),
            ("a 95, b 91", "b", On(1), "and does not go to and fro"),
            ("a 100 full 9, b 97, c 93", "a", On(2), "past a limit with the one that has most left"),
            ("a 60 full 9, b 10", "a", On(1), "a limit counts whatever the numbers say"),
            ("a 95, b - out, c -", "a", On(2), "passed over in the middle"),
            ("a -, b - out", "b", On(0), "signed out where it is"),
            ("b 10, c 10", "a", On(0), "where it is has no tick any more"),
            ("a 95, b - asks", "a", On(0), "a question is for the person: it stays while there is room"),
            ("a 95, b - asks, c 20", "a", On(2), "or takes one that asks nothing"),
            ("a 100 full 9, b - asks", "a", On(1), "without any room the question comes up"),
            ("a 100 full 9, b 99 asks, c 99", "a", On(2), "and not before"),
            ("a - full 9, b - full 5, c - full 7", "a", Until(1), "all are full: the first that is free"),
            ("a - full 9, b - full 5 out", "a", Until(0), "one that is signed out will not be"),
            ("a - full 9, b - full 5 asks", "a", Until(1), "its question can wait until then"),
            ("a - out, b - out", "a", Nobody, "nobody is signed in"),
            ("a - full 9, b - asks alone", "a", Until(0), "nobody answers its question, so it waits for the other one"),
            ("a - full 9, b - full 5 asks alone", "a", Until(0), "also when that one is free sooner"),
            ("a 95, b - asks alone", "", On(0), "with room it goes on"),
            ("a - out, b - asks alone", "a", Nobody, "there is nothing to wait for"),
        ] {
            assert_eq!(pick(&rooms(all), Some(here).filter(|h| !h.is_empty())), is, "{all} at {here:?}: {why}");
        }
        assert_eq!(pick(&[], None), Nobody);
    }

    /// Whatever the numbers do, it only leaves one that is nearly full, and it does not come back before
    /// that one has room again.
    #[test]
    fn it_never_swings() {
        let mut used = [0.0, 0.0, 0.0];
        let (mut at, mut moves) = (0, Vec::new());
        for _ in 0..400 {
            used[at] += 0.7;
            let all: Vec<Room> = used.iter().enumerate().map(|(i, p)| Room { dir: i.to_string(), used: Some((*p, "week")), ..Room::default() }).collect();
            let Pick::On(to) = pick(&all, Some(&at.to_string())) else { panic!() };
            if to != at {
                assert!(used[at] >= LEAVE && used[to] < LEAVE);
                moves.push(to);
                at = to;
            }
        }
        assert_eq!(moves, [1, 2], "and then it stays");
    }

    #[test]
    fn what_is_known_of_an_account() {
        let a = Account { name: "Main".into(), config_dir: "/a".into(), logged_in: true, env: None };
        let w = |name, percent, resets_at| Window { name, percent, resets_at };
        let mut m = Marks::default();
        assert_eq!(m.room(&a, &[], NOW), Room { dir: "/a".into(), name: "Main".into(), ..Room::default() });
        let s = NOW / 1000;
        let both = [w("5 hours", 100.0, Some(s + 60)), w("week", 40.0, Some(s + 900))];
        let r = m.room(&a, &both, NOW);
        assert_eq!((r.used, r.full), (Some((100.0, "5 hours")), Some(Free { at: NOW + 60_000, known: true, model: false })));
        // A limit of a model stands in no number.
        let guess = Free { at: NOW + UNKNOWN, ..Free::default() };
        m.met.insert("/a".into(), guess);
        assert_eq!(m.room(&a, &both[1..], NOW).full, Some(guess));
        assert_eq!(m.room(&a, &both, NOW).full.unwrap().at, NOW + 60_000, "what Claude has said is shown");
        assert_eq!(m.room(&a, &both[1..], NOW + UNKNOWN).full, None);
        m.met.insert("/a".into(), met(Some((NOW + 5000, true)), &[], NOW).1);
        assert_eq!(m.room(&a, &[], NOW + 5000).full.unwrap().at, NOW + 5000 + AFTER);
        m.out.insert("/a".into(), NOW);
        assert!(m.room(&a, &[], NOW).signed_out && Marks::default().room(&Account { logged_in: false, ..a }, &[], NOW).signed_out);
    }

    /// Each of these is a click or a word of the person, or the end of a process.
    #[test]
    fn what_was_met_is_not_kept_for_ever() {
        let dirs = |all: &[&str]| all.iter().map(|d| d.to_string()).collect::<Vec<_>>();
        let made = || Marks {
            met: [("/a".to_string(), Free { at: NOW, known: true, model: true })].into(),
            out: [("/a".to_string(), NOW)].into(),
            asks: [("/a".to_string(), true), ("/b".into(), true)].into(),
            alone: ["/b".to_string()].into(),
            wanted: Some("/b".into()),
        };
        // Asleep, it looks at once. Awake, not at every word.
        for (awake, after, out) in [(false, 0, false), (true, 0, true), (true, TRY_AGAIN - 1, true), (true, TRY_AGAIN, false)] {
            let mut m = made();
            m.anew(awake, NOW + after);
            assert_eq!((m.out.contains_key("/a"), m.alone.len(), m.met.len()), (out, 0, 1), "{awake} {after}");
        }
        // Another model has limits of its own. A tick that is gone takes its question along.
        let mut m = made();
        m.chosen(Some(&dirs(&["/a"])));
        assert_eq!((m.met.len(), m.out.len(), m.asks.contains_key("/a"), m.asks.contains_key("/b"), m.wanted), (0, 0, true, false, None));
        let mut m = made();
        m.chosen(None);
        assert_eq!((m.asks.len(), m.wanted.is_some()), (2, true), "nobody can say what is ticked");

        // The person wanted to answer there, and nobody did.
        for (on, ready, wanted, asks) in [("/b", false, false, true), ("/b", true, true, false), ("/a", false, true, false)] {
            let mut m = Marks { asks: HashMap::new(), ..made() };
            m.ended(on, ready);
            assert_eq!((m.wanted.is_some(), m.asks.contains_key("/b")), (wanted, asks), "{on} {ready}");
        }
    }

    #[test]
    fn a_limit_that_says_no_end_is_tried_again_soon() {
        let s = NOW / 1000;
        let w = |name, percent, after| Window { name, percent, resets_at: Some(s + after) };
        let at = |windows: &[Window]| met(None, windows, NOW);
        let guess = |after: u64| (None, Free { at: NOW + after, ..Free::default() });
        // The week is nearly full, and the five hours are what was met.
        assert_eq!(at(&[w("5 hours", 100.0, 1200), w("week", 96.0, 400_000)]), (Some(NOW + 1_200_000), Free { at: NOW + 1_200_000 + AFTER, known: true, model: false }));
        assert_eq!(at(&[w("5 hours", 97.0, 1200), w("week", 96.0, 400_000)]), guess(1_200_000 + AFTER));
        assert_eq!(at(&[w("5 hours", 60.0, 1200), w("week", 96.0, 400_000)]), guess(UNKNOWN), "nobody waits five days for a guess");
        assert_eq!(at(&[]), guess(UNKNOWN));
        // What Claude wrote down comes first.
        for whole in [true, false] {
            assert_eq!(met(Some((NOW + 5000, whole)), &[w("5 hours", 100.0, 1200)], NOW), (Some(NOW + 5000), Free { at: NOW + 5000 + AFTER, known: true, model: !whole }));
        }
    }

    #[test]
    fn a_limit_ends_when_its_last_full_window_does() {
        let w = |name, percent, resets_at| Window { name, percent, resets_at };
        assert_eq!(until(&[w("5 hours", 100.0, Some(50)), w("week", 40.0, Some(700))], 10_000), Some(50_000));
        assert_eq!(until(&[w("5 hours", 99.0, Some(50)), w("week", 100.0, Some(700))], 10_000), Some(700_000));
        assert_eq!(until(&[w("5 hours", 100.0, Some(50)), w("week", 96.0, Some(700))], 10_000), Some(50_000));
        // Old numbers say nothing.
        assert_eq!(until(&[w("5 hours", 100.0, Some(5))], 10_000), None);
        assert_eq!(until(&[w("5 hours", 100.0, None)], 0), None);
        assert_eq!(until(&[], 0), None);
    }

    #[test]
    fn the_line_says_where_and_why() {
        let line = |all: &str, to: usize| moved(&rooms(all), to, ("a", "A"));
        assert_eq!(line("a 92.4, b -", 1), "Went on with B, because A has used 92% of its 5-hour limit.");
        assert_eq!(line("a 95, b - out, c - out, d - asks, e -", 4), "Went on with E, because A has used 95% of its 5-hour limit. Signed out, so passed over: B and C. On D Claude asks something first, which only you can answer.");
        assert_eq!(line("a 95, b -, c - out", 1), "Went on with B, because A has used 95% of its 5-hour limit.", "C was not passed over");
        assert_eq!(line("a - out, b -", 1), "Went on with B, because A is signed out.");
        assert_eq!(line("b -", 0), "Went on with B, because A has no tick any more.");
        assert_eq!(line("a 5, b -", 1), "Went on with B, as you asked.");
        assert!(line("a 100 full 9, b -", 1).starts_with("Went on with B, because A is at its limit until "));
        assert_eq!(stays("A", &["B"]), "Stays with A while that has room: on B Claude asks something first, which only you can answer.");
        let both = rooms("a - full 9, b - full 5, c - out");
        assert!(full(&both, 1).starts_with("All its accounts are at a limit. B has room again first, on ") && full(&both, 1).ends_with(" Signed out: C."));
        assert!(full(&rooms("a - full 9"), 0).starts_with("A is at a limit until "));
        let unknown = [Room { name: "A".into(), full: Some(Free { at: NOW, ..Free::default() }), ..Room::default() }];
        assert!(full(&unknown, 0).contains("does not say until when. It is tried again on "));
        // An account whose question nobody answers is not at a limit.
        let left = |all: &str| full(&rooms(all), 0);
        assert!(left("a - full 9, b - asks alone").starts_with("A is at a limit until ") && left("a - full 9, b - asks alone").ends_with(". On B Claude asks something first, which only you can answer."));
        assert!(left("a - full 5, b - full 9, c - asks alone").starts_with("A and B are at a limit. A has room again first, on "));
        // The limit of a model stands in no number, and the person can choose another one.
        assert!(left("a 50 full 9 model, b 50 full 9 model").ends_with(" It may be the limit of the model alone. Then another one, in the settings, has room."));
        assert!(!left("a 50 full 9, b 50 full 9 model out").contains("model"));
        assert_eq!(none(&rooms("a - out, b - asks alone")), "On B Claude asks something first, which only you can answer. Signed out: A.");
        assert!(none(&rooms("a - out, b - out")).starts_with("A and B are signed out."));
        assert_eq!(nobody(["A"].into_iter()), "A is signed out. In the settings you can log in to it, or choose another one.");
        assert!(nobody(["A", "B"].into_iter()).starts_with("A and B are signed out."));
    }
}
