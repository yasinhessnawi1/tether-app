//! What a terminal has shown, kept so that a new page or a new Tether can show it again.
//!
//! The last part of the output is kept as raw bytes. Modes a program set before that part
//! (alternate screen, mouse reporting, bracketed paste) would be lost with the bytes that
//! set them, so the bytes that leave are read for modes and `replay` starts by setting them.

use std::collections::VecDeque;

const KEEP: usize = 1024 * 1024;
/// Output leaves in steps of this size, not byte by byte.
const STEP: usize = 64 * 1024;
/// A control sequence longer than this is not one that sets modes.
const MAX_CSI: usize = 128;

/// Private modes that change what the page's terminal does. Synchronized output (2026) is
/// left out: replaying it without its end would hold the screen back.
const MODES: &[u16] = &[1, 5, 6, 7, 12, 25, 45, 47, 1000, 1002, 1003, 1004, 1005, 1006, 1015, 1016, 1047, 1049, 2004, 2031];
/// Setting one of these replaces the others; resetting any turns mouse reporting off.
const MOUSE: &[u16] = &[1000, 1002, 1003];

#[derive(Default)]
enum At {
    #[default]
    Ground,
    Esc,
    /// ESC and an intermediate byte: one more byte belongs to it.
    EscMore,
    Csi(Vec<u8>),
    /// OSC, DCS, APC, PM or SOS, up to BEL or ESC \.
    Text,
    TextEsc,
}

/// The modes in force after the bytes it was fed.
#[derive(Default)]
struct Modes {
    at: At,
    /// In the order they were last changed.
    set: Vec<(u16, bool)>,
    keypad: bool,
}

impl Modes {
    fn feed(&mut self, b: u8) {
        self.at = match std::mem::take(&mut self.at) {
            At::Ground if b == 0x1b => At::Esc,
            At::Ground => At::Ground,
            At::Esc => match b {
                b'[' => At::Csi(Vec::new()),
                b']' | b'P' | b'_' | b'^' | b'X' => At::Text,
                0x20..=0x2f => At::EscMore,
                0x1b => At::Esc,
                b'=' | b'>' => {
                    self.keypad = b == b'=';
                    At::Ground
                }
                b'c' => {
                    *self = Modes::default();
                    At::Ground
                }
                _ => At::Ground,
            },
            At::EscMore => At::Ground,
            At::Csi(mut buf) => match b {
                0x40..=0x7e => {
                    self.csi(&buf, b);
                    At::Ground
                }
                0x1b => At::Esc,
                _ if buf.len() < MAX_CSI => {
                    buf.push(b);
                    At::Csi(buf)
                }
                _ => At::Ground,
            },
            At::Text => match b {
                0x07 => At::Ground,
                0x1b => At::TextEsc,
                _ => At::Text,
            },
            At::TextEsc => match b {
                b'\\' => At::Ground,
                // not a terminator: the ESC ended the text and starts something new
                _ => {
                    self.at = At::Esc;
                    return self.feed(b);
                }
            },
        };
    }

    fn csi(&mut self, params: &[u8], last: u8) {
        let on = match last {
            b'h' => true,
            b'l' => false,
            _ => return,
        };
        let Some(list) = params.strip_prefix(b"?").and_then(|p| std::str::from_utf8(p).ok()) else { return };
        for n in list.split(';').filter_map(|n| n.parse::<u16>().ok()).filter(|n| MODES.contains(n)) {
            self.set.retain(|(m, _)| *m != n && !(MOUSE.contains(&n) && !on && MOUSE.contains(m)));
            self.set.push((n, on));
        }
    }

    fn at_rest(&self) -> bool {
        matches!(self.at, At::Ground)
    }

    fn restore(&self) -> Vec<u8> {
        let mut s = String::new();
        for (n, on) in &self.set {
            s.push_str(&format!("\x1b[?{n}{}", if *on { 'h' } else { 'l' }));
        }
        if self.keypad {
            s.push_str("\x1b=");
        }
        s.into_bytes()
    }
}

#[derive(Default)]
pub struct History {
    kept: VecDeque<u8>,
    /// In force where `kept` begins.
    before: Modes,
}

impl History {
    pub fn push(&mut self, bytes: &[u8]) {
        self.kept.extend(bytes);
        if self.kept.len() < KEEP + STEP {
            return;
        }
        let surplus = self.kept.len() - KEEP;
        for b in self.kept.drain(..surplus) {
            self.before.feed(b);
        }
        // Never begin inside a control sequence or a character.
        while let Some(&b) = self.kept.front() {
            if self.before.at_rest() && b & 0xc0 != 0x80 {
                break;
            }
            self.before.feed(b);
            self.kept.pop_front();
        }
    }

    /// Bytes that bring a fresh terminal of the same size to where this one is.
    pub fn replay(&self) -> Vec<u8> {
        let mut out = self.before.restore();
        let (a, b) = self.kept.as_slices();
        out.extend_from_slice(a);
        out.extend_from_slice(b);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn modes(text: &str) -> String {
        let mut m = Modes::default();
        text.bytes().for_each(|b| m.feed(b));
        assert!(m.at_rest(), "{text:?}");
        String::from_utf8(m.restore()).unwrap().replace('\x1b', "^")
    }

    #[test]
    fn modes_are_followed() {
        assert_eq!(modes("plain \x1b[31mred\x1b[0m"), "");
        assert_eq!(modes("\x1b[?1049h\x1b[?2004h\x1b[?25l"), "^[?1049h^[?2004h^[?25l");
        assert_eq!(modes("\x1b[?1000;1002;1006h"), "^[?1000h^[?1002h^[?1006h");
        assert_eq!(modes("\x1b[?1000h\x1b[?1003h\x1b[?1006h\x1b[?1000l"), "^[?1006h^[?1000l");
        assert_eq!(modes("\x1b[?2004h\x1b[?2004l"), "^[?2004l");
        assert_eq!(modes("\x1b[?2026h\x1b[?9999h\x1b[4h"), "");
        assert_eq!(modes("\x1b=\x1b[?1h"), "^[?1h^=");
        assert_eq!(modes("\x1b=\x1b[?1h\x1bc"), "");
        // Text inside a title or a string is not a mode.
        assert_eq!(modes("\x1b]0;[?1049h\x07\x1bP[?1h\x1b\\\x1b(B"), "");
        assert_eq!(modes("\x1b]0;cut\x1b[?1h"), "^[?1h");
    }

    #[test]
    fn short_output_comes_back_as_it_was() {
        let mut h = History::default();
        h.push(b"one\x1b[?1049h");
        h.push(b"two");
        assert_eq!(h.replay(), b"one\x1b[?1049htwo");
    }

    #[test]
    fn old_output_leaves_and_its_modes_stay() {
        let mut h = History::default();
        h.push(b"\x1b[?1049h\x1b[?1006h");
        let line = "\x1b[38;5;12mblåbær\x1b[0m \x1b]8;;https://example.com\x07x\x1b]8;;\x07\r\n".as_bytes();
        for chunk in line.repeat(60_000).chunks(1013) {
            h.push(chunk);
        }
        h.push(b"END");
        let r = h.replay();
        let rest = r.strip_prefix(b"\x1b[?1049h\x1b[?1006h".as_slice()).expect("modes first");
        assert!(rest.len() <= KEEP + STEP && rest.len() > KEEP - 100, "{}", rest.len());
        assert!(rest.ends_with(b"END"));
        // A clean start: whole characters, and a rest that is a tail of the line's own pieces.
        assert!(std::str::from_utf8(rest).is_ok());
        let mut m = Modes::default();
        rest.iter().for_each(|b| m.feed(*b));
        assert!(m.at_rest());
        // Replaying a replay changes nothing: Tether to keeper to Tether.
        let mut again = History::default();
        again.push(&r);
        assert_eq!(again.replay(), r);
    }
}
