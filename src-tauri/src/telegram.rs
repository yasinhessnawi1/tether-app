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

use crate::ask::{Answer, Ask, Asks};

/// Who sits at the Mac answers there: the phone hears of what is still open after this long.
const PATIENCE: Duration = Duration::from_secs(20);
/// How long Telegram holds a question for news.
const POLL: u64 = 50;
/// Telegram takes 4096 characters; the rest of a message needs some.
const MOST_TEXT: usize = 3500;
const AFTER_ERROR: Duration = Duration::from_secs(15);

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

pub trait Wire: Send + Sync {
    /// `result` of the answer, or why not.
    fn call(&self, token: &str, method: &str, body: &Value, wait: u64) -> Result<Value, String>;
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
    fn call(&self, token: &str, method: &str, body: &Value, wait: u64) -> Result<Value, String> {
        let mut cmd = Command::new("curl");
        // `-q` first: no settings of the person's own curl.
        cmd.args(["-q", "-sS", "--proto", "=https", "--connect-timeout", "15", "--max-filesize", "4000000", "--max-time", &(wait + 20).to_string(), "-K", "-"]);
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000);
        let mut child = cmd.spawn().map_err(|e| format!("curl: {e}"))?;
        let said = quoted("url", &format!("https://api.telegram.org/bot{token}/{method}")) + &quoted("header", "Content-Type: application/json") + &quoted("data-raw", &body.to_string());
        child.stdin.take().ok_or("curl takes nothing")?.write_all(said.as_bytes()).map_err(|e| format!("curl: {e}"))?;
        let out = child.wait_with_output().map_err(|e| format!("curl: {e}"))?;
        if !out.status.success() {
            return Err("Telegram cannot be reached.".into());
        }
        result(&out.stdout)
    }
}

fn result(answer: &[u8]) -> Result<Value, String> {
    let mut v: Value = serde_json::from_slice(answer).map_err(|_| "Telegram gave an answer that makes no sense.".to_string())?;
    if v["ok"] == true {
        return Ok(v["result"].take());
    }
    Err(match v["error_code"].as_i64() {
        Some(401 | 404) => "Telegram does not know this bot. Its token may have been changed.".into(),
        Some(409) => "Another program reads the news of this bot. Give Tether a bot of its own.".into(),
        _ => format!("Telegram says: {}", v["description"].as_str().unwrap_or("no")),
    })
}

/// "123456789:AAE…", as BotFather gives it.
fn is_token(t: &str) -> bool {
    t.split_once(':').is_some_and(|(id, key)| {
        (5..=20).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit()) && (20..=100).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    })
}

// ---------------------------------------------------------------- one question as a message

/// A question on the phone, and how far its answer is.
#[derive(Debug)]
struct Card {
    ask: Ask,
    message: i64,
    /// The question that is shown, when there are several.
    at: usize,
    picked: Vec<BTreeSet<usize>>,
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
}

fn questions(ask: &Ask) -> Vec<(String, bool, Vec<(String, String)>)> {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    ask.input["questions"]
        .as_array()
        .map(|all| {
            all.iter()
                .map(|q| {
                    let options = q["options"].as_array().map(|o| o.iter().map(|o| (text(&o["label"]), text(&o["description"]))).collect()).unwrap_or_default();
                    (text(&q["question"]), q["multiSelect"] == true, options)
                })
                .collect()
        })
        .unwrap_or_default()
}

fn folder(cwd: &str) -> &str {
    cwd.rsplit(['/', '\\']).find(|p| !p.is_empty()).unwrap_or(cwd)
}

fn wants(tool: &str) -> String {
    match tool {
        "Bash" | "PowerShell" => "Claude wants to run a command".into(),
        "Write" => "Claude wants to write a file".into(),
        "Edit" | "NotebookEdit" => "Claude wants to change a file".into(),
        "Read" => "Claude wants to read a file".into(),
        "AskUserQuestion" => "Claude has a question".into(),
        "ExitPlanMode" => "Claude has a plan for you to read".into(),
        t => format!("Claude wants to use {t}"),
    }
}

/// Everything a yes would allow.
fn details(ask: &Ask) -> String {
    let i = &ask.input;
    let s = |k: &str| i[k].as_str();
    match (ask.tool.as_str(), s("command"), s("file_path")) {
        // Anything beside the command matters too, such as running it in the background.
        ("Bash" | "PowerShell", Some(c), _) if i.as_object().is_some_and(|o| o.keys().all(|k| k == "command" || k == "description")) => c.into(),
        ("Write", _, Some(p)) => format!("{p}\n\n{}", s("content").unwrap_or_default()),
        _ => serde_json::to_string_pretty(i).unwrap_or_default(),
    }
}

fn fits(s: &str) -> bool {
    // Telegram counts as UTF-16 does.
    s.encode_utf16().count() <= MOST_TEXT
}

impl Card {
    fn new(ask: Ask) -> Card {
        let picked = vec![BTreeSet::new(); questions(&ask).len()];
        Card { ask, message: 0, at: 0, picked }
    }

    /// The text, and rows of buttons: what is on them and what they mean.
    fn show(&self, whole: bool) -> (String, Vec<Vec<(String, String)>>) {
        let head = format!("{}\nin {}", wants(&self.ask.tool), folder(&self.ask.cwd));
        let there = "\n\nAnswer it on your computer.";
        if !whole {
            return ("Claude waits for an answer on your computer.".into(), Vec::new());
        }
        if self.ask.tool == "ExitPlanMode" {
            return (head + there, Vec::new());
        }
        if self.ask.tool == "AskUserQuestion" {
            let all = questions(&self.ask);
            let Some((q, multi, options)) = all.get(self.at) else { return (head + there, Vec::new()) };
            let list: String = options.iter().filter(|(_, d)| !d.is_empty()).map(|(l, d)| format!("\n\n{l}: {d}")).collect();
            let count = if all.len() > 1 { format!(" ({} of {})", self.at + 1, all.len()) } else { String::new() };
            let text = format!("{head}{count}\n\n{q}{}{list}", if *multi { " (more than one is fine)" } else { "" });
            if options.is_empty() || options.iter().any(|(l, _)| l.is_empty()) || !fits(&text) {
                return (head + there, Vec::new());
            }
            let on = |i: usize| self.picked[self.at].contains(&i);
            let mut rows: Vec<_> = options.iter().enumerate().map(|(i, (l, _))| vec![(if on(i) { format!("✓ {l}") } else { l.clone() }, format!("o{}.{i}", self.at))]).collect();
            if *multi && !self.picked[self.at].is_empty() {
                rows.push(vec![("Send".into(), format!("s{}", self.at))]);
            }
            return (text, rows);
        }
        let text = format!("{head}\n\n{}", details(&self.ask));
        if !fits(&text) {
            // Nobody should say yes to what they cannot read. No is always safe.
            return (format!("{head}\n\nIt is too long to show here. Read it on your computer."), vec![vec![("No".into(), "n".into())]]);
        }
        (text, vec![vec![("Allow once".into(), "y".into()), ("No".into(), "n".into())]])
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

// ---------------------------------------------------------------- the bot

type OnChange = Box<dyn Fn() + Send + Sync>;

struct Inner {
    file: PathBuf,
    asks: Asks,
    wire: Box<dyn Wire>,
    /// Part of every button. A button of an earlier run would otherwise answer whatever has
    /// its number now.
    run: String,
    state: Mutex<State>,
    news: Condvar,
    changed: Mutex<Option<OnChange>>,
}

#[derive(Default)]
struct State {
    settings: Option<Settings>,
    /// Counts the changes of the settings: a thread of older ones ends.
    turn: u64,
    /// The word that pairs whoever sends it.
    code: String,
    problem: Option<String>,
    /// When each open question was first seen, by its number.
    since: BTreeMap<u64, Instant>,
    cards: BTreeMap<u64, Card>,
}

#[derive(Clone)]
pub struct Bot(Arc<Inner>);

fn secret(bytes: usize) -> String {
    iroh::SecretKey::generate().to_bytes()[..bytes].iter().map(|b| format!("{b:02x}")).collect()
}

impl Bot {
    pub fn new(dir: &Path, asks: Asks, wire: Box<dyn Wire>) -> Bot {
        let file = dir.join("telegram.json");
        let settings = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice::<Settings>(&b).ok());
        let state = State { settings, code: secret(16), ..State::default() };
        Bot(Arc::new(Inner { file, asks, wire, run: secret(4), state: Mutex::new(state), news: Condvar::new(), changed: Mutex::new(None) }))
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
            problem: s.problem.clone(),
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
        let me = self.0.wire.call(token, "getMe", &json!({}), 0)?;
        let bot = me["username"].as_str().filter(|n| n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')).ok_or("Telegram did not say the bot's name.")?;
        self.keep(Some(Settings { token: token.into(), bot: bot.into(), person: None, name: String::new(), whole }))?;
        self.start();
        Ok(self.about())
    }

    pub fn show_whole(&self, whole: bool) -> Result<About, String> {
        let old = lock(&self.0.state).settings.clone().ok_or("There is no bot.")?;
        self.keep(Some(Settings { whole, ..old }))?;
        Ok(self.about())
    }

    /// Forgets the bot and its token.
    pub fn forget(&self) -> Result<(), String> {
        self.keep(None)?;
        self.fresh();
        Ok(())
    }

    /// Ends the threads of the settings before.
    fn fresh(&self) -> u64 {
        let mut s = lock(&self.0.state);
        s.turn += 1;
        s.code = secret(16);
        s.problem = None;
        s.cards.clear();
        self.0.news.notify_all();
        s.turn
    }

    /// Something was asked or answered on the computer.
    pub fn look(&self) {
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
            let body = json!({ "offset": next, "timeout": POLL, "allowed_updates": ["message", "callback_query"] });
            let got = self.0.wire.call(&set.token, "getUpdates", &body, POLL);
            let problem = got.as_ref().err().cloned();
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
            let Ok(got) = got else {
                std::thread::sleep(AFTER_ERROR);
                continue;
            };
            for u in got.as_array().into_iter().flatten() {
                next = next.max(u["update_id"].as_i64().unwrap_or(0) + 1);
                self.update(turn, u);
            }
        }
    }

    fn update(&self, turn: u64, u: &Value) {
        let Some(set) = self.settings(turn) else { return };
        if let Some(text) = u["message"]["text"].as_str() {
            let (from, chat) = (&u["message"]["from"], &u["message"]["chat"]);
            // A group would let others read along.
            let Some(id) = from["id"].as_i64().filter(|id| chat["id"].as_i64() == Some(*id)) else { return };
            let code = lock(&self.0.state).code.clone();
            if set.person.is_none() && text.strip_prefix("/start ").is_some_and(|c| c.trim() == code) {
                let name = from["first_name"].as_str().unwrap_or("you").chars().take(60).collect();
                if self.keep(Some(Settings { person: Some(id), name, ..set.clone() })).is_ok() {
                    // It has done its work: whoever finds the link later is not let in.
                    lock(&self.0.state).code = secret(16);
                    let _ = self.0.wire.call(&set.token, "sendMessage", &json!({ "chat_id": id, "text": "This is Tether. When Claude needs you and you are not at your computer, you hear it here." }), 0);
                    self.told();
                    self.look();
                }
            }
            return;
        }
        let tap = &u["callback_query"];
        let Some(tap_id) = tap["id"].as_str() else { return };
        if set.person.is_none() || tap["from"]["id"].as_i64() != set.person {
            return;
        }
        let said = self.tapped(&set, tap["data"].as_str().unwrap_or_default());
        let _ = self.0.wire.call(&set.token, "answerCallbackQuery", &json!({ "callback_query_id": tap_id, "text": said }), 0);
    }

    /// What the phone says to it.
    fn tapped(&self, set: &Settings, data: &str) -> String {
        const OLD: &str = "This is already answered.";
        let mut parts = data.splitn(3, ' ');
        let (run, id, what) = (parts.next(), parts.next().and_then(|i| i.parse::<u64>().ok()), parts.next());
        let (Some(id), Some(what), true) = (id, what, run == Some(self.0.run.as_str())) else { return OLD.into() };
        let (done, message, again) = {
            let mut s = lock(&self.0.state);
            let Some(card) = s.cards.get_mut(&id) else { return OLD.into() };
            match card.tap(what, set.whole) {
                Tapped::Nothing => return OLD.into(),
                Tapped::Again => (None, card.message, Some(self.body(card, set))),
                Tapped::Done(c) => (Some(c), card.message, None),
            }
        };
        if let Some(mut body) = again {
            body["message_id"] = json!(message);
            let _ = self.0.wire.call(&set.token, "editMessageText", &body, 0);
            return String::new();
        }
        let (answer, words) = match done {
            Some(Chosen::Allow) => (Answer::Allow, "Allowed once.".to_string()),
            Some(Chosen::Choose(answers)) => (Answer::Choose { answers: answers.clone() }, format!("You said: {}", answers.into_values().collect::<Vec<_>>().join("; "))),
            _ => (Answer::Deny, "You said no.".to_string()),
        };
        // Taken out first: the question goes from the list with the answer, and the sender
        // would say that it was answered elsewhere.
        lock(&self.0.state).cards.remove(&id);
        let words = self.0.asks.answer(id, &answer).err().unwrap_or(words);
        self.close(set, message, &words);
        words.chars().take(190).collect()
    }

    fn close(&self, set: &Settings, message: i64, words: &str) {
        let words: String = words.chars().take(MOST_TEXT).collect();
        let _ = self.0.wire.call(&set.token, "editMessageText", &json!({ "chat_id": set.person, "message_id": message, "text": words }), 0);
    }

    fn body(&self, card: &Card, set: &Settings) -> Value {
        let (text, rows) = card.show(set.whole);
        let rows: Vec<Vec<Value>> = rows.iter().map(|r| r.iter().map(|(label, means)| json!({ "text": label, "callback_data": format!("{} {} {means}", self.0.run, card.ask.id) })).collect()).collect();
        // No markup language: a command may hold every sign there is.
        json!({ "chat_id": set.person, "text": text, "reply_markup": { "inline_keyboard": rows }, "link_preview_options": { "is_disabled": true } })
    }

    fn send(&self, turn: u64) {
        while let Some(set) = self.settings(turn) {
            if set.person.is_some() {
                self.round(&set, PATIENCE);
            }
            let s = lock(&self.0.state);
            if s.turn != turn {
                return;
            }
            // Without a question there is nothing to look at until one comes.
            let wait = if s.since.is_empty() { Duration::from_secs(600) } else { Duration::from_secs(2) };
            drop(self.0.news.wait_timeout(s, wait));
        }
    }

    /// Sends what has been open for long enough, and closes what was answered elsewhere.
    fn round(&self, set: &Settings, patience: Duration) {
        let open = self.0.asks.list();
        let (due, gone) = {
            let mut s = lock(&self.0.state);
            let now = Instant::now();
            s.since.retain(|id, _| open.iter().any(|a| a.id == *id));
            for a in &open {
                s.since.entry(a.id).or_insert(now);
            }
            let due: Vec<Ask> = open.iter().filter(|a| !s.cards.contains_key(&a.id) && now.duration_since(s.since[&a.id]) >= patience).cloned().collect();
            let old: Vec<u64> = s.cards.keys().filter(|id| !open.iter().any(|a| a.id == **id)).copied().collect();
            (due, old.iter().filter_map(|id| s.cards.remove(id)).collect::<Vec<_>>())
        };
        for card in gone {
            self.close(set, card.message, "Answered on your computer.");
        }
        for ask in due {
            let mut card = Card::new(ask);
            // An error shows with the news; the next round tries again.
            let Ok(sent) = self.0.wire.call(&set.token, "sendMessage", &self.body(&card, set), 0) else { return };
            card.message = sent["message_id"].as_i64().unwrap_or(0);
            lock(&self.0.state).cards.insert(card.ask.id, card);
        }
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

    const TOKEN: &str = "123456789:AAEabcdefghijklmnopqrstuvwxyz012345";

    fn ask(tool: &str, input: Value) -> Ask {
        Ask { id: 7, tab: None, session: "s".into(), cwd: "/w/shop".into(), tool: tool.into(), input }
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
        assert!(c.show(true).0.contains("run_in_background"));
        let mut c = Card::new(ask("Bash", json!({ "command": "🙂".repeat(1800) })));
        assert_eq!(means(&c, true), ["n"]);
        assert_eq!(c.tap("y", true), Tapped::Nothing, "a button it does not have");
        assert_eq!(c.tap("n", true), Tapped::Done(Chosen::Deny));
        assert!(means(&Card::new(ask("ExitPlanMode", json!({ "plan": "p" }))), true).is_empty());
        assert!(means(&Card::new(ask("AskUserQuestion", json!({}))), true).is_empty());
    }

    #[test]
    fn several_questions_come_one_after_the_other() {
        let mut c = Card::new(ask("AskUserQuestion", json!({ "questions": [q("Which?", false, &["a", "b"]), q("What more?", true, &["x", "y", "z"])] })));
        assert!(c.show(true).0.contains("Which?") && c.show(true).0.contains("1 of 2"));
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
        assert!(result(br#"{"ok":false,"error_code":401,"description":"Unauthorized"}"#).unwrap_err().contains("does not know"));
        assert_eq!(result(br#"{"ok":true,"result":[1]}"#).unwrap(), json!([1]));
        assert!(result(b"<html>").is_err());
    }

    /// The real Telegram, with a token nobody has. By hand: `cargo test -- --ignored telegram`.
    #[test]
    #[ignore = "needs the network"]
    fn telegram_answers_through_curl() {
        let said = Curl.call(TOKEN, "getMe", &json!({ "text": "a \"b\" \\ \n c" }), 0);
        assert!(said.as_ref().is_err_and(|e| e.contains("does not know this bot")), "{said:?}");
    }

    /// Telegram as far as the bot sees it: what was called, and the news it gets.
    #[derive(Clone, Default)]
    struct Fake(Arc<Mutex<Vec<(String, Value)>>>);

    impl Wire for Fake {
        fn call(&self, token: &str, method: &str, body: &Value, _: u64) -> Result<Value, String> {
            assert_eq!(token, TOKEN);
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
        let (asks, fake) = (Asks::default(), Fake::default());
        asks.listen(&dir, "k".into()).unwrap();
        let bot = Bot::new(&dir, asks.clone(), Box::new(fake.clone()));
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
        let kept = Bot::new(&dir, asks.clone(), Box::new(fake.clone()));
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
        let set = bot.settings(turn).unwrap();
        let before = fake.count("sendMessage");
        bot.round(&set, Duration::from_secs(60));
        assert_eq!(fake.count("sendMessage"), before, "it is left to who sits at the computer");
        bot.round(&set, Duration::ZERO);
        bot.round(&set, Duration::ZERO);
        assert_eq!(fake.count("sendMessage"), before + 1, "once");
        let sent = fake.last("sendMessage");
        assert!(sent["chat_id"] == 5 && sent["text"].as_str().unwrap().contains("make"));
        let yes = sent["reply_markup"]["inline_keyboard"][0][0]["callback_data"].as_str().unwrap().to_string();
        assert!(yes.len() <= 64);
        let tap = |from: i64, data: &str| json!({ "update_id": 2, "callback_query": { "id": "c", "from": { "id": from }, "data": data } });
        bot.update(turn, &tap(6, &yes));
        bot.update(turn, &tap(5, &format!("00000000 {}", yes.split_once(' ').unwrap().1)));
        assert_eq!(asks.list().len(), 1, "a stranger, and a button of an earlier run");
        bot.update(turn, &tap(5, &yes));
        assert!(first.join().unwrap().unwrap().contains(r#""behavior":"allow""#));
        assert_eq!(fake.last("editMessageText")["text"], "Allowed once.");
        bot.update(turn, &tap(5, &yes));
        assert_eq!(fake.last("answerCallbackQuery")["text"], "This is already answered.");

        let second = helper(hook);
        bot.round(&set, Duration::ZERO);
        asks.answer(asks.list()[0].id, &Answer::Deny).unwrap();
        second.join().unwrap();
        bot.round(&set, Duration::ZERO);
        assert_eq!(fake.last("editMessageText")["text"], "Answered on your computer.");

        bot.forget().unwrap();
        assert!(bot.about() == About::default() && !dir.join("telegram.json").exists());
        bot.update(turn, &message(5, 5, "x"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
