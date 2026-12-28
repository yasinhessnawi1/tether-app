//! The words that Tether puts into Claude's box for a persona, and when they are gone from there.
//!
//! One rule: they are written down before they go in, and that ends in two ways only. A prompt that has all of them
//! begins, its turn is the persona's, and the next prompt of a person has none of them: when a turn is broken off
//! before Claude has answered, its words stand in the box again (seen with the real Claude Code), and the person sends
//! all that stands there. Or the box is read as empty while nobody can put anything into it. A key
//! that failed, the time, and another prompt of the person end nothing. As long as they are written down, a prompt
//! with a piece of them is the persona's. In doubt that is too often, and then something waits for the person.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::shelf::now;

/// What Claude's own program sends begins so, and is not looked through for them.
const MACHINE: &[&str] = &["<task-notification", "<agent-message", "<cross-session-message", "<teammate-message", "<system-reminder", "[SYSTEM NOTIFICATION", "Another Claude session sent"];
/// So many letters after each other are known again. Fewer are said by anybody.
const PIECE: usize = 20;
/// And a text that is shorter as a whole, unless it is shorter than this.
const LEAST: usize = 4;
/// A piece begins at every so many letters, and so many are kept of one text.
const STEP: usize = 4;
const PIECES: usize = 400;
/// So many texts may be there in one terminal. Then no more go in.
const TEXTS: usize = 40;

pub(super) fn is_machine(prompt: &str) -> bool {
    MACHINE.iter().any(|m| prompt.trim_start().starts_with(m))
}

/// No words of a persona may have that anywhere in them: what stands before it could be deleted.
pub(crate) fn like_machine(words: &str) -> bool {
    MACHINE.iter().any(|m| words.contains(m))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
enum Stage {
    /// They may stand in the box.
    Laid,
    /// Tether has pressed the key.
    Keyed,
    /// The person has pressed one.
    Entered,
    /// Their prompt began. Another hook can still have refused it, or somebody breaks it off, and then they stand in the
    /// box again. The next prompt of a person says whether they did.
    Begun,
}

/// One text, without the text.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Words {
    long: usize,
    whole: String,
    pieces: Vec<String>,
    /// When they went in, or when Tether pressed the key. Not when their prompt began: Claude runs all hooks of a prompt
    /// at once, and another one may have refused it before the guard was asked.
    at: u64,
    stage: Stage,
    /// Something of somebody else was on its way when these came into the box. It can have the same words, so a prompt
    /// does not say which of the two it is.
    doubt: bool,
}

/// All of one terminal, the oldest first.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct Laid {
    texts: Vec<Words>,
    /// So many prompts of others were sent and have not come. Several can come as one, so it can be too many.
    others: usize,
}

/// Without spaces: the person's own words may stand right behind or before them.
fn letters(words: &str) -> Vec<char> {
    crate::talk::send::apart(words).1.chars().filter(|c| !c.is_whitespace()).collect()
}

fn hash(of: &[char]) -> String {
    Sha256::digest(of.iter().collect::<String>().as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect()
}

impl Words {
    fn new(words: &str, stage: Stage, doubt: bool) -> Option<Words> {
        let all = letters(words);
        if all.len() < LEAST || like_machine(words) {
            return None;
        }
        let pieces = all.windows(all.len().min(PIECE)).step_by(STEP).take(PIECES).map(hash).collect();
        Some(Words { long: all.len(), whole: hash(&all), pieces, at: now(), stage, doubt })
    }

    /// Whether a text has a piece of them. The inner one: all of them.
    fn lies_in(&self, text: &[char]) -> Option<bool> {
        let mut some = false;
        for (n, piece) in text.windows(self.long.clamp(1, PIECE)).map(hash).enumerate() {
            if self.pieces.contains(&piece) {
                some = true;
                if self.pieces[0] == piece && text.get(n..n + self.long).is_some_and(|t| hash(t) == self.whole) {
                    return Some(true);
                }
            }
        }
        some.then_some(false)
    }
}

impl Laid {
    /// They are about to go into the box. `quiet`: Claude has been at its prompt for a while, so nothing waits in it.
    /// False: they must not go in.
    pub(super) fn lay(&mut self, words: &str, quiet: bool) -> bool {
        if quiet {
            self.others = 0;
        }
        self.put(words, Stage::Laid)
    }

    /// The first words of a program that starts.
    pub(super) fn starts(&mut self, words: &str) -> bool {
        self.put(words, Stage::Keyed)
    }

    fn put(&mut self, words: &str, stage: Stage) -> bool {
        let one = Words::new(words, stage, self.others > 0).filter(|_| self.texts.len() < TEXTS);
        let goes = one.is_some();
        self.texts.extend(one);
        goes
    }

    /// They did not go in after all, because they could not be written down.
    pub(super) fn never(&mut self) {
        self.texts.pop();
    }

    /// Tether is about to press the key behind the last ones.
    pub(super) fn key(&mut self) {
        if let Some(w) = self.texts.last_mut().filter(|w| w.stage == Stage::Laid) {
            (w.stage, w.at) = (Stage::Keyed, now());
        }
    }

    /// The key could not be pressed.
    pub(super) fn no_key(&mut self) {
        if let Some(w) = self.texts.last_mut().filter(|w| w.stage == Stage::Keyed) {
            w.stage = Stage::Laid;
        }
    }

    /// Somebody else sends what stands in the box. `works`: into a turn that runs. When that is broken off later, the
    /// prompt of this Enter says nothing about what stands in the box then.
    pub(super) fn enter(&mut self, works: bool) {
        self.others += 1;
        for w in self.texts.iter_mut().filter(|w| w.stage == Stage::Begun) {
            w.doubt |= works;
        }
        for w in self.texts.iter_mut().filter(|w| w.stage == Stage::Laid) {
            w.stage = Stage::Entered;
        }
    }

    /// A prompt was refused then, and Claude puts it back. Which one, nobody says.
    pub(super) fn refused(&mut self, at: u64) {
        for w in self.texts.iter_mut().filter(|w| w.stage != Stage::Laid && w.at <= at) {
            w.stage = Stage::Laid;
            w.doubt |= self.others > 0;
        }
    }

    /// A prompt has come. Some: it has words of a persona, and whether the person sent it. A refusal of the one before
    /// has to be known by now.
    pub(super) fn comes(&mut self, prompt: &str) -> Option<bool> {
        if is_machine(prompt) {
            return None;
        }
        let (begun, rest) = std::mem::take(&mut self.texts).into_iter().partition(|w| w.stage == Stage::Begun);
        self.texts = rest;
        let mut theirs = self.finds(prompt);
        // Only the person can have sent those again.
        if theirs.is_none() && !Vec::is_empty(&begun) {
            let text = letters(prompt);
            for mut w in begun {
                let has = Words::lies_in(&w, &text).is_some();
                theirs = theirs.or(has.then_some(true));
                if has || std::mem::take(&mut w.doubt) {
                    self.texts.push(w);
                }
            }
        }
        if theirs != Some(false) {
            self.others = self.others.saturating_sub(1);
        }
        theirs
    }

    fn finds(&mut self, prompt: &str) -> Option<bool> {
        if self.texts.is_empty() {
            return None;
        }
        let text = letters(prompt);
        let found: Vec<(usize, bool)> = self.texts.iter().enumerate().filter_map(|(n, w)| Some((n, w.lies_in(&text)?))).collect();
        if found.is_empty() {
            return None;
        }
        // One prompt ends one text, and the longest: a shorter one can be a part of that and still stand in the box.
        let whole = found.iter().filter(|(n, all)| *all && self.texts[*n].stage != Stage::Laid && !self.texts[*n].doubt).map(|(n, _)| *n);
        let ends = whole.max_by_key(|n| (self.texts[*n].long, self.texts[*n].stage == Stage::Keyed, std::cmp::Reverse(*n)));
        let entered = ends.map_or_else(|| found.iter().any(|(n, _)| self.texts[*n].stage != Stage::Keyed), |n| self.texts[n].stage == Stage::Entered);
        if let Some(n) = ends {
            self.texts[n].stage = Stage::Begun;
        }
        Some(entered)
    }

    /// A prompt of the person came without them. What was sent before it has come before it, so they are not on their
    /// way. They may stand in the box.
    pub(super) fn not_sent(&mut self) {
        for w in self.texts.iter_mut().filter(|w| !w.doubt && matches!(w.stage, Stage::Keyed | Stage::Entered)) {
            w.stage = Stage::Laid;
        }
    }

    /// The box was read as empty, and nobody could put anything into it meanwhile.
    pub(super) fn empty(&mut self) {
        self.texts.retain(|w| w.stage != Stage::Laid);
    }

    pub(super) fn is_none(&self) -> bool {
        self.texts.is_empty()
    }

    /// All that decides what comes next, for a test that goes through every order.
    #[cfg(test)]
    pub(super) fn key_of(&self) -> String {
        format!("{} {:?}", self.others, self.texts.iter().map(|w| (w.long, w.stage, w.doubt)).collect::<Vec<_>>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Claude runs all hooks of a prompt at once. Another one can have refused it before the guard is even asked, and
    /// Claude's line about it is older then.
    #[test]
    fn words_of_a_turn_that_was_broken_off_are_still_known() {
        const WORDS: &str = "Go on with the next step on your list.";
        let begun = || {
            let mut laid = Laid::default();
            assert!(laid.lay(WORDS, true));
            laid.key();
            assert_eq!(laid.comes(WORDS), Some(false));
            laid
        };
        for also in ["", " Thank you."] {
            let mut laid = begun();
            // Something of Claude's own may come between.
            assert_eq!(laid.comes("<task-notification>It is done.</task-notification>"), None);
            // And they can be broken off again.
            for _ in 0..2 {
                laid.enter(false);
                assert_eq!(laid.comes(&format!("{WORDS}{also}")), Some(true));
            }
        }
        let mut laid = begun();
        laid.enter(false);
        assert_eq!((laid.comes("Something else."), laid.is_none()), (None, true), "the person sends all that stands there");
        // That one was sent before the turn was broken off, so it says nothing.
        let mut laid = begun();
        laid.enter(true);
        assert_eq!(laid.comes("Something else."), None);
        laid.enter(false);
        assert_eq!(laid.comes(WORDS), Some(true));
        // The same words once more, from a persona.
        let mut laid = begun();
        assert!(laid.lay(WORDS, true));
        laid.key();
        assert_eq!((laid.comes(WORDS), laid.texts.len()), (Some(false), 1));
    }

    #[test]
    fn a_refusal_that_is_older_than_the_question_counts() {
        const WORDS: &str = "Go on with the next step on your list.";
        for seen_before in [false, true] {
            let mut laid = Laid::default();
            assert!(laid.lay(WORDS, true));
            laid.key();
            let at = now();
            std::thread::sleep(std::time::Duration::from_millis(5));
            if seen_before {
                laid.refused(at);
            }
            assert!(laid.comes(WORDS).is_some());
            if !seen_before {
                laid.refused(at);
            }
            laid.enter(false);
            assert!(laid.comes(&format!("{WORDS} Thank you.")).is_some(), "they stood in the box: {seen_before}");
        }
        // One of a prompt before these words says nothing about them.
        let mut laid = Laid::default();
        let at = now();
        std::thread::sleep(std::time::Duration::from_millis(5));
        assert!(laid.lay(WORDS, true));
        laid.key();
        laid.comes(WORDS);
        laid.refused(at);
        assert_eq!((laid.comes("Something else."), laid.is_none()), (None, true));
    }
}
