//! Terminals on a paired machine.
//!
//! The program belongs to the Tether over there, which keeps what it has shown. So a lost
//! connection only means that this side has to attach again; the program never notices.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use iroh::endpoint::{RecvStream, SendStream};
use iroh::EndpointId;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::runtime::Handle;
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

use super::net::Net;
use super::wire;
use crate::pty::{OnEvent, PtyManager};
use crate::types::{PtyEvent, PtyInfo, PtySpec};

const ID_PREFIX: &str = "far-";
const CALL_WAIT: Duration = Duration::from_secs(20);
/// Opening may wait for the other machine's login shell.
const OPEN_WAIT: Duration = Duration::from_secs(60);
const RETRY_FIRST: Duration = Duration::from_secs(1);
const RETRY_LAST: Duration = Duration::from_secs(15);
/// A Tether that starts again has none of its terminals for a moment, and versions before 0.5
/// then say they are gone. This long after a lost connection that is not believed.
const SETTLE: Duration = Duration::from_secs(30);
/// How long a closed tab's program is chased on a machine that is not reachable.
const KILL_TRIES: u32 = 40;
/// Longest single piece of input: a large paste.
const MAX_INPUT: usize = 32 * 1024 * 1024;
const GONE: &str = "no such pty";
/// The end of a program that ended while there was no line to it: nobody here saw how. The page knows it as `UNSEEN`.
const UNSEEN: i32 = i32::MIN;

fn lock<T: ?Sized>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The first message on a terminal's stream.
#[derive(Clone, Serialize, Deserialize)]
pub enum Start {
    Open { spec: PtySpec, note: String },
    Attach { id: String },
}

// ---------------------------------------------------------------- messages, one tag byte each

fn from_event(e: PtyEvent) -> Vec<u8> {
    let raw = |data: &str| STANDARD.decode(data).unwrap_or_default();
    match e {
        PtyEvent::Data { data } => [b"D".as_slice(), &raw(&data)].concat(),
        PtyEvent::Replay { data, cols, rows } => {
            [b"R".as_slice(), &cols.to_be_bytes(), &rows.to_be_bytes(), &raw(&data)].concat()
        }
        PtyEvent::Taken => b"T".to_vec(),
        // A Tether before this one skips what it does not know.
        PtyEvent::Runs { note, anew } => [b"N".as_slice(), &[u8::from(anew)], note.as_bytes()].concat(),
        PtyEvent::Exit { code } => [b"X".as_slice(), code.map(|c| c.to_string()).unwrap_or_default().as_bytes()].concat(),
    }
}

fn to_event(m: &[u8]) -> Option<PtyEvent> {
    let u16_at = |i: usize| Some(u16::from_be_bytes(m.get(i..i + 2)?.try_into().ok()?));
    match m.first()? {
        b'D' => Some(PtyEvent::Data { data: STANDARD.encode(&m[1..]) }),
        b'R' => Some(PtyEvent::Replay { cols: u16_at(1)?, rows: u16_at(3)?, data: STANDARD.encode(m.get(5..)?) }),
        b'T' => Some(PtyEvent::Taken),
        b'N' => Some(PtyEvent::Runs { anew: *m.get(1)? == 1, note: std::str::from_utf8(&m[2..]).ok()?.into() }),
        b'X' => Some(PtyEvent::Exit { code: std::str::from_utf8(&m[1..]).ok()?.parse().ok() }),
        _ => None,
    }
}

fn size_message(cols: u16, rows: u16) -> Vec<u8> {
    [b"S".as_slice(), &cols.to_be_bytes(), &rows.to_be_bytes()].concat()
}

// ---------------------------------------------------------------- the side that runs the program

pub async fn serve(mgr: PtyManager, start: Start, mut tx: SendStream, mut rx: RecvStream) {
    let (events, mut queue) = mpsc::channel::<Vec<u8>>(8);
    // Called on the terminal's own thread, which waits when the line is slow.
    let on_event: OnEvent = Box::new(move |e| drop(events.blocking_send(from_event(e))));
    let opened = tokio::task::spawn_blocking({
        let mgr = mgr.clone();
        move || match start {
            // Always a program on this machine: nobody is passed on to a third one.
            Start::Open { spec, note } => {
                mgr.open_page(PtySpec { machine: "local".into(), ..spec }, note, on_event).inspect(|(id, _)| mgr.is_of_another(id))
            }
            Start::Attach { id } => mgr.attach_page(&id, on_event).map(|page| (id, page)),
        }
    })
    .await
    .unwrap_or_else(|_| Err("the terminal could not be opened".into()));
    let (id, page) = match opened {
        Ok(v) => v,
        Err(e) => {
            let _ = wire::send(&mut tx, &Err::<String, String>(e)).await;
            let _ = tx.finish();
            return;
        }
    };

    // Input waits for the program to read it. Its own queue, so that acknowledgements, which
    // may be what the program is waiting for, get past it.
    let (input, mut typed) = mpsc::unbounded_channel::<Vec<u8>>();
    tokio::spawn({
        let (mgr, id) = (mgr.clone(), id.clone());
        async move {
            while let Some(bytes) = typed.recv().await {
                let (mgr, id) = (mgr.clone(), id.clone());
                let _ = tokio::task::spawn_blocking(move || {
                    mgr.typed(&id, &bytes);
                    mgr.write(&id, &bytes)
                }).await;
            }
        }
    });

    let send = async {
        wire::send(&mut tx, &Ok::<String, String>(id.clone())).await?;
        while let Some(m) = queue.recv().await {
            wire::send_bytes(&mut tx, &m).await?;
        }
        tx.finish().map_err(|e| e.to_string())
    };
    let receive = async {
        while let Ok(m) = wire::recv_bytes(&mut rx, MAX_INPUT).await {
            let num = |r: std::ops::Range<usize>| m.get(r).map(|b| b.iter().fold(0u64, |n, x| n << 8 | *x as u64));
            match m.first() {
                Some(b'W') => drop(input.send(m[1..].to_vec())),
                Some(b'A') => mgr.ack(&id, num(1..9).unwrap_or(0)),
                Some(b'S') => {
                    if let (Some(c), Some(r)) = (num(1..3), num(3..5)) {
                        let _ = mgr.resize(&id, c as u16, r as u16);
                    }
                }
                Some(b'V') => mgr.seen(&id),
                Some(b'K') => return drop(mgr.kill(&id)),
                _ => {}
            }
        }
    };
    tokio::select! {
        _ = send => {}
        _ = receive => {}
    }
    // The program runs on, unless it ended or was closed.
    mgr.leave(&id, &page);
}

// ---------------------------------------------------------------- the side that shows it

enum Ask {
    Send(Vec<u8>),
    Resize(u16, u16),
    /// A page shows it from now on, from the beginning.
    Attach,
    /// No page shows it. It must not wait for one.
    Leave,
    Kill,
}

struct Far {
    peer: EndpointId,
    remote: String,
    note: String,
    asks: UnboundedSender<Ask>,
    page: Arc<Mutex<Option<OnEvent>>>,
}

#[derive(Serialize, Deserialize)]
struct SavedFar {
    peer: EndpointId,
    remote: String,
    note: String,
}

#[derive(Default)]
struct Table {
    next: u64,
    all: BTreeMap<u64, Far>,
}

/// Terminals this machine shows and another one runs.
#[derive(Clone)]
pub struct FarTerms {
    net: Arc<Net>,
    rt: Handle,
    table: Arc<Mutex<Table>>,
    /// Which ones there are, for the Tether after this one.
    file: PathBuf,
    /// The table was emptied for that one.
    kept: Arc<AtomicBool>,
}

pub fn is_far(id: &str) -> bool {
    id.starts_with(ID_PREFIX)
}

fn number(id: &str) -> u64 {
    id.strip_prefix(ID_PREFIX).and_then(|n| n.parse().ok()).unwrap_or(0)
}

enum End {
    Exited(Option<i32>),
    Killed,
    Left,
    Again,
    Lost,
}

impl FarTerms {
    pub fn new(net: Arc<Net>, rt: Handle, file: PathBuf) -> FarTerms {
        let far = FarTerms { net, rt, table: Arc::default(), file, kept: Arc::default() };
        let saved: Vec<SavedFar> = std::fs::read(&far.file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        for s in saved {
            far.insert(s.peer, s.remote, s.note, None, None);
        }
        far
    }

    fn save(&self, table: &Table) {
        let all: Vec<SavedFar> = table
            .all
            .values()
            .map(|f| SavedFar { peer: f.peer, remote: f.remote.clone(), note: f.note.clone() })
            .collect();
        let saved = serde_json::to_vec(&all).map_err(|e| e.to_string());
        if let Err(e) = saved.and_then(|b| super::store::write_private(&self.file, &b)) {
            eprintln!("terminals on other machines could not be noted: {e}");
        }
    }

    fn insert(&self, peer: EndpointId, remote: String, note: String, page: Option<OnEvent>, line: Option<(SendStream, RecvStream)>) -> String {
        let (asks, asked) = mpsc::unbounded_channel();
        let page = Arc::new(Mutex::new(page));
        let mut table = lock(&self.table);
        table.next += 1;
        let n = table.next;
        table.all.insert(n, Far { peer, remote: remote.clone(), note, asks, page: Arc::clone(&page) });
        self.save(&table);
        self.rt.spawn(self.clone().run(n, peer, remote, page, asked, line));
        format!("{ID_PREFIX}{n}")
    }

    /// Blocks until the program over there has started.
    pub fn open(&self, peer: EndpointId, spec: PtySpec, note: String, page: OnEvent) -> Result<String, String> {
        let start = Start::Open { spec, note: note.clone() };
        let (remote, tx, rx) = self.rt.block_on(self.net.terminal(peer, &start, OPEN_WAIT))?;
        Ok(self.insert(peer, remote, note, Some(page), Some((tx, rx))))
    }

    fn ask(&self, id: &str, ask: Ask) -> Result<(), String> {
        let table = lock(&self.table);
        let far = table.all.get(&number(id)).ok_or_else(|| format!("{GONE}: {id}"))?;
        far.asks.send(ask).map_err(|_| format!("{GONE}: {id}"))
    }

    pub fn attach(&self, id: &str, page: OnEvent) -> Result<(), String> {
        {
            let table = lock(&self.table);
            let far = table.all.get(&number(id)).ok_or_else(|| format!("{GONE}: {id}"))?;
            *lock(&far.page) = Some(page);
        }
        self.ask(id, Ask::Attach)
    }

    pub fn write(&self, id: &str, data: &[u8]) -> Result<(), String> {
        self.ask(id, Ask::Send([b"W", data].concat()))
    }

    pub fn resize(&self, id: &str, cols: u16, rows: u16) -> Result<(), String> {
        self.ask(id, Ask::Resize(cols, rows))
    }

    pub fn ack(&self, id: &str, bytes: u64) {
        let _ = self.ask(id, Ask::Send([b"A".as_slice(), &bytes.to_be_bytes()].concat()));
    }

    pub fn seen(&self, id: &str) {
        let _ = self.ask(id, Ask::Send(b"V".to_vec()));
    }

    pub fn kill(&self, id: &str) {
        let _ = self.ask(id, Ask::Kill);
    }

    /// For a terminal that somebody else opened there. Attaching shows it.
    pub fn adopt(&self, peer: EndpointId, remote: &str, note: String) -> String {
        let known = lock(&self.table).all.iter().find(|(_, f)| f.peer == peer && f.remote == remote).map(|(n, _)| *n);
        match known {
            Some(n) => format!("{ID_PREFIX}{n}"),
            None => self.insert(peer, remote.into(), note, None, None),
        }
    }

    pub fn let_go(&self, id: &str) {
        let n = number(id);
        self.forget(n);
    }

    pub fn forget_peer(&self, peer: EndpointId) {
        let mut table = lock(&self.table);
        table.all.retain(|_, f| f.peer != peer);
        self.save(&table);
    }

    pub fn set_note(&self, id: &str, note: String) {
        let mut table = lock(&self.table);
        if let Some(far) = table.all.get_mut(&number(id)) {
            far.note = note;
            self.save(&table);
        }
    }

    pub fn list(&self) -> Vec<PtyInfo> {
        let table = lock(&self.table);
        table.all.iter().map(|(n, f)| PtyInfo { id: format!("{ID_PREFIX}{n}"), note: f.note.clone(), shown: lock(&f.page).is_some(), pid: None }).collect()
    }

    /// Id here, machine, and id there. None after `keep`.
    pub fn places(&self) -> Option<Vec<(String, String, String)>> {
        let all = lock(&self.table).all.iter().map(|(n, f)| (format!("{ID_PREFIX}{n}"), super::machine_id(&f.peer), f.remote.clone())).collect();
        (!self.kept.load(Ordering::SeqCst)).then_some(all)
    }

    pub fn detach_all(&self) {
        for far in lock(&self.table).all.values() {
            *lock(&far.page) = None;
            let _ = far.asks.send(Ask::Leave);
        }
    }

    /// Ends every program, for a Tether that quits. Waits a moment, because nothing is sent
    /// after this process is gone.
    pub fn kill_all(&self) {
        let all: Vec<(EndpointId, String)> = {
            let mut table = lock(&self.table);
            // After `keep` there is nothing here to end, and the note belongs to the next Tether.
            if table.all.is_empty() {
                return;
            }
            let all = std::mem::take(&mut table.all).into_values().map(|f| (f.peer, f.remote)).collect();
            self.save(&table);
            all
        };
        let calls: Vec<_> = all
            .into_iter()
            .map(|(peer, remote)| {
                let net = Arc::clone(&self.net);
                self.rt.spawn(async move { net.call(peer, "pty_kill", json!({ "id": remote }), Duration::from_secs(3)).await })
            })
            .collect();
        self.rt.block_on(async {
            for c in calls {
                let _ = c.await;
            }
        });
    }

    /// Lets go of every terminal for the Tether after this one: the note on disk stays.
    pub fn keep(&self) {
        self.kept.store(true, Ordering::SeqCst);
        lock(&self.table).all.clear();
    }

    fn forget(&self, n: u64) {
        let mut table = lock(&self.table);
        if table.all.remove(&n).is_some() {
            self.save(&table);
        }
    }

    async fn run(
        self,
        n: u64,
        peer: EndpointId,
        remote: String,
        page: Arc<Mutex<Option<OnEvent>>>,
        mut asked: UnboundedReceiver<Ask>,
        mut line: Option<(SendStream, RecvStream)>,
    ) {
        let tell = |e: PtyEvent| {
            if let Some(f) = &*lock(&page) {
                f(e);
            }
        };
        let note = |text: &str| tell(PtyEvent::Data { data: STANDARD.encode(format!("\r\n\x1b[0;2m{text}\x1b[0m\r\n")) });
        let mut size = None;
        // Without a line there is no page yet either: after a restart one has to ask first.
        let mut wanted = line.is_some();
        let mut pause = RETRY_FIRST;
        // The person has been told why nothing moves.
        let mut told = false;
        let mut lost: Option<tokio::time::Instant> = None;
        loop {
            let end = match line.take() {
                Some((tx, rx)) => {
                    pause = RETRY_FIRST;
                    told = false;
                    self.show(tx, rx, &mut asked, &mut size, &tell).await
                }
                None if !wanted => match asked.recv().await {
                    Some(Ask::Attach) => End::Again,
                    Some(Ask::Kill) => End::Killed,
                    Some(Ask::Resize(c, r)) => {
                        size = Some((c, r));
                        continue;
                    }
                    Some(_) => continue,
                    None => return,
                },
                None => {
                    let start = Start::Attach { id: remote.clone() };
                    match self.net.terminal(peer, &start, CALL_WAIT).await {
                        Ok((_, tx, rx)) => {
                            line = Some((tx, rx));
                            continue;
                        }
                        // It ended, or the Tether over there was closed.
                        Err(e) if e.contains(GONE) && lost.is_none_or(|t| t.elapsed() > SETTLE) => {
                            note("the program is no longer running on the other machine");
                            End::Exited(Some(UNSEEN))
                        }
                        Err(e) => {
                            if !std::mem::replace(&mut told, true) {
                                note(&format!("{e} This tab keeps trying; the program over there runs on."));
                            }
                            // Typed blindly, so not sent later: it could answer another question.
                            let until = tokio::time::Instant::now() + pause;
                            pause = (pause * 2).min(RETRY_LAST);
                            let mut end = None;
                            while let Ok(ask) = tokio::time::timeout_at(until, asked.recv()).await {
                                end = match ask {
                                    None => return,
                                    Some(Ask::Kill) => Some(End::Killed),
                                    Some(Ask::Leave) => Some(End::Left),
                                    Some(Ask::Attach) => Some(End::Again),
                                    Some(Ask::Resize(c, r)) => {
                                        size = Some((c, r));
                                        None
                                    }
                                    Some(Ask::Send(_)) => None,
                                };
                                if end.is_some() {
                                    break;
                                }
                            }
                            match end {
                                Some(e) => e,
                                None => continue,
                            }
                        }
                    }
                }
            };
            match end {
                End::Again => wanted = true,
                End::Left => wanted = false,
                End::Lost => {
                    told = true;
                    lost = Some(tokio::time::Instant::now());
                    note("connection lost; the program keeps running and this tab reconnects by itself");
                }
                End::Exited(code) => {
                    self.forget(n);
                    return tell(PtyEvent::Exit { code });
                }
                End::Killed => {
                    self.forget(n);
                    return self.chase(peer, remote).await;
                }
            }
        }
    }

    /// One connection's worth of a terminal.
    async fn show(
        &self,
        mut tx: SendStream,
        mut rx: RecvStream,
        asked: &mut UnboundedReceiver<Ask>,
        size: &mut Option<(u16, u16)>,
        tell: &impl Fn(PtyEvent),
    ) -> End {
        let (got, mut events) = mpsc::channel::<PtyEvent>(8);
        // A read that is given up half-way loses its place, so it gets a task of its own.
        let reader = tokio::spawn(async move {
            while let Ok(m) = wire::recv_bytes(&mut rx, wire::MAX_FRAME).await {
                let Some(e) = to_event(&m) else { continue };
                if got.send(e).await.is_err() {
                    return;
                }
            }
        });
        // The other side stops reading when the program ends, before its last words are read
        // here. So a failed send decides nothing: the end of what arrives does.
        let mut deaf = match *size {
            Some((c, r)) => wire::send_bytes(&mut tx, &size_message(c, r)).await.is_err(),
            None => false,
        };
        let end = loop {
            tokio::select! {
                e = events.recv() => match e {
                    Some(PtyEvent::Exit { code }) => break End::Exited(code),
                    // Not taken back by itself: two devices would pull it to and fro.
                    Some(PtyEvent::Taken) => {
                        tell(PtyEvent::Taken);
                        break End::Left;
                    }
                    Some(e) => tell(e),
                    None => break End::Lost,
                },
                ask = asked.recv() => {
                    let m = match ask {
                        None | Some(Ask::Leave) => break End::Left,
                        Some(Ask::Attach) => break End::Again,
                        Some(Ask::Kill) => break End::Killed,
                        Some(Ask::Send(m)) => m,
                        Some(Ask::Resize(c, r)) => {
                            *size = Some((c, r));
                            size_message(c, r)
                        }
                    };
                    if !deaf {
                        deaf = wire::send_bytes(&mut tx, &m).await.is_err();
                    }
                }
            }
        };
        reader.abort();
        end
    }

    /// The tab was closed, so its program has to end, also when the machine is away just now.
    async fn chase(&self, peer: EndpointId, remote: String) {
        for _ in 0..KILL_TRIES {
            if self.net.call(peer, "pty_kill", json!({ "id": remote }), CALL_WAIT).await.is_ok() {
                return;
            }
            tokio::time::sleep(RETRY_LAST).await;
        }
        eprintln!("a closed tab's program may still run on a machine that is not reachable");
    }
}
