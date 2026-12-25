//! "Quit, but keep the sessions running".
//!
//! There is no background service. Only when the person asks for it, Tether starts a small
//! process of its own (`tether --keeper`) as it quits and gives it the terminals. The programs
//! do not notice. The next Tether, of this or a newer build, asks for them back, and the
//! keeper is gone again.
//!
//! What travels, over a Unix socket: a line with the version, the length and the JSON list of
//! the terminals, and for each its descriptor (SCM_RIGHTS, on one byte) and its history. The
//! receiver answers with one byte once it holds everything; until then the sender still does,
//! and takes the terminals back when the answer does not come.

use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::machines;
use crate::pty::{Handed, PtyManager};
use crate::tty::Tty;

/// A newer Tether must understand the keeper an older one left behind: new fields in `Handed`
/// need a default, and any other change needs a new version that is still read here.
const HELLO: &[u8] = b"tether-keep 1\n";
const READY: u8 = b'r';
const TAKEN: u8 = b'k';
const ANSWER_WITHIN: Duration = Duration::from_secs(10);
/// How long the keeper stays after the last program ended, to still show how it ended.
const LINGER: Duration = Duration::from_secs(24 * 3600);
/// More than any list or history Tether writes; a wrong length must not ask for all memory.
const MAX_PART: u64 = 64 * 1024 * 1024;

type Io<T> = std::io::Result<T>;

fn bad(what: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, what)
}

fn dir() -> PathBuf {
    machines::config_dir()
}

// ---------------------------------------------------------------------------
// On the wire
// ---------------------------------------------------------------------------

/// Room for one descriptor's control message, aligned as the kernel wants it.
type Control = [u64; 8];

fn send_fd(to: &UnixStream, fd: RawFd) -> Io<()> {
    let mut byte = [0u8; 1];
    let mut iov = libc::iovec { iov_base: byte.as_mut_ptr().cast(), iov_len: 1 };
    let mut control: Control = [0; 8];
    // SAFETY: every pointer is to a local that outlives the call, and CMSG_SPACE of one
    // descriptor fits in `control`.
    let n = unsafe {
        let mut msg: libc::msghdr = std::mem::zeroed();
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        msg.msg_control = control.as_mut_ptr().cast();
        msg.msg_controllen = libc::CMSG_SPACE(4) as _;
        let c = libc::CMSG_FIRSTHDR(&msg);
        (*c).cmsg_level = libc::SOL_SOCKET;
        (*c).cmsg_type = libc::SCM_RIGHTS;
        (*c).cmsg_len = libc::CMSG_LEN(4) as _;
        libc::CMSG_DATA(c).cast::<RawFd>().write_unaligned(fd);
        libc::sendmsg(to.as_raw_fd(), &msg, 0)
    };
    if n == 1 { Ok(()) } else { Err(std::io::Error::last_os_error()) }
}

fn recv_fd(from: &UnixStream) -> Io<File> {
    let mut byte = [0u8; 1];
    let mut iov = libc::iovec { iov_base: byte.as_mut_ptr().cast(), iov_len: 1 };
    let mut control: Control = [0; 8];
    // SAFETY: as in send_fd; the descriptor read out is new and belongs to nobody else.
    let fd = unsafe {
        let mut msg: libc::msghdr = std::mem::zeroed();
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        msg.msg_control = control.as_mut_ptr().cast();
        msg.msg_controllen = libc::CMSG_SPACE(4) as _;
        if libc::recvmsg(from.as_raw_fd(), &mut msg, 0) != 1 {
            return Err(std::io::Error::last_os_error());
        }
        let c = libc::CMSG_FIRSTHDR(&msg);
        if c.is_null() || (*c).cmsg_level != libc::SOL_SOCKET || (*c).cmsg_type != libc::SCM_RIGHTS {
            return Err(bad("no descriptor came"));
        }
        let fd = libc::CMSG_DATA(c).cast::<RawFd>().read_unaligned();
        // Programs started later must not inherit the terminal.
        libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
        OwnedFd::from_raw_fd(fd)
    };
    Ok(File::from(fd))
}

fn send_part(to: &mut UnixStream, bytes: &[u8]) -> Io<()> {
    to.write_all(&(bytes.len() as u64).to_be_bytes())?;
    to.write_all(bytes)
}

fn recv_part(from: &mut UnixStream) -> Io<Vec<u8>> {
    let mut len = [0u8; 8];
    from.read_exact(&mut len)?;
    let len = u64::from_be_bytes(len);
    if len > MAX_PART {
        return Err(bad("a part is too long"));
    }
    let mut bytes = vec![0; len as usize];
    from.read_exact(&mut bytes)?;
    Ok(bytes)
}

/// Sends the terminals and waits until the other side says that it has them.
fn give(to: &mut UnixStream, all: &[Handed]) -> Io<()> {
    to.set_read_timeout(Some(ANSWER_WITHIN))?;
    to.set_write_timeout(Some(ANSWER_WITHIN))?;
    to.write_all(HELLO)?;
    send_part(to, &serde_json::to_vec(all)?)?;
    for h in all {
        send_fd(to, h.master.as_ref().ok_or_else(|| bad("a terminal without a descriptor"))?.0.as_raw_fd())?;
        send_part(to, &h.history)?;
    }
    expect(to, TAKEN)
}

fn take(from: &mut UnixStream) -> Io<Vec<Handed>> {
    from.set_read_timeout(Some(ANSWER_WITHIN))?;
    from.set_write_timeout(Some(ANSWER_WITHIN))?;
    let mut hello = [0u8; HELLO.len()];
    from.read_exact(&mut hello)?;
    if hello != HELLO {
        return Err(bad("another version of the handover"));
    }
    let mut all: Vec<Handed> = serde_json::from_slice(&recv_part(from)?)?;
    for h in &mut all {
        h.master = Some(Tty(recv_fd(from)?));
        h.history = recv_part(from)?;
    }
    Ok(all)
}

fn expect(from: &mut UnixStream, want: u8) -> Io<()> {
    let mut b = [0u8; 1];
    from.read_exact(&mut b)?;
    if b[0] == want { Ok(()) } else { Err(bad("an unexpected answer")) }
}

/// The other end runs as the same user.
#[cfg(target_os = "linux")]
pub(crate) fn same_user(s: &UnixStream) -> bool {
    // SAFETY: a plain C struct for which all zeroes is a value.
    let mut who: libc::ucred = unsafe { std::mem::zeroed() };
    let mut size = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: an open descriptor and a buffer of the size given.
    unsafe {
        let out = (&mut who as *mut libc::ucred).cast();
        libc::getsockopt(s.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, out, &mut size) == 0 && who.uid == libc::geteuid()
    }
}

/// The other end runs as the same user.
#[cfg(not(target_os = "linux"))]
pub(crate) fn same_user(s: &UnixStream) -> bool {
    let (mut uid, mut gid) = (0, 0);
    // SAFETY: two valid out-pointers and an open descriptor.
    unsafe { libc::getpeereid(s.as_raw_fd(), &mut uid, &mut gid) == 0 && uid == libc::geteuid() }
}

// ---------------------------------------------------------------------------
// Tether's side
// ---------------------------------------------------------------------------

/// Gives every terminal to a new keeper. On an error they are all still here, detached: the
/// page attaches to them again.
pub fn leave(mgr: &PtyManager, exe: &Path) -> Result<(), String> {
    let failed = |what: &str, e: std::io::Error| format!("{what}: {e}");
    std::fs::create_dir_all(dir()).map_err(|e| failed("the settings folder", e))?;
    let path = dir().join(format!("keep-{}.sock", std::process::id()));
    let (mut ours, theirs) = UnixStream::pair().map_err(|e| failed("a socket", e))?;
    let mut cmd = Command::new(exe);
    cmd.arg("--keeper").arg(&path).current_dir("/");
    cmd.stdin(OwnedFd::from(theirs)).stdout(Stdio::null()).stderr(Stdio::null());
    // SAFETY: setsid is safe to call between fork and exec.
    unsafe {
        // Out of Tether's process group, which macOS ends together with the app.
        cmd.pre_exec(|| if libc::setsid() < 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) });
    }
    let mut child = cmd.spawn().map_err(|e| failed("the background process", e))?;
    drop(cmd); // our copy of the keeper's end: without it a dead keeper is noticed at once

    // Everything that can go wrong should do so before the terminals are touched.
    let ready = ours.set_read_timeout(Some(ANSWER_WITHIN)).and_then(|()| expect(&mut ours, READY));
    if let Err(e) = ready {
        let _ = child.kill();
        let _ = child.wait();
        return Err(failed("the background process did not start", e));
    }
    let all = mgr.hand_over();
    if let Err(e) = give(&mut ours, &all) {
        // It must be gone before the terminals are read here again.
        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_file(&path);
        mgr.adopt(all);
        return Err(failed("the terminals could not be handed over", e));
    }
    Ok(())
}

/// Takes the terminals back from every keeper there is. Returns how many came.
pub fn claim(mgr: &PtyManager) -> usize {
    let Ok(files) = std::fs::read_dir(dir()) else { return 0 };
    // Taken in together: `adopt` settles which one keeps an id that two have.
    let mut found = Vec::new();
    for path in files.flatten().map(|f| f.path()) {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if !name.starts_with("keep-") || !name.ends_with(".sock") {
            continue;
        }
        let mut s = match UnixStream::connect(&path) {
            Ok(s) => s,
            Err(e) => {
                // Its keeper is gone (a restart of the Mac); only the name is left.
                if e.kind() == std::io::ErrorKind::ConnectionRefused {
                    let _ = std::fs::remove_file(&path);
                }
                continue;
            }
        };
        if !same_user(&s) {
            continue;
        }
        match take(&mut s).and_then(|all| s.write_all(&[TAKEN]).map(|()| all)) {
            Ok(all) => found.extend(all),
            Err(e) => eprintln!("keeper: could not take the terminals back: {e}"),
        }
    }
    let n = found.len();
    mgr.adopt(found);
    n
}

// ---------------------------------------------------------------------------
// The keeper
// ---------------------------------------------------------------------------

/// The whole life of `tether --keeper <socket>`; returns the exit code.
pub fn run(path: &Path) -> i32 {
    // SAFETY: only changes how this process reacts to the signal.
    unsafe { libc::signal(libc::SIGHUP, libc::SIG_IGN) };
    match keep(path) {
        Ok(()) => 0,
        Err(_) => {
            let _ = std::fs::remove_file(path);
            1
        }
    }
}

/// Sleeps until somebody knocks, or `within` is over.
fn knocks(at: &UnixListener, within: Duration) -> bool {
    let mut fd = libc::pollfd { fd: at.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    // SAFETY: one valid entry, and its descriptor is open for the whole call.
    unsafe { libc::poll(&mut fd, 1, within.as_millis() as i32) > 0 }
}

fn keep(path: &Path) -> Io<()> {
    // SAFETY: descriptor 0 is the socket Tether started this process with; nothing else uses it.
    let mut tether = unsafe { UnixStream::from_raw_fd(0) };
    let _ = std::fs::remove_file(path);
    let listener = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    listener.set_nonblocking(true)?;
    tether.write_all(&[READY])?;

    let mgr = PtyManager::default();
    mgr.adopt(take(&mut tether)?);
    tether.write_all(&[TAKEN])?;
    drop(tether);

    let mut idle_since = None;
    loop {
        // Not longer, for the look below at what still runs.
        match knocks(&listener, Duration::from_secs(60)).then(|| listener.accept()) {
            Some(Ok((mut s, _))) if same_user(&s) => {
                s.set_nonblocking(false)?;
                let all = mgr.hand_over();
                if give(&mut s, &all).is_ok() {
                    return std::fs::remove_file(path);
                }
                mgr.adopt(all);
            }
            Some(Ok(_)) | None => {}
            // It may knock on without being let in.
            Some(Err(_)) => std::thread::sleep(Duration::from_millis(100)),
        }
        if mgr.live_count() > 0 {
            idle_since = None;
        } else if idle_since.get_or_insert_with(Instant::now).elapsed() > LINGER {
            return std::fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_keeper_sleeps_until_somebody_knocks() {
        let path = crate::machines::tests::temp_dir("knock").join("s");
        let at = UnixListener::bind(&path).unwrap();
        let t = Instant::now();
        assert!(!knocks(&at, Duration::from_millis(300)));
        assert!(t.elapsed() >= Duration::from_millis(300));
        let p = path.clone();
        let other = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            UnixStream::connect(p).unwrap()
        });
        assert!(knocks(&at, Duration::from_secs(30)));
        assert!(t.elapsed() < Duration::from_secs(20), "it is let in at once");
        drop(other.join());
    }
}
