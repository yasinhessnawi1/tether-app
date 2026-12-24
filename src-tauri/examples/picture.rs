//! Trial: does the window give a picture of itself? Not part of the app. The window is never shown.
//! Writes what came to the file named first.
use base64::Engine;
use tauri::{webview::PageLoadEvent, WebviewUrl, WebviewWindowBuilder};

#[tauri::command]
async fn frontend_log(app: tauri::AppHandle, message: String) {
    let to = std::env::args().nth(1).expect("a file to write");
    match message.strip_prefix("png:").and_then(|p| base64::engine::general_purpose::STANDARD.decode(p).ok()) {
        Some(png) => {
            println!("{} bytes", png.len());
            std::fs::write(to, png).unwrap();
            app.exit(0);
        }
        None => {
            println!("{message}");
            if message.starts_with("no picture") {
                app.exit(1);
            }
        }
    }
}

fn main() {
    let mut ctx = tauri::generate_context!();
    ctx.config_mut().app.windows.clear();
    ctx.config_mut().identifier = "dev.tether.picture-trial".into();
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![frontend_log, tether_lib::picture::drive_picture])
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Prohibited);
            WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                .visible(false)
                .inner_size(900.0, 600.0)
                .on_page_load(|w, p| {
                    if p.event() == PageLoadEvent::Finished {
                        let _ = w.eval(
                            "setTimeout(async () => { const call = window.__TAURI_INTERNALS__.invoke;
                               document.body.innerHTML = '<h1 style=\"color:#c33;font:60px sans-serif\">A picture of itself</h1>';
                               await new Promise((r) => setTimeout(r, 300));
                               const m = await call('drive_picture').then((p) => 'png:' + p, (e) => 'no picture: ' + e);
                               call('frontend_log', { level: 'info', message: m }); }, 1500)",
                        );
                    }
                })
                .build()?;
            let app = app.handle().clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(25));
                println!("nothing came");
                app.exit(2);
            });
            Ok(())
        })
        .run(ctx)
        .unwrap();
}
