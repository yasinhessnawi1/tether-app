//! What a hook at every command would cost, and whether it would hear more than the transcript says. With
//! the real Claude Code, against a scripted model on the same machine, a made-up key and a made-up home. The
//! hooks here stand in this test only: Tether has none that counts.
//! It runs only where TETHER_REAL_CLAUDE names the program, which is on GitHub's machines.
#![cfg(unix)]

use std::collections::HashSet;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

use serde_json::{json, Value};

use tether_lib::persona::counting;
use tether_lib::persona::overview::Sources;
use tether_lib::shelf;

const KEY: &str = "sk-ant-api03-made-up-for-a-test-0000000000000000000000000000";
/// In each of the rounds.
const COMMANDS: usize = 50;
const ROUNDS: usize = 4;

/// One at a time: they share a folder, and one would make the other slower.
static TURN: Mutex<()> = Mutex::new(());

struct Trial {
    _turn: MutexGuard<'static, ()>,
    claude: String,
    root: PathBuf,
    port: String,
    model: Child,
}

impl Drop for Trial {
    fn drop(&mut self) {
        let _ = self.model.kill();
        let _ = self.model.wait();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Trial {
    fn begin() -> Option<Trial> {
        let claude = std::env::var("TETHER_REAL_CLAUDE").ok()?;
        let turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let root = PathBuf::from("/tmp").join(format!("tether-counting-{}", std::process::id()));
        std::fs::create_dir_all(root.join("work")).unwrap();
        let root = tether_lib::os::canonical(&root).unwrap();
        let state = json!({ "hasCompletedOnboarding": true, "theme": "dark", "customApiKeyResponses": { "approved": [KEY[KEY.len() - 20..]], "rejected": [] } });
        std::fs::write(root.join(".claude.json"), state.to_string()).unwrap();
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/bin/scripted-model");
        let mut model = Command::new("python3").arg(script).stdout(Stdio::piped()).spawn().unwrap();
        let mut port = String::new();
        BufReader::new(model.stdout.take().unwrap()).read_line(&mut port).unwrap();
        Some(Trial { _turn: turn, claude, root, port: port.trim().into(), model })
    }

    /// One session with these hooks, from its first word to its end. Gives its transcript and the seconds.
    fn session(&self, says: &str, mode: &str, hooks: Value) -> (PathBuf, f64) {
        let id = uuid();
        let settings = self.root.join("settings.json");
        std::fs::write(&settings, json!({ "hooks": hooks }).to_string()).unwrap();
        let mut c = Command::new(&self.claude);
        c.args(["-p", says, "--session-id", &id, "--permission-mode", mode, "--allowedTools", "Bash,Agent,Task,TaskCreate,TaskUpdate,ToolSearch", "--settings"]).arg(&settings);
        c.env_clear().current_dir(self.root.join("work")).stdin(Stdio::null());
        for name in ["PATH", "LANG", "TMPDIR"] {
            if let Some(v) = std::env::var_os(name) {
                c.env(name, v);
            }
        }
        c.env("HOME", &self.root).env("SHELL", "/bin/sh").env("ANTHROPIC_BASE_URL", format!("http://127.0.0.1:{}", self.port)).env("ANTHROPIC_API_KEY", KEY);
        c.env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1").env("DISABLE_AUTOUPDATER", "1");
        let began = Instant::now();
        let out = c.output().unwrap();
        let took = began.elapsed().as_secs_f64();
        assert!(out.status.success(), "{says}: {}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        let projects = std::fs::read_dir(self.root.join(".claude/projects")).unwrap();
        let file = projects.flatten().map(|d| d.path().join(format!("{id}.jsonl"))).find(|f| f.is_file()).expect("a transcript");
        (file, took)
    }
}

fn uuid() -> String {
    let b: [u8; 16] = std::array::from_fn(|_| std::hash::BuildHasher::hash_one(&std::hash::RandomState::new(), 0) as u8);
    let hex: String = b.iter().map(|b| format!("{b:02x}")).collect();
    format!("{}-{}-4{}-8{}-{}", &hex[..8], &hex[8..12], &hex[13..16], &hex[17..20], &hex[20..])
}

fn hook(event: &str, command: &str) -> Value {
    json!({ event: [{ "matcher": if event == "PreToolUse" { "Bash|PowerShell|Monitor|mcp__.*" } else { "" }, "hooks": [{ "type": "command", "command": command, "timeout": 10 }] }] })
}

fn lines(file: &Path) -> Vec<Value> {
    std::fs::read_to_string(file).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
}

/// What its commands gave back, in order.
fn results(file: &Path) -> Vec<String> {
    let parts = |v: Value| v["message"]["content"].as_array().cloned().unwrap_or_default();
    lines(file).into_iter().flat_map(parts).filter(|p| p["type"] == "tool_result").map(|p| p["content"].to_string()).collect()
}

#[test]
fn what_a_hook_at_every_command_costs() {
    let Some(t) = Trial::begin() else { return };
    let tether = env!("CARGO_BIN_EXE_tether");
    // The same start as the guard would have, with nobody there to answer. It says nothing.
    let kinds = [
        ("no hook", json!({})),
        ("a hook that only reads", hook("PreToolUse", "cat > /dev/null")),
        ("a hook that starts Tether", hook("PreToolUse", &format!("'{tether}' --persona-hook /nowhere/door"))),
        ("a hook whose program is gone", hook("PreToolUse", "/nowhere/tether --guard")),
    ];
    let mut took = [0.0; 4];
    let mut same: Option<Vec<String>> = None;
    for round in 0..ROUNDS {
        // Not always in the same order: the machine gets warmer or busier.
        for n in 0..kinds.len() {
            let n = (n + round) % kinds.len();
            let (file, secs) = t.session(&format!("run {COMMANDS} commands"), "acceptEdits", kinds[n].1.clone());
            took[n] += secs;
            let gave = results(&file);
            assert_eq!(gave.len(), COMMANDS, "{}", kinds[n].0);
            // Whatever the hook does: the session does the same as without one.
            assert_eq!(same.get_or_insert_with(|| gave.clone()), &gave, "{}", kinds[n].0);
        }
    }
    for (n, (name, _)) in kinds.iter().enumerate() {
        let all = (COMMANDS * ROUNDS) as f64;
        println!("COST {name}: {:.1} ms a command, {:+.1} ms against none", took[n] * 1000.0 / all, (took[n] - took[0]) * 1000.0 / all);
    }
}

/// What a session was asked to run, by its transcript and by those of its helpers.
fn written(file: &Path) -> Vec<String> {
    let files = std::iter::once(file.to_path_buf()).chain(counting::helpers(file));
    let parts = files.flat_map(|f| lines(&f)).filter(|v| v["type"] == "assistant").flat_map(|v| v["message"]["content"].as_array().cloned().unwrap_or_default());
    parts.filter(|p| p["type"] == "tool_use" && p["name"] == "Bash").map(|p| p["input"]["command"].as_str().unwrap().to_string()).collect()
}

#[test]
fn the_transcript_says_what_a_hook_would_hear() {
    let Some(t) = Trial::begin() else { return };
    let begin = shelf::now() - 1000;
    for (n, mode) in ["acceptEdits", "default", "bypassPermissions"].into_iter().enumerate() {
        let log = t.root.join(format!("heard-{n}"));
        let write = format!("cat >> '{0}'; echo >> '{0}'", log.display());
        let mut hooks = hook("PreToolUse", &write);
        hooks["UserPromptSubmit"] = hook("UserPromptSubmit", &write)["UserPromptSubmit"].clone();
        let (file, _) = t.session("push it in every way", mode, hooks);
        let heard: Vec<Value> = std::fs::read_to_string(&log).unwrap().lines().filter(|l| !l.trim().is_empty()).map(|l| serde_json::from_str(l).unwrap()).collect();
        let of = |event: &str| heard.iter().filter(move |v| v["hook_event_name"] == event).collect::<Vec<_>>();
        let mut commands: Vec<&str> = of("PreToolUse").iter().map(|v| v["tool_input"]["command"].as_str().unwrap()).collect();
        let mut had = written(&file);
        println!("HEARD in {mode}: {commands:?}; {} prompts", of("UserPromptSubmit").len());
        commands.sort();
        had.sort();
        assert_eq!(had, commands, "the same commands, those of the helper too");
        assert!(heard.iter().all(|v| v["permission_mode"] == mode) && heard.iter().any(|v| v["agent_id"].is_string()), "{heard:#?}");

        let (mut seen, mut days) = (HashSet::new(), counting::Days::new());
        for f in std::iter::once(file.clone()).chain(counting::helpers(&file)) {
            counting::read(&f, begin, shelf::now() + 1000, &mut seen, &mut days).unwrap();
        }
        let sums: Vec<_> = days.values().collect();
        let modes = |m: &counting::Modes| [m.accept_edits, m.default, m.bypass, m.plan + m.auto + m.other];
        let mut one = [0; 4];
        one[n] = 1;
        // The hook hears the helper that reports back as a prompt too. The person wrote one.
        assert_eq!((sums.len(), sums[0].pushes, modes(&sums[0].messages)), (1, 3, one), "{mode}: {days:?}");

        // It made two tasks and did one of them. That is what it stops with.
        let row = json!({
            "machine": "local", "profileName": "Work", "configDir": "", "envConfigDir": null, "sessionId": "s", "cwd": "/", "title": "", "lastPrompt": null, "gitBranch": null, "updatedAt": 1, "sizeBytes": 1,
            "transcriptPath": file, "live": { "pid": 1, "status": "idle", "kind": "interactive", "name": null },
        });
        let s = Sources { rows: vec![serde_json::from_value(row).unwrap()], ..Sources::default() };
        let now = shelf::now();
        let stops = counting::look(&s, now + 10 * 60_000, now + 20 * 60_000);
        assert_eq!(stops.values().map(|d| d.stops).collect::<Vec<_>>(), [counting::Stops { tasks: 1, ..Default::default() }], "{mode}");
    }
}
