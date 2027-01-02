//! The notes of a project, its `.docs`, on all devices of one person, for projects where they switched it on.
//!
//! A device only ever writes in its own folder: it asks the others what they have and fetches it. Each note carries
//! how often each device has changed it, so it is known, and not guessed from a clock, whether one version came after
//! another or both were made at the same time. Then both are kept.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::{engine::general_purpose::STANDARD, Engine};
use iroh::EndpointId;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::peer::store::{identity, write_private, Peer, Store};
use crate::peer::{ask_within, id_of, machine_id, online};
use crate::shelf::now;

const DOCS: &str = ".docs";
const LOOK: Duration = Duration::from_secs(10);
/// For a device that did not answer.
const LATER: Duration = Duration::from_secs(45);
const ANSWER: Duration = Duration::from_secs(40);
/// So much is asked for at once, and the other side gives no more.
const PIECE: u64 = 1024 * 1024;
const WANTS: usize = 200;
/// One device has its turn for so long, then the notes that changed meanwhile come first again.
const TURN: Duration = Duration::from_secs(15);
/// Somebody may still be writing in a file that is younger.
const YOUNG_MS: u64 = 1500;
/// So many that vanish at once may be a mistake, and the person is asked. Or half of them.
const MANY: usize = 20;
const KEPT_DAYS: u64 = 30;
/// What is replaced is kept as well, unless it is larger.
const KEPT_BYTES: u64 = 10 * 1024 * 1024;
const PART: &str = ".tether-part";
const ALSO: &str = " (also changed on ";
const DAY_MS: u64 = 86_400_000;

/// What the person decided for one project. The newest counts on every device; without members it is off.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Share {
    pub id: String,
    pub name: String,
    pub at: u64,
    /// By machine, as every device names it: the folder of the project there.
    pub members: BTreeMap<String, String>,
}

/// One version of a note.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Ver {
    /// Empty: it was deleted.
    hash: String,
    size: u64,
    /// When the file was written, and on which device.
    at: u64,
    by: String,
    /// How many changes of each device it has in it.
    seen: BTreeMap<String, u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Note {
    v: Ver,
    /// Grows with each change here, so that others can ask for what is new.
    seq: u64,
    /// Time and size of the file when it was read last.
    disk: Option<(u64, u64)>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Index {
    /// Another one: everything is asked for again.
    epoch: String,
    seq: u64,
    notes: BTreeMap<String, Note>,
    /// Vanished here all at once. Nothing is deleted elsewhere before the person said so.
    #[serde(default)]
    gone: Vec<String>,
    /// Stay here: they look like keys, or other devices could not have that name.
    #[serde(default)]
    stay: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase")]
pub enum Step {
    /// What is new since the last time.
    Look { share: Share, epoch: String, since: u64 },
    Give { id: String, wants: Vec<Want> },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Want {
    path: String,
    hash: String,
    from: u64,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Said {
    Have { share: Share, epoch: String, seq: u64, notes: BTreeMap<String, Ver> },
    /// Switched off there, or this device does not take part any more.
    Off { share: Share },
    /// One for each that was wanted, until it is enough for once. None: it is not that version any more.
    Parts(Vec<Option<String>>),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Met {
    /// together, coming, away, old, refused
    state: &'static str,
    why: String,
    at: u64,
    left: usize,
    left_bytes: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct There {
    machine: String,
    name: String,
    folder: String,
    /// Two that may control each other. Others cannot take part.
    can: bool,
    met: Option<Met>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Shown {
    id: String,
    name: String,
    folder: String,
    notes: usize,
    bytes: u64,
    devices: Vec<There>,
    gone: Vec<String>,
    stay: Vec<String>,
    /// Second versions of notes that were changed on two devices.
    both: Vec<String>,
    /// Could not be written here, and why.
    stuck: Vec<(String, String)>,
    wrong: String,
}

/// What others have that is not here yet.
#[derive(Default)]
struct Coming {
    epoch: String,
    seq: u64,
    open: BTreeMap<String, Ver>,
}

pub struct Notes {
    dir: PathBuf,
    name: String,
    clock: fn() -> u64,
    young: u64,
    all: Mutex<HashMap<String, Arc<Index>>>,
    from: Mutex<HashMap<(String, EndpointId), Coming>>,
    met: Mutex<HashMap<(String, EndpointId), Met>>,
    stuck: Mutex<HashMap<(String, EndpointId), BTreeMap<String, String>>>,
    wrong: Mutex<HashMap<String, String>>,
    /// The person's word on what vanished: true, delete it everywhere.
    decided: Mutex<HashMap<String, bool>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

// ---------------------------------------------------------------- rules

fn is_own(p: &Peer) -> bool {
    p.controls_me && p.i_control && !p.server
}

/// What a device is called in the history of a note.
fn short(machine: &str) -> String {
    machine.trim_start_matches("peer:").chars().take(12).collect()
}

fn has_all(a: &BTreeMap<String, u64>, b: &BTreeMap<String, u64>) -> bool {
    b.iter().all(|(who, n)| a.get(who).copied().unwrap_or_default() >= *n)
}

fn joined(a: &BTreeMap<String, u64>, b: &BTreeMap<String, u64>) -> BTreeMap<String, u64> {
    let mut all = a.clone();
    for (who, n) in b {
        let had = all.entry(who.clone()).or_default();
        *had = (*had).max(*n);
    }
    all
}

/// One more change of this device. It counts from the time on: if what it knew is lost, its notes do not look older
/// than what others remember of them.
fn counted(seen: Option<&BTreeMap<String, u64>>, who: &str, now: u64) -> BTreeMap<String, u64> {
    let mut seen = seen.cloned().unwrap_or_default();
    let n = seen.entry(who.into()).or_default();
    *n = (*n + 1).max(now);
    seen
}

#[derive(Debug, PartialEq)]
enum Plan {
    Nothing,
    /// The file stays as it is, and its version is this one from now on.
    Same(Ver),
    Take(Ver),
    /// Both were changed and the other one keeps the name: what is here goes beside it.
    Both(Ver),
}

fn plan(mine: Option<&Ver>, theirs: &Ver, me: &str) -> Plan {
    let Some(m) = mine else {
        return if theirs.hash.is_empty() { Plan::Same(theirs.clone()) } else { Plan::Take(theirs.clone()) };
    };
    let (before, after) = (has_all(&m.seen, &theirs.seen), has_all(&theirs.seen, &m.seen));
    // The same history with something else in it cannot be, unless a device has lost what it knew. Then it is as if
    // both were changed.
    let odd = before && after && m.hash != theirs.hash;
    if before && !odd {
        return Plan::Nothing;
    }
    let after = after && !odd;
    if m.hash == theirs.hash {
        let newer = if after || (theirs.at, &theirs.by) > (m.at, &m.by) { theirs } else { m };
        return Plan::Same(Ver { seen: joined(&m.seen, &theirs.seen), ..newer.clone() });
    }
    if after {
        return Plan::Take(theirs.clone());
    }
    let seen = joined(&m.seen, &theirs.seen);
    if theirs.hash.is_empty() {
        // Changed here while it was deleted there: it stays, and comes back there.
        let mut seen = seen;
        *seen.entry(me.into()).or_default() += 1;
        return Plan::Same(Ver { seen, ..m.clone() });
    }
    if m.hash.is_empty() {
        return Plan::Take(Ver { seen, ..theirs.clone() });
    }
    // Both sides decide alike. The one whose version goes aside does it, so that nothing is lost on the way.
    if (m.at, &m.hash) > (theirs.at, &theirs.hash) { Plan::Nothing } else { Plan::Both(Ver { seen, ..theirs.clone() }) }
}

/// Every device can have a file of that name, and it lies inside the folder.
fn fits(path: &str) -> bool {
    const TAKEN: [&str; 4] = ["con", "prn", "aux", "nul"];
    path.len() <= 1000
        && path.split('/').all(|p| {
            let stem = p.split('.').next().unwrap_or_default().trim_end().to_lowercase();
            let port = stem.len() == 4 && (stem.starts_with("com") || stem.starts_with("lpt")) && stem.ends_with(|c: char| c.is_ascii_digit());
            !p.is_empty() && p.len() <= 250 && !p.ends_with(['.', ' ']) && !p.chars().any(|c| c.is_control() || "\\:*?\"<>|".contains(c)) && !TAKEN.contains(&stem.as_str()) && !port
        })
}

/// Never travels, and nothing is said about it.
fn skipped(name: &str) -> bool {
    [".git", ".ds_store", "thumbs.db", "desktop.ini", "__pycache__"].contains(&name.to_lowercase().as_str()) || name.ends_with(PART)
}

/// The name of something that holds a key or a password. Rather one too many than one too few.
fn holds_key(name: &str) -> bool {
    let n = name.to_lowercase();
    let example = [".example", ".sample", ".template"].iter().any(|e| n.ends_with(e));
    ((n == ".env" || n.starts_with(".env.")) && !example)
        || [".pem", ".key", ".p12", ".pfx", ".keystore", ".jks", ".ppk", ".kdbx"].iter().any(|e| n.ends_with(e))
        || (["id_rsa", "id_ed25519", "id_ecdsa", "id_dsa"].iter().any(|s| n.starts_with(s)) && !n.ends_with(".pub"))
        || [".netrc", "_netrc", ".npmrc", ".pypirc", ".pgpass", ".git-credentials", "credentials", "credentials.json", ".credentials.json"].contains(&n.as_str())
}

fn may_travel(path: &str) -> bool {
    fits(path) && !path.split('/').any(|p| skipped(p) || holds_key(p))
}

/// Where a second version goes: the same name on every device that puts it aside.
fn aside(path: &str, v: &Ver) -> String {
    let (dir, name) = path.rsplit_once('/').map_or(("", path), |(d, n)| (d, n));
    let (stem, end) = match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name, ""),
    };
    let by: String = v.by.chars().filter(|c| !c.is_control() && !"/\\:*?\"<>|()".contains(*c)).take(40).collect();
    let stem: String = stem.chars().take(120).collect();
    let name = format!("{stem}{ALSO}{}, {}, {}){end}", by.trim(), crate::persona::said::day(v.at), v.hash.get(..4).unwrap_or_default());
    if dir.is_empty() { name } else { format!("{dir}/{name}") }
}

// ---------------------------------------------------------------- files

fn ms(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// None: there is nothing. What is no plain file is an error.
fn disk(file: &Path) -> Result<Option<(u64, u64)>, String> {
    match std::fs::symlink_metadata(file) {
        Ok(m) if m.is_file() => Ok(Some((m.modified().map_or(0, |t| t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64)), m.len()))),
        Ok(_) => Err("Something else has that name here.".into()),
        Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// The file of a note. No folder on the way to it is a link that leads out of the notes.
fn place(root: &Path, path: &str) -> Result<PathBuf, String> {
    let mut at = root.to_path_buf();
    let parts: Vec<&str> = path.split('/').collect();
    for p in &parts[..parts.len() - 1] {
        at.push(p);
        match std::fs::symlink_metadata(&at) {
            Ok(m) if m.is_dir() => {}
            Ok(_) => return Err("Something else has the name of its folder here.".into()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(root.join(path))
}

struct Found {
    path: String,
    disk: (u64, u64),
}

/// All files, and the names of those that stay here. A folder that cannot be read is an error: what is in it has not vanished.
fn walk(root: &Path) -> Result<Option<(Vec<Found>, Vec<String>)>, String> {
    let (mut found, mut stay) = (Vec::new(), Vec::new());
    let mut open = vec![String::new()];
    while let Some(dir) = open.pop() {
        let at = root.join(&dir);
        let fail = |e: std::io::Error| format!("{}: {e}", at.display());
        let list = match std::fs::read_dir(&at) {
            Err(e) if dir.is_empty() && e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            list => list.map_err(fail)?,
        };
        for e in list {
            let e = e.map_err(fail)?;
            let name = e.file_name();
            let shown = name.to_string_lossy();
            if skipped(&shown) {
                continue;
            }
            let path = if dir.is_empty() { shown.to_string() } else { format!("{dir}/{shown}") };
            let about = match std::fs::symlink_metadata(e.path()) {
                Ok(about) => about,
                // It went away in between.
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(fail(e)),
            };
            if about.is_symlink() {
                continue;
            }
            if name.to_str().is_none() || !fits(&path) || holds_key(&shown) {
                stay.push(path);
            } else if about.is_dir() {
                open.push(path);
            } else if let Ok(Some(disk)) = disk(&e.path()) {
                found.push(Found { path, disk });
            }
        }
    }
    stay.sort();
    Ok(Some((found, stay)))
}

fn hex(d: impl AsRef<[u8]>) -> String {
    d.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// The sum of a file, and whether it is a private key. None: it changed while it was read.
fn read_sum(file: &Path, was: (u64, u64)) -> Option<(String, bool)> {
    let mut f = File::open(file).ok()?;
    let (mut sum, mut buf, mut first, mut key) = (Sha256::new(), vec![0u8; 256 * 1024], true, false);
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        if first {
            first = false;
            key = String::from_utf8_lossy(&buf[..n]).lines().any(|l| l.starts_with("-----BEGIN ") && l.trim_end().ends_with("PRIVATE KEY-----"));
        }
        sum.update(&buf[..n]);
    }
    (disk(file) == Ok(Some(was))).then(|| (hex(sum.finalize()), key))
}

/// Moves it, also to another disk.
fn move_to(from: &Path, to: &Path) -> Result<(), String> {
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    std::fs::copy(from, to).and_then(|_| std::fs::remove_file(from)).map_err(|e| format!("{}: {e}", to.display()))
}

fn set_time(file: &Path, at: u64) {
    if let Ok(f) = File::options().write(true).open(file) {
        let _ = f.set_modified(UNIX_EPOCH + Duration::from_millis(at));
    }
}

/// How the notes of a project travel without Tether.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Carried {
    /// They are a part of the project's repository.
    Project,
    /// They are a repository of their own that has an address.
    Own,
    No,
}

pub fn carried(folder: &Path) -> Carried {
    let has = |dir: &Path, args: &[&str]| crate::parcel::git(dir).args(args).output().is_ok_and(|o| o.status.success() && !o.stdout.is_empty());
    let docs = folder.join(DOCS);
    if docs.join(".git").exists() {
        return if has(&docs, &["remote"]) { Carried::Own } else { Carried::No };
    }
    if has(folder, &["ls-files", "--", DOCS]) { Carried::Project } else { Carried::No }
}

// ---------------------------------------------------------------- one device

impl Notes {
    pub fn at(dir: PathBuf, name: String) -> Notes {
        Notes {
            dir: dir.join("notes"),
            name,
            clock: now,
            young: YOUNG_MS,
            all: Mutex::default(),
            from: Mutex::default(),
            met: Mutex::default(),
            stuck: Mutex::default(),
            wrong: Mutex::default(),
            decided: Mutex::default(),
        }
    }

    fn base(&self) -> &Path {
        self.dir.parent().unwrap_or(&self.dir)
    }

    fn me(&self) -> Result<String, String> {
        if !self.base().join("identity.key").exists() {
            return Err("This computer is not paired with another one yet. Do that under Devices.".into());
        }
        Ok(machine_id(&identity(self.base())?.public()))
    }

    pub fn shares(&self) -> Result<Vec<Share>, String> {
        let file = self.dir.join("shares.json");
        match std::fs::read(&file) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", file.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(format!("{}: {e}", file.display())),
        }
    }

    fn change<T>(&self, f: impl FnOnce(&mut Vec<Share>) -> Result<T, String>) -> Result<T, String> {
        let path = self.dir.join("shares.lock");
        let fail = |e: std::io::Error| format!("{}: {e}", path.display());
        std::fs::create_dir_all(&self.dir).map_err(fail)?;
        let turn = File::create(&path).map_err(fail)?;
        turn.lock().map_err(fail)?;
        let had = self.shares()?;
        let mut all = had.clone();
        let out = f(&mut all)?;
        if all != had {
            write_private(&self.dir.join("shares.json"), &serde_json::to_vec(&all).map_err(|e| e.to_string())?)?;
        }
        Ok(out)
    }

    /// The person's word for a project, on this device. `key` is the same on every device. Without members it is off.
    pub fn set(&self, key: &str, name: &str, mut members: BTreeMap<String, String>) -> Result<(), String> {
        let me = self.me()?;
        if let Some(folder) = members.remove("local") {
            members.insert(me.clone(), crate::os::slashes(&folder));
        }
        if !members.is_empty() {
            let folder = members.get(&me).ok_or("This computer has to take part.")?;
            self.fit_for(Path::new(folder))?;
            if members.len() < 2 {
                return Err("Choose at least one other device.".into());
            }
        }
        // The id itself, for one that is there already: joined by hand, the project may have another key by now.
        let id = if self.shares()?.iter().any(|s| s.id == key) { key.into() } else { hex(Sha256::digest(key))[..24].to_string() };
        self.change(|all| {
            if let Some(folder) = members.get(&me) {
                free(all, &id, &me, folder)?;
            }
            let at = all.iter().find(|s| s.id == id).map_or(0, |s| s.at + 1).max((self.clock)());
            all.retain(|s| s.id != id);
            all.push(Share { id: id.clone(), name: name.into(), at, members });
            Ok(())
        })
    }

    fn fit_for(&self, folder: &Path) -> Result<(), String> {
        if !folder.is_absolute() || !folder.is_dir() {
            return Err(format!("The project's folder is not there: {}", folder.display()));
        }
        if carried(folder) == Carried::Project {
            return Err("The notes are a part of the project's repository, and travel with it.".into());
        }
        Ok(())
    }

    /// The newest word counts, whoever heard it first. Returns it.
    fn heard(&self, me: &str, theirs: Share) -> Result<Share, String> {
        if let Some(s) = self.shares()?.into_iter().find(|s| s.id == theirs.id && s.at >= theirs.at) {
            return Ok(s);
        }
        if theirs.id.len() != 24 || !theirs.id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("This project cannot be read.".into());
        }
        if let Some(folder) = theirs.members.get(me) {
            self.fit_for(Path::new(folder))?;
        }
        self.change(|all| {
            if let Some(folder) = theirs.members.get(me) {
                free(all, &theirs.id, me, folder)?;
            }
            all.retain(|s| s.id != theirs.id);
            all.push(theirs.clone());
            Ok(theirs)
        })
    }

    fn index(&self, id: &str) -> Arc<Index> {
        let mut all = lock(&self.all);
        Arc::clone(all.entry(id.into()).or_insert_with(|| {
            let kept = std::fs::read(self.dir.join(format!("{id}.json"))).ok().and_then(|b| serde_json::from_slice::<Index>(&b).ok());
            Arc::new(kept.unwrap_or_else(|| Index { epoch: crate::ask::new_key()[..16].into(), ..Index::default() }))
        }))
    }

    fn keep(&self, id: &str, index: Index) -> Result<(), String> {
        let bytes = serde_json::to_vec(&index).map_err(|e| e.to_string())?;
        lock(&self.all).insert(id.into(), Arc::new(index));
        write_private(&self.dir.join(format!("{id}.json")), &bytes)
    }

    fn root(folder: &str) -> Result<PathBuf, String> {
        if !Path::new(folder).is_dir() {
            return Err("The project's folder is not there.".into());
        }
        let root = Path::new(folder).join(DOCS);
        // It may be a link itself, to where the person keeps it.
        Ok(if root.exists() { crate::os::canonical(&root).map_err(|e| format!("{}: {e}", root.display()))? } else { root })
    }

    /// Takes in what changed in the folder here.
    fn look(&self, share: &Share, me: &str) -> Result<(), String> {
        let folder = share.members.get(me).ok_or("This computer does not take part.")?;
        let root = Self::root(folder)?;
        let had = self.index(&share.id);
        let who = short(me);
        let walked = walk(&root)?;
        let no_folder = walked.is_none();
        let (found, mut stay) = walked.unwrap_or_default();
        let mut next: Option<Index> = None;
        let now = (self.clock)();
        let mut here = HashSet::new();
        for f in &found {
            here.insert(f.path.as_str());
            let was = had.notes.get(&f.path);
            if was.is_some_and(|n| n.disk == Some(f.disk)) {
                continue;
            }
            let age = now.checked_sub(f.disk.0 / 1_000_000);
            if age.is_some_and(|a| a < self.young) {
                continue;
            }
            // One that cannot be read just now is there all the same.
            let Some((hash, key)) = read_sum(&root.join(&f.path), f.disk) else { continue };
            if key {
                stay.push(f.path.clone());
                continue;
            }
            let all = next.get_or_insert_with(|| (*had).clone());
            if let Some(n) = all.notes.get_mut(&f.path).filter(|n| n.v.hash == hash) {
                n.disk = Some(f.disk);
                continue;
            }
            let seen = counted(was.map(|n| &n.v.seen), &who, now);
            let v = Ver { hash, size: f.disk.1, at: f.disk.0 / 1_000_000, by: self.name.clone(), seen };
            all.put(&f.path, v, Some(f.disk));
        }
        let living = had.notes.values().filter(|n| !n.v.hash.is_empty()).count();
        // What was there and now only looks like a key has not been deleted.
        let missing: Vec<String> = had.notes.iter().filter(|(p, n)| !n.v.hash.is_empty() && !here.contains(p.as_str()) && !stay.contains(p)).map(|(p, _)| p.clone()).collect();
        let many = !missing.is_empty() && (no_folder || missing.len() > MANY || (missing.len() > 2 && missing.len() * 2 >= living));
        let word = lock(&self.decided).remove(&share.id);
        let mut gone = Vec::new();
        if !missing.is_empty() {
            match word {
                Some(false) => {
                    let all = next.get_or_insert_with(|| (*had).clone());
                    for p in &missing {
                        all.notes.remove(p);
                    }
                    // Everything is asked for again.
                    lock(&self.from).retain(|(id, _), _| *id != share.id);
                }
                None if many => gone = missing,
                // The person saw `gone`. What vanished after that is a question of its own.
                Some(true) if missing.iter().any(|p| !had.gone.contains(p)) && many => gone = missing,
                _ => {
                    let all = next.get_or_insert_with(|| (*had).clone());
                    for p in &missing {
                        let seen = counted(Some(&had.notes[p].v.seen), &who, now);
                        all.put(p, Ver { hash: String::new(), size: 0, at: now, by: self.name.clone(), seen }, None);
                    }
                }
            }
        }
        if gone != had.gone || stay != had.stay {
            let all = next.get_or_insert_with(|| (*had).clone());
            (all.gone, all.stay) = (gone, stay);
        }
        match next {
            Some(next) => self.keep(&share.id, next),
            None => Ok(()),
        }
    }

    /// Another device asks.
    pub fn answer(&self, from: &EndpointId, step: Step) -> Result<Said, String> {
        if !Store::open(self.base())?.get(from).is_some_and(|p| is_own(&p)) {
            return Err("Notes travel only between two computers that may control each other.".into());
        }
        let me = self.me()?;
        let them = machine_id(from);
        match step {
            Step::Look { share, epoch, since } => {
                let share = self.heard(&me, share)?;
                if !share.members.contains_key(&me) || !share.members.contains_key(&them) {
                    return Ok(Said::Off { share });
                }
                let all = self.index(&share.id);
                let since = if epoch == all.epoch { since } else { 0 };
                let notes = all.notes.iter().filter(|(_, n)| n.seq > since).map(|(p, n)| (p.clone(), n.v.clone())).collect();
                Ok(Said::Have { share, epoch: all.epoch.clone(), seq: all.seq, notes })
            }
            Step::Give { id, wants } => {
                let share = self.shares()?.into_iter().find(|s| s.id == id && s.members.contains_key(&them)).ok_or("These notes do not travel any more.")?;
                let root = Self::root(share.members.get(&me).ok_or("These notes do not travel any more.")?)?;
                let all = self.index(&id);
                let (mut out, mut left) = (Vec::new(), PIECE);
                for w in wants.iter().take(WANTS) {
                    if left == 0 {
                        break;
                    }
                    let known = all.notes.get(&w.path).filter(|n| n.v.hash == w.hash && !w.hash.is_empty() && may_travel(&w.path));
                    let bytes = known.and_then(|n| {
                        let file = place(&root, &w.path).ok()?;
                        if disk(&file).ok()? != n.disk {
                            return None;
                        }
                        let mut f = File::open(file).ok()?;
                        f.seek(SeekFrom::Start(w.from)).ok()?;
                        let mut bytes = Vec::new();
                        f.take(left).read_to_end(&mut bytes).ok()?;
                        Some(bytes)
                    });
                    left -= bytes.as_ref().map_or(0, |b| b.len() as u64);
                    out.push(bytes.map(|b| STANDARD.encode(b)));
                }
                Ok(Said::Parts(out))
            }
        }
    }

    fn part(&self, id: &str, hash: &str) -> PathBuf {
        self.dir.join("parts").join(id).join(hash)
    }

    /// Where a note of today goes that is deleted or replaced here.
    fn bin(&self, id: &str, path: &str, hash: &str) -> PathBuf {
        let day = (self.clock)() / DAY_MS;
        let (stem, end) = match path.rfind('.').filter(|i| *i > path.rfind('/').map_or(0, |s| s + 1)) {
            Some(i) => path.split_at(i),
            None => (path, ""),
        };
        self.dir.join("bin").join(day.to_string()).join(id).join(format!("{stem}~{}{end}", hash.get(..6).unwrap_or_default()))
    }

    fn sweep(&self) {
        let today = (self.clock)() / DAY_MS;
        for e in std::fs::read_dir(self.dir.join("bin")).into_iter().flatten().flatten() {
            if e.file_name().to_str().and_then(|n| n.parse::<u64>().ok()).is_some_and(|day| day + KEPT_DAYS < today) {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }

    /// Makes one note as another device has it. Ok(false): not now, the folder here has moved on.
    fn take(&self, share: &Share, root: &Path, all: &mut Index, path: &str, plan: Plan) -> Result<bool, String> {
        let file = place(root, path)?;
        let mine = all.notes.get(path).cloned();
        let lies = disk(&file)?;
        if lies != mine.as_ref().and_then(|n| n.disk) {
            return Ok(false);
        }
        let (v, beside) = match plan {
            Plan::Nothing => return Ok(true),
            Plan::Same(v) => {
                all.put(path, v, lies);
                return Ok(true);
            }
            Plan::Take(v) => (v, false),
            Plan::Both(v) => (v, true),
        };
        if v.hash.is_empty() {
            if let (Some(_), Some(m)) = (lies, &mine) {
                move_to(&file, &self.bin(&share.id, path, &m.v.hash))?;
                // Folders that it leaves empty.
                let mut up = file.parent();
                while let Some(dir) = up.filter(|d| *d != root && d.starts_with(root)) {
                    if std::fs::remove_dir(dir).is_err() {
                        break;
                    }
                    up = dir.parent();
                }
            }
            all.put(path, v, None);
            return Ok(true);
        }
        let other = all.notes.iter().any(|(p, n)| p != path && !n.v.hash.is_empty() && p.to_lowercase() == path.to_lowercase());
        if other && cfg!(any(windows, target_os = "macos")) {
            return Err("There is a note here whose name differs only in capital letters.".into());
        }
        let fail = |e: std::io::Error| e.to_string();
        let part = self.part(&share.id, &v.hash);
        let dir = file.parent().unwrap_or(root);
        std::fs::create_dir_all(dir).map_err(fail)?;
        let next = dir.join(format!(".{}{PART}", &v.hash[..16]));
        std::fs::copy(&part, &next).and_then(|_| File::options().write(true).open(&next)?.sync_all()).map_err(|e| {
            let _ = std::fs::remove_file(&next);
            fail(e)
        })?;
        let placed = (|| {
            if let (Some((_, size)), Some(m)) = (lies, &mine) {
                #[cfg(unix)]
                if let Ok(about) = std::fs::metadata(&file) {
                    let _ = std::fs::set_permissions(&next, about.permissions());
                }
                if beside {
                    let to = aside(path, &m.v);
                    let copy = place(root, &to)?;
                    if disk(&copy)?.is_none() {
                        std::fs::copy(&file, &copy).map_err(fail)?;
                        set_time(&copy, m.v.at);
                        let seen = [(short(&self.me()?), 1)].into();
                        all.put(&to, Ver { seen, ..m.v.clone() }, disk(&copy)?);
                    }
                } else if size <= KEPT_BYTES {
                    let kept = self.bin(&share.id, path, &m.v.hash);
                    std::fs::create_dir_all(kept.parent().unwrap_or(&self.dir)).map_err(fail)?;
                    std::fs::copy(&file, &kept).map_err(fail)?;
                }
            }
            set_time(&next, v.at);
            // Somebody may have written in it since.
            if disk(&file)? != lies {
                return Ok(false);
            }
            std::fs::rename(&next, &file).map_err(fail)?;
            Ok(true)
        })();
        if !matches!(placed, Ok(true)) {
            let _ = std::fs::remove_file(&next);
            return placed;
        }
        let _ = std::fs::remove_file(&part);
        all.put(path, v, disk(&file)?);
        Ok(true)
    }

    /// Fetches what one other device has. `ask` carries a step there.
    pub fn fetch(&self, share: &Share, them: &EndpointId, ask: impl Fn(Step) -> Result<Said, String>) -> Met {
        let at = (self.clock)();
        let met = |state, why: String, left, left_bytes| Met { state, why, at, left, left_bytes };
        match self.try_fetch(share, them, ask) {
            Ok(None) => met("off", String::new(), 0, 0),
            Ok(Some((0, _))) => met("together", String::new(), 0, 0),
            Ok(Some((left, bytes))) => met("coming", String::new(), left, bytes),
            Err(e) if e.contains("does not know \"notes_step\"") => met("old", String::new(), 0, 0),
            Err(e) => met("away", e, 0, 0),
        }
    }

    fn try_fetch(&self, share: &Share, them: &EndpointId, ask: impl Fn(Step) -> Result<Said, String>) -> Result<Option<(usize, u64)>, String> {
        let me = self.me()?;
        let who = short(&me);
        let slot = (share.id.clone(), *them);
        let (epoch, since) = lock(&self.from).get(&slot).map(|f| (f.epoch.clone(), f.seq)).unwrap_or_default();
        let (share, epoch, seq, new) = match ask(Step::Look { share: share.clone(), epoch: epoch.clone(), since })? {
            Said::Have { share, epoch, seq, notes } => (self.heard(&me, share)?, epoch, seq, notes),
            Said::Off { share } => {
                self.heard(&me, share)?;
                return Ok(None);
            }
            Said::Parts(_) => return Err(crate::peer::service::OTHER_VERSION.into()),
        };
        let Some(folder) = share.members.get(&me).filter(|_| share.members.contains_key(&machine_id(them))) else { return Ok(None) };
        let root = Self::root(folder)?;
        let mut open = {
            let mut from = lock(&self.from);
            let f = from.entry(slot.clone()).or_default();
            if f.epoch != epoch {
                *f = Coming::default();
            }
            (f.epoch, f.seq) = (epoch, seq);
            f.open.extend(new);
            std::mem::take(&mut f.open)
        };
        if open.is_empty() {
            lock(&self.stuck).remove(&slot);
            return Ok(Some((0, 0)));
        }
        let mut all = (*self.index(&share.id)).clone();
        let before = all.seq;
        let mut stuck: BTreeMap<String, String> = BTreeMap::new();
        let end = Instant::now() + TURN;

        // First what needs nothing from there: the same already, and what was deleted.
        let mut later = BTreeMap::new();
        let mut wants: Vec<(String, Ver)> = Vec::new();
        for (path, v) in std::mem::take(&mut open) {
            if !may_travel(&path) || (!v.hash.is_empty() && (v.hash.len() != 64 || !v.hash.bytes().all(|b| b.is_ascii_hexdigit()))) {
                continue;
            }
            match plan(all.notes.get(&path).map(|n| &n.v), &v, &who) {
                Plan::Nothing => {}
                Plan::Take(new) | Plan::Both(new) if !new.hash.is_empty() => wants.push((path, v)),
                p => match self.take(&share, &root, &mut all, &path, p) {
                    Ok(true) => {}
                    Ok(false) => drop(later.insert(path, v)),
                    Err(e) => {
                        stuck.insert(path.clone(), e);
                        later.insert(path, v);
                    }
                },
            }
        }
        // Small ones first: a large one never holds up a note.
        wants.sort_by(|a, b| (a.1.size, &a.0).cmp(&(b.1.size, &b.0)));
        let mut wants = std::collections::VecDeque::from(wants);
        let mut trouble = None;
        while !wants.is_empty() && Instant::now() < end {
            let (mut some, mut sum) = (Vec::new(), 0);
            while let Some((path, v)) = wants.front() {
                let has = std::fs::metadata(self.part(&share.id, &v.hash)).map_or(0, |m| m.len()).min(v.size);
                if !some.is_empty() && (sum + v.size - has > PIECE || some.len() == WANTS) {
                    break;
                }
                sum += v.size - has;
                some.push((path.clone(), v.clone(), has));
                wants.pop_front();
            }
            let ask_for: Vec<Want> = some.iter().map(|(path, v, has)| Want { path: path.clone(), hash: v.hash.clone(), from: *has }).collect();
            let parts = match ask(Step::Give { id: share.id.clone(), wants: ask_for }) {
                Ok(Said::Parts(parts)) => parts,
                Ok(_) => {
                    trouble = Some(crate::peer::service::OTHER_VERSION.to_string());
                    later.extend(some.into_iter().map(|(p, v, _)| (p, v)));
                    break;
                }
                Err(e) => {
                    trouble = Some(e);
                    later.extend(some.into_iter().map(|(p, v, _)| (p, v)));
                    break;
                }
            };
            if parts.is_empty() {
                trouble = Some("The other device sent nothing.".into());
                later.extend(some.into_iter().map(|(p, v, _)| (p, v)));
                break;
            }
            let mut parts = parts.into_iter();
            for (path, v, has) in some.into_iter() {
                let Some(part) = parts.next() else {
                    // It was enough for once.
                    wants.push_front((path, v));
                    continue;
                };
                // Another version by now. It comes with what is new the next time.
                let Some(bytes) = part.and_then(|t| STANDARD.decode(t).ok()) else {
                    later.insert(path, v);
                    continue;
                };
                match self.add(&share.id, &v, has, &bytes) {
                    Ok(true) => {}
                    Ok(false) if bytes.is_empty() => {
                        later.insert(path, v);
                        continue;
                    }
                    Ok(false) => {
                        wants.push_front((path, v));
                        continue;
                    }
                    Err(e) => {
                        stuck.insert(path.clone(), e);
                        later.insert(path, v);
                        continue;
                    }
                }
                // Two notes may hold the same.
                if !self.part(&share.id, &v.hash).exists() {
                    later.insert(path, v);
                    continue;
                }
                let p = plan(all.notes.get(&path).map(|n| &n.v), &v, &who);
                match self.take(&share, &root, &mut all, &path, p) {
                    Ok(true) => {}
                    Ok(false) => drop(later.insert(path, v)),
                    Err(e) => {
                        stuck.insert(path.clone(), e);
                        later.insert(path, v);
                    }
                }
            }
        }
        later.extend(wants);
        let left = (later.len(), later.values().map(|v| v.size).sum());
        if let Some(f) = lock(&self.from).get_mut(&slot) {
            // What came in meanwhile is newer.
            for (p, v) in later {
                f.open.entry(p).or_insert(v);
            }
        }
        lock(&self.stuck).insert(slot.clone(), stuck);
        if all.seq != before {
            self.keep(&share.id, all).inspect_err(|_| drop(lock(&self.from).remove(&slot)))?;
        }
        match trouble {
            Some(e) => Err(e),
            None => Ok(Some(left)),
        }
    }

    /// Puts a piece to what has come of a version. Ok(true): it is whole, and is what it should be.
    fn add(&self, id: &str, v: &Ver, has: u64, bytes: &[u8]) -> Result<bool, String> {
        let part = self.part(id, &v.hash);
        let fail = |e: std::io::Error| e.to_string();
        std::fs::create_dir_all(part.parent().unwrap_or(&self.dir)).map_err(fail)?;
        let mut f = File::options().create(true).write(true).truncate(false).open(&part).map_err(fail)?;
        f.set_len(has).and_then(|()| f.seek(SeekFrom::End(0))).and_then(|_| f.write_all(bytes)).map_err(fail)?;
        drop(f);
        if has + (bytes.len() as u64) < v.size {
            return Ok(false);
        }
        let about = disk(&part)?.unwrap_or_default();
        if read_sum(&part, about).is_some_and(|(hash, _)| hash == v.hash) {
            return Ok(true);
        }
        let _ = std::fs::remove_file(&part);
        Err("It did not arrive whole. Tether tries again.".into())
    }

    pub fn about(&self) -> Result<Vec<Shown>, String> {
        let shares = self.shares()?;
        if shares.iter().all(|s| s.members.is_empty()) {
            return Ok(Vec::new());
        }
        let me = self.me()?;
        let peers = Store::open(self.base())?.all();
        let shown = shares.into_iter().filter(|s| s.members.contains_key(&me)).map(|s| {
            let all = self.index(&s.id);
            let living = || all.notes.iter().filter(|(_, n)| !n.v.hash.is_empty());
            let devices = s.members.iter().filter(|(m, _)| **m != me).map(|(m, folder)| {
                let id = id_of(m).and_then(|r| r.ok());
                let p = peers.iter().find(|p| Some(p.id) == id);
                let met = id.and_then(|id| lock(&self.met).get(&(s.id.clone(), id)).cloned());
                There { machine: m.clone(), name: p.map(|p| p.name.clone()).unwrap_or_default(), folder: folder.clone(), can: p.is_some_and(is_own), met }
            });
            Shown {
                devices: devices.collect(),
                notes: living().count(),
                bytes: living().map(|(_, n)| n.v.size).sum(),
                gone: all.gone.clone(),
                stay: all.stay.clone(),
                both: living().filter(|(p, _)| p.contains(ALSO)).map(|(p, _)| p.clone()).collect(),
                stuck: lock(&self.stuck).iter().filter(|((id, _), _)| *id == s.id).flat_map(|(_, all)| all.clone()).collect::<BTreeMap<_, _>>().into_iter().collect(),
                wrong: lock(&self.wrong).get(&s.id).cloned().unwrap_or_default(),
                folder: s.members[&me].clone(),
                id: s.id,
                name: s.name,
            }
        });
        Ok(shown.collect())
    }

    pub fn decide(&self, id: &str, delete: bool) {
        lock(&self.decided).insert(id.into(), delete);
    }

    /// For as long as Tether runs. `told` hears when something is there that the person should see.
    fn keep_together(&self, told: impl Fn()) {
        let mut next: HashMap<(String, EndpointId), Instant> = HashMap::new();
        let mut looks: HashMap<String, Instant> = HashMap::new();
        let (mut swept, mut before) = (None::<Instant>, None);
        loop {
            std::thread::sleep(Duration::from_secs(1));
            let Some(on) = online().ok().and_then(|_| self.shares().ok()).map(|mut all| {
                all.retain(|s| !s.members.is_empty());
                all
            }) else { continue };
            if on.is_empty() {
                continue;
            }
            let Ok(me) = self.me() else { continue };
            if swept.is_none_or(|t| t.elapsed() > Duration::from_secs(3600)) {
                swept = Some(Instant::now());
                self.sweep();
            }
            let peers = Store::open(self.base()).map(|s| s.all()).unwrap_or_default();
            for s in on.iter().filter(|s| s.members.contains_key(&me)) {
                let asked = lock(&self.decided).contains_key(&s.id);
                if asked || looks.get(&s.id).is_none_or(|t| *t <= Instant::now()) {
                    let began = Instant::now();
                    let wrong = self.look(s, &me).err().unwrap_or_default();
                    let bad = !wrong.is_empty();
                    lock(&self.wrong).insert(s.id.clone(), wrong);
                    // A large folder is not read all the time.
                    looks.insert(s.id.clone(), Instant::now() + LOOK.max(began.elapsed() * 20));
                    if bad {
                        continue;
                    }
                }
                for p in peers.iter().filter(|p| is_own(p) && s.members.contains_key(&machine_id(&p.id))) {
                    let slot = (s.id.clone(), p.id);
                    if next.get(&slot).is_some_and(|t| *t > Instant::now()) {
                        continue;
                    }
                    let machine = machine_id(&p.id);
                    let met = self.fetch(s, &p.id, |step| ask_within(&machine, "notes_step", json!(step), ANSWER).unwrap_or_else(|| Err("not a paired machine".into())));
                    let wait = match met.state {
                        "coming" if lock(&self.stuck).get(&slot).is_none_or(|s| s.is_empty()) => Duration::from_secs(1),
                        "together" | "coming" => LOOK,
                        _ => LATER,
                    };
                    next.insert(slot.clone(), Instant::now() + wait);
                    lock(&self.met).insert(slot, met);
                }
            }
            let sees: Vec<_> = self.about().unwrap_or_default().into_iter().map(|s| (s.id, s.both, s.gone)).collect();
            if before.as_ref() != Some(&sees) {
                // Not for what was there when Tether began, unless it waits for the person.
                if before.is_some() || sees.iter().any(|(.., gone)| !gone.is_empty()) {
                    told();
                }
                before = Some(sees);
            }
        }
    }
}

/// No other project may have that folder.
fn free(all: &[Share], id: &str, me: &str, folder: &str) -> Result<(), String> {
    match all.iter().find(|s| s.id != id && s.members.get(me).is_some_and(|f| f == folder)) {
        Some(s) => Err(format!("The notes of this folder travel already, as \"{}\".", s.name)),
        None => Ok(()),
    }
}

impl Index {
    fn put(&mut self, path: &str, v: Ver, disk: Option<(u64, u64)>) {
        self.seq += 1;
        self.notes.insert(path.into(), Note { v, seq: self.seq, disk });
    }
}

pub fn here() -> &'static Notes {
    static HERE: OnceLock<Notes> = OnceLock::new();
    HERE.get_or_init(|| {
        let smoke = std::env::var_os("TETHER_SMOKE").is_some_and(|v| !v.is_empty());
        let dir = if smoke { std::env::temp_dir().join(format!("tether-smoke-{}", std::process::id())) } else { crate::machines::config_dir() };
        Notes::at(dir, crate::cli::me().name)
    })
}

pub fn watch(told: impl Fn() + Send + 'static) {
    std::thread::spawn(move || here().keep_together(told));
}

#[cfg(feature = "gui")]
pub mod commands {
    use super::{carried, here, Carried, Shown};
    use std::collections::BTreeMap;

    async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
        tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
    }

    #[tauri::command]
    pub async fn notes_about() -> Result<Vec<Shown>, String> {
        blocking(|| here().about()).await
    }

    #[tauri::command]
    pub async fn notes_carried(folder: String) -> Result<Carried, String> {
        blocking(move || Ok(carried(std::path::Path::new(&folder)))).await
    }

    #[tauri::command]
    pub async fn notes_set(key: String, name: String, members: BTreeMap<String, String>) -> Result<(), String> {
        blocking(move || here().set(&key, &name, members)).await
    }

    #[tauri::command]
    pub async fn notes_decide(id: String, delete: bool) -> Result<(), String> {
        blocking(move || {
            here().decide(&id, delete);
            Ok(())
        })
        .await
    }
}

#[cfg(test)]
mod tests;
