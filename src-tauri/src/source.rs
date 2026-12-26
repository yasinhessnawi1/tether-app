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
    /// "owner/name" on GitHub, where the news and the new worktree come from.
    repository: String,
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

/// On another computer: to look there can take long, and tells it who asks.
fn far(path: &Path) -> bool {
    let p = path.text().replace('\\', "/").to_lowercase();
    // "\\?\C:\" is this computer in Windows' own words.
    p.starts_with("//") && (!p.starts_with("//?/") || p.starts_with("//?/unc/"))
}

/// The folders in `parent`, by name. None of the home folder or above it, none where macOS would ask, and none
/// of another computer.
fn beside(parent: &Path, home: &Path, mac: bool) -> Vec<PathBuf> {
    let not = |p: &Path, home: &Path| far(p) || home.starts_with(p) || asks(p, home, mac);
    if not(parent, home) {
        return Vec::new();
    }
    // A link may lead there.
    let Ok(real) = parent.canonicalize() else { return Vec::new() };
    if not(&real, home) || home.canonicalize().is_ok_and(|h| not(&real, &h)) {
        return Vec::new();
    }
    let all = std::fs::read_dir(&real).into_iter().flatten().flatten().take(NEIGHBOURS);
    // A link is not followed: `file_type` is of the link itself.
    let mut dirs: Vec<PathBuf> = all.filter(|f| f.file_type().is_ok_and(|t| t.is_dir())).map(|f| parent.join(f.file_name())).collect();
    dirs.sort();
    dirs
}

/// Whether `dir` has this file or folder itself: no part of the way is a link.
fn has(dir: &Path, name: &str, folder: bool) -> bool {
    let mut at = dir.to_path_buf();
    let kinds: Option<Vec<std::fs::FileType>> = name
        .split('/')
        .map(|part| {
            at.push(part);
            std::fs::symlink_metadata(&at).ok().map(|m| m.file_type())
        })
        .collect();
    kinds.is_some_and(|k| k.iter().rev().skip(1).all(|t| t.is_dir()) && k.last().is_some_and(|t| if folder { t.is_dir() } else { t.is_file() }))
}

/// Tether's own repository. It lies beside that of the releases.
fn ours() -> String {
    format!("{}/tether-app", crate::update::owner())
}

/// The version of a checkout that nobody has opened in a session. It counts only as a main checkout, all of it in
/// its own folder (a `.git` file can name any place), and only of Tether's own repository.
fn neighbour(dir: &Path, repository: &str) -> Option<String> {
    let whole = has(dir, ".git", true) && has(dir, ".git/config", false) && has(dir, TASK, false) && has(dir, MAP, false);
    if !whole {
        return None;
    }
    // As a plain file: nothing that stands in it is followed or run.
    let config = dir.join(".git/config").text();
    let origin = in_git(Path::new(&crate::util::home()), &["config", "--file", &config, "--no-includes", "--get-all", "remote.origin.url"]).ok()?;
    (on_github(&origin)? == repository).then(|| known_in(dir))?
}

/// `dirs`: where sessions have worked, the newest first. Where none of them is a checkout of Tether, one that lies
/// directly beside such a project counts too.
fn find(dirs: impl Iterator<Item = String>, home: &str, repository: &str, mac: bool) -> Option<Source> {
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
        if asks(Path::new(&main), at_home, mac) && !asks(Path::new(&dir), at_home, mac) {
            continue;
        }
        add(&mut found, &dir, &main);
        if let Some(parent) = Path::new(&main).parent().filter(|p| !parents.iter().any(|q| q == p)) {
            parents.push(parent.to_path_buf());
        }
    }
    found.or_else(|| {
        let mut all = parents.iter().flat_map(|p| beside(p, at_home, mac));
        all.find_map(|main| neighbour(&main, repository).map(|known| Source { main, known }))
    })
}

fn here() -> Option<Source> {
    let mut all = crate::sessions::list_sessions_impl("local").ok()?;
    all.sort_by_key(|s| std::cmp::Reverse(s.updated_at));
    find(all.into_iter().map(|s| s.cwd), &crate::util::home(), &ours(), cfg!(target_os = "macos"))
}

/// "owner/name" of a repository on GitHub, and on no host that only looks like it.
fn on_github(url: &str) -> Option<String> {
    let (host, path) = match url.trim().split_once("://") {
        Some(("https" | "ssh", rest)) => rest.split_once('/')?,
        Some(_) => return None,
        None => url.trim().split_once(':')?,
    };
    if host.rsplit('@').next() != Some("github.com") {
        return None;
    }
    let path = path.trim_end_matches('/');
    let (owner, name) = path.strip_suffix(".git").unwrap_or(path).split_once('/')?;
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
    in_git_with(dir, &[], args)
}

/// `git` runs no hook and no fsmonitor already. Here it also runs no other program that the settings of the
/// checkout can name: not to reach the server, to sign in, to look for objects, to tidy up or to write a file.
fn in_git_with(dir: &Path, settings: &[String], args: &[&str]) -> Result<String, String> {
    let mut cmd = git(dir);
    // Stands above all settings, also those for one protocol. So no ssh, and no address that is a command.
    cmd.env("GIT_ALLOW_PROTOCOL", if cfg!(test) { "https:file" } else { "https" });
    let none = ["credential.helper=", "core.askPass=", "core.alternateRefsCommand=", "gc.auto=0", "maintenance.auto=false", "submodule.recurse=false"];
    for s in none.into_iter().chain(settings.iter().map(String::as_str)) {
        cmd.args(["-c", s]);
    }
    cmd.args(args);
    ask(cmd, Duration::from_secs(120))
}

/// Every filter that the settings know, switched off.
fn no_filters(dir: &Path) -> Result<Vec<String>, String> {
    let all = in_git(dir, &["config", "--name-only", "--get-regexp", r"^filter\."]).unwrap_or_default();
    let names: BTreeSet<&str> = all.lines().filter_map(|l| Some(l.strip_prefix("filter.")?.rsplit_once('.')?.0)).collect();
    if let Some(odd) = names.iter().find(|n| !n.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))) {
        return Err(format!("The settings of git name a filter that Tether cannot switch off: {odd:?}"));
    }
    Ok(names.iter().flat_map(|n| [("smudge", ""), ("clean", ""), ("process", ""), ("required", "false")].map(|(k, v)| format!("filter.{n}.{k}={v}"))).collect())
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

fn repository_of(main: &Path) -> Option<String> {
    in_git(main, &["config", "--get", "remote.origin.url"]).ok().and_then(|u| on_github(&u))
}

fn look() -> Result<Option<Found>, String> {
    let Some(source) = here() else { return Ok(None) };
    let Some(repository) = repository_of(&source.main) else { return Ok(None) };
    let Some(text) = fetch(&repository)? else { return Ok(None) };
    let begun = begun(&source.main)?;
    Ok(Some(Found { folder: source.main.text(), repository, known: source.known, begun, text }))
}

fn begun(main: &Path) -> Result<Vec<String>, String> {
    let all = in_git(main, &["for-each-ref", "--format=%(refname)", &format!("refs/heads/{BRANCH}*")])?;
    Ok(all.lines().filter_map(|l| l.strip_prefix("refs/heads/")?.strip_prefix(BRANCH)).map(String::from).collect())
}

/// A worktree of its own beside the main checkout, from what is published now. Nothing in the checkout changes
/// but what git keeps of the server. `from`: the address, not taken from the settings as it stands there: the news
/// are public, so the source is too, and nobody has to sign in.
fn begin(main: &Path, from: &str, version: &str) -> Result<String, String> {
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
    // The longest one counts, so no shorter one leads elsewhere, such as the usual one to ssh.
    let there = format!("url.{from}.insteadOf={from}");
    in_git_with(main, &[there], &["fetch", "-q", "--no-tags", "--no-recurse-submodules", from, &get(&head), &get(NEWS)])?;
    let filters = no_filters(main)?;
    let at = dir.text();
    in_git_with(main, &filters, &["worktree", "add", "-q", "--no-track", "-b", &branch, &at, &format!("refs/remotes/origin/{head}")]).inspect_err(|_| {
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
    let go = move || {
        let main = here().ok_or("The source of Tether is not on this computer any more.")?.main;
        let repository = repository_of(&main).ok_or("The source of Tether here does not come from GitHub.")?;
        begin(&main, &format!("https://github.com/{repository}.git"), &version)
    };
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
        for url in ["git@github.com:some-one/the.app.git", "https://github.com/some-one/the.app", "ssh://git@github.com/some-one/the.app.git/", "https://x:y@github.com/some-one/the.app.git\n", "https://github.com/some-one/the.app.git"] {
            assert_eq!(on_github(url).as_deref(), Some("some-one/the.app"), "{url}");
        }
        for url in ["", "/srv/tether.git", "https://example.com/a/b", "https://github.com/a", "https://github.com/a/b/c", "https://github.com/a/../b", "https://github.com/a/b?x=1", "https://github.com/a/..", "https://notgithub.com/a/b", "https://example.com/github.com/a/b", "https://github.com@example.com/a/b", "https://github.com.example.com/a/b", "git@example.com:github.com/a/b", "ext::sh -c x github.com/a/b", "http://github.com/a/b", "https://github.com/a/b\nhttps://github.com/a/c"] {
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
        let find = |dirs: &[&str]| find(dirs.iter().map(|d| at(d)), &home.text(), "some-one/the.app", true).map(|s| (s.main.text(), s.known));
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
        let origin = |d: &str, url: &str| std::fs::write(home.join(d).join(".git/config"), format!("[remote \"origin\"]\n\turl = {url}\n")).unwrap();
        let tether = |d: &str, version: &str| {
            project(d);
            checkout(&home.join(d), version);
            origin(d, "git@github.com:some-one/the.app.git");
        };
        for d in ["dev/old", "dev/old/src", "Documents/a", "documents-too/a", "far/one/a", "here"] {
            project(d);
        }
        for d in ["Documents/app", "far/app", "far/one/two/app", "app"] {
            tether(d, "2.1.9");
        }
        let find = |dirs: &[&str], mac: bool| find(dirs.iter().map(|d| at(d)), &home.text(), "some-one/the.app", mac).map(|s| (s.main.text().replace('\\', "/"), s.known));
        let is = |d: &str, version: &str| Some((at(d), version.to_string()));
        // one deeper or higher, the home folder, and where macOS would ask
        assert_eq!(find(&["dev/old", "far/one/a", "here", "documents-too/a", "Documents/a"], true), None);
        assert_eq!(find(&["Documents/a"], false), is("Documents/app", "2.1.9"), "elsewhere nobody asks");
        assert_eq!(find(&["Documents/app"], true), is("Documents/app", "2.1.9"), "a session has worked in it");

        tether("dev/public", "2.1.10");
        assert_eq!(find(&["here", "dev/old"], true), is("dev/public", "2.1.10"));
        assert_eq!(find(&["dev/old/gone"], true), is("dev/public", "2.1.10"));
        assert_eq!(find(&["dev/old", "app"], true), is("app", "2.1.9"), "where a session has worked comes first");
        // Nobody has opened it, so only Tether's own repository counts.
        for other in ["https://github.com/some-one/another", "https://github.com/Some-One/the.app", "https://example.com/some-one/the.app", "/srv/the.app"] {
            origin("dev/public", other);
            assert_eq!(find(&["dev/old"], true), None, "{other}");
            assert_eq!(find(&["dev/public"], true), is("dev/public", "2.1.10"), "a session has worked in it");
        }
        std::fs::write(home.join("dev/more"), "[remote \"origin\"]\n\turl = https://github.com/some-one/the.app\n").unwrap();
        std::fs::write(home.join("dev/public/.git/config"), format!("[include]\n\tpath = {}\n", at("dev/more"))).unwrap();
        assert_eq!(find(&["dev/old"], true), None, "what another file says of it does not count");
        // A `.git` file can name any place, so it is no neighbour.
        origin("dev/public", "https://github.com/some-one/the.app");
        std::fs::rename(home.join("dev/public/.git"), home.join("dev/git-elsewhere")).unwrap();
        for to in [at("dev/git-elsewhere"), "//host/share/.git/worktrees/x".into(), at("app/.git/worktrees/x")] {
            std::fs::write(home.join("dev/public/.git"), format!("gitdir: {to}\n")).unwrap();
            assert_eq!(find(&["dev/old"], true), None, "{to}");
        }
        std::fs::remove_file(home.join("dev/public/.git")).unwrap();
        std::fs::rename(home.join("dev/git-elsewhere"), home.join("dev/public/.git")).unwrap();
        assert_eq!(find(&["dev/old"], true), is("dev/public", "2.1.10"));
        for (path, is) in [("//host/share/a", true), (r"\\host\share\a", true), (r"\\?\UNC\host\share", true), (r"\\?\C:\code", false), ("/srv/code", false), ("C:/code", false)] {
            assert_eq!(far(Path::new(path)), is, "{path}");
        }
        // a link into such a folder
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(home.join("Documents"), home.join("link")).unwrap();
            assert!(beside(&home.join("link"), &home, true).is_empty());
            assert_eq!(beside(&home.join("link"), &home, false).len(), 2);
            // nor does a part of a neighbour lead out of it
            for part in [".git", "compat", "scripts/claude-watch", MAP] {
                let (is, moved) = (home.join("dev/public").join(part), home.join("dev/moved"));
                std::fs::rename(&is, &moved).unwrap();
                std::os::unix::fs::symlink(&moved, &is).unwrap();
                assert_eq!(find(&["dev/old"], true), None, "{part}");
                std::fs::remove_file(&is).unwrap();
                std::fs::rename(&moved, &is).unwrap();
            }
            assert!(find(&["dev/old"], true).is_some());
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

        assert!(begin(&app, &server.text(), "2.1.11; id").is_err());
        let at = begin(&app, &server.text(), "2.1.11").unwrap();
        assert_eq!(at, dir.join("app-claude-code-2.1.11").text());
        assert_eq!(known_in(Path::new(&at)).as_deref(), Some("2.1.10"), "from what is published now");
        assert_eq!(in_git(Path::new(&at), &["branch", "--show-current"]).unwrap(), "claude-code-2.1.11");
        assert!(in_git(Path::new(&at), &["show", "origin/claude-news:compat/claude-code.json"]).unwrap().contains("2.1.9"), "the session reads the news there");
        assert_eq!(begun(&app).unwrap(), ["2.1.11"]);
        assert!(begin(&app, &server.text(), "2.1.11").unwrap_err().contains("already"));
        // the checkout itself is as it was
        assert_eq!((in_git(&app, &["branch", "--show-current"]).unwrap(), in_git(&app, &["status", "--porcelain"]).unwrap()), ("mine".into(), "?? open".into()));
        // what is in the way stays, and a try that failed leaves no branch
        std::fs::create_dir(dir.join("app-claude-code-2.1.12")).unwrap();
        assert!(begin(&app, &server.text(), "2.1.12").is_err());
        assert_eq!(begun(&app).unwrap(), ["2.1.11"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Each of these would leave a file behind. The first half shows that they do where nothing holds them.
    #[cfg(unix)]
    #[test]
    fn nothing_that_the_checkout_names_is_run() {
        let dir = temp_dir("source-settings");
        let (server, app, ran) = (dir.join("server"), dir.join("app"), dir.join("ran"));
        checkout(&server, "2.1.9");
        std::fs::write(server.join(".gitattributes"), "*.json filter=one\n*.md filter=two\n").unwrap();
        for args in [&["init", "-q", "-b", "main"][..], &["add", "-A"], &["commit", "-qm", "one"], &["branch", NEWS]] {
            in_git(&server, args).unwrap();
        }
        in_git(&dir, &["clone", "-q", &server.text(), &app.text()]).unwrap();
        let hooks = dir.join("hooks");
        std::fs::create_dir(&hooks).unwrap();
        let program = |name: &str| {
            let at = hooks.join(name);
            std::fs::write(&at, format!("#!/bin/sh\necho {name} >> '{}'\nexit 1\n", ran.display())).unwrap();
            std::fs::set_permissions(&at, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
            at.text()
        };
        for hook in ["post-checkout", "reference-transaction", "pre-auto-gc"] {
            program(hook);
        }
        let set = [
            ("core.hooksPath", hooks.text()),
            ("core.fsmonitor", program("fsmonitor")),
            ("core.sshCommand", program("ssh")),
            ("core.askPass", program("askpass")),
            ("core.alternateRefsCommand", program("alternates")),
            ("credential.helper", program("credential")),
            ("filter.one.smudge", program("smudge")),
            ("filter.two.process", program("process")),
            ("filter.two.required", "true".into()),
            ("remote.origin.uploadpack", program("uploadpack")),
            ("remote.origin.url", "ssh://git@github.com/some-one/the.app".into()),
            ("protocol.ext.allow", "always".into()),
            ("gc.auto", "1".into()),
        ];
        for (name, to) in &set {
            in_git(&app, &["config", name, to]).unwrap();
        }
        let plain = |args: &[&str]| std::process::Command::new("git").arg("-C").arg(&app).args(args).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_TERMINAL_PROMPT", "0").stdin(std::process::Stdio::null()).output().unwrap();
        plain(&["fetch", "-q", "origin"]);
        plain(&["-c", "core.hooksPath=/dev/null", "worktree", "add", "-q", "--detach", &dir.join("plain").text(), "HEAD"]);
        let said = std::fs::read_to_string(&ran).unwrap();
        assert!(["ssh", "smudge", "process"].iter().all(|p| said.contains(p)), "{said}");
        std::fs::remove_file(&ran).unwrap();

        let at = begin(&app, &server.text(), "2.1.10").unwrap();
        assert_eq!(known_in(Path::new(&at)).as_deref(), Some("2.1.9"));
        assert!(!ran.exists(), "{}", std::fs::read_to_string(&ran).unwrap());
        // An address that is a command, also where the settings lead there.
        in_git(&app, &["config", &format!("url.ext::{} .insteadOf", program("ext")), "https://"]).unwrap();
        for from in [format!("ext::{}", program("ext")), "ssh://git@github.com/some-one/the.app".into(), "https://".into()] {
            assert!(begin(&app, &from, "2.1.12").is_err());
            assert!(!ran.exists(), "{from}: {}", std::fs::read_to_string(&ran).unwrap());
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
