//! A question beside the talk, as /btw in Claude Code: a copy of the talk answers it, and nothing of it stays in the
//! session. The mod asks it, so no key is pressed, and it may be asked at any time, also while Claude works or asks.
//! The copy does not know the questions beside the talk that came before.

use std::time::Duration;

use serde_json::{json, Value};

use super::door::Doors;
use super::lists::OLD_MOD;

const WITHIN: Duration = Duration::from_secs(5);
/// So long one request waits for the answer. The page asks again.
const WAITS: Duration = Duration::from_secs(20);
const MOST: usize = 20_000;

/// Claude Code's own /btw says the same to its copy, in other words.
fn whole(question: &str) -> String {
    format!(
        "This is a question of the user beside your work. Answer it from what this conversation already says, once and in full. \
You have no tools for it, so write no tool calls and do not say that you will look something up; say it when you do not know. \
Your work goes on without it, and nothing in it changes.\n\nThe question:\n{question}"
    )
}

fn is_id(id: &str) -> bool {
    (1..=40).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Asks it. The answer comes later, under this `id`.
pub fn ask(doors: &Doors, tab: &str, id: &str, question: &str) -> Result<(), String> {
    let question = crate::pty::pasteable(question);
    let question = question.trim();
    if !is_id(id) || question.is_empty() {
        return Err("There is no question.".into());
    }
    if question.chars().count() > MOST {
        return Err("This question is too long.".into());
    }
    let v = doors.order(tab, json!({ "do": "beside", "name": id, "prompt": whole(question) }), WITHIN).ok_or("Claude did not take the question. Ask it in the terminal, or try once more.")?;
    match v["error"].as_str() {
        Some("unknown order") => Err(OLD_MOD.into()),
        Some("no fork") => Err("This Claude Code is too old for it here.".into()),
        Some(why) => Err(why.chars().take(300).collect()),
        None => Ok(()),
    }
}

/// The answer, or why there is none. Null: not yet.
pub fn answer(doors: &Doors, tab: &str, id: &str) -> Value {
    let Some(v) = doors.beside(tab, id, WAITS) else { return Value::Null };
    if let Some(text) = v["text"].as_str().filter(|t| !t.trim().is_empty()) {
        return json!({ "text": text });
    }
    json!({ "why": match v["why"].as_str().unwrap_or_default() {
        "nothing-to-fork" => "Claude has not answered anything in this session yet, so there is nothing to ask about.".to_string(),
        "empty-reply" | "" => "Claude gave no answer.".into(),
        "aborted" => "The question was stopped.".into(),
        "api-error" => "Claude could not be reached, or did not take the question.".into(),
        "gone" => "This session ended before the answer came.".into(),
        why => format!("There is no answer: {}", why.chars().take(300).collect::<String>()),
    } })
}

pub fn step(doors: &Doors, tab: &str, id: &str, question: Option<&str>) -> Result<Value, String> {
    match question {
        Some(q) => ask(doors, tab, id, q).map(|()| Value::Null),
        None => Ok(answer(doors, tab, id)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_question_is_asked() {
        let doors = Doors::default();
        for (id, q) in [("", "x"), ("a b", "x"), ("../x", "x"), ("a1", " \n"), ("a1", "")] {
            assert_eq!(ask(&doors, "1", id, q), Err("There is no question.".into()));
        }
        assert!(ask(&doors, "1", "a1", &"x".repeat(MOST + 1)).unwrap_err().contains("too long"));
        assert!(ask(&doors, "1", "a1", "Why?").unwrap_err().contains("did not take"), "nobody is there");
        assert_eq!(answer(&doors, "1", "a1")["why"], "This session ended before the answer came.");
        assert!(whole("Why?").ends_with("The question:\nWhy?"));
    }
}
