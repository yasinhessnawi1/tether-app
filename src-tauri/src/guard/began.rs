//! The sessions that a persona started, and the terminals they run in. That belongs to a session however often it
//! comes back: after a crash, a limit or an update, under another account, and on another machine. One rule for all
//! of it: a session is a persona's when its id stands here or its terminal does, and each that is known marks the
//! other. So a new id in the same terminal is known too, and so is a session whose id nobody named when it was opened.

use std::path::Path;
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};

const FILE: &str = "began.json";
/// With more no persona starts another one.
const MOST: usize = 2000;
pub(crate) const FULL: &str = "Tether remembers the sessions that personas started, and there are too many of them now. None is started until some of those are deleted.";
/// One that could not be read. While it lies there no persona starts a session.
const DAMAGED: &str = "began-damaged.json";
pub(crate) const UNREAD: &str = "Which sessions a persona started could not be read, so some may count as yours, and no persona starts one. Once you have looked at your sessions, delete began-damaged.json in the folder of Tether.";

static WRITES: Mutex<()> = Mutex::new(());

/// The program in a terminal, which outlasts the Tether that shows it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Program {
    pub pid: u32,
    pub born: Option<i64>,
    /// It was started so that it stops when the guard cannot run.
    pub blocks: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Began {
    pub sessions: Vec<String>,
    pub programs: Vec<Program>,
}

/// Err: some may be missing.
pub(crate) fn whole(dir: &Path) -> Result<(), String> {
    read(dir)?;
    if dir.join(DAMAGED).exists() { Err(UNREAD.into()) } else { Ok(()) }
}

pub(crate) fn read(dir: &Path) -> Result<Began, String> {
    match std::fs::read(dir.join(FILE)) {
        Ok(text) => serde_json::from_slice(&text).map_err(|_| UNREAD.into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Began::default()),
        Err(_) => Err(UNREAD.into()),
    }
}

/// Not of all when the list cannot be read: that would hit the person's own. No persona starts one then.
pub(crate) fn has(dir: &Path, session: &str) -> bool {
    read(dir).is_ok_and(|b| b.sessions.iter().any(|s| s == session))
}

fn change(dir: &Path, f: impl FnOnce(&mut Began) -> Result<(), String>) -> Result<(), String> {
    let _one = WRITES.lock().unwrap_or_else(PoisonError::into_inner);
    let mut now = match read(dir) {
        Ok(now) => now,
        // It is kept for the person. What Tether still knows of the terminals is written down again.
        Err(_) => {
            std::fs::rename(dir.join(FILE), dir.join(DAMAGED)).map_err(|e| format!("{UNREAD} ({e})"))?;
            Began::default()
        }
    };
    let before = now.clone();
    f(&mut now)?;
    if now == before {
        return Ok(());
    }
    crate::peer::store::write_private(&dir.join(FILE), &serde_json::to_vec(&now).map_err(|e| e.to_string())?)
}

/// Never refused for want of room, as it would be forgotten then: `room` is asked before one starts.
pub(crate) fn add(dir: &Path, session: &str) -> Result<(), String> {
    // As Claude names them, see `moving::Step::Place`.
    if session.is_empty() || session.len() > 64 || !session.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') {
        return Err("a session with a name that is none".into());
    }
    change(dir, |b| {
        if !b.sessions.iter().any(|s| s == session) {
            b.sessions.push(session.into());
        }
        Ok(())
    })
}

pub(crate) fn runs(dir: &Path, program: Program) -> Result<(), String> {
    change(dir, |b| {
        if !b.programs.contains(&program) {
            b.programs.retain(|p| p.pid != program.pid && crate::os::alive(p.pid));
            b.programs.push(program);
        }
        Ok(())
    })
}

/// Whether there is room for one more. `there`: it may still be; only of one
/// that is gone for certain nothing has to be known.
pub(crate) fn room(dir: &Path, there: impl Fn(&str) -> bool) -> Result<(), String> {
    room_for(dir, MOST, there)
}

fn room_for(dir: &Path, most: usize, there: impl Fn(&str) -> bool) -> Result<(), String> {
    whole(dir)?;
    change(dir, |b| {
        if b.sessions.len() >= most {
            b.sessions.retain(|s| there(s));
        }
        if b.sessions.len() < most { Ok(()) } else { Err(FULL.into()) }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_list_forgets_only_what_is_gone_and_then_nothing_new_starts() {
        let d = std::env::temp_dir().join(format!("tether-began-full-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        for s in ["a", "b", "c"] {
            add(&d, s).unwrap();
        }
        assert_eq!(room_for(&d, 4, |_| panic!("there is room")), Ok(()));
        assert_eq!(room_for(&d, 3, |_| true), Err(FULL.into()));
        assert!(["a", "b", "c"].iter().all(|s| has(&d, s)), "none was forgotten");
        // One that is there already under a new name is known all the same.
        add(&d, "d").unwrap();
        assert!(has(&d, "a") && has(&d, "d") && room_for(&d, 3, |_| true).is_err());
        assert_eq!(room_for(&d, 3, |s| s == "a" || s == "d"), Ok(()));
        assert!(has(&d, "a") && has(&d, "d") && !has(&d, "b"));
        for bad in ["", "../x", "a b", &"a".repeat(65)] {
            assert!(add(&d, bad).is_err(), "{bad}");
        }
        std::fs::write(d.join(FILE), "x").unwrap();
        assert!(!has(&d, "a"), "the person's own are not taken for one");
        assert!(room(&d, |_| true).is_err());
        // What is known is written down again, and the damaged one is kept until the person deletes it.
        add(&d, "e").unwrap();
        assert_eq!((has(&d, "e"), std::fs::read_to_string(d.join(DAMAGED)).unwrap().as_str()), (true, "x"));
        assert_eq!(room(&d, |_| true), Err(UNREAD.into()));
        std::fs::remove_file(d.join(DAMAGED)).unwrap();
        assert_eq!(room(&d, |_| true), Ok(()));
        std::fs::remove_dir_all(d).unwrap();
    }
}
