//! Who began a turn, as Claude itself writes it into the transcript of the session. Nobody's words are compared.
//!
//! Seen with the real Claude Code: the record comes up to a tenth of a second after the first command of a turn is
//! asked about. A fork copies the older records and gives them the name of its own first turn, but not a new time. A
//! helper that outlives its turn is asked about under the name of the next one, and its own file has the right one.

use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The mod of Tether, as Claude names it. Only words of a persona go through it.
const OURS: &str = "tether-view";
/// What begins a turn without a person. A kind that does not stand here says nothing.
const ITSELF: &[&str] = &["task-notification", "scheduled-trigger", "peer", "peer-send-message", "projects-relay", "channel", "coordinator", "observer", "observer-activity", "plugin"];
/// So many turns are kept by their names, the last ones. Of those before them it stays known whether a persona spoke.
const TURNS: usize = 128;
/// By so many bytes before the place where the reading ended it is seen that the file is still the same.
const SAME: u64 = 1024;
/// The first line of a helper is no longer than this.
const FIRST: u64 = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(super) enum Kind {
    /// The words were typed. Tether types too, so this alone does not say that it was the person.
    Typed,
    Persona,
    Itself,
    /// Nobody here knows what that is.
    #[default]
    Odd,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Start {
    /// Claude's name for the turn. Empty where a newer one has the same, as the copies in a fork.
    pub id: String,
    pub kind: Kind,
    pub at: u64,
    /// Not the words themselves.
    pub words: String,
    /// When words of a persona came into it while it ran, the last of them.
    pub into: Option<u64>,
    /// An older one had the same name.
    pub twice: bool,
}

/// A line without one of these says nothing here.
const LOOKED_FOR: [&str; 3] = ["\"origin\"", "\"user-rejected\"", "\"hook:PermissionRequest\""];

/// What Claude has written about a session, read from its beginning. The next look goes on from there.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Seen {
    /// The newest last.
    pub starts: Vec<Start>,
    /// When the first of all turns began.
    pub from: Option<u64>,
    /// When a persona spoke last.
    pub persona: Option<u64>,
    /// When the person said No to a permission last.
    pub no: Option<u64>,
    /// The file was read up to here.
    pub to: u64,
    /// What stands before that place.
    pub same: String,
}

/// None: nobody can read it, or it is not there.
pub(super) fn read_on(transcript: &Path, known: Option<Seen>) -> Option<Seen> {
    let mut file = std::fs::File::open(Some(transcript).filter(|t| t.is_absolute())?).ok()?;
    let len = file.metadata().ok()?.len();
    let mut seen = known.filter(|k| k.to <= len && before(&mut file, k.to).as_ref() == Some(&k.same)).unwrap_or_default();
    file.seek(SeekFrom::Start(seen.to)).ok()?;
    let mut lines = BufReader::with_capacity(256 * 1024, &file);
    let mut line = Vec::new();
    // The last one may not be whole yet.
    while lines.read_until(b'\n', &mut line).ok()? > 0 && line.ends_with(b"\n") {
        seen.takes(&line);
        seen.to += line.len() as u64;
        line.clear();
    }
    seen.same = before(&mut file, seen.to)?;
    Some(seen)
}

/// So that a file that was written anew is not taken for the one that was read.
fn before(file: &mut std::fs::File, to: u64) -> Option<String> {
    file.seek(SeekFrom::Start(to.saturating_sub(SAME))).ok()?;
    let mut last = Vec::new();
    file.take(to.min(SAME)).read_to_end(&mut last).ok()?;
    Some(super::turns::mark(&String::from_utf8_lossy(&last)))
}

impl Seen {
    fn takes(&mut self, line: &[u8]) {
        let Some(text) = std::str::from_utf8(line).ok().filter(|l| LOOKED_FOR.iter().any(|w| l.contains(w))) else { return };
        let last = self.starts.last().map_or(0, |s| s.at);
        // Two lines can have run into one when Claude was ended.
        let v = serde_json::from_str::<Value>(text).ok();
        self.no = self.no.max(v.as_ref().and_then(said_no).map(|at| if at == 0 { last } else { at }));
        match v.as_ref().map_or(Some(Start::default()), start) {
            Some(mut start) => {
                start.at = if start.at == 0 { last } else { start.at };
                self.persona = if start.kind == Kind::Persona { self.persona.max(Some(start.at)) } else { self.persona };
                self.from.get_or_insert(start.at);
                for old in self.starts.iter_mut().filter(|s| !s.id.is_empty() && s.id == start.id) {
                    old.id.clear();
                    start.twice = true;
                }
                self.starts.push(start);
                let more = self.starts.len().saturating_sub(TURNS);
                self.starts.drain(..more);
            }
            None => {
                let Some(at) = v.as_ref().and_then(came_into).map(|at| if at == 0 { last } else { at }) else { return };
                self.persona = self.persona.max(Some(at));
                if let Some(s) = self.starts.last_mut() {
                    s.into = Some(at);
                }
            }
        }
    }
}

/// The turn that a hook asks for: for a helper the one that started it. None: nobody can say. One that was started by
/// another helper has the name of the turn that ran then, and that may be a later one.
pub(super) fn turn_of(hook: &Value) -> Option<String> {
    let Some(agent) = hook["agent_id"].as_str().filter(|a| !a.is_empty()) else {
        return hook["prompt_id"].as_str().filter(|id| !id.is_empty()).map(String::from);
    };
    agent.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_').then_some(())?;
    let name = |end: &str| format!("agent-{agent}.{end}");
    let transcript = Path::new(hook["transcript_path"].as_str()?);
    let folder = find(&transcript.with_extension("").join("subagents"), &name("jsonl"), 0)?;
    let about: Value = serde_json::from_slice(&std::fs::read(folder.join(name("meta.json"))).ok()?).ok()?;
    (about["spawnDepth"] == 1).then_some(())?;
    let mut first = Vec::new();
    BufReader::new(std::fs::File::open(folder.join(name("jsonl"))).ok()?.take(FIRST)).read_until(b'\n', &mut first).ok()?;
    let first: Value = serde_json::from_slice(&first).ok()?;
    first["promptId"].as_str().map(String::from)
}

/// Those of a workflow lie deeper.
fn find(folder: &Path, name: &str, deep: usize) -> Option<PathBuf> {
    if folder.join(name).is_file() {
        return Some(folder.into());
    }
    let inner = std::fs::read_dir(folder).ok().filter(|_| deep < 3)?;
    inner.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).find_map(|e| find(&e.path(), name, deep + 1))
}

fn is_ours(origin: &Value) -> bool {
    origin["kind"] == "plugin" && origin["name"] == OURS
}

/// When the person said No, in the terminal or through a hook that answers for them, as Tether's card does.
fn said_no(v: &Value) -> Option<u64> {
    let by_hook = v["permissionDecision"]["decision"] == "reject" && v["permissionDecision"]["reasonCode"] == "hook:PermissionRequest";
    (v["type"] == "user" && (v["toolDenialKind"] == "user-rejected" || by_hook)).then(|| time(v))
}

/// The last No to a helper, which stands in its own file. Those that have written nothing since then are left out. Err:
/// one of them cannot be read.
pub(super) fn no_to_a_helper(transcript: &Path, since: u64) -> Result<Option<u64>, ()> {
    fn all(folder: &Path, since: u64, deep: usize) -> Result<Option<u64>, ()> {
        let inside = match std::fs::read_dir(folder) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            inside => inside.map_err(|_| ())?,
        };
        let mut no = None;
        for e in inside {
            let e = e.map_err(|_| ())?;
            let about = e.metadata().map_err(|_| ())?;
            let at = about.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|t| t.as_millis() as u64);
            if about.is_dir() {
                no = no.max(if deep < 3 { all(&e.path(), since, deep + 1)? } else { None });
            } else if e.path().extension().is_some_and(|x| x == "jsonl") && at.is_none_or(|at| at + 1000 >= since) {
                no = no.max(read_on(&e.path(), None).ok_or(())?.no);
            }
        }
        Ok(no)
    }
    all(&transcript.with_extension("").join("subagents"), since, 0)
}

/// When words of a persona came into the turn that ran. Claude writes those down in another form. 0: it does not say when.
fn came_into(v: &Value) -> Option<u64> {
    (v["type"] == "attachment" && v["isSidechain"] != true && [&v["attachment"]["origin"], &v["origin"]].into_iter().any(is_ours)).then(|| time(v))
}

fn time(v: &Value) -> u64 {
    v["timestamp"].as_str().and_then(crate::sessions::parse_iso_ms).unwrap_or(0)
}

/// What says too little is there all the same, as something that nobody knows.
fn start(v: &Value) -> Option<Start> {
    let origin = v["origin"].as_object().filter(|_| v["type"] == "user" && v["isSidechain"] != true)?;
    let at = time(v);
    let kind = match origin.get("kind").and_then(Value::as_str) {
        _ if is_ours(&v["origin"]) => Kind::Persona,
        _ if at == 0 => Kind::Odd,
        Some("human") => Kind::Typed,
        Some(k) if ITSELF.contains(&k) => Kind::Itself,
        _ => Kind::Odd,
    };
    let content = &v["message"]["content"];
    let words = match content.as_str() {
        Some(text) => text.to_string(),
        None => content.as_array().into_iter().flatten().filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("\n"),
    };
    Some(Start { id: v["promptId"].as_str().unwrap_or_default().into(), kind, at, words: super::turns::mark(&words), into: None, twice: false })
}

#[cfg(test)]
pub(super) mod tests {
    use serde_json::json;

    use super::*;

    /// As Claude writes it.
    pub fn line(id: &str, origin: Value, at: u64, words: &str) -> String {
        json!({ "parentUuid": null, "isSidechain": false, "promptId": id, "type": "user", "message": { "role": "user", "content": words }, "uuid": "u", "timestamp": crate::sessions::iso(at), "origin": origin, "sessionId": "s" }).to_string() + "\n"
    }

    pub fn typed() -> Value {
        json!({ "kind": "human" })
    }

    pub fn given() -> Value {
        json!({ "kind": "plugin", "name": OURS })
    }

    pub fn itself() -> Value {
        json!({ "kind": "task-notification", "producer": "session-task" })
    }

    /// Words that Claude has put into the turn that ran.
    pub fn into(origin: Value, at: u64, words: &str) -> String {
        json!({ "parentUuid": "u", "isSidechain": false, "type": "attachment", "attachment": { "type": "queued_command", "prompt": words, "origin": origin }, "uuid": "v", "timestamp": crate::sessions::iso(at), "sessionId": "s" }).to_string() + "\n"
    }

    #[test]
    fn the_mod_has_the_name_that_is_looked_for() {
        let about: Value = serde_json::from_str(include_str!("../../mod/.claude-plugin/plugin.json")).unwrap();
        assert_eq!(about["name"], OURS);
    }

    fn all_of(text: &str) -> Seen {
        let mut seen = Seen::default();
        text.split_inclusive('\n').for_each(|l| seen.takes(l.as_bytes()));
        seen
    }

    /// The origin stands in the words that waited, or beside them.
    #[test]
    fn words_that_came_into_a_turn_belong_to_that_one() {
        let beside = json!({ "type": "attachment", "origin": given(), "attachment": { "type": "queued_command" }, "timestamp": crate::sessions::iso(2600) }).to_string() + "\n";
        let undated = beside.replace("timestamp", "when");
        for (one, at) in [(into(given(), 2500, "Go on."), Some(2500)), (beside, Some(2600)), (undated, Some(2000)), (into(typed(), 2500, "Go on."), None)] {
            let seen = all_of(&[line("a", typed(), 1000, "x"), line("b", typed(), 2000, "y"), one, line("c", itself(), 3000, "z")].concat());
            assert_eq!(seen.starts.iter().map(|s| s.into).collect::<Vec<_>>(), [None, at, None]);
            assert_eq!((seen.persona, seen.from), (at, Some(1000)));
        }
    }

    /// From the last known place on it says the same as when it is read as a whole.
    #[test]
    fn it_goes_on_reading_where_it_was() {
        let dir = crate::machines::tests::temp_dir("record-goes-on");
        let at = dir.join("t.jsonl");
        let lines = [line("a", typed(), 1000, "x"), line("b", typed(), 2000, "y"), into(given(), 2500, "Go on."), line("c", itself(), 3000, "z"), into(given(), 3500, "Go on."), line("d", typed(), 4000, "w")];
        let (mut all, mut known) = (String::new(), None);
        for (n, one) in lines.iter().enumerate() {
            // The end of a line can come later than the rest.
            std::fs::write(&at, all.clone() + &one[..one.len() / 2]).unwrap();
            known = read_on(&at, known);
            assert_eq!(known.as_ref().unwrap().to, all.len() as u64);
            all += one;
            std::fs::write(&at, &all).unwrap();
            known = read_on(&at, known);
            assert_eq!(known, read_on(&at, None), "line {n}");
            assert_eq!(known.as_ref().unwrap().to, all.len() as u64);
        }
        assert_eq!(known.as_ref().unwrap().persona, Some(3500));
        // Another file with that name: a shorter one, and one that is as long or longer.
        let other = line("e", typed(), 9000, "x");
        for text in [other.clone(), other.repeat(20)] {
            std::fs::write(&at, text).unwrap();
            assert_eq!(read_on(&at, known.clone()), read_on(&at, None));
            assert_eq!(read_on(&at, known.clone()).unwrap().persona, None);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_no_of_the_person_is_known() {
        let dir = crate::machines::tests::temp_dir("record-no");
        let at = dir.join("t.jsonl");
        let no = |t: u64, what: &Value| {
            let mut v = json!({ "type": "user", "timestamp": crate::sessions::iso(t), "toolUseResult": "Error" });
            v.as_object_mut().unwrap().extend(what.as_object().unwrap().clone());
            v.to_string() + "\n"
        };
        let terminal = json!({ "toolDenialKind": "user-rejected" });
        let card = json!({ "toolDenialKind": "permission-rule", "permissionDecision": { "decision": "reject", "source": "hook", "reasonCode": "hook:PermissionRequest" } });
        let rule = json!({ "toolDenialKind": "permission-rule", "permissionDecision": { "decision": "reject", "source": "config" } });
        let guard = json!({ "toolDenialKind": "permission-rule", "permissionDecision": { "decision": "reject", "source": "hook", "reasonCode": "hook:PreToolUse" } });
        let many: String = (0..TURNS + 5).map(|n| line(&format!("n{n}"), itself(), 3000 + n as u64, "z")).collect();
        for (what, is) in [(&terminal, Some(2000)), (&card, Some(2000)), (&rule, None), (&guard, None)] {
            let seen = all_of(&(line("a", typed(), 1000, "x") + &no(2000, what) + &many));
            assert_eq!((seen.no, seen.starts.len()), (is, TURNS), "{what}");
        }
        // To a helper, however far back in its file.
        assert_eq!(no_to_a_helper(&at, 0), Ok(None));
        let helpers = dir.join("t/subagents/w");
        std::fs::create_dir_all(&helpers).unwrap();
        std::fs::write(helpers.join("agent-h.jsonl"), no(2500, &terminal) + &many).unwrap();
        assert_eq!((no_to_a_helper(&at, 0), no_to_a_helper(&at, crate::shelf::now() + 60_000)), (Ok(Some(2500)), Ok(None)));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.join("nowhere"), helpers.join("agent-i.jsonl")).unwrap();
            assert_eq!(no_to_a_helper(&at, 0), Err(()));
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Who spoke stays known, however much lies behind it.
    #[test]
    fn that_a_persona_spoke_stays_known() {
        let many: String = (0..TURNS + 50).map(|n| line(&format!("n{n}"), itself(), 3000 + n as u64, "z")).collect();
        for first in [line("p", given(), 2000, "Go on."), line("p", typed(), 1500, "x") + &into(given(), 2000, "Go on.")] {
            let seen = all_of(&(first + &many));
            assert_eq!((seen.persona, seen.starts.len(), seen.starts.last().unwrap().at), (Some(2000), TURNS, 3000 + TURNS as u64 + 49));
        }
        assert_eq!(all_of(&many).persona, None);
    }

    #[test]
    fn it_says_who_began_each_turn() {
        use Kind::*;
        let result = json!({ "type": "user", "promptId": "b", "timestamp": crate::sessions::iso(9), "message": { "role": "user", "content": [{ "type": "tool_result", "content": "\"origin\": {\"kind\": \"human\"}" }] } }).to_string() + "\n";
        let mut child = serde_json::from_str::<Value>(&line("b", typed(), 5, "x")).unwrap();
        child["isSidechain"] = json!(true);
        let all = [line("a", typed(), 1, "Look"), line("b", given(), 2, "Go on"), result, into(typed(), 2, "x"), child.to_string() + "\n", line("c", itself(), 3, "<task-notification>")].concat();
        let seen = all_of(&all);
        assert_eq!(seen.starts.iter().map(|s| (s.id.as_str(), s.kind)).collect::<Vec<_>>(), [("a", Typed), ("b", Persona), ("c", Itself)], "what was written into one changes nothing");
        assert_eq!((seen.starts[1].at, &seen.starts[1].words), (2, &super::super::turns::mark("Go  on")));
        // Claude was ended in the middle of a line, and the next one went on behind it.
        let torn = all_of(&(line("a", typed(), 1, "Look") + &line("b", typed(), 2, "x")[..90] + &line("c", given(), 3, "Go on.")));
        assert_eq!(torn.starts.iter().map(|s| (s.kind, s.at)).collect::<Vec<_>>(), [(Typed, 1), (Odd, 1)]);
    }

    #[test]
    fn a_form_that_nobody_knows_says_nothing() {
        for (origin, kind) in [
            (json!({ "kind": "plugin", "name": "another" }), Some(Kind::Itself)),
            (json!({ "kind": "plugin" }), Some(Kind::Itself)),
            (json!({ "kind": "bridge" }), Some(Kind::Odd)),
            (json!({ "kind": "of-next-year" }), Some(Kind::Odd)),
            (json!({ "kind": 1 }), Some(Kind::Odd)),
            (json!({}), Some(Kind::Odd)),
            (json!("human"), None),
            (json!(null), None),
        ] {
            assert_eq!(all_of(&line("a", origin.clone(), 1, "x")).starts.first().map(|s| s.kind), kind, "{origin}");
        }
        for (origin, kind) in [(typed(), Kind::Odd), (given(), Kind::Persona)] {
            assert_eq!(all_of(&line("a", origin, 1, "x").replace("\"timestamp\"", "\"when\"")).starts[0].kind, kind, "without a time");
        }
        assert_eq!(turn_of(&json!({})), None);
        let dir = crate::machines::tests::temp_dir("record-nowhere");
        assert_eq!((read_on(&dir.join("s.jsonl"), None), read_on(&dir, None), read_on(Path::new("s.jsonl"), None), read_on(Path::new(""), None)), (None, None, None, None));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn it_is_not_mixed_up_in_a_fork_and_a_helper_has_the_turn_that_started_it() {
        let dir = std::env::temp_dir().join(format!("tether-record-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("s/subagents/w/1")).unwrap();
        let file = dir.join("s.jsonl");
        // A fork: all of them have one name, and the newest is the last.
        let seen = all_of(&(line("f", typed(), 1, "x") + &line("f", typed(), 2, "x") + &line("f", given(), 3, "y")));
        assert_eq!(seen.starts.iter().map(|s| (s.id.as_str(), s.twice)).collect::<Vec<_>>(), [("", false), ("", true), ("f", true)]);
        // A helper has the name of the turn that started it, in its own file.
        let helper = |at: &str, deep: u32| {
            std::fs::write(dir.join(format!("s/subagents/{at}.jsonl")), json!({ "type": "user", "promptId": "a", "isSidechain": true }).to_string() + "\n{\"promptId\":\"b\"}\n").unwrap();
            std::fs::write(dir.join(format!("s/subagents/{at}.meta.json")), json!({ "spawnDepth": deep }).to_string()).unwrap();
        };
        helper("agent-h1", 1);
        helper("w/1/agent-h2", 1);
        helper("agent-h3", 2);
        for (agent, turn) in [(None, Some("b")), (Some("h1"), Some("a")), (Some("h2"), Some("a")), (Some("h3"), None), (Some("h4"), None), (Some("../h1"), None)] {
            assert_eq!(turn_of(&json!({ "transcript_path": file, "prompt_id": "b", "agent_id": agent })).as_deref(), turn, "{agent:?}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
