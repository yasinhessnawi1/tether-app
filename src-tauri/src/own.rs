//! Tether's own settings that can be the same on all computers of one person: names of sessions,
//! the archive, project buttons and the theme. They lie in one file here, each with the time of
//! its last change. Computers that are paired both ways swap them once the person has said yes on
//! each of them, and for every single entry the newest change counts.

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use iroh::EndpointId;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use crate::peer::store::{identity, write_private, Peer, Store};
use crate::peer::{ask_within, id_of, machine_id, online};
use crate::shelf::now;

/// All that is ever shared. What is not named here stays on its computer.
const KINDS: [&str; 4] = ["name", "mark", "button", "choice"];
/// What each device has for itself, as `settings::fits` allows it. It never travels.
pub(crate) const HERE: &str = "here";
/// Of each kind the newest are kept.
const KEEP: usize = 5000;
/// The longest key, and the longest value.
const LONG: usize = 4096;
/// The year 2100. A later time is a mistake, and nothing could be newer.
const LAST: u64 = 4_102_444_800_000;
/// For what was there before entries had a time: every real change is newer.
const OLD: u64 = 1;
const LOOK: Duration = Duration::from_secs(60);
/// For a computer that did not answer.
const LATER: Duration = Duration::from_secs(120);
const ANSWER: Duration = Duration::from_secs(20);
/// How long another computer counts as one that asks: longer than it waits between two times.
const ASKS_MS: u64 = 5 * 60_000;
const GONE: &str = "Tether's file for its settings is not there. Open Tether again.";

/// One setting. A value of null: it was taken away. That is kept, or another computer would bring it back.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    at: u64,
    value: Value,
}

fn is_kind(kind: &str) -> bool {
    kind == HERE || KINDS.contains(&kind)
}

/// By kind and key.
pub type All = BTreeMap<String, BTreeMap<String, Entry>>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Data {
    v: u64,
    /// The person said yes on this computer.
    #[serde(default)]
    share: bool,
    /// They said no to it, or stopped it: what other computers offer is not brought up again.
    #[serde(default)]
    declined: bool,
    #[serde(default)]
    all: All,
    /// From a newer Tether: kept, not used.
    #[serde(flatten)]
    rest: Map<String, Value>,
}

impl Default for Data {
    fn default() -> Data {
        Data { v: 1, share: false, declined: false, all: All::new(), rest: Map::new() }
    }
}

/// A setting as the page kept it before there was this file.
#[derive(Deserialize)]
pub struct Old {
    kind: String,
    key: String,
    value: Value,
    /// Known only for some.
    at: Option<u64>,
}

#[derive(Deserialize)]
pub struct Change {
    kind: String,
    key: String,
    value: Value,
    /// Not the person's doing: a change they make elsewhere wins over it.
    #[serde(default)]
    quiet: bool,
}

#[derive(Debug, Serialize)]
pub struct Shown {
    all: Vec<(String, String, Value)>,
    /// Where a damaged file was put.
    damaged: Option<String>,
}

/// What one computer asks of another.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase")]
pub enum Step {
    /// A sum for each kind; the other side answers with all entries of those that are not the same there.
    Look { sums: BTreeMap<String, String> },
    Take { all: All },
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Said {
    /// The person has said yes there too.
    pub on: bool,
    #[serde(default)]
    pub all: All,
}

/// How the last swap with a computer ended.
#[derive(Clone, Debug, PartialEq)]
pub enum Met {
    Together,
    /// The person has not said yes there.
    Waits,
    /// Its Tether does not know of this.
    Old,
    Away(String),
}

#[derive(Debug, Serialize)]
pub struct There {
    machine: String,
    name: String,
    state: &'static str,
    /// Why it was not reached.
    why: String,
    at: u64,
}

#[derive(Debug, Serialize)]
pub struct About {
    on: bool,
    machines: Vec<There>,
    /// Computers that share, while this one does not.
    asking: Vec<String>,
    /// The person does not want to hear of those.
    declined: bool,
    /// How many of each kind leave this computer.
    counts: BTreeMap<&'static str, usize>,
    /// The keys of buttons that stay here because their address seems to hold a key.
    held: Vec<String>,
}

enum Bad {
    Damaged,
    Other(String),
}

pub struct Own {
    dir: PathBuf,
    clock: fn() -> u64,
    met: Mutex<HashMap<EndpointId, (Met, u64)>>,
    asking: Mutex<HashMap<EndpointId, u64>>,
}

pub(crate) fn stamp(path: &std::path::Path) -> Option<(SystemTime, u64)> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.modified().ok()?, m.len()))
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

// ---------------------------------------------------------------- rules

/// One of the person's own computers, not a server: the two may do everything on each other anyway.
fn is_own(p: &Peer) -> bool {
    p.controls_me && p.i_control && !p.server
}

fn newer(a: &Entry, b: &Entry) -> bool {
    // The same time: any rule will do that both sides decide alike by.
    a.at > b.at || (a.at == b.at && a.value.to_string() > b.value.to_string())
}

/// The machine at the front of a key or a place, and the rest with `mark`.
fn split(text: &str, mark: char) -> Option<(&str, &str)> {
    let skip = if text.starts_with("peer:") { "peer:".len() } else { 0 };
    Some(text.split_at(skip + text[skip..].find(mark)?))
}

/// The entry with another name for the machine it belongs to; None when `machine` has none for it.
fn turned(kind: &str, key: &str, e: &Entry, machine: impl Fn(&str) -> Option<String>) -> Option<(String, Entry)> {
    let turn = |text: &str, mark| split(text, mark).and_then(|(m, rest)| Some(machine(m)? + rest));
    match kind {
        "mark" => Some((turn(key, ':')?, e.clone())),
        "button" if !e.value.is_null() => {
            let mut e = e.clone();
            let place = turn(e.value["place"].as_str()?, '|')?;
            e.value["place"] = place.into();
            Some((key.into(), e))
        }
        _ => Some((key.into(), e.clone())),
    }
}

fn is_peer(machine: &str) -> bool {
    matches!(id_of(machine), Some(Ok(id)) if machine_id(&id) == machine)
}

/// As every computer understands it. An ssh alias means something only here.
fn outward(me: &str, kind: &str, key: &str, e: &Entry) -> Option<(String, Entry)> {
    turned(kind, key, e, |m| if m == "local" { Some(me.into()) } else { is_peer(m).then(|| m.into()) })
}

fn inward(me: &str, kind: &str, key: &str, e: &Entry) -> Option<(String, Entry)> {
    turned(kind, key, e, |m| if m == me { Some("local".into()) } else { is_peer(m).then(|| m.into()) })
}

fn line(text: &str, max: usize) -> bool {
    !text.trim().is_empty() && text.chars().count() <= max && !text.chars().any(char::is_control)
}

/// https, or http on the computer itself, as `remote_view::is_web_page`; that one is only in the app.
fn is_address(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once("://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let name = if host.starts_with('[') { host.split_inclusive(']').next() } else { host.split(':').next() }.unwrap_or_default();
    let here = matches!(name, "localhost" | "127.0.0.1" | "[::1]") || name.ends_with(".localhost");
    !name.is_empty() && !host.contains('@') && !url.chars().any(|c| c.is_whitespace() || c.is_control()) && (scheme == "https" || (scheme == "http" && here))
}

/// Seems to hold a key: `?token=…`, or anywhere after the host a long run of letters and digits
/// that nobody typed, as in `/embed/eyJ…`. Rather one too many than one too few.
fn holds_key(url: &str) -> bool {
    const WORDS: [&str; 15] = ["token", "key", "secret", "pass", "pwd", "sig", "auth", "code", "jwt", "sess", "cred", "access", "share", "invite", "otp"];
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let Some(host) = rest.find(['/', '?', '#']) else { return false };
    let rest = &rest[host..];
    let named = rest.split(['/', '?', '&', '#', ';']).filter_map(|p| p.split_once('=')).any(|(name, value)| {
        let name = name.to_lowercase();
        !value.is_empty() && (name.ends_with("sid") || WORDS.iter().any(|w| name.contains(w)))
    });
    let random = |run: &str| run.len() >= 16 && run.contains(|c: char| c.is_ascii_digit()) && run.contains(|c: char| c.is_ascii_alphabetic());
    named || rest.split(|c: char| !c.is_ascii_alphanumeric()).any(random)
}

/// What may travel, checked when it leaves and when it arrives.
fn fit(kind: &str, key: &str, e: &Entry) -> bool {
    let v = &e.value;
    if !(OLD..=LAST).contains(&e.at) || !line(key, LONG) || v.to_string().len() > LONG {
        return false;
    }
    if kind == "choice" {
        return match key {
            "theme" => v.is_null() || matches!(v.as_str(), Some("dark" | "light")),
            "archiveDays" => v.is_null() || matches!(v.as_u64(), Some(0 | 7 | 14 | 30)),
            _ => false,
        };
    }
    if !KINDS.contains(&kind) || v.is_null() {
        return KINDS.contains(&kind);
    }
    let text = |name: &str| v[name].as_str().unwrap_or_default();
    match kind {
        "name" => v.as_str().is_some_and(|n| line(n, 80)),
        "mark" => matches!(text("to"), "archive" | "keep") && v["at"].is_number(),
        _ => {
            let repo = v["repo"].is_null() || (line(text("repo"), 300) && text("repo").starts_with("https://github.com/"));
            line(text("name"), 40) && is_address(text("url")) && !holds_key(text("url")) && line(text("place"), LONG) && v["pos"].is_number() && repo
        }
    }
}

/// The entry as it goes to other computers. A button that may not travel is taken away there: an
/// older address of it would live on, and a change made to that would come back over this one.
fn leaves(me: &str, kind: &str, key: &str, e: &Entry) -> Option<(String, Entry)> {
    let (key, mut e) = outward(me, kind, key, e)?;
    if kind == "button" && !fit(kind, &key, &e) {
        e.value = Value::Null;
    }
    fit(kind, &key, &e).then_some((key, e))
}

/// The entries of a kind that go to other computers, as they go there.
fn going(data: &Data, me: &str, kind: &str) -> BTreeMap<String, Entry> {
    data.all.get(kind).into_iter().flatten().filter_map(|(key, e)| leaves(me, kind, key, e)).collect()
}

fn sum(all: &BTreeMap<String, Entry>) -> String {
    Sha256::digest(json!(all).to_string()).iter().map(|b| format!("{b:02x}")).collect()
}

/// Takes what is newer.
fn merge(data: &mut Data, me: &str, theirs: &All) {
    for kind in KINDS {
        for (key, e) in theirs.get(kind).into_iter().flatten().filter(|(key, e)| fit(kind, key, e)) {
            let Some((key, new)) = inward(me, kind, key, e) else { continue };
            let all = data.all.entry(kind.into()).or_default();
            // Compared as both sides see it: "local" is another word on each.
            let had = all.get(&key).cloned();
            let seen = had.clone().map(|h| leaves(me, kind, &key, &h).map_or(h, |(_, e)| e));
            if seen.as_ref().is_some_and(|seen| !newer(e, seen)) {
                continue;
            }
            // Changed there before they heard that it stays here: this one goes on by itself.
            if let Some(h) = had.filter(|h| !h.value.is_null() && seen.is_some_and(|s| s.value.is_null())) {
                all.insert(format!("{key}+{}", h.at), h);
            }
            all.insert(key, new);
        }
    }
}

/// Of the kinds the other side has sent whole: what it does not have, or has older.
fn lacking(data: &Data, me: &str, theirs: &All) -> All {
    let mut out = All::new();
    for kind in KINDS {
        let Some(there) = theirs.get(kind) else { continue };
        let mut mine = going(data, me, kind);
        mine.retain(|key, e| there.get(key).is_none_or(|t| newer(e, t)));
        if !mine.is_empty() {
            out.insert(kind.into(), mine);
        }
    }
    out
}

/// What travels is counted by itself, by the names it travels under: so two computers with the
/// same entries drop the same ones, whatever else each of them has.
fn trim(data: &mut Data, me: &str) {
    for kind in KINDS {
        let Some(all) = data.all.get_mut(kind).filter(|a| a.len() > KEEP) else { continue };
        let (mut go, mut stay) = (Vec::new(), Vec::new());
        for (key, e) in all.iter() {
            match leaves(me, kind, key, e) {
                Some((there, _)) => go.push((e.at, there, key.clone())),
                None => stay.push((e.at, key.clone(), key.clone())),
            }
        }
        for mut some in [go, stay] {
            some.sort_by(|a, b| b.cmp(a));
            for (.., key) in some.iter().skip(KEEP) {
                all.remove(key);
            }
        }
    }
}

// ---------------------------------------------------------------- the file

impl Own {
    pub fn at(dir: PathBuf) -> Own {
        Own { dir, clock: now, met: Mutex::default(), asking: Mutex::default() }
    }

    /// The name of the file is not a plain "settings": the folder may be one the person chose.
    pub(crate) fn path(&self) -> PathBuf {
        self.dir.join("own-settings.json")
    }

    /// What this computer is called on the others. Without a key it is not paired with any.
    fn me(&self) -> Result<String, String> {
        if !self.dir.join("identity.key").exists() {
            return Ok("peer:".into());
        }
        Ok(machine_id(&identity(&self.dir)?.public()))
    }

    fn load(&self) -> Result<Option<Data>, Bad> {
        let path = self.path();
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(Bad::Other(format!("{}: {e}", path.display()))),
        };
        let value: Value = serde_json::from_slice(&bytes).map_err(|_| Bad::Damaged)?;
        if value["v"].as_u64().is_some_and(|v| v > 1) {
            return Err(Bad::Other(format!("{} is from a newer Tether. Update this one.", path.display())));
        }
        serde_json::from_value(value).map(Some).map_err(|_| Bad::Damaged)
    }

    fn read(&self) -> Result<Option<Data>, String> {
        self.load().map_err(|e| match e {
            Bad::Damaged => format!("{} is damaged. Open Tether again.", self.path().display()),
            Bad::Other(e) => e,
        })
    }

    /// Held while the file is read and written, among all processes; never while waiting for another computer.
    pub(crate) fn turn(&self) -> Result<File, String> {
        let path = self.path().with_extension("lock");
        let fail = |e: std::io::Error| format!("{}: {e}", path.display());
        std::fs::create_dir_all(&self.dir).map_err(fail)?;
        let turn = File::create(&path).map_err(fail)?;
        turn.lock().map_err(fail)?;
        Ok(turn)
    }

    fn write(&self, data: &Data) -> Result<(), String> {
        write_private(&self.path(), &serde_json::to_vec(data).map_err(|e| e.to_string())?)
    }

    fn change<T>(&self, f: impl FnOnce(&mut Data) -> Result<T, String>) -> Result<T, String> {
        let me = self.me()?;
        let _turn = self.turn()?;
        let had = self.read()?.ok_or(GONE)?;
        let mut data = had.clone();
        let out = f(&mut data)?;
        trim(&mut data, &me);
        if data != had {
            self.write(&data)?;
        }
        Ok(out)
    }

    /// For a change before any window was open here: makes the file when there is none.
    pub(crate) fn made(&self) -> Result<(), String> {
        if self.read()?.is_none() {
            self.open(Some(Vec::new()))?;
        }
        Ok(())
    }

    /// What one is set to, null when nothing is, whether sharing is on, and where a damaged file was put: that is
    /// only done with `mend`, by a program that has no window which would say so.
    pub(crate) fn now(&self, mend: bool) -> Result<(impl Fn(&str, &str) -> Value, bool, Option<String>), String> {
        let mut damaged = None;
        let data = match self.load() {
            Ok(data) => data.unwrap_or_default(),
            Err(Bad::Damaged) if mend => {
                damaged = self.open(Some(Vec::new()))?.damaged;
                self.read()?.unwrap_or_default()
            }
            Err(_) => self.read()?.unwrap_or_default(),
        };
        let share = data.share;
        Ok((move |kind: &str, key: &str| data.all.get(kind).and_then(|all| all.get(key)).map_or(Value::Null, |e| e.value.clone()), share, damaged))
    }

    /// Changes one and says what it was, both under one lock.
    pub(crate) fn set(&self, kind: &str, key: &str, value: Value) -> Result<Value, String> {
        let mut was = Value::Null;
        self.put_and(vec![Change { kind: kind.into(), key: key.into(), value, quiet: false }], |had| was = had)?;
        Ok(was)
    }

    /// The settings as they are. With `old`, what the page kept before: entries that are not in the
    /// file yet are brought along, and a file that is damaged is put aside for a new one.
    pub fn open(&self, old: Option<Vec<Old>>) -> Result<Shown, String> {
        let living = |data: &Data, damaged| Shown {
            all: KINDS
                .iter()
                .chain([&HERE])
                .flat_map(|kind| data.all.get(*kind).into_iter().flatten().map(move |(key, e)| (kind.to_string(), key.clone(), e.value.clone())))
                .filter(|(.., value)| !value.is_null())
                .collect(),
            damaged,
        };
        let Some(old) = old else { return Ok(living(&self.read()?.ok_or(GONE)?, None)) };
        let me = self.me()?;
        let _turn = self.turn()?;
        let mut damaged = None;
        let had = match self.load() {
            Ok(had) => had,
            Err(Bad::Other(e)) => return Err(e),
            Err(Bad::Damaged) => {
                let aside = self.dir.join(format!("own-settings.json.bad-{}", (self.clock)() / 1000));
                std::fs::rename(self.path(), &aside).map_err(|e| format!("{}: {e}", aside.display()))?;
                damaged = Some(aside.display().to_string());
                None
            }
        };
        let mut data = had.clone().unwrap_or_default();
        for o in old.into_iter().filter(|o| is_kind(&o.kind) && (o.kind != HERE || crate::settings::fits(&o.key, &o.value)) && !o.value.is_null()) {
            let e = Entry { at: o.at.unwrap_or(OLD).clamp(OLD, LAST), value: o.value };
            let all = data.all.entry(o.kind).or_default();
            if all.get(&o.key).is_none_or(|had| had.at < e.at) {
                all.insert(o.key, e);
            }
        }
        trim(&mut data, &me);
        if had.as_ref() != Some(&data) {
            self.write(&data)?;
        }
        Ok(living(&data, damaged))
    }

    /// Changes made on this computer. Each is newer than what it changes, whatever the clocks say.
    pub fn put(&self, changes: Vec<Change>) -> Result<(), String> {
        self.put_and(changes, |_| ())
    }

    fn put_and(&self, changes: Vec<Change>, mut had_been: impl FnMut(Value)) -> Result<(), String> {
        if let Some(c) = changes.iter().find(|c| !is_kind(&c.kind) || (c.kind == HERE && !crate::settings::fits(&c.key, &c.value))) {
            return Err(format!("no such setting: {} {}", c.kind, c.key));
        }
        self.change(|data| {
            for c in changes {
                let all = data.all.entry(c.kind).or_default();
                let had = all.get(&c.key);
                had_been(had.map_or(Value::Null, |h| h.value.clone()));
                if had.map_or(&Value::Null, |h| &h.value) == &c.value {
                    continue;
                }
                let next = had.map_or(OLD, |h| h.at + 1);
                let at = if c.quiet { next } else { next.max((self.clock)()) };
                all.insert(c.key, Entry { at, value: c.value });
            }
            Ok(())
        })
    }

    /// The person's yes or no, for this computer. What is here stays here either way.
    pub fn share(&self, on: bool) -> Result<(), String> {
        self.share_and(on).map(drop)
    }

    /// Says whether it was on.
    pub(crate) fn share_and(&self, on: bool) -> Result<bool, String> {
        // What was there before entries had a time: of two computers, the one with the earlier yes
        // counts. In seconds, so that it stays older than any real change.
        let first = (LAST.saturating_sub((self.clock)()) / 1000).max(OLD);
        let was = self.change(|data| {
            let was = data.share;
            if on && !data.share {
                for kind in KINDS {
                    for e in data.all.get_mut(kind).into_iter().flat_map(|all| all.values_mut()).filter(|e| e.at == OLD) {
                        e.at = first;
                    }
                }
            }
            data.share = on;
            data.declined = !on;
            Ok(was)
        })?;
        lock(&self.met).clear();
        lock(&self.asking).clear();
        Ok(was)
    }

    fn sharing(&self) -> Result<bool, String> {
        Ok(self.read()?.is_some_and(|d| d.share))
    }

    pub fn about(&self) -> Result<About, String> {
        let data = self.read()?.unwrap_or_default();
        let me = self.me()?;
        let peers = Store::open(&self.dir)?.all();
        let met = lock(&self.met);
        let machines = peers.iter().map(|p| {
            let (state, why, at) = match met.get(&p.id) {
                _ if p.server => ("server", "", 0),
                _ if !is_own(p) => ("oneWay", "", 0),
                None => ("new", "", 0),
                Some((Met::Together, at)) => ("together", "", *at),
                Some((Met::Waits, at)) => ("waits", "", *at),
                Some((Met::Old, at)) => ("old", "", *at),
                Some((Met::Away(why), at)) => ("away", why.as_str(), *at),
            };
            There { machine: machine_id(&p.id), name: p.name.clone(), state, why: why.into(), at }
        });
        let asking = lock(&self.asking);
        let asks = |p: &&Peer| !data.share && is_own(p) && asking.get(&p.id).is_some_and(|at| (self.clock)() < at + ASKS_MS);
        let held = data.all.get("button").into_iter().flatten().filter(|(key, e)| holds_key(e.value["url"].as_str().unwrap_or_default()) && outward(&me, "button", key, e).is_some());
        Ok(About {
            on: data.share,
            machines: machines.collect(),
            asking: peers.iter().filter(asks).map(|p| p.name.clone()).collect(),
            counts: KINDS.iter().map(|k| (*k, going(&data, &me, k).values().filter(|e| !e.value.is_null()).count())).collect(),
            declined: data.declined,
            held: held.map(|(key, _)| key.clone()).collect(),
        })
    }

    // ------------------------------------------------------------ between computers

    fn note(&self, id: &EndpointId, met: Met) {
        lock(&self.met).insert(*id, (met, (self.clock)()));
    }

    /// Another computer asks. Without the person's yes on this one it hears that, and nothing else.
    pub fn answer(&self, from: &EndpointId, step: Step) -> Result<Said, String> {
        if !Store::open(&self.dir)?.get(from).is_some_and(|p| is_own(&p)) {
            return Err("Settings are shared only between two computers that may control each other.".into());
        }
        let me = self.me()?;
        let mut all = All::new();
        let on = match step {
            Step::Look { sums } => match self.read()?.filter(|d| d.share) {
                None => false,
                Some(data) => {
                    for kind in KINDS {
                        let mine = going(&data, &me, kind);
                        if sums.get(kind).is_some_and(|s| *s != sum(&mine)) {
                            all.insert(kind.into(), mine);
                        }
                    }
                    true
                }
            },
            // Asked again under the lock: the person may have said no since the look.
            Step::Take { all } => {
                self.sharing()?
                    && self.change(|data| {
                        if data.share {
                            merge(data, &me, &all);
                        }
                        Ok(data.share)
                    })?
            }
        };
        if on {
            self.note(from, Met::Together);
        } else {
            lock(&self.asking).insert(*from, (self.clock)());
        }
        Ok(Said { on, all })
    }

    /// Makes this computer and another one the same. `ask` carries a step there.
    pub fn swap(&self, ask: impl Fn(Step) -> Result<Said, String>) -> Met {
        self.try_swap(ask).unwrap_or_else(|e| if e.contains("does not know \"own_step\"") { Met::Old } else { Met::Away(e) })
    }

    fn try_swap(&self, ask: impl Fn(Step) -> Result<Said, String>) -> Result<Met, String> {
        const OFF: &str = "Sharing is off here.";
        let me = self.me()?;
        let data = self.read()?.filter(|d| d.share).ok_or(OFF)?;
        let sums = KINDS.iter().map(|k| (k.to_string(), sum(&going(&data, &me, k)))).collect();
        let said = ask(Step::Look { sums })?;
        if !said.on {
            return Ok(Met::Waits);
        }
        if said.all.is_empty() {
            return Ok(Met::Together);
        }
        let all = self.change(|data| {
            if !data.share {
                return Err(OFF.into());
            }
            merge(data, &me, &said.all);
            Ok(lacking(data, &me, &said.all))
        })?;
        if !all.is_empty() && !ask(Step::Take { all })?.on {
            return Ok(Met::Waits);
        }
        Ok(Met::Together)
    }

    fn stamp(&self) -> Option<(SystemTime, u64)> {
        stamp(&self.path())
    }

    /// Swaps with one computer after another, for as long as Tether runs. What one brings is a
    /// change of the file, and so goes on to the others by itself.
    fn keep_together(&self) {
        let mut next: HashMap<EndpointId, Instant> = HashMap::new();
        let (mut seen, mut on) = (None, false);
        loop {
            let stamp = self.stamp();
            if stamp != seen {
                seen = stamp;
                on = self.sharing().unwrap_or(false);
                // One that does not answer is not asked at every change.
                let met = lock(&self.met);
                next.retain(|id, _| on && matches!(met.get(id), Some((Met::Away(_), _))));
            }
            if on && online().is_ok() {
                let peers = Store::open(&self.dir).map(|s| s.all()).unwrap_or_default();
                for p in peers.iter().filter(|p| is_own(p)) {
                    if next.get(&p.id).is_some_and(|t| *t > Instant::now()) {
                        continue;
                    }
                    let machine = machine_id(&p.id);
                    let met = self.swap(|step| ask_within(&machine, "own_step", json!(step), ANSWER).unwrap_or_else(|| Err("not a paired machine".into())));
                    let wait = if matches!(met, Met::Together | Met::Waits) { LOOK } else { LATER };
                    next.insert(p.id, Instant::now() + wait);
                    self.note(&p.id, met);
                }
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    }
}

/// The settings of this computer. A smoke run has its own, as it has its own storage in the page.
pub fn here() -> &'static Own {
    static HERE: OnceLock<Own> = OnceLock::new();
    HERE.get_or_init(|| {
        let smoke = std::env::var_os("TETHER_SMOKE").is_some_and(|v| !v.is_empty());
        Own::at(if smoke { std::env::temp_dir().join(format!("tether-smoke-{}", std::process::id())) } else { crate::machines::config_dir() })
    })
}

/// Swaps with the other computers from now on. `changed` hears of every change of the settings, also of
/// one that another Tether on this computer made, or `tether settings` in a terminal.
pub fn watch(changed: impl Fn() + Send + 'static) {
    std::thread::spawn(|| here().keep_together());
    std::thread::spawn(move || {
        let mut seen = crate::settings::stamp();
        loop {
            std::thread::sleep(Duration::from_millis(400));
            let stamp = crate::settings::stamp();
            if stamp != seen {
                seen = stamp;
                changed();
            }
        }
    });
}

#[cfg(feature = "gui")]
pub mod commands {
    use super::{here, About, Change, Old, Shown};

    async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
        tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
    }

    #[tauri::command]
    pub async fn own_open(old: Option<Vec<Old>>) -> Result<Shown, String> {
        blocking(move || here().open(old)).await
    }

    #[tauri::command]
    pub async fn own_put(changes: Vec<Change>) -> Result<(), String> {
        blocking(move || here().put(changes)).await
    }

    #[tauri::command]
    pub async fn own_share(on: bool) -> Result<(), String> {
        blocking(move || here().share(on)).await
    }

    #[tauri::command]
    pub async fn own_about() -> Result<About, String> {
        blocking(|| here().about()).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machines::tests::temp_dir;
    use std::cell::RefCell;

    struct Pc {
        own: Own,
        id: EndpointId,
    }

    fn pc(tag: &str) -> Pc {
        let dir = temp_dir(&format!("own-{tag}"));
        let id = identity(&dir).unwrap().public();
        let own = Own::at(dir);
        own.open(Some(Vec::new())).unwrap();
        Pc { own, id }
    }

    fn know(a: &Pc, b: &Pc, server: bool, controls_me: bool, i_control: bool) {
        let peer = Peer { id: b.id, name: "other".into(), server, controls_me, i_control };
        Store::open(&a.own.dir).unwrap().put(peer).unwrap();
    }

    fn pair(a: &Pc, b: &Pc) {
        know(a, b, false, true, true);
        know(b, a, false, true, true);
    }

    /// Two that are paired, with a yes on both.
    fn two(tag: &str) -> (Pc, Pc) {
        let (a, b) = (pc(tag), pc(tag));
        pair(&a, &b);
        a.own.share(true).unwrap();
        b.own.share(true).unwrap();
        (a, b)
    }

    impl Pc {
        fn put(&self, kind: &str, key: &str, value: Value) {
            self.own.put(vec![Change { kind: kind.into(), key: key.into(), value, quiet: false }]).unwrap();
        }

        fn get(&self, kind: &str, key: &str) -> Option<Value> {
            let shown = self.own.open(None).unwrap();
            shown.all.into_iter().find(|(k, id, _)| k == kind && id == key).map(|(.., v)| v)
        }

        fn sums(&self) -> Vec<String> {
            let data = self.own.read().unwrap().unwrap();
            KINDS.iter().map(|k| sum(&going(&data, &self.own.me().unwrap(), k))).collect()
        }

        /// Swaps with `to`; what went over the line, as text.
        fn swap(&self, to: &Pc) -> (Met, Vec<String>) {
            let line = RefCell::new(Vec::new());
            let met = self.own.swap(|step| {
                let there = json!(step).to_string();
                line.borrow_mut().push(there.clone());
                let said = to.own.answer(&self.id, serde_json::from_str(&there).unwrap())?;
                let back = json!(said).to_string();
                line.borrow_mut().push(back.clone());
                Ok(serde_json::from_str(&back).unwrap())
            });
            (met, line.into_inner())
        }

        fn together(&self, to: &Pc) {
            assert_eq!(self.swap(to).0, Met::Together);
            assert_eq!(self.sums(), to.sums());
        }
    }

    fn button(place: &str, name: &str, url: &str) -> Value {
        json!({ "name": name, "url": url, "place": place, "pos": 0, "repo": null })
    }

    fn old(kind: &str, key: &str, value: Value, at: Option<u64>) -> Old {
        Old { kind: kind.into(), key: key.into(), value, at }
    }

    #[test]
    fn nothing_is_shared_before_the_person_said_yes_on_both() {
        let (a, b) = (pc("yes-a"), pc("yes-b"));
        pair(&a, &b);
        a.put("name", "s1", json!("Invoices"));
        b.put("name", "s2", json!("Letters"));
        let (met, line) = a.swap(&b);
        assert!(matches!(met, Met::Away(_)) && line.is_empty(), "it asks nobody while it is off here");

        a.own.share(true).unwrap();
        let (met, line) = a.swap(&b);
        assert_eq!((met, line.len()), (Met::Waits, 2));
        assert!(!line.concat().contains("Invoices") && !line.concat().contains("Letters"), "{line:?}");
        assert_eq!(b.get("name", "s1"), None);
        assert_eq!(b.own.about().unwrap().asking, ["other"], "the other one says who asks");
        // Not even when it is sent all the same.
        let all = All::from([("name".into(), BTreeMap::from([("s1".into(), Entry { at: 5, value: json!("Pushed") })]))]);
        assert!(!b.own.answer(&a.id, Step::Take { all }).unwrap().on);
        assert_eq!(b.get("name", "s1"), None);

        b.own.share(true).unwrap();
        a.together(&b);
        assert_eq!((b.get("name", "s1"), a.get("name", "s2")), (Some(json!("Invoices")), Some(json!("Letters"))));
        let (_, line) = b.swap(&a);
        assert_eq!(line.len(), 2, "nothing is left to send: {line:?}");
        assert!(b.own.about().unwrap().asking.is_empty());

        // Off again: both keep what they have, and hear nothing new.
        assert!(!b.own.about().unwrap().declined);
        b.own.share(false).unwrap();
        a.put("name", "s1", json!("Bills"));
        assert_eq!(a.swap(&b).0, Met::Waits);
        assert_eq!(b.get("name", "s1"), Some(json!("Invoices")));
        let about = b.own.about().unwrap();
        assert!(about.declined && about.asking == ["other"], "it still asks, and the person has said no to that");
    }

    #[test]
    fn a_no_in_the_middle_of_a_swap_counts() {
        let (a, b) = two("middle");
        a.put("name", "s1", json!("Mine"));
        b.put("name", "s2", json!("Theirs"));
        let steps = RefCell::new(0);
        let met = a.own.swap(|step| {
            *steps.borrow_mut() += 1;
            let said = b.own.answer(&a.id, step);
            a.own.share(false).unwrap();
            said
        });
        assert!(matches!(met, Met::Away(_)), "{met:?}");
        assert_eq!((*steps.borrow(), a.get("name", "s2"), b.get("name", "s1")), (1, None, None));
    }

    #[test]
    fn the_newest_change_of_each_entry_wins_and_what_was_removed_stays_away() {
        let (a, b) = two("newest");
        a.put("name", "s1", json!("One"));
        a.put("name", "s2", json!("Two"));
        a.put("choice", "theme", json!("dark"));
        a.together(&b);
        b.put("name", "s1", json!("One, by B"));
        a.put("name", "s2", json!("Two, by A"));
        b.put("choice", "theme", json!("light"));
        b.together(&a);
        for pc in [&a, &b] {
            assert_eq!(pc.get("name", "s1"), Some(json!("One, by B")));
            assert_eq!(pc.get("name", "s2"), Some(json!("Two, by A")));
            assert_eq!(pc.get("choice", "theme"), Some(json!("light")));
        }
        a.put("name", "s1", Value::Null);
        b.together(&a);
        a.together(&b);
        assert_eq!((a.get("name", "s1"), b.get("name", "s1")), (None, None));
    }

    #[test]
    fn a_change_made_after_another_one_wins_with_a_slow_clock_too() {
        let (a, mut b) = two("clock");
        b.own.clock = || now() - 3_600_000;
        a.put("name", "s1", json!("First"));
        a.together(&b);
        b.put("name", "s1", json!("Second"));
        a.together(&b);
        assert_eq!(a.get("name", "s1"), Some(json!("Second")));
        // What Tether notes by itself does not win over the person.
        a.own.put(vec![Change { kind: "name".into(), key: "s1".into(), value: json!("Quiet"), quiet: true }]).unwrap();
        b.own.clock = now;
        b.put("name", "s1", json!("Third"));
        a.together(&b);
        assert_eq!(a.get("name", "s1"), Some(json!("Third")));
    }

    #[test]
    fn equal_times_end_the_same_whoever_begins() {
        for turned in [false, true] {
            let (a, b) = two("equal");
            for (pc, name) in [(&a, "Alpha"), (&b, "Beta")] {
                let place = button("local|/work/shop", name, "https://example.com/");
                pc.own.open(Some(vec![old("name", "s1", json!(name), None), old("button", "b1", place, None)])).unwrap();
            }
            if turned { b.together(&a) } else { a.together(&b) }
            assert_eq!((a.get("name", "s1"), b.get("name", "s1")), (Some(json!("Beta")), Some(json!("Beta"))));
        }
    }

    #[test]
    fn of_what_has_no_time_the_first_yes_counts_and_a_real_change_wins_over_both() {
        // "light" and 7 are the later ones as text, so the rule for equal times would take them.
        for turned in [false, true] {
            let (mut a, mut b) = (pc("first-a"), pc("first-b"));
            pair(&a, &b);
            a.own.open(Some(vec![old("choice", "theme", json!("dark"), None), old("choice", "archiveDays", json!(0), None), old("name", "s1", json!("Old"), None)])).unwrap();
            b.own.open(Some(vec![old("choice", "theme", json!("light"), None), old("choice", "archiveDays", json!(7), None)])).unwrap();
            b.put("name", "s1", json!("Changed"));
            a.own.clock = || now() - 60_000;
            a.own.share(true).unwrap();
            b.own.clock = now;
            b.own.share(true).unwrap();
            if turned { b.together(&a) } else { a.together(&b) }
            for pc in [&a, &b] {
                assert_eq!((pc.get("choice", "theme"), pc.get("choice", "archiveDays")), (Some(json!("dark")), Some(json!(0))));
                assert_eq!(pc.get("name", "s1"), Some(json!("Changed")));
            }
        }
    }

    #[test]
    fn a_shared_button_that_gets_a_key_goes_from_the_others_and_is_never_lost_here() {
        let (a, b) = two("held");
        let on_a = format!("{}|/w", machine_id(&a.id));
        let secret = button("local|/w", "Logs", "https://example.com/?token=abc123");
        for id in ["b1", "b2", "b3"] {
            a.put("button", id, button("local|/w", "Logs", "https://example.com/"));
        }
        a.together(&b);
        a.put("button", "b1", secret.clone());
        let (_, line) = a.swap(&b);
        assert!(!line.concat().contains("abc123"), "{line:?}");
        assert_eq!((a.get("button", "b1"), b.get("button", "b1")), (Some(secret.clone()), None));
        assert_eq!(b.swap(&a).1.len(), 2, "nothing is left to send");

        // Changed and removed there before it heard of it.
        a.put("button", "b2", secret.clone());
        a.put("button", "b3", secret.clone());
        std::thread::sleep(Duration::from_millis(5));
        let moved = |place: &str| json!({ "name": "Logs", "url": "https://example.com/", "place": place, "pos": 4, "repo": null });
        b.put("button", "b2", moved(&on_a));
        b.put("button", "b3", Value::Null);
        a.together(&b);
        assert_eq!((a.get("button", "b2"), b.get("button", "b2")), (Some(moved("local|/w")), Some(moved(&on_a))));
        assert_eq!((a.get("button", "b3"), b.get("button", "b3")), (None, None));
        let kept = a.own.open(None).unwrap().all.into_iter().filter(|(.., v)| *v == secret).count();
        assert_eq!((kept, a.own.about().unwrap().held.len()), (3, 3));
        assert_eq!(b.swap(&a).1.len(), 2);
    }

    #[test]
    fn one_that_was_away_catches_up_through_either_of_the_others() {
        let (a, b) = two("three");
        let c = pc("three-c");
        pair(&a, &c);
        pair(&b, &c);
        c.own.share(true).unwrap();
        a.put("name", "s1", json!("One"));
        a.together(&c);
        for n in 0..3 {
            a.put("name", "s1", json!(format!("One {n}")));
            b.put("name", &format!("new-{n}"), json!("New"));
            a.together(&b);
        }
        b.put("name", "new-0", Value::Null);
        c.put("choice", "archiveDays", json!(30));
        b.together(&c);
        c.together(&a);
        assert_eq!((c.get("name", "s1"), c.get("name", "new-0"), c.get("name", "new-2")), (Some(json!("One 2")), None, Some(json!("New"))));
        assert_eq!(a.get("choice", "archiveDays"), Some(json!(30)));
        b.together(&a);
    }

    #[test]
    fn a_place_keeps_its_machine_and_ssh_ones_stay() {
        let (a, b) = two("place");
        let (on_a, on_b) = (machine_id(&a.id), machine_id(&b.id));
        let mark = json!({ "to": "archive", "at": 7 });
        a.put("mark", "local:/home/me/.claude:s1", mark.clone());
        a.put("mark", &format!("{on_b}:C:/Users/me/.claude:s2"), mark.clone());
        a.put("mark", "box:/home/me/.claude:s3", mark.clone());
        a.put("button", "b1", button("local|/work/shop", "Prod", "https://example.com/"));
        a.put("button", "b2", button("box|/srv/shop", "Box", "https://box.example.com/"));
        let (_, line) = a.swap(&b);
        assert!(!line.concat().contains("box") && !line.concat().contains("\"local"), "{line:?}");
        assert_eq!(b.get("mark", &format!("{on_a}:/home/me/.claude:s1")), Some(mark.clone()));
        assert_eq!(b.get("mark", "local:C:/Users/me/.claude:s2"), Some(mark.clone()));
        assert_eq!(b.get("button", "b1").unwrap()["place"], format!("{on_a}|/work/shop"));
        // And home again.
        b.put("button", "b1", button(&format!("{on_a}|/work/shop"), "Live", "https://example.com/"));
        b.together(&a);
        assert_eq!(a.get("button", "b1"), Some(button("local|/work/shop", "Live", "https://example.com/")));
        assert_eq!(a.get("mark", "local:/home/me/.claude:s1"), Some(mark.clone()));
        assert_eq!(a.get("mark", "box:/home/me/.claude:s3"), Some(mark));
        assert!(a.get("button", "b2").is_some() && b.get("button", "b2").is_none());
        let counts = a.own.about().unwrap().counts;
        assert_eq!((counts["mark"], counts["button"]), (2, 1));
    }

    #[test]
    fn what_a_newer_tether_wrote_is_kept_and_not_sent() {
        let (a, b) = two("future");
        let mut data: Value = serde_json::from_slice(&std::fs::read(a.own.path()).unwrap()).unwrap();
        data["all"]["sound"] = json!({ "bell": { "at": 9, "value": "loud" } });
        data["later"] = json!([1]);
        std::fs::write(a.own.path(), data.to_string()).unwrap();
        a.put("name", "s1", json!("One"));
        let (_, line) = a.swap(&b);
        assert!(!line.concat().contains("bell"));
        let data: Value = serde_json::from_slice(&std::fs::read(a.own.path()).unwrap()).unwrap();
        assert_eq!((&data["all"]["sound"]["bell"]["value"], &data["later"]), (&json!("loud"), &json!([1])));
        // A kind only the other side knows is no difference.
        let sums = BTreeMap::from([("sound".into(), "x".into())]);
        assert!(b.own.answer(&a.id, Step::Look { sums }).unwrap().all.is_empty());
        // A file in a new form is nothing to repair.
        std::fs::write(a.own.path(), r#"{"v":2,"all":[]}"#).unwrap();
        assert!(a.own.open(Some(Vec::new())).unwrap_err().contains("newer Tether"));
        assert_eq!(std::fs::read_to_string(a.own.path()).unwrap(), r#"{"v":2,"all":[]}"#);
    }

    #[test]
    fn an_older_tether_there_changes_nothing() {
        let (a, _) = two("older");
        a.put("name", "s1", json!("One"));
        let before = std::fs::read(a.own.path()).unwrap();
        let asked = RefCell::new(0);
        let met = a.own.swap(|_| {
            *asked.borrow_mut() += 1;
            Err("The Tether on the other machine does not know \"own_step\". Update it.".into())
        });
        assert_eq!((met, *asked.borrow()), (Met::Old, 1));
        assert_eq!(std::fs::read(a.own.path()).unwrap(), before);
    }

    #[test]
    fn a_server_a_one_way_pairing_and_a_stranger_get_nothing() {
        let a = pc("who");
        a.own.share(true).unwrap();
        a.put("name", "s1", json!("One"));
        let others = [(true, true, true), (false, true, false), (false, false, true)].map(|(server, controls_me, i_control)| {
            let b = pc("who-b");
            know(&a, &b, server, controls_me, i_control);
            b
        });
        let stranger = pc("who-c");
        for b in others.iter().chain([&stranger]) {
            assert!(a.own.answer(&b.id, Step::Look { sums: BTreeMap::from([("name".into(), String::new())]) }).is_err());
            assert!(a.own.answer(&b.id, Step::Take { all: All::new() }).is_err());
        }
        let states: Vec<_> = a.own.about().unwrap().machines.into_iter().map(|m| m.state).collect();
        assert_eq!(states, ["server", "oneWay", "oneWay"]);
    }

    #[test]
    fn what_does_not_fit_is_neither_sent_nor_taken_and_stays() {
        let (a, b) = two("fit");
        let secret = button("local|/w", "Logs", "https://example.com/?access_token=abc123");
        a.put("button", "b1", secret.clone());
        a.put("name", "s1", json!("x".repeat(81)));
        a.put("name", "s2", json!("Good"));
        let (_, line) = a.swap(&b);
        assert!(!line.concat().contains("abc123") && !line.concat().contains("xxx"), "{line:?}");
        assert_eq!((b.get("name", "s2"), b.get("button", "b1")), (Some(json!("Good")), None));
        assert_eq!(a.get("button", "b1"), Some(secret));
        assert_eq!(a.own.about().unwrap().held, ["b1"]);

        let on_a = machine_id(&a.id);
        let bad = [
            ("name", "s3", json!("two\nlines")),
            ("name", "s4", json!(7)),
            ("name", "s5", json!("")),
            ("mark", "local:/c:s1", json!({ "to": "keep", "at": 1 })),
            ("mark", "box:/c:s1", json!({ "to": "keep", "at": 1 })),
            ("mark", "peer:zz:/c:s1", json!({ "to": "keep", "at": 1 })),
            ("choice", "theme", json!("pink")),
            ("choice", "shell", json!("rm")),
            ("dev", "x", json!("npm start")),
            ("button", "b2", button(&format!("{on_a}|/w"), "X", "javascript:alert(1)")),
            ("button", "b3", button(&format!("{on_a}|/w"), "X", "http://example.com/")),
            ("button", "b4", button("box|/w", "X", "https://example.com/")),
            ("button", "b5", json!("text")),
        ];
        let before = b.own.read().unwrap();
        for (kind, key, value) in bad {
            let all = All::from([(kind.into(), BTreeMap::from([(key.into(), Entry { at: 9, value: value.clone() })]))]);
            assert!(b.own.answer(&a.id, Step::Take { all }).unwrap().on);
            assert!(b.own.read().unwrap() == before, "{kind} {key} {value}");
        }
        let all = All::from([("name".into(), BTreeMap::from([("s6".into(), Entry { at: LAST + 1, value: json!("Late") })]))]);
        b.own.answer(&a.id, Step::Take { all }).unwrap();
        assert_eq!(b.get("name", "s6"), None, "a time nobody could be newer than");
    }

    #[test]
    fn addresses() {
        for ok in ["https://example.com/", "https://example.com:8443/a?tab=2#/x", "http://localhost:3000/", "http://127.0.0.1/", "http://[::1]:80/x", "http://app.localhost/", "https://example.com/p/3f2b8c1a-9d4e-4f6a-8b7c-1e2d3c4b5a69", "https://a1b2c3d4e5f6a7b8c9.example.com/"] {
            assert!(is_address(ok) && !holds_key(ok), "{ok}");
        }
        for no in ["http://example.com/", "file:///etc/hosts", "https:///x", "https://me:pw@example.com/", "https://exa mple.com/", "http://localhost.example.com/", "example.com"] {
            assert!(!is_address(no), "{no}");
        }
        let named = ["token", "a=1&API_KEY", "X-Amz-Signature", "_vercel_share", "x-vercel-protection-bypass", "jwt", "session", "sid", "PHPSESSID", "user=me&pass", "credential", "access"].map(|name| format!("https://e.com/?{name}=a"));
        for key in named.iter().map(String::as_str).chain([
            "https://e.com/#access_token=a",
            "https://e.com/#/x?code=a",
            "https://e.com/a;jsessionid=a",
            "https://e.com/embed/dashboard/eyJhbGciOiJIUzI1NiJ9.e30.x",
            "https://e.com/#0123456789abcdef0123456789abcdef",
            "https://e.com?Zk3vQ9sLw2Xb7TnR5yHd",
        ]) {
            assert!(holds_key(key), "{key}");
        }
        for no in ["https://e.com/keys/token", "https://e.com/#/settings/keys", "https://e.com/?token=", "https://e.com/?page=2", "https://e.com/?side=left", "https://e.com/team-planning-2026/week-12", "https://e.com/1234567890123456789"] {
            assert!(!holds_key(no), "{no}");
        }
    }

    #[test]
    fn what_was_there_before_is_brought_along_once() {
        let dir = temp_dir("own-import");
        let own = Own::at(dir);
        assert!(own.open(None).is_err() && own.put(Vec::new()).is_err(), "nothing is made without what was there before");
        let mark = |at: u64| json!({ "to": "archive", "at": at });
        let before = || vec![old("name", "s1", json!("One"), None), old("name", "s2", json!("Two"), None), old("mark", "local:/c:s1", mark(500), Some(500)), old("nonsense", "x", json!(1), None)];
        assert_eq!(own.open(Some(before())).unwrap().all.len(), 3);
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(own.path()).unwrap().permissions()) & 0o777, 0o600);
        let set = |kind: &str, key: &str, value| own.put(vec![Change { kind: kind.into(), key: key.into(), value, quiet: false }]).unwrap();
        set("name", "s1", json!("Changed"));
        set("name", "s2", Value::Null);
        let bytes = std::fs::read(own.path()).unwrap();
        let all = own.open(Some(before())).unwrap().all;
        assert_eq!(all, own.open(None).unwrap().all);
        assert_eq!(all, [("name".into(), "s1".into(), json!("Changed")), ("mark".into(), "local:/c:s1".into(), mark(500))], "the old values change nothing");
        assert_eq!(std::fs::read(own.path()).unwrap(), bytes);
        // An older Tether was put back for a while, and marked something in it.
        assert!(own.open(Some(vec![old("mark", "local:/c:s1", mark(900), Some(900))])).unwrap().all.contains(&("mark".into(), "local:/c:s1".into(), mark(900))));
    }

    #[test]
    fn a_damaged_file_is_kept_aside_and_sharing_is_off() {
        let a = pc("damaged");
        a.put("name", "s1", json!("New"));
        a.own.share(true).unwrap();
        for bad in ["{oops", "[]", r#"{"v":1,"all":3}"#] {
            std::fs::write(a.own.path(), bad).unwrap();
            assert!(a.own.put(Vec::new()).is_err() && a.own.about().is_err());
            assert_eq!(std::fs::read_to_string(a.own.path()).unwrap(), bad, "only a start puts it aside");
            let shown = a.own.open(Some(vec![old("name", "s1", json!("Before"), None)])).unwrap();
            assert_eq!(shown.all, [("name".into(), "s1".into(), json!("Before"))]);
            assert_eq!(std::fs::read_to_string(shown.damaged.unwrap()).unwrap(), bad);
            assert!(!a.own.about().unwrap().on);
        }
    }

    #[test]
    fn two_processes_that_write_at_once_lose_nothing() {
        let a = pc("both");
        let dir = &a.own.dir;
        std::thread::scope(|s| {
            for who in ["x", "y", "z"] {
                s.spawn(move || {
                    let own = Own::at(dir.clone());
                    for n in 0..20 {
                        own.put(vec![Change { kind: "name".into(), key: format!("{who}{n}"), value: json!("n"), quiet: false }]).unwrap();
                    }
                });
            }
        });
        assert_eq!(a.own.open(None).unwrap().all.len(), 60);
    }

    #[test]
    fn over_the_limit_both_keep_the_same() {
        let (a, b) = two("many");
        let mark = |n: u64| json!({ "to": "archive", "at": n });
        let some = |machine: &str, from: u64, to: u64| (from..to).map(|n| old("mark", &format!("{machine}:/c:{n}"), mark(n), Some(n))).collect::<Vec<_>>();
        let mut mine = some("local", 1, 3001);
        mine.extend(some("box", 1, 3001));
        a.own.open(Some(mine)).unwrap();
        b.own.open(Some(some("local", 2001, 5001))).unwrap();
        a.together(&b);
        let (_, line) = b.swap(&a);
        assert_eq!(line.len(), 2, "nothing goes back and forth");
        assert_eq!(a.own.about().unwrap().counts["mark"], KEEP);
        assert_eq!(a.own.open(None).unwrap().all.len(), KEEP + 3000, "those of ssh machines are counted by themselves");
        assert_eq!((a.get("mark", "local:/c:3"), a.get("mark", "local:/c:2900")), (None, Some(mark(2900))));
    }

    #[test]
    fn no_secret_of_the_same_folder_is_ever_in_a_step() {
        let (a, b) = two("secrets");
        for (file, text) in [("telegram.json", "planted-bot"), ("config.json", "planted-config"), ("telegram.sent.json", "planted-sent")] {
            std::fs::write(a.own.dir.join(file), text).unwrap();
        }
        let key = std::fs::read_to_string(a.own.dir.join("identity.key")).unwrap();
        a.put("name", "s1", json!("One"));
        a.put("mark", "local:/c:s1", json!({ "to": "keep", "at": 1 }));
        let (_, line) = a.swap(&b);
        let line = line.concat() + &b.swap(&a).1.concat();
        assert!(line.contains("One") && !line.contains("planted") && !line.contains(key.trim()));
    }
}
