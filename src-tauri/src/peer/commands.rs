//! Pairing from the window.

use std::sync::Mutex;
use std::time::Duration;

use serde::Serialize;
use tauri::State;

use super::code::Code;
use super::net::Joining;
use super::{about, go_online, id_of, online, About};
use crate::machines::list_machines_impl;
use crate::pty::PtyManager;
use crate::types::Machine;

/// How long a code shown in the window works.
const CODE_VALID: Duration = Duration::from_secs(10 * 60);

/// The machine that was found and waits for the person's yes.
#[derive(Default)]
pub struct Pending(Mutex<Option<Joining>>);

/// The code the window shows now, if any.
#[derive(Default)]
pub struct Shown(Mutex<Option<tokio::task::AbortHandle>>);

impl Shown {
    fn replace(&self, with: Option<tokio::task::AbortHandle>) {
        if let Some(old) = std::mem::replace(&mut *self.0.lock().unwrap_or_else(|e| e.into_inner()), with) {
            old.abort();
        }
    }
}

/// A pairing, in either direction.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Paired {
    machine: String,
    name: String,
    controls_me: bool,
    i_control: bool,
}

#[tauri::command]
pub async fn peer_list() -> Result<Vec<Paired>, String> {
    let all = super::store::Store::open(&crate::machines::config_dir())?.all();
    let paired = |p: super::store::Peer| Paired {
        machine: super::machine_id(&p.id),
        name: p.name,
        controls_me: p.controls_me,
        i_control: p.i_control,
    };
    Ok(all.into_iter().map(paired).collect())
}

#[derive(Serialize)]
pub struct Found {
    name: String,
    server: bool,
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tokio::task::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

/// Looks for the machine that shows this code. Nothing is agreed yet.
#[tauri::command]
pub async fn peer_find(ptys: State<'_, PtyManager>, pending: State<'_, Pending>, code: String) -> Result<Found, String> {
    let ptys = ptys.inner().clone();
    let joining = blocking(move || {
        let code = Code::parse(&code)?;
        let on = go_online(&ptys)?;
        on.rt.block_on(on.net.join(&code))
    })
    .await?;
    let found = Found { name: joining.hello.name.clone(), server: joining.hello.server };
    *pending.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(joining);
    Ok(found)
}

/// The person's answer: pair with the machine `peer_find` found, or do not.
#[tauri::command]
pub async fn peer_answer(pending: State<'_, Pending>, yes: bool, both_ways: bool) -> Result<Vec<Machine>, String> {
    let joining = pending.0.lock().unwrap_or_else(|e| e.into_inner()).take();
    blocking(move || {
        if yes {
            let joining = joining.ok_or("The code has to be typed again.")?;
            let on = online()?;
            on.rt.block_on(on.net.finish(joining, both_ways))?;
        }
        list_machines_impl()
    })
    .await
}

/// A new code for this machine, to be typed on another one.
#[tauri::command]
pub fn peer_new_code() -> String {
    Code::generate().to_string()
}

/// Waits until somebody has typed `code` elsewhere; the name of that machine.
#[tauri::command]
pub async fn peer_wait(ptys: State<'_, PtyManager>, shown: State<'_, Shown>, code: String) -> Result<String, String> {
    let ptys = ptys.inner().clone();
    let on = blocking(move || go_online(&ptys)).await?;
    let code = Code::parse(&code)?;
    let waiting = on.rt.spawn(async move { on.net.offer(&code, CODE_VALID).await });
    shown.replace(Some(waiting.abort_handle()));
    waiting.await.map_err(|_| "The code was withdrawn.".to_string())?.map(|p| p.name)
}

/// The code is no longer on screen, so it must not work any more.
#[tauri::command]
pub fn peer_withdraw(shown: State<'_, Shown>) {
    shown.replace(None);
}

#[tauri::command]
pub async fn machine_about(machine: String) -> Result<About, String> {
    blocking(move || about(&machine)).await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Removed {
    /// The other machine knows.
    told: bool,
    /// Accounts signed in through Tether that are still signed in there; None: it could not be asked.
    signed_in: Option<Vec<String>>,
}

/// Signs out the accounts signed in there through Tether, and ends the pairing.
#[tauri::command]
pub async fn peer_remove(ptys: State<'_, PtyManager>, machine: String) -> Result<Removed, String> {
    let ptys = ptys.inner().clone();
    blocking(move || {
        let id = id_of(&machine).ok_or("not a paired machine")??;
        let on = go_online(&ptys)?;
        // Before the goodbye: afterwards this machine may ask nothing there. One that only
        // controls this Mac, and is not controlled by it, has none.
        let mine = super::machines().iter().any(|m| m.id == machine);
        let signed_in = if mine { crate::profiles::sign_out_added(&machine).ok() } else { Some(Vec::new()) };
        let told = on.rt.block_on(on.net.unpair(id))?;
        ptys.forget_machine(id);
        Ok(Removed { told, signed_in })
    })
    .await
}
