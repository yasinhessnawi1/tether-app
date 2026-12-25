//! For the tab of a persona in the window. Each only passes on what the page asks for.

use tauri::{AppHandle, Manager, State, Webview};

use super::tab::{Account, Shown};
use super::{overview, Id, Personas, ProjectId};
use crate::ask::Asks;
use crate::desk::Desk;
use crate::pty::PtyManager;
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

/// What the tab shows. Looks everywhere, so it takes a moment.
#[tauri::command]
pub async fn persona_show(webview: Webview, app: AppHandle, id: Id) -> Result<Shown, String> {
    own(&webview)?;
    off(move || {
        let found = overview::gather(&app.state::<PtyManager>(), &app.state::<Asks>(), app.try_state::<Desk>().as_deref());
        Ok(app.state::<Personas>().shown(&id, &super::dir(), found, accounts()?, &util::home(), shelf::now()))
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
pub async fn persona_bounds(webview: Webview, personas: State<'_, Personas>, account: String, name: String, model: String, effort: String) -> Result<(), String> {
    own(&webview)?;
    let personas = personas.inner().clone();
    off(move || personas.choose(&super::dir(), &accounts()?, account, name, model, effort)).await
}

/// Closes a kind of line that comes by itself, or opens it again.
#[tauri::command]
pub async fn persona_quiet(webview: Webview, personas: State<'_, Personas>, kind: String, on: bool) -> Result<(), String> {
    own(&webview)?;
    let personas = personas.inner().clone();
    off(move || personas.quiet(&super::dir(), &kind, on)).await
}
