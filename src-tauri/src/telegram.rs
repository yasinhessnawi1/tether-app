//! Claude's questions on the person's phone, through a Telegram bot of their own.
//!
//! Tether asks Telegram for news and never opens a door. Only the one account that was paired
//! counts; whatever anybody else writes to the bot is dropped. What is sent can be read by
//! Telegram, so the person chooses first whether a message says what Claude asks or only that
//! it asks.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::ask::{Answer, Ask, Way, FORM, PLAN, TERMINAL, UNREAD, WRITTEN};
use crate::desk::{Desk, Put, HERE};
use crate::shelf;
use crate::unseen::visible;

/// Who sits at the Mac answers there: the phone hears of what is still open after this long.
const PATIENCE: Duration = Duration::from_secs(20);
#[cfg(all(feature = "gui", target_os = "macos"))]
/// Without a key or the pointer for this long, nobody sits there: the phone hears at once.
const GONE_AFTER: f64 = 60.0;
/// What was put aside waits so many times longer before it goes to the phone.
const CALM: u32 = 6;
/// How long Telegram holds a question for news.
const POLL: u64 = 50;
/// Telegram takes 4096 characters; the rest of a message needs some.
const MOST_TEXT: usize = 3500;
const AFTER_ERROR: Duration = Duration::from_secs(15);

#[cfg(all(feature = "gui", target_os = "macos"))]
fn away_from_here() -> bool {
    crate::app::idle_seconds() >= GONE_AFTER
}

#[cfg(not(all(feature = "gui", target_os = "macos")))]
fn away_from_here() -> bool {
    false
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

#[derive(Clone, Serialize, Deserialize)]
struct Settings {
    token: String,
    bot: String,
    /// The Telegram account that is listened to. None until it is paired.
    person: Option<i64>,
    name: String,
    /// The whole question, or only that there is one.
    whole: bool,
}

/// What the window may know: never the token.
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct About {
    pub bot: Option<String>,
    pub person: Option<String>,
    pub whole: bool,
    /// Opens the bot on the phone and pairs it. Only while nobody is paired.
    pub link: Option<String>,
    pub problem: Option<String>,
}

// ---------------------------------------------------------------- the wire

/// Why something did not go through.
#[derive(Clone, Debug, PartialEq)]
pub struct No {
    why: String,
    /// Worth another try after this long. None: Telegram has understood it and does not want it.
    again: Option<Duration>,
}

impl No {
    fn later(why: impl Into<String>) -> No {
        No { why: why.into(), again: Some(AFTER_ERROR) }
    }
}

pub trait Wire: Send + Sync {
    /// `result` of the answer, or why not.
    fn call(&self, token: &str, method: &str, body: &Value, wait: u64) -> Result<Value, No>;
}

/// Through curl, like the updates. The token goes in through its input: arguments can be read
/// by every program on the computer.
pub struct Curl;

/// One line of a curl configuration.
fn quoted(name: &str, value: &str) -> String {
    let mut out = format!("{name} = \"");
    for c in value.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out + "\"\n"
}

impl Wire for Curl {
    fn call(&self, token: &str, method: &str, body: &Value, wait: u64) -> Result<Value, No> {
        let curl = |e: std::io::Error| No::later(format!("curl: {e}"));
        let mut cmd = Command::new("curl");
        // `-q` first: no settings of the person's own curl.
        cmd.args(["-q", "-sS", "--proto", "=https", "--connect-timeout", "15", "--max-filesize", "4000000", "--max-time", &(wait + 20).to_string(), "-K", "-"]);
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000);
        let mut child = cmd.spawn().map_err(curl)?;
        let said = quoted("url", &format!("https://api.telegram.org/bot{token}/{method}")) + &quoted("header", "Content-Type: application/json") + &quoted("data-raw", &body.to_string());
        child.stdin.take().ok_or(No::later("curl takes nothing"))?.write_all(said.as_bytes()).map_err(curl)?;
        let out = child.wait_with_output().map_err(curl)?;
        if !out.status.success() {
            return Err(No::later("Telegram cannot be reached."));
        }
        result(&out.stdout)
    }
}

fn result(answer: &[u8]) -> Result<Value, No> {
    let mut v: Value = serde_json::from_slice(answer).map_err(|_| No::later("Telegram gave an answer that makes no sense."))?;
    if v["ok"] == true {
        return Ok(v["result"].take());
    }
    let code = v["error_code"].as_i64();
    let again = match code {
        Some(429) => Some(Duration::from_secs(v["parameters"]["retry_after"].as_u64().unwrap_or(15).clamp(1, 3600))),
        Some(400 | 403) => None,
        _ => Some(AFTER_ERROR),
    };
    let why = match code {
        Some(403) => "Telegram does not let the bot write to you. Open the bot there and press Start.".into(),
        Some(401 | 404) => "Telegram does not know this bot. Its token may have been changed.".into(),
        Some(409) => "Another program reads the news of this bot. Give Tether a bot of its own.".into(),
        _ => format!("Telegram says: {}", v["description"].as_str().unwrap_or("no")),
    };
    Err(No { why, again })
}

/// "123456789:AAE…", as BotFather gives it.
fn is_token(t: &str) -> bool {
    t.split_once(':').is_some_and(|(id, key)| {
        (5..=20).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit()) && (20..=100).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    })
}

// ---------------------------------------------------------------- one question as a message

/// A question on the phone, and how far its answer is.
#[derive(Clone, Debug)]
struct Card {
    ask: Ask,
    message: i64,
    /// The question that is shown, when there are several.
    at: usize,
    picked: Vec<BTreeSet<usize>>,
    /// An answer is on its way: nothing else is said about it until that is over.
    going: bool,
    /// What was answered here, while it is not known yet whether Claude has taken it.
    sent: Option<String>,
    /// The message says that Claude has not.
    refused: bool,
}

#[derive(Debug, PartialEq)]
enum Tapped {
    /// Show it again: something was chosen.
    Again,
    Done(Chosen),
    /// A button that has no meaning here.
    Nothing,
}

#[derive(Debug, PartialEq)]
enum Chosen {
    Allow,
    Deny,
    Choose(BTreeMap<String, String>),
    /// One of its ways: what it is called there, and on its button.
    Way(String, String),
}

/// Each question: its text, whether more than one choice is fine, and the choices with what is said about them.
fn questions(ask: &Ask) -> Vec<(String, bool, Vec<(String, String)>)> {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    ask.input["questions"]
        .as_array()
        .map(|all| {
            all.iter()
                .map(|q| {
                    let options = q["options"].as_array().map(|o| o.iter().map(|o| (text(&o["label"]), [text(&o["description"]), text(&o["preview"])].iter().filter(|t| !t.is_empty()).cloned().collect::<Vec<_>>().join("\n"))).collect()).unwrap_or_default();
                    (text(&q["question"]), q["multiSelect"] == true, options)
                })
                .collect()
        })
        .unwrap_or_default()
}

fn folder(cwd: &str) -> &str {
    cwd.rsplit(['/', '\\']).find(|p| !p.is_empty()).unwrap_or(cwd)
}

/// Behind a folder: the paired machine it is on. Empty for this one.
fn on(label: &str) -> String {
    if label.is_empty() { String::new() } else { format!(" on {label}") }
}

fn wants(tool: &str) -> String {
    match tool {
        "Bash" | "PowerShell" => "Claude wants to run a command".into(),
        "Write" => "Claude wants to write a file".into(),
        "Edit" | "NotebookEdit" => "Claude wants to change a file".into(),
        "Read" => "Claude wants to read a file".into(),
        "AskUserQuestion" => "Claude has a question".into(),
        "ExitPlanMode" => "Claude has a plan for you to read".into(),
        WRITTEN => "Claude ended its answer with a question".into(),
        FORM => "A tool server asks you something".into(),
        t => format!("Claude wants to use {t}"),
    }
}

/// Everything a yes would allow.
fn details(ask: &Ask) -> String {
    let i = &ask.input;
    if let (FORM, Ok(form)) = (ask.tool.as_str(), serde_json::from_value::<crate::form::Form>(i.clone())) {
        return format!("{}:\n{}\n\nFill it in on the page of the session.", visible(&form.server), crate::form::words(&form));
    }
    let s = |k: &str| i[k].as_str();
    // What is asked for beside it: running outside the sandbox, for one.
    let more = |shown: &[&str]| -> String {
        let rest: Vec<String> = i.as_object().into_iter().flatten().filter(|(k, _)| !shown.contains(&k.as_str())).map(|(k, v)| format!("{k}: {v}")).collect();
        if rest.is_empty() { String::new() } else { format!("\n\n{}", rest.join("\n")) }
    };
    visible(&match (ask.tool.as_str(), s("command"), s("file_path"), s("content")) {
        ("Bash" | "PowerShell", Some(c), _, _) => c.to_string() + &more(&["command", "description"]),
        ("Write", _, Some(p), Some(c)) => format!("{p}\n\n{c}{}", more(&["file_path", "content"])),
        _ => serde_json::to_string_pretty(i).unwrap_or_default(),
    })
}

/// As much as a message takes, counted as Telegram does.
fn cut(s: &str) -> String {
    let mut left = MOST_TEXT;
    s.chars().take_while(|c| left.checked_sub(c.len_utf16()).map(|l| left = l).is_some()).collect()
}

fn fits(s: &str) -> bool {
    // Telegram counts as UTF-16 does.
    s.encode_utf16().count() <= MOST_TEXT
}

impl Card {
    fn new(ask: Ask) -> Card {
        let picked = vec![BTreeSet::new(); questions(&ask).len()];
        Card { ask, message: 0, at: 0, picked, going: false, sent: None, refused: false }
    }

    /// The text, and rows of buttons: what is on them and what they mean.
    fn show(&self, whole: bool) -> (String, Vec<Vec<(String, String)>>) {
        let mut head = visible(&format!("{}\nin {}{}", wants(&self.ask.tool), folder(&self.ask.cwd), on(&self.ask.label)));
        if !self.ask.agent.is_empty() {
            head += &visible(&format!("\nThis is its agent {}.", self.ask.agent));
        }
        let button = |w: &Way| vec![(visible(&w.label), format!("w{}", w.id))];
        let ways = &self.ask.ways;
        let there = "\n\nAnswer it on your computer.";
        if !whole {
            return ("Claude waits for an answer on your computer.".into(), Vec::new());
        }
        if self.ask.tool == PLAN && ways.is_empty() {
            return (head + there, Vec::new());
        }
        if self.ask.tool == WRITTEN {
            let Some((q, ..)) = questions(&self.ask).into_iter().next() else { return (head + there, Vec::new()) };
            // The whole answer: what a yes would allow may stand above the question, or in the code below it.
            let text = visible(&format!("{head}\n\n{}\n\n{REPLY}", self.ask.input["text"].as_str().unwrap_or(&q)));
            if fits(&text) {
                return (text, Vec::new());
            }
            let text = visible(&format!("{head}\n\n{q}\n\nThe answer that ends with it is too long to show here. Read it on your computer."));
            return (if fits(&text) { text } else { head + there }, Vec::new());
        }
        if self.ask.tool == "AskUserQuestion" {
            let all = questions(&self.ask);
            let Some((q, multi, options)) = all.get(self.at) else { return (head + there, Vec::new()) };
            // Every label is in the text too: a phone cuts what is long on a button.
            let list: String = options.iter().map(|(l, d)| if d.is_empty() { format!("\n\n• {l}") } else { format!("\n\n• {l}: {d}") }).collect();
            let count = if all.len() > 1 { format!(" ({} of {})", self.at + 1, all.len()) } else { String::new() };
            let text = format!("{head}{count}\n\n{q}{}{list}", if *multi { " (more than one is fine)" } else { "" });
            let last = ways.iter().filter(|w| w.id == TERMINAL).map(button);
            if options.is_empty() || options.iter().any(|(l, _)| l.is_empty()) || !fits(&text) {
                return (head + there, last.collect());
            }
            // Where one answer is all it wants, a reply can be that answer.
            let hint = Some(format!("{text}\n\n{REPLY}")).filter(|t| all.len() == 1 && fits(t));
            let on = |i: usize| self.picked[self.at].contains(&i);
            let mut rows: Vec<_> = options.iter().enumerate().map(|(i, (l, _))| vec![(if on(i) { format!("✓ {l}") } else { l.clone() }, format!("o{}.{i}", self.at))]).collect();
            if *multi && !self.picked[self.at].is_empty() {
                rows.push(vec![("Send".into(), format!("s{}", self.at))]);
            }
            rows.extend(last);
            return (hint.unwrap_or(text), rows);
        }
        if !ways.is_empty() {
            let mut text = format!("{head}\n\n{}", if self.ask.tool == PLAN { visible(self.ask.input["plan"].as_str().unwrap_or_default()) } else { details(&self.ask) });
            // A yes for more than this once says in full what it is for.
            for w in ways.iter().filter(|w| !w.what.is_empty()) {
                text += &visible(&format!("\n\n• {}: {}", w.label, w.what));
            }
            if self.ask.doubt {
                text += "\n\nClaude may take this answer in its terminal only. If so, you hear it here.";
            }
            if let Some(w) = ways.iter().find(|w| w.words) {
                text += &visible(&format!("\n\nReply to this message for \"{}\" with your own words.", w.label));
            }
            if self.ask.long || !fits(&text) {
                return (format!("{head}\n\nIt is too long to show here. Read it on your computer."), ways.iter().filter(|w| UNREAD.contains(&w.id.as_str())).map(button).collect());
            }
            return (text, ways.iter().map(button).collect());
        }
        let text = format!("{head}\n\n{}", details(&self.ask));
        if self.ask.long || !fits(&text) {
            // Nobody should say yes to what they cannot read. No is always safe.
            return (format!("{head}\n\nIt is too long to show here. Read it on your computer."), vec![vec![("No".into(), "n".into())]]);
        }
        (text, vec![vec![("Allow once".into(), "y".into()), ("No".into(), "n".into())]])
    }

    /// Whether a reply to its message can be an answer: only where the message shows what is asked.
    fn takes_words(&self) -> bool {
        let (text, buttons) = self.show(true);
        match self.ask.tool.as_str() {
            WRITTEN => text.ends_with(REPLY),
            "AskUserQuestion" => buttons.len() > 1 && questions(&self.ask).len() == 1,
            _ => !buttons.is_empty() && self.ask.ways.iter().any(|w| w.words),
        }
    }

    /// What such a reply means, and how the message says it.
    fn in_words(&self, text: &str) -> Option<(Answer, String)> {
        let said = format!("You said: {text}");
        Some(match (self.ask.tool.as_str(), questions(&self.ask).first(), self.ask.ways.iter().find(|w| w.words)) {
            (WRITTEN, Some((q, ..)), _) => (Answer::Words { text: text.into() }, format!("{q}\n\n{said}")),
            ("AskUserQuestion", Some((q, ..)), _) => (Answer::Choose { answers: BTreeMap::from([(q.clone(), text.into())]) }, format!("{q}\n\n{said}")),
            (_, _, Some(w)) => (Answer::Way { way: w.id.clone(), words: Some(text.into()) }, format!("{}: {text}", w.label)),
            _ => return None,
        })
    }

    /// A tap counts only on a button that the message has now.
    fn tap(&mut self, what: &str, whole: bool) -> Tapped {
        if !self.show(whole).1.iter().flatten().any(|(_, means)| means == what) {
            return Tapped::Nothing;
        }
        match what {
            "y" => return Tapped::Done(Chosen::Allow),
            "n" => return Tapped::Done(Chosen::Deny),
            _ => {}
        }
        if let Some(way) = what.strip_prefix('w').and_then(|id| self.ask.ways.iter().find(|w| w.id == id)) {
            return Tapped::Done(Chosen::Way(way.id.clone(), way.label.clone()));
        }
        let all = questions(&self.ask);
        let multi = all[self.at].1;
        if let Some(i) = what.strip_prefix('o').and_then(|r| r.split_once('.')).and_then(|(_, i)| i.parse::<usize>().ok()) {
            let picked = &mut self.picked[self.at];
            if !multi {
                *picked = BTreeSet::from([i]);
            } else if !picked.remove(&i) {
                picked.insert(i);
            }
            if multi {
                return Tapped::Again;
            }
        }
        self.at += 1;
        if self.at < all.len() {
            return Tapped::Again;
        }
        let answer = all.iter().zip(&self.picked).map(|((q, _, options), p)| (q.clone(), p.iter().map(|&i| options[i].0.as_str()).collect::<Vec<_>>().join(", ")));
        Tapped::Done(Chosen::Choose(answer.collect()))
    }
}

// ---------------------------------------------------------------- one that was put aside

/// Where a question lies, and the message that shows it. Kept in a file: after a restart the
/// same question is not sent again, and the buttons still work.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Sent {
    machine: String,
    uid: u64,
    at: u64,
    message: i64,
}

impl Sent {
    fn is(&self, p: &Put) -> bool {
        self.machine == p.machine && self.uid == p.asked.uid && self.at == p.asked.at
    }
}

/// The message that shows the question at the end of an answer. Kept in a file as well: its session
/// rests on while Tether starts anew, and a reply to the message still counts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Written {
    machine: String,
    answer: String,
    message: i64,
}

impl Written {
    fn is(&self, ask: &Ask) -> bool {
        self.machine == ask.machine && answer_of(ask) == Some(&self.answer)
    }
}

/// The name of the answer that a written question ends.
fn answer_of(ask: &Ask) -> Option<&str> {
    ask.input["answer"].as_str().filter(|_| ask.tool == WRITTEN)
}

/// Before each button of such a message. The message itself says which question it is.
const ASIDE: &str = "aside";
const REPLY: &str = "Reply to this message to answer in your own words.";

/// The text, and rows of buttons: what is on them and what they mean.
fn aside(p: &Put, whole: bool) -> (String, Vec<Vec<(String, String)>>) {
    if !whole {
        return ("A session has put a question aside for you. Answer it on your computer.".into(), Vec::new());
    }
    let q = &p.asked;
    let place = on(&p.label);
    let mut text = format!("{} · {} in {}{place}\nIt can wait.\n\n{}", q.id, q.by.title, folder(&q.project), q.ask);
    for (i, o) in q.options.iter().enumerate() {
        let best = if q.recommended == Some(i) { " (recommended)" } else { "" };
        text += &format!("\n\n• {}{best}{}{}", o.label, if o.what.is_empty() { "" } else { ": " }, o.what);
        if !best.is_empty() && !q.because.is_empty() {
            text += &format!("\n{}", q.because);
        }
    }
    for (i, step) in q.more.steps.iter().enumerate() {
        text += &format!("{}{}. {step}", if i == 0 { "\n\n" } else { "\n" }, i + 1);
    }
    let text = visible(&format!("{text}\n\n{REPLY}"));
    if !fits(&text) {
        return (format!("{} · A question in {}{place} is too long to show here. Read it on your computer.", q.id, folder(&q.project)), Vec::new());
    }
    let mut rows: Vec<_> = q.options.iter().enumerate().map(|(i, o)| vec![(o.label.clone(), format!("a{i}"))]).collect();
    if q.kind == shelf::Kind::Open {
        rows.push(vec![("Done".into(), "d".into())]);
    }
    rows.push(vec![("Don't answer".into(), "x".into())]);
    (text, rows)
}

/// What a button of it means, if it has this one.
fn aside_tapped(p: &Put, what: &str) -> Option<shelf::Answer> {
    if !aside(p, true).1.iter().flatten().any(|(_, means)| means == what) {
        return None;
    }
    Some(match what {
        "d" => shelf::Answer { done: true, ..Default::default() },
        "x" => shelf::Answer { dropped: true, ..Default::default() },
        a => shelf::Answer::choice(&p.asked.options.get(a.strip_prefix('a')?.parse::<usize>().ok()?)?.label),
    })
}

// ---------------------------------------------------------------- the bot

type OnChange = Box<dyn Fn() + Send + Sync>;

struct Inner {
    file: PathBuf,
    desk: Desk,
    wire: Box<dyn Wire>,
    /// Part of every button. A button of an earlier run would otherwise answer whatever has
    /// its number now.
    run: String,
    state: Mutex<State>,
    news: Condvar,
    /// Held while the settings change: two changes at once could bring back a token that was forgotten.
    change: Mutex<()>,
    changed: Mutex<Option<OnChange>>,
}

#[derive(Default)]
struct State {
    settings: Option<Settings>,
    /// Counts the changes of the settings: a thread of older ones ends.
    turn: u64,
    /// The word that pairs whoever sends it.
    code: String,
    /// Why no news come, and why the last message did not go out.
    problem: Option<String>,
    unsent: Option<String>,
    /// Something was asked or answered since the sender looked.
    dirty: bool,
    /// Not to be tried again before.
    waits: BTreeMap<u64, Instant>,
    /// Messages that still have to say how it ended: their number, the words, and when to try.
    closing: Vec<(i64, String, Instant)>,
    /// When each open question was first seen, by its number.
    since: BTreeMap<u64, Instant>,
    cards: BTreeMap<u64, Card>,
    /// What was put aside and is on the phone.
    aside: Vec<Sent>,
    /// Messages of those whose answer is on its way.
    aside_going: BTreeSet<i64>,
    /// Questions at the end of an answer that are on the phone.
    written: Vec<Written>,
    /// When the first look at the questions was.
    began: Option<Instant>,
    /// Not to be tried again before: machine, number and time of a question.
    aside_waits: BTreeMap<(String, u64, u64), Instant>,
    /// Something was put aside that is not on the phone yet.
    coming: bool,
}

#[derive(Clone)]
pub struct Bot(Arc<Inner>);

fn secret(bytes: usize) -> String {
    iroh::SecretKey::generate().to_bytes()[..bytes].iter().map(|b| format!("{b:02x}")).collect()
}

/// Beside the settings, as "telegram.sent.json".
const SENT: &str = "sent.json";
const ASKED: &str = "asked.json";

/// Changes a list, and the file it is kept in.
fn keep_list<T: Clone + PartialEq + Serialize>(all: &mut Vec<T>, file: &Path, f: impl FnOnce(&mut Vec<T>)) {
    let before = all.clone();
    f(all);
    if *all == before {
        return;
    }
    if all.is_empty() {
        let _ = std::fs::remove_file(file);
    } else if let Ok(b) = serde_json::to_vec(all) {
        // Without it a question comes twice after a restart, and no more.
        let _ = crate::peer::store::write_private(file, &b);
    }
}

/// What Telegram is asked to tell.
const NEWS: [&str; 3] = ["message", "edited_message", "callback_query"];

/// What to say of a message that is no answer: the person must not take it for one.
fn unread(u: &Value) -> Option<&'static str> {
    if let Some(m) = u["message"].as_object() {
        // Telegram's own words about the chat are no message of the person.
        let own = ["text", "pinned_message", "message_auto_delete_timer_changed"].iter().any(|k| m.contains_key(*k));
        return (!own).then_some("Tether reads only text here, so this went nowhere. Reply to the question with words.");
    }
    // A place that is shared moves on by itself.
    let words = u["edited_message"].as_object().is_some_and(|m| m.contains_key("text") || m.contains_key("caption"));
    words.then_some("A corrected message is not read. What you wrote first is what counted. If the question is still open, reply to it with a new message.")
}

impl Bot {
    pub fn new(dir: &Path, desk: Desk, wire: Box<dyn Wire>) -> Bot {
        let file = dir.join("telegram.json");
        let settings = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice::<Settings>(&b).ok());
        let aside = std::fs::read(file.with_extension(SENT)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let written = std::fs::read(file.with_extension(ASKED)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let state = State { settings, aside, written, code: secret(16), ..State::default() };
        Bot(Arc::new(Inner { file, desk, wire, run: secret(4), state: Mutex::new(state), news: Condvar::new(), change: Mutex::new(()), changed: Mutex::new(None) }))
    }

    pub fn on_change(&self, f: impl Fn() + Send + Sync + 'static) {
        *lock(&self.0.changed) = Some(Box::new(f));
    }

    pub fn about(&self) -> About {
        let s = lock(&self.0.state);
        let Some(set) = &s.settings else { return About::default() };
        About {
            bot: Some(set.bot.clone()),
            person: set.person.map(|_| set.name.clone()),
            whole: set.whole,
            link: set.person.is_none().then(|| format!("https://t.me/{}?start={}", set.bot, s.code)),
            problem: s.problem.clone().or_else(|| s.unsent.clone()),
        }
    }

    fn keep(&self, new: Option<Settings>) -> Result<(), String> {
        match &new {
            Some(s) => crate::peer::store::write_private(&self.0.file, &serde_json::to_vec(s).map_err(|e| e.to_string())?)?,
            None => match std::fs::remove_file(&self.0.file) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
                _ => {}
            },
        }
        let mut s = lock(&self.0.state);
        s.settings = new;
        Ok(())
    }

    fn keep_aside(&self, f: impl FnOnce(&mut Vec<Sent>)) {
        keep_list(&mut lock(&self.0.state).aside, &self.0.file.with_extension(SENT), f);
    }

    fn keep_written(&self, f: impl FnOnce(&mut Vec<Written>)) {
        keep_list(&mut lock(&self.0.state).written, &self.0.file.with_extension(ASKED), f);
    }

    fn told(&self) {
        if let Some(f) = &*lock(&self.0.changed) {
            f();
        }
    }

    /// Takes a new bot. Who had been paired with the old one is not paired with this one.
    pub fn set_up(&self, token: &str, whole: bool) -> Result<About, String> {
        let token = token.trim();
        if !is_token(token) {
            return Err("This is not the token of a bot. BotFather gives you one like 123456789:AAE…".into());
        }
        let me = self.0.wire.call(token, "getMe", &json!({}), 0).map_err(|no| no.why)?;
        let bot = me["username"].as_str().filter(|n| n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')).ok_or("Telegram did not say the bot's name.")?;
        let _one = lock(&self.0.change);
        self.fresh();
        self.keep_aside(|all| all.clear());
        self.keep_written(|all| all.clear());
        let kept = self.keep(Some(Settings { token: token.into(), bot: bot.into(), person: None, name: String::new(), whole }));
        // Also when it failed: then with the bot before.
        self.start();
        kept?;
        Ok(self.about())
    }

    pub fn show_whole(&self, whole: bool) -> Result<About, String> {
        let _one = lock(&self.0.change);
        let old = lock(&self.0.state).settings.clone().ok_or("There is no bot.")?;
        self.keep(Some(Settings { whole, ..old }))?;
        Ok(self.about())
    }

    /// Forgets the bot and its token.
    pub fn forget(&self) -> Result<(), String> {
        let _one = lock(&self.0.change);
        self.keep(None)?;
        self.fresh();
        self.keep_aside(|all| all.clear());
        self.keep_written(|all| all.clear());
        Ok(())
    }

    /// Ends the threads of the settings before.
    fn fresh(&self) -> u64 {
        let mut s = lock(&self.0.state);
        s.turn += 1;
        s.code = secret(16);
        (s.problem, s.unsent) = (None, None);
        s.cards.clear();
        s.waits.clear();
        s.closing.clear();
        s.aside_waits.clear();
        self.0.news.notify_all();
        s.turn
    }

    /// Something was asked or answered on the computer.
    pub fn look(&self) {
        // Under the lock, or it would be missed while the sender talks to Telegram.
        lock(&self.0.state).dirty = true;
        self.0.news.notify_all();
    }

    /// Listens and sends, if there is a bot.
    pub fn start(&self) {
        let turn = self.fresh();
        if lock(&self.0.state).settings.is_none() {
            return;
        }
        let (a, b) = (self.clone(), self.clone());
        std::thread::spawn(move || a.listen(turn));
        std::thread::spawn(move || b.send(turn));
    }

    fn settings(&self, turn: u64) -> Option<Settings> {
        let s = lock(&self.0.state);
        (s.turn == turn).then(|| s.settings.clone()).flatten()
    }

    fn listen(&self, turn: u64) {
        let mut next = 0i64;
        while let Some(set) = self.settings(turn) {
            let body = json!({ "offset": next, "timeout": POLL, "allowed_updates": NEWS });
            let got = self.0.wire.call(&set.token, "getUpdates", &body, POLL);
            let problem = got.as_ref().err().map(|no| no.why.clone());
            {
                let mut s = lock(&self.0.state);
                if s.turn != turn {
                    return;
                }
                let new = s.problem != problem;
                s.problem = problem;
                drop(s);
                if new {
                    self.told();
                }
            }
            let got = match got {
                Ok(got) => got,
                Err(no) => {
                    std::thread::sleep(no.again.unwrap_or(AFTER_ERROR));
                    continue;
                }
            };
            for u in got.as_array().into_iter().flatten() {
                next = next.max(u["update_id"].as_i64().unwrap_or(0) + 1);
                self.update(turn, u);
            }
        }
    }

    fn update(&self, turn: u64, u: &Value) {
        let Some(set) = self.settings(turn) else { return };
        if let Some(why) = unread(u) {
            let of = if u["message"].is_object() { &u["message"] } else { &u["edited_message"] };
            if set.person.is_some_and(|id| of["from"]["id"].as_i64() == Some(id) && of["chat"]["id"].as_i64() == Some(id)) {
                self.say(&set, why);
            }
            return;
        }
        if let Some(text) = u["message"]["text"].as_str() {
            let (from, chat) = (&u["message"]["from"], &u["message"]["chat"]);
            // A group would let others read along.
            let Some(id) = from["id"].as_i64().filter(|id| chat["id"].as_i64() == Some(*id)) else { return };
            let code = lock(&self.0.state).code.clone();
            if set.person.is_none() && text.strip_prefix("/start ").is_some_and(|c| c.trim() == code) {
                let name = from["first_name"].as_str().unwrap_or("you").chars().take(60).collect();
                let kept = {
                    let _one = lock(&self.0.change);
                    // As they are now: the bot may have been changed or forgotten meanwhile.
                    self.settings(turn).is_some_and(|now| self.keep(Some(Settings { person: Some(id), name, ..now })).is_ok())
                };
                if kept {
                    // It has done its work: whoever finds the link later is not let in.
                    lock(&self.0.state).code = secret(16);
                    let _ = self.0.wire.call(&set.token, "sendMessage", &json!({ "chat_id": id, "text": "This is Tether. When Claude needs you and you are not at your computer, you hear it here." }), 0);
                    self.told();
                    self.look();
                }
            } else if set.person == Some(id) && !text.starts_with("/start") {
                let done = match u["message"]["reply_to_message"]["message_id"].as_i64() {
                    Some(to) => self.replied(turn, &set, to, text),
                    // It went nowhere: the person must not take it for an answer.
                    None => Err("Reply to the question itself, so that it is clear which one you mean.".into()),
                };
                if let Err(why) = done {
                    self.say(&set, &why);
                }
            }
            return;
        }
        let tap = &u["callback_query"];
        let Some(tap_id) = tap["id"].as_str() else { return };
        if set.person.is_none() || tap["from"]["id"].as_i64() != set.person {
            return;
        }
        let said = self.tapped(turn, &set, tap["message"]["message_id"].as_i64().unwrap_or(0), tap["data"].as_str().unwrap_or_default());
        let shown = self.0.wire.call(&set.token, "answerCallbackQuery", &json!({ "callback_query_id": tap_id, "text": said }), 0);
        // A tap that lay there while Tether was away is too old for that: Telegram refuses it.
        if !said.is_empty() && shown.is_err_and(|no| no.again.is_none()) {
            self.say(&set, &said);
        }
    }

    fn say(&self, set: &Settings, text: &str) {
        let _ = self.0.wire.call(&set.token, "sendMessage", &json!({ "chat_id": set.person, "text": text }), 0);
    }

    /// The question that this message shows, if it still waits. An error: nobody knows, because its
    /// machine has said nothing since Tether started.
    fn aside_of(&self, message: i64) -> Result<Option<Put>, String> {
        let Some(sent) = lock(&self.0.state).aside.iter().find(|s| s.message == message).cloned() else { return Ok(None) };
        let desk = &self.0.desk;
        if desk.find(&sent.machine, sent.uid, sent.at).is_err() && !desk.look(&sent.machine) {
            return Err("The computer that asks this cannot be reached now, so your answer did not go through. Try again later.".into());
        }
        Ok(desk.waiting().into_iter().find(|p| sent.is(p)))
    }

    /// The person's own words for the question of this message.
    fn replied(&self, turn: u64, set: &Settings, message: i64, text: &str) -> Result<(), String> {
        const NOT: &str = "This question does not take an answer here. Look at your computer.";
        if !set.whole {
            // The person has not read here what is asked.
            return Err(NOT.into());
        }
        if let Some(p) = self.aside_of(message)? {
            // Only where the message shows the question.
            if aside(&p, true).1.is_empty() {
                return Err(NOT.into());
            }
            return self.settle(turn, set, message, &p, shelf::Answer::words(text)).map(|_| ());
        }
        // One that stops a session, where one answer is all it wants.
        let text = text.trim();
        let one = {
            let mut s = lock(&self.0.state);
            let card = s.cards.values_mut().find(|c| c.message == message && !c.going && c.sent.is_none() && c.takes_words());
            card.and_then(|c| c.in_words(text).inspect(|_| c.going = true).map(|a| (c.ask.id, a)))
        };
        let Some((id, (answer, said))) = one else { return Err(NOT.into()) };
        let said = self.go(id, &answer, &said)?;
        self.close(turn, set, message, &said);
        Ok(())
    }

    /// Gives an answer of the person, whose card says already that it is `going`. After an error
    /// the card stands as before; when the question is gone, the sender closes it. `said` is how the
    /// message tells it, and comes back as it can be told now.
    fn go(&self, id: u64, answer: &Answer, said: &str) -> Result<String, String> {
        let done = self.0.desk.answer_ask(id, answer);
        let follows = done.is_ok() && self.0.desk.asks().iter().any(|a| a.id == id && a.sent.is_some());
        let mut s = lock(&self.0.state);
        if let (true, Some(card)) = (follows, s.cards.get_mut(&id)) {
            // Whether Claude has taken it shows in a moment: the sender says it then.
            (card.going, card.sent) = (false, Some(said.into()));
            s.dirty = true;
            self.0.news.notify_all();
            return Ok(format!("Sent. {said}"));
        }
        if done.is_ok() {
            // Whoever gave the answer says so in the message: the sender has nothing to add.
            let message = s.cards.remove(&id).map(|c| c.message);
            keep_list(&mut s.written, &self.0.file.with_extension(ASKED), |all| all.retain(|w| Some(w.message) != message));
        } else if let Some(card) = s.cards.get_mut(&id) {
            card.going = false;
            s.dirty = true;
            self.0.news.notify_all();
        }
        done.map(|()| said.into())
    }

    /// Answers what was put aside, and the message says so.
    fn settle(&self, turn: u64, set: &Settings, message: i64, p: &Put, answer: shelf::Answer) -> Result<String, String> {
        let said = Some(&answer).map(|a| match (a.dropped, a.done) {
            (true, _) => "You did not want to answer this.".to_string(),
            (_, true) => "You said: Done".into(),
            _ => format!("You said: {}", a.choice.as_deref().unwrap_or(a.comment.trim())),
        });
        // Until that is over the sender leaves it alone: it would send it once more, or say that it
        // was answered elsewhere.
        if !lock(&self.0.state).aside_going.insert(message) {
            return Err("Your answer is on its way.".into());
        }
        let done = self.0.desk.answer(&p.machine, p.asked.uid, p.asked.at, answer);
        if done.is_ok() {
            self.keep_aside(|all| all.retain(|s| s.message != message));
        }
        lock(&self.0.state).aside_going.remove(&message);
        if let Err(why) = done {
            // If somebody else was first, the sender closes it with what they said.
            self.look();
            return Err(why);
        }
        let said = said.unwrap_or_default();
        self.close(turn, set, message, &format!("{}: {}\n\n{said}", p.asked.id, p.asked.ask));
        Ok(said)
    }

    /// What the phone says to it.
    fn tapped(&self, turn: u64, set: &Settings, message: i64, data: &str) -> String {
        const OLD: &str = "This button does nothing any more. Look at your computer.";
        const AGAIN: &str = "That did not go through. Tap again.";
        if let Some(what) = data.strip_prefix(ASIDE) {
            let p = match self.aside_of(message) {
                Ok(Some(p)) => p,
                Ok(None) => {
                    self.look();
                    return OLD.into();
                }
                Err(why) => return why,
            };
            let Some(answer) = aside_tapped(&p, what.trim()).filter(|_| set.whole) else { return OLD.into() };
            return self.settle(turn, set, message, &p, answer).unwrap_or_else(|why| why).chars().take(190).collect();
        }
        let mut parts = data.splitn(3, ' ');
        let (run, id, what) = (parts.next(), parts.next().and_then(|i| i.parse::<u64>().ok()), parts.next());
        let (Some(id), Some(what), true) = (id, what, run == Some(self.0.run.as_str())) else { return OLD.into() };
        let (tapped, before, mut body) = {
            let mut s = lock(&self.0.state);
            if s.turn != turn {
                return OLD.into();
            }
            let Some(card) = s.cards.get_mut(&id) else { return OLD.into() };
            if card.going || card.sent.is_some() {
                return "Your answer is on its way.".into();
            }
            let before = card.clone();
            let tapped = card.tap(what, set.whole);
            if let Tapped::Done(_) = tapped {
                // Until it has arrived the phone shows what it showed.
                *card = Card { going: true, ..before.clone() };
            }
            (tapped, before, self.body(card, set))
        };
        let answer = match tapped {
            Tapped::Done(answer) => answer,
            tapped => {
                body["message_id"] = json!(message);
                let shown = self.0.wire.call(&set.token, "editMessageText", &body, 0);
                if tapped == Tapped::Nothing {
                    // The phone showed something older; now it shows what holds.
                    return AGAIN.into();
                }
                if shown.is_ok() {
                    return String::new();
                }
                // What is chosen is never more than what the phone shows.
                if let Some(card) = lock(&self.0.state).cards.get_mut(&id) {
                    (card.at, card.picked) = (before.at, before.picked);
                }
                return AGAIN.into();
            }
        };
        let (answer, words) = match answer {
            Chosen::Allow => (Answer::Allow, "Allowed once.".to_string()),
            Chosen::Choose(answers) => (Answer::Choose { answers: answers.clone() }, format!("You said: {}", answers.into_values().collect::<Vec<_>>().join("; "))),
            Chosen::Deny => (Answer::Deny, "You said no.".to_string()),
            Chosen::Way(way, _) if way == TERMINAL => (Answer::Way { way, words: None }, "Answer it in its terminal, on your computer.".to_string()),
            Chosen::Way(way, label) => (Answer::Way { way, words: None }, format!("You said: {label}")),
        };
        let words = match self.go(id, &answer, &words) {
            Ok(words) => {
                self.close(turn, set, message, &words);
                words
            }
            Err(why) => why,
        };
        words.chars().take(190).collect()
    }

    /// The message says how it ended, and its buttons go.
    fn close(&self, turn: u64, set: &Settings, message: i64, words: &str) {
        self.keep_written(|all| all.retain(|w| w.message != message));
        // What it was to say before is old now.
        lock(&self.0.state).closing.retain(|c| c.0 != message);
        let words = cut(words);
        let sent = self.0.wire.call(&set.token, "editMessageText", &json!({ "chat_id": set.person, "message_id": message, "text": words }), 0);
        if let Err(No { again: Some(after), .. }) = sent {
            let mut s = lock(&self.0.state);
            if s.turn == turn {
                s.closing.push((message, words, Instant::now() + after));
                s.dirty = true;
                self.0.news.notify_all();
            }
        }
    }

    fn body(&self, card: &Card, set: &Settings) -> Value {
        let (text, rows) = card.show(set.whole);
        let rows: Vec<Vec<Value>> = rows.iter().map(|r| r.iter().map(|(label, means)| json!({ "text": label, "callback_data": format!("{} {} {means}", self.0.run, card.ask.id) })).collect()).collect();
        // No markup language: a command may hold every sign there is.
        json!({ "chat_id": set.person, "text": text, "reply_markup": { "inline_keyboard": rows }, "link_preview_options": { "is_disabled": true } })
    }

    fn send(&self, turn: u64) {
        while self.settings(turn).is_some() {
            lock(&self.0.state).dirty = false;
            // Not right after the start: what is open must have had time to be heard of.
            let settled = lock(&self.0.state).began.is_some_and(|b| b.elapsed() >= PATIENCE);
            // Of another machine nobody knows here whether somebody sits at it.
            self.rounds(turn, if settled && away_from_here() { Duration::ZERO } else { PATIENCE }, PATIENCE);
            let s = lock(&self.0.state);
            if s.turn != turn {
                return;
            }
            if s.dirty && s.closing.is_empty() {
                continue;
            }
            // A message of the time before is closed once its question had time to come back.
            let early = !s.written.is_empty() && s.began.is_none_or(|b| b.elapsed() < PATIENCE * 2);
            // Without a question there is nothing to look at until one comes.
            let wait = match (s.since.is_empty() && s.closing.is_empty() && !early, s.coming) {
                (false, _) => Duration::from_secs(2),
                (_, true) => Duration::from_secs(10),
                _ => Duration::from_secs(600),
            };
            drop(self.0.news.wait_timeout(s, wait));
        }
    }

    #[cfg(test)]
    fn round(&self, turn: u64, patience: Duration) {
        self.rounds(turn, patience, patience);
    }

    /// Sends what has been open for long enough, and closes what was answered elsewhere. `patience`
    /// is for what this computer asks, `far` for the paired ones.
    fn rounds(&self, turn: u64, patience: Duration, far: Duration) {
        let long = |machine: &str| if machine == HERE { patience } else { far };
        // The settings again before each message: the person may have changed what goes out.
        let paired = || self.settings(turn).filter(|s| s.person.is_some());
        if paired().is_none() {
            return;
        }
        let open = self.0.desk.asks();
        let (due, gone, anew) = {
            let mut s = lock(&self.0.state);
            if s.turn != turn {
                return;
            }
            let now = Instant::now();
            let there = |id: &u64| open.iter().any(|a| a.id == *id);
            // What cannot be answered now is not sent either, and its message stays as it is.
            let near = || open.iter().filter(|a| !a.away);
            s.since.retain(|id, _| near().any(|a| a.id == *id));
            s.waits.retain(|id, _| there(id));
            let began = *s.began.get_or_insert(now);
            for a in near() {
                s.since.entry(a.id).or_insert(now);
                // Sent before Tether started anew: that message is still the one.
                if let Some(message) = s.written.iter().find(|w| w.is(a)).map(|w| w.message) {
                    s.cards.entry(a.id).or_insert_with(|| Card { message, ..Card::new(a.clone()) });
                }
            }
            let due: Vec<Ask> = near().filter(|a| a.sent.is_none() && !s.cards.contains_key(&a.id) && now.duration_since(s.since[&a.id]) >= long(&a.machine) && s.waits.get(&a.id).is_none_or(|w| *w <= now)).cloned().collect();
            // Also one that was answered elsewhere, and may still be taken or not.
            let elsewhere = |id: &u64| open.iter().any(|a| a.id == *id && a.sent.is_some());
            let old: Vec<u64> = s.cards.iter().filter(|(id, c)| !c.going && (!there(id) || (c.sent.is_none() && elsewhere(id)))).map(|(id, _)| *id).collect();
            // Of another machine it is not known here how it ended: it may be gone with its session.
            let words = |c: &Card| match &c.sent {
                Some(said) if !c.refused => format!("Answered. {said}"),
                _ if there(&c.ask.id) => "Somebody has sent an answer from a computer.".into(),
                _ if c.ask.machine == HERE => "Answered on your computer.".into(),
                _ => "It is answered, or over.".to_string(),
            };
            let mut gone: Vec<(i64, String)> = old.iter().filter_map(|id| s.cards.remove(id)).map(|c| (c.message, words(&c))).collect();
            let mut anew = Vec::new();
            for a in near() {
                let Some(c) = s.cards.get_mut(&a.id).filter(|c| !c.going && c.ask.turn != a.turn) else { continue };
                c.ask = a.clone();
                match &c.sent {
                    Some(said) if a.ignored && !c.refused => {
                        c.refused = true;
                        gone.push((c.message, format!("Claude did not take your answer and still asks. Answer it in its terminal, on your computer.\n\n{said}")));
                    }
                    Some(_) => {}
                    None if c.message != 0 => anew.push(c.clone()),
                    None => {}
                }
            }
            let (ready, rest) = std::mem::take(&mut s.closing).into_iter().partition(|c| c.2 <= now);
            s.closing = rest;
            gone.extend(ready.into_iter().map(|c| (c.0, c.1)));
            if now.duration_since(began) >= far {
                // Its session went on or ended while Tether was away. Of a machine that has said nothing
                // since then nobody knows that, and a card is there while an answer is on its way.
                let over = s.written.iter().filter(|w| !open.iter().any(|a| w.is(a)) && self.0.desk.knows(&w.machine));
                let over = over.filter(|w| !s.cards.values().any(|c| c.message == w.message) && !gone.iter().any(|g| g.0 == w.message));
                let over: Vec<_> = over.map(|w| (w.message, "This question is over.".to_string())).collect();
                gone.extend(over);
            }
            (due, gone, anew)
        };
        for card in anew {
            let Some(set) = paired() else { return };
            let mut body = self.body(&card, &set);
            body["message_id"] = json!(card.message);
            let _ = self.0.wire.call(&set.token, "editMessageText", &body, 0);
        }
        for (message, words) in gone {
            let Some(set) = paired() else { return };
            self.close(turn, &set, message, &words);
        }
        for ask in due {
            let Some(set) = paired() else { return };
            let written = answer_of(&ask).map(|a| Written { machine: ask.machine.clone(), answer: a.into(), message: 0 });
            let (id, card) = (ask.id, Card::new(ask));
            let body = self.body(&card, &set);
            // Before it is sent: a tap can come back faster than the answer to the sending.
            lock(&self.0.state).cards.insert(id, card);
            let sent = self.0.wire.call(&set.token, "sendMessage", &body, 0);
            let mut s = lock(&self.0.state);
            if s.turn != turn {
                // This card belongs to a bot that is gone.
                s.cards.remove(&id);
                return;
            }
            let unsent = sent.as_ref().err().map(|no| no.why.clone());
            match sent {
                Ok(sent) => {
                    let message = sent["message_id"].as_i64().unwrap_or(0);
                    if let Some(card) = s.cards.get_mut(&id) {
                        card.message = message;
                        if let Some(written) = written {
                            keep_list(&mut s.written, &self.0.file.with_extension(ASKED), |all| all.push(Written { message, ..written }));
                        }
                    }
                }
                // The next question is tried all the same.
                Err(no) => {
                    s.cards.remove(&id);
                    s.waits.insert(id, Instant::now() + no.again.unwrap_or(Duration::from_secs(600)));
                }
            }
            let new = s.unsent != unsent;
            s.unsent = unsent;
            drop(s);
            if new {
                self.told();
            }
        }
        self.round_aside(turn, patience * CALM, far * CALM);
    }

    /// The same for what was put aside.
    fn round_aside(&self, turn: u64, patience: Duration, far: Duration) {
        let paired = || self.settings(turn).filter(|s| s.person.is_some());
        // In this order: one that is answered meanwhile is not taken for one that was never sent.
        let there = lock(&self.0.state).aside.clone();
        let waiting = self.0.desk.waiting();
        for s in there.iter().filter(|s| !waiting.iter().any(|p| s.is(p))) {
            let words = match self.0.desk.find(&s.machine, s.uid, s.at) {
                // That machine has not been heard since the start.
                Err(()) => continue,
                Ok(Some(q)) => format!("{}: {}\n\n{}", q.id, q.ask, if q.withdrawn_now() { q.ended() } else { format!("Answered on your computer: {}", q.ended()) }),
                Ok(None) => "This question is over.".into(),
            };
            {
                let now = lock(&self.0.state);
                if now.aside_going.contains(&s.message) || !now.aside.contains(s) {
                    continue;
                }
            }
            let Some(set) = paired() else { return };
            // What it asked is not told where only that it asks was.
            self.close(turn, &set, s.message, if set.whole { &words } else { "Answered on your computer." });
            self.keep_aside(|all| all.retain(|o| o != s));
        }
        let mut coming = false;
        for p in waiting.iter().filter(|p| !there.iter().any(|s| s.is(p))) {
            let key = (p.machine.clone(), p.asked.uid, p.asked.at);
            let early = shelf::now().saturating_sub(p.asked.at) < (if p.machine == HERE { patience } else { far }).as_millis() as u64;
            if early || lock(&self.0.state).aside_waits.get(&key).is_some_and(|w| *w > Instant::now()) {
                coming = true;
                continue;
            }
            let Some(set) = paired() else { return };
            let (text, rows) = aside(p, set.whole);
            let rows: Vec<Vec<Value>> = rows.iter().map(|r| r.iter().map(|(label, means)| json!({ "text": label, "callback_data": format!("{ASIDE} {means}") })).collect()).collect();
            let body = json!({ "chat_id": set.person, "text": text, "reply_markup": { "inline_keyboard": rows }, "link_preview_options": { "is_disabled": true } });
            let sent = self.0.wire.call(&set.token, "sendMessage", &body, 0);
            if self.settings(turn).is_none() {
                return;
            }
            let unsent = sent.as_ref().err().map(|no| no.why.clone());
            match sent {
                Ok(sent) => self.keep_aside(|all| all.push(Sent { machine: key.0, uid: key.1, at: key.2, message: sent["message_id"].as_i64().unwrap_or(0) })),
                Err(no) => {
                    coming = true;
                    lock(&self.0.state).aside_waits.insert(key, Instant::now() + no.again.unwrap_or(Duration::from_secs(600)));
                }
            }
            let new = std::mem::replace(&mut lock(&self.0.state).unsent, unsent.clone()) != unsent;
            if new {
                self.told();
            }
        }
        lock(&self.0.state).coming = coming;
    }
}

#[cfg(feature = "gui")]
pub mod commands {
    use tauri::{AppHandle, Manager};

    use super::{About, Bot};

    /// Off the main thread: Telegram may take its time.
    async fn with(app: AppHandle, f: impl FnOnce(&Bot) -> Result<About, String> + Send + 'static) -> Result<About, String> {
        tauri::async_runtime::spawn_blocking(move || f(&*app.try_state::<Bot>().ok_or("This is not possible on this computer yet.")?)).await.map_err(|e| e.to_string())?
    }

    #[tauri::command]
    pub async fn telegram_about(app: AppHandle) -> Result<About, String> {
        with(app, |b| Ok(b.about())).await
    }

    #[tauri::command]
    pub async fn telegram_set_up(app: AppHandle, token: String, whole: bool) -> Result<About, String> {
        with(app, move |b| b.set_up(&token, whole)).await
    }

    #[tauri::command]
    pub async fn telegram_show_whole(app: AppHandle, whole: bool) -> Result<About, String> {
        with(app, move |b| b.show_whole(whole)).await
    }

    #[tauri::command]
    pub async fn telegram_forget(app: AppHandle) -> Result<About, String> {
        with(app, |b| b.forget().map(|()| b.about())).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pty::PtyManager;

    const TOKEN: &str = "123456789:AAEabcdefghijklmnopqrstuvwxyz012345";

    fn ask(tool: &str, input: Value) -> Ask {
        Ask { id: 7, tab: None, session: "s".into(), cwd: "/w/shop".into(), tool: tool.into(), input, at: 0, machine: HERE.into(), label: String::new(), ..Ask::default() }
    }

    fn q(question: &str, multi: bool, labels: &[&str]) -> Value {
        json!({ "question": question, "multiSelect": multi, "options": labels.iter().map(|l| json!({ "label": l, "description": "" })).collect::<Vec<_>>() })
    }

    #[test]
    fn a_yes_is_offered_only_for_what_can_be_read_in_full() {
        let means = |c: &Card, whole| c.show(whole).1.into_iter().flatten().map(|b| b.1).collect::<Vec<_>>();
        let c = Card::new(ask("Bash", json!({ "command": "rm -r build", "description": "d" })));
        assert!(c.show(true).0.contains("rm -r build") && c.show(true).0.contains("in shop"));
        assert_eq!(means(&c, true), ["y", "n"]);
        assert_eq!(c.show(false), ("Claude waits for an answer on your computer.".into(), vec![]), "nothing of it goes out");
        let c = Card::new(ask("Bash", json!({ "command": "sleep 9", "run_in_background": true })));
        assert!(c.show(true).0.contains("run_in_background: true"));
        let c = Card::new(ask("Bash", json!({ "command": "a\u{202e}b\u{a0}c\n\td\u{e0100}" })));
        assert!(c.show(true).0.ends_with("a<U+202E>b<U+00A0>c\n\td<U+E0100>"));
        assert_eq!((cut("ab"), cut(&"🙂".repeat(4000)).encode_utf16().count()), ("ab".into(), MOST_TEXT));
        let mut c = Card::new(ask("Bash", json!({ "command": "🙂".repeat(1800) })));
        assert_eq!(means(&c, true), ["n"]);
        assert_eq!(c.tap("y", true), Tapped::Nothing, "a button it does not have");
        assert_eq!(c.tap("n", true), Tapped::Done(Chosen::Deny));
        assert!(means(&Card::new(ask("ExitPlanMode", json!({ "plan": "p" }))), true).is_empty());
        assert!(means(&Card::new(ask("AskUserQuestion", json!({}))), true).is_empty());
    }

    fn way(id: &str, label: &str, what: &str, words: bool) -> Way {
        Way { id: id.into(), label: label.into(), what: what.into(), words, main: false }
    }

    #[test]
    fn a_card_with_ways_has_a_button_for_each_and_says_what_it_allows() {
        let means = |c: &Card| c.show(true).1.into_iter().flatten().map(|b| b.1).collect::<Vec<_>>();
        let all = || vec![way("yes", "Allow once", "", false), way("always:0", "Yes, and always allow this", "Bash(npm run *)", false), way("no", "No", "", true), way(TERMINAL, "Answer in the terminal", "", false)];
        let mut c = Card::new(Ask { ways: all(), agent: "Explore".into(), ..ask("Bash", json!({ "command": "npm run x" })) });
        assert_eq!(means(&c), ["wyes", "walways:0", "wno", "wterminal"]);
        assert!(["npm run x", "Bash(npm run *)", "agent Explore", "Reply to this message"].iter().all(|t| c.show(true).0.contains(t)));
        assert!(c.show(false).1.is_empty(), "nothing of it goes out");
        assert_eq!(c.tap("walways:0", true), Tapped::Done(Chosen::Way("always:0".into(), "Yes, and always allow this".into())));
        assert_eq!((c.tap("walways:1", true), c.tap("y", true)), (Tapped::Nothing, Tapped::Nothing));
        assert!(c.takes_words() && matches!(c.in_words("later"), Some((Answer::Way { way, words: Some(w) }, _)) if way == "no" && w == "later"));

        let plan = |text: String| Card::new(Ask { ways: vec![way("plan-ask", "Start, ask me before edits", "", false), way("keep", "Keep planning", "", true), way(TERMINAL, "Answer in the terminal", "", false)], ..ask(PLAN, json!({ "plan": text })) });
        assert!(plan("1. Dig".into()).show(true).0.contains("1. Dig"));
        assert_eq!(means(&plan("1. Dig".into())), ["wplan-ask", "wkeep", "wterminal"]);
        assert_eq!(means(&plan("x".repeat(MOST_TEXT))), ["wkeep", "wterminal"], "nobody starts a part of a plan");
        let mut c = Card::new(Ask { ways: vec![way(TERMINAL, "Answer in the terminal", "", false)], ..ask("AskUserQuestion", json!({ "questions": [q("Which?", false, &["a"])] })) });
        assert_eq!(means(&c), ["o0.0", "wterminal"]);
        assert!(c.takes_words());
        assert_eq!(c.tap("wterminal", true), Tapped::Done(Chosen::Way(TERMINAL.into(), "Answer in the terminal".into())));
    }

    #[test]
    fn a_message_says_answered_only_when_claude_has_stopped_asking() {
        let dir = std::env::temp_dir().join(format!("tether-telegram-sent-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (ptys, fake) = (PtyManager::default(), Fake::default());
        let asks = ptys.asks().clone();
        let now = Arc::new(Mutex::new(crate::ask::Look { asks: Some(true), left: 0 }));
        let n = Arc::clone(&now);
        asks.on_look(move |_| *lock(&n));
        asks.listen(&dir, "k".into()).unwrap();
        let bot = Bot::new(&dir, Desk::new(ptys), Box::new(fake.clone()));
        let code = bot.set_up(TOKEN, true).unwrap().link.unwrap().split_once("start=").unwrap().1.to_string();
        let turn = lock(&bot.0.state).turn;
        bot.update(turn, &message(5, 5, &format!("/start {code}")));
        // The bot's own sender runs beside this, so each word is waited for.
        let until = |text: &str| {
            for _ in 0..300 {
                if fake.last("editMessageText")["text"].as_str().is_some_and(|t| t.starts_with(text)) {
                    return;
                }
                bot.round(turn, Duration::ZERO);
                std::thread::sleep(Duration::from_millis(20));
            }
            panic!("not {text:?} but {}", fake.last("editMessageText"));
        };
        for (command, taken) in [("ls", true), ("rm -rf /w", false)] {
            *lock(&now) = crate::ask::Look { asks: Some(true), left: 0 };
            let d = dir.clone();
            let hook = json!({ "session_id": "s", "cwd": "/w", "tool_name": "Bash", "tool_input": { "command": command } }).to_string();
            let helper = std::thread::spawn(move || crate::ask::put(&d, None, &hook));
            while !asks.list().iter().any(|a| a.sent.is_none()) || !fake.last("sendMessage")["text"].as_str().is_some_and(|t| t.contains(command)) {
                bot.round(turn, Duration::ZERO);
                std::thread::sleep(Duration::from_millis(20));
            }
            let sent = fake.last("sendMessage");
            let yes = &sent["reply_markup"]["inline_keyboard"][0][0]["callback_data"];
            let tap = json!({ "update_id": 2, "callback_query": { "id": "c", "from": { "id": 5 }, "message": { "message_id": 77 }, "data": yes } });
            bot.update(turn, &tap);
            assert!(helper.join().unwrap().unwrap().contains("allow"));
            assert_eq!(fake.last("answerCallbackQuery")["text"], "Sent. You said: Allow once");
            bot.update(turn, &tap);
            assert_eq!(fake.last("answerCallbackQuery")["text"], "Your answer is on its way.");
            if taken {
                *lock(&now) = crate::ask::Look { asks: Some(false), left: 1 };
                until("Answered. You said: Allow once");
            } else {
                until("Claude did not take your answer");
                *lock(&now) = crate::ask::Look { asks: Some(false), left: 1 };
                until("Answered on your computer.");
            }
        }
    }

    #[test]
    fn several_questions_come_one_after_the_other() {
        let mut c = Card::new(ask("AskUserQuestion", json!({ "questions": [q("Which?", false, &["a", "b"]), q("What more?", true, &["x", "y", "z"])] })));
        assert!(["Which?", "1 of 2", "• a", "• b"].iter().all(|t| c.show(true).0.contains(t)));
        assert_eq!(c.tap("o0.1", true), Tapped::Again);
        assert_eq!(c.tap("o0.0", true), Tapped::Nothing, "that question is over");
        assert_eq!(c.tap("s1", true), Tapped::Nothing, "nothing is chosen yet");
        for (tap, ticks) in [("o1.2", 1), ("o1.0", 2), ("o1.1", 3), ("o1.1", 2)] {
            assert_eq!(c.tap(tap, true), Tapped::Again);
            assert_eq!(c.show(true).1.iter().flatten().filter(|b| b.0.starts_with('✓')).count(), ticks);
        }
        assert_eq!(c.tap("s1", true), Tapped::Done(Chosen::Choose(BTreeMap::from([("Which?".into(), "b".into()), ("What more?".into(), "x, z".into())]))));
    }

    #[test]
    fn curl_reads_every_sign_as_it_is() {
        assert_eq!(quoted("data-raw", "{\"a\":\"\\n\"}\n"), "data-raw = \"{\\\"a\\\":\\\"\\\\n\\\"}\\n\"\n");
        assert!(is_token(TOKEN));
        for bad in ["", "123456789", "123456789:short", "123456789:AAEabcdefghijklmnopqrstu/../getMe", "x23456789:AAEabcdefghijklmnopqrstuvwxyz"] {
            assert!(!is_token(bad), "{bad}");
        }
        assert!(result(br#"{"ok":false,"error_code":401,"description":"Unauthorized"}"#).unwrap_err().why.contains("does not know"));
        assert_eq!(result(br#"{"ok":false,"error_code":429,"description":"x","parameters":{"retry_after":40}}"#).unwrap_err().again, Some(Duration::from_secs(40)));
        assert_eq!(result(br#"{"ok":false,"error_code":400,"description":"x"}"#).unwrap_err().again, None);
        assert_eq!(result(br#"{"ok":true,"result":[1]}"#).unwrap(), json!([1]));
        assert!(result(b"<html>").is_err());
    }

    /// The real Telegram, with a token nobody has. By hand: `cargo test -- --ignored telegram`.
    #[test]
    #[ignore = "needs the network"]
    fn telegram_answers_through_curl() {
        let said = Curl.call(TOKEN, "getMe", &json!({ "text": "a \"b\" \\ \n c" }), 0);
        assert!(said.as_ref().is_err_and(|e| e.why.contains("does not know this bot")), "{said:?}");
    }

    /// Telegram as far as the bot sees it: what was called, and the news it gets.
    #[derive(Clone, Default)]
    struct Fake(Arc<Mutex<Vec<(String, Value)>>>, Arc<Mutex<Option<(&'static str, No)>>>);

    impl Wire for Fake {
        fn call(&self, token: &str, method: &str, body: &Value, _: u64) -> Result<Value, No> {
            assert_eq!(token, TOKEN);
            // One call of this kind fails.
            let fails = lock(&self.1).take_if(|f| f.0 == method);
            if let Some((_, no)) = fails {
                return Err(no);
            }
            let n = {
                let mut all = lock(&self.0);
                all.push((method.into(), body.clone()));
                all.len()
            };
            match method {
                "getMe" => Ok(json!({ "username": "my_bot" })),
                // The threads have no part in these tests.
                "getUpdates" => {
                    std::thread::sleep(Duration::from_secs(1));
                    Ok(json!([]))
                }
                _ => Ok(json!({ "message_id": n })),
            }
        }
    }

    impl Fake {
        fn last(&self, method: &str) -> Value {
            lock(&self.0).iter().rev().find(|c| c.0 == method).map(|c| c.1.clone()).unwrap_or_default()
        }
        fn count(&self, method: &str) -> usize {
            lock(&self.0).iter().filter(|c| c.0 == method).count()
        }
    }

    fn message(from: i64, chat: i64, text: &str) -> Value {
        json!({ "update_id": 1, "message": { "text": text, "from": { "id": from, "first_name": "Kim" }, "chat": { "id": chat } } })
    }

    #[test]
    fn one_person_is_paired_and_nobody_else_is_heard() {
        let dir = std::env::temp_dir().join(format!("tether-telegram-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (ptys, fake) = (PtyManager::default(), Fake::default());
        let asks = ptys.asks().clone();
        asks.listen(&dir, "k".into()).unwrap();
        let desk = Desk::new(ptys);
        let bot = Bot::new(&dir, desk.clone(), Box::new(fake.clone()));
        assert_eq!(bot.about(), About::default());
        assert!(bot.set_up("nonsense", true).is_err());
        let about = bot.set_up(TOKEN, true).unwrap();
        let code = about.link.as_deref().unwrap().strip_prefix("https://t.me/my_bot?start=").unwrap().to_string();
        assert!(about.person.is_none() && code.len() == 32);
        let turn = lock(&bot.0.state).turn;

        bot.update(turn, &message(5, 5, "/start wrong"));
        bot.update(turn, &message(5, -9, &format!("/start {code}")));
        assert!(bot.about().person.is_none(), "a wrong code, and a group");
        bot.update(turn, &message(5, 5, &format!("/start {code}")));
        assert_eq!((bot.about().person.as_deref(), bot.about().link), (Some("Kim"), None));
        bot.update(turn, &message(6, 6, &format!("/start {code}")));
        assert_eq!(lock(&bot.0.state).settings.as_ref().unwrap().person, Some(5), "the second one is too late");
        let kept = Bot::new(&dir, desk.clone(), Box::new(fake.clone()));
        assert_eq!(kept.about(), bot.about(), "it is still there after a restart");
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(dir.join("telegram.json")).unwrap().permissions()) & 0o777, 0o600);

        let hook = json!({ "session_id": "s", "cwd": "/w/shop", "tool_name": "Bash", "tool_input": { "command": "make" } }).to_string();
        let helper = |hook: String| {
            let d = dir.clone();
            let h = std::thread::spawn(move || crate::ask::put(&d, None, &hook));
            for _ in 0..500 {
                if !asks.list().is_empty() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            h
        };
        let first = helper(hook.clone());
        let before = fake.count("sendMessage");
        bot.round(turn, Duration::from_secs(60));
        assert_eq!(fake.count("sendMessage"), before, "it is left to who sits at the computer");
        bot.round(turn, Duration::ZERO);
        bot.round(turn, Duration::ZERO);
        assert_eq!(fake.count("sendMessage"), before + 1, "once");
        let sent = fake.last("sendMessage");
        assert!(sent["chat_id"] == 5 && sent["text"].as_str().unwrap().contains("make"));
        let yes = sent["reply_markup"]["inline_keyboard"][0][0]["callback_data"].as_str().unwrap().to_string();
        assert!(yes.len() <= 64);
        let tap = |from: i64, data: &str| json!({ "update_id": 2, "callback_query": { "id": "c", "from": { "id": from }, "message": { "message_id": 77 }, "data": data } });
        bot.update(turn, &tap(6, &yes));
        bot.update(turn, &tap(5, &format!("00000000 {}", yes.split_once(' ').unwrap().1)));
        assert_eq!(asks.list().len(), 1, "a stranger, and a button of an earlier run");
        // A picture, a voice message or a corrected one is no answer, and the person hears it.
        let mut other = message(5, 5, "");
        let words = other["message"].as_object_mut().unwrap();
        words.remove("text");
        words.insert("photo".into(), json!([{ "file_id": "p" }]));
        words.insert("caption".into(), json!("yes"));
        let n = fake.count("sendMessage");
        bot.update(turn, &other);
        assert_eq!(fake.count("sendMessage"), n + 1);
        assert!(fake.last("sendMessage")["text"].as_str().unwrap().contains("only text"));
        let corrected = |from: i64, chat: i64| json!({ "update_id": 3, "edited_message": message(from, chat, "no")["message"] });
        bot.update(turn, &corrected(5, 5));
        assert!(fake.last("sendMessage")["text"].as_str().unwrap().contains("corrected message is not read"));
        let n = fake.count("sendMessage");
        bot.update(turn, &corrected(6, 6));
        bot.update(turn, &corrected(5, -9));
        bot.update(turn, &json!({ "message": { "from": { "id": 5 }, "chat": { "id": 5 }, "pinned_message": {} } }));
        bot.update(turn, &json!({ "edited_message": { "from": { "id": 5 }, "chat": { "id": 5 }, "location": {} } }));
        assert_eq!((fake.count("sendMessage"), asks.list().len()), (n, 1), "a stranger, a group, and what is no message");
        assert!(NEWS.contains(&"edited_message"));
        bot.update(turn, &tap(5, &yes));
        assert!(first.join().unwrap().unwrap().contains(r#""behavior":"allow""#));
        assert_eq!(fake.last("editMessageText")["text"], "You said: Allow once");
        bot.update(turn, &tap(5, &yes));
        assert_eq!(fake.last("answerCallbackQuery")["text"], "This button does nothing any more. Look at your computer.");

        let second = helper(hook);
        bot.round(turn, Duration::ZERO);
        asks.answer(asks.list()[0].id, &Answer::Deny).unwrap();
        second.join().unwrap();
        bot.round(turn, Duration::ZERO);
        assert_eq!(fake.last("editMessageText")["text"], "Answered on your computer.");

        // Two questions; the first one is refused, and the second comes all the same.
        let ask = |q: Value| json!({ "session_id": "s", "cwd": "/w", "tool_name": "AskUserQuestion", "tool_input": { "questions": [q] } }).to_string();
        let put = |hook: String, n: usize| {
            let d = dir.clone();
            let h = std::thread::spawn(move || crate::ask::put(&d, None, &hook));
            while asks.list().len() < n {
                std::thread::sleep(Duration::from_millis(5));
            }
            h
        };
        let third = put(ask(q("Third?", false, &["a"])), 1);
        let fourth = put(ask(q("Fourth?", true, &["a", "b"])), 2);
        *lock(&fake.1) = Some(("sendMessage", No { why: "Telegram says: no".into(), again: None }));
        let n = fake.count("sendMessage");
        bot.round(turn, Duration::ZERO);
        assert_eq!(fake.count("sendMessage"), n + 1);
        assert!(fake.last("sendMessage")["text"].as_str().unwrap().contains("Fourth?"));
        bot.round(turn, Duration::ZERO);
        assert_eq!(fake.count("sendMessage"), n + 1, "it is not tried again and again");

        // A choice the phone could not show is not made.
        let button = |body: &Value, i: usize| body["reply_markup"]["inline_keyboard"][i][0]["callback_data"].as_str().unwrap().to_string();
        let sent = fake.last("sendMessage");
        bot.update(turn, &tap(5, &button(&sent, 0)));
        *lock(&fake.1) = Some(("editMessageText", No::later("x")));
        bot.update(turn, &tap(5, &button(&sent, 1)));
        assert!(fake.last("answerCallbackQuery")["text"].as_str().unwrap().contains("Tap again"));
        let shown = fake.last("editMessageText");
        // The answer goes through; that the message cannot say so yet is made up for later.
        *lock(&fake.1) = Some(("editMessageText", No { why: String::new(), again: Some(Duration::ZERO) }));
        bot.update(turn, &tap(5, &button(&shown, 2)));
        assert!(fourth.join().unwrap().unwrap().contains(r#""Fourth?":"a""#));
        for _ in 0..200 {
            // The sender that runs beside may have it in hand.
            if fake.last("editMessageText")["text"] == "You said: a" {
                break;
            }
            bot.round(turn, Duration::from_secs(600));
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(fake.last("editMessageText")["text"], "You said: a");

        // The bot is forgotten while there is something to send.
        lock(&bot.0.state).waits.clear();
        bot.forget().unwrap();
        let n = fake.count("sendMessage");
        bot.round(turn, Duration::ZERO);
        assert_eq!(fake.count("sendMessage"), n, "nothing goes out any more");
        assert!(bot.show_whole(false).is_err());
        asks.answer(asks.list()[0].id, &Answer::Deny).unwrap();
        third.join().unwrap();
        assert!(bot.about() == About::default() && !dir.join("telegram.json").exists());
        bot.update(turn, &message(5, 5, "x"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn one_on_a_paired_machine_is_answered_there() {
        let dir = std::env::temp_dir().join(format!("tether-telegram-far-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fake = Fake::default();
        // The other machine: what is open there, what it was told, and why it cannot be reached.
        type There = (Vec<Value>, Vec<Value>, Option<&'static str>);
        let there = Arc::new(Mutex::new(There::default()));
        let t = Arc::clone(&there);
        let desk = Desk::with(PtyManager::default(), move |_, _, what, _| {
            let mut t = lock(&t);
            if let Some(why) = t.2 {
                return Err(why.into());
            }
            if what["do"] == "answer" {
                t.0.retain(|a| a["id"] != what["id"]);
                t.1.push(what["answer"].clone());
                return Ok(Value::Null);
            }
            Ok(json!({ "open": t.0.iter().map(|a| json!([a["id"], a["at"]])).collect::<Vec<_>>(), "new": t.0 }))
        });
        let set = Settings { token: TOKEN.into(), bot: "my_bot".into(), person: Some(5), name: "Kim".into(), whole: true };
        std::fs::write(dir.join("telegram.json"), serde_json::to_vec(&set).unwrap()).unwrap();
        let bot = Bot::new(&dir, desk.clone(), Box::new(fake.clone()));
        let stops = |id: u64, tool: &str, input: Value, long: bool| lock(&there).0.push(json!({ "id": id, "tab": "pty-1", "session": "s", "cwd": "/w/shop", "tool": tool, "input": input, "at": 9, "machine": HERE, "label": "", "long": long }));
        let look = || {
            assert!(desk.listen("peer:box", "box"));
            bot.round(0, Duration::ZERO);
        };
        let tap = |body: &Value, i: usize| {
            let data = body["reply_markup"]["inline_keyboard"][0][i]["callback_data"].as_str().unwrap();
            bot.update(0, &json!({ "update_id": 2, "callback_query": { "id": "c", "from": { "id": 5 }, "message": { "message_id": 77 }, "data": data } }));
            fake.last("answerCallbackQuery")["text"].as_str().unwrap().to_string()
        };

        stops(1, "Bash", json!({ "command": "make" }), false);
        look();
        let sent = fake.last("sendMessage");
        assert_eq!(sent["text"], "Claude wants to run a command\nin shop on box\n\nmake");
        // It cannot be reached: the message stays as it is, and its buttons still work.
        lock(&there).2 = Some("box is not reachable.");
        assert_eq!(tap(&sent, 0), "box is not reachable.");
        bot.round(0, Duration::ZERO);
        assert_eq!((fake.count("editMessageText"), fake.count("sendMessage")), (0, 1));
        lock(&there).2 = None;
        assert_eq!(tap(&sent, 0), "Allowed once.");
        assert_eq!(lock(&there).1, [json!({ "kind": "allow" })]);
        assert_eq!(fake.last("editMessageText")["text"], "Allowed once.");

        // While an answer is on its way nothing is sent twice and nothing is closed.
        stops(2, "Bash", json!({ "command": "test" }), false);
        look();
        let id = desk.asks()[0].id;
        lock(&bot.0.state).cards.get_mut(&id).unwrap().going = true;
        let n = fake.count("sendMessage");
        assert_eq!(tap(&fake.last("sendMessage"), 1), "Your answer is on its way.");
        lock(&there).0.clear();
        look();
        assert_eq!((fake.count("sendMessage"), fake.count("editMessageText")), (n, 1));
        lock(&bot.0.state).cards.get_mut(&id).unwrap().going = false;
        look();
        assert_eq!(fake.last("editMessageText")["text"], "It is answered, or over.");

        // Not sent in full: only a no. And not sent at all while nobody could answer it.
        stops(3, "Write", Value::Null, true);
        assert!(desk.listen("peer:box", "box"));
        lock(&there).2 = Some("box is not reachable.");
        assert!(!desk.listen("peer:box", "box"));
        let n = fake.count("sendMessage");
        bot.round(0, Duration::ZERO);
        assert_eq!((fake.count("sendMessage"), lock(&bot.0.state).since.len()), (n, 0));
        lock(&there).2 = None;
        look();
        let sent = fake.last("sendMessage");
        assert!(sent["text"].as_str().unwrap().ends_with("It is too long to show here. Read it on your computer."));
        assert_eq!(sent["reply_markup"]["inline_keyboard"][0].as_array().unwrap().len(), 1);
        assert_eq!(tap(&sent, 0), "You said no.");
        assert_eq!(lock(&there).1.last(), Some(&json!({ "kind": "deny" })));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_answer_on_its_way_to_a_paired_machine_is_left_alone() {
        let dir = std::env::temp_dir().join(format!("tether-telegram-way-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fake = Fake::default();
        let sender: Arc<Mutex<Option<Bot>>> = Arc::default();
        let takes = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (s, t) = (Arc::clone(&sender), Arc::clone(&takes));
        let desk = Desk::with(PtyManager::default(), move |_, _, _, _| {
            // The sender looks while the machine takes its time, and then it cannot be reached.
            let bot = lock(&s).clone().unwrap();
            bot.round(0, Duration::ZERO);
            if t.load(std::sync::atomic::Ordering::SeqCst) { Ok(Value::Null) } else { Err("box is not reachable.".into()) }
        });
        let set = Settings { token: TOKEN.into(), bot: "my_bot".into(), person: Some(5), name: "Kim".into(), whole: true };
        std::fs::write(dir.join("telegram.json"), serde_json::to_vec(&set).unwrap()).unwrap();
        let bot = Bot::new(&dir, desk.clone(), Box::new(fake.clone()));
        *lock(&sender) = Some(bot.clone());
        let far = shelf::Shelf::default();
        far.put_for_test("There?", 10);
        let tap = |m: i64| {
            bot.update(0, &json!({ "update_id": 2, "callback_query": { "id": "c", "from": { "id": 5 }, "message": { "message_id": m }, "data": "aside a0" } }));
            fake.last("answerCallbackQuery")["text"].as_str().unwrap().to_string()
        };

        // Sent before Tether started anew, and its machine has said nothing since.
        lock(&bot.0.state).aside.push(Sent { machine: "peer:box".into(), uid: 1, at: 10, message: 3 });
        assert!(tap(3).contains("cannot be reached now"));
        // The phone does not show that for a tap which lay there for long.
        *lock(&fake.1) = Some(("answerCallbackQuery", No { why: "Telegram says: query is too old".into(), again: None }));
        tap(3);
        assert!(fake.last("sendMessage")["text"].as_str().unwrap().contains("did not go through"));

        desk.heard("peer:box", "box", far.all());
        let n = fake.count("sendMessage");
        assert_eq!(tap(3), "box is not reachable.");
        bot.round(0, Duration::ZERO);
        assert_eq!((fake.count("sendMessage"), fake.count("editMessageText")), (n, 0), "not sent once more, and not closed");
        assert_eq!(lock(&bot.0.state).aside.len(), 1);

        // It takes the answer, and is not heard after that: the question is not sent once more.
        takes.store(true, std::sync::atomic::Ordering::SeqCst);
        assert_eq!(tap(3), "You said: a");
        bot.round(0, Duration::ZERO);
        assert_eq!((fake.count("sendMessage"), fake.count("editMessageText")), (n, 1));
        assert!(lock(&bot.0.state).aside.is_empty() && desk.waiting().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn what_was_put_aside_is_sent_once_and_answered_from_anywhere() {
        let dir = std::env::temp_dir().join(format!("tether-telegram-aside-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (ptys, fake) = (PtyManager::default(), Fake::default());
        let (asks, shelf) = (ptys.asks().clone(), ptys.shelf().clone());
        asks.listen(&dir, "k".into()).unwrap();
        let desk = Desk::new(ptys);
        // Without its threads: they would send beside the test.
        let set = Settings { token: TOKEN.into(), bot: "my_bot".into(), person: Some(5), name: "Kim".into(), whole: true };
        std::fs::write(dir.join("telegram.json"), serde_json::to_vec(&set).unwrap()).unwrap();
        let start = || Bot::new(&dir, desk.clone(), Box::new(fake.clone()));
        let bot = start();
        let sent = || fake.count("sendMessage");
        let at = shelf::now();
        for q in ["First?", "Second?", "Third?", "Fourth?"] {
            shelf.put_for_test(q, at);
        }
        bot.round(0, Duration::from_secs(60));
        assert_eq!((sent(), lock(&bot.0.state).coming), (0, true), "it is left to who sits at the computer");
        bot.round(0, Duration::ZERO);
        bot.round(0, Duration::ZERO);
        assert_eq!((sent(), lock(&bot.0.state).coming), (4, false), "each once");
        let body = fake.last("sendMessage");
        let text = body["text"].as_str().unwrap();
        for part in ["Q4 · The shop in shop", "Fourth?", "• a (recommended): one\nit is", "• b", REPLY] {
            assert!(text.contains(part), "{part} in {text}");
        }
        let kinds: Vec<_> = body["reply_markup"]["inline_keyboard"].as_array().unwrap().iter().map(|r| r[0]["callback_data"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["aside a0", "aside a1", "aside x"]);

        // After a restart nothing comes twice, and the buttons still work.
        let bot = start();
        bot.round(0, Duration::ZERO);
        assert_eq!(sent(), 4);
        let message = |n: usize| lock(&bot.0.state).aside.iter().find(|s| s.uid == n as u64).map_or(0, |s| s.message);
        let ended = |n: u64| shelf.all().into_iter().find(|q| q.uid == n).unwrap().ended();
        let tap = |from: i64, m: i64, data: &str| json!({ "update_id": 2, "callback_query": { "id": "c", "from": { "id": from }, "message": { "message_id": m }, "data": data } });
        let reply = |from: i64, m: i64, text: &str| json!({ "update_id": 3, "message": { "text": text, "from": { "id": from }, "chat": { "id": from }, "reply_to_message": { "message_id": m } } });
        let message_to = |from: i64, text: &str| super::tests::message(from, from, text);
        let (one, two, three) = (message(1), message(2), message(3));
        bot.update(0, &tap(6, one, "aside a1"));
        bot.update(0, &reply(6, one, "mine"));
        bot.update(0, &tap(5, one, "aside a7"));
        assert_eq!(ended(1), "", "a stranger, and a button it does not have");
        bot.update(0, &tap(5, one, "aside a1"));
        assert_eq!(ended(1), "b");
        assert_eq!(fake.last("editMessageText")["text"], "Q1: First?\n\nYou said: b");
        bot.update(0, &reply(5, two, " neither, use c "));
        assert_eq!(ended(2), "neither, use c");

        // Answered on the computer: the message says so, and its buttons are of no use.
        shelf.answer(3, shelf::Answer::choice("a")).unwrap();
        bot.update(0, &tap(5, three, "aside a1"));
        assert_eq!(ended(3), "a", "the first one counts");
        bot.round(0, Duration::ZERO);
        assert_eq!(fake.last("editMessageText")["text"], "Q3: Third?\n\nAnswered on your computer: a");
        assert_eq!(lock(&bot.0.state).aside.len(), 1);

        // Where only that there is one may go out, nothing of it does, and no answer comes back.
        bot.show_whole(false).unwrap();
        shelf.put_for_test("Secret?", at);
        bot.round(0, Duration::ZERO);
        assert!(!fake.last("sendMessage").to_string().contains("Secret"));
        bot.update(0, &reply(5, message(5), "yes"));
        bot.update(0, &tap(5, message(5), "aside a0"));
        assert_eq!(ended(5), "");
        bot.show_whole(true).unwrap();

        // Own words for a question that stops its session.
        let d = dir.clone();
        let hook = json!({ "session_id": "s", "cwd": "/w", "tool_name": "AskUserQuestion", "tool_input": { "questions": [q("Which?", false, &["a"])] } }).to_string();
        let helper = std::thread::spawn(move || crate::ask::put(&d, None, &hook));
        while asks.list().is_empty() {
            std::thread::sleep(Duration::from_millis(5));
        }
        bot.round(0, Duration::ZERO);
        let m = lock(&bot.0.state).cards.values().next().unwrap().message;
        assert!(fake.last("sendMessage")["text"].as_str().unwrap().ends_with(REPLY));
        bot.update(0, &reply(5, m, "something else"));
        assert!(helper.join().unwrap().unwrap().contains(r#""Which?":"something else""#));

        // The end of an answer that asks. There is nothing to tap, and a reply is typed at its prompt.
        let typed = Arc::new(Mutex::new(Vec::new()));
        let (t, b) = (Arc::clone(&typed), bot.clone());
        asks.on_words(move |_, text, _| {
            // The sender looks while it is typed: the question is still open.
            b.round(0, Duration::ZERO);
            if text == "/exit" {
                return Err("An answer cannot begin with /".into());
            }
            lock(&t).push(text.to_string());
            Ok(())
        });
        let put_written = |q: &str, text: &str| {
            let answer = crate::sessions::LastAnswer { id: q.into(), at_ms: 0, text: text.into() };
            asks.put_written("pty-1", "s", "/w/shop", q, &answer).unwrap()
        };
        let written = |q: &str| {
            put_written(q, q);
            bot.round(0, Duration::ZERO);
            lock(&bot.0.state).cards.values().next().unwrap().message
        };
        let m = written("It is green. Shall I merge it?");
        let body = fake.last("sendMessage");
        let text = body["text"].as_str().unwrap();
        assert!(["in shop", "It is green. Shall I merge it?", REPLY].iter().all(|p| text.contains(p)), "{text}");
        assert_eq!(body["reply_markup"]["inline_keyboard"], json!([]));
        bot.update(0, &reply(6, m, "yes"));
        bot.update(0, &message_to(5, "yes"));
        bot.update(0, &reply(5, m + 1000, "yes"));
        assert!(lock(&typed).is_empty(), "a stranger, no reply, and a reply to something else");
        bot.update(0, &message_to(5, "yes"));
        assert!(fake.last("sendMessage")["text"].as_str().unwrap().starts_with("Reply to the question itself"), "it went nowhere, and says so");
        bot.update(0, &reply(5, m, "/exit"));
        assert_eq!((fake.last("sendMessage")["text"].as_str().unwrap(), asks.list().len()), ("An answer cannot begin with /", 1));
        bot.show_whole(false).unwrap();
        bot.update(0, &reply(5, m, "yes"));
        assert!(lock(&typed).is_empty(), "who is not shown what is asked does not answer it");
        bot.show_whole(true).unwrap();
        let n = sent();
        bot.update(0, &reply(5, m, " yes, merge it "));
        assert_eq!(*lock(&typed), ["yes, merge it"]);
        bot.round(0, Duration::ZERO);
        assert_eq!(sent(), n, "it is not sent once more");
        assert_eq!(fake.last("editMessageText")["text"], "It is green. Shall I merge it?\n\nYou said: yes, merge it");
        bot.update(0, &reply(5, m, "once more"));
        assert_eq!(lock(&typed).len(), 1);
        // The session went on by itself: the message says so.
        bot.show_whole(false).unwrap();
        let m = written("Shall I delete it?");
        assert!(!fake.last("sendMessage").to_string().contains("delete"));
        assert!(asks.withdraw(asks.list()[0].id));
        bot.round(0, Duration::ZERO);
        let end = fake.last("editMessageText");
        assert_eq!((&end["message_id"], &end["text"]), (&json!(m), &json!("Answered on your computer.")));

        // All of the answer is shown, or no reply is taken.
        bot.show_whole(true).unwrap();
        let id = put_written("Shall I run it?", "This cannot be undone.\n\nShall I run it?\n\n```\nrm -r data\n```");
        bot.round(0, Duration::ZERO);
        let text = fake.last("sendMessage")["text"].as_str().unwrap().to_string();
        assert!(["cannot be undone", "rm -r data", REPLY].iter().all(|p| text.contains(p)), "{text}");
        assert!(asks.withdraw(id));
        let id = put_written("Shall I go on?", &format!("{}\n\nShall I go on?", "x".repeat(MOST_TEXT)));
        bot.round(0, Duration::ZERO);
        let text = fake.last("sendMessage")["text"].as_str().unwrap().to_string();
        assert!(text.contains("Shall I go on?") && text.contains("too long") && !text.contains(REPLY), "{text}");
        let m = lock(&bot.0.state).cards[&id].message;
        bot.update(0, &reply(5, m, "yes"));
        assert_eq!((lock(&typed).len(), asks.list().len()), (1, 1), "who cannot read it does not answer it");
        assert!(asks.withdraw(id));
        bot.round(0, Duration::ZERO);

        // Tether starts anew and the session rests on: the message that is there still counts.
        let m = written("Shall I push it?");
        let n = sent();
        let bot = start();
        bot.round(0, Duration::ZERO);
        assert_eq!(sent(), n, "not twice");
        bot.update(0, &reply(5, m, "yes, push it"));
        assert_eq!(lock(&typed).last().unwrap(), "yes, push it");
        // Its session goes on meanwhile: the message says that it is over, but not at the first look.
        let m = written("Shall I tag it?");
        let bot = start();
        assert!(asks.withdraw(asks.list()[0].id));
        bot.round(0, Duration::from_secs(60));
        assert_ne!(fake.last("editMessageText")["message_id"], json!(m));
        bot.round(0, Duration::ZERO);
        let end = fake.last("editMessageText");
        assert_eq!((&end["message_id"], &end["text"]), (&json!(m), &json!("This question is over.")));
        assert!(!dir.join("telegram.asked.json").exists());

        bot.forget().unwrap();
        assert!(!dir.join("telegram.sent.json").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
