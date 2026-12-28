//! Online again after a restart of the machine, where systemd
//! or Windows can do that. Elsewhere (a container, say) the service only runs until the machine stops.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const UNIT: &str = "tether.service";

fn unit_path() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("systemd/user").join(UNIT))
}

/// When the service comes back after a restart of the machine.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum When {
    Never,
    /// Once this person signs in.
    SignIn,
    Start,
}

pub fn when() -> When {
    if cfg!(windows) {
        return windows::when();
    }
    if installed() && unit_path().is_some_and(|p| p.with_file_name("default.target.wants").join(UNIT).symlink_metadata().is_ok()) { When::Start } else { When::Never }
}

/// Whether systemd took the service over from here. With files of its own somewhere else this is a
/// test, and the service in systemd is the machine's.
fn installed() -> bool {
    cfg!(target_os = "linux") && std::env::var_os("TETHER_CONFIG_DIR").is_none() && unit_path().is_some_and(|p| p.exists())
}

/// Whether systemd ends the service, and all that runs in it, when this person logs out: the machine
/// did not allow it to stay.
pub fn ends_with_login() -> bool {
    if !installed() {
        return false;
    }
    // SAFETY: only asks for a number.
    #[cfg(unix)]
    let me = unsafe { libc::geteuid() }.to_string();
    #[cfg(not(unix))]
    let me = String::new();
    let mut cmd = Command::new("loginctl");
    cmd.args(["show-user", &me, "--property=Linger"]).stdin(Stdio::null()).stderr(Stdio::null());
    cmd.output().is_ok_and(|o| o.stdout.trim_ascii() == b"Linger=no")
}

fn systemctl(args: &[&str]) -> bool {
    let mut cmd = Command::new("systemctl");
    cmd.arg("--user").args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    cmd.status().is_ok_and(|s| s.success())
}

fn unit(exe: &Path) -> String {
    let exe = exe.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"").replace('%', "%%").replace('$', "$$");
    // KillMode: the programs in its terminals outlive the service, and the next one takes them over.
    format!(
        "[Unit]\nDescription=Tether, online for paired machines\n\n[Service]\nExecStart=\"{exe}\" serve\n\
         Restart=on-failure\nRestartSec=5\nKillMode=process\n\n[Install]\nWantedBy=default.target\n"
    )
}

/// Starts the service now, and at every start of the machine unless the person does not want that. False where systemd cannot.
pub fn start(exe: &Path) -> bool {
    if cfg!(windows) && std::env::var_os("TETHER_CONFIG_DIR").is_none() {
        let started = windows::start(exe);
        if !crate::settings::starts() {
            if let Err(e) = windows::at_start(false) {
                eprintln!("tether: {e}");
            }
        }
        return started;
    }
    // With files of its own somewhere else this is a test, and not the machine's Tether.
    if !cfg!(target_os = "linux") || std::env::var_os("TETHER_CONFIG_DIR").is_some() || !systemctl(&["show-environment"]) {
        return false;
    }
    let Some(path) = unit_path() else { return false };
    let written = crate::peer::store::write_private(&path, unit(exe).as_bytes()).is_ok();
    // Without lingering it would end with the last login, and wait for the next one after a restart.
    let _ = Command::new("loginctl").arg("enable-linger").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    if written && systemctl(&["daemon-reload"]) && systemctl(if crate::settings::starts() { &["enable", "--now", UNIT] } else { &["start", UNIT] }) {
        return true;
    }
    remove();
    false
}

/// Whether the service starts with the machine from now on. The one that runs stays, and where there is none
/// this counts once there is.
pub fn at_start(on: bool) -> Result<(), String> {
    if std::env::var_os("TETHER_CONFIG_DIR").is_some() {
        return Ok(());
    }
    if cfg!(windows) {
        return windows::at_start(on);
    }
    if !installed() || systemctl(&[if on { "enable" } else { "disable" }, UNIT]) { Ok(()) } else { Err("systemd did not change what it starts. Nothing was changed.".into()) }
}

/// Starts the service the way the machine does, where that is set up. Only so does it outlive
/// the person who is signed in now. False: it has to be started as a program of this person.
pub fn again() -> bool {
    if std::env::var_os("TETHER_CONFIG_DIR").is_some() {
        return false;
    }
    if cfg!(windows) {
        return windows::again();
    }
    installed() && systemctl(&["start", UNIT])
}

/// Stops the service and takes it out of the start of the machine. Lingering stays: others may use it.
pub fn remove() {
    if cfg!(windows) {
        return windows::remove();
    }
    if !installed() {
        return;
    }
    systemctl(&["disable", "--now", UNIT]);
    if let Some(path) = unit_path() {
        let _ = std::fs::remove_file(path);
    }
    systemctl(&["daemon-reload"]);
}

/// A task that starts with the machine needs an administrator, which a session over ssh often
/// is. Without that: an entry among the programs that start when the person signs in.
mod windows {
    use super::*;

    // Run by powershell, which gets the names through the environment: nothing to escape.
    const START: &str = r#"
$ErrorActionPreference = 'Stop'
$exe = $env:TETHER_EXE
try {
  $me = [Security.Principal.WindowsIdentity]::GetCurrent().Name
  $a = New-ScheduledTaskAction -Execute $exe -Argument 'serve --log' -WorkingDirectory $env:USERPROFILE
  $t = @(New-ScheduledTaskTrigger -AtStartup)
  # And again and again: one that runs already stays the only one. While somebody has the window
  # open the service is not there, and Windows ends a window without a word when they sign out.
  try { $t += New-ScheduledTaskTrigger -Once -At (Get-Date) -RepetitionInterval (New-TimeSpan -Minutes 5) } catch { }
  $p = New-ScheduledTaskPrincipal -UserId $me -LogonType S4U -RunLevel Limited
  $s = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit ([TimeSpan]::Zero) -MultipleInstances IgnoreNew -RestartCount 3 -RestartInterval (New-TimeSpan -Minutes 1)
  Register-ScheduledTask -TaskName Tether -Description 'Tether, online for paired machines' -Action $a -Trigger $t -Principal $p -Settings $s -Force | Out-Null
  Start-ScheduledTask -TaskName Tether
  'task'
} catch {
  $line = 'conhost.exe --headless "' + $exe + '" serve --log'
  $run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
  # A new account does not have the list yet. Never -Force: that empties one that is there.
  if (-not (Test-Path $run)) { New-Item -Path $run | Out-Null }
  New-ItemProperty -Path $run -Name TetherService -Value $line -PropertyType String -Force | Out-Null
  # From here it is noted down, whatever else is refused: an ordinary user may not start
  # a program this way over ssh. Tether then starts itself.
  $how = 'signin-only'
  try {
  $hidden = New-CimInstance -ClassName Win32_ProcessStartup -ClientOnly -Property @{ ShowWindow = [uint16]0 }
  $r = Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{ CommandLine = '"' + $exe + '" serve --log'; CurrentDirectory = $env:USERPROFILE; ProcessStartupInformation = $hidden }
  if ($r.ReturnValue -eq 0) { $how = 'signin' }
  } catch { }
  $how
}"#;
    const REMOVE: &str = r#"
Unregister-ScheduledTask -TaskName Tether -Confirm:$false -ErrorAction SilentlyContinue
Remove-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name TetherService -ErrorAction SilentlyContinue"#;

    const TASK_ON: &str = "$ErrorActionPreference = 'Stop'; Enable-ScheduledTask -TaskName Tether | Out-Null";
    const TASK_OFF: &str = "$ErrorActionPreference = 'Stop'; Disable-ScheduledTask -TaskName Tether | Out-Null";
    const SIGNIN_ON: &str = r#"
$ErrorActionPreference = 'Stop'
$run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
if (-not (Test-Path $run)) { New-Item -Path $run | Out-Null }
New-ItemProperty -Path $run -Name TetherService -Value ('conhost.exe --headless "' + $env:TETHER_EXE + '" serve --log') -PropertyType String -Force | Out-Null"#;
    const SIGNIN_OFF: &str = r"Remove-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name TetherService -ErrorAction SilentlyContinue";

    /// How it was set up. With `OFF` before it: the person does not want it to start.
    const OFF: &str = "off-";

    fn mark() -> PathBuf {
        crate::machines::config_dir().join("autostart.txt")
    }

    fn powershell(script: &str, exe: &Path) -> Option<String> {
        let mut cmd = Command::new("powershell");
        cmd.args(["-NoProfile", "-NonInteractive", "-Command", script]).env("TETHER_EXE", exe);
        // Another PowerShell's modules do not load in this one.
        cmd.env_remove("PSModulePath").stdin(Stdio::null());
        crate::os::quiet(&mut cmd);
        let out = cmd.output().map_err(|e| eprintln!("tether: PowerShell did not start: {e}")).ok()?;
        if !out.status.success() {
            let said = String::from_utf8_lossy(&out.stderr);
            eprintln!("tether: Windows did not take Tether among what it starts: {}", said.lines().next().unwrap_or("no reason given"));
            return None;
        }
        Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    pub fn at_start(on: bool) -> Result<(), String> {
        let said = std::fs::read_to_string(mark()).unwrap_or_default();
        let (is_on, how) = said.trim().strip_prefix(OFF).map_or((true, said.trim()), |how| (false, how));
        if how.is_empty() || is_on == on {
            return Ok(());
        }
        let script = match (how == "task", on) {
            (true, true) => TASK_ON,
            (true, false) => TASK_OFF,
            (false, true) => SIGNIN_ON,
            (false, false) => SIGNIN_OFF,
        };
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        powershell(script, &exe).ok_or("Windows did not change what it starts. Nothing was changed. Try it in a terminal of an administrator.")?;
        crate::peer::store::write_private(&mark(), format!("{}{how}", if on { "" } else { OFF }).as_bytes())
    }

    pub fn when() -> When {
        match std::fs::read_to_string(mark()).unwrap_or_default().trim() {
            "task" => When::Start,
            "signin" | "signin-only" => When::SignIn,
            _ => When::Never,
        }
    }

    pub fn start(exe: &Path) -> bool {
        let Some(how) = powershell(START, exe) else { return false };
        let _ = crate::peer::store::write_private(&mark(), how.as_bytes());
        how == "task" || how == "signin"
    }

    pub fn again() -> bool {
        if when() != When::Start {
            return false;
        }
        let mut cmd = Command::new("schtasks");
        cmd.args(["/Run", "/TN", "Tether"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        crate::os::quiet(&mut cmd);
        cmd.status().is_ok_and(|s| s.success())
    }

    pub fn remove() {
        if mark().exists() {
            powershell(REMOVE, Path::new(""));
            let _ = std::fs::remove_file(mark());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_cannot_change_what_the_unit_says() {
        let text = unit(Path::new("/home/a b/100%/te\"ther"));
        assert!(text.contains("ExecStart=\"/home/a b/100%%/te\\\"ther\" serve\n"), "{text}");
        assert!(text.contains("KillMode=process"));
    }
}
