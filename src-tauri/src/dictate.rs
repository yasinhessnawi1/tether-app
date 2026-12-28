//! Tether's own dictation for the page of a session, where Claude's voice cannot be used: on this Mac alone, see
//! `speech`. The words go to the page, and nothing is sent. The microphone never depends on the page to be turned off:
//! it is, once the page says nothing for a moment, goes, or the person has spoken for a long time.

use std::time::{Duration, Instant};

use tauri::AppHandle;

/// Without a sign of life from the page for so long it is gone.
const GONE: Duration = Duration::from_millis(1500);
const LONGEST: Duration = Duration::from_secs(120);
/// So long the last words may take once the microphone is off.
const LAST_WORDS: Duration = Duration::from_secs(3);

#[derive(Debug, PartialEq, Clone, Copy)]
enum Act {
    /// The microphone goes off, and what was said still comes.
    Stop,
    Cancel,
}

struct Held {
    /// The number that the page gave it. A later one is higher.
    id: u64,
    since: Instant,
    heard: Instant,
    let_go: Option<Instant>,
}

/// Who holds the button.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
struct Ear {
    now: Option<Held>,
    /// Up to here all are let go, also one whose beginning comes only now.
    over: u64,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl Ear {
    const fn new() -> Ear {
        Ear { now: None, over: 0 }
    }

    /// False: it was let go before this came.
    fn start(&mut self, id: u64, at: Instant) -> bool {
        if id <= self.over {
            return false;
        }
        self.now = Some(Held { id, since: at, heard: at, let_go: None });
        true
    }

    fn is(&self, id: u64) -> bool {
        self.now.as_ref().is_some_and(|h| h.id == id)
    }

    fn alive(&mut self, id: u64, at: Instant) {
        if let Some(h) = self.now.as_mut().filter(|h| h.id == id) {
            h.heard = at;
        }
    }

    /// True: the microphone goes off now.
    fn let_go(&mut self, id: u64, at: Instant) -> bool {
        self.over = self.over.max(id);
        self.now.as_mut().filter(|h| h.id == id && h.let_go.is_none()).map(|h| h.let_go = Some(at)).is_some()
    }

    /// What must be done now, whatever the page says.
    fn due(&mut self, at: Instant) -> Option<Act> {
        let h = self.now.as_mut()?;
        match h.let_go {
            Some(t) => (at.duration_since(t) >= LAST_WORDS).then_some(Act::Cancel),
            None if at.duration_since(h.heard) >= GONE => Some(Act::Cancel),
            None if at.duration_since(h.since) >= LONGEST => {
                h.let_go = Some(at);
                Some(Act::Stop)
            }
            None => None,
        }
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use std::sync::{Mutex, MutexGuard};
    use std::time::{Duration, Instant};

    use tauri::{AppHandle, Emitter};

    use super::{Act, Ear};
    use crate::app::MAIN_WINDOW;
    use crate::speech::{self, Heard};

    /// And the turn of `speech` that belongs to it: the mark at the top of the screen listens with the same ear.
    static EAR: Mutex<(Ear, u64)> = Mutex::new((Ear::new(), 0));

    fn ear() -> MutexGuard<'static, (Ear, u64)> {
        EAR.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn say(app: &AppHandle, id: u64, stage: &str, text: &str, done: bool) {
        let _ = app.emit_to(MAIN_WINDOW, "tether://dictate", serde_json::json!({ "id": id, "stage": stage, "text": text, "done": done }));
    }

    /// Whether this one still listens, or waits for its last words.
    fn ours() -> bool {
        speech::busy() && speech::turn() == ear().1
    }

    /// On the main thread, all of it.
    pub fn act(app: &AppHandle, act: &str, id: u64) {
        let now = Instant::now();
        match act {
            "start" if speech::busy() => say(app, id, "failed", "Tether listens somewhere else already.", true),
            "start" => {
                if !ear().0.start(id, now) {
                    return;
                }
                let a = app.clone();
                speech::start(move |news| match news {
                    Heard::Permission => say(&a, id, "permission", "", true),
                    Heard::Words { text, done } => say(&a, id, "words", &text, done),
                    Heard::Failed(why) => say(&a, id, "failed", &why, true),
                });
                ear().1 = speech::turn();
                if ours() {
                    look_after(app.clone(), id);
                }
            }
            "held" if ours() && ear().0.is(id) => ear().0.alive(id, now),
            // The mark has taken the ear.
            "held" => say(app, id, "failed", "", true),
            "stop" => {
                let off = ear().0.let_go(id, now);
                if off && ours() {
                    speech::stop();
                }
            }
            "cancel" => {
                ear().0.let_go(id, now);
                let is = ear().0.is(id);
                if is && ours() {
                    speech::cancel();
                }
            }
            _ => {}
        }
    }

    /// The page is loaded anew or gone. On the main thread.
    pub fn gone() {
        if ours() {
            speech::cancel();
        }
    }

    /// Until it is over: the page may never say another word.
    fn look_after(app: AppHandle, id: u64) {
        let (tell, over) = std::sync::mpsc::channel();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(200));
            let (a, tell) = (app.clone(), tell.clone());
            let asked = app.run_on_main_thread(move || {
                let goes_on = ours() && ear().0.is(id);
                let due = if goes_on { ear().0.due(Instant::now()) } else { None };
                match due {
                    Some(Act::Stop) => speech::stop(),
                    Some(Act::Cancel) => {
                        speech::cancel();
                        say(&a, id, "failed", "", true);
                    }
                    None => {}
                }
                let _ = tell.send(goes_on && due != Some(Act::Cancel));
            });
            if asked.is_err() || over.recv() != Ok(true) {
                return;
            }
        });
    }
}

/// The page is loaded anew: nobody holds anything any more.
pub fn page_gone(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    let _ = app.run_on_main_thread(mac::gone);
    #[cfg(not(target_os = "macos"))]
    let _ = app;
}

/// "start", "held" again and again while the person holds the button, "stop" when they let go, and "cancel".
#[tauri::command]
pub async fn dictate(app: AppHandle, act: String, id: u64) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let a = app.clone();
        app.run_on_main_thread(move || mac::act(&a, &act, id)).map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, act, id);
        Err("Tether cannot turn speech into words on this computer.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(t: Instant, ms: u64) -> Instant {
        t + Duration::from_millis(ms)
    }

    #[test]
    fn a_page_that_says_nothing_turns_it_off() {
        let t = Instant::now();
        let mut e = Ear::new();
        assert_eq!(e.due(t), None);
        assert!(e.start(7, t) && e.is(7));
        for ms in (0..9000).step_by(300) {
            e.alive(7, after(t, ms));
            assert_eq!(e.due(after(t, ms + 299)), None);
        }
        e.alive(6, after(t, 9999));
        assert_eq!((e.due(after(t, 8700 + 1499)), e.due(after(t, 8700 + 1500))), (None, Some(Act::Cancel)), "another one's word counts for nothing");
    }

    #[test]
    fn not_for_ever_and_not_for_the_last_words() {
        let t = Instant::now();
        let mut e = Ear::new();
        e.start(1, t);
        e.alive(1, after(t, 120_000));
        assert_eq!(e.due(after(t, 119_999)), None);
        assert_eq!(e.due(after(t, 120_000)), Some(Act::Stop));
        assert_eq!((e.due(after(t, 122_999)), e.due(after(t, 123_000))), (None, Some(Act::Cancel)));
        assert!(!e.let_go(1, after(t, 120_100)), "it is off already");
        let mut e = Ear::new();
        e.start(1, t);
        assert!(e.let_go(1, after(t, 500)));
        assert_eq!((e.due(after(t, 3499)), e.due(after(t, 3500))), (None, Some(Act::Cancel)));
    }

    #[test]
    fn let_go_before_it_began() {
        let t = Instant::now();
        let mut e = Ear::new();
        assert!(!e.let_go(5, t));
        assert!(!e.start(5, t) && !e.start(4, t) && e.now.is_none());
        assert!(e.start(6, t));
        assert!(!e.let_go(5, t) && e.now.as_ref().unwrap().let_go.is_none(), "the end of an old one is not the end of this one");
    }
}
