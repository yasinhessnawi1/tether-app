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
use crate::gate::{No, Step, Way};
use crate::guard::By;
use crate::standing::Beside;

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
/// So long Claude may take to read a picture, and to show another mode.
const PICTURE_MS: u64 = 5000;
const MODE_MS: u64 = 1500;
/// So many lines of a box are taken away.
const CLEARS: usize = 20;
/// What the person can choose. That Claude asks for nothing at all is chosen in the terminal.
const MODES: [&str; 4] = ["default", "acceptEdits", "plan", "auto"];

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
    /// Nothing stands in Claude's box any more.
    Emptied,
    /// Stopped before Claude had said a word: the message stands in Claude's own box again.
    Back,
    /// It still runs after the key.
    Runs,
}

/// Why nothing was pressed.
impl From<No> for Outcome {
    fn from(why: No) -> Outcome {
        match why {
            No::Ended => Outcome::Ended,
            No::Asks => Outcome::Asks,
            No::Works | No::Menu | No::Beside => Outcome::Works,
            No::Rests => Outcome::Stopped,
            No::Typed => Outcome::Typed,
            No::NoKey => Outcome::NoKey,
        }
    }
}

/// The same once our words stand in the box: then only the terminal shows what became of them.
fn stands(why: No) -> Outcome {
    if why == No::Ended { Outcome::Ended } else { Outcome::Unproven }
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
    /// Writes these bytes, if that may be at this moment: see `gate`, which is asked here and nowhere before.
    fn press(&mut self, way: Way, step: Step, keys: &[u8]) -> Result<(), No>;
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
    /// The mod is there and says when a command begins. One from before cannot, and gets no command.
    fn hears(&mut self) -> bool;
    /// This command has begun, by the key of the box.
    fn ran(&mut self, line: &str) -> bool;
    /// What runs beside the prompt, looked at now. A key that a question could take goes by nothing else.
    fn beside(&mut self) -> Beside;
    /// Has the mod put this behind what stands in the box.
    fn add(&mut self, text: &str) -> Fill;
    /// As `submitted`, with so many pictures.
    fn submitted_with(&mut self, pictures: usize, text: &str) -> bool;
    /// The permission mode, from the mod.
    fn mode(&mut self) -> Option<String>;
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

/// The first piece did not go, so nothing of ours stands there.
fn first(w: &mut impl World, why: No) -> Outcome {
    if why != No::Typed {
        w.touch(false);
    }
    why.into()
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
    let out = go(w, Way::Message, key, |w| w.submitted(text));
    Some(if works && out == Outcome::Sent { Outcome::Handed } else { out })
}

/// Our words stand in the box: one key, and the proof that they went.
fn go<W: World>(w: &mut W, way: Way, key: &[u8], mut gone: impl FnMut(&mut W) -> bool) -> Outcome {
    match w.state() {
        State::Ended => return Outcome::Ended,
        State::Asks => return Outcome::Unproven,
        _ => {}
    }
    if let Err(why) = w.press(way, Step::Go, key) {
        return stands(why);
    }
    for _ in 0..PROOF_MS / QUICK_MS {
        if gone(w) {
            w.touch(false);
            return Outcome::Sent;
        }
        w.wait(QUICK_MS);
    }
    Outcome::Unproven
}

/// Runs a command that opens nothing. None: the mod is not there, or one from before, and nothing was done.
/// `now`: Claude runs it also while it works; any other it would hold back, and nothing would prove it.
fn run(w: &mut impl World, line: &str, key: &[u8], now: bool) -> Option<Outcome> {
    if !w.hears() {
        return None;
    }
    match w.state() {
        State::Ended => return Some(Outcome::Ended),
        State::Asks => return Some(Outcome::Asks),
        State::Prompt | State::Failed => {}
        State::Answers if now => {}
        _ => return Some(Outcome::Works),
    }
    if !w.box_text()?.is_empty() {
        w.touch(true);
        return Some(Outcome::Typed);
    }
    w.touch(true);
    match w.fill(line) {
        Fill::Done => {}
        Fill::Dialog => {
            w.touch(false);
            return Some(Outcome::Asks);
        }
        Fill::Unknown => return Some(Outcome::Unproven),
    }
    Some(go(w, Way::Message, key, |w| w.ran(line)))
}

/// Runs a line of the shell: "!" counts only when it is typed. None: it is the person's to send.
fn shell(w: &mut impl World, line: &str, key: &[u8]) -> Option<Outcome> {
    let line = line.trim_start_matches('!').trim();
    if line.is_empty() || w.beside() != Beside::Nothing || !w.hears() {
        return None;
    }
    if let Err(why) = free(w) {
        return Some(why);
    }
    w.touch(true);
    for (n, keys) in [b"!".to_vec(), paste(line)].iter().enumerate() {
        if let Err(why) = w.press(Way::Shell, Step::Put, keys) {
            return Some(if n == 0 { first(w, why) } else { stands(why) });
        }
        w.wait(PASTE_MS);
        match w.state() {
            State::Prompt | State::Failed => {}
            State::Ended => return Some(Outcome::Ended),
            _ => return Some(Outcome::Unproven),
        }
    }
    // Only this line may stand there, or something else would run.
    if !w.box_text().is_some_and(|there| same(there.trim_start_matches('!'), line)) {
        return Some(Outcome::Unproven);
    }
    Some(go(w, Way::Shell, key, |w| w.box_text().is_some_and(|t| t.is_empty())))
}

/// How many pictures stand in this text, and the words beside them.
pub(crate) fn apart(text: &str) -> (usize, String) {
    let (mut n, mut words, mut rest) = (0, String::new(), text);
    while let Some(at) = rest.find("[Image #") {
        let (before, from) = rest.split_at(at);
        words.push_str(before);
        let digits = from[8..].chars().take_while(char::is_ascii_digit).count();
        let end = 8 + digits;
        if digits > 0 && from[end..].starts_with(']') {
            n += 1;
            rest = &from[end + 1..];
        } else {
            words.push_str(&from[..8]);
            rest = &from[8..];
        }
    }
    words.push_str(rest);
    (n, words)
}

/// Sends pictures with a message: each path alone, as if the person had dropped it there, and then the words.
/// Words: why it was not sent, and nothing of it stands there.
fn pictures(w: &mut impl World, files: &[String], text: &str, key: &[u8]) -> Result<Outcome, String> {
    if !w.hears() {
        return Err("Pictures need the live link to this session. Paste it in the terminal.".into());
    }
    if let Err(why) = free(w) {
        return Ok(why);
    }
    w.touch(true);
    for (n, file) in files.iter().enumerate() {
        if let Err(why) = w.press(Way::Message, Step::Put, &paste(file)) {
            // Before the first one nothing stands there.
            return Ok(if n == 0 { first(w, why) } else { stands(why) });
        }
        let mut there = String::new();
        for _ in 0..PICTURE_MS / LOOK_MS {
            w.wait(LOOK_MS);
            match w.state() {
                State::Prompt | State::Failed => {}
                State::Ended => return Ok(Outcome::Ended),
                _ => return Ok(Outcome::Unproven),
            }
            there = w.box_text().unwrap_or_default();
            if apart(&there).0 > n {
                break;
            }
        }
        let (has, words) = apart(&there);
        if has == n + 1 && words.trim().is_empty() {
            continue;
        }
        // Only what is ours goes away again.
        if has == n && same(&words, file) && w.fill("") == Fill::Done && w.box_text().is_some_and(|t| t.is_empty()) {
            w.touch(false);
            return Err("Claude Code did not take this picture.".into());
        }
        return Ok(Outcome::Unproven);
    }
    if !text.is_empty() && w.add(&format!(" {text}")) != Fill::Done {
        return Ok(Outcome::Unproven);
    }
    Ok(go(w, Way::Message, key, |w| w.submitted_with(files.len(), text)))
}

const NO_MODE: &str = "Claude Code does not say which mode it is in now. Look in the terminal.";
const NOT_NOW: &str = "Claude works. The mode can be changed when it has finished.";
const BESIDE: &str = "Something still runs beside this session. The mode can be changed here when that has finished, or in the terminal now.";
const NOT_SURE: &str = "Claude Code does not say whether something still runs beside this session, and the key for the mode could answer a question. Change it in the terminal.";

/// Nobody could be asked anything at this moment.
fn quiet(w: &mut impl World) -> Result<(), String> {
    match w.state() {
        State::Ended => Err("This session has ended.".into()),
        State::Asks => Err("Claude asks something. Answer it first.".into()),
        State::Prompt | State::Failed if w.at_prompt() => match w.beside() {
            Beside::Nothing => Ok(()),
            Beside::Unknown => Err(NOT_SURE.into()),
            _ => Err(BESIDE.into()),
        },
        _ => Err(NOT_NOW.into()),
    }
}

/// Steps to another permission mode with Claude's own key, and says which one it is then. The same key can
/// say yes to a question, so before each step it is looked at once more whether one could be there.
/// Only a mode that was read after the last key is given back. Any other than `want` is for the page to name.
fn mode(w: &mut impl World, key: &[u8], want: &str) -> Result<String, String> {
    if !MODES.contains(&want) {
        return Err("This mode is chosen in the terminal.".into());
    }
    quiet(w)?;
    let there = w.box_text().ok_or("The mode needs the live link to this session. Change it in the terminal.")?;
    if !there.is_empty() {
        w.touch(true);
        return Err("Something stands in Claude's own box. Send it or delete it in the terminal first.".into());
    }
    let first = w.mode().ok_or(NO_MODE)?;
    let mut is = first.clone();
    for _ in 0..8 {
        if is == want || quiet(w).is_err() {
            break;
        }
        w.press(Way::Mode, Step::Go, key).map_err(|why| if why == No::Beside { NOT_SURE } else { why.words() })?;
        let was = is.clone();
        for _ in 0..MODE_MS / LOOK_MS {
            w.wait(LOOK_MS);
            if w.state() == State::Asks {
                break;
            }
            // Without an answer nobody knows where the key has led, and no other one follows it.
            is = w.mode().ok_or(NO_MODE)?;
            if is != was {
                break;
            }
        }
        // A mode can bring a question of its own.
        w.wait(PASTE_MS);
        if w.state() == State::Asks {
            return Err("Claude asks something about the mode. Answer it in the terminal, and look there which mode it is in.".into());
        }
        is = w.mode().ok_or(NO_MODE)?;
        // Nothing moved, or it went once around and there is no such mode here.
        if is == was || is == first {
            break;
        }
    }
    Ok(is)
}

/// Sends a message as the person's own. The proof is its row in the transcript.
fn message(w: &mut impl World, text: &str, key: &[u8]) -> Outcome {
    if let Err(why) = free(w) {
        return why;
    }
    // From here on something stands there, whatever happens, until there is a proof.
    w.touch(true);
    if let Err(why) = w.press(Way::Message, Step::Put, &paste(text)) {
        return first(w, why);
    }
    w.wait(PASTE_MS);
    // It has begun to ask, or somebody opened a dialog: the terminal comes up, with the text in it.
    match w.state() {
        State::Prompt | State::Failed => {}
        State::Ended => return Outcome::Ended,
        _ => return Outcome::Unproven,
    }
    // Once. A second one moves the mark of a prompt that has come up meanwhile.
    if let Err(why) = w.press(Way::Message, Step::Go, key) {
        return stands(why);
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
            if let Err(why) = w.press(Way::Stands, Step::Put, b"!") {
                return first(w, why);
            }
            w.wait(PASTE_MS);
            rest.trim_start()
        }
        None => text,
    };
    if !rest.is_empty() {
        if let Err(why) = w.press(Way::Stands, Step::Put, &paste(rest)) {
            return if rest.len() == text.len() { first(w, why) } else { stands(why) };
        }
    }
    Outcome::Stands
}

/// Stops the answer, with one key and never a second: at the prompt two of them open something else.
/// Empties Claude's box, for the person who has just asked for that.
fn clear(w: &mut impl World) -> Outcome {
    match w.state() {
        State::Ended => return Outcome::Ended,
        State::Asks => return Outcome::Asks,
        State::Answers => return Outcome::Works,
        _ => {}
    }
    // From its end: each time the line before the cursor goes. Without the mod nobody says when it is empty.
    let mut read = None;
    for _ in 0..CLEARS {
        if let Err(why) = w.press(Way::Clear, Step::Go, b"\x05\x15") {
            return why.into();
        }
        w.wait(LOOK_MS);
        read = w.box_text();
        if read.as_deref() == Some("") {
            break;
        }
    }
    if read.is_some_and(|t| !t.is_empty()) {
        return Outcome::Typed;
    }
    w.touch(false);
    Outcome::Emptied
}

fn stop(w: &mut impl World, key: &[u8]) -> Outcome {
    match w.state() {
        State::Answers => {}
        State::Asks => return Outcome::Asks,
        State::Ended => return Outcome::Ended,
        // It has just finished by itself.
        _ => return Outcome::Stopped,
    }
    if let Err(why) = w.press(Way::Stop, Step::Go, key) {
        return why.into();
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

/// Has Claude take what waits in it at once. Only while it works, and with nothing half-written in its box,
/// which would go along. Nothing says that it was heard but what Claude does next.
fn now(w: &mut impl World, key: &[u8]) -> Outcome {
    match w.state() {
        State::Answers => {}
        State::Asks => return Outcome::Asks,
        State::Ended => return Outcome::Ended,
        // It has them already.
        _ => return Outcome::Sent,
    }
    match w.box_text() {
        None => return Outcome::NoKey,
        Some(t) if !t.is_empty() => {
            w.touch(true);
            return Outcome::Typed;
        }
        _ => {}
    }
    match w.state() {
        State::Answers => {}
        State::Asks => return Outcome::Asks,
        _ => return Outcome::Sent,
    }
    match w.press(Way::Now, Step::Go, key) {
        // It has them already.
        Ok(()) | Err(No::Rests) => Outcome::Sent,
        Err(why) => why.into(),
    }
}

/// So long the lines that the person saw may be ago when their digit goes.
const FRESH_MS: u64 = 1000;

/// At its prompt, and nothing runs that could ask at any moment. That is an agent or a workflow: a command or a
/// watcher asks nothing. 0 may go beside those too: no question takes it for an answer, see trial 24.
fn resting(w: &mut impl World, n: u8) -> Result<(), Outcome> {
    match w.state() {
        State::Ended => Err(Outcome::Ended),
        State::Asks => Err(Outcome::Asks),
        State::Prompt | State::Failed if w.at_prompt() && (n == 0 || matches!(w.beside(), Beside::Nothing | Beside::Commands)) => Ok(()),
        _ => Err(Outcome::Works),
    }
}

/// A choice in a note of Claude's screen. The page looks at the screen between two calls: the first, without `fresh`,
/// only asks whether a digit could go now, and `Stands` is yes. None goes without the mod, which alone knows that
/// the box is empty.
fn digit(w: &mut impl World, n: u8, fresh: Option<&dyn Fn() -> bool>) -> Outcome {
    if let Err(why) = resting(w, n) {
        return why;
    }
    match w.box_text() {
        None => return Outcome::NoKey,
        Some(t) if !t.is_empty() => {
            w.touch(true);
            return Outcome::Typed;
        }
        _ => {}
    }
    let Some(fresh) = fresh else { return Outcome::Stands };
    // The answer of the mod took a moment.
    if let Err(why) = resting(w, n) {
        return why;
    }
    if !fresh() {
        return Outcome::Busy;
    }
    w.press(Way::Digit(n), Step::Go, &[b'0' + n]).map_or_else(Outcome::from, |()| Outcome::Sent)
}

/// A held key comes again after a moment, and then at this pace, as on a keyboard that is set to be quick. Claude Code
/// knows by that that it is held.
const FIRST_MS: u64 = 250;
const AGAIN_MS: u64 = 50;
const LONGEST_MS: u64 = 120_000;
/// So long Claude may take to write down the last words.
const WORDS_MS: u64 = 15_000;

/// Holds the key of Claude's own dictation for as long as the person holds theirs. The gate is asked for each time that
/// it comes, and the first no is the end. How often it came, and why it ended if that was not the person.
fn speak(w: &mut impl World, key: &[u8], held: &dyn Fn() -> bool) -> (usize, Option<Outcome>) {
    if let Err(why) = resting(w, 1) {
        return (0, Some(why));
    }
    match w.box_text() {
        None => return (0, Some(Outcome::NoKey)),
        Some(t) if !t.is_empty() => {
            w.touch(true);
            return (0, Some(Outcome::Typed));
        }
        _ => {}
    }
    let (mut n, mut all) = (0, 0);
    while held() && all < LONGEST_MS {
        if n == 0 {
            w.touch(true);
        }
        if let Err(why) = w.press(Way::Voice, if n == 0 { Step::Put } else { Step::Go }, key) {
            return (n, Some(if n == 0 { first(w, why) } else { why.into() }));
        }
        n += 1;
        let pause = if n == 1 { FIRST_MS } else { AGAIN_MS };
        for _ in 0..pause / QUICK_MS {
            if !held() {
                break;
            }
            w.wait(QUICK_MS);
        }
        all += pause;
    }
    (n, None)
}

/// How far Claude is with the words, once the key is let go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Rest {
    Writes,
    Quiet,
    /// Its lines never said that it listens, so they do not say either when it is over.
    Unsure,
    /// Nobody is there to have them.
    Gone,
}

/// Takes the words out of Claude's box once they no longer change. None: they stay there.
fn words(w: &mut impl World, rest: &dyn Fn() -> Rest) -> Option<String> {
    let (mut was, mut same) = (w.box_text()?, 0);
    for _ in 0..WORDS_MS / PASTE_MS {
        w.wait(PASTE_MS);
        let is = w.box_text()?;
        same = if is == was { same + 1 } else { 0 };
        was = is;
        let long = same * PASTE_MS;
        if match rest() {
            Rest::Gone => return None,
            Rest::Quiet => same >= 2,
            Rest::Unsure => long >= if was.trim().is_empty() { 3000 } else { 1200 },
            Rest::Writes => false,
        } {
            break;
        }
    }
    if same < 2 || rest() == Rest::Gone || matches!(w.state(), State::Asks | State::Ended) {
        return None;
    }
    if !was.is_empty() && (w.fill("") != Fill::Done || !w.box_text()?.is_empty()) {
        return None;
    }
    w.touch(false);
    Some(was.trim().into())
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
    /// The key that sends, and what the person says with it.
    says: Option<(Vec<u8>, String)>,
    /// The page is on a paired machine.
    afar: bool,
    /// There is a key that sends, and no question takes it for an answer.
    safe: bool,
}

impl Here<'_> {
    fn order(&self, what: serde_json::Value) -> Option<serde_json::Value> {
        self.ptys.doors().order(self.tab, what, Duration::from_millis(ORDER_MS))
    }

    fn filled(&self, what: serde_json::Value) -> Fill {
        self.ptys.doors().forget_submitted(self.tab);
        let said = self.order(what).unwrap_or_default();
        match (said["isFilled"].as_bool(), said["refusal"].as_str()) {
            (Some(true), _) => Fill::Done,
            (_, Some("dialog")) => Fill::Dialog,
            _ => Fill::Unknown,
        }
    }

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
        // The page may have found the file of a session that has just begun before anybody else looked for it.
        self.ptys.look_now(self.tab, true);
        let terminal = self.ptys.doing(self.tab);
        super::state_of(terminal, self.its().as_ref().and_then(|f| f.now(terminal)))
    }

    fn at_prompt(&mut self) -> bool {
        matches!(self.ptys.doing(self.tab), Some(Doing::Rests | Doing::Failed)) || matches!(self.its().as_ref().and_then(|f| f.now(None)), Some("idle" | "shell"))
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

    fn press(&mut self, way: Way, step: Step, keys: &[u8]) -> Result<(), No> {
        // Nobody here can say who sits at a paired machine, so to the guard that is nobody.
        let by = if self.afar { By::Nobody } else { By::Owner };
        let words = self.says.as_ref().filter(|(key, _)| step == Step::Go && key == keys).map(|(_, words)| (by, words.as_str()));
        self.ptys.press(self.tab, &self.turn, way, step, keys, self.safe, words)
    }

    fn has(&mut self, text: &str) -> bool {
        let Some((path, from)) = self.script() else { return false };
        let new = super::read::tail(&path, from).unwrap_or_default();
        let is = |l: &[u8]| serde_json::from_slice(l).ok().and_then(|v| rows::line(&v, WHOLE)).is_some_and(|l| l.rows.iter().any(|r| r.kind == rows::Kind::Person && same(&r.text, text)));
        new.split(|b| *b == b'\n').any(is)
    }

    fn box_text(&mut self) -> Option<String> {
        let said = self.order(serde_json::json!({ "do": "read" }))?;
        said["text"].as_str().map(String::from)
    }

    fn fill(&mut self, text: &str) -> Fill {
        self.filled(serde_json::json!({ "do": "fill", "text": text }))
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

    fn hears(&mut self) -> bool {
        self.order(serde_json::json!({ "do": "can" })).is_some_and(|said| said["runs"] == true)
    }

    fn ran(&mut self, line: &str) -> bool {
        // Claude names it by its first name, so what comes behind it has to do.
        let words = line.split_once(char::is_whitespace).map_or("", |(_, w)| w);
        self.ptys.doors().ran(self.tab, |_, args| same(args, words))
    }

    fn beside(&mut self) -> Beside {
        self.ptys.gate(self.tab)
    }

    fn add(&mut self, text: &str) -> Fill {
        self.filled(serde_json::json!({ "do": "add", "text": text }))
    }

    fn submitted_with(&mut self, pictures: usize, text: &str) -> bool {
        self.ptys.doors().submitted(self.tab, |t| {
            let (n, words) = apart(t);
            n == pictures && same(&words, text)
        })
    }

    fn mode(&mut self) -> Option<String> {
        let said = self.order(serde_json::json!({ "do": "mode" }))?;
        said["mode"].as_str().map(|m| if m == "manual" { "default" } else { m }.to_string())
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
    /// A line that begins with "/" or "!", to run if that needs no menu. `known`: see `map::command`.
    Run { text: &'a str, empty: bool, known: bool },
    /// `files`: on this machine, see `pictures`.
    Show { text: &'a str, empty: bool, files: &'a [String] },
    Stop,
    /// What was handed over goes at once.
    Now,
    /// What stands in Claude's box goes away.
    Empty,
}

/// `file`: Claude's own file about the process in this terminal.
/// `afar`: the page is on a paired machine.
pub fn press(ptys: &PtyManager, tab: &str, file: PathBuf, what: Do, afar: bool) -> Result<Outcome, String> {
    let (mut w, its, keys) = match begin(ptys, tab, file, afar) {
        Ok(all) => all,
        Err(why) => return Ok(why),
    };
    let (text, empty) = match what {
        Do::Stop => return Ok(keys.stop.map_or(Outcome::NoKey, |k| stop(&mut w, &k))),
        Do::Now => return Ok(keys.now.filter(|_| super::map::sends(its.version.as_deref())).map_or(Outcome::NoKey, |k| now(&mut w, &k))),
        Do::Empty if keys.vim => return Ok(Outcome::NoKey),
        Do::Empty => {
            ptys.put_back(tab);
            let out = clear(&mut w);
            // Where nobody can read the box, the guard goes on knowing what stood there.
            if out == Outcome::Emptied {
                ptys.empties(tab, &w.turn);
            }
            return Ok(out);
        }
        Do::Say { text, empty, .. } | Do::Run { text, empty, .. } | Do::Show { text, empty, .. } => (crate::pty::pasteable(text), empty),
    };
    let text = text.trim();
    if text.is_empty() && !matches!(what, Do::Show { .. }) {
        return Ok(Outcome::Stands);
    }
    if empty {
        w.touch(false);
    }
    if !super::map::sends(its.version.as_deref()) {
        return Ok(Outcome::Version);
    }
    w.says = keys.send.clone().map(|k| (k, text.to_string()));
    if let Do::Show { files, .. } = what {
        return keys.send.map_or(Ok(Outcome::NoKey), |k| pictures(&mut w, files, text, &k));
    }
    if text.starts_with(['/', '!']) {
        // What could open a menu stands there for the person's own Enter, as does what nothing would prove.
        let ran = match what {
            Do::Run { known, .. } => keys.send.and_then(|k| match text.starts_with('!') {
                true => (!keys.vim).then(|| shell(&mut w, text, &k)).flatten(),
                false => super::map::command(text, known).and_then(|now| run(&mut w, text, &k, now)),
            }),
            _ => None,
        };
        return Ok(ran.unwrap_or_else(|| hand(&mut w, text)));
    }
    let later = matches!(what, Do::Say { later: true, .. });
    Ok(keys.send.map_or(Outcome::NoKey, |k| live(&mut w, text, &k, later).unwrap_or_else(|| message(&mut w, text, &k))))
}

#[derive(Debug, Serialize)]
pub struct Digit {
    pub out: Outcome,
    /// When it was asked, for the second call. A clock of this machine that nobody else has to understand.
    pub at: u64,
}

/// See `digit`. `at`: what the first call gave.
pub fn press_digit(ptys: &PtyManager, tab: &str, file: PathBuf, n: u8, at: Option<u64>) -> Result<Digit, String> {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    let now = || START.get_or_init(Instant::now).elapsed().as_millis() as u64;
    if n > 9 {
        return Err("that is no digit".into());
    }
    let asked = now();
    let (mut w, its, keys) = match begin(ptys, tab, file, false) {
        Ok(all) => all,
        Err(out) => return Ok(Digit { out, at: asked }),
    };
    if !super::map::sends(its.version.as_deref()) {
        return Ok(Digit { out: Outcome::Version, at: asked });
    }
    // There a digit can be a command of the box.
    if keys.vim {
        return Ok(Digit { out: Outcome::NoKey, at: asked });
    }
    let fresh = |at: u64| now().checked_sub(at).is_some_and(|age| age <= FRESH_MS);
    let out = match at {
        None => digit(&mut w, n, None),
        Some(at) => digit(&mut w, n, Some(&|| fresh(at))),
    };
    Ok(Digit { out, at: now() })
}

/// What came of speaking.
#[derive(Debug, Serialize)]
pub struct Spoken {
    /// Why it ended, if that was not the person.
    pub why: Option<Outcome>,
    /// None: whatever was said stands in Claude's own box.
    pub text: Option<String>,
    /// Claude has sent it by itself.
    pub sent: bool,
}

pub(super) fn press_voice(ptys: &PtyManager, tab: &str, file: PathBuf, held: &super::voice::Held) -> Result<Spoken, String> {
    let not = |why| Ok(Spoken { why: Some(why), text: Some(String::new()), sent: false });
    let (mut w, its, keys) = match begin(ptys, tab, file, false) {
        Ok(all) => all,
        Err(why) => return not(why),
    };
    if !super::map::sends(its.version.as_deref()) {
        return not(Outcome::Version);
    }
    // Looked at now: it can have been changed since the page asked.
    let Some(key) = keys.talk.clone().filter(|_| super::voice::word(&keys) == "hold") else { return not(Outcome::NoKey) };
    ptys.doors().forget_submitted(tab);
    let (n, why) = speak(&mut w, &key, &|| held.held());
    if n == 0 {
        return Ok(Spoken { why, text: Some(String::new()), sent: false });
    }
    let text = words(&mut w, &|| held.rest());
    let sent = text.as_deref() == Some("") && ptys.doors().submitted(tab, |_| true);
    Ok(Spoken { why, text, sent })
}

/// Turns Claude's own dictation on, held and not tapped, for the person who has just pressed for that.
pub(super) fn voice_on(ptys: &PtyManager, tab: &str, file: PathBuf) -> Outcome {
    let (mut w, its, keys) = match begin(ptys, tab, file, false) {
        Ok(all) => all,
        Err(why) => return why,
    };
    if !super::map::sends(its.version.as_deref()) {
        return Outcome::Version;
    }
    const LINE: &str = "/voice hold";
    w.says = keys.send.clone().map(|k| (k, LINE.to_string()));
    keys.send.and_then(|k| run(&mut w, LINE, &k, false)).unwrap_or(Outcome::NoKey)
}

/// The permission mode after the person has chosen `want`, which can be another one. Words: why nothing was pressed.
pub fn set_mode(ptys: &PtyManager, tab: &str, file: PathBuf, want: &str) -> Result<String, String> {
    let (mut w, its, keys) = begin(ptys, tab, file, false).map_err(|why| if why == Outcome::Ended { "This session has ended." } else { NOT_NOW })?;
    if !super::map::sends(its.version.as_deref()) {
        return Err("Tether cannot do that with this version of Claude Code. Change it in the terminal.".into());
    }
    let key = keys.mode.ok_or("Your key bindings leave Claude Code no key for the mode. Change it in the terminal.")?;
    mode(&mut w, &key, want)
}

/// The one who speaks to this session now, what Claude writes of it, and the person's keys.
fn begin<'a>(ptys: &'a PtyManager, tab: &'a str, file: PathBuf, afar: bool) -> Result<(Here<'a>, super::File, keys::Keys), Outcome> {
    let end = Instant::now() + Duration::from_millis(TURN_MS);
    let turn = loop {
        match ptys.turn(tab) {
            None => return Err(Outcome::Ended),
            Some(Some(turn)) => break turn,
            Some(None) if Instant::now() > end => return Err(Outcome::Busy),
            Some(None) => std::thread::sleep(Duration::from_millis(LOOK_MS)),
        }
    };
    let mut w = Here { ptys, tab, turn, file, script: None, says: None, afar, safe: false };
    let its = w.its().ok_or(Outcome::Works)?;
    let config = w.file.parent().and_then(|p| p.parent()).map(PathBuf::from).unwrap_or_default();
    let keys = keys::of(&config, std::path::Path::new(&its.cwd));
    w.safe = keys.send.is_some() && super::map::sends(its.version.as_deref());
    w.script = super::find_transcript(&w.file, &its).and_then(|p| std::fs::metadata(&p).ok().map(|m| (p, m.len())));
    Ok((w, its, keys))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nothing, unless a test says something else.
    struct Runs(Beside);

    impl Default for Runs {
        fn default() -> Runs {
            Runs(Beside::Nothing)
        }
    }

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
        /// the mod is one from before commands
        old: bool,
        beside: Runs,
        /// the modes the key goes through, and which one is on
        modes: Vec<&'static str>,
        mode: usize,
        /// after so many keys it no longer says the mode
        mute: Option<usize>,
        /// it takes no picture
        blind: bool,
        /// the key empties the box
        empties: bool,
        /// what Claude writes down once the key has come so often
        spoken: &'static str,
        /// a menu is open from this moment on
        menu: Option<u64>,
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
        fn press(&mut self, way: Way, _: Step, keys: &[u8]) -> Result<(), No> {
            if self.menu.is_some_and(|at| self.now >= at) {
                return Err(No::Asks);
            }
            if way == Way::Voice {
                let spaces = self.pressed.len() + 1;
                self.boxed = Some(if spaces < 5 { " ".repeat(spaces) } else { self.spoken.into() });
            }
            self.pressed.push((self.now, keys.to_vec()));
            if keys == LINE {
                self.boxed = self.boxed.take().map(|b| b.rsplit_once('\n').map_or("", |(before, _)| before).to_string());
            }
            if keys == KEY && self.empties {
                self.boxed = Some(String::new());
            }
            if keys == MODE && !self.modes.is_empty() {
                self.mode = (self.mode + 1) % self.modes.len();
            }
            let pasted = std::str::from_utf8(keys).ok().and_then(|k| k.strip_prefix("\x1b[200~")?.strip_suffix("\x1b[201~"));
            if let (Some(text), Some(stands)) = (pasted, &mut self.boxed) {
                let picture = text.ends_with(".png") && !self.blind;
                stands.push_str(if picture { "[Image #7]" } else { text });
            }
            Ok(())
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
        fn hears(&mut self) -> bool {
            self.boxed.is_some() && !self.old
        }
        fn ran(&mut self, line: &str) -> bool {
            self.submitted(line)
        }
        fn beside(&mut self) -> Beside {
            self.beside.0
        }
        fn add(&mut self, text: &str) -> Fill {
            self.boxed.as_mut().unwrap().push_str(text);
            Fill::Done
        }
        fn submitted_with(&mut self, pictures: usize, text: &str) -> bool {
            let there = self.boxed.clone().unwrap();
            let (n, words) = apart(&there);
            n == pictures && same(&words, text) && self.submitted(&there)
        }
        fn mode(&mut self) -> Option<String> {
            let mute = self.mute.is_some_and(|n| self.pressed.len() >= n);
            self.modes.get(self.mode).filter(|_| !mute).map(|m| m.to_string())
        }
        fn wait(&mut self, ms: u64) {
            self.now += ms;
        }
    }

    const KEY: &[u8] = b"\x18\r";
    const MODE: &[u8] = b"\x1b[Z";
    const LINE: &[u8] = b"\x05\x15";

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
    fn the_box_is_emptied_only_at_its_prompt() {
        let mut p = Play { boxed: Some("one\ntwo\nthree".into()), touched: true, ..Play::default() };
        assert_eq!((clear(&mut p), p.pressed.len(), p.touched, p.boxed.as_deref()), (Outcome::Emptied, 3, false, Some("")));
        let mut p = Play { touched: true, ..Play::default() };
        assert_eq!((clear(&mut p), p.pressed.len(), p.touched), (Outcome::Emptied, CLEARS, false), "nobody can read it");
        for (state, want) in [(State::Asks, Outcome::Asks), (State::Answers, Outcome::Works), (State::Ended, Outcome::Ended)] {
            let mut p = Play { states: vec![(0, state)], touched: true, ..Play::default() };
            assert_eq!((clear(&mut p), p.pressed.len(), p.touched), (want, 0, true), "{state:?}");
        }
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

    #[test]
    fn a_digit_goes_only_where_nobody_can_ask() {
        let yes: Option<&dyn Fn() -> bool> = Some(&|| true);
        let rests = || Play { boxed: Some(String::new()), ..Play::default() };
        let mut p = rests();
        assert_eq!((digit(&mut p, 1, None), p.pressed.len()), (Outcome::Stands, 0), "it was only asked");
        assert_eq!((digit(&mut p, 1, yes), p.pressed.clone()), (Outcome::Sent, vec![(0, b"1".to_vec())]));
        let mut p = rests();
        assert_eq!((digit(&mut p, 1, Some(&|| false)), p.pressed.len()), (Outcome::Busy, 0), "the lines are from too long ago");
        for (state, want) in [(State::Asks, Outcome::Asks), (State::Answers, Outcome::Works), (State::Starting, Outcome::Works), (State::Ended, Outcome::Ended)] {
            let mut p = Play { states: vec![(0, state)], ..rests() };
            assert_eq!((digit(&mut p, 1, yes), p.pressed.len()), (want, 0));
        }
        for (mut p, want) in [
            (Play { beside: Runs(Beside::Agents), ..rests() }, Outcome::Works),
            (Play { beside: Runs(Beside::Unknown), ..rests() }, Outcome::Works),
            (Play { beside: Runs(Beside::Commands), boxed: Some("half a".into()), ..rests() }, Outcome::Typed),
            (Play { unsure: true, ..rests() }, Outcome::Works),
            (Play { boxed: Some("half a".into()), ..rests() }, Outcome::Typed),
            (Play { boxed: None, ..rests() }, Outcome::NoKey),
        ] {
            assert_eq!((digit(&mut p, 1, yes), p.pressed.len()), (want, 0));
        }
        // A command asks nothing, and no question takes 0. While Claude itself works not even that goes.
        let mut p = Play { beside: Runs(Beside::Commands), ..rests() };
        assert_eq!(digit(&mut p, 1, yes), Outcome::Sent);
        for beside in [Beside::Agents, Beside::Unknown] {
            let mut p = Play { beside: Runs(beside), ..rests() };
            assert_eq!((digit(&mut p, 0, yes), p.pressed.clone()), (Outcome::Sent, vec![(0, b"0".to_vec())]));
        }
        let mut p = Play { states: vec![(0, State::Answers)], ..rests() };
        assert_eq!((digit(&mut p, 0, yes), p.pressed.len()), (Outcome::Works, 0));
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
    fn a_command_runs_where_it_can_be_proven() {
        let mut p = with_mod();
        assert_eq!((run(&mut p, "/effort high", KEY, true), keys(&p), p.touched), (Some(Outcome::Sent), 1, false));
        // while Claude works only one that runs at once
        let works = || Play { states: vec![(0, State::Answers)], ..with_mod() };
        assert_eq!(run(&mut works(), "/effort high", KEY, true), Some(Outcome::Sent));
        let mut p = works();
        assert_eq!((run(&mut p, "/compact", KEY, false), p.pressed.len(), p.boxed.as_deref()), (Some(Outcome::Works), 0, Some("")));
        // no mod, or one from before: nothing was done, and it is the person's to send
        for mut p in [Play::default(), Play { old: true, ..with_mod() }] {
            assert_eq!((run(&mut p, "/compact", KEY, false), shell(&mut p, "!ls", KEY), p.pressed.len(), p.touched), (None, None, 0, false));
        }
        let mut p = Play { boxed: Some("half a".into()), ..with_mod() };
        assert_eq!((run(&mut p, "/compact", KEY, false), p.pressed.len(), p.boxed.as_deref()), (Some(Outcome::Typed), 0, Some("half a")));
        let mut p = Play { goes: None, ..with_mod() };
        assert_eq!((run(&mut p, "/compact", KEY, false), keys(&p), p.touched), (Some(Outcome::Unproven), 1, true));
    }

    #[test]
    fn a_line_of_the_shell_is_typed_and_sent_once() {
        let with_mod = || Play { empties: true, ..with_mod() };
        let mut p = with_mod();
        assert_eq!(shell(&mut p, "! ls -l", KEY), Some(Outcome::Sent));
        assert_eq!(p.pressed.iter().map(|(_, k)| k.clone()).collect::<Vec<_>>(), [b"!".to_vec(), paste("ls -l"), KEY.to_vec()]);
        // with an agent beside it, or nothing behind it, it is the person's
        for beside in [Beside::Commands, Beside::Agents, Beside::Unknown] {
            let mut p = Play { beside: Runs(beside), ..with_mod() };
            assert_eq!((shell(&mut p, "!ls", KEY), p.pressed.len()), (None, 0));
            // Words go there all the same.
            let mut p = Play { goes: Some(20), beside: Runs(beside), boxed: Some(String::new()), ..Play::default() };
            assert_eq!(live(&mut p, "x", KEY, false), Some(Outcome::Sent), "{beside:?}");
        }
        assert_eq!(shell(&mut with_mod(), "!", KEY), None);
        for at in 0..=400 {
            let mut p = Play { states: vec![(at, State::Asks)], ..with_mod() };
            shell(&mut p, "!ls", KEY);
            assert!(p.pressed.iter().all(|(t, _)| *t < at) && keys(&p) <= 1, "at {at}: {:?}", p.pressed);
        }
    }

    #[test]
    fn pictures_go_before_the_words() {
        let files = ["/t/1.png".to_string(), "/t/2.png".to_string()];
        let mut p = with_mod();
        assert_eq!(pictures(&mut p, &files, "what is this", KEY), Ok(Outcome::Sent));
        assert_eq!((p.boxed.as_deref(), keys(&p), p.touched), (Some("[Image #7][Image #7] what is this"), 1, false));
        assert_eq!(pictures(&mut with_mod(), &files[..1], "", KEY), Ok(Outcome::Sent));
        // one that Claude does not take leaves nothing behind
        let mut p = Play { blind: true, ..with_mod() };
        assert!(pictures(&mut p, &files, "x", KEY).is_err());
        assert_eq!((p.boxed.as_deref(), keys(&p), p.touched), (Some(""), 0, false));
        assert!(pictures(&mut Play { old: true, ..with_mod() }, &files, "x", KEY).is_err());
        let mut p = Play { states: vec![(0, State::Answers)], ..with_mod() };
        assert_eq!((pictures(&mut p, &files, "x", KEY), p.pressed.len()), (Ok(Outcome::Works), 0));
        for at in 0..=400 {
            let mut p = Play { states: vec![(at, State::Asks)], ..with_mod() };
            let _ = pictures(&mut p, &files, "x", KEY);
            assert!(p.pressed.iter().all(|(t, _)| *t < at) && keys(&p) <= 1, "at {at}: {:?}", p.pressed);
        }
    }

    #[test]
    fn pictures_and_words_are_told_apart() {
        assert_eq!(apart("[Image #3] what [Image #12]"), (2, " what ".into()));
        assert_eq!(apart("an [Image #] and [Image #x]"), (0, "an [Image #] and [Image #x]".into()));
    }

    fn steps(p: &Play) -> usize {
        p.pressed.iter().filter(|(_, k)| k == MODE).count()
    }

    #[test]
    fn a_mode_is_reached_by_steps_and_never_past_a_question() {
        let at = |mode| Play { modes: vec!["default", "acceptEdits", "plan"], mode, ..with_mod() };
        let mut p = at(0);
        assert_eq!((mode(&mut p, MODE, "plan"), steps(&p)), (Ok("plan".into()), 2));
        let mut p = at(2);
        assert_eq!((mode(&mut p, MODE, "plan"), steps(&p)), (Ok("plan".into()), 0));
        // not one of this session: once around
        let mut p = at(1);
        assert_eq!((mode(&mut p, MODE, "auto"), steps(&p)), (Ok("acceptEdits".into()), 3));
        // the key does something else here
        let mut p = Play { modes: vec!["default"], ..with_mod() };
        assert_eq!((mode(&mut p, MODE, "plan"), steps(&p)), (Ok("default".into()), 1));
        for (mut p, want) in [
            (Play { beside: Runs(Beside::Commands), ..at(0) }, "plan"),
            (Play { beside: Runs(Beside::Agents), ..at(0) }, "plan"),
            (Play { beside: Runs(Beside::Unknown), ..at(0) }, "plan"),
            (Play { states: vec![(0, State::Answers)], ..at(0) }, "plan"),
            (Play { states: vec![(0, State::Asks)], ..at(0) }, "plan"),
            (Play { unsure: true, ..at(0) }, "plan"),
            (Play { boxed: Some("half a".into()), ..at(0) }, "plan"),
            (Play { boxed: None, ..at(0) }, "plan"),
            (at(0), "bypassPermissions"),
            (at(0), "dontAsk"),
        ] {
            assert!(mode(&mut p, MODE, want).is_err());
            assert_eq!(p.pressed.len(), 0);
        }
        // no answer after the first key, or the second: no mode is named, and no other key follows
        for n in [1, 2] {
            let mut p = Play { mute: Some(n), ..at(0) };
            assert_eq!((mode(&mut p, MODE, "plan"), steps(&p)), (Err(NO_MODE.into()), n));
        }
        assert_eq!(mode(&mut Play { mute: Some(0), ..at(0) }, MODE, "plan"), Err(NO_MODE.into()));
        // a mode that nobody here knows, and one with more rights: it goes on
        let odd = |mode| Play { modes: vec!["default", "of tomorrow", "bypassPermissions", "plan"], mode, ..with_mod() };
        let mut p = odd(0);
        assert_eq!((mode(&mut p, MODE, "plan"), steps(&p)), (Ok("plan".into()), 3));
        // it begins to work there: the one it is in is named, and not the one before
        let mut p = Play { states: vec![(150, State::Answers)], ..odd(0) };
        assert_eq!((mode(&mut p, MODE, "plan"), steps(&p)), (Ok("of tomorrow".into()), 1));
        for t in 0..=1000 {
            let mut p = Play { states: vec![(t, State::Asks)], ..at(0) };
            let out = mode(&mut p, MODE, "plan");
            // With the question there it is never said that all went well.
            assert!(out.is_err() || p.now < t, "at {t}: {out:?} at {}", p.now);
            assert!(p.pressed.iter().all(|(when, _)| *when < t), "at {t}: {:?}", p.pressed);
        }
    }

    #[test]
    fn a_held_key_ends_with_the_person_and_before_a_dialog() {
        let speaks = || Play { spoken: "water the beds ", ..with_mod() };
        // Held for a second: at once, after 250 ms, and then every 50.
        let until = |p: &mut Play, end: u64| {
            let clock = std::rc::Rc::new(std::cell::Cell::new(0));
            let c = clock.clone();
            // The play's own time cannot be read from outside: each question is one look of 10 ms.
            let out = speak(p, b" ", &move || { c.set(c.get() + 1); c.get() * QUICK_MS <= end });
            (out, clock.get())
        };
        let mut p = speaks();
        assert_eq!(until(&mut p, 1000).0.1, None);
        let at: Vec<u64> = p.pressed.iter().map(|(t, _)| *t).collect();
        assert_eq!((&at[..3], p.pressed.iter().all(|(_, k)| k == b" ")), (&[0, 250, 300][..], true));
        assert!(at.len() > 8 && at.last() < Some(&1000), "{at:?}");
        assert!(p.touched, "something stands there");
        assert_eq!((words(&mut p, &|| Rest::Quiet).as_deref(), p.boxed.as_deref(), p.touched), (Some("water the beds"), Some(""), false));
        // Nobody holds it any more by the time it could begin.
        let mut p = speaks();
        assert_eq!((speak(&mut p, b" ", &|| false), p.pressed.len(), p.touched), ((0, None), 0, false));
        // Not for ever.
        let mut p = speaks();
        assert_eq!(speak(&mut p, b" ", &|| true).1, None);
        assert!(p.now <= LONGEST_MS + FIRST_MS, "{}", p.now);
        // A dialog comes up: not one key after it.
        for at in (0..=1500).step_by(10) {
            let mut p = Play { menu: Some(at), ..speaks() };
            let (n, why) = speak(&mut p, b" ", &|| true);
            assert_eq!((why, n, p.touched), (Some(Outcome::Asks), p.pressed.len(), n > 0));
            assert!(p.pressed.iter().all(|(t, _)| *t < at), "at {at}: {:?}", p.pressed);
        }
        for (mut p, want) in [
            (Play { states: vec![(0, State::Answers)], ..speaks() }, Outcome::Works),
            (Play { states: vec![(0, State::Asks)], ..speaks() }, Outcome::Asks),
            (Play { beside: Runs(Beside::Agents), ..speaks() }, Outcome::Works),
            (Play { beside: Runs(Beside::Unknown), ..speaks() }, Outcome::Works),
            (Play { boxed: Some("half a".into()), ..speaks() }, Outcome::Typed),
            (Play { boxed: None, ..speaks() }, Outcome::NoKey),
        ] {
            assert_eq!((speak(&mut p, b" ", &|| true), p.pressed.len()), ((0, Some(want)), 0));
        }
    }

    #[test]
    fn words_that_nobody_can_have_stay_where_they_are() {
        let said = || Play { touched: true, boxed: Some("water".into()), ..with_mod() };
        for (mut p, rest) in [
            (said(), Rest::Gone),
            (Play { states: vec![(0, State::Asks)], ..said() }, Rest::Quiet),
            (Play { fill: Some(Fill::Dialog), ..said() }, Rest::Quiet),
        ] {
            assert_eq!((words(&mut p, &|| rest), p.boxed.as_deref(), p.touched), (None, Some("water"), true));
        }
        // The next page must not wait for it.
        let mut p = said();
        words(&mut p, &|| Rest::Gone);
        assert!(p.now <= PASTE_MS, "{}", p.now);
        // With lines that say nothing of it, the box alone tells, and a moment more is waited. To empty it takes 20 ms.
        let mut p = said();
        assert_eq!((words(&mut p, &|| Rest::Unsure).as_deref(), p.now), (Some("water"), 1200 + 20));
        let mut p = Play { boxed: Some("   ".into()), ..said() };
        assert_eq!((words(&mut p, &|| Rest::Unsure).as_deref(), p.now, p.boxed.as_deref()), (Some(""), 3000 + 20, Some("")));
        let mut p = said();
        assert_eq!(words(&mut p, &|| Rest::Writes).as_deref(), Some("water"), "nobody says that it is over, but nothing changes any more");
        assert!(p.now >= WORDS_MS);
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
    fn now_is_one_key_while_it_works() {
        let mut p = Play { states: vec![(0, State::Answers)], ..with_mod() };
        assert_eq!((now(&mut p, b"\x18\x13"), p.pressed.len()), (Outcome::Sent, 1));
        for (mut p, want) in [
            (Play { states: vec![(0, State::Asks)], ..with_mod() }, Outcome::Asks),
            (with_mod(), Outcome::Sent),
            (Play { states: vec![(0, State::Answers)], boxed: Some("half a".into()), ..with_mod() }, Outcome::Typed),
            (Play { states: vec![(0, State::Answers)], ..Play::default() }, Outcome::NoKey),
        ] {
            assert_eq!((now(&mut p, b"\x18\x13"), p.pressed.len()), (want, 0));
        }
    }

    #[test]
    fn the_same_message_after_a_terminal_had_it() {
        assert!(same("a\tb\n c", "a    b\nc") && !same("a b", "a b c") && !same("ab", "a b"));
    }
}
