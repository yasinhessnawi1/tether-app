//! What is not committed in the project of a session, for its page. Git says it, and nothing is written: no
//! index, no lock, and none of the project's own programs for showing a change is run.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::Path;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{json, Value};

use crate::parcel;

/// So many files are named; the others are counted.
const FILES: usize = 500;
/// A file that is larger, or has more changed lines, is named and not shown.
const LARGE: u64 = 2 * 1024 * 1024;
const LINES: u64 = 3000;
/// The most text of all files together, and of one line.
const ALL: usize = 2 * 1024 * 1024;
const LINE: usize = 2000;
/// So much of names goes into one call: Windows takes no more than 32 KB.
const NAMES: usize = 8000;
const WITHIN: Duration = Duration::from_secs(40);

const BINARY: &str = "It is no text.";
const TOO_LONG: &str = "It is too long to show here.";
const FULL: &str = "There is too much to show all of it here.";
const UNREAD: &str = "It could not be read.";
const NO_LINES: &str = "No line of it is another one.";

/// Lines that stand together, each with its sign before it.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
struct Part {
    /// Its first line before the change, and after it.
    old: u64,
    new: u64,
    lines: Vec<String>,
}

#[derive(Debug, PartialEq, Serialize)]
struct Changed {
    /// From the top of the project.
    path: String,
    how: &'static str,
    plus: u64,
    minus: u64,
    parts: Vec<Part>,
    /// Why there are no lines.
    #[serde(skip_serializing_if = "Option::is_none")]
    why: Option<&'static str>,
}

struct Git<'a> {
    dir: &'a Path,
    until: Instant,
}

impl Git<'_> {
    /// Ok(Err): git said no, and why.
    fn said(&self, args: &[&str]) -> Result<Result<String, String>, String> {
        let mut c = parcel::git(self.dir);
        c.env("GIT_OPTIONAL_LOCKS", "0").env("GIT_LITERAL_PATHSPECS", "1").args(args);
        let left = self.until.saturating_duration_since(Instant::now());
        let (ok, out, err) = crate::ssh::run_with_timeout(c, None, left).map_err(|e| format!("git: {e}"))?;
        Ok(if ok { Ok(String::from_utf8_lossy(&out).into_owned()) } else { Err(parcel::why(&err)) })
    }

    fn ask(&self, args: &[&str]) -> Result<String, String> {
        self.said(args)?
    }

    fn diff(&self, how: &[&str], base: &str, names: &[&str]) -> Result<String, String> {
        // Each file for itself, and no look into the projects inside this one.
        let mut args = vec!["diff", "--no-ext-diff", "--no-textconv", "--no-color", "--no-renames", "--ignore-submodules=dirty", "--submodule=short"];
        args.extend(how);
        args.extend([base, "--"]);
        args.extend(names);
        self.ask(&args)
    }
}

/// `cwd`: where the session runs. All of the project is meant, also when that is a folder in it.
pub fn list(cwd: &str) -> Result<Value, String> {
    let until = Instant::now() + WITHIN;
    let root = match (Git { dir: Path::new(cwd), until }).said(&["rev-parse", "--show-toplevel"])? {
        Ok(root) => root.trim_end_matches(['\n', '\r']).to_string(),
        Err(why) if why.contains("not a git repository") => return Ok(json!({ "git": false })),
        Err(why) => return Err(why),
    };
    let git = Git { dir: Path::new(&root), until };
    // Before the first commit everything is new.
    let base = match git.said(&["rev-parse", "--verify", "-q", "HEAD^{commit}"])? {
        Ok(head) => head,
        Err(_) => git.ask(&["hash-object", "-t", "tree", "--stdin"])?,
    };
    let base = base.trim();
    let mut files = tracked(&git, base)?;
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let others = git.ask(&["ls-files", "--others", "--exclude-standard", "-z"])?;
    let others: Vec<&str> = others.split('\0').filter(|n| !n.is_empty()).collect();
    let more = (files.len() + others.len()).saturating_sub(FILES);
    files.truncate(FILES);
    let mut room = ALL;
    lines_of(&git, base, &mut files, &mut room)?;
    for name in others.into_iter().take(FILES - files.len()) {
        files.push(untracked(git.dir, name, &mut room));
    }
    Ok(json!({ "git": true, "root": crate::os::slashes(&root), "files": files, "more": more }))
}

/// What git knows, still without its lines.
fn tracked(git: &Git, base: &str) -> Result<Vec<Changed>, String> {
    let counts = git.diff(&["--numstat", "-z"], base, &[])?;
    let counts: HashMap<&str, (&str, &str)> = counts.split('\0').filter_map(|l| {
        let mut l = l.splitn(3, '\t');
        let (plus, minus) = (l.next()?, l.next()?);
        Some((l.next()?, (plus, minus)))
    }).collect();
    let names = git.diff(&["--name-status", "-z"], base, &[])?;
    let names: Vec<&str> = names.split('\0').collect();
    // Beside the last commit such a file is one that has changed, and no more.
    let open = git.ask(&["ls-files", "--unmerged", "-z"])?;
    let open: HashSet<&str> = open.split('\0').filter_map(|l| Some(l.split_once('\t')?.1)).collect();
    let mut out: Vec<Changed> = Vec::new();
    for pair in names.chunks_exact(2) {
        let (how, path) = (pair[0], pair[1]);
        let how = match how.as_bytes().first() {
            _ if open.contains(path) => "conflict",
            Some(b'A') => "new",
            Some(b'D') => "deleted",
            _ => "changed",
        };
        // One with a conflict can be named twice.
        if out.iter().any(|c| c.path == path) {
            continue;
        }
        let (plus, minus) = counts.get(path).copied().unwrap_or(("0", "0"));
        let mut one = Changed { path: path.into(), how, plus: plus.parse().unwrap_or(0), minus: minus.parse().unwrap_or(0), parts: Vec::new(), why: None };
        let size = std::fs::symlink_metadata(git.dir.join(path)).map_or(0, |m| m.len());
        if plus == "-" {
            one.why = Some(BINARY);
        } else if one.plus + one.minus > LINES || size > LARGE {
            one.why = Some(TOO_LONG);
        }
        out.push(one);
    }
    Ok(out)
}

/// Puts the lines to each file, for as long as there is room.
fn lines_of(git: &Git, base: &str, files: &mut [Changed], room: &mut usize) -> Result<(), String> {
    let mut wait: Vec<usize> = (0..files.len()).filter(|i| files[*i].why.is_none()).collect();
    while !wait.is_empty() {
        if *room == 0 {
            wait.iter().for_each(|i| files[*i].why = Some(FULL));
            break;
        }
        let mut size = 0;
        let fit = wait.iter().take_while(|i| {
            size += files[**i].path.len() + 3;
            size <= NAMES
        }).count().max(1);
        let now: Vec<usize> = wait.drain(..fit).collect();
        let names: Vec<&str> = now.iter().map(|i| files[*i].path.as_str()).collect();
        let text = git.diff(&["-U3", "--src-prefix=a/", "--dst-prefix=b/"], base, &names)?;
        let mut parts = parts_of(&text);
        for i in now {
            let its = parts.remove(&files[i].path).unwrap_or_default();
            let size: usize = its.iter().flat_map(|p| &p.lines).map(String::len).sum();
            files[i].why = if size > *room {
                *room = 0;
                Some(FULL)
            } else if its.is_empty() {
                // Only its rights are others, it is empty, or its name is one that git writes in its own way.
                Some(if files[i].plus + files[i].minus > 0 { UNREAD } else { NO_LINES })
            } else {
                *room -= size;
                files[i].parts = its;
                None
            };
        }
    }
    Ok(())
}

fn short(line: &str) -> String {
    let line = line.strip_suffix('\r').unwrap_or(line);
    match line.char_indices().nth(LINE) {
        Some((at, _)) => format!("{} … (the line goes on)", &line[..at]),
        None => line.into(),
    }
}

/// The parts of each file in what `git diff` prints. The numbers over a part say where it ends: a line in it can
/// look like the head of the next file.
fn parts_of(text: &str) -> HashMap<String, Vec<Part>> {
    let name = |l: &str, sign: &str| l.trim_end_matches('\t').strip_prefix(sign).map(String::from);
    let mut out: HashMap<String, Vec<Part>> = HashMap::new();
    let (mut old, mut path): (Option<String>, Option<String>) = (None, None);
    let mut left = (0u64, 0u64);
    for l in text.split('\n') {
        let inside = left != (0, 0);
        if inside || l.starts_with('\\') {
            match l.as_bytes().first() {
                Some(b'+') => left.1 = left.1.saturating_sub(1),
                Some(b'-') => left.0 = left.0.saturating_sub(1),
                Some(b'\\') => {}
                _ => left = (left.0.saturating_sub(1), left.1.saturating_sub(1)),
            }
            if let Some(p) = path.as_ref().and_then(|p| out.get_mut(p)).and_then(|all| all.last_mut()) {
                p.lines.push(if l.is_empty() { " ".into() } else { short(l) });
            }
        } else if l.starts_with("diff --git ") {
            (old, path) = (None, None);
        } else if let Some(n) = l.strip_prefix("--- ") {
            old = name(n, "a/");
        } else if let Some(n) = l.strip_prefix("+++ ") {
            path = name(n, "b/").or(old.take());
        } else if let Some(((from, had), (to, has))) = l.strip_prefix("@@ -").and_then(numbers) {
            left = (had, has);
            if let Some(p) = &path {
                out.entry(p.clone()).or_default().push(Part { old: from, new: to, lines: Vec::new() });
            }
        }
    }
    out
}

/// "12,3 +14 @@": where it stands and how long it is, before and after.
fn numbers(l: &str) -> Option<((u64, u64), (u64, u64))> {
    let (old, rest) = l.split_once(" +")?;
    let (new, _) = rest.split_once(" @@")?;
    let one = |s: &str| match s.split_once(',') {
        Some((at, n)) => Some((at.parse().ok()?, n.parse().ok()?)),
        None => Some((s.parse().ok()?, 1)),
    };
    Some((one(old)?, one(new)?))
}

/// A file that git does not know yet: all of it is new.
fn untracked(root: &Path, name: &str, room: &mut usize) -> Changed {
    let mut one = Changed { path: name.into(), how: "new", plus: 0, minus: 0, parts: Vec::new(), why: None };
    let at = root.join(name);
    let text = match std::fs::symlink_metadata(&at) {
        // A project inside this one, or a link: where it leads is no part of the change.
        Ok(m) if !m.is_file() => Err(BINARY),
        Ok(m) if m.len() > LARGE => Err(TOO_LONG),
        Ok(_) if *room == 0 => Err(FULL),
        Ok(_) => read(&at),
        Err(_) => Err(UNREAD),
    };
    let text = match text {
        Ok(text) => text,
        Err(why) => return Changed { why: Some(why), ..one },
    };
    if text.is_empty() {
        return Changed { why: Some("It is empty."), ..one };
    }
    let lines: Vec<String> = text.strip_suffix('\n').unwrap_or(&text).split('\n').map(|l| short(&format!("+{l}"))).collect();
    one.plus = lines.len() as u64;
    let size: usize = lines.iter().map(String::len).sum();
    if one.plus > LINES {
        one.why = Some(TOO_LONG);
    } else if size > *room {
        *room = 0;
        one.why = Some(FULL);
    } else {
        *room -= size;
        one.parts = vec![Part { old: 0, new: 1, lines }];
    }
    one
}

fn read(at: &Path) -> Result<String, &'static str> {
    let mut bytes = Vec::new();
    // It may have grown since it was looked at.
    std::fs::File::open(at).and_then(|f| f.take(LARGE).read_to_end(&mut bytes)).map_err(|_| UNREAD)?;
    if bytes.contains(&0) {
        return Err(BINARY);
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct Dir(PathBuf);
    impl Dir {
        fn new(name: &str) -> Dir {
            let dir = std::env::temp_dir().join(format!("tether-diff-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Dir(dir)
        }
        fn git(&self, args: &[&str]) {
            parcel::run(parcel::git(&self.0).args(args)).unwrap();
        }
        fn put(&self, name: &str, text: impl AsRef<[u8]>) {
            let at = self.0.join(name);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, text).unwrap();
        }
        fn list(&self, inside: &str) -> Value {
            list(&self.0.join(inside).to_string_lossy()).unwrap()
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn of<'a>(v: &'a Value, path: &str) -> &'a Value {
        v["files"].as_array().unwrap().iter().find(|f| f["path"] == path).unwrap_or_else(|| panic!("no {path} in {v}"))
    }

    #[test]
    fn what_is_not_committed_from_wherever_the_session_runs() {
        let d = Dir::new("all");
        d.git(&["init", "-q"]);
        // The computer's own habit for the ends of lines is no change of the person's.
        d.git(&["config", "core.autocrlf", "false"]);
        d.put("beds/one.txt", "a\nb\nc\n");
        d.put("beds/gone.txt", "x\n");
        d.put("same.txt", "x\n");
        d.put("with space.txt", "x\n");
        d.put("picture.png", b"\x89PNG\0\x01");
        d.git(&["add", "."]);
        d.git(&["commit", "-qm", "one"]);
        assert_eq!(d.list("")["files"], json!([]));

        d.put("beds/one.txt", "a\n-- b\nc\n");
        d.put("with space.txt", "y\n");
        d.put("picture.png", b"\x89PNG\0\x02");
        std::fs::remove_file(d.0.join("beds/gone.txt")).unwrap();
        d.put("staged.txt", "s\n");
        d.git(&["add", "staged.txt"]);
        d.put("beds/new ø.txt", "1\n2");
        d.put("empty.txt", "");
        d.put(".gitignore", "secret\n");
        d.put("secret", "s");
        let index = std::fs::read(d.0.join(".git/index")).unwrap();
        let v = d.list("beds");
        assert_eq!(std::fs::read(d.0.join(".git/index")).unwrap(), index, "the index was written");
        assert_eq!((v["git"].as_bool(), v["more"].as_u64()), (Some(true), Some(0)));
        let names: Vec<&str> = v["files"].as_array().unwrap().iter().map(|f| f["path"].as_str().unwrap()).collect();
        assert_eq!(names, ["beds/gone.txt", "beds/one.txt", "picture.png", "staged.txt", "with space.txt", ".gitignore", "beds/new ø.txt", "empty.txt"]);
        assert_eq!(*of(&v, "beds/one.txt"), json!({ "path": "beds/one.txt", "how": "changed", "plus": 1, "minus": 1, "parts": [{ "old": 1, "new": 1, "lines": [" a", "-b", "+-- b", " c"] }] }));
        assert_eq!((&of(&v, "beds/gone.txt")["how"], &of(&v, "beds/gone.txt")["parts"][0]["lines"]), (&json!("deleted"), &json!(["-x"])));
        assert_eq!(of(&v, "with space.txt")["parts"][0]["lines"], json!(["-x", "+y"]));
        assert_eq!(of(&v, "staged.txt")["how"], "new");
        assert_eq!(of(&v, "beds/new ø.txt")["parts"], json!([{ "old": 0, "new": 1, "lines": ["+1", "+2"] }]));
        assert_eq!((&of(&v, "picture.png")["why"], &of(&v, "empty.txt")["why"]), (&json!(BINARY), &json!("It is empty.")));
    }

    #[test]
    fn before_the_first_commit_and_without_git() {
        let d = Dir::new("first");
        assert_eq!(d.list(""), json!({ "git": false }));
        d.git(&["init", "-q"]);
        d.put("a.txt", "a\n");
        d.git(&["add", "a.txt"]);
        d.put("b.txt", "b\n");
        let v = d.list("");
        assert_eq!((&of(&v, "a.txt")["how"], &of(&v, "b.txt")["how"]), (&json!("new"), &json!("new")));
        assert_eq!(of(&v, "a.txt")["parts"][0]["lines"], json!(["+a"]));
    }

    #[test]
    fn a_conflict_is_named_once() {
        let d = Dir::new("conflict");
        d.git(&["init", "-q"]);
        d.put("a.txt", "a\n");
        d.git(&["add", "."]);
        d.git(&["commit", "-qm", "one"]);
        d.git(&["branch", "other"]);
        d.put("a.txt", "b\n");
        d.git(&["commit", "-qam", "two"]);
        d.git(&["checkout", "-q", "other"]);
        d.put("a.txt", "c\n");
        d.git(&["commit", "-qam", "three"]);
        assert!(parcel::run(parcel::git(&d.0).args(["merge", "-q", "-"])).is_err());
        let v = d.list("");
        assert_eq!(v["files"].as_array().unwrap().len(), 1);
        assert_eq!(v["files"][0]["how"], "conflict");
        assert!(v["files"][0]["parts"][0]["lines"].as_array().unwrap().iter().any(|l| l.as_str().unwrap().starts_with("+<<<<<<<")), "{v}");
    }

    #[test]
    fn no_program_of_the_project_shows_the_change() {
        let d = Dir::new("programs");
        d.git(&["init", "-q"]);
        d.put(".gitattributes", "*.txt diff=own\n");
        d.put("a.txt", "a\n");
        d.git(&["add", "."]);
        d.git(&["commit", "-qm", "one"]);
        for (k, v) in [("diff.external", "touch ran"), ("diff.own.textconv", "touch ran;"), ("diff.own.command", "touch ran"), ("diff.noprefix", "true"), ("diff.mnemonicPrefix", "true"), ("color.ui", "always")] {
            d.git(&["config", k, v]);
        }
        d.put("a.txt", "b\n");
        assert_eq!(of(&d.list(""), "a.txt")["parts"][0]["lines"], json!(["-a", "+b"]));
        assert!(!d.0.join("ran").exists());
    }

    #[test]
    fn what_is_too_much_is_said() {
        let d = Dir::new("much");
        d.git(&["init", "-q"]);
        d.put("long.txt", "x\n".repeat(LINES as usize + 1));
        for i in 0..4 {
            d.put(&format!("wide{i}.txt"), format!("{}\n", "y".repeat(1500)).repeat(450));
        }
        let v = d.list("");
        assert_eq!(of(&v, "long.txt")["why"], TOO_LONG);
        assert!(of(&v, "wide0.txt")["why"].is_null());
        assert_eq!(of(&v, "wide3.txt")["why"], FULL);
        for i in 0..FILES {
            d.put(&format!("many/{i}"), "");
        }
        let v = d.list("");
        assert_eq!((v["files"].as_array().unwrap().len(), v["more"].as_u64()), (FILES, Some(5)));
    }

    #[test]
    fn a_line_that_looks_like_the_head_of_a_file() {
        let text = "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -1,2 +1,2 @@ fn\n--- a/y\n+++ b/y\n same\n\\ No newline at end of file\ndiff --git a/z b/z\n--- /dev/null\n+++ b/z\n@@ -0,0 +1 @@\n+z\n";
        let all = parts_of(text);
        assert_eq!(all.len(), 2);
        assert_eq!(all["x"][0].lines, ["--- a/y", "+++ b/y", " same", "\\ No newline at end of file"]);
        assert_eq!(all["z"], [Part { old: 0, new: 1, lines: vec!["+z".into()] }]);
    }
}
