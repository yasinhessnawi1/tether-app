//! The way from a persona's Claude into Tether: a socket that only the programs under that very
//! process may use. It asks the system who calls. Its path is no secret, and there is no key: any
//! program of the same user could read one.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use crate::{keeper, os};

/// Of the lines that go through it.
const VERSION: u64 = 1;
/// In bytes, for what comes in and what goes out.
pub const MOST: u64 = 1024 * 1024;
const SAID_WITHIN: Duration = Duration::from_secs(5);
/// What the system takes as a socket's path, without the zero at its end.
const LONGEST: usize = if cfg!(target_os = "linux") { 107 } else { 103 };

/// Gone when it is dropped.
pub struct Door {
    path: PathBuf,
    closed: Arc<AtomicBool>,
}

pub fn path_in(dir: &Path) -> PathBuf {
    dir.join(format!("run-{}.sock", std::process::id()))
}

fn fits(path: &Path) -> Result<(), String> {
    let long = path.as_os_str().len();
    if long <= LONGEST {
        return Ok(());
    }
    Err(format!("The path of Tether's folder is too long: {} has {long} characters, and the system takes {LONGEST}.", path.display()))
}

/// Those of a Tether that broke.
fn sweep(dir: &Path) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = e.file_name();
        let pid = name.to_str().and_then(|n| n.strip_prefix("run-")?.strip_suffix(".sock")?.parse::<u32>().ok());
        if pid.is_some_and(|p| p == std::process::id() || !os::alive(p)) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// The process at the other end. None: the system does not say, and nobody is let in.
#[cfg(target_os = "linux")]
fn peer_pid(s: &UnixStream) -> Option<u32> {
    use std::os::fd::AsRawFd;
    // SAFETY: a plain C struct for which all zeroes is a value.
    let mut who: libc::ucred = unsafe { std::mem::zeroed() };
    let mut size = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: an open descriptor and a buffer of the size given.
    let ok = unsafe { libc::getsockopt(s.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&mut who as *mut libc::ucred).cast(), &mut size) } == 0;
    u32::try_from(who.pid).ok().filter(|p| ok && *p > 1)
}

#[cfg(target_os = "macos")]
fn peer_pid(s: &UnixStream) -> Option<u32> {
    use std::os::fd::AsRawFd;
    let mut pid: libc::pid_t = 0;
    let mut size = std::mem::size_of::<libc::pid_t>() as libc::socklen_t;
    // SAFETY: an open descriptor and a buffer of the size given.
    let ok = unsafe { libc::getsockopt(s.as_raw_fd(), libc::SOL_LOCAL, libc::LOCAL_PEERPID, (&mut pid as *mut libc::pid_t).cast(), &mut size) } == 0;
    u32::try_from(pid).ok().filter(|p| ok && *p > 1)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn peer_pid(_: &UnixStream) -> Option<u32> {
    None
}

/// Opens the door in `dir`. `may`: whether this process is let in. Who is not hears nothing.
pub fn open(
    dir: &Path,
    may: impl Fn(u32) -> bool + Send + Sync + 'static,
    answer: impl Fn(&Value) -> Result<Value, String> + Send + Sync + 'static,
) -> Result<Door, String> {
    let path = path_in(dir);
    fits(&path)?;
    let failed = |e: std::io::Error| format!("{}: {e}", path.display());
    std::fs::create_dir_all(dir).map_err(failed)?;
    sweep(dir);
    let listener = UnixListener::bind(&path).map_err(failed)?;
    let door = Door { path: path.clone(), closed: Arc::default() };
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).map_err(failed)?;
    let (closed, inside) = (Arc::clone(&door.closed), Arc::new((may, answer)));
    let started = std::thread::Builder::new().name("persona-door".into()).spawn(move || {
        for line in listener.incoming() {
            if closed.load(Ordering::SeqCst) {
                return;
            }
            let Ok(line) = line else {
                // Such as too many open files.
                std::thread::sleep(Duration::from_millis(50));
                continue;
            };
            let inside = Arc::clone(&inside);
            let _ = std::thread::Builder::new().name("persona-call".into()).spawn(move || {
                if keeper::same_user(&line) && peer_pid(&line).is_some_and(&inside.0) {
                    let _ = serve(&line, &inside.1);
                }
            });
        }
    });
    started.map_err(failed)?;
    Ok(door)
}

/// One question, one answer.
fn serve(mut line: &UnixStream, answer: impl Fn(&Value) -> Result<Value, String>) -> std::io::Result<()> {
    line.set_read_timeout(Some(SAID_WITHIN))?;
    line.set_write_timeout(Some(SAID_WITHIN))?;
    let mut said = Vec::new();
    BufReader::new(line.take(MOST)).read_until(b'\n', &mut said)?;
    let what = serde_json::from_slice::<Value>(&said).ok().filter(|_| said.ends_with(b"\n"));
    let out = match what {
        None => Err("This is no question.".into()),
        Some(w) if w["v"] != VERSION => Err("This comes from another version of Tether.".into()),
        Some(w) => answer(&w),
    };
    let out = match out {
        Ok(out) => json!({ "v": VERSION, "ok": true, "out": out }),
        Err(why) => json!({ "v": VERSION, "ok": false, "why": why }),
    };
    line.write_all(format!("{out}\n").as_bytes())
}

impl Drop for Door {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::SeqCst);
        // The thread waits for somebody: this is the last one it sees.
        let _ = UnixStream::connect(&self.path);
        let _ = std::fs::remove_file(&self.path);
    }
}

/// The other side: asks the Tether behind the door. None: nobody answers there.
pub fn ask(door: &Path, mut what: Value, within: Duration) -> Option<Result<Value, String>> {
    what["v"] = json!(VERSION);
    let mut line = UnixStream::connect(door).ok()?;
    line.set_read_timeout(Some(within)).ok()?;
    line.set_write_timeout(Some(within)).ok()?;
    line.write_all(format!("{what}\n").as_bytes()).ok()?;
    let mut said = String::new();
    line.take(2 * MOST).read_to_string(&mut said).ok()?;
    // Cut off half way it is no answer.
    let mut v: Value = serde_json::from_str(said.strip_suffix('\n')?).ok()?;
    match v["ok"].as_bool()? {
        true => Some(Ok(v["out"].take())),
        false => Some(Err(v["why"].as_str().unwrap_or_default().to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Short, because the path of a socket is.
    fn place(name: &str) -> PathBuf {
        let dir = PathBuf::from("/tmp").join(format!("tether-door-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    const SOON: Duration = Duration::from_secs(5);

    #[test]
    fn it_asks_the_system_who_calls() {
        let dir = place("who");
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        let a = Arc::clone(&asked);
        let door = open(&dir, move |pid| { a.lock().unwrap().push(pid); true }, |w| if w["n"] == 1 { Ok(json!({ "got": w["n"] })) } else { Err("no".into()) }).unwrap();
        let at = path_in(&dir);
        assert_eq!(std::fs::metadata(&at).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(ask(&at, json!({ "n": 1 }), SOON), Some(Ok(json!({ "got": 1 }))));
        assert_eq!(ask(&at, json!({ "n": 2 }), SOON), Some(Err("no".into())));
        assert_eq!(*asked.lock().unwrap(), [std::process::id(); 2]);

        // What is no question, or one of another version, is not passed on.
        for wrong in ["x\n", "{\"n\":1}\n", "{\"v\":2,\"n\":1}\n"] {
            let mut line = UnixStream::connect(&at).unwrap();
            line.write_all(wrong.as_bytes()).unwrap();
            let mut said = String::new();
            line.read_to_string(&mut said).unwrap();
            assert!(said.contains("\"ok\":false") && !said.contains("got"), "{wrong:?}: {said}");
        }
        drop(door);
        assert!(!at.exists());
        assert_eq!(ask(&at, json!({ "n": 1 }), SOON), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn who_may_not_hears_nothing() {
        let dir = place("not");
        let _door = open(&dir, |_| false, |_| panic!("somebody was let in")).unwrap();
        assert_eq!(ask(&path_in(&dir), json!({ "n": 1 }), SOON), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_long_socket_path_is_said() {
        let dir = PathBuf::from("/tmp").join("a".repeat(120));
        let why = open(&dir, |_| true, |_| Ok(Value::Null)).err().unwrap();
        assert!(why.contains("too long") && why.contains(&*path_in(&dir).to_string_lossy()), "{why}");
        assert!(!dir.exists());
        assert!(fits(Path::new(&"a".repeat(LONGEST))).is_ok() && fits(Path::new(&"a".repeat(LONGEST + 1))).is_err());
    }

    #[test]
    fn what_a_broken_tether_left_is_cleared_away() {
        let dir = place("sweep");
        let mut gone = std::process::Command::new("/bin/sh").args(["-c", ":"]).spawn().unwrap();
        gone.wait().unwrap();
        // The last one belongs to a program that runs: the one that started this test.
        let names = [std::process::id(), gone.id(), std::os::unix::process::parent_id()].map(|p| dir.join(format!("run-{p}.sock")));
        for n in names.iter().chain([&dir.join("run-x.sock"), &dir.join("on")]) {
            std::fs::write(n, "").unwrap();
        }
        let _door = open(&dir, |_| true, |_| Ok(Value::Null)).unwrap();
        assert_eq!(ask(&names[0], json!({}), SOON), Some(Ok(Value::Null)));
        assert!(!names[1].exists() && names[2].exists() && dir.join("run-x.sock").exists() && dir.join("on").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
