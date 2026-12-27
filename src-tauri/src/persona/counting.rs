//! What has to be known before a persona may do anything by itself: how often sessions stop with work
//! left, how much of the time away this Mac could work at all, in which mode sessions run, and how often
//! they push. Without a model, on this computer only, and nothing is done because of it.
//!
//! No hook is needed. The transcripts say it already, those of helpers too. What is kept is a few numbers
//! for each day: no text, no command, no name of a session, a project or a branch.
//!
//! Each look counts what lies between the last one and now, so nothing has to be remembered of any
//! session. What happened while it was off is never counted afterwards.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::bounds::COUNTING;
use super::overview::Sources;
use super::{is_on, said, Personas};
use crate::ask::WRITTEN;
use crate::talk::rows;
use crate::{sessions, shelf};

pub const FILE: &str = "counted.json";
const MINUTE: u64 = 60_000;
const DAY: u64 = 24 * 60 * MINUTE;
/// Days that are kept.
const DAYS: usize = 31;
/// Of these the page shows the sum.
const WEEK: usize = 7;
/// After so long a session has stopped, and not only paused between two messages.
const STOOD: u64 = 15 * MINUTE;
/// Claude may write a line a little later than its time.
const SETTLED: u64 = MINUTE;
/// Without a key or the pointer for so long, in seconds, the person is away.
const AWAY: f64 = 20.0 * 60.0;
/// The transcripts are read at every such minute.
const LOOK: u64 = 5;
/// So much of the end of a transcript says how a session stopped.
const TAIL: u64 = 1024 * 1024;
/// And no more than this is read of one at a look. After days without Tether that may be less than all of it.
const MOST: u64 = 16 * 1024 * 1024;

macro_rules! sums {
    ($(#[$doc:meta])* $name:ident { $($(#[$of:meta])* $field:ident),* $(,)? }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
        #[serde(default, rename_all = "camelCase")]
        pub struct $name { $($(#[$of])* pub $field: u64),* }
        impl $name {
            fn add(&mut self, o: &$name) {
                $(self.$field += o.$field;)*
            }
        }
    };
}

sums!(
    /// Messages of the person, by the mode they were sent in.
    Modes { default, accept_edits, plan, auto, bypass, other }
);
sums!(
    /// Sessions that stood still for a quarter of an hour, and at what.
    Stops {
        /// Or at a plan.
        permission,
        question,
        limit,
        /// The last answer broke off.
        broke,
        /// Its own list of tasks has open ones.
        tasks,
        /// Nothing says whether work is left.
        unclear,
    }
);
sums!(
    /// Seconds without the person.
    Away { fine, tight, full, asleep, not_known }
);

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sum {
    pub messages: Modes,
    pub pushes: u64,
    pub stops: Stops,
    pub away: Away,
}

impl Sum {
    fn add(&mut self, o: &Sum) {
        self.messages.add(&o.messages);
        self.pushes += o.pushes;
        self.stops.add(&o.stops);
        self.away.add(&o.away);
    }
}

pub type Days = BTreeMap<String, Sum>;

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Counted {
    /// Up to here it is counted. 0: it begins at the next look.
    until: u64,
    days: Days,
}

/// What the page shows of it.
#[derive(Debug, Default, Serialize)]
pub struct View {
    /// The person has not stopped it. It counts only while the personas are switched on too.
    pub on: bool,
    /// The first day in the sum.
    pub since: Option<String>,
    pub sum: Sum,
}

// ---------------------------------------------------------------- what is a push

/// How often this command line pushes. One that a script does inside is not seen, and one that only
/// tries is none.
fn pushes(command: &str) -> u64 {
    commands(command).iter().map(|words| pushes_of(words)).sum()
}

fn pushes_of(words: &[String]) -> u64 {
    const BEFORE: [&str; 13] = ["then", "do", "else", "if", "while", "!", "{", "time", "sudo", "env", "exec", "command", "timeout"];
    let before = |w: &String| BEFORE.contains(&w.as_str()) || w.starts_with(|c: char| c.is_ascii_digit()) || w.split_once('=').is_some_and(|(k, _)| !k.is_empty() && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'));
    let mut words = words.iter().skip_while(|w| before(w)).map(String::as_str);
    let program = words.next().unwrap_or_default().rsplit(['/', '\\']).next().unwrap_or_default();
    match program.trim_end_matches(".exe") {
        "git" => {
            while let Some(w) = words.next() {
                match w {
                    "-C" | "-c" | "--git-dir" | "--work-tree" | "--namespace" => {
                        words.next();
                    }
                    "push" => return u64::from(!words.any(|w| w == "-n" || w == "--dry-run")),
                    _ if w.starts_with('-') => {}
                    _ => return 0,
                }
            }
            0
        }
        "sh" | "bash" | "zsh" | "dash" => match words.find(|w| w.starts_with('-') && !w.starts_with("--") && w.ends_with('c')).and_then(|_| words.next()) {
            Some(inner) => pushes(inner),
            None => 0,
        },
        _ => 0,
    }
}

/// The commands of a line, each in its words. What stands in quotes or in a text that is handed over is no command.
fn commands(line: &str) -> Vec<Vec<String>> {
    let (mut all, mut words, mut word) = (Vec::new(), Vec::new(), None::<String>);
    let mut texts: Vec<String> = Vec::new();
    let mut c = line.chars().peekable();
    while let Some(ch) = c.next() {
        match ch {
            '\'' => word.get_or_insert_default().extend(c.by_ref().take_while(|x| *x != '\'')),
            '"' => {
                let w = word.get_or_insert_default();
                while let Some(x) = c.next().filter(|x| *x != '"') {
                    if x == '(' && w.ends_with('$') {
                        // A command within the quotes runs as well.
                        let mut deep = 1;
                        let inner: String = c.by_ref().take_while(|x| { deep += i32::from(*x == '(') - i32::from(*x == ')'); deep > 0 }).collect();
                        all.extend(commands(&inner));
                    } else {
                        w.extend(if x == '\\' { c.next() } else { Some(x) });
                    }
                }
            }
            '\\' => match c.next() {
                Some('\n') | None => {}
                // A path of Windows keeps its strokes.
                Some(x) => word.get_or_insert_default().extend(if x.is_alphanumeric() { vec!['\\', x] } else { vec![x] }),
            },
            '#' if word.is_none() => while c.next_if(|x| *x != '\n').is_some() {},
            '<' if c.next_if_eq(&'<').is_some() && c.peek() != Some(&'<') => {
                c.next_if_eq(&'-');
                while c.next_if_eq(&' ').is_some() {}
                let mut end = String::new();
                while let Some(x) = c.next_if(|x| !x.is_whitespace() && !";|&)".contains(*x)) {
                    if !"'\"\\".contains(x) {
                        end.push(x);
                    }
                }
                texts.push(end);
            }
            ' ' | '\t' | '\r' => words.extend(word.take()),
            '\n' | ';' | '|' | '&' | '(' | ')' | '`' => {
                words.extend(word.take());
                all.push(std::mem::take(&mut words));
                let begin = if ch == '\n' { std::mem::take(&mut texts) } else { Vec::new() };
                for end in begin {
                    loop {
                        let text: String = c.by_ref().take_while(|x| *x != '\n').collect();
                        if text.trim() == end || c.peek().is_none() {
                            break;
                        }
                    }
                }
            }
            _ => word.get_or_insert_default().push(ch),
        }
    }
    words.extend(word);
    all.push(words);
    all
}

/// The same for a tool that Claude uses.
fn pushed(tool: &Value) -> u64 {
    match tool["name"].as_str() {
        Some("Bash" | "PowerShell" | "Monitor") => tool["input"]["command"].as_str().map_or(0, pushes),
        // A connector says it in its name.
        Some(name) if name.starts_with("mcp__") => u64::from(name.rsplit("__").next().is_some_and(|n| n.split(['_', '-']).any(|w| w == "push"))),
        _ => 0,
    }
}

// ---------------------------------------------------------------- what a transcript says

/// The end of a transcript from this time on, and some before.
fn end_since(file: &Path, from: u64) -> std::io::Result<Vec<u8>> {
    let len = std::fs::metadata(file)?.len();
    let mut most = 256 * 1024;
    loop {
        let bytes = sessions::tail_from(file, most)?;
        let first = bytes.split(|b| *b == b'\n').filter_map(|l| serde_json::from_slice::<Value>(l).ok()).find_map(|v| time_of(&v));
        if most >= len.min(MOST) || first.is_some_and(|t| t <= from) {
            return Ok(bytes);
        }
        most *= 4;
    }
}

/// The first line may begin in the middle, and the last one may still be written.
fn parsed(bytes: &[u8]) -> Vec<Value> {
    bytes.split(|b| *b == b'\n').filter_map(|l| serde_json::from_slice(l).ok()).collect()
}

fn time_of(v: &Value) -> Option<u64> {
    v["timestamp"].as_str().and_then(sessions::parse_iso_ms)
}

/// Adds the messages and pushes of one transcript that lie after `from` and not after `to`. `seen`: a
/// conversation that was copied stands in two files.
pub fn read(file: &Path, from: u64, to: u64, seen: &mut HashSet<String>, days: &mut Days) -> std::io::Result<()> {
    let bytes = end_since(file, from)?;
    // Most lines are long and say nothing of either, so they are not taken apart.
    let lines = bytes.split(|b| *b == b'\n').filter(|l| std::str::from_utf8(l).is_ok_and(|l| l.contains("push") || l.contains("\"permissionMode\"")));
    for v in lines.filter_map(|l| serde_json::from_slice::<Value>(l).ok()) {
        let Some(at) = time_of(&v).filter(|t| *t > from && *t <= to) else { continue };
        let mut sum = Sum::default();
        if v["type"] == "assistant" {
            for tool in v["message"]["content"].as_array().into_iter().flatten().filter(|b| b["type"] == "tool_use") {
                let n = pushed(tool);
                if n > 0 && seen.insert(tool["id"].to_string()) {
                    sum.pushes += n;
                }
            }
        } else if let Some(mode) = v["permissionMode"].as_str().filter(|_| v["type"] == "user") {
            if rows::line(&v, 64).is_some_and(|l| l.begins) && seen.insert(v["uuid"].to_string()) {
                let m = &mut sum.messages;
                *match mode {
                    "default" => &mut m.default,
                    "acceptEdits" => &mut m.accept_edits,
                    "plan" => &mut m.plan,
                    "auto" => &mut m.auto,
                    "bypassPermissions" => &mut m.bypass,
                    _ => &mut m.other,
                } += 1;
            }
        }
        if sum != Sum::default() {
            days.entry(said::day(at)).or_default().add(&sum);
        }
    }
    Ok(())
}

/// The transcripts of the helpers of a session, which lie beside its own.
pub fn helpers(transcript: &Path) -> Vec<PathBuf> {
    let (mut all, mut folders) = (Vec::new(), vec![(transcript.with_extension("").join("subagents"), 0)]);
    while let Some((folder, deep)) = folders.pop() {
        for e in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = e.path();
            match e.file_type() {
                Ok(t) if t.is_dir() && deep < 4 => folders.push((path, deep + 1)),
                Ok(t) if t.is_file() && path.extension().is_some_and(|e| e == "jsonl") => all.push(path),
                _ => {}
            }
        }
    }
    all
}

fn changed(file: &Path) -> u64 {
    let at = std::fs::metadata(file).and_then(|m| m.modified()).ok();
    at.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64)
}

/// Where the end of a transcript leaves its session.
#[derive(Debug, Default, PartialEq)]
struct End {
    at: u64,
    /// Tools that were asked for and gave nothing back yet.
    pending: Vec<String>,
    /// Tasks on its own list that are not done. At least so many: older ones may stand further up.
    open: usize,
}

fn end_of(lines: &[Value]) -> End {
    let mut at = 0;
    let mut pending: Vec<(&str, &str)> = Vec::new();
    // By the number of the task. A list that is written anew each time has the place as its number.
    let mut open: HashMap<String, bool> = HashMap::new();
    for v in lines.iter().filter(|v| v["isSidechain"] != true && matches!(v["type"].as_str(), Some("user" | "assistant"))) {
        at = time_of(v).unwrap_or(at);
        for b in v["message"]["content"].as_array().into_iter().flatten() {
            let input = &b["input"];
            match (b["type"].as_str(), b["name"].as_str()) {
                (Some("tool_use"), Some(name)) => {
                    pending.push((b["id"].as_str().unwrap_or_default(), name));
                    if name == "TodoWrite" {
                        let list = input["todos"].as_array().into_iter().flatten();
                        open = list.enumerate().map(|(n, t)| (n.to_string(), t["status"] != "completed")).collect();
                    } else if let ("TaskUpdate", Some(id), Some(status)) = (name, input["taskId"].as_str(), input["status"].as_str()) {
                        open.insert(id.into(), !matches!(status, "completed" | "deleted"));
                    }
                }
                (Some("tool_result"), _) => {
                    let id = b["tool_use_id"].as_str().unwrap_or_default();
                    if pending.iter().any(|(of, name)| *of == id && *name == "TaskCreate") {
                        if let Some(id) = v["toolUseResult"]["task"]["id"].as_str() {
                            open.insert(id.into(), true);
                        }
                    }
                    pending.retain(|(of, _)| *of != id);
                }
                _ => {}
            }
        }
    }
    End { at, pending: pending.into_iter().map(|(_, name)| name.into()).collect(), open: open.values().filter(|o| **o).count() }
}

/// What was counted between the two times, from the sessions of this computer.
pub fn look(s: &Sources, from: u64, to: u64) -> Days {
    let (mut days, mut seen) = (Days::new(), HashSet::new());
    for r in s.rows.iter().filter(|r| !r.program && !r.transcript_path.is_empty() && (r.live.is_some() || r.updated_at + DAY > from)) {
        let file = Path::new(&r.transcript_path);
        for f in std::iter::once(file.to_path_buf()).chain(helpers(file)).filter(|f| changed(f) > from) {
            // One that went away meanwhile has nothing to say.
            let _ = read(&f, from, to, &mut seen, &mut days);
        }
        if let Some((at, stop)) = stopped(s, r, from).filter(|(at, _)| *at + STOOD > from && *at + STOOD <= to) {
            days.entry(said::day(at + STOOD)).or_default().stops.add(&stop);
        }
    }
    days
}

/// Since when a session that runs stands still, and at what. One with work in the background is not done.
fn stopped(s: &Sources, r: &crate::types::SessionInfo, from: u64) -> Option<(u64, Stops)> {
    r.live.as_ref()?;
    let doing = s.doing(r);
    // One that stood still before the last look is counted already.
    if !matches!(doing, "asks" | "rests" | "broke off") || changed(Path::new(&r.transcript_path)) + STOOD <= from {
        return None;
    }
    let end = end_of(&parsed(&sessions::tail_from(Path::new(&r.transcript_path), TAIL).ok()?));
    let mut stop = Stops::default();
    *match doing {
        "asks" if end.pending.iter().any(|t| t == "AskUserQuestion") => &mut stop.question,
        "asks" => &mut stop.permission,
        _ if r.limit.is_some() => &mut stop.limit,
        "broke off" => &mut stop.broke,
        // Its answer ended with one.
        _ if s.asks.iter().any(|a| a.tool == WRITTEN && a.session == r.session_id) => &mut stop.question,
        _ if end.open > 0 => &mut stop.tasks,
        _ => &mut stop.unclear,
    } = 1;
    (end.at > 0).then_some((end.at, stop))
}

// ---------------------------------------------------------------- the time away

/// Whether the memory of this computer has room for more work.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Room {
    Fine,
    Tight,
    Full,
}

impl Room {
    /// By the rule of the warning in the window, `danger` in `src/memory/pure.ts`. `level` is the word of the
    /// system, `most` what the largest program has. None: nothing is known.
    pub fn of(total: u64, level: i32, most: u64) -> Option<Room> {
        let part = |of: f64| most as f64 >= total as f64 * of;
        (total > 0).then(|| {
            if level >= 4 || part(0.9) {
                Room::Full
            } else if part(0.6) || (level >= 2 && part(0.3)) {
                Room::Tight
            } else {
                Room::Fine
            }
        })
    }
}

/// What went by since the last look, in milliseconds: by the clock on the wall, and how much of it the
/// computer was awake. `idle`: seconds since the person did something.
fn away(wall: u64, awake: u64, idle: f64, before: bool, room: impl FnOnce() -> Option<Room>) -> Away {
    let mut a = Away::default();
    let asleep = wall.saturating_sub(awake);
    // The two clocks never agree to the last bit. Somebody who set the clock did not sleep for a week.
    if asleep > 5000 && asleep < 7 * DAY && (before || asleep as f64 >= AWAY * 1000.0) {
        a.asleep = asleep / 1000;
    }
    if idle >= AWAY {
        // Longer than two minutes is no look any more, but a computer that stood still.
        let looked = awake.min(2 * MINUTE);
        a.not_known = (awake - looked) / 1000;
        *match room() {
            Some(Room::Fine) => &mut a.fine,
            Some(Room::Tight) => &mut a.tight,
            Some(Room::Full) => &mut a.full,
            None => &mut a.not_known,
        } += looked.div_ceil(1000);
    }
    a
}

/// Goes on as long as Tether does. Only the window has one: a service beside it would count the same again.
pub fn run(all: &Personas, here: impl Fn() -> Option<Sources>, idle: impl Fn() -> f64, room: impl Fn() -> Option<Room>) {
    let (mut wall, mut clock, mut gone) = (shelf::now(), Instant::now(), false);
    let (mut minute, mut kept) = (0, Days::new());
    loop {
        std::thread::sleep(Duration::from_millis(MINUTE));
        let (now, tick) = (shelf::now(), Instant::now());
        let (passed, awake) = (now.saturating_sub(wall), tick.duration_since(clock).as_millis() as u64);
        (wall, clock) = (now, tick);
        let dir = super::dir();
        if !all.counts_now(&dir) {
            (minute, gone) = (0, false);
            kept.clear();
            // Nobody may find later what happened in between.
            let _ = all.count_anew(&dir);
            continue;
        }
        let idle = idle();
        let more = away(passed, awake, idle, gone, &room);
        gone = idle >= AWAY;
        if more != Away::default() {
            kept.entry(said::day(now)).or_default().away.add(&more);
        }
        if minute % LOOK == 0 {
            let more = std::mem::take(&mut kept);
            if let Err(e) = all.count(&dir, now, more, &here) {
                eprintln!("counting: {e}");
            }
        }
        minute += 1;
    }
}

impl Personas {
    /// The person has a persona that is switched on, and has not closed this. Unreadable is a no.
    pub fn counts_now(&self, dir: &Path) -> bool {
        is_on(dir) && self.wants_counting(dir)
    }

    fn wants_counting(&self, dir: &Path) -> bool {
        self.bounds(dir).is_ok_and(|b| !b.is_quiet(COUNTING))
    }

    /// Counts up to a moment ago. `kept` is what was counted beside it since the last time.
    pub fn count(&self, dir: &Path, now: u64, kept: Days, here: impl FnOnce() -> Option<Sources>) -> Result<(), String> {
        let (file, to) = (dir.join(FILE), now.saturating_sub(SETTLED));
        let until = {
            let _held = self.files();
            let mut c: Counted = super::read(&file)?;
            // It begins here. A time that is still to come is of a clock that was wrong.
            if c.until == 0 || c.until > now {
                c.until = now;
                return super::write(&file, &c);
            }
            c.until
        };
        if to <= until {
            return Ok(());
        }
        // Nothing is held while it looks, so the person may have said no or deleted all of it meanwhile.
        let Some(found) = here() else { return Err("the sessions could not be listed".into()) };
        let mut days = look(&found, until.max(now.saturating_sub(7 * DAY)), to);
        for (day, sum) in kept {
            days.entry(day).or_default().add(&sum);
        }
        let _held = self.files();
        let mut c: Counted = super::read(&file)?;
        if c.until != until || !self.counts_now(dir) {
            return Ok(());
        }
        for (day, sum) in days {
            c.days.entry(day).or_default().add(&sum);
        }
        c.until = to;
        while c.days.len() > DAYS {
            c.days.pop_first();
        }
        super::write(&file, &c)
    }

    /// What happens until the next look is not counted.
    pub fn count_anew(&self, dir: &Path) -> Result<(), String> {
        let _held = self.files();
        let file = dir.join(FILE);
        let c: Counted = super::read(&file)?;
        if c.until == 0 { Ok(()) } else { super::write(&file, &Counted { until: 0, ..c }) }
    }

    /// Deletes all that was counted, also from a file that nobody can read any more.
    pub fn uncount(&self, dir: &Path) -> Result<(), String> {
        let _held = self.files();
        match std::fs::remove_file(dir.join(FILE)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{FILE} could not be deleted: {e}")),
            _ => Ok(()),
        }
    }

    /// The sum of the last days on which something was counted.
    pub(super) fn counted(&self, dir: &Path) -> Result<View, String> {
        let c: Counted = super::read(&dir.join(FILE))?;
        let mut view = View { on: self.wants_counting(dir), ..View::default() };
        for (day, sum) in c.days.iter().rev().take(WEEK) {
            view.since = Some(day.clone());
            view.sum.add(sum);
        }
        Ok(view)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machines::tests::temp_dir;
    use crate::persona::bounds;
    use crate::persona::projects::tests::{row, NOW};
    use crate::sessions::iso;
    use crate::types::LiveInfo;
    use serde_json::json;

    fn said_in(mode: &str, at: u64, id: &str) -> Value {
        json!({ "type": "user", "uuid": id, "permissionMode": mode, "timestamp": iso(at), "message": { "role": "user", "content": "Go on" } })
    }

    fn used(name: &str, input: Value, at: u64, id: &str) -> Value {
        json!({ "type": "assistant", "uuid": format!("u{id}"), "timestamp": iso(at), "message": { "role": "assistant", "content": [{ "type": "tool_use", "id": id, "name": name, "input": input }] } })
    }

    fn gave(id: &str, extra: Value, at: u64) -> Value {
        json!({ "type": "user", "uuid": format!("r{id}"), "timestamp": iso(at), "toolUseResult": extra, "message": { "role": "user", "content": [{ "type": "tool_result", "tool_use_id": id, "content": "ok" }] } })
    }

    fn file(at: &Path, lines: &[Value]) {
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, lines.iter().map(|l| l.to_string() + "\n").collect::<String>()).unwrap();
        late(at);
    }

    /// Written after everything that a test looks for, whatever the clock of this computer says.
    fn late(at: &Path) {
        let then = std::time::UNIX_EPOCH + Duration::from_millis(NOW + 100 * DAY);
        std::fs::File::options().write(true).open(at).unwrap().set_modified(then).unwrap();
    }

    /// A session that runs here and does this now.
    fn session(id: &str, at: &Path, status: &str) -> crate::types::SessionInfo {
        let live = LiveInfo { pid: 1, status: status.into(), kind: "interactive".into(), name: None, job_id: None, bridge_session_id: None, status_at: None };
        crate::types::SessionInfo { transcript_path: at.to_string_lossy().into_owned(), live: Some(live), updated_at: NOW, ..row("local", id, "/w/shop") }
    }

    #[test]
    fn only_what_pushes_is_a_push() {
        for (n, line) in [
            (1, "git push"),
            (1, "/usr/bin/git -C ../shop -c a.b=c --no-pager push --force origin main"),
            (2, "npm test && git push; git push --tags"),
            (1, "cd shop\ngit add .\nGIT_SSH_COMMAND='ssh -v' sudo git push 2>&1 | tail -3"),
            (1, "if git diff --quiet; then git push; fi"),
            (1, "timeout 60 git push"),
            (1, "bash -lc 'cd shop && git push'"),
            (2, "echo \"so: $(cd x && git push) (done)\"; echo $(git push)"),
            (1, r"C:\Git\bin\git.exe push"),
            (1, "git commit -F - <<'EOF'\nthen git push\ngit push\nEOF\ngit push"),
            (1, "git \\\n  push"),
            (0, "git stash push"),
            (0, "git push --dry-run"),
            (0, "git push -n origin"),
            (0, "echo git push"),
            (0, "git commit -m 'later\ngit push'"),
            (0, "# git push"),
            (0, "git log --grep push"),
            (0, "grep -rn \"git push\" ."),
            (0, "git help push"),
            (0, "git"),
            (0, ""),
            (0, "cat <<EOF"),
        ] {
            assert_eq!(pushes(line), n, "{line}");
        }
        for (n, name) in [(1, "mcp__github__push_files"), (0, "mcp__push__list"), (0, "Read"), (0, "mcp__github__pushover")] {
            assert_eq!(pushed(&json!({ "name": name, "input": { "command": "git push" } })), n, "{name}");
        }
        // Whatever stands there: it only counts, and never falls over.
        for odd in ["'", "\"", "\\", "<<", "<<'", "a <<-  B\n", "$((1<<2))", "\"\\", "<<<x git push", "é'ü"] {
            pushes(odd);
        }
    }

    #[test]
    fn each_message_and_push_counts_once_and_only_in_its_time() {
        let dir = temp_dir("counting-read");
        let one = dir.join("s.jsonl");
        let push = |at, id| used("Bash", json!({ "command": "git push" }), at, id);
        let mut notice = said_in("auto", NOW - 5000, "n");
        notice["origin"] = json!({ "kind": "task-notification" });
        let mut started = json!({ "type": "call-started", "name": "Bash", "input": { "command": "git push" }, "toolUseId": "b" });
        started["timestamp"] = iso(NOW - 5000).into();
        file(&one, &[said_in("auto", NOW - 90_000, "a"), push(NOW - 80_000, "a"), said_in("plan", NOW - 9000, "b"), started, push(NOW - 8000, "b"), gave("b", json!({}), NOW - 7000), notice, said_in("so new", NOW - 4000, "c"), said_in("auto", NOW + 1, "d")]);
        // A helper, one of a helper's helpers, and the same conversation once more.
        file(&dir.join("s/subagents/agent-1.jsonl"), &[push(NOW - 6000, "h")]);
        file(&dir.join("s/subagents/w/1/agent-2.jsonl"), &[push(NOW - 6000, "i")]);
        std::fs::write(dir.join("s/subagents/agent-1.meta.json"), "{}").unwrap();
        let two = dir.join("t.jsonl");
        std::fs::copy(&one, &two).unwrap();
        late(&two);
        let s = Sources { rows: vec![session("s", &one, "busy"), session("t", &two, "busy")], ..Sources::default() };
        let days = look(&s, NOW - 10_000, NOW);
        let sum = Sum { messages: Modes { plan: 1, other: 1, ..Modes::default() }, pushes: 3, ..Sum::default() };
        assert_eq!(days, Days::from([(said::day(NOW), sum)]));
        // The next look begins where this one ended.
        assert_eq!(look(&s, NOW, NOW + 10).values().map(|s| s.messages.auto).sum::<u64>(), 1);
        // A program asked, and no person.
        let mut s = s;
        s.rows.iter_mut().for_each(|r| r.program = true);
        assert!(look(&s, NOW - 10_000, NOW).is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_long_transcript_is_read_from_its_end_only() {
        let dir = temp_dir("counting-long");
        let at = dir.join("s.jsonl");
        let mut lines: Vec<Value> = (0..200).map(|n| said_in("auto", NOW - 500_000 + n, &format!("o{n}"))).collect();
        let long = "x".repeat(10_000);
        lines.extend((0..200).map(|n| { let mut v = said_in("default", NOW - 1000 + n, &format!("n{n}")); v["message"]["content"] = long.clone().into(); v }));
        file(&at, &lines);
        let mut days = Days::new();
        read(&at, NOW - 2000, NOW, &mut HashSet::new(), &mut days).unwrap();
        assert_eq!(days.values().map(|s| s.messages).collect::<Vec<_>>(), [Modes { default: 200, ..Modes::default() }]);
        assert!(end_since(&at, NOW - 810).unwrap().len() < 300_000, "not all of it");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_stop_counts_once_after_a_quarter_of_an_hour_and_says_at_what() {
        let dir = temp_dir("counting-stops");
        let at = NOW - STOOD - 1000;
        let made = |id: &str, n: &str| [used("TaskCreate", json!({ "subject": "x" }), at - 9, id), gave(id, json!({ "task": { "id": n } }), at - 8)];
        let done = |id: &str, n: &str| used("TaskUpdate", json!({ "taskId": n, "status": "completed" }), at - 7, id);
        let says = json!({ "type": "assistant", "timestamp": iso(at), "message": { "content": [{ "type": "text", "text": "So." }] } });
        let list = |status: &str| used("TodoWrite", json!({ "todos": [{ "content": "x", "status": "completed" }, { "content": "y", "status": status }] }), at - 9, "l");
        let with = |lines: Vec<Value>| lines.into_iter().chain([says.clone()]).collect::<Vec<_>>();
        let stop = |f: fn(&mut Stops)| { let mut s = Stops::default(); f(&mut s); Some(s) };
        let cases: Vec<(&str, Vec<Value>, &str, Option<Stops>)> = vec![
            ("a permission", vec![used("Bash", json!({}), at, "a")], "waiting", stop(|s| s.permission = 1)),
            ("a question", vec![used("AskUserQuestion", json!({}), at, "a")], "waiting", stop(|s| s.question = 1)),
            ("one that is answered, then a permission", vec![used("AskUserQuestion", json!({}), at - 2, "a"), gave("a", json!({}), at - 1), used("Bash", json!({}), at, "b")], "waiting", stop(|s| s.permission = 1)),
            ("open tasks", with([made("a", "1"), made("b", "2")].concat().into_iter().chain([done("c", "1")]).collect()), "idle", stop(|s| s.tasks = 1)),
            ("no open task", with(made("a", "1").into_iter().chain([done("c", "1")]).collect()), "idle", stop(|s| s.unclear = 1)),
            ("an open list", with(vec![list("pending")]), "idle", stop(|s| s.tasks = 1)),
            ("a list that is done", with(vec![list("completed")]), "idle", stop(|s| s.unclear = 1)),
            ("work", vec![says.clone()], "busy", None),
            ("work in the background", vec![says.clone()], "shell", None),
            ("nothing", vec![], "idle", None),
        ];
        for (n, (name, lines, status, is)) in cases.into_iter().enumerate() {
            let path = dir.join(format!("{n}.jsonl"));
            file(&path, &lines);
            let mut s = Sources { rows: vec![session("s", &path, status)], ..Sources::default() };
            let at_look = |s: &Sources, from, to| look(s, from, to).into_values().next().map(|s| s.stops);
            assert_eq!(at_look(&s, NOW - 2000, NOW), is, "{name}");
            // Not before its time, and not again.
            assert_eq!((at_look(&s, NOW - 3000, NOW - 1500), at_look(&s, NOW, NOW + STOOD)), (None, None), "{name}");
            if name == "a list that is done" {
                s.asks = vec![crate::ask::Ask { tool: WRITTEN.into(), session: "s".into(), ..Default::default() }];
                assert_eq!(at_look(&s, NOW - 2000, NOW), stop(|s| s.question = 1), "its answer ends with a question");
                s.rows[0].limit = Some(crate::types::SessionLimit { label: "weekly limit".into(), account_wide: true, resets_at: None, hit_at: at, config_dir: None });
                assert_eq!(at_look(&s, NOW - 2000, NOW), stop(|s| s.limit = 1));
                s.rows[0].live = None;
                assert_eq!(at_look(&s, NOW - 2000, NOW), None, "the person has ended it");
            }
        }
        let path = dir.join("broke.jsonl");
        file(&path, &[says]);
        let mut s = Sources { rows: vec![session("s", &path, "idle")], ..Sources::default() };
        s.doing.insert("s".into(), crate::pty::Doing::Failed);
        assert_eq!(look(&s, NOW - 2000, NOW).into_values().next().map(|s| s.stops), stop(|s| s.broke = 1));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_time_away_is_told_apart() {
        let fine = || Some(Room::Fine);
        let (min, gone) = (MINUTE, AWAY + 1.0);
        assert_eq!(away(min, min, 5.0, false, || panic!("nobody looks while the person is here")), Away::default());
        assert_eq!(away(min + 40, min, gone, true, fine), Away { fine: 60, ..Away::default() });
        assert_eq!(away(min, min, gone, true, || Some(Room::Full)), Away { full: 60, ..Away::default() });
        assert_eq!(away(min, min, gone, true, || None), Away { not_known: 60, ..Away::default() });
        // It slept, and the person woke it.
        assert_eq!(away(61 * min, min, 1.0, true, fine), Away { asleep: 3600, ..Away::default() });
        // The lid was closed for a moment while they were here.
        assert_eq!(away(4 * min, min, 1.0, false, fine), Away::default());
        assert_eq!(away(31 * min, min, 1.0, false, fine), Away { asleep: 1800, ..Away::default() });
        // Where the clock runs on in sleep, nobody knows what went on.
        assert_eq!(away(62 * min, 62 * min, gone, true, fine), Away { fine: 120, not_known: 3600, ..Away::default() });
        assert_eq!(away(400 * DAY, min, 1.0, true, fine), Away::default(), "somebody set the clock");
        for (level, most, is) in [(1, 59, Room::Fine), (2, 29, Room::Fine), (2, 30, Room::Tight), (1, 60, Room::Tight), (1, 90, Room::Full), (4, 1, Room::Full), (0, 1, Room::Fine)] {
            assert_eq!(Room::of(100, level, most), Some(is), "{level} {most}");
        }
        assert_eq!(Room::of(0, 0, 0), None);
    }

    fn on(name: &str) -> (Personas, PathBuf) {
        let dir = temp_dir(name);
        std::fs::write(dir.join("on"), "on").unwrap();
        (Personas::new(), dir)
    }

    fn kept(at: u64) -> Days {
        Days::from([(said::day(at), Sum { pushes: 1, ..Sum::default() })])
    }

    fn sum(all: &Personas, dir: &Path) -> u64 {
        all.counted(dir).unwrap().sum.pushes
    }

    #[test]
    fn a_no_holds_and_nothing_is_counted_afterwards() {
        let (all, dir) = on("counting-no");
        let here = || Some(Sources::default());
        let until = || serde_json::from_slice::<Counted>(&std::fs::read(dir.join(FILE)).unwrap()).unwrap().until;
        // The first look only begins.
        all.count(&dir, NOW, kept(NOW), here).unwrap();
        assert_eq!((sum(&all, &dir), until()), (0, NOW));
        all.count(&dir, NOW + 5 * MINUTE, kept(NOW), here).unwrap();
        assert_eq!((sum(&all, &dir), until()), (1, NOW + 4 * MINUTE));
        // A no while it looks: what it brings is thrown away. The yes after it begins anew.
        all.count(&dir, NOW + 7 * MINUTE, kept(NOW), || { all.quiet(&dir, COUNTING, true).unwrap(); here() }).unwrap();
        assert_eq!((sum(&all, &dir), until(), all.counts_now(&dir)), (1, 0, false));
        assert!(bounds::load(&dir).unwrap().is_quiet(COUNTING), "it is written down");
        all.quiet(&dir, COUNTING, false).unwrap();
        all.count(&dir, NOW + 9 * MINUTE, kept(NOW), || panic!("it only begins")).unwrap();
        assert_eq!((sum(&all, &dir), until()), (1, NOW + 9 * MINUTE));
        // The switch of the personas is one too.
        all.switch(&dir, false).unwrap();
        assert!(!all.counts_now(&dir) && until() == 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn deleted_is_deleted_also_while_it_looks() {
        let (all, dir) = on("counting-delete");
        let here = || Some(Sources::default());
        all.count(&dir, NOW, Days::new(), here).unwrap();
        all.count(&dir, NOW + 5 * MINUTE, kept(NOW), || { all.uncount(&dir).unwrap(); here() }).unwrap();
        assert!(!dir.join(FILE).exists() || sum(&all, &dir) == 0);
        // The sessions cannot be listed: it is tried again, and no time is lost.
        all.count(&dir, NOW, Days::new(), here).unwrap();
        let had = std::fs::read(dir.join(FILE)).unwrap();
        assert!(all.count(&dir, NOW + 5 * MINUTE, Days::new(), || None).is_err());
        assert_eq!(std::fs::read(dir.join(FILE)).unwrap(), had);
        // A damaged file is left alone, and can be deleted.
        std::fs::write(dir.join(FILE), "{").unwrap();
        assert!(all.count(&dir, NOW, kept(NOW), here).is_err() && all.counted(&dir).is_err());
        assert_eq!(std::fs::read(dir.join(FILE)).unwrap(), b"{");
        all.uncount(&dir).unwrap();
        all.uncount(&dir).unwrap();
        assert_eq!(all.counted(&dir).unwrap().since, None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_file_holds_numbers_of_one_month_and_no_word() {
        let (all, dir) = on("counting-file");
        let transcript = dir.join("t/secret-plan.jsonl");
        let here = || Some(Sources { rows: vec![session("secret-session", &transcript, "busy")], ..Sources::default() });
        for day in 0..40 {
            let now = NOW + day * DAY;
            file(&transcript, &[said_in("secret mode", now - 2 * MINUTE, "m"), used("Bash", json!({ "command": "git push origin secret-branch" }), now - 2 * MINUTE, "p")]);
            all.count(&dir, now, Days::new(), here).unwrap();
        }
        let text = std::fs::read_to_string(dir.join(FILE)).unwrap();
        let v: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["days"].as_object().unwrap().len(), DAYS);
        assert!(!text.contains("secret") && !text.contains("git"), "{text}");
        let view = all.counted(&dir).unwrap();
        assert_eq!((view.sum.pushes, view.sum.messages.other), (7, 7), "the page has the last seven days");
        assert_eq!(view.since, Some(said::day(NOW + 33 * DAY)));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
