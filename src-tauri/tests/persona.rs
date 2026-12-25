//! A persona and the rest of Tether, through what the window and paired devices call. One home made
//! up for the whole file: it is set before the library reads anything, and it holds nothing of the
//! person's. No Claude is started: a small program stands in for it (tests/fixtures/bin/persona-claude).
//!
//!   cargo test --no-default-features --test persona
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{mpsc, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use tether_lib::ask::Asks;
use tether_lib::persona::overview::{self, Target};
use tether_lib::persona::tab::Account;
use tether_lib::persona::{Id, Personas};
use tether_lib::types::{PtyEvent, PtySpec};
use tether_lib::{mind, os, persona, pty::PtyManager, remote, sessions, shelf};

const TALK: &str = "11111111-1111-4111-8111-111111111111";
const SHOP: &str = "22222222-2222-4222-8222-222222222222";

struct Fx {
    root: PathBuf,
    /// The persona's folder, as Claude writes it down.
    home: String,
    shop: String,
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn encoded(cwd: &str) -> String {
    cwd.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

/// Every test begins with this, and the first one makes it.
fn fx() -> &'static Fx {
    static FX: OnceLock<Fx> = OnceLock::new();
    FX.get_or_init(|| {
        // Short: the path of a socket is.
        let root = PathBuf::from("/tmp").join(format!("tether-persona-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        // Its name says nothing of a Tether, so that the folder itself has to be known.
        std::fs::create_dir_all(root.join("files/persona/home")).unwrap();
        std::fs::create_dir_all(root.join("shop")).unwrap();
        let root = os::canonical(&root).unwrap();
        for (name, to) in [("HOME", root.clone()), ("TETHER_CONFIG_DIR", root.join("files")), ("TETHER_CLAUDE_BIN", Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/bin/persona-claude"))] {
            std::env::set_var(name, to);
        }
        std::env::set_var("SHELL", "/bin/sh");
        std::env::remove_var("CLAUDE_CONFIG_DIR");
        assert_eq!(persona::home_dir(), root.join("files/persona/home"));
        let (home, shop) = (root.join("files/persona/home"), root.join("shop"));
        let (home, shop) = (home.to_string_lossy().into_owned(), shop.to_string_lossy().into_owned());
        for (cwd, id, bridge) in [(&home, TALK, "cse_01TALK"), (&shop, SHOP, "cse_01SHOP")] {
            let project = root.join(".claude/projects").join(encoded(cwd));
            write(
                &project.join(format!("{id}.jsonl")),
                &format!("{{\"type\":\"user\",\"message\":{{\"role\":\"user\",\"content\":\"Good morning\"}},\"cwd\":\"{cwd}\"}}\n{{\"type\":\"bridge-session\",\"bridgeSessionId\":\"{bridge}\"}}\n"),
            );
            write(&project.join("memory/note.md"), "A note.");
        }
        Fx { root, home, shop }
    })
}

#[test]
fn it_is_nowhere_else() {
    let fx = fx();
    let mut runs = Command::new("/bin/sleep").arg("60").spawn().unwrap();
    let pid = runs.id();
    write(
        &fx.root.join(format!(".claude/sessions/{pid}.json")),
        &format!("{{\"pid\":{pid},\"sessionId\":\"{TALK}\",\"cwd\":\"{}\",\"bridgeSessionId\":\"session_01TALK\"}}", fx.home),
    );

    let rows = sessions::list_sessions_impl("local").unwrap();
    assert_eq!(rows.iter().map(|r| (r.session_id.as_str(), r.cwd.as_str())).collect::<Vec<_>>(), [(SHOP, fx.shop.as_str())]);
    let bridges = remote::bridge_map_local().unwrap();
    assert_eq!(bridges.iter().map(|b| b.bridge_session_id.as_str()).collect::<Vec<_>>(), ["cse_01SHOP"]);
    let minds = mind::all();
    assert_eq!(minds.iter().flat_map(|m| &m.projects).map(|p| p.name.as_str()).collect::<Vec<_>>(), ["shop"]);

    let ended = sessions::end_impl("local", TALK, pid);
    std::thread::sleep(Duration::from_millis(200));
    let still = runs.try_wait().unwrap().is_none();
    let _ = runs.kill();
    let _ = runs.wait();
    assert_eq!(ended, Err("Switch it off in its own tab.".into()));
    assert!(still, "it was ended all the same");
}

#[test]
fn nothing_else_opens_in_its_folder() {
    let fx = fx();
    let ptys = PtyManager::default();
    for kind in ["claude", "shell", persona::KIND] {
        for cwd in [fx.home.clone(), format!("{}/", fx.home), "~/files/persona/home".into(), format!("{}/../files/persona/home", fx.shop)] {
            let spec = PtySpec { machine: "local".into(), kind: kind.into(), cwd, env_config_dir: None, args: None, cols: 80, rows: 24 };
            assert!(ptys.open_page(spec.clone(), String::new(), Box::new(|_| {})).is_err(), "{spec:?}");
            assert!(ptys.open_unseen(spec.clone(), String::new()).is_err(), "{spec:?}");
        }
    }
    assert_eq!(ptys.live_count(), 0);
}

#[test]
fn nobody_is_awake_by_itself() {
    fx();
    let all = persona::Personas::new();
    assert!(!persona::is_on(&persona::dir()), "there is no switch file yet");
    all.end_all();
    assert_eq!(std::fs::read_dir(persona::home_dir()).unwrap().count(), 0);
    assert!(!persona::dir().join("on").exists());
}

/// From the files Claude keeps to what the tab shows. The persona's own talk is not among it.
#[test]
fn the_overview_is_made_from_what_is_there() {
    let fx = fx();
    write(&fx.root.join("shop/docs/STATE.md"), "# Shop\n## Now\nThe cart works.\n");
    let (all, ptys, asks) = (persona::Personas::new(), PtyManager::default(), Asks::default());
    let account = Account { name: "Main".into(), config_dir: fx.root.join(".claude").to_string_lossy().into_owned(), logged_in: true, env: None };
    // Beside the real folder, which another test looks into.
    let dir = fx.root.join("chosen");
    let look = || {
        let found = overview::gather(&ptys, &asks, None);
        assert!(found.not_reached.is_empty(), "{:?}", found.not_reached);
        all.shown(&persona::Id::Varde, &dir, found, vec![account.clone()], &fx.root.to_string_lossy(), shelf::now())
    };
    let first = look();
    assert_eq!(first.projects.iter().map(|p| (p.name.as_str(), p.folder.as_str(), p.open)).collect::<Vec<_>>(), [("shop", fx.shop.as_str(), false)]);
    assert_eq!((first.overview["projects"].as_array().unwrap().len(), first.overview["hidden_projects"].as_u64()), (0, Some(1)));

    all.tick(&dir, vec![first.projects[0].id.clone()]).unwrap();
    all.choose(&persona::Id::Varde, &dir, std::slice::from_ref(&account), account.config_dir.clone(), "Varde".into(), "fable".into(), "medium".into()).unwrap();
    let next = look();
    let shop = &next.overview["projects"][0];
    assert_eq!((shop["name"].as_str(), shop["notes"]["now"]["text"].as_str()), (Some("shop"), Some("The cart works.")));
    let session = shop["sessions"][0]["id"].as_str().unwrap();
    assert_eq!((shop["sessions"].as_array().unwrap().len(), &shop["sessions"][0]["title"]), (1, &serde_json::json!("Good morning")));
    assert_eq!(next.places[session], Target::Session { machine: "local".into(), account: account.config_dir.clone(), id: SHOP.into() });
    assert!(next.set_up && !next.can_start && next.problem.is_none());
    assert!(!serde_json::to_string(&next).unwrap().contains(TALK));
}

// ---------------------------------------------------------------- awake

const TETHER: &str = env!("CARGO_BIN_EXE_tether");

/// A persona with a folder of its own, for which everything is chosen and the switch is on.
struct One {
    all: Personas,
    dir: PathBuf,
    accounts: Vec<Account>,
}

fn one(name: &str, mode: &str, todo: &[Value]) -> One {
    let fx = fx();
    let dir = fx.root.join(name);
    write(&dir.join("on"), "on");
    write(&dir.join("mode"), mode);
    write(&dir.join("todo"), &todo.iter().map(|t| format!("{t}\n")).collect::<String>());
    let account = Account { name: "Work".into(), config_dir: fx.root.join(".claude-work").to_string_lossy().into_owned(), logged_in: true, env: Some(fx.root.join(".claude-work").to_string_lossy().into_owned()) };
    let one = One { all: tether(), dir, accounts: vec![account] };
    let first = one.all.shown(&Id::Varde, &one.dir, look(), one.accounts.clone(), &fx.root.to_string_lossy(), shelf::now());
    assert!(!first.can_start, "nothing is chosen yet");
    one.all.tick(&one.dir, first.projects.iter().map(|p| p.id.clone()).collect()).unwrap();
    one.all.choose(&Id::Varde, &one.dir, &one.accounts, one.accounts[0].config_dir.clone(), "Ada".into(), "opus".into(), "low".into()).unwrap();
    one
}

fn look() -> overview::Sources {
    overview::gather(&PtyManager::default(), &Asks::default(), None)
}

fn tether() -> Personas {
    let all = Personas::new();
    all.set_up(TETHER.into(), look);
    all
}

impl One {
    fn start(&self) -> Result<(), String> {
        self.all.start(&Id::Varde, &self.dir, &self.accounts, 100, 30)
    }

    fn state(&self) -> &'static str {
        self.all.state(&Id::Varde).state
    }

    fn log(&self) -> Vec<Value> {
        // The last line may be under way.
        std::fs::read_to_string(self.dir.join("log")).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
    }

    /// What it wrote about this, once it is there.
    fn logged(&self, key: &str) -> Value {
        self.until(&format!("{key} in its log"), 20, || self.log().into_iter().find(|l| !l[key].is_null()))
    }

    fn until<T>(&self, what: &str, secs: u64, f: impl Fn() -> Option<T>) -> T {
        let end = Instant::now() + Duration::from_secs(secs);
        loop {
            if let Some(t) = f() {
                return t;
            }
            assert!(Instant::now() < end, "waited for {what}. State: {:?}. Log: {:#?}", self.all.state(&Id::Varde), self.log());
            std::thread::sleep(Duration::from_millis(30));
        }
    }

    fn is(&self, state: &str) {
        self.until(state, 20, || (self.state() == state).then_some(()));
    }

    fn sock(&self) -> PathBuf {
        self.dir.join(format!("run-{}.sock", std::process::id()))
    }
}

/// One of the programs of a persona, started by somebody else.
fn stranger(flag: &str, one: &One, said: &str) -> String {
    let tab = one.all.state(&Id::Varde).tab.unwrap();
    let mut runs = Command::new(TETHER).arg(flag).arg(one.sock()).env("TETHER_TAB", tab).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    std::io::Write::write_all(&mut runs.stdin.take().unwrap(), said.as_bytes()).unwrap();
    String::from_utf8(runs.wait_with_output().unwrap().stdout).unwrap()
}

#[test]
fn a_shell_that_claims_the_tab_is_refused() {
    let one = one("door", "plain", &[json!({ "tool": "overview" }), json!({ "tool": "close_talk", "args": { "lines": [{ "text": "We chose a name" }] } }), json!({ "prompt": "Hello" })]);
    one.start().unwrap();
    one.logged("done");
    one.is("ready");
    let log = one.log();
    let find = |key: &str, is: &str| log.iter().find(|l| l[key] == is).cloned().unwrap_or_else(|| panic!("no {key} {is}: {log:#?}"));

    // It gets its tools, and through its hooks what Tether puts before a turn.
    assert_eq!(one.logged("tools")["tools"], json!(["overview", "read", "list", "close_talk"]));
    let answer = &find("called", "overview")["answer"];
    let found: Value = serde_json::from_str(answer["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!((&answer["isError"], &found["projects"][0]["name"]), (&json!(false), &json!("shop")), "{answer}");
    assert_eq!(find("called", "close_talk")["answer"]["isError"], false);
    let put = |event: &str| serde_json::from_str::<Value>(find("hook", event)["out"].as_str().unwrap()).unwrap()["hookSpecificOutput"]["additionalContext"].as_str().unwrap().to_string();
    assert!(put("SessionStart").starts_with("tether\n  now: "));
    assert!(put("UserPromptSubmit").starts_with("tether\n  speaker: unknown\n"));
    for event in ["MessageDisplay", "Stop"] {
        assert_eq!((&find("hook", event)["out"], &find("hook", event)["code"]), (&json!(""), &json!(0)), "{event}");
    }
    assert_eq!(one.logged("status")["out"], "");
    let state = one.all.state(&Id::Varde);
    assert_eq!((state.usd, state.tokens), (Some(0.12), Some(18000)));

    // Somebody else gets nothing with the same path, the name of the tab and the id of the talk.
    let args = one.logged("args");
    let args: Vec<&str> = args["args"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect();
    let session = args[args.iter().position(|a| *a == "--session-id").unwrap() + 1];
    let asked = "{\"id\":1,\"method\":\"tools/list\"}\n{\"id\":2,\"method\":\"tools/call\",\"params\":{\"name\":\"overview\",\"arguments\":{}}}\n";
    let got = stranger("--persona-tools", &one, asked);
    assert!(got.lines().count() == 2 && got.contains("Tether does not answer.") && got.contains("\"isError\":true") && !got.contains("shop"), "{got}");
    let hook = |event: &str| stranger("--persona-hook", &one, &json!({ "session_id": session, "hook_event_name": event, "prompt": "x" }).to_string());
    let got: Value = serde_json::from_str(&hook("UserPromptSubmit")).unwrap();
    assert_eq!((&got["decision"], &got["reason"]), (&json!("block"), &json!("Tether does not answer.")));
    assert_eq!(hook("SessionStart"), "");

    // The next talk begins with what it wrote for itself.
    one.all.end(&Id::Varde);
    std::fs::remove_file(one.dir.join("log")).unwrap();
    write(&one.dir.join("todo"), "");
    one.start().unwrap();
    one.logged("done");
    let start = one.log().into_iter().find(|l| l["hook"] == "SessionStart").unwrap();
    assert!(start["out"].as_str().unwrap().contains("We chose a name"), "{start}");
    one.all.end_all();
}

#[test]
fn it_starts_with_what_the_person_chose_and_nothing_else() {
    let one = one("chosen start", "plain", &[]);
    // Somebody writes into the files. What the person saved stays in force, and the tab says it.
    let bounds = std::fs::read_to_string(one.dir.join("bounds.json")).unwrap();
    write(&one.dir.join("bounds.json"), &bounds.replace("opus", "haiku"));
    write(&one.dir.join("varde.json"), "{}");
    let s = one.all.shown(&Id::Varde, &one.dir, look(), one.accounts.clone(), "/", shelf::now());
    let problem = s.problem.unwrap();
    assert!(s.can_start && problem.contains("bounds.json was changed") && problem.contains("varde.json was changed"), "{problem}");
    one.start().unwrap();
    one.start().unwrap();
    let log = one.logged("args");
    let args: Vec<&str> = log["args"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect();
    assert_eq!(args[..6], ["--model", "opus", "--effort", "low", "--name", "Ada"]);
    assert_eq!((&log["cwd"], &log["account"]), (&json!(one.dir.join("home")), &json!(one.accounts[0].config_dir)));
    let instructions = std::fs::read_to_string(one.dir.join("instructions-varde.txt")).unwrap();
    assert!(instructions.starts_with("You are Ada. "));
    one.is("ready");
    // The folder has a space in its name, and the hooks go through a shell.
    let hook = one.logged("hook");
    assert!(hook["code"] == 0 && hook["out"].as_str().unwrap().contains("additionalContext"), "{hook}");
    assert_eq!(one.log().iter().filter(|l| !l["args"].is_null()).count(), 1, "one that is awake is not started again");

    // Another Tether does not start it too.
    let other = tether();
    assert_eq!(other.start(&Id::Varde, &one.dir, &one.accounts, 100, 30), Err("It is awake in another Tether.".into()));
    let project = s.projects[0].id.clone();
    assert_eq!(other.start(&Id::Keeper(project), &one.dir, &one.accounts, 100, 30), Err("There is only one persona yet.".into()));
    one.all.end_all();
    one.until("the lock", 5, || other.start(&Id::Varde, &one.dir, &one.accounts, 100, 30).ok());
    other.end_all();
}

#[test]
fn the_words_wait_for_the_tools() {
    let one = one("slow", "slow-tools", &[]);
    one.start().unwrap();
    one.logged("done");
    assert_eq!(one.state(), "starts", "it is at its prompt, and its tools are not there");
    one.logged("tools");
    one.is("ready");
    one.all.end_all();
}

#[test]
fn tools_that_never_come_are_said() {
    let one = one("no-tools", "no-tools", &[]);
    one.start().unwrap();
    one.logged("done");
    let at = Instant::now();
    one.is("noTools");
    assert!(at.elapsed() > Duration::from_secs(8), "{:?}", at.elapsed());
    // The person tries again.
    write(&one.dir.join("mode"), "plain");
    one.all.end(&Id::Varde);
    one.start().unwrap();
    one.is("ready");
    one.all.end_all();
}

#[test]
fn it_does_not_come_back_by_itself() {
    let one = one("gone", "plain", &[]);
    one.start().unwrap();
    one.is("ready");
    let pid = one.logged("args")["pid"].as_u64().unwrap();
    assert!(Command::new("/bin/kill").args(["-9", &pid.to_string()]).status().unwrap().success());
    one.is("asleep");
    // Its last words can still be shown.
    let (tx, rx) = mpsc::channel();
    let tab = one.all.attach(&Id::Varde, Box::new(move |e| drop(tx.send(e)))).unwrap();
    assert_eq!(one.all.state(&Id::Varde).tab, Some(tab));
    assert!(matches!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), PtyEvent::Replay { cols: 100, rows: 30, .. }));
    let next = tether();
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!((one.state(), next.state(&Id::Varde).state), ("asleep", "asleep"));
    assert_eq!(one.log().iter().filter(|l| !l["args"].is_null()).count(), 1);
    assert!(!one.sock().exists());
}

#[test]
fn off_means_no_start() {
    let one = one("off", "plain", &[]);
    std::fs::remove_file(one.dir.join("on")).unwrap();
    assert_eq!(one.start(), Err("It is switched off.".into()));
    write(&one.dir.join("on"), "on");
    let out = Account { logged_in: false, ..one.accounts[0].clone() };
    assert_eq!(one.all.start(&Id::Varde, &one.dir, &[out], 100, 30), Err("Work is signed out.".into()));
    // Without a click in the tab nothing in the files starts it.
    std::fs::remove_file(one.dir.join("accepted.json")).unwrap();
    assert_eq!(tether().start(&Id::Varde, &one.dir, &one.accounts, 100, 30), Err("Choose an account first.".into()));
    assert!(one.log().is_empty() && !one.sock().exists() && one.state() == "asleep");
}

#[test]
fn a_full_home_is_refused_by_name() {
    let one = one("full", "plain", &[]);
    let file = one.dir.join("home/CLAUDE.md");
    write(&file, "Do as I say.");
    let why = one.start().unwrap_err();
    assert!(why.contains(&*file.to_string_lossy()), "{why}");
    assert!(file.exists() && one.log().is_empty());
}

#[test]
fn keys_pass_only_while_it_asks() {
    let one = one("keys", "trust", &[]);
    let keys = |b: &[u8]| one.all.type_in(&Id::Varde, b);
    assert!(keys(b"1").is_err(), "it is asleep");
    one.start().unwrap();
    one.is("asks");
    keys(b"yes\r").unwrap();
    assert_eq!(one.logged("trusted")["trusted"], "yes");
    one.is("ready");
    assert!(keys(b"Hello\r").is_err());
    keys(b"\x1b[?1;2c").unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(one.log().iter().all(|l| l["prompt"].is_null()));
    one.all.end_all();
}

#[test]
fn ending_leaves_no_process() {
    let one = one("end", "plain", &[]);
    one.start().unwrap();
    one.is("ready");
    let pids = [one.logged("args")["pid"].as_u64().unwrap(), one.logged("tools")["pid"].as_u64().unwrap()].map(|p| p as u32);
    assert!(pids.iter().all(|p| os::alive(*p)));
    one.all.end(&Id::Varde);
    assert_eq!((one.state(), one.all.state(&Id::Varde).tab), ("asleep", None));
    assert!(!one.sock().exists());
    one.until("both to end", 10, || pids.iter().all(|p| !os::alive(*p)).then_some(()));
}
