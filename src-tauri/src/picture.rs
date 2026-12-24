//! A picture of the window's own page, for a session that asks to see it. The web view draws it
//! itself: no permission to record the screen, nothing of other programs, and no web page of a
//! tab, since each of those is a view of its own.

use std::sync::mpsc;
use std::time::Duration;

use base64::Engine;

const WITHIN: Duration = Duration::from_secs(10);

type Got = Result<Vec<u8>, String>;

/// The page that asks, as a PNG in base64.
#[tauri::command]
pub async fn drive_picture(webview: tauri::Webview) -> Result<String, String> {
    let (tx, rx) = mpsc::channel::<Got>();
    webview.with_webview(move |v| take(v, tx)).map_err(|e| e.to_string())?;
    let png = tauri::async_runtime::spawn_blocking(move || rx.recv_timeout(WITHIN)).await.map_err(|e| e.to_string())?;
    let png = png.map_err(|_| "The window gave no picture. It may be hidden.".to_string())??;
    Ok(base64::engine::general_purpose::STANDARD.encode(png))
}

#[cfg(target_os = "macos")]
fn take(v: tauri::webview::PlatformWebview, tx: mpsc::Sender<Got>) {
    use objc2::{class, msg_send, rc::Retained, runtime::AnyObject};

    let done = block2::RcBlock::new(move |image: *mut AnyObject, _wrong: *mut AnyObject| {
        // SAFETY: `image` is an NSImage or null, valid during this call; the rest are objects made here.
        let png = unsafe {
            (|| -> Option<Vec<u8>> {
                let image = image.as_ref()?;
                let tiff: Option<Retained<AnyObject>> = msg_send![image, TIFFRepresentation];
                let rep: Option<Retained<AnyObject>> = msg_send![class!(NSBitmapImageRep), imageRepWithData: &*tiff?];
                let none: Retained<AnyObject> = msg_send![class!(NSDictionary), dictionary];
                const PNG: usize = 4;
                let data: Option<Retained<AnyObject>> = msg_send![&*rep?, representationUsingType: PNG, properties: &*none];
                let data = data?;
                let len: usize = msg_send![&*data, length];
                let bytes: *const std::ffi::c_void = msg_send![&*data, bytes];
                (!bytes.is_null() && len > 0).then(|| std::slice::from_raw_parts(bytes.cast::<u8>(), len).to_vec())
            })()
        };
        let _ = tx.send(png.ok_or_else(|| "The window gave no picture.".into()));
    });
    // SAFETY: on this system it is a WKWebView, and this runs on the main thread. The view copies the block.
    unsafe {
        let view = v.inner().cast::<AnyObject>();
        let none: *mut AnyObject = std::ptr::null_mut();
        let _: () = msg_send![view, takeSnapshotWithConfiguration: none, completionHandler: &*done];
    }
}

#[cfg(windows)]
fn take(v: tauri::webview::PlatformWebview, tx: mpsc::Sender<Got>) {
    use webview2_com::{CapturePreviewCompletedHandler, Microsoft::Web::WebView2::Win32::COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG};
    use windows::Win32::{System::Com::{IStream, STREAM_SEEK_SET}, UI::Shell::SHCreateMemStream};

    fn read(s: &IStream) -> windows::core::Result<Vec<u8>> {
        let mut out = Vec::new();
        let mut part = vec![0u8; 64 * 1024];
        // SAFETY: `part` is as long as said, and `n` outlives the call.
        unsafe {
            s.Seek(0, STREAM_SEEK_SET, None)?;
            loop {
                let mut n = 0u32;
                s.Read(part.as_mut_ptr().cast(), part.len() as u32, Some(&mut n)).ok()?;
                if n == 0 {
                    return Ok(out);
                }
                out.extend_from_slice(&part[..n as usize]);
            }
        }
    }
    let wrong = tx.clone();
    // SAFETY: called on the thread of the window, with objects that live until the handler ran.
    let begun = (|| unsafe {
        let page = v.controller().CoreWebView2()?;
        let stream = SHCreateMemStream(None).ok_or_else(windows::core::Error::from_thread)?;
        let into = stream.clone();
        let done = CapturePreviewCompletedHandler::create(Box::new(move |r| {
            let _ = tx.send(r.and_then(|_| read(&into)).map_err(|e| e.to_string()));
            Ok(())
        }));
        page.CapturePreview(COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG, &stream, &done)
    })();
    if let Err(e) = begun {
        let _ = wrong.send(Err(e.to_string()));
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
fn take(_: tauri::webview::PlatformWebview, tx: mpsc::Sender<Got>) {
    let _ = tx.send(Err("There are no pictures on this system. Use \"look\".".into()));
}
