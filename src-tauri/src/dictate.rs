//! Tether's own dictation for the page of a session, where Claude's voice cannot be used: on this Mac alone, see
//! `speech`. The words go to the page, and nothing is sent. The microphone never depends on the page to be turned off:
//! it is, once the page says nothing for a moment, goes, or the person has spoken for a long time.

use tauri::AppHandle;

#[cfg(target_os = "macos")]
mod mac {
    use std::sync::{Mutex, MutexGuard};
    use std::time::{Duration, Instant};

    use tauri::{AppHandle, Emitter};

    use crate::app::MAIN_WINDOW;
    use crate::ear::{Act, Ear};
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
