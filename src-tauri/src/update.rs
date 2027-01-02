//! New versions of Tether, fetched and put in place while it runs.
//!
//! A release is a list (`latest.json`), its signature, and one file per kind of machine. Only
//! the holder of the release key can make a list this program accepts, wherever it came from,
//! and only a newer version is taken. The new version takes over the running terminals from
//! the old one through the keeper, so nothing in them ends.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;

use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::machines::config_dir;
use crate::os;
use crate::peer::store::{copy_whole, write_private};

/// The public half of the release key. A test build can be made with another one.
const KEY: &str = match option_env!("TETHER_UPDATE_KEY") {
    Some(k) => k,
    None => "80c2b62ac6a84036fb7f8fd69d10a3c800181d449a96a182ea191d24b9beb3c7",
};
const RELEASES: &str = "https://github.com/yasinhessnawi1/tether-releases/releases";
pub const HERE: &str = env!("CARGO_PKG_VERSION");
/// After the start, so that it does not slow the first minute down; then every hour.
pub const FIRST_LOOK: Duration = Duration::from_secs(60);
pub const LOOK_EVERY: Duration = Duration::from_secs(3600);
const MAX_LIST: u64 = 64 * 1024;
const MAX_FILE: u64 = 300 * 1024 * 1024;

#[derive(Debug, Deserialize)]
struct List {
    version: String,
    files: BTreeMap<String, Listed>,
}

#[derive(Debug, Deserialize)]
struct Listed {
    name: String,
    sha256: String,
}

/// A checked new version on this disk.
#[derive(Debug, Clone, PartialEq)]
pub struct Ready {
    pub version: String,
    /// The app folder on a Mac, else the program.
    pub path: PathBuf,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn dir() -> PathBuf {
    config_dir().join("update")
}

fn numbers(version: &str) -> Option<[u64; 3]> {
    let mut parts = version.split('.').map(|p| p.parse().ok().filter(|_| p.bytes().all(|b| b.is_ascii_digit())));
    let v = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(v)
}

pub(crate) fn newer(version: &str, than: &str) -> bool {
    matches!((numbers(version), numbers(than)), (Some(a), Some(b)) if a > b)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    let t = text.trim().as_bytes();
    if t.len() % 2 != 0 || !t.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    t.chunks(2).map(|c| u8::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok()).collect()
}

/// The list, when the holder of `key` signed exactly these bytes.
fn signed_list(key: &str, bytes: &[u8], signature: &str) -> Result<List, String> {
    let key: iroh::PublicKey = key.parse().map_err(|_| "the release key of this build is damaged")?;
    let signature = unhex(signature).and_then(|b| iroh::Signature::try_from(b.as_slice()).ok()).ok_or("the signature cannot be read")?;
    key.verify(bytes, &signature).map_err(|_| "the list of versions is not signed by Tether's release key")?;
    serde_json::from_slice(bytes).map_err(|e| format!("the list of versions cannot be read: {e}"))
}

// ---------------------------------------------------------------------------
// Fetching
// ---------------------------------------------------------------------------

/// Where releases are: an address, or a folder (tests).
fn source() -> String {
    std::env::var("TETHER_UPDATE_FROM").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| RELEASES.into())
}

fn run(cmd: &mut Command) -> Result<Vec<u8>, String> {
    let name = cmd.get_program().to_string_lossy().into_owned();
    os::quiet(cmd);
    let out = cmd.stdin(Stdio::null()).output().map_err(|e| format!("{name}: {e}"))?;
    if out.status.success() {
        return Ok(out.stdout);
    }
    let said = String::from_utf8_lossy(&out.stderr);
    Err(format!("{name}: {}", said.trim().lines().last().unwrap_or("failed")))
}

/// `version` None: of the newest release. The system's own downloader follows its proxy and
/// certificate settings.
fn fetch(from: &str, version: Option<&str>, name: &str, to: &Path, max: u64) -> Result<(), String> {
    if !from.starts_with("https://") {
        std::fs::copy(Path::new(from).join(name), to).map_err(|e| format!("{name}: {e}"))?;
    } else {
        let url = match version {
            None => format!("{from}/latest/download/{name}"),
            Some(v) => format!("{from}/download/v{v}/{name}"),
        };
        let mut curl = Command::new("curl");
        curl.args(["-fsSL", "--proto", "=https", "--connect-timeout", "20", "--speed-limit", "1000", "--speed-time", "60"]);
        curl.args(["--max-filesize", &max.to_string(), "-o"]).arg(to).arg(&url);
        match run(&mut curl) {
            Err(e) if cfg!(unix) && e.contains("No such file") => run(Command::new("wget").args(["-q", "--https-only", "-T", "60", "-O"]).arg(to).arg(&url))?,
            other => other?,
        };
    }
    let size = std::fs::metadata(to).map_err(|e| format!("{name}: {e}"))?.len();
    if size > max { Err(format!("{name} is too large")) } else { Ok(()) }
}

fn sha256(path: &Path) -> Result<String, String> {
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut hash = Sha256::new();
    std::io::copy(&mut file, &mut hash).map_err(|e| e.to_string())?;
    Ok(hex(&hash.finalize()))
}

/// On Windows the app and the service are two programs: where one does not start, the other still may.
const REFUSED: &str = if cfg!(all(windows, feature = "gui")) { "refused-app" } else { "refused" };

/// Versions that did not start here. They are not tried again.
fn refused(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join(REFUSED)).unwrap_or_default().lines().map(String::from).collect()
}

fn refuse(dir: &Path, version: &str) {
    let mut all = refused(dir);
    all.push(version.into());
    // Emptied, it would forget the others, and they were tried again.
    let _ = write_private(&dir.join(REFUSED), all.join("\n").as_bytes());
}

/// The program inside what a release holds for this kind of machine.
fn program(path: &Path) -> PathBuf {
    if path.is_dir() { path.join("Contents/MacOS/tether") } else { path.to_path_buf() }
}

struct Look<'a> {
    from: &'a str,
    key: &'a str,
    here: &'a str,
    kind: &'a str,
    dir: &'a Path,
}

impl Look<'_> {
    /// Fetches and checks a newer version. None when there is none.
    fn get(&self) -> Result<Option<Ready>, String> {
        std::fs::create_dir_all(self.dir).map_err(|e| format!("{}: {e}", self.dir.display()))?;
        let (list, sig) = (self.dir.join("latest.json"), self.dir.join("latest.json.sig"));
        fetch(self.from, None, "latest.json", &list, MAX_LIST)?;
        fetch(self.from, None, "latest.json.sig", &sig, MAX_LIST)?;
        let read = |p: &Path| std::fs::read(p).map_err(|e| e.to_string());
        let list = signed_list(self.key, &read(&list)?, &String::from_utf8_lossy(&read(&sig)?))?;
        if !newer(&list.version, self.here) || refused(self.dir).contains(&list.version) {
            return Ok(None);
        }
        let Some(file) = list.files.get(self.kind) else { return Ok(None) };
        if file.name.is_empty() || file.name.starts_with(['.', '-']) || file.name.contains(['/', '\\']) {
            return Err("the list of versions names a file that cannot be".into());
        }
        let got = self.dir.join(format!("download-{}", self.kind));
        fetch(self.from, Some(&list.version), &file.name, &got, MAX_FILE)?;
        if !sha256(&got)?.eq_ignore_ascii_case(&file.sha256) {
            let _ = std::fs::remove_file(&got);
            return Err("the download is damaged; it is fetched again later".into());
        }
        let path = self.unpack(&got, &file.name, &list.version)?;
        // It runs on this machine, and is what the list says.
        let said = run(Command::new(program(&path)).arg("version"))?;
        if String::from_utf8_lossy(&said).trim() != format!("tether {}", list.version) {
            return Err(format!("the new version says it is {:?}", String::from_utf8_lossy(&said).trim()));
        }
        Ok(Some(Ready { version: list.version, path }))
    }

    /// Into a folder of its own: another version, or on Windows the other program of the same one, may
    /// wait beside it to be put in place.
    fn unpack(&self, got: &Path, name: &str, version: &str) -> Result<PathBuf, String> {
        let to = self.dir.join(format!("new-{version}-{}", self.kind));
        let _ = std::fs::remove_dir_all(&to);
        std::fs::create_dir_all(&to).map_err(|e| e.to_string())?;
        if !name.ends_with(".tar.gz") {
            // Windows runs nothing without this ending.
            let path = to.join(if cfg!(windows) { "tether.exe" } else { "tether" });
            std::fs::rename(got, &path).map_err(|e| e.to_string())?;
            #[cfg(unix)]
            std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o755)).map_err(|e| e.to_string())?;
            return Ok(path);
        }
        run(Command::new("tar").arg("-xzf").arg(got).arg("-C").arg(&to))?;
        let _ = std::fs::remove_file(got);
        let path = to.join("Tether.app");
        if cfg!(target_os = "macos") {
            run(Command::new("/usr/bin/codesign").args(["--verify", "--deep", "--strict"]).arg(&path))?;
        }
        Ok(path)
    }
}

/// Deletes what was unpacked for this kind of program before `keep`.
fn tidy(dir: &Path, kind: &str, keep: &Path) {
    for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = f.file_name().to_string_lossy().into_owned();
        // `new`: from 0.16.2 and before.
        let ours = name == "new" || name.starts_with("new-") && name.ends_with(&format!("-{kind}"));
        if ours && !keep.starts_with(f.path()) {
            let _ = std::fs::remove_dir_all(f.path());
        }
    }
}

/// For the commands in a terminal: they are programs of their own and know nothing of `READY`.
fn waiting_file() -> PathBuf {
    crate::machines::config_dir().join("new-version.txt")
}

pub fn note_waiting(version: &str) {
    if std::fs::read_to_string(waiting_file()).is_ok_and(|v| v == version) {
        return;
    }
    if let Err(e) = crate::peer::store::write_private(&waiting_file(), version.as_bytes()) {
        eprintln!("a new version could not be noted: {e}");
    }
}

/// A newer version than this one that was found here and has not taken over.
pub fn waiting() -> Option<String> {
    std::fs::read_to_string(waiting_file()).ok().filter(|v| newer(v, HERE))
}

static READY: Mutex<Option<Ready>> = Mutex::new(None);

pub fn ready() -> Option<Ready> {
    lock(&READY).clone()
}

/// Looks for a newer version than this one and the one that is ready. One at a time.
pub fn look() -> Result<Option<Ready>, String> {
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = lock(&TURN);
    let before = ready();
    // On Windows there is a program with a window and one without; elsewhere only one of them.
    let app = if cfg!(all(windows, feature = "gui")) { "-app" } else { "" };
    let kind = format!("{}-{}{app}", std::env::consts::OS, std::env::consts::ARCH);
    let here = before.as_ref().map_or(HERE, |r| r.version.as_str());
    let found = Look { from: &source(), key: KEY, here, kind: &kind, dir: &dir() }.get()?;
    let Some(new) = found else { return Ok(before) };
    *lock(&READY) = Some(new.clone());
    tidy(&dir(), &kind, &new.path);
    Ok(Some(new))
}

// ---------------------------------------------------------------------------
// A server: one file, replaced under the running program
// ---------------------------------------------------------------------------

/// The running program keeps the old file until it starts again.
pub fn replace_program(new: &Path, exe: &Path) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("{}: {e}", exe.display());
    let beside = exe.with_file_name(".tether.new");
    std::fs::copy(new, &beside).map_err(|e| {
        let _ = std::fs::remove_file(&beside);
        fail(e)
    })?;
    if !cfg!(windows) {
        return std::fs::rename(&beside, exe).map_err(fail);
    }
    // Windows lets a running program be renamed, not replaced.
    let old = exe.with_file_name(format!("{OLD}{}", std::process::id()));
    let _ = std::fs::remove_file(&old);
    let was = exe.exists();
    if was {
        std::fs::rename(exe, &old).map_err(fail)?;
    }
    std::fs::rename(&beside, exe).map_err(|e| {
        if was {
            let _ = std::fs::rename(&old, exe);
        }
        fail(e)
    })
}

const OLD: &str = ".tether.old-";

/// Which version a service was changed to, until that one has been online for a minute and has looked
/// for the next: from then on a fault in it can be mended by a later version.
const SERVICE_TRIAL: &str = "trial-service";
/// The program it had before.
const SERVICE_BEFORE: &str = "before-service";

/// Puts a new version in the place of the service's program, and keeps the one before for the way back.
pub fn replace_service(new: &Ready, exe: &Path) -> Result<(), String> {
    replace_on_trial(&dir(), new, exe)
}

fn replace_on_trial(dir: &Path, new: &Ready, exe: &Path) -> Result<(), String> {
    let kept = copy_whole(exe, &dir.join(SERVICE_BEFORE));
    replace_program(&new.path, exe)?;
    if let Err(e) = kept.and_then(|()| write_private(&dir.join(SERVICE_TRIAL), new.version.as_bytes())) {
        eprintln!("no way back from {}: {e}", new.version);
    }
    Ok(())
}

/// The service starts. True: this version was gone too soon for the second time, so the one before
/// it is in its place again and has to be started. Once can happen to any: the computer went down, or
/// somebody ended it.
pub fn service_begins(exe: &Path) -> bool {
    begins(&dir(), HERE, exe)
}

fn begins(dir: &Path, here: &str, exe: &Path) -> bool {
    let note = dir.join(SERVICE_TRIAL);
    let Ok(text) = std::fs::read_to_string(&note) else { return false };
    match text.trim().split_once(' ') {
        Some((v, AGAIN)) if v == here => go_back(dir, here, exe),
        // Where it `BEGAN`, nobody has said why it is gone.
        Some((v, BEGAN | ONCE)) if v == here => {
            let _ = write_private(&note, format!("{here} {AGAIN}").as_bytes());
            false
        }
        None if text.trim() == here => {
            let _ = write_private(&note, format!("{here} {BEGAN}").as_bytes());
            false
        }
        // Another one was installed since.
        _ => {
            passed(dir);
            false
        }
    }
}

/// The version of the service stays: it has shown that it runs, or a person put it there.
pub fn service_stays() {
    passed(&dir());
}

/// The service was asked to stop. When that was too soon to know, its next start is the first again.
pub fn service_stops() {
    stops(&dir(), HERE);
}

fn stops(dir: &Path, here: &str) {
    let note = dir.join(SERVICE_TRIAL);
    let Ok(text) = std::fs::read_to_string(&note) else { return };
    let to = match text.trim().split_once(' ') {
        Some((v, BEGAN)) if v == here => here.to_string(),
        // The first time still counts.
        Some((v, AGAIN)) if v == here => format!("{here} {ONCE}"),
        _ => return,
    };
    let _ = write_private(&note, to.as_bytes());
}

/// What the note says after the version: it runs; it was gone too soon once and does not run; it
/// runs after that.
const BEGAN: &str = "began";
const ONCE: &str = "once";
const AGAIN: &str = "again";

fn passed(dir: &Path) {
    for f in [SERVICE_TRIAL, SERVICE_BEFORE] {
        let _ = std::fs::remove_file(dir.join(f));
    }
}

/// The service could not come online. True: what is in its place now is to be started, which is the
/// same version once more, and after a second time the one before it. False: this version is no new one.
pub fn service_failed(exe: &Path) -> bool {
    fell_short(&dir(), HERE, exe)
}

fn fell_short(dir: &Path, here: &str, exe: &Path) -> bool {
    let note = dir.join(SERVICE_TRIAL);
    let first = std::fs::read_to_string(&note).is_ok_and(|t| t.trim() == format!("{here} {BEGAN}"));
    if first && write_private(&note, format!("{here} {ONCE}").as_bytes()).is_ok() {
        return true;
    }
    go_back(dir, here, exe)
}

fn go_back(dir: &Path, here: &str, exe: &Path) -> bool {
    if !dir.join(SERVICE_TRIAL).exists() {
        return false;
    }
    refuse(dir, here);
    let back = replace_program(&dir.join(SERVICE_BEFORE), exe);
    passed(dir);
    match back {
        Ok(()) => eprintln!("tether {here} did not stay online; the version before it is back"),
        Err(ref e) => eprintln!("tether {here} did not stay online, and the version before it cannot be put back: {e}"),
    }
    back.is_ok()
}

/// Deletes the programs that were moved away and that have ended since. True: none is left.
pub fn sweep(exe: &Path) -> bool {
    let mut all = true;
    for f in exe.parent().and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten() {
        let name = f.file_name().to_string_lossy().into_owned();
        // `tether.old`: from 0.16.1 and before.
        if name.starts_with(OLD) || (cfg!(windows) && name == "tether.old") {
            all &= std::fs::remove_file(f.path()).is_ok();
        }
    }
    all
}

// ---------------------------------------------------------------------------
// The app: swapped by a helper once the old one has quit
// ---------------------------------------------------------------------------

/// The app this program runs from, when it is an installed one: not a build folder, not a
/// disk image, and in a folder this person may change. On Windows the app is one file.
#[cfg(windows)]
pub fn installed_app() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let known = dirs::data_local_dir().is_some_and(|d| exe.parent() == Some(&d.join("Tether")));
    (known || option_env!("TETHER_UPDATE_KEY").is_some()).then_some(exe)
}

/// The app this program runs from, when it is an installed one: not a build folder, not a
/// disk image, and in a folder this person may change.
#[cfg(not(windows))]
pub fn installed_app() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let app = exe.ancestors().find(|p| p.extension().is_some_and(|e| e == "app"))?;
    let home = PathBuf::from(crate::util::home()).join("Applications");
    let known = app.parent() == Some(Path::new("/Applications")) || app.parent() == Some(&home);
    // A build made to test updates may be anywhere.
    (known || option_env!("TETHER_UPDATE_KEY").is_some()).then(|| app.to_path_buf())
}

/// How the new version comes up.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Open {
    /// In front, as if the person had opened it.
    Front,
    /// Behind what the person is doing.
    Back,
    /// Not now: the person quit.
    No,
}

impl Open {
    fn word(self) -> &'static str {
        match self {
            Open::Front => "front",
            Open::Back => "back",
            Open::No => "no",
        }
    }
}

/// Told to a Tether that must not take the focus.
pub const QUIET: &str = "--quiet";

/// Starts the helper. It waits until this process has ended.
pub fn swap_after_exit(new: &Ready, open: Open) -> Result<(), String> {
    helper(&new.path, &new.version, open.word())
}

/// Puts the new version in the place of the app while that is closed.
#[cfg(windows)]
pub fn swap_closed(new: &Ready, app: &Path) -> Result<(), String> {
    swap(&dir(), app, &new.path, &new.version, Duration::ZERO, None)?;
    name_version(app);
    Ok(())
}

/// Here from a change that nobody watched until the first start of the new version: which version
/// it is, and where the one before is.
const TRIAL: &str = "trial";
/// Which version has run once without its page coming up.
const BLANK: &str = "blank";

/// The app starts. When a new version starts for the first time after such a change, a helper sees
/// whether it comes up.
pub fn app_begins() {
    let Some(before) = on_trial(&dir(), HERE) else { return };
    forget_steps(&dir());
    if let Err(e) = helper(&before, HERE, TRIAL) {
        eprintln!("nobody sees whether this version comes up: {e}");
    }
}

fn on_trial(dir: &Path, here: &str) -> Option<PathBuf> {
    let text = std::fs::read_to_string(dir.join(TRIAL)).ok()?;
    let _ = std::fs::remove_file(dir.join(TRIAL));
    let (version, before) = text.split_once('\n')?;
    // Its page came up after all, when nobody looked any more.
    if noted(dir, "shown", here).is_some() {
        let _ = std::fs::remove_file(dir.join(BLANK));
        return None;
    }
    (version == here).then(|| before.into())
}

fn helper(other: &Path, version: &str, how: &str) -> Result<(), String> {
    let app = installed_app().ok_or("this Tether is not an installed app")?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut cmd = Command::new(exe);
    cmd.arg("--swap").arg(std::process::id().to_string()).arg(&app).arg(other).arg(version).arg(how);
    cmd.current_dir(if cfg!(windows) { crate::util::home() } else { "/".into() }).stdin(Stdio::null()).stdout(Stdio::null());
    let log = std::fs::File::create(dir().join("swap.log")).map_err(|e| e.to_string())?;
    cmd.stderr(log);
    // Out of Tether's process group, which macOS ends together with the app.
    os::spawn_free(&mut cmd).map(drop).map_err(|e| e.to_string())
}

/// Exchanges two folders in one step: there is no moment without an app.
#[cfg(target_os = "macos")]
fn exchange(a: &Path, b: &Path) -> Result<(), String> {
    use std::os::unix::ffi::OsStrExt;
    let c = |p: &Path| std::ffi::CString::new(p.as_os_str().as_bytes()).map_err(|e| e.to_string());
    let (ca, cb) = (c(a)?, c(b)?);
    // SAFETY: two strings that outlive the call.
    if unsafe { libc::renamex_np(ca.as_ptr(), cb.as_ptr(), libc::RENAME_SWAP) } == 0 {
        return Ok(());
    }
    Err(format!("{}: {}", a.display(), std::io::Error::last_os_error()))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn exchange(_: &Path, _: &Path) -> Result<(), String> {
    Err("only on a Mac".into())
}

/// Three renames: a program that runs, as this helper does, can be moved and not replaced.
/// The new one is brought beside the old one first, as it may be on another disk.
#[cfg(windows)]
fn exchange(a: &Path, b: &Path) -> Result<(), String> {
    // A name of its own each time. What sessions started from the program before, such as their way
    // into the room, runs on from the file that was moved away, and Windows does not let go of it.
    static TIMES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let times = TIMES.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let (near, away) = (b.with_extension("new"), b.with_file_name(format!("{OLD}{}-{times}", std::process::id())));
    let fail = |e: std::io::Error| format!("{}: {e}", b.display());
    let _ = std::fs::remove_file(&near);
    std::fs::copy(a, &near).map_err(fail)?;
    // A virus scanner may hold a new program for a moment.
    let moved = |from: &Path, to: &Path| {
        (0..50).find_map(|_| std::fs::rename(from, to).ok().or_else(|| {
            std::thread::sleep(Duration::from_millis(100));
            None
        }))
    };
    moved(b, &away).ok_or_else(|| format!("{} is in use", b.display()))?;
    if moved(&near, b).is_none() {
        let _ = moved(&away, b);
        return Err(format!("{}: the new version cannot be put there", b.display()));
    }
    // For the way back.
    let kept = std::fs::remove_file(a).and_then(|()| std::fs::copy(&away, a));
    if kept.is_ok() {
        let _ = std::fs::remove_file(&away);
    }
    kept.map(drop).map_err(fail)
}

fn alive(pid: i32) -> bool {
    pid > 1 && os::alive(pid as u32)
}

/// The new version says that its process runs, then that its page is there, and that it ends as it should.
pub fn note_started(step: &str) {
    if dir().is_dir() {
        let _ = write_private(&dir().join(step), format!("{HERE} {}", std::process::id()).as_bytes());
    }
}

fn noted(dir: &Path, step: &str, version: &str) -> Option<i32> {
    let text = std::fs::read_to_string(dir.join(step)).ok()?;
    let (v, pid) = text.trim().split_once(' ')?;
    (v == version).then(|| pid.parse().ok())?
}

/// The app ends because somebody quit it, and not by a crash.
pub const QUIT: &str = "quit";

fn forget_steps(dir: &Path) {
    for step in ["running", "shown", QUIT, "failed", TRIAL] {
        let _ = std::fs::remove_file(dir.join(step));
    }
}

/// Puts `new` in the place of `app` and opens it, and watches it as below. `open` starts the app in
/// the folder. Without it the first start is watched when it comes, see `app_begins`.
fn swap(dir: &Path, app: &Path, new: &Path, version: &str, wait: Duration, open: Option<&dyn Fn()>) -> Result<(), String> {
    forget_steps(dir);
    let _ = std::fs::remove_file(dir.join(BLANK));
    if let Err(e) = exchange(new, app) {
        if let Some(open) = open {
            open();
        }
        return Err(e);
    }
    let Some(open) = open else {
        next_start_is_watched(dir, new, version);
        return Ok(());
    };
    open();
    watch(dir, app, new, version, wait, open)
}

fn next_start_is_watched(dir: &Path, before: &Path, version: &str) {
    if let Err(e) = write_private(&dir.join(TRIAL), format!("{version}\n{}", before.display()).as_bytes()) {
        eprintln!("no way back from {version}: {e}");
    }
}

/// `app` has just started for the first time as `version`. When it does not come up, the one before
/// it, which is at `new` now, is put back and opened, and the version is noted. Quit before that was
/// to be seen, it is watched again at its next start. One that runs without its page is never ended
/// from here: the second time the one before it is put back for the next start.
fn watch(dir: &Path, app: &Path, new: &Path, version: &str, wait: Duration, open: &dyn Fn()) -> Result<(), String> {
    let begun = std::time::Instant::now();
    while begun.elapsed() < wait {
        if noted(dir, "shown", version).is_some() {
            let _ = std::fs::remove_file(dir.join(BLANK));
            return Ok(());
        }
        // Started and gone again: no need to wait for the rest.
        if noted(dir, "running", version).is_some_and(|pid| !alive(pid)) {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let ran = noted(dir, "running", version);
    let runs = ran.is_some_and(alive);
    let quit = ran.is_some() && noted(dir, QUIT, version) == ran;
    // Whoever quits before a page can be there has seen nothing wrong yet: in the first five seconds
    // of the minute.
    if quit && !runs && begun.elapsed() < wait / 12 {
        next_start_is_watched(dir, new, version);
        return Ok(());
    }
    if runs || quit {
        let first = !std::fs::read_to_string(dir.join(BLANK)).is_ok_and(|v| v == version);
        if first {
            write_private(&dir.join(BLANK), version.as_bytes())?;
            next_start_is_watched(dir, new, version);
            return Err(format!("{version} ran, but its page did not report; its next start is watched"));
        }
        let _ = std::fs::remove_file(dir.join(BLANK));
        refuse(dir, version);
        exchange(new, app)?;
        return Err(format!("{version} ran twice without its page; the version before it is back"));
    }
    refuse(dir, version);
    let back = exchange(new, app);
    open();
    back?;
    Err(format!("{version} did not start; the version before it is back"))
}

/// What Windows shows in its list of installed apps: the version that is in place now.
#[cfg(windows)]
fn name_version(app: &Path) {
    const KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Tether";
    let Ok(said) = run(Command::new(app).arg("version")) else { return };
    let said = String::from_utf8_lossy(&said);
    let Some(version) = said.trim().strip_prefix("tether ") else { return };
    // Only where the installer made the entry.
    if run(Command::new("reg").args(["query", KEY])).is_ok() {
        let _ = run(Command::new("reg").args(["add", KEY, "/v", "DisplayVersion", "/d", version, "/f"]));
    }
}

/// The whole life of `tether --swap <pid> <app> <new> <version> <front|back|no|trial>`.
pub fn run_swap(args: &[String]) -> i32 {
    let [pid, app, new, version, how] = args else { return 2 };
    let Ok(pid) = pid.parse::<i32>() else { return 2 };
    #[cfg(unix)]
    // SAFETY: only changes how this process reacts to the signal.
    unsafe {
        libc::signal(libc::SIGHUP, libc::SIG_IGN);
    }
    let until = std::time::Instant::now() + Duration::from_secs(60);
    while how != TRIAL && alive(pid) {
        if std::time::Instant::now() > until {
            eprintln!("Tether did not quit; nothing was changed");
            return 1;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    #[cfg(windows)]
    let open = || {
        let mut cmd = Command::new(app);
        if how == "back" {
            cmd.arg(QUIET);
        }
        if let Err(e) = cmd.current_dir(crate::util::home()).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
            eprintln!("{e}");
        }
    };
    #[cfg(not(windows))]
    let open = || {
        let mut cmd = Command::new("/usr/bin/open");
        // -n: another build with the same name may be open.
        cmd.arg("-n");
        if how == "back" {
            cmd.arg("-g");
        }
        cmd.arg(app);
        if how == "back" {
            cmd.args(["--args", QUIET]);
        }
        if let Err(e) = run(&mut cmd) {
            eprintln!("{e}");
        }
    };
    let (dir, app, new, wait) = (dir(), Path::new(app), Path::new(new), Duration::from_secs(60));
    let done = match how.as_str() {
        TRIAL => watch(&dir, app, new, version, wait, &open),
        "no" => swap(&dir, app, new, version, wait, None),
        _ => swap(&dir, app, new, version, wait, Some(&open)),
    };
    #[cfg(windows)]
    name_version(app);
    match done {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{e}");
            // For the version that is open again: it tells the person, and does not try by itself.
            let _ = write_private(&dir.join("failed"), format!("{version}\n{e}").as_bytes());
            1
        }
    }
}

/// What to say of a newer version that was taken back: it is not tried again.
pub fn taken_back() -> Option<String> {
    taken_back_in(&dir(), HERE)
}

fn taken_back_in(dir: &Path, here: &str) -> Option<String> {
    let all = refused(dir);
    all.iter().rev().find(|v| newer(v, here)).and_then(|v| failed_in(dir, v))
}

/// Why `version` could not take over the last time it tried.
pub fn failed(version: &str) -> Option<String> {
    failed_in(&dir(), version)
}

fn failed_in(dir: &Path, version: &str) -> Option<String> {
    let text = std::fs::read_to_string(dir.join("failed")).ok()?;
    let (v, why) = text.split_once('\n')?;
    (v == version).then(|| why.trim().to_string())
}

/// Who the releases belong to on GitHub, and Tether's own source beside them.
#[cfg(any(feature = "gui", test))]
pub(crate) fn owner() -> &'static str {
    RELEASES.split('/').nth(3).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(any(target_os = "macos", windows))]
    use std::cell::RefCell;

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("tether-update-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A release with one program that says `says`.
    fn release(at: &Path, key: &iroh::SecretKey, version: &str, says: &str) {
        let program = format!("#!/bin/sh\necho 'tether {says}'\n");
        std::fs::write(at.join("prog"), &program).unwrap();
        let sum = hex(&Sha256::digest(program.as_bytes()));
        let list = format!(r#"{{"version":"{version}","files":{{"here":{{"name":"prog","sha256":"{sum}"}},"here-app":{{"name":"prog","sha256":"{sum}"}}}}}}"#);
        std::fs::write(at.join("latest.json"), &list).unwrap();
        std::fs::write(at.join("latest.json.sig"), key.sign(list.as_bytes()).to_string()).unwrap();
    }

    #[test]
    fn versions_are_compared_as_numbers() {
        for (a, b, yes) in [("0.10.0", "0.9.9", true), ("0.4.0", "0.4.0", false), ("0.3.9", "0.4.0", false), ("1.0.0", "0.99.0", true)] {
            assert_eq!(newer(a, b), yes, "{a} {b}");
        }
        for odd in ["", "1", "1.2", "1.2.3.4", "1.2.x", "+1.2.3", "1.2.3-beta"] {
            assert!(!newer(odd, "0.0.1"), "{odd}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn only_a_newer_signed_whole_version_is_taken() {
        let (rel, dir) = (folder("rel"), folder("got"));
        let (key, other) = (iroh::SecretKey::generate(), iroh::SecretKey::generate());
        let (from, public) = (rel.to_string_lossy().into_owned(), key.public().to_string());
        let get = |here: &str| Look { from: &from, key: &public, here, kind: "here", dir: &dir }.get();

        release(&rel, &key, "0.5.0", "0.5.0");
        let r = get("0.4.0").unwrap().unwrap();
        assert_eq!((r.version.as_str(), r.path.is_file()), ("0.5.0", true));
        assert_eq!(get("0.5.0").unwrap(), None);
        assert_eq!(get("0.6.0").unwrap(), None, "never back to an older one");
        let elsewhere = Look { from: &from, key: &public, here: "0.4.0", kind: "plan9", dir: &dir }.get();
        assert_eq!(elsewhere.unwrap(), None);

        // The one that is ready may be put in place at any moment: what comes after leaves it alone,
        // the next version and the other program of this one.
        let other_kind = Look { from: &from, key: &public, here: "0.4.0", kind: "here-app", dir: &dir }.get().unwrap().unwrap();
        release(&rel, &key, "0.6.0", "0.5.9");
        assert!(get("0.5.0").unwrap_err().contains("says it is"));
        let says = |r: &Ready| String::from_utf8(run(Command::new(&r.path).arg("version")).unwrap()).unwrap();
        assert_eq!((says(&r).trim(), says(&other_kind).trim()), ("tether 0.5.0", "tether 0.5.0"));
        assert_ne!(r.path, other_kind.path);
        release(&rel, &key, "0.6.0", "0.6.0");
        let next = get("0.5.0").unwrap().unwrap();
        std::fs::create_dir(dir.join("new")).unwrap();
        tidy(&dir, "here", &next.path);
        assert!(next.path.exists() && other_kind.path.exists());
        assert!(!r.path.exists() && !dir.join("new").exists());
        release(&rel, &key, "0.5.0", "0.5.0");

        // One it could not start is left alone.
        std::fs::write(dir.join(REFUSED), "0.5.0").unwrap();
        assert_eq!(get("0.4.0").unwrap(), None);
        std::fs::remove_file(dir.join(REFUSED)).unwrap();

        std::fs::write(rel.join("prog"), "#!/bin/sh\necho changed\n").unwrap();
        assert!(get("0.4.0").unwrap_err().contains("damaged"));
        release(&rel, &key, "0.5.0", "0.4.9");
        assert!(get("0.4.0").unwrap_err().contains("says it is"));

        release(&rel, &other, "0.5.0", "0.5.0");
        assert!(get("0.4.0").unwrap_err().contains("not signed"));
        release(&rel, &key, "0.5.0", "0.5.0");
        let list = std::fs::read_to_string(rel.join("latest.json")).unwrap();
        std::fs::write(rel.join("latest.json"), list.replace("0.5.0", "0.9.0")).unwrap();
        assert!(get("0.4.0").unwrap_err().contains("not signed"));
        std::fs::write(rel.join("latest.json.sig"), "zz").unwrap();
        assert!(get("0.4.0").is_err());

        let list = r#"{"version":"0.5.0","files":{"here":{"name":"../prog","sha256":""}}}"#;
        std::fs::write(rel.join("latest.json"), list).unwrap();
        std::fs::write(rel.join("latest.json.sig"), key.sign(list.as_bytes()).to_string()).unwrap();
        assert!(get("0.4.0").unwrap_err().contains("cannot be"));
        for d in [rel, dir] {
            std::fs::remove_dir_all(d).unwrap();
        }
    }

    #[test]
    fn a_failure_is_told_for_its_version_only() {
        let d = folder("failed");
        assert_eq!(failed_in(&d, "9.9.9"), None);
        std::fs::write(d.join("failed"), "9.9.9\nit is in use").unwrap();
        assert_eq!(failed_in(&d, "9.9.9").as_deref(), Some("it is in use"));
        assert_eq!(failed_in(&d, "9.9.10"), None);
        assert_eq!(taken_back_in(&d, "9.9.8"), None, "it may be tried again");
        refuse(&d, "9.9.9");
        assert_eq!(taken_back_in(&d, "9.9.8").as_deref(), Some("it is in use"));
        assert_eq!(taken_back_in(&d, "9.9.9"), None, "it is here now, put there by hand");
        std::fs::remove_dir_all(d).unwrap();
    }

    /// Helpers of sessions run on from each program that was moved away.
    #[cfg(windows)]
    #[test]
    fn a_program_is_exchanged_again_while_the_ones_before_still_run() {
        let d = folder("held");
        let (app, new) = (d.join("tether.exe"), d.join("new.exe"));
        let ping = std::fs::read(r"C:\Windows\System32\PING.EXE").unwrap();
        let program = |n: u8| [ping.as_slice(), &[n]].concat();
        std::fs::write(&app, program(0)).unwrap();
        let mut held = Vec::new();
        for n in 1..4 {
            held.push(Command::new(&app).args(["-n", "120", "127.0.0.1"]).stdout(Stdio::null()).spawn().unwrap());
            std::fs::write(&new, program(n)).unwrap();
            exchange(&new, &app).unwrap();
            assert_eq!(std::fs::read(&app).unwrap(), program(n));
            assert_eq!(std::fs::read(&new).unwrap(), program(n - 1), "for the way back");
            // What a session that runs calls by this path, such as its guard, is the new one.
            assert!(Command::new(&app).args(["-n", "1", "127.0.0.1"]).stdout(Stdio::null()).status().unwrap().success());
        }
        assert!(!sweep(&app), "they are still in use");
        assert!(held.iter_mut().all(|h| h.try_wait().unwrap().is_none()), "none was ended");
        for h in &mut held {
            h.kill().unwrap();
            h.wait().unwrap();
        }
        std::thread::sleep(Duration::from_millis(500));
        assert!(sweep(&app));
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 2, "nothing is left behind");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_program_is_replaced_while_it_may_run() {
        let d = folder("prog");
        for (f, t) in [("new", "2"), ("tether", "1")] {
            std::fs::write(d.join(f), t).unwrap();
        }
        replace_program(&d.join("new"), &d.join("tether")).unwrap();
        assert_eq!(std::fs::read_to_string(d.join("tether")).unwrap(), "2");
        assert!(replace_program(&d.join("nowhere"), &d.join("tether")).is_err());
        assert_eq!(std::fs::read_to_string(d.join("tether")).unwrap(), "2");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_service_that_does_not_come_online_makes_room_for_the_one_before() {
        let d = folder("service");
        let (exe, new) = (d.join("tether"), Ready { version: "9.9.9".into(), path: d.join("new") });
        std::fs::write(&new.path, "new").unwrap();
        let now = || std::fs::read_to_string(&exe).unwrap();
        let change = || {
            std::fs::write(&exe, "old").unwrap();
            let _ = std::fs::remove_file(d.join(REFUSED));
            replace_on_trial(&d, &new, &exe).unwrap();
            assert_eq!(now(), "new");
            assert!(!begins(&d, "9.9.9", &exe), "it gets its chance");
        };
        // It said why, twice.
        change();
        assert!(fell_short(&d, "9.9.9", &exe));
        assert_eq!((now().as_str(), refused(&d).len()), ("new", 0), "it is started once more");
        assert!(!begins(&d, "9.9.9", &exe) && fell_short(&d, "9.9.9", &exe));
        assert_eq!((now().as_str(), refused(&d)), ("old", vec!["9.9.9".to_string()]));
        assert!(!begins(&d, "9.9.8", &exe) && !fell_short(&d, "9.9.8", &exe), "the old one stays, whatever happens to it");
        // It was gone without a word, and something started it again. Once is no reason.
        change();
        assert!(!begins(&d, "9.9.9", &exe));
        assert_eq!((now().as_str(), refused(&d).len()), ("new", 0));
        assert!(begins(&d, "9.9.9", &exe));
        assert_eq!((now().as_str(), refused(&d)), ("old", vec!["9.9.9".to_string()]));
        // One of each, and a stop in between does not make the first one undone.
        change();
        assert!(fell_short(&d, "9.9.9", &exe) && !begins(&d, "9.9.9", &exe));
        stops(&d, "9.9.9");
        assert!(!begins(&d, "9.9.9", &exe) && begins(&d, "9.9.9", &exe));
        assert_eq!(now(), "old");
        // It was asked to stop at once: that is not its fault, and the next start is the first again.
        change();
        stops(&d, "9.9.9");
        assert!(!begins(&d, "9.9.9", &exe));
        assert_eq!((now().as_str(), refused(&d).len()), ("new", 0));
        assert!(!begins(&d, "9.9.9", &exe) && begins(&d, "9.9.9", &exe), "but two crashes after that are");
        // The next version is in place already when it stops.
        change();
        let next = Ready { version: "9.9.10".into(), path: new.path.clone() };
        replace_on_trial(&d, &next, &exe).unwrap();
        stops(&d, "9.9.9");
        assert!(!begins(&d, "9.9.10", &exe) && !begins(&d, "9.9.10", &exe) && begins(&d, "9.9.10", &exe));
        // It ran for a while: later faults are no reason to go back.
        change();
        passed(&d);
        assert!(!begins(&d, "9.9.9", &exe) && !fell_short(&d, "9.9.9", &exe));
        assert_eq!((now().as_str(), refused(&d).len()), ("new", 0));
        // Another one was installed by hand before it ever started.
        change();
        assert!(!begins(&d, "9.9.10", &exe) && !begins(&d, "9.9.9", &exe));
        assert_eq!(now(), "new");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_new_version_that_is_quit_at_once_is_watched_at_its_next_start() {
        let d = folder("quit");
        let (app, before) = (d.join("app"), d.join("before"));
        std::fs::write(&app, "new").unwrap();
        let gone = format!("9.9.9 {}", 99999999);
        for step in ["running", QUIT] {
            std::fs::write(d.join(step), &gone).unwrap();
        }
        let never = || panic!("it is opened again, and the person has just quit it");
        watch(&d, &app, &before, "9.9.9", Duration::from_secs(5), &never).unwrap();
        assert_eq!((std::fs::read_to_string(&app).unwrap().as_str(), refused(&d).len()), ("new", 0));
        assert_eq!(on_trial(&d, "9.9.9"), Some(before.clone()));
        // The next start crashes: what the one before it said does not count.
        std::fs::write(d.join("running"), "9.9.9 99999998").unwrap();
        assert!(watch(&d, &app, &before, "9.9.9", Duration::from_secs(5), &|| ()).is_err());
        assert_eq!(refused(&d), ["9.9.9"]);
        forget_steps(&d);
        assert!(!d.join(QUIT).exists());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[cfg(any(target_os = "macos", windows))]
    #[test]
    fn a_version_that_does_not_come_up_is_taken_back() {
        let d = folder("swap");
        let (app, new) = (d.join("Tether.app"), d.join("new.app"));
        // On Windows the app is one file.
        let inside = |p: &Path| if cfg!(windows) { p.to_path_buf() } else { p.join("v") };
        let fill = || {
            for (p, v) in [(&app, "old"), (&new, "new")] {
                std::fs::create_dir_all(inside(p).parent().unwrap()).unwrap();
                std::fs::write(inside(p), v).unwrap();
            }
        };
        let now = || std::fs::read_to_string(inside(&app)).unwrap();
        let opened = RefCell::new(Vec::new());
        let me = std::process::id();
        let wait = Duration::from_millis(400);

        fill();
        let good = || {
            opened.borrow_mut().push(now());
            std::fs::write(d.join("shown"), format!("9.9.9 {me}")).unwrap();
        };
        swap(&d, &app, &new, "9.9.9", wait, Some(&good)).unwrap();
        assert_eq!((now().as_str(), opened.take()), ("new", vec!["new".to_string()]));

        // Never started, and started but gone at once.
        for first in [None, Some("9.9.9 99999999")] {
            fill();
            let _ = std::fs::remove_file(d.join(REFUSED));
            let dead = || {
                opened.borrow_mut().push(now());
                if let Some(text) = first {
                    std::fs::write(d.join("running"), text).unwrap();
                }
            };
            assert!(swap(&d, &app, &new, "9.9.9", wait, Some(&dead)).unwrap_err().contains("is back"));
            assert_eq!((now().as_str(), opened.take()), ("old", vec!["new".to_string(), "old".to_string()]));
            assert_eq!(refused(&d), ["9.9.9"]);
        }

        // It runs without a page: it may hold sessions, so it is left alone.
        fill();
        let slow = || std::fs::write(d.join("running"), format!("9.9.9 {me}")).unwrap();
        assert!(swap(&d, &app, &new, "9.9.9", wait, Some(&slow)).is_err());
        assert_eq!(now(), "new");

        // The second time the one before it is back, for the next start: nothing is opened beside it.
        let starts = || {
            assert_eq!(on_trial(&d, "9.9.9").as_ref(), Some(&new));
            forget_steps(&d);
        };
        let count = || opened.borrow_mut().push(now());
        let _ = std::fs::remove_file(d.join(REFUSED));
        starts();
        slow();
        assert!(watch(&d, &app, &new, "9.9.9", wait, &count).unwrap_err().contains("is back"));
        assert_eq!((now().as_str(), opened.take().len(), refused(&d)), ("old", 0, vec!["9.9.9".to_string()]));
        // Somebody quits the blank window. A page that comes late, or the next time, makes it a good one.
        for (then, at_last) in [("blank", "old"), ("late", "new"), ("shown", "new")] {
            fill();
            let _ = std::fs::remove_file(d.join(REFUSED));
            swap(&d, &app, &new, "9.9.9", wait, None).unwrap();
            starts();
            slow();
            std::thread::scope(|s| {
                s.spawn(|| {
                    std::thread::sleep(wait / 2);
                    std::fs::write(d.join(QUIT), "9.9.9 99999999").unwrap();
                    std::fs::write(d.join("running"), "9.9.9 99999999").unwrap();
                });
                assert!(watch(&d, &app, &new, "9.9.9", wait, &count).unwrap_err().contains("is watched"));
            });
            if then == "late" {
                std::fs::write(d.join("shown"), format!("9.9.9 {me}")).unwrap();
                assert!(on_trial(&d, "9.9.9").is_none());
            } else {
                starts();
                slow();
                if then == "shown" {
                    std::fs::write(d.join("shown"), format!("9.9.9 {me}")).unwrap();
                }
                assert_eq!(watch(&d, &app, &new, "9.9.9", wait, &count).is_ok(), then == "shown");
            }
            assert_eq!((now().as_str(), opened.take().len(), d.join(BLANK).exists()), (at_last, 0, false), "{then}");
        }

        // Nothing to put there: the old one stays and opens again.
        fill();
        assert!(swap(&d, &app, &d.join("nowhere"), "9.9.9", wait, Some(&count)).is_err());
        assert_eq!((now().as_str(), opened.take()), ("old", vec!["old".to_string()]));

        // On quitting: in place, and not opened. Its first start is watched when it comes, once.
        for comes_up in [true, false] {
            fill();
            swap(&d, &app, &new, "9.9.9", wait, None).unwrap();
            assert_eq!(now(), "new");
            let before = on_trial(&d, "9.9.9").unwrap();
            assert_eq!((&before, on_trial(&d, "9.9.9")), (&new, None));
            forget_steps(&d);
            let step = if comes_up { ("shown", me) } else { ("running", 99999999) };
            std::fs::write(d.join(step.0), format!("9.9.9 {}", step.1)).unwrap();
            assert_eq!(watch(&d, &app, &before, "9.9.9", wait, &count).is_ok(), comes_up);
            assert_eq!(opened.take(), if comes_up { vec![] } else { vec!["old".to_string()] });
            assert_eq!(now(), if comes_up { "new" } else { "old" });
        }
        fill();
        swap(&d, &app, &new, "9.9.9", wait, None).unwrap();
        assert_eq!(on_trial(&d, "9.9.10"), None, "another version was installed since");
        std::fs::remove_dir_all(d).unwrap();
    }
}
