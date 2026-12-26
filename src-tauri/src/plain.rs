//! A project without git on its way to another machine.
//!
//! Git does the work here too, but its store lies with Tether's own files, one for each folder,
//! and never in the folder itself. The files as they are become one tree. A folder may only be
//! replaced when it is, to the byte, what was last sent or received there, and when the sender
//! has had those same files once. So nothing is lost that only one side has.
//!
//! Such a folder has no list of what must not leave this machine. Files that look like keys or
//! sign-ins stay here, and so does what a program makes again. They are named. A `.gitignore` in
//! the folder counts as well.
//!
//! What was replaced stays in the store, and `before` lays the last of it out again. A store keeps
//! the newest states only, see `trim`.

use std::collections::{BTreeSet, HashMap};
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::os::{self, Text};
use crate::parcel::{beside, git, lines, new_enough, run, set_out, Before};

const PARCEL: &str = "refs/tether/parcel";
/// The files this folder has had when it was sent or received, each as a commit without a past.
const KNOWN: &str = "refs/tether/known";
/// The one of them it had last.
const AT: &str = "refs/tether/at";
/// What lay in the folder before a parcel replaced it, on top of what came.
const BEFORE: &str = "refs/tether/before";
/// Without git nobody has said what belongs to the project, so a wrong folder is quickly named.
const MOST_FILES: usize = 100_000;
const MOST_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const NAMED: usize = 200;
/// With more states than this in a store, only the newest ones stay.
const MOST_KNOWN: usize = 20;
const STAY_KNOWN: usize = 10;

/// Folders that a program fills again.
const MADE: &[&str] = &[
    "node_modules", "bower_components", "target", ".venv", "venv", "__pycache__", ".tox", ".nox", ".eggs", ".mypy_cache", ".pytest_cache",
    ".ruff_cache", ".gradle", ".next", ".nuxt", ".svelte-kit", ".turbo", ".parcel-cache", ".terraform", "deriveddata",
];
/// Folders in which programs keep keys and sign-ins.
const KEY_DIRS: &[&str] = &[".ssh", ".gnupg", ".aws", ".azure", ".kube", ".docker", ".gcloud", ".password-store"];
const KEY_ENDS: &[&str] = &[".pem", ".key", ".p8", ".p12", ".pfx", ".ppk", ".jks", ".keystore", ".kdbx", ".ovpn", ".env", ".tfvars", ".tfstate"];
const KEY_STARTS: &[&str] = &[".env", "id_rsa", "id_dsa", "id_ecdsa", "id_ed25519", ".credentials"];
/// Only as data: `secrets.py` is a part of a program.
const KEY_DATA: &[&str] = &["credentials", "secret", "secrets", "client_secret", "service-account", "service_account"];
const DATA_ENDS: &[&str] = &["json", "yml", "yaml", "toml", "ini", "cfg", "conf", "xml", "txt", "csv"];
const KEYS: &[&str] = &[
    ".netrc", "_netrc", ".npmrc", ".pypirc", ".pgpass", ".htpasswd", ".git-credentials", ".dockercfg", "credentials", "auth.json", "token.json",
];
/// What the system leaves in every folder. Nobody misses it, so it is not even named.
const NOISE: &[&str] = &[".ds_store", "thumbs.db"];

/// What of this machine has to be known.
pub struct Mine<'a> {
    /// Where the stores lie.
    pub stores: &'a Path,
    pub home: &'a Path,
    /// Folders with Tether's and Claude's own files. None that holds one of them may go.
    pub closed: &'a [PathBuf],
}

/// What comes with the bundle.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Label {
    /// The files, as git's tree.
    pub tree: String,
    /// What the other side has, and what this builds on.
    pub base: Option<String>,
    mark: String,
    /// Git knows no empty folders.
    empty: Vec<String>,
}

#[derive(Debug)]
pub struct Packed {
    pub label: Label,
    /// The other side has these very files, so there is nothing to carry.
    pub same: bool,
    pub left: Vec<String>,
}

fn at(p: &Path) -> impl Fn(std::io::Error) -> String + '_ {
    move |e| format!("{}: {e}", p.display())
}

fn is_tree(id: &str) -> bool {
    id.len() == 40 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The real path, also when only a part of it is there yet.
fn settle(dir: &Path) -> Result<PathBuf, String> {
    let up = dir.ancestors().find(|a| std::fs::symlink_metadata(a).is_ok()).ok_or("Give the whole path of the folder.")?;
    let real = os::canonical(up).map_err(at(up))?;
    Ok(match dir.strip_prefix(up) {
        Ok(rest) if !rest.as_os_str().is_empty() => real.join(rest),
        _ => real,
    })
}

/// The real path of a folder that may be moved, or replaced.
fn own(mine: &Mine, dir: &Path) -> Result<PathBuf, String> {
    let dir = settle(dir)?;
    if dir.parent().is_none() {
        return Err(format!("{} is a whole disk. Choose the folder of one project.", dir.display()));
    }
    let real = |p: &Path| settle(p).unwrap_or_else(|_| p.to_path_buf());
    if real(mine.home).starts_with(&dir) {
        return Err(format!("{} is a home folder, or holds one. Choose the folder of one project.", dir.display()));
    }
    if dir.starts_with(real(mine.stores)) || mine.closed.iter().any(|c| real(c).starts_with(&dir)) {
        return Err(format!("{} holds files of Tether or Claude. Choose the folder of one project.", dir.display()));
    }
    Ok(dir)
}

/// Whether `name`, one part of a path, has to stay on its machine.
fn stays(name: &str) -> bool {
    let n = name.to_lowercase();
    let n = n.as_str();
    let data = n.rsplit_once('.').is_some_and(|(stem, end)| DATA_ENDS.contains(&end) && KEY_DATA.iter().any(|k| stem.starts_with(k)));
    data || [MADE, KEY_DIRS, KEYS, NOISE].iter().any(|l| l.contains(&n)) || KEY_ENDS.iter().any(|e| n.ends_with(e)) || KEY_STARTS.iter().any(|s| n.starts_with(s))
}

/// The part of `path` that stays, up to the name that says so.
fn stays_at(path: &str) -> Option<&str> {
    let mut from = 0;
    for part in path.split('/') {
        let end = from + part.len();
        if stays(part) {
            // With the `/`, so that it can be seen to be a folder.
            return Some(&path[..path.len().min(end + 1)]);
        }
        from = end + 1;
    }
    None
}

/// Whether a link at `name` shows something outside of `dir`.
fn leads_out(dir: &Path, name: &str) -> bool {
    let path = dir.join(name);
    let Ok(to) = std::fs::read_link(&path) else { return true };
    let mut depth = name.matches('/').count() as i64;
    for part in to.components() {
        match part {
            Component::Normal(_) => depth += 1,
            Component::ParentDir => depth -= 1,
            Component::CurDir => {}
            _ => return true,
        }
        if depth < 0 {
            return true;
        }
    }
    // Over other links it may come out somewhere else than it reads.
    os::canonical(&path).is_ok_and(|real| !real.starts_with(dir))
}

/// Windows cannot have every name.
fn not_on_windows(path: &str) -> bool {
    path.split('/').any(|part| {
        let stem = part.split('.').next().unwrap_or("").trim_end().to_lowercase();
        let device = ["con", "prn", "aux", "nul"].contains(&stem.as_str())
            || (stem.len() == 4 && (stem.starts_with("com") || stem.starts_with("lpt")) && stem.ends_with(|c: char| ('1'..='9').contains(&c)));
        device || part.ends_with(['.', ' ']) || part.contains(|c: char| c < ' ' || "\\:*?\"<>|".contains(c))
    })
}

fn is_real_dir(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())
}

fn exists(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok()
}

/// Whether each part of `name` is written just like this on the disk.
fn written_so(dir: &Path, name: &str) -> bool {
    let mut up = dir.to_path_buf();
    name.split('/').all(|part| {
        let there = std::fs::read_dir(&up).is_ok_and(|mut all| all.any(|f| f.is_ok_and(|f| f.file_name() == part)));
        up.push(part);
        there
    })
}

/// A file that is gone when this is.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// The store of one folder.
struct Store {
    git: PathBuf,
    dir: PathBuf,
}

/// What is being put into a folder. It lies in the store until that is done, so that a Tether
/// that was stopped half way can take it back later.
#[derive(Serialize, Deserialize)]
struct Under {
    /// Where the new files and the replaced ones lie, beside the folder.
    tmp: PathBuf,
    tree: String,
    away: Vec<String>,
    come: Vec<String>,
}

/// The files of a folder at a moment, and what of it does not go.
struct Seen {
    tree: String,
    left: Vec<String>,
    empty: Vec<String>,
}

impl Store {
    fn of(mine: &Mine, dir: &Path) -> Store {
        let sum = Sha256::digest(dir.text().as_bytes());
        let name: String = sum.iter().take(16).map(|b| format!("{b:02x}")).collect();
        Store { git: mine.stores.join(name), dir: dir.to_path_buf() }
    }

    fn there(&self) -> bool {
        self.git.join("HEAD").is_file()
    }

    /// Makes it when it is not there. Says whether it did.
    fn make(&self) -> Result<bool, String> {
        if self.there() {
            return Ok(false);
        }
        let _ = std::fs::remove_dir_all(&self.git);
        crate::moving::private_dir(&self.git)?;
        let made = (|| {
            run(self.git_in(&self.git).env_remove("GIT_DIR").env_remove("GIT_WORK_TREE").args(["init", "-q", "--bare", "--template=", "--object-format=sha1"]).arg(&self.git))?;
            let info = self.git.join("info");
            std::fs::create_dir_all(&info).map_err(at(&info))?;
            // A file is what its bytes are, whatever a .gitattributes in the folder wants.
            std::fs::write(info.join("attributes"), "* -text !eol -ident -filter !working-tree-encoding\n").map_err(at(&info))?;
            Ok(())
        })();
        if made.is_err() {
            let _ = std::fs::remove_dir_all(&self.git);
        }
        made.map(|()| true)
    }

    /// Git with this store and the files in `work`, and nothing of the person's own settings.
    fn git_in(&self, work: &Path) -> Command {
        let mut c = git(work);
        c.env("GIT_DIR", &self.git).env("GIT_WORK_TREE", work);
        // Older ones do not know GIT_CONFIG_GLOBAL, but all of them look in these folders.
        c.env_remove("GIT_CONFIG_GLOBAL").env("HOME", &self.git).env("XDG_CONFIG_HOME", &self.git);
        c.env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_ATTR_NOSYSTEM", "1");
        // The same files are the same commit, on every machine and at every time.
        c.env("GIT_AUTHOR_DATE", "1000000000 +0000").env("GIT_COMMITTER_DATE", "1000000000 +0000");
        c.args(["-c", "core.autocrlf=false", "-c", "core.safecrlf=false", "-c", "core.longpaths=true", "-c", "gc.autoDetach=false"]);
        c
    }

    fn ask(&self, args: &[&str]) -> Result<String, String> {
        // The folder itself may not be there yet.
        run(self.git_in(&self.git).args(args))
    }

    fn index(&self) -> Scratch {
        Scratch(self.git.join(format!("index-{}", &crate::ask::new_key()[..12])))
    }

    /// Git in `work` with an index of its own, and `names` as what it reads.
    fn feed(&self, work: &Path, index: &Scratch, args: &[&str], names: &[&str]) -> Result<String, String> {
        crate::parcel::feed(self.git_in(work).env("GIT_INDEX_FILE", &index.0).args(args), names)
    }

    fn under(&self) -> PathBuf {
        self.git.join("under.json")
    }

    /// Only one at a time puts files into the folder, or takes them back.
    fn alone(&self) -> Result<std::fs::File, String> {
        let path = self.git.join("alone");
        let file = std::fs::File::create(&path).map_err(at(&path))?;
        file.lock().map_err(at(&path))?;
        Ok(file)
    }

    /// Takes back what a Tether that was stopped has left half done. Nothing that somebody
    /// changed since then is touched.
    fn mend(&self) -> Result<(), String> {
        let note = self.under();
        if !exists(&note) {
            return Ok(());
        }
        let _alone = self.alone()?;
        let text = match std::fs::read(&note) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            text => text.map_err(at(&note))?,
        };
        let u: Under = serde_json::from_slice(&text).map_err(|e| format!("{}: {e}", note.display()))?;
        let (dir, fresh, old) = (&self.dir, u.tmp.join("new"), u.tmp.join("old"));
        // When the store says that the folder has the new files, only the clearing was left.
        if exists(&old) && self.at().as_deref() != Some(&u.tree) {
            let help = |why: String| format!("A move into {} was cut off, and it could not be taken back: {why} The files from before lie in {}.", dir.display(), old.display());
            let came: Vec<String> = u.come.iter().filter(|n| !exists(&fresh.join(n)) && exists(&dir.join(n))).cloned().collect();
            if !came.is_empty() && !self.are(&u.tree, dir, &came).map_err(help)? {
                return Err(help("files were changed since then.".into()));
            }
            let mut swap = Swap { dir, fresh: &fresh, old: &old, done: Vec::new() };
            let back = (|| {
                came.iter().rev().try_for_each(|n| swap.one(dir, &fresh, n))?;
                u.away.iter().rev().filter(|n| exists(&old.join(n))).try_for_each(|n| swap.one(&old, dir, n))
            })();
            back.map_err(help)?;
        }
        if exists(&u.tmp) {
            std::fs::remove_dir_all(&u.tmp).map_err(at(&u.tmp))?;
        }
        std::fs::remove_file(&note).map_err(at(&note))
    }

    fn at(&self) -> Option<String> {
        self.ask(&["rev-parse", "--verify", "-q", &format!("{AT}^{{tree}}")]).ok()
    }

    fn knows(&self, tree: &str) -> bool {
        is_tree(tree) && self.ask(&["rev-parse", "--verify", "-q", &format!("{KNOWN}/{tree}^{{tree}}")]).is_ok_and(|t| t == tree)
    }

    fn commit(&self, tree: &str, on: Option<&str>) -> Result<String, String> {
        let mut args = vec!["commit-tree", tree, "-m", "A folder"];
        args.extend(on.iter().flat_map(|p| ["-p", p]));
        self.ask(&args)
    }

    /// The folder has these files now.
    fn note(&self, tree: &str) -> Result<(), String> {
        let id = self.commit(tree, None)?;
        self.ask(&["update-ref", &format!("{KNOWN}/{tree}"), &id])?;
        self.ask(&["update-ref", AT, &id])?;
        // A state that is missing here counts as the oldest.
        let mut order = self.order();
        order.retain(|t| t != tree);
        order.push(tree.into());
        let _ = crate::peer::store::write_private(&self.git.join("order"), order.join("\n").as_bytes());
        Ok(())
    }

    /// The states the folder has had, the newest last.
    fn order(&self) -> Vec<String> {
        std::fs::read_to_string(self.git.join("order")).unwrap_or_default().lines().filter(|l| is_tree(l)).map(String::from).collect()
    }

    /// Lets go of old states, so that a store does not grow for ever. Of a state that is gone,
    /// this machine says that it never had it: a move is refused then, and nothing is lost.
    fn trim(&self) -> Result<(), String> {
        let all = self.ask(&["for-each-ref", "--format=%(refname)", KNOWN])?;
        let all: Vec<&str> = all.lines().filter_map(|r| r.strip_prefix(KNOWN)?.strip_prefix('/')).collect();
        if all.len() <= MOST_KNOWN {
            return Ok(());
        }
        let (order, now) = (self.order(), self.at());
        let stay = &order[order.len().saturating_sub(STAY_KNOWN)..];
        for t in all.iter().filter(|t| now.as_deref() != Some(**t) && !stay.iter().any(|s| s == *t)) {
            self.ask(&["update-ref", "-d", &format!("{KNOWN}/{t}")])?;
        }
        let _ = crate::peer::store::write_private(&self.git.join("order"), stay.join("\n").as_bytes());
        // What is young may belong to a move that is still on its way.
        self.ask(&["-c", "pack.threads=1", "-c", "pack.windowMemory=64m", "-c", "core.bigFileThreshold=16m", "gc", "-q", "--prune=1.day.ago"]).map(drop)
    }

    /// `base` was replaced by `tree`.
    fn keep(&self, base: &str, tree: &str) -> Result<(), String> {
        let id = self.commit(base, Some(&self.commit(tree, None)?))?;
        self.ask(&["update-ref", BEFORE, &id]).map(drop)
    }

    /// The names in a tree. An error when there is a git project in it.
    fn names(&self, tree: &str) -> Result<Vec<String>, String> {
        let all = lines(&self.ask(&["ls-tree", "-r", "-z", tree])?);
        if all.iter().any(|l| l.starts_with("160000 ")) {
            return Err("This parcel is damaged.".into());
        }
        Ok(all.iter().filter_map(|l| l.split_once('\t')).map(|(_, n)| n.to_string()).collect())
    }

    /// Looks at the folder. `base`: what the other side has. A file in it counts also when it
    /// is ignored by now, or it would be deleted there. `keep`: the files go into the store.
    fn look(&self, base: Option<&str>, keep: bool) -> Result<Seen, String> {
        let dir = &self.dir;
        let index = self.index();
        let old: BTreeSet<String> = match base {
            Some(b) => {
                self.feed(dir, &index, &["read-tree", b], &[])?;
                self.names(b)?.into_iter().collect()
            }
            None => BTreeSet::new(),
        };
        let without: Vec<String> = MADE.iter().chain(KEY_DIRS).map(|d| format!("--exclude={d}/")).collect();
        let list = |args: &[&str]| {
            // As git counts letters on this disk, unless it is told otherwise.
            let (exact, args) = if args == ["exact"] { (&["-c", "core.ignorecase=false"][..], &[][..]) } else { (&[][..], args) };
            let mut all = exact.to_vec();
            all.extend(["ls-files", "-z", "-o", "--exclude-standard"]);
            all.extend(without.iter().map(String::as_str));
            all.extend(args);
            self.feed(dir, &index, &all, &[]).map(|t| lines(&t))
        };
        let mut left: BTreeSet<String> = list(&["-i", "--directory"])?.into_iter().collect();
        let mut go = Vec::new();
        for name in list(&[])? {
            match stays_at(&name) {
                Some(up) => drop(left.insert(up.to_string())),
                None => go.push(name),
            }
        }

        let mut empty = Vec::new();
        let ours: BTreeSet<&str> = go.iter().chain(&old).flat_map(|n| n.match_indices('/').map(|(i, _)| &n[..i])).collect();
        walk(dir, "", &|d| left.contains(&format!("{d}/")) && !ours.contains(d), &mut empty)?;

        let mut gone = Vec::new();
        // On most disks of Mac and Windows git does not see that a name is only written in
        // another way now. On Linux that is another file.
        let mut renamed = BTreeSet::new();
        if base.is_some() && self.ask(&["config", "--type=bool", "core.ignorecase"]).as_deref() == Ok("true") {
            let low: HashMap<String, &String> = old.iter().map(|n| (n.to_lowercase(), n)).collect();
            for name in list(&["exact"])? {
                if let Some(was) = low.get(&name.to_lowercase()).filter(|was| !old.contains(&name) && !written_so(dir, was)) {
                    renamed.insert(was.to_string());
                    if !go.contains(&name) {
                        go.push(name);
                    }
                }
            }
        }
        let mut real: HashMap<String, bool> = HashMap::new();
        for name in &old {
            // Where a folder was there may be a link now, and what is behind it is something else.
            let inside = name.match_indices('/').all(|(i, _)| *real.entry(name[..i].to_string()).or_insert_with(|| is_real_dir(&dir.join(&name[..i]))));
            if inside && !renamed.contains(name) && exists(&dir.join(name)) { go.push(name.clone()) } else { gone.push(name.clone()) }
        }
        let mut size = 0;
        let mut files = Vec::new();
        for name in go {
            let path = dir.join(&name);
            let m = std::fs::symlink_metadata(&path).map_err(at(&path))?;
            let goes = if m.is_symlink() { !leads_out(dir, &name) } else { m.is_file() };
            if goes {
                size += m.len();
                files.push(name);
                continue;
            }
            if !m.is_dir() {
                left.insert(name.clone());
            }
            gone.push(name);
        }
        if files.len() > MOST_FILES || size > MOST_BYTES {
            return Err(format!("{} is too large to move: {} files, {} MB. Without git, Tether moves up to {MOST_FILES} files and {} MB. A .gitignore in it can name what stays here.", dir.display(), files.len(), size >> 20, MOST_BYTES >> 20));
        }
        fn refs(v: &[String]) -> Vec<&str> {
            v.iter().map(String::as_str).collect()
        }
        self.feed(dir, &index, &["update-index", "-z", "--force-remove", "--stdin"], &refs(&gone))?;
        let mut add = vec!["update-index", "-z", "--add", "--remove"];
        if !keep {
            add.push("--info-only");
        }
        add.push("--stdin");
        self.feed(dir, &index, &add, &refs(&files))?;
        let tree = self.feed(dir, &index, if keep { &["write-tree"] } else { &["write-tree", "--missing-ok"] }, &[])?.trim().to_string();
        let quiet = |n: &str| NOISE.contains(&n.trim_end_matches('/').rsplit('/').next().unwrap_or("").to_lowercase().as_str());
        left.retain(|n| !quiet(n));
        // Git names a folder in which nothing is left to go, and what is in it says more.
        let more: Vec<String> = left.iter().filter(|d| d.ends_with('/') && left.range::<String, _>((std::ops::Bound::Excluded(*d), std::ops::Bound::Unbounded)).next().is_some_and(|n| n.starts_with(d.as_str()))).cloned().collect();
        left.retain(|n| !more.contains(n));
        Ok(Seen { tree, left: left.into_iter().take(NAMED).collect(), empty })
    }

    /// Lays files of `tree` into the folder `to`, which is empty. None: all of them.
    fn lay(&self, tree: &str, to: &Path, only: Option<&[String]>) -> Result<(), String> {
        let index = self.index();
        self.feed(to, &index, &["read-tree", tree], &[])?;
        let all = self.names(tree)?;
        let names: Vec<&str> = only.unwrap_or(&all).iter().map(String::as_str).collect();
        self.feed(to, &index, &["checkout-index", "-q", "-z", "--stdin"], &names)?;
        // Git does not always say so when one was not written, and two names may be one file here.
        if let Some(n) = names.iter().find(|n| !exists(&to.join(n))) {
            return Err(format!("{n} could not be written on that machine."));
        }
        if count(to)? != names.len() {
            return Err("Two files of this folder would be the same file on that machine.".into());
        }
        Ok(())
    }

    /// Whether the files `names` in `from` are the ones in `tree`.
    fn are(&self, tree: &str, from: &Path, names: &[String]) -> Result<bool, String> {
        let index = self.index();
        self.feed(from, &index, &["read-tree", tree], &[])?;
        // It fails when something differs, and that is asked next.
        let _ = self.feed(from, &index, &["update-index", "-q", "--refresh"], &[]);
        let other: BTreeSet<String> = lines(&self.feed(from, &index, &["diff-files", "-z", "--name-only"], &[])?).into_iter().collect();
        Ok(!names.iter().any(|n| other.contains(n)))
    }
}

/// Looks for what cannot go, and for empty folders. `skip`: folders that stay here.
fn walk(dir: &Path, below: &str, skip: &dyn Fn(&str) -> bool, empty: &mut Vec<String>) -> Result<(), String> {
    let here = dir.join(below);
    let mut n = 0;
    let mut bare = 0;
    for f in std::fs::read_dir(&here).map_err(at(&here))? {
        let f = f.map_err(at(&here))?;
        n += 1;
        let Ok(name) = f.file_name().into_string() else {
            return Err(format!("{} has a name that Tether cannot read. Rename it first.", f.path().display()));
        };
        let is_dir = f.file_type().map_err(at(&here))?.is_dir();
        bare += usize::from(if is_dir { name == "objects" || name == "refs" } else { name == "HEAD" });
        if name.eq_ignore_ascii_case(".git") || bare == 3 {
            return Err(format!("There is a git project inside this folder, in {}. Move that one by itself, or name it in a .gitignore.", here.display()));
        }
        let path = if below.is_empty() { name.clone() } else { format!("{below}/{name}") };
        if is_dir && !stays(&name) && !skip(&path) {
            walk(dir, &path, skip, empty)?;
        }
    }
    if n == 0 && !below.is_empty() {
        empty.push(below.to_string());
    }
    Ok(())
}

fn count(dir: &Path) -> Result<usize, String> {
    let mut n = 0;
    for f in std::fs::read_dir(dir).map_err(at(dir))? {
        let f = f.map_err(at(dir))?;
        n += if f.file_type().map_err(at(dir))?.is_dir() { count(&f.path())? } else { 1 };
    }
    Ok(n)
}

/// Whether Tether moves this folder as one without git.
pub fn is_plain(mine: &Mine, dir: &Path) -> bool {
    if !dir.is_dir() || exists(&dir.join(".git")) {
        return false;
    }
    // One that came here as such may lie in a git project now.
    if settle(dir).is_ok_and(|d| Store::of(mine, &d).there()) {
        return true;
    }
    run(git(dir).args(["rev-parse", "--show-toplevel"])).is_err_and(|e| e.contains("not a git repository"))
}

/// The files of a folder that has been packed, as they are now.
pub fn state(mine: &Mine, dir: &Path, base: Option<&str>) -> Result<String, String> {
    let store = Store::of(mine, &own(mine, dir)?);
    if !store.there() {
        return Err("This folder was not packed.".into());
    }
    store.look(base, false).map(|s| s.tree)
}

/// Packs the folder `dir` into the file `to`. `known`: what the other side has.
pub fn pack(mine: &Mine, dir: &Path, to: &Path, known: Option<&str>) -> Result<Packed, String> {
    new_enough()?;
    let dir = own(mine, dir)?;
    let store = Store::of(mine, &dir);
    store.mend()?;
    let new = store.make()?;
    let packed = (|| {
        // Without its files here there is nothing to compare with, but they may still be equal.
        let base = known.filter(|k| store.knows(k));
        let seen = store.look(base, true)?;
        let same = known == Some(&seen.tree);
        if known.is_some() && base.is_none() && !same {
            return Err("The folder there holds something that did not come from here. Move from the machine where it was changed, or choose another folder.".into());
        }
        let label = Label { tree: seen.tree, base: known.map(String::from), mark: crate::ask::new_key()[..12].into(), empty: seen.empty };
        if !same {
            let on = base.map(|b| store.commit(b, None)).transpose()?;
            let id = store.commit(&label.tree, on.as_deref())?;
            let name = format!("{PARCEL}/{}", label.mark);
            store.ask(&["update-ref", &name, &id])?;
            let mut c = store.git_in(&store.git);
            c.args(["bundle", "create", "-q"]).arg(to).arg(&name).args(on.map(|o| format!("^{o}")));
            let made = run(&mut c);
            let _ = store.ask(&["update-ref", "-d", &name]);
            made?;
        }
        // Should the move break off, the other side does not know this yet, and says so.
        store.note(&label.tree)?;
        Ok(Packed { label, same, left: seen.left })
    })();
    if packed.is_err() && new {
        let _ = std::fs::remove_dir_all(&store.git);
    }
    if packed.is_ok() {
        let _ = store.trim();
    }
    packed
}

/// The files a folder holds, for `pack` on the other side. None: there is nothing yet.
/// An error when it holds something that a parcel would have to overwrite.
pub fn ready(mine: &Mine, dir: &Path) -> Result<Option<String>, String> {
    new_enough()?;
    if !dir.is_absolute() {
        return Err("Give the whole path of the folder there, or one that begins with ~/.".into());
    }
    let dir = own(mine, dir)?;
    let store = Store::of(mine, &dir);
    store.mend()?;
    match std::fs::read_dir(&dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", dir.display())),
        Ok(mut files) => {
            if files.next().is_none() {
                return Ok(None);
            }
        }
    }
    if exists(&dir.join(".git")) {
        return Err(format!("{} is a git project, and the one here is not. Choose another folder.", dir.display()));
    }
    let Some(last) = store.there().then(|| store.at()).flatten() else {
        return Err(format!("There is something else in {}. Choose another folder.", dir.display()));
    };
    if store.look(Some(&last), false)?.tree != last {
        return Err(format!("{} was changed since a session last moved there or away. Nothing was overwritten. Move the changes away, or choose another folder.", dir.display()));
    }
    Ok(Some(last))
}

/// Lays out the files that the last parcel replaced here. None: it replaced none.
pub fn before(mine: &Mine, dir: &Path) -> Result<Option<Before>, String> {
    let dir = own(mine, dir)?;
    let store = Store::of(mine, &dir);
    if !store.there() || store.ask(&["rev-parse", "--verify", "-q", BEFORE]).is_err() {
        return Ok(None);
    }
    let names = lines(&store.ask(&["diff-tree", "-r", "-z", "--no-renames", "--name-only", "--diff-filter=d", &format!("{BEFORE}^"), BEFORE])?);
    if names.is_empty() {
        return Ok(None);
    }
    set_out(&dir, names.len(), |to| store.lay(BEFORE, to, Some(&names))).map(Some)
}

/// Puts a parcel into `dir`. Returns how many files it replaced or took away.
pub fn unpack(mine: &Mine, bundle: &Path, label: &Label, dir: &Path) -> Result<usize, String> {
    let hex = |s: &str| s.bytes().all(|b| b.is_ascii_hexdigit());
    if !is_tree(&label.tree) || label.base.as_ref().is_some_and(|b| !is_tree(b)) || label.mark.len() != 12 || !hex(&label.mark) {
        return Err("This parcel is damaged.".into());
    }
    if ready(mine, dir)? != label.base {
        return Err("The folder there changed while it was being moved. Try again.".into());
    }
    let dir = own(mine, dir)?;
    let store = Store::of(mine, &dir);
    let new = store.make()?;
    // Folders on the way there, to take away again.
    let above: Vec<&Path> = dir.ancestors().skip(1).take_while(|a| !a.exists()).collect();
    let tmp = beside(&dir, "arrives")?;
    let alone = store.alone()?;
    let done = (|| {
        take(&store, bundle, label)?;
        let names = store.names(&label.tree)?;
        if let Some(n) = names.iter().find(|n| cfg!(windows) && not_on_windows(n)) {
            return Err(format!("{n}: Windows cannot have a file with this name."));
        }
        let diff = match &label.base {
            Some(base) => lines(&store.ask(&["diff-tree", "-r", "-z", "--no-renames", "--name-status", base, &label.tree])?),
            None => Vec::new(),
        };
        let of = |not: &str| diff.chunks_exact(2).filter(|c| c[0] != not).map(|c| c[1].clone()).collect::<Vec<_>>();
        let under = Under { tmp: tmp.clone(), tree: label.tree.clone(), away: of("A"), come: of("D") };
        crate::peer::store::write_private(&store.under(), &serde_json::to_vec(&under).map_err(|e| e.to_string())?)?;
        let Under { away, come, .. } = under;
        crate::moving::private_dir(&tmp)?;
        one_file_each(&names, &tmp)?;
        let (fresh, old) = (tmp.join("new"), tmp.join("old"));
        for d in [&fresh, &old] {
            std::fs::create_dir(d).map_err(at(d))?;
        }
        match &label.base {
            None => {
                store.lay(&label.tree, &fresh, None)?;
                make_empty(&fresh, &label.empty);
                let was = store.at();
                store.note(&label.tree)?;
                // Only an empty folder can be there, and this fails when it is not empty any more.
                let had = dir.exists();
                // Who may look into a new one is not known here, so only its owner may.
                if had {
                    std::fs::set_permissions(&fresh, std::fs::metadata(&dir).map_err(at(&dir))?.permissions()).map_err(at(&fresh))?;
                } else {
                    crate::moving::private_dir(&fresh)?;
                }
                let put = if had { std::fs::remove_dir(&dir) } else { Ok(()) }.and_then(|()| std::fs::rename(&fresh, &dir).inspect_err(|_| {
                    if had {
                        let _ = std::fs::create_dir(&dir);
                    }
                }));
                if put.is_err() {
                    let _ = match was {
                        Some(t) => store.note(&t),
                        None => store.ask(&["update-ref", "-d", AT]).map(drop),
                    };
                }
                put.map(|()| 0).map_err(at(&dir))
            }
            Some(base) => {
                store.lay(&label.tree, &fresh, Some(&come))?;
                let mut swap = Swap { dir: &dir, fresh: &fresh, old: &old, done: Vec::new() };
                let swapped = swap.go(&away, &come, &|| store.are(base, &old, &away)).and_then(|()| store.note(&label.tree));
                if let Err(e) = swapped {
                    return Err(match swap.back() {
                        Ok(()) => e,
                        Err(why) => format!("{e} Not everything could be put back ({why}). What is missing lies in {}.", old.display()),
                    });
                }
                make_empty(&dir, &label.empty);
                // They are in the store in any case. This only makes them easy to find.
                Ok(if !away.is_empty() && store.keep(base, &label.tree).is_ok() { away.len() } else { 0 })
            }
        }
    })();
    // What could not be put back stays, and the message says where.
    let safe = done.is_ok() || !tmp.join("old").exists() || count(&tmp.join("old")).is_ok_and(|n| n == 0);
    if safe && (!exists(&tmp) || std::fs::remove_dir_all(&tmp).is_ok()) {
        let _ = std::fs::remove_file(store.under());
    }
    // Windows deletes no file that is open.
    drop(alone);
    if done.is_err() {
        above.iter().for_each(|a| drop(std::fs::remove_dir(a)));
        if new {
            let _ = std::fs::remove_dir_all(&store.git);
        }
    } else {
        let _ = store.trim();
    }
    done
}

/// Brings in what is in the bundle, and looks that it is what the label says.
fn take(store: &Store, bundle: &Path, label: &Label) -> Result<(), String> {
    let name = format!("{PARCEL}/{}", label.mark);
    let mut c = store.git_in(&store.git);
    run(c.args(["-c", "fetch.fsckObjects=true", "fetch", "-q", "--no-tags", "--no-write-fetch-head"]).arg(bundle).arg(format!("+{name}:{name}")))?;
    let is = store.ask(&["rev-parse", &format!("{name}^{{tree}}")]).is_ok_and(|t| t == label.tree);
    // The files stay for now without it: git keeps what is young.
    let _ = store.ask(&["update-ref", "-d", &name]);
    if is { Ok(()) } else { Err("This parcel is damaged.".into()) }
}

/// Two names that are one on the disk where `tmp` is: the one file would replace the other.
fn one_file_each(names: &[String], tmp: &Path) -> Result<(), String> {
    let probe = tmp.join("case");
    std::fs::write(&probe, "").map_err(at(&probe))?;
    let one = exists(&tmp.join("CASE"));
    let _ = std::fs::remove_file(&probe);
    let mut seen = HashMap::new();
    for name in names.iter().filter(|_| one) {
        if let Some(other) = seen.insert(name.to_lowercase(), name) {
            return Err(format!("{other} and {name} would be the same file on that machine."));
        }
    }
    Ok(())
}

/// The folder in which `name` lies, below `dir`. Never through a link.
fn way(dir: &Path, name: &str) -> Result<(), String> {
    for (i, _) in name.match_indices('/') {
        let up = dir.join(&name[..i]);
        if !exists(&up) {
            std::fs::create_dir(&up).map_err(at(&up))?;
        } else if !is_real_dir(&up) {
            return Err(format!("{} is in the way in {}. Move it away first.", &name[..i], dir.display()));
        }
    }
    Ok(())
}

fn make_empty(dir: &Path, names: &[String]) {
    for n in names.iter().filter(|n| crate::moving::plain_name(n).is_ok()) {
        let _ = way(dir, &format!("{n}/"));
    }
}

/// Puts new files where old ones were. All of it lies ready on the same disk, so that only names
/// change here, and each step can be taken back.
struct Swap<'a> {
    dir: &'a Path,
    fresh: &'a Path,
    old: &'a Path,
    /// From where, to where, and what it is called.
    done: Vec<(&'a Path, &'a Path, String)>,
}

impl<'a> Swap<'a> {
    fn one(&mut self, from: &'a Path, to: &'a Path, name: &str) -> Result<(), String> {
        way(to, name)?;
        if exists(&to.join(name)) {
            return Err(format!("{name} is in the way in {}. Move it away first.", to.display()));
        }
        std::fs::rename(from.join(name), to.join(name)).map_err(|e| format!("{name}: {e}"))?;
        self.done.push((from, to, name.to_string()));
        // A folder that git filled goes with its last file.
        for (i, _) in name.rmatch_indices('/') {
            if std::fs::remove_dir(from.join(&name[..i])).is_err() {
                break;
            }
        }
        Ok(())
    }

    /// `right`: what was taken away is what should have been there.
    fn go(&mut self, away: &[String], come: &[String], right: &dyn Fn() -> Result<bool, String>) -> Result<(), String> {
        let (dir, fresh, old) = (self.dir, self.fresh, self.old);
        away.iter().try_for_each(|n| self.one(dir, old, n))?;
        if !right()? {
            return Err("The folder there changed while it was being moved. Try again.".into());
        }
        come.iter().try_for_each(|n| self.one(fresh, dir, n))
    }

    fn back(&mut self) -> Result<(), String> {
        let mut bad = Ok(());
        for (from, to, name) in std::mem::take(&mut self.done).into_iter().rev() {
            if let Err(e) = self.one(to, from, &name) {
                bad = Err(e);
            }
        }
        bad
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Trip(PathBuf);

    impl Trip {
        fn new(name: &str) -> Trip {
            let root = std::env::temp_dir().join(format!("tether-plain-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(root.join("home")).unwrap();
            let t = Trip(os::canonical(root).unwrap());
            t.write("a/one", "1\n");
            t.write("a/two", "2\n");
            t.write("a/deep/down/three", "3\n");
            t
        }
        fn at(&self, p: &str) -> PathBuf {
            self.0.join(p)
        }
        fn write(&self, p: &str, text: &str) {
            std::fs::create_dir_all(self.at(p).parent().unwrap()).unwrap();
            std::fs::write(self.at(p), text).unwrap();
        }
        fn remove(&self, p: &str) {
            std::fs::remove_file(self.at(p)).unwrap();
        }
        fn mine<R>(&self, f: impl Fn(&Mine) -> R) -> R {
            f(&Mine { stores: &self.at("config/plain"), home: &self.at("home/me"), closed: &[self.at("config"), self.at("account")] })
        }
        fn pack(&self, from: &str, known: Option<&str>) -> Result<Packed, String> {
            self.mine(|m| pack(m, &self.at(from), &self.at("bundle"), known))
        }
        fn ready(&self, to: &str) -> Result<Option<String>, String> {
            self.mine(|m| ready(m, &self.at(to)))
        }
        fn unpack(&self, label: &Label, to: &str) -> Result<usize, String> {
            // As it goes over the link.
            let label: Label = serde_json::from_str(&serde_json::to_string(label).unwrap()).unwrap();
            self.mine(|m| unpack(m, &self.at("bundle"), &label, &self.at(to)))
        }
        fn go(&self, from: &str, to: &str) -> Result<Vec<String>, String> {
            let known = self.ready(to)?;
            let p = self.pack(from, known.as_deref())?;
            assert_eq!(self.mine(|m| state(m, &self.at(from), known.as_deref())).unwrap(), p.label.tree);
            if !p.same {
                self.unpack(&p.label, to)?;
            }
            assert_eq!(self.ready(to).unwrap(), Some(p.label.tree));
            Ok(p.left)
        }
        /// Every file, folder and link, with what is in it.
        fn all(&self, d: &str) -> Vec<(String, Vec<u8>)> {
            fn into(root: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
                for f in std::fs::read_dir(dir).unwrap().flatten() {
                    let p = f.path();
                    let name = p.strip_prefix(root).unwrap().text();
                    let kind = f.file_type().unwrap();
                    if kind.is_dir() {
                        out.push((name + "/", vec![]));
                        into(root, &p, out);
                    } else if kind.is_symlink() {
                        out.push((name + "@", std::fs::read_link(&p).unwrap().text().into_bytes()));
                    } else {
                        out.push((name, std::fs::read(&p).unwrap()));
                    }
                }
            }
            let mut out = Vec::new();
            into(&self.at(d), &self.at(d), &mut out);
            out.sort();
            out
        }
        fn strays(&self) -> Vec<String> {
            std::fs::read_dir(&self.0).unwrap().flatten().map(|f| f.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with('.')).collect()
        }
    }

    impl Drop for Trip {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_folder_arrives_as_it_was_and_comes_back() {
        let t = Trip::new("there");
        t.write("a/ein name æ\u{1F600}", "x");
        std::fs::create_dir_all(t.at("a/nothing/in it")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(t.at("a/one"), PermissionsExt::from_mode(0o755)).unwrap();
            std::os::unix::fs::symlink("deep/down/three", t.at("a/link")).unwrap();
        }
        let before = t.all("a");
        assert_eq!(t.go("a", "far/off/b").unwrap(), Vec::<String>::new());
        assert_eq!((t.all("a"), t.all("far/off/b")), (before.clone(), before.clone()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &str| std::fs::metadata(t.at(p)).unwrap().permissions().mode() & 0o777;
            assert_eq!((mode("far/off/b/one") & 0o100, mode("far/off/b")), (0o100, 0o700));
            for d in std::fs::read_dir(t.at("config/plain")).unwrap().flatten() {
                assert_eq!(d.metadata().unwrap().permissions().mode() & 0o777, 0o700);
            }
        }

        // Work goes on there. A folder becomes a file, and a file a folder.
        std::fs::remove_dir_all(t.at("far/off/b/deep")).unwrap();
        t.write("far/off/b/deep", "a file now\n");
        t.remove("far/off/b/two");
        t.write("far/off/b/two/new", "a folder now\n");
        t.write("far/off/b/one", "changed\n");
        t.go("far/off/b", "a").unwrap();
        assert_eq!(t.all("a"), t.all("far/off/b"));
        // What was here can still be had.
        let store = t.mine(|m| Store::of(m, &t.at("a")));
        let known = store.ask(&["for-each-ref", "--format=%(refname)", KNOWN]).unwrap();
        assert!(known.lines().any(|r| store.ask(&["show", &format!("{r}:two")]).is_ok_and(|x| x == "2")), "{known}");
        let b = t.mine(|m| super::before(m, &t.at("a"))).unwrap().unwrap();
        assert_eq!((b.files, b.path), (3, os::slashes(&t.at("a before the move").text())));
        let read = |p: &str| std::fs::read_to_string(t.at(&format!("a before the move/{p}"))).unwrap();
        assert_eq!((read("one"), read("two"), read("deep/down/three")), ("1\n".into(), "2\n".into(), "3\n".into()));
        assert_eq!(t.all("a before the move").iter().filter(|(n, _)| !n.ends_with('/')).count(), 3, "only what was replaced");
        assert_eq!(t.all("a"), t.all("far/off/b"));
        assert_eq!(t.mine(|m| super::before(m, &t.at("far/off/b"))), Ok(None));
        // And there again, only with what is new.
        let big: String = (0..200_000u32).map(|i| char::from(b'a' + (i.wrapping_mul(2_654_435_761) >> 24) as u8 % 26)).collect();
        t.write("a/big", &big);
        t.go("a", "far/off/b").unwrap();
        t.write("a/one", "small\n");
        t.go("a", "far/off/b").unwrap();
        assert!(std::fs::metadata(t.at("bundle")).unwrap().len() < 5_000);
        assert_eq!(t.all("a"), t.all("far/off/b"));
        assert!(t.strays().is_empty() && std::fs::read_dir(t.at("far/off")).unwrap().count() == 1);
    }

    #[test]
    fn a_store_lets_go_of_the_oldest_states_only() {
        let t = Trip::new("trim");
        t.go("a", "b").unwrap();
        let first = t.ready("b").unwrap().unwrap();
        for i in 0..MOST_KNOWN + 3 {
            let (from, to) = if i % 2 == 0 { ("b", "a") } else { ("a", "b") };
            t.write(&format!("{from}/one"), &format!("round {i}\n"));
            t.go(from, to).unwrap();
        }
        assert_eq!(t.all("a"), t.all("b"));
        for d in ["a", "b"] {
            let store = t.mine(|m| Store::of(m, &t.at(d)));
            let refs = store.ask(&["for-each-ref", "--format=%(refname)", KNOWN]).unwrap().lines().count();
            assert!((STAY_KNOWN..=MOST_KNOWN).contains(&refs), "{refs}");
            assert!(refs == store.order().len() && !store.knows(&first) && store.knows(&store.at().unwrap()));
            // Nothing is left that git would call broken.
            store.ask(&["fsck", "--full", "--strict"]).unwrap();
        }
        // Who still has the first state is refused, and nothing is overwritten.
        t.write("a/one", "newest\n");
        assert!(t.pack("a", Some(&first)).unwrap_err().contains("did not come from here"));
        // The last replaced files are there as ever.
        t.go("a", "b").unwrap();
        let b = t.mine(|m| super::before(m, &t.at("b"))).unwrap().unwrap();
        assert_eq!((b.files, std::fs::read_to_string(t.at("b before the move/one")).unwrap()), (1, format!("round {}\n", MOST_KNOWN + 2)));
    }

    #[test]
    fn keys_and_what_can_be_made_again_stay_and_are_named() {
        let t = Trip::new("keys");
        for f in [".env", ".env.local", "deep/server.PEM", "deep/x.key", "id_rsa", "secrets.yaml", ".aws/config", "node_modules/p/i.js", "sub/target/out", ".venv/x", "sub/__pycache__/y"] {
            t.write(&format!("a/{f}"), "stays\n");
        }
        for f in ["secrets.py", "keys.txt", "environment", "targets/x"] {
            t.write(&format!("a/{f}"), "goes\n");
        }
        // The folder's own list counts too, but it does not let a key out.
        t.write("a/.gitignore", "*.log\nprivate/\n!.env\n!node_modules/\n");
        t.write("a/x.log", "stays\n");
        t.write("a/private/x", "stays\n");
        t.write("a/.DS_Store", "noise");
        let left = t.go("a", "b").unwrap();
        assert_eq!(left, [".aws/", ".env", ".env.local", ".venv/", "deep/server.PEM", "deep/x.key", "id_rsa", "node_modules/", "private/", "secrets.yaml", "sub/__pycache__/", "sub/target/", "x.log"]);
        let there = t.all("b");
        assert!(there.iter().all(|(_, text)| text != b"stays\n" && text != b"noise"), "{there:?}");
        assert_eq!(there.iter().filter(|(_, text)| text == b"goes\n").count(), 4);
        // Nor do they lie in the store.
        let store = t.mine(|m| Store::of(m, &t.at("a")));
        let id = store.feed(&t.at("a"), &store.index(), &["hash-object", ".env"], &[]).unwrap();
        assert!(store.ask(&["cat-file", "-e", id.trim()]).is_err());

        // There are other ones there. They are no change, and nothing touches them.
        t.write("b/.env", "theirs\n");
        t.write("b/node_modules/q", "theirs\n");
        t.write("a/one", "more\n");
        t.go("a", "b").unwrap();
        assert_eq!((std::fs::read(t.at("b/.env")).unwrap(), std::fs::read(t.at("b/one")).unwrap()), (b"theirs\n".to_vec(), b"more\n".to_vec()));
        // Ignored after it went: it is not deleted there for that.
        t.write("a/.gitignore", "two\n*.log\nprivate/\n");
        t.go("a", "b").unwrap();
        assert!(t.at("b/two").exists());
        // But to a new place it does not go.
        assert!(t.go("a", "c").unwrap().contains(&"two".to_string()));
        assert!(!t.at("c/two").exists());
    }

    #[test]
    fn what_was_ignored_after_a_move_broke_off_stays() {
        let t = Trip::new("late");
        t.write("a/notes", "private\n");
        t.pack("a", None).unwrap();
        t.write("a/.gitignore", "notes\n");
        assert_eq!(t.go("a", "b").unwrap(), ["notes"]);
        assert!(!t.at("b/notes").exists());
    }

    #[test]
    fn nothing_is_overwritten() {
        let t = Trip::new("over");
        t.write("full/file", "mine\n");
        assert!(t.go("a", "full").unwrap_err().contains("something else"));
        t.write("full/.git/HEAD", "x");
        assert!(t.go("a", "full").unwrap_err().contains("is a git project"));
        t.go("a", "b").unwrap();
        // Changed, added, or deleted there.
        let there = t.all("b");
        let no = |what: &str| {
            let now = t.all("b");
            t.write("a/one", what);
            assert!(t.go("a", "b").unwrap_err().contains("was changed"), "{what}");
            assert_eq!(t.all("b"), now);
        };
        t.write("b/one", "b\n");
        no("changed");
        t.write("b/one", "1\n");
        t.write("b/new", "x");
        no("added");
        t.remove("b/new");
        t.remove("b/two");
        no("deleted");
        t.write("b/two", "2\n");
        assert_eq!(t.all("b"), there);
        t.go("a", "b").unwrap();

        // It went on from there to a third one, and this side does not know what is there now.
        t.write("b/one", "from b\n");
        t.go("b", "c").unwrap();
        assert!(t.go("a", "b").unwrap_err().contains("did not come from here"));
        assert_eq!(std::fs::read(t.at("b/one")).unwrap(), b"from b\n");
        t.go("c", "b").unwrap();
        // The way back over the first one.
        t.go("b", "a").unwrap();
        assert_eq!(t.all("a"), t.all("c"));

        // Something that stays there lies where something new has to go.
        t.write("a/.gitignore", "local\n");
        t.go("a", "b").unwrap();
        t.write("b/local", "mine\n");
        t.write("a/.gitignore", "");
        t.write("a/local/deep/x", "theirs\n");
        t.write("a/one", "newer\n");
        t.remove("a/deep/down/three");
        let there = t.all("b");
        assert!(t.go("a", "b").unwrap_err().contains("local is in the way"));
        assert_eq!((t.all("b"), t.strays().len()), (there, 0));
        t.remove("b/local");
        t.go("a", "b").unwrap();
        assert_eq!(std::fs::read(t.at("b/local/deep/x")).unwrap(), b"theirs\n");
    }

    #[test]
    fn a_change_in_the_last_moment_is_put_back() {
        let t = Trip::new("moment");
        t.go("a", "b").unwrap();
        t.write("a/one", "new\n");
        t.write("a/four", "new\n");
        let p = t.pack("a", t.ready("b").unwrap().as_deref()).unwrap();
        t.write("b/two", "just now\n");
        let there = t.all("b");
        assert!(t.unpack(&p.label, "b").is_err());
        assert_eq!(t.all("b"), there);

        // Between the look and the exchange.
        t.write("b/two", "2\n");
        for (d, f) in [("fresh", "one"), ("fresh", "four")] {
            t.write(&format!("{d}/{f}"), "new\n");
        }
        std::fs::create_dir(t.at("old")).unwrap();
        t.write("b/one", "just now\n");
        let there = t.all("b");
        let (dir, fresh, old) = (t.at("b"), t.at("fresh"), t.at("old"));
        let store = t.mine(|m| Store::of(m, &dir));
        let base = store.at().unwrap();
        let (away, come) = (vec!["one".to_string()], vec!["four".to_string(), "one".to_string()]);
        let mut swap = Swap { dir: &dir, fresh: &fresh, old: &old, done: Vec::new() };
        assert!(swap.go(&away, &come, &|| store.are(&base, &old, &away)).unwrap_err().contains("changed while"));
        swap.back().unwrap();
        assert_eq!(t.all("b"), there);
        // It fails half way.
        t.write("b/one", "1\n");
        t.remove("fresh/one");
        let there = t.all("b");
        let mut swap = Swap { dir: &dir, fresh: &fresh, old: &old, done: Vec::new() };
        assert!(swap.go(&away, &come, &|| store.are(&base, &old, &away)).is_err());
        swap.back().unwrap();
        assert_eq!((t.all("b"), t.all("old").len()), (there, 0));
    }

    /// As when the machine loses its power: nothing is taken back until the next move.
    #[test]
    fn a_move_that_was_cut_off_is_taken_back_by_the_next_one() {
        let t = Trip::new("cut");
        t.go("a", "b").unwrap();
        let (before, last) = (t.all("b"), t.ready("b").unwrap().unwrap());
        t.write("a/one", "new\n");
        t.write("a/more/four", "new\n");
        std::fs::remove_dir_all(t.at("a/deep")).unwrap();
        let p = t.pack("a", Some(&last)).unwrap();
        let (dir, tmp) = (t.at("b"), t.at(".b.arrives-x"));
        let (fresh, old) = (tmp.join("new"), tmp.join("old"));
        let store = t.mine(|m| Store::of(m, &dir));
        let names = |l: &[&str]| l.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let (away, come) = (names(&["deep/down/three", "one"]), names(&["more/four", "one"]));
        // `n`: so many names were changed.
        let cut = |n: usize| {
            take(&store, &t.at("bundle"), &p.label).unwrap();
            for d in [&fresh, &old] {
                std::fs::create_dir_all(d).unwrap();
            }
            store.lay(&p.label.tree, &fresh, Some(&come)).unwrap();
            let under = Under { tmp: tmp.clone(), tree: p.label.tree.clone(), away: away.clone(), come: come.clone() };
            std::fs::write(store.under(), serde_json::to_vec(&under).unwrap()).unwrap();
            let mut swap = Swap { dir: &dir, fresh: &fresh, old: &old, done: Vec::new() };
            away.iter().map(|f| (&dir, &old, f)).chain(come.iter().map(|f| (&fresh, &dir, f))).take(n).for_each(|(from, to, f)| swap.one(from, to, f).unwrap());
        };
        for n in 0..=4 {
            cut(n);
            assert_eq!(t.ready("b").unwrap().as_ref(), Some(&last), "{n}");
            assert_eq!((t.all("b"), t.strays().len(), exists(&store.under())), (before.clone(), 0, false), "{n}");
        }
        // Somebody went on with a file that had come. It stays, and so does what was there.
        cut(4);
        t.write("b/one", "went on\n");
        for e in [t.ready("b").unwrap_err(), t.pack("b", None).unwrap_err()] {
            assert!(e.contains("was cut off") && e.contains("changed since"), "{e}");
        }
        assert_eq!((std::fs::read(dir.join("one")).unwrap(), std::fs::read(old.join("one")).unwrap()), (b"went on\n".to_vec(), b"1\n".to_vec()));
        // Back as it came, it can be taken back.
        t.write("b/one", "new\n");
        t.ready("b").unwrap();
        assert_eq!(t.all("b"), before);
        // Only the clearing was left.
        cut(4);
        store.note(&p.label.tree).unwrap();
        assert_eq!(t.ready("b").unwrap(), Some(p.label.tree.clone()));
        assert_eq!((t.all("b"), t.strays().len()), (t.all("a"), 0));
    }

    #[test]
    fn what_cannot_go_is_said_before_anything_happens() {
        let t = Trip::new("not");
        t.write("home/me/x", "x");
        t.write("account/x", "x");
        let no = |d: &str, why: &str| {
            for e in [t.pack(d, None).unwrap_err(), t.ready(d).unwrap_err()] {
                assert!(e.contains(why), "{d}: {e}");
            }
        };
        no("home/me", "home folder");
        no("home", "home folder");
        no("/", if cfg!(windows) { "" } else { "whole disk" });
        no("account", "Tether or Claude");
        no("config/plain", "Tether or Claude");
        assert!(!t.at("config/plain").exists(), "nothing is made for a folder that does not go");

        for inner in ["a/x/inner/.git/HEAD", "a/x/inner/.git"] {
            t.write(inner, "ref: refs/heads/main\n");
            let e = t.pack("a", None).unwrap_err();
            assert!(e.contains("a git project inside") && e.contains("inner"), "{e}");
            std::fs::remove_dir_all(t.at("a/x")).unwrap();
        }
        // One without files of its own beside it, as on a server.
        t.write("a/store.git/HEAD", "ref: refs/heads/main\n");
        for d in ["objects", "refs"] {
            std::fs::create_dir(t.at("a/store.git").join(d)).unwrap();
        }
        assert!(t.pack("a", None).unwrap_err().contains("a git project inside"));
        t.write("a/.gitignore", "store.git/\n");
        assert_eq!(t.pack("a", None).unwrap().left, ["store.git/"]);

        // It takes no room on the disk.
        std::fs::File::create(t.at("a/huge")).unwrap().set_len(MOST_BYTES + 1).unwrap();
        assert!(t.pack("a", None).unwrap_err().contains("too large"));
        t.remove("a/huge");

        let p = t.pack("a", None).unwrap();
        for bad in [Label { tree: "0".repeat(40), ..p.label.clone() }, Label { tree: "-x".into(), ..p.label.clone() }, Label { mark: "../../../../x".into(), ..p.label.clone() }] {
            assert!(t.unpack(&bad, "new/b").unwrap_err().contains("damaged"));
        }
        assert!(!t.at("new").exists());
    }

    #[test]
    fn a_folder_in_a_git_project_is_no_plain_one() {
        let t = Trip::new("kind");
        let kind = |d: &str| t.mine(|m| is_plain(m, &t.at(d)));
        run(git(&t.0).args(["init", "-q", "g"])).unwrap();
        t.write("g/sub/x", "x");
        assert_eq!((kind("a"), kind("g"), kind("g/sub"), kind("none"), kind("a/one")), (true, false, false, false, false));
        // One that came here as a plain one can go back all the same.
        t.go("a", "g/came").unwrap();
        assert!(kind("g/came"));
        t.write("g/came/one", "x\n");
        t.go("g/came", "a").unwrap();
        run(git(&t.at("a")).args(["init", "-q"])).unwrap();
        assert!(!kind("a"));
    }

    /// What the folder and the person tell git about line ends and filters changes no byte.
    #[test]
    fn a_file_is_what_its_bytes_are() {
        let t = Trip::new("bytes");
        t.write("a/.gitattributes", "* text=auto eol=crlf\n*.id ident\n*.lfs filter=lfs\n*.u16 working-tree-encoding=UTF-16\nsub/** text\n");
        t.write("a/sub/.gitattributes", "* text eol=lf ident\n");
        for f in ["lf", "x.id", "x.lfs", "x.u16", "sub/x"] {
            t.write(&format!("a/{f}"), "$Id$\none\r\ntwo\nthree\r\n");
        }
        let store = t.mine(|m| Store::of(m, &t.at("a")));
        store.make().unwrap();
        for (k, v) in [("HOME", "me"), ("XDG_CONFIG_HOME", "me/x")] {
            assert!(store.git_in(&t.at("a")).get_envs().any(|(n, to)| n == k && to != Some(t.at(v).as_os_str())), "{k}");
        }
        assert_eq!(run(store.git_in(&t.at("a")).args(["config", "--list", "--show-scope"])).unwrap().lines().filter(|l| l.starts_with("global") || l.starts_with("system")).count(), 0);
        let before = t.all("a");
        t.go("a", "b").unwrap();
        assert_eq!(t.all("b"), before);
        t.write("b/lf", "x\r\n");
        t.go("b", "a").unwrap();
        assert_eq!(t.all("b"), t.all("a"));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_that_leads_out_stays() {
        use std::os::unix::fs::symlink;
        let t = Trip::new("links");
        t.write("outside/secret", "not yours\n");
        t.write("a/x/y/z", "z");
        for (to, name) in [
            (t.at("outside").to_str().unwrap(), "whole"),
            ("../outside/secret", "out"),
            ("../../a/one", "deep/round"),
            ("x/y", "in"),
            ("../../one", "deep/down/in too"),
            ("none", "to nothing"),
            // It reads as if it were inside.
            ("../..", "x/y/up"),
            ("x/y/up/../outside", "sly"),
        ] {
            symlink(to, t.at("a").join(name)).unwrap();
        }
        assert_eq!(t.go("a", "b").unwrap(), ["deep/round", "out", "sly", "whole"]);
        let links: Vec<String> = t.all("b").into_iter().map(|(n, _)| n).filter(|n| n.ends_with('@')).collect();
        assert_eq!(links, ["deep/down/in too@", "in@", "to nothing@", "x/y/up@"]);

        // There a link stands where a folder has to come. What it shows is not written into.
        symlink(t.at("outside"), t.at("b/new")).unwrap();
        t.write("a/new/secret", "theirs\n");
        assert!(t.go("a", "b").unwrap_err().contains("new is in the way"));
        assert_eq!(std::fs::read(t.at("outside/secret")).unwrap(), b"not yours\n");
        std::fs::remove_file(t.at("b/new")).unwrap();
        // A folder that went becomes a link to somewhere else.
        t.go("a", "b").unwrap();
        std::fs::remove_dir_all(t.at("a/new")).unwrap();
        symlink(t.at("outside"), t.at("a/new")).unwrap();
        assert!(t.go("a", "b").unwrap().contains(&"new".to_string()));
        assert!(!exists(&t.at("b/new")));
    }

    #[test]
    fn a_name_that_another_system_cannot_have() {
        for bad in ["a:b", "x/aux", "NUL.txt", "com1", "x./y", "x ", "a\\b", "what?", "a\nb"] {
            assert!(not_on_windows(bad), "{bad:?}");
        }
        for good in ["a/b.txt", ".env", "auxiliary", "com", "com10", "næ me/x"] {
            assert!(!not_on_windows(good), "{good:?}");
        }
        // Two names that differ only in how large the letters are, made without such a disk.
        let t = Trip::new("case");
        let store = t.mine(|m| Store::of(m, &t.at("a")));
        store.make().unwrap();
        let index = store.index();
        let id = store.feed(&t.at("a"), &index, &["hash-object", "-w", "one"], &[]).unwrap();
        for n in ["One", "one"] {
            store.feed(&t.at("a"), &index, &["update-index", "--add", "--cacheinfo", &format!("100644,{},{n}", id.trim())], &[]).unwrap();
        }
        let tree = store.feed(&t.at("a"), &index, &["write-tree"], &[]).unwrap().trim().to_string();
        std::fs::create_dir(t.at("probe")).unwrap();
        let one = one_file_each(&store.names(&tree).unwrap(), &t.at("probe"));
        t.write("probe/x", "");
        assert_eq!(one.is_err(), t.at("probe/X").exists());
        std::fs::create_dir(t.at("laid")).unwrap();
        assert_eq!(store.lay(&tree, &t.at("laid"), None).is_err(), t.at("probe/X").exists());
        // Only the way a name is written changes.
        t.go("a", "b").unwrap();
        std::fs::rename(t.at("a/one"), t.at("a/ONE")).unwrap();
        t.go("a", "b").unwrap();
        assert_eq!(t.all("a"), t.all("b"));
    }
}
