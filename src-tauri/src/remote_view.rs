//! claude.ai pages in tabs: a web view per tab, placed over the tab's pane.
//!
//! Each account has a persistent cookie and data store of its own, shared by its tabs,
//! so every account stays signed in side by side. Tether never reads, exports
//! or injects into these web views: it adds no script of its own to them, never
//! evaluates one in them, and never reads their cookies, storage or page. It
//! reads only the current URL and the title, tells the view where to go, and
//! how large to show its page, with the web view's own zoom.
//!
//! Navigation: every https page and frame loads, whatever its host. claude.ai's
//! sign-in runs hCaptcha and other checks in frames on their own hosts, and an
//! allow-list of hosts broke it. That is safe because these views can call no
//! Tether command (the capability file grants them to the main web view only).
//! Only schemes that are not web pages are refused. When the view itself goes
//! to a page outside claude.ai, Tether's own panel says so and offers the way
//! back; nothing is put into the page. (Tauri itself
//! puts its IPC bridge into every web view it makes; the capability file grants
//! commands to the main web view only, and never to a remote origin.)

//!
//! A page can also belong to a project or an app instead of a Claude account
//! (`WEB_PREFIX`): any https page, or http on this computer. It has a store of its
//! own, never an account's, and the same rules: no command of Tether, no script.

use sha2::{Digest, Sha256};
use tauri::webview::{NewWindowResponse, PermissionResponse, WebviewBuilder};
use tauri::{AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Url, WebviewUrl};

pub const LABEL_PREFIX: &str = "remote-";
pub const HOME_URL: &str = "https://claude.ai/code";
/// Starts the key of a page that belongs to no Claude account.
const WEB_PREFIX: &str = "web:";
/// Labels of those pages; an account's label goes on in hex, so the two never meet.
const WEB_LABEL: &str = "remote-w-";
const MAIN: &str = "main";
/// Sent to the main page when a remote view refused to go somewhere.
pub const EVENT_BLOCKED: &str = "tether://remote-blocked";
const EVENT_TITLE: &str = "tether://remote-title";
/// A page asked for a new window with a page of claude.ai's own.
const EVENT_NEW_TAB: &str = "tether://remote-new-tab";

/// claude.ai itself, its artifact frames and Anthropic's pages, with their
/// subdomains: the only places Tether itself sends a view to.
const SITE_HOSTS: &[&str] = &["claude.ai", "anthropic.com", "claudeusercontent.com"];
/// Exact hosts that signing in passes through.
const SIGN_IN_HOSTS: &[&str] = &[
    "accounts.google.com",
    "accounts.youtube.com",
    "appleid.apple.com",
    "idmsa.apple.com",
];

/// Where a navigation of a remote view may go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Nav {
    /// Load it in the view.
    Allow,
    /// Plain http: never loaded in the view; the person may open it in the browser.
    External,
    /// Nothing loads (local files, app schemes, javascript:, other about: pages).
    Deny,
}

fn host_matches(host: &str, base: &str) -> bool {
    host == base || host.strip_suffix(base).is_some_and(|rest| rest.ends_with('.'))
}

pub fn decide(url: &Url) -> Nav {
    match url.scheme() {
        "about" => {
            if matches!(url.path(), "blank" | "srcdoc") {
                Nav::Allow
            } else {
                Nav::Deny
            }
        }
        "https" => {
            if url.host_str().is_some() && url.username().is_empty() && url.password().is_none() {
                Nav::Allow
            } else {
                Nav::Deny
            }
        }
        // Frames and workers that pages build in memory (captchas, previews).
        "blob" | "data" => Nav::Allow,
        "http" => Nav::External,
        _ => Nav::Deny,
    }
}

/// The data store of one account's view: the first 16 bytes of a SHA-256 of
/// the account's key, stable across launches.
/// True for claude.ai, Anthropic and the sign-in hosts: what popups may open in
/// the view, and where Tether itself may send it.
pub fn is_site(url: &Url) -> bool {
    if url.scheme() != "https" || url.port().is_some() || !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    let Some(host) = url.host_str() else { return false };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    SITE_HOSTS.iter().any(|b| host_matches(&host, b)) || SIGN_IN_HOSTS.contains(&host.as_str())
}

/// A page a person may open as a tab: https, or http on this computer (a dev server).
pub fn is_web_page(url: &Url) -> bool {
    url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && (url.scheme() == "https" || is_local_http(url))
}

fn is_local_http(url: &Url) -> bool {
    let host = url.host_str().unwrap_or_default();
    url.scheme() == "http" && (matches!(host, "localhost" | "127.0.0.1" | "[::1]") || host.ends_with(".localhost"))
}

fn same_origin(a: &Url, b: &Url) -> bool {
    a.origin() == b.origin()
}

fn is_sign_in(url: &Url) -> bool {
    let host = url.host_str().unwrap_or_default();
    SIGN_IN_HOSTS.contains(&host) || ["/login", "/oauth", "/sso", "/magic-link"].iter().any(|p| url.path().starts_with(p))
}

pub fn store_id(account: &str) -> [u8; 16] {
    let digest = Sha256::digest(format!("tether-remote-view\u{0}{account}").as_bytes());
    let mut out = [0u8; 16];
    out.copy_from_slice(&digest[..16]);
    out
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The view's label: the account itself never appears in it.
pub fn label_for(account: &str, tab: &str) -> String {
    let prefix = if account.starts_with(WEB_PREFIX) { WEB_LABEL } else { LABEL_PREFIX };
    format!("{prefix}{}-{}", hex(&store_id(account)[..8]), hex(&store_id(tab)[..4]))
}

pub fn is_remote_label(label: &str) -> bool {
    label.starts_with(LABEL_PREFIX)
}

fn smoke_mode() -> bool {
    std::env::var_os("TETHER_SMOKE").is_some_and(|v| !v.is_empty())
}

/// As Safari has it: without a click a page opens no window. A web view of its own allows it.
#[cfg(target_os = "macos")]
fn only_by_click(view: &tauri::Webview, _web: bool) -> tauri::Result<()> {
    use objc2::{msg_send, rc::Retained, runtime::AnyObject};
    view.with_webview(|v| {
        // SAFETY: on this system it is a WKWebView, and this runs on the main thread. The copy of the
        // configuration that it gives out holds the view's own preferences.
        unsafe {
            let view = v.inner().cast::<AnyObject>();
            let config: Retained<AnyObject> = msg_send![view, configuration];
            let preferences: Retained<AnyObject> = msg_send![&*config, preferences];
            let _: () = msg_send![&*preferences, setJavaScriptCanOpenWindowsAutomatically: false];
        }
    })
}

/// WebView2 lets a page ask at any time, and says whether a click was behind it. wry does not pass
/// that on, so new windows are heard of here, and what `builder` sets up only refuses them.
#[cfg(windows)]
fn only_by_click(view: &tauri::Webview, web: bool) -> tauri::Result<()> {
    use webview2_com::{take_pwstr, NewWindowRequestedEventHandler};
    let (app, label) = (view.app_handle().clone(), view.label().to_string());
    view.with_webview(move |v| {
        let asked = NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let (mut clicked, mut url) = (windows::core::BOOL(0), windows::core::PWSTR::null());
            // SAFETY: both outlive the calls, and `take_pwstr` frees the text.
            let url = unsafe {
                args.IsUserInitiated(&mut clicked)?;
                args.Uri(&mut url)?;
                take_pwstr(url)
            };
            if let (true, Ok(url)) = (clicked.as_bool(), url.parse::<Url>()) {
                let (app, label) = (app.clone(), label.clone());
                // Not in here: the view waits until this returns.
                tauri::async_runtime::spawn(async move { new_window(&app, &label, web, url) });
            }
            Ok(())
        }));
        let mut token = 0;
        // SAFETY: called on the thread of the window; the view keeps the handler.
        if let Err(e) = unsafe { v.controller().CoreWebView2().and_then(|page| page.add_NewWindowRequested(&asked, &mut token)) } {
            eprintln!("remote view: {e}");
        }
    })
}

/// A page in front keeps every key to itself, and no menu hears it on Windows as the one of a Mac does.
/// So the web view gives up those of Tether. Alt is for letters: with Ctrl it is AltGr.
#[cfg(windows)]
fn gives_up_keys(view: &tauri::Webview) -> tauri::Result<()> {
    use webview2_com::{AcceleratorKeyPressedEventHandler, Microsoft::Web::WebView2::Win32::{COREWEBVIEW2_KEY_EVENT_KIND, COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN, COREWEBVIEW2_PHYSICAL_KEY_STATUS}};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_MENU, VK_SHIFT};
    let app = view.app_handle().clone();
    view.with_webview(move |v| {
        let pressed = AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let (mut kind, mut key, mut how) = (COREWEBVIEW2_KEY_EVENT_KIND::default(), 0, COREWEBVIEW2_PHYSICAL_KEY_STATUS::default());
            // SAFETY: all three outlive the calls; the last asks for the keys as they were at this press.
            let held = unsafe {
                args.KeyEventKind(&mut kind)?;
                args.VirtualKey(&mut key)?;
                args.PhysicalKeyStatus(&mut how)?;
                [VK_CONTROL, VK_MENU, VK_SHIFT].map(|k| GetKeyState(k.into()) < 0)
            };
            let [true, false, shift] = held else { return Ok(()) };
            if kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN && crate::app::key_in_page(&app, key, how.ScanCode, shift, how.WasKeyDown.as_bool()) {
                // SAFETY: as above.
                unsafe { args.SetHandled(true)? };
            }
            Ok(())
        }));
        let mut token = 0;
        // SAFETY: called on the thread of the window; the view keeps the handler.
        if let Err(e) = unsafe { v.controller().add_AcceleratorKeyPressed(&pressed, &mut token) } {
            eprintln!("remote view: {e}");
        }
    })
}

#[cfg(not(any(target_os = "macos", windows)))]
fn only_by_click(_: &tauri::Webview, _web: bool) -> tauri::Result<()> {
    Ok(())
}

/// window.open and target=_blank, clicked by the person: claude.ai's own pages get a tab, a sign-in
/// stays in the view, anything else goes to the system browser.
fn new_window(app: &AppHandle, label: &str, web: bool, url: Url) {
    if web {
        // the page's own site gets a tab beside it, the rest is for the browser
        let at = app.get_webview(label).and_then(|w| w.url().ok());
        if is_web_page(&url) && at.is_some_and(|a| same_origin(&a, &url)) {
            let _ = app.emit_to(MAIN, EVENT_NEW_TAB, (label.to_string(), url.as_str().to_string()));
        } else if matches!(url.scheme(), "https" | "http") {
            open_external(app, &url);
        }
    } else if is_site(&url) && !is_sign_in(&url) {
        let _ = app.emit_to(MAIN, EVENT_NEW_TAB, (label.to_string(), url.as_str().to_string()));
    } else if is_site(&url) {
        if let Some(w) = app.get_webview(label) {
            let _ = w.navigate(url);
        }
    } else if matches!(url.scheme(), "https" | "http") {
        open_external(app, &url);
    }
}

fn open_external(app: &AppHandle, url: &Url) {
    use tauri_plugin_opener::OpenerExt;
    if let Err(e) = app.opener().open_url(url.as_str(), None::<&str>) {
        eprintln!("remote view: could not open a link in the browser: {e}");
    }
}

/// The guard every navigation of a remote view passes (called from the app's
/// navigation plugin, which sees every frame).
pub fn on_navigation(app: &AppHandle, label: &str, url: &Url) -> bool {
    if std::env::var_os("TETHER_NAV_LOG").is_some() {
        eprintln!("remote nav {:?} {}", decide(url), url);
    }
    if label.starts_with(WEB_LABEL) && is_web_page(url) {
        return true;
    }
    match decide(url) {
        Nav::Allow => true,
        Nav::External => {
            // A frame load and a click look the same here, so nothing is opened
            // unasked: the page offers the link to the person.
            let _ = app.emit_to(MAIN, EVENT_BLOCKED, (label.to_string(), url.as_str().to_string()));
            false
        }
        Nav::Deny => false,
    }
}

/// Safari as it is installed here: the same engine, but a web view leaves the version out,
/// and Teams then takes it for a browser that is too old. For web pages only, not claude.ai.
#[cfg(target_os = "macos")]
fn safari_agent() -> Option<&'static str> {
    static AGENT: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    AGENT
        .get_or_init(|| {
            let out = std::process::Command::new("/usr/bin/defaults")
                .args(["read", "/Applications/Safari.app/Contents/Info", "CFBundleShortVersionString"])
                .output()
                .ok()?;
            let v = String::from_utf8(out.stdout).ok()?;
            let v = v.trim();
            if v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
                return None;
            }
            Some(format!(
                "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/{v} Safari/605.1.15"
            ))
        })
        .as_deref()
}

fn builder(app: &AppHandle, account: &str, label: &str, start: Url) -> Result<WebviewBuilder<tauri::Wry>, String> {
    let app_for_popups = app.clone();
    let label_for_popups = label.to_string();
    let web = account.starts_with(WEB_PREFIX);
    #[allow(unused_mut)]
    let mut b = WebviewBuilder::new(label, WebviewUrl::External(start))
        .on_document_title_changed(|w, title| {
            let _ = w.app_handle().emit_to(MAIN, EVENT_TITLE, (w.label().to_string(), title));
        })
        .on_new_window(move |url, _features| {
            // On Windows `only_by_click` does it, which knows whether there was a click.
            if !cfg!(windows) {
                new_window(&app_for_popups, &label_for_popups, web, url);
            }
            NewWindowResponse::Deny
        })
        // The microphone and the camera, for calls: the person is asked, with the name of the
        // site. Without this every page would get them unasked on a Mac.
        .on_permission_request(|_, _| PermissionResponse::Default)
        // Nothing is saved to disk from these views.
        .on_download(|_, _| false)
        // Files dropped on the view go to the page (claude.ai's own upload), not to Tether.
        .disable_drag_drop_handler()
        .focused(true);
    #[cfg(target_os = "macos")]
    if web {
        if let Some(agent) = safari_agent() {
            b = b.user_agent(agent);
        }
    }
    if smoke_mode() {
        // A check run must neither use nor leave a sign-in.
        b = b.incognito(true);
    } else {
        #[cfg(target_os = "macos")]
        {
            // macOS 14 and later; older systems fall back to the shared default store.
            b = b.data_store_identifier(store_id(account));
        }
        #[cfg(not(target_os = "macos"))]
        {
            let dir = app
                .path()
                .app_data_dir()
                .map_err(|e| e.to_string())?
                .join("remote-views")
                .join(hex(&store_id(account)));
            std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            b = b.data_directory(dir);
        }
    }
    let _ = account;
    Ok(b)
}

#[derive(serde::Deserialize, Debug, Clone, Copy)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// The page's own height (`innerHeight`).
    #[serde(default)]
    pub viewport: f64,
}

/// How far the page starts below the top of its web view. macOS can lay the main
/// view under the title bar and push its page down; a child view is placed from
/// the top of the window's content, so it has to move down by the same amount.
fn page_inset(view_height: f64, viewport: f64) -> f64 {
    let d = view_height - viewport;
    // a title bar, not a view caught in the middle of a resize
    if viewport > 0.0 && d > 0.5 && d < 80.0 {
        d
    } else {
        0.0
    }
}

fn on_window(app: &AppHandle, mut r: Rect) -> Rect {
    if let Some(main) = app.get_webview(MAIN) {
        if let (Ok(size), Ok(scale)) = (main.size(), main.window().scale_factor()) {
            r.y += page_inset(size.to_logical::<f64>(scale).height, r.viewport);
        }
    }
    r
}

fn place(w: &tauri::Webview, r: Rect) -> Result<(), String> {
    let rect = tauri::Rect {
        position: LogicalPosition::new(r.x, r.y).into(),
        size: LogicalSize::new(r.width.max(1.0), r.height.max(1.0)).into(),
    };
    w.set_bounds(rect).map_err(|e| e.to_string())
}

fn remote_views(app: &AppHandle) -> Vec<tauri::Webview> {
    app.webviews()
        .into_iter()
        .filter(|(label, _)| is_remote_label(label))
        .map(|(_, w)| w)
        .collect()
}

/// Shows a tab's view at `rect` (logical pixels of the window's content), creating it
/// on `url` the first time, and hides every other one. They stay loaded.
#[tauri::command]
pub async fn remote_view_show(app: AppHandle, account: String, tab: String, url: String, rect: Rect) -> Result<String, String> {
    let rect = on_window(&app, rect);
    let label = label_for(&account, &tab);
    for w in remote_views(&app) {
        if w.label() != label {
            let _ = w.hide();
        }
    }
    if let Some(w) = app.get_webview(&label) {
        place(&w, rect)?;
        w.show().map_err(|e| e.to_string())?;
        return Ok(label);
    }
    let window = app.get_window(MAIN).ok_or("the main window is gone")?;
    let start: Url = if account.starts_with(WEB_PREFIX) {
        url.parse().ok().filter(is_web_page).ok_or("only https pages, and http on this computer, open in a tab")?
    } else {
        url.parse().ok().filter(is_site).map_or_else(|| HOME_URL.parse().map_err(|e| format!("{e}")), Ok)?
    };
    let b = builder(&app, &account, &label, start)?;
    let view = window
        .add_child(
            b,
            LogicalPosition::new(rect.x, rect.y),
            LogicalSize::new(rect.width.max(1.0), rect.height.max(1.0)),
        )
        .map_err(|e| format!("could not create the web view: {e}"))?;
    if let Err(e) = only_by_click(&view, account.starts_with(WEB_PREFIX)) {
        eprintln!("remote view: {e}");
    }
    #[cfg(windows)]
    if let Err(e) = gives_up_keys(&view) {
        eprintln!("remote view: {e}");
    }
    Ok(label)
}

/// Keeps the shown view on the panel after a resize.
#[tauri::command]
pub async fn remote_view_place(app: AppHandle, account: String, tab: String, rect: Rect) -> Result<(), String> {
    match app.get_webview(&label_for(&account, &tab)) {
        Some(w) => place(&w, on_window(&app, rect)),
        None => Ok(()),
    }
}

/// `had`: Tether's own page has the keyboard already.
#[tauri::command]
pub async fn remote_view_hide(app: AppHandle, had: bool) -> Result<(), String> {
    for w in remote_views(&app) {
        let _ = w.hide();
    }
    // Given again to one that has it, it would leave for a moment, and close a menu.
    #[cfg(windows)]
    if !had {
        takes_keyboard(&app);
    }
    let _ = had;
    Ok(())
}

/// On Windows a page that is hidden keeps the keyboard, and what the person types goes nowhere. Not while another app is in front.
#[cfg(windows)]
fn takes_keyboard(app: &AppHandle) {
    let Some(window) = app.get_window(MAIN) else { return };
    // SAFETY: a plain question without arguments.
    let front = unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
    if window.hwnd().is_ok_and(|w| w.0 as usize == front as usize) {
        if let Some(Err(e)) = app.get_webview(MAIN).map(|page| page.set_focus()) {
            eprintln!("keyboard from the page: {e}");
        }
    }
}

/// The tab was closed. The account stays signed in.
#[tauri::command]
pub async fn remote_view_close(app: AppHandle, account: String, tab: String) -> Result<(), String> {
    match app.get_webview(&label_for(&account, &tab)) {
        Some(w) => w.close().map_err(|e| e.to_string()),
        None => Ok(()),
    }
}

/// The view's current URL; None when the tab has no view yet. The URL and the
/// title are the only things Tether reads from the view.
#[tauri::command]
pub async fn remote_view_url(app: AppHandle, account: String, tab: String) -> Result<Option<String>, String> {
    match app.get_webview(&label_for(&account, &tab)) {
        Some(w) => w.url().map(|u| Some(u.to_string())).map_err(|e| e.to_string()),
        None => Ok(None),
    }
}

/// Sends a tab's view to a claude.ai page. Only allowed URLs.
#[tauri::command]
pub async fn remote_view_navigate(app: AppHandle, account: String, tab: String, url: String) -> Result<(), String> {
    let url: Url = url.parse().map_err(|e| format!("not a URL: {e}"))?;
    if account.starts_with(WEB_PREFIX) {
        if !is_web_page(&url) {
            return Err("only https pages, and http on this computer, open in a tab".into());
        }
    } else if !is_site(&url) {
        return Err("only claude.ai pages open in the Remote tab".into());
    }
    let w = app.get_webview(&label_for(&account, &tab)).ok_or("this page is not open")?;
    w.navigate(url).map_err(|e| e.to_string())
}

/// Shows a tab's page larger or smaller: 1 is its own size.
#[tauri::command]
pub async fn remote_view_zoom(app: AppHandle, account: String, tab: String, size: f64) -> Result<(), String> {
    match app.get_webview(&label_for(&account, &tab)) {
        Some(w) => w.set_zoom(sane_zoom(size)).map_err(|e| e.to_string()),
        None => Ok(()),
    }
}

/// Never so small or so large that nothing can be found any more.
fn sane_zoom(size: f64) -> f64 {
    if size.is_finite() {
        size.clamp(0.5, 3.0)
    } else {
        1.0
    }
}

/// Does a server on this computer listen on `port`? It connects and hangs up; nothing is sent.
fn port_open(port: u16) -> bool {
    use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
    let wait = std::time::Duration::from_millis(300);
    [SocketAddr::from((Ipv4Addr::LOCALHOST, port)), SocketAddr::from((Ipv6Addr::LOCALHOST, port))]
        .iter()
        .any(|a| TcpStream::connect_timeout(a, wait).is_ok())
}

#[tauri::command]
pub async fn local_port_open(port: u16) -> Result<bool, String> {
    if port == 0 {
        return Ok(false);
    }
    tauri::async_runtime::spawn_blocking(move || port_open(port)).await.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> Nav {
        decide(&s.parse::<Url>().unwrap())
    }

    #[test]
    fn navigation_rules() {
        use Nav::*;
        let table = [
            ("https://claude.ai/code", Allow),
            ("https://claude.ai/login?returnTo=%2Fcode", Allow),
            // The sign-in's human check and other frames on their own hosts.
            ("https://newassets.hcaptcha.com/captcha/v1/x/static/hcaptcha.html#frame=checkbox-invisible", Allow),
            ("https://challenges.cloudflare.com/cdn-cgi/challenge-platform/x", Allow),
            ("https://js.stripe.com/v3/", Allow),
            ("https://login.example-sso.com/saml", Allow),
            ("blob:https://claude.ai/123", Allow),
            ("data:text/html,<p>1</p>", Allow),
            ("about:blank", Allow),
            ("about:srcdoc", Allow),
            ("https://user:pw@claude.ai/", Deny),
            ("http://claude.ai/", External),
            ("http://example.com/", External),
            // Not web pages.
            ("file:///etc/passwd", Deny),
            ("javascript:alert(1)", Deny),
            ("tauri://localhost/", Deny),
            ("asset://localhost/x", Deny),
            ("about:config", Deny),
            ("vscode://file/x", Deny),
        ];
        for (url, want) in table {
            assert_eq!(d(url), want, "{url}");
        }
    }

    #[test]
    fn page_inset_is_a_title_bar_or_nothing() {
        assert_eq!(page_inset(900.0, 872.0), 28.0);
        assert_eq!(page_inset(900.0, 900.0), 0.0);
        assert_eq!(page_inset(900.0, 0.0), 0.0);
        assert_eq!(page_inset(872.0, 900.0), 0.0);
        assert_eq!(page_inset(900.0, 500.0), 0.0);
    }

    #[test]
    fn a_page_is_never_shown_too_small_or_too_large_to_use() {
        for (asked, shown) in [(1.0, 1.0), (1.25, 1.25), (0.9, 0.9), (0.0, 0.5), (-2.0, 0.5), (50.0, 3.0), (f64::NAN, 1.0), (f64::INFINITY, 1.0)] {
            assert_eq!(sane_zoom(asked), shown, "{asked}");
        }
    }

    #[test]
    fn site_hosts() {
        let s = |u: &str| is_site(&u.parse::<Url>().unwrap());
        for yes in [
            "https://claude.ai/code",
            "https://claude.ai/code/session_01TestAbCdEfGhJkMnPqRsTu",
            "https://CLAUDE.AI./new",
            "https://www.anthropic.com/legal",
            "https://a1b2.claudeusercontent.com/artifact",
            "https://accounts.google.com/o/oauth2/v2/auth?x=1",
            "https://appleid.apple.com/auth/authorize",
        ] {
            assert!(s(yes), "{yes}");
        }
        for no in [
            "https://claude.ai.evil.example/",
            "https://evilclaude.ai/",
            "https://notanthropic.com/",
            "https://claude.ai:8443/",
            "https://user:pw@claude.ai/",
            "https://mail.google.com/",
            "https://newassets.hcaptcha.com/x",
            "http://claude.ai/",
            "blob:https://claude.ai/123",
        ] {
            assert!(!s(no), "{no}");
        }
    }

    #[test]
    fn web_pages_and_their_labels() {
        let s = |u: &str| is_web_page(&u.parse::<Url>().unwrap());
        for yes in ["https://example.com/", "https://example.com:8443/x", "http://localhost:5173/", "http://127.0.0.1:3000/", "http://[::1]:3000/", "http://app.localhost:3000/"] {
            assert!(s(yes), "{yes}");
        }
        for no in [
            "http://example.com/", "http://localhost.example.com/", "http://192.168.1.2/", "https://user:pw@example.com/",
            "http://user@localhost/", "file:///etc/passwd", "javascript:alert(1)", "tauri://localhost/", "ftp://localhost/",
        ] {
            assert!(!s(no), "{no}");
        }
        let w = label_for("web:project:local|/w/x", "t1");
        assert!(w.starts_with(WEB_LABEL) && is_remote_label(&w), "{w}");
        assert!(!label_for("local:/u/.claude", "t1").starts_with(WEB_LABEL));
        assert_ne!(store_id("web:project:local|/w/x"), store_id("web:project:local|/w/y"));
    }

    #[test]
    fn a_listening_port_is_seen() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        assert!(port_open(port));
        drop(l);
        assert!(!port_open(port));
        if let Ok(l) = std::net::TcpListener::bind("[::1]:0") {
            assert!(port_open(l.local_addr().unwrap().port()), "vite listens on ::1 only");
        }
    }

    #[test]
    fn store_ids_are_stable_and_distinct() {
        let a = store_id("local:/u/.claude");
        assert_eq!(a, store_id("local:/u/.claude"));
        assert_ne!(a, store_id("local:/u/.claude-work"));
        // Pinned: a change would sign every account out.
        assert_eq!(hex(&store_id("local:/u/.claude")), "4fb2443d1d757974a1555e4c913fee6d");
        let l = label_for("local:/u/.claude", "t1");
        assert!(is_remote_label(&l) && l.len() == LABEL_PREFIX.len() + 25, "{l}");
        assert!(!l.contains("claude"));
        assert_ne!(l, label_for("local:/u/.claude", "t2"));
        assert!(!is_remote_label(MAIN));
    }
}
