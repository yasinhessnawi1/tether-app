//! The page of a session on a paired machine. That machine reads the transcript, has the door and presses the
//! keys, as it does for its own pages; this one asks and draws. Who asks may show, type into and end the
//! terminals there already (`net` looks at that with each request), and gets nothing beyond that.
//!
//! Each answer is `{"is": …}`, or `{"not": why}` from the machine itself. Anything else is the line, and then the
//! page keeps what it has. No word of a conversation is in an error or a log.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{back, beside, lists, lock, plugins, send, work, Message, NOT_SHOWN};
use crate::peer;
use crate::pty::PtyManager;

pub const STEP: &str = "talk_step";
/// So long a machine lets one wait that listens. Its answer comes within `HEARS`.
const LISTENS: Duration = Duration::from_secs(20);
const HEARS: Duration = Duration::from_secs(30);
/// Pieces of a text that come close together are told once.
const TOGETHER: Duration = Duration::from_millis(40);
const LOOK: Duration = Duration::from_secs(10);
const LONG: Duration = Duration::from_secs(60);

const OLD: &str = "The Tether on the other computer is older than this one and has no pages. Update it there. Until then this session stays in its terminal.";
const ODD: &str = "The two versions of Tether do not understand each other. Update both. Until then this session stays in its terminal.";
/// That one knows pages, and not this part of them. The page goes on.
const NOT_YET: &str = "The Tether on the other computer is older than this one and does not know this yet. Update it there, or do it in the terminal.";
const NO_LINE: &str = "There is no line to the other computer.";

/// What a paired machine asks. New fields need a default, and new steps are refused by an older Tether.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Step {
    Open { tab: String },
    Look { tab: String, #[serde(default)] has: Option<(u64, usize)> },
    /// Waits until Claude has written more than `after` said. The answer has a number and no text.
    Hear { tab: String, #[serde(default)] after: u64, #[serde(default)] wait_ms: u64 },
    Page { tab: String },
    Row { tab: String, row: String },
    Send { tab: String, #[serde(flatten)] message: Message },
    Stop { tab: String },
    Now { tab: String },
    /// Empties Claude's box.
    Empty { tab: String },
    Restart { tab: String },
    List { tab: String, what: String },
    /// One of what runs beside it, see `work`.
    Task { tab: String, id: String, #[serde(flatten)] act: work::Act },
    Plugin { tab: String, change: plugins::Change },
    Mode { tab: String, mode: String },
    Digit { tab: String, digit: u8, #[serde(default)] at: Option<u64> },
    Picture { tab: String, data: String },
    File { tab: String, name: String, data: String },
    /// Words for its prompt that the person sends, see `PtyManager::lay`.
    Lay { tab: String, text: String },
    /// A question beside the talk, see `beside`. Without one: the answer to `id`.
    Beside { tab: String, id: String, #[serde(default)] question: Option<String> },
    /// Going back to an earlier message, see `back`.
    Back { tab: String, act: back::Act },
    /// Its page is what the person sees there, see `Asks::page`. Said again while it is.
    Forms { tab: String, on: bool },
    Close { tab: String },
}

/// Does what `from` has asked for, on this machine.
pub fn step(ptys: &PtyManager, from: &str, step: Step) -> Result<Value, String> {
    let views = ptys.views();
    let is = |v: serde_json::Result<Value>| v.map_err(|_| ODD.to_string());
    let done = match step {
        Step::Open { tab } => views.open_for(ptys, from, &tab).and_then(|s| is(serde_json::to_value(s))),
        Step::Look { tab, has } => views.look_for(ptys, from, &tab, has).and_then(|s| is(serde_json::to_value(s))),
        Step::Hear { tab, after, wait_ms } => {
            if !views.shows(from, &tab) {
                Err(NOT_SHOWN.into())
            } else {
                let n = ptys.doors().until_heard(&tab, after, Duration::from_millis(wait_ms).min(LISTENS));
                n.map(|n| json!({ "heard": n })).ok_or_else(|| "it has no door".into())
            }
        }
        Step::Page { tab } => views.before_for(from, &tab).and_then(|r| is(serde_json::to_value(r))),
        Step::Row { tab, row } => views.whole_for(from, &tab, &row).and_then(|r| is(serde_json::to_value(r))),
        Step::Send { tab, message } => views.send_for(ptys, from, &tab, &message).and_then(|o| is(serde_json::to_value(o))),
        Step::List { tab, what } => views.list_for(ptys, from, &tab, &what),
        Step::Task { tab, id, act } => views.task_for(ptys, from, &tab, &id, &act),
        Step::Plugin { tab, change } => views.plugin_for(ptys, from, &tab, &change),
        Step::Mode { tab, mode } => views.mode_for(ptys, from, &tab, &mode).map(Value::String),
        Step::Digit { tab, digit, at } => views.digit_for(ptys, from, &tab, digit, at).and_then(|d| is(serde_json::to_value(d))),
        // Only beside a page that it shows.
        Step::Picture { tab, data } => if views.shows(from, &tab) { lists::keep(&data).map(Value::String) } else { Err(NOT_SHOWN.into()) },
        Step::File { tab, name, data } => if views.shows(from, &tab) { lists::copy(&name, &data).map(Value::String) } else { Err(NOT_SHOWN.into()) },
        Step::Stop { tab } => views.press_for(ptys, from, &tab, send::Do::Stop).and_then(|o| is(serde_json::to_value(o))),
        Step::Now { tab } => views.press_for(ptys, from, &tab, send::Do::Now).and_then(|o| is(serde_json::to_value(o))),
        Step::Empty { tab } => views.press_for(ptys, from, &tab, send::Do::Empty).and_then(|o| is(serde_json::to_value(o))),
        Step::Lay { tab, text } => ptys.lay(&tab, &text).map(|()| Value::Null),
        Step::Restart { tab } => views.restart(ptys, &tab).map(|()| Value::Null),
        Step::Beside { tab, id, question } => if views.shows(from, &tab) { beside::step(ptys.doors(), &tab, &id, question.as_deref()) } else { Err(NOT_SHOWN.into()) },
        Step::Back { tab, act } => views.back_for(ptys, from, &tab, &act),
        Step::Forms { tab, on } => ptys.note(&tab).map(|_| ptys.asks().page(from, &tab, on)).map(|()| Value::Null).ok_or_else(|| "this session has ended".into()),
        Step::Close { tab } => {
            views.close_for(ptys, from, &tab);
            Ok(Value::Null)
        }
    };
    Ok(match done {
        Ok(v) => json!({ "is": v }),
        Err(why) => json!({ "not": why }),
    })
}

#[derive(Debug, PartialEq)]
enum Got {
    Is(Value),
    /// It could not be done there, for this reason.
    Not(String),
    /// Nobody knows what became of it.
    Away(String),
}

fn got(said: Result<Value, String>) -> Got {
    match said {
        Ok(mut v) => match (v.get_mut("is").map(Value::take), v["not"].as_str()) {
            (Some(v), _) => Got::Is(v),
            (None, Some(why)) => Got::Not(why.into()),
            _ => Got::Not(ODD.into()),
        },
        Err(e) if e.contains(&format!("does not know \"{STEP}\"")) => Got::Not(OLD.into()),
        Err(e) if e == peer::service::OTHER_VERSION => Got::Not(ODD.into()),
        // To ask once more would change nothing.
        Err(e) if [peer::net::REFUSED, peer::net::NO_CONTROL, peer::net::NOT_ANY_MORE, peer::wire::TOO_LARGE].contains(&e.as_str()) => Got::Not(e),
        Err(e) => Got::Away(e),
    }
}

/// What the page relies on. The rest is foreign text, as it is in every transcript.
fn sound(v: &Value) -> bool {
    let strings = |v: &Value, k: &str| v[k].is_string();
    let list = |k: &str, f: &dyn Fn(&Value) -> bool| v[k].as_array().is_some_and(|a| a.iter().all(f));
    list("rows", &|r| strings(r, "id") && strings(r, "kind"))
        && list("gone", &Value::is_string)
        && list("live", &|p| p["id"].is_u64() && p["from"].is_u64() && p["to"].is_u64() && strings(p, "text"))
        && ["starting", "prompt", "answers", "asks", "failed", "ended"].contains(&v["facts"]["state"].as_str().unwrap_or_default())
}

type Call = Box<dyn Fn(&str, Step, Duration) -> Result<Value, String> + Send + Sync>;

/// The pages of this window that show sessions of paired machines.
pub struct Far {
    call: Call,
    /// An answer was lost: what is new since then nobody knows, so it is read once more.
    stale: Mutex<HashSet<String>>,
    /// Where each is. A terminal that has ended is known no more, and its page stays.
    places: Mutex<HashMap<String, (String, String)>>,
    /// The one terminal that is listened to, and its end.
    hears: Mutex<Option<(String, Arc<AtomicBool>)>>,
}

impl Default for Far {
    fn default() -> Self {
        Far::by(|machine, step, wait| peer::ask_within(machine, STEP, json!(step), wait).unwrap_or_else(|| Err(NO_LINE.into())))
    }
}

/// The machine of a terminal that is shown here, and its name there.
fn place(ptys: &PtyManager, tab: &str) -> Option<(String, String)> {
    ptys.far_places()?.into_iter().find(|(here, ..)| here == tab).map(|(_, machine, there)| (machine, there))
}

impl Far {
    pub fn by(call: impl Fn(&str, Step, Duration) -> Result<Value, String> + Send + Sync + 'static) -> Far {
        Far { call: Box::new(call), stale: Mutex::default(), places: Mutex::default(), hears: Mutex::default() }
    }

    fn ask(&self, ptys: &PtyManager, tab: &str, step: impl FnOnce(String) -> Step, wait: Duration) -> Got {
        let mut places = lock(&self.places);
        if let Some(now) = place(ptys, tab) {
            places.insert(tab.into(), now);
        }
        let at = places.get(tab).cloned();
        drop(places);
        match at {
            Some((machine, there)) => got((self.call)(&machine, step(there), wait)),
            None => Got::Away(NO_LINE.into()),
        }
    }

    fn away(&self, tab: &str, why: String) -> Value {
        lock(&self.stale).insert(tab.into());
        json!({ "away": why })
    }

    /// `{"away": why}` when the line is not there. The page asks again.
    pub fn open(&self, ptys: &PtyManager, tab: &str) -> Result<Value, String> {
        match self.ask(ptys, tab, |tab| Step::Open { tab }, LOOK) {
            Got::Is(v) if sound(&v) => {
                lock(&self.stale).remove(tab);
                Ok(v)
            }
            Got::Is(_) => Err(ODD.into()),
            Got::Not(why) => Err(why),
            Got::Away(why) => Ok(self.away(tab, why)),
        }
    }

    /// What is new. With `again` it is everything from the end of the conversation, in place of what the page has.
    pub fn look(&self, ptys: &PtyManager, tab: &str, has: Option<(u64, usize)>) -> Result<Value, String> {
        if !lock(&self.stale).contains(tab) {
            match self.ask(ptys, tab, |tab| Step::Look { tab, has }, LOOK) {
                Got::Is(v) if sound(&v) => return Ok(v),
                Got::Is(_) => return Err(ODD.into()),
                // Tether has started anew there.
                Got::Not(why) if why == NOT_SHOWN => {}
                Got::Not(why) => return Err(why),
                Got::Away(why) => return Ok(self.away(tab, why)),
            }
        }
        let mut v = self.open(ptys, tab)?;
        if v.get("away").is_none() {
            v["again"] = true.into();
        }
        Ok(v)
    }

    /// Of these a second try would find other rows, so after a lost answer the page is read anew.
    fn read(&self, ptys: &PtyManager, tab: &str, step: impl FnOnce(String) -> Step) -> Result<Value, String> {
        match self.ask(ptys, tab, step, LONG) {
            Got::Is(v) => Ok(v),
            Got::Not(why) => Err(why),
            Got::Away(why) => {
                self.away(tab, String::new());
                Err(why)
            }
        }
    }

    pub fn before(&self, ptys: &PtyManager, tab: &str) -> Result<Value, String> {
        let v = self.read(ptys, tab, |tab| Step::Page { tab })?;
        let rows = v[0].as_array().is_some_and(|a| a.iter().all(|r| r["id"].is_string() && r["kind"].is_string()));
        if rows && v[1].is_boolean() { Ok(v) } else { Err(ODD.into()) }
    }

    pub fn whole(&self, ptys: &PtyManager, tab: &str, row: String) -> Result<Value, String> {
        let v = self.read(ptys, tab, |tab| Step::Row { tab, row })?;
        if v["id"].is_string() && v["kind"].is_string() { Ok(v) } else { Err(ODD.into()) }
    }

    /// Once, whatever becomes of it: "line" when it could not be asked, and "unsure" when the line broke
    /// after that, because then it may have arrived.
    pub fn press(&self, ptys: &PtyManager, tab: &str, step: impl FnOnce(String) -> Step) -> Result<Value, String> {
        match self.ask(ptys, tab, step, LONG) {
            Got::Is(v) if v.is_string() => Ok(v),
            Got::Away(why) if why == NO_LINE || why.contains(peer::net::UNREACHED) => Ok("line".into()),
            Got::Is(_) | Got::Away(_) => Ok("unsure".into()),
            Got::Not(why) => Err(why),
        }
    }

    /// What came to the pages later. Without it the page goes on, so every reason is said and none is waited out.
    pub fn more(&self, ptys: &PtyManager, tab: &str, step: impl FnOnce(String) -> Step) -> Result<Value, String> {
        self.within(ptys, tab, step, LONG)
    }

    /// The same for what may take minutes there.
    pub fn slow(&self, ptys: &PtyManager, tab: &str, step: impl FnOnce(String) -> Step) -> Result<Value, String> {
        self.within(ptys, tab, step, plugins::CHANGES + LOOK)
    }

    fn within(&self, ptys: &PtyManager, tab: &str, step: impl FnOnce(String) -> Step, wait: Duration) -> Result<Value, String> {
        match self.ask(ptys, tab, step, wait) {
            Got::Is(v) => Ok(v),
            Got::Not(why) if why == ODD || why == lists::NO_LIST => Err(NOT_YET.into()),
            Got::Not(why) | Got::Away(why) => Err(why),
        }
    }

    pub fn restart(&self, ptys: &PtyManager, tab: &str) -> Result<(), String> {
        match self.ask(ptys, tab, |tab| Step::Restart { tab }, LONG) {
            Got::Is(_) => Ok(()),
            Got::Not(why) => Err(why),
            Got::Away(why) if why == NO_LINE || why.contains(peer::net::UNREACHED) => Err(NO_LINE.into()),
            Got::Away(_) => Err("The line to the other computer broke. Look in the terminal whether it was restarted.".into()),
        }
    }

    pub fn close(&self, ptys: &PtyManager, tab: &str) {
        self.hush(tab);
        lock(&self.stale).remove(tab);
        // One that does not hear this drops the view with the next one that is opened.
        let _ = self.ask(ptys, tab, |tab| Step::Close { tab }, LOOK);
        lock(&self.places).remove(tab);
    }

    fn hush(&self, tab: &str) {
        let mut hears = lock(&self.hears);
        if hears.as_ref().is_some_and(|(t, _)| t == tab) {
            if let Some((_, over)) = hears.take() {
                over.store(true, Ordering::SeqCst);
            }
        }
    }

    /// Says `told` each time Claude has written there, for the one page that is in front.
    pub fn listen(self: &Arc<Self>, ptys: &PtyManager, tab: &str, told: impl Fn() + Send + 'static) {
        let over = Arc::new(AtomicBool::new(false));
        {
            let mut hears = lock(&self.hears);
            if hears.as_ref().is_some_and(|(t, _)| t == tab) {
                return;
            }
            if let Some((_, before)) = hears.replace((tab.into(), Arc::clone(&over))) {
                before.store(true, Ordering::SeqCst);
            }
        }
        let (far, ptys, tab) = (Arc::clone(self), ptys.clone(), tab.to_string());
        let _ = std::thread::Builder::new().name("view-far".into()).spawn(move || {
            let mut after = 0;
            while !over.load(Ordering::SeqCst) {
                let Got::Is(v) = far.ask(&ptys, &tab, |tab| Step::Hear { tab, after, wait_ms: LISTENS.as_millis() as u64 }, HEARS) else { break };
                let Some(n) = v["heard"].as_u64() else { break };
                if std::mem::replace(&mut after, n) != n && !over.load(Ordering::SeqCst) {
                    told();
                }
            }
            // The next look that finds it live begins again.
            let mut hears = lock(&far.hears);
            if hears.as_ref().is_some_and(|(_, o)| Arc::ptr_eq(o, &over)) {
                *hears = None;
            }
        });
    }
}

/// The host's side of the pause between two answers to `Hear`.
pub(super) fn gather() {
    std::thread::sleep(TOGETHER);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(state: &str) -> Value {
        json!({ "rows": [{ "id": "a", "kind": "person", "text": "Hi" }], "gone": [], "anew": false, "earlier": false, "live": [], "facts": { "state": state } })
    }

    #[test]
    fn who_says_no_and_who_does_not_answer() {
        assert_eq!(got(Ok(json!({ "is": null }))), Got::Is(Value::Null));
        assert_eq!(got(Ok(json!({ "not": "this session has ended" }))), Got::Not("this session has ended".into()));
        assert_eq!(got(Ok(json!([1]))), Got::Not(ODD.into()));
        assert_eq!(got(Err("The connection to the other machine was lost.".into())), Got::Away("The connection to the other machine was lost.".into()));
        for e in [peer::net::REFUSED, peer::net::NOT_ANY_MORE, peer::wire::TOO_LARGE] {
            assert_eq!(got(Err(e.into())), Got::Not(e.into()));
        }
        // what a Tether from before pages answers
        let Got::Not(why) = got(Err("The Tether on the other machine does not know \"talk_step\". Update it.".into())) else { panic!() };
        assert!(why.contains("older") && why.contains("terminal"), "{why}");
        assert_eq!(got(Err(peer::service::OTHER_VERSION.into())), Got::Not(ODD.into()));
    }

    #[test]
    fn a_step_can_grow() {
        // from an older one, without what came later; and from a newer one, with more
        let old: Step = serde_json::from_value(json!({ "do": "send", "tab": "pty-1", "text": "Hi" })).unwrap();
        assert!(matches!(old, Step::Send { message: Message { empty: false, later: false, run: None, .. }, .. }));
        // and what an older one reads of a new message is what it was
        let plain = Message { text: "Hi".into(), ..Message::default() };
        assert_eq!(json!(Step::Send { tab: "t".into(), message: plain }), json!({ "do": "send", "tab": "t", "text": "Hi", "empty": false, "later": false }));
        assert!(serde_json::from_value::<Step>(json!({ "do": "of tomorrow", "tab": "t" })).is_err());
        let new: Step = serde_json::from_value(json!({ "do": "look", "tab": "pty-1", "has": [4, 12], "more": true })).unwrap();
        assert!(matches!(new, Step::Look { has: Some((4, 12)), .. }));
        assert_eq!(json!(Step::Hear { tab: "t".into(), after: 3, wait_ms: 5 }), json!({ "do": "hear", "tab": "t", "after": 3, "waitMs": 5 }));
    }

    #[test]
    fn what_comes_is_looked_at() {
        assert!(sound(&seen("prompt")));
        // facts that this one does not know go through to the page
        let mut more = seen("prompt");
        more["facts"]["beside"] = json!({ "agents": 2 });
        // and one from before `guessed` says nothing of it
        more["facts"]["guessed"] = true.into();
        assert!(sound(&more));
        for bad in [seen("resting"), json!({}), json!({ "rows": "x" }), { let mut v = seen("prompt"); v["rows"][0]["id"] = 4.into(); v }] {
            assert!(!sound(&bad), "{bad}");
        }
    }

    #[test]
    fn a_stranger_gets_no_view_and_no_place() {
        let ptys = PtyManager::default();
        for ask in [
            json!({ "do": "open", "tab": "../../x" }),
            json!({ "do": "look", "tab": "../../x" }),
            json!({ "do": "hear", "tab": "pty-1", "waitMs": 60_000 }),
            json!({ "do": "send", "tab": "pty-1", "text": "Hi" }),
            json!({ "do": "restart", "tab": "pty-1" }),
            json!({ "do": "list", "tab": "pty-1", "what": "history" }),
            json!({ "do": "list", "tab": "pty-1", "what": "work" }),
            json!({ "do": "task", "tab": "pty-1", "id": "b1", "act": "read" }),
            json!({ "do": "task", "tab": "pty-1", "id": "b1", "act": "stop" }),
            json!({ "do": "task", "tab": "pty-1", "id": "a1", "act": "tell", "text": "Hi" }),
            json!({ "do": "mode", "tab": "pty-1", "mode": "plan" }),
            json!({ "do": "picture", "tab": "pty-1", "data": "iVBORw0KGgo=" }),
        ] {
            let said = step(&ptys, "k", serde_json::from_value(ask.clone()).unwrap()).unwrap();
            assert!(said["not"].is_string(), "{ask}: {said}");
        }
    }
}
