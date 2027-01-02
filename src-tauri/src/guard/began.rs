//! The sessions that a persona started, and the terminals they run in. That belongs to a session however often it
//! comes back: after a crash, a limit or an update, under another account, and on another machine. One rule for all
//! of it: a session is a persona's when its id stands here or its terminal does, and each that is known marks the
//! other. So a new id in the same terminal is known too, and so is a session whose id nobody named when it was opened.

use std::path::Path;
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};

pub(super) const FILE: &str = "began.json";
/// With more no persona starts another one.
const MOST: usize = 2000;
pub(crate) const FULL: &str = "Tether remembers the sessions that personas started, and there are too many of them now. None is started until some of those are deleted.";
/// How a damaged one is named that was put aside, and more of them with a number. While one lies there no persona
/// starts a session.
const DAMAGED: &str = "began-damaged";
/// It may be well: another program holds it, or its disk is away.
pub(crate) const HELD: &str = "The list of the sessions that a persona started cannot be opened now, so no persona starts one.";
pub(crate) const UNREAD: &str = "Which sessions a persona started could not be read, so some may count as yours, and no persona starts one. Once you have looked at your sessions, delete what is named began-damaged in the folder of Tether.";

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
    let all = match std::fs::read_dir(dir) {
        Ok(all) => all,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(_) => return Err(HELD.into()),
    };
    for one in all {
        if one.map_err(|_| HELD)?.file_name().to_string_lossy().starts_with(DAMAGED) {
            return Err(UNREAD.into());
        }
    }
    Ok(())
}

pub(crate) fn read(dir: &Path) -> Result<Began, String> {
    match text(dir)? {
        Some(text) => serde_json::from_slice(&text).map_err(|_| UNREAD.into()),
        None => Ok(Began::default()),
    }
}

/// None: there is no list yet. On Windows a virus scanner can hold it for a moment.
fn text(dir: &Path) -> Result<Option<Vec<u8>>, String> {
    for again in [true, true, true, true, false] {
        match std::fs::read(dir.join(FILE)) {
            Ok(text) => return Ok(Some(text)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) if again => std::thread::sleep(std::time::Duration::from_millis(40)),
            Err(_) => {}
        }
    }
    Err(HELD.into())
}

/// A name that no older damaged one has.
fn aside(dir: &Path) -> std::path::PathBuf {
    let name = |n: u32| dir.join(if n == 1 { format!("{DAMAGED}.json") } else { format!("{DAMAGED}-{n}.json") });
    let free = |p: &std::path::PathBuf| std::fs::symlink_metadata(p).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
    (1..).map(name).find(free).unwrap_or_else(|| name(1))
}

/// Not of all when the list cannot be read: that would hit the person's own. No persona starts one then.
pub(crate) fn has(dir: &Path, session: &str) -> bool {
    read(dir).is_ok_and(|b| b.sessions.iter().any(|s| s == session))
}

fn change(dir: &Path, f: impl FnOnce(&mut Began) -> Result<(), String>) -> Result<(), String> {
    let _one = WRITES.lock().unwrap_or_else(PoisonError::into_inner);
    let mut now = match text(dir)?.map(|t| serde_json::from_slice(&t)) {
        None => Began::default(),
        Some(Ok(now)) => now,
        // It is kept for the person. What Tether still knows of the terminals is written down again.
        Some(Err(_)) => {
            std::fs::rename(dir.join(FILE), aside(dir)).map_err(|e| format!("{UNREAD} ({e})"))?;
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
        assert_eq!((has(&d, "e"), std::fs::read_to_string(d.join("began-damaged.json")).unwrap().as_str()), (true, "x"));
        // A second one does not take the place of the first.
        std::fs::write(d.join(FILE), "y").unwrap();
        add(&d, "f").unwrap();
        let aside = |name: &str| std::fs::read_to_string(d.join(name)).unwrap();
        assert_eq!((aside("began-damaged.json"), aside("began-damaged-2.json")), ("x".into(), "y".into()));
        std::fs::remove_file(d.join("began-damaged.json")).unwrap();
        assert_eq!(room(&d, |_| true), Err(UNREAD.into()));
        std::fs::remove_file(d.join("began-damaged-2.json")).unwrap();
        assert_eq!(room(&d, |_| true), Ok(()));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_list_that_only_cannot_be_opened_stays_where_it_is() {
        let d = std::env::temp_dir().join(format!("tether-began-held-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        // A folder in its place cannot be read as a file, on any system.
        std::fs::create_dir_all(d.join(FILE)).unwrap();
        assert_eq!((add(&d, "a"), whole(&d), room(&d, |_| true)), (Err(HELD.into()), Err(HELD.into()), Err(HELD.into())));
        assert!(d.join(FILE).is_dir() && std::fs::read_dir(&d).unwrap().count() == 1, "nothing was put aside");
        std::fs::remove_dir(d.join(FILE)).unwrap();
        add(&d, "a").unwrap();
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let hold = || std::fs::OpenOptions::new().read(true).share_mode(0).open(d.join(FILE)).unwrap();
            let held = hold();
            assert_eq!(add(&d, "b"), Err(HELD.into()));
            drop(held);
            assert!(has(&d, "a") && whole(&d).is_ok());
            // Held for a moment only: nobody notices.
            let held = hold();
            let other = std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(60));
                drop(held);
            });
            add(&d, "b").unwrap();
            other.join().unwrap();
            assert!(has(&d, "a") && has(&d, "b"));
        }
        std::fs::remove_dir_all(d).unwrap();
    }
}
