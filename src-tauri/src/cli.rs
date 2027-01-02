//! Tether from the command line: what a server without a screen needs.

use std::fs::{File, OpenOptions};
use std::io::{IsTerminal, Seek, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::machines::{config_dir, local_label};
use crate::peer::code::Code;
use crate::peer::net::{Door, Me, Net, Reach, Service, CUT_OFF, SERVERS_WAIT};
use crate::peer::store::{identity, Peer, Store};
use crate::pty::PtyManager;
use crate::{autostart, fsops, keeper, peer, profiles, update};

const CODE_VALID: Duration = Duration::from_secs(10 * 60);
/// Longer than a program gets to end by itself.
const ENDING: Duration = Duration::from_secs(4);
const START_WAIT: Duration = Duration::from_secs(20);
/// For the paired machines to hear that this one is gone.
#[cfg(any(all(windows, feature = "gui"), test))]
const TELL_WITHIN: Duration = Duration::from_secs(10);

const HELP: &str = "\
Tether: your Claude Code sessions on every machine.

  tether pair            show a code; type it into Tether on your own computer
  tether join <code>     the other half: control the machine that shows this code
  tether check [name]    what works between your machines, and what does not
  tether status          this machine's name, and the machines it is paired with
  tether remove <name>   end a pairing
  tether settings        see and change the settings, also of another computer: --on <name>
  tether serve           stay online for paired machines (pair starts this by itself)
  tether app <steps>     in a terminal of Tether: use its window, see `tether app help`
  tether update          get the newest version now (a running service does it by itself)
  tether uninstall       end the pairings, stop, and delete Tether and its files
  tether version
";

/// Runs a command, or returns None when there is none and the window should open.
pub fn run(args: &[String]) -> Option<i32> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match words.as_slice() {
        ["pair"] => pair(),
        // With spaces it arrives in pieces.
        ["join", code @ ..] if !code.is_empty() => join(&code.concat()),
        ["check"] => check(None),
        ["check", name] => check(Some(name)),
        ["status"] => status(),
        ["remove", name] => remove(name),
        ["settings", rest @ ..] => crate::settings::run(rest),
        ["serve"] => serve(),
        // Windows starts it every few minutes, see `autostart`: while there is one, nothing is to do.
        #[cfg(windows)]
        ["serve", "--log"] if !leaving(&config_dir()) && online_lock(&config_dir()).is_ok_and(|l| l.is_none()) => Ok(()),
        #[cfg(windows)]
        ["serve", "--log"] => crate::os::log_to(&config_dir().join("serve.log")).map_err(|e| e.to_string()).and_then(|()| serve()),
        #[cfg(windows)]
        ["place", at] => place(Path::new(at)),
        ["update"] => update_now(),
        ["uninstall", options @ ..] if options.iter().all(|o| ["--yes", "--keep-logins"].contains(o)) => {
            uninstall(options.contains(&"--yes"), options.contains(&"--keep-logins"))
        }
        ["version" | "--version" | "-V"] => {
            println!("tether {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        ["help" | "--help" | "-h"] => {
            print!("{HELP}");
            Ok(())
        }
        [] if cfg!(feature = "gui") => return None,
        // Finder and the like pass arguments of their own.
        [first, ..] if cfg!(feature = "gui") && first.starts_with('-') => return None,
        _ => {
            eprint!("{HELP}");
            return Some(2);
        }
    };
    Some(match done {
        Ok(()) => 0,
        Err(e) => {
            if !e.is_empty() {
                eprintln!("tether: {e}");
            }
            1
        }
    })
}

pub fn me() -> Me {
    Me { name: local_label(), server: cfg!(not(feature = "gui")) }
}

/// Held by the one process that is online with this machine's key; None while another has it.
pub fn online_lock(dir: &Path) -> Result<Option<File>, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join("online.lock");
    // Not emptied before the lock is ours: it says who holds it.
    let open = OpenOptions::new().create(true).truncate(false).write(true).open(&path);
    let file = open.map_err(|e| format!("{}: {e}", path.display()))?;
    match file.try_lock() {
        Ok(()) => {
            file.set_len(0).map_err(|e| format!("{}: {e}", path.display()))?;
            if cfg!(windows) {
                let _ = std::fs::remove_file(who(dir));
            }
            Ok(Some(file))
        }
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(e)) => Err(format!("{}: {e}", path.display())),
    }
}

/// Held by the window while it is open, online or not; None while one is.
pub(crate) fn window_lock(dir: &Path) -> Result<Option<File>, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join("window.lock");
    let file = OpenOptions::new().create(true).truncate(false).write(true).open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(file.try_lock().is_ok().then_some(file))
}

/// Where the service says who it is. Windows lets nobody read a file that is locked.
fn who(dir: &Path) -> PathBuf {
    dir.join(if cfg!(windows) { "online.txt" } else { "online.lock" })
}

/// The service that holds the lock: its pid, and whether paired machines can reach it yet.
fn service(dir: &Path) -> Option<(i32, bool)> {
    let text = std::fs::read_to_string(who(dir)).ok()?;
    let mut words = text.split_whitespace();
    let pid = words.next()?.parse().ok().filter(|p| *p > 1)?;
    Some((pid, words.next() == Some("online")))
}

/// Whether a service is there. Only while its lock is held: what it said stays behind it.
pub(crate) fn service_runs(dir: &Path) -> bool {
    online_lock(dir).is_ok_and(|l| l.is_none()) && service(dir).is_some()
}

/// This process is the service.
pub(crate) fn is_service(dir: &Path) -> bool {
    service(dir).is_some_and(|(pid, _)| pid as u32 == std::process::id())
}

/// Whether other machines can find the running service; None: nobody knows.
fn found(dir: &Path) -> Option<bool> {
    match std::fs::read_to_string(who(dir)).ok()?.split_whitespace().nth(3)? {
        FOUND => Some(true),
        HIDDEN => Some(false),
        _ => None,
    }
}

/// Of one length: a line in the file of the lock is written over the one before it.
const FOUND: &str = "found";
const HIDDEN: &str = "blind";

pub(crate) fn runtime() -> Result<tokio::runtime::Runtime, String> {
    tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())
}

/// Until it is told to stop. The programs it runs outlive it, and the next one takes them over.
fn serve() -> Result<(), String> {
    // Asked now: once the file is replaced, its name is not to be had any more.
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = config_dir();
    let until = Instant::now() + START_WAIT;
    let mut lock = loop {
        match online_lock(&dir)? {
            Some(lock) => break lock,
            // For as long as the window before it is still there.
            None if leaving(&dir) && Instant::now() < until => std::thread::sleep(Duration::from_millis(100)),
            None => return Err("Tether is already running on this machine.".into()),
        }
    };
    // Only the program without a window changes itself while it is the service.
    let changes = !cfg!(feature = "gui");
    if changes && update::service_begins(&exe) {
        return start_again(&exe, lock);
    }
    let mut say = |state: &str| {
        let line = format!("{} {state}\n", std::process::id());
        let _ = if cfg!(windows) { std::fs::write(who(&dir), line) } else { lock.rewind().and_then(|_| lock.write_all(line.as_bytes())) };
    };
    #[cfg(windows)]
    {
        let _ = std::fs::remove_file(dir.join(ASK));
        update::sweep(&exe);
    }
    say("starting");
    crate::talk::lists::watch();
    let follows = leaving(&dir);
    crate::talk::back::watch();
    let ptys = PtyManager::default();
    let back = keeper::claim(&ptys);
    // After a crash of the window its sessions wait for the next one, where the person sees them.
    if follows && back > 0 {
        crate::again::inherit(&ptys, crate::again::WINDOW);
    }
    // Before anybody can start a session here.
    if let Err(e) = crate::lent::open(&ptys, &dir, crate::lent::PLACE, &exe.to_string_lossy()) {
        eprintln!("sessions here cannot be in a room: {e}");
    }
    let on = match peer::start(&dir, Reach::Internet, me(), &ptys) {
        Ok(on) => on,
        Err(e) => {
            // What runs here does not end with it: the next one takes it over.
            if ptys.live_count() > 0 {
                keeper::leave(&ptys, &exe)?;
            }
            if changes && update::service_failed(&exe) {
                eprintln!("{e}");
                // What was in its way may pass, and the same program may get a second try.
                std::thread::sleep(Duration::from_secs(3));
                return start_again(&exe, lock);
            }
            return Err(e);
        }
    };
    // Only now: one that could not go online has not followed the window yet, and the next try does.
    let _ = std::fs::remove_file(dir.join(STANDS_IN));
    let hears = |news| match news {
        crate::again::News::Back(id) => println!("a session came back in terminal {id}"),
        crate::again::News::Carried(id) => println!("a session at its limit goes on in terminal {id}"),
        // It stands in the log already.
        crate::again::News::Lost(_) | crate::again::News::Stands => {}
        crate::again::News::Stuck(why) => eprintln!("a session at its limit could not go on by itself: {why}"),
    };
    crate::again::keep(ptys.clone(), crate::again::SERVICE, hears);
    crate::notes::watch(|| ());
    crate::ssh_back::keep(ptys.clone(), crate::ssh_back::SERVICE, hears);
    crate::over_ssh::keep(ptys.clone(), |id, why| {
        if let Some(why) = why {
            println!("the session in terminal {id} needs you: {why}");
        }
    });
    say("online again");
    crate::disk::watch();
    println!("tether {}: online as {} with {back} terminals from before", env!("CARGO_PKG_VERSION"), local_label());
    let (tell, told) = tokio::sync::oneshot::channel();
    if changes {
        let exe = exe.clone();
        std::thread::spawn(move || {
            keep_new(&exe);
            crate::moving::wait(Duration::from_secs(600));
            let _ = tell.send(());
        });
    }
    let watch = async {
        loop {
            // A short break is none.
            if tokio::time::timeout(SERVERS_WAIT, on.net.found(true)).await.is_ok() {
                say(&format!("online again {FOUND}"));
                on.net.found(false).await;
            } else {
                say(&format!("online again {HIDDEN}"));
                eprintln!("{CUT_OFF}");
                on.net.found(true).await;
            }
        }
    };
    let again = on.rt.block_on(async {
        tokio::select! {
            () = watch => false,
            again = stop_signal() => again,
            Ok(()) = told => true,
        }
    });
    if changes {
        update::service_stops();
    }
    crate::again::closing();
    // Whoever stops it waits longer than this.
    crate::moving::wait(Duration::from_secs(10));
    if ptys.live_count() > 0 {
        keeper::leave(&ptys, &exe)?;
    }
    on.rt.block_on(on.net.stop());
    if again { start_again(&exe, lock) } else { Ok(()) }
}

/// Starts the program that is in the place of this one now as the service.
fn start_again(exe: &Path, lock: File) -> Result<(), String> {
    println!("starting again as the program that is now in {}", exe.display());
    #[cfg(unix)]
    {
        // The same process with the new program: whoever watches over it notices nothing.
        let e = std::os::unix::process::CommandExt::exec(Command::new(exe).arg("serve"));
        drop(lock);
        Err(format!("{}: {e}", exe.display()))
    }
    #[cfg(windows)]
    {
        drop(lock);
        let mut cmd = Command::new(exe);
        cmd.args(["serve", "--log"]).current_dir(crate::util::home()).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        crate::os::spawn_free(&mut cmd).map(drop).map_err(|e| format!("{}: {e}", exe.display()))
    }
}

/// What another command asks of the service, on Windows, which has no signals.
#[cfg(windows)]
const ASK: &str = "online.ask";

/// Puts this program in the place of the one in `at`, and lets a service that runs from there
/// start again with it. For the installer.
#[cfg(windows)]
fn place(at: &Path) -> Result<(), String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(at).map_err(|e| format!("{}: {e}", at.display()))?;
    let to = at.join("tether.exe");
    update::replace_program(&me, &to)?;
    update::service_stays();
    println!("Installed tether {} in {}", update::HERE, at.display());
    let dir = config_dir();
    if online_lock(&dir)?.is_some() {
        return Ok(());
    }
    let Some((old, _)) = service(&dir) else { return Ok(()) };
    println!("Tether is online here. It stops for a moment; its terminals run on.");
    std::fs::write(dir.join(ASK), "again").map_err(|e| e.to_string())?;
    let until = Instant::now() + START_WAIT * 2;
    while Instant::now() < until {
        std::thread::sleep(Duration::from_millis(200));
        if service(&dir).is_some_and(|(pid, online)| online && pid != old) {
            println!("Online again. From now on it updates itself.");
            return Ok(());
        }
    }
    Err(format!("it is installed but not online yet. Start it with: {} serve", to.display()))
}

/// Returns once a newer version is in the place of `exe`.
fn keep_new(exe: &Path) {
    std::thread::sleep(update::FIRST_LOOK);
    let mut first = true;
    loop {
        let mut waits = None;
        let found = update::look();
        // Only now: one that is gone sooner each time would never get the version that mends it.
        if std::mem::take(&mut first) {
            update::service_stays();
        }
        match found {
            Ok(Some(new)) if !crate::settings::updates_alone() => {
                update::note_waiting(&new.version);
                waits = Some(new);
            }
            Ok(Some(new)) => match update::replace_service(&new, exe) {
                Ok(()) => return println!("updated to {}", new.version),
                Err(e) => eprintln!("the new version could not be put in place: {e}"),
            },
            Ok(None) => {}
            Err(e) => eprintln!("no look for a new version: {e}"),
        }
        let until = Instant::now() + update::LOOK_EVERY;
        // Allowed after all: at once, and not only at the next look.
        while Instant::now() < until && !(waits.is_some() && crate::settings::updates_alone()) {
            std::thread::sleep(Duration::from_secs(5));
        }
    }
}

fn update_now() -> Result<(), String> {
    #[cfg(all(windows, feature = "gui"))]
    return crate::word::update();
    #[cfg(not(all(windows, feature = "gui")))]
    update_program()
}

#[cfg(not(all(windows, feature = "gui")))]
fn update_program() -> Result<(), String> {
    if cfg!(feature = "gui") {
        return Err("the app updates itself; see Check for Updates in its menu.".into());
    }
    let Some(new) = update::look()? else {
        println!("tether {} is the newest version.", update::HERE);
        return Ok(());
    };
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    update::replace_service(&new, &exe)?;
    println!("Updated to {}.", new.version);
    let dir = config_dir();
    if online_lock(&dir)?.is_some() {
        return Ok(());
    }
    match service(&dir) {
        #[cfg(unix)]
        Some((pid, true)) if understands_again(&dir) => {
            // SAFETY: the pid was written by the process that holds the lock at this moment.
            unsafe { libc::kill(pid, libc::SIGUSR1) };
            println!("The service starts again with it. Its terminals run on.");
        }
        #[cfg(windows)]
        Some(_) => {
            std::fs::write(dir.join(ASK), "again").map_err(|e| e.to_string())?;
            println!("The service starts again with it. Its terminals run on.");
        }
        _ => println!("The running service still is the old version; it changes when it starts again."),
    }
    Ok(())
}

/// Services before 0.4 would end on the signal instead of starting again.
#[cfg(unix)]
fn understands_again(dir: &Path) -> bool {
    std::fs::read_to_string(dir.join("online.lock")).is_ok_and(|t| t.split_whitespace().nth(2) == Some("again"))
}

/// Resolves when this service has to end: true when it is to start again.
#[cfg(unix)]
async fn stop_signal() -> bool {
    use tokio::signal::unix::{signal, SignalKind};
    let on = |kind| signal(kind);
    let (Ok(mut term), Ok(mut int), Ok(mut usr)) = (on(SignalKind::terminate()), on(SignalKind::interrupt()), on(SignalKind::user_defined1())) else {
        return std::future::pending().await;
    };
    tokio::select! {
        _ = term.recv() => false,
        _ = int.recv() => false,
        _ = usr.recv() => true,
    }
}

#[cfg(windows)]
async fn stop_signal() -> bool {
    let ask = config_dir().join(ASK);
    let asked = async {
        loop {
            tokio::time::sleep(Duration::from_millis(500)).await;
            if let Ok(word) = std::fs::read_to_string(&ask) {
                // Empty: it is being written.
                if !word.is_empty() {
                    let _ = std::fs::remove_file(&ask);
                    return word.trim() == "again";
                }
            }
        }
    };
    tokio::select! {
        _ = tokio::signal::ctrl_c() => false,
        again = asked => again,
    }
}

/// Starts `tether serve` on its own, unless something is online already.
fn ensure_online(dir: &Path) -> Result<(), String> {
    if online_lock(dir)?.is_none() {
        // Where that is the window, a service follows it when it closes.
        if service(dir).is_none() {
            stand_in(dir);
        }
        return Ok(());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let log_path = dir.join("serve.log");
    let mut child = None;
    if !autostart::start(&exe) {
        let log = File::create(&log_path).map_err(|e| format!("{}: {e}", log_path.display()))?;
        let mut cmd = Command::new(&exe);
        cmd.arg("serve").stdin(Stdio::null()).stdout(log.try_clone().map_err(|e| e.to_string())?).stderr(log);
        cmd.current_dir(crate::util::home());
        // Out of this terminal's session: closing it must not end the service.
        child = Some(crate::os::spawn_free(&mut cmd).map_err(|e| format!("tether serve: {e}"))?);
    }
    let until = Instant::now() + START_WAIT;
    while Instant::now() < until {
        std::thread::sleep(Duration::from_millis(100));
        if service(dir).is_some_and(|(_, online)| online) {
            return Ok(());
        }
        if child.as_mut().is_some_and(|c| c.try_wait().ok().flatten().is_some()) {
            let said = std::fs::read_to_string(&log_path).unwrap_or_default();
            return Err(format!("the service could not start. {}", said.trim()));
        }
    }
    if child.is_none() && !cfg!(windows) {
        return Err("the service did not start in time. See: journalctl --user -u tether".into());
    }
    let said = std::fs::read_to_string(&log_path).unwrap_or_default();
    let last = said.lines().rev().find(|l| !l.trim().is_empty()).map(|l| format!("It said last: {} ", l.trim())).unwrap_or_default();
    Err(format!("the service did not start in time. {last}See {}", log_path.display()))
}

fn pair() -> Result<(), String> {
    let dir = config_dir();
    ensure_online(&dir)?;
    let door = Door { id: identity(&dir)?.public(), reach: Reach::Internet, me: me(), store: Arc::new(Store::open(&dir)?) };
    let code = Code::generate();
    let show = || {
        println!("\n  Pairing code:  {code}\n");
        println!("In Tether on your own computer choose \"Add a machine\" and type this code.");
        println!("Whoever types it can open terminals on this machine. It works once, for 10 minutes,");
        println!("and only while this command runs.\n");
    };
    let peer = runtime()?.block_on(door.offer(&code, CODE_VALID, show))?;
    // Again: a window may have taken the place of the service while the code was shown, and be closed by now.
    ensure_online(&dir).map_err(|e| format!("Paired with {}, but this machine is not online: {e}", peer.name))?;
    println!("Paired with {}. This machine stays online in the background.", peer.name);
    match autostart::when() {
        autostart::When::Never => println!("After a restart of this machine, start it again with: tether serve"),
        autostart::When::SignIn => println!(
            "After a restart this machine is only online once somebody signs in to Windows. To have it \
             start by itself, run these in a terminal of an administrator: tether uninstall, then install and pair again."
        ),
        autostart::When::Start => {}
    }
    if autostart::ends_with_login() {
        println!("{UNTIL_LOGOUT}");
    }
    Ok(())
}

const UNTIL_LOGOUT: &str = "\
But this machine ends it, and every session in it, when you log out. To let it stay, run once:
  sudo loginctl enable-linger \"$USER\"";

fn status() -> Result<(), String> {
    let dir = config_dir();
    let online = online_lock(&dir)?.is_none();
    let state = match online.then(|| found(&dir)) {
        None => "not running",
        Some(None) => "running",
        Some(Some(true)) => "online for paired machines",
        Some(Some(false)) => "running, but other machines cannot find it",
    };
    println!("{}: {state}", local_label());
    if online && found(&dir) == Some(false) {
        println!("{CUT_OFF}");
    }
    if online && autostart::ends_with_login() {
        println!("{UNTIL_LOGOUT}");
    }
    if let Some(new) = update::waiting() {
        println!("Tether {} is there, this is {}. Change to it with: tether update", crate::unseen::visible(&new), update::HERE);
    }
    let peers = Store::open(&dir)?.all();
    if peers.is_empty() {
        println!("Not paired with any machine. Start with: tether pair");
    }
    for p in peers {
        let how = match (p.controls_me, p.i_control) {
            (true, true) => "both ways",
            (true, false) => "it controls this machine",
            (false, true) => "this machine controls it",
            (false, false) => "no control",
        };
        println!("  {}  ({how}, key {})", p.name, p.id.fmt_short());
    }
    Ok(())
}

/// Stops the service for good and returns the lock it held.
fn take_offline(dir: &Path) -> Result<File, String> {
    autostart::remove();
    stop_service(dir)
}

/// Stops the service and returns the lock it held. Its terminals wait for the next Tether. It
/// still comes back when the machine starts.
pub(crate) fn stop_service(dir: &Path) -> Result<File, String> {
    const STEP: Duration = Duration::from_millis(100);
    let begun = Instant::now();
    let pid = loop {
        if let Some(lock) = online_lock(dir)? {
            return Ok(lock);
        }
        match service(dir) {
            // One that only starts has taken its terminals already, and could not pass them on.
            Some((pid, online)) if online || begun.elapsed() > START_WAIT => break pid,
            Some(_) => {}
            // For a moment it holds the lock and has not said yet who it is.
            None if begun.elapsed() < Duration::from_secs(1) => {}
            None => return Err("Another Tether is online on this machine, most likely its window. Close it and try again.".into()),
        }
        std::thread::sleep(STEP);
    };
    #[cfg(unix)]
    // SAFETY: the pid was written by the process that holds the lock at this moment.
    unsafe {
        libc::kill(pid, libc::SIGTERM);
    }
    #[cfg(windows)]
    std::fs::write(dir.join(ASK), "stop").map_err(|e| e.to_string())?;
    for _ in 0..150 {
        std::thread::sleep(STEP);
        if let Some(lock) = online_lock(dir)? {
            return Ok(lock);
        }
    }
    Err(format!("the service (pid {pid}) does not stop"))
}

/// Lets the paired machines know that this one is gone. Returns the names of those not reached.
async fn tell_peers(dir: &Path, peers: &[Peer]) -> Result<Vec<String>, String> {
    let store = Arc::new(Store::open(dir)?);
    let net = Net::start(identity(dir)?, Reach::Internet, me(), store, Arc::new(Silent)).await?;
    let mut away = Vec::new();
    for p in peers {
        if !net.unpair(p.id).await.unwrap_or(false) {
            away.push(p.name.clone());
        }
    }
    net.stop().await;
    Ok(away)
}

/// `tether --gone`: Windows removes the app. Its uninstaller has asked and closed it. An exit code
/// is all that is said: there is no screen for more.
#[cfg(all(windows, feature = "gui"))]
pub fn gone() -> i32 {
    let local = dirs::data_local_dir().unwrap_or_default();
    // The programs that updates have moved away lie beside the app. One in use goes with what uses it.
    let sweep = |tries: u32| (0..tries).any(|_| update::sweep(&local.join("Tether").join("tether.exe")) || { std::thread::sleep(Duration::from_millis(250)); false });
    // The version without a window has the same settings and the same terminals. It stays.
    if local.join("Programs").join("Tether").join("tether.exe").exists() {
        sweep(1);
        return 0;
    }
    autostart::remove();
    let left = clean(&config_dir(), &fsops::cache_dir());
    left | i32::from(!sweep(40))
}

/// As `uninstall`, without a question, and so with less: accounts stay signed in, and what moved
/// projects were before stays.
#[cfg(any(all(windows, feature = "gui"), test))]
fn clean(dir: &Path, copies: &Path) -> i32 {
    // Something still runs with these files.
    let Ok(lock) = stop_service(dir) else { return 1 };
    crate::hold::end_all(dir);
    let peers = Store::open(dir).map(|s| s.all()).unwrap_or_default();
    if let (false, Ok(rt)) = (peers.is_empty(), runtime()) {
        // Who cannot be reached is not waited for: somebody looks at an uninstaller.
        let _ = rt.block_on(async { tokio::time::timeout(TELL_WITHIN, tell_peers(dir, &peers)).await });
        rt.shutdown_background();
    }
    drop(lock);
    // The program of a terminal that has just ended cannot be deleted for a moment.
    let holders = dir.join("hold");
    for _ in 0..20 {
        if std::fs::remove_dir_all(&holders).is_ok() || !holders.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    let left = delete_files(dir, &["plain"]);
    i32::from(fsops::delete_copies(copies).is_err() || !left.is_empty())
}

/// What the window keeps by itself, under the name of the app: drafts of open tabs, and sign-ins on
/// web pages. It is only named, never deleted. `roots`: where a system puts such folders.
fn of_the_window(roots: &[Option<PathBuf>]) -> Option<String> {
    let mut there: Vec<String> =
        roots.iter().flatten().map(|d| d.join("dev.tether.app")).filter(|d| d.is_dir()).map(|d| d.display().to_string()).collect();
    there.dedup();
    (!there.is_empty()).then(|| format!("What Tether's window kept stays too, also drafts and sign-ins on web pages: {}", there.join(", ")))
}

/// What has happened when an account that came in between cannot be signed out.
const ENDED: &str = "Tether's terminals have ended, and it does not start by itself any more. Its files are still here.";

/// Signs out the accounts that came in through Tether. An error leaves its notes, or it could not try again;
/// `so_far` says what has happened to the rest.
fn sign_out(keep_logins: bool, so_far: &str) -> Result<(), String> {
    let failed = |e: String| format!("the accounts could not be signed out: {e}. {so_far}");
    let added = if keep_logins { 0 } else { profiles::added_here().map_err(failed)? };
    if added == 0 {
        return Ok(());
    }
    let left = profiles::sign_out_added("local").map_err(failed)?;
    if !left.is_empty() {
        return Err(format!("still signed in: {}. {so_far} Try again, or leave them signed in with: tether uninstall --keep-logins", left.join(", ")));
    }
    println!("Claude accounts signed out: {added}.");
    Ok(())
}

/// Everything Tether put on this machine. Claude Code, its sessions and its settings stay.
fn uninstall(yes: bool, keep_logins: bool) -> Result<(), String> {
    let dir = config_dir();
    let peers = Store::open(&dir)?.all();
    println!("This ends every terminal Tether runs here and its {} pairings, and deletes Tether and its files.", peers.len());
    let added = if keep_logins { 0 } else { profiles::added_here()? };
    if added > 0 {
        println!("Claude accounts signed in here through Tether are signed out: {added}.");
    }
    println!("Claude Code and its sessions stay.");
    let webkit = cfg!(target_os = "macos").then(|| Path::new(&crate::util::home()).join("Library/WebKit"));
    if let Some(says) = of_the_window(&[webkit, dirs::data_local_dir(), dirs::data_dir()]) {
        println!("{says}");
    }
    if !yes {
        if !std::io::stdin().is_terminal() {
            return Err("Nothing was changed. To confirm, run: tether uninstall --yes".into());
        }
        print!("Go on? [y/N] ");
        let _ = std::io::stdout().flush();
        let mut answer = String::new();
        std::io::stdin().read_line(&mut answer).map_err(|e| e.to_string())?;
        if !matches!(answer.trim(), "y" | "Y" | "yes") {
            println!("Nothing was changed.");
            return Ok(());
        }
    }
    // Its files are in use, and its terminals would run on without anybody who finds them.
    let window = window_lock(&dir)?.ok_or("Tether's window is open on this machine. Quit it first. Nothing was changed.")?;
    if std::env::var_os(crate::ask::TAB).is_some() {
        drop(window);
        return uninstall_from_outside(&dir, keep_logins);
    }
    // First of all: when it does not work, everything still runs.
    sign_out(keep_logins, "Nothing was ended or deleted.")?;
    let lock = take_offline(&dir)?;
    let ptys = PtyManager::default();
    let ended = keeper::claim(&ptys);
    if ended > 0 {
        ptys.kill_all();
        // The last word to a program that ignores the first one is said a moment later.
        std::thread::sleep(ENDING);
        println!("Ended {ended} terminals.");
    }
    // One may have gone through since.
    sign_out(keep_logins, ENDED)?;
    // Something is left for the person to do.
    let mut by_hand = !peers.is_empty();
    if by_hand {
        match runtime()?.block_on(tell_peers(&dir, &peers)) {
            Ok(away) if away.is_empty() => {
                by_hand = false;
                println!("The paired machines know.");
            }
            Ok(away) => println!("Not reached: {}. Remove this machine there by hand.", away.join(", ")),
            Err(e) => println!("The paired machines could not be told: {e}. Remove this machine there by hand."),
        }
    }
    drop((lock, window));
    // What another process says is only to be read in its log. That goes when all is done.
    let apart = std::env::var_os(APART).is_some();
    let mut left = delete_files(&dir, if apart { &[LOG] } else { &[] });
    if let Err(e) = fsops::delete_copies(&fsops::cache_dir()) {
        left.push(format!("{}: {e}", fsops::cache_dir().display()));
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    if cfg!(target_os = "macos") {
        for link in crate::link::remove(Path::new(&crate::util::home()), &exe) {
            match link {
                Ok(at) => println!("The link {} is gone.", at.display()),
                Err(e) => left.push(e),
            }
        }
    }
    if cfg!(feature = "gui") {
        by_hand = true;
        println!("Now delete the app itself: {}", exe.display());
    } else if let Err(e) = delete_program(&exe) {
        left.push(format!("{}: {e}", exe.display()));
    }
    if left.is_empty() {
        println!("Tether is gone from this machine.");
        if apart && !by_hand {
            delete_files(&dir, &[]);
        }
        return Ok(());
    }
    Err(format!("could not delete:\n  {}", left.join("\n  ")))
}

/// Where the process below writes, in the folder of the settings.
const LOG: &str = "uninstall.log";
/// Set for that process.
const APART: &str = "TETHER_UNINSTALL_APART";

/// This was typed in a terminal of Tether, which ends too, and with it every command in it. So
/// another process goes on.
fn uninstall_from_outside(dir: &Path, keep_logins: bool) -> Result<(), String> {
    let path = dir.join(LOG);
    let failed = |e: std::io::Error| format!("{}: {e}", path.display());
    let log = File::create(&path).map_err(failed)?;
    let mut cmd = Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
    cmd.args(["uninstall", "--yes"]).args(keep_logins.then_some("--keep-logins")).env_remove(crate::ask::TAB).env(APART, "1");
    cmd.current_dir(crate::util::home()).stdin(Stdio::null()).stdout(log.try_clone().map_err(failed)?).stderr(log);
    crate::os::spawn_free(&mut cmd).map_err(failed)?;
    println!("This terminal ends with the others, and the rest goes on without it. What cannot be done, or is left to you, is then in {}. When that file is gone, all is done.", path.display());
    Ok(())
}

#[cfg(unix)]
fn delete_program(exe: &Path) -> std::io::Result<()> {
    std::fs::remove_file(exe)
}

/// A program cannot delete itself on Windows: a moment after its end something else does. Then
/// the folder, when it is empty, and its place in the PATH.
#[cfg(windows)]
fn delete_program(exe: &Path) -> std::io::Result<()> {
    const AFTER: &str = r#"
$e = $env:TETHER_GONE; $d = Split-Path $e
Wait-Process -Id $env:TETHER_PID -Timeout 30 -ErrorAction SilentlyContinue
foreach ($i in 1..50) { Remove-Item -LiteralPath $e -Force -ErrorAction SilentlyContinue; if (-not (Test-Path -LiteralPath $e)) { break }; Start-Sleep -Milliseconds 200 }
Get-ChildItem -LiteralPath $d -Filter '.tether.*' -Force | Remove-Item -Force -ErrorAction SilentlyContinue
if (-not (Get-ChildItem -LiteralPath $d -Force)) {
  Remove-Item -LiteralPath $d
  $k = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
  $p = [string]$k.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
  $n = ($p -split ';' | Where-Object { $_ -and $_ -ne $d }) -join ';'
  if ($n -ne $p) { $k.SetValue('Path', $n, 'ExpandString') }
}"#;
    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", AFTER]);
    cmd.env_remove("PSModulePath").env("TETHER_GONE", exe).env("TETHER_PID", std::process::id().to_string()).current_dir(crate::util::home());
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    crate::os::spawn_free(&mut cmd).map(drop)
}

/// Only what Tether writes, and the folder when that was all: it may be one the person chose.
/// A file of ours in `keep` stays, and a folder when something is in it.
fn delete_files(dir: &Path, keep: &[&str]) -> Vec<String> {
    let ours = |n: &str| {
        ["config", "identity", "peers", "far-terminals", "window", "guide", "ask", "room", "rooms", "lent", "moved", "telegram", "shelf", "news", "running", "running-service", "running-ssh", "running-ssh-service", "own-settings", "settings-from-afar", "drafts"].iter().any(|b| n.strip_prefix(b).is_some_and(|r| r.starts_with('.')))
            || ["online.lock", "online.txt", "online.ask", "serve.log", LOG, "autostart.txt", "new-version.txt"].contains(&n)
            || (n.starts_with("keep-") && (n.ends_with(".sock") || n.ends_with(".json") || n.ends_with(".part")))
    };
    let mut left = crate::talk::lists::delete_given(dir);
    let _ = std::fs::remove_dir_all(dir.join("update"));
    // What sessions of a room asked through, the copies from before going back, what was on its way in a move, and
    // what moves kept.
    for d in [crate::lent::PLACE, crate::lent::ALONE, crate::limits::PLACE, crate::persona::PLACE, crate::room::FOLDER, crate::talk::back::FOLDER, "moving", "plain"] {
        if keep.contains(&d) {
            let _ = std::fs::remove_dir(dir.join(d));
            continue;
        }
        match std::fs::remove_dir_all(dir.join(d)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => left.push(format!("{}: {e}", dir.join(d).display())),
            _ => {}
        }
    }
    if cfg!(windows) {
        let _ = std::fs::remove_dir_all(dir.join("hold"));
    }
    for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = f.file_name().to_string_lossy().into_owned();
        if ours(&name) && !keep.contains(&name.as_str()) {
            if let Err(e) = std::fs::remove_file(f.path()) {
                left.push(format!("{}: {e}", f.path().display()));
            }
        }
    }
    let _ = std::fs::remove_dir(dir);
    left
}

pub(crate) fn find(store: &Store, name: &str) -> Result<Peer, String> {
    let mut found = store.all().into_iter().filter(|p| p.name == name || p.id.fmt_short().to_string() == name);
    match (found.next(), found.next()) {
        (None, _) => Err(format!("no paired machine is called {name}")),
        (Some(one), None) => Ok(one),
        _ => Err(format!("several machines are called {name}; use the key that `tether status` shows")),
    }
}

fn remove(name: &str) -> Result<(), String> {
    let store = Store::open(&config_dir())?;
    let peer = find(&store, name)?;
    store.remove(&peer.id)?;
    println!("{} is no longer paired. If it still lists this machine, remove it there too.", peer.name);
    Ok(())
}

/// Answers nobody: for a command that only asks.
struct Silent;

impl Service for Silent {
    fn call(&self, _: &iroh::EndpointId, _: &str, _: Value) -> Result<Value, String> {
        Err("This machine is not online.".into())
    }
}

/// Online for one command, which only asks. The caller holds the lock.
pub(crate) async fn silent(dir: &Path, store: Arc<Store>) -> Result<Arc<Net>, String> {
    Net::start(identity(dir)?, Reach::Internet, me(), store, Arc::new(Silent)).await
}

fn join(code: &str) -> Result<(), String> {
    let code = Code::parse(code)?;
    let dir = config_dir();
    // Only one process may use this machine's key at a time.
    match online_lock(&dir)? {
        Some(_held) => runtime()?.block_on(async {
            let net = silent(&dir, Arc::new(Store::open(&dir)?)).await?;
            let joined = peer::join::Joined::default();
            let found = joined.find(&net, &code).await?;
            if said_yes(&found).await? {
                joined.agree(&net).await?;
                paired(&found);
            }
            net.stop().await;
            Ok(())
        }),
        // It stays online and does it: this may be typed in one of its own terminals.
        None if service(&dir).is_some() => {
            let found = peer::join::through_service(&dir, Some(&code))?;
            if runtime()?.block_on(said_yes(&found))? {
                paired(&peer::join::through_service(&dir, None)?);
            }
            Ok(())
        }
        None => Err("Tether's window is open on this machine. Type the code there: Devices, Add a machine.".into()),
    }
}

fn paired(with: &peer::join::Found) {
    println!("Paired with {}.{}", with.name, if with.keeps { " It keeps control of this machine." } else { "" });
}

async fn said_yes(found: &peer::join::Found) -> Result<bool, String> {
    println!("Found {}. Control it from this machine? [y/N]", found.name);
    let (tell, told) = tokio::sync::oneshot::channel();
    // Waited for on a thread of its own, which may be left behind: the connection must not stand still.
    std::thread::spawn(move || {
        let mut answer = String::new();
        let _ = tell.send(std::io::stdin().read_line(&mut answer).map(|_| answer));
    });
    // By then the code has expired.
    let answer = tokio::time::timeout(CODE_VALID, told).await.map_err(|_| "Nobody answered. Nothing was changed.")?;
    let answer = answer.map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
    let yes = matches!(answer.trim(), "y" | "Y" | "yes");
    if !yes {
        println!("Nothing was changed.");
    }
    Ok(yes)
}

fn check(only: Option<&str>) -> Result<(), String> {
    println!("Checking. This can take a minute.\n");
    let lines = peer::check::all(only)?;
    print!("{}", peer::check::as_text(&lines));
    // It has been said.
    if lines.iter().any(|l| l.ok == Some(false)) { Err(String::new()) } else { Ok(()) }
}

/// Here while the window has the place of the service, also over a restart or a crash of the
/// window. The service deletes it when it is back.
const STANDS_IN: &str = "window.service";
/// In that file: the window is on its way out, and the service follows it.
const LEAVING: &str = "leaving";

pub(crate) fn stand_in(dir: &Path) {
    if let Err(e) = peer::store::write_private(&dir.join(STANDS_IN), b"") {
        eprintln!("the service may not come back after this window: {e}");
    }
}

pub(crate) fn stands_in(dir: &Path) -> bool {
    dir.join(STANDS_IN).exists()
}

fn leaving(dir: &Path) -> bool {
    std::fs::read_to_string(dir.join(STANDS_IN)).is_ok_and(|t| t == LEAVING)
}

/// Whether paired machines reach this one through a service again when the window ends: where the
/// window has the place of one, or is `online` on a machine that starts one.
pub fn comes_back(dir: &Path, online: bool) -> bool {
    let controlled = Store::open(dir).is_ok_and(|s| s.all().iter().any(|p| p.controls_me));
    controlled && (stands_in(dir) || online && autostart::when() != autostart::When::Never)
}

/// Starts the service, which waits until this window is gone.
pub fn give_back() {
    if let Err(e) = peer::store::write_private(&config_dir().join(STANDS_IN), LEAVING.as_bytes()) {
        eprintln!("the service: {e}");
    }
    if autostart::again() {
        return;
    }
    let Ok(exe) = std::env::current_exe().map_err(|e| eprintln!("the service: {e}")) else { return };
    let mut cmd = Command::new(&exe);
    cmd.args(if cfg!(windows) { ["serve", "--log"].as_slice() } else { &["serve"] });
    cmd.current_dir(crate::util::home()).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    if let Err(e) = crate::os::spawn_free(&mut cmd) {
        eprintln!("the service does not come back: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uninstall_deletes_only_what_tether_wrote() {
        let dir = std::env::temp_dir().join(format!("tether-uninstall-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for f in ["config.json", "identity.key", "peers.json", "peers.tmp-7", "online.lock", "keep-1.sock", "ask.json", "room.json", "rooms.json", "rooms.damaged", "lent.json", "moved.json", "telegram.json", "telegram.sent.json", "shelf.json", "shelf.damaged", "news.json", "news.lock", crate::again::WINDOW, crate::again::SERVICE, crate::ssh_back::WINDOW, crate::ssh_back::SERVICE, "running.tmp-7", "own-settings.json", "own-settings.lock", "own-settings.json.bad-7", "settings-from-afar.json", crate::talk::left::FILE, "new-version.txt", "window.lock", "uninstall.log", "notes.txt", "own-notes.json", "configs"] {
            std::fs::write(dir.join(f), "x").unwrap();
        }
        for d in ["lent", "alone", "limits", "persona/home", "rooms", "went-back/0", "moving/x", "plain/y"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
            std::fs::write(dir.join(d).join("ask.json"), "x").unwrap();
        }
        // What was given to sessions, and beside it what somebody else has put there.
        for f in ["pictures/0123456789abcdef01234567.png", "files/0123456789abcdef01234567/notes.txt", "files/of-the-person.txt"] {
            std::fs::create_dir_all(dir.join(f).parent().unwrap()).unwrap();
            std::fs::write(dir.join(f), "x").unwrap();
        }
        assert!(delete_files(&dir, &["plain", LOG]).is_empty());
        assert!(!dir.join("pictures").exists());
        assert_eq!(std::fs::read_dir(dir.join("files")).unwrap().map(|f| f.unwrap().file_name()).collect::<Vec<_>>(), ["of-the-person.txt"]);
        std::fs::remove_dir_all(dir.join("files")).unwrap();
        assert!(dir.join("plain/y/ask.json").exists() && !dir.join("moving").exists() && !dir.join("went-back").exists());
        assert!(dir.join(LOG).exists() && !dir.join("config.json").exists());
        assert!(delete_files(&dir, &[]).is_empty());
        let mut stay: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
        stay.sort();
        assert_eq!(stay, ["configs", "notes.txt", "own-notes.json"]);
        for f in stay {
            std::fs::remove_file(dir.join(f)).unwrap();
        }
        std::fs::create_dir_all(dir.join("plain")).unwrap();
        delete_files(&dir, &["plain"]);
        assert!(!dir.exists(), "an empty one is not worth keeping");
    }

    #[test]
    fn uninstall_names_what_the_window_kept() {
        let dir = std::env::temp_dir().join(format!("tether-window-kept-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Two of the places are one on some systems.
        let roots = [None, Some(dir.clone()), Some(dir.clone())];
        assert_eq!(of_the_window(&roots), None);
        let own = dir.join("dev.tether.app");
        std::fs::create_dir_all(&own).unwrap();
        let says = of_the_window(&roots).unwrap();
        assert_eq!(says.matches(&own.display().to_string()).count(), 1, "{says}");
        assert!(own.is_dir());
        assert!(include_str!("../tauri.conf.json").contains(r#""identifier": "dev.tether.app""#));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Signing out can fail, without a network for one. Then nothing may have ended, or it must be said.
    #[test]
    fn uninstall_signs_out_before_anything_ends() {
        let all = include_str!("cli.rs");
        let from = &all[all.find("\nfn uninstall(").unwrap()..];
        let steps = ["sign_out(keep_logins, \"Nothing was", "take_offline(&dir)?", "ptys.kill_all()", "sign_out(keep_logins, ENDED)", "delete_files("].map(|s| from.find(s).unwrap_or_else(|| panic!("no step {s}")));
        assert!(steps.is_sorted(), "{steps:?}");
        assert!(ENDED.contains("have ended") && ENDED.contains("still here"));
    }

    /// What the uninstaller of Windows does, with a terminal that still runs.
    #[test]
    fn a_removed_app_leaves_only_what_moves_replaced() {
        let at = crate::machines::tests::temp_dir("gone");
        let (dir, copies) = (at.join("tether"), at.join("app"));
        for f in ["tether/config.json", "tether/window.json", "tether/hold/holder-1.exe", "tether/plain/x/y", "app/files/box/a", "app/tether.exe"] {
            std::fs::create_dir_all(at.join(f).parent().unwrap()).unwrap();
            std::fs::write(at.join(f), "{}").unwrap();
        }
        // While a Tether has them, its files stay.
        let lock = online_lock(&dir).unwrap().unwrap();
        assert_eq!(clean(&dir, &copies), 1);
        assert!(dir.join("config.json").exists() && copies.join("files").exists());
        drop(lock);
        let pid = crate::hold::tests::left_in(&dir);
        assert!(crate::os::alive(pid));
        // A program that another test starts at this moment has the lock too, until it runs.
        let done = (0..20).any(|_| clean(&dir, &copies) == 0 || { std::thread::sleep(Duration::from_millis(100)); false });
        assert!(done);
        assert!((0..100).any(|_| { std::thread::sleep(Duration::from_millis(50)); !crate::os::alive(pid) }), "the terminal runs on");
        let names = |d: &Path| std::fs::read_dir(d).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect::<Vec<_>>();
        assert_eq!((names(&dir), names(&copies)), (vec!["plain".to_string()], vec!["tether.exe".to_string()]));
        assert!(dir.join("plain/x/y").exists());
        std::fs::remove_dir_all(&at).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn the_lock_says_who_holds_it() {
        let dir = std::env::temp_dir().join(format!("tether-lock-{}", std::process::id()));
        let mut lock = online_lock(&dir).unwrap().unwrap();
        writeln!(lock, "4242 online").unwrap();
        assert!(online_lock(&dir).unwrap().is_none());
        assert_eq!(service(&dir), Some((4242, true)));
        assert_eq!(found(&dir), None);
        for (word, is) in [(FOUND, true), (HIDDEN, false), (FOUND, true)] {
            std::fs::write(who(&dir), format!("4242 online again {word}\n")).unwrap();
            assert_eq!((service(&dir), found(&dir)), (Some((4242, true)), Some(is)));
        }
        assert_eq!(FOUND.len(), HIDDEN.len());
        drop(lock);
        // The next one, a window say, does not pass for that service.
        // A program that another test starts at this moment has the old lock too, until it runs.
        let _next = (0..100).find_map(|_| {
            std::thread::sleep(Duration::from_millis(20));
            online_lock(&dir).unwrap()
        });
        assert!(_next.is_some());
        assert_eq!(service(&dir), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_window_in_the_place_of_the_service_gives_it_back_also_after_a_restart() {
        let dir = crate::machines::tests::temp_dir("stands-in");
        stand_in(&dir);
        assert!(!comes_back(&dir, true), "nobody controls this machine");
        let id = identity(&dir).unwrap().public();
        Store::open(&dir).unwrap().put(Peer { id, name: "mac".into(), server: false, controls_me: true, i_control: false }).unwrap();
        // Only the file says so: the process that wrote it may be gone.
        assert!(comes_back(&dir, true) && comes_back(&dir, false));
        assert!(!leaving(&dir), "a service that is started now does not wait for it");
        std::fs::write(dir.join(STANDS_IN), LEAVING).unwrap();
        assert!(leaving(&dir) && stands_in(&dir));
        assert!(delete_files(&dir, &[]).is_empty());
        assert!(!stands_in(&dir) && !comes_back(&dir, false));
    }

    #[test]
    fn a_window_that_is_online_is_followed_by_the_service_that_a_pairing_promises() {
        let dir = crate::machines::tests::temp_dir("follows");
        let mut lock = online_lock(&dir).unwrap().unwrap();
        ensure_online(&dir).unwrap();
        assert!(stands_in(&dir) && !leaving(&dir) && !service_runs(&dir));
        std::fs::remove_file(dir.join(STANDS_IN)).unwrap();
        let line = format!("{} online again\n", std::process::id());
        if cfg!(windows) { std::fs::write(who(&dir), line).unwrap() } else { lock.write_all(line.as_bytes()).unwrap() }
        ensure_online(&dir).unwrap();
        assert!(!stands_in(&dir) && service_runs(&dir), "a service follows nobody");
    }

    /// As when a window takes the place of the service.
    #[cfg(unix)]
    #[test]
    fn the_service_is_only_stopped_once_it_can_pass_its_terminals_on() {
        use std::os::unix::process::ExitStatusExt;
        let dir = std::env::temp_dir().join(format!("tether-stop-{}", std::process::id()));
        let lock = online_lock(&dir).unwrap().unwrap();
        let e = stop_service(&dir).unwrap_err();
        assert!(e.contains("most likely its window"), "{e}");

        let mut child = Command::new("/bin/sleep").arg("60").spawn().unwrap();
        std::fs::write(who(&dir), format!("{} starting\n", child.id())).unwrap();
        let (d, pid) = (dir.clone(), child.id());
        let t0 = Instant::now();
        let held = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(600));
            let early = child.try_wait().unwrap();
            std::fs::write(who(&d), format!("{pid} online again\n")).unwrap();
            let end = child.wait().unwrap();
            drop(lock);
            (early.is_none(), end.signal())
        });
        let next = stop_service(&dir).unwrap();
        assert!(t0.elapsed() >= Duration::from_millis(600));
        assert_eq!(held.join().unwrap(), (true, Some(libc::SIGTERM)));
        assert_eq!(service(&dir), None, "whoever has the lock now is not the service");
        assert!(!is_service(&dir));
        drop(next);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
