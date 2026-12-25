//! `tether --persona-hook`: Claude runs it in a persona's session when something happens there. It
//! hands what Claude says to the door and prints what comes back. It knows nothing itself.

use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

use serde_json::{json, Value};

use super::door;

const PROMPT: &str = "UserPromptSubmit";

/// The hooks of a persona, and the seconds Claude gives each of them.
pub const EVENTS: [(&str, u64); 6] = [("SessionStart", 10), (PROMPT, 8), ("MessageDisplay", 2), ("Stop", 10), ("Interrupt", 5), ("StopFailure", 10)];

/// Less than Claude waits, so that there is always an answer.
fn within(event: &str) -> Duration {
    let all = EVENTS.iter().find(|(e, _)| *e == event).map_or(2, |(_, s)| *s);
    Duration::from_secs(if all > 2 { all - 2 } else { 1 })
}

/// What Claude is told. A prompt nobody could look at does not go through; everything else goes on
/// as if there were no hook. Never a word at `Stop`: Claude would go on by itself.
fn told(event: &str, heard: Option<Result<Value, String>>) -> Option<Value> {
    let why = match heard {
        Some(Ok(Value::Null)) => return None,
        Some(Ok(out)) => return Some(out),
        Some(Err(why)) => why,
        None => "Tether does not answer.".into(),
    };
    let block = json!({ "decision": "block", "reason": why, "hookSpecificOutput": { "hookEventName": PROMPT, "suppressOriginalPrompt": true } });
    (event == PROMPT).then_some(block)
}

/// `door`: the path that stands on the command line.
pub fn run(door: &Path) -> i32 {
    let mut said = Vec::new();
    let read = std::io::stdin().take(door::MOST / 2).read_to_end(&mut said);
    let what = read.ok().and_then(|_| serde_json::from_slice::<Value>(&said).ok());
    // Not a hook, or longer than anything a person writes. At a prompt Claude takes this for a no.
    let Some(what) = what else { return 1 };
    let event = what["hook_event_name"].as_str().unwrap_or_default().to_string();
    let heard = door::ask(door, json!({ "from": "hook", "in": what }), within(&event));
    if let Some(out) = told(&event, heard) {
        let _ = std::io::stdout().write_all(out.to_string().as_bytes());
    }
    0
}

/// `tether --status-line persona`: saves what is used of the account, as for every session, and tells
/// Tether what this talk has cost. The line that the person has set is not run, and nothing is shown.
pub fn status(door: &Path) -> i32 {
    if let Some((_, status, _)) = crate::limits::heard() {
        door::ask(door, json!({ "from": "status", "in": counted(&status) }), Duration::from_secs(1));
    }
    0
}

fn counted(status: &Value) -> Value {
    json!({ "session_id": status["session_id"], "cost": status["cost"]["total_cost_usd"], "tokens": status["context_window"]["total_input_tokens"] })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stop_hook_never_makes_it_go_on() {
        for heard in [None, Some(Err("no".into())), Some(Ok(Value::Null))] {
            for (event, _) in EVENTS.iter().filter(|(e, _)| *e != PROMPT) {
                assert_eq!(told(event, heard.clone()), None, "{event}");
            }
        }
    }

    #[test]
    fn a_prompt_nobody_looked_at_is_held_back_and_not_shown_again() {
        let out = told(PROMPT, None).unwrap();
        assert_eq!(out, json!({ "decision": "block", "reason": "Tether does not answer.", "hookSpecificOutput": { "hookEventName": "UserPromptSubmit", "suppressOriginalPrompt": true } }));
        assert_eq!(told(PROMPT, Some(Err("Another talk.".into()))).unwrap()["reason"], "Another talk.");
        let ok = json!({ "hookSpecificOutput": {} });
        assert_eq!(told(PROMPT, Some(Ok(ok.clone()))), Some(ok));
    }

    #[test]
    fn of_the_status_only_three_things_are_passed_on() {
        let said = json!({ "session_id": "a", "cwd": "/x", "cost": { "total_cost_usd": 0.12, "total_duration_ms": 5 }, "context_window": { "total_input_tokens": 18000 }, "transcript_path": "/y" });
        assert_eq!(counted(&said), json!({ "session_id": "a", "cost": 0.12, "tokens": 18000 }));
        assert_eq!(counted(&Value::Null), json!({ "session_id": null, "cost": null, "tokens": null }));
    }

    #[test]
    fn there_is_an_answer_before_claude_stops_waiting() {
        for (event, most) in EVENTS {
            assert!(within(event) < Duration::from_secs(most), "{event}");
        }
        assert_eq!((within(PROMPT).as_secs(), within("MessageDisplay").as_secs()), (6, 1));
    }
}
