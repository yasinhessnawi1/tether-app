//! A document to PDF: on a Mac with the system's own web view, elsewhere (and where that fails)
//! through a headless Chromium-family browser that is already there. Neither needs the network:
//! the page puts everything into the document, and the document's own policy fetches nothing.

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

/// A new name in the folder of the target, so that the rename stays on one volume.
fn beside(out: &str, ext: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    PathBuf::from(format!("{out}.tether-{}-{n}.{ext}", std::process::id()))
}

fn put_in_place(tmp: &Path, out: &str) -> Result<String, String> {
    std::fs::rename(tmp, out).map(|_| out.to_string()).map_err(|e| format!("{out}: {e}"))
}

/// The document without its rule for the page (`printDocument` in the page gives it a style element
/// of its own). The Mac's print settings carry size and margins; both together would count twice.
#[cfg(any(target_os = "macos", test))]
fn without_page_rule(html: &str) -> String {
    let Some(from) = html.find("<style id=\"page\">") else { return html.to_string() };
    // Only in the head: later it would be text of the document.
    if html.find("</head>").is_some_and(|h| h < from) {
        return html.to_string();
    }
    match html[from..].find("</style>") {
        Some(len) => format!("{}{}", &html[..from], &html[from + len + "</style>".len()..]),
        None => html.to_string(),
    }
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

    let (pid, n) = (std::process::id(), COUNTER.fetch_add(1, Ordering::SeqCst));
    let tmp = std::env::temp_dir();
    let html_path: PathBuf = tmp.join(format!("tether-pdf-{pid}-{n}.html"));
    let profile_dir: PathBuf = tmp.join(format!("tether-pdf-{pid}-{n}-profile"));
    let tmp_out = beside(&out, "tmp");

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
        put_in_place(&tmp_out, &out)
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

#[cfg(feature = "gui")]
#[tauri::command]
pub async fn export_pdf(app: tauri::AppHandle, html: String, out_path: String) -> Result<String, String> {
    // Up to 90 s of waiting: not on an async worker.
    tauri::async_runtime::spawn_blocking(move || {
        #[cfg(target_os = "macos")]
        if std::env::var("TETHER_BROWSER").map_or(true, |b| b.trim().is_empty()) {
            match native::export(&app, &html, &out_path) {
                Ok(out) => return Ok(out),
                Err(e) => eprintln!("pdf: not with the web view ({e}); trying a browser"),
            }
        }
        let _ = &app;
        export_pdf_impl(&html, &out_path)
    })
    .await
    .map_err(|e| format!("background task failed: {e}"))?
}

/// Printing with WebKit itself: a web view of its own in a window that is never shown. It has no
/// bridge to Tether, no scripts, no address and no storage.
#[cfg(all(target_os = "macos", feature = "gui"))]
pub mod native {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::panic::AssertUnwindSafe;
    use std::path::Path;
    use std::sync::atomic::Ordering;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use objc2::rc::{autoreleasepool, Allocated, Retained};
    use objc2::runtime::{AnyObject, Sel};
    use objc2::{class, msg_send, sel, Encode, Encoding};
    use tauri::AppHandle;

    use crate::os::Text;
    use crate::util;

    /// One turn of the main thread.
    const STEP: Duration = Duration::from_secs(10);
    const LOAD: Duration = Duration::from_secs(20);
    const PRINT: Duration = Duration::from_secs(60);
    /// Fonts inside the document are read after the page counts as loaded.
    const SETTLE: Duration = Duration::from_millis(300);

    /// A4 and its margins (18 and 16 mm) in points.
    const PAPER: Size = Size { w: 595.28, h: 841.89 };
    const UPRIGHT: f64 = 51.0;
    const SIDE: f64 = 45.4;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Size {
        w: f64,
        h: f64,
    }
    // SAFETY: the same two numbers in the same order as CGSize.
    unsafe impl Encode for Size {
        const ENCODING: Encoding = Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]);
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Rect {
        x: f64,
        y: f64,
        size: Size,
    }
    // SAFETY: the same four numbers in the same order as CGRect.
    unsafe impl Encode for Rect {
        const ENCODING: Encoding = Encoding::Struct("CGRect", &[Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]), Size::ENCODING]);
    }
    const PAGE: Rect = Rect { x: 0.0, y: 0.0, size: PAPER };

    #[link(name = "WebKit", kind = "framework")]
    extern "C" {}
    #[link(name = "PDFKit", kind = "framework")]
    extern "C" {}
    #[link(name = "AppKit", kind = "framework")]
    extern "C" {
        static NSPrintSaveJob: *const AnyObject;
        static NSPrintJobSavingURL: *const AnyObject;
    }

    struct Job {
        view: Retained<AnyObject>,
        window: Retained<AnyObject>,
        print: Option<Retained<AnyObject>>,
    }

    thread_local! {
        /// On the main thread, by the number of the job.
        static JOBS: RefCell<HashMap<u64, Job>> = RefCell::new(HashMap::new());
    }

    /// Runs `f` on the main thread and waits. An exception of AppKit would end Tether.
    fn on_main<T: Send + 'static>(app: &AppHandle, f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
        let (tx, rx) = mpsc::channel();
        app.run_on_main_thread(move || {
            let r = objc2::exception::catch(AssertUnwindSafe(f));
            let _ = tx.send(r.unwrap_or_else(|e| Err(e.map_or("an exception".into(), |e| e.to_string()))));
        })
        .map_err(|e| e.to_string())?;
        rx.recv_timeout(STEP).map_err(|_| "the window does not answer".to_string())?
    }

    fn with_job<T>(id: u64, f: impl FnOnce(&mut Job) -> T) -> Result<T, String> {
        JOBS.with_borrow_mut(|j| j.get_mut(&id).map(f)).ok_or_else(|| "the job is gone".to_string())
    }

    fn string(text: &str) -> Result<Retained<AnyObject>, String> {
        const UTF8: usize = 4;
        // SAFETY: the bytes are valid for their length, and the string copies them.
        let s: Option<Retained<AnyObject>> = unsafe {
            let new: Allocated<AnyObject> = msg_send![class!(NSString), alloc];
            msg_send![new, initWithBytes: text.as_ptr().cast::<std::ffi::c_void>(), length: text.len(), encoding: UTF8]
        };
        s.ok_or_else(|| "no string".to_string())
    }

    fn file_url(path: &Path) -> Result<Retained<AnyObject>, String> {
        let path = string(&path.text())?;
        // SAFETY: a class method that takes an NSString.
        let url: Option<Retained<AnyObject>> = unsafe { msg_send![class!(NSURL), fileURLWithPath: &*path] };
        url.ok_or_else(|| "no address for the file".to_string())
    }

    /// Loads the document. On the main thread, as `print_job` and all that touches a `Job`.
    fn load(id: u64, html: &str) -> Result<(), String> {
        // SAFETY: public methods of WebKit and AppKit with their documented signatures, on the main thread.
        unsafe {
            let config: Retained<AnyObject> = msg_send![class!(WKWebViewConfiguration), new];
            let store: Retained<AnyObject> = msg_send![class!(WKWebsiteDataStore), nonPersistentDataStore];
            let _: () = msg_send![&*config, setWebsiteDataStore: &*store];
            let page: Retained<AnyObject> = msg_send![class!(WKWebpagePreferences), new];
            let _: () = msg_send![&*page, setAllowsContentJavaScript: false];
            let _: () = msg_send![&*config, setDefaultWebpagePreferences: &*page];
            let prefs: Retained<AnyObject> = msg_send![&*config, preferences];
            // Since macOS 13.3. The style sheet asks for its colours as well.
            let has: bool = msg_send![&*prefs, respondsToSelector: sel!(setShouldPrintBackgrounds:)];
            if has {
                let _: () = msg_send![&*prefs, setShouldPrintBackgrounds: true];
            }
            let new: Allocated<AnyObject> = msg_send![class!(WKWebView), alloc];
            let view: Retained<AnyObject> = msg_send![new, initWithFrame: PAGE, configuration: &*config];

            // Borderless, buffered, and never ordered in.
            let new: Allocated<AnyObject> = msg_send![class!(NSWindow), alloc];
            let window: Retained<AnyObject> = msg_send![new, initWithContentRect: PAGE, styleMask: 0usize, backing: 2usize, defer: true];
            let _: () = msg_send![&*window, setReleasedWhenClosed: false];
            let _: () = msg_send![&*window, setContentView: &*view];

            let html = string(html)?;
            let nowhere: *mut AnyObject = std::ptr::null_mut();
            let _: Option<Retained<AnyObject>> = msg_send![&*view, loadHTMLString: &*html, baseURL: nowhere];
            JOBS.with_borrow_mut(|j| j.insert(id, Job { view, window, print: None }));
        }
        Ok(())
    }

    fn loaded(id: u64) -> Result<bool, String> {
        with_job(id, |job| {
            // SAFETY: plain getters of WKWebView.
            let (busy, done): (bool, f64) = unsafe { (msg_send![&*job.view, isLoading], msg_send![&*job.view, estimatedProgress]) };
            !busy && done >= 1.0
        })
    }

    fn print_job(id: u64, to: &Path) -> Result<(), String> {
        let url = file_url(to)?;
        with_job(id, |job| {
            // SAFETY: as in `load`; the two statics are constants of AppKit. Without a delegate the
            // selector may be null. `job` keeps the operation alive while it runs.
            unsafe {
                let info: Retained<AnyObject> = msg_send![class!(NSPrintInfo), new];
                let _: () = msg_send![&*info, setPaperSize: PAPER];
                let _: () = msg_send![&*info, setTopMargin: UPRIGHT];
                let _: () = msg_send![&*info, setBottomMargin: UPRIGHT];
                let _: () = msg_send![&*info, setLeftMargin: SIDE];
                let _: () = msg_send![&*info, setRightMargin: SIDE];
                const AUTOMATIC: usize = 0;
                let _: () = msg_send![&*info, setHorizontalPagination: AUTOMATIC];
                let _: () = msg_send![&*info, setVerticalPagination: AUTOMATIC];
                let _: () = msg_send![&*info, setHorizontallyCentered: false];
                let _: () = msg_send![&*info, setVerticallyCentered: false];
                let _: () = msg_send![&*info, setJobDisposition: NSPrintSaveJob];
                let settings: Retained<AnyObject> = msg_send![&*info, dictionary];
                let _: () = msg_send![&*settings, setObject: &*url, forKey: NSPrintJobSavingURL];

                let op: Retained<AnyObject> = msg_send![&*job.view, printOperationWithPrintInfo: &*info];
                let _: () = msg_send![&*op, setShowsPrintPanel: false];
                let _: () = msg_send![&*op, setShowsProgressPanel: false];
                // Without a size of its own the view prints blank pages.
                let sheet: Option<Retained<AnyObject>> = msg_send![&*op, view];
                if let Some(sheet) = sheet {
                    let _: () = msg_send![&*sheet, setFrame: PAGE];
                }
                // `runOperation` would hold the main thread, which WebKit needs to draw the pages.
                let nobody: *mut AnyObject = std::ptr::null_mut();
                let nothing: *mut std::ffi::c_void = std::ptr::null_mut();
                let _: () = msg_send![
                    &*op,
                    runOperationModalForWindow: &*job.window,
                    delegate: nobody,
                    didRunSelector: None::<Sel>,
                    contextInfo: nothing
                ];
                job.print = Some(op);
            }
        })
    }

    fn until(within: Duration, every: Duration, what: &str, mut done: impl FnMut() -> Result<bool, String>) -> Result<(), String> {
        let end = Instant::now() + within;
        while !done()? {
            if Instant::now() >= end {
                return Err(format!("{what} took more than {} s", within.as_secs()));
            }
            std::thread::sleep(every);
        }
        Ok(())
    }

    /// The pages of a PDF, and their text.
    pub fn look(pdf: &Path) -> Result<(usize, String), String> {
        let read = || {
            autoreleasepool(|pool| {
                let url = file_url(pdf)?;
                // SAFETY: PDFKit's documented signatures; the string is copied before the pool ends.
                unsafe {
                    let new: Allocated<AnyObject> = msg_send![class!(PDFDocument), alloc];
                    let doc: Option<Retained<AnyObject>> = msg_send![new, initWithURL: &*url];
                    let doc = doc.ok_or("not a PDF")?;
                    let pages: usize = msg_send![&*doc, pageCount];
                    let mut text = String::new();
                    for i in 0..pages {
                        let page: Option<Retained<AnyObject>> = msg_send![&*doc, pageAtIndex: i];
                        let Some(page) = page else { continue };
                        let words: Option<Retained<AnyObject>> = msg_send![&*page, string];
                        let Some(words) = words else { continue };
                        let c: *const std::ffi::c_char = msg_send![&*words, UTF8String];
                        if !c.is_null() {
                            text.push_str(&std::ffi::CStr::from_ptr(c).to_string_lossy());
                            text.push('\n');
                        }
                    }
                    let _ = pool;
                    Ok((pages, text))
                }
            })
        };
        objc2::exception::catch(AssertUnwindSafe(read)).unwrap_or_else(|_| Err("the PDF cannot be read".to_string()))
    }

    /// Prints `html` to the file `to`. Not from the main thread, which has to do the work.
    fn print(app: &AppHandle, html: &str, to: &Path) -> Result<(), String> {
        let id = super::COUNTER.fetch_add(1, Ordering::SeqCst);
        let text = super::without_page_rule(html);
        on_main(app, move || load(id, &text))?;
        let end = |app: &AppHandle| {
            let _ = on_main(app, move || {
                JOBS.with_borrow_mut(|j| j.remove(&id));
                Ok(())
            });
        };
        let ready = until(LOAD, Duration::from_millis(50), "loading", || on_main(app, move || loaded(id)));
        std::thread::sleep(SETTLE);
        let file = to.to_path_buf();
        if let Err(e) = ready.and_then(|_| on_main(app, move || print_job(id, &file))) {
            end(app);
            return Err(e);
        }
        let mut before = 0;
        // After a timeout the job stays: taking the window from under a print that still runs is worse.
        until(PRINT, Duration::from_millis(150), "printing", || {
            let size = std::fs::metadata(to).map_or(0, |m| m.len());
            let same = size > 0 && size == before;
            before = size;
            Ok(same && super::is_complete_pdf(to))
        })?;
        end(app);
        // Blank pages are what goes wrong here, and nothing reports them.
        let (pages, text) = look(to)?;
        if pages == 0 || text.trim().is_empty() {
            return Err("the pages came out empty".into());
        }
        Ok(())
    }

    /// Prints `html` to `out_path`, which is replaced only by a whole PDF.
    pub fn export(app: &AppHandle, html: &str, out_path: &str) -> Result<String, String> {
        let out = util::expand_tilde(out_path);
        if out.trim().is_empty() {
            return Err("no output path".to_string());
        }
        if let Some(parent) = Path::new(&out).parent().filter(|p| !p.as_os_str().is_empty()) {
            let _ = std::fs::create_dir_all(parent);
        }
        let tmp = super::beside(&out, "pdf");
        // Printing says nothing about a folder it may not write to; it would only never be done.
        std::fs::write(&tmp, b"").map_err(|e| format!("{out}: {e}"))?;
        let done = print(app, html, &tmp).and_then(|_| super::put_in_place(&tmp, &out));
        let _ = std::fs::remove_file(&tmp);
        done
    }
}

#[cfg(all(test, unix))]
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
    fn the_page_rule_is_taken_out_of_the_head_only() {
        let doc = "<head><style id=\"page\">@page { size: A4 }</style><style>p{}</style></head><body>x</body>";
        assert_eq!(without_page_rule(doc), "<head><style>p{}</style></head><body>x</body>");
        for same in [
            "<head></head><body><style id=\"page\">@page{}</style></body>",
            "<p>no head</p>",
            "<head><style id=\"page\">not closed",
            "",
        ] {
            assert_eq!(without_page_rule(same), same);
        }
    }

    #[test]
    fn names_beside_the_target_are_never_the_same() {
        let (a, b) = (beside("/x/report.pdf", "tmp"), beside("/x/report.pdf", "tmp"));
        assert_ne!(a, b);
        assert_eq!(a.parent(), Some(Path::new("/x")));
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
