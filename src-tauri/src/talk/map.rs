//! What Tether knows of Claude Code: `compat/claude-code.json`, the same list the watch compares with a
//! new version. What it does not name is shown as it is, and brings up the terminal where it asks.

use std::collections::HashMap;
use std::sync::OnceLock;

use serde::Deserialize;

#[derive(Deserialize)]
struct Entry {
    id: String,
    way: String,
    to: Option<String>,
}

#[derive(Deserialize)]
struct Whole {
    version: String,
    entries: Vec<Entry>,
}

struct Map {
    version: String,
    by: HashMap<String, (String, Option<String>)>,
}

fn map() -> &'static Map {
    static MAP: OnceLock<Map> = OnceLock::new();
    MAP.get_or_init(|| {
        let whole: Whole = serde_json::from_str(include_str!("../../../compat/claude-code.json")).expect("the map of Claude Code");
        Map { version: whole.version, by: whole.entries.into_iter().map(|e| (e.id, (e.way, e.to))).collect() }
    })
}

/// How a tool is shown. One that is not in the map gets the general form.
pub fn shape(tool: &str) -> &'static str {
    map().by.get(&format!("tool:{tool}")).and_then(|(_, to)| to.as_deref()).unwrap_or("general")
}

/// Whether a kind of line in the transcript is known, shown or not.
pub fn knows_row(kind: &str) -> bool {
    map().by.contains_key(&format!("row:{kind}"))
}

/// A card can answer this. What Claude waits for and nobody here knows belongs to the terminal.
pub fn card_for(waits_for: &str) -> bool {
    map().by.get(&format!("waiting:{waits_for}")).is_some_and(|(way, _)| way == "card")
}

fn numbers(version: &str) -> Vec<u64> {
    version.split('.').map(|n| n.parse().unwrap_or(0)).collect()
}

/// This Claude Code is newer than the one the map was made for.
pub fn newer(version: &str) -> bool {
    numbers(version) > numbers(&map().version)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_known_and_what_is_not() {
        assert_eq!((shape("Bash"), shape("Edit"), shape("mcp__some__thing")), ("command", "change", "general"));
        assert!(card_for("permission prompt") && card_for("input needed"));
        assert!(!card_for("dialog open") && !card_for("sandbox request") && !card_for("something of tomorrow"));
        assert!(knows_row("attachment/date") && knows_row("mode") && !knows_row("attachment/of-tomorrow"));
    }

    #[test]
    fn versions_are_numbers() {
        assert!(newer("2.1.1000") && newer("3.0.0") && !newer("2.1.99") && !newer(&map().version));
    }
}
