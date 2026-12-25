//! What Tether puts before a talk and before each turn. Tether writes it, never a session: what
//! comes from outside stands in it as one JSON string under "reported".

use super::said;

const MAY: &str = "  may do now: read, talk and keep the list. Work goes through the sessions.";

/// Once, before the first turn. `note`: from the end of the last talk.
pub fn start(note: Option<&said::Reported>, now: u64) -> String {
    let mut out = vec!["tether".to_string(), format!("  now: {}", said::clock(now)), MAY.into()];
    out.extend(note.and_then(|n| serde_json::to_string(n).ok()).map(|n| format!("  reported: {n}")));
    out.join("\n")
}

/// Before a turn. Nobody can speak in the tab yet, so nobody can say who it was.
pub fn turn(now: u64) -> String {
    format!("tether\n  speaker: unknown\n  now: {}\n{MAY}", said::clock(now))
}
