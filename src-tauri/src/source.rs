//! For whoever works on Tether itself: its own source on this computer, and the news of Claude Code that the
//! daily look of its repository writes down (`scripts/claude-watch/`). Where no session has ever run in a
//! checkout of Tether or in a project directly beside one, nothing is asked of the internet and nobody hears of this.
//!
//! A checkout that is found answers one question: for which Claude Code is it made. Two of its files are read for
//! that, git is not run in it, and nothing is written to it. The news and the source for the session come from
//! Tether's own repository, wherever the checkout came from.
//!
//! The news are foreign text all the same. The page shows them and takes only what has the form of news. The one
//! thing of them that reaches a command is a version, three numbers.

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
/// The folder of that session: the name of the checkout, this and the version.
const COPY: &str = "-claude-code-";
const MOST: usize = 200_000;
/// So many entries of a folder are looked at, no more.
const NEIGHBOURS: usize = 2000;

#[derive(Debug, Serialize)]
pub struct Found {
    /// A checkout of Tether here. The folder for the session would lie beside it.
    folder: String,
    /// "owner/name" on GitHub, where the news and the source for the session come from.
    repository: String,
    /// The newest Claude Code that a checkout here is made for.
    known: String,
    /// The folder for the session is there already.
    begun: bool,
    /// The news as they came.
    text: String,
}

#[derive(Debug, PartialEq)]
struct Source {
    /// The checkouts, the first one to be named. One that was made for a session stands for the one it lies beside.
    places: Vec<PathBuf>,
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
    if !has(dir, TASK) || !has(dir, MAP) {
        return None;
    }
    let map: Map = serde_json::from_slice(&std::fs::read(dir.join(MAP)).ok()?).ok()?;
    numbers(&map.version).map(|_| map.version)
}

/// Without what `begin` has put behind the name.
fn place(dir: &Path) -> PathBuf {
    let name = dir.file_name().unwrap_or_default().to_string_lossy();
    match name.rsplit_once(COPY) {
        Some((name, version)) if !name.is_empty() && numbers(version).is_some() => dir.with_file_name(name),
        _ => dir.to_path_buf(),
    }
}

fn add(found: &mut Option<Source>, dir: &Path, known: String) {
    let place = place(dir);
    let Some(f) = found else {
        *found = Some(Source { places: vec![place], known });
        return;
    };
    if numbers(&known) > numbers(&f.known) {
        f.known = known;
    }
    if !f.places.contains(&place) {
        f.places.push(place);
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

/// Whether `dir` has this file itself: no part of the way is a link.
fn has(dir: &Path, file: &str) -> bool {
    let mut at = dir.to_path_buf();
    let mut last = None;
    for part in file.split('/') {
        at.push(part);
        match std::fs::symlink_metadata(&at) {
            Ok(m) if !m.file_type().is_symlink() => last = Some(m.is_file()),
            _ => return false,
        }
    }
    last == Some(true)
}

/// Tether's own repository.
fn ours() -> String {
    format!("{}/tether-app", crate::update::owner())
}

/// `dirs`: where sessions have worked, the newest first. Where none of them lies in a checkout of Tether, one that
/// lies directly beside such a project counts too. Whether a file is there may be asked anywhere; what is opened is
/// only the map of a checkout.
fn find(dirs: impl Iterator<Item = String>, home: &str, mac: bool) -> Option<Source> {
    let (mut seen, mut parents, mut found) = (BTreeSet::new(), Vec::new(), None);
    let home = Path::new(home);
    for dir in dirs.filter(|d| !d.is_empty()) {
        if !seen.insert(dir.clone()) {
            continue;
        }
        let dir = Path::new(&dir);
        let up = || dir.ancestors().take_while(|d| !home.starts_with(d));
        if let Some((at, known)) = up().find_map(|d| Some((d, known_in(d)?))) {
            add(&mut found, at, known);
        }
        let project = up().find(|d| d.join(".git").symlink_metadata().is_ok()).unwrap_or(dir);
        if let Some(parent) = project.parent().filter(|p| !parents.iter().any(|q| q == p)) {
            parents.push(parent.to_path_buf());
        }
    }
    for parent in parents {
        if found.is_some() {
            break;
        }
        for dir in beside(&parent, home, mac) {
            if let Some(known) = known_in(&dir) {
                add(&mut found, &dir, known);
            }
        }
    }
    found
}

fn here() -> Option<Source> {
    let mut all = crate::sessions::list_sessions_impl("local").ok()?;
    all.sort_by_key(|s| std::cmp::Reverse(s.updated_at));
    find(all.into_iter().map(|s| s.cwd), &crate::util::home(), cfg!(target_os = "macos"))
}

fn ask(mut cmd: Command, most: Duration) -> Result<String, String> {
    // Nobody is there to type a password.
    cmd.env("SSH_ASKPASS_REQUIRE", "never");
    let (ok, out, err) = run_with_timeout(cmd, None, most)?;
    if ok { Ok(String::from_utf8_lossy(&out).trim().to_string()) } else { Err(String::from_utf8_lossy(&err).trim().to_string()) }
}

/// In `dir` itself, also where a folder above it is a checkout of something else.
fn in_git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let mut cmd = git(dir);
    if let Some(up) = dir.parent() {
        cmd.env("GIT_CEILING_DIRECTORIES", up);
    }
    cmd.args(args);
    ask(cmd, Duration::from_secs(600))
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
    let repository = ours();
    let Some(text) = fetch(&repository)? else { return Ok(None) };
    let to = serde_json::from_str::<serde_json::Value>(&text).ok().and_then(|v| v["to"].as_str().map(String::from));
    let begun = to.is_some_and(|v| numbers(&v).is_some() && begun(&source.places, &v).is_some());
    Ok(Some(Found { folder: source.places[0].text(), repository, known: source.known, begun, text }))
}

fn copy_of(place: &Path, version: &str) -> PathBuf {
    let name = place.file_name().unwrap_or_default().to_string_lossy();
    place.with_file_name(format!("{name}{COPY}{version}"))
}

fn begun(places: &[PathBuf], version: &str) -> Option<PathBuf> {
    places.iter().map(|p| copy_of(p, version)).find(|d| d.symlink_metadata().is_ok())
}

/// A clone of `from` beside the first checkout, with a branch for the session and the news. It shares nothing with
/// what is there already.
fn begin(places: &[PathBuf], from: &str, version: &str) -> Result<String, String> {
    numbers(version).ok_or("This is no version of Claude Code.")?;
    if let Some(dir) = begun(places, version) {
        return Err(format!("{} is there already.", dir.display()));
    }
    let dir = copy_of(places.first().ok_or("no folder")?, version);
    // Fails where something has come in between, so what is removed below is only what was made here.
    std::fs::create_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let made = in_git(&dir, &["clone", "-q", "--single-branch", from, "."])
        .and_then(|_| in_git(&dir, &["fetch", "-q", "--no-tags", "origin", &format!("+refs/heads/{NEWS}:refs/remotes/origin/{NEWS}")]))
        .and_then(|_| in_git(&dir, &["checkout", "-q", "-b", &format!("{BRANCH}{version}")]));
    if let Err(e) = made {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(e);
    }
    Ok(dir.text())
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
        let places = here().ok_or("The source of Tether is not on this computer any more.")?.places;
        begin(&places, &format!("https://github.com/{}.git", ours()), &version)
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
    fn a_checkout_is_found_where_a_session_has_worked() {
        let home = temp_dir("source-find");
        let at = |d: &str| home.join(d);
        checkout(&at("app"), "2.1.9");
        checkout(&at("far/next"), "2.1.10");
        std::fs::create_dir_all(at("app/src/deep")).unwrap();
        std::fs::create_dir_all(at("other")).unwrap();
        let find = |dirs: &[&str]| find(dirs.iter().map(|d| at(d).text()), &home.text(), true);
        let is = |places: &[&str], known: &str| Some(Source { places: places.iter().map(|d| at(d)).collect(), known: known.into() });
        assert_eq!(find(&["other", "gone"]), None);
        assert_eq!(find(&["other", "app/src/deep"]), is(&["app"], "2.1.9"));
        assert_eq!(find(&["app", "far/next", "app"]), is(&["app", "far/next"], "2.1.10"));
        // the folder of a session that got Tether ready stands for the one it was made beside
        checkout(&at("app-claude-code-2.1.11"), "2.1.9");
        assert_eq!(find(&["app-claude-code-2.1.11"]), is(&["app"], "2.1.9"));
        assert_eq!(place(Path::new("/x/app-claude-code-mine")), Path::new("/x/app-claude-code-mine"));
        std::fs::write(at("app").join(MAP), "{\"version\":\"$(id)\"}").unwrap();
        assert_eq!(find(&["app"]), None);
        // the home folder itself is none, whatever lies in it
        checkout(&home, "2.1.9");
        assert_eq!(find(&["other"]), None);
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn a_checkout_beside_a_project_counts_too() {
        let home = temp_dir("source-beside");
        let at = |d: &str| home.join(d);
        for d in ["dev/old", "Documents/a", "documents-too/a", "far/one/a", "here"] {
            std::fs::create_dir_all(at(d).join(".git")).unwrap();
        }
        std::fs::create_dir_all(at("dev/old/src")).unwrap();
        for d in ["Documents/app", "far/app", "far/one/two/app", "app"] {
            checkout(&at(d), "2.1.9");
        }
        let find = |dirs: &[&str], mac: bool| find(dirs.iter().map(|d| at(d).text()), &home.text(), mac);
        let is = |place: &str, known: &str| Some(Source { places: vec![at(place)], known: known.into() });
        // one deeper or higher, the home folder, and where macOS would ask
        assert_eq!(find(&["dev/old", "far/one/a", "here", "documents-too/a", "Documents/a"], true), None);
        assert_eq!(find(&["Documents/a"], false), is("Documents/app", "2.1.9"), "elsewhere nobody asks");
        assert_eq!(find(&["Documents/app"], true), is("Documents/app", "2.1.9"), "a session has worked in it");

        checkout(&at("dev/public"), "2.1.10");
        for dir in ["dev/old", "dev/old/src", "dev/old/gone"] {
            assert_eq!(find(&["here", dir], true), is("dev/public", "2.1.10"), "{dir}");
        }
        checkout(&at("dev/public-claude-code-2.1.11"), "2.1.11");
        assert_eq!(find(&["dev/old"], true), is("dev/public", "2.1.11"), "a session has got it ready");
        assert_eq!(find(&["dev/old", "app"], true), is("app", "2.1.9"), "where a session has worked comes first");
        std::fs::remove_dir_all(at("dev/public-claude-code-2.1.11")).unwrap();

        for (path, is) in [("//host/share/a", true), (r"\\host\share\a", true), (r"\\?\UNC\host\share", true), (r"\\?\C:\code", false), ("/srv/code", false), ("C:/code", false)] {
            assert_eq!(far(Path::new(path)), is, "{path}");
        }
        for up in [home.as_path(), home.parent().unwrap(), home.ancestors().last().unwrap(), Path::new("//host/share")] {
            assert!(beside(up, &home, true).is_empty(), "{}", up.display());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            // a link into such a folder
            symlink(at("Documents"), at("link")).unwrap();
            assert!(beside(&at("link"), &home, true).is_empty());
            assert_eq!(beside(&at("link"), &home, false).len(), 2);
            // nor does a part of a neighbour lead out of it
            for part in ["", "compat", "scripts/claude-watch", MAP] {
                let (is, moved) = (at("dev/public").join(part), at("moved"));
                let is = is.components().collect::<PathBuf>();
                std::fs::rename(&is, &moved).unwrap();
                symlink(&moved, &is).unwrap();
                assert_eq!(find(&["dev/old"], true), None, "{part}");
                std::fs::remove_file(&is).unwrap();
                std::fs::rename(&moved, &is).unwrap();
            }
            assert!(find(&["dev/old"], true).is_some());
        }
        std::fs::remove_dir_all(&home).unwrap();
    }

    fn all_of(dir: &Path) -> Vec<String> {
        let mut all: Vec<String> = std::fs::read_dir(dir).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
        all.sort();
        all
    }

    /// A repository with a branch for the news, as the one on GitHub.
    fn server(dir: &Path) {
        checkout(dir, "2.1.10");
        for args in [&["init", "-q", "-b", "main"][..], &["add", "-A"], &["commit", "-qm", "one"], &["branch", NEWS], &["branch", "another"]] {
            in_git(dir, args).unwrap();
        }
    }

    #[test]
    fn the_session_gets_a_copy_of_its_own() {
        let dir = temp_dir("source-begin");
        let (from, app) = (dir.join("server"), dir.join("work/app"));
        server(&from);
        // no repository at all, and it stays as it is
        checkout(&app, "2.1.9");
        let places = [app.clone(), dir.join("elsewhere/app")];
        let begin = |version: &str| begin(&places, &from.text(), version);
        assert!(begin("2.1.11; id").is_err());
        let at = begin("2.1.11").unwrap();
        let at = Path::new(&at);
        assert_eq!(at, dir.join("work/app-claude-code-2.1.11"));
        assert_eq!(known_in(at).as_deref(), Some("2.1.10"), "from what is published now");
        assert_eq!(in_git(at, &["branch", "--show-current"]).unwrap(), "claude-code-2.1.11");
        assert_eq!(in_git(at, &["for-each-ref", "--format=%(refname:short)", "refs/heads"]).unwrap().lines().count(), 2);
        assert!(in_git(at, &["show", "origin/claude-news:compat/claude-code.json"]).unwrap().contains("2.1.10"), "the session reads the news there");
        assert_eq!((all_of(&app), known_in(&app).as_deref()), (vec!["compat".into(), "scripts".into()], Some("2.1.9")));

        assert_eq!(begun(&places, "2.1.11").as_deref(), Some(at));
        assert_eq!(begun(&places, "2.1.12"), None);
        assert!(begin("2.1.11").unwrap_err().contains("already"));
        // what is in the way stays, also beside another checkout
        std::fs::create_dir_all(dir.join("elsewhere/app-claude-code-2.1.12")).unwrap();
        assert!(begin("2.1.12").unwrap_err().contains("already"));
        // one that fails half way leaves nothing: the source is there, the news are not
        in_git(&from, &["branch", "-q", "-D", NEWS]).unwrap();
        assert!(begin("2.1.13").is_err());
        assert_eq!(all_of(&dir.join("work")), ["app", "app-claude-code-2.1.11"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// In the checkout and in the folder above it stand settings that name programs. Each would leave a word behind.
    #[cfg(unix)]
    #[test]
    fn nothing_that_a_checkout_names_is_run() {
        let dir = temp_dir("source-settings");
        let (from, up, ran) = (dir.join("server"), dir.join("up"), dir.join("ran"));
        server(&from);
        let app = up.join("app");
        checkout(&app, "2.1.9");
        let program = dir.join("program");
        std::fs::write(&program, format!("#!/bin/sh\necho ran >> '{}'\nexit 1\n", ran.display())).unwrap();
        std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let program = program.text();
        let elsewhere = format!("url.ext::{program} .insteadOf");
        checkout(&up, "2.1.8");
        let from = from.text();
        for d in [&up, &app] {
            for args in [&["init", "-q"][..], &["add", "compat", "scripts"], &["commit", "-qm", "one"]] {
                in_git(d, args).unwrap();
            }
            for (name, to) in [("core.fsmonitor", program.as_str()), ("core.sshCommand", program.as_str()), ("credential.helper", program.as_str()), ("filter.x.smudge", program.as_str()), ("protocol.ext.allow", "always"), (elsewhere.as_str(), from.as_str()), ("remote.origin.url", "ssh://example.com/x")] {
                in_git(d, &["config", name, to]).unwrap();
            }
        }
        let plain = |args: &[&str]| std::process::Command::new("git").arg("-C").arg(&app).args(args).env("GIT_CONFIG_GLOBAL", "/dev/null").stdin(std::process::Stdio::null()).output().unwrap();
        for args in [&["status"][..], &["fetch", "-q", "origin"], &["fetch", "-q", from.as_str()]] {
            plain(args);
            assert!(ran.exists(), "git {args:?} runs it where nothing is in the way");
            std::fs::remove_file(&ran).unwrap();
        }

        let source = find([app.text()].into_iter(), &dir.join("home").text(), true).unwrap();
        let at = begin(&source.places, &from, "2.1.11").unwrap();
        assert_eq!(known_in(Path::new(&at)).as_deref(), Some("2.1.10"));
        assert!(!ran.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
