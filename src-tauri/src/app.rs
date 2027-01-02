//! The window: menu, quit question, navigation guard and the page's commands.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use tauri::menu::{CheckMenuItem, Menu, MenuItem, MenuItemKind, PredefinedMenuItem, Submenu, WINDOW_SUBMENU_ID};
use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, Emitter, Manager, RunEvent, Url, WindowEvent};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind, MessageDialogResult};

use crate::{again, ask, call, carry, cli, desk, dictate, disk, drive, picture, fsops, idea, keeper, lent, link, machines, memory, moving, news, notch, over_ssh, own, pdf, peer, persona, profiles, prs, pty, remote, mind, remote_view, room, served, sessions, settings, shelf, source, ssh_back, standing, switch, talk, telegram, update, util, written};

pub const MAIN_WINDOW: &str = "main";
/// What a line of the menu does, by its id in src/commands.ts.
const EVENT_COMMAND: &str = "tether://command";
const MENU_COMMAND: &str = "tether-do-";
const EVENT_QUIT_REQUESTED: &str = "tether://quit-requested";
const MENU_QUIT: &str = "tether-quit";
const EVENT_UPDATE_READY: &str = "tether://update-ready";
const EVENT_UPDATE_CHECK: &str = "tether://update-check";
const MENU_UPDATE: &str = "tether-update";

/// How long the page has to claim a quit request before Rust asks natively.
const PAGE_ANSWER_TIMEOUT: Duration = Duration::from_secs(2);

/// How long a quit waits for paired machines.
const GOODBYE: Duration = Duration::from_secs(2);

/// Set once the app exists, so the smoke deadline can stop the PTY children before it exits.
static APP: OnceLock<AppHandle> = OnceLock::new();

/// The frontend's console, so a run from a terminal shows UI errors.
#[tauri::command]
fn frontend_log(level: String, message: String) {
    eprintln!("[fe:{level}] {message}");
}

#[tauri::command]
fn app_env(name: String) -> Option<String> {
    if name.starts_with("TETHER_") {
        std::env::var(&name).ok()
    } else {
        None
    }
}

#[tauri::command]
fn app_exit(app: AppHandle, code: i32) {
    // The person stopped what ran, or nothing did.
    again::forget(&app.state::<pty::PtyManager>());
    app.exit(code);
}

/// Leaves the terminals running for the next Tether. On an error nothing ended.
fn keep_terminals(app: &AppHandle) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    keeper::leave(&app.state::<pty::PtyManager>(), &exe)
}

/// After `keep_terminals`. The paired machines hear it now instead of noticing it later.
fn exit_kept(app: &AppHandle) {
    // Never kept: a persona wakes only when the person wants it. Not before this: when the rest cannot
    // be kept, Tether goes on and nothing has ended.
    app.state::<persona::Personas>().end_all();
    app.state::<pty::PtyManager>().keep_far();
    if let Ok(on) = peer::online() {
        on.rt.block_on(async { tokio::time::timeout(GOODBYE, on.net.stop()).await.ok() });
    }
    app.exit(0);
}

/// Quits and leaves the terminals running for the next Tether. On an error nothing ended.
fn quit_and_keep(app: &AppHandle) -> Result<(), String> {
    keep_terminals(app)?;
    exit_kept(app);
    Ok(())
}

#[tauri::command]
async fn app_quit_keep(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || quit_and_keep(&app)).await.map_err(|e| e.to_string())?
}

// ---------------------------------------------------------------------------
// New versions
// ---------------------------------------------------------------------------

/// The helper that swaps the app is on its way, so quitting starts no second one.
static SWAPPING: AtomicBool = AtomicBool::new(false);

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateState {
    version: &'static str,
    ready: Option<String>,
    /// Why it could not take over when it tried.
    failed: Option<String>,
    focused: bool,
    fullscreen: bool,
    here: bool,
    idle_s: f64,
    /// What a restart by itself waits for: a session that is being moved, and
    /// questions and permissions a session here stands still on. A restart would take them out of every place but
    /// its tab for a while, and for good where the helper is of an older Tether.
    asks: usize,
    /// So many projects have a right. A restart ends them, so it does not come by itself.
    rights: usize,
}

/// Seconds since the last key or pointer event on this computer, in any app.
#[cfg(target_os = "macos")]
pub(crate) fn idle_seconds() -> f64 {
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventSourceSecondsSinceLastEventType(state: i32, kind: u32) -> f64;
    }
    // SAFETY: takes two numbers: the hardware's own state, any kind of input.
    unsafe { CGEventSourceSecondsSinceLastEventType(1, u32::MAX) }
}

#[cfg(windows)]
pub(crate) use crate::os::idle_seconds;

#[cfg(not(any(target_os = "macos", windows)))]
pub(crate) fn idle_seconds() -> f64 {
    0.0
}

/// Whether the window is on the Space in front. On the main thread only.
#[cfg(target_os = "macos")]
fn on_this_space(window: &tauri::Window) -> bool {
    let Ok(ptr) = window.ns_window() else { return false };
    let ptr = ptr.cast::<objc2::runtime::AnyObject>();
    // SAFETY: the window's own NSWindow, alive as long as `window`; a plain getter.
    !ptr.is_null() && unsafe { objc2::msg_send![&*ptr, isOnActiveSpace] }
}

#[cfg(not(target_os = "macos"))]
fn on_this_space(_: &tauri::Window) -> bool {
    true
}

/// Claude's questions in the window, and on a Mac also at the top of the screen and on the phone.
/// Without them everything else works, and Claude asks in its terminal alone.
fn show_questions(app: &AppHandle) {
    let ptys = app.state::<pty::PtyManager>();
    let desk = app.state::<desk::Desk>().inner().clone();
    let bot = cfg!(target_os = "macos").then(|| telegram::Bot::new(&machines::config_dir(), desk.clone(), Box::new(telegram::Curl)));
    let (b, h) = (bot.clone(), app.clone());
    let look = std::sync::Arc::new(move || {
        if let Some(b) = &b {
            notch::refresh(&h);
            b.look();
        }
    });
    let (l, h) = (look.clone(), app.clone());
    ptys.asks().on_change(move || {
        l();
        let _ = h.emit_to(MAIN_WINDOW, "tether://asks", ());
    });
    let (l, h) = (look.clone(), app.clone());
    desk.on_change(move |machine| {
        l();
        let _ = h.emit_to(MAIN_WINDOW, "tether://asks", ());
        let _ = h.emit_to(MAIN_WINDOW, "tether://shelf", machine);
    });
    let h = app.clone();
    ptys.guard().on_missed(move |all| drop(h.emit_to(MAIN_WINDOW, "tether://missed", all)));
    let h = app.clone();
    ptys.news().on_change(move || drop(h.emit_to(MAIN_WINDOW, "tether://news", ())));
    let h = app.clone();
    ptys.shelf().on_change(move || {
        let _ = h.emit_to(MAIN_WINDOW, "tether://shelf", desk::HERE);
        look();
    });
    // Also on Linux, which has no mark at the top of the screen.
    if let Ok(exe) = std::env::current_exe() {
        persona::commands::set_up(app, exe.to_string_lossy().into_owned());
    }
    // Everywhere: on Windows a terminal says nothing of its session, only Claude's own file does.
    standing::watch(ptys.inner().clone());
    let Some(bot) = bot else { return desk.watch() };
    let h = app.clone();
    bot.on_change(move || drop(h.emit_to(MAIN_WINDOW, "tether://telegram", ())));
    app.state::<std::sync::Arc<room::Room>>().load(&machines::config_dir());
    shelf::keep_stopped(&ptys);
    ptys.shelf().open(&ptys, machines::config_dir().join(shelf::FILE));
    ptys.news().load(machines::config_dir().join(news::FILE));
    let asks = ptys.asks().clone();
    let p = ptys.inner().clone();
    asks.on_words(move |ask, text, by| written::tell(&p, ask, text, by));
    let away = written::Away::open(&machines::config_dir());
    let a = away.clone();
    asks.on_away(move |ask| a.add(ask));
    written::watch(ptys.inner().clone(), asks.clone(), away);
    // Not before the shelf is there: what it sent earlier would count as gone.
    bot.start();
    desk.watch();
    room::commands::open(app);
    app.manage(bot);
    app.manage(call::Calls::default());
    let (h, p) = (app.clone(), ptys.inner().clone());
    call::watch(ptys.inner().clone(), move || notch::looked_at(&h), move |tab| asks.written_in(tab).is_some(), move |tab, words| {
        p.wants_you(tab);
        call::say(&words);
    });
    let ready = std::env::current_exe().map_err(|e| e.to_string()).and_then(|exe| {
        notch::start(app).map_err(|e| e.to_string())?;
        ptys.asks().listen(&machines::config_dir(), ask::new_key()).map_err(|e| e.to_string())?;
        Ok(exe)
    });
    match ready {
        Ok(exe) => {
            let exe = exe.to_string_lossy().into_owned();
            ptys.room_through(room::server(&exe, None));
            ptys.ask_through(exe, None);
        }
        Err(e) => eprintln!("the mark at the top of the screen: {e}"),
    }
}

/// Not async, so that it runs on the main thread.
#[tauri::command]
fn update_state(app: AppHandle) -> UpdateState {
    let window = app.get_window(MAIN_WINDOW);
    let w = window.as_ref();
    UpdateState {
        version: update::HERE,
        failed: update::ready().map_or_else(update::taken_back, |r| update::failed(&r.version)),
        ready: update::ready().map(|r| r.version),
        focused: w.is_some_and(|w| w.is_focused().unwrap_or(true)),
        fullscreen: w.is_some_and(|w| w.is_fullscreen().unwrap_or(true)),
        here: w.is_some_and(on_this_space),
        idle_s: idle_seconds(),
        // One at the end of an answer may rest for hours, and the next Tether finds it again.
        asks: app.state::<pty::PtyManager>().asks().list().iter().filter(|a| a.tool != ask::WRITTEN && a.sent.is_none()).count() + moving::running(),
        rights: app.state::<pty::PtyManager>().guard().rights().iter().filter(|r| r.own.is_some()).count(),
    }
}

#[tauri::command]
async fn update_check() -> Result<Option<String>, String> {
    if update::installed_app().is_none() {
        return Err("this Tether is not an installed app".into());
    }
    let found = tauri::async_runtime::spawn_blocking(update::look).await.map_err(|e| e.to_string())??;
    Ok(found.map(|r| r.version))
}

fn restart_into(app: &AppHandle, front: bool) -> Result<(), String> {
    let new = update::ready().ok_or("no new version is ready")?;
    if moving::running() > 0 {
        return Err("A session is being moved between two machines. Try again when that is done.".into());
    }
    keep_terminals(app)?;
    let how = if front { update::Open::Front } else { update::Open::Back };
    if let Err(e) = update::swap_after_exit(&new, how) {
        keeper::claim(&app.state::<pty::PtyManager>());
        return Err(e);
    }
    SWAPPING.store(true, Ordering::SeqCst);
    exit_kept(app);
    Ok(())
}

#[tauri::command]
async fn update_restart(app: AppHandle, front: bool) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || restart_into(&app, front)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
fn update_shown() {
    if !smoke_mode() {
        update::note_started("shown");
    }
}

/// Looks for new versions as long as the app runs.
fn keep_looking(app: AppHandle) {
    if smoke_mode() || update::installed_app().is_none() {
        return;
    }
    std::thread::spawn(move || {
        #[cfg(windows)]
        if let Ok(exe) = std::env::current_exe() {
            // `tether update` leaves the program it ran as.
            update::sweep(&exe);
            if let Err(e) = crate::word::add(&exe) {
                eprintln!("no tether command for terminals: {e}");
            }
        }
        let first = env_ms("TETHER_UPDATE_FIRST_MS").map_or(update::FIRST_LOOK, Duration::from_millis);
        #[cfg(windows)]
        let mut asked = crate::word::wait(first);
        #[cfg(not(windows))]
        std::thread::sleep(first);
        loop {
            let found = update::look();
            #[cfg(windows)]
            if asked {
                crate::word::say(&found);
            }
            match found {
                Ok(Some(new)) => {
                    update::note_waiting(&new.version);
                    drop(app.emit(EVENT_UPDATE_READY, ()));
                }
                Ok(None) => {}
                Err(e) => eprintln!("no look for a new version: {e}"),
            }
            #[cfg(windows)]
            {
                asked = crate::word::wait(update::LOOK_EVERY);
            }
            #[cfg(not(windows))]
            std::thread::sleep(update::LOOK_EVERY);
        }
    });
}

// ---------------------------------------------------------------------------
// The window's place
// ---------------------------------------------------------------------------

/// In points: where the window is and how large its inside is.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
struct Frame {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

/// The last one that was not full screen.
static FRAME: Mutex<Option<Frame>> = Mutex::new(None);

fn frame_file() -> std::path::PathBuf {
    machines::config_dir().join("window.json")
}

fn note_frame(window: &tauri::Window) {
    let read = || {
        if window.label() != MAIN_WINDOW || window.is_fullscreen().ok()? || window.is_minimized().ok()? {
            return None;
        }
        let scale = window.scale_factor().ok()?;
        let at = window.outer_position().ok()?.to_logical::<f64>(scale);
        let size = window.inner_size().ok()?.to_logical::<f64>(scale);
        Some(Frame { x: at.x, y: at.y, width: size.width, height: size.height })
    };
    if let Some(f) = read() {
        *FRAME.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
    }
}

fn save_frame() {
    let frame = *FRAME.lock().unwrap_or_else(|e| e.into_inner());
    if let (false, Some(f)) = (smoke_mode(), frame) {
        let _ = serde_json::to_vec(&f).map(|b| peer::store::write_private(&frame_file(), &b));
    }
}

fn saved_frame() -> Option<Frame> {
    let f: Frame = serde_json::from_slice(&std::fs::read(frame_file()).ok()?).ok()?;
    let sane = [f.x, f.y].iter().all(|v| v.abs() < 50_000.0) && (300.0..20_000.0).contains(&f.width) && (200.0..20_000.0).contains(&f.height);
    sane.then_some(f)
}

/// A screen may be gone since the last time: the title bar has to be on one.
fn within_reach(window: &tauri::Window) -> bool {
    let (Ok(at), Ok(size), Ok(screens)) = (window.outer_position(), window.outer_size(), window.available_monitors()) else { return true };
    let (x, y) = (at.x as i64 + size.width as i64 / 2, at.y as i64 + 10);
    screens.iter().any(|m| {
        let (l, t) = (m.position().x as i64, m.position().y as i64);
        (l..l + m.size().width as i64).contains(&x) && (t..t + m.size().height as i64).contains(&y)
    })
}

// ---------------------------------------------------------------------------
// Menu
// ---------------------------------------------------------------------------

/// A line of the menu bar. `Do` and `Tick` have the id of a command in src/commands.ts, whose test reads them here.
enum Line {
    /// Id, words, the key on a Mac, and the one elsewhere.
    Do(&'static str, &'static str, &'static str, &'static str),
    /// Something that is on or off; the page says which, see `menu_show`.
    Tick(&'static str, &'static str),
    Sub(&'static str, &'static [Line]),
    Gap,
}
use Line::{Do, Gap, Sub, Tick};

/// Only a Mac has them.
const ON_A_MAC: &[&str] = &["phone"];

const FILE_MENU: &[Line] = &[
    Do("new", "New Idea or Task…", "Cmd+N", ""),
    Do("new-session", "New Session…", "Cmd+Shift+N", "Ctrl+Shift+N"),
    Do("new-terminal", "New Terminal", "", ""),
    Gap,
    Do("save-pdf", "Save as PDF…", "", ""),
    Gap,
    Do("close", "Close Tab", "Cmd+W", "Ctrl+Shift+W"),
];
/// Where each system has it: on a Mac in the app's own menu, elsewhere in File.
const SETTINGS_LINE: &[Line] = &[
    Do("settings", "Settings…", "Cmd+,", "Ctrl+Shift+,"),
];
const EDIT_MENU: &[Line] = &[
    Do("find", "Find…", "Cmd+F", "Ctrl+Shift+F"),
];
const VIEW_MENU: &[Line] = &[
    Do("sidebar", "Sidebar", "Cmd+B", "Ctrl+Shift+B"),
    Do("panel", "Terminal Panel", "Cmd+T", "Ctrl+Shift+T"),
    Do("face", "Session as Page, or All Projects", "Cmd+J", "Ctrl+Shift+J"),
    Gap,
    Tick("theme-system", "As the System"),
    Tick("theme-light", "Light"),
    Tick("theme-dark", "Dark"),
    Gap,
    Tick("contrast", "More Contrast"),
    Tick("terminal-dark", "Terminal Always Dark"),
    Tick("colours-before", "Colours of Before"),
    Tick("cursor-blinks", "Cursor Blinks"),
    Tick("calm", "Nothing Moves"),
    Gap,
    // By what the keys type, wherever they lie: "NumpadAdd" is the sign "+" here.
    Do("text-larger", "Larger Text", "Cmd+NumpadAdd", "Ctrl++"),
    Do("text-smaller", "Smaller Text", "Cmd+Minus", "Ctrl+-"),
    Do("text-usual", "Usual Text Size", "Cmd+0", "Ctrl+0"),
    Sub(
        "Text Size",
        &[
            Tick("size-90", "90%"),
            Tick("size-100", "100%"),
            Tick("size-110", "110%"),
            Tick("size-125", "125%"),
            Tick("size-150", "150%"),
            Tick("size-175", "175%"),
            Tick("size-200", "200%"),
            Gap,
            Do("files-larger", "Terminal and Files Larger", "", ""),
            Do("files-smaller", "Terminal and Files Smaller", "", ""),
        ],
    ),
    Gap,
    Tick("pages", "Sessions as Pages…"),
];
const GO_MENU: &[Line] = &[
    Do("go", "Go to Anything…", "Cmd+P", "Ctrl+Shift+P"),
    Gap,
    Do("needs-you", "Next One That Needs You", "Cmd+Y", "Ctrl+Shift+Y"),
    Do("back", "Tab Before, and Back", "Cmd+L", "Ctrl+Shift+L"),
    Do("part", "Next Part of the Window", "Cmd+E", "Ctrl+Shift+E"),
    Gap,
    Do("tab-next", "Next Tab", "Ctrl+Tab", "Ctrl+Tab"),
    Do("tab-previous", "Previous Tab", "Ctrl+Shift+Tab", "Ctrl+Shift+Tab"),
    Gap,
    Do("tab-1", "Tab 1", "Cmd+1", "Ctrl+Shift+1"),
    Do("tab-2", "Tab 2", "Cmd+2", "Ctrl+Shift+2"),
    Do("tab-3", "Tab 3", "Cmd+3", "Ctrl+Shift+3"),
    Do("tab-4", "Tab 4", "Cmd+4", "Ctrl+Shift+4"),
    Do("tab-5", "Tab 5", "Cmd+5", "Ctrl+Shift+5"),
    Do("tab-6", "Tab 6", "Cmd+6", "Ctrl+Shift+6"),
    Do("tab-7", "Tab 7", "Cmd+7", "Ctrl+Shift+7"),
    Do("tab-8", "Tab 8", "Cmd+8", "Ctrl+Shift+8"),
    Do("tab-9", "Tab 9", "Cmd+9", "Ctrl+Shift+9"),
];
const DEVICES_MENU: &[Line] = &[
    Do("machine-add", "Add a Machine…", "", ""),
    Do("machines-check", "Check the Connections…", "", ""),
    Do("same-settings", "Same Settings…", "", ""),
    Do("phone", "Your Phone…", "", ""),
];
const WINDOW_MENU: &[Line] = &[
    Do("projects", "All Projects", "Cmd+Shift+J", ""),
    Do("room", "Agents", "", ""),
    Do("memory-map", "Memory Map…", "", ""),
];

/// On a Mac every key is in the menu too: a web page in front keeps the keys to itself, and only the menu hears them
/// then. Elsewhere no line has one, for the menu's keys come before the terminal there, and Ctrl+C must stop a
/// program. Windows writes behind a tab what the page listens to; written there, it catches nothing.
fn commands(app: &AppHandle, menu: &Submenu<tauri::Wry>, lines: &[Line]) -> tauri::Result<()> {
    let id = |id: &str| format!("{MENU_COMMAND}{id}");
    for line in lines {
        match line {
            Do(name, ..) if !cfg!(target_os = "macos") && ON_A_MAC.contains(name) => {}
            Do(name, label, mac, other) => {
                let words = if cfg!(windows) && !other.is_empty() { format!("{label}\t{other}") } else { label.to_string() };
                let key = (cfg!(target_os = "macos") && !mac.is_empty()).then_some(*mac);
                menu.append(&MenuItem::with_id(app, id(name), words, true, key)?)?;
            }
            Tick(name, label) => menu.append(&CheckMenuItem::with_id(app, id(name), label, true, false, None::<&str>)?)?,
            Sub(title, lines) => {
                let sub = Submenu::new(app, title, true)?;
                commands(app, &sub, lines)?;
                menu.append(&sub)?;
            }
            Gap => menu.append(&PredefinedMenuItem::separator(app)?)?,
        }
    }
    Ok(())
}

/// A line of the menu was chosen, or its key was pressed in a web page.
fn chosen(app: &AppHandle, id: &str) {
    match id {
        MENU_UPDATE => drop(app.emit(EVENT_UPDATE_CHECK, ())),
        MENU_QUIT => request_quit(app),
        id => {
            if let Some(command) = id.strip_prefix(MENU_COMMAND) {
                let _ = app.emit(EVENT_COMMAND, command);
            }
        }
    }
}

/// The line of the menu that Ctrl and this key of Windows mean, if it is one of Tether's. All others are the page's.
#[cfg_attr(not(windows), allow(dead_code))]
fn line_of_key(key: u32, place: u32, shift: bool) -> Option<String> {
    // The key below Escape, whatever it types.
    if place == 0x29 {
        return Some(format!("{MENU_COMMAND}panel"));
    }
    let name: String = match key {
        0x09 => "Tab".into(),
        0xBC => ",".into(),
        0xBB | 0x6B => "+".into(),
        0xBD | 0x6D => "-".into(),
        0x60 => "0".into(),
        0x30..=0x39 | 0x41..=0x5A => char::from(key as u8).to_string(),
        _ => return None,
    };
    let written = format!("Ctrl+{}{name}", if shift { "Shift+" } else { "" });
    if written == "Ctrl+Shift+Q" {
        return Some(MENU_QUIT.into());
    }
    [FILE_MENU, SETTINGS_LINE, EDIT_MENU, VIEW_MENU, GO_MENU, DEVICES_MENU, WINDOW_MENU].into_iter().flatten().find_map(|line| match line {
        Do(id, _, _, other) if *other == written => Some(format!("{MENU_COMMAND}{id}")),
        _ => None,
    })
}

/// Ctrl and a key, pressed while a web page has the keyboard. `false`: it is the page's own.
#[cfg(windows)]
pub fn key_in_page(app: &AppHandle, key: u32, place: u32, shift: bool, again: bool) -> bool {
    let Some(id) = line_of_key(key, place, shift) else { return false };
    if !again {
        chosen(app, &id);
    }
    true
}

fn submenu(app: &AppHandle, title: &str, lines: &[Line]) -> tauri::Result<Submenu<tauri::Wry>> {
    let menu = Submenu::new(app, title, true)?;
    commands(app, &menu, lines)?;
    Ok(menu)
}

/// How a line of the menu stands: `on` has a tick, and what is not `can` is greyed out.
#[derive(serde::Deserialize, serde::Serialize)]
struct MenuState {
    id: String,
    on: Option<bool>,
    can: bool,
    #[serde(default)]
    label: String,
}

/// Puts these lines as they are now, and says how all of them stand then.
#[tauri::command]
fn menu_show(app: AppHandle, lines: Vec<MenuState>) -> Result<Vec<MenuState>, String> {
    fn go(items: Vec<MenuItemKind<tauri::Wry>>, want: &[MenuState], all: &mut Vec<MenuState>) -> tauri::Result<()> {
        for item in items {
            if let MenuItemKind::Submenu(sub) = &item {
                go(sub.items()?, want, all)?;
                continue;
            }
            let Some(id) = item.id().as_ref().strip_prefix(MENU_COMMAND).map(str::to_string) else { continue };
            let to = want.iter().find(|w| w.id == id);
            match &item {
                MenuItemKind::MenuItem(i) => {
                    if let Some(to) = to {
                        i.set_enabled(to.can)?;
                    }
                    all.push(MenuState { id, on: None, can: i.is_enabled()?, label: i.text()? });
                }
                MenuItemKind::Check(i) => {
                    if let Some(to) = to {
                        i.set_enabled(to.can)?;
                        i.set_checked(to.on == Some(true))?;
                    }
                    all.push(MenuState { id, on: Some(i.is_checked()?), can: i.is_enabled()?, label: i.text()? });
                }
                _ => {}
            }
        }
        Ok(())
    }
    let mut all = Vec::new();
    if let Some(menu) = app.menu() {
        menu.items().and_then(|items| go(items, &lines, &mut all)).map_err(|e| e.to_string())?;
    }
    Ok(all)
}

/// Tauri's default menu with two items replaced. Cmd+W must close a tab, not the only
/// window, and the predefined Quit calls `terminate:`, which no handler can stop.
/// The Edit items stay: they are what makes Cmd+C/V/X/A/Z work inside the webview.
fn build_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let quit = MenuItem::with_id(app, MENU_QUIT, "Quit Tether", true, Some(if cfg!(target_os = "macos") { "Cmd+Q" } else { "Ctrl+Shift+Q" }))?;

    let look = MenuItem::with_id(app, MENU_UPDATE, "Check for Updates…", true, None::<&str>)?;

    // On Windows its shortcuts would come before the terminal, where Ctrl+C stops a program.
    #[cfg(target_os = "macos")]
    let edit = Submenu::with_items(
        app,
        "Edit",
        true,
        &[
            &PredefinedMenuItem::undo(app, None)?,
            &PredefinedMenuItem::redo(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::cut(app, None)?,
            &PredefinedMenuItem::copy(app, None)?,
            &PredefinedMenuItem::paste(app, None)?,
            &PredefinedMenuItem::select_all(app, None)?,
            &PredefinedMenuItem::separator(app)?,
        ],
    )?;
    #[cfg(not(target_os = "macos"))]
    let edit = Submenu::new(app, "Edit", true)?;
    commands(app, &edit, EDIT_MENU)?;
    // No Close Window here either: it would take Cmd+W back.
    let window = Submenu::with_id_and_items(
        app,
        WINDOW_SUBMENU_ID,
        "Window",
        true,
        &[&PredefinedMenuItem::minimize(app, None)?, &PredefinedMenuItem::maximize(app, None)?, &PredefinedMenuItem::separator(app)?],
    )?;
    commands(app, &window, WINDOW_MENU)?;
    let file = submenu(app, "File", FILE_MENU)?;
    let view = submenu(app, "View", VIEW_MENU)?;
    let go = submenu(app, "Go", GO_MENU)?;
    let devices = submenu(app, "Devices", DEVICES_MENU)?;

    #[cfg(target_os = "macos")]
    {
        let pkg = app.package_info();
        let about = tauri::menu::AboutMetadata {
            name: Some(pkg.name.clone()),
            version: Some(pkg.version.to_string()),
            copyright: app.config().bundle.copyright.clone(),
            ..Default::default()
        };
        let app_menu = Submenu::with_items(
            app,
            pkg.name.clone(),
            true,
            &[
                &PredefinedMenuItem::about(app, None, Some(about))?,
                &look,
                &PredefinedMenuItem::separator(app)?,
            ],
        )?;
        commands(app, &app_menu, SETTINGS_LINE)?;
        app_menu.append_items(&[
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::services(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::hide(app, None)?,
            &PredefinedMenuItem::hide_others(app, None)?,
            &PredefinedMenuItem::show_all(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &quit,
        ])?;
        view.append_items(&[&PredefinedMenuItem::separator(app)?, &PredefinedMenuItem::fullscreen(app, None)?])?;
        Menu::with_items(app, &[&app_menu, &file, &edit, &view, &go, &devices, &window])
    }
    #[cfg(not(target_os = "macos"))]
    {
        file.append(&PredefinedMenuItem::separator(app)?)?;
        commands(app, &file, SETTINGS_LINE)?;
        file.append_items(&[&look, &PredefinedMenuItem::separator(app)?, &quit])?;
        Menu::with_items(app, &[&file, &edit, &view, &go, &devices, &window])
    }
}

// ---------------------------------------------------------------------------
// Quit guard: Cmd+Q and the red button take one path
// ---------------------------------------------------------------------------

/// Whether the service takes over what other machines opened here when this window ends. Not for a smoke run.
pub fn others_run_on() -> bool {
    !smoke_mode() && cli::comes_back(&machines::config_dir(), peer::online().is_ok())
}

fn quit_question(running_ptys: usize) -> String {
    let what = match running_ptys {
        0 => "Unsaved edits, if any, will be lost.".to_string(),
        1 => "1 terminal session is running. It can keep running until you open Tether again. Unsaved edits will be lost.".to_string(),
        n => format!("{n} terminal sessions are running. They can keep running until you open Tether again. Unsaved edits will be lost."),
    };
    format!("{what} The window is not responding, so it could not be asked.")
}

const KEEP_LABEL: &str = "Keep Running";
const STOP_LABEL: &str = "Quit";

/// Whether to quit, and then whether to keep the sessions running. The dialog names a button
/// by its role or by its label, depending on the platform.
fn quit_answer(answer: &MessageDialogResult) -> Option<bool> {
    match answer {
        MessageDialogResult::Yes => Some(true),
        MessageDialogResult::No | MessageDialogResult::Ok => Some(false),
        MessageDialogResult::Custom(label) if label == KEEP_LABEL => Some(true),
        MessageDialogResult::Custom(label) if label == STOP_LABEL => Some(false),
        _ => None,
    }
}

#[derive(Default)]
struct QuitState {
    /// Number of the newest quit request.
    requested: u64,
    /// Newest request the page took on (`app_quit_claim`).
    claimed: u64,
    /// Newest request Rust took on because the page did not.
    taken_over: u64,
    /// The native question is on screen.
    asking: bool,
}

#[derive(Default)]
struct QuitGuard(Mutex<QuitState>);

impl QuitGuard {
    fn lock(&self) -> std::sync::MutexGuard<'_, QuitState> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The page owns the question, because only it knows about unsaved editors: it gets
/// `tether://quit-requested`, claims the request with `app_quit_claim`, and then exits
/// or asks. A page that does not claim within the timeout (hung, busy, or started
/// without its quit handler) gets the native question instead, so there is always a
/// way to quit and a quit never skips the question.
fn request_quit(app: &AppHandle) {
    let request = {
        let guard = app.state::<QuitGuard>();
        let mut st = guard.lock();
        if st.asking {
            return;
        }
        st.requested += 1;
        st.requested
    };
    // The page, not the "webview window": that one is gone for Tauri as soon as a web page in a tab lies in the window too.
    if app.get_webview(MAIN_WINDOW).is_none() {
        return quit_without_page(app, request);
    }
    let _ = app.emit(EVENT_QUIT_REQUESTED, ());
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(PAGE_ANSWER_TIMEOUT);
        quit_without_page(&app, request);
    });
}

/// The page asks whether it may handle the newest quit request. False when the native
/// question already handles it, so the person is asked once.
#[tauri::command]
fn app_quit_claim(app: AppHandle) -> bool {
    let guard = app.state::<QuitGuard>();
    let mut st = guard.lock();
    if st.asking || st.taken_over >= st.requested {
        return false;
    }
    st.claimed = st.requested;
    true
}

fn quit_without_page(app: &AppHandle, request: u64) {
    {
        let guard = app.state::<QuitGuard>();
        let mut st = guard.lock();
        if st.claimed >= request || st.taken_over >= request || st.asking {
            return;
        }
        st.taken_over = request;
        st.asking = true;
    }
    let ptys = app.state::<pty::PtyManager>();
    let run_on = if others_run_on() { ptys.live_here().len().saturating_sub(ptys.live_own().len()) } else { 0 };
    let running = ptys.live_count().saturating_sub(run_on);
    eprintln!("quit: the page did not answer; {running} terminal session(s) running");
    let window = app.get_window(MAIN_WINDOW);
    // Without a page there are no editors, so nothing unsaved can be lost.
    if window.is_none() && running == 0 {
        return app.exit(0);
    }
    let mut dialog = app
        .dialog()
        .message(quit_question(running))
        .title("Quit Tether?")
        .kind(MessageDialogKind::Warning)
        .buttons(if running > 0 {
            MessageDialogButtons::YesNoCancelCustom(KEEP_LABEL.into(), STOP_LABEL.into(), "Cancel".into())
        } else {
            MessageDialogButtons::OkCancelCustom(STOP_LABEL.into(), "Cancel".into())
        });
    if let Some(window) = window {
        dialog = dialog.parent(&window);
    }
    // Non-blocking on purpose: a blocking dialog on the main thread deadlocks.
    let app = app.clone();
    dialog.show_with_result(move |answer| {
        app.state::<QuitGuard>().lock().asking = false;
        match quit_answer(&answer) {
            // The person stopped what ran: nothing brings it back, here or in the service.
            Some(false) => app_exit(app, 0),
            Some(true) => drop(std::thread::spawn(move || {
                util::told_if_not_kept(quit_and_keep(&app), |why| {
                    eprintln!("quit: {why}");
                    app.dialog().message(why).title("Tether is still open").kind(MessageDialogKind::Error).show(|_| {});
                });
            })),
            None => {}
        }
    });
}

// ---------------------------------------------------------------------------
// Navigation guard
// ---------------------------------------------------------------------------

/// The PDF such a path names, by its name and by how it starts. By its name alone, HTML in it would run as a page.
fn pdf_file(path: &str) -> Option<String> {
    use std::io::Read;
    let path = served::named(path).filter(|p| p.to_ascii_lowercase().ends_with(".pdf"))?;
    let mut head = [0; 5];
    // a pipe of that name would hold the window
    let pdf = std::fs::metadata(&path).is_ok_and(|m| m.is_file()) && std::fs::File::open(&path).and_then(|mut f| f.read_exact(&mut head)).is_ok() && &head == b"%PDF-";
    pdf.then_some(path)
}

/// What the `pdf:` address answers: a PDF, called one whatever it holds, or nothing. Windows shows PDFs
/// from it, because wry asks nobody about a frame there: index.html keeps the frames to this address,
/// and the one of the other files, which would serve HTML as a page, is closed to them.
fn pdf_answer(path: &str, allowed: impl Fn(&str) -> bool) -> tauri::http::Response<Vec<u8>> {
    let found = pdf_file(path).filter(|p| allowed(p)).and_then(|p| std::fs::read(p).ok());
    let (status, kind) = if found.is_some() { (tauri::http::StatusCode::OK, "application/pdf") } else { (tauri::http::StatusCode::NOT_FOUND, "text/plain") };
    let mut answer = tauri::http::Response::new(found.unwrap_or_default());
    *answer.status_mut() = status;
    answer.headers_mut().insert("content-type", tauri::http::HeaderValue::from_static(kind));
    answer.headers_mut().insert("x-content-type-options", tauri::http::HeaderValue::from_static("nosniff"));
    answer
}

/// Whether the app's own page may show a file.
fn may_show(app: &AppHandle, path: &std::path::Path) -> bool {
    app.asset_protocol_scope().is_allowed(path) && !served::is_own(path, &machines::config_dir())
}

/// The origin of the app's own page.
fn page_origin(app: &AppHandle) -> String {
    let dev = app.config().build.dev_url.as_ref().filter(|_| tauri::is_dev());
    dev.map_or_else(|| if cfg!(windows) { "http://tauri.localhost" } else { "tauri://localhost" }.into(), |d| d.origin().ascii_serialization())
}

/// What the address of files answers, see `served`.
fn serve_file(app: &AppHandle, ours: bool, request: &tauri::http::Request<Vec<u8>>) -> tauri::http::Response<Vec<u8>> {
    let page = ours.then(|| page_origin(app));
    let range = request.headers().get("range").and_then(|r| r.to_str().ok());
    let head = request.method() == tauri::http::Method::HEAD;
    let found = served::answer(request.uri().path(), head, range, page.as_deref(), |p| may_show(app, p), tauri::utils::mime_type::MimeType::parse);
    let mut answer = tauri::http::Response::builder().status(found.status);
    for (name, value) in found.headers {
        answer = answer.header(name, value);
    }
    answer.body(found.body).unwrap_or_default()
}

/// The only places a frame of the window may load. wry asks for every frame, not only the top one
/// (on Windows only for that; there index.html limits the frames, see `pdf_answer`), so this also
/// covers the previews, which are `about:srcdoc`. Of the files on the disk only a PDF is a page of
/// its own: HTML loaded that way would run without the policy a preview puts in front of it.
/// Pictures and styles of a preview are no navigations.
fn navigation_allowed(url: &Url, dev_url: Option<&Url>) -> bool {
    match url.scheme() {
        "tauri" => url.host_str() == Some("localhost"),
        "asset" => pdf_file(url.path()).is_some(),
        "about" => matches!(url.path(), "blank" | "srcdoc"),
        "http" | "https" => {
            // Windows serves the app from this host.
            let own = cfg!(windows) && url.host_str() == Some("tauri.localhost");
            own || dev_url.is_some_and(|dev| dev.origin() == url.origin())
        }
        _ => false,
    }
}

/// Refused, never opened: wry asks for every frame load and says nothing about a click,
/// so a refused load is as often an embed or a script as a link. Links the person
/// clicks in a preview reach the browser, or a tab, through the page (`tetherLink` messages).
fn navigation_guard() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri::plugin::Builder::new("tether-navigation-guard")
        .on_navigation(move |webview, url| {
            let app = webview.app_handle();
            // The Remote tab's claude.ai views have their own allow-list.
            if remote_view::is_remote_label(webview.label()) {
                return remote_view::on_navigation(app, webview.label(), url);
            }
            let dev_url = if tauri::is_dev() { app.config().build.dev_url.as_ref() } else { None };
            if navigation_allowed(url, dev_url) {
                return true;
            }
            eprintln!("navigation guard: refused a navigation to a {}: URL", url.scheme());
            false
        })
        .build()
}

// ---------------------------------------------------------------------------
// Smoke deadline
// ---------------------------------------------------------------------------

fn env_ms(name: &str) -> Option<u64> {
    std::env::var(name).ok()?.trim().parse().ok()
}

/// A smoke run ends through `app_exit` at the end of the page's checks. When the page
/// never gets that far (broken bundle, an invoke that never resolves) the run must
/// still end, with a line that says why.
fn start_smoke_deadline() {
    if !smoke_mode() {
        return;
    }
    // The waits in smoke.ts add up to about 130 s; the hold comes on top of them.
    let ms = env_ms("TETHER_SMOKE_TIMEOUT_MS").unwrap_or(180_000).saturating_add(env_ms("TETHER_HOLD_MS").unwrap_or(0));
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(ms));
        eprintln!("smoke: TIMEOUT after {ms} ms");
        if let Some(app) = APP.get() {
            app.state::<persona::Personas>().end_all();
            let _ = app.state::<pty::PtyManager>().kill_all();
        }
        std::process::exit(2);
    });
}

/// A smoke run opens panels and tabs. The page keeps its view (theme, layout, open
/// groups) in the web view's storage, which is the owner's: the run gets a store of
/// its own that is gone when it ends. Installed before any script of the page runs.
const SMOKE_STORE_SCRIPT: &str = r#"(function () {
  var data = new Map();
  var p = Storage.prototype;
  p.getItem = function (k) { k = String(k); return data.has(k) ? data.get(k) : null; };
  p.setItem = function (k, v) { data.set(String(k), String(v)); };
  p.removeItem = function (k) { data.delete(String(k)); };
  p.clear = function () { data.clear(); };
  p.key = function (i) { var keys = Array.from(data.keys()); return i < keys.length ? keys[i] : null; };
  window.__TETHER_SMOKE_STORE__ = true;
})();"#;

fn smoke_mode() -> bool {
    std::env::var_os("TETHER_SMOKE").is_some_and(|v| !v.is_empty())
}

/// The run that shows the whole window, with the mark, the room and the shelf. Its home is a made-up one.
fn smoke_look() -> bool {
    std::env::var("TETHER_SMOKE").is_ok_and(|m| m == "look") && std::env::var_os("TETHER_SMOKE_HAND").is_some()
}

fn smoke_store() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    let mut plugin = tauri::plugin::Builder::new("tether-smoke-store");
    if smoke_mode() {
        plugin = plugin.js_init_script(SMOKE_STORE_SCRIPT.to_string());
    }
    plugin.build()
}

/// Work that would otherwise delay the first tab or the first remote file: the login
/// shell's environment (one to two seconds of start-up files) and the cache clean-up.
fn warm_up() {
    std::thread::spawn(|| {
        let t0 = Instant::now();
        if util::login_env_captured() {
            let path = util::base_env().into_iter().find(|(k, _)| k == "PATH").map(|(_, v)| v).unwrap_or_default();
            eprintln!(
                "environment: the login shell's, read in {} ms (PATH has {} folders)",
                t0.elapsed().as_millis(),
                path.split(':').filter(|p| !p.is_empty()).count()
            );
        }
        fsops::prune_file_cache();
    });
}

/// Brings the window of another Tether to the front.
#[cfg(target_os = "macos")]
fn show_window_of(pid: u32) -> bool {
    use objc2::{class, msg_send, runtime::AnyObject};
    // SAFETY: documented calls of AppKit; null is no app. 2 is "in front of the other apps".
    unsafe {
        let there: *mut AnyObject = msg_send![class!(NSRunningApplication), runningApplicationWithProcessIdentifier: pid as i32];
        !there.is_null() && msg_send![there, activateWithOptions: 2usize]
    }
}

#[cfg(windows)]
use crate::os::show_window_of;

#[cfg(not(any(target_os = "macos", windows)))]
fn show_window_of(_: u32) -> bool {
    false
}

/// A second start shows the window that is there. Two of them would take each other's questions, and
/// write over each other's list of what runs. A Mac does this by itself only for the same app.
/// Its lock is seen by `tether uninstall` too.
fn only_one() -> Option<std::fs::File> {
    let dir = machines::config_dir();
    let _ = std::fs::create_dir_all(&dir);
    let file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join("window.lock")).ok()?;
    let show = || std::fs::read_to_string(dir.join("window.pid")).ok().and_then(|p| p.trim().parse().ok()).is_some_and(show_window_of);
    // After an update the old one may still be on its way out.
    for _ in 0..20 {
        match file.try_lock() {
            Ok(()) => {
                let _ = peer::store::write_private(&dir.join("window.pid"), std::process::id().to_string().as_bytes());
                return Some(file);
            }
            Err(std::fs::TryLockError::WouldBlock) => {}
            // Not every file system has locks. Nobody can tell then, and that must not keep Tether shut.
            Err(std::fs::TryLockError::Error(e)) => {
                eprintln!("{}: cannot tell whether another Tether is open: {e}", dir.display());
                return None;
            }
        }
        // Elsewhere one that is on its way out can still be brought to the front.
        if cfg!(windows) && show() {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    if !cfg!(windows) {
        show();
    }
    eprintln!("Tether is open already. A second one beside it needs a folder of its own, named in TETHER_CONFIG_DIR.");
    std::process::exit(0);
}

/// It could not go online as it started: another Tether of this machine was, or the network was not
/// there yet. Tried until it works, or until there is nothing to go online for any more.
fn keep_trying(ptys: pty::PtyManager) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(10));
        if peer::online().is_ok() || !(peer::paired() || cli::service_runs(&machines::config_dir())) {
            return;
        }
        if peer::go_online(&ptys).is_ok() {
            eprintln!("paired machines: online now");
            also_at(&ptys, lent::PLACE);
            return;
        }
    });
}

/// Sessions that lived through a restart look for the tools of Tether where they were told to then.
fn also_at(ptys: &pty::PtyManager, place: &str) {
    if cfg!(target_os = "macos") {
        return;
    }
    if let Err(e) = ptys.asks().listen(&machines::config_dir().join(place), ask::new_key()) {
        eprintln!("sessions from before have no tools of Tether: {e}");
    }
}

/// What the person types reaches Claude as they typed it: no curly quotes, and "--all" keeps its two dashes.
/// WebKit asks for these before it asks the system. Only for this run, nothing is written down.
#[cfg(target_os = "macos")]
fn words_stay() {
    use objc2::{class, msg_send, rc::Retained, runtime::AnyObject};
    // SAFETY: public methods of Foundation with their documented signatures. The strings end with a zero.
    unsafe {
        let no: Retained<AnyObject> = msg_send![class!(NSNumber), numberWithBool: false];
        let all: Retained<AnyObject> = msg_send![class!(NSMutableDictionary), dictionary];
        for name in [c"WebAutomaticQuoteSubstitutionEnabled", c"WebAutomaticDashSubstitutionEnabled"] {
            let name: Retained<AnyObject> = msg_send![class!(NSString), stringWithUTF8String: name.as_ptr()];
            let _: () = msg_send![&*all, setObject: &*no, forKey: &*name];
        }
        let settings: Retained<AnyObject> = msg_send![class!(NSUserDefaults), standardUserDefaults];
        let _: () = msg_send![&*settings, registerDefaults: &*all];
    }
}

pub fn run() {
    #[cfg(target_os = "macos")]
    words_stay();
    let _only = (!smoke_mode()).then(only_one);
    start_smoke_deadline();
    if !smoke_mode() {
        update::app_begins();
        update::note_started("running");
    }
    let ptys = pty::PtyManager::default();
    // Nobody is contacted until the first pairing. Before the page, whose first question
    // includes the terminals that run on paired machines. It brings the kept terminals, and
    // those of the service with them: one that runs has them also without a pairing.
    if !smoke_mode() && (peer::paired() || cli::service_runs(&machines::config_dir())) {
        if let Err(e) = peer::go_online(&ptys) {
            eprintln!("paired machines: {e}");
            keep_trying(ptys.clone());
        }
    }
    // Before the page exists, so that its first question finds them. A smoke run leaves the
    // person's own sessions alone.
    if !smoke_mode() || std::env::var("TETHER_SMOKE").is_ok_and(|m| m == "kept") {
        keeper::claim(&ptys);
        let n = ptys.list_here().len();
        if n > 0 {
            eprintln!("keeper: {n} terminals are back");
        }
    }
    if (!smoke_mode() || smoke_look()) && !cfg!(target_os = "macos") {
        // No room of its own there yet, but its sessions can be in the one of a Mac.
        let place = if peer::online().is_ok() { lent::PLACE } else { lent::ALONE };
        let open = std::env::current_exe().and_then(|exe| lent::open(&ptys, &machines::config_dir(), place, &exe.to_string_lossy()));
        if let Err(e) = open {
            eprintln!("sessions here have no tools of Tether: {e}");
        }
        // The other place as well, unless the service of this machine is there: sessions from before
        // the first pairing were told that one.
        if place == lent::PLACE {
            also_at(&ptys, lent::ALONE);
        } else if matches!(cli::online_lock(&machines::config_dir()), Ok(Some(_))) {
            also_at(&ptys, lent::PLACE);
        }
    }
    let quiet = std::env::args().any(|a| a == update::QUIET);
    let mut context = tauri::generate_context!();
    if let Some(w) = context.config_mut().app.windows.first_mut() {
        if let Some(f) = (!smoke_mode()).then(saved_frame).flatten() {
            (w.x, w.y, w.width, w.height) = (Some(f.x), Some(f.y), f.width, f.height);
        }
        w.focus = !quiet;
    }
    let builder = tauri::Builder::default();
    #[cfg(target_os = "macos")]
    let builder = builder.activate_ignoring_other_apps(!quiet);
    let builder = builder.register_asynchronous_uri_scheme_protocol("asset", |ctx, request, responder| {
        let (app, ours) = (ctx.app_handle().clone(), ctx.webview_label() == MAIN_WINDOW);
        tauri::async_runtime::spawn_blocking(move || responder.respond(serve_file(&app, ours, &request)));
    });
    let builder = if cfg!(windows) {
        builder.register_asynchronous_uri_scheme_protocol("pdf", |ctx, request, responder| {
            let (app, ours) = (ctx.app_handle().clone(), ctx.webview_label() == MAIN_WINDOW);
            std::thread::spawn(move || responder.respond(pdf_answer(request.uri().path(), |p| ours && may_show(&app, p.as_ref()))));
        })
    } else {
        builder
    };
    let app = builder
        .plugin(tauri_plugin_dialog::init())
        // Its script for links would be put into every page in a tab, and stop them there. Tether's own open by `openUrl`.
        .plugin(tauri_plugin_opener::Builder::new().open_js_links_on_click(false).build())
        .plugin(navigation_guard())
        .plugin(smoke_store())
        .manage(desk::Desk::new(ptys.clone()))
        .manage(ptys)
        .manage(persona::Personas::new())
        .manage(std::sync::Arc::new(room::Room::default()))
        .manage(notch::Notch::default())
        .manage(std::sync::Arc::new(talk::Views::default()))
        .manage(std::sync::Arc::new(talk::far::Far::default()))
        .manage(QuitGuard::default())
        .manage(peer::commands::Pending::default())
        .manage(peer::commands::Shown::default())
        .menu(build_menu)
        .on_menu_event(|app, event| chosen(app, event.id().as_ref()))
        .on_window_event(|window, event| {
            if window.label() != MAIN_WINDOW {
                return;
            }
            match event {
                WindowEvent::CloseRequested { api, .. } => {
                    api.prevent_close();
                    request_quit(window.app_handle());
                }
                WindowEvent::Focused(front) => notch::tether_in_front(window.app_handle(), *front),
                WindowEvent::Moved(_) | WindowEvent::Resized(_) => note_frame(window),
                _ => {}
            }
        })
        // A reload or a restarted web content process starts with no tabs. The programs run
        // on, and the new page attaches to them. The hook fires for the top frame only.
        .on_page_load(|webview, payload| {
            if webview.label() == MAIN_WINDOW && payload.event() == PageLoadEvent::Started {
                webview.state::<pty::PtyManager>().detach_all();
                webview.state::<persona::Personas>().detach_all();
                // Whoever held a button there holds it no more.
                dictate::page_gone(webview.app_handle());
                talk::page_gone();
                webview.state::<pty::PtyManager>().asks().pages_gone();
            }
        })
        .setup(|app| {
            let _ = APP.set(app.handle().clone());
            let handle = app.handle().clone();
            app.state::<pty::PtyManager>().on_waiting(move |n| {
                if let Some(w) = handle.get_window(MAIN_WINDOW) {
                    let _ = w.set_badge_count((n > 0).then_some(n as i64));
                }
                notch::refresh(&handle);
            });
            let handle = app.handle().clone();
            app.state::<pty::PtyManager>().on_doing(move |id, state, background| {
                let _ = handle.emit_to(MAIN_WINDOW, "tether://doing", serde_json::json!({ "id": id, "state": state, "background": background }));
            });
            let handle = app.handle().clone();
            app.state::<pty::PtyManager>().hear_pages(move |tab| drop(handle.emit_to(MAIN_WINDOW, "tether://talk", tab)));
            if let Some(w) = app.get_window(MAIN_WINDOW).filter(|w| !within_reach(w)) {
                let _ = w.center();
            }
            if !smoke_mode() || smoke_look() {
                show_questions(app.handle());
            }
            talk::back::watch();
            talk::lists::watch();
            if !smoke_mode() {
                // After the above, which gives sessions the tools of Tether.
                let h = app.handle().clone();
                let hears = move |news: again::News| match news {
                    again::News::Back(id) => drop(h.emit_to(MAIN_WINDOW, "tether://came-back", id)),
                    // Its tab hears it from the terminal itself.
                    again::News::Carried(_) => {}
                    again::News::Lost(line) => {
                        again::say_lost(line);
                        let _ = h.emit_to(MAIN_WINDOW, "tether://not-back", ());
                    }
                    again::News::Stands => drop(h.emit_to(MAIN_WINDOW, "tether://not-back", ())),
                    again::News::Stuck(why) => drop(h.emit_to(MAIN_WINDOW, "tether://not-carried", why)),
                };
                again::keep(app.state::<pty::PtyManager>().inner().clone(), again::WINDOW, hears.clone());
                ssh_back::keep(app.state::<pty::PtyManager>().inner().clone(), ssh_back::WINDOW, hears);
                let h = app.handle().clone();
                over_ssh::keep(app.state::<pty::PtyManager>().inner().clone(), move |id, why| {
                    let _ = h.emit_to(MAIN_WINDOW, "tether://far-needs", serde_json::json!({ "id": id, "why": why }));
                });
                let h = app.handle().clone();
                own::watch(move || drop(h.emit_to(MAIN_WINDOW, "tether://own", ())));
                let h = app.handle().clone();
                notes::watch(move || drop(h.emit_to(MAIN_WINDOW, "tether://notes", ())));
            }
            warm_up();
            keep_looking(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            frontend_log,
            app_env,
            app_exit,
            app_quit_claim,
            app_quit_keep,
            menu_show,
            machines::list_machines,
            machines::add_machine,
            machines::remove_machine,
            machines::ssh_config_hosts,
            profiles::list_profiles,
            profiles::add_profile,
            profiles::remove_profile,
            sessions::list_sessions,
            sessions::session_scan_notes,
            pty::pty_open,
            pty::pty_list,
            pty::pty_attach,
            pty::pty_running,
            pty::pty_live,
            pty::pty_kill_on,
            pty::pty_adopt,
            pty::pty_let_go,
            peer::commands::peer_find,
            peer::commands::peer_answer,
            peer::commands::peer_new_code,
            peer::commands::peer_wait,
            peer::commands::peer_withdraw,
            peer::commands::peer_check,
            peer::commands::peer_list,
            profiles::note_sign_in,
            peer::commands::peer_remove,
            peer::commands::machine_about,
            pty::pty_note,
            pty::pty_write,
            pty::pty_resize,
            pty::pty_kill,
            pty::pty_ack,
            pty::pty_pid,
            pty::pty_seen,
            pty::pty_look,
            pty::clipboard_write,
            fsops::fs_home,
            fsops::fs_list,
            fsops::fs_read_text,
            fsops::fs_write_text,
            fsops::fs_local_path,
            fsops::fs_stat,
            fsops::fs_download,
            pdf::export_pdf,
            switch::session_switch_account,
            sessions::session_end,
            moving::session_move,
            moving::session_before,
            again::not_back,
            remote::bridge_map,
            remote::set_remote_control,
            carry::switch_sets,
            carry::set_switch_sets,
            remote_view::remote_view_show,
            remote_view::remote_view_place,
            remote_view::remote_view_hide,
            remote_view::remote_view_close,
            remote_view::remote_view_url,
            remote_view::remote_view_navigate,
            remote_view::remote_view_zoom,
            remote_view::local_port_open,
            idea::idea_place,
            idea::idea_guide,
            prs::prs_list,
            prs::prs_merge,
            mind::mind_map,
            room::commands::room_show,
            room::commands::room_join,
            room::commands::room_leave,
            room::commands::room_say,
            room::commands::room_reply,
            room::commands::room_let_in,
            room::commands::room_page,
            room::commands::room_make,
            room::commands::room_change,
            room::commands::room_close,
            room::commands::room_delete,
            room::commands::room_go_on,
            room::commands::room_most,
            room::commands::room_wake,
            room::commands::room_offer,
            room::commands::room_idea_no,
            room::commands::room_idea_done,
            shelf::shelf_step,
            news::news_step,
            ask::commands::ask_show,
            ask::commands::ask_answer,
            talk::commands::talk_on,
            talk::commands::talk_switch,
            talk::commands::talk_open,
            talk::commands::talk_look,
            talk::commands::talk_page,
            talk::commands::talk_row,
            talk::commands::talk_send,
            talk::commands::talk_list,
            talk::commands::talk_mode,
            talk::commands::talk_digit,
            talk::commands::talk_voice,
            talk::commands::talk_forms,
            talk::commands::talk_left,
            talk::commands::talk_leave,
            talk::commands::talk_back,
            talk::commands::talk_beside,
            dictate::dictate,
            talk::commands::talk_lay,
            talk::commands::talk_task,
            talk::commands::talk_plugin,
            talk::commands::talk_now,
            talk::commands::talk_empty,
            talk::commands::talk_picture,
            talk::commands::talk_file,
            talk::commands::talk_stop,
            talk::commands::talk_restart,
            talk::commands::talk_close,
            talk::commands::talk_count,
            call::call_say,
            drive::drive_step,
            picture::drive_picture,
            telegram::commands::telegram_about,
            telegram::commands::telegram_set_up,
            telegram::commands::telegram_show_whole,
            telegram::commands::telegram_forget,
            memory::memory_look,
            disk::disk_look,
            source::source_news,
            source::source_begin,
            persona::commands::persona_show,
            persona::commands::persona_projects,
            persona::commands::persona_bounds,
            persona::commands::persona_quiet,
            persona::commands::persona_uncount,
            persona::commands::persona_start,
            persona::commands::persona_again,
            persona::commands::persona_answer,
            persona::commands::persona_end,
            persona::commands::persona_state,
            persona::commands::persona_attach,
            persona::commands::persona_write,
            persona::commands::persona_resize,
            persona::commands::persona_ack,
            persona::commands::persona_say,
            persona::commands::persona_picture,
            persona::commands::persona_file,
            persona::commands::persona_unsay,
            persona::commands::persona_send,
            persona::commands::persona_stop,
            persona::commands::persona_words,
            persona::commands::persona_talk,
            persona::commands::persona_watch,
            persona::commands::persona_switch,
            persona::commands::persona_accept,
            persona::commands::persona_list,
            persona::commands::persona_known,
            persona::commands::persona_note,
            persona::commands::persona_goes,
            persona::commands::persona_forget,
            persona::commands::persona_forget_note,
            persona::commands::persona_anew,
            persona::commands::persona_draft,
            persona::commands::persona_birth,
            persona::commands::persona_right_card,
            persona::commands::persona_right_give,
            persona::commands::persona_right_take,
            persona::commands::persona_right_main,
            persona::commands::persona_leave,
            own::commands::own_open,
            own::commands::own_put,
            own::commands::own_share,
            own::commands::own_about,
            notes::commands::notes_about,
            notes::commands::notes_carried,
            notes::commands::notes_set,
            notes::commands::notes_decide,
            link::commands::command_look,
            link::commands::command_add,
            settings::commands::settings_changes,
            settings::commands::settings_of,
            settings::commands::settings_set,
            update_state,
            update_check,
            update_restart,
            update_shown,
            notch::notch_state,
            notch::notch_answer,
            notch::notch_height,
            notch::notch_later,
            notch::notch_open,
            notch::notch_answer_put,
            notch::notch_say,
            notch::notch_hush,
        ])
        .build(context)
        .expect("error while running Tether");

    app.run(|app, event| {
        // Every way out that Tauri sees ends here. Stop the children directly instead of
        // leaving it to the hangup that follows when the PTY masters close.
        if let RunEvent::Exit = event {
            if !smoke_mode() {
                update::note_started(update::QUIT);
            }
            again::closing();
            app.state::<persona::Personas>().end_all();
            let ptys = app.state::<pty::PtyManager>();
            // The service has the sessions that other machines started here, as before.
            if !SWAPPING.load(Ordering::SeqCst) && others_run_on() {
                if ptys.kill_own() {
                    if let Err(e) = keep_terminals(app) {
                        eprintln!("quit: sessions of other machines could not be kept running: {e}");
                    }
                }
                cli::give_back();
            } else {
                ptys.kill_all();
            }
            save_frame();
            // The person quit with a new version ready: the next start is that one.
            if let (Some(new), false) = (update::ready().filter(|_| settings::updates_alone()), SWAPPING.load(Ordering::SeqCst)) {
                if let Err(e) = update::swap_after_exit(&new, update::Open::No) {
                    eprintln!("the new version is not in place yet: {e}");
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    /// Names between `open` and the next `close` in `text`, as written in a comma-separated list.
    fn listed(text: &str, open: &str, close: &str) -> Vec<String> {
        let start = text.find(open).unwrap_or_else(|| panic!("{open} not found")) + open.len();
        let end = start + text[start..].find(close).unwrap();
        text[start..end]
            .split(',')
            .map(|item| item.trim().trim_matches('"').rsplit("::").next().unwrap().to_string())
            .filter(|name| !name.is_empty())
            .collect()
    }

    /// A command missing from the build script or from the capability is refused at run
    /// time, and only when something calls it; this catches it at test time.
    #[test]
    fn every_command_is_declared_and_granted() {
        let mut handler = listed(include_str!("app.rs"), concat!("generate_", "handler!["), "]");
        let mut declared = listed(include_str!("../build.rs"), "const COMMANDS: &[&str] = &[", "]");
        // Each window has a list of its own; the mark at the top is the only one that sends speech.
        let mut granted: Vec<String> = [include_str!("../capabilities/default.json"), include_str!("../capabilities/notch.json")]
            .iter()
            .flat_map(|c| serde_json::from_str::<serde_json::Value>(c).unwrap()["permissions"].as_array().unwrap().clone())
            .filter_map(|p| Some(p.as_str()?.strip_prefix("allow-")?.replace('-', "_")))
            .collect();
        handler.sort();
        declared.sort();
        granted.sort();
        granted.dedup();
        assert!(handler.len() > 20, "the handler list was not found: {handler:?}");
        assert_eq!(handler, declared, "generate_handler! (left) and build.rs (right) differ");
        assert_eq!(handler, granted, "generate_handler! (left) and capabilities/ (right) differ");
    }

    #[test]
    fn a_web_page_gives_up_only_the_keys_of_the_menu() {
        let line = |key, shift| line_of_key(key, 0, shift).unwrap_or_default().replace(MENU_COMMAND, "");
        let (w, tab, comma, plus, minus, zero) = (0x57, 0x09, 0xBC, 0xBB, 0xBD, 0x30);
        assert_eq!([line(w, true), line(comma, true), line(0x31, true), line(tab, true), line(tab, false)], ["close", "settings", "tab-1", "tab-previous", "tab-next"]);
        assert_eq!([plus, 0x6B, minus, 0x6D, zero, 0x60].map(|k| line(k, false)), ["text-larger", "text-larger", "text-smaller", "text-smaller", "text-usual", "text-usual"]);
        assert_eq!((line(0x51, true), line_of_key(0xC0, 0x29, false)), (MENU_QUIT.into(), Some(format!("{MENU_COMMAND}panel"))));
        // Copy, paste, paste as text, undo, redo, close, and Ctrl alone.
        for (key, shift) in [(0x43, false), (0x56, false), (0x56, true), (0x5A, false), (0x5A, true), (w, false), (minus, true), (0x11, false)] {
            assert_eq!(line(key, shift), "", "{key:x}");
        }
    }

    #[test]
    fn a_quit_answer_is_read_by_role_and_by_label() {
        use MessageDialogResult::*;
        assert_eq!([Yes, Custom(KEEP_LABEL.into())].map(|a| quit_answer(&a)), [Some(true); 2]);
        assert_eq!([No, Ok, Custom(STOP_LABEL.into())].map(|a| quit_answer(&a)), [Some(false); 3]);
        assert_eq!([Cancel, Custom("Cancel".into())].map(|a| quit_answer(&a)), [None; 2]);
    }

    #[test]
    fn quit_question_names_what_is_lost() {
        assert!(quit_question(0).starts_with("Unsaved edits, if any, will be lost."));
        assert!(quit_question(1).starts_with("1 terminal session is running."));
        assert!(quit_question(3).starts_with("3 terminal sessions are running."));
    }

    #[test]
    fn navigation_stays_inside_the_app() {
        let dev = url("http://localhost:1420");
        let table = [
            ("tauri://localhost", true),
            ("tauri://localhost/index.html", true),
            ("tauri://localhost/assets/index-abc.js#x", true),
            ("asset://localhost/Users/me/work/plot.png", false),
            ("asset://localhost/", false),
            ("about:blank", true),
            ("about:srcdoc", true),
            ("tauri://evil.example/", false),
            ("about:newtab", false),
            ("https://attacker.example/", false),
            ("http://attacker.example/?q=1", false),
            ("http://localhost:1420/", false),
            ("file:///etc/passwd", false),
            ("data:text/html,<script>alert(1)</script>", false),
            ("blob:tauri://localhost/5e0f", false),
            ("javascript:alert(1)", false),
            ("mailto:someone@example.com", false),
            ("ftp://example.com/x", false),
        ];
        for (input, expected) in table {
            assert_eq!(navigation_allowed(&url(input), None), expected, "{input}");
        }
        // The dev server is allowed only when the build uses it, and only that origin.
        assert!(navigation_allowed(&url("http://localhost:1420/src/main.ts"), Some(&dev)));
        assert!(!navigation_allowed(&url("http://localhost:1421/"), Some(&dev)));
        assert!(!navigation_allowed(&url("https://localhost:1420/"), Some(&dev)));
        assert!(!navigation_allowed(&url("https://attacker.example/"), Some(&dev)));
    }

    /// wry asks nobody about a frame on Windows: there this line of the page is all that holds one.
    #[test]
    fn the_page_keeps_its_frames_from_the_address_that_serves_html() {
        let page = include_str!("../../index.html");
        let policy = page.split("content=\"").find(|p| p.starts_with("frame-src ")).and_then(|p| p.split('"').next()).unwrap();
        assert_eq!(policy, "frame-src about: asset: http://pdf.localhost");
        for host in ["asset.localhost", "tauri.localhost", "pdf.localhost"] {
            let own = cfg!(windows) && host == "tauri.localhost";
            assert_eq!(navigation_allowed(&url(&format!("http://{host}/x.pdf")), None), own, "{host}");
        }
    }

    #[test]
    fn a_frame_opens_no_file_but_a_pdf() {
        let dir = std::env::temp_dir().join(format!("tether-guard-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("folder.pdf")).unwrap();
        for (name, text) in [("a report \u{e6} 100%.pdf", "%PDF-1.7\n"), ("B.PDF", "%PDF-1.4"), ("page.pdf", "<script>1</script>"), ("page.html", "%PDF-<script>1</script>"), ("short.pdf", "%PD")] {
            std::fs::write(dir.join(name), text).unwrap();
        }
        let base = dir.to_str().unwrap().replace('\\', "/");
        // as the page writes it: one piece, every sign but letters and digits as a number
        let whole = |name: &str| {
            let path: String = format!("{base}/{name}").bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
            navigation_allowed(&url(&format!("asset://localhost/{path}?v=12-9#page=2")), None)
        };
        assert!(whole("a report \u{e6} 100%.pdf"));
        assert!(whole("B.PDF"));
        for no in ["page.pdf", "page.html", "short.pdf", "folder.pdf", "gone.pdf"] {
            assert!(!whole(no), "{no}");
        }
        // as a link beside a preview has it: with its folders
        assert!(navigation_allowed(&url(&format!("asset://localhost/{base}/a%20report%20%C3%A6%20100%25.pdf")), None));
        assert!(!navigation_allowed(&url(&format!("asset://localhost/{base}/page.html?x=.pdf")), None));
        assert!(!navigation_allowed(&url(&format!("asset://localhost/{base}/B.PDF%zz")), None));

        // where Windows gets them from: a PDF or nothing, and never something that runs
        let answer = |name: &str, allowed: bool| {
            let a = pdf_answer(url(&format!("pdf://localhost/{base}/{name}?v=1")).path(), |_| allowed);
            let head = |h: &str| a.headers()[h].to_str().unwrap().to_string();
            (a.status().as_u16(), head("content-type"), head("x-content-type-options"), a.body().len())
        };
        let none = (404, "text/plain".to_string(), "nosniff".to_string(), 0);
        assert_eq!(answer("B.PDF", true), (200, "application/pdf".into(), "nosniff".into(), 8));
        assert_eq!(answer("B.PDF", false), none);
        for no in ["page.pdf", "page.html", "short.pdf", "folder.pdf", "gone.pdf", "B.PDF%zz"] {
            assert_eq!(answer(no, true), none, "{no}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
