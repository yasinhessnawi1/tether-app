//! The connections between paired machines.
//!
//! A machine is its public key: whoever answers under it has proved to hold the private one,
//! and everything in between is encrypted end to end. What a caller may do is decided here,
//! on the machine it wants something from, for every single request.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use iroh::address_lookup::memory::MemoryLookup;
use iroh::address_lookup::N0_DNS_PKARR_RELAY_PROD;
use iroh::endpoint::{presets, Connection, ConnectionError, QuicTransportConfig, RecvStream, SendStream};
use iroh::{Endpoint, EndpointAddr, EndpointId, RelayMode, SecretKey, Watcher};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::code::{same, Code};
use super::names::{self, about_names, about_relays, Names, Said, Trouble};
use super::store::{Peer, Store};
use super::{term, wire};
use crate::pty::PtyManager;

const ALPN: &[u8] = b"tether/1";
const ALPN_BYE: &[u8] = b"tether/bye/1";
const ALPN_PAIR: &[u8] = b"tether-pair/1";

const CONNECT_WAIT: Duration = Duration::from_secs(if cfg!(test) { 6 } else { 15 });
/// The longest a dead connection goes unnoticed.
const IDLE: Duration = Duration::from_secs(20);
const KEEP_ALIVE: Duration = Duration::from_secs(5);
/// How long the servers that let machines find each other get to answer.
pub const SERVERS_WAIT: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 15 });
pub const CUT_OFF: &str = "This machine cannot reach the servers through which machines find each other (iroh.link). \
                           It may be offline, or its network may block them. To see which, check the connections: \
                           in the menu Devices of Tether's window, or in a terminal with tether check";
/// How long the other side gets for each step of a pairing that waits for no person.
const STEP_WAIT: Duration = Duration::from_secs(20);
/// Callers without the code, after which it is withdrawn.
const MAX_WRONG: usize = 5;
const MAX_REQUEST: usize = 32 * 1024 * 1024;
const MAX_HELLO: usize = 4 * 1024;
const MAX_NAME: usize = 64;
/// Close code for a caller that is not, or no longer, allowed in.
const NOT_PAIRED: u32 = 1;
/// Close code for a goodbye that was heard.
const BYE: u32 = 0;
const SWEEP: Duration = Duration::from_secs(2);
/// How often the name service is asked for a record that must be there soon, and the pause between.
const LISTED_TRIES: u32 = 10;
const LISTED_PAUSE: Duration = Duration::from_millis(500);
/// In what `Net::call` says when it could not even ask.
pub const UNREACHED: &str = "is not reachable";
/// Said by `Net::call` where the other side let the caller in no further.
pub const REFUSED: &str = "The other machine refused: it is not paired with this one, or allows no control.";
/// Said to one whose rights were taken while it asked.
pub const NOT_ANY_MORE: &str = "This machine is no longer paired.";
pub const NO_CONTROL: &str = "This machine may not control the other one. Pair the two again to change that.";

/// How machines find each other.
#[derive(Clone)]
pub enum Reach {
    /// Anywhere: directly where possible, else through a relay that cannot read along.
    Internet,
    /// Only endpoints in this process that share the lookup. For tests.
    Loopback(MemoryLookup),
    /// A network that blocks the servers.
    #[cfg(test)]
    Blocked,
}

impl Reach {
    async fn bind(&self, key: SecretKey, alpns: &[&[u8]]) -> Result<Endpoint, String> {
        let transport = QuicTransportConfig::builder()
            .max_idle_timeout(Some(IDLE.try_into().map_err(|_| "bad idle time")?))
            .keep_alive_interval(KEEP_ALIVE)
            .build();
        let builder = match self {
            Reach::Internet => Endpoint::builder(presets::N0),
            Reach::Loopback(lookup) => {
                Endpoint::builder(presets::Minimal).relay_mode(RelayMode::Disabled).address_lookup(lookup.clone())
            }
            #[cfg(test)]
            Reach::Blocked => Endpoint::builder(presets::Minimal)
                .relay_mode(RelayMode::custom(["https://127.0.0.1:1".parse().map_err(|_| "bad address")?])),
        };
        let endpoint = builder
            .secret_key(key)
            .alpns(alpns.iter().map(|a| a.to_vec()).collect())
            .transport_config(transport)
            .bind()
            .await
            .map_err(|e| format!("no network connection could be opened: {e}"))?;
        if let Reach::Loopback(lookup) = self {
            let mut addr = EndpointAddr::new(endpoint.id());
            for s in endpoint.bound_sockets().iter().filter(|s| s.is_ipv4()) {
                addr = addr.with_ip_addr(([127, 0, 0, 1], s.port()).into());
            }
            lookup.add_endpoint_info(addr);
        }
        Ok(endpoint)
    }

    /// The name service, where there is one.
    pub(super) fn names(&self, endpoint: &Endpoint) -> Option<Names> {
        match self {
            Reach::Internet => Names::at(N0_DNS_PKARR_RELAY_PROD, endpoint),
            Reach::Loopback(_) => None,
            #[cfg(test)]
            Reach::Blocked => Names::at("http://127.0.0.1:1/pkarr", endpoint),
        }
    }

    /// An endpoint nobody knows, as one that shows a code.
    pub(super) async fn stranger(&self) -> Result<Endpoint, String> {
        self.bind(SecretKey::generate(), &[]).await
    }

    /// Whether anything outside this network is reached.
    pub(super) async fn internet(&self) -> bool {
        match self {
            Reach::Internet => names::internet().await,
            Reach::Loopback(_) => true,
            #[cfg(test)]
            Reach::Blocked => true,
        }
    }

    /// Resolves once other machines can find `endpoint`, or with `false` once they cannot. For
    /// that it needs a relay, and its record with the name service, without which nobody learns
    /// which relay it is.
    async fn found(&self, endpoint: &Endpoint, want: bool) {
        if let Reach::Loopback(_) = self {
            return if want { () } else { std::future::pending().await };
        }
        let mut pause = Duration::from_secs(1);
        loop {
            relayed(endpoint, want).await;
            if !want {
                return;
            }
            let Some(names) = self.names(endpoint) else { return std::future::pending().await };
            if listed(&names, endpoint.id()).await {
                return;
            }
            tokio::time::sleep(pause).await;
            pause = (pause * 2).min(Duration::from_secs(60));
        }
    }

    /// What keeps other machines from finding `endpoint` now; empty when nothing does.
    pub(super) async fn wrong(&self, endpoint: &Endpoint) -> Vec<Said> {
        let names = match self.names(endpoint) {
            Some(names) => names.try_out().await.err(),
            None => return Vec::new(),
        };
        let relay = relay_trouble(endpoint, names);
        // One of them may be reached through a proxy; without both, is it the network at all?
        if (names, relay) == (Some(Trouble::Silent), Some(Trouble::Silent)) && !self.internet().await {
            return vec![names::NO_INTERNET];
        }
        names.map(about_names).into_iter().chain(relay.map(about_relays)).collect()
    }

    /// The step "getting online" failed: the sentence for the person.
    async fn cut_off(&self, endpoint: &Endpoint) -> String {
        let why = match self.wrong(endpoint).await {
            all if all.is_empty() => "The servers through which machines find each other answer too slowly. Try again.".into(),
            all => names::join(&all),
        };
        format!("Getting online failed. {why}")
    }
}

/// Resolves once `endpoint` is connected to a relay, or with `false` once it is to none.
pub(super) async fn relayed(endpoint: &Endpoint, want: bool) {
    let mut relays = endpoint.home_relay_status();
    let mut now = relays.get();
    while now.iter().any(|r| r.is_connected()) != want {
        now = match relays.updated().await {
            Ok(now) => now,
            // The endpoint is closed.
            Err(_) => return std::future::pending().await,
        };
    }
}

/// None: it is connected to a relay. `names`: what is wrong with the name service. Where that
/// is a certificate or a filter, the relays suffer the same, and may not even be tried.
pub(super) fn relay_trouble(endpoint: &Endpoint, names: Option<Trouble>) -> Option<Trouble> {
    let now = endpoint.home_relay_status().get();
    if now.iter().any(|r| r.is_connected()) {
        return None;
    }
    let said = now.iter().find_map(|r| r.last_error()).map_or(Trouble::Silent, |e| names::trouble(&format!("{e:#}")));
    Some(match (said, names) {
        (Trouble::Silent, Some(t @ (Trouble::Opened | Trouble::Clock | Trouble::Blocked))) => t,
        _ => said,
    })
}

/// Whether the name service tells others about `id`: its record is there, or the service works
/// and is only slow to show it.
async fn listed(names: &Names, id: EndpointId) -> bool {
    for _ in 0..LISTED_TRIES {
        match names.look(id).await {
            Ok(Some(l)) if l.fresh() => return true,
            Ok(_) => tokio::time::sleep(LISTED_PAUSE).await,
            Err(_) => return false,
        }
    }
    names.try_out().await.is_ok()
}

/// What this machine does for a paired one. Called on a thread that may block.
pub trait Service: Send + Sync + 'static {
    /// `from`: the machine that asks. The connection has proved that it is that one.
    fn call(&self, from: &EndpointId, method: &str, params: Value) -> Result<Value, String>;

    /// Where terminals for paired machines run; None offers none.
    fn terminals(&self) -> Option<PtyManager> {
        None
    }
}

#[derive(Serialize, Deserialize)]
struct Request {
    method: String,
    params: Value,
}

/// The one method that keeps its stream: see `term`.
const TERMINAL: &str = "terminal";

#[derive(Serialize, Deserialize)]
enum Reply {
    Ok(Value),
    Err(String),
}

/// How this machine introduces itself.
#[derive(Clone)]
pub struct Me {
    pub name: String,
    pub server: bool,
}

#[derive(Serialize, Deserialize)]
struct Knock {
    proof: [u8; 32],
    name: String,
    server: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Hello {
    pub id: EndpointId,
    pub name: String,
    pub server: bool,
}

#[derive(Serialize, Deserialize)]
struct Agreed {
    both_ways: bool,
}

pub struct Net {
    endpoint: Endpoint,
    reach: Reach,
    me: Me,
    store: Arc<Store>,
    service: Arc<dyn Service>,
    /// Connections this machine opened, one per peer.
    out: Mutex<HashMap<EndpointId, Connection>>,
    /// Connections peers opened, to be cut when one is removed.
    inbound: Mutex<Vec<Connection>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A name from another machine is shown in lists and dialogs: one short line, nothing else.
fn clean_name(name: &str) -> String {
    let name: String = name.chars().filter(|c| !c.is_control()).take(MAX_NAME).collect();
    let name = name.trim();
    if name.is_empty() { "Unnamed machine".into() } else { name.into() }
}

async fn within<T>(wait: Duration, what: &str, f: impl std::future::Future<Output = Result<T, String>>) -> Result<T, String> {
    tokio::time::timeout(wait, f).await.unwrap_or_else(|_| Err(what.into()))
}

/// Cuts off machines whose pairing another process ended; `Net::remove` does it at once.
async fn sweep(net: Weak<Net>) {
    loop {
        tokio::time::sleep(SWEEP).await;
        let Some(net) = net.upgrade() else { return };
        for c in lock(&net.inbound).iter().filter(|c| !net.store.may_control_me(&c.remote_id())) {
            c.close(NOT_PAIRED.into(), b"not paired");
        }
    }
}

impl Net {
    /// Goes online under this machine's key and answers paired machines from then on.
    pub async fn start(key: SecretKey, reach: Reach, me: Me, store: Arc<Store>, service: Arc<dyn Service>) -> Result<Arc<Net>, String> {
        let endpoint = reach.bind(key, &[ALPN, ALPN_BYE]).await?;
        let net = Arc::new(Net {
            endpoint,
            reach,
            me,
            store,
            service,
            out: Mutex::default(),
            inbound: Mutex::default(),
        });
        tokio::spawn(Arc::clone(&net).accept());
        tokio::spawn(sweep(Arc::downgrade(&net)));
        Ok(net)
    }

    pub fn id(&self) -> EndpointId {
        self.endpoint.id()
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    /// Resolves once other machines can find this one, or with `false` once they cannot.
    pub async fn found(&self, want: bool) {
        self.reach.found(&self.endpoint, want).await
    }

    pub(super) fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    /// Whether a machine can be reached, paired or not. Nothing is asked of it.
    pub async fn knock(&self, id: EndpointId) -> bool {
        match tokio::time::timeout(CONNECT_WAIT, self.endpoint.connect(id, ALPN)).await {
            Ok(Ok(conn)) => {
                conn.close(0u32.into(), b"only a look");
                true
            }
            _ => false,
        }
    }

    pub async fn stop(&self) {
        self.endpoint.close().await;
    }

    // ------------------------------------------------------------ answering

    async fn accept(self: Arc<Net>) {
        while let Some(incoming) = self.endpoint.accept().await {
            let net = Arc::clone(&self);
            tokio::spawn(async move {
                let Ok(conn) = incoming.await else { return };
                if conn.alpn() == ALPN_BYE {
                    return net.goodbye(&conn);
                }
                if !net.admit(&conn) {
                    return conn.close(NOT_PAIRED.into(), b"not paired");
                }
                while let Ok((tx, rx)) = conn.accept_bi().await {
                    tokio::spawn(Arc::clone(&net).answer(conn.remote_id(), tx, rx));
                }
                lock(&net.inbound).retain(|c| c.stable_id() != conn.stable_id());
            });
        }
    }

    /// A paired machine lets go of this one. It may, whoever controls whom: only its own
    /// pairing ends, and nothing it sends is read.
    fn goodbye(&self, conn: &Connection) {
        let id = conn.remote_id();
        if self.store.get(&id).is_some() {
            if let Err(e) = self.remove(id) {
                eprintln!("a pairing could not be ended: {e}");
                return conn.close(2u32.into(), b"failed");
            }
        }
        conn.close(BYE.into(), b"bye");
    }

    /// Checked and noted in one step, so that a removal at the same moment misses neither.
    fn admit(&self, conn: &Connection) -> bool {
        let mut inbound = lock(&self.inbound);
        let ok = self.store.may_control_me(&conn.remote_id());
        if ok {
            inbound.push(conn.clone());
        }
        ok
    }

    async fn answer(self: Arc<Net>, from: EndpointId, mut tx: SendStream, mut rx: RecvStream) {
        let reply = match wire::recv::<Request>(&mut rx, MAX_REQUEST).await {
            Err(e) => Reply::Err(e),
            Ok(_) if !self.store.may_control_me(&from) => Reply::Err(NOT_ANY_MORE.into()),
            Ok(r) if r.method == TERMINAL => match (self.service.terminals(), serde_json::from_value(r.params)) {
                (Some(mgr), Ok(start)) => return term::serve(mgr, start, tx, rx).await,
                // As `term::serve` words a refusal.
                _ => {
                    let _ = wire::send(&mut tx, &Err::<String, _>("This machine opens no terminals.")).await;
                    let _ = tx.finish();
                    return;
                }
            },
            Ok(r) => {
                let service = Arc::clone(&self.service);
                match tokio::task::spawn_blocking(move || service.call(&from, &r.method, r.params)).await {
                    Ok(Ok(v)) => Reply::Ok(v),
                    Ok(Err(e)) => Reply::Err(e),
                    Err(_) => Reply::Err("the request failed on the other machine".into()),
                }
            }
        };
        if let Err(e) = wire::send(&mut tx, &reply).await {
            // Nothing of a reply that is too large has been sent yet.
            let _ = wire::send(&mut tx, &Reply::Err(e)).await;
        }
        let _ = tx.finish();
    }

    // ------------------------------------------------------------ asking

    async fn connection(&self, id: EndpointId) -> Result<Connection, String> {
        if let Some(c) = lock(&self.out).get(&id).filter(|c| c.close_reason().is_none()) {
            return Ok(c.clone());
        }
        let name = self.store.get(&id).map(|p| p.name).unwrap_or_else(|| "The machine".into());
        let conn = within(CONNECT_WAIT, &format!("{name} {UNREACHED}. It may be off, asleep or offline."), async {
            self.endpoint.connect(id, ALPN).await.map_err(|e| format!("{name} {UNREACHED}: {e}"))
        })
        .await?;
        // Two callers may have connected at once: the later connection is the one that stays.
        lock(&self.out).insert(id, conn.clone());
        Ok(conn)
    }

    /// Runs one command on a paired machine. Never sent twice: after a lost connection it is
    /// not known whether it ran.
    pub async fn call(&self, id: EndpointId, method: &str, params: Value, wait: Duration) -> Result<Value, String> {
        if !self.store.get(&id).is_some_and(|p| p.i_control) {
            return Err(NO_CONTROL.into());
        }
        let conn = self.connection(id).await?;
        let reply = within(wait, "The other machine did not answer in time.", async {
            let (mut tx, mut rx) = conn.open_bi().await.map_err(|e| e.to_string())?;
            wire::send(&mut tx, &Request { method: method.into(), params }).await?;
            let _ = tx.finish();
            wire::recv::<Reply>(&mut rx, wire::MAX_FRAME).await
        })
        .await;
        match reply {
            Ok(Reply::Ok(v)) => Ok(v),
            Ok(Reply::Err(e)) => Err(e),
            Err(e) => {
                let Some(reason) = conn.close_reason() else { return Err(e) };
                lock(&self.out).retain(|_, c| c.stable_id() != conn.stable_id());
                Err(match reason {
                    ConnectionError::ApplicationClosed(c) if c.error_code == NOT_PAIRED.into() => {
                        REFUSED.into()
                    }
                    _ => "The connection to the other machine was lost.".into(),
                })
            }
        }
    }

    /// A terminal on a paired machine: its id there, and the stream it speaks on.
    pub async fn terminal(&self, id: EndpointId, start: &term::Start, wait: Duration) -> Result<(String, SendStream, RecvStream), String> {
        if !self.store.get(&id).is_some_and(|p| p.i_control) {
            return Err(NO_CONTROL.into());
        }
        let conn = self.connection(id).await?;
        let params = serde_json::to_value(start).map_err(|e| e.to_string())?;
        within(wait, "The other machine did not answer in time.", async {
            let (mut tx, mut rx) = conn.open_bi().await.map_err(|e| e.to_string())?;
            wire::send(&mut tx, &Request { method: TERMINAL.into(), params }).await?;
            let remote = wire::recv::<Result<String, String>>(&mut rx, MAX_HELLO).await??;
            Ok((remote, tx, rx))
        })
        .await
    }

    /// Drops every connection this machine opened; the next request makes a new one. After a
    /// sleep or a change of network the old ones may be dead without having noticed.
    pub fn hang_up(&self) {
        for (_, c) in lock(&self.out).drain() {
            c.close(0u32.into(), b"reconnecting");
        }
    }

    /// Whether there is a connection to a machine that this one opened. It may be dead.
    pub(super) fn has_line(&self, id: &EndpointId) -> bool {
        lock(&self.out).contains_key(id)
    }

    /// The next request to that machine makes a new connection. What still runs over the old one
    /// is not cut off.
    pub(super) fn drop_line(&self, id: &EndpointId) {
        lock(&self.out).remove(id);
    }

    /// As after a sleep: the connection to `id` is there, and nobody hears it. For as long as
    /// what is returned lives.
    #[cfg(test)]
    pub(super) async fn deaf_line(&self, id: EndpointId) -> (Endpoint, Connection) {
        let other = self.reach.bind(SecretKey::generate(), &[ALPN]).await.unwrap();
        let (conn, there) = tokio::join!(self.endpoint.connect(other.id(), ALPN), async { other.accept().await.unwrap().await.unwrap() });
        lock(&self.out).insert(id, conn.unwrap());
        (other, there)
    }

    /// Whether the open connection to a machine is direct, or goes through a relay.
    pub fn is_direct(&self, id: &EndpointId) -> Option<bool> {
        let conn = lock(&self.out).get(id).cloned()?;
        conn.paths().iter().find(|p| p.is_selected()).map(|p| p.is_ip())
    }

    /// Ends a pairing on both sides; on this one also when the other cannot be reached.
    pub async fn unpair(&self, id: EndpointId) -> Result<bool, String> {
        // Asked again after a quick failure: there may be no later chance to say it, and a
        // machine that has just come online cannot be found for a moment.
        let mut why = "no answer".to_string();
        let told = tokio::time::timeout(CONNECT_WAIT, async {
            loop {
                match self.endpoint.connect(id, ALPN_BYE).await {
                    Ok(conn) => match conn.closed().await {
                        ConnectionError::ApplicationClosed(c) if c.error_code == BYE.into() => return,
                        e => why = e.to_string(),
                    },
                    Err(e) => why = e.to_string(),
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        });
        let told = told.await.is_ok();
        if !told {
            eprintln!("a paired machine was not told: {why}");
        }
        self.remove(id)?;
        Ok(told)
    }

    /// Ends a pairing after something was asked of that machine for the last time. That can take minutes
    /// when it does not answer, so it loses its rights here before.
    pub async fn part<T: Send + 'static>(&self, id: EndpointId, last: impl FnOnce() -> T + Send + 'static) -> Result<(T, bool), String> {
        self.shut_out(id)?;
        let last = tokio::task::spawn_blocking(last).await.map_err(|e| e.to_string())?;
        Ok((last, self.unpair(id).await?))
    }

    fn cut(&self, id: EndpointId) {
        for c in lock(&self.inbound).iter().filter(|c| c.remote_id() == id) {
            c.close(NOT_PAIRED.into(), b"not paired");
        }
    }

    /// Takes away at once what that machine may do here. This one can still ask it for something.
    pub fn shut_out(&self, id: EndpointId) -> Result<(), String> {
        self.store.shut_out(&id)?;
        self.cut(id);
        Ok(())
    }

    /// Ends a pairing from this side, at once: open connections are cut, not only new ones.
    pub fn remove(&self, id: EndpointId) -> Result<(), String> {
        self.store.remove(&id)?;
        self.cut(id);
        if let Some(c) = lock(&self.out).remove(&id) {
            c.close(0u32.into(), b"removed");
        }
        Ok(())
    }

    // ------------------------------------------------------------ pairing

    /// See `Door::offer`.
    pub async fn offer(&self, code: &Code, valid: Duration, ready: impl FnOnce()) -> Result<Peer, String> {
        let door = Door { id: self.id(), reach: self.reach.clone(), me: self.me.clone(), store: Arc::clone(&self.store) };
        door.offer(code, valid, ready).await
    }

    /// Finds the machine that shows `code`. Nothing is agreed until `Joining::finish`.
    pub async fn join(&self, code: &Code) -> Result<Joining, String> {
        const REFUSED: &str = "Checking the code failed. The other machine did not accept it. Show a new code there.";
        const FOREIGN: &str = "Checking the code failed. The two versions of Tether do not understand each other. Update both.";
        let secrets = code.secrets()?;
        let door = secrets.key.public();
        // What was under way when the time was up.
        let mut connected = false;
        let joining = tokio::time::timeout(CONNECT_WAIT, async {
            // From this machine's own endpoint: the other side learns its key from the connection.
            // Again and again: a code that has just been shown may not be known everywhere yet.
            let conn = loop {
                match self.endpoint.connect(door, ALPN_PAIR).await {
                    Ok(conn) => break conn,
                    Err(_) => tokio::time::sleep(Duration::from_secs(1)).await,
                }
            };
            connected = true;
            let knock = Knock { proof: secrets.proof, name: self.me.name.clone(), server: self.me.server };
            let (mut tx, mut rx) = conn.open_bi().await.map_err(|_| REFUSED)?;
            wire::send(&mut tx, &knock).await.map_err(|_| REFUSED)?;
            let said = wire::recv_bytes(&mut rx, MAX_HELLO).await.map_err(|_| REFUSED)?;
            let mut hello: Hello = serde_json::from_slice(&said).map_err(|_| FOREIGN)?;
            hello.name = clean_name(&hello.name);
            if hello.id == self.id() {
                return Err("This is the code of this machine. Type it on the other one.");
            }
            Ok(Joining { hello, conn, tx, rx })
        })
        .await;
        match joining {
            Ok(joining) => joining.map_err(String::from),
            Err(_) if connected => Err(REFUSED.into()),
            Err(_) => Err(self.not_found(door).await),
        }
    }

    /// Why nobody answered under the key of a code.
    async fn not_found(&self, door: EndpointId) -> String {
        // Not the fault of the code when this machine finds nobody at all.
        if tokio::time::timeout(SERVERS_WAIT, self.found(true)).await.is_err() {
            return self.reach.cut_off(&self.endpoint).await;
        }
        let shown = match (&self.reach, self.reach.names(&self.endpoint)) {
            (Reach::Loopback(lookup), _) => lookup.get_endpoint_info(door).is_some(),
            (_, Some(names)) => matches!(names.look(door).await, Ok(Some(_))),
            _ => false,
        };
        if shown {
            "Connecting to the other machine failed. This code was shown, but nobody answers on it now. \
             Show a new code there. If that fails too, check the connections on both machines: \
             in the menu Devices of Tether's window, or in a terminal with tether check"
        } else {
            "Finding the other machine failed. No machine shows this code. Compare it with the other screen; \
             a code works for 10 minutes, and only while it is shown."
        }
        .into()
    }

    /// Agrees to the pairing. `both_ways`: the other machine may control this one too.
    pub async fn finish(&self, mut joining: Joining, both_ways: bool) -> Result<Peer, String> {
        const SILENT: &str = "Agreeing with the other machine failed. It stopped answering, or its code has expired. \
                              Try again with a new code.";
        let saved = within(STEP_WAIT, SILENT, async {
            wire::send(&mut joining.tx, &Agreed { both_ways }).await.map_err(|_| SILENT)?;
            wire::recv::<Result<(), String>>(&mut joining.rx, MAX_HELLO).await.map_err(|_| SILENT.into())
        })
        .await?;
        saved.map_err(|e| format!("Saving the pairing failed on the other machine. {e}"))?;
        joining.conn.close(0u32.into(), b"done");
        let Hello { id, name, server } = joining.hello.clone();
        let peer = Peer { id, name, server, controls_me: both_ways, i_control: true };
        self.store.put(peer.clone()).map_err(|e| format!("Saving the pairing failed on this machine. {e}"))?;
        Ok(peer)
    }
}

const BROKE: &str = "and the connection to the machine that came with it broke.";

/// Lets one other machine in. Needs no connection of its own, so `tether pair` can do it while
/// another process is the one that is online.
pub struct Door {
    pub id: EndpointId,
    pub reach: Reach,
    pub me: Me,
    pub store: Arc<Store>,
}

impl Door {
    /// Waits for the machine whose person types `code`. Whoever does gets control of this one:
    /// that is what showing the code means. Ends after one pairing or after `valid`. `ready` is
    /// called once the code can be found; where it never can, this fails instead of waiting.
    pub async fn offer(&self, code: &Code, valid: Duration, ready: impl FnOnce()) -> Result<Peer, String> {
        let secrets = code.secrets()?;
        let door = self.reach.bind(secrets.key.clone(), &[ALPN_PAIR]).await.map_err(|e| format!("Getting online failed. {e}"))?;
        if tokio::time::timeout(SERVERS_WAIT, self.reach.found(&door, true)).await.is_err() {
            let why = self.reach.cut_off(&door).await;
            door.close().await;
            return Err(why);
        }
        ready();
        // How far anybody came, for the end of the time.
        let mut last = "and no machine came with it. Check the connections on the other one: in the menu Devices of Tether's window, or in a terminal with tether check".to_string();
        let result = tokio::time::timeout(valid, async {
            let mut wrong = 0;
            while let Some(incoming) = door.accept().await {
                let Ok(conn) = incoming.await else {
                    last = BROKE.into();
                    continue;
                };
                match self.admit_pair(&conn, &secrets.proof, &mut last).await {
                    Ok(Some(peer)) => return peer.map_err(|e| format!("Saving the pairing failed. {e}")),
                    // The code was right; the other person said no or the line broke.
                    Ok(None) => {}
                    Err(e) => {
                        conn.close(1u32.into(), b"refused");
                        eprintln!("pairing: a caller was refused: {e}");
                        wrong += 1;
                        if wrong >= MAX_WRONG {
                            return Err("Checking the code failed. Too many wrong attempts, so the code was withdrawn.".into());
                        }
                    }
                }
            }
            Err("Waiting for the other machine failed. The connection was closed.".into())
        })
        .await;
        door.close().await;
        result.unwrap_or_else(|_| Err(format!("Waiting for the other machine failed. The code has expired, {last}")))
    }

    /// An error is a caller that does not know the code; None one that did not go on. `last`
    /// is told how far it came. Inside: whether the pairing could be saved.
    async fn admit_pair(&self, conn: &Connection, proof: &[u8; 32], last: &mut String) -> Result<Option<Result<Peer, String>>, String> {
        let (mut tx, mut rx, knock) = within(STEP_WAIT, "it said nothing", async {
            let (tx, mut rx) = conn.accept_bi().await.map_err(|e| e.to_string())?;
            let knock: Knock = wire::recv(&mut rx, MAX_HELLO).await?;
            Ok((tx, rx, knock))
        })
        .await?;
        if !same(&knock.proof, proof) {
            return Err("wrong code".into());
        }
        let hello = Hello { id: self.id, name: self.me.name.clone(), server: self.me.server };
        if wire::send(&mut tx, &hello).await.is_err() {
            *last = BROKE.into();
            return Ok(None);
        }
        let name = clean_name(&knock.name);
        *last = format!("and nobody said yes on {name}, which had found it.");
        // The other person reads the name and decides; `offer` ends the wait with the code.
        let Ok(agreed) = wire::recv::<Agreed>(&mut rx, MAX_HELLO).await else { return Ok(None) };
        let peer = Peer { id: conn.remote_id(), name, server: knock.server, controls_me: true, i_control: agreed.both_ways };
        let saved = self.store.put(peer.clone());
        let _ = wire::send(&mut tx, &saved).await;
        let _ = tx.finish();
        // It hangs up when it has read that.
        let _ = tokio::time::timeout(STEP_WAIT, conn.closed()).await;
        Ok(Some(saved.map(|()| peer)))
    }
}

/// A machine that was found by its code and waits for the person's yes. Dropping it is a no.
pub struct Joining {
    pub hello: Hello,
    conn: Connection,
    tx: SendStream,
    rx: RecvStream,
}

#[cfg(test)]
mod tests {
    use super::super::store::identity;
    use super::*;
    use crate::machines::tests::temp_dir;
    use serde_json::json;
    use std::path::Path;

    const WAIT: Duration = Duration::from_secs(10);

    struct Echo(&'static str);

    impl Service for Echo {
        fn call(&self, from: &EndpointId, method: &str, params: Value) -> Result<Value, String> {
            match method {
                "who" => Ok(from.to_string().into()),
                "fail" => Err("told to".into()),
                "panic" => panic!("told to"),
                "big" => Ok("x".repeat(wire::MAX_FRAME).into()),
                _ => Ok(json!([self.0, method, params])),
            }
        }
    }

    async fn machine(dir: &Path, lookup: &MemoryLookup, name: &'static str) -> Arc<Net> {
        let store = Arc::new(Store::open(dir).unwrap());
        let me = Me { name: format!("{name}\n"), server: name == "server" };
        Net::start(identity(dir).unwrap(), Reach::Loopback(lookup.clone()), me, store, Arc::new(Echo(name))).await.unwrap()
    }

    async fn pair(shows: &Arc<Net>, types: &Arc<Net>, both_ways: bool) -> (Peer, Peer) {
        let code = Code::generate();
        let offer = tokio::spawn({
            let (net, code) = (Arc::clone(shows), code.clone());
            async move { net.offer(&code, WAIT, || {}).await }
        });
        let joining = join(types, &code).await.unwrap();
        let theirs = types.finish(joining, both_ways).await.unwrap();
        (offer.await.unwrap().unwrap(), theirs)
    }

    /// The machine that shows the code may not be up yet.
    async fn join(net: &Net, code: &Code) -> Result<Joining, String> {
        for _ in 0..40 {
            if let Ok(j) = net.join(code).await {
                return Ok(j);
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        net.join(code).await
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_server_is_controlled_and_does_not_control() {
        let (a, b, lookup) = (temp_dir("peer-a"), temp_dir("peer-b"), MemoryLookup::new());
        let (mac, server) = (machine(&a, &lookup, "mac").await, machine(&b, &lookup, "server").await);

        let e = mac.call(server.id(), "hi", Value::Null, WAIT).await.unwrap_err();
        assert!(e.contains("Pair the two"), "{e}");

        let (on_server, on_mac) = pair(&server, &mac, false).await;
        assert_eq!((on_mac.id, on_mac.name.as_str(), on_mac.server), (server.id(), "server", true));
        assert_eq!((on_server.id, on_server.name.as_str(), on_server.server), (mac.id(), "mac", false));

        let v = mac.call(server.id(), "hi", json!({"a": 1}), WAIT).await.unwrap();
        assert_eq!(v, json!(["server", "hi", {"a": 1}]));
        assert_eq!(mac.call(server.id(), "fail", Value::Null, WAIT).await.unwrap_err(), "told to");
        assert!(mac.call(server.id(), "panic", Value::Null, WAIT).await.unwrap_err().contains("failed on the other"));
        assert!(mac.call(server.id(), "big", Value::Null, WAIT).await.unwrap_err().contains("too large"));

        // Its own notes say no, and the Mac says no even when they are changed.
        assert!(server.call(mac.id(), "hi", Value::Null, WAIT).await.is_err());
        server.store.put(Peer { i_control: true, ..on_server }).unwrap();
        let e = server.call(mac.id(), "hi", Value::Null, WAIT).await.unwrap_err();
        assert!(e.contains("refused"), "{e}");

        // What was agreed is still there after a restart.
        assert_eq!(Store::open(&a).unwrap().all(), vec![on_mac]);
        assert_eq!(identity(&a).unwrap().public(), mac.id());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn either_side_can_end_a_pairing_for_both() {
        let (a, b, lookup) = (temp_dir("peer-g"), temp_dir("peer-h"), MemoryLookup::new());
        let (mac, server) = (machine(&a, &lookup, "mac").await, machine(&b, &lookup, "server").await);
        // A stranger's goodbye ends nothing.
        let other = machine(&temp_dir("peer-i"), &lookup, "other").await;
        // The server controls nobody, and can still leave.
        pair(&server, &mac, false).await;
        other.unpair(mac.id()).await.unwrap();
        assert_eq!(mac.store.all().len(), 1);
        assert!(server.unpair(mac.id()).await.unwrap());
        assert_eq!((mac.store.all().len(), server.store.all().len()), (0, 0));
        // The other way round, with a connection open.
        pair(&server, &mac, false).await;
        mac.call(server.id(), "hi", Value::Null, WAIT).await.unwrap();
        assert!(mac.unpair(server.id()).await.unwrap());
        assert_eq!((mac.store.all().len(), server.store.all().len()), (0, 0));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn own_computers_control_each_other_until_one_is_removed() {
        let (a, b, lookup) = (temp_dir("peer-c"), temp_dir("peer-d"), MemoryLookup::new());
        let (mac, pc) = (machine(&a, &lookup, "mac").await, machine(&b, &lookup, "pc").await);
        pair(&pc, &mac, true).await;
        assert_eq!(mac.call(pc.id(), "x", Value::Null, WAIT).await.unwrap()[0], "pc");
        assert_eq!(pc.call(mac.id(), "x", Value::Null, WAIT).await.unwrap()[0], "mac");
        // Each hears who asks.
        assert_eq!(mac.call(pc.id(), "who", Value::Null, WAIT).await.unwrap(), mac.id().to_string());
        assert_eq!(pc.call(mac.id(), "who", Value::Null, WAIT).await.unwrap(), pc.id().to_string());

        // The PC still holds an open connection when the Mac lets go of it.
        mac.remove(pc.id()).unwrap();
        for _ in 0..2 {
            let e = pc.call(mac.id(), "x", Value::Null, WAIT).await.unwrap_err();
            assert!(e.contains("refused"), "{e}");
        }
        assert!(mac.call(pc.id(), "x", Value::Null, WAIT).await.is_err());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_machine_that_is_shut_out_does_nothing_here_and_still_answers() {
        let (a, b, lookup) = (temp_dir("peer-s"), temp_dir("peer-t"), MemoryLookup::new());
        let (mac, pc) = (machine(&a, &lookup, "mac").await, machine(&b, &lookup, "pc").await);
        pair(&pc, &mac, true).await;
        assert!(mac.call(pc.id(), "x", Value::Null, WAIT).await.is_ok() && pc.call(mac.id(), "x", Value::Null, WAIT).await.is_ok());
        // With its connection still open.
        mac.shut_out(pc.id()).unwrap();
        for _ in 0..2 {
            assert!(pc.call(mac.id(), "x", Value::Null, WAIT).await.unwrap_err().contains("refused"));
        }
        assert_eq!(mac.call(pc.id(), "x", Value::Null, WAIT).await.unwrap()[0], "pc");
        assert!(mac.unpair(pc.id()).await.unwrap());
        assert_eq!((mac.store.all().len(), pc.store.all().len()), (0, 0));

        // It does not answer what it is asked for the last time, and has a connection open: it is out at
        // once, not after the wait. This machine can still ask it.
        pair(&pc, &mac, true).await;
        assert!(pc.call(mac.id(), "x", Value::Null, WAIT).await.is_ok());
        let (begun, asks) = tokio::sync::oneshot::channel();
        let (answers, answered) = std::sync::mpsc::channel::<()>();
        let parting = tokio::spawn({
            let (mac, id) = (Arc::clone(&mac), pc.id());
            async move {
                mac.part(id, move || {
                    let _ = begun.send(());
                    answered.recv().is_ok()
                })
                .await
            }
        });
        asks.await.unwrap();
        for _ in 0..2 {
            let refused = tokio::time::timeout(Duration::from_secs(5), pc.call(mac.id(), "x", Value::Null, WAIT)).await;
            assert!(refused.unwrap().unwrap_err().contains("refused"));
        }
        assert_eq!(mac.call(pc.id(), "x", Value::Null, WAIT).await.unwrap()[0], "pc");
        assert!(!parting.is_finished());
        answers.send(()).unwrap();
        assert_eq!(parting.await.unwrap().unwrap(), (true, true));
        assert_eq!((mac.store.all().len(), pc.store.all().len()), (0, 0));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn pairing_again_from_the_other_side_keeps_what_was_agreed() {
        let (a, b, lookup) = (temp_dir("peer-n"), temp_dir("peer-o"), MemoryLookup::new());
        let (mac, pc) = (machine(&a, &lookup, "mac").await, machine(&b, &lookup, "pc").await);
        pair(&pc, &mac, true).await;
        // Now the Mac shows a code, and the PC types it as `tether join` does.
        for (keeps, code) in [(true, Code::generate()), (false, Code::generate())] {
            let offer = tokio::spawn({
                let (net, code) = (Arc::clone(&mac), code.clone());
                async move { net.offer(&code, WAIT, || {}).await }
            });
            let joining = join(&pc, &code).await.unwrap();
            assert!(pc.store.may_control_me(&joining.hello.id), "known, and in control");
            pc.finish(joining, keeps).await.unwrap();
            offer.await.unwrap().unwrap();
            assert_eq!((mac.store.all().len(), pc.store.all().len()), (1, 1), "one pairing, not two");
            assert_eq!(mac.call(pc.id(), "x", Value::Null, WAIT).await.is_ok(), keeps);
            assert!(pc.call(mac.id(), "x", Value::Null, WAIT).await.is_ok());
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_code_works_once_and_only_for_who_knows_it() {
        let (a, b, lookup) = (temp_dir("peer-e"), temp_dir("peer-f"), MemoryLookup::new());
        let (mac, server) = (machine(&a, &lookup, "mac").await, machine(&b, &lookup, "server").await);
        let code = Code::generate();
        let offer = tokio::spawn({
            let (net, code) = (Arc::clone(&server), code.clone());
            async move { net.offer(&code, WAIT, || {}).await }
        });

        // Somebody who saw the endpoint's public key, but not the code.
        drop(join(&mac, &code).await.unwrap());
        let door = code.secrets().unwrap().key.public();
        let conn = mac.endpoint.connect(door, ALPN_PAIR).await.unwrap();
        let (mut tx, mut rx) = conn.open_bi().await.unwrap();
        wire::send(&mut tx, &Knock { proof: [0; 32], name: "x".into(), server: false }).await.unwrap();
        assert!(wire::recv::<Hello>(&mut rx, MAX_HELLO).await.is_err());
        assert!(server.store.all().is_empty());

        // The no before and the stranger did not use the code up; a yes does.
        let joining = join(&mac, &code).await.unwrap();
        mac.finish(joining, false).await.unwrap();
        offer.await.unwrap().unwrap();
        assert!(mac.join(&code).await.is_err());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_network_that_blocks_the_servers_is_named() {
        let dir = temp_dir("blocked");
        let store = Arc::new(Store::open(&dir).unwrap());
        let me = Me { name: "Cut off".into(), server: true };
        let net = Net::start(SecretKey::generate(), Reach::Blocked, me, store, Arc::new(Echo("cut"))).await.unwrap();
        let shown = net.offer(&Code::generate(), WAIT, || panic!("nobody can find this code")).await.unwrap_err();
        for e in [net.join(&Code::generate()).await.err().unwrap(), shown] {
            assert!(e.starts_with("Getting online failed. The name service (dns.iroh.link) does not answer from here."), "{e}");
            assert!(e.contains("ask IT") && !e.contains("127.0.0.1"), "{e}");
        }
        net.found(false).await;
        net.stop().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_code_expires() {
        let (a, lookup) = (temp_dir("peer-g"), MemoryLookup::new());
        let net = machine(&a, &lookup, "mac").await;
        let e = net.offer(&Code::generate(), Duration::from_millis(300), || {}).await.unwrap_err();
        assert!(e.contains("expired") && e.contains("no machine came"), "{e}");

        // Somebody came, and did not decide in time.
        let other = machine(&temp_dir("peer-j"), &lookup, "other").await;
        let code = Code::generate();
        let offer = tokio::spawn({
            let (net, code) = (Arc::clone(&net), code.clone());
            async move { net.offer(&code, Duration::from_secs(3), || {}).await }
        });
        let joining = join(&other, &code).await.unwrap();
        let e = offer.await.unwrap().unwrap_err();
        assert!(e.contains("expired") && e.contains("nobody said yes on other"), "{e}");
        let e = other.finish(joining, false).await.unwrap_err();
        assert!(e.starts_with("Agreeing with the other machine failed."), "{e}");
        // Typed after its end, and one that nobody ever showed.
        let e = other.join(&code).await.err().unwrap();
        assert!(e.starts_with("Connecting to the other machine failed."), "{e}");
        let e = other.join(&Code::generate()).await.err().unwrap();
        assert!(e.starts_with("Finding the other machine failed."), "{e}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_code_that_is_not_accepted_says_so() {
        let lookup = MemoryLookup::new();
        let mac = machine(&temp_dir("peer-k"), &lookup, "mac").await;
        let code = Code::generate();
        let door = Reach::Loopback(lookup).bind(code.secrets().unwrap().key, &[ALPN_PAIR]).await.unwrap();
        // One that hangs up, and one that speaks another language.
        let there = tokio::spawn(async move {
            let conn = door.accept().await.unwrap().await.unwrap();
            conn.close(1u32.into(), b"refused");
            let conn = door.accept().await.unwrap().await.unwrap();
            let (mut tx, _rx) = conn.accept_bi().await.unwrap();
            wire::send(&mut tx, &json!({ "greetings": 2 })).await.unwrap();
            conn.closed().await;
        });
        let e = mac.join(&code).await.err().unwrap();
        assert!(e.starts_with("Checking the code failed. The other machine did not accept it."), "{e}");
        let e = mac.join(&code).await.err().unwrap();
        assert!(e.starts_with("Checking the code failed. The two versions"), "{e}");
        there.await.unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_machine_that_controls_nobody_can_still_be_knocked_at() {
        let (a, b, lookup) = (temp_dir("peer-l"), temp_dir("peer-m"), MemoryLookup::new());
        let (mac, server) = (machine(&a, &lookup, "mac").await, machine(&b, &lookup, "server").await);
        pair(&server, &mac, false).await;
        assert!(server.knock(mac.id()).await && mac.knock(server.id()).await);
        mac.stop().await;
        assert!(!server.knock(mac.id()).await);
    }
}
