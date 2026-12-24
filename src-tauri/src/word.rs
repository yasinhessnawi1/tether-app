//! `tether` in a terminal, for the app on Windows.
//!
//! A terminal does not wait for a program that has a window. It waits for a batch file, and that
//! waits for the program: so a small one, in a folder of its own, goes on the person's PATH.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::update;

const BATCH: &str = "@echo off\r\nif \"%~1\"==\"\" (start \"\" \"%~dp0..\\tether.exe\" & exit /b)\r\n\"%~dp0..\\tether.exe\" %*\r\n";
/// Names like %USERPROFILE% stay names. The last line tells the programs that are open.
const PATH: &str = r#"
$d = $env:TETHER_WORD
$k = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
$p = [string]$k.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
$n = @($p -split ';' | Where-Object { $_ -and $_ -ne $d })
if ($env:TETHER_WORD_ON -eq '1') { $n += $d }
$n = $n -join ';'
if ($n -ne $p) { $k.SetValue('Path', $n, 'ExpandString') }
$k.Close()
[Environment]::SetEnvironmentVariable('TETHER_NOTHING', $null, 'User')"#;

fn place(exe: &Path) -> PathBuf {
    exe.with_file_name("bin")
}

fn on_path(dir: &Path, on: bool) -> Result<(), String> {
    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", PATH]).env_remove("PSModulePath");
    cmd.env("TETHER_WORD", dir).env("TETHER_WORD_ON", if on { "1" } else { "0" });
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let done = crate::os::spawn_free(&mut cmd).and_then(|mut c| c.wait()).map_err(|e| e.to_string())?;
    done.success().then_some(()).ok_or_else(|| "the PATH was not changed".into())
}

/// Once: who takes it off the PATH again does not want it there.
pub fn add(exe: &Path) -> Result<(), String> {
    let dir = place(exe);
    let file = dir.join("tether.cmd");
    if file.exists() {
        return Ok(());
    }
    on_path(&dir, true)?;
    std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&file, BATCH)).map_err(|e| format!("{}: {e}", file.display()))
}

/// `tether --no-word`: the uninstaller asks for it.
pub fn remove() -> i32 {
    let Ok(exe) = std::env::current_exe() else { return 1 };
    let dir = place(&exe);
    let _ = std::fs::remove_file(dir.join("tether.cmd"));
    let _ = std::fs::remove_dir(&dir);
    i32::from(on_path(&dir, false).is_err())
}

fn ask() -> PathBuf {
    update::dir().join("ask")
}

fn answer() -> PathBuf {
    update::dir().join("answer")
}

/// Waits for the next look: until `every` has passed, or somebody typed `tether update`.
/// True: somebody asked.
pub fn wait(every: Duration) -> bool {
    let until = Instant::now() + every;
    while Instant::now() < until {
        if std::fs::remove_file(ask()).is_ok() {
            return true;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    false
}

/// What the open app found, for the one who asked.
pub fn say(found: &Result<Option<update::Ready>, String>) {
    let text = match found {
        Ok(Some(new)) => format!("Tether {} is ready. Click Restart in Tether, or leave it: it changes by itself while you are away.", new.version),
        Ok(None) => format!("Tether {} is the newest version.", update::HERE),
        Err(e) => format!("Could not look for a new version: {e}"),
    };
    // Whole or not there: the other one reads it as soon as it is.
    let part = answer().with_extension("part");
    let _ = std::fs::write(&part, text).and_then(|()| std::fs::rename(&part, answer()));
}

/// `tether update`: the open app looks, else this program does and takes the app's place.
pub fn update() -> Result<(), String> {
    let app = update::installed_app().ok_or("this Tether is not an installed app")?;
    std::fs::create_dir_all(update::dir()).map_err(|e| e.to_string())?;
    let file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(crate::machines::config_dir().join("window.lock")).map_err(|e| e.to_string())?;
    if file.try_lock().is_ok() {
        let Some(new) = update::look()? else {
            println!("Tether {} is the newest version.", update::HERE);
            return Ok(());
        };
        update::replace_program(&new.path, &app)?;
        println!("Updated to {}.", new.version);
        return Ok(());
    }
    let _ = std::fs::remove_file(answer());
    std::fs::write(ask(), "").map_err(|e| e.to_string())?;
    print!("Tether is open and looks for a new version...");
    let _ = std::io::stdout().flush();
    let until = Instant::now() + Duration::from_secs(300);
    while Instant::now() < until {
        std::thread::sleep(Duration::from_millis(300));
        if let Ok(text) = std::fs::read_to_string(answer()) {
            let _ = std::fs::remove_file(answer());
            println!("\n{text}");
            return Ok(());
        }
    }
    println!();
    let _ = std::fs::remove_file(ask());
    Err("the open Tether did not answer. Look in its menu, under Check for Updates.".into())
}
