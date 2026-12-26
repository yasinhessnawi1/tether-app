//! For whoever works on Tether itself: its own source on this computer, and the news of Claude Code that the
//! daily look of its repository writes down (`scripts/claude-watch/`). Where no session has ever run in a
//! checkout of Tether or in a project directly beside one, nothing is asked of the internet and nobody hears of this.
//!
//! What comes from there is foreign text. The page shows it and takes only what has the form of news. The one
//! thing of it that reaches a command is a version, three numbers.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::os::Text;
use crate::parcel::git;
use crate::ssh::run_with_timeout;

const MAP: &str = "compat/claude-code.json";
const TASK: &str = "scripts/claude-watch/task.md";
const NEWS: &str = "claude-news";
/// A session that gets Tether ready works on this and the version.
const BRANCH: &str = "claude-code-";
const MOST: usize = 200_000;
/// So many entries of a folder are looked at, no more.
const NEIGHBOURS: usize = 2000;

#[derive(Debug, Serialize)]
pub struct Found {
    /// The main checkout.
    folder: String,
    /// The newest Claude Code that a checkout here is made for.
    known: String,
    /// Versions that somebody has begun with here.
    begun: Vec<String>,
    /// The news as they came.
    text: String,
}

#[derive(Debug, PartialEq)]
struct Source {
    main: PathBuf,
    known: String,
}

fn numbers(version: &str) -> Option<[u32; 3]> {
    let all: Vec<&str> = version.split('.').collect();
    let plain = |n: &&str| !n.is_empty() && n.len() <= 5 && n.bytes().all(|b| b.is_ascii_digit());
    if !all.iter().all(plain) {
        return None;
    }
    all.iter().filter_map(|n| n.parse().ok()).collect::<Vec<u32>>().try_into().ok()
}

/// The version this checkout of Tether is made for. None: it is none.
fn known_in(dir: &Path) -> Option<String> {
    #[derive(Deserialize)]
    struct Map {
        version: String,
    }
    if !dir.join(TASK).is_file() {
        return None;
    }
    let map: Map = serde_json::from_slice(&std::fs::read(dir.join(MAP)).ok()?).ok()?;
    numbers(&map.version).map(|_| map.version)
}

/// Adds the checkout that `dir` belongs to. The first one found stays; its worktrees count together.
fn add(found: &mut Option<Source>, dir: &str, main: &str) {
    let Some(known) = [dir, main].into_iter().filter_map(|d| known_in(Path::new(d))).max_by_key(|v| numbers(v)) else { return };
    let main = PathBuf::from(main);
    if !main.join(".git").is_dir() {
        return;
    }
    match found {
        None => *found = Some(Source { main, known }),
        Some(f) if f.main == main && numbers(&known) > numbers(&f.known) => f.known = known,
        Some(_) => {}
    }
}

/// macOS asks the person before a program may read here. Nobody should be asked because of this.
fn asks(path: &Path, home: &Path, mac: bool) -> bool {
    let first = |rest: &Path| rest.components().next().map(|c| c.as_os_str().to_string_lossy().to_lowercase());
    mac && (path.starts_with("/Volumes") || path.strip_prefix(home).ok().and_then(first).is_some_and(|f| ["desktop", "documents", "downloads", "library"].contains(&f.as_str())))
}

/// The folders in `parent`, by name. None of the home folder or above it, and none where macOS would ask.
fn beside(parent: &Path, home: &Path, mac: bool) -> Vec<PathBuf> {
    let not = |p: &Path, home: &Path| home.starts_with(p) || asks(p, home, mac);
    if not(parent, home) {
        return Vec::new();
    }
    // A link may lead there.
    let Ok(real) = parent.canonicalize() else { return Vec::new() };
    if not(&real, home) || home.canonicalize().is_ok_and(|h| not(&real, &h)) {
        return Vec::new();
    }
    let all = std::fs::read_dir(parent).into_iter().flatten().flatten().take(NEIGHBOURS);
    // A link is not followed: `file_type` is of the link itself.
    let mut dirs: Vec<PathBuf> = all.filter(|f| f.file_type().is_ok_and(|t| t.is_dir())).map(|f| f.path()).collect();
    dirs.sort();
    dirs
}

/// `dirs`: where sessions have worked, the newest first. Where none of them is a checkout of Tether, one that lies
/// directly beside such a project counts too.
fn find(dirs: impl Iterator<Item = String>, home: &str, mac: bool) -> Option<Source> {
    let (mut seen, mut parents, mut found) = (BTreeSet::new(), Vec::new(), None);
    let at_home = Path::new(home);
    for dir in dirs.filter(|d| !d.is_empty()) {
        if !seen.insert(dir.clone()) {
            continue;
        }
        // Whether a file is there may be asked anywhere; to open one may not.
        if asks(Path::new(&dir), at_home, mac) && !Path::new(&dir).ancestors().any(|d| d.join(TASK).is_file()) {
            continue;
        }
        let main = crate::shelf::project_of(&dir, home);
        add(&mut found, &dir, &main);
        if let Some(parent) = Path::new(&main).parent().filter(|p| !parents.iter().any(|q| q == p)) {
            parents.push(parent.to_path_buf());
        }
    }
    for parent in parents {
        if found.is_some() {
            break;
        }
        for dir in beside(&parent, at_home, mac).into_iter().filter(|d| d.join(TASK).is_file()) {
            let dir = dir.text();
            add(&mut found, &dir, &crate::shelf::project_of(&dir, home));
        }
    }
    found
}

fn here() -> Option<Source> {
    let mut all = crate::sessions::list_sessions_impl("local").ok()?;
    all.sort_by_key(|s| std::cmp::Reverse(s.updated_at));
    find(all.into_iter().map(|s| s.cwd), &crate::util::home(), cfg!(target_os = "macos"))
}

/// "owner/name" of a repository on GitHub.
fn on_github(url: &str) -> Option<String> {
    let (_, rest) = url.trim().split_once("github.com")?;
    let rest = rest.strip_prefix([':', '/'])?;
    let (owner, name) = rest.trim_end_matches('/').trim_end_matches(".git").split_once('/')?;
    let plain = |s: &str| !s.is_empty() && !s.starts_with('.') && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
    (plain(owner) && plain(name)).then(|| format!("{owner}/{name}"))
}

fn ask(mut cmd: Command, most: Duration) -> Result<String, String> {
    // Nobody is there to type a password.
    cmd.env("SSH_ASKPASS_REQUIRE", "never");
    let (ok, out, err) = run_with_timeout(cmd, None, most)?;
    if ok { Ok(String::from_utf8_lossy(&out).trim().to_string()) } else { Err(String::from_utf8_lossy(&err).trim().to_string()) }
}

fn in_git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let mut cmd = git(dir);
    cmd.args(args);
    ask(cmd, Duration::from_secs(120))
}

/// None: the look has not written anything yet.
fn fetch(repository: &str) -> Result<Option<String>, String> {
    let mut cmd = Command::new("curl");
    crate::os::quiet(&mut cmd);
    cmd.args(["-fsS", "--proto", "=https", "--connect-timeout", "20", "--max-time", "40", "--max-filesize", &MOST.to_string()]);
    cmd.arg(format!("https://raw.githubusercontent.com/{repository}/{NEWS}/news.json"));
    match ask(cmd, Duration::from_secs(45)) {
        Ok(text) if text.len() > MOST => Err("the news are too long".into()),
        Ok(text) => Ok(Some(text)),
        Err(e) if e.contains("404") => Ok(None),
        Err(e) => Err(e),
    }
}

fn look() -> Result<Option<Found>, String> {
    let Some(source) = here() else { return Ok(None) };
    let Some(repository) = in_git(&source.main, &["remote", "get-url", "origin"]).ok().and_then(|u| on_github(&u)) else { return Ok(None) };
    let Some(text) = fetch(&repository)? else { return Ok(None) };
    let begun = begun(&source.main)?;
    Ok(Some(Found { folder: source.main.text(), known: source.known, begun, text }))
}

fn begun(main: &Path) -> Result<Vec<String>, String> {
    let all = in_git(main, &["for-each-ref", "--format=%(refname)", &format!("refs/heads/{BRANCH}*")])?;
    Ok(all.lines().filter_map(|l| l.strip_prefix("refs/heads/")?.strip_prefix(BRANCH)).map(String::from).collect())
}

/// A worktree of its own beside the main checkout, from what is published now. Nothing in the checkout changes
/// but what git keeps of the server.
fn begin(main: &Path, version: &str) -> Result<String, String> {
    numbers(version).ok_or("This is no version of Claude Code.")?;
    if begun(main)?.iter().any(|v| v == version) {
        return Err(format!("There is a branch for {version} already: {BRANCH}{version}"));
    }
    let branch = format!("{BRANCH}{version}");
    let name = main.file_name().ok_or("no folder")?.to_string_lossy();
    let dir = main.with_file_name(format!("{name}-{branch}"));
    if dir.exists() {
        return Err(format!("{} is there already.", dir.display()));
    }
    let head = in_git(main, &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"]).ok().and_then(|h| h.strip_prefix("origin/").map(String::from)).unwrap_or_else(|| "main".into());
    let get = |b: &str| format!("+refs/heads/{b}:refs/remotes/origin/{b}");
    in_git(main, &["fetch", "-q", "--no-tags", "origin", &get(&head), &get(NEWS)])?;
    let at = dir.text();
    in_git(main, &["worktree", "add", "-q", "--no-track", "-b", &branch, &at, &format!("refs/remotes/origin/{head}")]).inspect_err(|_| {
        // It was not there before, and nobody has worked on it.
        let _ = in_git(main, &["branch", "-q", "-D", &branch]);
    })?;
    Ok(at)
}

#[cfg(feature = "gui")]
#[tauri::command]
pub async fn source_news() -> Result<Option<Found>, String> {
    tauri::async_runtime::spawn_blocking(look).await.map_err(|e| e.to_string())?
}

/// Only on the person's click. Returns the folder for the session, which the page starts.
#[cfg(feature = "gui")]
#[tauri::command]
pub async fn source_begin(version: String) -> Result<String, String> {
    let go = move || begin(&here().ok_or("The source of Tether is not on this computer any more.")?.main, &version);
    tauri::async_runtime::spawn_blocking(go).await.map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machines::tests::temp_dir;

    fn checkout(dir: &Path, version: &str) {
        for (file, text) in [(TASK, "the task".to_string()), (MAP, format!("{{\"version\":\"{version}\",\"more\":1}}"))] {
            std::fs::create_dir_all(dir.join(file).parent().unwrap()).unwrap();
            std::fs::write(dir.join(file), text).unwrap();
        }
    }

    #[test]
    fn a_version_is_three_numbers() {
        assert_eq!(numbers("2.1.360"), Some([2, 1, 360]));
        assert!(numbers("2.1.1000") > numbers("2.1.99"));
        for bad in ["", "2.1", "2.1.3.4", "2.1.x", "2.1.-3", "2.1.3 ", "$(id)", "2..3", "2.1.123456", "+2.1.3"] {
            assert_eq!(numbers(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_repository_is_read_from_its_address() {
        for url in ["git@github.com:some-one/the.app.git", "https://github.com/some-one/the.app", "ssh://git@github.com/some-one/the.app.git/", "https://x:y@github.com/some-one/the.app.git\n"] {
            assert_eq!(on_github(url).as_deref(), Some("some-one/the.app"), "{url}");
        }
        for url in ["", "/srv/tether.git", "https://example.com/a/b", "https://github.com/a", "https://github.com/a/b/c", "https://github.com/a/../b", "https://github.com/a/b?x=1", "https://github.com/a/.."] {
            assert_eq!(on_github(url), None, "{url}");
        }
    }

    #[test]
    fn only_a_checkout_of_tether_counts_and_its_worktrees_belong_to_it() {
        let home = temp_dir("source-find");
        let at = |d: &str| home.join(d).text().replace('\\', "/");
        checkout(&home.join("app"), "2.1.9");
        checkout(&home.join("app-next"), "2.1.10");
        checkout(&home.join("no-git"), "9.9.9");
        std::fs::create_dir_all(home.join("app/.git/worktrees/next")).unwrap();
        std::fs::create_dir_all(home.join("app/src")).unwrap();
        std::fs::create_dir_all(home.join("other/.git")).unwrap();
        std::fs::write(home.join("app-next/.git"), format!("gitdir: {}\n", at("app/.git/worktrees/next"))).unwrap();
        let find = |dirs: &[&str]| find(dirs.iter().map(|d| at(d)), &home.text(), true).map(|s| (s.main.text(), s.known));
        assert_eq!(find(&["other", "gone"]), None);
        assert_eq!(find(&["no-git"]), None);
        assert_eq!(find(&["other", "no-git", "app/src"]), Some((at("app"), "2.1.9".into())));
        assert_eq!(find(&["app", "app-next", "app"]), Some((at("app"), "2.1.10".into())));
        assert_eq!(find(&["app-next"]), Some((at("app"), "2.1.10".into())));
        std::fs::write(home.join("app").join(MAP), "{\"version\":\"$(id)\"}").unwrap();
        assert_eq!(find(&["app"]), None);
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn a_checkout_beside_a_project_counts_too() {
        let home = temp_dir("source-beside");
        let at = |d: &str| home.join(d).text().replace('\\', "/");
        let project = |d: &str| std::fs::create_dir_all(home.join(d).join(".git")).unwrap();
        let tether = |d: &str, version: &str| {
            project(d);
            checkout(&home.join(d), version);
        };
        for d in ["dev/old", "dev/old/src", "Documents/a", "documents-too/a", "far/one/a", "here"] {
            project(d);
        }
        for d in ["Documents/app", "far/app", "far/one/two/app", "app"] {
            tether(d, "2.1.9");
        }
        let find = |dirs: &[&str], mac: bool| find(dirs.iter().map(|d| at(d)), &home.text(), mac).map(|s| (s.main.text().replace('\\', "/"), s.known));
        let is = |d: &str, version: &str| Some((at(d), version.to_string()));
        // one deeper or higher, the home folder, and where macOS would ask
        assert_eq!(find(&["dev/old", "far/one/a", "here", "documents-too/a", "Documents/a"], true), None);
        assert_eq!(find(&["Documents/a"], false), is("Documents/app", "2.1.9"), "elsewhere nobody asks");
        assert_eq!(find(&["Documents/app"], true), is("Documents/app", "2.1.9"), "a session has worked in it");

        tether("dev/public", "2.1.10");
        std::fs::create_dir_all(home.join("dev/public/.git/worktrees/next")).unwrap();
        checkout(&home.join("dev/zz-next"), "2.1.11");
        std::fs::write(home.join("dev/zz-next/.git"), format!("gitdir: {}\n", at("dev/public/.git/worktrees/next"))).unwrap();
        assert_eq!(find(&["here", "dev/old"], true), is("dev/public", "2.1.11"), "with its worktree beside it");
        assert_eq!(find(&["dev/old/gone"], true), is("dev/public", "2.1.11"));
        assert_eq!(find(&["dev/old", "app"], true), is("app", "2.1.9"), "where a session has worked comes first");
        // a link into such a folder
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(home.join("Documents"), home.join("link")).unwrap();
            assert!(beside(&home.join("link"), &home, true).is_empty());
            assert_eq!(beside(&home.join("link"), &home, false).len(), 2);
        }
        for up in [home.as_path(), home.parent().unwrap(), Path::new("/")] {
            assert!(beside(up, &home, true).is_empty(), "{}", up.display());
        }
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn the_session_gets_a_worktree_of_its_own() {
        let dir = temp_dir("source-begin");
        let (server, app) = (dir.join("server"), dir.join("app"));
        checkout(&server, "2.1.9");
        for args in [&["init", "-q", "-b", "main"][..], &["add", "-A"], &["commit", "-qm", "one"], &["branch", NEWS]] {
            in_git(&server, args).unwrap();
        }
        in_git(&dir, &["clone", "-q", &server.text(), &app.text()]).unwrap();
        in_git(&app, &["switch", "-qc", "mine"]).unwrap();
        std::fs::write(app.join("open"), "x").unwrap();
        checkout(&server, "2.1.10");
        in_git(&server, &["commit", "-qam", "two"]).unwrap();

        assert!(begin(&app, "2.1.11; id").is_err());
        let at = begin(&app, "2.1.11").unwrap();
        assert_eq!(at, dir.join("app-claude-code-2.1.11").text());
        assert_eq!(known_in(Path::new(&at)).as_deref(), Some("2.1.10"), "from what is published now");
        assert_eq!(in_git(Path::new(&at), &["branch", "--show-current"]).unwrap(), "claude-code-2.1.11");
        assert!(in_git(Path::new(&at), &["show", "origin/claude-news:compat/claude-code.json"]).unwrap().contains("2.1.9"), "the session reads the news there");
        assert_eq!(begun(&app).unwrap(), ["2.1.11"]);
        assert!(begin(&app, "2.1.11").unwrap_err().contains("already"));
        // the checkout itself is as it was
        assert_eq!((in_git(&app, &["branch", "--show-current"]).unwrap(), in_git(&app, &["status", "--porcelain"]).unwrap()), ("mine".into(), "?? open".into()));
        // what is in the way stays, and a try that failed leaves no branch
        std::fs::create_dir(dir.join("app-claude-code-2.1.12")).unwrap();
        assert!(begin(&app, "2.1.12").is_err());
        assert_eq!(begun(&app).unwrap(), ["2.1.11"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
