//! Remote access through the system `ssh` binary. Nothing is installed remotely.

use crate::util;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::sync::{mpsc, Arc, Condvar, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

pub const REMOTE_PATH_PREFIX: &str =
    "PATH=\"$HOME/.local/bin:$HOME/.claude/local:$HOME/bin:/opt/homebrew/bin:/usr/local/bin:$PATH\"; export PATH; ";

/// sshd allows 10 sessions per connection by default and every tab holds one,
/// so background calls to one host queue beyond this many.
const MAX_CALLS_PER_HOST: usize = 4;

/// The master binds `<ControlPath>.<16 random chars>` first, so the usable
/// length is the 104 bytes of a socket path minus that suffix and the NUL.
const CONTROL_PATH_MAX: usize = 86;
/// `%C` expands to 40 hex characters.
const CONTROL_HASH_LEN: usize = 40;

pub fn is_local(machine: &str) -> bool {
    machine == "local"
}

/// Deadline of one remote call. `TETHER_SSH_TIMEOUT_MS` shortens it for tests.
pub fn remote_timeout() -> Duration {
    static T: OnceLock<Duration> = OnceLock::new();
    *T.get_or_init(|| {
        let ms = std::env::var("TETHER_SSH_TIMEOUT_MS")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .filter(|ms| *ms > 0)
            .unwrap_or(45_000);
        Duration::from_millis(ms)
    })
}

/// Single-quote a string for a shell. Quotes and backslashes go outside the
/// quotes, so the result reads the same in POSIX sh and in fish (where `\\` and
/// `\'` are escapes even inside single quotes).
pub fn sh_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for c in s.chars() {
        match c {
            '\'' => out.push_str("'\\''"),
            '\\' => out.push_str("'\\\\'"),
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

/// The host name as ssh may be given it, by OpenSSH's own rule for command-line
/// host names (ssh.c `valid_hostname`), so a value can never be read as an
/// option or reach a shell through a ProxyCommand's `%h`.
pub fn valid_host(host: &str) -> Result<&str, String> {
    let h = host.trim();
    let bad = h.is_empty()
        || h.starts_with('-')
        || h.chars().any(|c| {
            c.is_whitespace() || c.is_control() || "'`\"$\\;&<>|(){},".contains(c)
        });
    if bad {
        Err(format!("invalid ssh host: {host:?}"))
    } else {
        Ok(h)
    }
}

/// Where the connection-sharing socket goes: `(directory, ControlPath)`.
/// `~/.ssh/t-%C` when that fits, otherwise a private folder under /tmp.
pub fn control_path_for(home: &str, uid: u32) -> (String, String) {
    let dir = format!("{}/.ssh", home.trim_end_matches('/'));
    if dir.len() + "/t-".len() + CONTROL_HASH_LEN <= CONTROL_PATH_MAX {
        let path = format!("{dir}/t-%C");
        (dir, path)
    } else {
        let dir = format!("/tmp/tether-{uid}");
        let path = format!("{dir}/%C");
        (dir, path)
    }
}

/// Creates the socket folder if it is missing (0700) and says whether it is
/// safe to use. A folder under /tmp must be a real directory of this user that
/// nobody else can enter; `~/.ssh` is the owner's to set up and may be a link.
#[cfg(unix)]
fn socket_dir_ready(dir: &str, uid: u32, private: bool) -> bool {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    let _ = std::fs::DirBuilder::new().mode(0o700).create(dir);
    let meta = if private {
        std::fs::symlink_metadata(dir)
    } else {
        std::fs::metadata(dir)
    };
    match meta {
        Ok(m) => m.is_dir() && m.uid() == uid && (!private || m.mode() & 0o077 == 0),
        Err(_) => false,
    }
}

/// The ControlPath option value, or `none` when no safe place for the socket exists.
fn control_path() -> &'static str {
    static P: OnceLock<String> = OnceLock::new();
    P.get_or_init(|| {
        #[cfg(unix)]
        {
            // SAFETY: getuid has no failure mode and touches no memory.
            let uid = unsafe { libc::getuid() };
            let (dir, path) = control_path_for(&util::home(), uid);
            if socket_dir_ready(&dir, uid, dir.starts_with("/tmp/")) && !path.contains('"') {
                return path;
            }
        }
        // The ssh that comes with Windows cannot share a connection.
        "none".to_string()
    })
}

fn args_with_control_path(host: &str, interactive: bool, control_path: &str) -> Vec<String> {
    let mut a: Vec<String> = Vec::new();
    let mut opt = |v: String| {
        a.push("-o".into());
        a.push(v);
    };
    opt("ControlMaster=auto".into());
    // Quoted: the value is parsed like a config line, where a space ends it.
    opt(format!("ControlPath=\"{control_path}\""));
    opt("ControlPersist=600".into());
    // No ConnectTimeout: a command-line value would override the user's own
    // (Coder hosts set 0 on purpose); every batch call has a deadline instead.
    opt("ServerAliveInterval=10".into());
    opt("ServerAliveCountMax=2".into());
    // The user's config must not add a command or forwardings to the app's calls.
    opt("RemoteCommand=none".into());
    opt("ClearAllForwardings=yes".into());
    if interactive {
        // A terminal tab is transparent: `~.` at the start of a line is input.
        opt("EscapeChar=none".into());
    } else {
        opt("BatchMode=yes".into());
        a.push("-T".into());
    }
    a.push("--".into());
    a.push(host.to_string());
    a
}

/// ssh options, `--`, then the host (without "ssh" itself and without -tt).
/// The host must have passed `valid_host`.
pub fn ssh_args(host: &str, interactive: bool) -> Vec<String> {
    args_with_control_path(host, interactive, control_path())
}

struct HostSlots {
    busy: Mutex<HashMap<String, usize>>,
    freed: Condvar,
}

fn host_slots() -> &'static HostSlots {
    static S: OnceLock<HostSlots> = OnceLock::new();
    S.get_or_init(|| HostSlots {
        busy: Mutex::new(HashMap::new()),
        freed: Condvar::new(),
    })
}

/// One of the `MAX_CALLS_PER_HOST` places for a host; given back on drop.
struct HostSlot(String);

impl HostSlot {
    fn acquire(host: &str, wait: Duration) -> Result<HostSlot, String> {
        let slots = host_slots();
        let deadline = Instant::now() + wait;
        let mut busy = slots.busy.lock().unwrap_or_else(|p| p.into_inner());
        loop {
            let n = busy.get(host).copied().unwrap_or(0);
            if n < MAX_CALLS_PER_HOST {
                busy.insert(host.to_string(), n + 1);
                return Ok(HostSlot(host.to_string()));
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(format!(
                    "ssh {host}: timed out waiting for earlier calls to this host"
                ));
            }
            busy = slots
                .freed
                .wait_timeout(busy, left)
                .unwrap_or_else(|p| p.into_inner())
                .0;
        }
    }
}

/// Holds one of the host's call places for as long as the value lives. For
/// callers that start ssh themselves (streamed downloads): every channel on the
/// shared master counts against the host's MaxSessions.
pub(crate) fn host_slot(host: &str) -> Result<impl Drop, String> {
    HostSlot::acquire(valid_host(host)?, remote_timeout())
}

impl Drop for HostSlot {
    fn drop(&mut self) {
        let slots = host_slots();
        let mut busy = slots.busy.lock().unwrap_or_else(|p| p.into_inner());
        match busy.get_mut(&self.0) {
            Some(n) if *n > 1 => *n -= 1,
            _ => {
                busy.remove(&self.0);
            }
        }
        slots.freed.notify_all();
    }
}

/// Runs a command to completion with a deadline. Returns (success, stdout, stderr).
/// The output pipes are drained on threads; after the child exits the readers get a
/// short grace period only, because a backgrounded ssh control master can keep the
/// pipes open long after the command itself has finished.
pub fn run_with_timeout(
    mut cmd: Command,
    stdin: Option<&[u8]>,
    timeout: Duration,
) -> Result<(bool, Vec<u8>, Vec<u8>), String> {
    cmd.stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    crate::os::quiet(&mut cmd);
    let mut child = cmd.spawn().map_err(|e| format!("cannot start process: {e}"))?;

    if let Some(data) = stdin {
        if let Some(mut si) = child.stdin.take() {
            let data = data.to_vec();
            thread::spawn(move || {
                let _ = si.write_all(&data);
                let _ = si.flush();
            });
        }
    }

    fn drain<R: Read + Send + 'static>(mut r: R) -> (Arc<Mutex<Vec<u8>>>, mpsc::Receiver<()>) {
        let buf = Arc::new(Mutex::new(Vec::new()));
        let (tx, rx) = mpsc::channel();
        let b = buf.clone();
        thread::spawn(move || {
            let mut chunk = [0u8; 16384];
            loop {
                match r.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if let Ok(mut g) = b.lock() {
                            g.extend_from_slice(&chunk[..n]);
                        }
                    }
                }
            }
            let _ = tx.send(());
        });
        (buf, rx)
    }

    let (out_buf, out_done) = drain(child.stdout.take().ok_or("no stdout pipe")?);
    let (err_buf, err_done) = drain(child.stderr.take().ok_or("no stderr pipe")?);

    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                // Most of what runs here is done in a moment, and somebody may wait for several of them.
                thread::sleep(Duration::from_millis(if start.elapsed() < Duration::from_millis(100) { 2 } else { 15 }));
            }
            Err(e) => {
                let _ = child.kill();
                return Err(format!("wait failed: {e}"));
            }
        }
    };

    let _ = out_done.recv_timeout(Duration::from_millis(2000));
    let _ = err_done.recv_timeout(Duration::from_millis(300));
    // Taken, not cloned: a large download must not be resident twice.
    let out = out_buf.lock().map(|mut g| std::mem::take(&mut *g)).unwrap_or_default();
    let err = err_buf.lock().map(|mut g| std::mem::take(&mut *g)).unwrap_or_default();

    match status {
        Some(st) => Ok((st.success(), out, err)),
        None => Err(if timeout.as_secs() >= 1 {
            format!("timed out after {} s", timeout.as_secs())
        } else {
            format!("timed out after {} ms", timeout.as_millis())
        }),
    }
}

/// What a failed remote call says to the user, given ssh's stderr.
fn remote_error(host: &str, stderr: &str) -> String {
    let msg = stderr.trim();
    // cmd.exe and PowerShell both word a missing `sh` this way.
    if msg.contains("is not recognized") {
        return "This host has no POSIX shell. Tether needs sh on the remote; for Windows, set the OpenSSH DefaultShell to WSL or Git bash.".to_string();
    }
    // csh and tcsh cannot take a quoted script on the command line.
    if msg.contains("Unmatched '") || msg.contains("Event not found") {
        return format!(
            "ssh {host}: the login shell on this host (csh or tcsh) cannot run Tether's commands. Tether needs sh, bash, zsh or fish as the login shell."
        );
    }
    if msg.is_empty() {
        format!("ssh {host}: remote command failed")
    } else {
        msg.to_string()
    }
}

/// The shared line to this host is open. Asks only the socket of that line, and connects to nothing.
pub fn line_is_there(host: &str) -> bool {
    let Ok(host) = valid_host(host) else { return false };
    if control_path() == "none" {
        return false;
    }
    let mut cmd = Command::new("ssh");
    cmd.env_clear().envs(util::base_env());
    cmd.args(["-O", "check"]).args(ssh_args(host, false));
    run_with_timeout(cmd, None, Duration::from_secs(5)).is_ok_and(|(ok, ..)| ok)
}

/// Opens the line to this host for a call that nobody asked for: with a key only, and never to a computer that is not
/// known here yet, also where the person's own settings would let that pass.
pub fn knock(host: &str) -> Result<(), String> {
    if line_is_there(host) {
        return Ok(());
    }
    let host = valid_host(host)?;
    let _slot = HostSlot::acquire(host, remote_timeout())?;
    let mut cmd = Command::new("ssh");
    cmd.env_clear().envs(util::base_env());
    cmd.args(["-o", "StrictHostKeyChecking=yes"]).args(ssh_args(host, false)).arg("exit");
    let (ok, _, err) = run_with_timeout(cmd, None, remote_timeout()).map_err(|e| format!("ssh {host}: {e}"))?;
    if ok { Ok(()) } else { Err(remote_error(host, &String::from_utf8_lossy(&err))) }
}

/// Runs `script` with sh on the remote host, feeds `stdin`, returns stdout bytes.
pub fn run_remote(host: &str, script: &str, stdin: Option<&[u8]>) -> Result<Vec<u8>, String> {
    let host = valid_host(host)?;
    let timeout = remote_timeout();
    let _slot = HostSlot::acquire(host, timeout)?;

    let mut cmd = Command::new("ssh");
    cmd.env_clear().envs(util::base_env());
    // ssh_args ends with `--` and the host; a second `--` would be sent to
    // the remote as the first word of the command.
    cmd.args(ssh_args(host, false));
    cmd.arg("sh");
    cmd.arg("-c");
    cmd.arg(sh_quote(&format!("{REMOTE_PATH_PREFIX}{script}")));

    let (ok, out, err) =
        run_with_timeout(cmd, stdin, timeout).map_err(|e| format!("ssh {host}: {e}"))?;
    if ok {
        Ok(out)
    } else {
        Err(remote_error(host, &String::from_utf8_lossy(&err)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What POSIX sh makes of a string built from single-quoted pieces and
    /// backslash escapes outside them.
    fn sh_unquote(q: &str) -> String {
        let mut out = String::new();
        let mut chars = q.chars();
        let mut quoted = false;
        while let Some(c) = chars.next() {
            match (quoted, c) {
                (false, '\'') => quoted = true,
                (true, '\'') => quoted = false,
                // fish treats `\\` and `\'` as escapes inside single quotes.
                (true, '\\') => panic!("backslash inside quotes in {q:?}"),
                (false, '\\') => out.push(chars.next().expect("dangling backslash")),
                (false, c) => panic!("unquoted character {c:?} in {q:?}"),
                (true, c) => out.push(c),
            }
        }
        assert!(!quoted, "unterminated quote in {q:?}");
        out
    }

    #[test]
    fn sh_quote_round_trips() {
        for s in [
            "",
            "plain",
            "two words",
            "it's",
            "'",
            "''",
            "a\\b",
            "ends with \\",
            "\\'",
            "'\\''",
            "$HOME `id` $(id) \"x\" ; & | > <",
            "line\nbreak\ttab",
            "-rf",
            "blåbær 日本",
            "!history",
        ] {
            assert_eq!(sh_unquote(&sh_quote(s)), s, "for {s:?}");
        }
    }

    #[test]
    fn sh_quote_keeps_backslashes_out_of_the_quotes() {
        assert_eq!(sh_quote("abc"), "'abc'");
        assert_eq!(sh_quote("it's"), "'it'\\''s'");
        assert_eq!(sh_quote("a\\b"), "'a'\\\\'b'");
        assert_eq!(sh_quote("x\\"), "'x'\\\\''");
    }

    #[test]
    fn valid_host_accepts_names_and_addresses() {
        for h in [
            "devvm",
            "user@host.example.com",
            "coder.workspace",
            "10.0.0.7",
            "fe80::1%en0",
            "host_1-b",
            "  padded  ",
        ] {
            assert_eq!(valid_host(h), Ok(h.trim()), "for {h:?}");
        }
    }

    #[test]
    fn valid_host_rejects_what_openssh_rejects() {
        for h in [
            "",
            "   ",
            "-oProxyCommand=touch /tmp/x",
            "-v",
            "two words",
            "tab\thost",
            "new\nline",
            "bell\u{7}",
            "a'b",
            "a`b",
            "a\"b",
            "a$b",
            "a\\b",
            "a;b",
            "a&b",
            "a<b",
            "a>b",
            "a|b",
            "a(b",
            "a)b",
            "a{b",
            "a}b",
            "a,b",
        ] {
            assert!(valid_host(h).is_err(), "accepted {h:?}");
        }
    }

    fn expanded_len(path: &str) -> usize {
        path.replace("%C", &"0".repeat(CONTROL_HASH_LEN)).len()
    }

    #[test]
    fn control_path_fits_the_socket_limit() {
        // Short home: beside the user's own ssh files.
        let (dir, path) = control_path_for("/Users/ola", 501);
        assert_eq!(dir, "/Users/ola/.ssh");
        assert_eq!(path, "/Users/ola/.ssh/t-%C");
        assert!(expanded_len(&path) <= 86);

        // The longest home that still fits: len + 48 = 86.
        let home38 = format!("/Users/{}", "a".repeat(31));
        assert_eq!(home38.len(), 38);
        let (_, path) = control_path_for(&home38, 501);
        assert!(path.starts_with(&home38));
        assert_eq!(expanded_len(&path), 86);

        // A 40-character home does not fit and moves to /tmp.
        let home40 = format!("/Users/{}", "a".repeat(33));
        assert_eq!(home40.len(), 40);
        let (dir, path) = control_path_for(&home40, 501);
        assert_eq!(dir, "/tmp/tether-501");
        assert_eq!(path, "/tmp/tether-501/%C");
        assert!(expanded_len(&path) <= 86);

        // Largest uid.
        let (_, path) = control_path_for(&"x".repeat(200), u32::MAX);
        assert!(expanded_len(&path) <= 86);
    }

    fn opt<'a>(args: &'a [String], key: &str) -> Option<&'a str> {
        args.windows(2)
            .find(|w| w[0] == "-o" && w[1].starts_with(&format!("{key}=")))
            .map(|w| &w[1][key.len() + 1..])
    }

    #[test]
    fn ssh_args_for_a_tab() {
        let a = args_with_control_path("devvm", true, "/Users/John Doe/.ssh/t-%C");
        assert_eq!(opt(&a, "EscapeChar"), Some("none"));
        assert_eq!(opt(&a, "RemoteCommand"), Some("none"));
        assert_eq!(opt(&a, "ClearAllForwardings"), Some("yes"));
        assert_eq!(opt(&a, "ServerAliveInterval"), Some("10"));
        assert_eq!(opt(&a, "ServerAliveCountMax"), Some("2"));
        assert_eq!(opt(&a, "ControlPath"), Some("\"/Users/John Doe/.ssh/t-%C\""));
        assert_eq!(opt(&a, "BatchMode"), None);
        assert!(!a.iter().any(|x| x == "-T"));
        assert!(!a.iter().any(|x| x.starts_with("ConnectTimeout")));
        assert_eq!(&a[a.len() - 2..], ["--", "devvm"]);
    }

    #[test]
    fn ssh_args_for_a_batch_call() {
        let a = args_with_control_path("devvm", false, "/h/.ssh/t-%C");
        assert_eq!(opt(&a, "BatchMode"), Some("yes"));
        assert_eq!(opt(&a, "EscapeChar"), None);
        assert_eq!(opt(&a, "RemoteCommand"), Some("none"));
        assert_eq!(opt(&a, "ClearAllForwardings"), Some("yes"));
        assert!(a.iter().any(|x| x == "-T"));
        assert!(!a.iter().any(|x| x.starts_with("ConnectTimeout")));
        assert_eq!(&a[a.len() - 2..], ["--", "devvm"]);
    }

    #[test]
    fn remote_error_names_a_missing_posix_shell() {
        let cmd = "'sh' is not recognized as an internal or external command,\r\noperable program or batch file.";
        let ps = "sh : The term 'sh' is not recognized as the name of a cmdlet, function, script file";
        for stderr in [cmd, ps] {
            let msg = remote_error("winbox", stderr);
            assert!(msg.starts_with("This host has no POSIX shell."), "{msg}");
        }
        assert!(remote_error("old", "Unmatched '.").contains("csh or tcsh"));
        assert_eq!(remote_error("h", "  Permission denied (publickey).\n"), "Permission denied (publickey).");
        assert_eq!(remote_error("h", ""), "ssh h: remote command failed");
    }

    #[test]
    fn host_slots_cap_calls_per_host() {
        let host = "slot-test-host";
        let held: Vec<HostSlot> = (0..MAX_CALLS_PER_HOST)
            .map(|_| HostSlot::acquire(host, Duration::from_millis(10)).expect("free slot"))
            .collect();
        // The fifth call waits and gives up; another host is not affected.
        assert!(HostSlot::acquire(host, Duration::from_millis(30)).is_err());
        assert!(HostSlot::acquire("slot-test-other", Duration::from_millis(10)).is_ok());
        // A waiting call gets the place as soon as one is given back.
        let waiter = thread::spawn(move || HostSlot::acquire(host, Duration::from_secs(5)).is_ok());
        thread::sleep(Duration::from_millis(50));
        drop(held);
        assert!(waiter.join().unwrap());
        assert!(host_slots().busy.lock().unwrap().get(host).is_none());
    }

    /// All that use it: Git of the guard, `gh`, the login shell, Claude's version and status, the build from
    /// source, and ssh. What they rely on holds on both sides of the moment where it looks less often.
    #[cfg(unix)]
    #[test]
    fn the_end_of_a_program_is_seen_soon_and_nothing_of_it_is_lost() {
        let sh = |script: &str, stdin: Option<&[u8]>| {
            let mut cmd = Command::new("/bin/sh");
            cmd.args(["-c", script]);
            run_with_timeout(cmd, stdin, Duration::from_secs(20)).unwrap()
        };
        for wait in ["0", "0.09", "0.11", "0.4"] {
            let (ok, out, err) = sh(&format!("printf before; sleep {wait}; printf after; echo no >&2; exit 3"), None);
            assert_eq!((ok, out.as_slice(), err.as_slice()), (false, &b"beforeafter"[..], &b"no\n"[..]), "{wait}");
        }
        // More than a pipe holds, both ways, from a program that is slow and from one that is quick.
        let much = vec![b'x'; 3_000_000];
        for script in ["cat", "sleep 0.2; cat"] {
            let (ok, out, _) = sh(script, Some(&much));
            assert!(ok && out == much, "{script}: {} bytes", out.len());
        }
        // The quickest of many, as starting one takes its time too. A look every 15 ms would never be below that.
        let took = (0..21).map(|_| {
            let t = Instant::now();
            sh(":", None);
            t.elapsed()
        });
        let quickest = took.min().unwrap();
        assert!(quickest < Duration::from_millis(15), "{quickest:?}");
    }

    #[cfg(unix)]
    #[test]
    fn run_with_timeout_returns_output_and_enforces_the_deadline() {
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", "cat; echo err >&2"]);
        let (ok, out, err) = run_with_timeout(cmd, Some(b"hello"), Duration::from_secs(5)).unwrap();
        assert!(ok);
        assert_eq!(out, b"hello");
        assert_eq!(err, b"err\n");

        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", "sleep 5"]);
        let started = Instant::now();
        let e = run_with_timeout(cmd, None, Duration::from_millis(200)).unwrap_err();
        assert!(e.starts_with("timed out after"), "{e}");
        assert!(started.elapsed() < Duration::from_secs(3));
    }
}
