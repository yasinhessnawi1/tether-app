//! A project on its way to another machine: its branch, and what is not committed yet.
//!
//! Git does the work. What is staged and what lies in the folder become two commits that no
//! branch shows, and all of it goes into one bundle. On the other side nothing is overwritten:
//! a new folder appears whole or not at all, and a folder that is there already is only
//! brought forward when it holds nothing the sender does not know.
//!
//! Files that git ignores are never packed, only named: keys are often among them.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

const REFS: &str = "refs/tether/parcel";
/// So many ignored names are enough to see what stays behind.
const NAMED: usize = 200;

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
}

#[derive(Debug)]
pub struct Packed {
    pub label: Label,
    /// Ignored by git, so it stays here.
    pub left: Vec<String>,
}

fn git(dir: &Path) -> Command {
    let mut c = Command::new("git");
    crate::os::quiet(&mut c);
    for (k, _) in std::env::vars_os() {
        if k.to_string_lossy().starts_with("GIT_") {
            c.env_remove(k);
        }
    }
    // No program of the project's runs while it is packed or unpacked.
    c.args(["-c", "core.hooksPath=/dev/null", "-c", "core.fsmonitor=false", "-c", "core.quotePath=false", "-C"]).arg(dir);
    c.env("LC_ALL", "C").env("GIT_TERMINAL_PROMPT", "0").stdin(Stdio::null());
    for who in ["AUTHOR", "COMMITTER"] {
        c.env(format!("GIT_{who}_NAME"), "Tether").env(format!("GIT_{who}_EMAIL"), "tether@localhost");
    }
    c
}

fn run(c: &mut Command) -> Result<String, String> {
    let out = c.output().map_err(|e| format!("git: {e}"))?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr);
        return Err(format!("git: {}", why.trim().lines().last().unwrap_or("it failed")));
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
fn beside(near: &Path, what: &str) -> Result<PathBuf, String> {
    let name = near.file_name().ok_or("this is no folder of a project")?.to_string_lossy();
    let id = crate::ask::new_key();
    Ok(near.with_file_name(format!(".{name}.{what}-{}", &id[..12])))
}

/// Packs the project in `dir` into the file `to`. `known`: commits the other side has already.
pub fn pack(dir: &Path, to: &Path, known: &[String]) -> Result<Packed, String> {
    let top = ask(dir, &["rev-parse", "--show-toplevel"]).map_err(|_| "This folder is no git project.".to_string())?;
    if std::fs::canonicalize(&top).ok() != std::fs::canonicalize(dir).ok() {
        return Err(format!("The project begins in {top}. Move it from there."));
    }
    let head = ask(dir, &["rev-parse", "--verify", "-q", "HEAD^{commit}"]).map_err(|_| "This project has no commit yet.".to_string())?;
    let git_dir = PathBuf::from(ask(dir, &["rev-parse", "--absolute-git-dir"])?);
    for (sign, what) in [("MERGE_HEAD", "a merge"), ("rebase-merge", "a rebase"), ("rebase-apply", "a rebase"), ("CHERRY_PICK_HEAD", "a cherry-pick"), ("REVERT_HEAD", "a revert")] {
        if git_dir.join(sign).exists() {
            return Err(format!("There is {what} under way in this project. Finish it first."));
        }
    }
    if ask(dir, &["ls-files", "-s"])?.lines().any(|l| l.starts_with("160000 ")) {
        return Err("This project has other projects inside it (submodules). Tether cannot move those yet.".into());
    }
    if ask(dir, &["rev-parse", "--is-shallow-repository"])? == "true" {
        return Err("Only a part of this project's history is here. Run \"git fetch --unshallow\" first.".into());
    }

    let index = ask(dir, &["write-tree"])?;
    // In an index of its own: what the person has staged stays as it is.
    let mine = git_dir.join(format!("tether-index-{}", &crate::ask::new_key()[..12]));
    let work = (|| {
        if git_dir.join("index").exists() {
            std::fs::copy(git_dir.join("index"), &mine).map_err(|e| e.to_string())?;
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
    let commit = |tree: &str| ask(dir, &["commit-tree", tree, "-p", &head, "-m", "Not committed yet"]);
    let label = Label {
        branch: ask(dir, &["symbolic-ref", "-q", "--short", "HEAD"]).ok(),
        index: commit(&index)?,
        work: commit(&work)?,
        origin: ask(dir, &["remote", "get-url", "origin"]).ok().and_then(|u| plain(&u)),
        head,
    };

    let refs = [("head", &label.head), ("index", &label.index), ("work", &label.work)].map(|(n, id)| (format!("{REFS}/{n}"), id));
    let made = (|| {
        for (name, id) in &refs {
            ask(dir, &["update-ref", name, id])?;
        }
        let mut c = git(dir);
        c.args(["bundle", "create", "-q"]).arg(to).args(refs.iter().map(|(n, _)| n));
        for id in known.iter().filter(|id| ask(dir, &["merge-base", "--is-ancestor", id, &label.head]).is_ok()) {
            c.arg(format!("^{id}"));
        }
        run(&mut c)
    })();
    for (name, _) in &refs {
        let _ = ask(dir, &["update-ref", "-d", name]);
    }
    made?;
    let left = ask(dir, &["ls-files", "-o", "-i", "--exclude-standard", "--directory", "-z"])?;
    Ok(Packed { label, left: left.split('\0').filter(|n| !n.is_empty()).take(NAMED).map(String::from).collect() })
}

/// The commit a folder stands on, for `pack` on the other side. None: there is nothing yet.
/// An error when it holds something that a parcel would have to overwrite.
pub fn ready(dir: &Path) -> Result<Option<String>, String> {
    match std::fs::read_dir(dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", dir.display())),
        Ok(mut files) => {
            if files.next().is_none() {
                return Ok(None);
            }
        }
    }
    let top = ask(dir, &["rev-parse", "--show-toplevel"]).ok().and_then(|t| std::fs::canonicalize(t).ok());
    if top.is_none() || top != std::fs::canonicalize(dir).ok() {
        return Err(format!("There is something else in {}. Choose another folder.", dir.display()));
    }
    if !ask(dir, &["status", "--porcelain", "-uall"])?.is_empty() {
        return Err(format!("{} has changes that are not committed. Commit them or move them away first.", dir.display()));
    }
    ask(dir, &["rev-parse", "--verify", "-q", "HEAD^{commit}"]).map(Some).map_err(|_| format!("{} is a project without a commit. Choose another folder.", dir.display()))
}

/// Puts a parcel into `dir`.
pub fn unpack(bundle: &Path, label: &Label, dir: &Path) -> Result<(), String> {
    let ids = [&label.head, &label.index, &label.work];
    if ids.iter().any(|i| i.len() < 40 || !i.bytes().all(|b| b.is_ascii_hexdigit())) {
        return Err("This parcel is damaged.".into());
    }
    if let Some(b) = &label.branch {
        ask(Path::new("."), &["check-ref-format", "--branch", b]).map_err(|_| "This parcel names a branch that cannot be.".to_string())?;
    }
    match ready(dir)? {
        None => {
            let new = beside(dir, "arrives")?;
            std::fs::create_dir_all(&new).map_err(|e| format!("{}: {e}", new.display()))?;
            let made = (|| {
                ask(&new, &["init", "-q"])?;
                fetch(&new, bundle, label)?;
                if let Some(url) = &label.origin {
                    ask(&new, &["remote", "add", "origin", url])?;
                }
                stand(&new, label)?;
                place(&new, label)?;
                // Only an empty folder can be there, and this fails when it is not empty any more.
                if dir.exists() {
                    std::fs::remove_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
                }
                std::fs::rename(&new, dir).map_err(|e| format!("{}: {e}", dir.display()))
            })();
            if made.is_err() {
                let _ = std::fs::remove_dir_all(&new);
            }
            made
        }
        Some(old) => {
            let was = ask(dir, &["symbolic-ref", "-q", "HEAD"]).ok();
            fetch(dir, bundle, label)?;
            let result = (|| {
                let forward = |from: &str| ask(dir, &["merge-base", "--is-ancestor", from, &label.head]).is_ok();
                let ahead = || format!("{} has commits that did not come from here. Bring the two together with git first.", dir.display());
                if !forward(&old) {
                    return Err(ahead());
                }
                // The branch may be there without being checked out, and stand somewhere else.
                if let Some(b) = &label.branch {
                    if ask(dir, &["rev-parse", "--verify", "-q", &format!("refs/heads/{b}")]).is_ok_and(|at| !forward(&at)) {
                        return Err(ahead());
                    }
                    // Another folder of the same project may have it checked out.
                    let here = was.as_deref() == Some(&format!("refs/heads/{b}"));
                    if !here && ask(dir, &["worktree", "list", "--porcelain"])?.lines().any(|l| l == format!("branch refs/heads/{b}")) {
                        return Err(format!("The branch {b} is open in another folder of this project there."));
                    }
                }
                in_the_way(dir, &old, &label.work)?;
                // First the files.
                ask(dir, &["read-tree", "-m", "-u", &old, &label.work])?;
                stand(dir, label).and_then(|()| ask(dir, &["read-tree", &label.index]).map(drop)).inspect_err(|_| {
                    // It was clean, so this is what it was.
                    let _ = match &was {
                        Some(b) => ask(dir, &["symbolic-ref", "HEAD", b]),
                        None => ask(dir, &["update-ref", "--no-deref", "HEAD", &old]),
                    };
                    let _ = ask(dir, &["read-tree", "--reset", "-u", &old]);
                })
            })();
            drop_refs(dir);
            result
        }
    }
}

/// Git writes over a file that it ignores, and the folder counts as clean with one in it.
fn in_the_way(dir: &Path, old: &str, new: &str) -> Result<(), String> {
    let names = |args: &[&str]| ask(dir, args).map(|t| t.split('\0').filter(|n| !n.is_empty()).map(String::from).collect::<Vec<_>>());
    let had: std::collections::BTreeSet<String> = names(&["ls-tree", "-r", "-z", "--name-only", old])?.into_iter().collect();
    for name in names(&["diff-tree", "-r", "-z", "--no-renames", "--name-only", "--diff-filter=A", old, new])? {
        let folders = Path::new(&name).ancestors().skip(1).filter(|p| !p.as_os_str().is_empty()).filter(|p| std::fs::symlink_metadata(dir.join(p)).is_ok_and(|m| !m.is_dir()) && !had.contains(&*p.to_string_lossy()));
        // A folder may stand there whose files all go away with this.
        let there = std::fs::symlink_metadata(dir.join(&name)).is_ok_and(|m| !m.is_dir() || !had.iter().any(|h| h.starts_with(&format!("{name}/"))));
        if there || folders.count() > 0 {
            return Err(format!("{name} is in the way in {}. Git ignores it there. Move it away first.", dir.display()));
        }
    }
    Ok(())
}

fn drop_refs(dir: &Path) {
    for n in ["head", "index", "work"] {
        let _ = ask(dir, &["update-ref", "-d", &format!("{REFS}/{n}")]);
    }
}

/// Brings in what is in the bundle, and looks that it is what the label says.
fn fetch(dir: &Path, bundle: &Path, label: &Label) -> Result<(), String> {
    run(git(dir).args(["-c", "fetch.fsckObjects=true", "fetch", "-q", "--no-tags", "--no-write-fetch-head"]).arg(bundle).arg(format!("+{REFS}/*:{REFS}/*")))?;
    for (n, id) in [("head", &label.head), ("index", &label.index), ("work", &label.work)] {
        if ask(dir, &["rev-parse", &format!("{REFS}/{n}")]).as_ref() != Ok(id) {
            drop_refs(dir);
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

/// The files as they lay in the folder, and staged what was staged.
fn place(dir: &Path, label: &Label) -> Result<(), String> {
    ask(dir, &["read-tree", "--reset", "-u", &label.work])?;
    ask(dir, &["read-tree", &label.index])?;
    drop_refs(dir);
    Ok(())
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
            let stray = std::fs::read_dir(self.at(d).join(".git")).unwrap().flatten().map(|f| f.file_name().to_string_lossy().into_owned()).filter(|n| n.contains("tether")).collect();
            assert_eq!(g(&["for-each-ref", "refs/tether"]), "");
            (g(&["status", "--porcelain=v1", "-b", "-uall"]), g(&["rev-parse", "HEAD"]), stray)
        }
        fn go(&self, from: &str, to: &str) -> Result<Vec<String>, String> {
            let known = ready(&self.at(to))?;
            let b = self.at("bundle");
            let p = pack(&self.at(from), &b, known.as_slice())?;
            let label: Label = serde_json::from_str(&serde_json::to_string(&p.label).unwrap()).unwrap();
            unpack(&b, &label, &self.at(to)).map(|()| p.left)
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
        assert!(t.go("b", "a").unwrap_err().contains("not committed"));
        assert_eq!(t.state("a"), before);
        ask(&t.at("a"), &["reset", "-q", "--hard"]).unwrap();
        std::fs::remove_file(t.at("a/new file æ")).unwrap();
        t.go("b", "a").unwrap();
        assert_eq!(t.state("a"), t.state("b"));
        assert_eq!((t.read("a/two").as_str(), t.read("a/secret").as_str()), ("from b\n", "key\n"));
        assert_eq!(std::fs::read_dir(&t.root).unwrap().count(), 3, "nothing half done is left");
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
        assert!(t.go("a", "b").unwrap_err().contains("did not come from here"));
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
    fn what_cannot_go_is_said_before_anything_happens() {
        let t = Trip::new("not");
        let no = |d: &str| pack(&t.at(d), &t.at("bundle"), &[]).unwrap_err();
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
        let p = pack(&t.at("a"), &t.at("bundle"), &[]).unwrap();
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
