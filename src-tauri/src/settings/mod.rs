//! `tether settings`: Tether's settings in a terminal and for the person's other computers. The window has them
//! from the same table, `src/settings/table.json`.
//!
//! Nothing that gives rights or lets somebody in is ever set here or kept in `own-settings.json`: what a persona may
//! do, permissions, pairing, sign-ins, Telegram, accounts that go on for each other. Sessions run commands too. Such
//! a thing is only shown, with where it is done, and a test holds the list of names.

mod console;
mod list;
mod said;

use std::collections::{BTreeMap, HashSet};
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime};

use iroh::EndpointId;
use serde::de::{DeserializeOwned, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};

use crate::own::{Own, HERE};
use crate::peer::store::{write_private, Store};
use crate::pty::PtyManager;
use crate::unseen::{is_unseen, visible};
use crate::{autostart, cli, lent, machines, own, peer, profiles, remote, sessions, talk, update};

use said::{Text, Word};

/// As the window has them, in this order.
const PARTS: [(&str, &str); 8] = [
    ("look", "Look"),
    ("keys", "Keys"),
    ("attention", "Attention"),
    ("sessions", "Sessions"),
    ("accounts", "Accounts"),
    ("machines", "Machines"),
    ("apps", "Apps"),
    ("about", "About"),
];
const WINDOW: bool = cfg!(feature = "gui");
const MAC: bool = cfg!(target_os = "macos");
/// Longer than another computer takes to be found.
const ANSWER: Duration = Duration::from_secs(20);
/// The changes that other computers made here: the newest, each of one line.
const NOTES: usize = 20;
const NOTE_LONG: usize = 160;
/// Nobody types a longer name or value.
const LONGEST: usize = 200;

#[derive(Deserialize)]
struct Choice {
    word: String,
    name: Option<String>,
    at: (String, String),
    usual: String,
    /// A server without a window has it too.
    #[serde(default)]
    everywhere: bool,
    /// Changed on the device itself only.
    #[serde(default)]
    near: bool,
    /// What another computer is asked before it changes to this.
    #[serde(default)]
    ask: BTreeMap<String, String>,
    /// The word for it, how it is kept, how it is said.
    to: Vec<(String, Value, String)>,
}

#[derive(Deserialize)]
struct Show {
    word: String,
    #[serde(rename = "where")]
    place: String,
    #[serde(default)]
    everywhere: bool,
}

#[derive(Deserialize)]
struct Row {
    part: String,
    name: String,
    #[serde(default)]
    mac: bool,
    #[serde(default, rename = "notMac")]
    not_mac: bool,
    #[serde(default)]
    also: String,
    #[serde(default)]
    set: Vec<Choice>,
    show: Option<Show>,
}

/// The rows in the order of the file, which is that of the window.
struct Table(Vec<Row>);

impl Row {
    fn is_here(&self, everywhere: bool) -> bool {
        (everywhere || WINDOW) && (!self.mac || MAC) && !(self.not_mac && MAC)
    }
}

impl<'de> Deserialize<'de> for Table {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Table, D::Error> {
        struct Rows;
        impl<'de> Visitor<'de> for Rows {
            type Value = Table;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("the settings by their ids")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Table, A::Error> {
                let mut all = Vec::new();
                while let Some((_, row)) = map.next_entry::<String, Row>()? {
                    all.push(row);
                }
                Ok(Table(all))
            }
        }
        d.deserialize_map(Rows)
    }
}

fn table() -> &'static [Row] {
    static TABLE: OnceLock<Table> = OnceLock::new();
    &TABLE.get_or_init(|| serde_json::from_str(include_str!("../../../src/settings/table.json")).expect("the table of the settings")).0
}

fn choices() -> impl Iterator<Item = &'static Choice> {
    table().iter().flat_map(|r| &r.set)
}

/// Kept as what is for one device alone; the system is told too.
const SERVICE: &str = "service";

/// Whether the file may hold this for one device alone. Null takes it away.
pub(crate) fn fits(key: &str, value: &Value) -> bool {
    choices().any(|c| (c.at.0 == HERE || c.at.0 == SERVICE) && c.at.1 == key && (value.is_null() || c.to.iter().any(|(_, v, _)| v == value)))
}

// ---------------------------------------------------------------- one device

/// One setting as a device shows it. Another one, older or newer, shows what it hears.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    pub word: Word,
    pub name: Text,
    pub part: Text,
    /// What it is set to, as a word; empty for one that is only shown.
    pub value: Word,
    /// How that is said.
    pub now: Text,
    pub usual: Word,
    /// What it can be: the word, and how it is said. Nothing: it is only shown.
    pub to: Vec<(Word, Text)>,
    /// Where it is done, for one that is only shown.
    #[serde(rename = "where")]
    pub place: Text,
    /// It is also found by these words.
    pub also: Text,
}

/// A change that another computer made here.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub at: u64,
    pub text: Text,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Listed {
    pub device: Text,
    pub settings: Vec<Item>,
    pub changes: Vec<Note>,
    /// What the person should know first.
    pub note: Text,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Done {
    pub word: Word,
    pub name: Text,
    pub before: Text,
    pub now: Text,
    /// What follows from it.
    pub note: Text,
    /// Nothing was changed yet: the person has to say yes to this first.
    pub ask: Text,
}

/// What one computer asks of another.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase")]
pub enum Step {
    List,
    Set {
        word: Word,
        to: Word,
        /// The person has said yes to what was asked.
        #[serde(default)]
        sure: bool,
    },
}

fn some(n: usize, one: &str, names: Vec<String>) -> String {
    match n {
        0 => "none".into(),
        n => format!("{n} {one}{}{}", if n == 1 { "" } else { "s" }, if names.is_empty() { String::new() } else { format!(": {}", names.join(", ")) }),
    }
}

/// What can be said of one that is only shown.
fn shown(word: &str, dir: &Path) -> String {
    match word {
        "version" => {
            let new = update::waiting().map(|v| format!(", and {v} is there")).unwrap_or_default();
            format!("{}{new}", env!("CARGO_PKG_VERSION"))
        }
        "accounts" => {
            let all: Vec<String> = profiles::profile_dirs("local").unwrap_or_default().into_iter().map(|d| d.name).collect();
            some(all.len(), "account", all)
        }
        "switch-at-limit" => match machines::load_config_or_default().switching.iter().filter(|s| s.len() > 1).count() {
            0 => "off".into(),
            n => some(n, "combination", Vec::new()),
        },
        "machines" => {
            let all: Vec<String> = Store::open(dir).map(|s| s.all()).unwrap_or_default().into_iter().map(|p| p.name).collect();
            some(all.len(), "machine", all)
        }
        _ => String::new(),
    }
}

/// `far`: another computer asks, which cannot change all of them.
fn listed(own: &Own, dir: &Path, far: bool, mend: bool) -> Result<Listed, String> {
    let (kept, share, damaged) = own.now(mend)?;
    let mut settings = Vec::new();
    for r in table() {
        for c in r.set.iter().filter(|c| r.is_here(c.everywhere)) {
            let v = value(c, &kept, share);
            let near = far && c.near;
            let (word, _, text) = word_of(c, &v);
            settings.push(Item {
                word: Word::new(&c.word),
                name: Text::new(c.name.as_ref().unwrap_or(&r.name)),
                part: Text::new(&r.part),
                value: Word::new(word),
                now: if c.at.0 == SERVICE && v != json!(false) && not_started(dir) { Text::new("on, but this system does not start it") } else { Text::new(text) },
                usual: Word::new(&c.usual),
                to: if near { Vec::new() } else { c.to.iter().map(|(w, _, t)| (Word::new(w), Text::new(t))).collect() },
                place: Text::new(if near { "on that device itself" } else { "" }),
                also: Text::new(&r.also),
            });
        }
        if let Some(s) = r.show.as_ref().filter(|s| r.is_here(s.everywhere)) {
            settings.push(Item { word: Word::new(&s.word), name: Text::new(&r.name), part: Text::new(&r.part), now: Text::new(&shown(&s.word, dir)), place: Text::new(&s.place), also: Text::new(&r.also), ..Item::default() });
        }
    }
    let note = damaged.map(|to| format!("The settings could not be read, so all are as usual again. The damaged file was kept as {to}.")).unwrap_or_default();
    Ok(Listed { device: Text::new(&machines::local_label()), settings, changes: notes(dir), note: Text::new(&note) })
}

/// The service runs, and nothing would start it again.
fn not_started(dir: &Path) -> bool {
    autostart::when() == autostart::When::Never && cli::service_runs(dir)
}

fn value(c: &Choice, kept: impl Fn(&str, &str) -> Value, share: bool) -> Value {
    match c.at.0.as_str() {
        "share" => share.into(),
        "config" => talk::is_on().into(),
        SERVICE => kept(HERE, &c.at.1),
        home => kept(home, &c.at.1),
    }
}

/// How a value is said; as usual where nothing is set, or something that this one does not know.
fn word_of<'a>(c: &'a Choice, v: &Value) -> &'a (String, Value, String) {
    c.to.iter().find(|(_, x, _)| x == v).or_else(|| c.to.iter().find(|(w, ..)| *w == c.usual)).expect("the usual one is there")
}

/// One that is on unless the person has said no, for those who only ask. Also when the file cannot be read.
fn is_on(key: &str) -> bool {
    own::here().now(false).map_or(true, |(kept, ..)| kept(HERE, key) != json!(false))
}

/// Tether changes to a new version by itself.
pub(crate) fn updates_alone() -> bool {
    is_on("updates")
}

/// The service starts with the computer.
pub(crate) fn starts() -> bool {
    is_on("starts")
}

/// Where a change comes from another computer: its name.
fn set(own: &Own, dir: &Path, word: &Word, to: &Word, from: Option<&Text>, sure: bool, mend: bool) -> Result<Done, String> {
    let there = || table().iter().flat_map(|r| r.set.iter().map(move |c| (r, c))).filter(|(r, c)| r.is_here(c.everywhere));
    let (r, c) = there().find(|(_, c)| word.is(&c.word)).ok_or_else(|| format!("{word} cannot be set here."))?;
    if c.near && from.is_some() {
        return Err("This is changed on that device itself.".into());
    }
    let (_, v, now) = c.to.iter().find(|(w, ..)| to.is(w)).ok_or_else(|| format!("{word} cannot be {to}."))?;
    let (kept, share, _) = own.now(mend)?;
    let had = value(c, kept, share);
    let ask = c.ask.get(&word_of(c, v).0).filter(|_| had != *v);
    if let Some(ask) = ask.filter(|_| from.is_some() && !sure) {
        return Ok(Done { word: word.clone(), name: Text::new(c.name.as_ref().unwrap_or(&r.name)), ask: Text::new(ask), ..Done::default() });
    }
    own.made()?;
    let was = match c.at.0.as_str() {
        "share" => own.share_and(*v == json!(true))?.into(),
        "config" => {
            let was = talk::is_on();
            talk::switch(*v == json!(true))?;
            was.into()
        }
        SERVICE => {
            let was = own.set(HERE, &c.at.1, v.clone())?;
            if let Err(e) = autostart::at_start(*v == json!(true)) {
                own.set(HERE, &c.at.1, was)?;
                return Err(e);
            }
            was
        }
        home => own.set(home, &c.at.1, v.clone())?,
    };
    let before = word_of(c, &was).2.clone();
    let name = c.name.as_ref().unwrap_or(&r.name).clone();
    if let Some(from) = from.filter(|_| before != *now) {
        if let Err(e) = note(own, dir, &format!("{name} changed to {now} from {from}")) {
            eprintln!("a change of the settings from {from} could not be noted: {e}");
        }
    }
    let note = if c.at.0 == "share" && *v == json!(true) { "Names of sessions, archive, project buttons and theme become the same on your computers that say yes too." } else { ask.map_or("", String::as_str) };
    Ok(Done { word: word.clone(), name: Text::new(&name), before: Text::new(&before), now: Text::new(now), note: Text::new(note), ask: Text::default() })
}

fn notes_file(dir: &Path) -> PathBuf {
    dir.join("settings-from-afar.json")
}

/// What other computers changed here, the newest last.
fn notes(dir: &Path) -> Vec<Note> {
    std::fs::read(notes_file(dir)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn note(own: &Own, dir: &Path, text: &str) -> Result<(), String> {
    let _turn = own.turn()?;
    let mut all = notes(dir);
    // Each has a time of its own, so that a window knows which it has said.
    let at = crate::shelf::now().max(all.last().map_or(0, |n| n.at + 1));
    all.push(Note { at, text: Text::new(&text.chars().take(NOTE_LONG).collect::<String>()) });
    all.drain(..all.len().saturating_sub(NOTES));
    write_private(&notes_file(dir), &serde_json::to_vec(&all).map_err(|e| e.to_string())?)
}

/// Another one after each change of what is shown here.
#[allow(clippy::type_complexity)]
pub(crate) fn stamp() -> [Option<(SystemTime, u64)>; 3] {
    let dir = machines::config_dir();
    [own::here().path(), machines::config_path(), notes_file(&dir)].map(|p| own::stamp(&p))
}

/// Another computer asks. It is one of the person's own, which may do everything here anyway; a server is none.
pub fn answer(from: &EndpointId, step: Step) -> Result<Value, String> {
    serve(own::here(), &machines::config_dir(), from, step)
}

fn serve(own: &Own, dir: &Path, from: &EndpointId, step: Step) -> Result<Value, String> {
    let peer = Store::open(dir)?.get(from).filter(|p| p.controls_me && !p.server).ok_or("Only the person's own computers may do that here, and no server.")?;
    let said = match step {
        Step::List => serde_json::to_value(listed(own, dir, true, !WINDOW)?),
        Step::Set { word, to, sure } => serde_json::to_value(set(own, dir, &word, &to, Some(&Text::new(&peer.name)), sure, !WINDOW)?),
    };
    said.map_err(|e| e.to_string())
}

// ---------------------------------------------------------------- another device

/// Asks another computer, in the process that is online or through it. What comes back is clean, see `said`.
fn ask<T: DeserializeOwned>(name: &str, step: &Step) -> Result<T, String> {
    let dir = machines::config_dir();
    let store = Arc::new(Store::open(&dir)?);
    let p = cli::find(&store, name)?;
    let name = Text::new(&p.name);
    if !p.i_control {
        return Err(format!("{name} controls this machine, not the other way round. Pair the two again to change that."));
    }
    let params = json!(step);
    let said = match cli::online_lock(&dir)? {
        Some(_held) => cli::runtime()?.block_on(async {
            let net = cli::silent(&dir, store).await?;
            let said = net.call(p.id, METHOD, params, ANSWER).await;
            net.stop().await;
            said
        }),
        None => carry(&dir, None, &json!({ "op": OP, "to": peer::machine_id(&p.id), "step": params }))
            .ok_or("The Tether that is online on this machine does not answer. It may be an older one: close it and open it again.")?
            .and_then(|text| serde_json::from_str(&text).map_err(|e| e.to_string())),
    };
    arrived(&name, said)
}

/// The one way in for what another device says.
fn arrived<T: DeserializeOwned>(name: &Text, said: Result<Value, String>) -> Result<T, String> {
    said.and_then(|v| serde_json::from_value(v).map_err(|_| peer::service::OTHER_VERSION.into())).map_err(|e| in_words(name, &e).to_string())
}

const METHOD: &str = "settings_step";
const OP: &str = "settings";

fn in_words(name: &Text, e: &str) -> Text {
    if e.contains(METHOD) || e == peer::service::OTHER_VERSION {
        return Text::new(&format!("The Tether on {name} is an older one, and its settings cannot be reached from here. Update it there: `tether update` in a terminal, or Check for Updates in its menu."));
    }
    Text::new(&format!("{name}: {e}"))
}

/// Asks the Tether that is online on this machine. It listens in one of these places.
fn carry(dir: &Path, tab: Option<String>, what: &Value) -> Option<Result<String, String>> {
    let said = [dir.to_path_buf(), dir.join(lent::PLACE), dir.join(lent::ALONE)].into_iter().filter_map(|d| crate::room::carry(&d, tab.clone(), what.clone()));
    let mut wrong = None;
    for (text, is_wrong) in said {
        if !is_wrong {
            return Some(Ok(text));
        }
        // One that is not online says so, and another one is asked.
        wrong.get_or_insert(Err(text));
    }
    wrong
}

fn runs_claude(ptys: &PtyManager, tab: Option<&str>) -> bool {
    tab.and_then(|t| ptys.note(t)).is_some_and(|n| crate::pty::claude_title(&n).is_some())
}

/// The other end of `carry`. None when it is something else that is asked.
pub fn take(ptys: &PtyManager, tab: Option<&str>, what: &Value) -> Option<(String, bool)> {
    if what["op"] != OP {
        return None;
    }
    let Some(to) = what["to"].as_str() else {
        return Some((if runs_claude(ptys, tab) { "claude" } else { "" }.into(), false));
    };
    let said = match serde_json::from_value::<Step>(what["step"].clone()) {
        Err(_) => Err("no such step".into()),
        Ok(Step::Set { .. }) if runs_claude(ptys, tab) => Err(IN_CLAUDE.into()),
        Ok(step) => peer::ask_within::<Value>(to, METHOD, json!(step), ANSWER).unwrap_or_else(|| Err("not a paired machine".into())),
    };
    Some(match said {
        Ok(v) => (v.to_string(), false),
        Err(e) => (e, true),
    })
}

// ---------------------------------------------------------------- the command

const IN_CLAUDE: &str = "This runs in a Claude session, so nothing is changed. Type it in a terminal of your own, or tell the session what you want: it uses Tether's window for that.";
const USAGE: &str = "\
  tether settings                    all of them; in a terminal a list to walk through
  tether settings <name>             what it is set to, and what it can be
  tether settings <name> <value>     change it
  --on <device>                      the same for a paired computer or server
  --json                             for programs
  --yes                              do not ask first";

/// Whether a Claude has called this: by what it gives its programs, by the processes above, or by the tab.
fn in_claude(dir: &Path) -> bool {
    let has = |name: &str| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    if has("CLAUDE_PROJECT_DIR") || has("CLAUDECODE") {
        return true;
    }
    let running: HashSet<u32> = sessions::running_here().into_iter().map(|(pid, _)| pid).collect();
    let mut pid = std::process::id();
    for _ in 0..64 {
        match remote::parent_pid(pid) {
            Some(p) if p > 1 && p != pid => pid = p,
            _ => break,
        }
        if running.contains(&pid) || program_of(pid).is_some_and(|p| is_claude(&p)) {
            return true;
        }
    }
    let tab = std::env::var(crate::ask::TAB).ok().filter(|t| !t.is_empty());
    tab.is_some_and(|t| matches!(carry(dir, Some(t), &json!({ "op": OP })), Some(Ok(said)) if said == "claude"))
}

/// `claude`, or a version of it as its installer lays them down: `claude/versions/2.1.3`.
fn is_claude(program: &Path) -> bool {
    let name = |p: Option<&Path>| p.and_then(Path::file_name).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let versions = program.parent();
    program.file_stem().is_some_and(|n| n == "claude") || (name(versions) == "versions" && name(versions.and_then(Path::parent)) == "claude")
}

#[cfg(target_os = "macos")]
fn program_of(pid: u32) -> Option<PathBuf> {
    let mut path = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: the kernel writes at most as many bytes as it is told.
    let n = unsafe { libc::proc_pidpath(pid as libc::c_int, path.as_mut_ptr().cast(), path.len() as u32) };
    (n > 0).then(|| PathBuf::from(String::from_utf8_lossy(&path[..n as usize]).into_owned()))
}
#[cfg(target_os = "linux")]
fn program_of(pid: u32) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/exe")).ok()
}
#[cfg(windows)]
use crate::os::program_of;

/// Whose settings these are.
struct Whose<'a> {
    on: Option<&'a str>,
    /// A damaged file is put aside and said, where no window does it.
    mend: bool,
}

impl Whose<'_> {
    fn list(&self) -> Result<Listed, String> {
        match self.on {
            Some(name) => ask(name, &Step::List),
            None => listed(own::here(), &machines::config_dir(), false, self.mend),
        }
    }

    fn set(&self, word: &Word, to: &Word, sure: bool) -> Result<Done, String> {
        match self.on {
            Some(name) => ask(name, &Step::Set { word: word.clone(), to: to.clone(), sure }),
            None => set(own::here(), &machines::config_dir(), word, to, None, sure, self.mend),
        }
    }
}

/// `tether settings …`
pub fn run(words: &[&str]) -> Result<(), String> {
    // Also what was typed comes back in it.
    command(words).map_err(|e| visible(&e))
}

fn command(words: &[&str]) -> Result<(), String> {
    let (mut on, mut json, mut yes, mut rest) = (None, false, false, Vec::new());
    let mut words = words.iter();
    while let Some(w) = words.next() {
        match *w {
            "--on" => on = Some(*words.next().ok_or("--on needs the name of a device, as `tether status` shows it.")?),
            "--json" => json = true,
            "--yes" => yes = true,
            "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(());
            }
            // A step down is no option.
            w if w.starts_with("--") => return Err(format!("no such option: {w}\n{USAGE}")),
            w => rest.push(w),
        }
    }
    let dir = machines::config_dir();
    let claude = in_claude(&dir);
    let whose = Whose { on, mend: !WINDOW && !claude };
    if rest.is_empty() && !json && !claude && std::io::stdin().is_terminal() && std::io::stdout().is_terminal() {
        if let Some(console) = console::Console::open() {
            return list::walk(&whose, console);
        }
    }
    let all = whose.list()?;
    if !all.note.is_empty() {
        eprintln!("{}", all.note);
    }
    let Some((name, to)) = rest.split_first() else {
        if json {
            println!("{}", pretty(&all)?);
        } else {
            print!("{}", as_text(&all));
        }
        return Ok(());
    };
    let item = find(&all.settings, name)?;
    if to.is_empty() {
        if json {
            println!("{}", pretty(item)?);
        } else {
            print!("{}", about(item, on));
        }
        return Ok(());
    }
    if item.to.is_empty() {
        return Err(format!("{} is not changed with this command.{}", item.name, place(item)));
    }
    let to = choose(item, &to.join(" "))?;
    if claude {
        return Err(IN_CLAUDE.into());
    }
    let mut done = whose.set(&item.word, &to, yes)?;
    if !done.ask.is_empty() {
        if json || !std::io::stdin().is_terminal() {
            return Err(format!("{} Nothing was changed. To do it all the same, add --yes", done.ask));
        }
        println!("{} Do it? [y/N]", done.ask);
        let mut said = String::new();
        std::io::stdin().read_line(&mut said).map_err(|e| e.to_string())?;
        if !matches!(said.trim(), "y" | "Y" | "yes") {
            println!("Nothing was changed.");
            return Ok(());
        }
        done = whose.set(&item.word, &to, true)?;
    }
    if json {
        println!("{}", pretty(&done)?);
    } else {
        println!("{}", said(&done, on.map(|_| &all.device)));
    }
    Ok(())
}

fn pretty(v: &impl Serialize) -> Result<String, String> {
    let text = serde_json::to_string_pretty(v).map_err(|e| e.to_string())?;
    // JSON lets much through that a terminal acts on. What nobody sees stands only inside of strings.
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if is_unseen(c) {
            out.extend(c.encode_utf16(&mut [0; 2]).iter().map(|u| format!("\\u{u:04x}")));
        } else {
            out.push(c);
        }
    }
    Ok(out)
}

fn place(i: &Item) -> String {
    if i.place.is_empty() { String::new() } else { format!(" Where it is done: {}.", i.place) }
}

fn said(d: &Done, device: Option<&Text>) -> String {
    let on = device.map(|d| format!(" on {d}")).unwrap_or_default();
    let Done { name, now, before, .. } = d;
    let first = if now == before { format!("{name}{on} is {now} already.") } else { format!("{name}{on} is now: {now}. Before: {before}.") };
    if d.note.is_empty() { first } else { format!("{first}\n{}", d.note) }
}

/// What is there, one below the other, for a file or a screen reader.
fn as_text(all: &Listed) -> String {
    let mut out = format!("Settings of {}\n", all.device);
    let wide = all.settings.iter().map(|i| i.word.to_string().chars().count()).max().unwrap_or_default().min(40);
    for (part, title) in parts(all) {
        out += &format!("\n{title}\n");
        for i in all.settings.iter().filter(|i| i.part == part) {
            let far = if i.place.is_empty() { String::new() } else { format!("({})", i.place) };
            out += format!("  {:wide$}  {} {far}", i.word, i.now).trim_end();
            out.push('\n');
        }
    }
    if !all.changes.is_empty() {
        out += "\nChanged by other computers\n";
        for n in all.changes.iter().rev().take(5) {
            out += &format!("  {}\n", n.text);
        }
    }
    out
}

/// The parts that have something, in the order of the window; one that only a newer Tether knows goes last.
fn parts(all: &Listed) -> Vec<(Text, Text)> {
    let mut out: Vec<(Text, Text)> = PARTS.iter().map(|(id, name)| (Text::new(id), Text::new(name))).filter(|(id, _)| all.settings.iter().any(|i| i.part == *id)).collect();
    for i in &all.settings {
        if !out.iter().any(|(id, _)| *id == i.part) {
            out.push((i.part.clone(), i.part.clone()));
        }
    }
    out
}

fn about(i: &Item, on: Option<&str>) -> String {
    let mut out = i.name.to_string();
    if !i.now.is_empty() {
        out += &format!(": {}", i.now);
    }
    out.push('\n');
    if i.to.is_empty() {
        let place = place(i);
        return if place.is_empty() { out } else { out + place.trim_start() + "\n" };
    }
    let wide = i.to.iter().map(|(w, _)| w.to_string().chars().count()).max().unwrap_or_default().min(40);
    for (w, text) in &i.to {
        let mark = if *w == i.value { "*" } else { " " };
        let more = [(!w.is(&plain(text))).then(|| text.to_string()), (*w == i.usual).then(|| "(usual)".into())].into_iter().flatten().collect::<Vec<_>>().join(" ");
        out += format!("{mark} {w:wide$}  {more}").trim_end();
        out.push('\n');
    }
    let on = on.map(|d| format!(" --on \"{}\"", Text::new(d))).unwrap_or_default();
    out + &format!("Change it: tether settings {} <value>{on}\n", i.word)
}

/// As somebody types it.
fn plain(text: &str) -> String {
    text.trim().to_lowercase().replace([' ', '_'], "-").trim_end_matches('%').into()
}

/// How many letters have to change to make one of the other.
fn apart(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut before = std::mem::replace(&mut row[0], i + 1);
        for (j, y) in b.iter().enumerate() {
            let next = (before + usize::from(x != *y)).min(row[j] + 1).min(row[j + 1] + 1);
            before = std::mem::replace(&mut row[j + 1], next);
        }
    }
    row[b.len()]
}

/// The one of these that somebody may have meant.
fn meant<'a>(typed: &str, all: impl Iterator<Item = &'a Word>) -> Option<&'a Word> {
    let far = |w: &Word| apart(typed, &w.to_string());
    all.filter(|w| far(w) <= 1 + w.to_string().chars().count().min(typed.chars().count()) / 4).min_by_key(|w| far(w))
}

fn find<'a>(all: &'a [Item], typed: &str) -> Result<&'a Item, String> {
    let name = plain(typed.get(..LONGEST).unwrap_or(typed));
    if let Some(i) = all.iter().find(|i| i.word.is(&name) || plain(&i.name) == name) {
        return Ok(i);
    }
    let near = meant(&name, all.iter().map(|i| &i.word))
        .or_else(|| all.iter().find(|i| name.len() > 2 && (i.word.to_string().split('-').any(|w| w == name) || i.also.split(' ').any(|w| w == name))).map(|i| &i.word));
    let typed = Text::new(typed);
    Err(match near {
        Some(w) => format!("There is no setting {typed}. Did you mean {w}?"),
        None => format!("There is no setting {typed}. All of them: tether settings"),
    })
}

/// The word for what was typed: itself, or how it is said.
fn choose(i: &Item, typed: &str) -> Result<Word, String> {
    let to = plain(typed.get(..LONGEST).unwrap_or(typed));
    if let Some((w, _)) = i.to.iter().find(|(w, text)| w.is(&to) || plain(text) == to) {
        return Ok(w.clone());
    }
    let near = meant(&to, i.to.iter().map(|(w, _)| w)).map(|w| format!(" Did you mean {w}?")).unwrap_or_default();
    Err(format!("{} cannot be {}.{near} It can be: {}", i.name, Text::new(typed), i.to.iter().map(|(w, _)| w.to_string()).collect::<Vec<_>>().join(", ")))
}

#[cfg(feature = "gui")]
pub mod commands {
    use super::*;

    /// Of a paired device: what it says itself, now.
    #[tauri::command]
    pub async fn settings_of(machine: String) -> Result<Listed, String> {
        blocking(move || of(&machine, &Step::List)).await
    }

    /// `sure`: the person has said yes to what was asked. Without a machine it is this one.
    #[tauri::command]
    pub async fn settings_set(machine: Option<String>, word: Word, to: Word, sure: bool) -> Result<Done, String> {
        blocking(move || match machine {
            Some(machine) => of(&machine, &Step::Set { word, to, sure }),
            None => Whose { on: None, mend: false }.set(&word, &to, sure),
        })
        .await
    }

    async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
        tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
    }

    fn of<T: DeserializeOwned>(machine: &str, step: &Step) -> Result<T, String> {
        let known = Store::open(&machines::config_dir())?.all().into_iter().find(|p| peer::machine_id(&p.id) == machine);
        let name = Text::new(&known.ok_or("This device is not paired any more.")?.name);
        arrived(&name, peer::ask_within(machine, METHOD, json!(step), ANSWER).unwrap_or_else(|| Err("not a paired machine".into())))
    }

    /// What other computers changed here, for the last messages of the window.
    #[tauri::command]
    pub async fn settings_changes() -> Vec<Note> {
        notes(&machines::config_dir())
    }
}

#[cfg(test)]
mod tests;
