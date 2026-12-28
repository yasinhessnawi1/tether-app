//! For the tab of a persona in the window. Each only passes on what the page asks for.

use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State, Webview};

use super::awake::State as Now;
use super::forget::{Goes, Known};
use super::keepers::Draft;
use super::list::{Do, Named};
use super::notes::Act;
use super::overview::{self, Sources};
use super::speak::{Event, Page};
use super::tab::{Account, Shown};
use super::talk::Part;
use super::rights::{self, Card};
use super::{counting, Id, Personas, ProjectId};
use crate::desk::Desk;
use crate::pty::{self, PtyManager};
use crate::types::PtyEvent;
use crate::{machines, profiles, shelf, util};

fn own(webview: &Webview) -> Result<(), String> {
    if webview.label() == crate::app::MAIN_WINDOW { Ok(()) } else { Err("not from here".into()) }
}

async fn off<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

fn here() -> Result<Vec<Account>, String> {
    Ok(profiles::list_profiles_impl("local")?.into_iter().map(Account::from).collect())
}

fn look(app: &AppHandle) -> Sources {
    overview::gather(&app.state::<PtyManager>(), Some(app.state::<Desk>().inner()))
}

/// Once, when Tether starts. `exe`: this program. Starts nobody.
pub fn set_up(app: &AppHandle, exe: String) {
    let looks = app.clone();
    app.state::<Personas>().set_up(exe, move || look(&looks));
    let app = app.clone();
    let room = || {
        let m = crate::memory::look(&[]);
        counting::Room::of(m.total, m.level, m.top.first().map_or(0, |p| p.bytes))
    };
    let acts = app.clone();
    if let Err(e) = std::thread::Builder::new().name("acts".into()).spawn(move || super::acts::run(&acts.state::<Personas>(), &acts.state::<PtyManager>(), crate::app::idle_seconds, room)) {
        eprintln!("acts: {e}");
    }
    let count = move || counting::run(&app.state::<Personas>(), || overview::here(&app.state::<PtyManager>()), crate::app::idle_seconds, room);
    if let Err(e) = std::thread::Builder::new().name("counting".into()).spawn(count) {
        eprintln!("counting: {e}");
    }
}

/// What the tab shows. Looks everywhere, so it takes a moment.
#[tauri::command]
pub async fn persona_show(webview: Webview, app: AppHandle, id: Id) -> Result<Shown, String> {
    own(&webview)?;
    off(move || {
        let found = look(&app);
        let titles: Vec<(String, String)> = found.rows.iter().map(|r| (r.session_id.clone(), r.title.clone())).collect();
        let mut shown = app.state::<Personas>().shown(&id, &super::dir(), found, here()?, &util::home(), shelf::now());
        let ptys = app.state::<PtyManager>();
        shown.rights = rights::rights_of(ptys.guard());
        match app.state::<Personas>().acts(&id, &super::dir(), &ptys, &titles) {
            Ok(all) => shown.acts = all,
            Err(e) => shown.problem = Some(shown.problem.map_or(e.clone(), |p| format!("{p} {e}"))),
        }
        Ok(shown)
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

/// The accounts it thinks on, in the order of the person, its name, and how much it thinks.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn persona_bounds(webview: Webview, personas: State<'_, Personas>, id: Id, accounts: Vec<String>, name: String, model: String, effort: String) -> Result<(), String> {
    own(&webview)?;
    let personas = personas.inner().clone();
    off(move || personas.choose(&id, &super::dir(), &here()?, accounts, name, model, effort)).await
}

/// Who the keeper of this project would be. Writes nothing.
#[tauri::command]
pub async fn persona_draft(webview: Webview, personas: State<'_, Personas>, project: ProjectId, goal: String) -> Result<Draft, String> {
    own(&webview)?;
    let personas = personas.inner().clone();
    off(move || personas.draft(&super::dir(), &project, &goal)).await
}

/// The person has read who it would be and wants it. Starts nothing.
#[tauri::command]
pub async fn persona_birth(webview: Webview, personas: State<'_, Personas>, project: ProjectId, goal: String, sha: String) -> Result<Id, String> {
    own(&webview)?;
    let personas = personas.inner().clone();
    off(move || personas.birth(&super::dir(), &project, &goal, &sha)).await
}

/// The person wants this keeper no more. What was said to it stays.
#[tauri::command]
pub async fn persona_leave(webview: Webview, personas: State<'_, Personas>, id: Id) -> Result<(), String> {
    own(&webview)?;
    let personas = personas.inner().clone();
    off(move || personas.leave(&id, &super::dir())).await
}

// ---------------------------------------------------------------- the right of a project

/// The card. Changes nothing.
#[tauri::command]
pub async fn persona_right_card(webview: Webview, app: AppHandle, project: ProjectId) -> Result<Card, String> {
    own(&webview)?;
    off(move || app.state::<Personas>().right_card(&super::dir(), app.state::<PtyManager>().guard(), &machines::config_dir(), &project)).await
}

/// Only at the person's own click on that card. `seen`: the sum of what stood there.
#[tauri::command]
pub async fn persona_right_give(webview: Webview, app: AppHandle, project: ProjectId, seen: String, marks: crate::guard::Marks, goes: bool) -> Result<(), String> {
    own(&webview)?;
    off(move || app.state::<Personas>().right_give(&super::dir(), app.state::<PtyManager>().guard(), &machines::config_dir(), &project, &seen, marks, goes)).await
}

/// Holds from the next command of a session on.
#[tauri::command]
pub async fn persona_right_take(webview: Webview, app: AppHandle, project: ProjectId) -> Result<(), String> {
    own(&webview)?;
    off(move || app.state::<PtyManager>().guard().take(&project.to_string())).await
}

/// Ends what a persona set going, and that session is told nothing more by one. True: it had not begun.
#[tauri::command]
pub async fn persona_act_stop(webview: Webview, app: AppHandle, n: u64) -> Result<bool, String> {
    own(&webview)?;
    off(move || app.state::<Personas>().stop_act(&super::dir(), &app.state::<PtyManager>(), n)).await
}

/// Whether GitHub guards the main branch there. Only asks.
#[tauri::command]
pub async fn persona_right_main(webview: Webview, repo: String) -> Result<crate::prs::Main, String> {
    own(&webview)?;
    off(move || Ok(crate::prs::main_of(&repo))).await
}

/// Closes a kind of line that comes by itself, or opens it again.
#[tauri::command]
pub async fn persona_quiet(webview: Webview, personas: State<'_, Personas>, kind: String, on: bool) -> Result<(), String> {
    own(&webview)?;
    let personas = personas.inner().clone();
    off(move || personas.quiet(&super::dir(), &kind, on)).await
}

/// Deletes all that was counted.
#[tauri::command]
pub async fn persona_uncount(webview: Webview, personas: State<'_, Personas>) -> Result<(), String> {
    own(&webview)?;
    let personas = personas.inner().clone();
    off(move || personas.uncount(&super::dir())).await
}

/// Starts it, at a click.
#[tauri::command]
pub async fn persona_start(webview: Webview, personas: State<'_, Personas>, id: Id, cols: u16, rows: u16) -> Result<(), String> {
    own(&webview)?;
    let personas = personas.inner().clone();
    off(move || personas.start(&id, &super::dir(), &here()?, cols, rows)).await
}

/// Ends it and starts it anew, at a click. Words that wait go on waiting.
#[tauri::command]
pub async fn persona_again(webview: Webview, personas: State<'_, Personas>, id: Id, cols: u16, rows: u16) -> Result<(), String> {
    own(&webview)?;
    let personas = personas.inner().clone();
    off(move || personas.again(&id, &super::dir(), &here()?, cols, rows)).await
}

/// Goes to an account on which Claude asks the person something first, so that they can answer it there.
#[tauri::command]
pub async fn persona_answer(webview: Webview, personas: State<'_, Personas>, id: Id, account: String, cols: u16, rows: u16) -> Result<(), String> {
    own(&webview)?;
    let personas = personas.inner().clone();
    off(move || personas.answer(&id, &super::dir(), &here()?, &account, cols, rows)).await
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

// ---------------------------------------------------------------- the talk

/// Says something to it, and gives the number of the message. One that is asleep starts for it.
#[tauri::command]
pub async fn persona_say(webview: Webview, personas: State<'_, Personas>, id: Id, parts: Vec<Part>, about: Option<ProjectId>) -> Result<u64, String> {
    own(&webview)?;
    let personas = personas.inner().clone();
    off(move || personas.say(&id, &super::dir(), parts, about, here)).await
}

/// Takes back a message that has not gone out.
#[tauri::command]
pub async fn persona_unsay(webview: Webview, personas: State<'_, Personas>, id: Id, n: u64) -> Result<(), String> {
    own(&webview)?;
    let personas = personas.inner().clone();
    off(move || personas.take_back(&id, &super::dir(), n)).await
}

/// Sends a message that was held back.
#[tauri::command]
pub async fn persona_send(webview: Webview, personas: State<'_, Personas>, id: Id, n: u64) -> Result<(), String> {
    own(&webview)?;
    let personas = personas.inner().clone();
    off(move || personas.send(&id, &super::dir(), n, here)).await
}

/// Stops the answer under way.
#[tauri::command]
pub async fn persona_stop(webview: Webview, personas: State<'_, Personas>, id: Id) -> Result<(), String> {
    own(&webview)?;
    let personas = personas.inner().clone();
    off(move || personas.stop(&id, &super::dir())).await
}

/// "These are my words", about a part that was pasted.
#[tauri::command]
pub async fn persona_words(webview: Webview, personas: State<'_, Personas>, id: Id, n: u64, part: usize) -> Result<(), String> {
    own(&webview)?;
    let personas = personas.inner().clone();
    off(move || personas.own_words(&id, &super::dir(), n, part)).await
}

/// The last messages before one of them.
#[tauri::command]
pub async fn persona_talk(webview: Webview, personas: State<'_, Personas>, id: Id, before: Option<u64>, count: usize) -> Result<Page, String> {
    own(&webview)?;
    let personas = personas.inner().clone();
    off(move || personas.page(&id, &super::dir(), before, count)).await
}

/// Tells this page of every change in the talk. Only it hears of them.
#[tauri::command]
pub async fn persona_watch(webview: Webview, personas: State<'_, Personas>, id: Id, on_event: Channel<Event>) -> Result<(), String> {
    own(&webview)?;
    let personas = personas.inner().clone();
    off(move || personas.watch_talk(&id, &super::dir(), Box::new(move |e| drop(on_event.send(e))))).await
}

// ---------------------------------------------------------------- what it knows

/// Its notes, and the messages with these words. One page of them, before this one.
#[tauri::command]
pub async fn persona_known(webview: Webview, personas: State<'_, Personas>, id: Id, words: String, before: Option<u64>, count: usize) -> Result<Known, String> {
    own(&webview)?;
    let personas = personas.inner().clone();
    off(move || personas.known_to(&id, &super::dir(), &words, before, count)).await
}

/// The person keeps a note, takes it back or uses it again.
#[tauri::command]
pub async fn persona_note(webview: Webview, personas: State<'_, Personas>, id: Id, note: String, what: Act) -> Result<(), String> {
    own(&webview)?;
    let personas = personas.inner().clone();
    off(move || personas.change_note(&id, &super::dir(), &note, what)).await
}

/// What would go with a message, and what stays. Changes nothing.
#[tauri::command]
pub async fn persona_goes(webview: Webview, personas: State<'_, Personas>, id: Id, n: u64) -> Result<Goes, String> {
    own(&webview)?;
    let personas = personas.inner().clone();
    off(move || personas.goes(&id, &super::dir(), n, &here()?)).await
}

/// Forgets a message with its answer. `at`: when it was said.
#[tauri::command]
pub async fn persona_forget(webview: Webview, personas: State<'_, Personas>, id: Id, n: u64, at: u64) -> Result<Goes, String> {
    own(&webview)?;
    let personas = personas.inner().clone();
    off(move || personas.forget(&id, &super::dir(), n, at, &here()?)).await
}

/// Forgets a note.
#[tauri::command]
pub async fn persona_forget_note(webview: Webview, personas: State<'_, Personas>, id: Id, note: String) -> Result<(), String> {
    own(&webview)?;
    let personas = personas.inner().clone();
    off(move || personas.forget_note(&id, &super::dir(), &note)).await
}

/// Ends the conversation that Claude has. The next message begins a new one.
#[tauri::command]
pub async fn persona_anew(webview: Webview, personas: State<'_, Personas>, id: Id) -> Result<(), String> {
    own(&webview)?;
    let personas = personas.inner().clone();
    off(move || personas.anew(&id, &super::dir())).await
}

// ---------------------------------------------------------------- what the person sets

/// The switch. On starts nothing; off ends it at once.
#[tauri::command]
pub async fn persona_switch(webview: Webview, personas: State<'_, Personas>, on: bool) -> Result<(), String> {
    own(&webview)?;
    let personas = personas.inner().clone();
    off(move || personas.switch(&super::dir(), on)).await
}

/// A file that somebody changed: it counts from now on, or what counted before is put back.
#[tauri::command]
pub async fn persona_accept(webview: Webview, personas: State<'_, Personas>, file: String, sha: String, take: bool) -> Result<(), String> {
    own(&webview)?;
    let personas = personas.inner().clone();
    off(move || personas.accept_changed(&super::dir(), &file, &sha, take)).await
}

/// The person changes the list, and gets it back.
#[tauri::command]
pub async fn persona_list(webview: Webview, personas: State<'_, Personas>, id: Id, op: Do, items: Vec<Named>) -> Result<serde_json::Value, String> {
    own(&webview)?;
    let personas = personas.inner().clone();
    off(move || personas.change_list(&id, &super::dir(), op, &items)).await
}
