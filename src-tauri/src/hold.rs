//! Windows: every terminal lives in a small process of its own (`tether --hold`).
//!
//! A pseudoconsole cannot be handed to another process, as a terminal on a Mac or Linux can.
//! So it is never Tether's own: the holder has it from the start, and Tether is connected to
//! the holder. Tether can quit, crash or be replaced; the next one connects again.
//!
//! They talk over a connection inside this computer. The holder leaves a file in Tether's
//! folder, which only this user can read, with the port and two secrets: one to be let in, and
//! one by which the holder shows that it is the one meant.
//!
//! A newer Tether must understand the holders an older one left behind: new fields need a
//! default, and unknown frames are skipped.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};
use serde::{Deserialize, Serialize};

use crate::pty::Ended;
use crate::replay::History;
use crate::status::Scanner;

const SECRET: usize = 64;
/// For the first words of a connection, and for the history that comes with them.
const HELLO_WITHIN: Duration = Duration::from_secs(10);
/// What runs in a terminal gets this long to leave after it was closed.
const GRACE: Duration = Duration::from_secs(3);
/// Longer than a holder takes to end what does not listen.
#[cfg(any(all(windows, feature = "gui"), test))]
const ENDS_WITHIN: Duration = Duration::from_secs(10);
/// How long the holder stays after its program ended, to still show how it ended.
const LINGER: Duration = Duration::from_secs(24 * 3600);
/// More than any frame that is sent; a wrong length must not ask for all memory.
const MAX_FRAME: usize = 64 * 1024 * 1024;

const ATTACH: u8 = b'a';
const END: u8 = b'e';
const YES: u8 = b'y';
const BUSY: u8 = b'b';

// Frames to the holder.
const INPUT: u8 = b'I';
const SIZE: u8 = b'R';
const NOTE: u8 = b'N';
const SEEN: u8 = b'S';
const TOUCHED: u8 = b'T';
// Frames from the holder.
const ABOUT: u8 = b'H';
const PAST: u8 = b'P';
const DATA: u8 = b'D';
const EXIT: u8 = b'X';

type Io<T> = std::io::Result<T>;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

fn bad(what: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, what)
}

/// What a terminal is started with. It travels over a pipe: a command line is readable for
/// every program on the computer.
#[derive(Serialize, Deserialize)]
pub struct Start {
    pub id: String,
    pub argv: Vec<String>,
    pub cwd: Option<String>,
    pub env: Vec<(String, String)>,
    pub cols: u16,
    pub rows: u16,
    pub note: String,
    /// Of the program before it, whose conversation this one goes on with.
    #[serde(default)]
    pub seat: Option<u32>,
}

impl Start {
    pub fn new(cmd: &CommandBuilder, size: PtySize, id: &str, note: &str) -> Start {
        Start {
            id: id.into(),
            argv: cmd.get_argv().iter().map(|a| a.to_string_lossy().into_owned()).collect(),
            cwd: cmd.get_cwd().map(|c| c.to_string_lossy().into_owned()),
            env: cmd.iter_extra_env_as_str().map(|(k, v)| (k.into(), v.into())).collect(),
            cols: size.cols,
            rows: size.rows,
            note: note.into(),
            seat: None,
        }
    }
}

/// Where a holder is, as its file says.
#[derive(Clone, Serialize, Deserialize)]
pub struct Address {
    port: u16,
    /// The holder's own process.
    pub holder: u32,
    ask: String,
    answer: String,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct About {
    pub id: String,
    pub pid: Option<u32>,
    pub seat: Option<u32>,
    pub cols: u16,
    pub rows: u16,
    pub note: String,
    pub waits: bool,
    /// Whether something may stand at its prompt, as the Tether before said when it let go. None: it
    /// did not say.
    pub touched: Option<bool>,
    pub ended: Option<Ended>,
}

fn send(to: &mut impl Write, kind: u8, bytes: &[u8]) -> Io<()> {
    let mut head = [kind, 0, 0, 0, 0];
    head[1..].copy_from_slice(&(bytes.len() as u32).to_be_bytes());
    to.write_all(&head)?;
    to.write_all(bytes)
}

fn head(from: &mut impl Read) -> Io<(u8, usize)> {
    let mut h = [0u8; 5];
    from.read_exact(&mut h)?;
    let len = u32::from_be_bytes([h[1], h[2], h[3], h[4]]) as usize;
    if len > MAX_FRAME { Err(bad("a frame is too long")) } else { Ok((h[0], len)) }
}

fn frame(from: &mut impl Read) -> Io<(u8, Vec<u8>)> {
    let (kind, len) = head(from)?;
    let mut bytes = vec![0; len];
    from.read_exact(&mut bytes)?;
    Ok((kind, bytes))
}

// ---------------------------------------------------------------------------
// The holder
// ---------------------------------------------------------------------------

struct Line {
    about: About,
    history: History,
    /// The Tether that is connected. There is one at a time.
    page: Option<(u64, TcpStream)>,
    pages: u64,
    /// It was told to end, or it ended long ago.
    over: bool,
}

struct Holder {
    line: Mutex<Line>,
    changed: Condvar,
    /// Closed to end what runs in it, and closed for its reader to see an end.
    console: Mutex<Option<Box<dyn MasterPty + Send>>>,
    keys: Mutex<mpsc::Sender<Vec<u8>>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
}

impl Holder {
    fn open(start: Start) -> Result<Arc<Holder>, String> {
        let size = PtySize { rows: start.rows.max(1), cols: start.cols.max(1), pixel_width: 0, pixel_height: 0 };
        let mut cmd = CommandBuilder::from_argv(start.argv.iter().map(Into::into).collect());
        cmd.env_clear();
        for (k, v) in &start.env {
            cmd.env(k, v);
        }
        if let Some(cwd) = &start.cwd {
            cmd.cwd(cwd);
        }
        let pair = native_pty_system().openpty(size).map_err(|e| format!("openpty failed: {e}"))?;
        #[cfg(windows)]
        crate::os::stops_on_ctrl_c();
        let mut child = pair.slave.spawn_command(cmd).map_err(|e| format!("spawn failed: {e}"))?;
        drop(pair.slave);
        let killer = child.clone_killer();
        let failed = |mut k: Box<dyn ChildKiller + Send + Sync>, e: String| {
            let _ = k.kill();
            e
        };
        let mut reader = match pair.master.try_clone_reader() {
            Ok(r) => r,
            Err(e) => return Err(failed(killer, format!("pty reader failed: {e}"))),
        };
        let mut writer = match pair.master.take_writer() {
            Ok(w) => w,
            Err(e) => return Err(failed(killer, format!("pty writer failed: {e}"))),
        };
        // Not limited: a program that does not read must not keep a size or an end from getting through.
        let (keys, typed) = mpsc::channel::<Vec<u8>>();
        std::thread::spawn(move || {
            for bytes in typed {
                if writer.write_all(&bytes).and_then(|()| writer.flush()).is_err() {
                    return;
                }
            }
        });
        let about = About { id: start.id, pid: child.process_id(), seat: start.seat, cols: size.cols, rows: size.rows, note: start.note, waits: false, touched: None, ended: None };
        let holder = Arc::new(Holder {
            line: Mutex::new(Line { about, history: History::default(), page: None, pages: 0, over: false }),
            changed: Condvar::new(),
            console: Mutex::new(Some(pair.master)),
            keys: Mutex::new(keys),
            killer: Mutex::new(killer),
        });
        let h = Arc::clone(&holder);
        let reading = std::thread::spawn(move || {
            let mut buf = vec![0u8; 32 * 1024];
            let mut scanner = Scanner::default();
            loop {
                match reader.read(&mut buf) {
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                    Ok(0) | Err(_) => return,
                    Ok(n) => h.shown(&buf[..n], scanner.feed(&buf[..n])),
                }
            }
        });
        let h = Arc::clone(&holder);
        std::thread::spawn(move || {
            let status = child.wait();
            h.close();
            // Everything it said comes before how it ended.
            let _ = reading.join();
            h.ended(status.map(|s| Ended::of(s.exit_code(), s.signal())).unwrap_or_default());
        });
        Ok(holder)
    }

    fn close(&self) {
        let gone = lock(&self.console).take();
        // Outside the lock: this may wait until the last output has been read.
        drop(gone);
    }

    fn shown(&self, bytes: &[u8], waits: Option<bool>) {
        let page = {
            // One lock for both: a byte is in the history of a new page or is sent to it, never both.
            let mut l = lock(&self.line);
            l.history.push(bytes);
            l.about.waits = waits.unwrap_or(l.about.waits);
            l.page.as_ref().and_then(|(n, s)| Some((*n, s.try_clone().ok()?)))
        };
        // This waits while Tether does not read on, which is what stops a flooding program.
        if let Some((n, mut s)) = page {
            if send(&mut s, DATA, bytes).is_err() {
                self.left(n);
            }
        }
    }

    fn ended(&self, how: Ended) {
        let page = {
            let mut l = lock(&self.line);
            l.about.waits = false;
            l.about.ended = Some(how.clone());
            l.page.as_ref().and_then(|(_, s)| s.try_clone().ok())
        };
        if let (Some(mut s), Ok(how)) = (page, serde_json::to_vec(&how)) {
            let _ = send(&mut s, EXIT, &how);
        }
        self.changed.notify_all();
    }

    /// Tether is gone. The program runs on.
    fn left(&self, page: u64) {
        let mut l = lock(&self.line);
        if l.page.as_ref().is_some_and(|(n, _)| *n == page) {
            if let Some((_, s)) = l.page.take() {
                let _ = s.shutdown(Shutdown::Both);
            }
        }
    }

    fn has_ended(&self, within: Duration) -> bool {
        let until = Instant::now() + within;
        let mut l = lock(&self.line);
        while l.about.ended.is_none() {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            l = self.changed.wait_timeout(l, left).unwrap_or_else(|p| p.into_inner()).0;
        }
        true
    }

    /// What a closing terminal does, and the end for what does not listen.
    fn end(self: &Arc<Self>) {
        if let Some((_, s)) = lock(&self.line).page.take() {
            // The reader may wait for this page.
            let _ = s.shutdown(Shutdown::Both);
        }
        let h = Arc::clone(self);
        std::thread::spawn(move || h.close());
        if !self.has_ended(GRACE) {
            let _ = lock(&self.killer).kill();
            self.has_ended(GRACE);
        }
        lock(&self.line).over = true;
        self.changed.notify_all();
    }

    fn answer(self: &Arc<Self>, mut s: TcpStream, address: &Address) -> Io<()> {
        s.set_nodelay(true)?;
        s.set_read_timeout(Some(HELLO_WITHIN))?;
        s.set_write_timeout(Some(HELLO_WITHIN))?;
        let mut hello = [0u8; SECRET + 1];
        s.read_exact(&mut hello)?;
        // The time it takes says nothing about where two texts differ.
        let differ = hello[..SECRET].iter().zip(address.ask.as_bytes()).fold(0, |d, (a, b)| d | (a ^ b));
        if differ != 0 || address.ask.len() != SECRET {
            return Err(bad("a wrong secret"));
        }
        s.write_all(address.answer.as_bytes())?;
        match hello[SECRET] {
            END => {
                s.write_all(&[YES])?;
                self.end();
                Ok(())
            }
            ATTACH => {
                let page = {
                    let mut l = lock(&self.line);
                    if l.page.is_some() {
                        return s.write_all(&[BUSY]);
                    }
                    s.write_all(&[YES])?;
                    send(&mut s, ABOUT, &serde_json::to_vec(&l.about)?)?;
                    send(&mut s, PAST, &l.history.replay())?;
                    // From now on the person types again.
                    l.about.touched = None;
                    s.set_read_timeout(None)?;
                    s.set_write_timeout(None)?;
                    l.pages += 1;
                    let n = l.pages;
                    l.page = Some((n, s.try_clone()?));
                    n
                };
                let done = self.listen(&mut s);
                self.left(page);
                done
            }
            _ => Err(bad("an unknown question")),
        }
    }

    fn listen(&self, s: &mut TcpStream) -> Io<()> {
        loop {
            let (kind, bytes) = frame(s)?;
            match (kind, bytes.as_slice()) {
                (INPUT, _) => drop(lock(&self.keys).send(bytes)),
                (SIZE, &[a, b, c, d]) => {
                    let (cols, rows) = (u16::from_be_bytes([a, b]), u16::from_be_bytes([c, d]));
                    if let Some(m) = lock(&self.console).as_deref() {
                        let _ = m.resize(PtySize { cols, rows, pixel_width: 0, pixel_height: 0 });
                    }
                    let mut l = lock(&self.line);
                    (l.about.cols, l.about.rows) = (cols, rows);
                }
                (NOTE, note) => lock(&self.line).about.note = String::from_utf8_lossy(note).into_owned(),
                (SEEN, _) => lock(&self.line).about.waits = false,
                (TOUCHED, &[t]) => lock(&self.line).about.touched = Some(t != 0),
                _ => {}
            }
        }
    }
}

fn file_of(dir: &Path, holder: u32, n: u64) -> PathBuf {
    dir.join(if n == 0 { format!("keep-{holder}.json") } else { format!("keep-{holder}-{n}.json") })
}

/// Runs one terminal until its end. `tell` hears once where it is, or why it could not start.
fn hold(start: Start, dir: &Path, tell: impl FnOnce(Result<Address, String>)) {
    // In the tests several holders share a process.
    static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let ready = || -> Result<_, String> {
        let said = |e: std::io::Error| format!("the terminal cannot be reached: {e}");
        let secret = || {
            let mut b = [0u8; SECRET / 2];
            b.copy_from_slice(&iroh::SecretKey::generate().to_bytes());
            b.iter().map(|b| format!("{b:02x}")).collect::<String>()
        };
        let door = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(said)?;
        let port = door.local_addr().map_err(said)?.port();
        let address = Address { port, holder: std::process::id(), ask: secret(), answer: secret() };
        let file = file_of(dir, address.holder, COUNT.fetch_add(1, std::sync::atomic::Ordering::SeqCst));
        std::fs::create_dir_all(dir).map_err(said)?;
        let part = file.with_extension("part");
        let _ = std::fs::remove_file(&part);
        let mut f = crate::os::private(std::fs::OpenOptions::new().write(true).create_new(true)).open(&part).map_err(said)?;
        f.write_all(&serde_json::to_vec(&address).map_err(|e| e.to_string())?).map_err(|e| {
            let _ = std::fs::remove_file(&part);
            said(e)
        })?;
        drop(f);
        // Last, so that nothing runs that nobody can reach.
        let holder = Holder::open(start).inspect_err(|_| drop(std::fs::remove_file(&part)))?;
        if let Err(e) = std::fs::rename(&part, &file) {
            holder.end();
            return Err(said(e));
        }
        Ok((door, address, file, holder))
    };
    let (door, address, file, holder) = match ready() {
        Ok(r) => r,
        Err(e) => return tell(Err(e)),
    };
    let (h, a) = (Arc::clone(&holder), address.clone());
    std::thread::spawn(move || {
        for s in door.incoming() {
            if lock(&h.line).over {
                return;
            }
            let Ok(s) = s else {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            };
            let (h, a) = (Arc::clone(&h), a.clone());
            std::thread::spawn(move || h.answer(s, &a));
        }
    });
    let port = address.port;
    tell(Ok(address));

    let mut since = None;
    let mut l = lock(&holder.line);
    while !l.over {
        if l.about.ended.is_some() && since.get_or_insert_with(Instant::now).elapsed() > LINGER {
            l.over = true;
            break;
        }
        l = holder.changed.wait_timeout(l, Duration::from_secs(60)).unwrap_or_else(|p| p.into_inner()).0;
    }
    drop(l);
    let _ = std::fs::remove_file(file);
    // Wakes the door, for the tests: a process of its own just ends.
    let _ = TcpStream::connect((Ipv4Addr::LOCALHOST, port));
}

/// The whole life of `tether --hold`: what to start comes in, and where it is goes out.
pub fn run() -> i32 {
    let mut text = String::new();
    let start = std::io::stdin().read_to_string(&mut text).map_err(|e| e.to_string()).and_then(|_| serde_json::from_str(&text).map_err(|e| e.to_string()));
    let start = match start {
        Ok(s) => s,
        Err(e) => {
            eprintln!("tether --hold: {e}");
            return 2;
        }
    };
    let mut worked = true;
    hold(start, &crate::machines::config_dir(), |said| {
        worked = said.is_ok();
        let mut out = std::io::stdout();
        let _ = serde_json::to_writer(&mut out, &said).map_err(drop).and_then(|()| writeln!(out).map_err(drop));
        let _ = out.flush();
    });
    i32::from(!worked)
}

// ---------------------------------------------------------------------------
// Tether's side
// ---------------------------------------------------------------------------

/// A terminal in its holder, as Tether has it.
pub struct Held {
    address: Address,
    link: Arc<Mutex<TcpStream>>,
    ended: Arc<Mutex<Option<Ended>>>,
    /// What came with the connection and has not been read yet.
    first: Mutex<Vec<u8>>,
}

pub struct Reader {
    from: TcpStream,
    first: Vec<u8>,
    /// Left of the frame that is being read.
    left: usize,
    ended: Arc<Mutex<Option<Ended>>>,
}

/// The program in a holder.
pub struct Program(Arc<Mutex<Option<Ended>>>);

pub struct Keys(Arc<Mutex<TcpStream>>);

pub enum Refused {
    /// Another Tether has it.
    Busy,
    Gone(String),
}

fn knock(address: &Address, question: u8) -> Io<(TcpStream, u8)> {
    let mut s = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, address.port)), Duration::from_secs(2))?;
    s.set_nodelay(true)?;
    s.set_read_timeout(Some(HELLO_WITHIN))?;
    s.set_write_timeout(Some(HELLO_WITHIN))?;
    let mut hello = address.ask.clone().into_bytes();
    hello.push(question);
    s.write_all(&hello)?;
    let mut said = [0u8; SECRET + 1];
    s.read_exact(&mut said)?;
    if said[..SECRET] != *address.answer.as_bytes() {
        return Err(bad("another program answers"));
    }
    Ok((s, said[SECRET]))
}

impl Held {
    /// Connects to a holder. What the terminal has shown so far is the first that is read.
    pub fn attach(address: Address) -> Result<(Held, About), Refused> {
        let gone = |e: std::io::Error| Refused::Gone(e.to_string());
        let (mut s, said) = knock(&address, ATTACH).map_err(gone)?;
        if said != YES {
            return Err(Refused::Busy);
        }
        let ((ABOUT, about), (PAST, past)) = (frame(&mut s).map_err(gone)?, frame(&mut s).map_err(gone)?) else {
            return Err(Refused::Gone("an unexpected answer".into()));
        };
        let about: About = serde_json::from_slice(&about).map_err(|e| Refused::Gone(e.to_string()))?;
        s.set_read_timeout(None).and_then(|()| s.set_write_timeout(None)).map_err(gone)?;
        let ended = Arc::new(Mutex::new(about.ended.clone()));
        Ok((Held { address, link: Arc::new(Mutex::new(s)), ended, first: Mutex::new(past) }, about))
    }

    /// What was shown before, when it is not to be read as new.
    pub fn take_past(&self) -> Vec<u8> {
        std::mem::take(&mut lock(&self.first))
    }

    pub fn program(&self) -> Program {
        Program(Arc::clone(&self.ended))
    }

    pub fn keys(&self) -> Keys {
        Keys(Arc::clone(&self.link))
    }

    pub fn reader(&self) -> Io<Reader> {
        Ok(Reader { from: lock(&self.link).try_clone()?, first: self.take_past(), left: 0, ended: Arc::clone(&self.ended) })
    }

    pub fn resize(&self, cols: u16, rows: u16) -> Io<()> {
        let ([a, b], [c, d]) = (cols.to_be_bytes(), rows.to_be_bytes());
        send(&mut *lock(&self.link), SIZE, &[a, b, c, d])
    }

    pub fn note(&self, note: &str) {
        let _ = send(&mut *lock(&self.link), NOTE, note.as_bytes());
    }

    pub fn seen(&self) {
        let _ = send(&mut *lock(&self.link), SEEN, &[]);
    }

    /// Said just before `leave`: something may stand at its prompt, or not.
    pub fn touched(&self, touched: bool) {
        let _ = send(&mut *lock(&self.link), TOUCHED, &[u8::from(touched)]);
    }

    /// Ends the program and its holder. Returns once the holder has heard it.
    pub fn end(&self) {
        let _ = knock(&self.address, END);
    }

    /// Lets go: the program runs on, and the next Tether finds it.
    pub fn leave(&self) {
        let _ = lock(&self.link).shutdown(Shutdown::Both);
    }
}

impl Program {
    pub fn ended(&self) -> Option<Ended> {
        lock(&self.0).clone()
    }
}

impl Write for Keys {
    fn write(&mut self, bytes: &[u8]) -> Io<usize> {
        send(&mut *lock(&self.0), INPUT, bytes)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> Io<()> {
        Ok(())
    }
}

impl Reader {
    /// 0 when the terminal has ended.
    pub fn read(&mut self, buf: &mut [u8]) -> usize {
        if !self.first.is_empty() {
            let n = self.first.len().min(buf.len());
            buf[..n].copy_from_slice(&self.first[..n]);
            self.first.drain(..n);
            return n;
        }
        let n = self.next(buf).unwrap_or(0);
        if n == 0 {
            // Without a word from the holder: how it ended is not known.
            lock(&self.ended).get_or_insert_default();
        }
        n
    }

    fn next(&mut self, buf: &mut [u8]) -> Io<usize> {
        while self.left == 0 {
            // It had ended when this Tether came: the holder has nothing more to say.
            if lock(&self.ended).is_some() {
                return Ok(0);
            }
            match head(&mut self.from)? {
                (DATA, len) => self.left = len,
                (kind, len) => {
                    let mut bytes = vec![0; len];
                    self.from.read_exact(&mut bytes)?;
                    if kind == EXIT {
                        *lock(&self.ended) = serde_json::from_slice(&bytes).ok();
                        return Ok(0);
                    }
                }
            }
        }
        let max = self.left.min(buf.len());
        let n = self.from.read(&mut buf[..max])?;
        self.left -= n;
        Ok(n)
    }
}

/// Starts a terminal in a holder of its own.
pub fn start(what: Start) -> Result<(Held, About), String> {
    let address = spawn(what)?;
    Held::attach(address).map_err(|e| match e {
        Refused::Busy => "the new terminal is taken".into(),
        Refused::Gone(e) => format!("the new terminal does not answer: {e}"),
    })
}

/// The test program is not Tether, so its holders are threads.
#[cfg(test)]
fn spawn(what: Start) -> Result<Address, String> {
    let (tx, rx) = mpsc::channel();
    let dir = tests::dir();
    std::thread::spawn(move || hold(what, &dir, move |said| drop(tx.send(said))));
    rx.recv().map_err(|e| e.to_string())?
}

#[cfg(not(test))]
fn spawn(what: Start) -> Result<Address, String> {
    use std::io::BufRead;
    use std::process::{Command, Stdio};
    let failed = |e: std::io::Error| format!("the terminal's process: {e}");
    let mut cmd = Command::new(program().map_err(failed)?);
    // Not in the folder of the session: that could not be renamed as long as the holder lives.
    cmd.arg("--hold").current_dir(crate::util::home());
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = crate::os::spawn_free(&mut cmd).map_err(failed)?;
    let text = serde_json::to_vec(&what).map_err(|e| e.to_string())?;
    child.stdin.take().ok_or("the terminal's process takes nothing")?.write_all(&text).map_err(failed)?;
    let mut line = String::new();
    let out = child.stdout.take().ok_or("the terminal's process says nothing")?;
    std::io::BufReader::new(out).read_line(&mut line).map_err(failed)?;
    serde_json::from_str::<Result<Address, String>>(&line).map_err(|_| "the terminal's process ended at once".to_string())?
}

/// Holders run from a copy: Windows does not let a program be replaced or deleted while it
/// runs, and the installer ends everything that has Tether's own name.
#[cfg(not(test))]
fn program() -> Io<PathBuf> {
    let exe = match std::env::var_os("TETHER_HOLDER") {
        Some(p) => PathBuf::from(p),
        None => std::env::current_exe()?,
    };
    let m = std::fs::metadata(&exe)?;
    let when = m.modified()?.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let dir = crate::machines::config_dir().join("hold");
    let copy = dir.join(format!("holder-{}-{when}-{}.exe", env!("CARGO_PKG_VERSION"), m.len()));
    if copy.is_file() {
        return Ok(copy);
    }
    std::fs::create_dir_all(&dir)?;
    // Those that still hold something stay: they cannot be deleted.
    for old in std::fs::read_dir(&dir)?.flatten() {
        let _ = std::fs::remove_file(old.path());
    }
    let part = dir.join(format!("part-{}", std::process::id()));
    std::fs::copy(&exe, &part).inspect_err(|_| drop(std::fs::remove_file(&part)))?;
    match std::fs::rename(&part, &copy) {
        // Another one was faster.
        Err(_) if copy.is_file() => drop(std::fs::remove_file(&part)),
        other => other?,
    }
    Ok(copy)
}

/// The holders that left a file in `dir` and are still there.
pub fn all(dir: &Path) -> Vec<Address> {
    let mut found = Vec::new();
    for path in std::fs::read_dir(dir).into_iter().flatten().flatten().map(|f| f.path()) {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if !name.starts_with("keep-") || !name.ends_with(".json") {
            continue;
        }
        let Some(a) = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice::<Address>(&b).ok()) else { continue };
        if crate::os::alive(a.holder) {
            found.push(a);
        } else {
            // A restart of the computer; only the file is left.
            let _ = std::fs::remove_file(&path);
        }
    }
    found
}

/// Ends every terminal in `dir`, for an uninstaller. It asks the holders, as closing a tab does.
/// What does not listen is ended when it runs from this folder: a number alone proves nothing,
/// Windows gives it out again.
#[cfg(any(all(windows, feature = "gui"), test))]
pub fn end_all(dir: &Path) {
    for address in all(dir) {
        std::thread::spawn(move || knock(&address, END));
    }
    // Each takes its file away when it is through.
    let until = Instant::now() + ENDS_WITHIN;
    while !all(dir).is_empty() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(100));
    }
    #[cfg(windows)]
    for last in [false, true] {
        let left = crate::os::programs_in(&dir.join("hold"));
        if left.is_empty() {
            return;
        }
        if last {
            left.into_iter().for_each(crate::os::terminate);
        }
        // A holder that is through still has to leave.
        std::thread::sleep(Duration::from_secs(1));
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn dir() -> PathBuf {
        std::env::temp_dir().join(format!("tether-hold-{}", std::process::id()))
    }

    fn shell(line: &str) -> Start {
        let argv: &[&str] = if cfg!(windows) { &["cmd.exe", "/d", "/q", "/c", line] } else { &["/bin/sh", "-c", line] };
        Start {
            id: "pty-7".into(),
            argv: argv.iter().map(|a| a.to_string()).collect(),
            cwd: None,
            env: crate::util::base_env().into_iter().collect(),
            cols: 80,
            rows: 24,
            note: "first".into(),
            seat: Some(3),
        }
    }

    /// A terminal that waits, with its holder in `dir` and no Tether connected. Returns its program.
    pub fn left_in(dir: &Path) -> u32 {
        let (tx, rx) = mpsc::channel();
        let at = dir.to_path_buf();
        std::thread::spawn(move || hold(shell(ASK), &at, move |said| drop(tx.send(said))));
        let (held, about) = Held::attach(rx.recv().unwrap().unwrap()).ok().unwrap();
        held.leave();
        about.pid.unwrap()
    }

    /// Reads until `want` has come, or the end.
    fn until(held: &Held, r: &mut Reader, want: &str) -> String {
        let (mut all, mut buf) = (Vec::new(), [0u8; 4096]);
        loop {
            let n = r.read(&mut buf);
            all.extend(&buf[..n]);
            // A Windows console asks where the cursor is.
            if all.ends_with(b"\x1b[6n") {
                held.keys().write_all(b"\x1b[1;1R").unwrap();
            }
            let text = String::from_utf8_lossy(&all).into_owned();
            if n == 0 || text.contains(want) {
                return text;
            }
        }
    }

    const ASK: &str = if cfg!(windows) { "echo ready& set /p x=& call echo got-%^x%& set /p y=" } else { "echo ready; read x; echo got-$x; read y" };

    #[test]
    fn a_program_outlives_the_tether_that_started_it() {
        let (held, about) = start(shell(ASK)).ok().unwrap();
        let pid = about.pid.unwrap();
        let mut r = held.reader().unwrap();
        assert!(until(&held, &mut r, "ready").contains("ready"));
        let address = held.address.clone();
        assert!(matches!(Held::attach(address.clone()), Err(Refused::Busy)), "two at a time");
        assert_eq!(about.touched, None);
        held.note("second");
        held.resize(100, 30).unwrap();
        held.keys().write_all(b"abc\r").unwrap();
        assert!(until(&held, &mut r, "got-abc").contains("got-abc"));
        held.touched(false);
        held.leave();
        // The end of the line may come on its own.
        assert_eq!(until(&held, &mut r, "never").trim(), "");

        let again = (0..100).find_map(|_| {
            std::thread::sleep(Duration::from_millis(20));
            Held::attach(address.clone()).ok()
        });
        let (next, about) = again.expect("the next one is not let in");
        assert_eq!((about.id.as_str(), about.pid, about.note.as_str(), about.cols, about.rows), ("pty-7", Some(pid), "second", 100, 30));
        assert_eq!(about.seat, Some(3), "as it was started");
        assert!(about.ended.is_none() && about.touched == Some(false));
        assert!(String::from_utf8_lossy(&next.take_past()).contains("got-abc"));
        next.end();
        let mut r = next.reader().unwrap();
        until(&next, &mut r, "never");
        assert!((0..200).any(|_| {
            std::thread::sleep(Duration::from_millis(50));
            !crate::os::alive(pid)
        }));
    }

    #[test]
    fn how_it_ended_is_told_also_later() {
        let (held, _) = start(shell("exit 7")).ok().unwrap();
        let mut r = held.reader().unwrap();
        until(&held, &mut r, "never");
        assert_eq!(held.program().ended().and_then(|e| e.code), Some(7));
        held.leave();
        std::thread::sleep(Duration::from_millis(200));
        let (next, about) = Held::attach(held.address.clone()).ok().unwrap();
        assert_eq!(about.ended.and_then(|e| e.code), Some(7));
        // It ended before this one came, so no word about it follows: reading must not wait for one.
        let mut r = next.reader().unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while r.read(&mut buf) > 0 {}
            let _ = tx.send(());
        });
        rx.recv_timeout(Duration::from_secs(5)).expect("reading waits for an end that was already told");
        assert_eq!(next.program().ended().and_then(|e| e.code), Some(7));
        next.end();
        let gone = (0..100).any(|_| {
            std::thread::sleep(Duration::from_millis(50));
            Held::attach(held.address.clone()).is_err()
        });
        assert!(gone, "the holder stays for nobody");
    }

    #[test]
    fn nobody_is_let_in_without_the_secret() {
        let (held, _) = start(shell(ASK)).ok().unwrap();
        let mut other = held.address.clone();
        other.ask = "0".repeat(SECRET);
        held.leave();
        assert!(knock(&other, ATTACH).is_err() && knock(&other, END).is_err());
        let mut other = held.address.clone();
        other.answer = "0".repeat(SECRET);
        assert!(knock(&other, ATTACH).is_err(), "a stranger on the port is believed");
        held.end();
    }

    #[test]
    fn a_page_that_does_not_read_stops_nobody_from_ending_it() {
        let line = if cfg!(windows) { "for /l %i in (0,0,1) do @echo flood-flood-flood-flood" } else { "while :; do echo flood-flood-flood-flood; done" };
        let (held, about) = start(shell(line)).ok().unwrap();
        std::thread::sleep(Duration::from_millis(700));
        let t = Instant::now();
        held.end();
        assert!(t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());
        assert!((0..200).any(|_| {
            std::thread::sleep(Duration::from_millis(50));
            !crate::os::alive(about.pid.unwrap())
        }));
    }
}
