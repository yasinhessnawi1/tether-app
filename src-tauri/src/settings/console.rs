//! The terminal key by key, for the list of the settings. What it was before comes back in any case.

use std::io::{BufRead, Write};
use std::time::Duration;

/// Another screen, no cursor, and lines that are cut at the edge.
const BEGIN: &str = "\x1b[?1049h\x1b[?25l\x1b[?7l";
const END: &str = "\x1b[?7h\x1b[?25h\x1b[?1049l";
/// The rest of a key that comes over a slow line.
const REST: Duration = Duration::from_millis(100);

pub struct Console(#[allow(dead_code)] sys::Raw);

impl Console {
    /// None where the terminal can only write lines.
    pub fn open() -> Option<Console> {
        if std::env::var("TERM").is_ok_and(|t| t == "dumb") {
            return None;
        }
        let raw = sys::Raw::open()?;
        print(BEGIN);
        Some(Console(raw))
    }

    /// Columns and rows.
    pub fn size(&self) -> (usize, usize) {
        sys::size().filter(|(w, h)| *w > 0 && *h > 0).unwrap_or((80, 24))
    }

    pub fn show(&self, screen: &str) {
        print(screen);
    }

    /// What was typed, None after a while without. An error: the terminal is gone.
    pub fn read(&self, within: Duration) -> std::io::Result<Option<Vec<u8>>> {
        if !sys::ready(within) {
            return Ok(None);
        }
        let mut typed = take()?;
        while typed.ends_with(b"\x1b") || typed.ends_with(b"\x1b[") || typed.ends_with(b"\x1bO") {
            if !sys::ready(REST) {
                break;
            }
            typed.extend(take()?);
        }
        Ok(Some(typed))
    }
}

impl Drop for Console {
    fn drop(&mut self) {
        print(END);
    }
}

fn print(text: &str) {
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(text.as_bytes()).and_then(|()| out.flush());
}

fn take() -> std::io::Result<Vec<u8>> {
    let mut from = std::io::stdin().lock();
    let typed = from.fill_buf()?.to_vec();
    from.consume(typed.len());
    if typed.is_empty() { Err(std::io::ErrorKind::UnexpectedEof.into()) } else { Ok(typed) }
}

#[cfg(unix)]
mod sys {
    use std::time::Duration;

    pub struct Raw(libc::termios);

    impl Raw {
        pub fn open() -> Option<Raw> {
            // SAFETY: plain data that the system fills, for a descriptor that every process has.
            unsafe {
                let mut was: libc::termios = std::mem::zeroed();
                if libc::tcgetattr(0, &mut was) != 0 {
                    return None;
                }
                let mut raw = was;
                libc::cfmakeraw(&mut raw);
                (libc::tcsetattr(0, libc::TCSAFLUSH, &raw) == 0).then_some(Raw(was))
            }
        }
    }

    impl Drop for Raw {
        fn drop(&mut self) {
            // SAFETY: what `open` read.
            unsafe { libc::tcsetattr(0, libc::TCSAFLUSH, &self.0) };
        }
    }

    pub fn size() -> Option<(usize, usize)> {
        // SAFETY: plain data that the system fills.
        unsafe {
            let mut s: libc::winsize = std::mem::zeroed();
            (libc::ioctl(1, libc::TIOCGWINSZ, &mut s) == 0).then_some((s.ws_col as usize, s.ws_row as usize))
        }
    }

    pub fn ready(within: Duration) -> bool {
        let mut on = libc::pollfd { fd: 0, events: libc::POLLIN, revents: 0 };
        // SAFETY: one entry, as it says. A signal in between counts as nothing typed.
        unsafe { libc::poll(&mut on, 1, within.as_millis() as libc::c_int) > 0 }
    }
}

#[cfg(windows)]
mod sys {
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
    use windows_sys::Win32::System::Console::{
        GetConsoleMode, GetConsoleScreenBufferInfo, GetStdHandle, PeekConsoleInputW, ReadConsoleInputW, SetConsoleMode, CONSOLE_SCREEN_BUFFER_INFO, ENABLE_PROCESSED_OUTPUT, ENABLE_VIRTUAL_TERMINAL_INPUT,
        ENABLE_VIRTUAL_TERMINAL_PROCESSING, INPUT_RECORD, KEY_EVENT, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
    };
    use windows_sys::Win32::System::Threading::WaitForSingleObject;

    /// How both were before.
    pub struct Raw(u32, u32);

    impl Raw {
        pub fn open() -> Option<Raw> {
            let (mut typed, mut shown) = (0, 0);
            // SAFETY: only asks about and changes the console of this process.
            unsafe {
                let (from, to) = (GetStdHandle(STD_INPUT_HANDLE), GetStdHandle(STD_OUTPUT_HANDLE));
                if GetConsoleMode(from, &mut typed) == 0 || GetConsoleMode(to, &mut shown) == 0 {
                    return None;
                }
                let raw = Raw(typed, shown);
                // An old console knows no such screen: then `raw` puts back what was.
                (SetConsoleMode(to, shown | ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING) != 0 && SetConsoleMode(from, ENABLE_VIRTUAL_TERMINAL_INPUT) != 0).then_some(raw)
            }
        }
    }

    impl Drop for Raw {
        fn drop(&mut self) {
            // SAFETY: as above, with what `open` read.
            unsafe {
                SetConsoleMode(GetStdHandle(STD_INPUT_HANDLE), self.0);
                SetConsoleMode(GetStdHandle(STD_OUTPUT_HANDLE), self.1);
            }
        }
    }

    pub fn size() -> Option<(usize, usize)> {
        // SAFETY: plain data that the system fills.
        unsafe {
            let mut s: CONSOLE_SCREEN_BUFFER_INFO = std::mem::zeroed();
            let w = (GetConsoleScreenBufferInfo(GetStdHandle(STD_OUTPUT_HANDLE), &mut s) != 0).then_some(s.srWindow)?;
            Some(((w.Right - w.Left + 1).max(0) as usize, (w.Bottom - w.Top + 1).max(0) as usize))
        }
    }

    /// Whether something was typed. A key that is let go, a mouse and the like count for the system too, and
    /// reading would then wait for the next key: they are taken away here.
    pub fn ready(within: Duration) -> bool {
        const PAGE_UP: u16 = 0x21;
        const DOWN: u16 = 0x28;
        let until = Instant::now() + within;
        loop {
            // SAFETY: a handle of this process, and room for the one record that is asked for.
            unsafe {
                let from = GetStdHandle(STD_INPUT_HANDLE);
                let (mut one, mut n): (INPUT_RECORD, u32) = (std::mem::zeroed(), 0);
                if PeekConsoleInputW(from, &mut one, 1, &mut n) != 0 && n == 1 {
                    let key = one.Event.KeyEvent;
                    if one.EventType == KEY_EVENT as u16 && key.bKeyDown != 0 && (key.uChar.UnicodeChar != 0 || (PAGE_UP..=DOWN).contains(&key.wVirtualKeyCode)) {
                        return true;
                    }
                    ReadConsoleInputW(from, &mut one, 1, &mut n);
                    continue;
                }
                let left = until.saturating_duration_since(Instant::now());
                if left.is_zero() || WaitForSingleObject(from, left.as_millis() as u32 + 1) != WAIT_OBJECT_0 {
                    return false;
                }
            }
        }
    }
}
