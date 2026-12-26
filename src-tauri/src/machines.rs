//! Machines (this Mac + ssh host aliases) and the app config file.

use crate::os::Text;
use crate::types::Machine;
use crate::util;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtraProfile {
    pub config_dir: String,
    #[serde(default)]
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SigningIn {
    pub by: Option<String>,
    /// In seconds since 1970.
    pub at: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfig {
    #[serde(default)]
    pub machines: Vec<String>,
    #[serde(default)]
    pub extra_profiles: BTreeMap<String, Vec<ExtraProfile>>,
    /// Accounts whose Tether sessions start without Remote Control, per machine:
    /// the CLAUDE_CONFIG_DIR string as exported, without trailing slashes, or ""
    /// for the login used when the variable is unset. Absent means on.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub remote_control_off: BTreeMap<String, Vec<String>>,
    /// Accounts of this machine that a paired one signed in: the CLAUDE_CONFIG_DIR string exactly as exported
    /// (with and without a trailing slash are two logins), or "" when it is unset. Only these
    /// are signed out when Tether leaves.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub signed_in: BTreeSet<String>,
    /// The key of the machine that signed each of those in, where it is known.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub signed_in_by: BTreeMap<String, String>,
    /// Sign-ins that a paired machine has begun. They count once Claude says that they went through.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub signing_in: BTreeMap<String, SigningIn>,
    /// Accounts of this machine between which a session may switch by itself at a limit, as the person
    /// has put them together: sets of config folders. Without one no session switches.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub switching: Vec<Vec<String>>,
    /// Sessions on this computer can be shown as a page beside their terminal, see `talk`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub session_view: bool,
}

pub fn config_path() -> PathBuf {
    // Test override: keeps hermetic runs away from the owner's config.
    if let Ok(d) = std::env::var("TETHER_CONFIG_DIR") {
        if !d.trim().is_empty() {
            return PathBuf::from(d).join("config.json");
        }
    }
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from(util::home()).join(".config"))
        .join("tether")
        .join("config.json")
}

enum ConfigError {
    Read(String),
    Parse(String),
}

fn read_config(path: &Path) -> Result<AppConfig, ConfigError> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        // Only a missing file means "nothing configured yet".
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(AppConfig::default()),
        Err(e) => return Err(ConfigError::Read(format!("{}: {e}", path.display()))),
    };
    if text.trim().is_empty() {
        return Ok(AppConfig::default());
    }
    serde_json::from_str::<AppConfig>(&text)
        .map_err(|e| ConfigError::Parse(format!("{}: {e}", path.display())))
}

pub fn load_config() -> Result<AppConfig, String> {
    read_config(&config_path()).map_err(|e| match e {
        ConfigError::Read(m) | ConfigError::Parse(m) => m,
    })
}

/// For callers that only read: a broken file lists nothing and is left alone.
pub fn load_config_or_default() -> AppConfig {
    load_config().unwrap_or_default()
}

fn save_config(path: &Path, cfg: &AppConfig) -> Result<(), String> {
    let text = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    crate::peer::store::write_private(path, text.as_bytes())
}

/// Load, change, save as one step. `f` returns whether it changed anything.
/// A config file that does not parse is never overwritten: it is moved aside
/// and the change is refused, so the user sees the problem first.
pub fn update_config<T>(
    f: impl FnOnce(&mut AppConfig) -> Result<(bool, T), String>,
) -> Result<T, String> {
    static LOCK: Mutex<()> = Mutex::new(());
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = config_path();
    // The window, the service and the command line are processes of their own. Without it, as before.
    let others = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(path.with_extension("lock"));
    let _others = others.ok().filter(|f| f.lock().is_ok());
    let mut cfg = match read_config(&path) {
        Ok(c) => c,
        Err(ConfigError::Read(m)) => return Err(m),
        Err(ConfigError::Parse(m)) => {
            let secs = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let bad = path.with_file_name(format!("config.json.bad-{secs}"));
            return Err(match std::fs::rename(&path, &bad) {
                Ok(()) => format!(
                    "Tether's settings file could not be read ({m}). It was kept as {} and nothing was changed. Try again to start from empty settings.",
                    bad.display()
                ),
                Err(e) => format!(
                    "Tether's settings file could not be read ({m}) and could not be moved aside ({e}). Nothing was changed."
                ),
            });
        }
    };
    let (changed, out) = f(&mut cfg)?;
    if changed {
        save_config(&path, &cfg)?;
    }
    Ok(out)
}

/// The folder of Tether's own files.
pub fn config_dir() -> PathBuf {
    config_path().parent().map(Path::to_path_buf).unwrap_or_default()
}

/// The name this machine has for its owner.
pub fn local_label() -> String {
    static LABEL: OnceLock<String> = OnceLock::new();
    LABEL
        .get_or_init(|| {
            let mut cmd = if cfg!(target_os = "macos") {
                let mut c = Command::new("/usr/sbin/scutil");
                c.args(["--get", "ComputerName"]);
                c
            } else {
                Command::new("hostname")
            };
            crate::os::quiet(&mut cmd);
            cmd.output()
                .ok()
                .filter(|o| o.status.success())
                .and_then(|o| label_from(o.stdout, || std::env::var("COMPUTERNAME").ok()))
                .unwrap_or_else(|| if cfg!(target_os = "macos") { "This Mac" } else if cfg!(windows) { "This PC" } else { "This machine" }.to_string())
        })
        .clone()
}

/// Windows' `hostname` writes in the code page of its console, so a name with other letters than
/// A to Z is no text here. The system then has it in `else_from`.
fn label_from(said: Vec<u8>, else_from: impl FnOnce() -> Option<String>) -> Option<String> {
    let name = String::from_utf8(said).ok().or_else(else_from)?;
    Some(name.trim().to_string()).filter(|s| !s.is_empty())
}

/// The rule OpenSSH applies to a host name on its command line, plus "not empty":
/// no leading '-', no whitespace or control characters, no shell metacharacters.
pub fn host_ok(host: &str) -> bool {
    const BAD: &str = "'`\"$\\;&<>|(){}";
    !host.is_empty()
        && !host.starts_with('-')
        && !host
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || BAD.contains(c))
}

fn machines_of(cfg: AppConfig) -> Vec<Machine> {
    let mut out = vec![Machine {
        id: "local".into(),
        label: local_label(),
        kind: "local".into(),
    }];
    let mut seen = std::collections::HashSet::new();
    for h in cfg.machines {
        let h = h.trim().to_string();
        // A hand-edited entry must pass the same test as an added one: the id
        // ends up on an ssh command line.
        if h == "local" || !host_ok(&h) || !seen.insert(h.clone()) {
            continue;
        }
        out.push(Machine {
            id: h.clone(),
            label: h,
            kind: "ssh".into(),
        });
    }
    out
}

/// Paired machines come after this one and before the ssh hosts.
fn with_peers(mut all: Vec<Machine>) -> Vec<Machine> {
    all.splice(1..1, crate::peer::machines());
    all
}

pub fn list_machines_impl() -> Result<Vec<Machine>, String> {
    Ok(with_peers(machines_of(load_config_or_default())))
}

pub fn add_machine_impl(host: &str) -> Result<Vec<Machine>, String> {
    let host = host.trim();
    if host.is_empty() {
        return Err("host is empty".into());
    }
    if host == "local" {
        return Err("\"local\" is reserved for this computer".into());
    }
    if !host_ok(host) {
        return Err(format!("invalid ssh host: {host:?}"));
    }
    update_config(|cfg| {
        let changed = !cfg.machines.iter().any(|m| m == host);
        if changed {
            cfg.machines.push(host.to_string());
        }
        Ok((changed, with_peers(machines_of(cfg.clone()))))
    })
}

pub fn remove_machine_impl(id: &str) -> Result<Vec<Machine>, String> {
    update_config(|cfg| {
        let before = cfg.machines.len();
        cfg.machines.retain(|m| m != id);
        let had_extra = id != "local" && cfg.extra_profiles.remove(id).is_some();
        Ok((cfg.machines.len() != before || had_extra, with_peers(machines_of(cfg.clone()))))
    })
}

// ---------------------------------------------------------------- ssh config

#[derive(Debug, Default, PartialEq)]
struct SshConfigScan {
    /// Concrete host aliases, in file order.
    hosts: Vec<String>,
    /// Wildcard entries such as `coder.*`: not connectable, shown as a hint.
    patterns: Vec<String>,
    /// Arguments of Include lines, unexpanded.
    includes: Vec<String>,
}

fn parse_ssh_config(text: &str, out: &mut SshConfigScan) {
    fn add(list: &mut Vec<String>, v: &str) {
        if !list.iter().any(|h| h == v) {
            list.push(v.to_string());
        }
    }
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (kw, rest) = match line.find(|c: char| c.is_whitespace() || c == '=') {
            Some(i) => (&line[..i], &line[i + 1..]),
            None => continue,
        };
        let is_host = kw.eq_ignore_ascii_case("host");
        let is_include = kw.eq_ignore_ascii_case("include");
        if !is_host && !is_include {
            continue;
        }
        for tok in rest.split(|c: char| c.is_whitespace() || c == '=' || (is_host && c == ',')) {
            let tok = tok.trim().trim_matches('"');
            if tok.starts_with('#') {
                break;
            }
            if tok.is_empty() {
                continue;
            }
            if is_include {
                add(&mut out.includes, tok);
            } else if tok.starts_with('!') {
                continue;
            } else if tok.contains('*') || tok.contains('?') {
                // A bare `*` is the defaults block, not a family of hosts.
                if tok.chars().any(|c| c != '*' && c != '?') {
                    add(&mut out.patterns, tok);
                }
            } else if host_ok(tok) {
                add(&mut out.hosts, tok);
            }
        }
    }
}

/// `*` and `?` as in an ssh Include pattern, within one path component.
fn wild_match(pat: &[u8], name: &[u8]) -> bool {
    match pat.split_first() {
        None => name.is_empty(),
        Some((b'*', rest)) => (0..=name.len()).any(|i| wild_match(rest, &name[i..])),
        Some((b'?', rest)) => !name.is_empty() && wild_match(rest, &name[1..]),
        Some((c, rest)) => name.first() == Some(c) && wild_match(rest, &name[1..]),
    }
}

/// Files an Include argument names. Relative paths are relative to ~/.ssh, as
/// for a user config file; a wildcard is honoured in the last component.
fn include_files(arg: &str, ssh_dir: &Path, home: &str) -> Vec<PathBuf> {
    let p = if arg == "~" {
        PathBuf::from(home)
    } else if let Some(rest) = arg.strip_prefix("~/") {
        Path::new(home).join(rest)
    } else if arg.starts_with('/') {
        PathBuf::from(arg)
    } else {
        ssh_dir.join(arg)
    };
    let name = p.file_name().map(|n| n.text()).unwrap_or_default();
    if !(name.contains('*') || name.contains('?')) {
        return vec![p];
    }
    let Some(dir) = p.parent() else { return Vec::new() };
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| wild_match(name.as_bytes(), e.file_name().to_string_lossy().as_bytes()))
        .map(|e| e.path())
        .collect();
    out.sort();
    out
}

fn scan_ssh_config(path: &Path, ssh_dir: &Path, home: &str, depth: u32, out: &mut SshConfigScan) {
    // ssh itself stops at 16 levels; a loop of includes ends here too.
    if depth > 16 {
        return;
    }
    let Ok(text) = std::fs::read_to_string(path) else { return };
    let mut here = SshConfigScan::default();
    parse_ssh_config(&text, &mut here);
    for h in here.hosts {
        if !out.hosts.contains(&h) {
            out.hosts.push(h);
        }
    }
    for p in here.patterns {
        if !out.patterns.contains(&p) {
            out.patterns.push(p);
        }
    }
    for inc in here.includes {
        for f in include_files(&inc, ssh_dir, home) {
            scan_ssh_config(&f, ssh_dir, home, depth + 1, out);
        }
    }
}

fn ssh_config_scan() -> SshConfigScan {
    let home = util::home();
    let ssh_dir = Path::new(&home).join(".ssh");
    let mut out = SshConfigScan::default();
    scan_ssh_config(&ssh_dir.join("config"), &ssh_dir, &home, 0, &mut out);
    out
}

pub fn ssh_config_hosts_impl() -> Result<Vec<String>, String> {
    Ok(ssh_config_scan().hosts)
}

/// Wildcard Host entries (`coder.*`), for a "type coder.<name>" hint.
pub fn ssh_config_host_patterns_impl() -> Result<Vec<String>, String> {
    Ok(ssh_config_scan().patterns)
}

// The bodies read files, run scutil or wait for the config lock: off the async workers.
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())?
}

#[cfg_attr(feature = "gui", tauri::command)]
pub async fn list_machines() -> Result<Vec<Machine>, String> {
    blocking(list_machines_impl).await
}

#[cfg_attr(feature = "gui", tauri::command)]
pub async fn add_machine(host: String) -> Result<Vec<Machine>, String> {
    blocking(move || add_machine_impl(&host)).await
}

#[cfg_attr(feature = "gui", tauri::command)]
pub async fn remove_machine(id: String) -> Result<Vec<Machine>, String> {
    blocking(move || remove_machine_impl(&id)).await
}

#[cfg_attr(feature = "gui", tauri::command)]
pub async fn ssh_config_hosts() -> Result<Vec<String>, String> {
    blocking(ssh_config_hosts_impl).await
}

/// Not in this round's contract table: a caller has to be registered first.
#[cfg_attr(feature = "gui", tauri::command)]
pub async fn ssh_config_host_patterns() -> Result<Vec<String>, String> {
    blocking(ssh_config_host_patterns_impl).await
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Serialises tests that point TETHER_CONFIG_DIR somewhere: the variable is process-wide.
    pub(crate) fn config_env_lock() -> std::sync::MutexGuard<'static, ()> {
        static L: Mutex<()> = Mutex::new(());
        L.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn temp_dir(tag: &str) -> PathBuf {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let d = std::env::temp_dir().join(format!(
            "tether-test-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_name_in_another_code_page_is_asked_for_again() {
        assert_eq!(label_from(b"box\r\n".to_vec(), || None).as_deref(), Some("box"));
        // "Bør" in code page 850.
        assert_eq!(label_from(vec![b'B', 0x9b, b'r'], || Some("BØR".into())).as_deref(), Some("BØR"));
        assert_eq!(label_from(vec![b'B', 0x9b, b'r'], || None), None);
        assert_eq!(label_from(b" \n".to_vec(), || None), None);
    }

    #[test]
    fn host_validation() {
        for ok in ["vm", "user@host", "coder.work-1", "10.0.0.2", "a_b.example.org", "[::1]"] {
            assert!(host_ok(ok), "{ok}");
        }
        for bad in [
            "", "-oProxyCommand=x", "a b", "a\tb", "a\nb", "a;b", "a$(x)", "a`x`", "a|b", "a&b",
            "a'b", "a\"b", "a<b", "a>b", "a{b}", "a\\b", "a\u{7}b",
        ] {
            assert!(!host_ok(bad), "{bad:?}");
        }
    }

    #[test]
    fn machine_list_drops_invalid_config_entries() {
        let cfg = AppConfig {
            machines: vec![
                "vm".into(),
                "-oProxyCommand=touch x".into(),
                " vm ".into(),
                "local".into(),
                "a;b".into(),
                "user@box".into(),
            ],
            ..Default::default()
        };
        let ids: Vec<String> = machines_of(cfg).into_iter().map(|m| m.id).collect();
        assert_eq!(ids, ["local", "vm", "user@box"]);
    }

    #[test]
    fn combinations_are_kept_and_an_older_file_has_none() {
        let path = temp_dir("switching").join("config.json");
        std::fs::write(&path, r#"{"machines":["vm"]}"#).unwrap();
        let mut cfg = read_config(&path).ok().unwrap();
        assert!(cfg.switching.is_empty() && cfg.machines == ["vm"]);
        save_config(&path, &cfg).unwrap();
        assert!(!std::fs::read_to_string(&path).unwrap().contains("switching"));
        cfg.switching = vec![vec!["/a".into(), "/b".into()], vec![]];
        save_config(&path, &cfg).unwrap();
        assert_eq!(read_config(&path).ok().unwrap().switching, cfg.switching);
    }

    #[test]
    fn a_change_waits_for_the_one_of_another_process() {
        let _g = config_env_lock();
        let dir = temp_dir("cfg-lock");
        std::env::set_var("TETHER_CONFIG_DIR", &dir);
        // Another process has read the settings and writes them in a moment.
        let other = std::fs::File::create(dir.join("config.lock")).unwrap();
        other.lock().unwrap();
        let change = std::thread::spawn(|| add_machine_impl("two").map(|_| ()));
        std::thread::sleep(std::time::Duration::from_millis(300));
        std::fs::write(dir.join("config.json"), r#"{"machines":["one"]}"#).unwrap();
        drop(other);
        change.join().unwrap().unwrap();
        assert_eq!(load_config().unwrap().machines, ["one", "two"]);
        std::env::remove_var("TETHER_CONFIG_DIR");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ssh_config_hosts_patterns_and_includes() {
        let mut s = SshConfigScan::default();
        parse_ssh_config(
            "# comment\nHost vm win # trailing\nHost=eq\n  HostName 10.0.0.1\nhost coder.* !coder.x\nHost *\nInclude config.d/* ~/other\nMatch host foo\nHost \"quoted\" -bad\n",
            &mut s,
        );
        assert_eq!(s.hosts, ["vm", "win", "eq", "quoted"]);
        assert_eq!(s.patterns, ["coder.*"]);
        assert_eq!(s.includes, ["config.d/*", "~/other"]);
    }

    #[test]
    fn ssh_config_follows_includes() {
        let home = temp_dir("sshcfg");
        let ssh = home.join(".ssh");
        std::fs::create_dir_all(ssh.join("config.d")).unwrap();
        std::fs::write(ssh.join("config"), "Include config.d/*.conf\nHost top\nInclude config\n").unwrap();
        std::fs::write(ssh.join("config.d/a.conf"), "Host inc-a\nHost coder.*\n").unwrap();
        std::fs::write(ssh.join("config.d/b.txt"), "Host not-included\n").unwrap();
        let mut out = SshConfigScan::default();
        scan_ssh_config(&ssh.join("config"), &ssh, &home.to_string_lossy(), 0, &mut out);
        assert_eq!(out.hosts, ["top", "inc-a"]);
        assert_eq!(out.patterns, ["coder.*"]);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn config_that_does_not_parse_is_kept_and_not_overwritten() {
        let _g = config_env_lock();
        let dir = temp_dir("cfg");
        std::env::set_var("TETHER_CONFIG_DIR", &dir);
        let path = dir.join("config.json");
        std::fs::write(&path, "{ \"machines\": [\"vm\", ").unwrap();

        // Readers list nothing and leave the file alone.
        assert_eq!(list_machines_impl().unwrap().len(), 1);
        assert!(load_config().is_err());
        assert!(path.exists());

        // A change is refused and the file is moved aside, not replaced.
        let err = add_machine_impl("box").unwrap_err();
        assert!(err.contains("config.json.bad-"), "{err}");
        assert!(!path.exists());
        let bad: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("config.json.bad-"))
            .collect();
        assert_eq!(bad.len(), 1);
        assert_eq!(std::fs::read_to_string(bad[0].path()).unwrap(), "{ \"machines\": [\"vm\", ");

        // The next change starts from empty settings.
        let ms = add_machine_impl("box").unwrap();
        assert_eq!(ms.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["local", "box"]);
        assert_eq!(load_config().unwrap().machines, ["box"]);
        let ms = remove_machine_impl("box").unwrap();
        assert_eq!(ms.len(), 1);

        std::env::remove_var("TETHER_CONFIG_DIR");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
