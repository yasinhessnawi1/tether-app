//! A session with the tick "Call me when it stops" is heard: the Mac's own voice says its name and
//! what happened. Nothing of a conversation is said, except a sentence the session chose for it.
//!
//! The tick stands in the note of its terminal, so it outlives a restart of Tether.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::pty::{Doing, PtyManager};

/// So long it has to rest. Between two steps of its work it rests for a moment only.
const RESTS: Duration = Duration::from_secs(5);
const ASKS: Duration = Duration::from_secs(2);
const FAILS: Duration = Duration::from_secs(180);
const LOOK: Duration = Duration::from_secs(1);
/// A session's own calls come no closer than this.
const APART: Duration = Duration::from_secs(60);
const NAME: usize = 60;
const SENTENCE: usize = 200;

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Why {
    Done,
    Asks,
    Failed,
    Ended,
}

/// What is known about one session with the tick.
#[derive(Default)]
struct Watch {
    /// Since the last call, or since it was looked at.
    worked: bool,
    now: Option<(Doing, Instant)>,
    told: bool,
}

impl Watch {
    /// `looked`: the person has this tab in front of them.
    fn step(&mut self, doing: Doing, looked: bool, at: Instant) -> Option<Why> {
        let since = match self.now {
            Some((d, since)) if d == doing => since,
            _ => {
                self.now = Some((doing, at));
                self.told = false;
                at
            }
        };
        let (why, after) = match doing {
            Doing::Works => {
                self.worked = true;
                return None;
            }
            Doing::Rests => (Why::Done, RESTS),
            Doing::Asks => (Why::Asks, ASKS),
            // Tether itself tells it to go on once the internet is back: a short break is no call.
            Doing::Failed => (Why::Failed, FAILS),
            Doing::Ended => (Why::Ended, Duration::ZERO),
        };
        if self.told || at.duration_since(since) < after {
            return None;
        }
        self.told = true;
        let worked = std::mem::take(&mut self.worked);
        (worked && !looked).then_some(why)
    }
}

/// Plain words: the voice of the Mac also knows commands, in double square brackets.
fn plain(s: &str, most: usize) -> String {
    let s: String = s.chars().map(|c| if c.is_control() || "[]".contains(c) { ' ' } else { c }).collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(most).collect()
}

/// `beside`: something of it still runs in the background.
fn sentence(name: &str, why: Why, beside: bool) -> String {
    let name = plain(name, NAME);
    let name = if name.is_empty() { "A session".into() } else { name };
    match why {
        Why::Done if beside => format!("{name} has stopped, and something of it still runs in the background."),
        Why::Done => format!("{name} is done."),
        Why::Asks => format!("{name} asks you something."),
        Why::Failed => format!("{name} has stopped on an error."),
        Why::Ended => format!("{name} has ended."),
    }
}

/// The name of a session with the tick.
fn ticked(note: &str) -> Option<String> {
    let title = crate::pty::claude_title(note)?;
    (serde_json::from_str::<Value>(note).ok()?["calls"] == true).then_some(title)
}

#[derive(Default)]
pub struct Calls {
    last: Mutex<HashMap<String, Instant>>,
}

impl Calls {
    /// Whether this session may call by itself now, and with which words.
    fn may(&self, tab: &str, note: Option<&str>, text: &str, at: Instant) -> Result<String, String> {
        let name = note.and_then(ticked).ok_or("The person has not asked this session to call. They can: right-click its tab, \"Call me when it stops\". Put it on the shelf instead.")?;
        let text = plain(text, SENTENCE);
        if text.is_empty() {
            return Err("Say what for, in one short sentence.".into());
        }
        let mut last = self.last.lock().unwrap_or_else(|p| p.into_inner());
        if last.get(tab).is_some_and(|l| at.duration_since(*l) < APART) {
            return Err("It called less than a minute ago.".into());
        }
        last.insert(tab.into(), at);
        Ok(format!("{}: {text}", plain(&name, NAME)))
    }
}

/// Looks at the sessions with the tick for as long as Tether runs. `looked`: the tab in front of
/// the person, if Tether is in front. `asked`: whether the last answer in a tab ends with a question,
/// see `written`. `call`: a tab, and what to say.
pub fn watch(ptys: PtyManager, looked: impl Fn() -> Option<String> + Send + 'static, asked: impl Fn(&str) -> bool + Send + 'static, call: impl Fn(&str, String) + Send + 'static) {
    let _ = std::thread::Builder::new().name("call".into()).spawn(move || {
        let mut all: HashMap<String, Watch> = HashMap::new();
        loop {
            std::thread::sleep(LOOK);
            // None: the terminals are on their way to the next Tether, which calls.
            let Some(there) = ptys.list_settled() else { continue };
            let there: Vec<(String, String)> = there.into_iter().filter_map(|p| Some((ticked(&p.note)?, p.id))).collect();
            all.retain(|id, _| there.iter().any(|(_, i)| i == id));
            let front = looked();
            for (name, id) in there {
                let Some(doing) = ptys.doing(&id) else { continue };
                if let Some(why) = all.entry(id.clone()).or_default().step(doing, front.as_deref() == Some(&id), Instant::now()) {
                    let why = if why == Why::Done && asked(&id) { Why::Asks } else { why };
                    call(&id, sentence(&name, why, ptys.beside(&id) == Some(true)));
                }
            }
        }
    });
}

/// Says it, and returns when it is said: one sentence after another. Not while any program hears a
/// microphone: the person talks to Tether, or to somebody else. A call that begins cuts it off.
#[cfg(target_os = "macos")]
pub fn say(text: &str) -> bool {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|p| p.into_inner());
    speak(std::process::Command::new("/usr/bin/say"), text, mic::in_use)
}

#[cfg(not(target_os = "macos"))]
pub fn say(_: &str) -> bool {
    false
}

/// Whether `voice` has said all of `text`. `busy` is asked before the first word and until the last.
#[cfg(any(target_os = "macos", all(unix, test)))]
fn speak(mut voice: std::process::Command, text: &str, busy: impl Fn() -> bool) -> bool {
    use std::io::Write;
    use std::process::Stdio;
    if busy() {
        return false;
    }
    // By its input: the list of programs is open to everybody.
    let Ok(mut c) = voice.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() else { return false };
    let wrote = c.stdin.take().is_some_and(|mut i| i.write_all(text.as_bytes()).is_ok());
    loop {
        match c.try_wait() {
            Ok(Some(s)) => return s.success() && wrote,
            Ok(None) if !busy() => std::thread::sleep(Duration::from_millis(100)),
            _ => {
                let _ = c.kill();
                let _ = c.wait();
                return false;
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod mic {
    use std::ffi::c_void;
    use std::ptr::null;

    const SYSTEM: u32 = 1;

    #[repr(C)]
    struct Address {
        what: u32,
        scope: u32,
        element: u32,
    }

    #[link(name = "CoreAudio", kind = "framework")]
    extern "C" {
        fn AudioObjectGetPropertyDataSize(object: u32, address: *const Address, more: u32, with: *const c_void, size: *mut u32) -> i32;
        fn AudioObjectGetPropertyData(object: u32, address: *const Address, more: u32, with: *const c_void, size: *mut u32, out: *mut c_void) -> i32;
    }

    fn address(what: &[u8; 4], scope: &[u8; 4]) -> Address {
        Address { what: u32::from_be_bytes(*what), scope: u32::from_be_bytes(*scope), element: 0 }
    }

    fn number(object: u32, what: &[u8; 4]) -> Option<u32> {
        let (mut out, mut size) = (0u32, 4u32);
        // SAFETY: only asked for properties that are one u32, and `size` says that there is room for it.
        let r = unsafe { AudioObjectGetPropertyData(object, &address(what, b"glob"), 0, null(), &mut size, (&mut out as *mut u32).cast()) };
        (r == 0 && size == 4).then_some(out)
    }

    /// The objects a property names; None when this system does not know it.
    fn list(object: u32, what: &[u8; 4], scope: &[u8; 4]) -> Option<Vec<u32>> {
        let (at, mut size) = (address(what, scope), 0u32);
        // SAFETY: valid pointers for the length of the call.
        if unsafe { AudioObjectGetPropertyDataSize(object, &at, 0, null(), &mut size) } != 0 {
            return None;
        }
        let mut out = vec![0u32; size as usize / 4];
        size = out.len() as u32 * 4;
        // SAFETY: `size` says how much room there is; it comes back as what was written.
        if unsafe { AudioObjectGetPropertyData(object, &at, 0, null(), &mut size, out.as_mut_ptr().cast()) } != 0 {
            return None;
        }
        out.truncate(size as usize / 4);
        Some(out)
    }

    /// Whether any program hears any microphone.
    pub fn in_use() -> bool {
        // Of each program with sound: whether it records (kAudioProcessPropertyIsRunningInput).
        if let Some(programs) = list(SYSTEM, b"prs#", b"glob") {
            return programs.into_iter().any(|p| number(p, b"piri") == Some(1));
        }
        // An older macOS: a device with a microphone that runs, though it may only play.
        let has_input = |d: u32| list(d, b"stm#", b"inpt").is_some_and(|s| !s.is_empty());
        list(SYSTEM, b"dev#", b"glob").unwrap_or_default().into_iter().any(|d| has_input(d) && number(d, b"gone") == Some(1))
    }
}

/// A session calls by itself. Its page asks this for it.
#[cfg(feature = "gui")]
#[tauri::command]
pub async fn call_say(app: tauri::AppHandle, tab: String, text: String) -> Result<String, String> {
    use tauri::Manager;
    tauri::async_runtime::spawn_blocking(move || {
        let ptys = app.state::<PtyManager>();
        let note = ptys.list_here().into_iter().find(|p| p.id == tab).map(|p| p.note);
        let words = app.state::<Calls>().may(&tab, note.as_deref(), &text, Instant::now())?;
        ptys.wants_you(&tab);
        Ok(if say(&words) { "The person heard it, if they are near." } else { "Not said aloud, or not to its end: a microphone is in use, or this computer has no voice. The mark at the top of the screen shows it." }.into())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Steps of (seconds, what it does, looked at), and the calls that come of them.
    fn run(steps: &[(u64, Doing, bool)]) -> Vec<(u64, Why)> {
        let (mut w, from) = (Watch::default(), Instant::now());
        steps.iter().filter_map(|(s, d, l)| Some((*s, w.step(*d, *l, from + Duration::from_secs(*s))?))).collect()
    }

    #[test]
    fn it_calls_once_when_work_stops() {
        use Doing::*;
        assert_eq!(run(&[(0, Works, false), (1, Rests, false), (5, Rests, false), (6, Rests, false), (9, Rests, false), (99, Rests, false)]), [(6, Why::Done)]);
        assert_eq!(run(&[(0, Works, false), (1, Rests, false), (3, Works, false), (4, Rests, false), (8, Rests, false)]), [], "a pause between two steps");
        assert_eq!(run(&[(0, Rests, false), (60, Rests, false)]), [], "it did not work since the tick");
        assert_eq!(run(&[(0, Works, false), (1, Asks, false), (3, Asks, false), (9, Asks, false)]), [(3, Why::Asks)]);
        assert_eq!(run(&[(0, Works, false), (1, Ended, false), (2, Ended, false)]), [(1, Why::Ended)]);
    }

    #[test]
    fn who_looks_at_it_is_not_called() {
        use Doing::*;
        assert_eq!(run(&[(0, Works, true), (1, Rests, true), (6, Rests, true), (9, Rests, false)]), []);
        assert_eq!(run(&[(0, Works, true), (1, Rests, true), (6, Rests, true), (10, Works, false), (11, Rests, false), (16, Rests, false)]), [(16, Why::Done)]);
    }

    #[test]
    fn only_with_the_tick_and_not_all_the_time() {
        let note = |calls: bool| serde_json::json!({ "title": "Shop [[rate 9]]\u{7}", "calls": calls, "spec": { "kind": "claude" } }).to_string();
        let (c, at) = (Calls::default(), Instant::now());
        assert!(c.may("pty-1", Some(&note(false)), "x", at).is_err());
        assert!(c.may("pty-1", None, "x", at).is_err());
        assert!(c.may("pty-1", Some(&note(true)), " [[ ", at).is_err());
        assert_eq!(c.may("pty-1", Some(&note(true)), "The build\nfailed", at).unwrap(), "Shop rate 9: The build failed");
        assert!(c.may("pty-1", Some(&note(true)), "x", at + Duration::from_secs(30)).is_err());
        assert!(c.may("pty-1", Some(&note(true)), "x", at + Duration::from_secs(61)).is_ok());
        assert_eq!(sentence("Shop", Why::Asks, false), "Shop asks you something.");
        assert_eq!(sentence("Shop", Why::Done, true), "Shop has stopped, and something of it still runs in the background.");
        assert_eq!((ticked(&note(true)).as_deref(), ticked(&note(false))), (Some("Shop [[rate 9]]\u{7}"), None));
        assert_eq!(ticked(r#"{"title":"Shop","spec":{"kind":"claude"}}"#), None, "a note from before there was a tick");
    }

    #[cfg(unix)]
    #[test]
    fn a_real_terminal_is_heard() {
        let ptys = PtyManager::default();
        let spec: crate::types::PtySpec = serde_json::from_value(serde_json::json!({ "machine": "local", "kind": "shell", "cwd": "/", "cols": 80, "rows": 24 })).unwrap();
        let id = ptys.open(spec, serde_json::json!({ "title": "Shop", "calls": true, "spec": { "kind": "claude" } }).to_string(), Box::new(|_| {})).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        // Its first answer ends with a question, the second does not.
        let first = std::sync::atomic::AtomicBool::new(true);
        let asked = move |_: &str| first.swap(false, std::sync::atomic::Ordering::SeqCst);
        watch(ptys.clone(), || None, asked, move |tab, words| drop(tx.send((tab.to_string(), words))));
        for said in ["Shop asks you something.", "Shop is done."] {
            ptys.write(&id, b"printf '\\033]7501;state=working\\007'; sleep 2; printf '\\033]7501;state=idle\\007'\n").unwrap();
            assert_eq!(rx.recv_timeout(Duration::from_secs(20)).unwrap(), (id.clone(), said.into()));
        }
        ptys.wants_you(&id);
        assert!(ptys.waiting().contains(&id));
        ptys.seen(&id);
        assert!(ptys.waiting().is_empty());
        assert!(rx.recv_timeout(Duration::from_secs(3)).is_err(), "once");
        let _ = ptys.kill(&id);
    }

    /// A voice that writes what it says to a file, and then does `more`.
    #[cfg(unix)]
    fn voice(name: &str, more: &str) -> (std::process::Command, std::path::PathBuf) {
        let said = std::env::temp_dir().join(format!("tether-voice-{name}-{}", std::process::id()));
        let _ = std::fs::remove_file(&said);
        let mut c = std::process::Command::new("/bin/sh");
        c.args(["-c", &format!("cat > \"$0\"; {more}")]).arg(&said);
        (c, said)
    }

    #[cfg(unix)]
    #[test]
    fn nothing_is_said_while_a_microphone_is_in_use() {
        let (c, said) = voice("busy", ":");
        assert!(!speak(c, "Shop is done.", || true));
        assert!(!said.exists(), "the voice was started");

        let (c, said) = voice("free", ":");
        assert!(speak(c, "Shop is done.", || false));
        assert_eq!(std::fs::read_to_string(&said).unwrap(), "Shop is done.");
        let _ = std::fs::remove_file(said);

        let (c, said) = voice("broken", "exit 3");
        assert!(!speak(c, "Shop is done.", || false));
        let _ = std::fs::remove_file(said);
    }

    #[cfg(unix)]
    #[test]
    fn a_talk_that_begins_cuts_the_voice_off() {
        // In the place of the shell, so that this is the program that has to be gone.
        let (c, said) = voice("cut", "echo $$ > \"$0\"; exec sleep 30");
        let pid = || std::fs::read_to_string(&said).ok().and_then(|t| t.trim().parse::<u32>().ok());
        let from = Instant::now();
        assert!(!speak(c, "Shop is done.", || pid().is_some()));
        assert!(from.elapsed() < Duration::from_secs(10), "it spoke on: {:?}", from.elapsed());
        assert!(!crate::os::alive(pid().unwrap()));
        let _ = std::fs::remove_file(&said);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_microphone_can_be_asked_about() {
        // Whatever the answer: it must not crash where there is none.
        let _ = mic::in_use();
    }
}
