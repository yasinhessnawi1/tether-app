//! What the view presses in a session's terminal: a message and the key that sends it, and Stop.
//!
//! The most dangerous fault here is a key in the wrong place. So this is the only file that presses any
//! for the view, one at a time for each terminal, and only what the person has just asked for. Nothing
//! here answers what Claude asks: the key that sends is never Enter alone.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde::Serialize;

use super::{keys, rows, State, WHOLE};
use crate::pty::{Doing, PtyManager, Turn};

/// A key that comes with a paste is taken for a part of it.
const PASTE_MS: u64 = 150;
/// So long the row of a message may take, and Claude's word that it has stopped.
const PROOF_MS: u64 = 5000;
const STOP_MS: u64 = 2000;
const LOOK_MS: u64 = 50;
const QUICK_MS: u64 = 10;
/// So long the mod may take for an answer.
const ORDER_MS: u64 = 1500;
/// Something else is being said to this session.
const TURN_MS: u64 = 5000;

/// What came of it. All but `Sent`, `Handed` and `Stands` leave the message with the person.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    /// Claude has it.
    Sent,
    /// Claude has it, and reads it after what it does now. It cannot be taken back.
    Handed,
    /// It stands in Claude's box, and Enter is the person's.
    Stands,
    /// Claude asks something first.
    Asks,
    /// Claude or one of its agents works.
    Works,
    /// Something may stand in Claude's box already.
    Typed,
    /// The key was pressed, or could not be, and nothing says that the message went.
    Unproven,
    /// The person's bindings leave no key that sends, or stops.
    NoKey,
    /// This Claude Code is too old for it, or it was found to be no longer safe.
    Version,
    /// Something else is being said to the session.
    Busy,
    Ended,
    Stopped,
    /// Stopped before Claude had said a word: the message stands in Claude's own box again.
    Back,
    /// It still runs after the key.
    Runs,
}

/// Who knows what Claude does, the terminal, and the clock.
trait World {
    /// From the terminal's word and Claude's file, read now.
    fn state(&mut self) -> State;
    /// Somebody says that it is at its prompt. Only then may a key go without the live link.
    fn at_prompt(&mut self) -> bool;
    /// Something may stand in Claude's box.
    fn touched(&mut self) -> bool;
    /// What stands in the box is ours, or the box is empty again.
    fn touch(&mut self, stands: bool);
    fn press(&mut self, keys: &[u8]) -> bool;
    /// This message is new in the transcript.
    fn has(&mut self, text: &str) -> bool;
    /// What stands in Claude's box, from the mod. None: it does not say.
    fn box_text(&mut self) -> Option<String>;
    /// Has the mod put this into the box, in place of what stands there.
    fn fill(&mut self, text: &str) -> Fill;
    /// The mod has seen this message go from the box to Claude.
    fn submitted(&mut self, text: &str) -> bool;
    /// Claude has said something since the person's last message.
    fn answered(&mut self) -> bool;
    fn wait(&mut self, ms: u64);
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Fill {
    Done,
    /// A dialog has the keys.
    Dialog,
    /// It may stand there, or not.
    Unknown,
}

/// Whether something may be put into Claude's box now.
fn free(w: &mut impl World) -> Result<(), Outcome> {
    match w.state() {
        State::Ended => Err(Outcome::Ended),
        State::Asks => Err(Outcome::Asks),
        State::Prompt | State::Failed if w.at_prompt() => {
            // Whoever sees the box knows better than a guess from the keys.
            if let Some(text) = w.box_text() {
                w.touch(!text.is_empty());
            }
            if w.touched() {
                return Err(Outcome::Typed);
            }
            Ok(())
        }
        _ => Err(Outcome::Works),
    }
}

fn paste(text: &str) -> Vec<u8> {
    format!("\x1b[200~{text}\x1b[201~").into_bytes()
}

/// Sends a message with the help of the mod, also while Claude works. None: the mod does not answer, and
/// nothing was done. `later`: the person wants it to wait until Claude has finished.
fn live(w: &mut impl World, text: &str, key: &[u8], later: bool) -> Option<Outcome> {
    let works = match w.state() {
        State::Ended => return Some(Outcome::Ended),
        State::Asks => return Some(Outcome::Asks),
        State::Starting => return Some(Outcome::Works),
        State::Answers if later => return Some(Outcome::Works),
        s => s == State::Answers,
    };
    if !w.box_text()?.is_empty() {
        w.touch(true);
        return Some(Outcome::Typed);
    }
    w.touch(true);
    match w.fill(text) {
        Fill::Done => {}
        Fill::Dialog => {
            w.touch(false);
            return Some(Outcome::Asks);
        }
        Fill::Unknown => return Some(Outcome::Unproven),
    }
    match w.state() {
        State::Ended => return Some(Outcome::Ended),
        State::Asks => return Some(Outcome::Unproven),
        _ => {}
    }
    if !w.press(key) {
        return Some(Outcome::Ended);
    }
    for _ in 0..PROOF_MS / QUICK_MS {
        if w.submitted(text) {
            w.touch(false);
            return Some(if works { Outcome::Handed } else { Outcome::Sent });
        }
        w.wait(QUICK_MS);
    }
    Some(Outcome::Unproven)
}

/// Sends a message as the person's own. The proof is its row in the transcript.
fn message(w: &mut impl World, text: &str, key: &[u8]) -> Outcome {
    if let Err(why) = free(w) {
        return why;
    }
    // From here on something stands there, whatever happens, until there is a proof.
    w.touch(true);
    if !w.press(&paste(text)) {
        return Outcome::Ended;
    }
    w.wait(PASTE_MS);
    // It has begun to ask, or somebody opened a dialog: the terminal comes up, with the text in it.
    match w.state() {
        State::Prompt | State::Failed => {}
        State::Ended => return Outcome::Ended,
        _ => return Outcome::Unproven,
    }
    // Once. A second one moves the mark of a prompt that has come up meanwhile.
    if !w.press(key) {
        return Outcome::Ended;
    }
    for _ in 0..PROOF_MS / LOOK_MS {
        if w.has(text) {
            w.touch(false);
            return Outcome::Sent;
        }
        w.wait(LOOK_MS);
    }
    Outcome::Unproven
}

/// Puts a command where the person sees it and presses Enter.
fn hand(w: &mut impl World, text: &str) -> Outcome {
    if let Err(why) = free(w) {
        return why;
    }
    w.touch(true);
    // "!" counts only when it is typed.
    let rest = match text.strip_prefix('!') {
        Some(rest) => {
            if !w.press(b"!") {
                return Outcome::Ended;
            }
            w.wait(PASTE_MS);
            rest.trim_start()
        }
        None => text,
    };
    if !rest.is_empty() && !w.press(&paste(rest)) {
        return Outcome::Ended;
    }
    Outcome::Stands
}

/// Stops the answer, with one key and never a second: at the prompt two of them open something else.
fn stop(w: &mut impl World, key: &[u8]) -> Outcome {
    match w.state() {
        State::Answers => {}
        State::Asks => return Outcome::Asks,
        State::Ended => return Outcome::Ended,
        // It has just finished by itself.
        _ => return Outcome::Stopped,
    }
    if !w.press(key) {
        return Outcome::Ended;
    }
    for _ in 0..STOP_MS / LOOK_MS {
        w.wait(LOOK_MS);
        match w.state() {
            State::Answers => {}
            State::Asks => return Outcome::Asks,
            State::Ended => return Outcome::Ended,
            _ => {
                // Its last row comes a moment after its end.
                w.wait(400);
                if w.answered() {
                    return Outcome::Stopped;
                }
                w.touch(true);
                return Outcome::Back;
            }
        }
    }
    Outcome::Runs
}

/// The same words, however a terminal passed on their spaces.
fn same(a: &str, b: &str) -> bool {
    a.split_whitespace().eq(b.split_whitespace())
}

/// A session on this computer.
struct Here<'a> {
    ptys: &'a PtyManager,
    tab: &'a str,
    turn: Turn,
    /// Claude's own file about the process.
    file: PathBuf,
    /// The transcript, and how much of it is no news.
    script: Option<(PathBuf, u64)>,
}

impl Here<'_> {
    fn its(&self) -> Option<super::File> {
        std::fs::read_to_string(&self.file).ok().and_then(|t| super::file_of(&t))
    }

    fn script(&mut self) -> Option<(PathBuf, u64)> {
        if self.script.is_none() {
            // Written with the first message: then all of it is new.
            self.script = self.its().and_then(|f| super::find_transcript(&self.file, &f)).map(|p| (p, 0));
        }
        self.script.clone()
    }
}

impl World for Here<'_> {
    fn state(&mut self) -> State {
        self.ptys.look_now(self.tab, false);
        let terminal = self.ptys.doing(self.tab);
        let status = self.its().filter(|f| !f.damaged || terminal.is_none()).and_then(|f| f.status);
        super::state_of(terminal, status.as_deref())
    }

    fn at_prompt(&mut self) -> bool {
        matches!(self.ptys.doing(self.tab), Some(Doing::Rests | Doing::Failed)) || matches!(self.its().and_then(|f| f.status).as_deref(), Some("idle" | "shell"))
    }

    fn touched(&mut self) -> bool {
        use rows::Kind::*;
        if !self.turn.touched() {
            return false;
        }
        // The person pressed Enter there, and after it something was said or run: the box is empty again.
        // The terminal does not tell that for a command that only prints.
        let gone = self.turn.entered().zip(self.script()).is_some_and(|(at, (path, _))| {
            super::read::Reader::open(path).is_ok_and(|(_, news)| news.rows.iter().any(|r| r.at >= at && matches!(r.kind, Person | Command | Shell)))
        });
        if gone {
            self.turn.touch(false);
        }
        self.turn.touched()
    }

    fn touch(&mut self, stands: bool) {
        self.turn.touch(stands);
    }

    fn press(&mut self, keys: &[u8]) -> bool {
        self.ptys.write(self.tab, keys).is_ok()
    }

    fn has(&mut self, text: &str) -> bool {
        let Some((path, from)) = self.script() else { return false };
        let new = super::read::tail(&path, from).unwrap_or_default();
        let is = |l: &[u8]| serde_json::from_slice(l).ok().and_then(|v| rows::line(&v, WHOLE)).is_some_and(|l| l.rows.iter().any(|r| r.kind == rows::Kind::Person && same(&r.text, text)));
        new.split(|b| *b == b'\n').any(is)
    }

    fn box_text(&mut self) -> Option<String> {
        let said = self.ptys.doors().order(self.tab, serde_json::json!({ "do": "read" }), Duration::from_millis(ORDER_MS))?;
        said["text"].as_str().map(String::from)
    }

    fn fill(&mut self, text: &str) -> Fill {
        self.ptys.doors().forget_submitted(self.tab);
        let said = self.ptys.doors().order(self.tab, serde_json::json!({ "do": "fill", "text": text }), Duration::from_millis(ORDER_MS)).unwrap_or_default();
        match (said["isFilled"].as_bool(), said["refusal"].as_str()) {
            (Some(true), _) => Fill::Done,
            (_, Some("dialog")) => Fill::Dialog,
            _ => Fill::Unknown,
        }
    }

    fn submitted(&mut self, text: &str) -> bool {
        self.ptys.doors().submitted(self.tab, |t| same(t, text))
    }

    fn answered(&mut self) -> bool {
        use rows::Kind::*;
        let Some((path, _)) = self.script() else { return false };
        let Ok((_, news)) = super::read::Reader::open(path) else { return true };
        let last = news.rows.iter().rposition(|r| r.kind == Person).map_or(0, |n| n + 1);
        news.rows[last..].iter().any(|r| matches!(r.kind, Claude | Thinking | Tool | Result))
    }

    fn wait(&mut self, ms: u64) {
        std::thread::sleep(Duration::from_millis(ms));
    }
}

/// What the person asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Do<'a> {
    /// `empty`: they have looked, and nothing stands in Claude's box. `later`: not while Claude works.
    Say { text: &'a str, empty: bool, later: bool },
    Stop,
}

/// `file`: Claude's own file about the process in this terminal.
pub fn press(ptys: &PtyManager, tab: &str, file: PathBuf, what: Do) -> Outcome {
    let end = Instant::now() + Duration::from_millis(TURN_MS);
    let turn = loop {
        match ptys.turn(tab) {
            None => return Outcome::Ended,
            Some(Some(turn)) => break turn,
            Some(None) if Instant::now() > end => return Outcome::Busy,
            Some(None) => std::thread::sleep(Duration::from_millis(LOOK_MS)),
        }
    };
    let mut w = Here { ptys, tab, turn, file, script: None };
    let Some(its) = w.its() else { return Outcome::Works };
    let config = w.file.parent().and_then(|p| p.parent()).map(PathBuf::from).unwrap_or_default();
    let keys = keys::of(&config, std::path::Path::new(&its.cwd));
    w.script = super::find_transcript(&w.file, &its).and_then(|p| std::fs::metadata(&p).ok().map(|m| (p, m.len())));
    match what {
        Do::Stop => keys.stop.map_or(Outcome::NoKey, |k| stop(&mut w, &k)),
        Do::Say { text, empty, later } => {
            let text = crate::pty::pasteable(text);
            let text = text.trim();
            if text.is_empty() {
                return Outcome::Stands;
            }
            if empty {
                w.touch(false);
            }
            if !super::map::sends(its.version.as_deref()) {
                return Outcome::Version;
            }
            ptys.guard().wrote(tab, crate::guard::By::Owner, text);
            // Claude would run it, and nothing tells here how that ended.
            if text.starts_with(['/', '!']) {
                return hand(&mut w, text);
            }
            keys.send.map_or(Outcome::NoKey, |k| live(&mut w, text, &k, later).unwrap_or_else(|| message(&mut w, text, &k)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A session that changes at given times, and remembers what was pressed.
    #[derive(Default)]
    struct Play {
        now: u64,
        /// from this moment on
        states: Vec<(u64, State)>,
        /// the row stands there from this moment on
        row: Option<u64>,
        /// the file does not say that it is at its prompt
        unsure: bool,
        touched: bool,
        answered: bool,
        pressed: Vec<(u64, Vec<u8>)>,
        /// the key ends what runs, so much later
        stops: Option<u64>,
        /// the mod is there, and this stands in the box
        boxed: Option<String>,
        fill: Option<Fill>,
        /// the message goes so much after the key
        goes: Option<u64>,
    }

    impl World for Play {
        fn state(&mut self) -> State {
            if let (Some(after), Some((at, _))) = (self.stops, self.pressed.last()) {
                if self.now >= at + after {
                    return State::Prompt;
                }
            }
            self.states.iter().rev().find(|(at, _)| *at <= self.now).map_or(State::Prompt, |s| s.1)
        }
        fn at_prompt(&mut self) -> bool {
            !self.unsure
        }
        fn touched(&mut self) -> bool {
            self.touched
        }
        fn touch(&mut self, stands: bool) {
            self.touched = stands;
        }
        fn press(&mut self, keys: &[u8]) -> bool {
            self.pressed.push((self.now, keys.to_vec()));
            true
        }
        fn has(&mut self, _: &str) -> bool {
            self.row.is_some_and(|at| self.now >= at)
        }
        fn box_text(&mut self) -> Option<String> {
            self.boxed.clone()
        }
        fn fill(&mut self, text: &str) -> Fill {
            let out = self.fill.unwrap_or(Fill::Done);
            self.now += 20;
            if out == Fill::Done {
                self.boxed = Some(text.into());
            }
            out
        }
        fn submitted(&mut self, text: &str) -> bool {
            self.boxed.as_deref() == Some(text) && self.goes.zip(self.pressed.last()).is_some_and(|(after, (at, _))| self.now >= at + after)
        }
        fn answered(&mut self) -> bool {
            self.answered
        }
        fn wait(&mut self, ms: u64) {
            self.now += ms;
        }
    }

    const KEY: &[u8] = b"\x18\r";

    fn keys(p: &Play) -> usize {
        p.pressed.iter().filter(|(_, k)| k == KEY).count()
    }

    #[test]
    fn a_message_is_pasted_and_sent_by_one_key() {
        let mut p = Play { row: Some(300), ..Play::default() };
        assert_eq!(message(&mut p, "one\ntwo", KEY), Outcome::Sent);
        assert_eq!(p.pressed, [(0, b"\x1b[200~one\ntwo\x1b[201~".to_vec()), (150, KEY.to_vec())]);
        assert!(!p.touched);
    }

    #[test]
    fn nothing_is_pressed_where_it_could_do_harm() {
        for (state, want) in [(State::Asks, Outcome::Asks), (State::Answers, Outcome::Works), (State::Starting, Outcome::Works), (State::Ended, Outcome::Ended)] {
            let mut p = Play { states: vec![(0, state)], row: Some(0), ..Play::default() };
            assert_eq!((message(&mut p, "x", KEY), hand(&mut p, "/x"), p.pressed.len(), p.touched), (want, want, 0, false), "{state:?}");
        }
        let mut p = Play { touched: true, ..Play::default() };
        assert_eq!((message(&mut p, "x", KEY), p.pressed.len(), p.touched), (Outcome::Typed, 0, true));
        // Only the terminal says that it rests: not enough.
        let mut p = Play { unsure: true, ..Play::default() };
        assert_eq!((message(&mut p, "x", KEY), p.pressed.len()), (Outcome::Works, 0));
    }

    /// Whenever a question comes up, no key goes after it was seen, and none a second time.
    #[test]
    fn a_question_at_any_moment() {
        for at in (0..=6000).step_by(10) {
            let mut p = Play { states: vec![(at, State::Asks)], ..Play::default() };
            let out = message(&mut p, "x", KEY);
            assert!(p.pressed.iter().all(|(t, _)| *t < at), "at {at}: {:?}", p.pressed);
            assert!(keys(&p) <= 1);
            assert_eq!(out, if at == 0 { Outcome::Asks } else { Outcome::Unproven }, "at {at}");
            assert_eq!(p.touched, at != 0, "it holds others back while nobody knows where the text is");
        }
    }

    #[test]
    fn without_a_proof_nothing_more_goes() {
        let mut p = Play::default();
        assert_eq!((message(&mut p, "x", KEY), keys(&p), p.touched), (Outcome::Unproven, 1, true));
        // and the next one finds it so
        assert_eq!((message(&mut p, "y", KEY), keys(&p)), (Outcome::Typed, 1));
        // the row may take its time
        let mut p = Play { row: Some(4800), ..Play::default() };
        assert_eq!(message(&mut p, "x", KEY), Outcome::Sent);
    }

    fn with_mod() -> Play {
        Play { boxed: Some(String::new()), goes: Some(30), ..Play::default() }
    }

    #[test]
    fn with_the_mod_a_message_goes_also_while_claude_works() {
        for (state, want) in [(State::Prompt, Outcome::Sent), (State::Failed, Outcome::Sent), (State::Answers, Outcome::Handed)] {
            // what was guessed from keys does not count where the box is seen
            let mut p = Play { states: vec![(0, state)], touched: true, ..with_mod() };
            assert_eq!(live(&mut p, "one\ntwo", KEY, false), Some(want));
            assert_eq!((p.pressed, p.touched), (vec![(20, KEY.to_vec())], false));
        }
        for (state, want) in [(State::Asks, Outcome::Asks), (State::Starting, Outcome::Works), (State::Ended, Outcome::Ended)] {
            let mut p = Play { states: vec![(0, state)], ..with_mod() };
            assert_eq!((live(&mut p, "x", KEY, false), p.pressed.len(), p.boxed.as_deref()), (Some(want), 0, Some("")));
        }
        let mut p = Play { states: vec![(0, State::Answers)], ..with_mod() };
        assert_eq!((live(&mut p, "x", KEY, true), p.pressed.len(), p.boxed.as_deref()), (Some(Outcome::Works), 0, Some("")), "it was told to wait");
        // it does not answer: by block, as if it had never been there
        let mut p = Play::default();
        assert_eq!((live(&mut p, "x", KEY, false), p.pressed.len(), p.touched), (None, 0, false));
    }

    #[test]
    fn what_the_person_has_typed_there_is_not_replaced() {
        let mut p = Play { boxed: Some("half a".into()), ..with_mod() };
        assert_eq!((live(&mut p, "x", KEY, false), hand(&mut p, "/x"), p.pressed.len(), p.boxed.as_deref()), (Some(Outcome::Typed), Outcome::Typed, 0, Some("half a")));
        let mut p = Play { touched: true, ..with_mod() };
        assert_eq!(hand(&mut p, "/x"), Outcome::Stands);
    }

    #[test]
    fn with_the_mod_too_no_key_goes_after_a_question() {
        for at in 0..=200 {
            let mut p = Play { states: vec![(0, State::Answers), (at, State::Asks)], ..with_mod() };
            let out = live(&mut p, "x", KEY, false);
            assert!(p.pressed.iter().all(|(t, _)| *t < at) && keys(&p) <= 1, "at {at}");
            assert_eq!(out, Some(if at == 0 { Outcome::Asks } else if at <= 20 { Outcome::Unproven } else { Outcome::Handed }), "at {at}");
        }
        let mut p = Play { fill: Some(Fill::Dialog), ..with_mod() };
        assert_eq!((live(&mut p, "x", KEY, false), p.pressed.len(), p.touched), (Some(Outcome::Asks), 0, false));
        let mut p = Play { fill: Some(Fill::Unknown), ..with_mod() };
        assert_eq!((live(&mut p, "x", KEY, false), p.pressed.len(), p.touched), (Some(Outcome::Unproven), 0, true));
        let mut p = Play { goes: None, ..with_mod() };
        assert_eq!((live(&mut p, "x", KEY, false), keys(&p), p.touched), (Some(Outcome::Unproven), 1, true));
    }

    #[test]
    fn a_command_waits_for_the_persons_enter() {
        let mut p = Play::default();
        assert_eq!(hand(&mut p, "/model opus"), Outcome::Stands);
        assert_eq!((p.pressed, p.touched), (vec![(0, b"\x1b[200~/model opus\x1b[201~".to_vec())], true));
        let mut p = Play::default();
        assert_eq!(hand(&mut p, "! ls -l"), Outcome::Stands);
        assert_eq!(p.pressed, [(0, b"!".to_vec()), (150, b"\x1b[200~ls -l\x1b[201~".to_vec())]);
    }

    #[test]
    fn stop_is_one_key_and_only_while_it_answers() {
        let works = || Play { states: vec![(0, State::Answers)], answered: true, ..Play::default() };
        let mut p = Play { stops: Some(100), ..works() };
        assert_eq!((stop(&mut p, b"\x1b"), p.pressed.len(), p.touched), (Outcome::Stopped, 1, false));
        let mut p = works();
        assert_eq!((stop(&mut p, b"\x1b"), p.pressed.len()), (Outcome::Runs, 1));
        // before its first word: the message stands in the box again
        let mut p = Play { stops: Some(100), answered: false, ..works() };
        assert_eq!((stop(&mut p, b"\x1b"), p.touched), (Outcome::Back, true));
        for (state, want) in [(State::Asks, Outcome::Asks), (State::Prompt, Outcome::Stopped), (State::Failed, Outcome::Stopped), (State::Ended, Outcome::Ended)] {
            let mut p = Play { states: vec![(0, state)], ..Play::default() };
            assert_eq!((stop(&mut p, b"\x1b"), p.pressed.len()), (want, 0), "{state:?}");
        }
    }

    #[test]
    fn the_same_message_after_a_terminal_had_it() {
        assert!(same("a\tb\n c", "a    b\nc") && !same("a b", "a b c") && !same("ab", "a b"));
    }
}
