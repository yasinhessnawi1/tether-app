//! Paired machines: Tether on one talks to Tether on the other, without ssh.

#[cfg(feature = "gui")]
pub mod commands;
pub mod check;
pub mod code;
pub mod names;
pub mod net;
pub mod service;
pub mod store;
pub mod term;
pub mod wire;

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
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

/// This window took the place of the service.
static TOOK_OVER: AtomicBool = AtomicBool::new(false);

pub fn took_over() -> bool {
    TOOK_OVER.load(Ordering::SeqCst)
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
    let held = match cli::online_lock(&dir)? {
        Some(held) => held,
        None => {
            let held = cli::stop_service(&dir)?;
            TOOK_OVER.store(true, Ordering::SeqCst);
            // Before anybody can ask for them.
            let before: Vec<String> = ptys.list_here().into_iter().map(|t| t.id).collect();
            crate::keeper::claim(ptys);
            for t in ptys.list_here().iter().filter(|t| !t.shown && !before.contains(&t.id)) {
                ptys.is_of_another(&t.id);
            }
            crate::again::inherit(crate::again::SERVICE);
            ptys.lent().load(&dir);
            if let Err(e) = crate::lent::listen(ptys, &dir, crate::lent::PLACE) {
                eprintln!("sessions of the service have no tools of Tether: {e}");
            }
            held
        }
    };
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

pub fn ask_within<T: DeserializeOwned>(machine: &str, method: &str, params: Value, wait: Duration) -> Option<Result<T, String>> {
    let id = id_of(machine)?;
    Some((|| {
        let on = online()?;
        let value = on.rt.block_on(on.net.call(id?, method, params, wait))?;
        serde_json::from_value(value).map_err(|e| format!("unexpected answer from the other machine: {e}"))
    })())
}
