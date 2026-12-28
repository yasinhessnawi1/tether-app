//! A persona: a Claude session of Tether's own that talks with the person about their projects, one that
//! knows all of them or one that knows a single one. It has a tab of its own and is nowhere else: not in the list of sessions, not among
//! the terminals, not on another device.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use serde::de::DeserializeOwned;
use serde::Serialize;

use crate::os::{self, Text};
use crate::peer::store::write_private;
use crate::pty::PtyManager;
use crate::{machines, sessions, ssh, util};

mod accepted;
pub mod acts;
pub mod answers;
pub mod awake;
pub mod block;
pub mod bounds;
pub mod budget;
pub mod character;
pub mod counting;
#[cfg(feature = "gui")]
pub mod commands;
#[cfg(unix)]
pub mod door;
#[cfg(unix)]
pub mod hook;
pub mod forget;
pub mod list;
pub mod keepers;
mod memory;
pub mod notes;
pub mod overview;
mod passed;
pub mod projects;
pub mod rights;
pub mod said;
pub mod speak;
#[cfg(unix)]
pub mod start;
pub mod tab;
pub mod talk;
#[cfg(unix)]
pub mod tools;
#[cfg_attr(windows, allow(dead_code))]
mod which;
pub mod who;

pub use who::{Id, ProjectId};

/// `PtySpec::kind` of its terminal.
pub const KIND: &str = "persona";
/// Its files, in Tether's own folder.
pub const PLACE: &str = "persona";
/// Where its sessions run, on any computer that has a Tether.
const ANYWHERE: &str = "/tether/persona/home";

pub fn dir() -> PathBuf {
    machines::config_dir().join(PLACE)
}

/// The folder its sessions run in. Nothing is ever put there.
pub fn home_dir() -> PathBuf {
    dir().join("home")
}

/// The folders of its sessions, to look many others up against.
pub struct Home(Vec<String>);

impl Home {
    pub fn now() -> Home {
        let at = home_dir();
        // Claude writes down the real path, which is another one behind a link.
        let real = os::canonical(&at).or_else(|_| os::canonical(machines::config_dir()).map(|d| d.join(PLACE).join("home")));
        Home([Some(at), real.ok()].into_iter().flatten().map(|p| tidy(&p.text())).collect())
    }

    /// This is its folder, or lies in it.
    pub fn has(&self, cwd: &str) -> bool {
        let cwd = tidy(cwd);
        let lies = |at: &str| cwd.strip_prefix(at).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
        self.0.iter().any(|h| lies(h)) || cwd.ends_with(ANYWHERE) || cwd.contains(&format!("{ANYWHERE}/"))
    }

    /// Claude keeps what belongs to its folder under this name.
    pub fn has_project(&self, folder: &str) -> bool {
        self.0.iter().any(|h| sessions::encode_cwd(h) == folder)
    }
}

fn tidy(p: &str) -> String {
    os::slashes(p).trim_end_matches('/').to_string()
}

pub fn is_home(cwd: &str) -> bool {
    Home::now().has(cwd)
}

/// The same for a folder that somebody wants to open, which may be named by a link or with `..`.
pub fn leads_home(machine: &str, cwd: &str) -> bool {
    let cwd = util::expand_tilde(cwd);
    is_home(&cwd) || (ssh::is_local(machine) && os::canonical(&cwd).is_ok_and(|p| is_home(&p.text())))
}

/// On only when the file says so. Missing, unreadable or anything else is off.
pub fn is_on(dir: &Path) -> bool {
    std::fs::read_to_string(dir.join("on")).is_ok_and(|t| t.trim() == "on")
}

/// What stands in one of its files. A missing one is empty. One that cannot be read is said in words
/// and stays as it is: it may hold what the person chose.
fn read<T: Default + DeserializeOwned>(file: &Path) -> Result<T, String> {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let bytes = match std::fs::read(file) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(T::default()),
        Err(e) => return Err(format!("{name} could not be read: {e}")),
    };
    let broken = |why: String| format!("{name} is damaged and was left as it is: {why}");
    let v: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| broken(e.to_string()))?;
    if !v.is_object() {
        return Err(broken("it holds something else".into()));
    }
    serde_json::from_value(v).map_err(|e| broken(e.to_string()))
}

/// One that cannot be looked at now is not missing.
fn is_there(at: &Path) -> Result<bool, String> {
    at.try_exists().map_err(|e| format!("{} could not be looked at: {e}", at.file_name().unwrap_or_default().to_string_lossy()))
}

fn write<T: Serialize>(file: &Path, what: &T) -> Result<(), String> {
    write_private(file, &serde_json::to_vec_pretty(what).map_err(|e| e.to_string())?)
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// What it takes from the rest of Tether.
#[cfg_attr(windows, allow(dead_code))]
struct Means {
    /// This program, which Claude runs for the hooks and the tools.
    exe: String,
    look: Box<dyn Fn() -> overview::Sources + Send + Sync>,
}

#[cfg_attr(windows, allow(dead_code))]
struct Inner {
    /// Terminals of its own, which nothing else in Tether has: no list, count, update or paired
    /// device can meet them. So they also have to be ended here, at every way out.
    hidden: PtyManager,
    /// Of `starting`, this and `gone`, the ones that are held together are taken in this order.
    awake: Mutex<HashMap<Id, awake::Awake>>,
    /// One start at a time.
    starting: Mutex<()>,
    /// The terminals of those that ended by themselves, until the next start.
    gone: Mutex<HashMap<Id, String>>,
    /// Raised by every end, so that a start under way notices it.
    ends: AtomicU64,
    means: OnceLock<Means>,
    /// What the person agreed to, once it is read.
    accepted: Mutex<Option<accepted::Accepted>>,
    /// Up to this generation what was forgotten is out of it.
    scrubbed: AtomicUsize,
    /// What was forgotten, and how its file stood then. Taken last, and nothing else while it is held.
    forgotten: Mutex<Option<forget::Read>>,
    /// The wishes of the person as each of them was told last. Taken alone.
    wished: Mutex<HashMap<Id, String>>,
    /// Held from reading a file until it is written again. Before `memory` and `talks`, when they are held too.
    files: Mutex<()>,
    /// Held while a session is told to go on, until what became of it is written down. Before `files`.
    acts: Mutex<()>,
    /// The short names, the same on the page and in the talk.
    refs: Mutex<overview::Refs>,
    /// What they remember. Taken alone or after `awake` or `files`, and before `talks`.
    memory: Mutex<HashMap<Id, memory::Held>>,
    /// What is said. Taken alone, or after `awake`, `files` or `memory`; nothing else but `forgotten` is taken while it is held.
    talks: Mutex<HashMap<Id, speak::Kept>>,
    /// What the last look found, and when: before a turn there is no time for another one.
    seen: Mutex<Option<(u64, overview::Sources)>>,
    /// What was news to each of them already.
    told: Mutex<HashMap<Id, speak::Told>>,
    /// The accounts of this computer as they were seen last. This, `marks` and `waiting` are taken alone.
    known: Mutex<Vec<tab::Account>>,
    /// What was met on them.
    marks: Mutex<which::Marks>,
    /// Those whose words wait until an account has room.
    waiting: Mutex<HashMap<Id, awake::Waiting>>,
    /// When this Tether started. Short names in older answers mean nothing any more.
    began: u64,
}

/// Cheap to clone.
#[derive(Clone)]
pub struct Personas(Arc<Inner>);

impl Personas {
    pub fn new() -> Personas {
        Personas(Arc::new(Inner {
            hidden: PtyManager::hidden(),
            awake: Mutex::default(),
            starting: Mutex::default(),
            gone: Mutex::default(),
            ends: AtomicU64::new(0),
            means: OnceLock::new(),
            accepted: Mutex::default(),
            scrubbed: AtomicUsize::new(0),
            forgotten: Mutex::default(),
            wished: Mutex::default(),
            acts: Mutex::default(),
            files: Mutex::default(),
            refs: Mutex::default(),
            memory: Mutex::default(),
            talks: Mutex::default(),
            seen: Mutex::default(),
            told: Mutex::default(),
            known: Mutex::default(),
            marks: Mutex::default(),
            waiting: Mutex::default(),
            began: crate::shelf::now(),
        }))
    }

    /// The page is gone; what runs goes on until the next page shows it.
    pub fn detach_all(&self) {
        self.0.hidden.detach_all();
        self.watch_none();
    }
}

impl Default for Personas {
    fn default() -> Self {
        Personas::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machines::tests::{config_env_lock, temp_dir};

    #[test]
    fn a_missing_switch_file_is_off() {
        let dir = temp_dir("persona-on");
        assert!(!is_on(&dir));
        assert!(!is_on(&dir.join("none")));
        for (text, on) in [("on\n", true), ("on", true), ("off\n", false), ("", false), ("on on", false), ("ON", false), ("true", false)] {
            std::fs::write(dir.join("on"), text).unwrap();
            assert_eq!(is_on(&dir), on, "{text:?}");
        }
        std::fs::remove_file(dir.join("on")).unwrap();
        // A folder of that name says nothing.
        std::fs::create_dir(dir.join("on")).unwrap();
        assert!(!is_on(&dir));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_reload_leaves_it_awake_and_the_end_does_not() {
        let all = Personas::new();
        let id = all.awake_for_test("exec sleep 1000", "one", Path::new("/"));
        all.detach_all();
        assert_eq!(all.0.hidden.live_here(), [id]);
        assert_eq!(all.state(&Id::Varde).state, "starts");
        all.end_all();
        assert_eq!(all.0.hidden.live_count(), 0);
        assert!(all.0.awake.lock().unwrap().is_empty());
    }

    #[test]
    fn its_home_is_known_in_every_spelling() {
        let _g = config_env_lock();
        let root = os::canonical(temp_dir("persona-home")).unwrap();
        let (real, link) = (root.join("real"), root.join("link"));
        std::fs::create_dir_all(real.join("persona/home/below")).unwrap();
        std::fs::create_dir_all(root.join("shop")).unwrap();
        os::link_dir(&real, &link).unwrap();
        std::env::set_var("TETHER_CONFIG_DIR", &link);
        let (at, own) = (home_dir(), Home::now());
        std::fs::remove_dir_all(real.join("persona")).unwrap();
        let gone = Home::now();
        std::fs::create_dir_all(real.join("persona/home/below")).unwrap();
        let round = |p: PathBuf| leads_home("local", &p.text());
        let (dots, other) = (round(root.join("shop/../real/persona/home")), round(root.join("shop")));
        std::env::remove_var("TETHER_CONFIG_DIR");

        assert_eq!(at, link.join("persona").join("home"));
        for h in [&own, &gone] {
            for p in [link.join("persona/home"), real.join("persona/home"), real.join("persona/home/below")] {
                assert!(h.has(&p.text()), "{p:?}");
                assert!(h.has(&(p.text() + "/")), "{p:?}");
            }
            for p in [real.join("persona"), real.join("persona/homes"), root.join("shop")] {
                assert!(!h.has(&p.text()), "{p:?}");
            }
            assert!(h.has_project(&sessions::encode_cwd(&real.join("persona/home").text())));
            assert!(!h.has_project(&sessions::encode_cwd(&root.join("shop").text())));
            // On other machines, as their Tether names it.
            for p in ["/home/me/.config/tether/persona/home", "/Users/me/Library/Application Support/tether/persona/home/", "/x/tether/persona/home/below", r"C:\Users\me\AppData\Roaming\tether\persona\home"] {
                assert!(h.has(p), "{p}");
            }
            for p in ["", "/", "~", "/x/persona/home", "/x/tether/persona", "/x/tether/persona/homework", "/x/tether"] {
                assert!(!h.has(p), "{p:?}");
            }
        }
        assert!(dots && !other);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
