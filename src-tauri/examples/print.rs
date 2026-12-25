//! Trial: does the Mac's own web view print a document? Not part of the app, and nothing is shown.
//! Writes the PDF to the file named first, for a person to look at, and says whether it is whole.

#[cfg(target_os = "macos")]
fn main() {
    let out = std::env::args().nth(1).expect("a file to write");
    let mut ctx = tauri::generate_context!();
    ctx.config_mut().app.windows.clear();
    ctx.config_mut().identifier = "dev.tether.print-trial".into();
    tauri::Builder::default()
        .setup(move |app| {
            app.set_activation_policy(tauri::ActivationPolicy::Prohibited);
            let app = app.handle().clone();
            std::thread::spawn(move || {
                let code = match trial(&app, &out) {
                    Ok(said) => {
                        println!("{said}");
                        0
                    }
                    Err(e) => {
                        println!("no PDF: {e}");
                        1
                    }
                };
                app.exit(code);
            });
            Ok(())
        })
        .run(ctx)
        .unwrap();
}

#[cfg(target_os = "macos")]
fn trial(app: &tauri::AppHandle, out: &str) -> Result<String, String> {
    use tether_lib::pdf::native;

    let rows: String = (1..=60).map(|i| format!("<tr><td>{i}</td><td>row number {i}</td><td>æøå</td></tr>")).collect();
    // A red square of 8 by 8, and one that must not be fetched.
    let red = "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='80' height='80'%3E%3Crect width='80' height='80' fill='red'/%3E%3C/svg%3E";
    let html = format!(
        "<!doctype html><html><head>\
         <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; img-src data:; style-src 'unsafe-inline'; font-src data:\">\
         <meta charset=\"utf-8\"><title>Trial</title>\
         <style id=\"page\">@page {{ size: A4; margin: 18mm 16mm; }}</style>\
         <style>html {{ -webkit-print-color-adjust: exact; print-color-adjust: exact }} body {{ margin: 0; font: 11pt/1.5 sans-serif }}\
         pre {{ background: #dde6f0; padding: 9pt }} td {{ border: 1px solid #888; padding: 4pt 8pt }} thead {{ display: table-header-group }}</style>\
         </head><body><h1>First heading</h1><p>A <a href=\"https://example.com/\">link</a>.</p>\
         <pre>let code = \"on a blue ground\";</pre><img src=\"{red}\" alt=\"\"><img src=\"http://example.invalid/x.png\" alt=\"\">\
         <h2>A table over the page</h2><table><thead><tr><td>No</td><td>What</td><td>Letters</td></tr></thead><tbody>{rows}</tbody></table>\
         <p>the very last line</p></body></html>"
    );
    native::export(app, &html, out)?;
    let (pages, text) = native::look(std::path::Path::new(out))?;
    for want in ["First heading", "on a blue ground", "row number 60", "the very last line"] {
        if !text.contains(want) {
            return Err(format!("{pages} pages, but \"{want}\" is not in them"));
        }
    }
    if pages < 2 {
        return Err("everything is on one page".into());
    }
    Ok(format!("{pages} pages, and the text is whole"))
}

#[cfg(not(target_os = "macos"))]
fn main() {
    println!("only on a Mac");
}
