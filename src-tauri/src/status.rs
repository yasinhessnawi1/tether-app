//! Program status (OSC 7501) read from a terminal's output, and who needs the person.
//!
//! The page draws the tab marks from the same sequence. The Dock badge is worked
//! out here because a covered window's page is throttled, and that is exactly
//! when a badge matters.

use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

/// The specification's cap on one report.
const MAX_REPORT: usize = 4096;

/// The answer to a program that asks whether its reports are understood.
pub const UNDERSTOOD: &[u8] = b"\x1b]7501;?\x1b\\";

enum At {
    Ground,
    Esc,
    /// Inside an OSC that may still be a status report.
    Osc(Vec<u8>),
    /// Inside another OSC; only its end matters.
    Skip,
    /// An ESC inside an OSC: the first half of its terminator. Holds what was collected.
    End(Option<Vec<u8>>),
}

/// Finds status reports in a byte stream that is cut at arbitrary places.
pub struct Scanner(At, Option<State>, bool, bool, bool);

/// What a program said last about itself.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum State {
    /// It takes a prompt.
    Idle,
    /// Working, or something this Tether does not know. A dialog may come any moment.
    Busy,
    Asks,
    /// Its last answer broke off, as when the internet is gone. It takes a prompt.
    Failed,
}

impl Default for Scanner {
    fn default() -> Self {
        Scanner(At::Ground, None, false, false, false)
    }
}

impl Scanner {
    /// The last report completed within `bytes`: does the program wait for the person?
    pub fn feed(&mut self, bytes: &[u8]) -> Option<bool> {
        const HEAD: &[u8] = b"7501;";
        let mut found = None;
        let mut i = 0;
        while i < bytes.len() {
            if matches!(self.0, At::Ground) {
                // nearly all output is plain: go to the next ESC at once
                match bytes[i..].iter().position(|&b| b == 0x1b) {
                    Some(p) => i += p + 1,
                    None => break,
                }
                self.0 = At::Esc;
                continue;
            }
            let b = bytes[i];
            i += 1;
            self.0 = match std::mem::replace(&mut self.0, At::Ground) {
                At::Ground => At::Ground,
                At::Esc => match b {
                    b']' => At::Osc(Vec::new()),
                    0x1b => At::Esc,
                    _ => At::Ground,
                },
                At::Osc(buf) if b == 0x07 => {
                    found = self.report(&buf).or(found);
                    At::Ground
                }
                At::Osc(buf) if b == 0x1b => At::End(Some(buf)),
                At::Osc(mut buf) => {
                    buf.push(b);
                    let n = buf.len().min(HEAD.len());
                    if buf[..n] == HEAD[..n] && buf.len() <= MAX_REPORT {
                        At::Osc(buf)
                    } else {
                        At::Skip
                    }
                }
                At::Skip => match b {
                    0x07 => At::Ground,
                    0x1b => At::End(None),
                    _ => At::Skip,
                },
                At::End(buf) => match b {
                    b'\\' => {
                        found = buf.and_then(|b| self.report(&b)).or(found);
                        At::Ground
                    }
                    // not a terminator: the ESC cancelled the OSC and starts something new
                    b']' => At::Osc(Vec::new()),
                    0x1b => At::Esc,
                    _ => At::Ground,
                },
            };
        }
        found
    }
}

impl Scanner {
    /// What the last report in kept output says.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn last(shown: &[u8]) -> Option<State> {
        let mut s = Scanner::default();
        s.feed(shown);
        s.state()
    }

    /// None: it has said nothing yet.
    pub fn state(&self) -> Option<State> {
        self.1
    }

    /// Whether it has worked since this was asked last, however short.
    pub fn worked(&mut self) -> bool {
        std::mem::take(&mut self.2)
    }

    /// Whether it has asked since this was asked last if its reports are understood here. Claude
    /// makes none before somebody has said so, see `UNDERSTOOD`.
    pub fn asked(&mut self) -> bool {
        std::mem::take(&mut self.3)
    }

    /// Whether it has said something of itself since this was asked last, new or not.
    pub fn said(&mut self) -> bool {
        std::mem::take(&mut self.4)
    }

    /// `7501;state=blocked:app=…`. None for a query or anything that names no state.
    fn report(&mut self, osc: &[u8]) -> Option<bool> {
        let text = std::str::from_utf8(osc.strip_prefix(b"7501;")?).ok()?;
        self.3 |= text == "?";
        // One of its agents or commands: that is not what the program itself does.
        if text.split(':').any(|kv| kv.starts_with("id=")) {
            return None;
        }
        let state = text.split(':').find_map(|kv| kv.strip_prefix("state="))?;
        self.4 = true;
        self.1 = Some(match state {
            // Claude says "idle" before its first prompt and "done" after each answer.
            "idle" | "done" => State::Idle,
            "blocked" => State::Asks,
            "error" => State::Failed,
            _ => State::Busy,
        });
        self.2 |= self.1 == Some(State::Busy);
        Some(matches!(state, "blocked" | "error"))
    }
}

type OnCount = Box<dyn Fn(usize) + Send + Sync>;

/// The terminals that wait for the person and have not been looked at since.
#[derive(Default)]
pub struct Waiting {
    ids: Mutex<HashSet<String>>,
    on_count: OnceLock<OnCount>,
}

impl Waiting {
    /// `f` gets the number of waiting terminals each time it changes.
    pub fn on_count(&self, f: impl Fn(usize) + Send + Sync + 'static) {
        let ids = self.ids.lock().unwrap_or_else(|p| p.into_inner());
        // Terminals taken over at start may wait already.
        if !ids.is_empty() {
            f(ids.len());
        }
        let _ = self.on_count.set(Box::new(f));
    }

    pub fn ids(&self) -> HashSet<String> {
        self.ids.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    pub fn set(&self, id: &str, waits: bool) {
        let mut ids = self.ids.lock().unwrap_or_else(|p| p.into_inner());
        let changed = if waits { ids.insert(id.to_string()) } else { ids.remove(id) };
        // called under the lock, so that two changes cannot report in the wrong order
        if let (true, Some(f)) = (changed, self.on_count.get()) {
            f(ids.len());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn the_question_whether_reports_are_understood_is_heard_once() {
        let mut s = Scanner::default();
        assert!(!s.asked());
        s.feed(b"\x1b]7501;state=idle\x07\x1b]0;?\x07");
        assert!(!s.asked());
        s.feed(b"\x1b]75");
        s.feed(UNDERSTOOD.strip_prefix(b"\x1b]75").unwrap());
        assert_eq!((s.asked(), s.asked(), s.state()), (true, false, Some(State::Idle)));
    }

    #[test]
    fn work_is_seen_also_when_it_is_over_at_once() {
        let mut s = Scanner::default();
        assert_eq!((s.state(), s.worked()), (None, false));
        s.feed(b"\x1b]7501;state=working\x07\x1b]7501;state=idle\x07");
        assert_eq!((s.state(), s.worked(), s.worked()), (Some(State::Idle), true, false));
        s.feed(b"\x1b]7501;state=blocked\x07");
        assert_eq!((s.state(), s.worked()), (Some(State::Asks), false));
        assert_eq!(Scanner::last(b"\x1b]7501;state=working\x07text\x1b]7501;state=done\x07more"), Some(State::Idle));
        assert_eq!(Scanner::last(b"text"), None);
    }

    /// Measured with Claude Code 2.1.358: each agent and command has lines of its own, with its id.
    #[test]
    fn what_runs_beside_it_does_not_speak_for_it() {
        let mut s = Scanner::default();
        s.feed(b"\x1b]7501;state=done:app=claude-code\x07");
        assert!(s.said() && !s.said());
        assert_eq!(s.feed(b"\x1b]7501;state=working:app=claude-code:id=a3ad:title=TG9v\x07\x1b]7501;state=clear:id=a3ad\x07\x1b]7501;id=a:state=blocked\x07"), None);
        assert_eq!((s.state(), s.worked(), s.said()), (Some(State::Idle), false, false));
    }

    #[test]
    fn reports_are_found_wherever_the_stream_is_cut() {
        let text = b"a\x1b[1mb\x1b]0;title 7501;state=blocked\x07\x1b]7501;state=blocked:app=x:msg=YQ==\x1b\\tail";
        for cut in 0..=text.len() {
            let mut s = Scanner::default();
            let found = [s.feed(&text[..cut]), s.feed(&text[cut..])];
            assert_eq!(found.iter().flatten().collect::<Vec<_>>(), [&true], "cut at {cut}");
        }
        let mut s = Scanner::default();
        let bytewise: Vec<bool> = text.iter().filter_map(|b| s.feed(&[*b])).collect();
        assert_eq!(bytewise, [true]);
    }

    #[test]
    fn states_and_what_is_not_a_report() {
        let of = |t: &str| Scanner::default().feed(t.as_bytes());
        assert_eq!(of("\x1b]7501;state=blocked:kind=permission\x07"), Some(true));
        assert_eq!(of("\x1b]7501;app=x:state=error\x07"), Some(true));
        for s in ["working", "done", "idle", "clear", "later-invention"] {
            assert_eq!(of(&format!("\x1b]7501;state={s}\x07")), Some(false), "{s}");
        }
        // The last one counts.
        assert_eq!(of("\x1b]7501;state=blocked\x07\x1b]7501;state=working\x07"), Some(false));
        for t in ["\x1b]7501;?\x07", "\x1b]75010;state=blocked\x07", "\x1b]7501;state=blocked", "7501;state=blocked\x07", "\x1b]52;c;7501;state=blocked\x07"] {
            assert_eq!(of(t), None, "{t:?}");
        }
        // Too long is dropped, and the scanner is well again afterwards.
        let long = format!("\x1b]7501;msg={}:state=blocked\x07\x1b]7501;state=error\x07", "A".repeat(5000));
        assert_eq!(of(&long), Some(true));
        assert_eq!(of(&long[..5040]), None);
    }

    #[test]
    fn the_count_is_told_once_per_change() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let w = Waiting::default();
        let s = Arc::clone(&seen);
        w.on_count(move |n| s.lock().unwrap().push(n));
        w.set("a", true);
        w.set("a", true);
        w.set("b", true);
        w.set("a", false);
        w.set("c", false);
        w.set("b", false);
        assert_eq!(*seen.lock().unwrap(), [1, 2, 1, 0]);
    }
}
