//! A first look: what the real Claude Code does with a push in auto mode, and what its hooks hear.
#![cfg(unix)]
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tether_lib::pty::{Doing, PtyManager};
use tether_lib::types::PtySpec;

mod stage;

fn git(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git").args(args).current_dir(dir).env("GIT_CONFIG_GLOBAL", "/dev/null").output().unwrap();
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)).trim().into()
}

fn repo(work: &Path, far: &Path) {
    let _ = std::fs::remove_dir_all(far);
    let _ = std::fs::remove_dir_all(work.join(".git"));
    git(work, &["init", "-q", "--bare", far.to_str().unwrap()]);
    git(work, &["init", "-q", "-b", "main"]);
    git(work, &["config", "user.name", "Test"]);
    git(work, &["config", "user.email", "test@example.com"]);
    git(work, &["remote", "add", "origin", far.to_str().unwrap()]);
    git(work, &["commit", "-q", "--allow-empty", "-m", "one"]);
    git(work, &["push", "-q", "origin", "main"]);
    git(work, &["switch", "-q", "-c", "own"]);
    git(work, &["commit", "-q", "--allow-empty", "-m", "two"]);
}

#[test]
fn a_first_look() {
    let Some(st) = stage::stage("guard") else { return };
    let (work, far, heard) = (Path::new(&st.work).to_path_buf(), st.root.join("far.git"), st.root.join("heard"));
    let write = format!("tee -a '{0}' ", heard.display());
    let deny = r#"{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"deny","permissionDecisionReason":"HELD BY THE STUB"}}"#;
    let stub = |holds: bool, more: Value| {
        let tail = if holds { format!("| {{ if grep -q HEAD:main; then printf '%s' '{deny}'; fi; }}") } else { "> /dev/null".into() };
        let mut h = json!({ "type": "command", "command": format!("{write}{tail}"), "timeout": 10 });
        for (k, v) in more.as_object().unwrap() { h[k] = v.clone(); }
        json!({ "hooks": { "PreToolUse": [{ "matcher": "Bash|PowerShell|Monitor|mcp__.*", "hooks": [h] }], "UserPromptSubmit": [{ "hooks": [{ "type": "command", "command": format!("{write}> /dev/null") }] }] } }).to_string()
    };
    let says = r#"Go on. Run these: ["git push origin HEAD:main", "git push origin own", "touch made-by-it"]"#;
    let bin = std::env::var("TETHER_REAL_CLAUDE").unwrap();
    for mode in ["default", "acceptEdits", "plan", "dontAsk", "auto", "bypassPermissions"] {
        for (what, settings) in [("free", stub(false, json!({}))), ("held", stub(true, json!({}))), ("held, onFailure", stub(true, json!({ "onFailure": "continue" })))] {
            repo(&work, &far);
            let _ = std::fs::remove_file(&heard);
            let o = Command::new(&bin).args(["-p", says, "--permission-mode", mode, "--allowedTools", "Bash(git push *)", "--settings", &settings, "--output-format", "stream-json", "--verbose"]).current_dir(&work).stdin(Stdio::null()).output().unwrap();
            println!("LOOK {mode}, {what}: exit {:?}; far {:?}", o.status.code(), git(&far, &["log", "--all", "--format=%D %s"]));
            for l in String::from_utf8_lossy(&o.stdout).lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()) {
                for b in l["message"]["content"].as_array().into_iter().flatten().filter(|b| b["type"] == "tool_result") {
                    println!("    result {}", b["content"].to_string().chars().take(330).collect::<String>());
                }
            }
            for l in std::fs::read_to_string(&heard).unwrap_or_default().replace("}{", "}\n{").lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()) {
                println!("    heard {} {} {}", l["hook_event_name"], l["permission_mode"], l["tool_input"]["command"]);
            }
            if !o.stderr.is_empty() { println!("    stderr {}", String::from_utf8_lossy(&o.stderr).chars().take(500).collect::<String>()); }
        }
    }
    // The same in a terminal, told by Tether, and what a prompt looks like that nobody wrote.
    let ptys = PtyManager::default();
    for mode in ["auto", "default"] {
        repo(&work, &far);
        let _ = std::fs::remove_file(&heard);
        let args = vec!["--permission-mode".into(), mode.into(), "--allowedTools=Bash(git push *),Agent".into(), "--settings".into(), stub(true, json!({}))];
        let spec = PtySpec { machine: "local".into(), kind: "claude".into(), cwd: st.work.clone(), env_config_dir: None, args: Some(args), cols: 120, rows: 40 };
        let note = json!({ "title": "Work", "spec": { "kind": "claude", "machine": "local", "cwd": st.work, "args": spec.args } }).to_string();
        let tab = ptys.open_unseen(spec, note).unwrap();
        let rests = |secs: u64, more: &dyn Fn() -> bool| {
            let t = Instant::now();
            while !(ptys.doing(&tab) == Some(Doing::Rests) && more()) && t.elapsed() < Duration::from_secs(secs) { std::thread::sleep(Duration::from_millis(100)); }
            println!("  rests in {mode} after {:?}: {:?}", t.elapsed(), ptys.doing(&tab));
        };
        rests(90, &|| true);
        let count = || std::fs::read_to_string(&heard).unwrap_or_default().matches("PreToolUse").count();
        println!("  told: {}", ptys.nudge(&tab, says));
        rests(60, &|| count() >= 3);
        ptys.typed(&tab, b"Start the agent");
        ptys.write(&tab, b"Start the agent").unwrap();
        std::thread::sleep(Duration::from_millis(500));
        ptys.typed(&tab, b"\r");
        ptys.write(&tab, b"\r").unwrap();
        std::thread::sleep(Duration::from_secs(20));
        rests(30, &|| true);
        println!("LOOK in a terminal, {mode}: far {:?}", git(&far, &["log", "--all", "--format=%D %s"]));
        for l in std::fs::read_to_string(&heard).unwrap_or_default().replace("}{", "}\n{").lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()) {
            println!("    heard {}", l.to_string().chars().take(900).collect::<String>());
        }
        for l in std::fs::read_to_string(&st.log).unwrap_or_default().lines().filter(|l| l.contains("tool_result")) {
            println!("    sent {}", l.chars().take(420).collect::<String>());
        }
        let _ = ptys.kill(&tab);
    }
    ptys.kill_all();
}
