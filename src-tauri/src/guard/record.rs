//! Who began a turn, as Claude itself writes it into the transcript of the session. Nobody's words are compared.
//!
//! Seen with the real Claude Code: the record comes up to a tenth of a second after the first command of a turn is
//! asked about. A fork copies the older records and gives them the name of its own first turn, but not a new time. A
//! helper that outlives its turn is asked about under the name of the next one, and its own file has the right one.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A line without one of these says nothing here.
const LOOKED_FOR: [&str; 3] = ["\"origin\"", "\"user-rejected\"", "\"hook:PermissionRequest\""];
/// The mod of Tether, as Claude names it. Only words of a persona go through it.
const OURS: &str = "tether-view";
/// What begins a turn without a person. A kind that does not stand here says nothing.
const ITSELF: &[&str] = &["task-notification", "scheduled-trigger", "peer", "peer-send-message", "projects-relay", "channel", "coordinator", "observer", "observer-activity", "plugin"];
/// Read from the end, and more each time until it is there. A record that lies further back counts as none.
const STEPS: [u64; 3] = [256 * 1024, 4 * 1024 * 1024, 64 * 1024 * 1024];
/// So many turns before it are looked at, as far as they lie in what is read. All of them can have begun by themselves,
/// and then the mark of the session says the rest.
const BEFORE: usize = 12;
/// The same for those after it.
const AFTER: usize = 32;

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
    /// Claude's name for the turn. Empty for a copy in a fork, which has the name of another one.
    pub id: String,
    pub kind: Kind,
    pub at: u64,
    /// Not the words themselves.
    pub words: String,
    /// When words of a persona came into it while it ran, the last of them.
    pub into: Option<u64>,
}

/// What the file says of one turn. Without `own` it says nothing yet.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Record {
    pub own: Option<Start>,
    /// Others have the same name, as in a fork.
    pub twice: bool,
    /// Those before it, the newest first.
    pub before: Vec<Start>,
    /// Those after it, the newest first. Without `own` those that are there.
    pub after: Vec<Start>,
    /// When the person last said No to a permission.
    pub no: Option<u64>,
    /// The file was read up to here. Claude only adds to it, so the next look goes on from there.
    pub to: u64,
}

/// What Claude has written about the turn that a hook asks for. False: nothing more comes. `known`: what was read of the
/// same turn before.
pub(super) fn of(hook: &Value, known: Option<Record>) -> (Record, bool) {
    let transcript = Path::new(hook["transcript_path"].as_str().unwrap_or_default());
    let id = match hook["agent_id"].as_str().filter(|a| !a.is_empty()) {
        Some(agent) => turn_of(transcript, agent),
        None => hook["prompt_id"].as_str().map(String::from),
    };
    match id.filter(|id| !id.is_empty() && transcript.is_absolute()) {
        Some(id) => (known.and_then(|k| goes_on(transcript, &id, k)).unwrap_or_else(|| read(transcript, &id)), true),
        None => (Record::default(), false),
    }
}

/// The turn that started a helper. None: nobody can say. One that was started by another helper has the name of the
/// turn that ran then, and that may be a later one.
fn turn_of(transcript: &Path, agent: &str) -> Option<String> {
    agent.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_').then_some(())?;
    let name = |end: &str| format!("agent-{agent}.{end}");
    let folder = find(&transcript.with_extension("").join("subagents"), &name("jsonl"), 0)?;
    let about: Value = serde_json::from_slice(&std::fs::read(folder.join(name("meta.json"))).ok()?).ok()?;
    (about["spawnDepth"] == 1).then_some(())?;
    let mut head = Vec::new();
    std::fs::File::open(folder.join(name("jsonl"))).ok()?.take(STEPS[1]).read_to_end(&mut head).ok()?;
    let first: Value = serde_json::from_slice(head.split(|b| *b == b'\n').next()?).ok()?;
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

fn read(transcript: &Path, id: &str) -> Record {
    let mut record = Record::default();
    for most in STEPS {
        let Some((tail, to)) = bytes(transcript, |len| Some(len.saturating_sub(most))) else { return Record::default() };
        record = Record { to, ..find_in(&tail, id).0 };
        if (record.own.is_some() && !record.before.is_empty()) || (tail.len() as u64) < most {
            break;
        }
    }
    record
}

/// None: it has to be read as a whole.
fn goes_on(transcript: &Path, id: &str, mut known: Record) -> Option<Record> {
    let own = known.own.as_mut()?;
    let (more, to) = bytes(transcript, |len| (len >= known.to).then_some(known.to))?;
    let (new, into) = find_in(&more, id);
    // In a fork a newer one can have the same name.
    new.own.is_none().then_some(())?;
    let last = known.after.first_mut().unwrap_or(own);
    last.into = into.or(last.into);
    known.no = new.no.max(known.no);
    known.after.splice(..0, new.after);
    known.after.truncate(AFTER);
    known.to = to;
    Some(known)
}

/// What stands there from a place on that depends on its length, and where its last whole line ends.
fn bytes(transcript: &Path, from: impl FnOnce(u64) -> Option<u64>) -> Option<(Vec<u8>, u64)> {
    let mut f = std::fs::File::open(transcript).ok()?;
    let from = from(f.metadata().ok()?.len())?;
    f.seek(SeekFrom::Start(from)).ok()?;
    let mut all = Vec::new();
    f.read_to_end(&mut all).ok()?;
    let whole = all.iter().rposition(|b| *b == b'\n').map_or(0, |n| n + 1);
    Some((all, from + whole as u64))
}

/// Also when words came into the turn that began before all of this.
fn find_in(tail: &[u8], id: &str) -> (Record, Option<u64>) {
    let mut record = Record::default();
    // It stands behind the start of the turn into which it came.
    let mut into = None;
    for line in tail.rsplit(|b| *b == b'\n').filter(|l| std::str::from_utf8(l).is_ok_and(|l| LOOKED_FOR.iter().any(|w| l.contains(w)))) {
        let Ok(v) = serde_json::from_slice::<Value>(line) else { continue };
        record.no = record.no.max(said_no(&v));
        let Some(mut start) = start(&v) else {
            into = into.or_else(|| came_into(&v));
            continue;
        };
        start.into = into.take();
        let same = !id.is_empty() && v["promptId"] == id;
        match &record.own {
            None if same => record.own = Some(start),
            None if record.after.len() < AFTER => record.after.push(start),
            None => {}
            Some(_) => {
                record.twice |= same;
                if same {
                    start.id.clear();
                }
                record.before.push(start);
                if record.before.len() == BEFORE {
                    break;
                }
            }
        }
    }
    (record, into)
}

/// In the terminal, or through a hook that answers for the person, as Tether's card does.
fn said_no(v: &Value) -> Option<u64> {
    let by_hook = v["permissionDecision"]["decision"] == "reject" && v["permissionDecision"]["reasonCode"] == "hook:PermissionRequest";
    (v["type"] == "user" && (v["toolDenialKind"] == "user-rejected" || by_hook)).then_some(())?;
    crate::sessions::parse_iso_ms(v["timestamp"].as_str()?)
}

/// The newest turns, for whoever wants to begin one. None: nobody can read it. One that is not there yet has none.
pub(super) fn newest(transcript: &Path) -> Option<Record> {
    if matches!(std::fs::symlink_metadata(transcript), Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
        return Some(Record::default());
    }
    let mut record = Record::default();
    for most in STEPS {
        let (tail, to) = bytes(transcript, |len| Some(len.saturating_sub(most)))?;
        record = Record { to, ..find_in(&tail, "").0 };
        if !record.after.is_empty() || (tail.len() as u64) < most {
            break;
        }
    }
    // A helper asks for itself, and the answer stands in its own file.
    record.no = record.no.max(nos_of(&transcript.with_extension("").join("subagents"), 0));
    Some(record)
}

fn nos_of(folder: &Path, deep: usize) -> Option<u64> {
    let all = std::fs::read_dir(folder).ok().filter(|_| deep < 3)?;
    all.flatten().filter_map(|e| if e.path().is_dir() { nos_of(&e.path(), deep + 1) } else { find_in(&bytes(&e.path(), |len| Some(len.saturating_sub(STEPS[0])))?.0, "").0.no }).max()
}

fn is_ours(origin: &Value) -> bool {
    origin["kind"] == "plugin" && origin["name"] == OURS
}

/// Words that waited can go into the turn that runs. Claude writes those down in another form.
fn came_into(v: &Value) -> Option<u64> {
    (v["type"] == "attachment" && v["isSidechain"] != true && [&v["attachment"]["origin"], &v["origin"]].into_iter().any(is_ours)).then_some(())?;
    crate::sessions::parse_iso_ms(v["timestamp"].as_str()?)
}

fn start(v: &Value) -> Option<Start> {
    let origin = v["origin"].as_object().filter(|_| v["type"] == "user" && v["isSidechain"] != true)?;
    let kind = match origin.get("kind").and_then(Value::as_str) {
        _ if is_ours(&v["origin"]) => Kind::Persona,
        Some("human") => Kind::Typed,
        Some(k) if ITSELF.contains(&k) => Kind::Itself,
        _ => Kind::Odd,
    };
    let content = &v["message"]["content"];
    let words = match content.as_str() {
        Some(text) => text.to_string(),
        None => content.as_array()?.iter().filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("\n"),
    };
    Some(Start { id: v["promptId"].as_str().unwrap_or_default().into(), kind, at: crate::sessions::parse_iso_ms(v["timestamp"].as_str()?)?, words: super::turns::mark(&words), into: None })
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

    /// The origin stands in the words that waited, or beside them.
    #[test]
    fn words_that_came_into_a_turn_belong_to_that_one() {
        let beside = json!({ "type": "attachment", "origin": given(), "attachment": { "type": "queued_command" }, "timestamp": crate::sessions::iso(2600) }).to_string() + "\n";
        for (one, at) in [(into(given(), 2500, "Go on."), Some(2500)), (beside, Some(2600)), (into(typed(), 2500, "Go on."), None)] {
            let all = [line("a", typed(), 1000, "x"), line("b", typed(), 2000, "y"), one, line("c", itself(), 3000, "z")].concat();
            let r = find_in(all.as_bytes(), "b").0;
            assert_eq!((r.own.as_ref().unwrap().into, r.before[0].into, r.after[0].into), (at, None, None));
            assert_eq!((r.before.len(), r.after.len()), (1, 1));
            let r = find_in(all.as_bytes(), "not there").0;
            assert!(r.own.is_none() && r.after.len() == 3 && r.after[1].into == at);
        }
    }

    /// From the last known place on it says the same as when it is read as a whole.
    #[test]
    fn it_goes_on_reading_where_it_was() {
        let dir = crate::machines::tests::temp_dir("record-goes-on");
        let at = dir.join("t.jsonl");
        let hook = json!({ "transcript_path": at, "prompt_id": "b" });
        let lines = [line("a", typed(), 1000, "x"), line("b", typed(), 2000, "y"), into(given(), 2500, "Go on."), line("c", itself(), 3000, "z"), into(given(), 3500, "Go on."), line("d", typed(), 4000, "w")];
        let (mut all, mut known) = (String::new(), Record::default());
        for (n, one) in lines.iter().enumerate() {
            // The end of a line can come later than the rest.
            let half = all.clone() + &one[..one.len() / 2];
            std::fs::write(&at, half).unwrap();
            known = of(&hook, Some(known)).0;
            all += one;
            std::fs::write(&at, &all).unwrap();
            known = of(&hook, Some(known)).0;
            assert_eq!(known, of(&hook, None).0, "line {n}");
            assert_eq!((known.to, known.own.is_some()), (all.len() as u64, n > 0));
        }
        assert_eq!((known.own.as_ref().unwrap().into, known.after[1].into, known.after.len()), (Some(2500), Some(3500), 2));
        // Another file with that name, and a newer turn with the same one.
        std::fs::write(&at, &all[..all.len() - lines[5].len()]).unwrap();
        assert_eq!(of(&hook, Some(known.clone())).0.after.len(), 1);
        std::fs::write(&at, all + &line("b", typed(), 5000, "v")).unwrap();
        assert_eq!(of(&hook, Some(known)).0.own.unwrap().at, 5000);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_no_of_the_person_is_known() {
        let dir = crate::machines::tests::temp_dir("record-no");
        let at = dir.join("t.jsonl");
        assert_eq!(newest(&at), Some(Record::default()), "nothing has been said there yet");
        let no = |t: u64, what: Value| {
            let mut v = json!({ "type": "user", "timestamp": crate::sessions::iso(t), "toolUseResult": "Error" });
            v.as_object_mut().unwrap().extend(what.as_object().unwrap().clone());
            v.to_string() + "\n"
        };
        let terminal = json!({ "toolDenialKind": "user-rejected" });
        let card = json!({ "toolDenialKind": "permission-rule", "permissionDecision": { "decision": "reject", "source": "hook", "reasonCode": "hook:PermissionRequest" } });
        let rule = json!({ "toolDenialKind": "permission-rule", "permissionDecision": { "decision": "reject", "source": "config" } });
        let guard = json!({ "toolDenialKind": "permission-rule", "permissionDecision": { "decision": "reject", "source": "hook", "reasonCode": "hook:PreToolUse" } });
        for (what, is) in [(&terminal, Some(2000)), (&card, Some(2000)), (&rule, None), (&guard, None)] {
            std::fs::write(&at, line("a", typed(), 1000, "x") + &no(2000, what.clone()) + &line("b", itself(), 3000, "y")).unwrap();
            let r = newest(&at).unwrap();
            assert_eq!((r.no, r.own.is_some(), r.after.len()), (is, false, 2), "{what}");
        }
        // To a helper.
        let helpers = dir.join("t/subagents");
        std::fs::create_dir_all(&helpers).unwrap();
        std::fs::write(helpers.join("agent-h.jsonl"), no(2500, terminal)).unwrap();
        assert_eq!(newest(&at).unwrap().no, Some(2500));
        assert_eq!(newest(&dir), None, "a folder is no transcript");
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn kinds(r: &Record) -> (Option<Kind>, Vec<Kind>, bool) {
        (r.own.as_ref().map(|s| s.kind), r.before.iter().map(|s| s.kind).collect(), r.twice)
    }

    #[test]
    fn it_says_who_began_the_turn_and_those_before() {
        use Kind::*;
        let result = json!({ "type": "user", "promptId": "b", "timestamp": crate::sessions::iso(9), "message": { "role": "user", "content": [{ "type": "tool_result", "content": "\"origin\": {\"kind\": \"human\"}" }] } }).to_string() + "\n";
        let mut child = serde_json::from_str::<Value>(&line("b", typed(), 5, "x")).unwrap();
        child["isSidechain"] = json!(true);
        let into = json!({ "type": "attachment", "attachment": { "type": "queued_command", "prompt": "x", "origin": { "kind": "human" } } }).to_string() + "\n";
        let all = [line("a", typed(), 1, "Look"), line("b", given(), 2, "Go on"), result, into, child.to_string() + "\n", line("c", itself(), 3, "<task-notification>"), "not whole {\"origin\"".into()].concat();
        let of = |id: &str| kinds(&find_in(all.as_bytes(), id).0);
        assert_eq!(of("a"), (Some(Typed), vec![], false));
        assert_eq!(of("b"), (Some(Persona), vec![Typed], false), "what was written into it changes nothing");
        assert_eq!(of("c"), (Some(Itself), vec![Persona, Typed], false));
        assert_eq!(of("d"), (None, vec![], false));
        let one = find_in(all.as_bytes(), "b").0.own.unwrap();
        assert_eq!((one.at, one.words), (2, super::super::turns::mark("Go  on")));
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
            assert_eq!(find_in(line("a", origin.clone(), 1, "x").as_bytes(), "a").0.own.map(|s| s.kind), kind, "{origin}");
        }
        assert_eq!(find_in(line("a", typed(), 1, "x").replace("\"timestamp\"", "\"when\"").as_bytes(), "a").0.own, None);
        assert_eq!(of(&json!({}), None), (Record::default(), false));
        let nowhere = std::env::temp_dir().join("tether-no-such-folder/s.jsonl");
        assert_eq!(of(&json!({ "transcript_path": nowhere, "prompt_id": "a" }), None), (Record::default(), true), "it may still come");
    }

    #[test]
    fn it_is_found_behind_a_long_answer_and_not_mixed_up_in_a_fork() {
        let dir = std::env::temp_dir().join(format!("tether-record-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("s/subagents/w/1")).unwrap();
        let file = dir.join("s.jsonl");
        let long = json!({ "type": "user", "promptId": "b", "toolUseResult": "x".repeat(1000) }).to_string() + "\n";
        std::fs::write(&file, line("a", typed(), 1, "x") + &line("b", given(), 2, "y") + &long.repeat(6000)).unwrap();
        let hook = |id: &str, agent: Option<&str>| json!({ "transcript_path": file, "prompt_id": id, "agent_id": agent });
        assert_eq!(kinds(&of(&hook("b", None), None).0), (Some(Kind::Persona), vec![Kind::Typed], false));
        // A fork: all of them have one name, and the newest is the last.
        std::fs::write(&file, line("f", typed(), 1, "x") + &line("f", given(), 2, "y")).unwrap();
        assert_eq!(kinds(&of(&hook("f", None), None).0), (Some(Kind::Persona), vec![Kind::Typed], true));
        // A helper has the name of the turn that started it, in its own file.
        std::fs::write(&file, line("a", given(), 1, "x") + &line("b", typed(), 2, "y")).unwrap();
        let helper = |at: &str, deep: u32| {
            std::fs::write(dir.join(format!("s/subagents/{at}.jsonl")), json!({ "type": "user", "promptId": "a", "isSidechain": true }).to_string() + "\n{\"promptId\":\"b\"}\n").unwrap();
            std::fs::write(dir.join(format!("s/subagents/{at}.meta.json")), json!({ "spawnDepth": deep }).to_string()).unwrap();
        };
        helper("agent-h1", 1);
        helper("w/1/agent-h2", 1);
        helper("agent-h3", 2);
        for (agent, kind) in [("h1", Some(Kind::Persona)), ("h2", Some(Kind::Persona)), ("h3", None), ("h4", None), ("../h1", None)] {
            assert_eq!(kinds(&of(&hook("b", Some(agent)), None).0).0, kind, "{agent}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
