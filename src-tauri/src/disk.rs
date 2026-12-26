//! How much room is left where Claude and Tether write down what they do. On a full disk Claude's files get
//! damaged lines, and a session can look at rest that is not. So Tether says it before. It asks the system
//! for one number for each folder now and then, looks through nothing and deletes nothing.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Bytes.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Room {
    pub free: u64,
    pub total: u64,
}

/// What a machine says of the fullest of its disks that matter.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Disk {
    #[serde(flatten)]
    pub room: Room,
    /// 0: there is room. 1: it gets low. 2: it is nearly full.
    pub level: u8,
}

const GB: u64 = 1 << 30;
/// With less than this a line of Claude's may already not fit any more.
const NONE: u64 = 64 << 20;
const EVERY: Duration = Duration::from_secs(60);

/// What the person may still use of the disk that this folder is on.
#[cfg(unix)]
pub fn room(path: &Path) -> Option<Room> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: plain data for which all zeroes is a value.
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: a text that ends with a NUL, and a struct of the right type.
    if unsafe { libc::statvfs(path.as_ptr(), &mut s) } != 0 {
        return None;
    }
    // The numbers have another size on each system.
    let block = s.f_frsize as u64;
    Some(Room { free: (s.f_bavail as u64).saturating_mul(block), total: (s.f_blocks as u64).saturating_mul(block) })
}

#[cfg(windows)]
pub fn room(path: &Path) -> Option<Room> {
    use std::os::windows::ffi::OsStrExt;
    let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let (mut free, mut total) = (0, 0);
    // SAFETY: a text that ends with a NUL, and two numbers to fill in; the third is not wanted.
    let ok = unsafe { windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(path.as_ptr(), &mut free, &mut total, std::ptr::null_mut()) } != 0;
    ok.then_some(Room { free, total })
}

impl Room {
    /// Below so much a level begins. A small disk is not low all its life.
    fn limit(&self, level: u8) -> u64 {
        if level == 2 { GB.min(self.total / 50) } else { (5 * GB).min(self.total / 10) }
    }

    /// `before`: the level it had. It is left only with clearly more room, so that a disk at the edge is not
    /// told of again and again.
    fn level(&self, before: u8) -> u8 {
        let within = |level: u8| self.total > 0 && self.free < self.limit(level) + if before >= level { self.limit(level) / 2 } else { 0 };
        [2, 1].into_iter().find(|l| within(*l)).unwrap_or(0)
    }

    /// Nothing that is written now can be relied on.
    pub fn is_none(&self) -> bool {
        self.free < NONE.min(self.limit(2))
    }
}

/// The disk to speak of: the one with the highest level, and of those the one with the least room.
fn worst(all: impl Iterator<Item = Room>, before: u8) -> Option<Disk> {
    all.map(|room| Disk { level: room.level(before), room }).min_by_key(|d| (std::cmp::Reverse(d.level), d.room.free))
}

/// Where Claude writes for each account, and Tether's own folder.
fn places() -> Vec<PathBuf> {
    let accounts = crate::profiles::profile_dirs("local").unwrap_or_default();
    // The conversations may lie on another disk than the rest.
    let claude = accounts.iter().flat_map(|p| [Path::new(&p.dir).join("projects"), PathBuf::from(&p.dir)]);
    claude.chain([crate::machines::config_dir()]).collect()
}

/// How this machine stands. None: not known.
pub fn here() -> Option<Disk> {
    static BEFORE: Mutex<u8> = Mutex::new(0);
    let mut before = BEFORE.lock().unwrap_or_else(|p| p.into_inner());
    let disk = worst(places().iter().filter_map(|p| room(p)), *before)?;
    *before = disk.level;
    Some(disk)
}

/// A service has no window. Its log says it once for each level; a paired machine asks for itself.
pub fn watch() {
    let _ = std::thread::Builder::new().name("disk".into()).spawn(|| {
        let mut said = 0;
        loop {
            if let Some(d) = here() {
                if d.level > said {
                    eprintln!("the disk {}: {} MB free. Tether deletes nothing by itself", if d.level == 2 { "is nearly full" } else { "gets low" }, d.room.free >> 20);
                }
                said = d.level;
            }
            std::thread::sleep(EVERY);
        }
    });
}

/// For the page: this machine, or a paired one. An older Tether there does not know the question.
#[cfg(feature = "gui")]
#[tauri::command]
pub async fn disk_look(machine: String) -> Result<Option<Disk>, String> {
    let ask = move || crate::peer::ask_within(&machine, "disk", serde_json::Value::Null, Duration::from_secs(15)).unwrap_or_else(|| Ok(if machine == "local" { here() } else { None }));
    tauri::async_runtime::spawn_blocking(ask).await.map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(free_mb: u64, total_gb: u64) -> Room {
        Room { free: free_mb << 20, total: total_gb << 30 }
    }

    #[test]
    fn a_disk_gets_low_and_then_nearly_full() {
        for (free, total, level) in [(6000, 500, 0), (5000, 500, 1), (1100, 500, 1), (1000, 500, 2), (0, 500, 2), (2000, 8, 0), (700, 8, 1), (100, 8, 2), (0, 0, 0)] {
            assert_eq!(of(free, total).level(0), level, "{free} MB of {total} GB");
        }
    }

    #[test]
    fn a_disk_at_the_edge_keeps_its_level() {
        assert_eq!([5000, 5200, 7600, 7700].map(|mb| of(mb, 500).level(1)), [1, 1, 1, 0]);
        assert_eq!([900, 1100, 1500, 1600].map(|mb| of(mb, 500).level(2)), [2, 2, 2, 1]);
        assert_eq!(of(9000, 500).level(2), 0);
    }

    #[test]
    fn the_fullest_disk_is_spoken_of() {
        let all = [of(90_000, 500), of(3000, 500), of(2000, 100), of(2500, 8)];
        assert_eq!(worst(all.into_iter(), 0), Some(Disk { room: of(2000, 100), level: 1 }));
        assert_eq!(worst([].into_iter(), 0), None);
        assert!(of(10, 500).is_none() && of(0, 1).is_none() && !of(900, 500).is_none());
    }

    #[test]
    fn the_system_says_how_much_is_left() {
        let r = room(&std::env::temp_dir()).unwrap();
        assert!(r.total > 1 << 20 && r.free <= r.total, "{r:?}");
        assert_eq!(room(Path::new("/nowhere/at/all")), None);
        // As it goes to the page and to older and newer Tethers.
        let d = Disk { room: of(1, 1), level: 2 };
        assert_eq!(serde_json::to_value(d).unwrap(), serde_json::json!({ "free": 1 << 20, "total": 1 << 30, "level": 2 }));
        assert_eq!(serde_json::from_value::<Disk>(serde_json::json!({ "free": 1 << 20, "total": 1 << 30, "level": 2, "more": 1 })).unwrap(), d);
    }
}
