//! Terminals on a paired machine.
//!
//! The program belongs to the Tether over there, which keeps what it has shown. So a lost
//! connection only means that this side has to attach again; the program never notices.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use iroh::endpoint::{RecvStream, SendStream};
use iroh::EndpointId;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::runtime::Handle;
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use super::net::Net;
use super::wire;
use crate::pty::{OnEvent, PtyManager, HIGH_WATER};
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
/// Over a relay, all terminals of one machine that nobody looks at are read no faster than this
/// together, in bytes a second. A relay passes on about 50 KB/s: the rest is for the one that is
/// looked at. What is not read is not in the line either, so no key stands behind it. This holds
/// an older Tether over there too.
const UNSEEN_RATE: f64 = 20.0 * 1024.0;
/// Over a relay so much of what the page has is not acknowledged. The other side sends no more
/// than `HIGH_WATER` ahead, so what a program that floods its terminal has ahead of the next key
/// is only the rest. An older Tether over there obeys too.
const HELD_BACK: u64 = HIGH_WATER - 16 * 1024;
/// At a quit each machine gets this long to be reached and to end what runs there.
const QUIT_WAIT: Duration = Duration::from_secs(3);
const REMOVED: &str = "The pairing with this machine has ended, so this tab no longer shows it. The program runs on there.";
/// The end of a program that ended while there was no line to it: nobody here saw how. The page knows it as `UNSEEN`.
const UNSEEN: i32 = i32::MIN;

fn lock<T: ?Sized>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The first message on a terminal's stream.
#[derive(Clone, Serialize, Deserialize)]
pub enum Start {
    Open {
        spec: PtySpec,
        note: String,
        /// Whoever shows it understands packed messages. An older Tether says nothing.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        packs: bool,
    },
    Attach {
        id: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        packs: bool,
    },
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
    let (Start::Open { packs, .. } | Start::Attach { packs, .. }) = start;
    // Called on the terminal's own thread, which waits when the line is slow.
    let on_event: OnEvent = Box::new(move |e| {
        let m = from_event(e);
        drop(events.blocking_send(if packs { wire::pack(m) } else { m }));
    });
    let opened = tokio::task::spawn_blocking({
        let mgr = mgr.clone();
        move || match start {
            // Always a program on this machine: nobody is passed on to a third one.
            Start::Open { spec, note, .. } => {
                // What another machine says of who speaks can only make the guard stricter.
                let by = spec.by.map(|by| by.min(crate::guard::By::Nobody));
                mgr.open_page(PtySpec { machine: "local".into(), by, ..spec }, note, on_event).inspect(|(id, _)| mgr.is_of_another(id))
            }
            Start::Attach { id, .. } => mgr.attach_page(&id, on_event).map(|page| (id, page)),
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
                    mgr.typed_afar(&id, &bytes);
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
                Some(b'L') => mgr.narrow(&id, m.get(1) == Some(&1)),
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
    /// What the person typed, and when.
    Typed(Instant, Vec<u8>),
    /// The page has so many more bytes.
    Ack(u64),
    Resize(u16, u16),
    /// The person has it before them, or not any more.
    Look(bool),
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

impl Far {
    fn saved(&self) -> SavedFar {
        SavedFar { peer: self.peer, remote: self.remote.clone(), note: self.note.clone() }
    }
}

fn line_of(text: &str) -> PtyEvent {
    PtyEvent::Data { data: STANDARD.encode(format!("\r\n\x1b[0;2m{text}\x1b[0m\r\n")) }
}

/// The last a page hears of a terminal on a machine that is no longer paired.
fn let_down(page: &Mutex<Option<OnEvent>>) {
    if let Some(f) = lock(page).take() {
        f(line_of(REMOVED));
        // 0: nothing broke, so the page does not try to bring it back.
        f(PtyEvent::Exit { code: Some(0) });
    }
}

/// What came from a terminal's page while there was no line.
enum Meanwhile {
    /// Nobody can ask any more.
    Over,
    End(End),
    /// At once, for a person who waits.
    Now,
    Wait,
}

fn meanwhile(ask: Option<Ask>, size: &mut Option<(u16, u16)>, looks: &mut bool) -> Meanwhile {
    match ask {
        None => Meanwhile::Over,
        Some(Ask::Kill) => Meanwhile::End(End::Killed),
        Some(Ask::Leave) => Meanwhile::End(End::Left),
        Some(Ask::Attach) => Meanwhile::End(End::Again),
        Some(Ask::Resize(c, r)) => {
            *size = Some((c, r));
            Meanwhile::Wait
        }
        Some(Ask::Look(on)) => {
            *looks = on;
            if on { Meanwhile::Now } else { Meanwhile::Wait }
        }
        Some(Ask::Send(_) | Ask::Typed(..) | Ask::Ack(_)) => Meanwhile::Wait,
    }
}

/// When the next piece of the terminals that nobody looks at may be read, for each machine.
#[derive(Default)]
struct Pace(Mutex<BTreeMap<EndpointId, tokio::time::Instant>>);

impl Pace {
    /// Those who ask one after the other get their turns one after the other.
    fn turn(&self, peer: EndpointId, bytes: usize, now: tokio::time::Instant) -> tokio::time::Instant {
        let mut all = lock(&self.0);
        let next = all.entry(peer).or_insert(now);
        let turn = (*next).max(now);
        *next = turn + Duration::from_secs_f64(bytes as f64 / UNSEEN_RATE);
        turn
    }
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
    pace: Arc<Pace>,
    /// After a lost line, those that nobody looks at come back one after the other.
    back: Arc<Mutex<BTreeMap<EndpointId, Arc<Semaphore>>>>,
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
        let far = FarTerms { net, rt, table: Arc::default(), file, kept: Arc::default(), pace: Arc::default(), back: Arc::default() };
        let saved: Vec<SavedFar> = std::fs::read(&far.file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        for s in saved {
            far.insert(s.peer, s.remote, s.note, None, None);
        }
        far
    }

    fn save(&self, table: &Table) {
        self.write_down(&table.all.values().map(Far::saved).collect::<Vec<_>>());
    }

    fn write_down(&self, all: &[SavedFar]) {
        let saved = serde_json::to_vec(all).map_err(|e| e.to_string());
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
        let start = Start::Open { spec, note: note.clone(), packs: true };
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
        self.ask(id, Ask::Typed(Instant::now(), [b"W", data].concat()))
    }

    pub fn resize(&self, id: &str, cols: u16, rows: u16) -> Result<(), String> {
        self.ask(id, Ask::Resize(cols, rows))
    }

    pub fn ack(&self, id: &str, bytes: u64) {
        let _ = self.ask(id, Ask::Ack(bytes));
    }

    pub fn seen(&self, id: &str) {
        let _ = self.ask(id, Ask::Send(b"V".to_vec()));
    }

    /// Whether the person looks at it now. After a lost connection those they do not look at come
    /// back one after the other: all they have shown is sent again.
    pub fn look(&self, id: &str, on: bool) {
        let _ = self.ask(id, Ask::Look(on));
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
        let gone: Vec<Far> = {
            let mut table = lock(&self.table);
            let gone = table.all.extract_if(.., |_, f| f.peer == peer).map(|(_, f)| f).collect();
            self.save(&table);
            gone
        };
        gone.iter().for_each(|f| let_down(&f.page));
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
    /// after this process is gone. What could not be reached stays noted for the next Tether.
    pub fn kill_all(&self) {
        let all = std::mem::take(&mut lock(&self.table).all);
        // After `keep` there is nothing here to end, and the note belongs to the next Tether.
        if all.is_empty() {
            return;
        }
        let calls: Vec<_> = all
            .into_values()
            .map(|f| {
                let (net, far) = (Arc::clone(&self.net), f.saved());
                self.rt.spawn(async move {
                    let call = net.call(far.peer, "pty_kill", json!({ "id": far.remote }), QUIT_WAIT);
                    let ended = matches!(tokio::time::timeout(QUIT_WAIT, call).await, Ok(Ok(_)));
                    (!ended).then_some(far)
                })
            })
            .collect();
        let left: Vec<SavedFar> = self.rt.block_on(async {
            let mut left = Vec::new();
            for c in calls {
                left.extend(c.await.ok().flatten());
            }
            left
        });
        self.write_down(&left);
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
        let note = |text: &str| tell(line_of(text));
        let paired = || self.net.store().get(&peer).is_some();
        let mut size = None;
        // Without a line there is no page yet either: after a restart one has to ask first.
        let mut wanted = line.is_some();
        // Until the page says otherwise.
        let mut looks = true;
        // Its turn to come back, until everything it had shown is here.
        let mut back: Option<OwnedSemaphorePermit> = None;
        let mut pause = RETRY_FIRST;
        // The person has been told why nothing moves.
        let mut told = false;
        let mut lost: Option<tokio::time::Instant> = None;
        // Typed blindly before this moment, so not sent: it could answer another question.
        let mut blind: Option<Instant> = None;
        loop {
            let end = match line.take() {
                Some((tx, rx)) => {
                    pause = RETRY_FIRST;
                    told = false;
                    self.show(peer, tx, rx, &mut asked, &mut size, &mut looks, &mut back, blind, &tell).await
                }
                None if !wanted => match asked.recv().await {
                    Some(Ask::Attach) => End::Again,
                    Some(Ask::Kill) => End::Killed,
                    Some(Ask::Resize(c, r)) => {
                        size = Some((c, r));
                        continue;
                    }
                    Some(Ask::Look(on)) => {
                        looks = on;
                        continue;
                    }
                    Some(_) => continue,
                    None => return,
                },
                None if !looks && lost.is_some() && back.is_none() => {
                    let turns = Arc::clone(lock(&self.back).entry(peer).or_insert_with(|| Arc::new(Semaphore::new(1))));
                    let turn = turns.acquire_owned();
                    tokio::pin!(turn);
                    let end = loop {
                        tokio::select! {
                            got = &mut turn => {
                                back = got.ok();
                                break None;
                            }
                            ask = asked.recv() => match meanwhile(ask, &mut size, &mut looks) {
                                Meanwhile::Over => return,
                                Meanwhile::End(e) => break Some(e),
                                Meanwhile::Now => break None,
                                Meanwhile::Wait => {}
                            }
                        }
                    };
                    match end {
                        Some(e) => e,
                        None => continue,
                    }
                }
                None => {
                    let start = Start::Attach { id: remote.clone(), packs: true };
                    match self.net.terminal(peer, &start, CALL_WAIT).await {
                        Ok((_, tx, rx)) => {
                            blind = lost.map(|_| Instant::now());
                            line = Some((tx, rx));
                            continue;
                        }
                        Err(_) if !paired() => End::Lost,
                        // It ended, or the Tether over there was closed.
                        Err(e) if e.contains(GONE) && lost.is_none_or(|t| t.elapsed() > SETTLE) => {
                            note("the program is no longer running on the other machine");
                            End::Exited(Some(UNSEEN))
                        }
                        Err(e) => {
                            if !std::mem::replace(&mut told, true) {
                                note(&format!("{e} This tab keeps trying; the program over there runs on."));
                            }
                            let until = tokio::time::Instant::now() + pause;
                            pause = (pause * 2).min(RETRY_LAST);
                            let mut end = None;
                            while let Ok(ask) = tokio::time::timeout_at(until, asked.recv()).await {
                                match meanwhile(ask, &mut size, &mut looks) {
                                    Meanwhile::Over => return,
                                    Meanwhile::End(e) => end = Some(e),
                                    Meanwhile::Now => {}
                                    Meanwhile::Wait => continue,
                                }
                                break;
                            }
                            match end {
                                Some(e) => e,
                                None => continue,
                            }
                        }
                    }
                }
            };
            back = None;
            match end {
                End::Again => wanted = true,
                End::Left => wanted = false,
                End::Lost if !paired() => {
                    self.forget(n);
                    return let_down(&page);
                }
                End::Lost => {
                    told = true;
                    lost = Some(tokio::time::Instant::now());
                    wanted = true;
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
    #[allow(clippy::too_many_arguments)]
    async fn show(
        &self,
        peer: EndpointId,
        mut tx: SendStream,
        mut rx: RecvStream,
        asked: &mut UnboundedReceiver<Ask>,
        size: &mut Option<(u16, u16)>,
        looks: &mut bool,
        back: &mut Option<OwnedSemaphorePermit>,
        blind: Option<Instant>,
        tell: &impl Fn(PtyEvent),
    ) -> End {
        // Off the line at once, also when the page is slow: what is not read counts as on its way,
        // and would hold up everything else from that machine. The other side sends no more than
        // `pty::HIGH_WATER` before the page has said that it has it.
        let (got, mut events) = mpsc::unbounded_channel::<PtyEvent>();
        // A read that is given up half-way loses its place, so it gets a task of its own.
        let (seen, sees) = tokio::sync::watch::channel(*looks);
        let (net, turns) = (Arc::clone(&self.net), Arc::clone(&self.pace));
        let reader = tokio::spawn(async move {
            let pace = |bytes: usize| {
                let free = *sees.borrow() || !net.is_narrow(&peer);
                let turn = (!free).then(|| turns.turn(peer, bytes, tokio::time::Instant::now()));
                let mut sees = sees.clone();
                async move {
                    let Some(turn) = turn else { return };
                    // Somebody looks: no more waiting.
                    let _ = tokio::time::timeout_at(turn, async { sees.wait_for(|on| *on).await.is_ok() }).await;
                }
            };
            while let Ok(m) = wire::recv_paced(&mut rx, wire::MAX_FRAME, &pace).await {
                let Some(e) = wire::unpack(m).ok().and_then(|m| to_event(&m)) else { continue };
                if got.send(e).is_err() {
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
        // Taken from the page and not yet acknowledged over there.
        let mut held = 0;
        let mut narrow = false;
        let end = loop {
            if narrow != self.net.is_narrow(&peer) && !deaf {
                narrow = !narrow;
                // An older one takes no notice.
                deaf = wire::send_bytes(&mut tx, &[b'L', u8::from(narrow)]).await.is_err();
            }
            tokio::select! {
                e = events.recv() => match e {
                    Some(PtyEvent::Exit { code }) => break End::Exited(code),
                    // Not taken back by itself: two devices would pull it to and fro.
                    Some(PtyEvent::Taken) => {
                        tell(PtyEvent::Taken);
                        break End::Left;
                    }
                    Some(e) => {
                        tell(e);
                        // What it had shown comes first, as one piece.
                        *back = None;
                    }
                    None => break End::Lost,
                },
                ask = asked.recv() => {
                    let m = match ask {
                        None | Some(Ask::Leave) => break End::Left,
                        Some(Ask::Attach) => break End::Again,
                        Some(Ask::Kill) => break End::Killed,
                        Some(Ask::Typed(at, _)) if blind.is_some_and(|b| at < b) => continue,
                        Some(Ask::Look(on)) => {
                            *looks = on;
                            seen.send_replace(on);
                            if on {
                                *back = None;
                            }
                            continue;
                        }
                        Some(Ask::Ack(n)) => {
                            held += n;
                            let keep = if narrow { held.min(HELD_BACK) } else { 0 };
                            let has = std::mem::replace(&mut held, keep) - keep;
                            if has == 0 {
                                continue;
                            }
                            [b"A".as_slice(), &has.to_be_bytes()].concat()
                        }
                        Some(Ask::Send(m) | Ask::Typed(_, m)) => m,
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

#[cfg(all(test, unix))]
mod tests {
    use std::path::Path;
    use std::sync::atomic::AtomicU32;

    use iroh::address_lookup::memory::MemoryLookup;
    use serde_json::Value;

    use super::super::net::{Me, Reach, Service};
    use super::super::slow::Slow;
    use super::super::store::{identity, Peer, Store};
    use super::*;
    use crate::machines::tests::temp_dir;

    #[derive(Default)]
    struct Runs {
        ptys: PtyManager,
        /// Answers the next request for a terminal only after so many milliseconds.
        slow: AtomicU32,
    }

    impl Service for Runs {
        fn call(&self, _: &EndpointId, method: &str, params: Value) -> Result<Value, String> {
            assert_eq!(method, "pty_kill");
            self.ptys.kill(params["id"].as_str().unwrap()).map(|()| Value::Null)
        }
        fn terminals(&self) -> Option<PtyManager> {
            std::thread::sleep(Duration::from_millis(self.slow.swap(0, Ordering::SeqCst).into()));
            Some(self.ptys.clone())
        }
    }

    /// What a page has got.
    #[derive(Default)]
    struct Page {
        text: String,
        replays: u32,
        exit: Option<Option<i32>>,
    }

    /// This machine, and one that it controls.
    struct Two {
        rt: tokio::runtime::Runtime,
        here: Arc<Net>,
        there: Arc<Net>,
        runs: Arc<Runs>,
        far: FarTerms,
        file: PathBuf,
    }

    impl Two {
        fn new() -> Two {
            let lookup = MemoryLookup::new();
            Two::over(Reach::Loopback(lookup.clone()), Reach::Loopback(lookup))
        }

        fn over(near: Reach, beyond: Reach) -> Two {
            let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(4).enable_all().build().unwrap();
            let (a, b) = (temp_dir("far-a"), temp_dir("far-b"));
            let start = |dir: &Path, reach: Reach, service: Arc<Runs>| {
                let store = Arc::new(Store::open(dir).unwrap());
                rt.block_on(Net::start(identity(dir).unwrap(), reach, Me { name: "m".into(), server: false }, store, service)).unwrap()
            };
            let runs = Arc::new(Runs::default());
            let (here, there) = (start(&a, near, Arc::default()), start(&b, beyond, Arc::clone(&runs)));
            here.store().put(Peer { id: there.id(), name: "there".into(), server: true, controls_me: false, i_control: true }).unwrap();
            there.store().put(Peer { id: here.id(), name: "here".into(), server: false, controls_me: true, i_control: false }).unwrap();
            let file = a.join("far-terminals.json");
            let far = FarTerms::new(Arc::clone(&here), rt.handle().clone(), file.clone());
            Two { rt, here, there, runs, far, file }
        }

        /// A program there that says again what it is told.
        fn open(&self) -> (String, Arc<Mutex<Page>>) {
            echoes(&self.far, self.there.id())
        }
    }

    fn echoes(far: &FarTerms, peer: EndpointId) -> (String, Arc<Mutex<Page>>) {
        let page = Arc::new(Mutex::new(Page::default()));
        let p = Arc::clone(&page);
        let spec = serde_json::from_value(json!({ "machine": "peer:x", "kind": "shell", "cwd": "/", "cols": 200, "rows": 20 })).unwrap();
        let on_event = Box::new(move |e| {
            let mut p = lock(&p);
            match e {
                PtyEvent::Data { data } => p.text += &String::from_utf8_lossy(&STANDARD.decode(data).unwrap()),
                PtyEvent::Replay { .. } => p.replays += 1,
                PtyEvent::Exit { code } => p.exit = Some(code),
                _ => {}
            }
        });
        let id = far.open(peer, spec, "a note".into(), on_event).unwrap();
        far.write(&id, b"stty -echo; printf 'rea''dy'; exec cat\r").unwrap();
        until(|| lock(&page).text.contains("ready"));
        (id, page)
    }

    #[track_caller]
    fn until(mut what: impl FnMut() -> bool) {
        for _ in 0..1500 {
            if what() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("it did not come");
    }

    #[test]
    fn keys_typed_while_the_line_is_down_are_never_sent() {
        let t = Two::new();
        let (id, page) = t.open();
        t.runs.slow.store(1500, Ordering::SeqCst);
        t.here.hang_up();
        until(|| lock(&page).text.contains("connection lost"));
        // It is being connected again already.
        std::thread::sleep(Duration::from_millis(300));
        t.far.write(&id, b"blindly\n").unwrap();
        until(|| lock(&page).replays == 1);
        t.far.write(&id, b"seen\n").unwrap();
        until(|| lock(&page).text.contains("seen"));
        assert!(!lock(&page).text.contains("blindly"), "{}", lock(&page).text);
        // To the guard on that machine an Enter from here is nobody's, and one that is typed there is the person's.
        let (guard, tab) = (t.runs.ptys.guard(), t.runs.ptys.list_here()[0].id.clone());
        guard.give(vec![crate::guard::Right { folders: vec!["/".into()], ..Default::default() }]);
        let guarded = |id: &str| {
            guard.answer(Some(&tab), &json!({ "prompt": "again", "id": id, "cwd": "/", "mode": "auto" }), Default::default());
            guard.answer(Some(&tab), &json!({ "id": id, "cwd": "/", "seen": {}, "last": true }), Default::default())["guarded"] == true
        };
        t.far.write(&id, b"again\r").unwrap();
        until(|| lock(&page).text.contains("again"));
        assert!(guarded("a"));
        t.runs.ptys.typed(&tab, b"again\r");
        assert!(!guarded("b"));
        t.runs.ptys.kill_all();
    }

    #[test]
    fn tabs_nobody_looks_at_come_back_by_themselves_and_leave_the_line_to_the_other() {
        use std::io::Write;
        for far_old in [true, false] {
            let (near, beyond) = Slow::two(false, far_old);
            let t = Two::over(Reach::Slow(near), Reach::Slow(beyond));
            let ((id, page), hidden) = (t.open(), [t.open(), t.open()]);
            for (h, had) in &hidden {
                t.far.write(h, format!("{}all\n", noise()).as_bytes()).unwrap();
                until(|| lock(had).text.contains("all\r\n"));
                t.far.look(h, false);
            }
            let key = |n: usize| {
                let since = Instant::now();
                t.far.write(&id, format!("key {n}.\n").as_bytes()).unwrap();
                until(|| lock(&page).text.contains(&format!("key {n}.")));
                since.elapsed().as_millis()
            };
            key(0);
            let alone = key(1);
            std::thread::sleep(Duration::from_millis(200));
            t.here.hang_up();
            until(|| lock(&page).replays == 1);
            let back = || hidden.iter().filter(|(_, p)| lock(p).replays == 1).count();
            let mut each = Vec::new();
            until(|| {
                each.push(key(2 + each.len()));
                back() == 2
            });
            let _ = writeln!(std::io::stderr(), "a key while two hidden tabs come back, the far side old {far_old}: {alone} ms alone, {each:?}");
            // The first may stand behind its own tab coming back.
            assert!(each[1..].iter().all(|ms| *ms < alone + 400), "{alone} {each:?}");
            // Its end is heard, though nobody looked.
            for (h, p) in &hidden {
                t.far.write(h, b"\x04").unwrap();
                until(|| lock(p).exit == Some(Some(0)));
            }
            t.runs.ptys.kill_all();
        }
    }

    #[test]
    fn a_look_does_not_wait_for_the_turn_of_a_tab() {
        let t = Two::new();
        let (hidden, away) = t.open();
        t.far.look(&hidden, false);
        std::thread::sleep(Duration::from_millis(200));
        // Another one is at it, and takes long.
        let turns = Arc::new(Semaphore::new(0));
        lock(&t.far.back).insert(t.there.id(), Arc::clone(&turns));
        t.here.hang_up();
        until(|| lock(&away).text.contains("connection lost"));
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(lock(&away).replays, 0, "it is not its turn");
        t.far.look(&hidden, true);
        until(|| lock(&away).replays == 1);
        t.far.write(&hidden, b"still there\n").unwrap();
        until(|| lock(&away).text.contains("still there"));
        t.runs.ptys.kill_all();
    }

    /// Keys in a terminal whose program writes as fast as it can.
    fn in_a_flood(old: bool, far_old: bool, keys: usize) -> Vec<u128> {
        let (near, beyond) = Slow::two(old, far_old);
        let t = Two::over(Reach::Slow(near), Reach::Slow(beyond));
        let text = Arc::new(Mutex::new(String::new()));
        let id = Arc::new(std::sync::OnceLock::<String>::new());
        let spec = serde_json::from_value(json!({ "machine": "peer:x", "kind": "shell", "cwd": "/", "cols": 200, "rows": 20 })).unwrap();
        let page = {
            let (text, id, far) = (Arc::clone(&text), Arc::clone(&id), t.far.clone());
            // As the window does: it says what it has.
            Box::new(move |e| if let PtyEvent::Data { data } = e {
                let bytes = STANDARD.decode(data).unwrap();
                *lock(&text) += &String::from_utf8_lossy(&bytes);
                if let Some(id) = id.get() {
                    far.ack(id, bytes.len() as u64);
                }
            })
        };
        id.set(t.far.open(t.there.id(), spec, String::new(), page).unwrap()).unwrap();
        let id = id.get().unwrap();
        t.far.write(id, b"stty -echo; od -An -v -tx1 /dev/urandom & exec cat\r").unwrap();
        std::thread::sleep(Duration::from_secs(5));
        let each = (0..keys)
            .map(|n| {
                let since = Instant::now();
                t.far.write(id, format!("key {n}.\n").as_bytes()).unwrap();
                while !lock(&text).contains(&format!("key {n}.")) {
                    assert!(since.elapsed() < Duration::from_secs(90), "the key did not come back");
                    std::thread::sleep(Duration::from_millis(5));
                }
                since.elapsed().as_millis()
            })
            .collect();
        t.runs.ptys.kill_all();
        each
    }

    #[test]
    fn a_key_in_a_flood_waits_only_for_a_little_of_it() {
        use std::io::Write;
        let (before, only_here, both) = (in_a_flood(true, true, 1), in_a_flood(false, true, 3), in_a_flood(false, false, 8));
        let _ = writeln!(std::io::stderr(), "a key in a flooded terminal: both old {before:?}, this side new {only_here:?}, both new {both:?}");
        assert!(only_here.iter().max() < before.iter().max(), "{before:?} {only_here:?}");
        // One key meets more of the flood than another: between 0.8 and 2.0 s on GitHub, where the old one takes 5.5 to 6.0.
        let mut sorted = both.clone();
        sorted.sort_unstable();
        assert!(sorted[sorted.len() / 2] < 2000 && both.iter().all(|ms| *ms < before[0] / 2), "{before:?} {both:?}");
    }

    /// One key alone, and each of some beside five terminals that write as fast as they can.
    fn beside_five_that_are_busy(far_old: bool, looked_at: bool) -> (u128, Vec<u128>) {
        let (near, beyond) = Slow::two(false, far_old);
        let t = Two::over(Reach::Slow(near), Reach::Slow(beyond));
        let (id, page) = t.open();
        let key = |n: usize| {
            let since = Instant::now();
            t.far.write(&id, format!("key {n}.\n").as_bytes()).unwrap();
            until(|| lock(&page).text.contains(&format!("key {n}.")));
            since.elapsed().as_millis()
        };
        key(0);
        let alone = key(1);
        let spec: PtySpec = serde_json::from_value(json!({ "machine": "peer:x", "kind": "shell", "cwd": "/", "cols": 200, "rows": 20 })).unwrap();
        let came = Arc::new(AtomicU32::new(0));
        let busy: Vec<String> = (0..5)
            .map(|_| {
                let came = Arc::clone(&came);
                t.far.open(t.there.id(), spec.clone(), String::new(), Box::new(move |_| drop(came.fetch_add(1, Ordering::SeqCst)))).unwrap()
            })
            .collect();
        for b in &busy {
            t.far.look(b, looked_at);
            // Hardly any smaller when packed.
            t.far.write(b, b"exec od -An -v -tx1 /dev/urandom\r").unwrap();
        }
        std::thread::sleep(Duration::from_secs(4));
        let before = came.load(Ordering::SeqCst);
        let mut each: Vec<u128> = (2..12).map(key).collect();
        // A piece of a busy one may be longer than ten keys take.
        until(|| came.load(Ordering::SeqCst) > before);
        each.extend((12..22).map(key));
        t.runs.ptys.kill_all();
        (alone, each)
    }

    #[test]
    fn a_key_passes_five_busy_terminals_on_a_slow_line() {
        use std::io::Write;
        for far_old in [true, false] {
            for looked_at in [true, false] {
                let (alone, each) = beside_five_that_are_busy(far_old, looked_at);
                let _ = writeln!(std::io::stderr(), "a key beside five busy terminals, the far side old {far_old}, they are looked at {looked_at}: {alone} ms alone, {each:?}");
                assert!(looked_at || each.iter().all(|ms| *ms < alone + 400), "{alone} {each:?}");
            }
        }
    }

    #[test]
    fn a_page_that_takes_nothing_holds_up_no_other() {
        let t = Two::new();
        let (id, _) = t.open();
        // The page of this one stands still from its first word on.
        let (go, stop) = std::sync::mpsc::channel::<()>();
        let (stop, came) = (Mutex::new(stop), Arc::new(AtomicU32::new(0)));
        let spec = serde_json::from_value(json!({ "machine": "peer:x", "kind": "shell", "cwd": "/", "cols": 200, "rows": 20 })).unwrap();
        let n = Arc::clone(&came);
        let stuck = t.far.open(t.there.id(), spec, "stuck".into(), Box::new(move |_| {
            n.fetch_add(1, Ordering::SeqCst);
            let _ = lock(&stop).recv();
        })).unwrap();
        // It cannot take keys either, so the program is told there.
        until(|| came.load(Ordering::SeqCst) > 0);
        let there = t.runs.ptys.list_here().into_iter().find(|p| p.note == "stuck").unwrap().id;
        t.runs.ptys.write(&there, b"yes 'far more than may be on its way at once'\r").unwrap();
        // As much as it may send before the page has said that it has it.
        until(|| t.runs.ptys.unacked(&there).is_some_and(|n| n >= 512 * 1024));
        std::thread::sleep(Duration::from_millis(500));
        let since = Instant::now();
        let gone = t.rt.block_on(t.here.call(t.there.id(), "pty_kill", json!({ "id": "none" }), Duration::from_secs(5)));
        assert!(gone.is_ok(), "{gone:?}");
        assert!(since.elapsed() < Duration::from_secs(2), "{:?}", since.elapsed());
        let page = {
            let page = Arc::new(Mutex::new(String::new()));
            let p = Arc::clone(&page);
            t.far.attach(&id, Box::new(move |e| if let PtyEvent::Data { data } = e {
                *lock(&p) += &String::from_utf8_lossy(&STANDARD.decode(data).unwrap());
            })).unwrap();
            page
        };
        until(|| {
            t.far.write(&id, b"a key\n").unwrap();
            lock(&page).contains("a key")
        });
        drop(go);
        t.far.let_go(&stuck);
        t.runs.ptys.kill_all();
    }

    /// `TETHER_OLD` runs a released Tether on a network from which nothing but a relay is reached,
    /// with many sessions: `scripts/old-far-side.sh`.
    #[test]
    #[ignore = "needs a network and a released Tether"]
    fn a_released_one_on_the_other_side_of_a_real_relay() {
        use std::io::{BufRead, BufReader};
        const LONG: Duration = Duration::from_secs(90);
        let old = std::env::var("TETHER_OLD").unwrap();
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(4).enable_all().build().unwrap();
        let dir = temp_dir("far-real");
        let store = Arc::new(Store::open(&dir).unwrap());
        let me = Me { name: "here".into(), server: false };
        let net = rt.block_on(Net::start(identity(&dir).unwrap(), Reach::Internet, me, store, Arc::new(Runs::default()))).unwrap();
        rt.block_on(net.found(true));
        let mut pairing = std::process::Command::new(&old).arg("pair").stdout(std::process::Stdio::piped()).spawn().unwrap();
        let mut said = BufReader::new(pairing.stdout.take().unwrap()).lines();
        let code = said.find_map(|l| Some(l.unwrap().split_once("Pairing code:")?.1.trim().to_string())).expect("no code");
        let rest = std::thread::spawn(move || said.map_while(Result::ok).for_each(|l| println!("{l}")));
        let code = super::super::code::Code::parse(&code).unwrap();
        // It may take a moment until the relay knows where the code leads.
        let joining = (0..10).find_map(|_| rt.block_on(net.join(&code)).ok()).expect("not joined");
        let peer = rt.block_on(net.finish(joining, false)).unwrap().id;
        assert!(pairing.wait().unwrap().success());
        rest.join().unwrap();

        let ask = |method: &str| rt.block_on(net.call(peer, method, Value::Null, LONG));
        let about = (0..30).find_map(|_| ask("about").map_err(|_| std::thread::sleep(Duration::from_secs(1))).ok()).expect("it does not come online");
        println!("over there: {about}");
        let far = FarTerms::new(Arc::clone(&net), rt.handle().clone(), dir.join("far-terminals.json"));
        let (id, page) = echoes(&far, peer);
        assert!(net.is_narrow(&peer), "it is reached without a relay, so this shows nothing");
        let key = |n: usize| {
            let since = Instant::now();
            far.write(&id, format!("key {n}.\n").as_bytes()).unwrap();
            until(|| lock(&page).text.contains(&format!("key {n}.")));
            std::thread::sleep(Duration::from_millis(100));
            since.elapsed().as_millis() - 100
        };
        let alone: Vec<_> = (0..10).map(key).collect();
        let list = rt.spawn({
            let net = Arc::clone(&net);
            async move {
                let since = Instant::now();
                let list = net.call(peer, "list_sessions", Value::Null, LONG).await.unwrap();
                (since.elapsed(), list.to_string().len(), list.as_array().unwrap().len())
            }
        });
        let mut beside = Vec::new();
        while !list.is_finished() {
            beside.push(key(10 + beside.len()));
        }
        let list = rt.block_on(list).unwrap();
        // Five that are busy, and nobody looks at them.
        let lines = noise();
        let busy: Vec<_> = (0..5).map(|_| echoes(&far, peer)).collect();
        for (b, _) in &busy {
            far.look(b, false);
            far.write(b, lines.as_bytes()).unwrap();
        }
        let busy: Vec<_> = (1000..1015).map(key).collect();
        println!("a key over a real relay to a released one: alone {alone:?}; beside {} sessions ({} bytes, {:?}) {beside:?}; beside five busy ones {busy:?}", list.2, list.1, list.0);
        assert!(list.2 >= 700, "{}", list.2);
        let most = alone.iter().max().unwrap() + 1000;
        assert!(beside.iter().chain(&busy).all(|ms| *ms < most), "slower than {most}");
        far.kill_all();
    }

    /// Lines that hardly get smaller by packing.
    fn noise() -> String {
        (0..300).map(|n| format!("{:x}\n", (n as u128 + 7).pow(15))).collect()
    }

    #[test]
    fn old_and_new_understand_each_other_in_a_terminal() {
        // An old one asks without a word about packing, and takes no notice of one in what it is asked.
        #[derive(Serialize, Deserialize)]
        enum Before {
            Open { spec: Value, note: String },
            Attach { id: String },
        }
        let new = serde_json::to_value(Start::Attach { id: "7".into(), packs: true }).unwrap();
        assert!(matches!(serde_json::from_value(new).unwrap(), Before::Attach { id } if id == "7"));
        let old = serde_json::to_value(Before::Attach { id: "7".into() }).unwrap();
        assert!(matches!(serde_json::from_value(old).unwrap(), Start::Attach { packs: false, .. }));
        let much = PtyEvent::Replay { data: STANDARD.encode(b"a line of a screen\r\n".repeat(5000)), cols: 80, rows: 24 };
        let whole = from_event(much);
        let packed = wire::pack(whole.clone());
        assert!(packed.len() < whole.len() / 20 && to_event(&packed).is_none(), "an old one is never sent this");
        assert_eq!(wire::unpack(packed).unwrap(), whole);
    }

    #[test]
    fn a_quit_waits_only_a_moment_and_forgets_nothing_that_still_runs() {
        let t = Two::new();
        t.open();
        t.far.kill_all();
        assert_eq!((t.runs.ptys.live_count(), std::fs::read_to_string(&t.file).unwrap().as_str()), (0, "[]"));
        t.open();
        t.rt.block_on(t.there.stop());
        let since = Instant::now();
        t.far.kill_all();
        assert!(since.elapsed() < Duration::from_secs(5), "{:?}", since.elapsed());
        assert!(t.far.list().is_empty() && std::fs::read_to_string(&t.file).unwrap().contains("a note"));
        t.runs.ptys.kill_all();
    }

    #[test]
    fn the_tabs_of_a_machine_that_is_removed_are_told() {
        let t = Two::new();
        let over = |page: &Mutex<Page>| lock(page).exit == Some(Some(0)) && lock(page).text.contains(REMOVED);
        // First only here, then as either side ends it.
        let (_, page) = t.open();
        t.far.forget_peer(t.there.id());
        until(|| over(&page));
        let (_, page) = t.open();
        t.rt.block_on(t.there.unpair(t.here.id())).unwrap();
        until(|| over(&page));
        assert!(t.far.list().is_empty() && !lock(&page).text.contains("reconnects"));
        assert_eq!(t.runs.ptys.live_count(), 2, "the programs run on");
        t.runs.ptys.kill_all();
    }
}
