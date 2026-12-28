//! Shared helpers. CONTRACT FILE.
use std::path::Path;
#[cfg(unix)]
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
#[cfg(unix)]
use std::time::Duration;

use crate::os::Text;
use crate::os;

/// This Mac's home directory.
pub fn home() -> String {
    dirs::home_dir()
        .map(|p| p.text())
        .unwrap_or_else(|| "/".into())
}

/// Expand a leading `~` or `~/`.
pub fn expand_tilde(p: &str) -> String {
    let p = os::slashes(p);
    if p == "~" {
        return home();
    }
    match p.strip_prefix("~/") {
        Some(rest) => format!("{}/{}", home().trim_end_matches('/'), rest),
        None => p,
    }
}

type Env = Vec<(String, String)>;

fn get<'a>(env: &'a [(String, String)], key: &str) -> Option<&'a str> {
    env.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

/// The first `name` on `path` that is a file this user may run.
fn find_on_path(name: &str, path: &str) -> Option<String> {
    // npm leaves a script on Windows, the installer a program.
    let names = if cfg!(windows) { vec![format!("{name}.exe"), format!("{name}.cmd")] } else { vec![name.to_string()] };
    path.split(os::PATH_SEP)
        .map(Path::new)
        .filter(|d| d.is_absolute())
        .flat_map(|d| names.iter().map(move |n| d.join(n)))
        .find(|p| os::may_run(p))
        .map(|p| p.text())
}

/// For the system's own quit question, where no page is there to say it.
#[cfg(any(feature = "gui", test))]
pub fn told_if_not_kept(kept: Result<(), String>, tell: impl FnOnce(String)) {
    if let Err(e) = kept {
        tell(format!("The sessions could not be kept running, so Tether did not quit. Nothing has ended.\n\n{e}"));
    }
}

/// The shell a terminal tab runs, and its argument.
pub fn shell(env: &[(String, String)]) -> (String, &'static str) {
    if cfg!(windows) {
        let found = |n| get(env, "PATH").and_then(|p| find_on_path(n, p));
        return (found("pwsh").or_else(|| found("powershell")).unwrap_or_else(|| "powershell.exe".into()), "-NoLogo");
    }
    (login_shell(get(env, "SHELL")), "-l")
}

/// `$SHELL` where it names a shell, else the one of the user's account: a service is often started
/// without the variable. Else one that every system has.
fn login_shell(said: Option<&str>) -> String {
    let runs = |s: &str| s.starts_with('/') && !s.ends_with("/nologin") && !s.ends_with("/false") && os::may_run(Path::new(s));
    #[cfg(unix)]
    let account = account_shell();
    #[cfg(windows)]
    let account: Option<String> = None;
    let usual = [if cfg!(target_os = "macos") { "/bin/zsh" } else { "/bin/bash" }, "/bin/sh"];
    let found = [said, account.as_deref()].into_iter().flatten().chain(usual).find(|s| runs(s));
    found.unwrap_or("/bin/sh").to_string()
}

#[cfg(unix)]
fn account_shell() -> Option<String> {
    let mut buf = vec![0 as libc::c_char; 16 * 1024];
    // SAFETY: plain data, filled in by the call; the texts it points to lie in `buf`, which outlives them.
    unsafe {
        let mut entry: libc::passwd = std::mem::zeroed();
        let mut found = std::ptr::null_mut();
        let failed = libc::getpwuid_r(libc::getuid(), &mut entry, buf.as_mut_ptr(), buf.len(), &mut found);
        if failed != 0 || found.is_null() || entry.pw_shell.is_null() {
            return None;
        }
        Some(std::ffi::CStr::from_ptr(entry.pw_shell).to_string_lossy().into_owned())
    }
}

/// Where `claude` is: the test override as given, else the usual install
/// folders under `home`, else the first one on `path`, else the bare name.
pub fn resolve_claude_bin(home: &str, env_override: Option<&str>, path: Option<&str>) -> String {
    if let Some(bin) = env_override.map(str::trim).filter(|b| !b.is_empty()) {
        return bin.to_string();
    }
    for c in [
        #[cfg(windows)]
        format!("{home}/.local/bin/claude.exe"),
        #[cfg(unix)]
        format!("{home}/.local/bin/claude"),
        format!("{home}/.claude/local/claude"),
        "/opt/homebrew/bin/claude".to_string(),
        "/usr/local/bin/claude".to_string(),
    ] {
        if Path::new(&c).exists() {
            return c;
        }
    }
    path.and_then(|p| find_on_path("claude", p))
        .map(behind_script)
        .unwrap_or_else(|| "claude".to_string())
}

/// npm puts a script before the program on Windows. Run through it, cmd would read the arguments
/// once more and change what stands in them. An old Claude Code is no program of its own: there the
/// script stays.
fn behind_script(found: String) -> String {
    let script = Path::new(&found);
    if !script.extension().is_some_and(|e| e.eq_ignore_ascii_case("cmd")) {
        return found;
    }
    let text = std::fs::read_to_string(script).unwrap_or_default();
    let name = script.file_stem().map(|n| format!("\\{}.exe", n.text().to_lowercase())).unwrap_or_default();
    let inside = |q: &str| q.strip_prefix("%dp0%\\").or_else(|| q.strip_prefix("%~dp0\\")).filter(|_| q.to_lowercase().ends_with(&name)).map(|p| p.replace('\\', "/"));
    let program = text.split('"').skip(1).step_by(2).find_map(inside).map(|p| script.with_file_name(p));
    program.filter(|p| p.is_file()).map(|p| p.text()).unwrap_or(found)
}

/// Absolute path of the local `claude` binary. `TETHER_CLAUDE_BIN` overrides it.
pub fn claude_bin() -> String {
    static BIN: OnceLock<String> = OnceLock::new();
    if let Some(bin) = BIN.get() {
        return bin.clone();
    }
    let found = (|| {
        let h = home();
        let over = std::env::var("TETHER_CLAUDE_BIN").ok();
        let found = resolve_claude_bin(&h, over.as_deref(), None);
        if found != "claude" {
            return found;
        }
        // An install under nvm, volta or the like is on the login shell's PATH.
        resolve_claude_bin(&h, None, get(child_env_source(), "PATH"))
    })();
    // It may still be installed while Tether runs.
    if found != "claude" {
        let _ = BIN.set(found.clone());
    }
    found
}

#[cfg(feature = "gui")]
/// GitHub's own program, where the login shell or the usual install folders have it.
pub fn find_gh(env: &[(String, String)]) -> Option<String> {
    let more = if cfg!(windows) { "C:/Program Files/GitHub CLI" } else { "/opt/homebrew/bin:/usr/local/bin" };
    get(env, "PATH").and_then(|p| find_on_path("gh", p)).or_else(|| find_on_path("gh", more))
}

pub fn has_claude() -> bool {
    Path::new(&claude_bin()).is_file()
}

/// Writes a program for a test. A process that another test starts at that moment would hold the file open for
/// writing, and until it runs nobody can start the program ("Text file busy"). So another process writes it.
#[cfg(all(test, unix))]
pub fn write_program(path: &Path, text: &str) {
    let draft = path.with_extension("draft");
    std::fs::write(&draft, text).unwrap();
    std::fs::set_permissions(&draft, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    assert!(Command::new("/bin/cp").arg("-p").arg(&draft).arg(path).status().unwrap().success());
    std::fs::remove_file(&draft).unwrap();
}

const ENV_MARKER: &str = "\n@@TETHER_ENV\n";

/// Reads `env -0` output that follows the marker. Start-up files may print
/// anything before it; a last entry without its NUL is something printed after.
pub fn parse_login_env(out: &[u8]) -> Option<Env> {
    let marker = ENV_MARKER.as_bytes();
    let at = out.windows(marker.len()).position(|w| w == marker)?;
    let body = &out[at + marker.len()..];
    let end = body.iter().rposition(|b| *b == 0)?;
    let mut env: Env = Vec::new();
    for entry in body[..end].split(|b| *b == 0) {
        let entry = String::from_utf8_lossy(entry);
        let Some((k, v)) = entry.split_once('=') else { continue };
        let name_ok = !k.is_empty()
            && !k.starts_with(|c: char| c.is_ascii_digit())
            && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if name_ok && !env.iter().any(|(have, _)| have == k) {
            env.push((k.to_string(), v.to_string()));
        }
    }
    // A reply without PATH is not an environment.
    get(&env, "PATH").filter(|p| !p.is_empty())?;
    Some(env)
}

/// The environment of the user's login shell, as an interactive one builds it
/// (nvm and similar tools are set up in the interactive start-up file).
#[cfg(unix)]
fn capture_login_env() -> Option<Env> {
    login_env_from(&login_shell(std::env::var("SHELL").ok().as_deref()), None)
}

/// The person's shell, and where it looks for programs in a terminal that is not one of Tether's. Asked anew.
#[cfg(all(unix, any(feature = "gui", test)))]
pub fn own_path() -> Option<(String, String)> {
    let shell = login_shell(std::env::var("SHELL").ok().as_deref());
    // As the system starts it: what this app has in its PATH may come from a terminal of Tether.
    let env = login_env_from(&shell, Some("/usr/bin:/bin:/usr/sbin:/sbin"))?;
    let path = get(&env, "PATH")?.to_string();
    Some((shell, path))
}

#[cfg(all(windows, feature = "gui"))]
pub fn own_path() -> Option<(String, String)> {
    None
}

#[cfg(unix)]
fn login_env_from(shell: &str, path: Option<&str>) -> Option<Env> {
    let mut cmd = Command::new(shell);
    cmd.envs(path.map(|p| ("PATH", p)));
    cmd.args(["-l", "-i", "-c", "printf '\\n@@TETHER_ENV\\n'; /usr/bin/env -0"]);
    cmd.current_dir(home());
    // Without a controlling terminal the interactive shell cannot stop itself, or the app, by
    // reaching for the terminal the app was started from.
    os::detach(&mut cmd);
    let (_ok, out, _err) =
        crate::ssh::run_with_timeout(cmd, None, Duration::from_secs(5)).ok()?;
    parse_login_env(&out)
}

/// Windows gives every program the user's whole environment. Its names have no upper and lower
/// case there; the one that is looked for by name gets the spelling used here.
#[cfg(windows)]
fn capture_login_env() -> Option<Env> {
    Some(std::env::vars().map(|(k, v)| (if k.eq_ignore_ascii_case("PATH") { "PATH".into() } else { k }, v)).collect())
}

/// `front` followed by the entries of `rest` it does not have yet.
fn merge_path(front: &str, rest: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for p in front.split(os::PATH_SEP).chain(rest.split(os::PATH_SEP)) {
        if !p.is_empty() && !parts.contains(&p) {
            parts.push(p);
        }
    }
    parts.join(&os::PATH_SEP.to_string())
}

/// The login environment, with the PATH the app was started with kept in front
/// when a shell started it: a login shell puts the system folders first again
/// (path_helper), which would undo an order the user chose on purpose.
fn login_env_for(captured: Env, own: &[(String, String)]) -> Env {
    let mut env = captured;
    if get(own, "SHLVL").is_some() {
        if let Some(own_path) = get(own, "PATH").filter(|p| !p.is_empty()) {
            let merged = merge_path(own_path, get(&env, "PATH").unwrap_or(""));
            env.retain(|(k, _)| k != "PATH");
            env.push(("PATH".into(), merged));
        }
    }
    env
}

/// The app's own environment with the usual tool folders added to PATH: what
/// children get when the login shell's environment could not be read.
fn fallback_env(own: Env, home: &str) -> Env {
    let extra = format!("{home}/.local/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin");
    let path = match get(&own, "PATH") {
        Some(p) if !p.is_empty() => format!("{p}:{extra}"),
        _ => extra,
    };
    let mut env = own;
    env.retain(|(k, _)| k != "PATH");
    env.push(("PATH".into(), path));
    env
}

/// The app of a Mac puts no `tether` in the terminal, so its own terminals find it beside the app: last, after
/// whatever else has the name.
fn with_tether(mut env: Env) -> Env {
    let beside = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.to_str()?.to_string()));
    if let Some(dir) = beside.filter(|d| cfg!(target_os = "macos") && d.ends_with(".app/Contents/MacOS")) {
        let path = merge_path(get(&env, "PATH").unwrap_or(""), &dir);
        env.retain(|(k, _)| k != "PATH");
        env.push(("PATH".into(), path));
    }
    env
}

/// What children start from: the login shell's environment, read once. Started
/// from Finder the app itself has launchd's environment, without the user's
/// PATH and exports, so hooks and MCP servers would not find their tools.
fn child_env_source() -> &'static Env {
    static ENV: OnceLock<Env> = OnceLock::new();
    ENV.get_or_init(|| {
        let own: Env = std::env::vars().collect();
        with_tether(match capture_login_env() {
            Some(captured) => {
                LOGIN_ENV_CAPTURED.store(true, Ordering::Relaxed);
                login_env_for(captured, &own)
            }
            None => {
                // Not silent: started from Finder this means hooks and MCP servers may not find their tools.
                eprintln!("environment: the login shell gave no environment within 5 s; tabs get the app's own plus the usual tool folders");
                fallback_env(own, &home())
            }
        })
    })
}

static LOGIN_ENV_CAPTURED: AtomicBool = AtomicBool::new(false);

/// True when children get the login shell's environment, false when they get the
/// fallback. Reads the environment first if nothing has yet.
pub fn login_env_captured() -> bool {
    let _ = child_env_source();
    LOGIN_ENV_CAPTURED.load(Ordering::Relaxed)
}

/// Variables a Claude Code session gives its children. They reach the app when
/// it is started from such a session and must not reach the sessions it hosts.
fn is_session_marker(key: &str) -> bool {
    matches!(
        key,
        "CLAUDECODE"
            | "CLAUDE_CODE_CHILD_SESSION"
            | "CLAUDE_CODE_ENTRYPOINT"
            | "CLAUDE_CODE_SESSION_ID"
            | "CLAUDE_PID"
            | "AI_AGENT"
            | "CLAUDE_CODE_EXECPATH"
            | "CLAUDE_CODE_MESSAGING_SOCKET"
            | "CLAUDE_CODE_MESSAGING_TOKEN"
            | "CLAUDE_CODE_SESSION_ATTENDED"
            | "CLAUDE_CODE_STARTER_READS_FOLDER_SETTINGS"
            | "CLAUDE_CODE_CHILD_NOTES_DIR"
            | "CLAUDE_CODE_LAUNCHED_BY_SESSION_IDS"
            | "CLAUDE_CODE_SSE_PORT"
            | "CLAUDE_EFFORT"
            | "CLAUDE_JOB_DIR"
            | "COREPACK_ENABLE_AUTO_PIN"
            | "NoDefaultCurrentDirectoryInExePath"
    ) || key.starts_with("CLAUDE_BG_")
}

/// `source` made ready for a child: no session markers, no CLAUDE_CONFIG_DIR
/// (the start-up files export the account that is active elsewhere; each tab
/// sets its own), and the terminal settings xterm.js implements. Deliberate
/// settings such as CLAUDE_CODE_USE_BEDROCK stay.
fn child_env(source: &[(String, String)], home: &str) -> Env {
    // A Claude Code session sets GIT_EDITOR=true so git never waits on an
    // editor; a user's own GIT_EDITOR (vim, code --wait) must survive.
    let from_session = get(source, "CLAUDECODE").is_some();
    let mut env: Env = source
        .iter()
        .filter(|(k, v)| {
            !(is_session_marker(k)
                || (from_session && k == "GIT_EDITOR" && v == "true")
                || matches!(
                    k.as_str(),
                    "CLAUDE_CONFIG_DIR"
                        | "TERM"
                        | "COLORTERM"
                        | "TERM_PROGRAM"
                        | "TERM_PROGRAM_VERSION"
                        | "FORCE_HYPERLINK"
                        // State of the shell that was asked, not of the child.
                        | "PWD"
                        | "OLDPWD"
                        | "SHLVL"
                        | "_"
                ))
        })
        .cloned()
        .collect();
    env.push(("TERM".into(), "xterm-256color".into()));
    env.push(("COLORTERM".into(), "truecolor".into()));
    env.push(("TERM_PROGRAM".into(), "Tether".into()));
    env.push(("TERM_PROGRAM_VERSION".into(), env!("CARGO_PKG_VERSION").into()));
    // Programs only print real links to terminals they know; the pane opens them on Cmd+click.
    env.push(("FORCE_HYPERLINK".into(), "1".into()));
    if get(&env, "LANG").is_none() {
        env.push(("LANG".into(), "en_US.UTF-8".into()));
    }
    if get(&env, "HOME").is_none() {
        env.push(("HOME".into(), os::native(home)));
    }
    env
}

/// The environment for a child process: the login shell's environment without
/// the variables of a Claude Code session the app may have been started from,
/// and with the terminal settings xterm.js implements.
pub fn base_env() -> Vec<(String, String)> {
    child_env(child_env_source(), &home())
}

/// `base_env` plus CLAUDE_CONFIG_DIR when the profile needs it set.
pub fn claude_env(env_config_dir: Option<&str>) -> Vec<(String, String)> {
    let mut env = base_env();
    if let Some(d) = env_config_dir {
        env.push(("CLAUDE_CONFIG_DIR".into(), os::native(d)));
    }
    env
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> Env {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("tether-util-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn when_the_terminals_are_not_kept_somebody_hears_it() {
        told_if_not_kept(Ok(()), |_| panic!("nothing to say"));
        let mut heard = String::new();
        told_if_not_kept(Err("no room on the disk".into()), |why| heard = why);
        assert!(heard.contains("Nothing has ended") && heard.contains("no room on the disk"), "{heard}");
        // The question itself needs a window, so this much is read from its text.
        let app = include_str!("app.rs");
        let asked = &app[app.find("quit_answer(&answer)").unwrap()..];
        assert!(asked[..asked.find("None => {}").unwrap()].contains(".show(|_| {})"));
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_was_just_written_can_be_started_while_others_start() {
        let dir = temp_dir("written");
        let done = std::sync::atomic::AtomicBool::new(false);
        struct Ends<'a>(&'a std::sync::atomic::AtomicBool);
        impl Drop for Ends<'_> {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Relaxed);
            }
        }
        std::thread::scope(|s| {
            // Also when this one panics, or the others would never end.
            let ends = Ends(&done);
            for _ in 0..4 {
                s.spawn(|| {
                    while !done.load(Ordering::Relaxed) {
                        let _ = Command::new("/usr/bin/true").status();
                    }
                });
            }
            let all = (0..60).map(|n| {
                let program = dir.join(n.to_string());
                write_program(&program, "#!/bin/sh\n");
                Command::new(&program).status()
            });
            let failed = all.filter(|r| r.is_err()).count();
            drop(ends);
            assert_eq!(failed, 0);
        });
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn make_exe(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    }

    #[test]
    fn login_env_is_read_after_the_marker() {
        let mut out = Vec::new();
        out.extend_from_slice(b"Now using node v22.23.2 (npm v10)\nFAKE=1\0not ours\n");
        out.extend_from_slice(b"\n@@TETHER_ENV\n");
        out.extend_from_slice(b"PATH=/a/bin:/usr/bin\0HOME=/Users/ola\0");
        out.extend_from_slice(b"MULTI=line one\nline two\0EMPTY=\0EQ=a=b=c\0");
        out.extend_from_slice(b"BASH_FUNC_x%%=() { :; }\0novalue\0=x\0PATH=/second\0");
        out.extend_from_slice(b"logout message printed by .zlogout\n");
        let got = parse_login_env(&out).expect("environment");
        assert_eq!(
            got,
            env(&[
                ("PATH", "/a/bin:/usr/bin"),
                ("HOME", "/Users/ola"),
                ("MULTI", "line one\nline two"),
                ("EMPTY", ""),
                ("EQ", "a=b=c"),
            ])
        );
    }

    #[test]
    fn login_env_without_marker_or_path_is_refused() {
        assert_eq!(parse_login_env(b""), None);
        assert_eq!(parse_login_env(b"PATH=/usr/bin\0HOME=/h\0"), None);
        assert_eq!(parse_login_env(b"noise\n@@TETHER_ENV\n"), None);
        assert_eq!(parse_login_env(b"\n@@TETHER_ENV\nHOME=/h\0"), None);
        assert_eq!(parse_login_env(b"\n@@TETHER_ENV\nPATH=\0"), None);
        // Cut off before the first NUL: nothing is complete.
        assert_eq!(parse_login_env(b"\n@@TETHER_ENV\nPATH=/usr/bin"), None);
    }

    #[test]
    fn child_env_strips_session_markers_only() {
        let source = env(&[
            ("PATH", "/nvm/bin:/usr/bin"),
            ("HOME", "/Users/ola"),
            ("CLAUDECODE", "1"),
            ("CLAUDE_CODE_ENTRYPOINT", "cli"),
            ("CLAUDE_CODE_SSE_PORT", "1234"),
            ("CLAUDE_CODE_CHILD_SESSION", "1"),
            ("CLAUDE_CODE_SESSION_ID", "abc"),
            ("CLAUDE_PID", "42"),
            ("CLAUDE_EFFORT", "high"),
            ("AI_AGENT", "claude-code"),
            ("CLAUDE_BG_ISOLATION", "x"),
            ("CLAUDE_JOB_DIR", "/j"),
            ("GIT_EDITOR", "true"),
            ("COREPACK_ENABLE_AUTO_PIN", "0"),
            ("NoDefaultCurrentDirectoryInExePath", "1"),
            ("CLAUDE_CONFIG_DIR", "/active/account"),
            ("CLAUDE_CODE_USE_BEDROCK", "1"),
            ("CLAUDE_CODE_MAX_OUTPUT_TOKENS", "64000"),
            ("ANTHROPIC_MODEL", "x"),
            ("TERM", "dumb"),
            ("TERM_PROGRAM", "Apple_Terminal"),
            ("TERM_PROGRAM_VERSION", "455"),
            ("PWD", "/somewhere"),
            ("SHLVL", "2"),
            ("LANG", "nb_NO.UTF-8"),
        ]);
        let got = child_env(&source, "/Users/ola");
        let mut keys: Vec<&str> = got.iter().map(|(k, _)| k.as_str()).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "ANTHROPIC_MODEL",
                "CLAUDE_CODE_MAX_OUTPUT_TOKENS",
                "CLAUDE_CODE_USE_BEDROCK",
                "COLORTERM",
                "FORCE_HYPERLINK",
                "HOME",
                "LANG",
                "PATH",
                "TERM",
                "TERM_PROGRAM",
                "TERM_PROGRAM_VERSION",
            ]
        );
        assert_eq!(get(&got, "PATH"), Some("/nvm/bin:/usr/bin"));
        assert_eq!(get(&got, "TERM"), Some("xterm-256color"));
        assert_eq!(get(&got, "TERM_PROGRAM"), Some("Tether"));
        assert_eq!(get(&got, "LANG"), Some("nb_NO.UTF-8"));
    }

    #[test]
    fn child_env_keeps_a_chosen_git_editor() {
        let mine = child_env(&env(&[("GIT_EDITOR", "vim"), ("CLAUDECODE", "1")]), "/h");
        assert_eq!(get(&mine, "GIT_EDITOR"), Some("vim"));
        let outside = child_env(&env(&[("GIT_EDITOR", "true")]), "/h");
        assert_eq!(get(&outside, "GIT_EDITOR"), Some("true"));
    }

    #[test]
    fn child_env_fills_in_lang_and_home() {
        let got = child_env(&env(&[("PATH", "/usr/bin")]), "/Users/ola");
        assert_eq!(get(&got, "LANG"), Some("en_US.UTF-8"));
        assert_eq!(get(&got, "HOME"), Some(os::native("/Users/ola").as_str()));
    }

    #[cfg(unix)]
    #[test]
    fn launch_path_stays_in_front_only_when_a_shell_started_the_app() {
        let captured = env(&[("PATH", "/usr/bin:/bin:/nvm/bin:/fake/bin"), ("X", "1")]);

        // Finder: launchd's PATH says nothing about what the user wants.
        let finder = env(&[("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")]);
        let got = login_env_for(captured.clone(), &finder);
        assert_eq!(get(&got, "PATH"), Some("/usr/bin:/bin:/nvm/bin:/fake/bin"));

        let shell = env(&[("PATH", "/fake/bin:/usr/bin"), ("SHLVL", "1")]);
        let got = login_env_for(captured, &shell);
        assert_eq!(get(&got, "PATH"), Some("/fake/bin:/usr/bin:/bin:/nvm/bin"));
        assert_eq!(get(&got, "X"), Some("1"));
    }

    #[test]
    fn fallback_env_adds_the_tool_folders() {
        let got = fallback_env(env(&[("PATH", "/usr/bin"), ("A", "b")]), "/Users/ola");
        assert_eq!(
            get(&got, "PATH"),
            Some("/usr/bin:/Users/ola/.local/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin")
        );
        assert_eq!(get(&got, "A"), Some("b"));
        let got = fallback_env(Vec::new(), "/h");
        assert!(get(&got, "PATH").unwrap().starts_with("/h/.local/bin:"));
    }

    #[cfg(unix)]
    #[test]
    fn resolve_claude_bin_order() {
        let home = temp_dir("claude-home");
        let h = home.text();
        let on_path = temp_dir("claude-path");
        let path = format!("/nonexistent/bin:{}", on_path.display());

        // The override is used as given, even when it does not exist.
        assert_eq!(resolve_claude_bin(&h, Some("/nonexistent/claude"), Some(&path)), "/nonexistent/claude");

        // Nothing installed under home. The fixed system folders come before
        // PATH, so the rest only holds on a machine without claude there.
        let system = ["/opt/homebrew/bin/claude", "/usr/local/bin/claude"]
            .iter()
            .any(|p| Path::new(p).exists());
        if !system {
            assert_eq!(resolve_claude_bin(&h, None, None), "claude");
            assert_eq!(resolve_claude_bin(&h, Some("  "), Some(&path)), "claude");

            // A file that cannot be run is not a match.
            let plain = on_path.join("claude");
            std::fs::write(&plain, "").unwrap();
            assert_eq!(resolve_claude_bin(&h, None, Some(&path)), "claude");
            make_exe(&plain);
            assert_eq!(resolve_claude_bin(&h, None, Some(&path)), plain.text());
        }

        // An install under home wins over PATH; ~/.local/bin wins over ~/.claude/local.
        let local = home.join(".claude/local/claude");
        make_exe(&local);
        assert_eq!(resolve_claude_bin(&h, None, Some(&path)), local.text());
        let native = home.join(".local/bin/claude");
        make_exe(&native);
        assert_eq!(resolve_claude_bin(&h, None, Some(&path)), native.text());

        let _ = std::fs::remove_dir_all(&home);
        let _ = std::fs::remove_dir_all(&on_path);
    }

    #[cfg(unix)]
    #[test]
    fn merge_path_keeps_order_and_drops_repeats() {
        assert_eq!(merge_path("/a:/b", "/b:/c:/a:/d"), "/a:/b:/c:/d");
        assert_eq!(merge_path("", "/x::/y"), "/x:/y");
    }

    #[cfg(unix)]
    #[test]
    fn a_shell_is_found_without_the_variable() {
        assert_eq!(login_shell(Some("/bin/sh")), "/bin/sh");
        for wrong in [None, Some(""), Some("zsh"), Some("/nonexistent/zsh"), Some("/usr/sbin/nologin"), Some("/bin")] {
            let s = login_shell(wrong);
            assert!(s.starts_with('/') && os::may_run(Path::new(&s)), "{wrong:?} gives {s}");
        }
        assert!(os::may_run(Path::new(&shell(&[]).0)));
    }

    #[test]
    fn the_program_behind_the_script_of_npm_is_started() {
        let npm = temp_dir("npm-script");
        let cmd = npm.join("claude.cmd");
        let head = "@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\nSETLOCAL\r\nCALL :find_dp0\r\n";
        let native = r#""%dp0%\node_modules\@anthropic-ai\claude-code\bin\claude.exe"   %*"#;
        std::fs::write(&cmd, format!("{head}{native}\r\n")).unwrap();
        assert_eq!(behind_script(cmd.text()), cmd.text(), "it is not there");
        let program = npm.join("node_modules/@anthropic-ai/claude-code/bin/claude.exe");
        make_exe(&program);
        assert_eq!(behind_script(cmd.text()), program.text());
        // The older one runs node, which may lie beside the script.
        make_exe(&npm.join("node.exe"));
        std::fs::write(&cmd, format!("{head}IF EXIST \"%dp0%\\node.exe\" (\r\n  SET \"_prog=%dp0%\\node.exe\"\r\n)\r\n\"%_prog%\"  \"%dp0%\\node_modules\\@anthropic-ai\\claude-code\\cli.js\" %*\r\n")).unwrap();
        assert_eq!(behind_script(cmd.text()), cmd.text());
        assert_eq!(behind_script("/x/claude".into()), "/x/claude");
        std::fs::remove_dir_all(&npm).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn where_a_terminal_of_the_person_looks_is_not_where_this_program_does() {
        let env = login_env_from("/bin/sh", Some("/usr/bin:/bin:/made-up")).unwrap();
        let path = get(&env, "PATH").unwrap();
        let own = std::env::var("PATH").unwrap();
        assert!(path.contains("/bin") && !path.contains("target/debug"), "{path}, this one: {own}");
        assert!(own_path().is_some_and(|(shell, path)| shell.starts_with('/') && !path.is_empty()));
    }

    #[cfg(windows)]
    #[test]
    fn claude_is_found_where_windows_installs_it() {
        let home = temp_dir("claude-win");
        let (h, npm) = (home.text(), home.join("npm"));
        let path = format!("relative;{}", npm.display());
        assert_eq!(resolve_claude_bin(&h, None, Some(&path)), "claude");
        make_exe(&npm.join("claude.cmd"));
        assert_eq!(resolve_claude_bin(&h, None, Some(&path)), npm.join("claude.cmd").text());
        make_exe(&home.join(".local/bin/claude.exe"));
        assert_eq!(resolve_claude_bin(&h, None, Some(&path)), home.join(".local/bin/claude.exe").text());
        assert_eq!(merge_path(r"C:\a;C:\b", r"C:\b;C:\c"), r"C:\a;C:\b;C:\c");
        assert_eq!(claude_env(Some("C:/x/y")).last().unwrap().1, r"C:\x\y");
        std::fs::remove_dir_all(&home).unwrap();
    }
}
