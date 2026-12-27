//! The sessions that a persona started, by Claude's own names for them. That belongs to a session however often it
//! comes back: after a crash, a limit or an update, under another account, and on another machine.

use std::path::Path;
use std::sync::{Mutex, PoisonError};

const FILE: &str = "began.json";
const MOST: usize = 1000;

static WRITES: Mutex<()> = Mutex::new(());

/// None: it is there and cannot be read.
pub(crate) fn all(dir: &Path) -> Option<Vec<String>> {
    match std::fs::read(dir.join(FILE)) {
        Ok(text) => serde_json::from_slice(&text).ok(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Vec::new()),
        Err(_) => None,
    }
}

/// Where nobody can say it any more, each may be one: that only makes it stricter.
pub(crate) fn has(dir: &Path, session: &str) -> bool {
    all(dir).is_none_or(|all| all.iter().any(|s| s == session))
}

pub(crate) fn add(dir: &Path, session: &str) -> Result<(), String> {
    let _one = WRITES.lock().unwrap_or_else(PoisonError::into_inner);
    // One that cannot be read stays as it is, and counts for all.
    let Some(mut all) = all(dir) else { return Ok(()) };
    if session.is_empty() || all.iter().any(|s| s == session) {
        return Ok(());
    }
    all.push(session.into());
    let more = all.len().saturating_sub(MOST);
    all.drain(..more);
    crate::peer::store::write_private(&dir.join(FILE), &serde_json::to_vec(&all).unwrap_or_default())
}
