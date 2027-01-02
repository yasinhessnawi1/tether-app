//! The way between a session and its page while Claude writes: a small mod in Claude Code (`mod/`) posts
//! what is written here, and fetches what the person sends.
//!
//! Each terminal has a door of its own, so no session can speak for another. On a Mac and on Linux it is a
//! socket in a folder that only this user can enter; elsewhere, or where that path would be too long, a
//! port on this computer with a key that only this user can read, where nothing goes in the clear and
//! nothing counts that is not signed (`seal`). A program of the same user could still come in. So nothing
//! that comes through a door starts anything: it is shown, or it answers what Tether has just asked for
//! the person.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{lock, seal};

/// The variable that says where the door is. Only a path: what may be known stands in the file there.
pub const VIEW: &str = "TETHER_VIEW";
/// The mod asks for five minutes. Emptied before that, it asks again.
const HOLD: Duration = Duration::from_secs(240);
/// Without an open request for so long the mod counts as gone.
const ALIVE: Duration = Duration::from_secs(10);
/// So soon it is seen that nobody holds a waiting request any more.
const HUNG_UP: Duration = Duration::from_secs(1);
/// So long after an answer all of it stands in the transcript.
const SETTLED: Duration = Duration::from_secs(1);
const PATIENCE: Duration = Duration::from_secs(5);
/// 256 K letters as JSON, and as two digits for each byte where the door is a port.
const MAX_BODY: usize = 4 * 1024 * 1024;
const MAX_HEAD: u64 = 16 * 1024;
/// Text that is not in the transcript yet.
const MAX_LIVE: usize = 256 * 1024;
/// A socket's path may have 104 bytes on a Mac, with the zero at its end.
const MAX_PATH: usize = 100;

/// One text of Claude that may not be in the transcript yet.
#[derive(Clone, Debug, PartialEq)]
pub struct Text {
    pub id: u64,
    pub text: String,
    /// Nothing more comes.
    pub done: bool,
}

/// The part of a text that the page does not have.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Part {
    pub id: u64,
    /// so many bytes of it the page has
    pub from: usize,
    pub to: usize,
    pub text: String,
}

/// The most of a suggested prompt, in letters.
const SUGGESTED: usize = 500;
/// So many answers beside the talk are kept for the page.
const BESIDE: usize = 20;

#[derive(Default)]
struct In {
    texts: Vec<Text>,
    /// The mod's name for the text that grows.
    open: Option<String>,
    /// When the answer ended: its last row comes a moment later.
    over: Option<Instant>,
    made: u64,
    /// The newest waiting request. An older one has nobody at its other end any more.
    turn: u64,
    waits: bool,
    seen: Option<Instant>,
    order: Option<Value>,
    asked: u64,
    answers: HashMap<u64, Value>,
    /// What went from Claude's box to Claude last.
    submitted: VecDeque<String>,
    /// What Claude would say next in the person's place, dim in its empty box.
    suggests: Option<String>,
    /// The commands that began by the key of the box, with their words.
    ran: VecDeque<(String, String)>,
    /// Answers to questions beside the talk, by their names, see `beside`.
    beside: VecDeque<(String, Value)>,
    /// What became of words that were given, until somebody has heard of it.
    given: Vec<Given>,
}

/// Claude has taken words that were given to it, or `why` not.
#[derive(Clone, Debug, PartialEq)]
pub struct Given {
    pub n: u64,
    pub why: Option<String>,
}

#[derive(Default)]
struct Door {
    state: Mutex<In>,
    stirred: Condvar,
    /// One order at a time: there is one place for it, and a list must not take that of a message.
    one: Mutex<()>,
    /// Of a door that is a port.
    keys: Option<seal::Keys>,
    port: Option<u16>,
    /// Nobody listens here any more.
    shut: AtomicBool,
    /// The page shows it now.
    front: AtomicBool,
    /// How often something has come, for whoever waits for it on another machine.
    heard: (Mutex<u64>, Condvar),
    /// When the program behind it began, or this Tether.
    since: Mutex<Option<Instant>>,
}

type Heard = Box<dyn Fn(&str) + Send + Sync>;
type Gave = Box<dyn Fn(&str, Given) + Send + Sync>;

#[derive(Default)]
struct All {
    open: Mutex<HashMap<String, (Arc<Door>, PathBuf)>>,
    /// Who is told that something has come for the page in front.
    heard: OnceLock<Heard>,
    gave: OnceLock<Gave>,
}

/// The doors by terminal. Without one it costs nothing.
#[derive(Clone, Default)]
pub struct Doors(Arc<All>);

#[derive(Serialize, Deserialize)]
struct Address {
    port: u16,
    key: String,
}

enum Listener {
    #[cfg(unix)]
    Socket(UnixListener),
    Net(TcpListener),
}

fn socket_of(dir: &Path, tab: &str) -> PathBuf {
    dir.join("v").join(format!("{tab}.sock"))
}

fn file_of(dir: &Path, tab: &str) -> PathBuf {
    dir.join("view").join(format!("{tab}.json"))
}

/// Where the door of this terminal is. Always the same, so that the next Tether opens it there again.
fn place_of(dir: &Path, tab: &str) -> PathBuf {
    let socket = socket_of(dir, tab);
    if cfg!(unix) && socket.as_os_str().len() <= MAX_PATH {
        socket
    } else {
        file_of(dir, tab)
    }
}

/// A folder that only this user can enter. Whoever could put something there could be taken for Tether.
fn private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        // Fails for one that is somebody else's.
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
        let is = std::fs::symlink_metadata(dir)?;
        // SAFETY: it only says who this is.
        if !is.is_dir() || is.uid() != unsafe { libc::geteuid() } || is.mode() & 0o077 != 0 {
            return Err(std::io::Error::other("its folder is not this user's alone"));
        }
    }
    // What stands in a person's own profile is open to them, the system and its administrators. What a folder
    // elsewhere lets others read is not known, so there is no door then.
    #[cfg(windows)]
    if !dir.canonicalize()?.starts_with(Path::new(&crate::util::home()).canonicalize()?) {
        return Err(std::io::Error::other("its folder is not in this user's profile"));
    }
    Ok(())
}

/// This terminal had a door: a socket, or the file of one, that this user has made.
fn was_there(place: &Path) -> bool {
    let Ok(is) = std::fs::symlink_metadata(place) else { return false };
    #[cfg(unix)]
    {
        use std::os::unix::fs::{FileTypeExt, MetadataExt};
        let kind = if place.extension().is_some_and(|e| e == "sock") { is.file_type().is_socket() } else { is.is_file() };
        // SAFETY: it only says who this is.
        kind && is.uid() == unsafe { libc::geteuid() }
    }
    #[cfg(not(unix))]
    is.is_file()
}

fn listen_at(place: &Path) -> std::io::Result<(Listener, Option<Address>)> {
    if let Some(dir) = place.parent() {
        private_dir(dir)?;
    }
    #[cfg(unix)]
    if place.extension().is_some_and(|e| e == "sock") {
        // Left behind by the Tether before this one.
        let _ = std::fs::remove_file(place);
        return Ok((Listener::Socket(UnixListener::bind(place)?), None));
    }
    let door = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let key = crate::ask::new_key();
    let at = Address { port: door.local_addr()?.port(), key };
    crate::peer::store::write_private(place, serde_json::to_string(&at)?.as_bytes()).map_err(std::io::Error::other)?;
    Ok((Listener::Net(door), Some(at)))
}

impl Doors {
    pub fn on_heard(&self, f: impl Fn(&str) + Send + Sync + 'static) {
        let _ = self.0.heard.set(Box::new(f));
    }

    pub fn on_given(&self, f: impl Fn(&str, Given) + Send + Sync + 'static) {
        let _ = self.0.gave.set(Box::new(f));
    }

    /// Opens the door of a terminal, and says where it is.
    pub fn open(&self, dir: &Path, tab: &str) -> std::io::Result<PathBuf> {
        let mut open = lock(&self.0.open);
        if let Some((door, place)) = open.get(tab) {
            // Another program runs there now. The counts go on: a request or an answer of the one before it
            // would be taken for one of this.
            let mut s = lock(&door.state);
            *s = In { made: s.made, turn: s.turn + 1, asked: s.asked, ..In::default() };
            drop(s);
            *lock(&door.since) = Some(Instant::now());
            door.stirred.notify_all();
            return Ok(place.clone());
        }
        let place = place_of(dir, tab);
        let (listener, at) = listen_at(&place)?;
        let door = Arc::new(Door { port: at.as_ref().map(|a| a.port), keys: at.map(|a| seal::Keys::new(&a.key)), since: Mutex::new(Some(Instant::now())), ..Door::default() });
        let (all, here, name) = (Arc::downgrade(&self.0), Arc::clone(&door), tab.to_string());
        std::thread::Builder::new().name("view".into()).spawn(move || loop {
            let took = |line: Box<dyn Line>| {
                let (all, here, name) = (all.clone(), Arc::clone(&here), name.clone());
                let _ = std::thread::Builder::new().name("view-one".into()).spawn(move || {
                    let shown = here.take(line).unwrap_or(false);
                    let given = std::mem::take(&mut lock(&here.state).given);
                    if let Some(all) = all.upgrade().filter(|_| !given.is_empty()) {
                        for one in given {
                            if let Some(gave) = all.gave.get() {
                                gave(&name, one);
                            }
                        }
                    }
                    if !shown {
                        return;
                    }
                    *lock(&here.heard.0) += 1;
                    here.heard.1.notify_all();
                    if here.front.load(Ordering::SeqCst) {
                        if let Some(all) = all.upgrade() {
                            if let Some(heard) = all.heard.get() {
                                heard(&name);
                            }
                        }
                    }
                });
            };
            let came = match &listener {
                #[cfg(unix)]
                Listener::Socket(l) => l.accept().map(|(s, _)| Box::new(s) as Box<dyn Line>),
                Listener::Net(l) => l.accept().map(|(s, _)| Box::new(s) as Box<dyn Line>),
            };
            if here.shut.load(Ordering::SeqCst) {
                return;
            }
            match came {
                Ok(line) => took(line),
                // Too many open files, and the like: not in a circle without a pause.
                Err(_) => std::thread::sleep(Duration::from_millis(200)),
            }
        })?;
        open.insert(tab.into(), (door, place.clone()));
        Ok(place)
    }

    /// The door of a session that an earlier Tether has started, if it had one.
    pub fn again(&self, dir: &Path, tab: &str) {
        if !lock(&self.0.open).contains_key(tab) && was_there(&place_of(dir, tab)) {
            let _ = self.open(dir, tab);
        }
    }

    fn get(&self, tab: &str) -> Option<Arc<Door>> {
        lock(&self.0.open).get(tab).map(|(d, _)| Arc::clone(d))
    }

    /// Nobody comes to this one any more.
    pub fn end(&self, tab: &str) {
        let Some((door, place)) = lock(&self.0.open).remove(tab) else { return };
        door.leave(&place);
        let _ = std::fs::remove_file(place);
    }

    /// The person has switched the pages off, or the terminals go to the next Tether. The places stay
    /// known, for when a door is opened there again. The port and its key do not: anybody can have it next.
    pub fn shut(&self) {
        for (door, place) in lock(&self.0.open).drain().map(|(_, d)| d) {
            door.leave(&place);
        }
    }

    pub fn front(&self, tab: &str, is: bool) {
        if let Some(d) = self.get(tab) {
            d.front.store(is, Ordering::SeqCst);
        }
    }

    /// Waits until more than `after` has come here, at most so long. The count; None: it has no door.
    pub fn until_heard(&self, tab: &str, after: u64, most: Duration) -> Option<u64> {
        let door = self.get(tab)?;
        let n = lock(&door.heard.0);
        if *n == after {
            let (n, late) = door.heard.1.wait_timeout_while(n, most, |n| *n == after).unwrap_or_else(|e| e.into_inner());
            if late.timed_out() {
                return Some(*n);
            }
            drop(n);
            super::far::gather();
            return Some(*lock(&door.heard.0));
        }
        Some(*n)
    }

    /// How long this terminal has had its door. None: it has none.
    pub fn since(&self, tab: &str) -> Option<Duration> {
        self.get(tab).and_then(|d| lock(&d.since).map(|t| t.elapsed()))
    }

    /// The mod is there.
    pub fn live(&self, tab: &str) -> bool {
        self.get(tab).is_some_and(|d| d.live())
    }

    /// What Claude has written and the transcript may not have.
    pub fn texts(&self, tab: &str) -> Vec<Text> {
        let Some(d) = self.get(tab) else { return Vec::new() };
        let mut s = lock(&d.state);
        // Over, or the mod has gone between two requests.
        if s.over.is_some_and(|t| t.elapsed() > SETTLED) || (!s.waits && s.seen.is_some_and(|t| t.elapsed() > ALIVE)) {
            s.texts.clear();
        }
        s.texts.clone()
    }

    /// These stand in the transcript now, or never will.
    pub fn drop_texts(&self, tab: &str, ids: &HashSet<u64>) {
        if let Some(d) = self.get(tab).filter(|_| !ids.is_empty()) {
            lock(&d.state).texts.retain(|t| !ids.contains(&t.id));
        }
    }

    /// Has the mod do something, and waits for what came of it.
    pub fn order(&self, tab: &str, what: Value, within: Duration) -> Option<Value> {
        self.get(tab)?.order(what, within)
    }

    /// How much has been submitted there so far, to look behind that.
    pub fn forget_submitted(&self, tab: &str) {
        if let Some(d) = self.get(tab) {
            let mut s = lock(&d.state);
            s.submitted.clear();
            s.ran.clear();
        }
    }

    pub fn ran(&self, tab: &str, is: impl Fn(&str, &str) -> bool) -> bool {
        self.get(tab).is_some_and(|d| lock(&d.state).ran.iter().any(|(name, args)| is(name, args)))
    }

    /// The answer to a question beside the talk, waited for so long. It stays, for a page that is read anew.
    pub fn beside(&self, tab: &str, name: &str, most: Duration) -> Option<Value> {
        let gone = || Some(json!({ "why": "gone" }));
        let Some(d) = self.get(tab) else { return gone() };
        let end = Instant::now() + most;
        let mut s = lock(&d.state);
        loop {
            if let Some((_, v)) = s.beside.iter().find(|(n, _)| n == name) {
                return Some(v.clone());
            }
            let left = end.saturating_duration_since(Instant::now());
            if d.shut.load(Ordering::SeqCst) {
                return gone();
            }
            if left.is_zero() {
                drop(s);
                // The mod that was asked is not there any more.
                return if d.live() { None } else { gone() };
            }
            s = d.stirred.wait_timeout(s, left).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    pub fn suggests(&self, tab: &str) -> Option<String> {
        self.get(tab).and_then(|d| lock(&d.state).suggests.clone())
    }

    pub fn submitted(&self, tab: &str, is: impl Fn(&str) -> bool) -> bool {
        self.get(tab).is_some_and(|d| lock(&d.state).submitted.iter().any(|t| is(t)))
    }
}

/// The part of the texts that the page does not have: `has` is the last one it has, and how much of it.
pub fn parts(texts: &[Text], has: Option<(u64, usize)>) -> Vec<Part> {
    let from = |t: &Text| has.filter(|(id, n)| *id == t.id && t.text.is_char_boundary(*n)).map_or(0, |(_, n)| n);
    texts.iter().map(|t| Part { id: t.id, from: from(t), to: t.text.len(), text: t.text[from(t)..].into() }).collect()
}

trait Line: Read + Write + Send {
    fn within(&self, time: Option<Duration>);
    /// To read what is there, and not to wait for more.
    fn at_once(&self, on: bool) -> std::io::Result<()>;
}

/// Whoever has asked here is gone.
fn hung_up(line: &mut dyn Line) -> bool {
    let read = line.at_once(true).and_then(|_| line.read(&mut [0]));
    let _ = line.at_once(false);
    match read {
        Ok(n) => n == 0,
        Err(e) => !matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted),
    }
}

#[cfg(unix)]
impl Line for UnixStream {
    fn within(&self, time: Option<Duration>) {
        let _ = (self.set_read_timeout(time), self.set_write_timeout(time));
    }
    fn at_once(&self, on: bool) -> std::io::Result<()> {
        self.set_nonblocking(on)
    }
}

impl Line for TcpStream {
    fn within(&self, time: Option<Duration>) {
        let _ = (self.set_read_timeout(time), self.set_write_timeout(time));
    }
    fn at_once(&self, on: bool) -> std::io::Result<()> {
        self.set_nonblocking(on)
    }
}

struct Asked {
    path: String,
    body: Vec<u8>,
}

/// One request, or why it is none.
fn read(line: &mut dyn Line) -> Result<Asked, u16> {
    let mut r = BufReader::new(line);
    let mut text = String::new();
    let mut lines = Vec::new();
    let mut left = MAX_HEAD;
    loop {
        text.clear();
        let n = (&mut r).take(left).read_line(&mut text).map_err(|_| 400u16)? as u64;
        left -= n;
        if n == 0 || !text.ends_with('\n') {
            return Err(400);
        }
        let l = text.trim_end();
        if l.is_empty() {
            break;
        }
        lines.push(l.to_string());
    }
    let path = lines.first().and_then(|l| l.split(' ').nth(1)).ok_or(400u16)?.to_string();
    let head = |name: &str| lines.iter().skip(1).find_map(|l| l.split_once(':').filter(|(k, _)| k.trim().eq_ignore_ascii_case(name)).map(|(_, v)| v.trim().to_string()));
    let size: usize = match head("content-length") {
        Some(n) => n.parse().map_err(|_| 400u16)?,
        None if head("transfer-encoding").is_some() => return Err(411),
        None => 0,
    };
    if size > MAX_BODY {
        return Err(413);
    }
    let mut body = vec![0; size];
    r.read_exact(&mut body).map_err(|_| 400u16)?;
    Ok(Asked { path, body })
}

fn answer(line: &mut dyn Line, code: u16, body: &str) -> std::io::Result<()> {
    let word = if code == 200 { "OK" } else { "No" };
    write!(line, "HTTP/1.1 {code} {word}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())?;
    line.flush()
}

impl Door {
    /// One request. True: something came that the page shows.
    fn take(&self, mut line: Box<dyn Line>) -> std::io::Result<bool> {
        line.within(Some(PATIENCE));
        let Asked { path, mut body } = match read(&mut *line) {
            Ok(a) => a,
            Err(code) => return answer(&mut *line, code, "").map(|_| false),
        };
        let mut number = String::new();
        if let Some(keys) = &self.keys {
            let Some((text, n)) = std::str::from_utf8(&body).ok().and_then(|b| keys.to_tether.open(&path, b)) else {
                return answer(&mut *line, 403, "").map(|_| false);
            };
            (body, number) = (text, n);
        }
        let (code, said, shown) = match path.as_str() {
            "/hello" => (200, "tether".to_string(), false),
            "/in" => match serde_json::from_slice(&body) {
                Ok(Value::Array(items)) => (200, String::new(), self.hear(&items)),
                _ => (400, String::new(), false),
            },
            "/orders" => (200, self.wait_for_order(&mut *line).as_ref().map(Value::to_string).unwrap_or_default(), false),
            _ => (404, String::new(), false),
        };
        let said = match &self.keys {
            Some(keys) if code == 200 => keys.to_mod.close(&format!("{path} {number}"), said.as_bytes()),
            _ => said,
        };
        answer(&mut *line, code, &said).map(|_| shown)
    }

    fn hear(&self, items: &[Value]) -> bool {
        let mut s = lock(&self.state);
        let mut shown = false;
        for item in items {
            let text = || item["text"].as_str().unwrap_or_default();
            match item["what"].as_str().unwrap_or_default() {
                "piece" => {
                    shown = true;
                    s.suggests = None;
                    if s.over.take().is_some() {
                        s.texts.clear();
                    }
                    let block = item["block"].as_str().unwrap_or_default().to_string();
                    if s.open.as_ref() != Some(&block) {
                        s.close_text();
                        s.made += 1;
                        let id = s.made;
                        s.texts.push(Text { id, text: String::new(), done: false });
                        s.open = Some(block);
                    }
                    // Nobody looks, or it is a book: the first ones stand in the transcript.
                    while s.texts.len() > 1 && s.letters() + text().len() > MAX_LIVE {
                        s.texts.remove(0);
                    }
                    let all = s.letters();
                    if let Some(last) = s.texts.last_mut().filter(|_| all + text().len() <= MAX_LIVE) {
                        last.text.push_str(text());
                    }
                }
                "end" => {
                    shown = true;
                    s.close_text();
                }
                // Pieces were lost: what is here would have a hole. The transcript has it all.
                "gap" => {
                    shown = true;
                    s.open = None;
                    s.texts.clear();
                }
                "suggest" => {
                    s.suggests = Some(text().chars().take(SUGGESTED).collect::<String>()).filter(|t| !t.trim().is_empty());
                    shown = true;
                }
                "submit" => {
                    s.suggests = None;
                    s.submitted.push_back(text().into());
                    if s.submitted.len() > 8 {
                        s.submitted.pop_front();
                    }
                    shown = true;
                }
                "ran" => {
                    let of = |k: &str| item[k].as_str().unwrap_or_default().to_string();
                    s.ran.push_back((of("command"), of("args")));
                    if s.ran.len() > 8 {
                        s.ran.pop_front();
                    }
                    shown = true;
                }
                "beside" => {
                    s.beside.push_back((item["name"].as_str().unwrap_or_default().into(), item.clone()));
                    if s.beside.len() > BESIDE {
                        s.beside.pop_front();
                    }
                }
                "answer" => {
                    // Only what was asked for, and nobody has given up on.
                    if let Some(id) = item["id"].as_u64().filter(|id| s.answers.get(id).is_some_and(Value::is_null)) {
                        s.answers.insert(id, item["value"].clone());
                    }
                }
                "given" => {
                    if let Some(n) = item["n"].as_u64() {
                        s.given.push(Given { n, why: item["why"].as_str().map(String::from) });
                    }
                }
                "row" => shown = true,
                "over" => {
                    shown = true;
                    s.close_text();
                    s.over = Some(Instant::now());
                }
                _ => {}
            }
        }
        drop(s);
        self.stirred.notify_all();
        shown
    }

    fn wait_for_order(&self, line: &mut dyn Line) -> Option<Value> {
        let end = Instant::now() + HOLD;
        let mut s = lock(&self.state);
        s.turn += 1;
        s.waits = true;
        let mine = s.turn;
        self.stirred.notify_all();
        loop {
            if s.turn != mine {
                return None;
            }
            // The mod is gone, maybe in the middle of a text. The rest of that comes only in the transcript.
            if hung_up(line) {
                (s.waits, s.seen, s.open) = (false, None, None);
                s.texts.clear();
                return None;
            }
            let left = end.saturating_duration_since(Instant::now());
            let order = s.order.take();
            if order.is_some() || left.is_zero() || self.shut.load(Ordering::SeqCst) {
                s.waits = false;
                s.seen = Some(Instant::now());
                return order;
            }
            s = self.stirred.wait_timeout(s, left.min(HUNG_UP)).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    fn live(&self) -> bool {
        let s = lock(&self.state);
        !self.shut.load(Ordering::SeqCst) && (s.waits || s.seen.is_some_and(|t| t.elapsed() < ALIVE))
    }

    fn order(&self, mut what: Value, within: Duration) -> Option<Value> {
        if !self.live() {
            return None;
        }
        let _one = lock(&self.one);
        let end = Instant::now() + within;
        let mut s = lock(&self.state);
        s.asked += 1;
        let id = s.asked;
        what["id"] = json!(id);
        // Its place: an answer nobody waits for is not kept.
        s.answers.insert(id, Value::Null);
        s.order = Some(what);
        self.stirred.notify_all();
        loop {
            if let Some(v) = s.answers.get(&id).filter(|v| !v.is_null()).cloned() {
                s.answers.remove(&id);
                return Some(v);
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() || self.shut.load(Ordering::SeqCst) {
                s.answers.remove(&id);
                // Not later either: the person was told that it did not work.
                if s.order.as_ref().is_some_and(|o| o["id"] == id) {
                    s.order = None;
                }
                return None;
            }
            s = self.stirred.wait_timeout(s, left).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    fn leave(&self, place: &Path) {
        self.shut.store(true, Ordering::SeqCst);
        if self.port.is_some() {
            let _ = crate::peer::store::write_private(place, b"{}");
        }
        // Whoever waits looks at `shut` under this lock.
        drop(lock(&self.state));
        self.stirred.notify_all();
        // The one that waits for a caller wakes only for a caller.
        match self.port {
            Some(port) => drop(TcpStream::connect((Ipv4Addr::LOCALHOST, port))),
            #[cfg(unix)]
            None => drop(UnixStream::connect(place)),
            #[cfg(not(unix))]
            None => {}
        }
    }
}

impl In {
    fn letters(&self) -> usize {
        self.texts.iter().map(|t| t.text.len()).sum()
    }

    fn close_text(&mut self) {
        self.open = None;
        if let Some(t) = self.texts.last_mut() {
            t.done = true;
        }
    }
}

const MOD: [(&str, &str); 3] = [
    (".claude-plugin/plugin.json", include_str!("../../mod/.claude-plugin/plugin.json")),
    ("hooks/hooks.json", include_str!("../../mod/hooks/hooks.json")),
    ("hooks/register.js", include_str!("../../mod/hooks/register.js")),
];

/// The folder of the mod, for `--plugin-dir`. Claude Code writes files beside it and loads it anew when it
/// changes, so each version has a folder of its own and is never written over.
pub fn unpacked(dir: &Path) -> std::io::Result<PathBuf> {
    use sha2::{Digest, Sha256};
    let mut sum = Sha256::new();
    for (name, text) in MOD {
        sum.update(name);
        sum.update(text);
    }
    let name: String = sum.finalize().iter().take(6).map(|b| format!("{b:02x}")).collect();
    let to = dir.join("mod").join(name);
    for (name, text) in MOD {
        let file = to.join(name);
        if std::fs::read_to_string(&file).ok().as_deref() != Some(text) {
            crate::peer::store::write_private(&file, text.as_bytes()).map_err(std::io::Error::other)?;
        }
    }
    Ok(to)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    struct Folder(PathBuf);
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Short, so that a socket has room in it.
    fn folder(name: &str) -> Folder {
        let base = if cfg!(unix) { PathBuf::from("/tmp") } else { std::env::temp_dir() };
        let f = Folder(base.join(format!("td-{name}-{}", std::process::id())));
        let _ = std::fs::remove_dir_all(&f.0);
        std::fs::create_dir_all(&f.0).unwrap();
        f
    }

    fn reach(place: &Path) -> Box<dyn Line> {
        match place.extension().and_then(|e| e.to_str()) {
            #[cfg(unix)]
            Some("sock") => Box::new(UnixStream::connect(place).unwrap()),
            _ => {
                let at: Address = serde_json::from_slice(&std::fs::read(place).unwrap()).unwrap();
                Box::new(TcpStream::connect((Ipv4Addr::LOCALHOST, at.port)).unwrap())
            }
        }
    }

    /// A request whose answer nobody has read yet.
    fn asks(place: &Path, path: &str) -> Box<dyn Line> {
        let mut line = reach(place);
        let address = std::fs::read(place).ok().and_then(|b| serde_json::from_slice::<Address>(&b).ok());
        let body = address.map_or(String::new(), |a| seal::Keys::new(&a.key).to_tether.close(path, b""));
        line.write_all(format!("POST {path} HTTP/1.1\r\ncontent-length: {}\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
        line
    }

    fn call(place: &Path, raw: &str) -> String {
        let mut line = reach(place);
        line.within(Some(Duration::from_secs(20)));
        line.write_all(raw.as_bytes()).unwrap();
        let mut out = String::new();
        let _ = line.read_to_string(&mut out);
        out
    }

    /// As the mod does it, over either way.
    pub(crate) fn mod_calls(place: &Path, path: &str, body: &str) -> (String, String) {
        let keys = std::fs::read(place).ok().and_then(|b| serde_json::from_slice::<Address>(&b).ok()).map(|a| seal::Keys::new(&a.key));
        let body = keys.as_ref().map_or(body.to_string(), |k| k.to_tether.close(path, body.as_bytes()));
        let out = call(place, &format!("POST {path} HTTP/1.1\r\ncontent-length: {}\r\n\r\n{body}", body.len()));
        let (head, said) = out.split_once("\r\n\r\n").unwrap_or_default();
        let said = match &keys {
            Some(k) if head.contains(" 200 ") => String::from_utf8(k.to_mod.open(&format!("{path} {}", body.split('.').next().unwrap()), said).expect("signed").0).unwrap(),
            _ => said.into(),
        };
        (head.into(), said)
    }

    fn post(place: &Path, items: Value) -> String {
        mod_calls(place, "/in", &items.to_string()).0
    }

    fn until(f: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        while !f() {
            assert!(Instant::now() < end, "it did not come");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn what_became_of_given_words_is_told_whether_a_page_is_shown_or_not() {
        let f = folder("given");
        let doors = Doors::default();
        let told = Arc::new(Mutex::new(Vec::new()));
        let t = Arc::clone(&told);
        doors.on_given(move |tab, one| t.lock().unwrap().push((tab.to_string(), one)));
        let at = doors.open(&f.0, "1").unwrap();
        post(&at, json!([{ "what": "given", "n": 7 }, { "what": "given", "n": 8, "why": "stopped" }, { "what": "given" }]));
        until(|| told.lock().unwrap().len() == 2);
        assert_eq!(*told.lock().unwrap(), [("1".to_string(), Given { n: 7, why: None }), ("1".into(), Given { n: 8, why: Some("stopped".into()) })]);
        post(&at, json!([{ "what": "row" }]));
        assert_eq!(told.lock().unwrap().len(), 2, "each is told once");
    }

    #[test]
    fn what_claude_writes_arrives_and_only_for_its_own_session() {
        let f = folder("in");
        let doors = Doors::default();
        let heard = Arc::new(Mutex::new(Vec::new()));
        let h = Arc::clone(&heard);
        doors.on_heard(move |tab| h.lock().unwrap().push(tab.to_string()));
        let (a, b) = (doors.open(&f.0, "1").unwrap(), doors.open(&f.0, "2").unwrap());
        doors.front("1", true);
        assert!(post(&a, json!([{ "what": "piece", "block": "0.0", "text": "Hel" }, { "what": "piece", "block": "0.0", "text": "lo ü" }])).starts_with("HTTP/1.1 200"));
        assert_eq!(doors.texts("1"), [Text { id: 1, text: "Hello ü".into(), done: false }]);
        assert!(doors.texts("2").is_empty());
        post(&a, json!([{ "what": "end" }, { "what": "piece", "block": "0.2", "text": "More" }, { "what": "future" }, 7]));
        let texts = doors.texts("1");
        assert_eq!(texts.iter().map(|t| (t.id, t.done)).collect::<Vec<_>>(), [(1, true), (2, false)]);
        // the page asks for what it does not have
        assert_eq!(parts(&texts, Some((1, 5))), [Part { id: 1, from: 5, to: 8, text: " ü".into() }, Part { id: 2, from: 0, to: 4, text: "More".into() }]);
        assert_eq!(parts(&texts, Some((1, 7)))[0].from, 0, "in the middle of a letter");
        assert_eq!(parts(&texts, Some((1, 900)))[0].from, 0);
        post(&b, json!([{ "what": "piece", "block": "0.0", "text": "other" }]));
        until(|| heard.lock().unwrap().len() == 2);
        assert!(heard.lock().unwrap().iter().all(|t| t == "1"), "only the one in front");
        doors.drop_texts("1", &[1].into());
        assert_eq!(doors.texts("1").len(), 1);
        post(&a, json!([{ "what": "gap" }]));
        assert!(doors.texts("1").is_empty());
        // more than it keeps
        for _ in 0..3 {
            post(&a, json!([{ "what": "piece", "block": "1.0", "text": "x".repeat(100_000) }]));
        }
        assert_eq!(doors.texts("1")[0].text.len(), 200_000);
        // an answer that is over goes, and so does what nobody has looked at when the next one begins
        post(&a, json!([{ "what": "over" }]));
        assert_eq!(doors.texts("1").len(), 1);
        std::thread::sleep(SETTLED + Duration::from_millis(100));
        assert!(doors.texts("1").is_empty());
        post(&a, json!([{ "what": "piece", "block": "0.0", "text": "one" }, { "what": "over" }, { "what": "piece", "block": "0.0", "text": "two" }]));
        assert_eq!(doors.texts("1").iter().map(|t| t.text.as_str()).collect::<Vec<_>>(), ["two"]);
        doors.end("1");
        assert!(!a.exists() && b.exists() && !doors.live("1"));
    }

    #[test]
    fn a_request_of_the_program_before_is_not_taken_for_one_of_the_next() {
        let f = folder("next");
        let doors = Doors::default();
        let at = doors.open(&f.0, "1").unwrap();
        let ask = |at: PathBuf| std::thread::spawn(move || mod_calls(&at, "/orders", "").1);
        let old = ask(at.clone());
        until(|| doors.live("1"));
        assert_eq!(doors.open(&f.0, "1").unwrap(), at);
        assert!(old.join().unwrap().is_empty(), "it is let go");
        assert!(!doors.live("1"), "the next one has not come yet");
        let new = ask(at.clone());
        until(|| doors.live("1"));
        let d = doors.clone();
        let order = std::thread::spawn(move || d.order("1", json!({ "do": "read" }), Duration::from_secs(9)));
        let id = serde_json::from_str::<Value>(&new.join().unwrap()).unwrap()["id"].clone();
        post(&at, json!([{ "what": "answer", "id": id, "value": 5 }]));
        assert_eq!(order.join().unwrap(), Some(json!(5)));
        doors.end("1");
    }

    #[test]
    fn an_order_goes_to_the_mod_that_waits_and_its_answer_comes_back() {
        let f = folder("orders");
        let doors = Doors::default();
        let at = doors.open(&f.0, "1").unwrap();
        assert!(!doors.live("1") && doors.order("1", json!({ "do": "read" }), Duration::from_secs(9)).is_none(), "nobody is there");
        let ask = |at: PathBuf| std::thread::spawn(move || mod_calls(&at, "/orders", "").1);
        let (first, d) = (ask(at.clone()), doors.clone());
        until(|| doors.live("1"));
        // the mod asks anew, and the first request is nobody's
        let second = ask(at.clone());
        assert!(first.join().unwrap().is_empty());
        let order = std::thread::spawn(move || d.order("1", json!({ "do": "read" }), Duration::from_secs(9)));
        assert_eq!(second.join().unwrap(), r#"{"do":"read","id":1}"#);
        // one that nobody has asked for is not kept
        post(&at, json!([{ "what": "answer", "id": 7, "value": { "text": "no" } }, { "what": "answer", "id": 1, "value": { "text": "yes" } }]));
        assert_eq!(order.join().unwrap(), Some(json!({ "text": "yes" })));
        assert!(lock(&doors.get("1").unwrap().state).answers.is_empty());
        // one that was given up does not go out later
        assert!(doors.live("1") && doors.order("1", json!({ "do": "fill" }), Duration::from_millis(50)).is_none());
        assert!(lock(&doors.get("1").unwrap().state).order.is_none());
        let third = ask(at.clone());
        until(|| lock(&doors.get("1").unwrap().state).waits);
        doors.end("1");
        assert!(third.join().unwrap().is_empty(), "it is let go at the end");
    }

    #[test]
    fn a_command_of_the_person_is_heard_and_orders_go_one_after_the_other() {
        let f = folder("ran");
        let doors = Doors::default();
        let at = doors.open(&f.0, "1").unwrap();
        post(&at, json!([{ "what": "ran", "command": "model", "args": "haiku" }, { "what": "ran" }]));
        assert!(doors.ran("1", |name, args| (name, args) == ("model", "haiku")) && !doors.ran("1", |name, _| name == "clear"));
        doors.forget_submitted("1");
        assert!(!doors.ran("1", |_, _| true));

        // Two ask at once, and each gets the answer to its own question.
        let ask = |at: PathBuf| std::thread::spawn(move || mod_calls(&at, "/orders", "").1);
        let mut next = ask(at.clone());
        until(|| doors.live("1"));
        let both = ["one", "two"].map(|what| {
            let d = doors.clone();
            std::thread::spawn(move || d.order("1", json!({ "do": what }), Duration::from_secs(9)))
        });
        for _ in 0..2 {
            let order: Value = serde_json::from_str(&next.join().unwrap()).unwrap();
            post(&at, json!([{ "what": "answer", "id": order["id"], "value": order["do"] }]));
            next = ask(at.clone());
        }
        assert_eq!(both.map(|t| t.join().unwrap()), [Some(json!("one")), Some(json!("two"))]);
        until(|| lock(&doors.get("1").unwrap().state).waits);
        doors.end("1");
        assert!(next.join().unwrap().is_empty());
    }

    #[test]
    fn an_answer_beside_the_talk_waits_for_whoever_asked() {
        let f = folder("beside");
        let doors = Doors::default();
        let at = doors.open(&f.0, "1").unwrap();
        let d = doors.clone();
        let waits = std::thread::spawn(move || d.beside("1", "b", Duration::from_secs(5)));
        post(&at, json!([{ "what": "beside", "name": "a", "text": "One" }, { "what": "beside", "name": "b", "why": "api-error" }]));
        assert_eq!(waits.join().unwrap().unwrap()["why"], "api-error");
        for _ in 0..2 {
            assert_eq!(doors.beside("1", "a", Duration::ZERO).unwrap()["text"], "One", "a page that is read anew finds it again");
        }
        let next = std::thread::spawn({ let at = at.clone(); move || mod_calls(&at, "/orders", "") });
        until(|| doors.live("1"));
        assert_eq!(doors.beside("1", "c", Duration::from_millis(20)), None, "not yet");
        assert!(doors.texts("1").is_empty(), "nothing of it stands in the talk");
        doors.end("1");
        assert_eq!(doors.beside("1", "c", Duration::ZERO).unwrap()["why"], "gone");
        let _ = next.join();
    }

    #[test]
    fn a_mod_that_ends_in_the_middle_of_a_text_leaves_no_half_of_it() {
        let f = folder("ends");
        // By a socket, where there are any, and by a port.
        for dir in [f.0.clone(), f.0.join("x".repeat(90))] {
            let doors = Doors::default();
            let at = doors.open(&dir, "1").unwrap();
            let line = asks(&at, "/orders");
            until(|| doors.live("1"));
            post(&at, json!([{ "what": "piece", "block": "0.0", "text": "A whole one." }, { "what": "end" }, { "what": "piece", "block": "0.1", "text": "Half of" }]));
            // It is quiet for a while, and still there.
            std::thread::sleep(HUNG_UP * 2);
            assert!(doors.live("1") && doors.texts("1").len() == 2);
            drop(line);
            until(|| !doors.live("1"));
            assert!(doors.texts("1").is_empty());
            // An order for it waits for nobody.
            assert!(doors.order("1", json!({ "do": "read" }), Duration::from_secs(60)).is_none());
            // It comes back, and tells the rest.
            let _line = asks(&at, "/orders");
            until(|| doors.live("1"));
            post(&at, json!([{ "what": "piece", "block": "0.1", "text": " it." }]));
            assert_eq!(doors.texts("1").iter().map(|t| t.text.as_str()).collect::<Vec<_>>(), [" it."]);
            doors.end("1");
        }
    }

    #[test]
    fn what_is_no_request_changes_nothing() {
        let f = folder("bad");
        let doors = Doors::default();
        // so long that no socket has room there
        let deep = f.0.join("x".repeat(90));
        let at = doors.open(&deep, "1").unwrap();
        assert!(at.ends_with("view/1.json"));
        let no = |raw: &str, code: &str| {
            let said = call(&at, raw);
            assert!(said.starts_with(&format!("HTTP/1.1 {code}")), "{raw:.60}: {said}");
        };
        let piece = r#"[{"what":"piece","block":"0","text":"x"}]"#;
        let send = |path: &str, body: &str| format!("POST {path} HTTP/1.1\r\ncontent-length: {}\r\n\r\n{body}", body.len());
        no(&send("/in", piece), "403");
        no(&send("/orders", ""), "403");
        no(&send("/hello", ""), "403");
        let keys = seal::Keys::new(&serde_json::from_slice::<Address>(&std::fs::read(&at).unwrap()).unwrap().key);
        no(&send("/in", &seal::Keys::new("wrong").to_tether.close("/in", piece.as_bytes())), "403");
        // signed for something else
        no(&send("/in", &keys.to_tether.close("/orders", piece.as_bytes())), "403");
        no(&send("/in", &keys.to_tether.close("/in", b"[1,")), "400");
        no(&send("/secret", &keys.to_tether.close("/secret", b"")), "404");
        no("POST /in HTTP/1.1\r\ncontent-length: 99999999\r\n\r\n", "413");
        no("POST /in HTTP/1.1\r\ncontent-length: -1\r\n\r\n", "400");
        no("POST /in HTTP/1.1\r\ntransfer-encoding: chunked\r\n\r\n", "411");
        assert!(doors.texts("1").is_empty() && !doors.live("1"));
        assert!(post(&at, serde_json::from_str(piece).unwrap()).starts_with("HTTP/1.1 200"));
        assert_eq!(doors.texts("1").len(), 1);
    }

    #[test]
    fn the_next_tether_opens_the_same_door() {
        let f = folder("again");
        let old = Doors::default();
        let at = old.open(&f.0, "1").unwrap();
        // It ended without a word, and left its place.
        let new = Doors::default();
        new.again(&f.0, "1");
        new.again(&f.0, "2");
        assert!(new.get("1").is_some() && new.get("2").is_none());
        post(&at, json!([{ "what": "piece", "block": "0", "text": "x" }]));
        assert_eq!((new.texts("1").len(), old.texts("1").len()), (1, 0));
        // switched off and on again
        new.shut();
        assert!(new.get("1").is_none() && at.exists());
        new.again(&f.0, "1");
        post(&at, json!([{ "what": "submit", "text": "y" }]));
        assert!(new.submitted("1", |t| t == "y"));
        // What Claude suggests is over with the next word of anybody.
        post(&at, json!([{ "what": "suggest", "text": "count them" }]));
        assert_eq!(new.suggests("1").as_deref(), Some("count them"));
        post(&at, json!([{ "what": "submit", "text": "no" }]));
        assert_eq!(new.suggests("1"), None);
        post(&at, json!([{ "what": "suggest", "text": " " }]));
        assert_eq!(new.suggests("1"), None);
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(at.parent().unwrap()).unwrap().permissions()) & 0o777, 0o700);
    }

    #[test]
    fn nothing_of_a_port_is_left_behind() {
        let f = folder("port");
        let deep = f.0.join("x".repeat(90));
        let doors = Doors::default();
        let at = doors.open(&deep, "1").unwrap();
        let was = std::fs::read_to_string(&at).unwrap();
        let old: Address = serde_json::from_str(&was).unwrap();
        doors.shut();
        assert_eq!(std::fs::read_to_string(&at).unwrap(), "{}");
        // The port is free for anybody now.
        until(|| TcpListener::bind((Ipv4Addr::LOCALHOST, old.port)).is_ok());
        doors.again(&deep, "1");
        let new: Address = serde_json::from_slice(&std::fs::read(&at).unwrap()).unwrap();
        assert_ne!(new.key, old.key);
        assert!(post(&at, json!([])).contains(" 200 "));
        // What was closed with the old key is nothing here.
        let body = seal::Keys::new(&old.key).to_tether.close("/in", b"[]");
        assert!(call(&at, &format!("POST /in HTTP/1.1\r\ncontent-length: {}\r\n\r\n{body}", body.len())).starts_with("HTTP/1.1 403"));
        doors.end("1");
        assert!(!at.exists());
    }

    #[cfg(windows)]
    #[test]
    fn no_door_outside_the_persons_profile() {
        let f = Folder(PathBuf::from("C:\\Users\\Public").join(format!("td-public-{}", std::process::id())));
        assert!(Doors::default().open(&f.0, "1").is_err());
        assert!(!file_of(&f.0, "1").exists());
    }

    #[cfg(unix)]
    #[test]
    fn only_a_socket_of_this_user_in_a_folder_of_this_user_counts() {
        use std::os::unix::fs::PermissionsExt;
        let f = folder("whose");
        std::fs::create_dir_all(f.0.join("v")).unwrap();
        std::fs::set_permissions(f.0.join("v"), std::fs::Permissions::from_mode(0o777)).unwrap();
        // Something else with that name is no door that was there.
        std::fs::write(socket_of(&f.0, "1"), "").unwrap();
        std::os::unix::fs::symlink("/tmp", socket_of(&f.0, "2")).unwrap();
        let doors = Doors::default();
        doors.again(&f.0, "1");
        doors.again(&f.0, "2");
        assert!(doors.get("1").is_none() && doors.get("2").is_none());
        doors.open(&f.0, "3").unwrap();
        assert_eq!(std::fs::metadata(f.0.join("v")).unwrap().permissions().mode() & 0o777, 0o700, "nobody else gets in from now on");
        // A folder that only leads to another one is not taken.
        let g = folder("leads");
        std::os::unix::fs::symlink(f.0.join("v"), g.0.join("v")).unwrap();
        assert!(doors.open(&g.0, "4").is_err());
    }

    #[test]
    fn the_mod_has_a_folder_for_each_version() {
        let f = folder("mod");
        let at = unpacked(&f.0).unwrap();
        assert!(at.join("hooks/register.js").is_file() && at.join(".claude-plugin/plugin.json").is_file());
        std::fs::write(at.join(".claude-plugin/types"), "of Claude Code").unwrap();
        assert_eq!(unpacked(&f.0).unwrap(), at);
        assert!(at.join(".claude-plugin/types").is_file());
    }
}
