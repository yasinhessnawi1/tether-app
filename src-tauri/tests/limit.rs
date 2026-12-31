//! A session at its limit whose terminal says nothing of itself, as on Windows: what it does is known from
//! Claude's own file alone. It goes on under the other account of its combination, and one that asks
//! something, or where something was typed, is left to the person.
//!
//! No Claude is started. This program stands in for it: a copy of it by that name writes the file and waits.
//! The accounts are two folders of its own.
//!
//!   cargo test --no-default-features --test limit

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use tether_lib::pty::{Doing, PtyManager};
use tether_lib::types::PtySpec;
use tether_lib::{carry, os, sessions};

const GOES: &str = "11111111-1111-4111-8111-111111111111";
const TYPED: &str = "22222222-2222-4222-8222-222222222222";
/// Its terminal says that it rests, before its file has said whether something still runs.
const EARLY: &str = "33333333-3333-4333-8333-333333333333";
/// 2026-12-12 10:30:31 UTC, when all met their limit.
const MET: u64 = 1_797_071_431;

fn text(p: &Path) -> String {
    os::slashes(&p.to_string_lossy())
}

fn write(path: &Path, what: impl std::fmt::Display) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, what.to_string()).unwrap();
}

/// As Claude's own file about its process.
fn says(config: &Path, pid: u32, session: &str, cwd: &str, status: &str, waits_for: Option<&str>) {
    // Under the second account it was started after the limit, which therefore is not that account's.
    let started = if config.ends_with("two") { MET + 5 } else { MET - 60 };
    let mut v = json!({ "pid": pid, "sessionId": session, "cwd": cwd, "kind": "interactive", "status": status, "startedAt": started * 1000, "version": "2.1.358" });
    if let Some(w) = waits_for {
        v["waitingFor"] = json!(w);
    }
    let (at, new) = (config.join(format!("sessions/{pid}.json")), config.join(format!("sessions/{pid}.new")));
    write(&new, v);
    std::fs::rename(new, at).unwrap();
}

fn stand_in(root: &Path) {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "auth") {
        return println!("{}", json!({ "loggedIn": true, "email": "a@example.test" }));
    }
    let Some(session) = args.iter().position(|a| a == "--resume").and_then(|n| args.get(n + 1)) else { return println!("2.1.358 (Claude Code)") };
    let config = PathBuf::from(std::env::var("CLAUDE_CONFIG_DIR").unwrap());
    let mut log = std::fs::File::options().create(true).append(true).open(root.join("log")).unwrap();
    writeln!(log, "{}", json!([session, config, args])).unwrap();
    says(&config, std::process::id(), session, &text(&std::env::current_dir().unwrap()), "idle", None);
    if session == EARLY {
        print!("\x1b]7501;state=idle:app=claude-code\x07");
        std::io::stdout().flush().unwrap();
    }
    let _ = std::io::stdin().read_to_end(&mut Vec::new());
}

struct Tab<'a> {
    ptys: &'a PtyManager,
    id: String,
    session: &'static str,
}

impl Tab<'_> {
    fn round(&self, carry: &mut carry::Carry) -> Option<carry::Carried> {
        self.round_at(carry, 20)
    }

    /// `after`: seconds since the limit.
    fn round_at(&self, carry: &mut carry::Carry, after: u64) -> Option<carry::Carried> {
        let note = self.ptys.list().into_iter().find(|t| t.id == self.id).unwrap().note;
        let stop = sessions::stopped(self.session).expect("it stands at a limit");
        carry.round(self.ptys, &[carry::At { tab: &self.id, session: self.session, note: &note, stop }], (MET + after) * 1000)
    }

    fn until(&self, what: &str, f: impl Fn() -> bool) {
        let from = Instant::now();
        while !f() {
            assert!(from.elapsed() < Duration::from_secs(30), "waited for {what}: {:?}", self.ptys.doing(&self.id));
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

fn main() {
    let me = std::env::current_exe().unwrap();
    if me.file_stem().is_some_and(|n| n == "claude") {
        return stand_in(me.parent().unwrap());
    }
    let root = std::env::temp_dir().join(format!("tether-limit-{}", std::process::id()));
    for dir in ["files", "work", "one", "two"] {
        std::fs::create_dir_all(root.join(dir)).unwrap();
    }
    let root = os::canonical(&root).unwrap();
    let claude = root.join(format!("claude{}", std::env::consts::EXE_SUFFIX));
    std::fs::copy(&me, &claude).unwrap();
    for (name, to) in [("HOME", root.clone()), ("TETHER_CONFIG_DIR", root.join("files")), ("TETHER_CLAUDE_BIN", claude), ("TETHER_HOLDER", env!("CARGO_BIN_EXE_tether").into()), ("SHELL", "/bin/sh".into())] {
        std::env::set_var(name, to);
    }
    std::env::remove_var("CLAUDE_CONFIG_DIR");
    let (one, two, cwd) = (root.join("one"), root.join("two"), text(&root.join("work")));
    let account = |dir: &Path, name: &str| json!({ "configDir": text(dir), "name": name });
    write(&root.join("files/config.json"), json!({ "extraProfiles": { "local": [account(&one, "One"), account(&two, "Two")] } }));

    let folder: String = cwd.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let script = |config: &Path, session: &str| config.join(format!("projects/{folder}/{session}.jsonl"));
    for session in [GOES, TYPED, EARLY] {
        let person = json!({ "type": "user", "message": { "role": "user", "content": "a long task" }, "cwd": cwd });
        let limit = json!({
            "type": "assistant", "error": "rate_limit", "isApiErrorMessage": true, "timestamp": "2026-12-12T10:30:31.000Z",
            "quotaLimits": { "rateLimitType": "five_hour", "resetsAt": MET + 3600 },
            "message": { "role": "assistant", "content": [{ "type": "text", "text": "You've hit your 5-hour limit" }] }
        });
        write(&script(&one, session), format!("{person}\n{limit}\n"));
    }
    let ptys = PtyManager::default();
    let open = |session: &'static str| {
        let args = vec!["--resume".to_string(), session.into()];
        let spec = PtySpec { machine: "local".into(), kind: "claude".into(), cwd: cwd.clone(), env_config_dir: Some(text(&one)), args: Some(args.clone()), by: None, cols: 80, rows: 24 };
        let note = json!({ "title": "Long", "spec": { "machine": "local", "kind": "claude", "cwd": cwd, "envConfigDir": text(&one), "args": args } });
        let tab = Tab { ptys: &ptys, id: ptys.open_unseen(spec, note.to_string()).unwrap(), session };
        tab.until("it rests, by its file", || ptys.leavable(&tab.id, false));
        assert!(session == EARLY || !ptys.tells(&tab.id) && ptys.doing(&tab.id) == Some(Doing::Rests), "its terminal says nothing");
        tab
    };
    let (goes, typed) = (open(GOES), open(TYPED));
    let starts = || -> Vec<Value> { std::fs::read_to_string(root.join("log")).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect() };
    carry::set_switch_sets_impl("local", vec![vec![text(&one), text(&two)]]).unwrap();
    let mut carry = carry::Carry::default();
    let (was, stays) = (ptys.pid(&goes.id).unwrap(), ptys.pid(&typed.id).unwrap());

    // It asks something, or a menu is open there.
    for waits_for in [Some("permission prompt"), Some("input needed"), Some("dialog open"), None] {
        says(&one, was, GOES, &cwd, "waiting", waits_for);
        assert!(goes.round(&mut carry).is_none(), "{waits_for:?} is the person's to answer");
    }
    ptys.typed(&typed.id, b"and then");
    assert!(typed.round(&mut carry).is_none(), "what was typed would be lost");
    assert!(starts().len() == 2 && ptys.pid(&goes.id) == Some(was) && ptys.pid(&typed.id) == Some(stays));
    assert!(!script(&two, GOES).exists() && !script(&two, TYPED).exists());

    says(&one, was, GOES, &cwd, "idle", None);
    let done = goes.round(&mut carry).expect("it goes on");
    assert!(done.tab == goes.id && done.failed.is_none(), "{:?}", done.failed);
    goes.until("it is started", || starts().len() == 3);
    let last = starts().pop().unwrap();
    assert_eq!((last[0].as_str(), os::canonical(Path::new(last[1].as_str().unwrap())).unwrap()), (Some(GOES), os::canonical(&two).unwrap()));
    assert!(last[2].as_array().unwrap().iter().any(|a| a.as_str().unwrap().contains("another account")), "{last}");
    assert!(ptys.pid(&goes.id).is_some_and(|p| p != was) && script(&two, GOES).is_file());

    // The other one was left alone all the while.
    assert!(typed.round(&mut carry).is_none() && ptys.pid(&typed.id) == Some(stays) && starts().len() == 3);

    // Its terminal rests, and nobody knows yet whether something still runs there. On Windows no terminal says it.
    if cfg!(unix) {
        let early = open(EARLY);
        early.until("its terminal says it", || ptys.tells(&early.id));
        let was = ptys.pid(&early.id).unwrap();
        says(&one, was, EARLY, &cwd, "waiting", None);
        early.until("its file is read", || ptys.beside(&early.id).is_none());
        assert!(ptys.leavable(&early.id, false), "only that it is not known holds it");
        assert!(early.round_at(&mut carry, 5).is_none() && ptys.pid(&early.id) == Some(was) && !script(&two, EARLY).exists());
        let done = early.round_at(&mut carry, 20).expect("the menu of a limit never says it, and it goes on");
        assert!(done.tab == early.id && done.failed.is_none(), "{:?}", done.failed);
    }
    ptys.kill_all();
    // On Windows a program that is only just ending still holds its file.
    for _ in 0..50 {
        if std::fs::remove_dir_all(&root).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    println!("limit: ok");
}
