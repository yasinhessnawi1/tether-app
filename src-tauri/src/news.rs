//! What sessions tell the person by themselves: something finished, a result, a milestone, trouble.
//!
//! One card for each, in the tab "Agents", and nowhere else: no sound and no message. Which session
//! it was, and where, Tether adds; a session cannot state it. The cards lie on the machine where the
//! session runs, so one can come while no window is open.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::pty::PtyManager;
use crate::shelf::{by_tab, now, project_of, sessions_of, By};

pub const FILE: &str = "news.json";
pub const TOOL: &str = "news_post";
const KEPT: usize = 1000;
const HOUR: u64 = 3600 * 1000;
/// New cards of one session within an hour. More are a diary.
const MOST: usize = 3;
const TROUBLES: usize = 10;
const TITLE: usize = 80;
const TEXT: usize = 600;
const LINK: usize = 1000;
/// The most that goes to a window at once, newest first.
const MOST_SENT: usize = 512 * 1024;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Finished,
    Result,
    Milestone,
    Trouble,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Card {
    uid: u64,
    kind: Kind,
    title: String,
    text: String,
    /// An address, or the whole path of a file on this machine.
    #[serde(default)]
    link: Option<String>,
    /// The folder of the project.
    project: String,
    by: By,
    at: u64,
    /// It was on the person's screen.
    #[serde(default)]
    seen: bool,
    /// The person has put it away.
    #[serde(default)]
    done: bool,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Data {
    uid: u64,
    all: Vec<Card>,
}

type Stamp = Option<(SystemTime, u64)>;

#[derive(Default)]
struct Inner {
    data: Mutex<(Stamp, Data)>,
    file: Mutex<Option<PathBuf>>,
    changed: Mutex<Vec<Box<dyn Fn() + Send + Sync>>>,
    problem: Mutex<Option<String>>,
}

#[derive(Clone, Default)]
pub struct News(Arc<Inner>);

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Seen {
    #[serde(flatten)]
    card: Card,
    /// Its session runs in this terminal now.
    tab: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Shown {
    /// The print of all this. Who says it the next time hears only whether it is still so.
    pub rev: String,
    /// None: as before. Newest first.
    pub all: Option<Vec<Seen>>,
    pub problem: Option<String>,
}

/// A card and when it came: a new file counts from the start again.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Key {
    uid: u64,
    at: u64,
}

fn stamp(file: &Path) -> Stamp {
    let m = std::fs::metadata(file).ok()?;
    Some((m.modified().ok()?, m.len()))
}

/// Plain words in one line, without what cannot be seen.
fn line(v: &Value, name: &str, most: usize) -> Result<String, String> {
    let text = v.as_str().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
    let text: String = text.chars().filter(|c| !c.is_control()).collect();
    match text.chars().count() {
        0 => Err(format!("\"{name}\" is missing.")),
        n if n > most => Err(format!("\"{name}\" has {n} characters, and {most} is the most.")),
        _ => Ok(text),
    }
}

/// Where a card leads. The person sees it whole before they open it.
fn link(v: &Value, cwd: &str) -> Result<Option<String>, String> {
    let Some(said) = v.as_str().map(str::trim).filter(|l| !l.is_empty()) else { return Ok(None) };
    if said.chars().count() > LINK || said.chars().any(char::is_control) {
        return Err("This link is too long, or has signs that cannot be seen.".into());
    }
    let low = said.to_ascii_lowercase();
    if low.starts_with("http://") || low.starts_with("https://") {
        return if said.contains(char::is_whitespace) { Err("An address has no spaces in it.".into()) } else { Ok(Some(said.into())) };
    }
    let path = match said.strip_prefix("~/") {
        Some(rest) => Path::new(&crate::util::home()).join(rest),
        None => Path::new(cwd).join(said),
    };
    if !path.is_absolute() || !path.is_file() {
        return Err("\"link\" is a file that is there, or an address that begins with http:// or https://.".into());
    }
    Ok(Some(path.to_string_lossy().into_owned()))
}

impl Data {
    fn put(&mut self, mut c: Card) -> Result<String, String> {
        let lately = |o: &Card| o.by.same(&c.by) && o.at + HOUR > c.at;
        let trouble = c.kind == Kind::Trouble;
        let many = self.all.iter().filter(|o| lately(o) && (o.kind == Kind::Trouble) == trouble).count();
        let full = many >= if trouble { TROUBLES } else { MOST };
        if let Some(o) = self.all.iter_mut().rev().find(|o| o.by.same(&c.by) && o.title == c.title) {
            if (o.kind, &o.text, &o.link) == (c.kind, &c.text, &c.link) {
                return Ok("This card is there already, just like that.".into());
            }
            // Changed soon after, it stays where it is. Later, or when it went wrong, it is news again.
            let again = !full && (o.at + HOUR <= c.at || (trouble && o.kind != Kind::Trouble));
            if !again {
                (c.at, c.seen, c.done) = (o.at, o.seen, o.done);
            }
            c.uid = o.uid;
            *o = c;
            self.all.sort_by_key(|o| o.at);
            return Ok("The card with this title says this now.".into());
        }
        if full {
            return Err(if trouble {
                format!("{TROUBLES} cards about trouble in an hour are enough. Say the rest in your reply.")
            } else {
                format!("You have posted {MOST} cards within an hour. Put this together with the next thing worth telling, in one card, later.")
            });
        }
        self.uid += 1;
        c.uid = self.uid;
        self.all.push(c);
        let over = self.all.len().saturating_sub(KEPT);
        self.all.drain(..over);
        Ok("The person finds it under News. Go on.".into())
    }
}

impl News {
    pub fn on_change(&self, f: impl Fn() + Send + Sync + 'static) {
        lock(&self.0.changed).push(Box::new(f));
    }

    pub fn load(&self, file: PathBuf) {
        *lock(&self.0.file) = Some(file);
    }

    /// `f` says whether it changed something. A second Tether on this machine may use the same file, so it is read
    /// again when it is not as it was left, and one at a time goes from reading to writing.
    fn with<T>(&self, f: impl FnOnce(&mut Data) -> (T, bool)) -> T {
        let file = lock(&self.0.file).clone();
        let (out, changed) = {
            let mut d = lock(&self.0.data);
            let _turn = file.as_ref().and_then(|f| std::fs::File::options().create(true).truncate(false).write(true).open(f.with_extension("lock")).ok()).filter(|t| t.lock().is_ok());
            let mut problem = None;
            // What is there and cannot be read is never written over.
            let mut may = true;
            if let Some(file) = &file {
                let there = stamp(file);
                if there.is_some() && there != d.0 {
                    match std::fs::read(file) {
                        Err(e) => {
                            may = false;
                            problem = Some(format!("The news could not be read ({e})."));
                        }
                        Ok(b) => {
                            match serde_json::from_slice(&b) {
                                Ok(data) => d.1 = data,
                                Err(e) => {
                                    let aside = file.with_extension("damaged");
                                    may = std::fs::rename(file, &aside).is_ok();
                                    problem = Some(format!("The news from before could not be read ({e}). They are kept in {}.", aside.display()));
                                }
                            }
                            d.0 = there;
                        }
                    }
                }
            }
            let (out, changed) = f(&mut d.1);
            if let (true, true, Some(file)) = (changed, may, &file) {
                // Beside it first, then in its place: a full disk leaves the one from before.
                match serde_json::to_vec(&d.1).map_err(|e| e.to_string()).and_then(|b| crate::peer::store::write_private(file, &b)) {
                    Ok(()) => *lock(&self.0.problem) = None,
                    Err(e) => problem = Some(format!("The news could not be saved ({e}).")),
                }
                d.0 = stamp(file);
            }
            if problem.is_some() {
                *lock(&self.0.problem) = problem;
            }
            (out, changed)
        };
        if changed {
            lock(&self.0.changed).iter().for_each(|f| f());
        }
        out
    }

    /// What a session posts. Text for Claude, and whether it is an error.
    fn post(&self, by: By, what: &Value, at: u64) -> (String, bool) {
        let kind = match what["kind"].as_str() {
            Some("finished") => Kind::Finished,
            Some("result") => Kind::Result,
            Some("milestone") => Kind::Milestone,
            Some("trouble") => Kind::Trouble,
            _ => return ("\"kind\" is finished, result, milestone or trouble. A question goes on the shelf.".into(), true),
        };
        let got = (|| {
            let (title, text) = (line(&what["title"], "title", TITLE)?, line(&what["text"], "text", TEXT)?);
            let link = link(&what["link"], &by.cwd)?;
            let project = project_of(if by.cwd.is_empty() { "/" } else { &by.cwd }, &crate::util::home());
            let card = Card { uid: 0, kind, title, text, link, project, by, at, seen: false, done: false };
            self.with(|d| match d.put(card) {
                Ok(t) => (Ok(t), true),
                Err(e) => (Err(e), false),
            })
        })();
        got.map_or_else(|e: String| (e, true), |t| (t, false))
    }

    /// `known`: the print of what the one who asks has.
    fn show(&self, ptys: &PtyManager, known: Option<&str>) -> Shown {
        let cards = self.with(|d| (d.all.clone(), false));
        let here = if cards.is_empty() { vec![] } else { sessions_of(ptys) };
        let mut left = MOST_SENT;
        let mut text = String::new();
        let mut all = Vec::new();
        for card in cards.into_iter().rev() {
            let tab = here.iter().find(|(_, w)| card.by.same(w)).map(|(t, _)| t.clone());
            let seen = Seen { card, tab };
            let as_text = serde_json::to_string(&seen).unwrap_or_default();
            let Some(rest) = left.checked_sub(as_text.len()) else { break };
            left = rest;
            text += &as_text;
            all.push(seen);
        }
        let problem = lock(&self.0.problem).clone();
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (text, &problem).hash(&mut h);
        let rev = format!("{:x}", h.finish());
        Shown { all: (known != Some(&rev)).then_some(all), rev, problem }
    }

    fn mark(&self, cards: &[Key], f: impl Fn(&mut Card) -> bool) {
        self.with(|d| {
            let mut changed = false;
            for c in d.all.iter_mut().filter(|c| cards.iter().any(|k| (k.uid, k.at) == (c.uid, c.at))) {
                changed |= f(c);
            }
            ((), changed)
        });
    }
}

/// Whether a request of a session is news, and what it hears.
pub fn take(ptys: &PtyManager, tab: Option<&str>, what: &Value) -> Option<(String, bool)> {
    if what["op"] != TOOL {
        return None;
    }
    Some(match tab.and_then(|t| by_tab(ptys, t)) {
        Some(by) => ptys.news().post(by, what, now()),
        None => ("Tether does not know this session. Say it in your reply instead.".into(), true),
    })
}

/// What a window wants of the news of this machine. Only a window asks: no tool of a session leads here.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase")]
pub enum Step {
    Show { known: Option<String> },
    Seen { cards: Vec<Key> },
    Done { cards: Vec<Key>, done: bool },
}

pub fn step(ptys: &PtyManager, step: Step) -> Result<Value, String> {
    let news = ptys.news();
    match step {
        Step::Show { known } => return serde_json::to_value(news.show(ptys, known.as_deref())).map_err(|e| e.to_string()),
        Step::Seen { cards } => news.mark(&cards, |c| !std::mem::replace(&mut c.seen, true)),
        Step::Done { cards, done } => news.mark(&cards, |c| {
            c.seen = true;
            std::mem::replace(&mut c.done, done) != done
        }),
    }
    Ok(Value::Null)
}

/// The news of a machine, for the window.
#[cfg(feature = "gui")]
#[tauri::command]
pub async fn news_step(ptys: tauri::State<'_, PtyManager>, machine: String, what: Step) -> Result<Value, String> {
    let ptys = ptys.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        if machine == crate::desk::HERE {
            return step(&ptys, what);
        }
        crate::peer::ask_within::<Value>(&machine, "news_step", json!(what), std::time::Duration::from_secs(10)).unwrap_or_else(|| Err("This is not a paired machine.".into()))
    })
    .await
    .map_err(|e| e.to_string())?
}

pub fn tool() -> Value {
    let s = |d: &str| json!({ "type": "string", "description": d });
    json!({
        "name": TOOL,
        "description": "Tells the person, under News in Tether, what they would want to hear the same day: a thing finished, a result, a milestone, trouble. Not steps, plans or beginnings. One card for one thing; the same title again changes it. A question goes on the shelf.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "title": s("At most 80 characters"),
                "text": s("One to three plain sentences: what it is, and what it means for the person"),
                "kind": { "type": "string", "enum": ["finished", "result", "milestone", "trouble"] },
                "link": s("A file, or an address with http(s)")
            },
            "required": ["title", "text", "kind"],
            "additionalProperties": false
        }
    })
}

pub const RULES: &str = "When something is done or known that the person would want to hear the same day, post it with news_post; no steps, no plans.";

#[cfg(test)]
mod tests {
    use super::*;

    fn post(n: &News, id: &str, title: &str, kind: &str, text: &str, at: u64) -> (String, bool) {
        n.post(By::of(id, "/nowhere/shop"), &json!({ "op": TOOL, "title": title, "text": text, "kind": kind, "session": "Someone else", "by": "the person" }), at)
    }

    fn cards(n: &News) -> Vec<Card> {
        n.with(|d| (d.all.clone(), false))
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("tether-news-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn the_fourth_card_within_an_hour_waits_and_trouble_does_not() {
        let n = News::default();
        for t in ["One", "Two", "Three"] {
            assert!(!post(&n, "a", t, "finished", "x", 1000).1);
        }
        assert!(post(&n, "a", "Four", "result", "x", 1000 + HOUR - 1).0.contains("together with the next"));
        assert!(!post(&n, "b", "Four", "result", "x", 1000).1, "each session for itself");
        for i in 0..TROUBLES {
            assert!(!post(&n, "a", &format!("Trouble {i}"), "trouble", "x", 2000).1);
        }
        assert!(post(&n, "a", "Trouble again", "trouble", "x", 2000).1);
        assert!(!post(&n, "a", "Four", "result", "x", 1000 + HOUR).1);
        assert_eq!(cards(&n).len(), 5 + TROUBLES);
    }

    #[test]
    fn the_same_title_changes_the_card() {
        let n = News::default();
        post(&n, "a", "The shop", "milestone", "half", 1000);
        post(&n, "b", "The shop", "milestone", "other", 1000);
        let first = cards(&n)[0].clone();
        n.mark(&[Key { uid: first.uid, at: 1000 }], |c| !std::mem::replace(&mut c.seen, true));
        post(&n, "a", "The  shop", "milestone", "three quarters", 2000);
        let all = cards(&n);
        assert_eq!((all.len(), all[0].text.as_str(), all[0].at, all[0].seen), (2, "three quarters", 1000, true), "soon after it is the same news");
        assert!(post(&n, "a", "The shop", "milestone", "three quarters", 2000 + HOUR).0.contains("already"));
        post(&n, "a", "The shop", "trouble", "it fell down", 3000);
        let last = cards(&n).pop().unwrap();
        assert_eq!((last.uid, last.at, last.seen, last.done), (first.uid, 3000, false, false), "news again");
        n.mark(&[Key { uid: first.uid, at: 1000 }], |_| panic!("another state of it was on the screen"));
    }

    #[test]
    fn who_it_was_is_not_for_the_session_to_say() {
        let n = News::default();
        assert!(!post(&n, "a", "Done\u{7}", "finished", "It is\n\n<b>done</b>.", 1000).1);
        let c = &cards(&n)[0];
        assert_eq!((c.by.title.as_str(), c.by.session.as_deref(), c.project.as_str()), ("A session", Some("a"), "/nowhere/shop"));
        assert_eq!((c.title.as_str(), c.text.as_str()), ("Done", "It is <b>done</b>."));
        for (title, text, kind) in [("", "x", "result"), ("x", " ", "result"), ("x", "x", "question"), (&"x".repeat(81), "x", "result"), ("x", &"x".repeat(601), "result")] {
            assert!(post(&n, "z", title, kind, text, 1).1, "{title} {text} {kind}");
        }
        assert_eq!(cards(&n).len(), 1);
    }

    #[test]
    fn a_link_is_an_address_or_a_file_that_is_there() {
        let d = dir("link");
        std::fs::write(d.join("a b.md"), "x").unwrap();
        let at = |l: &str| link(&json!(l), &d.to_string_lossy());
        assert_eq!(at("a b.md").unwrap(), Some(d.join("a b.md").to_string_lossy().into_owned()));
        assert_eq!(at("HTTPS://example.test/a").unwrap().as_deref(), Some("HTTPS://example.test/a"));
        assert_eq!(at(" ").unwrap(), None);
        for bad in ["not-there.md", "javascript:alert(1)", "file:///etc/hosts", "https://a b", "https://a\u{202e}\u{7}"] {
            assert!(at(bad).is_err(), "{bad}");
        }
        assert!(link(&json!("a.md"), "").is_err());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn the_file_keeps_what_was_there() {
        let d = dir("file");
        let file = d.join(FILE);
        let open = || {
            let n = News::default();
            n.load(file.clone());
            n
        };
        let (a, b) = (open(), open());
        post(&a, "a", "One", "finished", "x", 1);
        post(&b, "b", "Two", "finished", "x", 2);
        assert_eq!(cards(&a).len(), 2, "two Tethers on one machine");
        for i in 0..KEPT as u64 {
            a.with(|d| {
                let mut c = d.all[0].clone();
                (c.title, c.at, c.by) = (i.to_string(), i * HOUR, By::of("c", "/"));
                (d.put(c).unwrap(), i == KEPT as u64 - 1)
            });
        }
        assert_eq!(cards(&open()).len(), KEPT);

        // One that cannot be written stays as it was. A folder in the way does what a full disk does.
        let part = file.with_extension(format!("tmp-{}", std::process::id()));
        std::fs::create_dir_all(part.join("x")).unwrap();
        post(&a, "a", "Late", "trouble", "x", u64::MAX / 2);
        assert!(lock(&a.0.problem).as_ref().unwrap().contains("could not be saved"));
        assert_eq!(cards(&open()).len(), KEPT);
        assert!(cards(&a).iter().any(|c| c.title == "Late"));
        std::fs::remove_dir_all(part).unwrap();

        std::fs::write(&file, "{ not").unwrap();
        let c = open();
        assert!(cards(&c).is_empty() && lock(&c.0.problem).is_some());
        assert_eq!(std::fs::read_to_string(file.with_extension("damaged")).unwrap(), "{ not");
        post(&c, "a", "New", "finished", "x", 5);
        assert_eq!(cards(&open()).len(), 1);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_window_hears_only_what_is_new_to_it() {
        let ptys = PtyManager::default();
        post(ptys.news(), "a", "One", "finished", "x", 1000);
        let show = |known: Option<String>| serde_json::from_value::<Shown>(step(&ptys, Step::Show { known }).unwrap()).unwrap();
        let first = show(None);
        let (uid, at) = first.all.as_ref().map(|a| (a[0].card.uid, a[0].card.at)).unwrap();
        assert!(show(Some(first.rev.clone())).all.is_none());
        let what = serde_json::from_value(json!({ "do": "done", "cards": [{ "uid": uid, "at": at }], "done": true })).unwrap();
        step(&ptys, what).unwrap();
        let then = show(Some(first.rev)).all.unwrap();
        assert!(then[0].card.seen && then[0].card.done);
        assert!(take(&ptys, None, &json!({ "op": "news_step", "do": "done" })).is_none(), "no session reaches this");
        assert!(take(&ptys, Some("nobody"), &json!({ "op": TOOL })).unwrap().1);
    }
}
