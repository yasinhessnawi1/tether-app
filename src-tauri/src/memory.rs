//! How much memory each session uses, with everything it started, and how the Mac is doing.
//!
//! Counted is the footprint, as Activity Monitor shows it: with what was compressed or
//! swapped out. The resident size leaves that out, and stays small while a Mac fills up.

use std::collections::HashMap;

use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Program {
    pub pid: u32,
    pub name: String,
    pub bytes: u64,
    /// The process id of the session that started it, directly or not.
    pub session: Option<u32>,
    pub folder: Option<String>,
}

#[derive(Debug, Default, Serialize)]
pub struct Memory {
    pub total: u64,
    /// The system's own word: 1 fine, 2 short, 4 critical. 0 when it is not known.
    pub level: i32,
    /// Session process id to bytes.
    pub sessions: HashMap<u32, u64>,
    /// The largest programs, largest first.
    pub top: Vec<Program>,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
struct Proc {
    pid: u32,
    parent: u32,
    name: String,
    bytes: u64,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const TOP: usize = 6;

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn sum_up(procs: Vec<Proc>, sessions: &[u32]) -> (HashMap<u32, u64>, Vec<Program>) {
    let parents: HashMap<u32, u32> = procs.iter().map(|p| (p.pid, p.parent)).collect();
    let owner = |pid: u32| {
        let mut at = pid;
        // A process id that was used again can make a circle.
        for _ in 0..64 {
            if sessions.contains(&at) {
                return Some(at);
            }
            at = *parents.get(&at).filter(|p| **p > 1)?;
        }
        None
    };
    let mut sums = HashMap::new();
    let mut all: Vec<Program> = procs
        .into_iter()
        .map(|p| Program { session: owner(p.pid), pid: p.pid, name: p.name, bytes: p.bytes, folder: None })
        .collect();
    for p in &all {
        if let Some(s) = p.session {
            *sums.entry(s).or_insert(0) += p.bytes;
        }
    }
    all.sort_by_key(|p| std::cmp::Reverse(p.bytes));
    all.truncate(TOP);
    (sums, all)
}

#[cfg(target_os = "macos")]
mod mac {
    use super::Proc;
    use std::ffi::{c_char, c_int, c_void, CStr};
    use std::mem::{size_of, zeroed};

    fn text(c: &[c_char]) -> String {
        let bytes: Vec<u8> = c.iter().map(|b| *b as u8).take_while(|b| *b != 0).collect();
        String::from_utf8_lossy(&bytes).into_owned()
    }

    /// One fixed-size answer about a process; None when it is gone or somebody else's.
    fn info<T>(pid: u32, what: c_int) -> Option<T> {
        // SAFETY: T is one of libc's plain structs, for which all zeros is valid, and the call
        // writes no more than its size.
        unsafe {
            let mut v: T = zeroed();
            let size = size_of::<T>() as c_int;
            (libc::proc_pidinfo(pid as c_int, what, 0, (&raw mut v).cast::<c_void>(), size) == size).then_some(v)
        }
    }

    pub fn procs() -> Vec<Proc> {
        let mut pids = vec![0 as c_int; 8192];
        // SAFETY: the buffer is as long as said.
        let n = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), (pids.len() * size_of::<c_int>()) as c_int) };
        pids.truncate(n.max(0) as usize);
        pids.into_iter()
            .filter(|p| *p > 1)
            .filter_map(|pid| {
                let b: libc::proc_bsdinfo = info(pid as u32, libc::PROC_PIDTBSDINFO)?;
                // SAFETY: the flavor names the struct that is passed.
                let bytes = unsafe {
                    let mut r: libc::rusage_info_v2 = zeroed();
                    if libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V2, (&raw mut r).cast()) != 0 {
                        return None;
                    }
                    r.ri_phys_footprint
                };
                let name = Some(text(&b.pbi_name)).filter(|n| !n.is_empty()).unwrap_or_else(|| text(&b.pbi_comm));
                Some(Proc { pid: pid as u32, parent: b.pbi_ppid, name, bytes })
            })
            .collect()
    }

    pub fn folder(pid: u32) -> Option<String> {
        let v: libc::proc_vnodepathinfo = info(pid, libc::PROC_PIDVNODEPATHINFO)?;
        Some(text(v.pvi_cdir.vip_path.as_flattened())).filter(|f| f.len() > 1)
    }

    fn sysctl<T>(name: &CStr) -> Option<T> {
        // SAFETY: T is a plain number, and the call writes no more than its size.
        unsafe {
            let mut v: T = zeroed();
            let mut size = size_of::<T>();
            let r = libc::sysctlbyname(name.as_ptr(), (&raw mut v).cast(), &mut size, std::ptr::null_mut(), 0);
            (r == 0 && size == size_of::<T>()).then_some(v)
        }
    }

    pub fn total() -> u64 {
        sysctl(c"hw.memsize").unwrap_or(0)
    }

    pub fn level() -> i32 {
        sysctl(c"kern.memorystatus_vm_pressure_level").unwrap_or(0)
    }
}

#[cfg(target_os = "macos")]
pub fn look(sessions: &[u32]) -> Memory {
    let (sums, mut top) = sum_up(mac::procs(), sessions);
    for p in &mut top {
        p.folder = mac::folder(p.pid);
    }
    Memory { total: mac::total(), level: mac::level(), sessions: sums, top }
}

#[cfg(not(target_os = "macos"))]
pub fn look(_: &[u32]) -> Memory {
    Memory::default()
}

#[tauri::command]
pub async fn memory_look(sessions: Vec<u32>) -> Result<Memory, String> {
    tauri::async_runtime::spawn_blocking(move || look(&sessions)).await.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(pid: u32, parent: u32, bytes: u64) -> Proc {
        Proc { pid, parent, name: format!("p{pid}"), bytes }
    }

    #[test]
    fn a_session_counts_with_everything_below_it() {
        let procs = vec![p(10, 1, 1), p(11, 10, 2), p(12, 11, 40), p(20, 1, 8), p(30, 31, 16), p(31, 30, 16)];
        let (sums, top) = sum_up(procs, &[10, 20]);
        assert_eq!(sums, HashMap::from([(10, 43), (20, 8)]));
        assert_eq!((top[0].pid, top[0].session), (12, Some(10)));
        assert_eq!(top.iter().find(|t| t.pid == 30).unwrap().session, None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn it_sees_this_process_and_what_it_started() {
        let mut child = std::process::Command::new("/bin/sleep").arg("30").current_dir("/usr").spawn().unwrap();
        let me = std::process::id();
        let m = look(&[me]);
        let procs = mac::procs();
        let folder = mac::folder(child.id());
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(m.total > 1 << 30 && [1, 2, 4].contains(&m.level), "{m:?}");
        assert!(m.sessions[&me] > 1 << 20, "{m:?}");
        let c = procs.iter().find(|p| p.pid == child.id()).unwrap();
        assert_eq!((c.parent, c.name.as_str()), (me, "sleep"));
        assert_eq!(folder.as_deref(), Some("/usr"));
    }
}
