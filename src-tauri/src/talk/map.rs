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
    /// The way without a word behind it, where that is another one.
    bare: Option<String>,
    /// It works also while Claude does.
    #[serde(default)]
    now: bool,
}

/// Something that is no longer safe from a version on, or up to the next look at it.
#[derive(Clone, Deserialize)]
struct Off {
    ability: String,
    from: String,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Since {
    #[serde(rename = "mod")]
    live: String,
    send_while_working: String,
    hooks_of_tools: String,
}

#[derive(Deserialize)]
struct Whole {
    version: String,
    since: Since,
    off: Vec<Off>,
    entries: Vec<Entry>,
}

struct Map {
    version: String,
    since: Since,
    off: Vec<Off>,
    by: HashMap<String, (String, Option<String>)>,
    /// Those that are sent as text: alone too, and at once.
    texts: HashMap<String, (bool, bool)>,
}

fn map() -> &'static Map {
    static MAP: OnceLock<Map> = OnceLock::new();
    MAP.get_or_init(|| {
        let whole: Whole = serde_json::from_str(include_str!("../../../compat/claude-code.json")).expect("the map of Claude Code");
        let texts = whole.entries.iter().filter(|e| e.way == "text").filter_map(|e| Some((e.id.strip_prefix("command:")?.to_string(), (e.bare.is_none(), e.now)))).collect();
        Map { version: whole.version, since: whole.since, off: whole.off, texts, by: whole.entries.into_iter().map(|e| (e.id, (e.way, e.to))).collect() }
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

/// Whether this line runs without a menu of the terminal, and then whether at once. `known`: Claude has named
/// it as a command that is none of its own. One of a later version that nobody has looked at stays there.
pub fn command(line: &str, known: bool) -> Option<bool> {
    let (name, words) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    match map().texts.get(name) {
        Some((alone, now)) => (*alone || !words.trim().is_empty()).then_some(*now),
        None => (known && !map().by.contains_key(&format!("command:{name}"))).then_some(false),
    }
}

fn numbers(version: &str) -> Vec<u64> {
    version.split('.').map(|n| n.parse().unwrap_or(0)).collect()
}

fn allows(since: &str, off: &[Off], ability: &str, version: Option<&str>) -> bool {
    version.is_some_and(|v| numbers(v) >= numbers(since) && !off.iter().any(|o| o.ability == ability && numbers(v) >= numbers(&o.from)))
}

/// The mod can be listened to in this version.
pub fn live(version: Option<&str>) -> bool {
    allows(&map().since.live, &map().off, "live", version)
}

/// Words can be put into its box and sent. In an older version the key for that may be a plain Enter, which
/// answers a question; and one of an agent can come up at any moment.
pub fn sends(version: Option<&str>) -> bool {
    allows(&map().since.send_while_working, &map().off, "fill", version)
}

/// It takes the hooks of `hears`. An older one says that its settings are damaged, asks the person about it
/// before anything else, and takes none of them.
pub fn hears(version: Option<&str>) -> bool {
    allows(&map().since.hooks_of_tools, &map().off, "hears", version)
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
    fn what_a_command_needs() {
        assert_eq!([command("/model opus", false), command("/compact", false), command("/compact the end", false)], [Some(true), Some(false), Some(false)]);
        // a menu, a panel, one that leaves, and one that is gone
        for line in ["/model", "/model  ", "/permissions", "/logout", "/vim", "/status", "/of-tomorrow"] {
            assert_eq!(command(line, false), None, "{line}");
        }
        assert_eq!([command("/mine all", true), command("/logout", true), command("/model", true)], [Some(false), None, None]);
    }

    #[test]
    fn what_a_version_can_do() {
        assert!(live(Some("2.1.333")) && !live(Some("2.1.99")) && !live(None));
        assert!(sends(Some("2.1.339")) && !sends(Some("2.1.338")) && !sends(None));
        assert!(hears(Some("2.1.358")) && !hears(Some("2.1.100")) && !hears(None));
        let off = [Off { ability: "fill".into(), from: "3.0.0".into() }];
        let can = |ability: &str, v: &str| allows("2.0.0", &off, ability, Some(v));
        assert!(can("fill", "2.9.9") && !can("fill", "3.0.0") && !can("fill", "3.1.0") && can("live", "3.1.0"));
    }

    #[test]
    fn versions_are_numbers() {
        assert!(newer("2.1.1000") && newer("3.0.0") && !newer("2.1.99") && !newer(&map().version));
    }
}
