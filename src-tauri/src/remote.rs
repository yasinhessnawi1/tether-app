//! Remote Control: one host per conversation, and where each one runs.
//!
//! Tether starts its own claude sessions with Remote Control on, so the web, the
//! desktop app and the phone join the session Tether hosts. A session that is
//! live in a process Tether did not start is never resumed beside it: that
//! would make a second writer and take the session's Remote Control away. And a
//! map from Remote Control ids to the machine, account and folder they run in,
//! built from the registry files Claude Code writes, read-only.

use crate::machines::{self, AppConfig};
use crate::profiles::{self, ProfileDir};
use crate::sessions::{self, RegistryEntry};
use crate::{peer, ssh};
use crate::types::BridgeEntry;
use serde_json::json;
use std::collections::HashSet;

/// What `--settings` gets: Remote Control for this one process, without any
/// settings file being written.
pub const RC_SETTINGS: &str = r#"{"remoteControlAtStartup":true}"#;

/// The start of the error `pty_open` gives for a session that runs elsewhere.
pub const LIVE_ELSEWHERE: &str = "LIVE_ELSEWHERE";

// ---------------------------------------------------------------- settings

/// The key an account's opt-out is stored under: the exported config dir
/// without trailing slashes, or "" for the login used when it is unset.
fn rc_key(env: Option<&str>) -> String {
    env.map(|e| e.trim().trim_end_matches('/').to_string()).unwrap_or_default()
}

fn env_of(env: Option<&str>) -> Option<&str> {
    env.filter(|e| !e.trim().is_empty())
}

/// Whether Tether starts this account's sessions with Remote Control on. On
/// unless the account was switched off in Tether's own settings.
pub fn rc_enabled(cfg: &AppConfig, machine: &str, env: Option<&str>) -> bool {
    let key = rc_key(env_of(env));
    !cfg.remote_control_off.get(machine).is_some_and(|v| v.contains(&key))
}

/// Records the choice; returns whether anything changed.
pub fn set_rc(cfg: &mut AppConfig, machine: &str, env: Option<&str>, on: bool) -> bool {
    let key = rc_key(env_of(env));
    let list = cfg.remote_control_off.entry(machine.to_string()).or_default();
    let had = list.contains(&key);
    if on {
        list.retain(|k| *k != key);
    } else if !had {
        list.push(key);
    }
    if list.is_empty() {
        cfg.remote_control_off.remove(machine);
    }
    had == on
}

// ---------------------------------------------------------------- arguments

fn flag_name(arg: &str) -> &str {
    match arg.find('=') {
        Some(eq) if arg.starts_with("--") => &arg[..eq],
        _ => arg,
    }
}

/// `claude <args>` runs a subcommand (`auth login`, `attach <id>`), not a conversation.
pub(crate) fn is_subcommand(args: &[String]) -> bool {
    args.first().is_some_and(|a| !a.starts_with('-'))
}

/// Flags with which claude prints something and ends, without a conversation.
const ONE_SHOT: &[&str] = &["--version", "-v", "--help", "-h", "--print", "-p"];

/// The arguments a Claude tab starts with: as given, plus settings for an interactive
/// conversation: Remote Control when the account has it on, and the helper that shows
/// Claude's questions outside the terminal (`asks`, from `ask::hooks`), and the tools of the room
/// (`room`, for `--mcp-config`), and the status line that saves the usage limits (`status`). A
/// `--settings` the person gave wins: claude would read only one of the two.
pub fn claude_argv(args: &[String], rc_on: bool, asks: Option<serde_json::Value>, room: Option<&str>, status: Option<serde_json::Value>) -> Vec<String> {
    let mut out = args.to_vec();
    let own = is_subcommand(args)
        || args.iter().any(|a| ONE_SHOT.contains(&flag_name(a)) || flag_name(a) == "--settings");
    if own {
        return out;
    }
    let mut settings = if rc_on { json!({ "remoteControlAtStartup": true }) } else { json!({}) };
    if let Some(hooks) = asks {
        settings["hooks"] = hooks;
        if let Some(line) = status {
            settings["statusLine"] = line;
        }
    }
    let mut more = Vec::new();
    if let Some(room) = room.filter(|_| !args.iter().any(|a| flag_name(a) == "--mcp-config" || a == "--strict-mcp-config")) {
        more.extend(["--mcp-config".to_string(), room.to_string()]);
        // What is the person's alone, Tether itself keeps from these tools.
        settings["permissions"] = json!({ "allow": [format!("mcp__{}", crate::room::NAME)] });
    } else if let Some(hooks) = settings.get_mut("hooks") {
        // The tools of the room answer these, and nothing else does.
        crate::hears::without(hooks);
    }
    if settings == json!({}) {
        return out;
    }
    // Also because `--mcp-config` takes every word up to the next flag.
    more.extend(["--settings".to_string(), settings.to_string()]);
    // What comes after "--" is the prompt.
    let end = args.iter().position(|a| a == "--").unwrap_or(args.len());
    out.splice(end..end, more);
    out
}

/// The same with Tether's ear in the session (`mod`), for one that can be shown as a page. A session that
/// got none of Tether's settings gets no mod either.
pub fn with_mod(mut args: Vec<String>, folder: &std::path::Path) -> Vec<String> {
    let end = args.iter().position(|a| a == "--").unwrap_or(args.len());
    if !is_subcommand(&args) && !args[..end].iter().any(|a| ONE_SHOT.contains(&flag_name(a))) {
        args.splice(end..end, ["--plugin-dir".to_string(), folder.to_string_lossy().into_owned()]);
    }
    args
}

/// The id a `--resume` in these arguments brings back, unless it is a fork
/// (`--fork-session` continues under a new id and leaves the original alone).
pub fn resumed_id(args: &[String]) -> Option<&str> {
    if args.iter().any(|a| flag_name(a) == "--fork-session") {
        return None;
    }
    named_id(args)
}

/// The session these arguments name to go on from, also when that makes a copy of it.
pub fn named_id(args: &[String]) -> Option<&str> {
    if is_subcommand(args) {
        return None;
    }
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--resume" || a == "-r" {
            return it.next().map(String::as_str).filter(|v| !v.starts_with('-'));
        }
        if let Some(v) = a.strip_prefix("--resume=") {
            return Some(v).filter(|v| !v.is_empty());
        }
    }
    None
}

/// The session a program with these arguments begins with, where they name it.
pub fn started_id(args: &[String]) -> Option<&str> {
    let named = || args.iter().position(|a| a == "--session-id").and_then(|n| args.get(n + 1)).map(String::as_str);
    resumed_id(args).or_else(|| named().filter(|_| !is_subcommand(args)))
}

/// A live process on this Mac that already hosts the session these arguments
/// resume, and that is not one of Tether's own (`ours`). Remote machines are
/// checked by the page before it asks to open; here the registry files are on disk.
pub fn live_elsewhere(machine: &str, args: &[String], ours: impl Fn(u32) -> bool) -> Option<u32> {
    if !ssh::is_local(machine) {
        return None;
    }
    let id = resumed_id(args)?;
    sessions::local_live_pids(id).into_iter().find(|p| !ours(*p))
}

pub fn live_elsewhere_error(pid: u32) -> String {
    format!(
        "{LIVE_ELSEWHERE}: this session is running in another process (pid {pid}). Tether does not start a second one beside it."
    )
}

/// The parent of a process, from the process table. Nothing reaches the process.
#[cfg(target_os = "macos")]
pub fn parent_pid(pid: u32) -> Option<u32> {
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    // SAFETY: proc_bsdinfo is plain data and the kernel writes at most `size` bytes.
    unsafe {
        let mut info: libc::proc_bsdinfo = std::mem::zeroed();
        let n = libc::proc_pidinfo(
            pid as libc::c_int,
            libc::PROC_PIDTBSDINFO,
            0,
            &mut info as *mut libc::proc_bsdinfo as *mut libc::c_void,
            size,
        );
        (n == size && info.pbi_ppid > 0).then_some(info.pbi_ppid)
    }
}

#[cfg(target_os = "linux")]
pub fn parent_pid(pid: u32) -> Option<u32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The name is in parentheses and may hold spaces: the fields follow the last ')'.
    let rest = &stat[stat.rfind(')')? + 1..];
    rest.split_whitespace().nth(1)?.parse().ok().filter(|p| *p > 0)
}

#[cfg(windows)]
pub use crate::os::parent_pid;

/// `pid` is one of `started` or runs under one of them (claude may be started
/// through a wrapper that is the PTY's child).
pub fn descends_from(pid: u32, started: &HashSet<u32>) -> bool {
    let mut p = pid;
    for _ in 0..8 {
        if started.contains(&p) {
            return true;
        }
        match parent_pid(p) {
            Some(pp) if pp != p && pp > 1 => p = pp,
            _ => return false,
        }
    }
    false
}

// ---------------------------------------------------------------- bridge map

/// The part of a Remote Control id after its kind prefix: the registry writes
/// `session_X`, a transcript `cse_X` for the same session, the URL `session_X`.
pub fn bridge_suffix(id: &str) -> &str {
    match id.split_once('_') {
        Some((kind, rest)) if !kind.is_empty() && !rest.is_empty() && kind.bytes().all(|b| b.is_ascii_lowercase()) => {
            rest
        }
        _ => id,
    }
}

fn profile_for<'a>(dirs: &'a [ProfileDir], dir: &str) -> Option<&'a ProfileDir> {
    let dir = dir.trim_end_matches('/');
    dirs.iter().find(|d| d.dir.trim_end_matches('/') == dir)
}

fn base_name(p: &str) -> String {
    p.trim_end_matches('/').rsplit('/').next().unwrap_or(p).to_string()
}

fn registry_entry(machine: &str, dirs: &[ProfileDir], dir: &str, e: RegistryEntry) -> Option<BridgeEntry> {
    let bridge = e.bridge_session_id?;
    let prof = profile_for(dirs, dir);
    Some(BridgeEntry {
        bridge_session_id: bridge,
        machine: machine.to_string(),
        profile_name: prof.map(|p| p.name.clone()).unwrap_or_else(|| base_name(dir)),
        config_dir: prof.map(|p| p.dir.clone()).unwrap_or_else(|| dir.to_string()),
        env_config_dir: match prof {
            Some(p) => p.env.clone(),
            None => Some(dir.to_string()),
        },
        session_id: e.session_id,
        cwd: e.cwd,
        pid: Some(e.pid),
        live: e.alive,
        source: "registry".into(),
        updated_at: e.updated_ms.unwrap_or(0),
    })
}

/// One entry per (Remote Control session, conversation); the registry's beats a
/// transcript's. Live first, then newest: after a take-over the old host's file
/// keeps a stale id, and the newer entry is the one that hosts.
/// A persona's has none, and its session is nowhere but in its own tab.
fn finish(mut all: Vec<BridgeEntry>) -> Vec<BridgeEntry> {
    let persona = crate::persona::Home::now();
    all.retain(|e| !persona.has(&e.cwd));
    all.sort_by(|a, b| {
        b.live
            .cmp(&a.live)
            .then((b.source == "registry").cmp(&(a.source == "registry")))
            .then(b.updated_at.cmp(&a.updated_at))
    });
    let mut seen: HashSet<(String, String, String, Option<u32>)> = HashSet::new();
    let mut seen_pair: HashSet<(String, String, String)> = HashSet::new();
    let mut out = Vec::new();
    for e in all {
        let suffix = bridge_suffix(&e.bridge_session_id).to_string();
        let pair = (e.machine.clone(), suffix.clone(), e.session_id.clone());
        if e.source == "transcript" && seen_pair.contains(&pair) {
            continue;
        }
        if !seen.insert((e.machine.clone(), suffix, e.session_id.clone(), e.pid)) {
            continue;
        }
        seen_pair.insert(pair);
        out.push(e);
    }
    out
}

fn transcript_entry(
    machine: &str,
    dirs: &[ProfileDir],
    path: &str,
    session_id: String,
    cwd: String,
    bridge: String,
    mtime: u64,
) -> BridgeEntry {
    let prof = dirs.iter().find(|d| path.starts_with(&format!("{}/", d.dir.trim_end_matches('/'))));
    BridgeEntry {
        bridge_session_id: bridge,
        machine: machine.to_string(),
        profile_name: prof.map(|p| p.name.clone()).unwrap_or_default(),
        config_dir: prof.map(|p| p.dir.clone()).unwrap_or_default(),
        env_config_dir: prof.and_then(|p| p.env.clone()),
        session_id,
        cwd,
        pid: None,
        live: false,
        source: "transcript".into(),
        updated_at: mtime,
    }
}

pub fn bridge_map_local() -> Result<Vec<BridgeEntry>, String> {
    let dirs = profiles::profile_dirs("local")?;
    let mut all = Vec::new();
    for d in &dirs {
        for e in sessions::local_registry(&d.dir) {
            all.extend(registry_entry("local", &dirs, &d.dir, e));
        }
    }
    // Transcripts: the scan's parse cache makes this cheap after the first list.
    for row in sessions::list_sessions_impl("local")? {
        let Some(bridge) = row.bridge_session_id.clone() else { continue };
        if row.transcript_path.is_empty() {
            continue;
        }
        all.push(BridgeEntry {
            bridge_session_id: bridge,
            machine: "local".into(),
            profile_name: row.profile_name,
            config_dir: row.config_dir,
            env_config_dir: row.env_config_dir,
            session_id: row.session_id,
            cwd: row.cwd,
            pid: row.live.as_ref().map(|l| l.pid),
            live: row.live.is_some(),
            source: "transcript".into(),
            updated_at: row.updated_at,
        });
    }
    Ok(finish(all))
}

// Every registry file of `~/.claude*` and of the configured profile dirs, with
// whether its pid runs and since when. Read-only: test, cat, ps, kill -0
// (which delivers nothing).
const REMOTE_BRIDGE_FN: &str = r#"reg() {
  d=$1
  [ -d "$d/sessions" ] || return 0
  for j in "$d"/sessions/*.json; do
    [ -f "$j" ] || continue
    p=${j##*/}
    p=${p%.json}
    case "$p" in ''|*[!0-9]*) continue ;; esac
    a=0
    kill -0 "$p" 2>/dev/null && a=1
    printf '@@REG\t%s\t%s\t%s\t' "$d" "$a" "$(LC_ALL=C TZ=UTC ps -o lstart= -p "$p" 2>/dev/null | tr -s ' ')"
    tr -d '\n\r' < "$j" 2>/dev/null
    printf '\n'
  done
  return 0
}
for d in "$HOME"/.claude*; do reg "$d"; done
"#;

fn remote_bridge_script(dirs: &[ProfileDir]) -> String {
    let mut s = String::from(REMOTE_BRIDGE_FN);
    for d in dirs {
        s.push_str(&format!("reg {}\n", ssh::sh_quote(&d.dir)));
    }
    s.push_str("true\n");
    s
}

fn parse_remote_bridge(host: &str, dirs: &[ProfileDir], text: &str) -> Vec<BridgeEntry> {
    let mut out = Vec::new();
    let mut seen: HashSet<(String, u32)> = HashSet::new();
    for line in text.lines() {
        let Some(rest) = line.strip_prefix("@@REG\t") else { continue };
        let Some((dir, rest)) = rest.split_once('\t') else { continue };
        let Some(e) = sessions::remote_registry_line(rest) else { continue };
        if !seen.insert((dir.trim_end_matches('/').to_string(), e.pid)) {
            continue;
        }
        out.extend(registry_entry(host, dirs, dir, e));
    }
    out
}

pub fn bridge_map_remote(host: &str) -> Result<Vec<BridgeEntry>, String> {
    let host = ssh::valid_host(host)?;
    let dirs = profiles::profile_dirs(host)?;
    let out = ssh::run_remote(host, &remote_bridge_script(&dirs), None)?;
    let mut all = parse_remote_bridge(host, &dirs, &String::from_utf8_lossy(&out));
    for (path, id, cwd, bridge, mtime) in sessions::cached_remote_bridges(host) {
        all.push(transcript_entry(host, &dirs, &path, id, cwd, bridge, mtime));
    }
    Ok(finish(all))
}

pub fn bridge_map_impl(machine: &str) -> Result<Vec<BridgeEntry>, String> {
    if let Some(r) = peer::ask::<Vec<BridgeEntry>>(machine, "bridge_map", json!({})) {
        return r.map(|all| all.into_iter().map(|e| BridgeEntry { machine: machine.into(), ..e }).collect());
    }
    if ssh::is_local(machine) {
        bridge_map_local()
    } else {
        bridge_map_remote(machine)
    }
}

// ---------------------------------------------------------------- commands

#[cfg_attr(feature = "gui", tauri::command)]
pub async fn bridge_map(machine: String) -> Result<Vec<BridgeEntry>, String> {
    tokio::task::spawn_blocking(move || bridge_map_impl(&machine))
        .await
        .map_err(|e| e.to_string())?
}

/// A paired machine keeps its own settings, because it starts its own sessions.
pub fn set_remote_control_impl(machine: &str, env_config_dir: Option<String>, on: bool) -> Result<(), String> {
    if let Some(r) = peer::ask(machine, "set_remote_control", json!({ "envConfigDir": env_config_dir, "on": on })) {
        return r;
    }
    machines::update_config(|cfg| Ok((set_rc(cfg, machine, env_config_dir.as_deref(), on), ())))
}

/// Switch Remote Control on or off for one account's Tether sessions. Kept in
/// Tether's settings file; nothing is written into the Claude config dir.
#[cfg_attr(feature = "gui", tauri::command)]
pub async fn set_remote_control(machine: String, env_config_dir: Option<String>, on: bool) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        set_remote_control_impl(&machine, env_config_dir, on)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }
    const ID: &str = "0b0f6c1e-7a52-4d0e-9a51-3f0a8f0e1c11";

    #[test]
    fn resume_keeps_the_id_and_adds_remote_control() {
        let args = claude_argv(&v(&["--resume", ID]), true, None, None, None);
        assert_eq!(args, v(&["--resume", ID, "--settings", RC_SETTINGS]));
        assert!(!args.iter().any(|a| a == "--fork-session"));
        assert_eq!(resumed_id(&args), Some(ID));
        // The settings text is valid JSON with the one key.
        let j: serde_json::Value = serde_json::from_str(RC_SETTINGS).unwrap();
        assert_eq!(j, serde_json::json!({ "remoteControlAtStartup": true }));
    }

    #[test]
    fn the_opt_out_removes_the_flag() {
        assert_eq!(claude_argv(&v(&["--resume", ID]), false, None, None, None), v(&["--resume", ID]));
        assert_eq!(claude_argv(&v(&[]), false, None, None, None), Vec::<String>::new());
        assert_eq!(claude_argv(&v(&[]), true, None, None, None), v(&["--settings", RC_SETTINGS]));
    }

    #[test]
    fn no_flag_for_subcommands_one_shots_or_own_settings() {
        for args in [
            v(&["auth", "login"]),
            v(&["attach", "job-7"]),
            v(&["--version"]),
            v(&["-p", "hello"]),
            v(&["--help"]),
            v(&["--settings", "{}"]),
            v(&["--settings={\"a\":1}"]),
        ] {
            assert_eq!(claude_argv(&args, true, None, None, None), args, "{args:?}");
        }
        // Other flags keep theirs, and the flag goes at the end.
        assert_eq!(
            claude_argv(&v(&["--model", "opus", "--teleport", "session_01x"]), true, None, None, None),
            v(&["--model", "opus", "--teleport", "session_01x", "--settings", RC_SETTINGS])
        );
    }

    #[test]
    fn questions_come_along_with_and_without_remote_control() {
        let room = crate::room::server("/t", None).to_string();
        let hooks = |place| {
            let mut all = crate::ask::hooks("/t", place);
            crate::hears::with(&mut all);
            Some(all)
        };
        for rc in [true, false] {
            let args = claude_argv(&v(&["--resume", ID]), rc, hooks(None), Some(&room), None);
            assert_eq!((&args[..3], args[4].as_str(), args.len()), (&v(&["--resume", ID, "--mcp-config"])[..], "--settings", 6));
            assert_eq!(serde_json::from_str::<serde_json::Value>(&args[3]).unwrap(), crate::room::server("/t", None));
            let j: serde_json::Value = serde_json::from_str(&args[5]).unwrap();
            assert_eq!(j["hooks"], hooks(None).unwrap());
            assert_eq!(j["remoteControlAtStartup"].as_bool().unwrap_or(false), rc);
        }
        assert_eq!(claude_argv(&v(&["auth", "login"]), true, hooks(None), Some(&room), None), v(&["auth", "login"]));
        let args = claude_argv(&v(&["--name", "x", "--", "--settings are what I ask about"]), true, hooks(None), Some(&room), None);
        assert_eq!((args[6].as_str(), args[7].as_str(), args.len()), ("--", "--settings are what I ask about", 8), "the prompt stays last");
        let args = claude_argv(&v(&["--strict-mcp-config", "--", "p"]), false, hooks(None), Some(&room), None);
        assert_eq!((args[1].as_str(), args.len()), ("--settings", 5), "it was to have no other tools");
        assert!(!args[2].contains("mcp_tool"), "without the tools nobody would answer");
        // A server has no status line to save, and its questions go to its own place.
        let args = claude_argv(&v(&["--resume", ID]), false, hooks(Some("lent")), None, None);
        let j: serde_json::Value = serde_json::from_str(&args[3]).unwrap();
        assert_eq!(j, json!({ "hooks": crate::ask::hooks("/t", Some("lent")) }), "without the tools of the room nobody would answer the others");
        // Without a way for questions, sessions can still be in the room.
        for rc in [true, false] {
            let args = claude_argv(&v(&["--resume", ID]), rc, None, Some("{r}"), None);
            assert_eq!(args[..5], v(&["--resume", ID, "--mcp-config", "{r}", "--settings"]));
            let j: serde_json::Value = serde_json::from_str(&args[5]).unwrap();
            assert_eq!(j["permissions"], json!({ "allow": ["mcp__tether"] }));
            assert!(j["hooks"].is_null() && j["remoteControlAtStartup"].as_bool().unwrap_or(false) == rc);
        }
    }

    #[test]
    fn a_session_with_a_page_gets_the_mod() {
        let ear = std::path::Path::new("/t/mod/1");
        assert_eq!(with_mod(v(&["--resume", ID]), ear), v(&["--resume", ID, "--plugin-dir", "/t/mod/1"]));
        assert_eq!(with_mod(v(&["--name", "x", "--", "--version"]), ear), v(&["--name", "x", "--plugin-dir", "/t/mod/1", "--", "--version"]));
        for args in [v(&["auth", "login"]), v(&["-p", "x"]), v(&["--version"])] {
            assert_eq!(with_mod(args.clone(), ear), args);
        }
    }

    #[test]
    fn resumed_id_forms() {
        assert_eq!(resumed_id(&v(&["--resume", ID])), Some(ID));
        assert_eq!(resumed_id(&v(&["-r", ID, "--model", "x"])), Some(ID));
        assert_eq!(resumed_id(&v(&[&format!("--resume={ID}")])), Some(ID));
        // A fork does not write the original's transcript.
        assert_eq!(resumed_id(&v(&["--resume", ID, "--fork-session"])), None);
        assert_eq!(resumed_id(&v(&["--resume"])), None);
        assert_eq!(resumed_id(&v(&["--resume", "--model"])), None);
        assert_eq!(resumed_id(&v(&["attach", ID])), None);
        assert_eq!(resumed_id(&v(&[])), None);
        for (args, id) in [(&["--resume", ID][..], Some(ID)), (&["--session-id", ID], Some(ID)), (&["--resume", "x", "--fork-session"], None), (&["--session-id"], None), (&["attach", ID], None), (&[], None)] {
            assert_eq!(started_id(&v(args)), id, "{args:?}");
        }
    }

    #[test]
    fn opt_out_is_per_machine_and_account() {
        let mut cfg = AppConfig::default();
        assert!(rc_enabled(&cfg, "local", None));
        assert!(rc_enabled(&cfg, "local", Some("/u/.claude")));
        assert!(set_rc(&mut cfg, "local", Some("/u/.acc/work/"), false));
        // The same account, written with or without the trailing slash.
        assert!(!rc_enabled(&cfg, "local", Some("/u/.acc/work")));
        assert!(!rc_enabled(&cfg, "local", Some("/u/.acc/work/")));
        assert!(rc_enabled(&cfg, "local", None));
        assert!(rc_enabled(&cfg, "vm", Some("/u/.acc/work")));
        // Unset and empty are the default login.
        assert!(set_rc(&mut cfg, "vm", None, false));
        assert!(!rc_enabled(&cfg, "vm", Some("")));
        assert!(!set_rc(&mut cfg, "vm", None, false), "a second switch-off changes nothing");
        assert!(set_rc(&mut cfg, "vm", None, true));
        assert!(!cfg.remote_control_off.contains_key("vm"));
        // It round-trips through the settings file's form.
        let text = serde_json::to_string(&cfg).unwrap();
        let back: AppConfig = serde_json::from_str(&text).unwrap();
        assert!(!rc_enabled(&back, "local", Some("/u/.acc/work")));
        // An older file without the key: everything on.
        let old: AppConfig = serde_json::from_str(r#"{"machines":["vm"]}"#).unwrap();
        assert!(rc_enabled(&old, "vm", None));
    }

    #[test]
    fn bridge_suffix_drops_the_kind_prefix_only() {
        assert_eq!(bridge_suffix("session_01TestAbCd"), "01TestAbCd");
        assert_eq!(bridge_suffix("cse_01TestAbCd"), "01TestAbCd");
        assert_eq!(bridge_suffix("01TestAbCd"), "01TestAbCd");
        assert_eq!(bridge_suffix("Session_01"), "Session_01");
        assert_eq!(bridge_suffix("_x"), "_x");
        assert_eq!(bridge_suffix("session_"), "session_");
    }

    fn pd(name: &str, dir: &str) -> ProfileDir {
        ProfileDir { name: name.into(), dir: dir.into(), env: Some(dir.into()), removable: false, active: false }
    }

    #[test]
    fn remote_registry_lines_become_entries() {
        let dirs = vec![pd("Default", "/home/r/.claude"), pd("Alt", "/home/r/alt")];
        let me = std::process::id();
        let text = format!(
            "noise from a start-up file\n\
             @@REG\t/home/r/.claude\t1\t\t{{\"pid\":{me},\"sessionId\":\"{ID}\",\"cwd\":\"/srv/app\",\"bridgeSessionId\":\"session_01abc\",\"updatedAt\":5}}\n\
             @@REG\t/home/r/.claude\t1\t\t{{\"pid\":{me},\"sessionId\":\"{ID}\",\"cwd\":\"/srv/app\",\"bridgeSessionId\":\"session_01abc\"}}\n\
             @@REG\t/home/r/.claude-x\t0\t\t{{\"pid\":77,\"sessionId\":\"{ID}\",\"cwd\":\"/srv/old\",\"bridgeSessionId\":\"session_01old\"}}\n\
             @@REG\t/home/r/alt\t1\t\t{{\"pid\":78,\"sessionId\":\"{ID}\",\"cwd\":\"/srv/x\"}}\n\
             @@REG\t/home/r/alt\t1\t\t{{\"pid\":79,\"sessionId\":\"not-an-id\",\"bridgeSessionId\":\"session_01y\"}}\n\
             @@REG\t/home/r/alt\t1\t\t{{\"pid\":80,\"sessionId\":\"{ID}\",\"bridgeSessionId\":\"$(rm -rf x)\"}}\n"
        );
        let got = finish(parse_remote_bridge("vm", &dirs, &text));
        assert_eq!(got.len(), 2, "{got:#?}");
        let live = &got[0];
        assert_eq!(
            (live.bridge_session_id.as_str(), live.profile_name.as_str(), live.cwd.as_str(), live.pid, live.live),
            ("session_01abc", "Default", "/srv/app", Some(me), true)
        );
        assert_eq!(live.machine, "vm");
        assert_eq!(live.env_config_dir.as_deref(), Some("/home/r/.claude"));
        // A dir found by the glob but not configured: named after its folder.
        let old = &got[1];
        assert_eq!((old.profile_name.as_str(), old.live, old.config_dir.as_str()), (".claude-x", false, "/home/r/.claude-x"));
    }

    #[test]
    fn the_registry_beats_a_transcript_of_the_same_session() {
        let dirs = vec![pd("Main", "/u/.claude")];
        let reg = BridgeEntry {
            bridge_session_id: "session_01Q".into(),
            machine: "local".into(),
            profile_name: "Main".into(),
            config_dir: "/u/.claude".into(),
            env_config_dir: None,
            session_id: ID.into(),
            cwd: "/w".into(),
            pid: Some(5),
            live: true,
            source: "registry".into(),
            updated_at: 1,
        };
        let tr = transcript_entry("local", &dirs, &format!("/u/.claude/projects/-w/{ID}.jsonl"), ID.into(), "/w".into(), "cse_01Q".into(), 9);
        assert_eq!(tr.profile_name, "Main");
        let other = transcript_entry("local", &dirs, "/elsewhere/x.jsonl", ID.into(), "/w".into(), "cse_01R".into(), 3);
        let got = finish(vec![tr, reg.clone(), other]);
        assert_eq!(got.len(), 2, "{got:#?}");
        assert_eq!(got[0], reg);
        assert_eq!(got[1].bridge_session_id, "cse_01R");
    }

    #[test]
    fn a_persona_is_in_no_bridge_map() {
        let dirs = vec![pd("Main", "/u/.claude")];
        let of = |cwd: &str, bridge: &str| transcript_entry("vm", &dirs, "/x.jsonl", ID.into(), cwd.into(), bridge.into(), 9);
        let text = format!("@@REG\t/u/.claude\t1\t\t{{\"pid\":78,\"sessionId\":\"{ID}\",\"cwd\":\"/u/.config/tether/persona/home\",\"bridgeSessionId\":\"session_01P\"}}\n");
        let mut all = parse_remote_bridge("vm", &dirs, &text);
        assert_eq!(all.len(), 1);
        all.extend([of("/u/.config/tether/persona/home", "cse_01P"), of("/w", "cse_01R")]);
        assert_eq!(finish(all).iter().map(|e| e.cwd.as_str()).collect::<Vec<_>>(), ["/w"]);
    }

    #[cfg(unix)]
    #[test]
    fn the_remote_script_reads_only() {
        let s = remote_bridge_script(&[pd("Alt", "/home/r/my alt")]);
        assert!(s.contains("reg '/home/r/my alt'\n"), "{s}");
        for bad in ["rm ", "mv ", "> \"$", ">>", "kill -9", "kill -TERM", "claude "] {
            assert!(!s.contains(bad), "{bad:?} in the script");
        }
        // It runs under sh and prints nothing for a home without config dirs.
        let home = std::env::temp_dir().join(format!("tether-bridge-{}", std::process::id()));
        std::fs::create_dir_all(home.join(".claude/sessions")).unwrap();
        let me = std::process::id();
        std::fs::write(
            home.join(format!(".claude/sessions/{me}.json")),
            format!("{{\"pid\":{me},\"sessionId\":\"{ID}\",\"cwd\":\"/w\",\n\"bridgeSessionId\":\"session_01Z\"}}"),
        )
        .unwrap();
        std::fs::write(home.join(".claude.json"), "{}").unwrap();
        let out = std::process::Command::new("/bin/sh")
            .args(["-c", &remote_bridge_script(&[])])
            .env("HOME", &home)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(out.status.success(), "{text}");
        let got = parse_remote_bridge("vm", &[], &text);
        assert_eq!(got.len(), 1, "{text}");
        assert_eq!((got[0].bridge_session_id.as_str(), got[0].live), ("session_01Z", true));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[cfg(unix)]
    #[test]
    fn our_own_children_are_not_elsewhere() {
        let me = std::process::id();
        let mut started = HashSet::new();
        assert!(!descends_from(me, &started));
        started.insert(me);
        assert!(descends_from(me, &started));
        let mut child = std::process::Command::new("/bin/sleep").arg("30").spawn().unwrap();
        let mut parents = HashSet::new();
        parents.insert(me);
        assert!(descends_from(child.id(), &parents), "a child of a started process is ours");
        let _ = child.kill();
        let _ = child.wait();
        // Remote machines are left to the page.
        assert_eq!(live_elsewhere("vm", &v(&["--resume", ID]), |_| false), None);
    }
}
