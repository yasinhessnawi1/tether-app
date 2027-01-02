//! Moves a session to another machine: the project it works in, and the conversation.
//!
//! This machine leads. Each side only does the small steps below, on its own disk. Everything
//! is carried over first and lies aside there; only then is the project unpacked, and the
//! conversation goes last, because it is what makes the session appear.
//!
//! A conversation only grows. When one is there already, from an earlier move, it must be how
//! this one begins, and what is new is added at its end. So a file that several accounts share
//! stays one file, and two that went different ways are never mixed.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::parcel::{self, Label, State};
use crate::{machines, os, peer, plain, profiles, remote, sessions, switch, util};

const PART: u64 = 4 * 1024 * 1024;
/// What a move that broke off left behind is cleared by the next one after this time.
const STALE: Duration = Duration::from_secs(24 * 3600);
/// Packing a large project takes long, and so does a part over a slow line.
const WAIT: Duration = Duration::from_secs(30 * 60);

/// Moves led from here, and steps of others that are worked on here.
static RUNNING: AtomicUsize = AtomicUsize::new(0);

struct Busy;

impl Busy {
    fn new() -> Busy {
        RUNNING.fetch_add(1, Ordering::SeqCst);
        Busy
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        RUNNING.fetch_sub(1, Ordering::SeqCst);
    }
}

/// A Tether that ended now would leave a project half laid.
pub fn running() -> usize {
    RUNNING.load(Ordering::SeqCst)
}

/// Waits until nothing is moved, but no longer than this.
pub fn wait(most: Duration) {
    let begun = std::time::Instant::now();
    while running() > 0 && begun.elapsed() < most {
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Step {
    /// Nobody works in this conversation.
    Rest { id: String },
    /// `parcel::ready`.
    Ready { dir: String },
    /// What the project is now; None when it cannot be said.
    State { dir: String },
    Pack { key: String, dir: String, known: Option<String> },
    /// The project has gone from here, and was this.
    Sent { dir: String, state: State },
    /// How long a file is, and the sum over its first `upto` bytes.
    Sum { path: String, upto: Option<u64> },
    /// Where the conversation belongs, and what of it is there. `must`: the folder has to exist.
    Place { config: String, dir: String, id: String, must: bool },
    /// What belongs to the conversation beside it.
    Beside { transcript: String },
    Part { path: String, at: u64 },
    Put { key: String, name: String, at: u64, data: String },
    Unpack { key: String, label: Label, dir: String },
    /// Adds the staged end to the conversation, which has `had` bytes, and shares it with the
    /// account in `config`.
    Join { key: String, transcript: String, had: Option<u64>, config: String, dir: String },
    /// Puts staged files beside the conversation.
    Lay { key: String, transcript: String, names: Vec<String> },
    Clear { key: String },
    // For a folder without git. Steps of their own: a Tether that does not know them says so,
    // before anything has happened.
    /// `plain::is_plain`.
    IsPlain { dir: String },
    /// `plain::ready`.
    ReadyPlain { dir: String },
    PackPlain { key: String, dir: String, known: Option<String> },
    /// What a packed folder holds now.
    StatePlain { dir: String, base: Option<String> },
    UnpackPlain { key: String, label: plain::Label, dir: String },
    /// `before` of either kind of folder.
    Before { dir: String },
    // About a conversation that goes to another machine. See `Away`.
    /// Whether it went already, which is said once: whoever asks again means it.
    Leaves { id: String },
    /// It goes now, and is `size` long. False: another move has it. `key` tells the moves apart.
    Gone { id: String, transcript: String, size: u64, key: String },
    /// It has arrived.
    Went { id: String, key: String },
    /// It did not go after all.
    Stays { id: String, key: String },
    /// `parcel::left`.
    Left { dir: String },
    /// Whether a persona started this session. That goes along with it.
    Began { id: String },
    BeganByPersona { id: String },
}

#[derive(Debug, Serialize, Deserialize)]
struct Packed {
    path: String,
    size: u64,
    label: Label,
    state: State,
    left: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct PackedPlain {
    /// None: the other side has all of it.
    file: Option<(String, u64)>,
    label: plain::Label,
    left: Vec<String>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Sum {
    size: u64,
    sum: String,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Place {
    transcript: String,
    there: Option<Sum>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Extra {
    /// Below the conversation's own folder, with `/`.
    name: String,
    path: String,
    all: Sum,
}

fn at(p: &Path) -> impl Fn(std::io::Error) -> String + '_ {
    move |e| format!("{}: {e}", p.display())
}

fn plain_key(key: &str) -> Result<&str, String> {
    let ok = key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit());
    ok.then_some(key).ok_or_else(|| "This move is not known.".to_string())
}

/// `a/b.txt` below a folder, and never outside of it.
pub(crate) fn plain_name(name: &str) -> Result<&str, String> {
    let ok = !name.is_empty() && name.split('/').all(|p| !p.is_empty() && p != "." && p != ".." && !p.contains(['\\', ':', '\0']));
    ok.then_some(name).ok_or_else(|| format!("{name}: a file with this name cannot be moved"))
}

fn sum_of(path: &Path, upto: Option<u64>) -> Result<Sum, String> {
    let mut f = File::open(path).map_err(at(path))?;
    let size = f.metadata().map_err(at(path))?.len();
    let mut left = upto.unwrap_or(size);
    let mut hash = Sha256::new();
    let mut buf = vec![0; 1 << 16];
    while left > 0 {
        let n = f.read(&mut buf[..left.min(1 << 16) as usize]).map_err(at(path))?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
        left -= n as u64;
    }
    Ok(Sum { size, sum: hash.finalize().iter().map(|b| format!("{b:02x}")).collect() })
}

fn files_below(dir: &Path, name: &str, out: &mut Vec<Extra>) -> Result<(), String> {
    for f in std::fs::read_dir(dir).map_err(at(dir))? {
        let f = f.map_err(at(dir))?;
        let Ok(own) = f.file_name().into_string() else { continue };
        let name = if name.is_empty() { own } else { format!("{name}/{own}") };
        // Links are left out: what they show belongs to something else.
        let kind = f.file_type().map_err(at(dir))?;
        if kind.is_dir() {
            files_below(&f.path(), &name, out)?;
        } else if kind.is_file() {
            out.push(Extra { all: sum_of(&f.path(), None)?, path: f.path().to_string_lossy().into_owned(), name });
        }
    }
    Ok(())
}

/// The folder as Claude sees it, also when only a part of the path is there yet.
fn real(dir: &Path) -> PathBuf {
    let up = dir.ancestors().find_map(|a| Some((a, os::canonical(a).ok()?)));
    match up {
        Some((a, there)) => dir.strip_prefix(a).ok().filter(|r| !r.as_os_str().is_empty()).map_or(there.clone(), |rest| there.join(rest)),
        None => dir.to_path_buf(),
    }
}

fn sweep(aside: &Path) {
    let old = |m: std::fs::Metadata| m.modified().is_ok_and(|t| t.elapsed().is_ok_and(|e| e > STALE));
    for f in std::fs::read_dir(aside).into_iter().flatten().flatten().filter(|f| f.metadata().is_ok_and(old)) {
        let _ = std::fs::remove_dir_all(f.path());
    }
}

/// Where conversations went. Until something is said there, a conversation names only the
/// folder of the machine it comes from.
fn places_file() -> PathBuf {
    machines::config_dir().join("moved.json")
}

/// The folder a session came to, by the name Claude gives it.
pub fn came_to(folder: &str) -> Option<String> {
    let all: Vec<String> = serde_json::from_slice(&std::fs::read(places_file()).ok()?).ok()?;
    all.into_iter().find(|d| sessions::encode_cwd(d) == folder)
}

fn remember(dir: &Path) -> Result<(), String> {
    let dir = os::slashes(&real(dir).to_string_lossy());
    let mut all: Vec<String> = std::fs::read(places_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    all.retain(|d| *d != dir);
    all.insert(0, dir);
    all.truncate(500);
    peer::store::write_private(&places_file(), &serde_json::to_vec(&all).map_err(|e| e.to_string())?)
}

/// A conversation that went to another machine.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Away {
    /// Its file here, and how long that was.
    file: String,
    size: u64,
    /// The move that has it, and since when, in seconds since 1970. None: it has arrived. The one
    /// who leads may never get to say so, and then nobody here knows.
    by: Option<(String, u64)>,
}

impl Away {
    fn is_with(&self, key: &str) -> bool {
        self.by.as_ref().is_some_and(|(by, _)| by == key)
    }
}

type Gone = BTreeMap<String, Away>;
/// The last steps of a move take no longer, in seconds.
const LAST_STEPS: u64 = 120;
/// So long the one who leads tries to say how it ended, and how often.
const SAID_WITHIN: u64 = 600;
const SAY_AGAIN: u64 = 15;
/// Below Tether's own folder.
const GONE: &str = "moved.away.json";
const WENT: &str = "This session went to another machine and goes on there. Open it there, or move it back. \
                    To go on here all the same, open it once more; from then on the two go different ways.";
const PERHAPS: &str = "This session is on its way to another machine, or was when the connection broke: nobody has said here yet whether it arrived. \
                       Look there first. To go on here, open it once more.";
const LEFT_BEFORE: &str = "This session went to another machine and goes on there. Move it from there. \
                           To move the one that is still here all the same, start again; from then on the two go different ways.";
const NOT_KNOWN: &str = "The connection broke at the very end, and it is not known whether the session arrived. Look on the other machine first.";
const OTHER_AGE: &str = "The Tether on the other machine is older or newer than this one. Update both.";

/// Those that nobody has gone on with here since.
fn gone(config: &Path) -> Gone {
    let mut all: Gone = std::fs::read(config.join(GONE)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    all.retain(|_, a| std::fs::metadata(&a.file).is_ok_and(|m| m.len() == a.size));
    all
}

fn note_gone<T>(config: &Path, change: impl FnOnce(&mut Gone) -> T) -> Result<T, String> {
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = gone(config);
    let had = all.clone();
    let out = change(&mut all);
    if all != had {
        peer::store::write_private(&config.join(GONE), &serde_json::to_vec(&all).map_err(|e| e.to_string())?)?;
    }
    Ok(out)
}

fn since(then: u64) -> u64 {
    now().saturating_sub(then)
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Whether this session went to another machine, and nobody has gone on with it here.
pub fn went(id: &str) -> bool {
    gone(&machines::config_dir()).get(id).is_some_and(|a| a.by.is_none())
}

/// Whether a move has this session. Some(false): it is not to be expected any more that somebody
/// says how that ended.
pub fn on_its_way(id: &str) -> Option<bool> {
    let (_, then) = gone(&machines::config_dir()).remove(id)?.by?;
    Some(since(then) < SAID_WITHIN)
}

/// Asked before Claude starts with these arguments. A session that went to another machine is
/// refused once: whoever opens it again means it.
pub fn opens_here(args: &[String]) -> Result<(), String> {
    opens_in(&machines::config_dir(), args)
}

fn opens_in(config: &Path, args: &[String]) -> Result<(), String> {
    let Some(id) = remote::resumed_id(args) else { return Ok(()) };
    match note_gone(config, |all| all.remove(id))? {
        None => Ok(()),
        Some(a) => Err(if a.by.is_some() { PERHAPS } else { WENT }.into()),
    }
}

/// What of this machine a step needs beyond the files it is told of.
struct Machine<'a> {
    /// Where things lie until they are complete.
    aside: &'a Path,
    /// Where the stores of folders without git lie.
    stores: &'a Path,
    home: &'a Path,
    /// The folders of all accounts.
    accounts: &'a dyn Fn() -> Result<Vec<String>, String>,
    remember: &'a dyn Fn(&Path) -> Result<(), String>,
}

/// Does one step on this machine.
fn here(on: &Machine, step: Step) -> Result<Value, String> {
    fn out<T: Serialize>(v: T) -> Result<Value, String> {
        serde_json::to_value(v).map_err(|e| e.to_string())
    }
    let aside = on.aside;
    let full = |p: &str| PathBuf::from(util::expand_tilde(p));
    // The folders of the accounts, and of Tether itself, are no projects.
    let tether = on.stores.parent().unwrap_or(on.stores);
    let closed = || -> Result<Vec<PathBuf>, String> { Ok((on.accounts)()?.iter().map(|a| full(a)).chain(on.stores.parent().map(Path::to_path_buf)).collect()) };
    match step {
        Step::Rest { id } => {
            let live = sessions::list_sessions_impl("local")?.into_iter().any(|s| s.session_id == id && s.live.is_some());
            if live {
                return Err("This session is open. Close it first, or two would write into the same conversation.".into());
            }
            out(())
        }
        Step::Ready { dir } => out(parcel::ready(&full(&dir))?),
        Step::State { dir } => out(parcel::state(&full(&dir)).ok()),
        Step::Sent { dir, state } => out(parcel::sent(&full(&dir), &state)?),
        Step::Pack { key, dir, known } => {
            sweep(aside);
            let place = aside.join(plain_key(&key)?);
            private_dir(&place)?;
            let path = place.join("project");
            let made = parcel::pack(&full(&dir), &path, known.as_deref()).and_then(|p| Ok((p, std::fs::metadata(&path).map_err(at(&path))?.len())));
            let (p, size) = made.inspect_err(|_| {
                let _ = std::fs::remove_dir_all(&place);
            })?;
            out(Packed { path: path.to_string_lossy().into_owned(), size, label: p.label, state: p.state, left: p.left })
        }
        Step::Sum { path, upto } => out(sum_of(&full(&path), upto)?),
        Step::Place { config, dir, id, must } => {
            if id.is_empty() || !id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') {
                return Err("This session has no id that can be moved.".into());
            }
            let config = full(&config);
            if !config.is_dir() {
                return Err(format!("There is no account in {}.", config.display()));
            }
            // Claude names the folder after the real path.
            let dir = full(&dir);
            if !dir.is_absolute() {
                return Err("Give the whole path of the folder there, or one that begins with ~/.".into());
            }
            if must && !dir.is_dir() {
                return Err(format!("There is no folder {} on that machine.", dir.display()));
            }
            let real = real(&dir);
            let real = real.to_string_lossy();
            let folder = sessions::encode_cwd(real.strip_prefix(r"\\?\").unwrap_or(&real));
            // Longer ones get a name of Claude's own making.
            if folder.len() > 200 {
                return Err("The path of this folder is too long.".into());
            }
            let below = |config: &Path| config.join("projects").join(&folder).join(format!("{id}.jsonl"));
            let mut transcript = below(&config);
            // From an earlier move it may lie there under another account. It stays one file.
            if !transcript.exists() {
                if let Some(other) = (on.accounts)()?.iter().map(|a| below(&full(a))).find(|t| t.exists()) {
                    transcript = other;
                }
            }
            let there = if transcript.exists() { Some(sum_of(&transcript, None)?) } else { None };
            out(Place { transcript: os::slashes(&transcript.to_string_lossy()), there })
        }
        Step::Beside { transcript } => out(beside(&side_folders(on, &full(&transcript))?)?),
        Step::Part { path, at: from } => {
            let path = full(&path);
            let mut f = File::open(&path).map_err(at(&path))?;
            f.seek(SeekFrom::Start(from)).map_err(at(&path))?;
            let mut bytes = Vec::new();
            f.take(PART).read_to_end(&mut bytes).map_err(at(&path))?;
            out(STANDARD.encode(bytes))
        }
        Step::Put { key, name, at: from, data } => {
            let place = aside.join(plain_key(&key)?);
            let path = place.join(plain_name(&name)?);
            if from == 0 {
                sweep(aside);
            }
            private_dir(&place)?;
            if let Some(up) = path.parent() {
                std::fs::create_dir_all(up).map_err(at(up))?;
            }
            let bytes = STANDARD.decode(data).map_err(|_| "A part arrived damaged.".to_string())?;
            let mut f = OpenOptions::new().create(true).append(true).open(&path).map_err(at(&path))?;
            if f.metadata().map_err(at(&path))?.len() != from {
                return Err("A part is missing.".into());
            }
            f.write_all(&bytes).map_err(at(&path))?;
            out(())
        }
        Step::Unpack { key, label, dir } => out(parcel::unpack(&aside.join(plain_key(&key)?).join("project"), &label, &full(&dir))?),
        Step::Join { key, transcript, had, config, dir } => {
            let new = aside.join(plain_key(&key)?).join("conversation");
            let path = full(&transcript);
            if let Some(up) = path.parent() {
                std::fs::create_dir_all(up).map_err(at(up))?;
            }
            let mut from = File::open(&new).map_err(at(&new))?;
            let mut options = OpenOptions::new();
            options.append(true);
            if had.is_none() {
                options.create_new(true);
                #[cfg(unix)]
                std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            }
            // First: the lists may look at the conversation as soon as it is there.
            (on.remember)(&full(&dir))?;
            let mut to = options.open(&path).map_err(at(&path))?;
            if to.metadata().map_err(at(&path))?.len() != had.unwrap_or(0) {
                return Err("The conversation there has just changed. Nothing was added to it.".into());
            }
            let done = std::io::copy(&mut from, &mut to).and_then(|_| to.sync_all());
            if done.is_err() {
                let _ = match had {
                    None => std::fs::remove_file(&path),
                    Some(n) => to.set_len(n),
                };
            }
            done.map_err(at(&path))?;
            if let Some(id) = path.file_stem() {
                let _ = note_gone(tether, |all| all.remove(&*id.to_string_lossy()));
            }
            if path.starts_with(full(&config)) {
                return out(transcript);
            }
            out(switch::switch_account_impl("local", &transcript, &config)?)
        }
        Step::Lay { key, transcript, names } => {
            let from = aside.join(plain_key(&key)?).join("beside");
            let path = full(&transcript);
            let dir = path.with_extension("");
            // `Beside` has counted what lies with the other accounts, and this one is to have it too.
            let theirs = side_folders(on, &path)?;
            if let Some(other) = theirs.first().filter(|d| **d != dir) {
                switch::link_side_folder(other, &dir);
            }
            for f in beside(&side_folders(on, &path)?)?.iter().filter(|f| !names.contains(&f.name) && !Path::new(&f.path).starts_with(&dir)) {
                let to = dir.join(&f.name);
                // One that went another way here is left as it is.
                if f.name.ends_with(".jsonl") && to.exists() {
                    let had = sum_of(&to, None)?;
                    if sum_of(Path::new(&f.path), Some(had.size))?.sum != had.sum {
                        continue;
                    }
                }
                if let Some(up) = to.parent() {
                    std::fs::create_dir_all(up).map_err(at(up))?;
                }
                peer::store::copy_whole(Path::new(&f.path), &to)?;
            }
            for name in names {
                let to = dir.join(plain_name(&name)?);
                if let Some(up) = to.parent() {
                    std::fs::create_dir_all(up).map_err(at(up))?;
                }
                peer::store::copy_whole(&from.join(&name), &to)?;
            }
            out(())
        }
        Step::Clear { key } => {
            let _ = std::fs::remove_dir_all(aside.join(plain_key(&key)?));
            out(())
        }
        Step::IsPlain { dir } => out(plain::is_plain(&plain::Mine { stores: on.stores, home: on.home, closed: &[] }, &full(&dir))),
        Step::ReadyPlain { dir } => out(plain::ready(&plain::Mine { stores: on.stores, home: on.home, closed: &closed()? }, &full(&dir))?),
        Step::StatePlain { dir, base } => out(plain::state(&plain::Mine { stores: on.stores, home: on.home, closed: &closed()? }, &full(&dir), base.as_deref())?),
        Step::PackPlain { key, dir, known } => {
            sweep(aside);
            let place = aside.join(plain_key(&key)?);
            private_dir(&place)?;
            let path = place.join("project");
            let mine = plain::Mine { stores: on.stores, home: on.home, closed: &closed()? };
            let made = plain::pack(&mine, &full(&dir), &path, known.as_deref()).and_then(|p| {
                let file = if p.same { None } else { Some((path.to_string_lossy().into_owned(), std::fs::metadata(&path).map_err(at(&path))?.len())) };
                Ok(PackedPlain { file, label: p.label, left: p.left })
            });
            out(made.inspect_err(|_| {
                let _ = std::fs::remove_dir_all(&place);
            })?)
        }
        Step::UnpackPlain { key, label, dir } => {
            let mine = plain::Mine { stores: on.stores, home: on.home, closed: &closed()? };
            out(plain::unpack(&mine, &aside.join(plain_key(&key)?).join("project"), &label, &full(&dir))?)
        }
        Step::Before { dir } => {
            let dir = full(&dir);
            // A folder may have become a git project since.
            out(match parcel::before(&dir)? {
                None => plain::before(&plain::Mine { stores: on.stores, home: on.home, closed: &closed()? }, &dir)?,
                some => some,
            })
        }
        Step::Leaves { id } => out(note_gone(tether, |all| all.get(&id).is_some_and(|a| a.by.is_none()) && all.remove(&id).is_some())?),
        Step::Gone { id, transcript, size, key } => {
            let file = full(&transcript).to_string_lossy().into_owned();
            out(note_gone(tether, |all| {
                // Moves that two machines lead do not know of each other, but both come here.
                let other = all.get(&id).is_some_and(|a| a.by.as_ref().is_none_or(|(by, then)| *by != key && since(*then) < LAST_STEPS));
                if !other {
                    all.insert(id, Away { file, size, by: Some((key, now())) });
                }
                !other
            })?)
        }
        Step::Went { id, key } => out(note_gone(tether, |all| {
            if let Some(a) = all.get_mut(&id).filter(|a| a.is_with(&key)) {
                a.by = None;
            }
        })?),
        Step::Stays { id, key } => out(note_gone(tether, |all| {
            if all.get(&id).is_some_and(|a| a.is_with(&key)) {
                all.remove(&id);
            }
        })?),
        Step::Left { dir } => out(parcel::left(&full(&dir))?),
        Step::Began { id } => out(crate::guard::began::has(tether, &id)),
        Step::BeganByPersona { id } => {
            // One that comes back is known here already.
            if !crate::guard::began::has(tether, &id) {
                crate::guard::began::room(tether, |s| !sessions::is_gone(s))?;
            }
            out(crate::guard::began::add(tether, &id)?)
        }
    }
}

/// The folders beside a conversation, its own first. Several accounts may share the conversation,
/// and the folder is where one first needed it.
fn side_folders(on: &Machine, path: &Path) -> Result<Vec<PathBuf>, String> {
    let below: Option<PathBuf> = path.parent().and_then(Path::file_name).zip(path.file_name()).map(|(folder, name)| Path::new("projects").join(folder).join(name));
    let shared = (on.accounts)()?.into_iter().filter_map(|a| Some(PathBuf::from(util::expand_tilde(&a)).join(below.as_ref()?))).filter(|t| switch::same_file(t, path));
    let (mut all, mut seen) = (Vec::new(), Vec::new());
    for dir in std::iter::once(path.to_path_buf()).chain(shared).map(|t| t.with_extension("")).filter(|d| d.is_dir()) {
        let real = os::canonical(&dir).map_err(at(&dir))?;
        if !seen.contains(&real) {
            seen.push(real);
            all.push(dir);
        }
    }
    Ok(all)
}

/// What lies in these folders, each name once.
fn beside(folders: &[PathBuf]) -> Result<Vec<Extra>, String> {
    // The conversations in it only grow; of anything else the newest counts.
    let age = |f: &Extra| std::fs::metadata(&f.path).and_then(|m| m.modified()).ok();
    let better = |f: &Extra, had: &Extra| if f.name.ends_with(".jsonl") { f.all.size > had.all.size } else { age(f) > age(had) };
    let mut all: Vec<Extra> = Vec::new();
    for dir in folders {
        let mut more = Vec::new();
        files_below(dir, "", &mut more)?;
        for f in more {
            match all.iter_mut().find(|h| h.name == f.name) {
                Some(had) if better(&f, had) => *had = f,
                Some(_) => {}
                None => all.push(f),
            }
        }
    }
    Ok(all)
}

pub(crate) fn private_dir(p: &Path) -> Result<(), String> {
    std::fs::create_dir_all(p).map_err(at(p))?;
    #[cfg(unix)]
    std::fs::set_permissions(p, std::os::unix::fs::PermissionsExt::from_mode(0o700)).map_err(at(p))?;
    Ok(())
}

/// A step that a paired machine asks for.
pub fn serve(step: Value) -> Result<Value, String> {
    let _busy = Busy::new();
    let accounts = || Ok(profiles::profile_dirs("local")?.into_iter().map(|p| p.dir).collect());
    let (config, home) = (machines::config_dir(), util::home());
    let on = Machine { aside: &config.join("moving"), stores: &config.join("plain"), home: Path::new(&home), accounts: &accounts, remember: &remember };
    here(&on, serde_json::from_value(step).map_err(|_| OTHER_AGE.to_string())?)
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Move {
    pub from: String,
    pub to: String,
    pub session: String,
    pub transcript: String,
    /// The session's folder, and where it goes.
    pub dir: String,
    pub to_dir: String,
    /// The account's folder on the other machine.
    pub to_config: String,
    /// False: only the conversation goes, into a folder that is there already.
    pub project: bool,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Moved {
    pub transcript: String,
    /// Files that git ignores, which stayed behind.
    pub left: Vec<String>,
    /// The project has no git: what stayed behind did so by its name.
    pub plain: bool,
    /// So many files there were replaced and are in no commit. `session_before` has them.
    pub replaced: usize,
}

type Run<'a> = &'a dyn Fn(&str, Step) -> Result<Value, String>;

fn ask<T: DeserializeOwned>(run: Run, machine: &str, step: Step) -> Result<T, String> {
    serde_json::from_value(run(machine, step)?).map_err(|e| format!("unexpected answer: {e}"))
}

/// Carries `path` from byte `at` to `size` into what lies aside there.
fn carry(run: Run, m: &Move, path: &str, at: u64, size: u64, key: &str, name: &str) -> Result<(), String> {
    let mut done = at;
    // Also an empty file is a file.
    let mut first = true;
    while done < size || first {
        first = false;
        let data: String = ask(run, &m.from, Step::Part { path: path.into(), at: done })?;
        let bytes = STANDARD.decode(&data).map_err(|_| "A part arrived damaged.".to_string())?;
        let (n, want) = (bytes.len() as u64, size - done);
        if n == 0 && want > 0 {
            return Err(format!("{path} became shorter on the way."));
        }
        // It may have grown since; what was counted is what goes.
        let data = if n > want { STANDARD.encode(&bytes[..want as usize]) } else { data };
        ask::<()>(run, &m.to, Step::Put { key: key.into(), name: name.into(), at: done - at, data })?;
        done += n.min(want);
    }
    Ok(())
}

/// This conversation lies with the account in `config`. Both as the other machine writes them.
fn in_account(transcript: &str, config: &str) -> bool {
    let config = os::slashes(config);
    let config = config.trim_end_matches('/');
    match config.strip_prefix('~') {
        Some(rest) => transcript.contains(&format!("{rest}/projects/")),
        None => transcript.starts_with(&format!("{config}/projects/")),
    }
}

fn go(run: Run, m: &Move) -> Result<Moved, String> {
    if m.from == m.to {
        return Err("The session is on this machine already.".into());
    }
    let rest = || [&m.from, &m.to].into_iter().try_for_each(|side| ask::<()>(run, side, Step::Rest { id: m.session.clone() }));
    rest()?;
    match ask::<bool>(run, &m.from, Step::Leaves { id: m.session.clone() }) {
        Ok(true) => return Err(LEFT_BEFORE.into()),
        // An older Tether knows no such note.
        Err(e) if !e.contains(OTHER_AGE) => return Err(e),
        _ => {}
    }
    match ask::<bool>(run, &m.from, Step::Began { id: m.session.clone() }) {
        // Where no guard would know of it, it does not go.
        Ok(true) => ask::<()>(run, &m.to, Step::BeganByPersona { id: m.session.clone() })?,
        // There no persona starts any.
        Err(e) if !e.contains(OTHER_AGE) => return Err(e),
        _ => {}
    }
    // All that can be refused is asked before anything is carried.
    let place = || ask::<Place>(run, &m.to, Step::Place { config: m.to_config.clone(), dir: m.to_dir.clone(), id: m.session.clone(), must: !m.project });
    let first = place()?;
    let sum = |upto| ask::<Sum>(run, &m.from, Step::Sum { path: m.transcript.clone(), upto });
    let said = sum(None)?;
    let had = first.there.as_ref().map_or(0, |t| t.size);
    if let Some(there) = &first.there {
        if there.size > said.size || sum(Some(there.size))?.sum != there.sum {
            return Err("The conversation went on there as well, so the two no longer fit together. Nothing was moved.".into());
        }
    }
    // The keys of what lies aside, chosen here: so it can be cleared whatever happens. Two,
    // because on one machine one key would be one folder.
    let (near, far) = (crate::ask::new_key(), crate::ask::new_key());
    let state = |side: &str, dir: &str| ask::<Option<State>>(run, side, Step::State { dir: dir.into() });
    let done = (|| {
        let project = if m.project { state(&m.from, &m.dir)? } else { None };
        // Only asked when git knows no project there. An older Tether cannot answer.
        let bare = if m.project && project.is_none() { ask::<bool>(run, &m.from, Step::IsPlain { dir: m.dir.clone() }) } else { Ok(false) };
        let folder: Option<PackedPlain> = if bare == Ok(true) {
            let known: Option<String> = ask(run, &m.to, Step::ReadyPlain { dir: m.to_dir.clone() })?;
            Some(ask(run, &m.from, Step::PackPlain { key: near.clone(), dir: m.dir.clone(), known })?)
        } else {
            None
        };
        if let Some((path, size)) = folder.as_ref().and_then(|p| p.file.as_ref()) {
            carry(run, m, path, 0, *size, &far, "project")?;
        }
        // After a move that broke off, the project may be there already, just like this.
        let packed: Option<Packed> = if m.project && folder.is_none() {
            if project.is_some() && project == state(&m.to, &m.to_dir)? {
                None
            } else {
                let known: Option<String> = ask(run, &m.to, Step::Ready { dir: m.to_dir.clone() })?;
                Some(ask(run, &m.from, Step::Pack { key: near.clone(), dir: m.dir.clone(), known }).map_err(|e| match &bare {
                    // That Tether knows no more than that it is no git project.
                    Err(old) if e.contains("no git project") => old.clone(),
                    _ => e,
                })?)
            }
        } else {
            None
        };
        if let Some(p) = &packed {
            carry(run, m, &p.path, 0, p.size, &far, "project")?;
        }
        carry(run, m, &m.transcript, had, said.size, &far, "conversation")?;
        let ours: Vec<Extra> = ask(run, &m.from, Step::Beside { transcript: m.transcript.clone() })?;
        let theirs: Vec<Extra> = ask(run, &m.to, Step::Beside { transcript: first.transcript.clone() })?;
        let mut new = Vec::new();
        for f in &ours {
            plain_name(&f.name)?;
            if let Some(t) = theirs.iter().find(|t| t.name == f.name) {
                // Most only grow too: the shorter one is how the longer one begins.
                let (long, short, side) = if t.all.size > f.all.size { (t, f, &m.to) } else { (f, t, &m.from) };
                let begins: Sum = ask(run, side, Step::Sum { path: long.path.clone(), upto: Some(short.all.size) })?;
                if begins.sum == short.all.sum {
                    if t.all.size >= f.all.size {
                        continue;
                    }
                } else if f.name.ends_with(".jsonl") {
                    return Err(format!("{} beside the conversation is different there. Nothing was moved.", f.name));
                }
                // Any other file may be written anew, and this side is where the session went on.
            }
            carry(run, m, &f.path, 0, f.all.size, &far, &format!("beside/{}", f.name))?;
            new.push(f.name.clone());
        }

        // That took a while. Nobody may have gone on meanwhile, on either side.
        let still = || {
            rest()?;
            if sum(None)? != said || place()? != first {
                return Err("The conversation went on while it was being moved. Try again.".to_string());
            }
            Ok(())
        };
        still()?;
        let mut replaced = 0;
        if let Some(p) = &packed {
            if state(&m.from, &m.dir)?.as_ref() != Some(&p.state) {
                return Err("The project changed while it was being moved. Try again.".into());
            }
            replaced = ask(run, &m.to, Step::Unpack { key: far.clone(), label: p.label.clone(), dir: m.to_dir.clone() })?;
        }
        if let Some(p) = folder.as_ref().filter(|p| p.file.is_some()) {
            if ask::<String>(run, &m.from, Step::StatePlain { dir: m.dir.clone(), base: p.label.base.clone() })? != p.label.tree {
                return Err("The project changed while it was being moved. Try again.".into());
            }
            replaced = ask(run, &m.to, Step::UnpackPlain { key: far.clone(), label: p.label.clone(), dir: m.to_dir.clone() })?;
        }
        let not_known = std::cell::Cell::new(false);
        let last = || {
            // Its own path is only sure now that the folder is there.
            let there = place()?;
            // Before the last look: who opens it here from now on is told.
            if let Ok(false) = ask::<bool>(run, &m.from, Step::Gone { id: m.session.clone(), transcript: m.transcript.clone(), size: said.size, key: near.clone() }) {
                return Err("Another move of this session is under way. Look where it went before you try again.".to_string());
            }
            rest()?;
            if sum(None)? != said || there.there != first.there {
                return Err("The conversation went on while it was being moved.".to_string());
            }
            ask::<()>(run, &m.to, Step::Lay { key: far.clone(), transcript: there.transcript.clone(), names: new })?;
            let e = match ask::<String>(run, &m.to, Step::Join { key: far.clone(), transcript: there.transcript, had: there.there.map(|t| t.size), config: m.to_config.clone(), dir: m.to_dir.clone() }) {
                Err(e) => e,
                done => return done,
            };
            // Perhaps only its answer was lost.
            match place() {
                Ok(now) if now.there.as_ref() == Some(&said) && in_account(&now.transcript, &m.to_config) => Ok(now.transcript),
                // All of it, but not where this account finds it: moving again brings what is missing.
                Ok(now) if now.there == first.there || now.there.as_ref() == Some(&said) => Err(e),
                _ => {
                    not_known.set(true);
                    Err(e)
                }
            }
        };
        let transcript = last().map_err(|e| {
            // Else it may go on in two places: the note that it is on its way stands until somebody knows.
            if !not_known.get() {
                let _ = run(&m.from, Step::Stays { id: m.session.clone(), key: near.clone() });
                if packed.is_none() && folder.is_none() {
                    return e;
                }
            }
            let lost = if replaced > 0 { format!(" So many files there were replaced and are kept: {replaced}.") } else { String::new() };
            if not_known.get() {
                return format!("{NOT_KNOWN}{lost} ({e})");
            }
            format!("The project is there, in {}, but the conversation is not.{lost} Moving again brings only what is missing. ({e})", m.to_dir)
        })?;
        let _ = run(&m.from, Step::Went { id: m.session.clone(), key: near.clone() });
        // Only a comfort for the way back. Also where a move that broke off had brought the project.
        let again = packed.is_none() && project.is_some();
        if let Some(state) = packed.as_ref().map(|p| p.state.clone()).or(project) {
            let _ = run(&m.from, Step::Sent { dir: m.dir.clone(), state });
        }
        let plain = folder.is_some();
        // The move that brought the project broke off, and could not say what stayed here.
        let left = if again { ask(run, &m.from, Step::Left { dir: m.dir.clone() }).unwrap_or_default() } else { packed.map(|p| p.left).or(folder.map(|p| p.left)).unwrap_or_default() };
        Ok(Moved { transcript, left, plain, replaced })
    })();
    for (side, key) in [(&m.from, &near), (&m.to, &far)] {
        let _ = run(side, Step::Clear { key: key.clone() });
    }
    done
}

/// One move of a session at a time: a second one would find it at rest too, and it would go on
/// in two places.
struct Turn(String);

static MOVING: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

impl Turn {
    fn take(session: &str) -> Result<Turn, String> {
        let new = MOVING.lock().unwrap_or_else(|e| e.into_inner()).insert(session.into());
        new.then(|| Turn(session.into())).ok_or_else(|| "This session is being moved already. Wait until that is done.".into())
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        MOVING.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.0);
    }
}

/// Blocks, so not for async workers.
pub fn move_impl(m: &Move) -> Result<Moved, String> {
    let _turn = Turn::take(&m.session)?;
    for side in [&m.from, &m.to] {
        if side != "local" && peer::id_of(side).is_none() {
            return Err("Tether moves sessions only between paired machines.".into());
        }
    }
    let _busy = Busy::new();
    go(&|machine, step| {
        let last = matches!(step, Step::Went { .. } | Step::Stays { .. });
        let step = json!(step);
        let done = there(machine, &step);
        if last && unheard(&done) {
            // How it ended is worth more than one try: until then nobody there knows where the session is.
            let machine = machine.to_string();
            std::thread::spawn(move || {
                (0..SAID_WITHIN / SAY_AGAIN).any(|_| {
                    std::thread::sleep(Duration::from_secs(SAY_AGAIN));
                    !unheard(&there(&machine, &step))
                })
            });
        }
        done
    }, m)
}

/// Has a step done on a machine.
fn there(machine: &str, step: &Value) -> Result<Value, String> {
    peer::ask_within(machine, "move_step", step.clone(), WAIT).unwrap_or_else(|| serve(step.clone()))
}

/// An older Tether does not know the step, and will not later.
fn unheard(done: &Result<Value, String>) -> bool {
    done.as_ref().is_err_and(|e| !e.contains(OTHER_AGE))
}

#[cfg_attr(feature = "gui", tauri::command)]
pub async fn session_move(request: Move) -> Result<Moved, String> {
    tokio::task::spawn_blocking(move || move_impl(&request)).await.map_err(|e| e.to_string())?
}

/// Lays the files that the last move replaced in a new folder beside the project.
#[cfg_attr(feature = "gui", tauri::command)]
pub async fn session_before(machine: String, dir: String) -> Result<Option<parcel::Before>, String> {
    let work = move || {
        serde_json::from_value(there(&machine, &json!(Step::Before { dir }))?).map_err(|e| format!("unexpected answer: {e}"))
    };
    tokio::task::spawn_blocking(work).await.map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    use std::process::Command;

    const ID: &str = "11111111-2222-3333-4444-555555555555";

    #[test]
    fn whoever_ends_waits_for_what_is_being_moved() {
        let busy = Busy::new();
        assert!(running() > 0);
        let begun = std::time::Instant::now();
        wait(Duration::from_millis(100));
        assert!(begun.elapsed() >= Duration::from_millis(100));
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            drop(busy);
        });
        wait(Duration::from_secs(20));
        assert!(begun.elapsed() < Duration::from_secs(20));
    }

    /// Two machines, as two folders.
    struct Two(PathBuf);

    impl Two {
        fn new(name: &str) -> Two {
            let root = os::canonical(std::env::temp_dir()).unwrap().join(format!("tether-moving-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            for d in ["a/claude", "b/claude", "a/shop"] {
                std::fs::create_dir_all(root.join(d)).unwrap();
            }
            let t = Two(root);
            t.git("a/shop", &["init", "-q", "-b", "main"]);
            t.write("a/shop/file", "1\n");
            t.git("a/shop", &["add", "-A"]);
            t.git("a/shop", &["commit", "-q", "-m", "x"]);
            t.write("a/shop/file", "not committed\n");
            t.write(&t.said("a"), "one\ntwo\n");
            t.write(&t.said("a").replace(".jsonl", "/subagents/x.jsonl"), "sub\n");
            t
        }
        fn git(&self, d: &str, args: &[&str]) {
            let ok = Command::new("git").arg("-C").arg(self.0.join(d)).args(["-c", "user.name=T", "-c", "user.email=t@localhost"]).args(args).status().unwrap();
            assert!(ok.success());
        }
        fn write(&self, p: &str, text: &str) {
            let p = self.0.join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        fn read(&self, p: &str) -> String {
            std::fs::read_to_string(self.0.join(p)).unwrap_or_else(|_| "(none)".into())
        }
        fn path(&self, p: &str) -> String {
            self.0.join(p).to_string_lossy().into_owned()
        }
        fn said(&self, side: &str) -> String {
            format!("{side}/claude/projects/{}/{ID}.jsonl", sessions::encode_cwd(&self.path(&format!("{side}/shop"))))
        }
        fn there(&self, from: &str, to: &str) -> Move {
            Move { from: from.into(), to: to.into(), session: ID.into(), transcript: self.path(&self.said(from)), dir: self.path(&format!("{from}/shop")), to_dir: self.path(&format!("{to}/shop")), to_config: self.path(&format!("{to}/claude")), project: true }
        }
        /// Breaks off at step `stop`. Returns how many there were.
        fn go(&self, m: &Move, stop: usize) -> Result<Moved, String> {
            self.watched(m, stop, false, &|_, _| ())
        }
        /// `late`: step `stop` is done, and only its answer is lost. `before` sees every step.
        fn watched(&self, m: &Move, stop: usize, late: bool, before: &dyn Fn(usize, &Step)) -> Result<Moved, String> {
            let n = Cell::new(0);
            go(&|side, step| {
                n.set(n.get() + 1);
                before(n.get(), &step);
                let lost = || Err("broken off".into());
                if n.get() == stop && !late {
                    return lost();
                }
                if matches!(step, Step::Rest { .. }) {
                    return Ok(Value::Null);
                }
                // As it goes over the link.
                let step = serde_json::from_str(&serde_json::to_string(&step).unwrap()).unwrap();
                let done = self.here(side, step);
                if n.get() == stop { lost() } else { done }
            }, m)
        }
        fn here(&self, side: &str, step: Step) -> Result<Value, String> {
            let accounts = || Ok(["claude", "second"].map(|a| self.path(&format!("{side}/{a}"))).to_vec());
            here(&Machine { aside: &self.0.join(side).join("aside"), stores: &self.0.join(side).join("tether/plain"), home: &self.0.join(side).join("home"), accounts: &accounts, remember: &|_| Ok(()) }, step)
        }
        fn aside(&self) -> usize {
            ["a", "b"].iter().filter_map(|s| std::fs::read_dir(self.0.join(s).join("aside")).ok()).flatten().count()
        }
    }

    impl Drop for Two {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn who_started_a_session_goes_along_with_it() {
        let t = Two::new("began");
        let of = |side: &str| crate::guard::began::has(&t.0.join(side).join("tether"), ID);
        std::fs::create_dir_all(t.0.join("a/tether")).unwrap();
        std::fs::create_dir_all(t.0.join("b/tether")).unwrap();
        crate::guard::began::add(&t.0.join("a/tether"), ID).unwrap();
        assert!(of("a") && !of("b"));
        t.go(&t.there("a", "b"), 0).unwrap();
        assert!(of("a") && of("b"));
    }

    #[test]
    fn a_session_of_a_persona_goes_to_no_tether_that_would_not_know_it() {
        let t = Two::new("began-old");
        let m = t.there("a", "b");
        for (began, knows) in [(true, false), (false, true)] {
            let done = go(&|side, step| match step {
                Step::Rest { .. } => Ok(Value::Null),
                Step::Leaves { .. } => Ok(false.into()),
                Step::Began { .. } if knows => Err(OTHER_AGE.into()),
                Step::Began { .. } => Ok(began.into()),
                Step::BeganByPersona { .. } => Err(OTHER_AGE.into()),
                _ => Err(format!("it went on at {side}")),
            }, &m);
            let said = done.map(|_| ()).unwrap_err();
            assert_eq!(said.contains("it went on"), !began, "{said}");
        }
    }

    /// Claude, git and the lists know no `\\?\` in front of a path.
    #[test]
    fn a_path_is_written_as_everybody_writes_it() {
        let t = std::env::temp_dir();
        for d in [t.clone(), t.join("tether-not-there/x")] {
            assert!(!real(&d).to_string_lossy().starts_with(r"\\?\"), "{}", real(&d).display());
        }
    }

    #[test]
    fn a_session_goes_there_and_comes_back() {
        let t = Two::new("both");
        let r = t.go(&t.there("a", "b"), 0).unwrap();
        assert_eq!(r.transcript, os::slashes(&t.path(&t.said("b"))));
        assert_eq!((t.read("b/shop/file").as_str(), t.read(&t.said("b")).as_str()), ("not committed\n", "one\ntwo\n"));
        assert_eq!(t.read(&t.said("b").replace(".jsonl", "/subagents/x.jsonl")), "sub\n");

        // It goes on there, and what is new comes back into the same file.
        t.write(&t.said("b"), "one\ntwo\nthree\n");
        t.git("b/shop", &["commit", "-qam", "y"]);
        let link = t.0.join("a/other-account");
        std::fs::hard_link(t.0.join(t.said("a")), &link).unwrap();
        assert_eq!(t.go(&t.there("b", "a"), 0).unwrap().replaced, 1);
        assert_eq!(t.here("a", Step::Before { dir: t.path("a/shop") }).unwrap()["files"], 1);
        assert_eq!((t.read("a/shop/file").as_str(), t.read("a/other-account").as_str()), ("not committed\n", "one\ntwo\nthree\n"));
        assert_eq!(t.aside(), 0);

        // Both went on: nothing is touched.
        t.write(&t.said("a"), "one\ntwo\nthree\nhere\n");
        t.write(&t.said("b"), "one\ntwo\nthree\nthere\n");
        let no = t.go(&t.there("a", "b"), 0).unwrap_err();
        assert!(no.contains("no longer fit"), "{no}");
        assert_eq!(t.read(&t.said("b")), "one\ntwo\nthree\nthere\n");
    }

    /// 80 moves, each with hundreds of git processes: beside it no speed can be measured.
    #[test]
    #[ignore = "scripts/check.sh runs it on its own"]
    fn a_move_that_breaks_off_changes_nothing_and_can_be_repeated() {
        // More steps than a move has: the last ones go through.
        let (next, whole) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let one = |n: usize| {
            let (stop, late) = (n / 2 + 1, n % 2 == 1);
            let t = Two::new(&format!("broken-{n}"));
            let m = t.there("a", "b");
            let r = t.watched(&m, stop, late, &|_, _| ());
            assert_eq!((t.read("a/shop/file").as_str(), t.read(&t.said("a")).as_str()), ("not committed\n", "one\ntwo\n"));
            if r.is_err() {
                // All or nothing, whatever the step was.
                assert!(["(none)", "one\ntwo\n"].contains(&t.read(&t.said("b")).as_str()), "step {stop}");
                assert!(["(none)", "not committed\n"].contains(&t.read("b/shop/file").as_str()), "step {stop}");
                t.go(&m, 0).unwrap_or_else(|e| panic!("again after step {stop}, {late}: {e}"));
            } else {
                whole.fetch_add(1, Relaxed);
            }
            assert_eq!((t.read(&t.said("b")).as_str(), t.read("b/shop/file").as_str()), ("one\ntwo\n", "not committed\n"));
        };
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| {
                    while let Some(n) = Some(next.fetch_add(1, Relaxed)).filter(|n| *n < 80) {
                        one(n);
                    }
                });
            }
        });
        assert!((4..40).contains(&whole.into_inner()), "every step was broken off, and some moves were whole");
    }

    /// The project of `a`, without git.
    fn without_git(name: &str) -> Two {
        let t = Two::new(name);
        std::fs::remove_dir_all(t.0.join("a/shop/.git")).unwrap();
        t.write("a/shop/.env", "key\n");
        t.write("a/shop/deep/other", "x\n");
        t
    }

    #[test]
    fn a_folder_without_git_goes_there_and_comes_back() {
        let t = without_git("plain");
        let r = t.go(&t.there("a", "b"), 0).unwrap();
        assert_eq!((r.left.as_slice(), r.plain), (&[".env".to_string()][..], true));
        assert_eq!((t.read("b/shop/file").as_str(), t.read(&t.said("b")).as_str()), ("not committed\n", "one\ntwo\n"));
        assert!(!t.0.join("b/shop/.env").exists() && !t.0.join("b/shop/.git").exists() && !t.0.join("a/shop/.git").exists());
        t.write("b/shop/file", "went on there\n");
        t.write(&t.said("b"), "one\ntwo\nthree\n");
        let r = t.go(&t.there("b", "a"), 0).unwrap();
        assert_eq!((r.plain, r.replaced), (true, 1));
        let b: parcel::Before = serde_json::from_value(t.here("a", Step::Before { dir: t.path("a/shop") }).unwrap()).unwrap();
        assert_eq!((b.files, std::fs::read_to_string(Path::new(&b.path).join("file")).unwrap().as_str()), (1, "not committed\n"));
        assert_eq!((t.read("a/shop/file").as_str(), t.read("a/shop/.env").as_str(), t.read(&t.said("a")).as_str()), ("went on there\n", "key\n", "one\ntwo\nthree\n"));
        assert_eq!(t.aside(), 0);

        // It changes while it is carried.
        t.write("a/shop/file", "again\n");
        let e = t.watched(&t.there("a", "b"), 0, false, &|_, step| {
            if matches!(step, Step::Beside { .. }) {
                t.write("a/shop/file", "changed meanwhile\n");
            }
        });
        assert!(e.unwrap_err().contains("project changed"));
        assert_eq!((t.read("b/shop/file").as_str(), t.aside()), ("went on there\n", 0));

        // The folder of an account holds sign-ins.
        let e = t.go(&Move { dir: t.path("a/claude"), ..t.there("a", "b") }, 0).unwrap_err();
        assert!(e.contains("There is something else") || e.contains("Tether or Claude"), "{e}");
        let e = t.go(&Move { dir: t.path("a/claude"), to_dir: t.path("b/new"), ..t.there("a", "b") }, 0).unwrap_err();
        assert!(e.contains("Tether or Claude") && !t.0.join("b/new").exists(), "{e}");
    }

    /// As the Tether before this one answers.
    #[test]
    fn an_older_tether_says_so_and_nothing_happens() {
        let t = without_git("older");
        let m = t.there("a", "b");
        let try_with = |old: &'static str, m: &Move| {
            go(&|side, step| {
                if matches!(step, Step::Rest { .. }) {
                    return Ok(Value::Null);
                }
                if side == old && format!("{step:?}").split([' ', '{']).next().unwrap().ends_with("Plain") {
                    return Err("The Tether on the other machine is older or newer than this one. Update both.".into());
                }
                t.here(side, step)
            }, m)
        };
        for old in ["a", "b"] {
            let e = try_with(old, &m).unwrap_err();
            assert!(e.contains("older or newer"), "{old}: {e}");
            assert!(!t.0.join("b/shop").exists() && t.read(&t.said("b")) == "(none)" && t.aside() == 0);
        }
        // With git it goes as before, whichever is the older one.
        for old in ["a", "b"] {
            let t2 = Two::new(&format!("older-git-{old}"));
            let r = go(&|side, step| {
                assert!(!format!("{step:?}").contains("Plain"), "no new step for a git project");
                if matches!(step, Step::Rest { .. }) { Ok(Value::Null) } else { t2.here(side, step) }
            }, &t2.there("a", "b"));
            assert!(!r.unwrap().plain);
        }
        // An older one leads, and asks for the folder as for a git project.
        let e = t.here("a", Step::Pack { key: "a".repeat(64), dir: t.path("a/shop"), known: None }).unwrap_err();
        assert!(e.contains("update Tether"), "{e}");
    }

    #[test]
    #[ignore = "scripts/check.sh runs it on its own"]
    fn a_plain_move_that_breaks_off_changes_nothing_and_can_be_repeated() {
        // There, and the way back into a folder that is not empty: 72 moves each.
        let (next, whole) = (AtomicUsize::new(0), [AtomicUsize::new(0), AtomicUsize::new(0)]);
        let one = |all: usize| {
            let (n, back) = (all / 2, all % 2 == 1);
            let (stop, late) = (n / 2 + 1, n % 2 == 1);
            let t = without_git(&format!("plain-broken-{all}"));
            let (from, to, old, new) = if back { ("b", "a", "not committed\n", "there\n") } else { ("a", "b", "(none)", "not committed\n") };
            if back {
                t.go(&t.there("a", "b"), 0).unwrap();
                t.write("b/shop/file", new);
                std::fs::remove_file(t.0.join("b/shop/deep/other")).unwrap();
            }
            let m = t.there(from, to);
            let r = t.watched(&m, stop, late, &|_, _| ());
            assert_eq!(t.read(&format!("{from}/shop/file")), new);
            if r.is_err() {
                let has = t.read(&format!("{to}/shop/file"));
                assert!(has == old || has == new, "step {stop}: {has}");
                if back {
                    assert_eq!(t.0.join("a/shop/deep/other").exists(), has == old, "step {stop}: all or nothing");
                }
                t.go(&m, 0).unwrap_or_else(|e| panic!("again after step {stop}, {late}: {e}"));
            } else {
                whole[usize::from(back)].fetch_add(1, Relaxed);
            }
            assert_eq!((t.read(&format!("{to}/shop/file")).as_str(), t.read(&t.said(to)).as_str()), (new, "one\ntwo\n"));
            assert_eq!(t.read("a/shop/.env"), "key\n");
            let half = |d: &str| std::fs::read_dir(t.0.join(d)).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().contains("arrives")).count();
            assert_eq!((half("a"), half("b")), (0, 0));
        };
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| {
                    while let Some(n) = Some(next.fetch_add(1, Relaxed)).filter(|n| *n < 144) {
                        one(n);
                    }
                });
            }
        });
        for w in whole {
            assert!((4..40).contains(&w.into_inner()), "every step was broken off, and some moves were whole");
        }
    }

    #[test]
    fn nobody_goes_on_while_it_moves() {
        let t = Two::new("during");
        let m = t.there("a", "b");
        let e = t.watched(&m, 0, false, &|_, step| {
            if matches!(step, Step::Beside { .. }) {
                t.write(&t.said("a"), "one\ntwo\nthree\n");
            }
        });
        assert!(e.unwrap_err().contains("went on while"));
        let e = t.watched(&m, 0, false, &|_, step| {
            if matches!(step, Step::Beside { .. }) {
                t.write("a/shop/file", "changed meanwhile\n");
            }
        });
        assert!(e.unwrap_err().contains("project changed"));
        assert!(!t.0.join("b/shop").exists() && t.read(&t.said("b")) == "(none)");
        assert_eq!(t.aside(), 0);
    }

    #[test]
    fn under_another_account_it_stays_one_file() {
        let t = Two::new("account");
        std::fs::create_dir_all(t.0.join("a/second")).unwrap();
        t.go(&t.there("a", "b"), 0).unwrap();
        t.write(&t.said("b"), "one\ntwo\nthree\n");
        let r = t.go(&Move { to_config: t.path("a/second"), ..t.there("b", "a") }, 0).unwrap();
        assert!(r.transcript.contains("/second/"), "{}", r.transcript);
        std::fs::OpenOptions::new().append(true).open(&r.transcript).unwrap().write_all(b"four\n").unwrap();
        assert_eq!(t.read(&t.said("a")), "one\ntwo\nthree\nfour\n");
    }

    #[test]
    fn a_folder_is_named_as_claude_will_see_it() {
        let t = Two::new("real");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(t.0.join("b"), t.0.join("link")).unwrap();
            assert_eq!(real(&t.0.join("link/new/shop")), t.0.join("b/new/shop"));
        }
        assert_eq!(real(&t.0.join("b")), t.0.join("b"));
        let no = |dir: &str| t.go(&Move { project: false, to_dir: dir.into(), ..t.there("a", "b") }, 0).unwrap_err();
        assert!(no(&t.path("b/nowhere")).contains("There is no folder"));
        assert!(no("shop").contains("whole path"));
    }

    #[test]
    fn only_the_conversation_goes_when_that_is_asked() {
        let t = Two::new("words");
        t.write("b/shop/other", "x");
        let r = t.go(&Move { project: false, ..t.there("a", "b") }, 0).unwrap();
        assert_eq!((t.read(&t.said("b")).as_str(), t.0.join("b/shop/file").exists(), r.left.len()), ("one\ntwo\n", false, 0));
    }

    #[test]
    fn no_name_leads_out_of_its_folder() {
        for bad in ["", "/x", "../x", "a/../x", "a//b", "a\\b", "C:x", "."] {
            assert!(plain_name(bad).is_err(), "{bad:?}");
        }
        assert!(plain_name("subagents/agent-1.jsonl").is_ok());
        assert!(plain_key("../../x").is_err());
        let t = Two::new("names");
        let place = |id: &str| t.here("b", Step::Place { config: t.path("b/claude"), dir: t.path("b/shop"), id: id.into(), must: false });
        assert!(place("../x").is_err() && place("").is_err() && place(ID).is_ok());
    }
    #[test]
    fn a_repeated_move_leaves_the_way_back_open() {
        let t = Two::new("repeat");
        t.write("a/shop/.git/info/exclude", ".env\n");
        t.write("a/shop/.env", "key\n");
        let m = t.there("a", "b");
        // The project is there, and the conversation is not.
        let e = go(&|side, step| match step {
            Step::Rest { .. } => Ok(Value::Null),
            Step::Join { .. } => Err("broken off".into()),
            step => t.here(side, step),
        }, &m);
        assert!(e.unwrap_err().contains("The project is there"));
        assert!(opens_in(&t.0.join("a/tether"), &["--resume".into(), ID.into()]).is_ok(), "it did not go");
        // The first one could not say what stays behind.
        assert_eq!(t.go(&m, 0).unwrap().left, [".env"]);
        t.write("b/shop/file", "went on there\n");
        t.go(&t.there("b", "a"), 0).unwrap();
        assert_eq!(t.read("a/shop/file"), "went on there\n");
    }

    #[test]
    fn a_session_that_went_away_is_opened_here_only_on_purpose() {
        let t = Two::new("away");
        let (a, b) = (t.0.join("a/tether"), t.0.join("b/tether"));
        let resume: Vec<String> = ["--model", "x", "--resume", ID].map(String::from).to_vec();
        t.go(&t.there("a", "b"), 0).unwrap();
        assert!(gone(&a)[ID].by.is_none() && opens_in(&b, &resume).is_ok());
        assert!(opens_in(&a, &["--resume".into(), "another".into()]).is_ok());
        assert!(opens_in(&a, &resume).unwrap_err().contains("another machine"));
        assert!(opens_in(&a, &resume).is_ok(), "the second time it is meant");
        // Back here it is at home again.
        t.go(&t.there("a", "b"), 0).unwrap();
        t.go(&t.there("b", "a"), 0).unwrap();
        assert!(opens_in(&a, &resume).is_ok() && opens_in(&b, &resume).is_err());
        // Somebody went on with it here all the same.
        t.go(&t.there("a", "b"), 0).unwrap();
        t.write(&t.said("a"), "one\ntwo\nthree\n");
        assert!(opens_in(&a, &resume).is_ok());
    }

    #[test]
    fn a_line_that_breaks_at_the_end_leaves_no_wrong_word() {
        let t = Two::new("unsaid");
        let (a, m) = (t.0.join("a/tether"), t.there("a", "b"));
        let resume: Vec<String> = ["--resume", ID].map(String::from).to_vec();
        // The line to where it comes from is there up to step `last`, and with it `with`.
        let until = |last: fn(&Step) -> bool, with: bool| {
            let cut = Cell::new(false);
            go(&|side, step| {
                let (now, is) = (cut.get(), last(&step));
                cut.set(now || is);
                match step {
                    _ if side == "a" && (now || (is && !with)) => Err("broken off".into()),
                    Step::Rest { .. } => Ok(Value::Null),
                    step => t.here(side, step),
                }
            }, &m)
        };
        // It did not go, and that cannot be said.
        assert!(until(|s| matches!(s, Step::Gone { .. }), true).is_err());
        assert_eq!(t.read(&t.said("b")), "(none)");
        let said = opens_in(&a, &resume).unwrap_err();
        assert!(said.contains("whether it arrived"), "{said}");
        assert!(opens_in(&a, &resume).is_ok());
        // It arrived, and that cannot be said.
        assert!(until(|s| matches!(s, Step::Went { .. }), false).is_ok());
        // The word comes late. That of another move counts for nothing.
        let Some((key, _)) = gone(&a)[ID].by.clone() else { unreachable!() };
        t.here("a", Step::Stays { id: ID.into(), key: "other".into() }).unwrap();
        t.here("a", Step::Went { id: ID.into(), key }).unwrap();
        assert!(opens_in(&a, &resume).unwrap_err().contains("goes on there"));
    }

    #[test]
    fn a_last_step_without_an_answer_is_asked_after() {
        let resume: Vec<String> = ["--resume", ID].map(String::from).to_vec();
        // `done`: the step was done all the same. `back`: that machine can be asked again.
        for (done, back) in [(true, true), (true, false), (false, true), (false, false)] {
            let t = Two::new(&format!("joined-{done}-{back}"));
            let (a, cut) = (t.0.join("a/tether"), Cell::new(false));
            let r = go(&|side, step| match step {
                Step::Rest { .. } => Ok(Value::Null),
                Step::Join { .. } => {
                    cut.set(true);
                    if done {
                        t.here(side, step).unwrap();
                    }
                    Err("broken off".into())
                }
                _ if side == "b" && cut.get() && !back => Err("broken off".into()),
                step => t.here(side, step),
            }, &t.there("a", "b"));
            let opens = opens_in(&a, &resume);
            match (done, back) {
                (true, true) => {
                    assert_eq!(r.unwrap().transcript, os::slashes(&t.path(&t.said("b"))));
                    assert!(opens.unwrap_err().contains("goes on there"));
                }
                (false, true) => {
                    assert!(r.unwrap_err().contains("but the conversation is not"));
                    assert!(opens.is_ok(), "it stays here");
                }
                (_, false) => {
                    let e = r.unwrap_err();
                    assert!(e.contains("not known whether"), "{e}");
                    assert!(opens.unwrap_err().contains("whether it arrived"));
                }
            }
        }
        // All of it is there, and the account it was meant for cannot reach it.
        let t = Two::new("joined-elsewhere");
        let a = t.0.join("a/tether");
        t.go(&t.there("a", "b"), 0).unwrap();
        assert!(opens_in(&a, &resume).is_err() && opens_in(&a, &resume).is_ok());
        std::fs::create_dir_all(t.0.join("b/second")).unwrap();
        let m = Move { to_config: t.path("b/second"), ..t.there("a", "b") };
        let r = go(&|side, step| match step {
            Step::Rest { .. } => Ok(Value::Null),
            Step::Join { .. } => Err("it cannot be shared".into()),
            step => t.here(side, step),
        }, &m);
        assert!(r.unwrap_err().contains("cannot be shared") && opens_in(&a, &resume).is_ok());
        assert!(in_account("/h/x/.claude/projects/w/s.jsonl", "/h/x/.claude/") && in_account("/h/x/.claude/projects/w/s.jsonl", "~/.claude"));
        assert!(!in_account("/h/x/.claude-work/projects/w/s.jsonl", "/h/x/.claude") && !in_account("/h/x/.claude-work/projects/w/s.jsonl", "~/.claude"));
    }

    #[test]
    fn a_session_that_went_away_is_moved_from_here_only_on_purpose() {
        let t = Two::new("twice-away");
        let m = t.there("a", "b");
        t.go(&m, 0).unwrap();
        let on = Move { to_dir: t.path("b/elsewhere"), ..m };
        assert!(t.go(&on, 0).unwrap_err().contains("went to another machine"));
        assert!(!t.0.join("b/elsewhere").exists());
        t.go(&on, 0).unwrap();

        // Two moves at once, led by two machines: only one gets it.
        let t = Two::new("two-lead");
        let e = t.watched(&t.there("a", "b"), 0, false, &|_, step| {
            if matches!(step, Step::Beside { .. }) {
                let other = Step::Gone { id: ID.into(), transcript: t.path(&t.said("a")), size: 8, key: "other".into() };
                assert_eq!(t.here("a", other).unwrap(), true);
            }
        });
        assert!(e.unwrap_err().contains("Another move of this session"));
        assert_eq!(t.read(&t.said("b")), "(none)");
        assert_eq!(gone(&t.0.join("a/tether"))[ID].by.as_ref().unwrap().0, "other", "its note stays");
    }

    #[test]
    fn a_session_is_moved_once_at_a_time() {
        let one = Turn::take("twice").unwrap();
        assert!(Turn::take("twice").is_err() && Turn::take("other").is_ok());
        drop(one);
        assert!(Turn::take("twice").is_ok());
    }

    #[test]
    fn what_lies_beside_it_goes_along_from_every_account() {
        let t = Two::new("beside");
        // Shared with a second account, which alone has the folder of it and has written there.
        let second = t.said("a").replace("a/claude", "a/second");
        std::fs::create_dir_all(t.0.join(&second).parent().unwrap()).unwrap();
        std::fs::hard_link(t.0.join(t.said("a")), t.0.join(&second)).unwrap();
        t.write(&second.replace(".jsonl", "/subagents/y.jsonl"), "other\n");
        t.write(&second.replace(".jsonl", "/subagents/x.jsonl"), "sub\nlonger\n");
        t.write(&second.replace(".jsonl", "/summary.md"), "first\n");
        t.go(&t.there("a", "b"), 0).unwrap();
        let beside = |side: &str, name: &str| t.said(side).replace(".jsonl", name);
        assert_eq!(["/subagents/x.jsonl", "/subagents/y.jsonl", "/summary.md"].map(|n| t.read(&beside("b", n))), ["sub\nlonger\n", "other\n", "first\n"]);

        // One that is written anew comes back as it is now. One that only grows must fit.
        t.write(&beside("b", "/summary.md"), "anew\n");
        t.go(&t.there("b", "a"), 0).unwrap();
        assert_eq!(t.read(&beside("a", "/summary.md")), "anew\n");
        t.go(&t.there("a", "b"), 0).unwrap();
        assert_eq!(t.read(&beside("b", "/summary.md")), "anew\n", "not the old one of the second account");
        t.write(&beside("b", "/subagents/x.jsonl"), "something else\n");
        assert!(t.go(&t.there("b", "a"), 0).unwrap_err().contains("x.jsonl beside the conversation is different"));
    }

    #[test]
    fn the_account_it_opens_under_has_what_another_one_had_already() {
        for own in [false, true] {
            let t = Two::new(&format!("beside-back-{own}"));
            t.go(&t.there("a", "b"), 0).unwrap();
            // Over there a second account went on with it, and has the folder.
            let second = t.said("b").replace("b/claude", "b/second");
            std::fs::create_dir_all(t.0.join(&second).parent().unwrap()).unwrap();
            std::fs::hard_link(t.0.join(t.said("b")), t.0.join(&second)).unwrap();
            let side = |of: &str, name: &str| of.replace(".jsonl", name);
            std::fs::rename(t.0.join(side(&t.said("b"), "")), t.0.join(side(&second, ""))).unwrap();
            t.write(&side(&second, "/subagents/y.jsonl"), "other\n");
            if own {
                t.write(&side(&t.said("b"), "/subagents/x.jsonl"), "su");
                t.write(&side(&t.said("b"), "/mine"), "m\n");
            }
            t.go(&t.there("b", "a"), 0).unwrap();
            t.write(&side(&t.said("a"), "/subagents/z.jsonl"), "new\n");
            t.go(&t.there("a", "b"), 0).unwrap();
            assert_eq!(["x", "y", "z"].map(|n| t.read(&side(&t.said("b"), &format!("/subagents/{n}.jsonl")))), ["sub\n", "other\n", "new\n"], "{own}");
            assert_eq!(t.read(&side(&t.said("b"), "/mine")), if own { "m\n" } else { "(none)" });
        }
    }
}
