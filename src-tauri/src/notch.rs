//! The mark at the top of the screen: tiny while nothing is going on, and a card when Claude
//! asks something and Tether is not in front.
//!
//! The mark itself is a bare window without a page, so that it costs next to nothing. The page
//! is there only while there is something to show, and for a little while after.
//!
//! It never takes the keyboard, and a click on it does not bring Tether to the front.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Webview, WebviewUrl};

use crate::desk::{Desk, Put};
use crate::ask::{Answer, Ask, WRITTEN};
use crate::limits::Limits;
use crate::pty::{claude_title, PtyManager};

pub const LABEL: &str = "notch";
const EVENT_CHANGED: &str = "tether://notch";
const EVENT_SHOW_TERMINAL: &str = "tether://show-terminal";

const MARK: (f64, f64) = (56.0, 5.0);
const CARD_W: f64 = 420.0;
const CARD_MIN_H: f64 = 36.0;
/// The part of the screen's height a card may take.
const CARD_MAX: f64 = 0.7;
/// The page goes when nothing was shown for this long.
const PAGE_STAYS: std::time::Duration = std::time::Duration::from_secs(60);

#[derive(Default)]
struct Seen {
    /// The pointer is on it.
    over: bool,
    /// Tether's own window is in front: everything is said there.
    tether: bool,
    /// Put aside with "Later": what was there then stays small.
    later: Vec<String>,
    grown: bool,
    height: f64,
    talk: Option<Talk>,
    /// Words that were not sent yet when the keys were held again.
    before: Option<Talk>,
    /// The card was there when the person began to talk: they may answer what it shows.
    seen_first: bool,
}

/// What the person says while they hold Control and Option, and what came of it.
#[derive(Clone, Debug, Serialize)]
struct Talk {
    /// "permission", "listening", "heard" or "failed"
    stage: &'static str,
    /// The words; when it failed, why.
    text: String,
}

#[derive(Default)]
pub struct Notch {
    seen: Mutex<Seen>,
    /// Counts the times it grew, so that an old wish to drop the page is known as old.
    turn: AtomicU64,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

#[derive(Serialize)]
pub struct Waits {
    id: String,
    title: String,
}

#[derive(Serialize)]
pub struct Shown {
    asks: Vec<Ask>,
    waiting: Vec<Waits>,
    /// What was put aside, here and on paired machines.
    put: Vec<Put>,
    limits: Vec<Limits>,
    talk: Option<Talk>,
    /// While there are words: the sessions they can go to, the one looked at last first.
    sessions: Vec<Waits>,
    /// The card was there before the words.
    seen: bool,
}

/// Sessions on this Mac that can take a prompt now.
fn sessions(app: &AppHandle, asks: &[Ask]) -> Vec<Waits> {
    let ptys = app.state::<PtyManager>();
    let last = ptys.looked_at();
    let mut all: Vec<Waits> = ptys
        .list_here()
        .into_iter()
        .filter(|p| !asks.iter().any(|a| a.tab.as_deref() == Some(&p.id) && a.tool != WRITTEN))
        .filter_map(|p| Some(Waits { title: claude_title(&p.note)?, id: p.id }))
        .collect();
    // Not one whose answer ends with a question: it may rest since this morning.
    all.sort_by_key(|w| last.as_deref() != Some(&w.id));
    all
}

/// Terminals that wait for the person, without those whose question is here already.
fn waiting(app: &AppHandle, asks: &[Ask]) -> Vec<Waits> {
    let ptys = app.state::<PtyManager>();
    let ids = ptys.waiting();
    let title = |note: &str| serde_json::from_str::<Value>(note).ok().and_then(|n| Some(n["title"].as_str()?.to_string()));
    ptys.list()
        .into_iter()
        .filter(|p| ids.contains(&p.id) && !asks.iter().any(|a| a.tab.as_deref() == Some(&p.id)))
        .map(|p| Waits { title: title(&p.note).unwrap_or_else(|| "A terminal".into()), id: p.id })
        .collect()
}

/// A name for each thing that is there, to know later what is new.
fn names(asks: &[Ask], waiting: &[Waits], put: &[Put]) -> Vec<String> {
    let put = put.iter().map(|p| format!("put-{}-{}", p.machine, p.asked.uid));
    // One that was answered is back when Claude did not take it.
    asks.iter().filter(|a| a.waits()).map(|a| format!("ask-{}{}", a.id, if a.ignored { "-still" } else { "" })).chain(waiting.iter().map(|w| w.id.clone())).chain(put).collect()
}

/// Whether it grows: for the pointer and for who talks always, by itself only for something new while the
/// person is elsewhere.
fn grows(over: bool, talk: bool, tether: bool, there: &[String], later: &[String]) -> bool {
    over || talk || (!tether && there.iter().any(|n| !later.contains(n)))
}

/// Something changed. From any thread, and without waiting.
pub fn refresh(app: &AppHandle) {
    let (a, b) = (app.clone(), app.clone());
    // Not on this thread: the caller may hold what is asked for here.
    tauri::async_runtime::spawn_blocking(move || {
        // Only where there is a mark: on Windows and Linux, and in most smoke runs, the desk is never set up.
        let Some(desk) = a.try_state::<Desk>() else { return };
        let asks = desk.asks();
        let there = names(&asks, &waiting(&a, &asks), &desk.waiting());
        let _ = b.run_on_main_thread(move || draw(&a, &there));
    });
}

fn draw(app: &AppHandle, there: &[String]) {
    let Some(window) = app.get_window(LABEL) else { return };
    let notch = app.state::<Notch>();
    let (grown, was, height) = {
        let mut s = lock(&notch.seen);
        s.later.retain(|n| there.contains(n));
        let was = s.grown;
        s.grown = grows(s.over, s.talk.is_some(), s.tether, there, &s.later);
        (s.grown, was, s.height)
    };
    native::look(&window, grown, !there.is_empty() && !grown);
    let (w, h) = if grown { (CARD_W, height.max(CARD_MIN_H)) } else { MARK };
    // The page is as high as its window: in a higher one nothing would scroll, and it would lose its place.
    let h = place(&window, w, h);
    let page = app.get_webview(LABEL);
    if grown {
        notch.turn.fetch_add(1, Ordering::SeqCst);
        match page {
            Some(p) => {
                let _ = p.set_size(LogicalSize::new(w, h));
                let _ = p.show();
            }
            None => {
                let page = tauri::webview::WebviewBuilder::new(LABEL, WebviewUrl::App("notch.html".into())).accept_first_mouse(true);
                if let Err(e) = window.add_child(page, LogicalPosition::new(0.0, 0.0), LogicalSize::new(w, h)) {
                    eprintln!("notch: {e}");
                }
            }
        }
    } else if let Some(p) = page {
        let _ = p.hide();
        if was {
            drop_page_later(app);
        }
    }
    let _ = app.emit_to(LABEL, EVENT_CHANGED, ());
}

fn drop_page_later(app: &AppHandle) {
    let app = app.clone();
    let turn = app.state::<Notch>().turn.load(Ordering::SeqCst);
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(PAGE_STAYS).await;
        if app.state::<Notch>().turn.load(Ordering::SeqCst) == turn {
            if let Some(p) = app.get_webview(LABEL) {
                let _ = p.close();
            }
        }
    });
}

/// In the middle of the top edge of the main screen. Says how high it may be there.
fn place(window: &tauri::Window, w: f64, h: f64) -> f64 {
    let Ok(Some(screen)) = window.primary_monitor() else { return h };
    let k = screen.scale_factor();
    let (at, size) = (screen.position().to_logical::<f64>(k), screen.size().to_logical::<f64>(k));
    let h = h.min((size.height * CARD_MAX).floor());
    let _ = window.set_size(LogicalSize::new(w, h));
    let _ = window.set_position(LogicalPosition::new(at.x + ((size.width - w) / 2.0).round(), at.y));
    h
}

/// On the main thread, once.
pub fn start(app: &AppHandle) -> tauri::Result<()> {
    if !cfg!(target_os = "macos") {
        return Ok(());
    }
    let window = tauri::window::WindowBuilder::new(app, LABEL)
        .title("Tether")
        .decorations(false)
        .resizable(false)
        .shadow(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .focused(false)
        .focusable(false)
        .visible(false)
        .inner_size(MARK.0, MARK.1)
        .build()?;
    native::prepare(&window, app);
    place(&window, MARK.0, MARK.1);
    window.show()?;
    talk::listen(app);
    Ok(())
}

/// None: the card goes back to what it showed before.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn talked(app: &AppHandle, talk: Option<Talk>) {
    lock(&app.state::<Notch>().seen).talk = talk;
    refresh(app);
}

#[cfg(target_os = "macos")]
mod talk {
    use std::time::Duration;

    use tauri::{AppHandle, Manager};

    use super::{lock, talked, Notch, Talk};
    use crate::speech::{self, Act, Heard};

    /// The last words come this long after the keys were let go, or not at all.
    const LAST_WORDS: Duration = Duration::from_secs(3);

    pub fn listen(app: &AppHandle) {
        let app = app.clone();
        speech::watch(move |act| {
            let a = app.clone();
            let _ = app.run_on_main_thread(move || match act {
                Act::Start => {
                    {
                        let notch = a.state::<Notch>();
                        let mut s = lock(&notch.seen);
                        if s.talk.is_none() {
                            s.seen_first = s.grown;
                        }
                        s.before = s.talk.take().filter(|t| t.stage == "heard");
                    }
                    talked(&a, Some(Talk { stage: "listening", text: String::new() }));
                    let b = a.clone();
                    speech::start(move |news| heard(&b, news));
                }
                Act::Stop => {
                    speech::stop();
                    finish_later(&a);
                }
                Act::Cancel => {
                    speech::cancel();
                    // It was a key combination: what was there comes back.
                    let before = lock(&a.state::<Notch>().seen).before.take();
                    talked(&a, before);
                }
            });
        });
    }

    fn heard(app: &AppHandle, news: Heard) {
        let before = lock(&app.state::<Notch>().seen).talk.as_ref().filter(|t| t.stage == "listening").map(|t| t.text.clone()).unwrap_or_default();
        talked(app, Some(settled(before, news)));
    }

    /// A pause can end it with an error: what was understood until then counts.
    pub fn settled(before: String, news: Heard) -> Talk {
        match news {
            Heard::Permission => Talk { stage: "permission", text: String::new() },
            Heard::Words { text, done } => {
                let text = if text.trim().is_empty() { before } else { text };
                match (done, text.is_empty()) {
                    (false, _) => Talk { stage: "listening", text },
                    (true, false) => Talk { stage: "heard", text },
                    (true, true) => Talk { stage: "failed", text: "Nothing was understood.".into() },
                }
            }
            Heard::Failed(_) if !before.is_empty() => Talk { stage: "heard", text: before },
            Heard::Failed(why) => Talk { stage: "failed", text: if why.is_empty() { "Nothing was understood.".into() } else { why } },
        }
    }

    fn finish_later(app: &AppHandle) {
        let app = app.clone();
        let turn = speech::turn();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(LAST_WORDS).await;
            let a = app.clone();
            let _ = app.run_on_main_thread(move || {
                if speech::turn() == turn && speech::cancel() {
                    heard(&a, Heard::Failed(String::new()));
                }
            });
        });
    }
}

#[cfg(not(target_os = "macos"))]
mod talk {
    pub fn listen(_: &tauri::AppHandle) {}
}

/// The pointer came or went.
fn pointer(app: &AppHandle, over: bool) {
    lock(&app.state::<Notch>().seen).over = over;
    refresh(app);
}

/// The tab the person has in front of them.
pub fn looked_at(app: &AppHandle) -> Option<String> {
    let front = lock(&app.state::<Notch>().seen).tether;
    if front { app.state::<PtyManager>().looked_at() } else { None }
}

/// Tether's own window came to the front or left it.
pub fn tether_in_front(app: &AppHandle, front: bool) {
    lock(&app.state::<Notch>().seen).tether = front;
    refresh(app);
}

// ---------------------------------------------------------------- the page's commands

/// Only the page of the notch answers: a page in a tab has no business here.
fn own(webview: &Webview) -> Result<(), String> {
    if webview.label() == LABEL { Ok(()) } else { Err("not from here".into()) }
}

#[tauri::command]
pub async fn notch_state(app: AppHandle) -> Result<Shown, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let asks = app.state::<Desk>().asks();
        let (talk, seen) = {
            let notch = app.state::<Notch>();
            let s = lock(&notch.seen);
            (s.talk.clone(), s.seen_first)
        };
        let sessions = if talk.is_some() { sessions(&app, &asks) } else { Vec::new() };
        Shown { waiting: waiting(&app, &asks), asks, put: app.state::<Desk>().waiting(), limits: crate::limits::all(), talk, sessions, seen }
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn notch_answer(webview: Webview, app: AppHandle, id: u64, answer: Answer) -> Result<(), String> {
    own(&webview)?;
    // Another machine takes a moment.
    let desk = app.state::<Desk>().inner().clone();
    tauri::async_runtime::spawn_blocking(move || desk.answer_ask(id, &answer)).await.map_err(|e| e.to_string())?
}

/// An answer to what was put aside.
#[tauri::command]
pub async fn notch_answer_put(webview: Webview, app: AppHandle, machine: String, uid: u64, at: u64, answer: crate::shelf::Answer) -> Result<(), String> {
    own(&webview)?;
    let desk = app.state::<Desk>().inner().clone();
    tauri::async_runtime::spawn_blocking(move || desk.answer(&machine, uid, at, answer)).await.map_err(|e| e.to_string())??;
    talked(&app, None);
    Ok(())
}

/// The page knows how high it is.
#[tauri::command]
pub fn notch_height(webview: Webview, app: AppHandle, height: f64) -> Result<(), String> {
    own(&webview)?;
    let grown = {
        let notch = app.state::<Notch>();
        let mut s = lock(&notch.seen);
        s.height = if height.is_finite() { height.clamp(CARD_MIN_H, 2000.0) } else { CARD_MIN_H };
        s.grown.then_some(s.height)
    };
    if let (Some(h), Some(window)) = (grown, app.get_window(LABEL)) {
        let h = place(&window, CARD_W, h);
        let _ = webview.set_size(LogicalSize::new(CARD_W, h));
    }
    Ok(())
}

/// "Later": it stays small until something new comes.
#[tauri::command]
pub async fn notch_later(webview: Webview, app: AppHandle) -> Result<(), String> {
    own(&webview)?;
    let asks = app.state::<Desk>().asks();
    let there = names(&asks, &waiting(&app, &asks), &app.state::<Desk>().waiting());
    {
        let notch = app.state::<Notch>();
        let mut s = lock(&notch.seen);
        (s.later, s.over, s.talk) = (there, false, None);
    }
    // On the main thread, where the listening is.
    #[cfg(target_os = "macos")]
    let _ = app.run_on_main_thread(|| {
        crate::speech::cancel();
    });
    refresh(&app);
    Ok(())
}

/// The words go to a session, after the person has read them and said so.
#[tauri::command]
pub async fn notch_say(webview: Webview, app: AppHandle, tab: String, text: String) -> Result<(), String> {
    own(&webview)?;
    let a = app.clone();
    let went = tauri::async_runtime::spawn_blocking(move || {
        // The list may be older than a question that has just come.
        // Only a session of this computer takes words here, and so does only its question.
        let open = a.state::<PtyManager>().asks().clone();
        if let Some(q) = open.written_in(&tab) {
            return open.answer(q.id, &Answer::Words { text }).map(|()| (tab, true));
        }
        let asks = a.state::<Desk>().asks();
        if !sessions(&a, &asks).iter().any(|s| s.id == tab) {
            return Err("this session cannot take a prompt now".into());
        }
        a.state::<PtyManager>().say(&tab, &text).map(|sent| (tab, sent))
    })
    .await
    .map_err(|e| e.to_string())??;
    talked(&app, None);
    match went {
        (_, true) => Ok(()),
        // Enter is pressed by who sees what it does.
        (tab, false) => notch_open(webview, app, Some(tab), None).await,
    }
}

/// The words are not wanted, or were an answer that has been given.
#[tauri::command]
pub fn notch_hush(webview: Webview, app: AppHandle) -> Result<(), String> {
    own(&webview)?;
    #[cfg(target_os = "macos")]
    crate::speech::cancel();
    talked(&app, None);
    Ok(())
}

/// Brings Tether to the front, with this terminal.
#[tauri::command]
pub async fn notch_open(webview: Webview, app: AppHandle, tab: Option<String>, questions: Option<bool>) -> Result<(), String> {
    own(&webview)?;
    if let Some(w) = app.get_window(crate::app::MAIN_WINDOW) {
        let _ = w.unminimize();
        let _ = w.show();
        w.set_focus().map_err(|e| e.to_string())?;
    }
    lock(&app.state::<Notch>().seen).over = false;
    if questions == Some(true) {
        let _ = app.emit_to(crate::app::MAIN_WINDOW, "tether://show-questions", ());
    }
    if let Some(info) = tab.and_then(|id| app.state::<PtyManager>().list().into_iter().find(|p| p.id == id)) {
        let _ = app.emit_to(crate::app::MAIN_WINDOW, EVENT_SHOW_TERMINAL, info.note);
    }
    refresh(&app);
    Ok(())
}

#[cfg(target_os = "macos")]
mod native {
    use std::ptr::null_mut;

    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, NSObject};
    use objc2::{class, define_class, msg_send, sel, AnyThread, DefinedClass, Encode, Encoding};
    use tauri::AppHandle;

    /// Above the menu bar (NSStatusWindowLevel).
    const LEVEL: isize = 25;
    /// On every Space, beside full screen apps, and left alone by Mission Control and Cmd+`.
    const BEHAVIOUR: usize = 1 | 1 << 4 | 1 << 6 | 1 << 8;
    /// Entering and leaving, whatever app is in front, for the whole view as it is now.
    const TRACK: usize = 0x01 | 0x80 | 0x200;
    const ROUND: f64 = 10.0;
    /// The lower two corners (kCALayerMinXMinYCorner, kCALayerMaxXMinYCorner).
    const LOWER: usize = 1 | 2;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Rect([f64; 4]);
    // SAFETY: the same four numbers in the same order as CGRect.
    unsafe impl Encode for Rect {
        const ENCODING: Encoding = Encoding::Struct(
            "CGRect",
            &[
                Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]),
                Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]),
            ],
        );
    }

    define_class!(
        // SAFETY: NSObject has no rules for its subclasses, and this one has no Drop.
        #[unsafe(super(NSObject))]
        #[name = "TetherNotchPointer"]
        #[ivars = AppHandle]
        struct Pointer;

        impl Pointer {
            #[unsafe(method(mouseEntered:))]
            fn entered(&self, _event: *mut AnyObject) {
                super::pointer(self.ivars(), true);
            }

            #[unsafe(method(mouseExited:))]
            fn exited(&self, _event: *mut AnyObject) {
                super::pointer(self.ivars(), false);
            }
        }
    );

    fn ns(window: &tauri::Window) -> Option<&AnyObject> {
        let ptr = window.ns_window().ok()?.cast::<AnyObject>();
        // SAFETY: the window's own NSWindow, alive as long as `window`.
        (!ptr.is_null()).then(|| unsafe { &*ptr })
    }

    pub fn prepare(window: &tauri::Window, app: &AppHandle) {
        let Some(w) = ns(window) else { return };
        // SAFETY: on the main thread, with an NSWindow and its content view; the signatures are
        // AppKit's. The owner of the tracking area is kept for good: the window is never closed.
        unsafe {
            let _: () = msg_send![w, setLevel: LEVEL];
            let _: () = msg_send![w, setCollectionBehavior: BEHAVIOUR];
            let _: () = msg_send![w, setOpaque: false];
            let clear: *mut AnyObject = msg_send![class!(NSColor), clearColor];
            let _: () = msg_send![w, setBackgroundColor: clear];
            // Not public: without it a click would bring all of Tether to the front.
            let calm = sel!(_setPreventsActivation:);
            let has: bool = msg_send![w, respondsToSelector: calm];
            if has {
                let _: () = msg_send![w, _setPreventsActivation: true];
            }
            let view: *mut AnyObject = msg_send![w, contentView];
            if view.is_null() {
                return;
            }
            let _: () = msg_send![view, setWantsLayer: true];
            let layer: *mut AnyObject = msg_send![view, layer];
            if !layer.is_null() {
                let _: () = msg_send![layer, setMasksToBounds: true];
                let _: () = msg_send![layer, setMaskedCorners: LOWER];
            }
            let owner = Pointer::alloc().set_ivars(app.clone());
            let owner: Retained<Pointer> = msg_send![super(owner), init];
            let area: *mut AnyObject = msg_send![class!(NSTrackingArea), alloc];
            let area: *mut AnyObject = msg_send![area, initWithRect: Rect([0.0; 4]), options: TRACK, owner: &*owner, userInfo: null_mut::<AnyObject>()];
            let _: () = msg_send![view, addTrackingArea: area];
            std::mem::forget(owner);
        }
        look(window, false, false);
    }

    /// Black, or amber when something was put aside. The corners fit its size.
    pub fn look(window: &tauri::Window, grown: bool, waits: bool) {
        let Some(w) = ns(window) else { return };
        // SAFETY: as above. The colour is used before this returns.
        unsafe {
            let view: *mut AnyObject = msg_send![w, contentView];
            let layer: *mut AnyObject = msg_send![view, layer];
            if layer.is_null() {
                return;
            }
            let (r, g, b): (f64, f64, f64) = if waits { (0.84, 0.64, 0.27) } else { (0.0, 0.0, 0.0) };
            let colour: *mut AnyObject = msg_send![class!(NSColor), colorWithSRGBRed: r, green: g, blue: b, alpha: 1.0f64];
            let _: () = msg_send![layer, setCornerRadius: if grown { ROUND } else { 2.5f64 }];
            let cg: CgColor = msg_send![colour, CGColor];
            let _: () = msg_send![layer, setBackgroundColor: cg];
        }
    }

    #[repr(transparent)]
    #[derive(Clone, Copy)]
    struct CgColor(*mut std::ffi::c_void);
    // SAFETY: a CGColorRef is a pointer to this opaque struct.
    unsafe impl Encode for CgColor {
        const ENCODING: Encoding = Encoding::Pointer(&Encoding::Struct("CGColor", &[]));
    }
}

#[cfg(not(target_os = "macos"))]
mod native {
    pub fn prepare(_: &tauri::Window, _: &tauri::AppHandle) {}
    pub fn look(_: &tauri::Window, _: bool, _: bool) {}
}

#[cfg(test)]
mod tests {
    use super::grows;
    use crate::pty::claude_title;

    #[test]
    fn it_grows_for_something_new_and_never_over_tether() {
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let (one, two) = (v(&["ask-1"]), v(&["ask-1", "pty-2"]));
        assert!(!grows(false, false, false, &[], &[]), "nothing to say");
        assert!(grows(true, false, true, &[], &[]), "the pointer always shows the limits");
        assert!(grows(false, false, false, &one, &[]));
        assert!(!grows(false, false, true, &one, &[]), "Tether is in front");
        assert!(!grows(false, false, false, &one, &one), "put aside");
        assert!(grows(false, false, false, &two, &one), "something new since");
        assert!(grows(false, true, true, &[], &[]), "who talks sees it");
    }

    #[test]
    fn words_go_to_sessions_only() {
        assert_eq!(claude_title(r#"{"title":"Fix it","spec":{"kind":"claude","args":["--resume","x"]}}"#).as_deref(), Some("Fix it"));
        assert_eq!(claude_title(r#"{"title":"Sign in","spec":{"kind":"claude","args":["auth","login"]}}"#), None);
        assert_eq!(claude_title(r#"{"title":"zsh","spec":{"kind":"shell"}}"#), None);
        assert_eq!(claude_title("old"), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn what_was_understood_survives_an_error_after_it() {
        use super::talk::settled;
        use crate::speech::Heard;
        let t = |before: &str, news| {
            let t = settled(before.into(), news);
            (t.stage, t.text)
        };
        assert_eq!(t("", Heard::Words { text: "fix".into(), done: false }), ("listening", "fix".into()));
        assert_eq!(t("fix", Heard::Words { text: "fix it".into(), done: true }), ("heard", "fix it".into()));
        assert_eq!(t("fix it", Heard::Words { text: String::new(), done: true }), ("heard", "fix it".into()));
        assert_eq!(t("fix it", Heard::Failed("no speech".into())), ("heard", "fix it".into()));
        assert_eq!(t("", Heard::Failed(String::new())), ("failed", "Nothing was understood.".into()));
        assert_eq!(t("", Heard::Permission).0, "permission");
    }
}
