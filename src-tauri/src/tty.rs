//! The terminal itself, as the system hands it out: read, write, resize, hang up.

use std::io::Write;

use portable_pty::{CommandBuilder, PtySize};

use crate::pty::Ended;

pub use imp::*;

pub type Writer = Box<dyn Write + Send>;

#[cfg(unix)]
mod imp {
    use super::*;
    use std::fs::File;
    use std::io::Read;
    use portable_pty::{native_pty_system, Child, MasterPty};
    use std::os::fd::{AsRawFd, BorrowedFd};
    use std::os::unix::net::UnixStream;
    use std::os::fd::OwnedFd;
    use std::time::{Duration, Instant};

    /// The master on a descriptor of our own, for reading, writing and handing over.
    /// portable-pty's writer types a newline and Ctrl-D into the program when it is dropped; a
    /// File does not. The copy is close-on-exec, so ssh and browser children never hold the PTY.
    pub struct Tty(pub File);

    pub struct Reader {
        master: File,
        stop: UnixStream,
        /// Readable once the program itself has ended. Only Linux needs it: there a terminal stays open
        /// for as long as anything the program left behind holds it.
        leader: Option<OwnedFd>,
        /// The program has ended, and this long is still waited for the last output, all in all.
        left: Option<Duration>,
    }

    const LAST_WORDS: Duration = Duration::from_millis(300);

    enum Next {
        Output,
        Stopped,
        Over,
    }

    #[cfg(target_os = "linux")]
    fn watch(pid: Option<u32>) -> Option<OwnedFd> {
        use std::os::fd::FromRawFd;
        // SAFETY: only takes numbers, and the descriptor it returns is nobody else's.
        unsafe {
            let fd = libc::syscall(libc::SYS_pidfd_open, pid? as libc::pid_t, 0);
            (fd >= 0).then(|| OwnedFd::from_raw_fd(fd as i32))
        }
    }

    /// Elsewhere the terminal ends with its program.
    #[cfg(not(target_os = "linux"))]
    fn watch(_: Option<u32>) -> Option<OwnedFd> {
        None
    }

    /// Makes the reader stop and leaves the program alone.
    pub struct Stop(UnixStream);

    pub type Program = Box<dyn Child + Send + Sync>;

    /// The program becomes a child of this process.
    pub fn start(cmd: CommandBuilder, size: PtySize, _: &str, _: &str, _: Option<u32>) -> Result<(Tty, Option<u32>, Program), String> {
        let pair = native_pty_system().openpty(size).map_err(|e| format!("openpty failed: {e}"))?;
        let mut child = pair.slave.spawn_command(cmd).map_err(|e| format!("spawn failed: {e}"))?;
        drop(pair.slave);
        match Tty::own(pair.master) {
            Ok(m) => Ok((m, child.process_id(), child)),
            Err(e) => {
                let _ = child.kill();
                Err(e)
            }
        }
    }

    /// Some once the program is gone.
    pub fn ended(child: &mut Program) -> Option<Ended> {
        match child.try_wait() {
            Ok(None) => None,
            Ok(Some(s)) => Some(Ended::of(s.exit_code(), s.signal())),
            Err(_) => Some(Ended::default()),
        }
    }

    impl Tty {
        fn own(master: Box<dyn MasterPty + Send>) -> Result<Tty, String> {
            let fd = master.as_raw_fd().ok_or("pty has no file descriptor")?;
            // SAFETY: the descriptor belongs to `master`, which outlives this borrow.
            let owned = unsafe { BorrowedFd::borrow_raw(fd) }
                .try_clone_to_owned()
                .map_err(|e| format!("pty master failed: {e}"))?;
            Ok(Tty(File::from(owned)))
        }

        fn dup(&self) -> Result<File, String> {
            self.0.try_clone().map_err(|e| format!("pty descriptor failed: {e}"))
        }

        pub fn writer(&self) -> Result<Writer, String> {
            Ok(Box::new(self.dup()?))
        }

        pub fn reader(&self, pid: Option<u32>) -> Result<(Reader, Stop), String> {
            let (stop, stopped) = UnixStream::pair().map_err(|e| format!("pty control failed: {e}"))?;
            Ok((Reader { master: self.dup()?, stop: stopped, leader: watch(pid), left: None }, Stop(stop)))
        }

        pub fn resize(&self, s: PtySize) -> Result<(), String> {
            let ws = libc::winsize { ws_row: s.rows, ws_col: s.cols, ws_xpixel: 0, ws_ypixel: 0 };
            // SAFETY: the descriptor is open and the kernel only reads the struct.
            if unsafe { libc::ioctl(self.0.as_raw_fd(), libc::TIOCSWINSZ as _, &ws) } != 0 {
                return Err(format!("resize failed: {}", std::io::Error::last_os_error()));
            }
            Ok(())
        }

        /// The process that takes a terminal over is told these with the terminal.
        pub fn note(&self, _: &str) {}

        pub fn seen(&self) {}

        pub fn over(&self) {}

        /// What a closing terminal does. With a shell as leader the foreground job has its own
        /// process group.
        pub fn hang_up(&self, pid: Option<u32>) {
            signal(pid, libc::SIGHUP);
            signal_group(self.foreground(), libc::SIGHUP);
        }

        /// For what ignored `hang_up`. The leader must still be there: then the terminal and its
        /// foreground group are still this tab's.
        pub fn kill(&self, pid: Option<u32>) {
            signal_group(self.foreground(), libc::SIGKILL);
            signal(pid, libc::SIGKILL);
        }

        /// The process group in the foreground of this terminal.
        fn foreground(&self) -> Option<i32> {
            // SAFETY: only takes the descriptor, which is open.
            let pgid = unsafe { libc::tcgetpgrp(self.0.as_raw_fd()) };
            (pgid > 0).then_some(pgid)
        }
    }

    fn signal(pid: Option<u32>, sig: i32) {
        if let Some(pid) = pid.filter(|p| *p > 1) {
            // SAFETY: kill only takes numbers; a stale pid gives ESRCH.
            unsafe {
                libc::kill(pid as i32, sig);
            }
        }
    }

    fn signal_group(pgid: Option<i32>, sig: i32) {
        if let Some(pgid) = pgid.filter(|p| *p > 1) {
            // SAFETY: as above.
            unsafe {
                libc::killpg(pgid, sig);
            }
        }
    }

    impl Stop {
        pub fn now(&mut self) {
            let _ = self.0.write_all(&[1]);
        }
    }

    impl Reader {
        /// None when it was told to stop; 0 when the terminal has ended.
        pub fn read(&mut self, buf: &mut [u8]) -> Option<usize> {
            loop {
                match self.ready() {
                    Next::Stopped => return None,
                    Next::Over => return Some(0),
                    Next::Output => {}
                }
                match self.master.read(buf) {
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    r => return Some(r.unwrap_or(0)),
                }
            }
        }

        /// Waits for output, and for whatever ends it.
        fn ready(&mut self) -> Next {
            let mut fds = [
                libc::pollfd { fd: self.stop.as_raw_fd(), events: libc::POLLIN, revents: 0 },
                libc::pollfd { fd: self.master.as_raw_fd(), events: libc::POLLIN, revents: 0 },
                libc::pollfd { fd: self.leader.as_ref().map_or(-1, |l| l.as_raw_fd()), events: libc::POLLIN, revents: 0 },
            ];
            loop {
                let (since, wait) = (Instant::now(), self.left.map_or(-1, |l| l.as_millis() as i32));
                // SAFETY: three valid entries, their descriptors open for the whole call. -1 is passed over.
                let n = unsafe { libc::poll(fds.as_mut_ptr(), 3, wait) };
                if let Some(left) = &mut self.left {
                    *left = left.saturating_sub(since.elapsed());
                }
                if n < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                if n == 0 {
                    return Next::Over;
                }
                if n > 0 && fds[0].revents != 0 {
                    let mut b = [0u8; 1];
                    if matches!((&self.stop).read(&mut b), Ok(1)) {
                        return Next::Stopped;
                    }
                    // The entry is gone without a word: the terminal itself says when it ends.
                    fds[0].fd = -1;
                    continue;
                }
                if n > 0 && fds[1].revents == 0 {
                    // The program has ended; what it left behind does not keep the terminal.
                    (fds[2].fd, self.leader, self.left) = (-1, None, Some(LAST_WORDS));
                    continue;
                }
                return Next::Output;
            }
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use crate::hold::{self, About, Held};

    pub use crate::hold::Program;

    /// A terminal in a process of its own.
    pub struct Tty(Held);

    pub struct Reader(hold::Reader);

    /// Nothing takes a terminal over inside this process, so the reader reads until the end.
    pub struct Stop;

    pub fn start(cmd: CommandBuilder, size: PtySize, id: &str, note: &str, seat: Option<u32>) -> Result<(Tty, Option<u32>, Program), String> {
        let (held, about) = hold::start(hold::Start { seat, ..hold::Start::new(&cmd, size, id, note) })?;
        let program = held.program();
        Ok((Tty(held), about.pid, program))
    }

    pub fn ended(p: &mut Program) -> Option<Ended> {
        p.ended()
    }

    impl Tty {
        /// One that ran before this Tether, and what it has shown.
        pub fn back(held: Held, _: &About) -> (Tty, Program, Vec<u8>) {
            let (program, past) = (held.program(), held.take_past());
            (Tty(held), program, past)
        }

        pub fn writer(&self) -> Result<Writer, String> {
            Ok(Box::new(self.0.keys()))
        }

        pub fn reader(&self, _: Option<u32>) -> Result<(Reader, Stop), String> {
            Ok((Reader(self.0.reader().map_err(|e| format!("pty reader failed: {e}"))?), Stop))
        }

        pub fn resize(&self, s: PtySize) -> Result<(), String> {
            self.0.resize(s.cols, s.rows).map_err(|e| format!("resize failed: {e}"))
        }

        pub fn note(&self, note: &str) {
            self.0.note(note);
        }

        pub fn seen(&self) {
            self.0.seen();
        }

        /// `touched`: something may stand at its prompt.
        pub fn leave(&self, touched: bool) {
            self.0.touched(touched);
            self.0.leave();
        }

        /// The holder closes the terminal, and ends what does not listen.
        pub fn hang_up(&self, _: Option<u32>) {
            self.0.end();
        }

        /// The program has ended and everybody knows how.
        pub fn over(&self) {
            self.0.end();
        }

        pub fn kill(&self, pid: Option<u32>) {
            if let Some(pid) = pid {
                crate::os::terminate(pid);
            }
        }
    }

    impl Reader {
        /// 0 when the terminal has ended.
        pub fn read(&mut self, buf: &mut [u8]) -> Option<usize> {
            Some(self.0.read(buf))
        }
    }
}
