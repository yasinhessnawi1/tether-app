//! HTML pages that a frame of the window shows on Windows, each at an address of its own. WebView2 passes on
//! nothing of what a page without an address (`srcdoc`) asks for in its first moment, so its pictures, styles and
//! scripts would be missing. A Mac and Linux have no such fault and use no such address.
//!
//! Tauri takes every address of this app for the app itself. So the answer says that the page has no origin,
//! as the frame does, and which frames it may have, as index.html says it for a page without an address.

use std::collections::HashMap;
use std::sync::Mutex;
use tauri::http::{HeaderValue, Response, StatusCode};

const POLICY: &str = "sandbox allow-scripts allow-popups allow-forms allow-modals; frame-src about: asset: http://pdf.localhost";

#[derive(Default)]
pub struct Pages(Mutex<HashMap<String, String>>);

impl Pages {
    fn put(&self, id: String, text: Option<String>) {
        let mut pages = self.0.lock().unwrap_or_else(|e| e.into_inner());
        match text {
            Some(text) => pages.insert(id, text),
            None => pages.remove(&id),
        };
    }

    /// `ours`: the window of the app asks.
    pub fn answer(&self, ours: bool, path: &str) -> Response<Vec<u8>> {
        let pages = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let found = pages.get(path.trim_start_matches('/')).filter(|_| ours);
        let mut answer = Response::new(found.map(|t| t.clone().into_bytes()).unwrap_or_default());
        *answer.status_mut() = if found.is_some() { StatusCode::OK } else { StatusCode::NOT_FOUND };
        for (name, value) in [
            ("content-type", "text/html; charset=utf-8"),
            ("content-security-policy", POLICY),
            ("x-content-type-options", "nosniff"),
            ("cache-control", "no-store"),
        ] {
            answer.headers_mut().insert(name, HeaderValue::from_static(value));
        }
        answer
    }
}

/// Keeps the text of a page for the frame that shows it, until the same is said without a text.
#[tauri::command]
pub fn frame_page(pages: tauri::State<'_, Pages>, id: String, text: Option<String>) {
    pages.put(id, text);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_there_for_the_app_until_it_is_taken_away() {
        let pages = Pages::default();
        pages.put("a-1".into(), Some("<p>\u{e6}</p>".into()));
        let a = pages.answer(true, "/a-1");
        assert_eq!((a.status(), a.body().as_slice()), (StatusCode::OK, "<p>\u{e6}</p>".as_bytes()));
        for (ours, path) in [(false, "/a-1"), (true, "/a-2"), (true, "/")] {
            let a = pages.answer(ours, path);
            assert_eq!((a.status(), a.body().len()), (StatusCode::NOT_FOUND, 0), "{ours} {path}");
        }
        pages.put("a-1".into(), None);
        assert_eq!(pages.answer(true, "/a-1").status(), StatusCode::NOT_FOUND);
    }

    #[test]
    fn a_page_never_has_the_origin_of_the_app_and_has_only_the_frames_of_the_window() {
        let pages = Pages::default();
        pages.put("a".into(), Some(String::new()));
        for path in ["/a", "/none"] {
            let a = pages.answer(true, path);
            let policy = a.headers()["content-security-policy"].to_str().unwrap();
            assert!(policy.starts_with("sandbox ") && !policy.contains("allow-same-origin") && !policy.contains("allow-top-navigation"), "{policy}");
            let frames = policy.split("; ").find(|p| p.starts_with("frame-src ")).unwrap();
            // The window may show these pages, and they may not show each other.
            assert!(include_str!("../../index.html").contains(&format!("content=\"{frames} http://page.localhost\"")), "{frames}");
        }
    }
}
