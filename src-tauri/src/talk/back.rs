//! Going back to an earlier message, as /rewind in Claude Code: the files, the talk, or both.
//!
//! The files are Claude's own work: a second Claude Code, which asks no model, says what would change and does it. It
//! says "done" also when it has left a file out (a link, one that cannot be written), so such a session goes to the
//! terminal, and afterwards each file is looked at. Before anything changes, a copy of each file is laid aside.
//! The talk goes back in the session itself, through the mod.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::door::Doors;
use super::lists::OLD_MOD;
use super::plugins::Here;
use crate::{os, sessions, util};

const WITHIN: Duration = Duration::from_secs(30);
const TALKS: Duration = Duration::from_secs(20);
/// All the copies of one time, and of all times.
const MOST: u64 = 100 * 1024 * 1024;
const MOST_ALL: u64 = 500 * 1024 * 1024;
const MOST_FILES: usize = 500;
/// Where the copies lie, in Tether's own folder. `tether uninstall` deletes it with all that is in it.
pub const FOLDER: &str = "went-back";
const KEPT: Duration = Duration::from_secs(7 * 24 * 60 * 60);

pub const BESIDE: &str = "Something still runs beside this session and could change files too. Go back when it has finished.";

/// What the person has pressed.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "do")]
pub enum Act {
    /// What going back to this message would change.
    Look { to: String },
    /// `mark`: what the person has read, all of it. None: only the talk.
    Go { to: String, #[serde(default)] mark: Option<String>, talk: bool },
    /// The last time in this session, while it can be undone.
    Last,
    Undo { id: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub path: String,
    /// "changed", "deleted", or "back" for one that is not there now.
    pub how: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Left {
    pub path: String,
    pub why: String,
}

/// One file as it is now. `text`: None when it is not there.
struct Now {
    path: PathBuf,
    how: &'static str,
    text: Option<Vec<u8>>,
}

/// What would change, and a mark that stands for all of it.
struct Plan {
    files: Vec<Now>,
    inserted: u64,
    deleted: u64,
    mark: String,
}

/// A copy that was laid aside. `was`, `now`: what was in it before and after; None: it was not there.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Copied {
    path: PathBuf,
    /// The folder that it really lies in.
    folder: PathBuf,
    was: Option<String>,
    now: Option<String>,
    mode: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Set {
    session: String,
    at: u64,
    /// Whole only when Claude has finished: only then it can be undone.
    done: bool,
    files: Vec<Copied>,
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn in_terminal(what: &str) -> String {
    format!("{what} Go back in the terminal.")
}

/// Asks a second Claude Code about the files of this session. It speaks with no model and writes nothing down.
/// Its input stays open until it has answered.
fn ask(here: &Here, session: &str, to: &str, dry: bool) -> Result<Value, String> {
    let mut cmd = Command::new(os::native(&util::claude_bin()));
    cmd.args(["-p", "--resume", session, "--no-session-persistence", "--bare", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose"]);
    cmd.env_clear().envs(util::claude_env(here.account.as_deref())).env("CLAUDE_CODE_ENABLE_SDK_FILE_CHECKPOINTING", "true");
    cmd.current_dir(os::native(&here.cwd)).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    os::quiet(&mut cmd);
    let mut child = cmd.spawn().map_err(|e| format!("Claude Code did not start: {e}"))?;
    let (mut input, output) = (child.stdin.take(), child.stdout.take());
    let asked = json!({ "type": "control_request", "request_id": "back", "request": { "subtype": "rewind_files", "user_message_id": to, "dry_run": dry } });
    let _ = input.as_mut().map(|i| writeln!(i, "{asked}").and_then(|()| i.flush()));
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in output.into_iter().flat_map(|o| BufReader::new(o).lines()).map_while(Result::ok) {
            if let Some(v) = answer(&line) {
                let _ = tx.send(v);
            }
        }
    });
    let said = rx.recv_timeout(WITHIN);
    drop(input);
    let end = Instant::now() + Duration::from_secs(5);
    while Instant::now() < end && matches!(child.try_wait(), Ok(None)) {
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = child.kill();
    let _ = child.wait();
    said.map_err(|_| "Claude Code did not say what would change.".to_string())?
}

fn answer(line: &str) -> Option<Result<Value, String>> {
    let v: Value = serde_json::from_str(line).ok().filter(|v: &Value| v["type"] == "control_response")?;
    let r = &v["response"];
    let why = r["error"].as_str().or_else(|| r["response"]["error"].as_str());
    Some(match why {
        Some(why) => Err(why.chars().take(400).collect()),
        None => Ok(r["response"].clone()),
    })
}

/// Without the sign that Windows puts before a path that it has followed.
fn plain(p: PathBuf) -> PathBuf {
    match p.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        Some(s) if !s.starts_with("UNC\\") => PathBuf::from(s),
        _ => p,
    }
}

fn same(a: &Path, b: &Path) -> bool {
    if cfg!(windows) { a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy()) } else { a == b }
}

/// Of each file that Claude has kept since this message: the folder it lay in, and whether it was there. Claude's own
/// notes in the transcript. The first one from this message on counts.
fn kept_since(script: &str, to: &str) -> HashMap<PathBuf, bool> {
    let mut all = HashMap::new();
    let mut begun = false;
    for line in script.lines().filter(|l| l.contains("\"file-history-")) {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        begun |= v["snapshot"]["messageId"] == to;
        if !begun {
            continue;
        }
        let mut add = |name: &str, b: &Value| {
            // Two notes of the same moment can come in any order, and nothing is guessed about one without its folder.
            if let (Some(folder), Some(name)) = (b["realParentDir"].as_str(), name.rsplit(['/', '\\']).next()) {
                all.entry(Path::new(folder).join(name)).or_insert(b["backupFileName"].is_string());
            }
        };
        match v["type"].as_str() {
            Some("file-history-snapshot") => v["snapshot"]["trackedFileBackups"].as_object().into_iter().flatten().for_each(|(name, b)| add(name, b)),
            Some("file-history-delta") => add(v["trackingPath"].as_str().unwrap_or_default(), &v["backup"]),
            _ => {}
        }
    }
    all
}

/// On Windows only a file can be asked.
fn may_write(folder: &Path) -> bool {
    cfg!(windows) || os::may_write(folder)
}

/// What lies there now, when it is a file that can be written, in its own folder and through no link.
fn read(path: &Path, folder: &Path, room: &mut u64) -> Result<Option<Vec<u8>>, String> {
    let name = path.display();
    let real = path.parent().and_then(|p| p.canonicalize().ok()).map(plain).ok_or_else(|| format!("The folder of {name} is not there any more."))?;
    if !same(&real, folder) {
        return Err(format!("A link leads to {name}."));
    }
    if !may_write(&real) {
        return Err(format!("{name} cannot be written."));
    }
    let meta = match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{name}: {e}")),
        Ok(m) => m,
    };
    if !meta.is_file() {
        return Err(format!("{name} is a link or no file."));
    }
    *room = room.checked_sub(meta.len()).ok_or("These files are larger than 100 MB together, so Tether cannot lay a copy aside.")?;
    // Opened to write, and nothing is written.
    std::fs::OpenOptions::new().write(true).open(path).map_err(|_| format!("{name} cannot be written."))?;
    std::fs::read(path).map(Some).map_err(|e| format!("{name}: {e}"))
}

fn plan(said: &Value, script: &str, session: &str, to: &str) -> Result<Plan, String> {
    let paths = said["filesChanged"].as_array().filter(|_| said["canRewind"] == true).ok_or_else(|| in_terminal("Claude Code did not say which files would change."))?;
    if paths.len() > MOST_FILES {
        return Err(in_terminal(&format!("More than {MOST_FILES} files would change.")));
    }
    let kept = kept_since(script, to);
    let mut room = MOST;
    let mut files = Vec::new();
    for p in paths {
        let path = PathBuf::from(p.as_str().unwrap_or_default());
        let real = path.parent().and_then(|d| d.canonicalize().ok()).map(plain).zip(path.file_name()).map(|(d, n)| d.join(n));
        let found = real.and_then(|r| kept.iter().find(|(k, _)| same(k, &r)));
        let (at, was_there) = found.ok_or_else(|| in_terminal(&format!("Tether cannot tell what would happen to {}: a link may lead there.", path.display())))?;
        let text = read(&path, at.parent().unwrap_or(at), &mut room).map_err(|why| in_terminal(&why))?;
        let how = if text.is_none() { "back" } else if *was_there { "changed" } else { "deleted" };
        files.push(Now { path, how, text });
    }
    let mut all = format!("{session}\n{to}\n");
    for f in &files {
        all += &format!("{}\n{}\n{}\n", f.path.display(), f.how, f.text.as_deref().map_or("-".into(), hash));
    }
    let n = |k: &str| said[k].as_u64().unwrap_or(0);
    Ok(Plan { files, inserted: n("insertions"), deleted: n("deletions"), mark: hash(all.as_bytes()) })
}

impl Plan {
    fn shown(&self) -> Value {
        let files: Vec<Change> = self.files.iter().map(|f| Change { path: f.path.to_string_lossy().into_owned(), how: f.how.into() }).collect();
        json!({ "files": files, "inserted": self.inserted, "deleted": self.deleted, "mark": self.mark })
    }
}

fn folder() -> PathBuf {
    crate::machines::config_dir().join(FOLDER)
}

fn is_id(id: &str) -> bool {
    id.len() == 24 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

fn save(dir: &Path, set: &Set) -> Result<(), String> {
    crate::peer::store::write_private(&dir.join("set.json"), &serde_json::to_vec(set).map_err(|e| e.to_string())?)
}

fn load(dir: &Path) -> Option<Set> {
    serde_json::from_slice(&std::fs::read(dir.join("set.json")).ok()?).ok()
}

fn age(at: u64) -> Duration {
    Duration::from_millis(now_ms().saturating_sub(at))
}

/// Old ones go, and the oldest when there are too many. One that was never finished goes by the age of its folder.
fn clean(all: &Path) {
    let size = |d: &Path| std::fs::read_dir(d).into_iter().flatten().flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum::<u64>();
    let mut sets: Vec<(Duration, u64, PathBuf)> = std::fs::read_dir(all).into_iter().flatten().flatten().filter(|e| is_id(&e.file_name().to_string_lossy())).filter_map(|e| {
        let made = || SystemTime::now().duration_since(e.metadata().ok()?.modified().ok()?).ok();
        Some((load(&e.path()).map(|s| age(s.at)).or_else(made).unwrap_or_default(), size(&e.path()), e.path()))
    }).collect();
    sets.sort();
    let mut sum = 0;
    for (age, size, path) in sets {
        sum += size;
        if age >= KEPT || sum > MOST_ALL - MOST {
            let _ = std::fs::remove_dir_all(path);
        }
    }
}

/// Cleans when Tether starts, and then each hour: a computer that sleeps does not count a whole day.
pub fn watch() {
    let _ = std::thread::Builder::new().name("copies".into()).spawn(|| loop {
        clean(&folder());
        std::thread::sleep(Duration::from_secs(60 * 60));
    });
}

/// Lays a copy of each file aside. All of them, or none.
fn copy(all: &Path, session: &str, files: &[Now]) -> Result<(PathBuf, Set), String> {
    clean(all);
    let dir = all.join(&crate::ask::new_key()[..24]);
    let lay = || -> Result<Set, String> {
        crate::moving::private_dir(all)?;
        crate::moving::private_dir(&dir)?;
        let mut copied = Vec::new();
        for (n, f) in files.iter().enumerate() {
            if let Some(text) = &f.text {
                crate::peer::store::write_private(&dir.join(format!("{n}.copy")), text)?;
            }
            let folder = f.path.parent().and_then(|p| p.canonicalize().ok()).map(plain).ok_or("its folder is gone")?;
            copied.push(Copied { path: f.path.clone(), folder, was: f.text.as_deref().map(hash), now: None, mode: mode(&f.path) });
        }
        let set = Set { session: session.into(), at: now_ms(), done: false, files: copied };
        save(&dir, &set)?;
        Ok(set)
    };
    lay().map(|set| (dir.clone(), set)).map_err(|e| {
        let _ = std::fs::remove_dir_all(&dir);
        format!("No copy of these files could be laid aside, so nothing was changed. {e}")
    })
}

#[cfg(unix)]
fn mode(path: &Path) -> Option<u32> {
    std::fs::metadata(path).ok().map(|m| std::os::unix::fs::PermissionsExt::mode(&m.permissions()) & 0o777)
}

#[cfg(not(unix))]
fn mode(_: &Path) -> Option<u32> {
    None
}

fn hash_of(path: &Path) -> Result<Option<String>, String> {
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
        Ok(m) if !m.is_file() => Err("It is a link or no file now.".into()),
        Ok(_) => std::fs::read(path).map(|b| Some(hash(&b))).map_err(|e| e.to_string()),
    }
}

/// Copies, lets Claude do it, and looks at each file: all of them differed from what they should become, so one that is
/// as before was left out.
fn go(all: &Path, session: &str, plan: &Plan, does: impl FnOnce() -> Result<Value, String>) -> Result<Value, String> {
    let (dir, mut set) = copy(all, session, &plan.files)?;
    let said = does();
    let (mut done, mut left) = (Vec::new(), Vec::new());
    for (c, f) in set.files.iter_mut().zip(&plan.files) {
        let path = f.path.to_string_lossy().into_owned();
        match hash_of(&c.path) {
            Ok(now) if now == c.was => {
                c.now = now;
                left.push(Left { path, why: "Claude Code left it as it was.".into() });
            }
            Ok(now) => {
                let how = if now.is_none() { "deleted" } else { f.how };
                c.now = now;
                done.push(Change { path, how: how.into() });
            }
            Err(why) => left.push(Left { path, why }),
        }
    }
    set.done = true;
    let id = save(&dir, &set).ok().filter(|()| !done.is_empty()).and_then(|()| Some(dir.file_name()?.to_string_lossy().into_owned()));
    if done.is_empty() {
        let _ = std::fs::remove_dir_all(&dir);
    }
    Ok(json!({ "done": done, "left": left, "undo": id, "why": said.err() }))
}

/// Puts the copies back, each where nothing has changed since.
fn undo(all: &Path, session: &str, id: &str) -> Result<Value, String> {
    let dir = Some(all.join(id)).filter(|_| is_id(id)).ok_or("This is nothing that can be undone.")?;
    let mut set = load(&dir).filter(|s| s.done && s.session == session && age(s.at) < KEPT).ok_or("The copies are not there any more.")?;
    let (mut done, mut left) = (Vec::new(), Vec::new());
    for (n, c) in set.files.iter_mut().enumerate().filter(|(_, c)| c.now != c.was) {
        let path = c.path.to_string_lossy().into_owned();
        match put_back(&dir.join(format!("{n}.copy")), c) {
            Ok(how) => {
                c.now = c.was.clone();
                done.push(Change { path, how: how.into() });
            }
            Err(why) => left.push(Left { path, why }),
        }
    }
    if left.is_empty() {
        let _ = std::fs::remove_dir_all(&dir);
    } else {
        let _ = save(&dir, &set);
    }
    Ok(json!({ "done": done, "left": left, "undo": (!left.is_empty()).then_some(id) }))
}

fn put_back(copy: &Path, c: &Copied) -> Result<&'static str, String> {
    if hash_of(&c.path)? != c.now {
        return Err("It has changed since.".into());
    }
    let real = c.path.parent().and_then(|p| p.canonicalize().ok()).map(plain);
    if !real.is_some_and(|r| same(&r, &c.folder)) {
        return Err("A link leads there now, or its folder is gone.".into());
    }
    let Some(was) = &c.was else {
        return std::fs::remove_file(&c.path).map(|()| "deleted").map_err(|e| e.to_string());
    };
    let text = std::fs::read(copy).map_err(|e| format!("Its copy cannot be read: {e}"))?;
    if hash(&text) != *was {
        return Err("Its copy is damaged.".into());
    }
    std::fs::write(&c.path, &text).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    if let Some(mode) = c.mode.filter(|_| c.now.is_none()) {
        let _ = std::fs::set_permissions(&c.path, std::os::unix::fs::PermissionsExt::from_mode(mode));
    }
    Ok(if c.now.is_none() { "back" } else { "changed" })
}

/// The newest one of this session that can be undone.
fn last(all: &Path, session: &str) -> Value {
    let sets = std::fs::read_dir(all).into_iter().flatten().flatten().filter_map(|e| Some((load(&e.path())?, e.file_name().to_string_lossy().into_owned())));
    let newest = sets.filter(|(s, _)| s.done && s.session == session && age(s.at) < KEPT).max_by_key(|(s, _)| s.at);
    newest.map_or(Value::Null, |(s, id)| {
        let files: Vec<_> = s.files.iter().filter(|c| c.now != c.was).map(|c| c.path.to_string_lossy().into_owned()).collect();
        json!({ "undo": id, "at": s.at, "files": files })
    })
}

/// The talk ends before this message then. The session stays the same one. `look`: only whether it can.
fn talk_back(doors: &Doors, tab: &str, session: &str, to: &str, look: bool) -> Result<(), String> {
    let v = doors.order(tab, json!({ "do": "back", "session": session, "to": to, "look": look }), TALKS).ok_or("Claude did not say whether the talk went back. Look in the terminal.")?;
    match v["error"].as_str() {
        None => Ok(()),
        Some("unknown order") => Err(OLD_MOD.into()),
        Some("first") => Err(in_terminal("Before the first message there is no talk to go back to here.")),
        Some("gone") => Err(in_terminal("This message is not in the talk that Claude has now.")),
        Some(why) => Err(format!("The talk did not go back: {}", why.chars().take(300).collect::<String>())),
    }
}

/// Everything about one session that going back needs.
pub struct Session<'a> {
    pub here: Here,
    pub id: String,
    pub tab: &'a str,
    pub script: PathBuf,
    pub doors: &'a Doors,
    /// Nothing runs, asks, or stands open there now.
    pub rests: &'a dyn Fn() -> Result<(), String>,
}

pub fn act(s: &Session, act: &Act) -> Result<Value, String> {
    let all = folder();
    let look = |to: &str| -> Result<Plan, String> {
        let said = ask(&s.here, &s.id, to, true)?;
        plan(&said, &std::fs::read_to_string(&s.script).map_err(|e| e.to_string())?, &s.id, to)
    };
    let known = |to: &str| if sessions::is_uuid(to) { Ok(()) } else { Err("Claude has no place to go back to at this message.".to_string()) };
    match act {
        Act::Last => Ok(last(&all, &s.id)),
        Act::Look { to } => {
            known(to)?;
            // The talk can go back also where the files cannot.
            Ok(look(to).map_or_else(|why| json!({ "why": why_not(&why) }), |p| p.shown()))
        }
        Act::Undo { id } => {
            (s.rests)()?;
            undo(&all, &s.id, id)
        }
        Act::Go { to, mark, talk } => {
            known(to)?;
            (s.rests)()?;
            if *talk {
                talk_back(s.doors, s.tab, &s.id, to, true)?;
            }
            let mut out = json!({ "done": [], "left": [], "undo": null, "why": null });
            if let Some(mark) = mark {
                let now = look(to).map_err(|why| why_not(&why))?;
                if now.mark != *mark {
                    return Ok(json!({ "other": now.shown() }));
                }
                (s.rests)()?;
                out = go(&all, &s.id, &now, || ask(&s.here, &s.id, to, false))?;
            }
            // After half of the files, the talk still says what Claude has done to the others.
            if *talk && out["left"].as_array().is_none_or(Vec::is_empty) && out["why"].is_null() {
                match talk_back(s.doors, s.tab, &s.id, to, false) {
                    Ok(()) => out["talk"] = true.into(),
                    Err(why) => out["talkWhy"] = why.into(),
                }
            }
            Ok(out)
        }
    }
}

fn why_not(why: &str) -> String {
    if why.contains("No file checkpoint") {
        return "Claude Code has kept no files for this message. It keeps them for about the last 100 messages, and not from before the conversation was summed up.".into();
    }
    if why.contains("not enabled") {
        return "Claude Code keeps no files in this session.".into();
    }
    why.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TO: &str = "11111111-1111-4111-8111-111111111111";

    /// A project with a file that was edited, one that was made, and one that is gone since.
    struct P {
        root: PathBuf,
        script: String,
    }

    fn project(name: &str) -> P {
        let root = std::env::temp_dir().join(format!("tether-back-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("work")).unwrap();
        let root = plain(root.canonicalize().unwrap());
        let work = root.join("work");
        std::fs::write(work.join("bed.txt"), "kale\n").unwrap();
        std::fs::write(work.join("new.txt"), "by Claude\n").unwrap();
        let note = |id: &str, name: &str, had: Option<&str>| json!({ "type": "file-history-delta", "snapshotMessageId": id, "trackingPath": name, "backup": { "backupFileName": had, "realParentDir": work } }).to_string();
        let begins = |id: &str| json!({ "type": "file-history-snapshot", "messageId": id, "snapshot": { "messageId": id, "trackedFileBackups": {} } }).to_string();
        // Before this message "bed.txt" was made: that does not count.
        let script = [begins("0"), note("0", "bed.txt", None), begins(TO), note(TO, "bed.txt", Some("a@v1")), note(TO, "new.txt", None), note(TO, "gone.txt", Some("b@v1")), note(TO, "bed.txt", Some("a@v2"))].join("\n");
        P { root, script }
    }

    impl P {
        fn at(&self, name: &str) -> PathBuf {
            self.root.join("work").join(name)
        }

        fn plan(&self, names: &[&str]) -> Result<Plan, String> {
            let files: Vec<_> = names.iter().map(|n| self.at(n)).collect();
            plan(&json!({ "canRewind": true, "filesChanged": files, "insertions": 2, "deletions": 1 }), &self.script, "s", TO)
        }

        fn text(&self, name: &str) -> Option<String> {
            std::fs::read_to_string(self.at(name)).ok()
        }

        /// As Claude Code does it.
        fn claude(&self) -> Result<Value, String> {
            std::fs::write(self.at("bed.txt"), "bean\n").unwrap();
            std::fs::remove_file(self.at("new.txt")).unwrap();
            std::fs::write(self.at("gone.txt"), "leek\n").unwrap();
            Ok(json!({ "canRewind": true, "skippedLinks": 0 }))
        }
    }

    impl Drop for P {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    const ALL: [&str; 3] = ["bed.txt", "new.txt", "gone.txt"];

    #[test]
    fn it_says_what_happens_to_each_file_and_any_change_changes_the_mark() {
        let p = project("look");
        let a = p.plan(&ALL).unwrap();
        assert_eq!(a.files.iter().map(|f| f.how).collect::<Vec<_>>(), ["changed", "deleted", "back"]);
        assert_eq!(a.mark, p.plan(&ALL).unwrap().mark);
        assert_ne!(a.mark, p.plan(&ALL[..2]).unwrap().mark, "a file less");
        std::fs::write(p.at("bed.txt"), "kale\nmine\n").unwrap();
        let b = p.plan(&ALL).unwrap();
        assert_ne!(a.mark, b.mark, "somebody has written there");
        std::fs::write(p.at("gone.txt"), "mine").unwrap();
        assert_ne!(b.mark, p.plan(&ALL).unwrap().mark, "it is there again");
    }

    #[test]
    fn what_claude_would_leave_out_goes_to_the_terminal() {
        let p = project("odd");
        let why = |names: &[&str]| p.plan(names).err().expect("it can go back");
        assert!(why(&["unknown.txt"]).contains("cannot tell what would happen"), "no note of it");
        std::fs::remove_file(p.at("bed.txt")).unwrap();
        std::fs::create_dir(p.at("bed.txt")).unwrap();
        assert!(why(&ALL).contains("no file"), "a folder stands there");
        assert!(plan(&json!({ "canRewind": false }), "", "s", TO).is_err());
        assert!(plan(&json!({ "canRewind": true, "filesChanged": vec!["/x"; MOST_FILES + 1] }), "", "s", TO).err().unwrap().contains("More than 500"));
        let f = std::fs::File::create(p.at("new.txt")).unwrap();
        f.set_len(MOST + 1).unwrap();
        assert!(why(&["new.txt"]).contains("larger than 100 MB"));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_or_a_file_that_cannot_be_written_goes_to_the_terminal() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let p = project("links");
        let why = |names: &[&str]| p.plan(names).err().expect("it can go back");
        std::fs::set_permissions(p.at("bed.txt"), PermissionsExt::from_mode(0o444)).unwrap();
        // Whoever runs this as root may write everywhere.
        if unsafe { libc::geteuid() } != 0 {
            assert!(why(&["bed.txt"]).contains("cannot be written"));
        }
        std::fs::write(p.root.join("far.txt"), "mine").unwrap();
        std::fs::remove_file(p.at("new.txt")).unwrap();
        symlink(p.root.join("far.txt"), p.at("new.txt")).unwrap();
        assert!(why(&["new.txt"]).contains("a link"));
        std::fs::rename(p.root.join("work"), p.root.join("other")).unwrap();
        symlink(p.root.join("other"), p.root.join("work")).unwrap();
        assert!(why(&["bed.txt"]).contains("a link may lead there"));
        assert_eq!(std::fs::read_to_string(p.root.join("far.txt")).unwrap(), "mine");
    }

    #[test]
    fn it_goes_back_and_the_undo_brings_all_of_it_again() {
        let p = project("undo");
        let all = p.root.join("back");
        let v = go(&all, "s", &p.plan(&ALL).unwrap(), || p.claude()).unwrap();
        assert_eq!(v["done"].as_array().unwrap().iter().map(|c| c["how"].as_str().unwrap()).collect::<Vec<_>>(), ["changed", "deleted", "back"]);
        assert_eq!((v["left"].as_array().unwrap().len(), &v["why"]), (0, &Value::Null));
        let id = v["undo"].as_str().unwrap();
        assert_eq!(last(&all, "s")["undo"], id);
        assert_eq!(last(&all, "another"), Value::Null);
        only_the_person(&all, true);
        only_the_person(&all.join(id), true);
        for f in std::fs::read_dir(all.join(id)).unwrap().flatten() {
            only_the_person(&f.path(), false);
        }
        assert!(undo(&all, "another", id).is_err() && undo(&all, "s", "../x").is_err());
        let u = undo(&all, "s", id).unwrap();
        assert_eq!((u["done"].as_array().unwrap().len(), u["left"].as_array().unwrap().len()), (3, 0), "{u}");
        assert_eq!([p.text("bed.txt"), p.text("new.txt"), p.text("gone.txt")], [Some("kale\n".into()), Some("by Claude\n".into()), None]);
        assert_eq!(last(&all, "s"), Value::Null, "once");
        assert!(undo(&all, "s", id).is_err());
    }

    #[cfg(unix)]
    fn only_the_person(p: &Path, folder: bool) {
        let mode = std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(p).unwrap().permissions());
        assert_eq!(mode & 0o777, if folder { 0o700 } else { 0o600 }, "{}", p.display());
    }

    /// They take over the rights of the person's own folder, as Tether's folder does. Everyone (WD), signed-in people
    /// (AU), users (BU) and guests (BG) are not among them.
    #[cfg(windows)]
    fn only_the_person(p: &Path, folder: bool) {
        // Get-Acl stands in a module, which this PowerShell does not find under a newer one.
        let ask = format!("[IO.{}]::GetAccessControl($env:AT).Sddl", if folder { "Directory" } else { "File" });
        let out = Command::new("powershell").args(["-NoProfile", "-Command", &ask]).env("AT", p).output().unwrap();
        let acl = String::from_utf8_lossy(&out.stdout).trim().to_string();
        assert!(acl.contains("D:") && !["WD", "AU", "BU", "BG"].iter().any(|who| acl.contains(&format!(";;;{who})"))), "{}: {acl} {}", p.display(), String::from_utf8_lossy(&out.stderr));
    }

    #[test]
    fn an_old_copy_is_never_offered_and_goes_away() {
        let p = project("old");
        let all = p.root.join("back");
        let v = go(&all, "s", &p.plan(&ALL).unwrap(), || p.claude()).unwrap();
        let (dir, id) = (all.join(v["undo"].as_str().unwrap()), v["undo"].as_str().unwrap());
        let made = |ago: Duration| {
            let mut set = load(&dir).unwrap();
            set.at = now_ms() - ago.as_millis() as u64;
            save(&dir, &set).unwrap();
        };
        made(KEPT - Duration::from_secs(60));
        std::fs::create_dir(all.join("of-somebody-else")).unwrap();
        clean(&all);
        assert_eq!(last(&all, "s")["undo"], id);
        made(KEPT);
        assert_eq!(last(&all, "s"), Value::Null);
        assert!(undo(&all, "s", id).unwrap_err().contains("not there any more"));
        assert_eq!(p.text("bed.txt").unwrap(), "bean\n");
        clean(&all);
        assert!(!dir.exists() && all.join("of-somebody-else").exists());
    }

    #[test]
    fn half_of_it_names_each_file_and_the_undo_leaves_what_somebody_has_changed() {
        let p = project("half");
        let all = p.root.join("back");
        let v = go(&all, "s", &p.plan(&ALL).unwrap(), || {
            std::fs::write(p.at("bed.txt"), "bean\n").unwrap();
            std::fs::write(p.at("gone.txt"), "leek\n").unwrap();
            Ok(json!({ "canRewind": true, "skippedLinks": 0 }))
        }).unwrap();
        let names = |v: &Value, k: &str| v[k].as_array().unwrap().iter().map(|c| c["path"].as_str().unwrap().rsplit(['/', '\\']).next().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!((names(&v, "done"), names(&v, "left")), (vec!["bed.txt".to_string(), "gone.txt".into()], vec!["new.txt".to_string()]));
        std::fs::write(p.at("bed.txt"), "bean\nmine\n").unwrap();
        let id = v["undo"].as_str().unwrap();
        let u = undo(&all, "s", id).unwrap();
        assert_eq!((names(&u, "done"), names(&u, "left")), (vec!["gone.txt".to_string()], vec!["bed.txt".to_string()]));
        assert_eq!(p.text("bed.txt").unwrap(), "bean\nmine\n");
        assert_eq!(u["undo"], id, "the copy of it stays");
    }

    #[test]
    fn without_a_copy_nothing_is_changed_and_a_failure_leaves_no_undo() {
        let p = project("nocopy");
        std::fs::write(p.root.join("back"), "a file where the folder should be").unwrap();
        let why = go(&p.root.join("back"), "s", &p.plan(&ALL).unwrap(), || panic!("it went on")).unwrap_err();
        assert!(why.contains("nothing was changed"), "{why}");
        let v = go(&p.root.join("b"), "s", &p.plan(&ALL).unwrap(), || Err("No files were restored".into())).unwrap();
        assert_eq!((v["done"].as_array().unwrap().len(), v["left"].as_array().unwrap().len(), &v["undo"]), (0, 3, &Value::Null));
        assert_eq!(v["why"], "No files were restored");
    }

    #[test]
    fn what_claude_answers_is_read() {
        let line = |r: Value| json!({ "type": "control_response", "response": r }).to_string();
        assert_eq!(answer("{}"), None);
        assert_eq!(answer("nothing"), None);
        assert_eq!(answer(&line(json!({ "subtype": "success", "response": { "canRewind": true } }))), Some(Ok(json!({ "canRewind": true }))));
        for r in [json!({ "subtype": "error", "error": "No file checkpoint found for this message." }), json!({ "subtype": "success", "response": { "canRewind": false, "error": "No file checkpoint found for this message." } })] {
            assert!(why_not(&answer(&line(r)).unwrap().unwrap_err()).contains("kept no files"));
        }
    }
}
