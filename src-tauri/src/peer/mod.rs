//! Paired machines: Tether on one talks to Tether on the other, without ssh.

#[cfg(feature = "gui")]
pub mod commands;
mod calm;
pub mod check;
pub mod code;
pub mod join;
pub mod names;
pub mod net;
pub mod service;
#[cfg(test)]
mod slow;
pub mod store;
pub mod term;
pub mod wire;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

use iroh::EndpointId;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::pty::PtyManager;
use crate::types::Machine;
use crate::{cli, machines};
use net::{Me, Net, Reach};

pub const OFFLINE: &str = "Tether is not connected to other machines.";

/// Machine ids of paired machines are this and the public key.
const PREFIX: &str = "peer:";
const ASK_WAIT: Duration = Duration::from_secs(60);

pub struct Online {
    pub rt: tokio::runtime::Runtime,
    pub net: Arc<Net>,
}

static ONLINE: OnceLock<Online> = OnceLock::new();

pub fn online() -> Result<&'static Online, String> {
    ONLINE.get().ok_or_else(|| OFFLINE.to_string())
}

/// Goes online with the key and the pairings in `dir`. Once per process.
pub fn start(dir: &Path, reach: Reach, me: Me, ptys: &PtyManager) -> Result<&'static Online, String> {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("tether-peer")
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let store = Arc::new(store::Store::open(dir)?);
    let service = Arc::new(service::Local { ptys: ptys.clone() });
    let net = rt.block_on(Net::start(store::identity(dir)?, reach, me, store, service))?;
    ptys.set_far(term::FarTerms::new(Arc::clone(&net), rt.handle().clone(), dir.join("far-terminals.json")));
    ONLINE.set(Online { rt, net }).map_err(|_| "already online")?;
    online()
}

/// Online with this machine's own key and pairings, for the app. Stays so until it quits.
/// Only one Tether of a machine can be: the window takes the place of the service, which
/// `tether pair` starts, and with it the terminals that run there.
pub fn go_online(ptys: &PtyManager) -> Result<&'static Online, String> {
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    if let Ok(on) = online() {
        return Ok(on);
    }
    let dir = machines::config_dir();
    let (held, took_over) = match cli::online_lock(&dir)? {
        Some(held) => (held, false),
        None => (cli::stop_service(&dir)?, true),
    };
    if took_over || cli::stands_in(&dir) {
        cli::stand_in(&dir);
    }
    // Before anybody can ask for them. Its own from before an update come along, all at once.
    crate::keeper::claim(ptys);
    if took_over {
        crate::again::inherit(ptys, crate::again::SERVICE);
    }
    // Also after an update of a window that took the place before: those sessions still run.
    if took_over || cli::stands_in(&dir) {
        ptys.lent().load(&dir);
        // They were told that place when they started. What they ask then waits in this window.
        if let Err(e) = ptys.asks().listen(&dir.join(crate::lent::PLACE), crate::ask::new_key()) {
            eprintln!("sessions of the service have no tools of Tether: {e}");
        }
    }
    let on = start(&dir, Reach::Internet, cli::me(), ptys)?;
    // Held until this process ends.
    std::mem::forget(held);
    Ok(on)
}

/// Whether there is any pairing. One in which only the other machine controls this one counts:
/// it has to find it.
pub fn paired() -> bool {
    store::Store::open(&machines::config_dir()).is_ok_and(|s| !s.all().is_empty())
}

/// Every machine this one may control.
pub fn machines() -> Vec<Machine> {
    let Ok(store) = store::Store::open(&machines::config_dir()) else { return Vec::new() };
    let peers = store.all().into_iter().filter(|p| p.i_control);
    peers.map(|p| Machine { id: machine_id(&p.id), label: p.name, kind: "peer".into() }).collect()
}

/// What a machine says about itself.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct About {
    pub os: String,
    pub arch: String,
    pub version: String,
    /// Claude Code is installed.
    #[serde(default)]
    pub claude: bool,
    /// Known only here: the connection to it needs no relay.
    #[serde(default)]
    pub direct: Option<bool>,
}

impl About {
    pub fn here() -> About {
        About {
            os: std::env::consts::OS.into(),
            arch: std::env::consts::ARCH.into(),
            version: env!("CARGO_PKG_VERSION").into(),
            claude: crate::util::has_claude(),
            direct: None,
        }
    }
}

pub fn about(machine: &str) -> Result<About, String> {
    let Some(r) = ask::<About>(machine, "about", Value::Null) else { return Ok(About::here()) };
    let direct = online()?.net.is_direct(&id_of(machine).ok_or(OFFLINE)??);
    r.map(|a| About { direct, ..a })
}

pub fn machine_id(id: &EndpointId) -> String {
    format!("{PREFIX}{id}")
}

/// None when `machine` is not a paired one.
pub fn id_of(machine: &str) -> Option<Result<EndpointId, String>> {
    let key = machine.strip_prefix(PREFIX)?;
    Some(key.parse().map_err(|_| format!("not a paired machine: {machine}")))
}

/// Asks a paired machine; None when `machine` is not one, and the caller does it itself.
/// Blocks, so not for async workers.
pub fn ask<T: DeserializeOwned>(machine: &str, method: &str, params: Value) -> Option<Result<T, String>> {
    ask_within(machine, method, params, ASK_WAIT)
}

/// How often each machine has answered.
static REACHED: (Mutex<BTreeMap<String, u64>>, Condvar) = (Mutex::new(BTreeMap::new()), Condvar::new());

pub fn reached(machine: &str) -> u64 {
    REACHED.0.lock().unwrap_or_else(|p| p.into_inner()).get(machine).copied().unwrap_or_default()
}

/// Waits for so long, or until this machine has answered somebody after it had `before` times.
pub fn until_reached(machine: &str, before: u64, wait: Duration) {
    let all = REACHED.0.lock().unwrap_or_else(|p| p.into_inner());
    drop(REACHED.1.wait_timeout_while(all, wait, |all| all.get(machine).copied().unwrap_or_default() == before));
}

pub fn ask_within<T: DeserializeOwned>(machine: &str, method: &str, params: Value, wait: Duration) -> Option<Result<T, String>> {
    let id = id_of(machine)?;
    Some((|| {
        let on = online()?;
        let value = on.rt.block_on(on.net.call(id?, method, params, wait))?;
        *REACHED.0.lock().unwrap_or_else(|p| p.into_inner()).entry(machine.into()).or_default() += 1;
        REACHED.1.notify_all();
        serde_json::from_value(value).map_err(|e| format!("unexpected answer from the other machine: {e}"))
    })())
}
