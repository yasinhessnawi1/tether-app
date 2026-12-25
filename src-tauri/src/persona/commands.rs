//! For the tab of a persona in the window. Each only passes on what the page asks for.

use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State, Webview};

use super::awake::State as Now;
use super::overview::{self, Sources};
use super::tab::{Account, Shown};
use super::{Id, Personas, ProjectId};
use crate::ask::Asks;
use crate::desk::Desk;
use crate::pty::{self, PtyManager};
use crate::types::PtyEvent;
use crate::{profiles, shelf, util};

fn own(webview: &Webview) -> Result<(), String> {
    if webview.label() == crate::app::MAIN_WINDOW { Ok(()) } else { Err("not from here".into()) }
}

async fn off<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

fn accounts() -> Result<Vec<Account>, String> {
    Ok(profiles::list_profiles_impl("local")?.into_iter().map(Account::from).collect())
}

fn look(app: &AppHandle) -> Sources {
    overview::gather(&app.state::<PtyManager>(), &app.state::<Asks>(), app.try_state::<Desk>().as_deref())
}

/// Once, when Tether starts. `exe`: this program. Starts nobody.
pub fn set_up(app: &AppHandle, exe: String) {
    let looks = app.clone();
    app.state::<Personas>().set_up(exe, move || look(&looks));
}

/// What the tab shows. Looks everywhere, so it takes a moment.
#[tauri::command]
pub async fn persona_show(webview: Webview, app: AppHandle, id: Id) -> Result<Shown, String> {
    own(&webview)?;
    off(move || {
        Ok(app.state::<Personas>().shown(&id, &super::dir(), look(&app), accounts()?, &util::home(), shelf::now()))
    })
    .await
}

/// Ticks exactly these projects.
#[tauri::command]
pub async fn persona_projects(webview: Webview, personas: State<'_, Personas>, open: Vec<ProjectId>) -> Result<(), String> {
    own(&webview)?;
    let personas = personas.inner().clone();
    off(move || personas.tick(&super::dir(), open)).await
}

/// The account it thinks on, its name, and how much it thinks.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn persona_bounds(webview: Webview, personas: State<'_, Personas>, id: Id, account: String, name: String, model: String, effort: String) -> Result<(), String> {
    own(&webview)?;
    let personas = personas.inner().clone();
    off(move || personas.choose(&id, &super::dir(), &accounts()?, account, name, model, effort)).await
}

/// Closes a kind of line that comes by itself, or opens it again.
#[tauri::command]
pub async fn persona_quiet(webview: Webview, personas: State<'_, Personas>, kind: String, on: bool) -> Result<(), String> {
    own(&webview)?;
    let personas = personas.inner().clone();
    off(move || personas.quiet(&super::dir(), &kind, on)).await
}

/// Starts it, at a click.
#[tauri::command]
pub async fn persona_start(webview: Webview, personas: State<'_, Personas>, id: Id, cols: u16, rows: u16) -> Result<(), String> {
    own(&webview)?;
    let personas = personas.inner().clone();
    off(move || personas.start(&id, &super::dir(), &accounts()?, cols, rows)).await
}

#[tauri::command]
pub async fn persona_end(webview: Webview, personas: State<'_, Personas>, id: Id) -> Result<(), String> {
    own(&webview)?;
    let personas = personas.inner().clone();
    off(move || {
        personas.end(&id);
        Ok(())
    })
    .await
}

/// What it does now. Looks nowhere else, so it may be asked often.
#[tauri::command]
pub async fn persona_state(webview: Webview, personas: State<'_, Personas>, id: Id) -> Result<Now, String> {
    own(&webview)?;
    let personas = personas.inner().clone();
    off(move || Ok(personas.state(&id))).await
}

/// Shows its terminal, and says which one it is.
#[tauri::command]
pub async fn persona_attach(webview: Webview, personas: State<'_, Personas>, id: Id, on_event: Channel<PtyEvent>) -> Result<String, String> {
    own(&webview)?;
    let personas = personas.inner().clone();
    off(move || personas.attach(&id, Box::new(move |e| drop(on_event.send(e))))).await
}

/// Keys of the person, for what Claude itself asks.
#[tauri::command]
pub async fn persona_write(webview: Webview, personas: State<'_, Personas>, id: Id, data: String, binary: Option<bool>) -> Result<(), String> {
    own(&webview)?;
    let personas = personas.inner().clone();
    off(move || personas.type_in(&id, &pty::input_bytes(data, binary.unwrap_or(false)))).await
}

#[tauri::command]
pub async fn persona_resize(webview: Webview, personas: State<'_, Personas>, tab: String, cols: u16, rows: u16) -> Result<(), String> {
    own(&webview)?;
    personas.resize(&tab, cols, rows)
}

#[tauri::command]
pub async fn persona_ack(webview: Webview, personas: State<'_, Personas>, tab: String, bytes: u64) -> Result<(), String> {
    own(&webview)?;
    personas.ack(&tab, bytes);
    Ok(())
}
