//! The real Claude Code before a scripted model on the same machine, for `hears_real` and `rooms_real`.

// One of them has no second session.
#![allow(dead_code)]

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use serde_json::json;

use tether_lib::os;
use tether_lib::pty::PtyManager;
use tether_lib::types::PtySpec;

const KEY: &str = "sk-ant-api03-made-up-for-a-test-0000000000000000000000000000";
/// The scripted model knows the second session by it.
const OTHER: &str = "second-folder";

pub struct Stage {
    pub root: PathBuf,
    /// Two folders to work in.
    pub work: String,
    pub other: String,
    pub log: PathBuf,
    model: Child,
}

impl Drop for Stage {
    fn drop(&mut self) {
        let _ = self.model.kill();
        let _ = self.model.wait();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// None: there is no real Claude here. Once in each process: Tether remembers what it was started with.
pub fn stage(name: &str) -> Option<Stage> {
    let claude = std::env::var("TETHER_REAL_CLAUDE").ok()?;
    let root = (if cfg!(windows) { std::env::temp_dir() } else { PathBuf::from("/tmp") }).join(format!("tether-{name}-{}", std::process::id()));
    for d in ["files", "work", OTHER] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    let root = os::canonical(&root).unwrap();
    let (work, log) = (root.join("work"), root.join("model.jsonl"));
    let bin = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/bin/scripted-model");
    let mut model = Command::new(if cfg!(windows) { "python" } else { "python3" }).arg(bin).arg(&log).stdout(Stdio::piped()).spawn().unwrap();
    let mut port = String::new();
    BufReader::new(model.stdout.take().unwrap()).read_line(&mut port).unwrap();
    let home = if cfg!(windows) { PathBuf::from(tether_lib::util::home()) } else { root.clone() };
    for (name, to) in [
        ("HOME", home.to_string_lossy().into_owned()),
        ("TETHER_CONFIG_DIR", root.join("files").to_string_lossy().into_owned()),
        ("TETHER_CLAUDE_BIN", claude),
        ("TETHER_HOLDER", env!("CARGO_BIN_EXE_tether").into()),
        ("SHELL", "/bin/sh".into()),
        ("ANTHROPIC_BASE_URL", format!("http://127.0.0.1:{}", port.trim())),
        ("ANTHROPIC_API_KEY", KEY.into()),
        ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1".into()),
        ("DISABLE_AUTOUPDATER", "1".into()),
        // The scripted model does not look for tools: it has them all at once.
        ("ENABLE_TOOL_SEARCH", "false".into()),
    ] {
        std::env::set_var(name, to);
    }
    for (name, _) in std::env::vars().filter(|(k, _)| k == "CI" || k == "CLAUDE_CONFIG_DIR" || k.starts_with("GITHUB_") || k.starts_with("RUNNER_")) {
        std::env::remove_var(name);
    }
    let (cwd, other) = (work.to_string_lossy().into_owned(), root.join(OTHER).to_string_lossy().into_owned());
    let trusted = json!({ "hasTrustDialogAccepted": true });
    let state = json!({ "hasCompletedOnboarding": true, "theme": "dark", "customApiKeyResponses": { "approved": [KEY[KEY.len() - 20..]], "rejected": [] }, "projects": { cwd.replace('\\', "/"): trusted, cwd.clone(): trusted, other.replace('\\', "/"): trusted, other.clone(): trusted } });
    std::fs::write(home.join(".claude.json"), state.to_string()).unwrap();
    Some(Stage { root, work: cwd, other, log, model })
}

/// Ends all sessions of a test, also of one that failed: they would write into the home that the next one has.
pub struct Ends(pub PtyManager);

impl Drop for Ends {
    fn drop(&mut self) {
        let pids: Vec<u32> = self.0.list_here().iter().filter_map(|t| t.pid).collect();
        self.0.kill_all();
        let begun = std::time::Instant::now();
        while pids.iter().any(|p| os::alive(*p)) && begun.elapsed().as_secs() < 15 {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
}

/// So that Claude writes down what its hooks do, and how long they take.
pub fn notes(root: &Path) -> String {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    format!("--debug-file={}", root.join(format!("debug-{}.txt", N.fetch_add(1, std::sync::atomic::Ordering::SeqCst))).display())
}

/// The screens of these sessions, and what Claude has written down of its start.
pub fn stuck(ptys: &PtyManager, root: &Path) -> String {
    let mut out = String::new();
    for t in ptys.list_here() {
        let text = String::from_utf8_lossy(&ptys.screen(&t.id)).into_owned();
        // Without what only moves the cursor or gives a colour.
        let mut plain = String::new();
        let mut rest = text.chars();
        while let Some(c) = rest.next() {
            match c {
                '\x1b' => match rest.next() {
                    Some('[') => drop(rest.find(|c| ('@'..='~').contains(c)).map(|c| if matches!(c, 'H' | 'E' | 'B') { plain.push('\n') } else { plain.push(' ') })),
                    Some(']') => drop(rest.find(|c| *c == '\x07' || *c == '\\')),
                    _ => {}
                },
                '\r' => {}
                c => plain.push(c),
            }
        }
        let lines: Vec<&str> = plain.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        out += &format!("== screen of {} (pid {:?})\n{}\n", t.id, t.pid, lines[lines.len().saturating_sub(60)..].join("\n"));
    }
    let mut files: Vec<PathBuf> = std::fs::read_dir(root).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("debug-"))).collect();
    files.sort();
    for f in files.iter().rev().take(3) {
        let text = std::fs::read_to_string(f).unwrap_or_default();
        let all: Vec<String> = text.lines().filter(|l| ["ook", "MCP", "rust", "ettings", "rror", "imed out", "tartup"].iter().any(|w| l.contains(w))).map(|l| l.chars().take(260).collect()).collect();
        out += &format!("== {} ({} lines)\n{}\n", f.display(), text.lines().count(), all[..all.len().min(90)].join("\n"));
    }
    out
}

pub fn claude(ptys: &PtyManager, title: &str, cwd: &str) -> String {
    let mut args = ["--permission-mode", "default", "--allowedTools=Bash,PowerShell,Agent"].map(String::from).to_vec();
    args.push(notes(Path::new(cwd).parent().unwrap()));
    let spec = PtySpec { machine: "local".into(), kind: "claude".into(), cwd: cwd.into(), env_config_dir: None, args: Some(args), by: None, cols: 120, rows: 40 };
    let note = json!({ "title": title, "spec": { "kind": "claude", "machine": "local", "cwd": cwd, "args": spec.args } }).to_string();
    ptys.open_unseen(spec, note).unwrap()
}

/// What Claude has written about its made-up sessions, each line cut: for a test that failed.
pub fn claudes_files() -> String {
    let mut out = String::new();
    let mut dirs = vec![PathBuf::from(tether_lib::util::home()).join(".claude/projects"), PathBuf::from(tether_lib::util::home()).join(".claude/sessions")];
    while let Some(d) = dirs.pop() {
        for f in std::fs::read_dir(&d).into_iter().flatten().flatten().map(|e| e.path()) {
            if f.is_dir() {
                dirs.push(f);
            } else if let Ok(text) = std::fs::read_to_string(&f) {
                out += &format!("-- {} ({} bytes)\n", f.display(), text.len());
                for l in text.lines() {
                    let v: serde_json::Value = serde_json::from_str(l).unwrap_or_default();
                    let start: String = l.chars().take(160).collect();
                    out += &format!("   {} {} {} bytes: {start}\n", v["type"], v["timestamp"], l.len());
                }
            }
        }
    }
    out
}
