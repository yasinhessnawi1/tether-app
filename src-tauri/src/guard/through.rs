//! What a right let through, so that the person can read it. The guard of the session writes it before the
//! command runs, also when no Tether is there, and what cannot be written down does not go.
//!
//! It says what was let through, and not that it arrived: Claude or Git may still have stopped it.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;

use serde::{Deserialize, Serialize};

pub(super) const FILE: &str = "let-through.jsonl";
pub(super) const UNMARKED: &str = "unmarked";
const MOST_UNMARKED: usize = 50;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Through {
    pub at: u64,
    pub project: String,
    /// "push", "pull" for a pull request, "merge" or "deploy". "unmarked": it waited, as the person has not said where
    /// `of` goes.
    pub what: String,
    pub repo: String,
    pub branch: String,
    pub commit: String,
    pub of: String,
    pub folder: String,
    pub session: String,
}

/// What stands there of one project.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Passed {
    /// The newest first.
    pub last: Vec<Through>,
    pub all: usize,
    /// Lines that nobody can read. Then something else has written there.
    pub odd: usize,
    /// What sessions wanted and what waited because it is not marked, each once.
    pub unmarked: Vec<String>,
}

/// False: not all of it stands there.
pub(super) fn note(dir: &Path, all: &[Through]) -> bool {
    let text: String = all.iter().filter_map(|t| serde_json::to_string(t).ok()).map(|l| l + "\n").collect();
    let mut how = OpenOptions::new();
    how.append(true).create(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut how, 0o600);
    // In one piece, as another session may write at the same moment.
    how.open(dir.join(FILE)).and_then(|mut f| f.write_all(text.as_bytes()).and_then(|()| f.sync_data())).is_ok()
}

/// Err: the file is there and cannot be read.
pub fn passed(dir: &Path, project: &str, most: usize) -> Result<Passed, String> {
    let text = match std::fs::read(dir.join(FILE)) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Passed::default()),
        Err(e) => return Err(format!("What was let through cannot be read: {e}")),
    };
    let mut said = Passed::default();
    for line in text.split(|b| *b == b'\n').rev().filter(|l| !l.is_empty()) {
        match serde_json::from_slice::<Through>(line) {
            Ok(t) if t.at == 0 => said.odd += 1,
            Ok(t) if t.project == project && t.what == UNMARKED => {
                if said.unmarked.len() < MOST_UNMARKED && !t.of.is_empty() && !said.unmarked.contains(&t.of) {
                    said.unmarked.push(t.of);
                }
            }
            Ok(t) if t.project == project => {
                said.all += 1;
                if said.last.len() < most {
                    said.last.push(t);
                }
            }
            Ok(_) => {}
            Err(_) => said.odd += 1,
        }
    }
    Ok(said)
}
