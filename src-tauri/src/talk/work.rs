//! What runs beside a session: agents, commands, watchers and workflows, what they have given so far, and the
//! person's own word to one of them.
//!
//! The transcript names each when it starts and most when they end. It says nothing of one that was stopped by
//! hand, so Claude's own list at the end of each turn (`hears`) has the last word on what still runs. Files are
//! only read. An agent is written to, and one thing is stopped, through the mod and by its id.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::rows::{self, Kind};
use super::{lock, read};
use crate::sessions::parse_iso_ms;

/// So much of the end of a long transcript is looked through.
const FARTHEST: u64 = 64 * 1024 * 1024;
const STEP: u64 = 8 * 1024 * 1024;
/// A line without an end that is longer than this is left out.
const NO_LINE: u64 = 64 * 1024 * 1024;
/// A result comes soon after its call; this many calls are looked at.
const CALLS: usize = 64;
const NAME: usize = 120;
/// The end of what a command has printed.
const OUTPUT: u64 = 32 * 1024;
/// The end of an agent's conversation, and the most of one text in it.
const TALK: u64 = 1024 * 1024;
/// Looked at often: the end of it for the last step, and the journal of a workflow.
const LAST: u64 = 64 * 1024;
const JOURNAL: u64 = 8 * 1024 * 1024;
const TEXT: usize = 8 * 1024;
const ROWS: usize = 200;
/// What a watcher has said, and the most of one of its words.
const EVENTS: usize = 100;
const EVENT: usize = 2000;
const SHOWN: usize = 50;
/// The longest message to an agent.
const MESSAGE: usize = 20_000;
const WITHIN: Duration = Duration::from_secs(10);
/// How long the panel waits for the mod's own list.
const SOON: Duration = Duration::from_secs(3);

const ASKS: &str = "Claude asks something in this session. Answer that first.";
const OVER: &str = "This does not run any more.";
const GONE: &str = "This is not among what runs in this session.";

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum What {
    Command,
    Watcher,
    Agent,
    Workflow,
    Other,
}

/// It becomes a part of a path.
fn is_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn short(text: &str, most: usize) -> String {
    let line = rows::plain(text).split_whitespace().collect::<Vec<_>>().join(" ");
    line.chars().take(most).collect()
}

// ---------------------------------------------------------------- what Claude says at the end of a turn

/// One entry of Claude's own list. Its command is not kept.
#[derive(Clone, Debug, PartialEq)]
struct Named {
    id: String,
    what: What,
    name: String,
}

/// None: this Claude Code does not say it, or in a way that nobody here knows. An empty list says that nothing runs.
fn told(said: &Value) -> Option<Vec<Named>> {
    let all: Value = match said {
        Value::String(s) => serde_json::from_str(s).ok()?,
        v => v.clone(),
    };
    all.as_array()?
        .iter()
        .filter(|t| !matches!(t["status"].as_str(), Some("completed" | "failed" | "killed")))
        .map(|t| {
            let id = t["id"].as_str().filter(|id| is_id(id))?.to_string();
            let what = match t["type"].as_str()? {
                "shell" => What::Command,
                "monitor" => What::Watcher,
                "subagent" => What::Agent,
                "workflow" => What::Workflow,
                _ => What::Other,
            };
            let name = t["name"].as_str().or(t["description"].as_str()).unwrap_or_default();
            // Without a description Claude puts the command there.
            let name = if t["command"].as_str().is_some_and(|c| c.contains(name)) { "" } else { name };
            Some(Named { id, what, name: short(name, NAME) })
        })
        .collect()
}

#[derive(Default)]
struct Beside {
    /// Claude's last list, and when it came.
    list: Option<(u64, Vec<Named>)>,
    /// What Tether has stopped, as Claude has confirmed, and when.
    stopped: Vec<(String, u64)>,
}

/// By terminal.
#[derive(Default)]
pub struct Works(Mutex<HashMap<String, Beside>>);

impl Works {
    /// The end of a turn. `there`: this terminal is still there.
    pub(crate) fn turn_over(&self, tab: &str, said: &Value, now: u64, there: impl Fn(&str) -> bool) {
        let Some(list) = told(said) else { return };
        let mut all = lock(&self.0);
        all.retain(|t, _| t == tab || there(t));
        let its = all.entry(tab.into()).or_default();
        its.stopped.retain(|(_, at)| *at + 60_000 > now);
        its.list = Some((now, list));
    }

    /// The names in Claude's last list. None: it has not said one.
    pub fn named(&self, tab: &str) -> Option<Vec<String>> {
        self.of(tab).list.map(|(_, all)| all.into_iter().map(|n| n.name).collect())
    }

    fn stopped(&self, tab: &str, id: &str, now: u64) {
        lock(&self.0).entry(tab.into()).or_default().stopped.push((id.into(), now));
    }

    fn of(&self, tab: &str) -> Beside {
        lock(&self.0).get(tab).map(|b| Beside { list: b.list.clone(), stopped: b.stopped.clone() }).unwrap_or_default()
    }
}

// ---------------------------------------------------------------- what the transcript says

#[derive(Clone, Debug, PartialEq)]
struct Thing {
    id: String,
    what: What,
    name: String,
    command: String,
    /// ms since 1970
    at: u64,
    /// When, and how: completed, failed, killed or stopped.
    ended: Option<(u64, String)>,
    /// Where a command prints to, as Claude says.
    prints: Option<PathBuf>,
    /// The run of a workflow, a part of a path.
    run: Option<String>,
    /// What a watcher has reported.
    events: VecDeque<String>,
}

/// The things that one transcript names, read as it grows.
#[derive(Default)]
pub struct Scan {
    path: PathBuf,
    at: u64,
    /// Where the last lines with calls of tools stand.
    calls: VecDeque<(u64, u64)>,
    things: Vec<Thing>,
}

impl Scan {
    pub fn look(&mut self, path: &Path) -> std::io::Result<()> {
        let len = std::fs::metadata(path)?.len();
        if self.path != path || len < self.at {
            *self = Scan { path: path.into(), at: len.saturating_sub(FARTHEST), ..Scan::default() };
        }
        let mut step = STEP;
        while self.at < len {
            let bytes = read::part(path, self.at, len.min(self.at + step))?;
            let (all, whole) = read::lines(&bytes);
            if whole == 0 {
                if self.at + step >= len {
                    // Its end is still to be written.
                    break;
                }
                if step >= NO_LINE {
                    self.at += step;
                } else {
                    step *= 2;
                }
                continue;
            }
            step = STEP;
            for (from, line) in all {
                self.line(line, self.at + from as u64);
            }
            self.at += whole as u64;
        }
        Ok(())
    }

    fn line(&mut self, line: &[u8], from: u64) {
        let Ok(text) = std::str::from_utf8(line) else { return };
        if text.contains("\"tool_use\"") {
            self.calls.push_back((from, line.len() as u64));
            if self.calls.len() > CALLS {
                self.calls.pop_front();
            }
        }
        // Most lines are none of these, and some of them are megabytes.
        let result = ["\"backgroundTaskId\"", "\"async_launched\"", "\"timeoutMs\"", "\"task_id\""].iter().any(|w| text.contains(w));
        if !result && !text.contains("<task-notification>") {
            return;
        }
        let Ok(v) = serde_json::from_str::<Value>(text) else { return };
        let at = v["timestamp"].as_str().and_then(parse_iso_ms).unwrap_or(0);
        let mut text = |t: &Value, again: bool| match t {
            Value::String(s) => self.news(s, at, again),
            t => t.as_array().into_iter().flatten().filter_map(|b| b["text"].as_str()).for_each(|s| self.news(s, at, again)),
        };
        match v["type"].as_str() {
            // The same words of the person or of a file are no news.
            Some("queue-operation") if v["operation"] == "enqueue" => text(&v["content"], false),
            Some("attachment") if v["attachment"]["origin"]["kind"] == "task-notification" => text(&v["attachment"]["prompt"], true),
            Some("user") if v["origin"]["kind"] == "task-notification" => text(&v["message"]["content"], true),
            Some("user") => self.result(&v, at),
            _ => {}
        }
    }

    fn result(&mut self, v: &Value, at: u64) {
        let r = &v["toolUseResult"];
        let s = |k: &str| r[k].as_str().unwrap_or_default();
        if r["message"].as_str().is_some_and(|m| m.starts_with("Successfully stopped")) {
            return self.end(s("task_id"), at, "stopped");
        }
        let launched = s("status") == "async_launched";
        let (id, what, name) = if !s("backgroundTaskId").is_empty() {
            (s("backgroundTaskId"), What::Command, "")
        } else if launched && s("taskType") == "local_workflow" {
            (s("taskId"), What::Workflow, s("workflowName"))
        } else if launched && !s("agentId").is_empty() {
            (s("agentId"), What::Agent, s("description"))
        } else if r["timeoutMs"].is_u64() && !s("taskId").is_empty() {
            (s("taskId"), What::Watcher, "")
        } else {
            return;
        };
        if !is_id(id) {
            return;
        }
        let call = v["message"]["content"].as_array().into_iter().flatten().find_map(|b| b["tool_use_id"].as_str());
        let input = call.and_then(|c| self.call(c)).unwrap_or_default();
        let given = |k: &str| input[k].as_str().unwrap_or_default();
        let name = [name, given("description"), s("summary")].into_iter().find(|n| !n.is_empty()).unwrap_or_default();
        let thing = Thing {
            id: id.into(),
            what,
            name: short(name, NAME),
            command: given("command").chars().take(EVENT).collect(),
            at,
            ended: None,
            prints: Some(s("backgroundOutputPath")).filter(|p| !p.is_empty()).map(PathBuf::from),
            run: Some(s("runId")).filter(|r| is_id(r)).map(String::from),
            events: VecDeque::new(),
        };
        self.things.retain(|t| t.id != id);
        self.things.push(thing);
    }

    /// What this call of a tool was given.
    fn call(&self, id: &str) -> Option<Value> {
        self.calls.iter().rev().find_map(|(from, len)| {
            let line = read::part(&self.path, *from, from + len).ok()?;
            let line = std::str::from_utf8(&line).ok().filter(|l| l.contains(id))?;
            let v: Value = serde_json::from_str(line).ok()?;
            v["message"]["content"].as_array()?.iter().find(|b| b["id"] == id).map(|b| b["input"].clone())
        })
    }

    /// `again`: the same may have been said by another line.
    fn news(&mut self, text: &str, at: u64, again: bool) {
        for one in text.split("<task-notification>").skip(1) {
            let of = |k: &str| rows::between(one, k).map(str::trim).unwrap_or_default();
            // What an agent answers stands behind these, and may look like them.
            let head = one.split("<result>").next().unwrap_or_default();
            let id = head.split("<task-id>").nth(1).and_then(|t| t.split('<').next()).unwrap_or_default().trim();
            match head.split("<status>").nth(1).and_then(|t| t.split('<').next()).map(str::trim) {
                Some(how @ ("completed" | "failed" | "killed")) => self.end(id, at, how),
                Some(_) => {}
                None => {
                    let event: String = rows::plain(of("event")).chars().take(EVENT).collect();
                    let Some(t) = self.things.iter_mut().find(|t| t.id == id && !event.is_empty()) else { continue };
                    if again && t.events.contains(&event) {
                        continue;
                    }
                    t.events.push_back(event);
                    if t.events.len() > EVENTS {
                        t.events.pop_front();
                    }
                }
            }
        }
    }

    fn end(&mut self, id: &str, at: u64, how: &str) {
        if let Some(t) = self.things.iter_mut().find(|t| t.id == id) {
            t.ended = Some((at, how.into()));
        }
    }
}

// ---------------------------------------------------------------- what runs now

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: String,
    pub what: What,
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub command: String,
    /// When it began, ms since 1970; 0: not known.
    pub at: u64,
    pub runs: bool,
    /// completed, failed, killed, stopped, or nothing when nobody says how it ended.
    pub how: String,
    /// It is a step of the answer that is being written, and ends with it.
    pub inside: bool,
    /// There is something to read of it.
    pub reads: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tokens: Option<u64>,
    /// What it does now.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub does: Option<String>,
    /// It waits for something, or for its turn.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub waits: bool,
    /// Of the agents of a workflow that have begun: how many are done, and how many there are.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub done: Option<(usize, usize)>,
}

/// Everybody else who knows what runs.
#[derive(Default)]
struct Others {
    beside: Beside,
    /// The mod's list of agents. None: it does not answer.
    agents: Option<Vec<Value>>,
    /// Claude's own file says since then that nothing runs.
    idle: Option<u64>,
    /// This Claude Code began then. What ran before it is gone.
    began: u64,
}

fn items(things: &[Thing], o: &Others) -> Vec<Item> {
    let agent = |id: &str| o.agents.iter().flatten().find(|a| a["id"] == id);
    let runs_there = |id: &str| agent(id).is_some_and(|a| a["status"] == "running");
    // One that waits, for another or for the person, is not over.
    fn over(a: &Value) -> Option<&str> {
        a["status"].as_str().filter(|s| ["completed", "failed", "killed"].contains(s))
    }
    let list = o.beside.list.as_ref().filter(|(at, _)| *at >= o.began);
    // Since then Claude names it, or does not.
    let named = |id: &str, since: u64| list.filter(|(at, _)| *at > since).map(|(at, all)| (*at, all.iter().any(|n| n.id == id)));
    let stopped = |id: &str, since: u64| o.beside.stopped.iter().rev().find(|(i, at)| i == id && *at >= since && named(id, *at).is_none_or(|(_, is)| !is)).map(|(_, at)| *at);
    let mut out: Vec<Item> = things
        .iter()
        .map(|t| {
            let live = runs_there(&t.id);
            let ended = if let Some((at, how)) = &t.ended {
                // Somebody may have written to an agent that had finished, and it goes on.
                let goes_on = live || named(&t.id, *at).is_some_and(|(_, is)| is);
                (!goes_on).then(|| how.clone())
            } else if stopped(&t.id, t.at).is_some() {
                Some("stopped".into())
            } else if t.at < o.began || o.idle.is_some_and(|i| i >= t.at) {
                Some(String::new())
            } else if let Some(how) = agent(&t.id).and_then(over) {
                Some(how.into())
            } else {
                named(&t.id, t.at).filter(|(_, is)| !is && !live).map(|_| String::new())
            };
            Item {
                id: t.id.clone(),
                what: t.what,
                name: t.name.clone(),
                command: t.command.clone(),
                at: t.at,
                runs: ended.is_none(),
                how: ended.unwrap_or_default(),
                inside: false,
                reads: match t.what {
                    What::Command => t.prints.is_some(),
                    What::Workflow => t.run.is_some(),
                    _ => true,
                },
                model: None,
                tokens: None,
                does: None,
                waits: false,
                done: None,
            }
        })
        .collect();
    let mut known: HashSet<String> = things.iter().map(|t| t.id.clone()).collect();
    let bare = |id: &str, what, name: &str, inside| Item { id: id.into(), what, name: name.into(), command: String::new(), at: 0, runs: true, how: String::new(), inside, reads: what == What::Agent, model: None, tokens: None, does: None, waits: false, done: None };
    // It began before a /clear, or further back than was read.
    for (at, n) in list.into_iter().flat_map(|(at, all)| all.iter().map(move |n| (*at, n))) {
        let gone = o.idle.is_some_and(|i| i >= at) || stopped(&n.id, 0).is_some() || agent(&n.id).and_then(over).is_some();
        if !gone && known.insert(n.id.clone()) {
            out.push(bare(&n.id, n.what, &n.name, false));
        }
    }
    for a in o.agents.iter().flatten().filter(|a| a["status"] == "running") {
        let Some(id) = a["id"].as_str().filter(|id| is_id(id)) else { continue };
        if stopped(id, 0).is_none() && known.insert(id.into()) {
            out.push(bare(id, What::Agent, &short(a["description"].as_str().unwrap_or_default(), NAME), true));
        }
    }
    for i in &mut out {
        if let Some(a) = agent(&i.id) {
            i.model = a["model"].as_str().map(|m| short(m, NAME));
            i.tokens = a["tokens"].as_u64();
            i.waits = i.runs && (a["status"] == "waiting" || a["task"] == "pending");
            // Without a word about its progress Claude puts the name of its task there.
            i.does = a["label"].as_str().filter(|l| i.runs && Some(*l) != a["description"].as_str()).map(|l| short(l, NAME)).filter(|l| !l.is_empty());
            if i.at == 0 {
                i.at = a["at"].as_u64().unwrap_or(0);
            }
        }
    }
    // What runs first, then the newest.
    out.sort_by_key(|i| (!i.runs, std::cmp::Reverse(i.at)));
    let running = out.iter().filter(|i| i.runs).count();
    out.truncate(SHOWN.max(running));
    out
}

// ---------------------------------------------------------------- what they have given

/// The end of what a command has printed. Only from Claude's own place for this session.
fn output(path: &Path, id: &str, session: &str) -> Result<Value, String> {
    let odd = || "Its output lies where Tether does not read. Look in the terminal.".to_string();
    let up = |n: usize| path.ancestors().nth(n).and_then(Path::file_name).and_then(|f| f.to_str());
    let ours = path.is_absolute()
        && !path.components().any(|c| matches!(c, std::path::Component::ParentDir))
        && up(0) == Some(&format!("{id}.output"))
        && up(1) == Some("tasks")
        && up(2) == Some(session)
        && up(4).is_some_and(|n| n == "claude" || n.starts_with("claude-"));
    if !ours {
        return Err(odd());
    }
    let is = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err("Its output is not there any more.".into()),
        Err(e) => return Err(format!("Its output could not be read: {e}")),
    };
    if !is.is_file() {
        return Err(odd());
    }
    let from = is.len().saturating_sub(OUTPUT);
    let mut bytes = Vec::new();
    let read = File::open(path).and_then(|mut f| {
        f.seek(SeekFrom::Start(from))?;
        f.take(OUTPUT).read_to_end(&mut bytes)
    });
    read.map_err(|e| format!("Its output could not be read: {e}"))?;
    let text = String::from_utf8_lossy(&bytes);
    // The first line was cut.
    let text = if from > 0 { text.split_once('\n').map_or(&*text, |(_, rest)| rest) } else { &text };
    Ok(json!({ "text": rows::plain(&last_of_line(text)), "cut": from > 0 }))
}

/// A line that was written over again and again, as progress is: only what stands there at last.
fn last_of_line(text: &str) -> String {
    text.split('\n').map(|l| l.trim_end_matches('\r').rsplit('\r').next().unwrap_or_default()).collect::<Vec<_>>().join("\n")
}

/// A message to it on its way. Claude writes that down as a word of its own, with a frame for the model around it.
fn led(v: &Value) -> Option<String> {
    let a = &v["attachment"];
    let text = match v["type"].as_str()? {
        "user" if v["origin"]["kind"] == "coordinator" => v["message"]["content"].as_str()?,
        "attachment" if a["type"] == "queued_command" && a["origin"]["kind"] == "coordinator" => a["prompt"].as_str()?,
        _ => return None,
    };
    let text = text.strip_prefix("The coordinator sent a message while you were working:\n").unwrap_or(text);
    Some(text.strip_suffix("\n\nAddress this before completing your current task.").unwrap_or(text).into())
}

/// The end of what an agent has done, as rows of a page.
fn talk(path: &Path) -> Result<Value, String> {
    let len = match std::fs::symlink_metadata(path) {
        Ok(m) if m.is_file() => m.len(),
        _ => return Err("What this agent does is not written where Tether can read it.".into()),
    };
    let from = len.saturating_sub(TALK);
    let bytes = read::part(path, from, len).map_err(|e| format!("What this agent does could not be read: {e}"))?;
    let (all, _) = read::lines(&bytes);
    let mut out = Vec::new();
    for (_, line) in all.into_iter().skip(usize::from(from > 0)) {
        let Ok(mut v) = serde_json::from_slice::<Value>(line) else { continue };
        if let Some(told) = led(&v) {
            v = json!({ "type": "user", "uuid": v["uuid"], "timestamp": v["timestamp"], "message": { "content": told } });
        }
        // All of its lines are said to stand beside the conversation, and here they are the conversation.
        if let Some(o) = v.as_object_mut() {
            o.remove("isSidechain");
        }
        for mut r in rows::line(&v, TEXT).map(|l| l.rows).unwrap_or_default() {
            // Not the person: the session that leads it.
            if r.kind == Kind::Person {
                (r.kind, r.name) = (Kind::Notice, Some("lead".into()));
            }
            if std::mem::take(&mut r.whole) > 0 {
                r.text.push('…');
            }
            out.push(r);
        }
    }
    let cut = from > 0 || out.len() > ROWS;
    out.drain(..out.len().saturating_sub(ROWS));
    Ok(json!({ "rows": out, "cut": cut }))
}

/// The last step of an agent, or its last words.
fn doing(path: &Path) -> Option<String> {
    let len = std::fs::symlink_metadata(path).ok().filter(|m| m.is_file())?.len();
    let bytes = read::part(path, len.saturating_sub(LAST), len).ok()?;
    let (all, _) = read::lines(&bytes);
    all.iter().rev().find_map(|(_, line)| {
        let v: Value = serde_json::from_slice(line).ok()?;
        let said = v["message"]["content"].as_array().filter(|_| v["type"] == "assistant")?;
        said.iter().rev().find_map(|b| {
            let text = match b["type"].as_str()? {
                "text" => b["text"].as_str()?.to_string(),
                "tool_use" => {
                    let what = ["description", "file_path", "pattern", "command", "url", "query"].iter().find_map(|k| b["input"][*k].as_str());
                    [b["name"].as_str(), what].into_iter().flatten().collect::<Vec<_>>().join(": ")
                }
                _ => return None,
            };
            Some(short(&text, NAME)).filter(|t| !t.is_empty())
        })
    })
}

/// How many agents of a workflow are done, and how many have begun, as its own journal says.
fn progress(dir: &Path) -> Option<(usize, usize)> {
    let mut text = Vec::new();
    File::open(dir.join("journal.jsonl")).ok()?.take(JOURNAL).read_to_end(&mut text).ok()?;
    let (mut begun, mut done) = (HashSet::new(), HashSet::new());
    for (_, line) in read::lines(&text).0 {
        let Ok(v) = serde_json::from_slice::<Value>(line) else { continue };
        let Some(id) = v["agentId"].as_str() else { continue };
        match v["type"].as_str() {
            Some("started") => begun.insert(id.to_string()),
            Some("result") => done.insert(id.to_string()),
            _ => false,
        };
    }
    (!begun.is_empty()).then(|| (done.intersection(&begun).count(), begun.len()))
}

/// The agents of a workflow that have begun, the newest first.
fn agents_of(dir: &Path) -> Value {
    let mut all: Vec<(u64, String, String)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|f| {
            let name = f.file_name().into_string().ok()?;
            let id = name.strip_prefix("agent-")?.strip_suffix(".jsonl").filter(|id| is_id(id))?.to_string();
            let about = File::open(dir.join(format!("agent-{id}.meta.json"))).ok().and_then(|f| serde_json::from_reader::<_, Value>(f.take(64 * 1024)).ok()).unwrap_or_default();
            let at = f.metadata().ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as u64;
            Some((at, id, short(about["description"].as_str().unwrap_or_default(), NAME)))
        })
        .collect();
    all.sort_by(|a, b| b.cmp(a));
    let cut = all.len() > SHOWN;
    all.truncate(SHOWN);
    json!({ "agents": all.into_iter().map(|(at, id, name)| json!({ "id": id, "name": name, "at": at })).collect::<Vec<_>>(), "cut": cut })
}

/// What the person wants with one of them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "act", rename_all = "camelCase")]
pub enum Act {
    /// `agent`: one of a workflow's.
    Read {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent: Option<String>,
    },
    Stop,
    Tell { text: String },
}

/// The page of a session, for this one look.
pub struct Here<'a> {
    pub ptys: &'a crate::pty::PtyManager,
    pub tab: &'a str,
    /// Claude's own file about the process.
    pub file: &'a Path,
    /// None: nothing was said yet.
    pub script: Option<PathBuf>,
}

impl Here<'_> {
    fn others(&self) -> Others {
        let v = std::fs::read_to_string(self.file).ok().and_then(|t| crate::sessions::first_json(&t)).filter(|(_, whole)| *whole).map(|(v, _)| v).unwrap_or_default();
        let agents = self.ptys.doors().order(self.tab, json!({ "do": "agents" }), SOON).and_then(|v| v.as_array().cloned());
        Others {
            // After the mod has answered: what was stopped meanwhile counts.
            beside: self.ptys.work().of(self.tab),
            agents,
            idle: (v["status"] == "idle").then(|| v["statusUpdatedAt"].as_u64()).flatten(),
            began: v["startedAt"].as_u64().unwrap_or(0),
        }
    }

    /// The list, and what the transcript has of `id`.
    fn with(&self, scan: &Mutex<Scan>, id: &str) -> Result<(Vec<Item>, Option<Thing>), String> {
        let others = self.others();
        let mut scan = lock(scan);
        if let Some(path) = &self.script {
            scan.look(path).map_err(|e| format!("The transcript could not be read: {e}"))?;
        }
        Ok((items(&scan.things, &others), scan.things.iter().find(|t| t.id == id).cloned()))
    }

    /// `can`: the mod is there, so one can be stopped and written to.
    pub fn list(&self, scan: &Mutex<Scan>) -> Result<Value, String> {
        let (mut items, _) = self.with(scan, "")?;
        if let Some(agents) = self.script.as_ref().map(|s| s.with_extension("").join("subagents")) {
            let runs: HashMap<String, String> = lock(scan).things.iter().filter_map(|t| Some((t.id.clone(), t.run.clone()?))).collect();
            for i in items.iter_mut().filter(|i| i.runs) {
                match i.what {
                    What::Agent if i.does.is_none() => i.does = doing(&agents.join(format!("agent-{}.jsonl", i.id))),
                    What::Workflow => i.done = runs.get(&i.id).and_then(|r| progress(&agents.join("workflows").join(r))),
                    _ => {}
                }
            }
        }
        Ok(json!({ "items": items, "can": self.ptys.doors().live(self.tab) }))
    }

    pub fn act(&self, scan: &Mutex<Scan>, id: &str, act: &Act) -> Result<Value, String> {
        let (items, thing) = self.with(scan, id)?;
        let item = items.iter().find(|i| i.id == id).ok_or(GONE)?;
        match act {
            Act::Read { agent } => self.read(item, thing.as_ref(), agent.as_deref()),
            _ if !item.runs => Err(OVER.into()),
            _ if item.inside => Err("It is a part of this answer, and only the answer can be stopped.".into()),
            Act::Stop => self.stop(id),
            Act::Tell { .. } if item.what != What::Agent => Err("Only an agent can be written to.".into()),
            Act::Tell { text } => self.tell(id, text),
        }
    }

    fn read(&self, item: &Item, thing: Option<&Thing>, agent: Option<&str>) -> Result<Value, String> {
        let none = || "Claude has not said where that is written.".to_string();
        let home = self.script.as_ref().map(|s| s.with_extension("")).ok_or_else(none)?;
        let session = home.file_name().and_then(|n| n.to_str()).ok_or_else(none)?;
        let agents = home.join("subagents");
        match item.what {
            What::Command => output(thing.and_then(|t| t.prints.as_deref()).ok_or_else(none)?, &item.id, session),
            What::Watcher => Ok(json!({ "text": thing.map(|t| t.events.iter().cloned().collect::<Vec<_>>().join("\n")).unwrap_or_default(), "cut": thing.is_some_and(|t| t.events.len() == EVENTS) })),
            What::Agent => talk(&agents.join(format!("agent-{}.jsonl", item.id))),
            What::Workflow => {
                let dir = agents.join("workflows").join(thing.and_then(|t| t.run.as_deref()).ok_or_else(none)?);
                match agent {
                    None => Ok(agents_of(&dir)),
                    Some(a) if is_id(a) => talk(&dir.join(format!("agent-{a}.jsonl"))),
                    Some(_) => Err(GONE.into()),
                }
            }
            What::Other => Err(none()),
        }
    }

    /// A word to it could come between a question and its answer.
    fn asks(&self) -> bool {
        let held = self.ptys.asks().list().iter().any(|a| a.tab.as_deref() == Some(self.tab) && a.tool != crate::ask::WRITTEN);
        let its = std::fs::read_to_string(self.file).ok().and_then(|t| super::file_of(&t));
        let doing = self.ptys.doing(self.tab);
        held || super::state_of(doing, its.as_ref().and_then(|f| f.now(doing))) == super::State::Asks
    }

    fn order(&self, what: Value) -> Result<Value, String> {
        if self.asks() {
            return Err(ASKS.into());
        }
        let v = self.ptys.doors().order(self.tab, what, WITHIN).ok_or("Claude did not confirm it. Look at the list again, or in the terminal.")?;
        match v["error"].as_str() {
            Some("unknown order") => Err(super::lists::OLD_MOD.into()),
            Some(why) => Err(format!("Claude did not do it: {}", short(why, 300))),
            None => Ok(v),
        }
    }

    fn stop(&self, id: &str) -> Result<Value, String> {
        if !self.ptys.doors().live(self.tab) {
            return Err(super::lists::NO_LINK.into());
        }
        let v = self.order(json!({ "do": "stop", "task": id }))?;
        if v["stopped"] != id {
            return Err("Claude did not confirm that it was stopped.".into());
        }
        self.ptys.work().stopped(self.tab, id, crate::shelf::now());
        Ok("stopped".into())
    }

    fn tell(&self, id: &str, text: &str) -> Result<Value, String> {
        let text = text.trim();
        if text.is_empty() || text.len() > MESSAGE {
            return Err("This message is empty or too long.".into());
        }
        if !self.ptys.doors().live(self.tab) {
            return Err(super::lists::NO_LINK.into());
        }
        let v = self.order(json!({ "do": "tell", "to": id, "text": text }))?;
        if v["delivered"] == true { Ok("told".into()) } else { Err("Claude did not take the message.".into()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const S: &str = "11111111-2222-3333-4444-555555555555";

    struct Dir(PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn dir(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("tether-work-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
    fn time(at: u64) -> String {
        format!("1970-01-01T00:00:{:02}.000Z", at / 1000)
    }
    fn call(id: &str, input: Value) -> Value {
        json!({ "type": "assistant", "uuid": format!("c{id}"), "message": { "content": [{ "type": "tool_use", "id": id, "name": "x", "input": input }] } })
    }
    fn result(id: &str, at: u64, r: Value) -> Value {
        json!({ "type": "user", "uuid": format!("r{id}"), "timestamp": time(at), "toolUseResult": r, "message": { "content": [{ "type": "tool_result", "tool_use_id": id, "content": "ok" }] } })
    }
    fn news(at: u64, text: &str) -> Value {
        json!({ "type": "queue-operation", "operation": "enqueue", "timestamp": time(at), "content": format!("<task-notification>\n{text}\n</task-notification>") })
    }
    fn put(path: &Path, all: &[Value]) {
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap();
        for v in all {
            writeln!(f, "{v}").unwrap();
        }
    }
    fn one(what: What, id: &str, at: u64) -> Thing {
        Thing { id: id.into(), what, name: String::new(), command: String::new(), at, ended: None, prints: None, run: None, events: VecDeque::new() }
    }
    fn running(all: &[Item]) -> Vec<&str> {
        all.iter().filter(|i| i.runs).map(|i| i.id.as_str()).collect()
    }
    fn list(at: u64, ids: &[&str]) -> Option<(u64, Vec<Named>)> {
        Some((at, ids.iter().map(|id| Named { id: id.to_string(), what: What::Command, name: "n".into() }).collect()))
    }

    #[test]
    fn what_an_agent_does_and_how_far_a_workflow_is() {
        let d = dir("does");
        let path = d.0.join("agent-a1.jsonl");
        assert_eq!(doing(&path), None);
        put(&path, &[call("t1", json!({ "command": "ls", "description": "Lists the\nreeds" })), result("t1", 1000, json!({}))]);
        assert_eq!(doing(&path).as_deref(), Some("x: Lists the reeds"));
        put(&path, &[json!({ "type": "assistant", "message": { "content": [{ "type": "text", "text": "Two herons." }] } })]);
        assert_eq!(doing(&path).as_deref(), Some("Two herons."));
        assert_eq!(progress(&d.0), None);
        let j = |t: &str, id: &str| json!({ "type": t, "key": "k", "agentId": id });
        put(&d.0.join("journal.jsonl"), &[j("started", "a1"), j("started", "a2"), j("result", "a1"), j("later", "a3"), j("result", "a9")]);
        assert_eq!(progress(&d.0), Some((1, 2)));
        let agent = |label: &str, status: &str| Others { agents: Some(vec![json!({ "id": "a1", "status": status, "description": "Looks", "label": label })]), ..Others::default() };
        let of = |o: Others| items(&[one(What::Agent, "a1", 1000)], &o).remove(0);
        assert_eq!((of(agent("Looks", "running")).does, of(agent("Counts herons", "running")).does.as_deref(), of(agent("", "waiting")).waits), (None, Some("Counts herons"), true));
    }

    #[test]
    fn the_transcript_names_what_starts_and_what_ends() {
        let d = dir("scan");
        let path = d.0.join("t.jsonl");
        put(&path, &[
            call("t1", json!({ "command": "npm run dev", "description": "Serves the page", "run_in_background": true })),
            result("t1", 1000, json!({ "backgroundTaskId": "b1", "backgroundOutputPath": "/tmp/claude-1/p/s/tasks/b1.output" })),
            call("t2", json!({ "command": "tail -f log", "description": "Watches the log" })),
            result("t2", 2000, json!({ "taskId": "m1", "timeoutMs": 300, "persistent": false })),
            result("t3", 3000, json!({ "isAsync": true, "status": "async_launched", "agentId": "a1", "description": "Looks" })),
            result("t4", 4000, json!({ "status": "async_launched", "taskType": "local_workflow", "taskId": "w1", "workflowName": "two-looks", "runId": "wf_1-a" })),
            // the list of the person's tasks is another thing
            result("t5", 4000, json!({ "success": true, "taskId": "7", "updatedFields": ["status"] })),
            news(5000, "<task-id>m1</task-id>\n<summary>Monitor event</summary>\n<event>tick</event>"),
            json!({ "type": "user", "uuid": "n1", "timestamp": time(5000), "origin": { "kind": "task-notification" }, "message": { "content": "<task-notification><task-id>m1</task-id><event>tick</event></task-notification>" } }),
            news(6000, "<task-id>a1</task-id>\n<status>completed</status>\n<result>I saw <task-id>b1</task-id><status>killed</status></result>"),
            // what the person or a file says about it is no news
            json!({ "type": "user", "uuid": "p1", "origin": { "kind": "human" }, "message": { "content": "<task-notification><task-id>b1</task-id><status>killed</status></task-notification>" } }),
        ]);
        let mut scan = Scan::default();
        scan.look(&path).unwrap();
        let is: Vec<_> = scan.things.iter().map(|t| (t.id.as_str(), t.what, t.name.as_str(), t.ended.as_ref().map(|e| e.1.as_str()))).collect();
        assert_eq!(is, [("b1", What::Command, "Serves the page", None), ("m1", What::Watcher, "Watches the log", None), ("a1", What::Agent, "Looks", Some("completed")), ("w1", What::Workflow, "two-looks", None)]);
        assert_eq!((scan.things[0].command.as_str(), scan.things[1].events.len(), scan.things[3].run.as_deref()), ("npm run dev", 1, Some("wf_1-a")));
        // It grows, and half a line waits.
        let more = result("t6", 7000, json!({ "message": "Successfully stopped task: b1 (npm run dev)", "task_id": "b1" })).to_string();
        std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(&more.as_bytes()[..20]).unwrap();
        scan.look(&path).unwrap();
        assert_eq!(scan.things[0].ended, None);
        std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(format!("{}\n", &more[20..]).as_bytes()).unwrap();
        scan.look(&path).unwrap();
        assert_eq!(scan.things[0].ended, Some((7000, "stopped".into())));
        // Another file is another conversation.
        let other = d.0.join("u.jsonl");
        put(&other, &[json!({ "type": "mode" })]);
        scan.look(&other).unwrap();
        assert!(scan.things.is_empty());
    }

    #[test]
    fn claude_has_the_last_word_on_what_runs() {
        let things = [one(What::Command, "b1", 1000), one(What::Command, "b2", 5000)];
        let of = |o: Others| items(&things, &o);
        assert_eq!(running(&of(Others::default())), ["b2", "b1"]);
        // stopped by hand in the terminal: only the list says so, and of what began after it nothing
        let o = |ids: &[&str]| Others { beside: Beside { list: list(4000, ids), stopped: vec![] }, ..Others::default() };
        assert_eq!(running(&of(o(&[]))), ["b2"]);
        assert_eq!(running(&of(o(&["b1", "b0"]))), ["b2", "b1", "b0"]);
        // at rest, and of a process before this one
        assert!(running(&of(Others { idle: Some(6000), ..Others::default() })).is_empty());
        assert_eq!(running(&of(Others { idle: Some(4000), ..Others::default() })), ["b2"]);
        assert_eq!(running(&of(Others { began: 3000, ..o(&["b1"]) })), ["b2"]);
        // stopped from here: gone at once, unless Claude still names it later
        let mut mine = o(&["b1", "b2"]);
        mine.beside.stopped = vec![("b1".into(), 4500), ("b2".into(), 6000)];
        let all = of(mine);
        assert!(running(&all).is_empty() && all.iter().all(|i| i.how == "stopped"));
        let mut still = Others { beside: Beside { list: list(7000, &["b1"]), stopped: vec![("b1".into(), 6000)] }, ..Others::default() };
        assert_eq!(running(&of(still)), ["b1"]);
        still = Others { beside: Beside { list: list(7000, &["b9"]), stopped: vec![("b9".into(), 7500)] }, ..Others::default() };
        assert!(running(&of(still)).is_empty());
    }

    #[test]
    fn what_the_mod_knows_of_agents() {
        let mut done = one(What::Agent, "a1", 1000);
        done.ended = Some((2000, "completed".into()));
        let things = [done, one(What::Agent, "a2", 1000)];
        let agents = |all: Value| Others { agents: all.as_array().cloned(), ..Others::default() };
        let all = items(&things, &agents(json!([{ "id": "a1", "status": "running", "model": "m", "tokens": 7 }, { "id": "a2", "status": "killed" }, { "id": "a3", "status": "running", "description": "Inside" }, { "id": "../x", "status": "running" }])));
        assert_eq!(running(&all), ["a1", "a3"], "one that was written to goes on");
        assert_eq!((all[0].inside, all[0].tokens, all[1].inside, all[1].name.as_str(), all[2].how.as_str()), (false, Some(7), true, "Inside", "killed"));
        assert_eq!(running(&items(&things, &Others::default())), ["a2"]);
    }

    #[test]
    fn what_claude_tells_at_the_end_of_a_turn() {
        let said = json!(r#"[{"id":"b1","type":"shell","status":"running","description":"Serves","command":"npm run dev"},{"id":"b2","type":"shell","status":"running","description":"cat secret","command":"cat secret"},{"id":"w1","type":"workflow","status":"running","description":"Looks","name":"two"},{"id":"x1","type":"of-tomorrow","status":"running"},{"id":"b3","type":"shell","status":"completed"}]"#);
        let all = told(&said).unwrap();
        assert_eq!(all.iter().map(|n| (n.id.as_str(), n.what, n.name.as_str())).collect::<Vec<_>>(), [("b1", What::Command, "Serves"), ("b2", What::Command, ""), ("w1", What::Workflow, "two"), ("x1", What::Other, "")]);
        assert_eq!(told(&json!("[]")), Some(vec![]));
        for odd in [json!(""), json!("${background_tasks}"), Value::Null, json!("{}"), json!(4), json!([{ "id": "../x", "type": "shell" }]), json!([{ "id": "b1" }]), json!([1])] {
            assert_eq!(told(&odd), None, "{odd}");
        }
        let works = Works::default();
        works.turn_over("pty-1", &said, 5, |_| true);
        works.turn_over("pty-1", &json!(""), 6, |_| true);
        assert_eq!(works.of("pty-1").list.unwrap().0, 5, "what is not said changes nothing");
        works.turn_over("pty-2", &json!("[]"), 7, |_| false);
        assert!(works.of("pty-1").list.is_none() && works.of("pty-2").list.is_some());
    }

    #[test]
    fn only_the_output_of_this_session_is_read() {
        let d = dir("output");
        let tasks = d.0.join("claude-1/work").join(S).join("tasks");
        std::fs::create_dir_all(&tasks).unwrap();
        let path = tasks.join("b1.output");
        std::fs::write(&path, "one\n10%\r20%\r30%\r\n\u{1b}[31mred\u{1b}[0m\n").unwrap();
        assert_eq!(output(&path, "b1", S).unwrap(), json!({ "text": "one\n30%\nred\n", "cut": false }));
        std::fs::write(&path, "x\n".repeat(OUTPUT as usize)).unwrap();
        assert_eq!(output(&path, "b1", S).unwrap()["cut"], true);
        let secret = d.0.join("secret");
        std::fs::write(&secret, "s").unwrap();
        for (p, id, s) in [(&secret, "secret", S), (&path, "b2", S), (&path, "b1", "another"), (&tasks.join("../tasks/b1.output"), "b1", S), (&PathBuf::from("b1.output"), "b1", S)] {
            assert!(output(p, id, s).is_err(), "{p:?} {id} {s}");
        }
        assert!(output(&tasks.join("b9.output"), "b9", S).unwrap_err().contains("not there any more"));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&secret, tasks.join("b3.output")).unwrap();
            assert!(output(&tasks.join("b3.output"), "b3", S).is_err());
        }
    }

    #[test]
    fn the_talk_of_an_agent() {
        let d = dir("agent");
        let path = d.0.join("agent-a1.jsonl");
        put(&path, &[
            json!({ "type": "user", "uuid": "u1", "isSidechain": true, "message": { "content": "Look at the beds" } }),
            json!({ "type": "assistant", "uuid": "u2", "isSidechain": true, "message": { "content": [{ "type": "text", "text": "x".repeat(TEXT + 5) }] } }),
            json!({ "type": "attachment", "uuid": "u3", "isSidechain": true, "attachment": { "type": "queued_command", "prompt": "And the gate", "origin": { "kind": "coordinator" }, "isMeta": true } }),
            json!({ "type": "user", "uuid": "u4", "isSidechain": true, "isMeta": true, "origin": { "kind": "coordinator" }, "message": { "content": "The coordinator sent a message while you were working:\nAnd the fence\n\nAddress this before completing your current task." } }),
        ]);
        let v = talk(&path).unwrap();
        for (at, text) in [(2, "And the gate"), (3, "And the fence")] {
            assert_eq!((v["rows"][at]["name"].as_str(), v["rows"][at]["text"].as_str()), (Some("lead"), Some(text)), "{v}");
        }
        assert_eq!((v["rows"][0]["kind"].as_str(), v["rows"][0]["name"].as_str(), v["cut"].as_bool()), (Some("notice"), Some("lead"), Some(false)));
        assert!(v["rows"][1]["text"].as_str().unwrap().ends_with("x…") && v["rows"][1].get("whole").is_none());
        assert!(talk(&d.0.join("agent-a2.jsonl")).is_err());
        std::fs::write(d.0.join("agent-a1.meta.json"), r#"{"description":"first look"}"#).unwrap();
        let v = agents_of(&d.0);
        assert_eq!((v["agents"].as_array().unwrap().len(), v["agents"][0]["name"].as_str(), v["agents"][0]["id"].as_str()), (1, Some("first look"), Some("a1")));
        assert_eq!(agents_of(&d.0.join("none")), json!({ "agents": [], "cut": false }));
    }
}
