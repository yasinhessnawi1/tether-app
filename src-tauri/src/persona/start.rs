//! How a persona's Claude is started: with Tether's own tools and no others, without the settings,
//! the notes and the instructions that sessions of work get.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use serde_json::{json, Value};

use super::bounds::Bounds;
use super::{hook, lock, tools};
use crate::ssh::{run_with_timeout, sh_quote};
use crate::util;

/// The first Claude Code that knows everything a persona needs.
const SINCE: [u32; 3] = [2, 1, 335];
/// All others of Claude's own. `--tools ""` leaves them out already; this holds if that ever changes.
const NEVER: [&str; 11] = ["Bash", "Read", "Edit", "Write", "WebFetch", "WebSearch", "Agent", "Skill", "SendMessage", "ListAgents", "Artifact"];

/// For `--settings`.
pub fn settings(exe: &str, sock: &str) -> Value {
    let run = |what: &str| format!("{} {what} {}", sh_quote(exe), sh_quote(sock));
    let hooks: serde_json::Map<String, Value> = hook::EVENTS
        .iter()
        .map(|(event, seconds)| {
            let mut one = json!({ "type": "command", "command": run("--persona-hook"), "timeout": seconds });
            if *event == "UserPromptSubmit" {
                // Words that Tether has not looked at do not go through.
                one["onFailure"] = json!("block");
            }
            (event.to_string(), json!([{ "hooks": [one] }]))
        })
        .collect();
    json!({
        "permissions": { "allow": [format!("mcp__{}", tools::NAME)], "deny": NEVER },
        "crossSessionInbound": "refuse",
        "disableRemoteControl": true,
        "disableClaudeAiConnectors": true,
        "disableBundledSkills": true,
        "disableAgentView": true,
        "enableArtifact": false,
        "autoMemoryEnabled": false,
        "awaySummaryEnabled": false,
        "promptSuggestionEnabled": false,
        "idleCompaction": false,
        "autoContinueAtUsageLimit": false,
        "claudeMdExcludes": ["**/CLAUDE.md", "**/CLAUDE.local.md", "**/.claude/rules/**"],
        "statusLine": { "type": "command", "command": run("--status-line persona") },
        "hooks": hooks,
    })
}

/// `session`: a new id, or with `new` false the one to go on with. `instructions`: a file. Nothing the
/// person says stands here: every program of theirs can read the arguments of another one.
pub fn argv(new: bool, session: &str, name: &str, bounds: &Bounds, exe: &str, sock: &str, instructions: &str) -> Vec<String> {
    let servers = json!({ "mcpServers": { (tools::NAME): { "command": exe, "args": ["--persona-tools", sock], "alwaysLoad": true } } });
    let mut out: Vec<String> = Vec::new();
    let mut add = |all: &[&str]| out.extend(all.iter().map(|s| s.to_string()));
    add(&["--model", &bounds.model, "--effort", &bounds.effort, "--name", name]);
    add(&[if new { "--session-id" } else { "--resume" }, session]);
    add(&["--system-prompt-file", instructions, "--tools", "", "--disable-slash-commands", "--no-chrome"]);
    add(&["--permission-mode", "dontAsk", "--setting-sources", "project"]);
    add(&["--strict-mcp-config", "--mcp-config", &servers.to_string(), "--settings", &settings(exe, sock).to_string()]);
    out
}

/// `said`: such as "2.1.335".
fn new_enough(said: &str) -> Result<(), String> {
    let first = said.split_whitespace().next().unwrap_or_default();
    let numbers: Vec<u32> = first.split('.').map_while(|n| n.split('-').next()?.parse().ok()).collect();
    let [a, b, c, ..] = numbers[..] else { return Err("Claude Code does not say which version it is.".into()) };
    if [a, b, c] >= SINCE {
        return Ok(());
    }
    Err(format!("Claude Code {first} is too old for a persona. It needs {}.{}.{} or later.", SINCE[0], SINCE[1], SINCE[2]))
}

pub fn claude_is_new_enough(account: Option<&str>) -> Result<(), String> {
    new_enough(&claude_version(account)?)
}

/// `claude --version` prints such as "2.1.335 (Claude Code)", and this is the number. Asked once for each
/// Claude Code that is installed. Also waits for the login shell's environment, so that the start itself
/// does not.
pub fn claude_version(account: Option<&str>) -> Result<String, String> {
    static ASKED: Mutex<Option<HashMap<PathBuf, (SystemTime, String)>>> = Mutex::new(None);
    let bin = PathBuf::from(util::claude_bin());
    let changed = std::fs::metadata(&bin).and_then(|m| m.modified()).map_err(|_| "Claude Code was not found on this computer.")?;
    let env = util::claude_env(account);
    let mut asked = lock(&ASKED);
    let asked = asked.get_or_insert_default();
    if let Some((_, said)) = asked.get(&bin).filter(|(at, _)| *at == changed) {
        return Ok(said.clone());
    }
    let mut cmd = Command::new(&bin);
    cmd.arg("--version").env_clear().envs(env).current_dir("/");
    let (ok, out, _) = run_with_timeout(cmd, None, Duration::from_secs(15)).map_err(|e| format!("Claude Code does not start: {e}"))?;
    if !ok {
        return Err("Claude Code does not say which version it is.".into());
    }
    let said = String::from_utf8_lossy(&out).split_whitespace().next().unwrap_or_default().to_string();
    asked.insert(bin, (changed, said.clone()));
    Ok(said)
}

/// Its folder has nothing in it. A file there would be read as instructions, so it is named and left.
pub fn empty_home(home: &Path) -> Result<(), String> {
    let failed = |e: std::io::Error| format!("{}: {e}", home.display());
    std::fs::create_dir_all(home).map_err(failed)?;
    match std::fs::read_dir(home).map_err(failed)?.next() {
        None => Ok(()),
        Some(Err(e)) => Err(failed(e)),
        Some(Ok(e)) => Err(format!("Its folder has to be empty, and there is something in it: {}. Look at it and take it away.", e.path().display())),
    }
}

/// Held while it is awake. The system lets go of it when this Tether ends in any way.
pub fn only_here(dir: &Path) -> Result<std::fs::File, String> {
    let path = dir.join("lock");
    let failed = |e: std::io::Error| format!("{}: {e}", path.display());
    let file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&path).map_err(failed)?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(std::fs::TryLockError::WouldBlock) => Err("It is awake in another Tether.".into()),
        Err(std::fs::TryLockError::Error(e)) => Err(failed(e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machines::tests::temp_dir;

    #[test]
    fn the_command_line_is_exactly_this() {
        let b = Bounds { model: "opus".into(), effort: "high".into(), ..Bounds::default() };
        let exe = "/Applications/My Tether.app/tether";
        let args = argv(true, "11111111-1111-4111-8111-111111111111", "Ada", &b, exe, "/c/persona/run-1.sock", "/c/persona/instructions-varde.txt");
        let (servers, own) = (args[args.len() - 3].clone(), args[args.len() - 1].clone());
        assert_eq!(
            args[..args.len() - 3],
            [
                "--model", "opus", "--effort", "high", "--name", "Ada", "--session-id", "11111111-1111-4111-8111-111111111111", "--system-prompt-file", "/c/persona/instructions-varde.txt",
                "--tools", "", "--disable-slash-commands", "--no-chrome", "--permission-mode", "dontAsk", "--setting-sources", "project", "--strict-mcp-config", "--mcp-config",
            ]
        );
        assert_eq!(args[args.len() - 2], "--settings");
        assert_eq!(serde_json::from_str::<Value>(&servers).unwrap(), json!({ "mcpServers": { "persona": { "command": exe, "args": ["--persona-tools", "/c/persona/run-1.sock"], "alwaysLoad": true } } }));
        assert_eq!(serde_json::from_str::<Value>(&own).unwrap(), settings(exe, "/c/persona/run-1.sock"));
        let on = argv(false, "x", "Ada", &b, exe, "s", "i");
        assert_eq!(on[6..8], ["--resume", "x"]);
        assert!(!on.contains(&"--session-id".to_string()));
    }

    #[test]
    fn the_settings_are_exactly_these() {
        let command = "'/x y/tether' --persona-hook '/c d/run-1.sock'";
        let hook = |seconds: u64| json!([{ "hooks": [{ "type": "command", "command": command, "timeout": seconds }] }]);
        let mut prompt = hook(8);
        prompt[0]["hooks"][0]["onFailure"] = json!("block");
        assert_eq!(
            settings("/x y/tether", "/c d/run-1.sock"),
            json!({
                "permissions": { "allow": ["mcp__persona"], "deny": ["Bash", "Read", "Edit", "Write", "WebFetch", "WebSearch", "Agent", "Skill", "SendMessage", "ListAgents", "Artifact"] },
                "crossSessionInbound": "refuse",
                "disableRemoteControl": true, "disableClaudeAiConnectors": true, "disableBundledSkills": true, "disableAgentView": true,
                "enableArtifact": false, "autoMemoryEnabled": false, "awaySummaryEnabled": false, "promptSuggestionEnabled": false, "idleCompaction": false, "autoContinueAtUsageLimit": false,
                "claudeMdExcludes": ["**/CLAUDE.md", "**/CLAUDE.local.md", "**/.claude/rules/**"],
                "statusLine": { "type": "command", "command": "'/x y/tether' --status-line persona '/c d/run-1.sock'" },
                "hooks": { "SessionStart": hook(10), "UserPromptSubmit": prompt, "MessageDisplay": hook(2), "Stop": hook(10), "Interrupt": hook(5), "StopFailure": hook(10) },
            })
        );
    }

    #[test]
    fn an_old_claude_is_refused() {
        for good in ["2.1.335 (Claude Code)\n", "2.1.400", "2.2.0", "3.0.0-beta.1 (Claude Code)"] {
            assert_eq!(new_enough(good), Ok(()), "{good}");
        }
        for old in ["2.1.334 (Claude Code)", "2.0.999", "1.9.999"] {
            let why = new_enough(old).unwrap_err();
            assert!(why.contains("too old") && why.contains("2.1.335"), "{why}");
        }
        for odd in ["", "Claude Code", "2.1", "2.x.335"] {
            assert!(new_enough(odd).unwrap_err().contains("does not say"), "{odd}");
        }
    }

    #[test]
    fn two_tethers_do_not_both_have_it() {
        let dir = temp_dir("persona-lock");
        let first = only_here(&dir).unwrap();
        assert_eq!(only_here(&dir).unwrap_err(), "It is awake in another Tether.");
        drop(first);
        assert!(only_here(&dir).is_ok());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
