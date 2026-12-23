//! Moves a session to another machine: the project it works in, and the conversation.
//!
//! This machine leads. Each side only does the small steps below, on its own disk. Everything
//! is carried over first and lies aside there; only then is the project unpacked, and the
//! conversation goes last, because it is what makes the session appear.
//!
//! A conversation only grows. When one is there already, from an earlier move, it must be how
//! this one begins, and what is new is added at its end. So a file that several accounts share
//! stays one file, and two that went different ways are never mixed.

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::parcel::{self, Label};
use crate::{machines, peer, sessions, util};

const PART: u64 = 4 * 1024 * 1024;
/// What a move that broke off left behind is cleared by the next one after this time.
const STALE: Duration = Duration::from_secs(24 * 3600);

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Step {
    /// Nobody works in this conversation.
    Rest { id: String },
    /// `parcel::ready`.
    Ready { dir: String },
    Pack { dir: String, known: Option<String> },
    /// How long a file is, and the sum over its first `upto` bytes.
    Sum { path: String, upto: Option<u64> },
    /// Where the conversation belongs, and what of it is there.
    Place { config: String, dir: String, id: String },
    /// What belongs to the conversation beside it.
    Beside { transcript: String },
    Part { path: String, at: u64 },
    Put { key: String, name: String, at: u64, data: String },
    Unpack { key: String, label: Label, dir: String },
    /// Adds the staged end to the conversation, which has `had` bytes.
    Join { key: String, transcript: String, had: u64 },
    /// Puts staged files beside the conversation.
    Lay { key: String, transcript: String, names: Vec<String> },
    Clear { key: String },
}

#[derive(Debug, Serialize, Deserialize)]
struct Packed {
    key: String,
    path: String,
    size: u64,
    label: Label,
    left: Vec<String>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Sum {
    size: u64,
    sum: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct Place {
    transcript: String,
    there: Option<Sum>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Extra {
    /// Below the conversation's own folder, with `/`.
    name: String,
    path: String,
    size: u64,
}

fn at(p: &Path) -> impl Fn(std::io::Error) -> String + '_ {
    move |e| format!("{}: {e}", p.display())
}

fn plain_key(key: &str) -> Result<&str, String> {
    let ok = key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit());
    ok.then_some(key).ok_or_else(|| "This move is not known.".to_string())
}

/// `a/b.txt` below a folder, and never outside of it.
fn plain_name(name: &str) -> Result<&str, String> {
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
            out.push(Extra { size: f.metadata().map_err(at(dir))?.len(), path: f.path().to_string_lossy().into_owned(), name });
        }
    }
    Ok(())
}

/// Does one step on this machine. `aside` is where things lie until they are complete.
fn here(aside: &Path, step: Step) -> Result<Value, String> {
    fn out<T: Serialize>(v: T) -> Result<Value, String> {
        serde_json::to_value(v).map_err(|e| e.to_string())
    }
    let full = |p: &str| PathBuf::from(util::expand_tilde(p));
    match step {
        Step::Rest { id } => {
            let live = sessions::list_sessions_impl("local")?.into_iter().any(|s| s.session_id == id && s.live.is_some());
            if live {
                return Err("This session is open. Close it first, or two would write into the same conversation.".into());
            }
            out(())
        }
        Step::Ready { dir } => out(parcel::ready(&full(&dir))?),
        Step::Pack { dir, known } => {
            if let Ok(old) = std::fs::read_dir(aside) {
                for f in old.flatten().filter(|f| f.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e > STALE))) {
                    let _ = std::fs::remove_dir_all(f.path());
                }
            }
            let key = crate::ask::new_key();
            let place = aside.join(&key);
            private_dir(&place)?;
            let path = place.join("project");
            let made = parcel::pack(&full(&dir), &path, known.as_slice()).and_then(|p| Ok((p, std::fs::metadata(&path).map_err(at(&path))?.len())));
            let (p, size) = made.inspect_err(|_| {
                let _ = std::fs::remove_dir_all(&place);
            })?;
            out(Packed { key, path: path.to_string_lossy().into_owned(), size, label: p.label, left: p.left })
        }
        Step::Sum { path, upto } => out(sum_of(&full(&path), upto)?),
        Step::Place { config, dir, id } => {
            if id.is_empty() || !id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') {
                return Err("This session has no id that can be moved.".into());
            }
            let config = full(&config);
            if !config.is_dir() {
                return Err(format!("There is no account in {}.", config.display()));
            }
            // Claude names the folder after the real path.
            let dir = full(&dir);
            let real = match (dir.canonicalize(), dir.parent().map(Path::canonicalize), dir.file_name()) {
                (Ok(d), ..) => d,
                (_, Some(Ok(up)), Some(name)) => up.join(name),
                _ => dir,
            };
            let real = real.to_string_lossy();
            let folder = sessions::encode_cwd(real.strip_prefix(r"\\?\").unwrap_or(&real));
            // Longer ones get a name of Claude's own making.
            if folder.len() > 200 {
                return Err("The path of this folder is too long.".into());
            }
            let transcript = config.join("projects").join(folder).join(format!("{id}.jsonl"));
            let there = if transcript.exists() { Some(sum_of(&transcript, None)?) } else { None };
            out(Place { transcript: transcript.to_string_lossy().into_owned(), there })
        }
        Step::Beside { transcript } => {
            let dir = full(&transcript).with_extension("");
            let mut all = Vec::new();
            if dir.is_dir() {
                files_below(&dir, "", &mut all)?;
            }
            out(all)
        }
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
        Step::Join { key, transcript, had } => {
            let new = aside.join(plain_key(&key)?).join("conversation");
            let path = full(&transcript);
            if let Some(up) = path.parent() {
                std::fs::create_dir_all(up).map_err(at(up))?;
            }
            let mut from = File::open(&new).map_err(at(&new))?;
            let mut options = OpenOptions::new();
            options.append(true);
            if had == 0 {
                options.create_new(true);
                #[cfg(unix)]
                std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            }
            let mut to = options.open(&path).map_err(at(&path))?;
            if to.metadata().map_err(at(&path))?.len() != had {
                return Err("The conversation there has just changed. Nothing was added to it.".into());
            }
            let done = std::io::copy(&mut from, &mut to).and_then(|_| to.sync_all());
            if done.is_err() {
                let _ = if had == 0 { std::fs::remove_file(&path) } else { to.set_len(had) };
            }
            out(done.map_err(at(&path))?)
        }
        Step::Lay { key, transcript, names } => {
            let from = aside.join(plain_key(&key)?).join("beside");
            let dir = full(&transcript).with_extension("");
            for name in names {
                let to = dir.join(plain_name(&name)?);
                if let Some(up) = to.parent() {
                    std::fs::create_dir_all(up).map_err(at(up))?;
                }
                std::fs::copy(from.join(&name), &to).map_err(at(&to))?;
            }
            out(())
        }
        Step::Clear { key } => {
            let _ = std::fs::remove_dir_all(aside.join(plain_key(&key)?));
            out(())
        }
    }
}

fn private_dir(p: &Path) -> Result<(), String> {
    std::fs::create_dir_all(p).map_err(at(p))?;
    #[cfg(unix)]
    std::fs::set_permissions(p, std::os::unix::fs::PermissionsExt::from_mode(0o700)).map_err(at(p))?;
    Ok(())
}

/// A step that a paired machine asks for.
pub fn serve(step: Value) -> Result<Value, String> {
    here(&machines::config_dir().join("moving"), serde_json::from_value(step).map_err(|_| "The Tether on the other machine is older or newer than this one. Update both.".to_string())?)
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

fn go(run: Run, m: &Move) -> Result<Moved, String> {
    if m.from == m.to {
        return Err("The session is on this machine already.".into());
    }
    for side in [&m.from, &m.to] {
        ask::<()>(run, side, Step::Rest { id: m.session.clone() })?;
    }
    // All that can be refused is asked before anything is carried.
    let place: Place = ask(run, &m.to, Step::Place { config: m.to_config.clone(), dir: m.to_dir.clone(), id: m.session.clone() })?;
    let said: Sum = ask(run, &m.from, Step::Sum { path: m.transcript.clone(), upto: None })?;
    let had = place.there.as_ref().map_or(0, |t| t.size);
    if let Some(there) = &place.there {
        let ours: Sum = ask(run, &m.from, Step::Sum { path: m.transcript.clone(), upto: Some(there.size) })?;
        if there.size > said.size || ours.sum != there.sum {
            return Err("The conversation went on there as well, so the two no longer fit together. Nothing was moved.".into());
        }
    }
    let packed: Option<Packed> = if m.project {
        let known: Option<String> = ask(run, &m.to, Step::Ready { dir: m.to_dir.clone() })?;
        Some(ask(run, &m.from, Step::Pack { dir: m.dir.clone(), known })?)
    } else {
        None
    };
    let key = packed.as_ref().map_or_else(crate::ask::new_key, |p| p.key.clone());
    // The same key on both sides; on one machine it would be the same folder.
    let far = crate::ask::new_key();
    let done = (|| {
        if let Some(p) = &packed {
            carry(run, m, &p.path, 0, p.size, &far, "project")?;
        }
        carry(run, m, &m.transcript, had, said.size, &far, "conversation")?;
        let ours: Vec<Extra> = ask(run, &m.from, Step::Beside { transcript: m.transcript.clone() })?;
        let theirs: Vec<Extra> = ask(run, &m.to, Step::Beside { transcript: place.transcript.clone() })?;
        // These only grow too, so the longer one is the later one.
        let new: Vec<&Extra> = ours.iter().filter(|o| !theirs.iter().any(|t| t.name == o.name && t.size >= o.size)).collect();
        for f in &new {
            plain_name(&f.name)?;
            carry(run, m, &f.path, 0, f.size, &far, &format!("beside/{}", f.name))?;
        }
        if let Some(p) = &packed {
            ask::<()>(run, &m.to, Step::Unpack { key: far.clone(), label: p.label.clone(), dir: m.to_dir.clone() })?;
        }
        let rest = || {
            ask::<()>(run, &m.to, Step::Lay { key: far.clone(), transcript: place.transcript.clone(), names: new.iter().map(|f| f.name.clone()).collect() })?;
            ask::<()>(run, &m.to, Step::Join { key: far.clone(), transcript: place.transcript.clone(), had })
        };
        rest().map_err(|e| if packed.is_some() { format!("The project is there, in {}, but the conversation is not: {e}", m.to_dir) } else { e })
    })();
    for (side, key) in [(&m.from, &key), (&m.to, &far)] {
        let _ = run(side, Step::Clear { key: key.clone() });
    }
    done?;
    Ok(Moved { transcript: place.transcript, left: packed.map(|p| p.left).unwrap_or_default() })
}

/// Blocks, so not for async workers.
pub fn move_impl(m: &Move) -> Result<Moved, String> {
    for side in [&m.from, &m.to] {
        if side != "local" && peer::id_of(side).is_none() {
            return Err("Tether moves sessions only between paired machines.".into());
        }
    }
    go(&|machine, step| {
        let step = json!(step);
        peer::ask(machine, "move_step", step.clone()).unwrap_or_else(|| serve(step))
    }, m)
}

#[cfg_attr(feature = "gui", tauri::command)]
pub async fn session_move(request: Move) -> Result<Moved, String> {
    tokio::task::spawn_blocking(move || move_impl(&request)).await.map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::process::Command;

    const ID: &str = "11111111-2222-3333-4444-555555555555";

    /// Two machines, as two folders.
    struct Two(PathBuf);

    impl Two {
        fn new(name: &str) -> Two {
            let root = std::env::temp_dir().canonicalize().unwrap().join(format!("tether-moving-{name}-{}", std::process::id()));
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
        fn go(&self, m: &Move, stop: usize) -> (Result<Moved, String>, usize) {
            let n = Cell::new(0);
            let r = go(&|side, step| {
                n.set(n.get() + 1);
                if n.get() == stop {
                    return Err("broken off".into());
                }
                if matches!(step, Step::Rest { .. }) {
                    return Ok(Value::Null);
                }
                // As it goes over the link.
                let step = serde_json::from_str(&serde_json::to_string(&step).unwrap()).unwrap();
                here(&self.0.join(side).join("aside"), step)
            }, m);
            (r, n.get())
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
    fn a_session_goes_there_and_comes_back() {
        let t = Two::new("both");
        let r = t.go(&t.there("a", "b"), 0).0.unwrap();
        assert_eq!(r.transcript, t.path(&t.said("b")));
        assert_eq!((t.read("b/shop/file").as_str(), t.read(&t.said("b")).as_str()), ("not committed\n", "one\ntwo\n"));
        assert_eq!(t.read(&t.said("b").replace(".jsonl", "/subagents/x.jsonl")), "sub\n");

        // It goes on there, and what is new comes back into the same file.
        t.write(&t.said("b"), "one\ntwo\nthree\n");
        t.git("b/shop", &["commit", "-qam", "y"]);
        t.git("a/shop", &["checkout", "-q", "."]);
        let link = t.0.join("a/other-account");
        std::fs::hard_link(t.0.join(t.said("a")), &link).unwrap();
        t.go(&t.there("b", "a"), 0).0.unwrap();
        assert_eq!((t.read("a/shop/file").as_str(), t.read("a/other-account").as_str()), ("not committed\n", "one\ntwo\nthree\n"));
        assert_eq!(t.aside(), 0);

        // Both went on: nothing is touched.
        t.write(&t.said("a"), "one\ntwo\nthree\nhere\n");
        t.write(&t.said("b"), "one\ntwo\nthree\nthere\n");
        let no = t.go(&t.there("a", "b"), 0).0.unwrap_err();
        assert!(no.contains("no longer fit"), "{no}");
        assert_eq!(t.read(&t.said("b")), "one\ntwo\nthree\nthere\n");
    }

    #[test]
    fn a_move_that_breaks_off_changes_nothing_and_can_be_repeated() {
        let t = Two::new("broken");
        let m = t.there("a", "b");
        let mut stop = 1;
        loop {
            let (r, _) = t.go(&m, stop);
            assert_eq!((t.read("a/shop/file").as_str(), t.read(&t.said("a")).as_str()), ("not committed\n", "one\ntwo\n"));
            let Err(e) = r else { break };
            assert_eq!(t.read(&t.said("b")), "(none)", "step {stop}");
            // Once the project is in place it stays, and the person is told.
            assert_eq!(t.0.join("b/shop").exists(), e.contains("The project is there"), "step {stop}: {e}");
            let _ = std::fs::remove_dir_all(t.0.join("b/shop"));
            stop += 1;
        }
        assert!(stop > 14, "{stop}");
        assert_eq!(t.read(&t.said("b")), "one\ntwo\n");
    }

    #[test]
    fn only_the_conversation_goes_when_that_is_asked() {
        let t = Two::new("words");
        t.write("b/shop/other", "x");
        let r = t.go(&Move { project: false, ..t.there("a", "b") }, 0).0.unwrap();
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
        let place = |id: &str| here(&t.0, Step::Place { config: t.path("b/claude"), dir: t.path("b/shop"), id: id.into() });
        assert!(place("../x").is_err() && place("").is_err() && place(ID).is_ok());
    }
}
