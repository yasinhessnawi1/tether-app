//! Markdown/HTML to PDF through a headless Chromium-family browser already on this Mac.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::os::{self, Text};
use crate::util;

static COUNTER: AtomicU64 = AtomicU64::new(0);

#[cfg(windows)]
const BROWSERS: [&str; 5] = [
    "C:/Program Files/Google/Chrome/Application/chrome.exe",
    "C:/Program Files (x86)/Google/Chrome/Application/chrome.exe",
    "/AppData/Local/Google/Chrome/Application/chrome.exe",
    // Every Windows has it.
    "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe",
    "C:/Program Files/Microsoft/Edge/Application/msedge.exe",
];

#[cfg(not(windows))]
const BROWSERS: [&str; 4] = [
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    "/Applications/Chromium.app/Contents/MacOS/Chromium",
    "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
    "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
];

/// `TETHER_BROWSER` names the browser binary to use (tests point it at a stand-in).
fn find_browser() -> Option<String> {
    if let Ok(b) = std::env::var("TETHER_BROWSER") {
        if !b.trim().is_empty() {
            return Some(util::expand_tilde(b.trim()));
        }
    }
    let home = util::home();
    for prefix in ["", home.as_str()] {
        for b in BROWSERS {
            let candidate = format!("{prefix}{b}");
            if Path::new(&candidate).is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn file_url(path: &Path) -> String {
    let path = path.text();
    // A drive comes after the third slash.
    let drive = !path.starts_with('/') && os::is_absolute(&path);
    let mut url = String::from(if drive { "file:///" } else { "file://" });
    for (i, b) in path.bytes().enumerate() {
        match b {
            b':' if drive && i == 1 => url.push(':'),
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => {
                url.push(b as char)
            }
            other => url.push_str(&format!("%{other:02X}")),
        }
    }
    url
}

/// A whole PDF: the header at the start and the end-of-file mark in the tail.
/// A browser killed while printing leaves the header without the mark.
fn is_complete_pdf(path: &Path) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let check = || -> std::io::Result<bool> {
        let mut f = std::fs::File::open(path)?;
        let mut head = [0u8; 4];
        f.read_exact(&mut head)?;
        let len = f.metadata()?.len();
        f.seek(SeekFrom::Start(len.saturating_sub(1024)))?;
        let mut tail = Vec::new();
        f.read_to_end(&mut tail)?;
        Ok(&head == b"%PDF" && tail.windows(5).any(|w| w == b"%%EOF"))
    };
    check().unwrap_or(false)
}

const EXPORT_TIMEOUT: Duration = Duration::from_secs(90);

pub fn export_pdf_impl(html: &str, out_path: &str) -> Result<String, String> {
    if out_path.trim().is_empty() {
        return Err("no output path".to_string());
    }
    let browser = find_browser().ok_or_else(|| "NO_BROWSER".to_string())?;
    export_pdf_with(&browser, html, out_path, EXPORT_TIMEOUT)
}

/// Prints `html` to `out_path` with `browser`. The browser writes to a temp file
/// beside the target, which replaces the target only when it is a whole PDF, so
/// a failed export leaves an existing file as it was.
pub fn export_pdf_with(
    browser: &str,
    html: &str,
    out_path: &str,
    timeout: Duration,
) -> Result<String, String> {
    let out = util::expand_tilde(out_path);
    if out.trim().is_empty() {
        return Err("no output path".to_string());
    }

    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let pid = std::process::id();
    let tmp = std::env::temp_dir();
    let html_path: PathBuf = tmp.join(format!("tether-pdf-{pid}-{n}.html"));
    let profile_dir: PathBuf = tmp.join(format!("tether-pdf-{pid}-{n}-profile"));
    // Same folder as the target, so the rename stays on one volume.
    let tmp_out = PathBuf::from(format!("{out}.tether-{pid}-{n}.tmp"));

    let cleanup = || {
        let _ = std::fs::remove_file(&html_path);
        let _ = std::fs::remove_dir_all(&profile_dir);
        let _ = std::fs::remove_file(&tmp_out);
    };

    std::fs::write(&html_path, html.as_bytes())
        .map_err(|e| format!("{}: {e}", html_path.display()))?;
    if let Err(e) = std::fs::create_dir_all(&profile_dir) {
        cleanup();
        return Err(format!("{}: {e}", profile_dir.display()));
    }
    if let Some(parent) = Path::new(&out).parent() {
        if !parent.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(parent);
        }
    }

    let spawned = Command::new(browser)
        .arg("--headless=new")
        .arg("--disable-gpu")
        .arg("--no-first-run")
        .arg("--no-default-browser-check")
        .arg(format!("--user-data-dir={}", profile_dir.display()))
        .arg("--no-pdf-header-footer")
        .arg("--virtual-time-budget=10000")
        .arg(format!("--print-to-pdf={}", tmp_out.display()))
        .arg(file_url(&html_path))
        .env_clear()
        .envs(util::base_env())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let mut child = match spawned {
        Ok(c) => c,
        Err(e) => {
            cleanup();
            return Err(format!("could not start the browser: {e}"));
        }
    };

    let deadline = Instant::now() + timeout;
    let mut timed_out = false;
    let mut exit_ok = false;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                exit_ok = status.success();
                break;
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    timed_out = true;
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
        }
    }

    // The exit status is not part of the rule: nobody has checked that a headless
    // browser always exits 0 after printing.
    let result = if timed_out {
        Err(format!(
            "PDF export timed out after {} s",
            timeout.as_secs()
        ))
    } else if is_complete_pdf(&tmp_out) {
        std::fs::rename(&tmp_out, &out)
            .map(|_| out.clone())
            .map_err(|e| format!("{out}: {e}"))
    } else if !exit_ok {
        Err("the browser failed to print the PDF".to_string())
    } else if tmp_out.exists() {
        Err("the browser wrote an incomplete PDF".to_string())
    } else {
        Err("the browser did not produce a PDF".to_string())
    };
    cleanup();
    result
}

#[tauri::command]
pub async fn export_pdf(html: String, out_path: String) -> Result<String, String> {
    // Up to 90 s of polling: not on an async worker.
    tauri::async_runtime::spawn_blocking(move || export_pdf_impl(&html, &out_path))
        .await
        .map_err(|e| format!("background task failed: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    const OLD: &[u8] = b"%PDF-1.4\nthe old document\n%%EOF\n";

    struct Fixture {
        dir: PathBuf,
        out: PathBuf,
    }

    impl Fixture {
        fn new(name: &str) -> Fixture {
            let dir =
                std::env::temp_dir().join(format!("tether-pdftest-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let out = dir.join("report.pdf");
            std::fs::write(&out, OLD).unwrap();
            Fixture { dir, out }
        }

        /// A stand-in browser: `body` runs with `$out` set to the --print-to-pdf path.
        fn browser(&self, body: &str) -> String {
            let path = self.dir.join("browser.sh");
            let script = format!(
                "#!/bin/sh\nfor a in \"$@\"; do case $a in --print-to-pdf=*) out=${{a#--print-to-pdf=}};; esac; done\n{body}\n"
            );
            std::fs::write(&path, script).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path.text()
        }

        fn export(&self, browser: &str, timeout_ms: u64) -> Result<String, String> {
            export_pdf_with(
                browser,
                "<p>x</p>",
                &self.out.text(),
                Duration::from_millis(timeout_ms),
            )
        }

        /// The names in the folder besides the browser script.
        fn files(&self) -> Vec<String> {
            let mut names: Vec<String> = std::fs::read_dir(&self.dir)
                .unwrap()
                .flatten()
                .map(|e| e.file_name().text())
                .filter(|n| n != "browser.sh")
                .collect();
            names.sort();
            names
        }

        fn assert_old_kept(&self) {
            assert_eq!(
                std::fs::read(&self.out).unwrap(),
                OLD,
                "the old PDF must survive"
            );
            assert_eq!(self.files(), vec!["report.pdf"], "no temp file may be left");
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn a_whole_pdf_replaces_the_old_file() {
        let fx = Fixture::new("ok");
        let b = fx.browser("printf '%%PDF-1.4\\nnew\\n%%%%EOF\\n' > \"$out\"");
        let got = fx.export(&b, 10_000).unwrap();
        assert_eq!(got, fx.out.text());
        assert_eq!(std::fs::read(&fx.out).unwrap(), b"%PDF-1.4\nnew\n%%EOF\n");
        assert_eq!(fx.files(), vec!["report.pdf"]);
    }

    #[test]
    fn a_nonzero_exit_after_a_whole_pdf_is_accepted() {
        let fx = Fixture::new("exit1-ok");
        let b = fx.browser("printf '%%PDF-1.4\\nnew\\n%%%%EOF\\n' > \"$out\"; exit 1");
        fx.export(&b, 10_000).unwrap();
        assert_eq!(std::fs::read(&fx.out).unwrap(), b"%PDF-1.4\nnew\n%%EOF\n");
    }

    #[test]
    fn a_failing_browser_keeps_the_old_file() {
        let fx = Fixture::new("fail");
        let b = fx.browser("exit 1");
        assert_eq!(
            fx.export(&b, 10_000).unwrap_err(),
            "the browser failed to print the PDF"
        );
        fx.assert_old_kept();
    }

    #[test]
    fn a_browser_that_writes_nothing_keeps_the_old_file() {
        let fx = Fixture::new("nothing");
        let b = fx.browser("exit 0");
        assert_eq!(
            fx.export(&b, 10_000).unwrap_err(),
            "the browser did not produce a PDF"
        );
        fx.assert_old_kept();
    }

    #[test]
    fn half_a_pdf_keeps_the_old_file() {
        let fx = Fixture::new("half");
        let b = fx.browser("printf '%%PDF-1.4\\nhalf a docu' > \"$out\"");
        assert_eq!(
            fx.export(&b, 10_000).unwrap_err(),
            "the browser wrote an incomplete PDF"
        );
        fx.assert_old_kept();
    }

    #[test]
    fn a_browser_past_the_deadline_keeps_the_old_file() {
        let fx = Fixture::new("slow");
        // `exec`, so that the kill reaches the sleeping process itself.
        let b = fx.browser("printf '%%PDF-1.4\\nhalf' > \"$out\"; exec sleep 30");
        let t = Instant::now();
        let err = fx.export(&b, 300).unwrap_err();
        assert!(err.starts_with("PDF export timed out"), "{err}");
        assert!(t.elapsed() < Duration::from_secs(5));
        fx.assert_old_kept();
    }

    #[test]
    fn a_missing_browser_is_an_error_and_keeps_the_old_file() {
        let fx = Fixture::new("missing");
        let err = fx.export("/nonexistent/browser", 1_000).unwrap_err();
        assert!(err.starts_with("could not start the browser"), "{err}");
        fx.assert_old_kept();
    }

    /// Opt-in: starts the real browser. `cargo test -- --ignored real_browser`.
    #[test]
    #[ignore]
    fn real_browser_prints_a_pdf_over_an_existing_file() {
        let Some(browser) = find_browser() else {
            println!("skipped: no Chromium-family browser on this Mac");
            return;
        };
        let fx = Fixture::new("real");
        let html = "<!doctype html><meta charset=\"utf-8\"><h1>Tether</h1><p>æøå</p>";
        let started = Instant::now();
        let got =
            export_pdf_with(&browser, html, &fx.out.text(), EXPORT_TIMEOUT).unwrap();
        println!("printed in {:?}", started.elapsed());
        assert!(is_complete_pdf(Path::new(&got)));
        assert_ne!(std::fs::read(&fx.out).unwrap(), OLD);
        assert_eq!(fx.files(), vec!["report.pdf"]);
    }

    #[test]
    fn file_url_escapes_what_a_url_cannot_hold() {
        assert_eq!(
            file_url(Path::new("/tmp/a b#c?.html")),
            "file:///tmp/a%20b%23c%3F.html"
        );
    }
}
