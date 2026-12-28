//! Claude's own dictation from the page. The person holds a button or Space there, and `send::speak` holds the key in
//! the terminal for as long as the page says so. The words come out of Claude's box and are never sent from here.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::{keys, lists, lock, map, send};
use crate::pty::PtyManager;

/// Without a word from the page for so long it is gone, and nobody holds anything.
const GONE: Duration = Duration::from_millis(1500);

/// What the page says while the person speaks.
pub struct Held {
    heard: Mutex<Instant>,
    let_go: AtomicBool,
    /// Claude's lines say nothing of listening or writing any more.
    quiet: AtomicBool,
    /// They never said anything of it: then only the box can tell.
    unsure: AtomicBool,
    gone: AtomicBool,
}

impl Held {
    fn new() -> Held {
        Held { heard: Mutex::new(Instant::now()), let_go: AtomicBool::new(false), quiet: AtomicBool::new(false), unsure: AtomicBool::new(false), gone: AtomicBool::new(false) }
    }

    /// The page is there and waits for the words.
    pub fn page(&self) -> bool {
        !self.gone.load(Ordering::SeqCst) && lock(&self.heard).elapsed() < GONE
    }

    pub fn held(&self) -> bool {
        self.page() && !self.let_go.load(Ordering::SeqCst)
    }

    /// How far Claude is with the words.
    pub fn rest(&self) -> send::Rest {
        match () {
            _ if !self.page() => send::Rest::Gone,
            _ if self.quiet.load(Ordering::SeqCst) => send::Rest::Quiet,
            _ if self.unsure.load(Ordering::SeqCst) => send::Rest::Unsure,
            _ => send::Rest::Writes,
        }
    }
}

/// By terminal: the ones that are held now.
static ALL: Mutex<Option<HashMap<String, Arc<Held>>>> = Mutex::new(None);

/// A word of the page about the one that is held. False: there is none, or not yet.
pub fn says(tab: &str, what: &str) -> bool {
    let Some(h) = lock(&ALL).as_ref().and_then(|a| a.get(tab)).cloned() else { return false };
    *lock(&h.heard) = Instant::now();
    match what {
        "go" => h.let_go.store(true, Ordering::SeqCst),
        "quiet" => h.quiet.store(true, Ordering::SeqCst),
        "unsure" => h.unsure.store(true, Ordering::SeqCst),
        _ => {}
    }
    true
}

/// The page is loaded anew: every key is let go, and the words stay with Claude.
pub fn page_gone() {
    for h in lock(&ALL).iter().flat_map(|a| a.values()) {
        h.gone.store(true, Ordering::SeqCst);
    }
}

pub fn hold(ptys: &PtyManager, tab: &str, file: &Path) -> Result<send::Spoken, String> {
    let held = Arc::new(Held::new());
    {
        let mut all = lock(&ALL);
        let all = all.get_or_insert_default();
        if all.contains_key(tab) {
            return Err("It listens already.".into());
        }
        all.insert(tab.into(), Arc::clone(&held));
    }
    let out = send::press_voice(ptys, tab, file.into(), &held);
    if let Some(all) = lock(&ALL).as_mut() {
        all.remove(tab);
    }
    out
}

/// Whether the page can use it in this session: "hold", or why not in one word. `own`: Tether can write down what is
/// said by itself, on this computer.
pub fn can(ptys: &PtyManager, tab: &str, file: &Path, cwd: &str, version: Option<&str>) -> Value {
    let config = file.parent().and_then(Path::parent).unwrap_or(Path::new(""));
    let k = keys::of(config, Path::new(cwd));
    let is = match lists::list(ptys, tab, file, cwd, "commands") {
        _ if !map::sends(version) => "version",
        Err(_) => "link",
        // Claude Code leaves it out where it is not signed in for that.
        Ok(all) if !has_voice(&all) => "account",
        _ => word(&k),
    };
    json!({ "can": is, "own": OWN })
}

pub const OWN: bool = cfg!(target_os = "macos");

fn has_voice(all: &Value) -> bool {
    all.as_array().is_some_and(|a| a.iter().any(|c| c["name"].as_str().is_some_and(|n| n.trim_start_matches('/') == "voice")))
}

pub fn word(k: &keys::Keys) -> &'static str {
    match k {
        // Also while it is off: to turn it on from here means "hold", and the person has chosen something else.
        _ if k.voice.tap => "tap",
        _ if k.voice.sends => "sends",
        _ if !k.voice.on => "off",
        _ if k.vim || k.talk.is_none() => "key",
        _ => "hold",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_sends_nothing_by_itself() {
        let voice = |on, tap, sends| keys::Keys { talk: Some(b" ".to_vec()), voice: keys::Voice { on, tap, sends }, ..Default::default() };
        assert_eq!([word(&voice(true, false, false)), word(&voice(false, false, false)), word(&voice(true, true, false)), word(&voice(true, false, true))], ["hold", "off", "tap", "sends"]);
        assert_eq!([word(&voice(false, true, false)), word(&voice(false, false, true))], ["tap", "sends"], "what was chosen before it was turned off");
        assert_eq!([word(&keys::Keys { vim: true, ..voice(true, false, false) }), word(&keys::Keys { talk: None, ..voice(true, false, false) })], ["key"; 2]);
        assert!(has_voice(&json!([{ "name": "model" }, { "name": "voice" }])) && has_voice(&json!([{ "name": "/voice" }])) && !has_voice(&json!([{ "name": "my:voice" }])) && !has_voice(&json!({})));
    }

    #[test]
    fn a_page_that_is_gone_holds_nothing() {
        let h = Held::new();
        assert!(h.held() && h.rest() == send::Rest::Writes);
        h.unsure.store(true, Ordering::SeqCst);
        assert_eq!(h.rest(), send::Rest::Unsure);
        h.quiet.store(true, Ordering::SeqCst);
        assert_eq!(h.rest(), send::Rest::Quiet);
        h.let_go.store(true, Ordering::SeqCst);
        assert!(!h.held() && h.page(), "it waits for the words");
        let old = Held { heard: Mutex::new(Instant::now() - GONE), ..Held::new() };
        assert!(!old.held() && old.rest() == send::Rest::Gone);
        assert!(!says("no such terminal", "go"));
        let h = Arc::new(Held::new());
        lock(&ALL).get_or_insert_default().insert("a page that goes".into(), Arc::clone(&h));
        page_gone();
        assert!(says("a page that goes", "held") && !h.held() && !h.page(), "the new page does not hold it for the old one");
        lock(&ALL).as_mut().unwrap().remove("a page that goes");
    }
}
