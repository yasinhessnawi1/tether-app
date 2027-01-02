//! What a session does now. The one place that says it for everybody else.
//!
//! Three facts, never mixed: the turn (`Doing`), what runs beside it, and whether something stands in its
//! box. Working means only that a turn runs. A session whose agents run in the background stands at its
//! prompt, but its terminal and Claude's own file go on saying that it works, for hours if need be. The
//! transcript knows better: a line ends each turn.
//!
//! Who is believed: the terminal, where it says that the session rests or asks; then Claude's own file and
//! the end of the transcript. A damaged file says nothing here: Claude does not write it any more.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use serde_json::Value;

use crate::gate::Paper;
use crate::pty::{Doing, PtyManager};
use crate::status::State;
use crate::talk::rows::{self, Kind};
use crate::talk::{its_file, Its};

const LOOK: Duration = Duration::from_secs(1);
/// Where to look is looked for this often only.
const SEEK: Duration = Duration::from_secs(5);
/// A new session writes its file a moment after its start: so often it is sought at each look.
const SOON: u32 = 15;
/// So much of the end of a transcript is read. A longer line belongs to a turn that runs.
const TAIL: u64 = 128 * 1024;
/// And so much where a turn is over and what the person said is not in there: Claude writes down all that it was
/// told after the first message, in one line of more than 140 KB.
const FAR: u64 = 1024 * 1024;
/// A report this close to the end of a turn is about that end.
const SAME: u64 = 1500;
/// So long the first line of a turn may take to come: hooks of the person run before it.
const BEGINS: u64 = 20_000;
/// The last words stand there, and no line ends the turn: the person may have switched that line off.
const QUIET: u64 = 10_000;
/// So late a full disk may be seen.
const LATE: u64 = 5000;

/// So begins what Claude writes when a hook refuses a prompt, or could not be started and blocks then.
const REFUSED: &str = "UserPromptSubmit operation blocked";

/// What the end of a transcript says. Times are ms since 1970.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct End {
    /// A turn is over since then, and nothing was said after it.
    over: Option<u64>,
    /// The line that ends that turn says that nothing runs beside the prompt: no agent and no workflow.
    alone: bool,
    /// Claude has said its last words then, but no line ends the turn.
    quiet: Option<u64>,
    /// The last time something of the person arrived.
    said: Option<u64>,
    /// A prompt was refused by a hook then, and nothing has arrived since. Claude puts its words back into the box.
    pub(crate) refused: Option<u64>,
}

/// Text that a program left in the person's place, and that begins no turn.
fn printed(text: &str) -> bool {
    ["<local-command-stdout>", "<local-command-stderr>", "<local-command-caveat>", "<bash-stdout>", "<bash-stderr>"].iter().any(|t| text.starts_with(t))
}

pub fn end_of(tail: &[u8]) -> End {
    let mut end = End::default();
    let (mut settled, mut output) = (false, false);
    for (n, line) in tail.rsplit(|b| *b == b'\n').filter(|l| !l.is_empty()).enumerate() {
        let Ok(v) = serde_json::from_slice::<Value>(line) else {
            // The last one may still be written, and the first one is cut.
            if n == 0 { continue } else { break }
        };
        if v["isSidechain"] == true {
            continue;
        }
        let at = v["timestamp"].as_str().and_then(crate::sessions::parse_iso_ms);
        if end.said.is_none() {
            let of_the_person = |r: &rows::Row| matches!(r.kind, Kind::Person | Kind::Command | Kind::Shell);
            end.said = at.filter(|_| rows::line(&v, 64).is_some_and(|l| l.rows.iter().any(of_the_person)));
            if end.refused.is_none() && v["type"] == "system" && v["content"].as_str().is_some_and(|c| c.starts_with(REFUSED)) {
                end.refused = at;
            }
        }
        if !settled {
            let content = &v["message"]["content"];
            let text = content.as_str().or_else(|| content.as_array()?.iter().find_map(|b| b["text"].as_str())).unwrap_or_default().trim_start();
            match (v["type"].as_str(), v["subtype"].as_str()) {
                (Some("system"), Some("turn_duration")) => {
                    let beside = |k: &str| v[k].as_u64().unwrap_or(0) > 0;
                    end.alone = !beside("pendingBackgroundAgentCount") && !beside("pendingWorkflowCount");
                    (end.over, settled) = (at, true);
                }
                (Some("assistant"), _) => {
                    let last = v["isApiErrorMessage"] == true || matches!(v["message"]["stop_reason"].as_str(), Some("end_turn" | "stop_sequence" | "max_tokens" | "refusal"));
                    (end.quiet, settled) = (at.filter(|_| last), true);
                }
                (Some("user"), _) if text.starts_with("[Request interrupted by user") => (end.over, settled) = (at, true),
                (Some("user"), _) if printed(text) => output = true,
                // A command that only printed. One that asks Claude something has no output.
                (Some("user"), _) if output && ["<command-", "<bash-input>"].iter().any(|t| text.starts_with(t)) => output = false,
                (Some("user"), _) => settled = true,
                _ => {}
            }
        }
        if settled && end.said.is_some() {
            break;
        }
    }
    end
}

/// The end of this transcript. Further back only once a turn is over: until the next one that is read once.
fn end_in(script: &Path) -> End {
    let read = |most| crate::sessions::tail_from(script, most).map(|b| end_of(&b)).unwrap_or_default();
    let end = read(TAIL);
    if end.said.is_some() || (end.over.is_none() && end.quiet.is_none()) {
        return end;
    }
    End { said: read(FAR).said, ..end }
}

/// What all of them say.
#[derive(Clone, Debug, Default)]
pub struct Says {
    /// The terminal, and when it has said something last.
    pub own: Option<State>,
    pub own_at: u64,
    /// When the terminal went from rest to work last: a turn has begun then. 0: not since it is looked at.
    pub began: u64,
    /// Claude's own file, and what it waits for.
    pub status: Option<String>,
    pub status_at: u64,
    pub waits_for: Option<String>,
    /// Claude's own file is damaged, so another conversation may run there than the one that was read.
    pub damaged: bool,
    /// From when to when there was no room on the disk of the transcript.
    pub full: Option<(u64, u64)>,
    pub end: End,
}

/// What a session does, and whether something runs beside it. None: not known.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stand {
    pub turn: Option<Doing>,
    pub beside: Option<bool>,
}

/// What runs beside the prompt, for whoever wants to press a key there. "Not known" is never "nothing".
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Beside {
    Nothing,
    /// A command or a watcher, which asks nothing.
    Commands,
    /// An agent or a workflow, which can ask something at any moment.
    Agents,
    #[default]
    Unknown,
}

/// The newest word of Claude's own files.
pub fn wrote(s: &Says) -> u64 {
    [s.end.over, s.end.quiet, s.end.said, Some(s.status_at)].into_iter().flatten().max().unwrap_or(0)
}

/// The disk was full when something last happened there: nothing of that was written, so what stands in the
/// files proves no rest. It is not known then, and a terminal that says it works is believed.
fn blind(s: &Says) -> bool {
    let wrote = wrote(s);
    s.full.is_some_and(|(from, to)| match s.own {
        // Only the files could tell, and they have said nothing since.
        None => to >= wrote,
        Some(_) => s.own_at > wrote + SAME && s.own_at + LATE >= from && s.own_at <= to + LATE,
    })
}

/// The time without room, seen again `now`. One that was over long ago is another one.
fn still_full(had: Option<(u64, u64)>, now: u64) -> (u64, u64) {
    (had.filter(|(_, to)| to + BEGINS >= now).map_or(now, |(from, _)| from), now)
}

fn no_room(transcript: &std::path::Path) -> bool {
    transcript.parent().and_then(crate::disk::room).is_some_and(|r| r.is_none())
}

pub fn stand(s: &Says, now: u64) -> Stand {
    let is = |turn, beside| Stand { turn: Some(turn), beside };
    // After a second turn the terminal says "done", though a command still runs: measured. The file knows it.
    let command = match s.status.as_deref() {
        Some("shell") => Some(true),
        Some("idle") => Some(false),
        // It is missing, damaged or behind, or says a word that nobody knows.
        _ => None,
    };
    match s.own {
        Some(State::Idle) => return is(Doing::Rests, command),
        Some(State::Failed) => return is(Doing::Failed, command),
        Some(State::Asks) => return is(Doing::Asks, None),
        // Working, or something beside it.
        Some(State::Busy) | None => {}
    }
    if blind(s) {
        return Stand::default();
    }
    let over = s.end.over.or(s.end.quiet.filter(|t| now >= t + QUIET)).is_some_and(|t| {
        let changed = s.own_at.max(s.status_at);
        // The end of the turn before says nothing of one that has begun since. The terminal repeats itself at an
        // end, and the file changes only where a turn begins.
        // Later words may be about what runs beside it, when no line follows them. With nothing beside it a turn
        // has begun, however long its transcript stands still: on a full disk Claude goes on without writing.
        s.began <= t && ((s.own_at <= t + SAME && s.status_at <= t) || (!s.damaged && !s.end.alone && now >= changed + BEGINS))
    });
    match (s.own, s.status.as_deref()) {
        (None, Some("waiting")) if matches!(s.waits_for.as_deref(), None | Some("permission prompt" | "input needed")) => is(Doing::Asks, None),
        // A menu is open.
        (_, Some("waiting")) => is(Doing::Works, None),
        // A command or a watcher runs beside the prompt.
        (_, Some("shell")) => is(Doing::Rests, Some(true)),
        (None, Some("idle")) => is(Doing::Rests, Some(false)),
        (None, None) => Stand::default(),
        _ if over => is(Doing::Rests, Some(true)),
        _ => is(Doing::Works, None),
    }
}

/// The one word on it for all that press keys. Only Claude's own whole file can say that no agent runs: "busy" as long
/// as one does, "shell" for commands alone, measured. And only while nothing has happened since it was written.
pub fn beside(s: &Says, now: u64) -> Beside {
    let word = s.own_at * u64::from(s.own == Some(State::Busy));
    let since = [Some(word), Some(s.began), s.end.over, s.end.quiet].into_iter().flatten().max().unwrap_or(0);
    let holds = !s.damaged && !blind(s) && s.status_at > 0 && s.status_at + SAME >= since;
    match (stand(s, now).beside, s.status.as_deref()) {
        (Some(false), Some("idle")) if holds => Beside::Nothing,
        (Some(true), Some("shell")) if holds => Beside::Commands,
        (Some(true), Some("busy")) if !s.damaged => Beside::Agents,
        _ => Beside::Unknown,
    }
}

/// For the list of sessions, also those outside Tether: Claude's own file says "busy" while an agent works in the
/// background, though the session stands at its prompt. When its turn was over; None: a turn runs.
pub fn rests_since(status_at: u64, transcript: &std::path::Path) -> Option<u64> {
    if no_room(transcript) {
        return None;
    }
    let end = end_of(&crate::sessions::tail_from(transcript, TAIL).ok()?);
    let at = end.over.or(end.quiet);
    let says = Says { status: Some("busy".into()), status_at, end, ..Says::default() };
    at.filter(|_| stand(&says, crate::shelf::now()).turn == Some(Doing::Rests))
}

/// Where to look for the session in one terminal, and what was read there.
#[derive(Default)]
pub struct Place {
    /// The program it is about. Another one may take its place in the same terminal.
    pid: Option<u32>,
    file: Option<Its>,
    /// The version of this program and where it runs, once a file has said it.
    knows: Option<(Option<String>, String)>,
    /// The session, and its transcript.
    script: Option<(String, PathBuf)>,
    sought: Option<Instant>,
    /// How often it was sought since the program started.
    times: u32,
    read: Option<(u64, Option<SystemTime>)>,
    end: End,
    full: Option<(u64, u64)>,
}

/// What a look has brought.
#[derive(Default)]
pub struct Seen {
    pub says: Says,
    /// The key that sends what stands in its box, and never answers a question. None: it has none, or this
    /// Claude Code is too old for it.
    pub key: Option<Vec<u8>>,
    pub paper: Paper,
    /// When a turn was over last.
    pub turned: Option<u64>,
}

impl Place {
    #[cfg(test)]
    pub fn at(pid: Option<u32>, file: PathBuf) -> Place {
        Place { pid, file: Some(Its::at(file)), ..Place::default() }
    }

    fn seek(&mut self) -> bool {
        let now = self.times < SOON || self.sought.is_none_or(|t| t.elapsed() >= SEEK);
        if now {
            self.times += 1;
            self.sought = Some(Instant::now());
        }
        now
    }

    /// `keys`: the key is wanted too.
    pub fn look(&mut self, pid: Option<u32>, keys: bool) -> Seen {
        if self.pid != pid {
            *self = Place { pid, ..Place::default() };
        }
        // The session has ended there, and whoever comes next is another one.
        if self.file.as_ref().is_some_and(|f| !f.runs()) {
            *self = Place { pid, ..Place::default() };
        }
        let read = |p: &Path| {
            let text = std::fs::read_to_string(p).map_err(|_| Paper::Gone)?;
            crate::talk::file_of(&text).ok_or(Paper::Damaged)
        };
        // Claude may just be writing it.
        let twice = |p: &Path| read(p).or_else(|_| {
            std::thread::sleep(Duration::from_millis(20));
            read(p)
        });
        let mut its = self.file.as_ref().map(|f| twice(&f.file));
        if !matches!(its, Some(Ok(_))) && (self.seek() || keys) {
            // One that was there and is gone stays one that was there.
            self.file = its_file(self.file.take(), pid);
            its = self.file.as_ref().map(|f| twice(&f.file));
        }
        let paper = match &its {
            None => Paper::Never,
            Some(Err(why)) => *why,
            Some(Ok(f)) if f.damaged => Paper::Damaged,
            Some(Ok(_)) => Paper::Whole,
        };
        if let (Some(file), Some(Ok(its))) = (self.file.clone(), &its) {
            self.knows = Some((its.version.clone(), its.cwd.clone()));
            if self.script.as_ref().is_none_or(|(id, p)| *id != its.session || !p.is_file()) {
                if self.script.as_ref().is_some_and(|(id, _)| *id != its.session) {
                    (self.script, self.sought) = (None, None);
                }
                (self.read, self.end) = (None, End::default());
                // Before the first message there is none.
                if self.seek() {
                    self.script = crate::talk::find_transcript(&file.file, its).map(|p| (its.session.clone(), p));
                }
            }
        }
        if let Some((_, script)) = &self.script {
            let stamp = std::fs::metadata(script).ok().map(|m| (m.len(), m.modified().ok()));
            if stamp.is_some() && stamp != self.read {
                self.end = end_in(script);
                self.read = stamp;
            }
            if no_room(script) {
                self.full = Some(still_full(self.full, crate::shelf::now()));
            }
        }
        // The same program has the same keys, whatever became of its file.
        let key = self.knows.as_ref().filter(|(version, _)| keys && crate::talk::map::sends(version.as_deref())).and_then(|(_, cwd)| {
            let config = self.file.as_ref()?.file.parent()?.parent()?;
            crate::talk::keys::of(config, Path::new(cwd)).send
        });
        let turned = self.end.over.max(self.end.quiet);
        let Some(Ok(its)) = its else { return Seen { key, paper, turned, ..Seen::default() } };
        // One that Claude does not write any more says nothing of now.
        let (status, status_at) = if its.damaged { (None, 0) } else { (its.status, its.status_at) };
        Seen { says: Says { own: None, own_at: 0, began: 0, status, status_at, waits_for: its.waits_for, damaged: its.damaged, full: self.full, end: self.end.clone() }, key, paper, turned }
    }
}

/// The person pressed Enter then, and something of theirs has arrived since: the box is empty again.
pub fn arrived(entered: Option<u64>, end: &End) -> bool {
    entered.zip(end.said).is_some_and(|(e, s)| s >= e)
}

/// Looks at the sessions in the terminals of this computer for as long as Tether runs.
pub fn watch(ptys: PtyManager) {
    let _ = std::thread::Builder::new().name("standing".into()).spawn(move || loop {
        std::thread::sleep(LOOK);
        // None: the terminals are on their way to the next Tether.
        for id in ptys.unclear().unwrap_or_default() {
            ptys.look_now(&id, false);
        }
        ptys.look_for_signs();
        ptys.take_back();
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const T: u64 = 1_767_225_600_000;

    fn at(s: u64) -> String {
        format!("2026-01-01T00:00:{s:02}.000Z")
    }
    fn person(s: u64, text: &str) -> Value {
        json!({ "type": "user", "uuid": format!("p{s}"), "timestamp": at(s), "message": { "role": "user", "content": text } })
    }
    fn claude(s: u64, stop: &str) -> Value {
        json!({ "type": "assistant", "uuid": format!("c{s}"), "timestamp": at(s), "message": { "role": "assistant", "id": "m", "content": [{ "type": "text", "text": "x" }], "stop_reason": stop } })
    }
    fn over(s: u64) -> Value {
        json!({ "type": "system", "subtype": "turn_duration", "timestamp": at(s), "uuid": format!("o{s}"), "durationMs": 5, "pendingBackgroundAgentCount": 2 })
    }
    fn end(all: &[Value]) -> End {
        end_of(all.iter().map(|v| v.to_string() + "\n").collect::<String>().as_bytes())
    }

    #[test]
    fn a_new_session_is_sought_at_each_look_and_later_seldom() {
        let mut place = Place::default();
        assert!((0..SOON).all(|_| place.seek()));
        assert!(!place.seek());
        place.sought = Instant::now().checked_sub(SEEK);
        assert!(place.seek() && !place.seek());
    }

    #[test]
    fn a_line_ends_each_turn() {
        let some = |s: u64| Some(T + s * 1000);
        assert_eq!(end(&[person(1, "go"), claude(2, "end_turn"), over(3), json!({ "type": "mode" })]), End { over: some(3), said: some(1), ..End::default() });
        assert_eq!(end(&[over(3), person(4, "and?")]), End { said: some(4), ..End::default() });
        assert_eq!(end(&[person(1, "go"), claude(2, "tool_use")]).quiet, None);
        assert_eq!(end(&[person(1, "go"), claude(2, "end_turn")]), End { quiet: some(2), said: some(1), ..End::default() });
        assert_eq!(end(&[over(3), person(4, "x"), person(5, "[Request interrupted by user for tool use]")]).over, some(5));
        // what an agent of its own does is no turn of the session
        let mut child = claude(9, "tool_use");
        child["isSidechain"] = json!(true);
        assert_eq!(end(&[person(1, "go"), over(3), child]).over, some(3));
        // its report begins one
        let mut news = person(6, "<task-notification>\n<summary>Done</summary></task-notification>");
        news["origin"] = json!({ "kind": "task-notification" });
        assert_eq!(end(&[person(1, "go"), over(3), news]), End { said: some(1), ..End::default() });
        assert_eq!(end_of(b""), End::default());
        // what runs beside the prompt then
        for (key, n, alone) in [("pendingBackgroundAgentCount", 1, false), ("pendingWorkflowCount", 2, false), ("pendingWorkflowCount", 0, true), ("durationMs", 9, true)] {
            let mut line = over(3);
            line.as_object_mut().unwrap().remove("pendingBackgroundAgentCount");
            line[key] = json!(n);
            assert_eq!(end(&[line]).alone, alone, "{key} {n}");
        }
    }

    #[test]
    fn a_refused_prompt_is_seen_until_something_arrives() {
        let no = |s: u64| json!({ "type": "system", "subtype": "informational", "timestamp": at(s), "content": "UserPromptSubmit operation blocked by hook:\nNot now." });
        let (some, all) = (|s: u64| Some(T + s * 1000), [person(1, "go"), over(3), no(4), json!({ "type": "mode" })]);
        assert_eq!(end(&all), End { over: some(3), said: some(1), refused: some(4), ..End::default() });
        assert_eq!(end(&[&all[..], &[no(5)]].concat()).refused, some(5));
        assert_eq!(end(&[&all[..], &[person(6, "well")]].concat()).refused, None);
        assert_eq!(end(&[no(4)]).refused, some(4), "nothing was ever said there");
    }

    #[test]
    fn a_long_line_after_the_first_message_does_not_hide_it() {
        let file = std::env::temp_dir().join(format!("tether-standing-{}.jsonl", std::process::id()));
        let long = json!({ "type": "attachment", "timestamp": at(2), "attachment": { "type": "prompt_snapshot", "systemPrompt": ["x".repeat(TAIL as usize + 5000)] } });
        let write = |all: &[Value]| std::fs::write(&file, all.iter().map(|v| v.to_string() + "\n").collect::<String>()).unwrap();
        write(&[person(1, "go"), long.clone(), claude(3, "end_turn"), over(4)]);
        let end = end_in(&file);
        assert_eq!((end.said, end.over), (Some(T + 1000), Some(T + 4000)));
        assert!(arrived(Some(T + 900), &end) && !arrived(Some(T + 1100), &end));
        write(&[person(1, "go"), long, claude(3, "tool_use")]);
        assert_eq!(end_in(&file).said, None, "not while it works");
        let _ = std::fs::remove_file(file);
    }

    #[test]
    fn a_command_that_only_prints_begins_no_turn() {
        let ran = person(4, "<command-name>/model</command-name>");
        assert_eq!(end(&[over(3), ran.clone(), person(4, "<local-command-stdout>Set</local-command-stdout>")]).over, Some(T + 3000));
        assert_eq!(end(&[over(3), ran]).over, None, "it may ask Claude something");
    }

    #[test]
    fn a_line_that_is_cut_or_still_written_says_nothing() {
        let all = format!("half\":1}}\n{}\n{{\"type\":\"us", over(3));
        assert_eq!(end_of(all.as_bytes()).over, Some(T + 3000));
        assert_eq!(end_of(b"x\":\"a result longer than all that is read\"}\n"), End::default());
    }

    fn says(own: Option<State>, own_at: u64, status: &str, end: End) -> Says {
        Says { own, own_at, began: 0, status: Some(status.into()).filter(|s: &String| !s.is_empty()), status_at: 0, waits_for: None, damaged: false, full: None, end }
    }

    #[test]
    fn work_beside_the_prompt_is_no_turn() {
        use Doing::*;
        let busy = Some(State::Busy);
        let done = || End { over: Some(T), ..End::default() };
        let is = |s: &Says, later: u64| { let s = stand(s, T + later); (s.turn, s.beside) };
        // agents run: the terminal and the file say "busy" for hours
        assert_eq!(is(&says(busy, T + 13, "busy", done()), 500), (Some(Rests), Some(true)));
        assert_eq!(is(&says(busy, T, "", done()), 50_000_000), (Some(Rests), Some(true)), "a damaged file says nothing");
        assert_eq!(is(&Says { damaged: true, ..says(busy, T + 9000, "", done()) }, 50_000_000), (Some(Works), None), "the turn may run in another conversation");
        assert_eq!(is(&says(None, 0, "busy", done()), 500), (Some(Rests), Some(true)), "Windows, where the terminal says nothing");
        assert_eq!(is(&says(busy, T, "shell", End::default()), 1), (Some(Rests), Some(true)));
        // a turn runs
        assert_eq!(is(&says(busy, T, "busy", End::default()), 90_000_000), (Some(Works), None), "however long");
        assert_eq!(is(&says(None, 0, "busy", End::default()), 0), (Some(Works), None));
        // it has begun, and its first line is not written yet
        assert_eq!(is(&says(busy, T + 9000, "busy", done()), 9500), (Some(Works), None));
        assert_eq!(is(&says(busy, T + 9000, "busy", done()), 9000 + BEGINS), (Some(Rests), Some(true)), "none has come");
        // the disk is full: a turn runs, and nothing of it is written
        let alone = || End { alone: true, ..done() };
        assert_eq!(is(&says(busy, T + 9000, "busy", alone()), 50_000_000), (Some(Works), None));
        assert_eq!(is(&Says { status_at: T + 9000, ..says(None, 0, "busy", alone()) }, 50_000_000), (Some(Works), None));
        assert_eq!(is(&Says { began: T + 9000, ..says(busy, T + 9000, "busy", done()) }, 50_000_000), (Some(Works), None));
        assert_eq!(is(&says(busy, T + 13, "busy", alone()), 500), (Some(Rests), Some(true)), "the terminal repeats itself at the end");
        // it began a moment after the last one was over
        assert_eq!(is(&Says { began: T + 50, ..says(busy, T + 50, "busy", done()) }, 60), (Some(Works), None));
        assert_eq!(is(&Says { status_at: T + 50, ..says(None, 0, "busy", done()) }, 60), (Some(Works), None));
        // no line ends its turns
        let quiet = || End { quiet: Some(T), ..End::default() };
        assert_eq!(is(&says(busy, T, "busy", quiet()), 9000), (Some(Works), None));
        assert_eq!(is(&says(busy, T, "busy", quiet()), 10_000), (Some(Rests), Some(true)));
    }

    #[test]
    fn only_a_whole_and_new_file_says_what_runs_beside_it() {
        use super::Beside::*;
        let busy = Some(State::Busy);
        let over = |t| End { over: Some(t), ..End::default() };
        let is = |s: Says| super::beside(&s, T + 100);
        let file = |own, status: &str| Says { status_at: T, ..says(own, T - 10, status, over(T - 20)) };
        for own in [busy, Some(State::Idle), Some(State::Failed), None] {
            assert_eq!(is(file(own, "shell")), Commands, "{own:?}");
            // While the terminal says that it works, the file is behind.
            assert_eq!(is(file(own, "idle")), if own == busy { Unknown } else { Nothing }, "{own:?}");
            // The terminal rests and the file is busy: one of them is behind.
            assert_eq!(is(Says { status_at: T - 30, ..file(own, "busy") }), if own == busy || own.is_none() { Agents } else { Unknown }, "{own:?}");
            for status in ["", "waiting", "shells", "Shell"] {
                assert_eq!(is(file(own, status)), Unknown, "{own:?}: {status:?}");
            }
            for status in ["", "idle", "shell", "busy"] {
                assert_eq!(is(Says { damaged: true, ..file(own, status) }), Unknown, "{own:?}: damaged {status:?}");
            }
        }
        // what happened after it was written
        assert_eq!(is(Says { own_at: T + SAME + 1, ..file(busy, "shell") }), Unknown, "the terminal has said something of what runs");
        assert_eq!(is(Says { own_at: T + 90_000, ..file(Some(State::Idle), "shell") }), Commands, "it says again that it rests");
        for status in ["idle", "shell"] {
            assert_eq!(is(Says { began: T + SAME + 1, ..file(Some(State::Idle), status) }), Unknown, "a turn has begun");
            assert_eq!(is(Says { end: over(T + SAME + 1), ..file(None, status) }), Unknown, "a turn was over");
            assert_eq!(is(Says { status_at: 0, ..file(None, status) }), Unknown, "it does not say since when");
            assert_eq!(is(Says { full: Some((T - 10, T + 10)), ..file(None, status) }), Unknown, "the disk was full");
        }
    }

    #[test]
    fn a_file_that_was_there_is_told_from_one_that_never_was() {
        let dir = std::env::temp_dir().join(format!("tether-paper-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sessions")).unwrap();
        let file = dir.join("sessions/7.json");
        let whole = json!({ "sessionId": "0b0f6c1e-7a52-4d0e-9a51-3f0a8f0e1c14", "cwd": "/w", "status": "idle", "version": "2.1.358" }).to_string();
        // Nobody has found one for this program.
        assert_eq!(Place::default().look(None, true).paper, Paper::Never);
        let mut place = Place::at(None, file.clone());
        for (text, paper) in [(whole.clone(), Paper::Whole), (format!("{whole}}}"), Paper::Damaged), ("{\"sess".into(), Paper::Damaged), (String::new(), Paper::Damaged), (whole.clone(), Paper::Whole)] {
            std::fs::write(&file, &text).unwrap();
            let seen = place.look(None, true);
            assert_eq!((seen.paper, seen.says.status.is_some()), (paper, paper == Paper::Whole), "{text:?}");
            assert_eq!(seen.key.as_deref(), Some(&b"\x18\r"[..]), "the program is still the same: {text:?}");
        }
        std::fs::remove_file(&file).unwrap();
        assert_eq!((place.look(None, false).paper, place.look(None, true).paper), (Paper::Gone, Paper::Gone));
        // Another program in the same terminal begins anew.
        assert_eq!(place.look(Some(u32::MAX - 7), false).paper, Paper::Never);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn on_a_full_disk_the_files_prove_no_rest() {
        use Doing::*;
        let busy = Some(State::Busy);
        let done = || End { over: Some(T), said: Some(T - 5000), ..End::default() };
        let is = |s: Says, full: (u64, u64), later: u64| stand(&Says { full: Some((T + full.0, T + full.1)), ..s }, T + later);
        let rests = Stand { turn: Some(Rests), beside: Some(true) };
        let hour = 3_600_000;
        // agents run beside the prompt, and the terminal has said again that it works
        assert_eq!(is(says(busy, T + 9000, "busy", done()), (5000, hour), hour), Stand::default(), "a turn may have begun");
        assert_eq!(is(says(busy, T + 9000, "shell", done()), (5000, hour), hour), Stand::default(), "its file stands still too");
        assert_eq!(is(says(busy, T + 9000, "busy", done()), (11_000, hour), hour), Stand::default(), "it was seen a little late");
        // it rested before the disk was full, or said it when there was room again
        assert_eq!(is(says(busy, T + 13, "busy", done()), (5000, hour), hour), rests);
        assert_eq!(is(says(busy, T + 9000, "busy", done()), (60_000, hour), hour), rests);
        assert_eq!(is(says(busy, T + hour, "busy", done()), (5000, 60_000), 2 * hour), rests);
        // written since
        assert_eq!(is(Says { status_at: T + 9000, ..says(busy, T + 9000, "shell", done()) }, (5000, 9500), hour), rests);
        // Windows: only the files could tell
        assert_eq!(is(says(None, 0, "idle", done()), (5000, 9000), hour), Stand::default());
        assert_eq!(is(Says { status_at: T + 10_000, ..says(None, 0, "idle", done()) }, (5000, 9000), hour).turn, Some(Rests));
        assert_eq!((still_full(None, 70_000), still_full(Some((5, 60_000)), 70_000), still_full(Some((5, 9)), 70_000)), ((70_000, 70_000), (5, 70_000), (70_000, 70_000)));
    }

    #[test]
    fn the_list_tells_a_turn_from_work_beside_the_prompt() {
        let file = std::env::temp_dir().join(format!("tether-rests-{}", std::process::id()));
        let put = |all: &[Value]| std::fs::write(&file, all.iter().map(|v| v.to_string() + "\n").collect::<String>()).unwrap();
        put(&[person(1, "go"), over(3)]);
        assert_eq!(rests_since(T + 1000, &file), Some(T + 3000));
        put(&[person(1, "go"), over(3), person(4, "and?")]);
        assert_eq!(rests_since(T + 1000, &file), None);
        std::fs::remove_file(&file).unwrap();
        assert_eq!(rests_since(0, &file), None);
    }

    #[test]
    fn who_rests_or_asks_says_so_itself() {
        use Doing::*;
        for (own, status, turn, beside) in [
            (Some(State::Idle), "busy", Some(Rests), None),
            (Some(State::Idle), "shell", Some(Rests), Some(true)),
            (Some(State::Failed), "busy", Some(Failed), None),
            (Some(State::Idle), "", Some(Rests), None),
            (Some(State::Idle), "idle", Some(Rests), Some(false)),
            (Some(State::Asks), "busy", Some(Asks), None),
            (Some(State::Busy), "idle", Some(Works), None),
            (Some(State::Busy), "waiting", Some(Works), None),
            (None, "idle", Some(Rests), Some(false)),
            (None, "waiting", Some(Asks), None),
            (None, "", None, None),
        ] {
            assert_eq!(stand(&says(own, T, status, End::default()), T), Stand { turn, beside }, "{own:?} {status}");
        }
        let menu = Says { waits_for: Some("dialog open".into()), ..says(None, 0, "waiting", End::default()) };
        assert_eq!(stand(&menu, T).turn, Some(Works), "nothing can be told now, and nobody is asked");
    }

    #[test]
    fn what_was_sent_stands_in_the_box_no_more() {
        let end = End { said: Some(T), ..End::default() };
        assert!(arrived(Some(T), &end) && arrived(Some(T - 5), &end));
        assert!(!arrived(Some(T + 1), &end) && !arrived(None, &end) && !arrived(Some(T), &End::default()));
    }
}
