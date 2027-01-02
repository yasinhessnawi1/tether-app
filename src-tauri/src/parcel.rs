//! A project on its way to another machine: its branch, and what is not committed yet.
//!
//! Git does the work. What is staged and what lies in the folder become two commits that no
//! branch shows, and all of it goes into one bundle. On the other side nothing is overwritten:
//! a new folder appears whole or not at all, and a folder that is there already is only
//! brought forward when it holds nothing the sender does not know.
//!
//! Files that git ignores are never packed, only named: keys are often among them.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

const REFS: &str = "refs/tether/parcel";
/// So many ignored names are enough to see what stays behind.
const NAMED: usize = 200;

/// A Tether that can move such a folder asks for it in another way (`plain`), so the one that
/// reads this is too old.
const NO_PROJECT: &str = "This folder is no git project. To move it, update Tether on both machines.";

/// What comes with the bundle.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Label {
    /// None: no branch is checked out.
    pub branch: Option<String>,
    pub head: String,
    /// What is staged, and what lies in the folder, as commits.
    index: String,
    work: String,
    /// Where the project comes from, without a name or password in it.
    pub origin: Option<String>,
    /// Keeps two moves of one project apart.
    mark: String,
    /// Files that once came here uncommitted, still lie here, and are ignored by now. They stay
    /// here, and are not taken for deleted there.
    #[serde(default)]
    ignored: Vec<String>,
}

#[derive(Debug)]
pub struct Packed {
    pub label: Label,
    pub state: State,
    /// Ignored by git, so it stays here.
    pub left: Vec<String>,
}

pub(crate) fn git(dir: &Path) -> Command {
    let mut c = Command::new("git");
    crate::os::quiet(&mut c);
    for (k, _) in std::env::vars_os() {
        if k.to_string_lossy().starts_with("GIT_") {
            c.env_remove(k);
        }
    }
    // An app that was not started from a terminal has a PATH without most programs.
    #[cfg(not(test))]
    {
        static PATH: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
        if let Some(p) = PATH.get_or_init(|| crate::util::base_env().into_iter().find(|(k, _)| k.eq_ignore_ascii_case("PATH")).map(|(_, v)| v)) {
            c.env("PATH", p);
        }
    }
    // The tests must not depend on whose computer they run on.
    #[cfg(test)]
    c.env("GIT_CONFIG_GLOBAL", if cfg!(windows) { "NUL" } else { "/dev/null" }).env("GIT_CONFIG_NOSYSTEM", "1");
    // No program of the project's runs while it is packed or unpacked.
    c.args(["-c", "core.hooksPath=/dev/null", "-c", "core.fsmonitor=false", "-c", "core.quotePath=false", "-C"]).arg(dir);
    c.env("LC_ALL", "C").env("GIT_TERMINAL_PROMPT", "0").stdin(Stdio::null());
    for who in ["AUTHOR", "COMMITTER"] {
        c.env(format!("GIT_{who}_NAME"), "Tether").env(format!("GIT_{who}_EMAIL"), "tether@localhost");
    }
    c
}

/// The line with git's reason. Advice may follow it, as for a folder on a disk of its own.
pub(crate) fn why(said: &[u8]) -> String {
    let said = String::from_utf8_lossy(said);
    let said = said.trim();
    let line = said.lines().rfind(|l| l.starts_with("fatal: ")).or(said.lines().last());
    format!("git: {}", line.unwrap_or("it failed"))
}

pub(crate) fn run(c: &mut Command) -> Result<String, String> {
    let out = c.output().map_err(|e| format!("git: {e}"))?;
    if !out.status.success() {
        return Err(why(&out.stderr));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim_end_matches(['\n', '\r']).to_string())
}

fn ask(dir: &Path, args: &[&str]) -> Result<String, String> {
    run(git(dir).args(args))
}

/// The address without who signs in with it.
fn plain(url: &str) -> Option<String> {
    match url.split_once("://") {
        Some((kind, rest)) => {
            let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
            let bare = host.rsplit('@').next().unwrap_or(host);
            // For ssh the name is a part of the address, and a password is none.
            let name = host.rsplit_once('@').map(|(who, _)| who).filter(|w| kind == "ssh" && !w.contains(':'));
            Some(format!("{kind}://{}{bare}/{path}", name.map(|n| format!("{n}@")).unwrap_or_default()))
        }
        // git@host:path; a path on this machine means nothing on the other one.
        None => url.split_once(':').filter(|(host, _)| host.len() > 1 && !host.contains(['/', '\\'])).map(|_| url.to_string()),
    }
}

/// A name of its own beside `near`, for what is not finished yet.
pub(crate) fn beside(near: &Path, what: &str) -> Result<PathBuf, String> {
    let name = near.file_name().ok_or("this is no folder of a project")?.to_string_lossy();
    let id = crate::ask::new_key();
    Ok(near.with_file_name(format!(".{name}.{what}-{}", &id[..12])))
}

/// Runs git with `names` as what it reads.
pub(crate) fn feed(c: &mut Command, names: &[&str]) -> Result<String, String> {
    use std::io::Write;
    let mut child = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("git: {e}"))?;
    let mut to = child.stdin.take().ok_or("git: no input")?;
    let text: Vec<u8> = names.iter().flat_map(|n| n.bytes().chain([0])).collect();
    let feed = std::thread::spawn(move || to.write_all(&text));
    let out = child.wait_with_output().map_err(|e| format!("git: {e}"))?;
    let _ = feed.join();
    if !out.status.success() {
        return Err(why(&out.stderr));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The files that the last parcel replaced, in a new folder beside the project.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Before {
    pub path: String,
    pub files: usize,
    /// They may have been replaced in another folder of the same project.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unsure: bool,
}

/// Makes a folder beside `dir` that nobody has yet, and has `lay` fill it.
pub(crate) fn set_out(dir: &Path, files: usize, lay: impl FnOnce(&Path) -> Result<(), String>) -> Result<Before, String> {
    let name = dir.file_name().ok_or("this is no folder of a project")?.to_string_lossy();
    for n in 1..100 {
        let to = dir.with_file_name(if n == 1 { format!("{name} before the move") } else { format!("{name} before the move {n}") });
        match std::fs::create_dir(&to) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            made => made.map_err(|e| format!("{}: {e}", to.display()))?,
        }
        // Who may look into the project is not known here, so only its owner may.
        return match crate::moving::private_dir(&to).and_then(|()| lay(&to)) {
            Ok(()) => Ok(Before { path: crate::os::slashes(&to.to_string_lossy()), files, unsure: false }),
            Err(e) => {
                let _ = std::fs::remove_dir_all(&to);
                Err(e)
            }
        };
    }
    Err(format!("There are too many folders with files from before a move beside {}.", dir.display()))
}

/// What of `BEFORE` is not the same in the commit it stands on.
const REPLACED: [&str; 5] = ["diff-tree", "-r", "-z", "--no-renames", "--name-only"];

/// What a project looks like at a moment. Equal ones hold the same.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct State {
    /// None: no branch is checked out.
    pub branch: Option<String>,
    pub head: String,
    /// The trees of what is staged, and of what lies in the folder.
    index: String,
    work: String,
}

/// What a project was when it left for another machine. Coming back, it may replace just that.
const SENT: &str = "tether-sent.json";
/// The files that came with the last parcel and were in no commit, each with what was in it.
const CAME: &str = "tether-came.json";
/// Of a parcel that is being laid out, see `Under`.
const UNDER: &str = "tether-under.json";
/// What lay in the folder before a parcel replaced it. Git keeps such a name apart for each
/// folder of a project that has several.
const BEFORE: &str = "refs/worktree/tether/before";
/// The same as an older Tether writes it, also the 0.17.0: one for all folders of a project.
const BEFORE_ONCE: &str = "refs/tether/before";

fn git_dir(dir: &Path) -> Result<PathBuf, String> {
    ask(dir, &["rev-parse", "--absolute-git-dir"]).map(PathBuf::from)
}

pub(crate) fn lines(text: &str) -> Vec<String> {
    text.split('\0').filter(|n| !n.is_empty()).map(String::from).collect()
}

/// Whether `dir` is a project of its own, and one that git can tell everything about.
fn sound(dir: &Path) -> Result<(), String> {
    let git_dir = git_dir(dir)?;
    for (sign, what) in [("MERGE_HEAD", "a merge"), ("rebase-merge", "a rebase"), ("rebase-apply", "a rebase"), ("CHERRY_PICK_HEAD", "a cherry-pick"), ("REVERT_HEAD", "a revert"), ("BISECT_LOG", "a bisect")] {
        if git_dir.join(sign).exists() {
            return Err(format!("There is {what} under way in {}. Finish it first.", dir.display()));
        }
    }
    // Small letters and S: git was told not to look at these files.
    let unseen = lines(&ask(dir, &["ls-files", "-v", "-z"])?);
    if let Some(f) = unseen.iter().find(|l| l.starts_with(|c: char| c.is_ascii_lowercase() || c == 'S')) {
        return Err(format!("In {} git was told not to look at {}. Tether cannot tell whether it changed.", dir.display(), &f[2..]));
    }
    Ok(())
}

fn is_top(dir: &Path) -> bool {
    let top = ask(dir, &["rev-parse", "--show-toplevel"]).ok().and_then(|t| std::fs::canonicalize(t).ok());
    top.is_some() && top == std::fs::canonicalize(dir).ok()
}

/// Files that a program of the project's own turns into something else, as git-lfs does. What
/// git holds is not what lies in the folder, and that program would have to run.
fn no_filters(dir: &Path) -> Result<(), String> {
    use std::io::Write;
    let names = git(dir).args(["ls-files", "-z", "-c", "-o", "--exclude-standard"]).output().map_err(|e| format!("git: {e}"))?.stdout;
    let mut child = git(dir).args(["check-attr", "-z", "--stdin", "filter"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| format!("git: {e}"))?;
    let mut to = child.stdin.take().ok_or("git: no input")?;
    let feed = std::thread::spawn(move || to.write_all(&names));
    let out = child.wait_with_output().map_err(|e| format!("git: {e}"))?;
    let _ = feed.join();
    let all: Vec<&[u8]> = out.stdout.split(|b| *b == 0).collect();
    match all.chunks_exact(3).find(|f| ![&b"unspecified"[..], b"unset"].contains(&f[2])) {
        Some(f) => Err(format!("{} goes through the filter \"{}\" (as git-lfs does). Tether cannot move such a project yet.", String::from_utf8_lossy(f[0]), String::from_utf8_lossy(f[2]))),
        None => Ok(()),
    }
}

/// The project as it is now. It writes into git's store, and changes nothing a person sees.
pub fn state(dir: &Path) -> Result<State, String> {
    let top = ask(dir, &["rev-parse", "--show-toplevel"]).map_err(|e| if e.contains("not a git repository") { NO_PROJECT.to_string() } else { e })?;
    if !is_top(dir) {
        return Err(format!("The project begins in {top}. Move it from there."));
    }
    let head = ask(dir, &["rev-parse", "--verify", "-q", "HEAD^{commit}"]).map_err(|_| "This project has no commit yet.".to_string())?;
    sound(dir)?;
    if ask(dir, &["ls-files", "-s"])?.lines().any(|l| l.starts_with("160000 ")) {
        return Err("This project has other projects inside it (submodules). Tether cannot move those yet.".into());
    }
    no_filters(dir)?;
    let index = ask(dir, &["write-tree"])?;
    // In an index of its own: what the person has staged stays as it is.
    let real = git_dir(dir)?.join("index");
    let mine = real.with_file_name(format!("tether-index-{}", &crate::ask::new_key()[..12]));
    let work = (|| {
        if real.exists() {
            let fail = |e: std::io::Error| e.to_string();
            std::fs::copy(&real, &mine).map_err(fail)?;
            // Git doubts a file that is as young as the index. With a new time it would not.
            let time = std::fs::metadata(&real).and_then(|m| m.modified()).map_err(fail)?;
            std::fs::OpenOptions::new().write(true).open(&mine).and_then(|f| f.set_modified(time)).map_err(fail)?;
        }
        run(git(dir).env("GIT_INDEX_FILE", &mine).args(["add", "-A"]))?;
        run(git(dir).env("GIT_INDEX_FILE", &mine).args(["write-tree"]))
    })();
    let _ = std::fs::remove_file(&mine);
    let work = work?;
    // A project inside that git does not know as one would arrive empty.
    if ask(dir, &["ls-tree", "-r", &work])?.lines().any(|l| l.starts_with("160000 ")) {
        return Err("There is another git project inside this one. Tether cannot move that yet.".into());
    }
    // Without --short: that adds "heads/" when a tag has the same name.
    let branch = ask(dir, &["symbolic-ref", "-q", "HEAD"]).ok().and_then(|b| b.strip_prefix("refs/heads/").map(String::from));
    Ok(State { branch, head, index, work })
}

/// The files of a tree.
fn names(dir: &Path, tree: &str) -> Result<BTreeSet<String>, String> {
    Ok(lines(&ask(dir, &["ls-tree", "-r", "-z", "--name-only", tree])?).into_iter().collect())
}

/// Whether a file, or a link, lies there.
fn lies(at: &Path) -> bool {
    std::fs::symlink_metadata(at).is_ok_and(|m| !m.is_dir())
}

/// See `CAME`.
fn came(dir: &Path) -> Result<BTreeMap<String, String>, String> {
    Ok(std::fs::read(git_dir(dir)?.join(CAME)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default())
}

/// Files that are in no commit, of the folder as it is in `work`.
fn uncommitted(dir: &Path, head: &str, work: &str) -> Result<Vec<String>, String> {
    Ok(lines(&ask(dir, &["diff-tree", "-r", "-z", "--no-renames", "--name-only", "--diff-filter=A", head, work])?))
}

/// See `Label::ignored`.
fn ignored(dir: &Path, state: &State) -> Result<Vec<String>, String> {
    let mut there: Vec<String> = came(dir)?.into_keys().filter(|n| lies(&dir.join(n))).collect();
    if !there.is_empty() {
        let goes = names(dir, &state.work)?;
        there.retain(|n| !goes.contains(n));
    }
    Ok(there)
}

/// Packs the project in `dir` into the file `to`. `known`: the commit the other side is on.
pub fn pack(dir: &Path, to: &Path, known: Option<&str>) -> Result<Packed, String> {
    let state = state(dir)?;
    if ask(dir, &["rev-parse", "--is-shallow-repository"])? == "true" {
        return Err("Only a part of this project's history is here. Run \"git fetch --unshallow\" first.".into());
    }
    if known.is_some_and(|k| ask(dir, &["merge-base", "--is-ancestor", k, &state.head]).is_err()) {
        return Err("The project there has commits that are not here. Bring the two together with git first.".into());
    }
    let commit = |tree: &str| ask(dir, &["commit-tree", tree, "-p", &state.head, "-m", "Not committed yet"]);
    let label = Label {
        index: commit(&state.index)?,
        work: commit(&state.work)?,
        origin: ask(dir, &["remote", "get-url", "origin"]).ok().and_then(|u| plain(&u)),
        mark: crate::ask::new_key()[..12].into(),
        ignored: ignored(dir, &state)?,
        branch: state.branch.clone(),
        head: state.head.clone(),
    };
    let refs = [("index", &label.index), ("work", &label.work)].map(|(n, id)| (format!("{REFS}/{}/{n}", label.mark), id));
    let made = (|| {
        for (name, id) in &refs {
            ask(dir, &["update-ref", name, id])?;
        }
        let mut c = git(dir);
        c.args(["bundle", "create", "-q"]).arg(to).args(refs.iter().map(|(n, _)| n)).args(known.map(|k| format!("^{k}")));
        run(&mut c)
    })();
    drop_refs(dir, &label.mark);
    made?;
    Ok(Packed { label, state, left: left(dir)? })
}

/// What stays behind because git ignores it.
pub fn left(dir: &Path) -> Result<Vec<String>, String> {
    Ok(lines(&ask(dir, &["ls-files", "-o", "-i", "--exclude-standard", "--directory", "-z"])?).into_iter().take(NAMED).collect())
}

/// The project went to another machine like this.
pub fn sent(dir: &Path, state: &State) -> Result<(), String> {
    note(dir, SENT, state)?;
    // Somebody went on from what a move that was cut off had left, so that is not put back any more.
    if let Ok(_alone) = Alone::of(dir) {
        let _ = std::fs::remove_file(git_dir(dir)?.join(UNDER));
    }
    Ok(())
}

/// Whether the git of this machine can do what is asked of it here.
pub(crate) fn new_enough() -> Result<(), String> {
    let version = run(git(Path::new(".")).arg("version")).map_err(|_| "Git is not installed on that machine.".to_string())?;
    let mut n = version.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse::<u32>().ok());
    if (n.next().unwrap_or(0), n.next().unwrap_or(0)) < (2, 29) {
        return Err(format!("The git on that machine is too old ({version}). It has to be 2.29 or newer."));
    }
    Ok(())
}

/// The commit a folder stands on, for `pack` on the other side. None: there is nothing yet.
/// An error when it holds something that a parcel would have to overwrite.
pub fn ready(dir: &Path) -> Result<Option<String>, String> {
    Ok(look(dir)?.map(|(head, _)| head))
}

fn look(dir: &Path) -> Result<Option<(String, Alone)>, String> {
    new_enough()?;
    match std::fs::read_dir(dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", dir.display())),
        Ok(mut files) => {
            if files.next().is_none() {
                return Ok(None);
            }
        }
    }
    if !is_top(dir) {
        return Err(format!("There is something else in {}. Choose another folder.", dir.display()));
    }
    let alone = Alone::of(dir)?;
    mend(dir)?;
    let head = ask(dir, &["rev-parse", "--verify", "-q", "HEAD^{commit}"]).map_err(|_| format!("{} is a project without a commit. Choose another folder.", dir.display()))?;
    sound(dir)?;
    if !ask(dir, &["status", "--porcelain", "-uall"])?.is_empty() {
        // What was sent from here comes back changed or not, and nothing else lies here.
        let sent: Option<State> = std::fs::read(git_dir(dir)?.join(SENT)).ok().and_then(|b| serde_json::from_slice(&b).ok());
        if sent.is_none() || sent != Some(state(dir)?) {
            return Err(format!("{} has changes that are not committed. Commit them or move them away first.", dir.display()));
        }
    }
    Ok(Some((head, alone)))
}

/// Lays out the uncommitted files that the last parcel replaced here. None: it replaced none.
pub fn before(dir: &Path) -> Result<Option<Before>, String> {
    if !is_top(dir) {
        return Ok(None);
    }
    let there = |name: &&str| ask(dir, &["rev-parse", "--verify", "-q", name]).is_ok();
    let Some(kept) = [BEFORE, BEFORE_ONCE].into_iter().find(there) else { return Ok(None) };
    // Whose the old one is can only be said where the project has no other folder.
    let own = git_dir(dir)?;
    let several = || own.join("commondir").exists() || std::fs::read_dir(own.join("worktrees")).is_ok_and(|mut d| d.next().is_some());
    let unsure = kept == BEFORE_ONCE && several();
    let names = replaced(dir, kept)?;
    if names.is_empty() {
        return Ok(None);
    }
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let index = git_dir(dir)?.join(format!("tether-index-{}", &crate::ask::new_key()[..12]));
    let done = set_out(dir, names.len(), |to| {
        run(git(dir).env("GIT_INDEX_FILE", &index).args(["read-tree", kept]))?;
        let prefix = format!("--prefix={}/", crate::os::slashes(&to.to_string_lossy()));
        feed(git(dir).env("GIT_INDEX_FILE", &index).args(["checkout-index", "-q", "-z", "--stdin", &prefix]), &names)?;
        // Git does not always say so when one was not written.
        match names.iter().find(|n| std::fs::symlink_metadata(to.join(n)).is_err()) {
            Some(n) => Err(format!("{n} could not be written.")),
            None => Ok(()),
        }
    });
    let _ = std::fs::remove_file(&index);
    done.map(|b| Some(Before { unsure, ..b }))
}

fn replaced(dir: &Path, kept: &str) -> Result<Vec<String>, String> {
    let was = format!("{kept}^");
    let mut args = REPLACED.to_vec();
    args.extend(["--diff-filter=d", &was, kept]);
    Ok(lines(&ask(dir, &args)?))
}

/// Puts a parcel into `dir`. Returns how many files that were not committed it replaced.
pub fn unpack(bundle: &Path, label: &Label, dir: &Path) -> Result<usize, String> {
    let ids = [&label.head, &label.index, &label.work, &label.mark];
    if ids.iter().any(|i| !i.bytes().all(|b| b.is_ascii_hexdigit())) || ids[..3].iter().any(|i| i.len() < 40) || label.mark.len() != 12 {
        return Err("This parcel is damaged.".into());
    }
    if let Some(b) = &label.branch {
        ask(Path::new("."), &["check-ref-format", "--branch", b]).map_err(|_| "This parcel names a branch that cannot be.".to_string())?;
    }
    match look(dir)? {
        None => {
            let new = beside(dir, "arrives")?;
            std::fs::create_dir_all(&new).map_err(|e| format!("{}: {e}", new.display()))?;
            let made = (|| {
                let format = if label.head.len() == 64 { "--object-format=sha256" } else { "--object-format=sha1" };
                ask(&new, &["init", "-q", format])?;
                fetch(&new, bundle, label)?;
                apart(&new, label)?;
                if let Some(url) = &label.origin {
                    ask(&new, &["remote", "add", "origin", url])?;
                }
                stand(&new, label)?;
                ask(&new, &["read-tree", "--reset", "-u", &label.work])?;
                ask(&new, &["read-tree", &label.index])?;
                note_came(&new, label)?;
                drop_refs(&new, &label.mark);
                // Only an empty folder can be there, and this fails when it is not empty any more.
                if dir.exists() {
                    std::fs::remove_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
                }
                std::fs::rename(&new, dir).map_err(|e| format!("{}: {e}", dir.display()))
            })();
            if made.is_err() {
                let _ = std::fs::remove_dir_all(&new);
            }
            made.map(|()| 0)
        }
        Some((old, _alone)) => {
            let result = fetch(dir, bundle, label).and_then(|()| forward(dir, label, &old));
            drop_refs(dir, &label.mark);
            result
        }
    }
}

fn note_came(dir: &Path, label: &Label) -> Result<(), String> {
    let new: BTreeSet<String> = uncommitted(dir, &label.head, &label.work)?.into_iter().collect();
    let all = lines(&ask(dir, &["ls-tree", "-r", "-z", &label.work])?);
    // "mode kind id", a tab, and the name.
    let came: BTreeMap<&str, &str> = all.iter().filter_map(|l| l.split_once('\t')).filter(|(_, n)| new.contains(*n)).filter_map(|(what, n)| Some((n, what.rsplit(' ').next()?))).collect();
    note(dir, CAME, &came)
}

/// Leaves a note in git's own folder of the project.
fn note<T: Serialize>(dir: &Path, name: &str, what: &T) -> Result<(), String> {
    crate::peer::store::write_private(&git_dir(dir)?.join(name), &serde_json::to_vec(what).map_err(|e| e.to_string())?)
}

/// Only one at a time lays files into a folder, or puts them back. A Tether that ends lets go.
struct Alone(std::fs::File);

impl Alone {
    fn of(dir: &Path) -> Result<Alone, String> {
        let path = git_dir(dir)?.join("tether-alone");
        let file = std::fs::File::create(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        match file.try_lock() {
            Err(std::fs::TryLockError::WouldBlock) => Err(format!("Another move into {} is under way.", dir.display())),
            // Some disks of other computers know no locks.
            _ => Ok(Alone(file)),
        }
    }
}

impl Drop for Alone {
    /// Said outright: a program that starts at this moment may still have the file for a blink.
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// An index of its own beside the real one, which stays as it is.
struct Scratch<'a> {
    dir: &'a Path,
    index: PathBuf,
}

impl Scratch<'_> {
    fn of(dir: &Path) -> Result<Scratch<'_>, String> {
        Ok(Scratch { dir, index: git_dir(dir)?.join(format!("tether-index-{}", &crate::ask::new_key()[..12])) })
    }

    fn git(&self) -> Command {
        let mut c = git(self.dir);
        c.env("GIT_INDEX_FILE", &self.index);
        c
    }

    fn ask(&self, args: &[&str]) -> Result<String, String> {
        run(self.git().args(args))
    }

    /// What of `tree` is not like that in the folder.
    fn other(&self, tree: &str) -> Result<BTreeSet<String>, String> {
        self.ask(&["read-tree", tree])?;
        let _ = self.ask(&["update-index", "-q", "--refresh"]);
        Ok(lines(&self.ask(&["diff-files", "-z", "--name-only"])?).into_iter().collect())
    }
}

impl Drop for Scratch<'_> {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.index);
    }
}

/// The tree `work` with `names` as `how` says: `--add` as they lie in the folder, `--force-remove`
/// without them.
fn changed(dir: &Path, work: &str, how: &str, names: &[String]) -> Result<String, String> {
    if names.is_empty() {
        return ask(dir, &["rev-parse", &format!("{work}^{{tree}}")]);
    }
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let scratch = Scratch::of(dir)?;
    scratch.ask(&["read-tree", work])?;
    feed(scratch.git().args(["update-index", how, "-z", "--stdin"]), &names)?;
    scratch.ask(&["write-tree"])
}

/// How the project stood before a parcel, on disk for as long as that is laid out: when Tether or
/// the computer goes down meanwhile, the next look puts it back.
#[derive(Serialize, Deserialize)]
struct Under {
    /// The git that writes the files, and when it began. It goes on when Tether ends.
    git: Option<(u32, Option<i64>)>,
    old: String,
    /// What HEAD named, if a branch.
    was: Option<String>,
    /// The branch that came, where it stood, and the commit that came.
    branch: Option<String>,
    stood: Option<String>,
    head: String,
    /// The trees of what was staged, of what lay in the folder, and of what comes.
    index: String,
    work: String,
    new: String,
    /// `Label::mark`.
    mark: String,
}

impl Under {
    /// Returns the files that somebody else has changed meanwhile, as `put_back`.
    fn undo(&self, dir: &Path) -> Result<Vec<String>, String> {
        let branch = self.branch.as_ref().map(|b| format!("refs/heads/{b}"));
        // Only from where the move had brought it: somebody may have gone on with it.
        if let (Some(b), Some(at)) = (&branch, &self.stood) {
            let _ = ask(dir, &["update-ref", b, at, &self.head]);
        }
        let _ = match &self.was {
            Some(b) => ask(dir, &["symbolic-ref", "HEAD", b]),
            None => ask(dir, &["update-ref", "--no-deref", "HEAD", &self.old]),
        };
        if let (Some(b), None) = (&branch, &self.stood) {
            let _ = ask(dir, &["update-ref", "-d", b, &self.head]);
        }
        let back = put_back(dir, &self.work, &self.new)?;
        ask(dir, &["read-tree", &self.index])?;
        Ok(back)
    }

    /// The files that somebody has worked on since `begun`, and those that were only written in part.
    fn since(&self, dir: &Path, begun: Option<std::time::SystemTime>) -> Result<(Vec<String>, Vec<String>), String> {
        let scratch = Scratch::of(dir)?;
        // Git writes its index after the files. A copy: the lock of the real one may still lie there.
        let _ = std::fs::copy(git_dir(dir)?.join("index"), &scratch.index);
        let half = [&self.work, &self.index].contains(&&scratch.ask(&["write-tree"])?);
        let (old, new) = (names(dir, &self.work)?, names(dir, &self.new)?);
        let (not_new, not_old) = (scratch.other(&self.new)?, scratch.other(&self.work)?);
        // Only these did the move write.
        let written: BTreeSet<String> = lines(&ask(dir, &["diff-tree", "-r", "-z", "--no-renames", "--name-only", &self.work, &self.new])?).into_iter().collect();
        let (mut theirs, mut part) = (Vec::new(), Vec::new());
        for n in old.union(&new) {
            if (old.contains(n) && !not_old.contains(n)) || (new.contains(n) && !not_new.contains(n)) {
                continue;
            }
            if !lies(&dir.join(n)) {
                // Git takes a file away before it writes it anew.
                if old.contains(n) && new.contains(n) && !(half && written.contains(n)) {
                    theirs.push(n.clone());
                }
            } else if new.contains(n) && written.contains(n) && self.in_part(dir, n, half) {
                part.push(n.clone());
            } else {
                theirs.push(n.clone());
            }
        }
        // The index of the scratch is the one of `work` now. A file from before may only show up
        // because it is ignored no longer.
        for n in lines(&scratch.ask(&["ls-files", "-o", "--exclude-standard", "-z"])?).into_iter().filter(|n| !new.contains(n)) {
            let young = std::fs::symlink_metadata(dir.join(&n)).is_ok_and(|m| !m.is_dir() && m.modified().ok() > begun);
            if young {
                theirs.push(n);
            }
        }
        Ok((theirs, part))
    }

    /// Whether the file is only the beginning of what came. When the power goes, it is often empty.
    fn in_part(&self, dir: &Path, name: &str, half: bool) -> bool {
        let at = dir.join(name);
        let Some(size) = std::fs::symlink_metadata(&at).ok().filter(|m| m.is_file()).map(|m| m.len()) else { return false };
        if size == 0 || !half {
            return size == 0;
        }
        let whole = git(dir).args(["cat-file", "blob", &format!("{}:{name}", self.new)]).output();
        whole.is_ok_and(|w| w.status.success() && size < w.stdout.len() as u64 && std::fs::read(&at).is_ok_and(|b| w.stdout.starts_with(&b)))
    }
}

/// Puts back what a move left half done when it was cut off. Whatever cannot be put back now
/// stays noted, and the next move tries again.
fn mend(dir: &Path) -> Result<(), String> {
    let own = git_dir(dir)?;
    let at = own.join(UNDER);
    let Some(under) = std::fs::read(&at).ok().and_then(|b| serde_json::from_slice::<Under>(&b).ok()) else { return Ok(()) };
    let cut = |why: String| format!("The last move into {} was cut off, and {why}", dir.display());
    if under.git.is_some_and(|(pid, began)| crate::os::alive(pid) && crate::sessions::proc_start_secs(pid) == began) {
        return Err(cut("git is still writing its files. Try again in a minute.".into()));
    }
    // Where HEAD has moved it was as good as done, or somebody went on from there.
    if ask(dir, &["rev-parse", "HEAD"]).as_ref() == Ok(&under.old) && ask(dir, &["symbolic-ref", "-q", "HEAD"]).ok() == under.was {
        sound(dir)?;
        // Without any change in it there is nothing to put back.
        let clean = ask(dir, &["status", "--porcelain", "-uall"])?.is_empty();
        let mut part = Vec::new();
        if !clean {
            let (theirs, half) = under.since(dir, std::fs::metadata(&at).and_then(|m| m.modified()).ok())?;
            if !theirs.is_empty() {
                let more = if theirs.len() > 5 { format!(" and {} more", theirs.len() - 5) } else { String::new() };
                return Err(cut(format!("files were changed there since then: {}{more}. Everything was left as it is. Commit what is there, or move it away first.", theirs[..theirs.len().min(5)].join(", "))));
            }
            part = half;
        }
        // The git that was cut off left its lock. A young one may be somebody else's.
        let lock = own.join("index.lock");
        if let Ok(m) = std::fs::metadata(&lock) {
            if !m.modified().is_ok_and(|t| t.elapsed().is_ok_and(|e| e.as_secs() > 60)) {
                return Err(cut("git may still be at work there. Try again in a minute.".into()));
            }
            let _ = std::fs::remove_file(&lock);
        }
        if !clean {
            let fail = |e: String| cut(format!("it could not be put back ({e}). Try again, or commit what is there."));
            for n in &part {
                std::fs::remove_file(dir.join(n)).map_err(|e| fail(format!("{n}: {e}")))?;
            }
            under.undo(dir).map_err(fail)?;
        }
    }
    let _ = std::fs::remove_file(&at);
    drop_refs(dir, &under.mark);
    Ok(())
}

/// Files that came here once, lie here still, and are ignored here, while they come again: those
/// that nobody touched, which may be replaced, and those that are this machine's own by now.
fn came_again(dir: &Path, work: &str, label: &Label) -> Result<(Vec<String>, Vec<String>), String> {
    let (mut same, mut own) = (Vec::new(), Vec::new());
    let before = came(dir)?;
    if before.is_empty() {
        return Ok((same, own));
    }
    for n in lines(&ask(dir, &["diff-tree", "-r", "-z", "--no-renames", "--name-only", "--diff-filter=A", work, &label.work])?) {
        let Some(was) = before.get(&n).filter(|_| std::fs::symlink_metadata(dir.join(&n)).is_ok_and(|m| m.is_file())) else { continue };
        let id = |tree: &str| ask(dir, &["rev-parse", "--verify", "-q", &format!("{tree}:{n}")]).ok();
        let now = ask(dir, &["hash-object", "--path", &n, "--", &n])?;
        if now == *was || Some(now) == id(&label.work) {
            same.push(n);
        } else if id(&label.index).is_none() {
            own.push(n);
        }
    }
    Ok((same, own))
}

/// Brings a project that is there already to what came.
fn forward(dir: &Path, label: &Label, old: &str) -> Result<usize, String> {
    let was = ask(dir, &["symbolic-ref", "-q", "HEAD"]).ok();
    let behind = |from: &str| ask(dir, &["merge-base", "--is-ancestor", from, &label.head]).is_ok();
    let ahead = || format!("{} has commits that did not come from here. Bring the two together with git first.", dir.display());
    if !behind(old) {
        return Err(ahead());
    }
    // The branch may be there without being checked out, and stand somewhere else.
    let mut stood = None;
    if let Some(b) = &label.branch {
        let name = format!("refs/heads/{b}");
        stood = ask(dir, &["rev-parse", "--verify", "-q", &name]).ok();
        if stood.as_ref().is_some_and(|at| !behind(at)) {
            return Err(ahead());
        }
        // Another folder of the same project may have it checked out.
        if was.as_ref() != Some(&name) && ask(dir, &["worktree", "list", "--porcelain"])?.lines().any(|l| l == format!("branch {name}")) {
            return Err(format!("The branch {b} is open in another folder of this project there."));
        }
    }
    apart(dir, label)?;
    let mut now = state(dir)?;
    if !label.ignored.is_empty() {
        let mine = uncommitted(dir, old, &now.work)?;
        let stay: Vec<String> = label.ignored.iter().filter(|n| mine.contains(n)).cloned().collect();
        now.work = changed(dir, &now.work, "--force-remove", &stay)?;
    }
    let (same, own) = came_again(dir, &now.work, label)?;
    let new = changed(dir, &label.work, "--force-remove", &own)?;
    in_the_way(dir, &now.work, &new, &same)?;
    let mut count = 0;
    if now.work != ask(dir, &["rev-parse", &format!("{old}^{{tree}}")])? || now.index != now.work {
        // It came from here and was not committed. It stays within reach all the same.
        let kept = ask(dir, &["commit-tree", &now.work, "-p", old, "-m", "Before a session came back"])?;
        ask(dir, &["update-ref", BEFORE, &kept])?;
        count = replaced(dir, BEFORE)?.len();
    }
    let work = changed(dir, &now.work, "--add", &same)?;
    let mut under = Under { git: None, old: old.into(), was, branch: label.branch.clone(), stood, head: label.head.clone(), index: now.index, work, new, mark: label.mark.clone() };
    note(dir, UNDER, &under)?;
    let done = (|| {
        // The index says what lies in the folder, and then both go on together.
        ask(dir, &["read-tree", &under.work])?;
        let _ = ask(dir, &["update-index", "-q", "--refresh"]);
        let git = git(dir).args(["read-tree", "-m", "-u", &under.work, &under.new]).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|e| format!("git: {e}"))?;
        under.git = Some((git.id(), crate::sessions::proc_start_secs(git.id())));
        let noted = note(dir, UNDER, &under);
        let out = git.wait_with_output().map_err(|e| format!("git: {e}"))?;
        if !out.status.success() {
            return Err(why(&out.stderr));
        }
        noted?;
        stand(dir, label)?;
        ask(dir, &["read-tree", &label.index])?;
        note_came(dir, label)
    })();
    let back = done.map_err(|why| (why, under.undo(dir)));
    // What could not be put back now is tried again before the next move.
    if !matches!(back, Err((_, Err(_)))) {
        let _ = std::fs::remove_file(git_dir(dir)?.join(UNDER));
    }
    if let Err((why, back)) = back {
        return Err(match back {
            Ok(theirs) if theirs.is_empty() => why,
            Ok(theirs) => format!("{why} Changed there meanwhile, and left as it is: {}.", theirs.join(", ")),
            Err(e) => format!("{why} Not everything could be put back ({e}). What lay there is kept in git, under {BEFORE}."),
        });
    }
    let _ = std::fs::remove_file(git_dir(dir)?.join(SENT));
    Ok(count)
}

/// Makes the files again what they were in `old`, after `new` was only laid in part. A file that
/// is neither of the two is somebody's own work of this moment: it stays, and is named.
fn put_back(dir: &Path, old: &str, new: &str) -> Result<Vec<String>, String> {
    let scratch = Scratch::of(dir)?;
    let there = |n: &str| lies(&dir.join(n));
    let not_new = scratch.other(new)?;
    let came = lines(&ask(dir, &["diff-tree", "-r", "-z", "--no-renames", "--name-only", "--diff-filter=A", old, new])?);
    let (mut theirs, mut away) = (Vec::new(), Vec::new());
    for n in came.into_iter().filter(|n| there(n)) {
        if not_new.contains(&n) { theirs.push(n) } else { away.push(n) }
    }
    let changed = lines(&ask(dir, &["diff-tree", "-r", "-z", "--no-renames", "--name-only", "--diff-filter=a", old, new])?);
    let changed: BTreeSet<String> = changed.into_iter().collect();
    // New ones first: one may lie where a folder was.
    for n in &away {
        std::fs::remove_file(dir.join(n)).map_err(|e| format!("{n}: {e}"))?;
        for (i, _) in n.rmatch_indices('/') {
            if std::fs::remove_dir(dir.join(&n[..i])).is_err() {
                break;
            }
        }
    }
    for n in scratch.other(old)? {
        // Only what the parcel would have changed can be its work.
        if there(&n) && (!changed.contains(&n) || not_new.contains(&n)) {
            theirs.push(n);
        } else if changed.contains(&n) {
            // When it was deleted in `new`, it is only missing. One name at a time: they are few.
            if there(&n) {
                std::fs::remove_file(dir.join(&n)).map_err(|e| format!("{n}: {e}"))?;
            }
            scratch.ask(&["checkout-index", "-q", "--", &n])?;
        }
    }
    Ok(theirs)
}

/// Two names that are one on this disk: the one file would replace the other.
fn apart(dir: &Path, label: &Label) -> Result<(), String> {
    if ask(dir, &["config", "--type=bool", "core.ignorecase"]).as_deref() != Ok("true") {
        return Ok(());
    }
    let mut seen = std::collections::HashMap::new();
    for name in lines(&ask(dir, &["ls-tree", "-r", "-z", "--name-only", &label.work])?) {
        if let Some(other) = seen.insert(name.to_lowercase(), name.clone()) {
            return Err(format!("{other} and {name} would be the same file on that machine."));
        }
    }
    Ok(())
}

/// Git writes over a file that it ignores, and the folder counts as clean with one in it.
/// `same`: those that may be written over.
fn in_the_way(dir: &Path, old: &str, new: &str, same: &[String]) -> Result<(), String> {
    let mut had = names(dir, old)?;
    had.extend(same.iter().cloned());
    // Only another way to write a name that git knows, on a disk that takes both for one.
    let fold: BTreeSet<String> = if ask(dir, &["config", "--type=bool", "core.ignorecase"]).as_deref() == Ok("true") { had.iter().map(|h| h.to_lowercase()).collect() } else { BTreeSet::new() };
    let known = |name: &str| had.contains(name) || fold.contains(&name.to_lowercase());
    /// The first file at or below `name` that git does not know.
    fn stray(dir: &Path, name: &str, known: &dyn Fn(&str) -> bool) -> Option<String> {
        let at = dir.join(name);
        let m = std::fs::symlink_metadata(&at).ok()?;
        if !m.is_dir() {
            return (!known(name)).then(|| name.to_string());
        }
        let Ok(files) = std::fs::read_dir(&at) else { return Some(name.to_string()) };
        files.map(|f| f.ok()).find_map(|f| match f.as_ref().map(|f| f.file_name().into_string()) {
            Some(Ok(own)) => stray(dir, &format!("{name}/{own}"), known),
            _ => Some(name.to_string()),
        })
    }
    for name in lines(&ask(dir, &["diff-tree", "-r", "-z", "--no-renames", "--name-only", "--diff-filter=A", old, new])?) {
        let above = name.match_indices('/').map(|(i, _)| &name[..i]).find(|p| std::fs::symlink_metadata(dir.join(p)).is_ok_and(|m| !m.is_dir()) && !known(p)).map(String::from);
        if let Some(file) = above.or_else(|| stray(dir, &name, &known)) {
            return Err(format!("{file} is in the way in {}. Git ignores it there. Move it away first.", dir.display()));
        }
    }
    Ok(())
}

fn drop_refs(dir: &Path, mark: &str) {
    for n in ["index", "work"] {
        let _ = ask(dir, &["update-ref", "-d", &format!("{REFS}/{mark}/{n}")]);
    }
}

/// Brings in what is in the bundle, and looks that it is what the label says.
fn fetch(dir: &Path, bundle: &Path, label: &Label) -> Result<(), String> {
    let refs = format!("{REFS}/{}", label.mark);
    let mut c = git(dir);
    // Old projects have commits with a badly written name or date. That does no harm.
    for id in ["missingEmail", "missingSpaceBeforeEmail", "missingNameBeforeEmail", "badEmail", "badDate", "badDateOverflow", "badTimezone", "missingSpaceBeforeDate", "zeroPaddedDate", "zeroPaddedFilemode"] {
        c.args(["-c", &format!("fetch.fsck.{id}=ignore")]);
    }
    run(c.args(["-c", "fetch.fsckObjects=true", "fetch", "-q", "--no-tags", "--no-write-fetch-head"]).arg(bundle).arg(format!("+{refs}/*:{refs}/*")))?;
    for (n, id) in [("index", &label.index), ("work", &label.work)] {
        let is = |what: String, id: &String| ask(dir, &["rev-parse", &what]).as_ref() == Ok(id);
        if !is(format!("{refs}/{n}"), id) || !is(format!("{refs}/{n}^"), &label.head) {
            drop_refs(dir, &label.mark);
            return Err("This parcel is damaged.".into());
        }
    }
    Ok(())
}

/// HEAD, and the branch, on the commit that came.
fn stand(dir: &Path, label: &Label) -> Result<(), String> {
    match &label.branch {
        Some(b) => {
            let name = format!("refs/heads/{b}");
            ask(dir, &["update-ref", &name, &label.head])?;
            ask(dir, &["symbolic-ref", "HEAD", &name])
        }
        None => ask(dir, &["update-ref", "--no-deref", "HEAD", &label.head]),
    }
    .map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Trip {
        root: PathBuf,
    }

    impl Trip {
        fn new(name: &str) -> Trip {
            let root = std::env::temp_dir().join(format!("tether-parcel-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(root.join("a")).unwrap();
            let t = Trip { root };
            ask(&t.at("a"), &["init", "-q", "-b", "main"]).unwrap();
            t.write("a/one", "1\n");
            t.write("a/two", "2\n");
            t.write("a/gone", "x\n");
            t.write("a/.gitignore", "secret\nout/\n");
            t.commit("a");
            t
        }
        fn at(&self, p: &str) -> PathBuf {
            self.root.join(p)
        }
        fn write(&self, p: &str, text: &str) {
            std::fs::create_dir_all(self.at(p).parent().unwrap()).unwrap();
            std::fs::write(self.at(p), text).unwrap();
        }
        fn read(&self, p: &str) -> String {
            std::fs::read_to_string(self.at(p)).unwrap()
        }
        fn commit(&self, d: &str) {
            ask(&self.at(d), &["add", "-A"]).unwrap();
            ask(&self.at(d), &["commit", "-q", "-m", "x"]).unwrap();
        }
        fn state(&self, d: &str) -> (String, String, Vec<String>) {
            let g = |a: &[&str]| ask(&self.at(d), a).unwrap();
            let stray = std::fs::read_dir(self.at(d).join(".git")).unwrap().flatten().map(|f| f.file_name().to_string_lossy().into_owned()).filter(|n| n.contains("tether-index")).collect();
            assert_eq!(g(&["for-each-ref", REFS]), "");
            (g(&["status", "--porcelain=v1", "-b", "-uall"]), g(&["rev-parse", "HEAD"]), stray)
        }
        fn go(&self, from: &str, to: &str) -> Result<Vec<String>, String> {
            let known = ready(&self.at(to))?;
            let b = self.at("bundle");
            let p = pack(&self.at(from), &b, known.as_deref())?;
            let label: Label = serde_json::from_str(&serde_json::to_string(&p.label).unwrap()).unwrap();
            unpack(&b, &label, &self.at(to))?;
            assert_eq!(state(&self.at(to)).unwrap(), p.state);
            sent(&self.at(from), &p.state).unwrap();
            Ok(p.left)
        }
        /// Something of every kind that is not committed.
        fn change(&self) {
            self.write("a/one", "staged\n");
            ask(&self.at("a"), &["add", "one"]).unwrap();
            self.write("a/one", "staged and more\n");
            self.write("a/two", "changed\n");
            self.write("a/new file æ", "new\n");
            std::fs::remove_file(self.at("a/gone")).unwrap();
            self.write("a/secret", "key\n");
            self.write("a/out/big", "0\n");
        }
    }

    impl Drop for Trip {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    /// Such a disk: git adds a line about it.
    #[cfg(unix)]
    #[test]
    fn a_folder_without_git_on_a_disk_of_its_own_is_one_without_git() {
        let said = run(git(Path::new("/dev")).args(["rev-parse", "--show-toplevel"])).unwrap_err();
        assert!(said.contains("not a git repository"), "{said}");
        assert_eq!(why(b"fatal: not a git repository (or any parent up to mount point /home)\nStopping at filesystem boundary (GIT_DISCOVERY_ACROSS_FILESYSTEM not set).\n"), "git: fatal: not a git repository (or any parent up to mount point /home)");
        assert_eq!(why(b"error: one\nerror: two\n"), "git: error: two");
        assert_eq!(why(b""), "git: it failed");
    }

    #[test]
    fn a_project_arrives_as_it_was_and_comes_back() {
        let t = Trip::new("there");
        t.change();
        let before = t.state("a");
        assert!(before.0.contains("MM one") && before.0.contains(" D gone") && before.0.contains("?? "));
        assert_eq!(t.go("a", "b").unwrap(), ["out/", "secret"]);
        assert_eq!(t.state("a"), before, "nothing changed here");
        assert_eq!(t.state("b"), before);
        assert_eq!((t.read("b/one").as_str(), t.read("b/new file æ").as_str()), ("staged and more\n", "new\n"));
        assert!(!t.at("b/secret").exists() && !t.at("b/gone").exists());

        // Work goes on there, and comes back when this side is clean.
        t.commit("b");
        t.write("b/two", "from b\n");
        t.write("a/two", "went on here too\n");
        assert!(t.go("b", "a").unwrap_err().contains("not committed"));
        assert_eq!(t.state("a"), before);
        // What lies here is exactly what was sent: it may be replaced, and is kept.
        t.write("a/two", "changed\n");
        t.go("b", "a").unwrap();
        assert_eq!(t.state("a"), t.state("b"));
        assert_eq!((t.read("a/two").as_str(), t.read("a/secret").as_str()), ("from b\n", "key\n"));
        assert_eq!(ask(&t.at("a"), &["show", &format!("{BEFORE}:two")]).unwrap(), "changed");
        assert_eq!(std::fs::read_dir(&t.root).unwrap().count(), 3, "nothing half done is left");
        // It can be had again as files, and the project itself stays as it is.
        let now = t.state("a");
        for name in ["a before the move", "a before the move 2"] {
            let b = super::before(&t.at("a")).unwrap().unwrap();
            assert!(b.path.ends_with(name), "{}", b.path);
            assert_eq!((b.files, t.read(&format!("{name}/one")).as_str(), t.read(&format!("{name}/two")).as_str(), t.read(&format!("{name}/new file æ")).as_str()), (3, "staged and more\n", "changed\n", "new\n"));
            assert_eq!(std::fs::read_dir(t.at(name)).unwrap().count(), 3, "only what was replaced");
        }
        assert_eq!(t.state("a"), now);
        assert_eq!(super::before(&t.at("b")), Ok(None));
        assert_eq!(super::before(&t.root), Ok(None));
    }

    #[test]
    fn a_file_that_is_ignored_over_there_by_now_is_not_deleted_here() {
        let t = Trip::new("ignored");
        t.write("a/.env", "key\n");
        t.write("a/scrap", "x\n");
        t.go("a", "b").unwrap();
        t.write("b/.gitignore", "secret\nout/\n.env\n");
        t.write("b/.env", "their key\n");
        std::fs::remove_file(t.at("b/scrap")).unwrap();
        t.commit("b");
        assert_eq!(t.go("b", "a").unwrap(), [".env"]);
        assert_eq!(t.read("a/.env"), "key\n");
        assert!(!t.at("a/scrap").exists(), "deleted there, so also here");
        assert_eq!(super::before(&t.at("a")).unwrap().unwrap().files, 1);
        // And once more there and back.
        t.write("a/one", "on\n");
        t.go("a", "b").unwrap();
        t.go("b", "a").unwrap();
        assert_eq!((t.read("a/.env").as_str(), t.read("b/.env").as_str()), ("key\n", "their key\n"));
    }

    /// As with a list of ignored files that belongs to that computer and not to the project.
    #[test]
    fn a_file_that_only_the_other_machine_ignores_goes_there_again() {
        let t = Trip::new("theirs");
        t.write("a/.env", "key\n");
        let go = |from: &str, to: &str| {
            let known = ready(&t.at(to))?;
            let p = pack(&t.at(from), &t.at("bundle"), known.as_deref())?;
            unpack(&t.at("bundle"), &p.label, &t.at(to))?;
            sent(&t.at(from), &p.state)
        };
        go("a", "b").unwrap();
        t.write("b/.git/info/exclude", ".env\n");
        let both = || (t.read("a/.env"), t.read("b/.env"));
        let were = |a: &str, b: &str| (a.to_string(), b.to_string());
        go("b", "a").unwrap();
        assert_eq!(both(), were("key\n", "key\n"));
        // Nobody touched it there: it goes along again, also when it is new.
        go("a", "b").unwrap();
        go("b", "a").unwrap();
        t.write("a/.env", "new key\n");
        go("a", "b").unwrap();
        assert_eq!(both(), were("new key\n", "new key\n"));
        go("b", "a").unwrap();
        // That machine has one of its own by now: each keeps its.
        t.write("b/.env", "their key\n");
        t.write("a/one", "on\n");
        for _ in 0..2 {
            go("a", "b").unwrap();
            assert_eq!((both(), t.read("b/one").as_str()), (were("new key\n", "their key\n"), "on\n"));
            go("b", "a").unwrap();
            assert_eq!(both(), were("new key\n", "their key\n"));
        }
        // One that never came from here is nobody's to replace.
        t.write("b/.git/info/exclude", ".env\nmine\n");
        t.write("b/mine", "x\n");
        t.write("a/mine", "y\n");
        assert!(go("a", "b").unwrap_err().contains("mine is in the way"));
        assert_eq!(t.read("b/mine"), "x\n");
    }

    #[test]
    fn each_folder_of_a_project_keeps_what_was_replaced_in_it() {
        let t = Trip::new("folders");
        ask(&t.at("a"), &["worktree", "add", "-q", "-b", "other", "../w"]).unwrap();
        for (from, to) in [("a", "b"), ("w", "c")] {
            t.write(&format!("{from}/one"), &format!("of {from}\n"));
            t.go(from, to).unwrap();
            t.write(&format!("{to}/one"), "went on\n");
        }
        t.go("b", "a").unwrap();
        t.go("c", "w").unwrap();
        for d in ["a", "w"] {
            let b = super::before(&t.at(d)).unwrap().unwrap();
            assert_eq!((b.files, b.unsure, t.read(&format!("{d} before the move/one"))), (1, false, format!("of {d}\n")));
        }
        // From a Tether that kept one for all: it is to be had in each, with a word that it may be another's.
        for d in ["a", "w"] {
            ask(&t.at(d), &["update-ref", BEFORE_ONCE, BEFORE]).unwrap();
            ask(&t.at(d), &["update-ref", "-d", BEFORE]).unwrap();
        }
        for d in ["a", "w"] {
            let b = super::before(&t.at(d)).unwrap().unwrap();
            assert_eq!((b.files, b.unsure, t.read(&format!("{d} before the move 2/one"))), (1, true, "of w\n".to_string()));
        }
        // Where there is no other folder it is sure. And an older Tether does not say.
        ask(&t.at("a"), &["worktree", "remove", "--force", "../w"]).unwrap();
        assert!(!super::before(&t.at("a")).unwrap().unwrap().unsure);
        assert!(!serde_json::from_str::<Before>(r#"{"path":"/x","files":1}"#).unwrap().unsure);
    }

    #[test]
    fn a_move_that_was_cut_off_is_put_back() {
        let t = Trip::new("cut");
        t.go("a", "b").unwrap();
        for f in ["one", "two", "fresh"] {
            t.write(&format!("a/{f}"), "new\n");
        }
        t.commit("a");
        let (b, was) = (t.at("b"), t.state("b"));
        let old = ready(&b).unwrap().unwrap();
        let p = pack(&t.at("a"), &t.at("bundle"), Some(&old)).unwrap();
        let now = state(&b).unwrap();
        let noted = |git: Option<(u32, Option<i64>)>| {
            let under = Under { git, old: old.clone(), was: Some("refs/heads/main".into()), branch: Some("main".into()), stood: Some(old.clone()), head: p.label.head.clone(), index: now.index.clone(), work: now.work.clone(), new: p.label.work.clone(), mark: p.label.mark.clone() };
            note(&b, UNDER, &under).unwrap();
        };
        let lock = b.join(".git/index.lock");
        let age = || std::fs::File::options().write(true).open(&lock).unwrap().set_modified(std::time::SystemTime::UNIX_EPOCH).unwrap();
        let cut = || {
            noted(None);
            fetch(&b, &t.at("bundle"), &p.label).unwrap();
            ask(&b, &["read-tree", "-m", "-u", &now.work, &p.label.work]).unwrap();
            // As when the power goes in the middle of that.
            t.write("b/.git/index.lock", "");
        };
        cut();
        // The lock may still be somebody's. Nothing is touched, and nothing forgotten.
        for _ in 0..2 {
            assert!(ready(&b).unwrap_err().contains("in a minute"));
            assert_eq!(t.read("b/one"), "new\n");
        }
        age();
        assert_eq!(ready(&b), Ok(Some(old.clone())));
        assert_eq!((t.state("b"), t.read("b/one").as_str(), t.at("b/fresh").exists()), (was.clone(), "1\n", false));

        // Cut off while files were written: one in part, one taken away, one empty.
        noted(None);
        fetch(&b, &t.at("bundle"), &p.label).unwrap();
        t.write("b/one", "ne");
        t.write("b/fresh", "");
        std::fs::remove_file(t.at("b/two")).unwrap();
        assert_eq!(ready(&b), Ok(Some(old.clone())));
        assert_eq!((t.state("b"), t.read("b/one").as_str(), t.at("b/fresh").exists()), (was, "1\n", false));

        // One that is under way is left alone, and so is a git that outlived its Tether.
        cut();
        age();
        let other = Alone::of(&b).unwrap();
        assert!(ready(&b).unwrap_err().contains("under way"));
        drop(other);
        let me = std::process::id();
        noted(Some((me, crate::sessions::proc_start_secs(me))));
        assert!(ready(&b).unwrap_err().contains("still writing"));
        assert_eq!(t.read("b/one"), "new\n");

        // Whoever has gone on from there loses nothing, with a commit or without.
        noted(None);
        for (file, text) in [("b/one", "went on\n"), ("b/own", "mine\n")] {
            let had = std::fs::read(t.at(file)).ok();
            t.write(file, text);
            let no = ready(&b).unwrap_err();
            assert!(no.contains("changed there since") && no.contains(&file[2..]), "{no}");
            assert_eq!((t.read(file).as_str(), t.read("b/fresh").as_str()), (text, "new\n"));
            match had {
                Some(had) => std::fs::write(t.at(file), had).unwrap(),
                None => std::fs::remove_file(t.at(file)).unwrap(),
            }
        }
        std::fs::remove_file(&lock).unwrap();
        t.commit("b");
        assert!(ready(&b).unwrap().is_some());
        assert_eq!(t.read("b/one"), "new\n");
    }

    #[test]
    fn nothing_is_overwritten() {
        let t = Trip::new("over");
        t.write("full/file", "mine\n");
        assert!(t.go("a", "full").unwrap_err().contains("something else"));
        t.go("a", "b").unwrap();
        // Both went on.
        t.write("a/one", "a\n");
        t.commit("a");
        t.write("b/one", "b\n");
        t.commit("b");
        let b = t.state("b");
        assert!(t.go("a", "b").unwrap_err().contains("not here"));
        assert_eq!((t.state("b"), t.read("b/one").as_str()), (b, "b\n"));

        // A file that git ignores there, and that came to be a part of the project here.
        t.go("a", "c").unwrap();
        t.write("c/secret", "mine\n");
        t.write("a/.gitignore", "out/\n");
        t.write("a/secret", "theirs\n");
        t.commit("a");
        let c = t.state("c");
        assert!(t.go("a", "c").unwrap_err().contains("secret is in the way"));
        assert_eq!((t.state("c"), t.read("c/secret").as_str()), (c.clone(), "mine\n"));
        // The same where a folder has to come.
        std::fs::remove_file(t.at("a/secret")).unwrap();
        t.write("a/secret/deep/file", "theirs\n");
        t.commit("a");
        assert!(t.go("a", "c").unwrap_err().contains("in the way"));
        assert_eq!((t.state("c"), t.read("c/secret").as_str()), (c, "mine\n"));
        std::fs::remove_file(t.at("c/secret")).unwrap();
        t.go("a", "c").unwrap();
        assert_eq!((t.state("c"), t.read("c/secret/deep/file").as_str()), (t.state("a"), "theirs\n"));
    }

    #[test]
    fn what_somebody_changes_during_a_move_is_not_undone() {
        let t = Trip::new("undo");
        t.write("a/dir/x", "x\n");
        t.write("a/was", "a file\n");
        t.write("a/still", "s\n");
        t.commit("a");
        t.go("a", "b").unwrap();
        let old = state(&t.at("b")).unwrap().work;
        t.write("a/one", "new\n");
        t.write("a/two", "new\n");
        t.write("a/fresh/four", "new\n");
        t.write("a/fresh/five", "new\n");
        std::fs::remove_file(t.at("a/gone")).unwrap();
        std::fs::remove_dir_all(t.at("a/dir")).unwrap();
        t.write("a/dir", "a file now\n");
        std::fs::remove_file(t.at("a/was")).unwrap();
        t.write("a/was/in", "a folder now\n");
        t.commit("a");
        let new = state(&t.at("a")).unwrap().work;
        let b = t.at("b");
        ask(&b, &["fetch", "-q", t.at("a").to_str().unwrap(), "main"]).unwrap();
        let lay = || {
            ask(&b, &["read-tree", &old]).unwrap();
            let _ = ask(&b, &["update-index", "-q", "--refresh"]);
            ask(&b, &["read-tree", "-m", "-u", &old, &new]).unwrap();
        };
        // Nothing was laid, and all of it.
        assert_eq!(put_back(&b, &old, &new), Ok(vec![]));
        assert_eq!(state(&b).unwrap().work, old);
        lay();
        assert_eq!(state(&b).unwrap().work, new);
        assert_eq!(put_back(&b, &old, &new), Ok(vec![]));
        assert_eq!(state(&b).unwrap().work, old);
        assert!(!t.at("b/fresh").exists());
        // Somebody writes meanwhile: over an old one, over new ones, and where nothing came.
        lay();
        for f in ["one", "fresh/five", "still"] {
            t.write(&format!("b/{f}"), "just now\n");
        }
        let mut theirs = put_back(&b, &old, &new).unwrap();
        theirs.sort();
        assert_eq!(theirs, ["fresh/five", "one", "still"]);
        for f in &theirs {
            assert_eq!(t.read(&format!("b/{f}")), "just now\n");
        }
        assert_eq!((t.read("b/two").as_str(), t.read("b/gone").as_str(), t.read("b/dir/x").as_str(), t.read("b/was").as_str()), ("2\n", "x\n", "x\n", "a file\n"));
        assert!(!t.at("b/fresh/four").exists());
    }

    #[test]
    fn a_folder_that_becomes_a_file_takes_no_ignored_file_with_it() {
        let t = Trip::new("shape");
        t.write("a/lib/known", "x\n");
        t.commit("a");
        t.go("a", "b").unwrap();
        t.write("b/lib/secret", "mine\n");
        std::fs::remove_dir_all(t.at("a/lib")).unwrap();
        t.write("a/lib", "a file now\n");
        assert!(t.go("a", "b").unwrap_err().contains("lib/secret is in the way"));
        assert_eq!(t.read("b/lib/secret"), "mine\n");
        std::fs::remove_file(t.at("b/lib/secret")).unwrap();
        t.go("a", "b").unwrap();
        assert_eq!(t.read("b/lib"), "a file now\n");
    }

    #[test]
    fn it_goes_again_without_a_new_commit() {
        let t = Trip::new("again");
        ask(&t.at("a"), &["tag", "main"]).unwrap();
        t.go("a", "b").unwrap();
        t.write("a/one", "more\n");
        t.go("a", "b").unwrap();
        assert_eq!((t.state("b"), t.read("b/one").as_str()), (t.state("a"), "more\n"));
        // Only the way a name is written.
        ask(&t.at("a"), &["mv", "two", "TWO"]).unwrap();
        ask(&t.at("b"), &["reset", "-q", "--hard"]).unwrap();
        t.go("a", "b").unwrap();
        assert_eq!((t.state("b"), t.read("b/TWO").as_str()), (t.state("a"), "2\n"));
    }

    #[test]
    fn a_change_right_after_staging_is_seen() {
        let t = Trip::new("racy");
        for n in 0..5 {
            t.write("a/one", &format!("a{n}\n"));
            ask(&t.at("a"), &["add", "one"]).unwrap();
            t.write("a/one", &format!("b{n}\n"));
            let s = state(&t.at("a")).unwrap();
            assert_eq!(ask(&t.at("a"), &["show", &format!("{}:one", s.work)]).unwrap(), format!("b{n}"));
        }
    }

    #[test]
    fn what_git_does_not_see_stops_it_on_both_sides() {
        let t = Trip::new("unseen");
        t.go("a", "b").unwrap();
        for d in ["a", "b"] {
            ask(&t.at(d), &["update-index", "--assume-unchanged", "one"]).unwrap();
            assert!(t.go("a", "b").unwrap_err().contains("not to look at one"));
            ask(&t.at(d), &["update-index", "--no-assume-unchanged", "one"]).unwrap();
        }
        std::fs::create_dir(t.at("b/.git/rebase-merge")).unwrap();
        assert!(t.go("a", "b").unwrap_err().contains("a rebase"));
        std::fs::remove_dir(t.at("b/.git/rebase-merge")).unwrap();
        t.write("a/.gitattributes", "*.big filter=lfs\n");
        t.go("a", "b").unwrap();
        t.write("a/x.big", "x");
        assert!(t.go("a", "c").unwrap_err().contains("x.big goes through the filter \"lfs\""));
    }

    #[test]
    fn what_cannot_go_is_said_before_anything_happens() {
        let t = Trip::new("not");
        let no = |d: &str| pack(&t.at(d), &t.at("bundle"), None).unwrap_err();
        t.write("plain/x", "x");
        assert!(no("plain").contains("no git project"));
        t.write("a/sub/x", "x\n");
        assert!(no("a/sub").contains("begins in"));
        ask(&t.root, &["init", "-q", "a/inner"]).unwrap();
        t.write("a/inner/f", "x");
        t.commit("a/inner");
        assert!(no("a").contains("inside"), "{}", no("a"));
        std::fs::remove_dir_all(t.at("a/inner")).unwrap();
        std::fs::write(t.at("a/.git/MERGE_HEAD"), "x").unwrap();
        assert!(no("a").contains("a merge"));
        std::fs::remove_file(t.at("a/.git/MERGE_HEAD")).unwrap();
        ask(&t.root, &["init", "-q", "young"]).unwrap();
        assert!(no("young").contains("no commit"));
        // A damaged label.
        let p = pack(&t.at("a"), &t.at("bundle"), None).unwrap();
        let bad = Label { work: p.label.head.clone(), ..p.label.clone() };
        assert!(unpack(&t.at("bundle"), &bad, &t.at("b")).unwrap_err().contains("damaged"));
        assert!(unpack(&t.at("bundle"), &Label { branch: Some("-x".into()), ..p.label }, &t.at("b")).is_err());
        assert!(!t.at("b").exists());
    }

    #[test]
    fn a_folder_without_a_branch_arrives_without_one() {
        let t = Trip::new("loose");
        ask(&t.at("a"), &["checkout", "-q", "--detach"]).unwrap();
        ask(&t.at("a"), &["remote", "add", "origin", "https://me:pw@example.com/x.git"]).unwrap();
        t.write("a/two", "changed\n");
        t.go("a", "b").unwrap();
        assert_eq!(t.state("a"), t.state("b"));
        assert_eq!(ask(&t.at("b"), &["remote", "get-url", "origin"]).unwrap(), "https://example.com/x.git");
    }

    #[test]
    fn an_address_loses_who_signs_in() {
        for (from, to) in [
            ("https://token@example.com/a/b.git", Some("https://example.com/a/b.git")),
            ("https://example.com/a@b", Some("https://example.com/a@b")),
            ("ssh://git@example.com:22/a", Some("ssh://git@example.com:22/a")),
            ("ssh://git:pw@example.com/a", Some("ssh://example.com/a")),
            ("git@example.com:a/b.git", Some("git@example.com:a/b.git")),
            ("/home/me/a", None),
            ("C:\\a", None),
            ("../a", None),
        ] {
            assert_eq!(plain(from).as_deref(), to, "{from}");
        }
    }
}
