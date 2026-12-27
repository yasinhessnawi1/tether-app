//! Tether's own dictation for the page of a session, where Claude's voice cannot be used: on this Mac alone, see
//! `speech`. The words go to the page, and nothing is sent.

use tauri::AppHandle;

#[cfg(target_os = "macos")]
mod mac {
    use std::sync::atomic::{AtomicU64, Ordering};

    use tauri::{AppHandle, Emitter};

    use crate::app::MAIN_WINDOW;
    use crate::speech::{self, Heard};

    /// The one that the page has begun. The mark at the top of the screen listens with the same ear.
    static OURS: AtomicU64 = AtomicU64::new(0);

    fn say(app: &AppHandle, stage: &str, text: String, done: bool) {
        let _ = app.emit_to(MAIN_WINDOW, "tether://dictate", serde_json::json!({ "stage": stage, "text": text, "done": done }));
    }

    pub fn act(app: &AppHandle, act: &str) {
        let ours = speech::busy() && speech::turn() == OURS.load(Ordering::SeqCst);
        match act {
            "start" if speech::busy() => say(app, "failed", "Tether listens somewhere else already.".into(), true),
            "start" => {
                let a = app.clone();
                speech::start(move |news| match news {
                    Heard::Permission => say(&a, "permission", String::new(), true),
                    Heard::Words { text, done } => say(&a, "words", text, done),
                    Heard::Failed(why) => say(&a, "failed", why, true),
                });
                OURS.store(speech::turn(), Ordering::SeqCst);
            }
            "stop" if ours => speech::stop(),
            "cancel" if ours => drop(speech::cancel()),
            _ => {}
        }
    }
}

/// "start", "stop" when the person lets go, and "cancel".
#[tauri::command]
pub async fn dictate(app: AppHandle, act: String) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let a = app.clone();
        app.run_on_main_thread(move || mac::act(&a, &act)).map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, act);
        Err("Tether cannot turn speech into words on this computer.".into())
    }
}
