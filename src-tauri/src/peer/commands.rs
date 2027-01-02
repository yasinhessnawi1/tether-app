//! Pairing from the window.

use std::sync::Mutex;
use std::time::Duration;

use serde::Serialize;
use tauri::State;

use super::check::Line;
use super::code::Code;
use super::net::Joining;
use super::store::Peer;
use super::{about, go_online, id_of, online, About};
use crate::machines::list_machines_impl;
use crate::pty::PtyManager;
use crate::types::Machine;

/// How long a code shown in the window works.
const CODE_VALID: Duration = Duration::from_secs(10 * 60);

/// The machine that was found and waits for the person's yes.
#[derive(Default)]
pub struct Pending(Mutex<Option<Joining>>);

type Offer = tokio::task::JoinHandle<Result<Peer, String>>;

/// The code the window shows now, if any.
#[derive(Default)]
pub struct Shown(Mutex<Showing>);

#[derive(Default)]
struct Showing {
    /// Goes up with every code and every end of one.
    turn: u64,
    stop: Option<tokio::task::AbortHandle>,
    offer: Option<Offer>,
}

const WITHDRAWN: &str = "The code was withdrawn.";

impl Shown {
    fn lock(&self) -> std::sync::MutexGuard<'_, Showing> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Ends the code that is shown, or that is still being made. The turn of the next one.
    fn end(&self) -> u64 {
        let mut s = self.lock();
        s.offer = None;
        if let Some(stop) = s.stop.take() {
            stop.abort();
        }
        s.turn += 1;
        s.turn
    }

    /// False when it was withdrawn before it was there.
    fn begin(&self, turn: u64, offer: Offer) -> bool {
        let mut s = self.lock();
        if s.turn != turn {
            offer.abort();
            return false;
        }
        s.stop = Some(offer.abort_handle());
        s.offer = Some(offer);
        true
    }

    async fn result(&self) -> Result<Peer, String> {
        let offer = self.lock().offer.take();
        offer.ok_or(WITHDRAWN)?.await.map_err(|_| WITHDRAWN.to_string())?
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
    /// Paired already: whether it may control this machine.
    known: Option<bool>,
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tokio::task::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

/// Looks for the machine that shows this code. Nothing is agreed yet.
#[tauri::command]
pub async fn peer_find(ptys: State<'_, PtyManager>, pending: State<'_, Pending>, code: String) -> Result<Found, String> {
    let ptys = ptys.inner().clone();
    let (joining, known) = blocking(move || {
        let code = Code::parse(&code)?;
        let on = go_online(&ptys)?;
        let joining = on.rt.block_on(on.net.join(&code))?;
        let known = on.net.store().get(&joining.hello.id).map(|p| p.controls_me);
        Ok((joining, known))
    })
    .await?;
    let found = Found { name: joining.hello.name.clone(), server: joining.hello.server, known };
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

/// A new code for this machine, to be typed on another one. It comes once it can be found.
#[tauri::command]
pub async fn peer_new_code(ptys: State<'_, PtyManager>, shown: State<'_, Shown>) -> Result<String, String> {
    let turn = shown.end();
    let ptys = ptys.inner().clone();
    let on = blocking(move || go_online(&ptys)).await?;
    let code = Code::generate();
    let text = code.to_string();
    let (tell, ready) = tokio::sync::oneshot::channel();
    let offer = on.rt.spawn(async move { on.net.offer(&code, CODE_VALID, || _ = tell.send(())).await });
    if !shown.begin(turn, offer) {
        return Err(WITHDRAWN.into());
    }
    match ready.await {
        Ok(()) => Ok(text),
        // It ended before anybody could find it.
        Err(_) => Err(shown.result().await.err().unwrap_or_else(|| WITHDRAWN.into())),
    }
}

/// Waits until somebody has typed the code elsewhere; the name of that machine.
#[tauri::command]
pub async fn peer_wait(shown: State<'_, Shown>) -> Result<String, String> {
    shown.result().await.map(|p| p.name)
}

/// The code is no longer on screen, so it must not work any more.
#[tauri::command]
pub fn peer_withdraw(shown: State<'_, Shown>) {
    shown.end();
}

/// What works between this machine and the paired ones, step by step.
#[tauri::command]
pub async fn peer_check(ptys: State<'_, PtyManager>) -> Result<Vec<Line>, String> {
    let ptys = ptys.inner().clone();
    blocking(move || {
        if super::paired() {
            // Where that fails, the check asks whoever is online, or says why nobody is.
            let _ = go_online(&ptys);
        }
        super::check::all(None)
    })
    .await
}

#[tauri::command]
pub async fn machine_about(ptys: State<'_, PtyManager>, machine: String) -> Result<About, String> {
    let ptys = ptys.inner().clone();
    blocking(move || {
        // `tether pair` in a terminal has paired it while this window was open.
        if id_of(&machine).is_some() && online().is_err() {
            go_online(&ptys)?;
        }
        about(&machine)
    })
    .await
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
        // First of all, and also when this machine cannot get online: what follows takes minutes when
        // the other one does not answer.
        super::store::Store::open(&crate::machines::config_dir())?.shut_out(&id)?;
        let on = go_online(&ptys)?;
        // Before the goodbye: afterwards this machine may ask nothing there. One that only
        // controls this Mac, and is not controlled by it, has none.
        let mine = super::machines().iter().any(|m| m.id == machine);
        let sign_out = move || if mine { crate::profiles::sign_out_added(&machine).ok() } else { Some(Vec::new()) };
        let (signed_in, told) = on.rt.block_on(on.net.part(id, sign_out))?;
        ptys.forget_machine(id);
        Ok(Removed { told, signed_in })
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_code_that_is_no_longer_wanted_never_works() {
        let shown = Shown::default();
        let forever = || tokio::spawn(std::future::pending::<Result<Peer, String>>());
        // Closed while it was still being made.
        let turn = shown.end();
        shown.end();
        let late = forever();
        let stop = late.abort_handle();
        assert!(!shown.begin(turn, late));
        // Closed while it was shown and waited for.
        let turn = shown.end();
        let offer = forever();
        let stop2 = offer.abort_handle();
        assert!(shown.begin(turn, offer));
        let (said, _) = tokio::join!(shown.result(), async {
            tokio::task::yield_now().await;
            shown.end();
        });
        assert_eq!(said.unwrap_err(), WITHDRAWN);
        assert!(stop.is_finished() && stop2.is_finished());
        assert_eq!(shown.result().await.unwrap_err(), WITHDRAWN);
    }
}
