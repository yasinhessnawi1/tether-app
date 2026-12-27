//! How a session hears of news without a key pressed: when a turn begins, between two steps of it, and at its end.
//!
//! Claude asks the tools of Tether at these moments (`with`), in the program that runs beside each session
//! anyway, so it costs a few milliseconds. What it hears is only that there is something to read. Nothing
//! that stands at the prompt is touched, and nothing is answered for the person. A session that has begun
//! before an update of Tether does not ask, nor does one of an older
//! Claude Code. Those are told at their prompt, as is one that rests.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use serde_json::{json, Value};

use crate::pty::PtyManager;
use crate::ssh::run_with_timeout;
use crate::{goahead, room, shelf, util};

/// What Claude calls at these moments. It is in no list of tools, and does nothing for who calls it otherwise.
pub const TOOL: &str = "hook";
/// Seconds. Tether answers at once or not at all.
const WITHIN: u32 = 5;
const BEGIN: &str = "UserPromptSubmit";
const STEP: &str = "PostToolBatch";
const END: &str = "Stop";

/// Puts them beside the hooks that Tether gives a session already, for `claude --settings`. Only for a Claude
/// Code that knows them, see `talk::map::hears`.
pub fn with(hooks: &mut Value) {
    for event in [BEGIN, STEP, END] {
        let mut input = json!({ "event": event, "agent": "${agent_id}" });
        match event {
            BEGIN => input["session"] = json!("${session_id}"),
            END => {
                (input["active"], input["last"]) = (json!("${stop_hook_active}"), json!("${last_assistant_message}"));
                // What still runs beside the prompt, for the page. An older Claude Code leaves it empty.
                input["tasks"] = json!("${background_tasks}");
            }
            _ => {}
        }
        hooks[event] = json!([{ "hooks": [{ "type": "mcp_tool", "server": room::NAME, "tool": TOOL, "timeout": WITHIN, "input": input }] }]);
    }
}

pub fn without(hooks: &mut Value) {
    if let Some(all) = hooks.as_object_mut() {
        all.retain(|event, groups| {
            // The guard has one at the begin of a turn too.
            let Some(groups) = groups.as_array_mut().filter(|_| [BEGIN, STEP, END].contains(&event.as_str())) else { return true };
            groups.retain(|g| g["hooks"][0]["type"] != "mcp_tool");
            !groups.is_empty()
        });
    }
}

/// When a session can hear something.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Moment {
    /// It was given something to do.
    Begin,
    Step,
    /// `asks`: the answer that ends here asks the person something.
    End { asks: bool },
}

/// The conversation that a turn begins in. It is another one after a /clear.
pub fn session(what: &Value) -> Option<&str> {
    let id = what["session"].as_str().filter(|_| what["op"] == TOOL)?;
    (!id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')).then_some(id)
}

/// None: this is no moment to say something.
fn moment(what: &Value) -> Option<Moment> {
    let said = |k: &str| what[k].as_str().unwrap_or_default();
    // An agent of the session is not the session.
    if !said("agent").is_empty() {
        return None;
    }
    match said("event") {
        BEGIN => Some(Moment::Begin),
        STEP => Some(Moment::Step),
        // Once for each turn, or it would never end.
        END if said("active") == "false" => Some(Moment::End { asks: goahead::go_ahead(said("last")).is_some() }),
        _ => None,
    }
}

/// None: Claude asks for something else. `room`: what the session in this terminal hears of its rooms now, see
/// `Room::tells`.
pub fn take(ptys: &PtyManager, tab: Option<&str>, what: &Value, room: impl Fn(&str, Moment) -> Option<&'static str>) -> Option<(String, bool)> {
    if what["op"] != TOOL {
        return None;
    }
    if let Some(tab) = tab.filter(|t| what["event"] == END && what["agent"].as_str().unwrap_or_default().is_empty() && ptys.note(t).is_some()) {
        ptys.work().turn_over(tab, &what["tasks"], crate::shelf::now(), |t| ptys.note(t).is_some());
    }
    let news = tab.zip(moment(what)).map(|(tab, at)| {
        // It works, whatever the files say: they may lag, or not be written on a full disk.
        if at == Moment::Step {
            ptys.steps(tab);
        }
        let mut news: Vec<&str> = room(tab, at).into_iter().collect();
        // An answer of the person is for this session alone. One that begins was told of it at its prompt.
        if at != Moment::Begin && ptys.shelf().tells(ptys, tab) {
            news.push(shelf::NEWS);
        }
        news.join(" ")
    });
    let told = news.filter(|n| !n.is_empty()).map(|n| json!({ "hookSpecificOutput": { "hookEventName": what["event"], "additionalContext": n } }));
    Some((told.unwrap_or_else(|| json!({})).to_string(), false))
}

/// `claude --version` prints such as "2.1.335 (Claude Code)", and this is the number. Asked once for each
/// Claude Code that is installed. Also waits for the login shell's environment, so that the start itself
/// does not.
pub fn claude_version(account: Option<&str>) -> Result<String, String> {
    static ASKED: Mutex<Option<HashMap<PathBuf, (SystemTime, String)>>> = Mutex::new(None);
    let bin = PathBuf::from(util::claude_bin());
    let changed = std::fs::metadata(&bin).and_then(|m| m.modified()).map_err(|_| "Claude Code was not found on this computer.")?;
    let env = util::claude_env(account);
    let mut asked = ASKED.lock().unwrap_or_else(|p| p.into_inner());
    let asked = asked.get_or_insert_default();
    if let Some((_, said)) = asked.get(&bin).filter(|(at, _)| *at == changed) {
        return Ok(said.clone());
    }
    let mut cmd = Command::new(&bin);
    cmd.arg("--version").env_clear().envs(env).current_dir("/");
    let (ok, out, _) = run_with_timeout(cmd, None, Duration::from_secs(15)).map_err(|e| format!("Claude Code does not start: {e}"))?;
    if !ok {
        return Err("Claude Code does not say which version it is.".into());
    }
    let said = String::from_utf8_lossy(&out).split_whitespace().next().unwrap_or_default().to_string();
    asked.insert(bin, (changed, said.clone()));
    Ok(said)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(event: &str, agent: &str, active: &str, last: &str) -> Value {
        json!({ "op": TOOL, "event": event, "agent": agent, "active": active, "last": last })
    }

    #[test]
    fn a_session_hears_between_steps_and_once_at_the_end() {
        assert_eq!(moment(&at("PostToolBatch", "", "", "")), Some(Moment::Step));
        assert_eq!(moment(&at("UserPromptSubmit", "", "", "")), Some(Moment::Begin));
        assert_eq!(moment(&at("PostToolBatch", "a7ac", "", "")), None, "an agent of it");
        assert_eq!(moment(&at("Stop", "", "false", "All is done.")), Some(Moment::End { asks: false }));
        assert_eq!(moment(&at("Stop", "", "true", "All is done.")), None, "it goes on for news already");
        assert_eq!(moment(&at("Stop", "", "", "All is done.")), None, "one that does not say it could go on for ever");
        assert_eq!(moment(&at("Stop", "", "false", "All is done. Shall I merge it?")), Some(Moment::End { asks: true }));
        assert_eq!(moment(&at("PreToolUse", "", "", "")), None);
    }

    #[test]
    fn what_it_hears() {
        let p = PtyManager::default();
        let asked = std::cell::RefCell::new(Vec::new());
        let hear = |what: &Value, tab: Option<&str>, there: bool| {
            let said = take(&p, tab, what, |t, at| {
                asked.borrow_mut().push((t.to_string(), at));
                there.then_some(room::NEWS)
            });
            said.map(|(text, wrong)| (serde_json::from_str::<Value>(&text).unwrap(), wrong))
        };
        assert_eq!(hear(&json!({ "op": "read" }), Some("pty-1"), true), None);
        let step = at("PostToolBatch", "", "", "");
        let told = json!({ "hookSpecificOutput": { "hookEventName": "PostToolBatch", "additionalContext": room::NEWS } });
        assert_eq!(hear(&step, Some("pty-1"), true), Some((told, false)));
        assert_eq!(hear(&step, Some("pty-1"), false), Some((json!({}), false)));
        assert_eq!(hear(&step, None, true), Some((json!({}), false)));
        hear(&at("Stop", "", "false", "Shall I merge it?"), Some("pty-1"), false);
        hear(&at("Stop", "", "true", ""), Some("pty-1"), true);
        assert_eq!(*asked.borrow(), [("pty-1".to_string(), Moment::Step), ("pty-1".into(), Moment::Step), ("pty-1".into(), Moment::End { asks: true })]);
    }

    #[test]
    fn what_runs_beside_it_is_asked_for_and_changes_nothing_said_to_claude() {
        let mut hooks = json!({});
        with(&mut hooks);
        assert_eq!(hooks[END][0]["hooks"][0]["input"]["tasks"], "${background_tasks}");
        assert!(hooks[STEP][0]["hooks"][0]["input"].get("tasks").is_none());
        let p = PtyManager::default();
        for tasks in [json!("[]"), json!("no list"), json!(5), Value::Null] {
            let mut end = at("Stop", "", "false", "Done.");
            end["tasks"] = tasks;
            assert_eq!(take(&p, Some("pty-1"), &end, |_, _| None), Some(("{}".into(), false)));
        }
    }

    #[test]
    fn the_conversation_is_known_when_a_turn_begins() {
        let mut hooks = json!({ "PermissionRequest": [] });
        with(&mut hooks);
        assert_eq!(hooks[BEGIN][0]["hooks"][0]["input"], json!({ "event": BEGIN, "agent": "${agent_id}", "session": "${session_id}" }));
        assert!(hooks[STEP].is_array() && hooks[END].is_array());
        without(&mut hooks);
        assert_eq!(hooks, json!({ "PermissionRequest": [] }));
        assert_eq!(session(&json!({ "op": TOOL, "session": "11aa-22" })), Some("11aa-22"));
        for no in [json!({ "op": "read", "session": "a" }), json!({ "op": TOOL, "session": "a b" }), json!({ "op": TOOL })] {
            assert_eq!(session(&no), None);
        }
    }
}
