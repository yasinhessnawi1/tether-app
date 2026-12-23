//! Trial: do Teams, Outlook, Gmail and Drive work, signed in, in the web view Tether uses? Not part of the app.
//! One window that keeps nothing: closing it ends the sign-in. Of what the pages show it writes
//! down only which site is open and the number in front of the title.
use tauri::menu::{Menu, MenuItem, Submenu};
use tauri::webview::{NewWindowResponse, PageLoadEvent};
use tauri::{Manager, Url, WebviewUrl, WebviewWindowBuilder};

const OUTLOOK: &str = "https://outlook.office.com/mail/";
const TEAMS: &str = "https://teams.microsoft.com/v2/";
const GMAIL: &str = "https://mail.google.com/mail/";
const DRIVE: &str = "https://drive.google.com/drive/my-drive";

/// Safari as it is installed here: the same engine, which leaves its version out for apps.
fn user_agent() -> String {
    let out = std::process::Command::new("/usr/bin/defaults")
        .args(["read", "/Applications/Safari.app/Contents/Info", "CFBundleShortVersionString"])
        .output();
    let v = out.ok().and_then(|o| String::from_utf8(o.stdout).ok()).unwrap_or_default();
    format!("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/{} Safari/605.1.15", v.trim())
}

fn count(title: &str) -> Option<u32> {
    title.trim().strip_prefix('(')?.split(')').next()?.trim_end_matches('+').parse().ok()
}

fn main() {
    let unseen = std::env::args().any(|a| a == "unseen");
    let mut ctx = tauri::generate_context!();
    ctx.config_mut().app.windows.clear();
    ctx.config_mut().identifier = "dev.tether.office-trial".into();
    tauri::Builder::default()
        .menu(|app| {
            let menu = Menu::default(app)?;
            let outlook = MenuItem::with_id(app, "outlook", "Outlook", true, Some("CmdOrCtrl+1"))?;
            let teams = MenuItem::with_id(app, "teams", "Teams", true, Some("CmdOrCtrl+2"))?;
            let gmail = MenuItem::with_id(app, "gmail", "Gmail", true, Some("CmdOrCtrl+3"))?;
            let drive = MenuItem::with_id(app, "drive", "Google Drive", true, Some("CmdOrCtrl+4"))?;
            menu.append(&Submenu::with_items(app, "Go", true, &[&outlook, &teams, &gmail, &drive])?)?;
            Ok(menu)
        })
        .on_menu_event(|app, e| {
            let to = match e.id().as_ref() { "outlook" => OUTLOOK, "teams" => TEAMS, "gmail" => GMAIL, "drive" => DRIVE, _ => return };
            if let Some(w) = app.get_webview_window("office") {
                let _ = w.navigate(to.parse().unwrap());
            }
        })
        .setup(move |app| {
            let start: Url = OUTLOOK.parse().unwrap();
            let w = WebviewWindowBuilder::new(app, "office", WebviewUrl::External(start))
                .title("Tether trial: Outlook, Teams, Gmail, Drive")
                .visible(!unseen)
                .incognito(true)
                .user_agent(&user_agent())
                .inner_size(1280.0, 860.0)
                .on_new_window(|url, _| {
                    println!("popup {}", url.host_str().unwrap_or(url.scheme()));
                    NewWindowResponse::Allow
                })
                .on_page_load(|_, p| {
                    if p.event() == PageLoadEvent::Finished {
                        println!("at {}", p.url().host_str().unwrap_or(""));
                    }
                })
                .on_document_title_changed(|_, t| println!("unread in title: {:?}", count(&t)))
                .build()?;
            if unseen {
                let h = app.handle().clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(12));
                    for to in [TEAMS, GMAIL, DRIVE] {
                        let _ = w.navigate(to.parse().unwrap());
                        std::thread::sleep(std::time::Duration::from_secs(8));
                    }
                    h.exit(0);
                });
            }
            Ok(())
        })
        .run(ctx)
        .unwrap();
}
