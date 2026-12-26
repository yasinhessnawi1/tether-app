//! What the person writes in the room and answers on the shelf reaches the real Claude Code, against a scripted
//! model on the same machine: beside a background agent and a background command, in the middle of a long turn, and
//! at the end of one while a draft stands at the prompt. It runs only where TETHER_REAL_CLAUDE names the
//! program, which is on GitHub's machines.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::json;

use tether_lib::lent::{self, Lead};
use tether_lib::os;
use tether_lib::pty::{Doing, PtyManager};
use tether_lib::room::Room;
use tether_lib::shelf::Answer;
use tether_lib::types::PtySpec;

const KEY: &str = "sk-ant-api03-made-up-for-a-test-0000000000000000000000000000";
const HERE: &str = "peer:here";

struct Session {
    ptys: PtyManager,
    tab: String,
    room: Arc<Room>,
    lead: Lead,
    /// What the model was sent, one request a line.
    log: PathBuf,
    since: Instant,
}

impl Session {
    fn heard(&self) -> Vec<String> {
        std::fs::read_to_string(&self.log).unwrap_or_default().lines().map(String::from).collect()
    }

    /// Goes on with the room meanwhile, as a window does.
    fn until(&self, what: &str, secs: u64, f: impl Fn(&Session) -> bool) -> Duration {
        let from = Instant::now();
        let mut rang = None::<Instant>;
        while !f(self) {
            if rang.is_none_or(|t| t.elapsed() > Duration::from_secs(3)) {
                let far = std::cell::RefCell::new(Vec::new());
                self.room.ring(|k| {
                    far.borrow_mut().push(k.to_string());
                    false
                });
                self.lead.nudge(far.into_inner());
                rang = Some(Instant::now());
            }
            let now = || format!("{:?}, beside {:?}, held {:?}", self.ptys.doing(&self.tab), self.ptys.beside(&self.tab), self.ptys.held(&self.tab));
            assert!(from.elapsed() < Duration::from_secs(secs), "waited for {what}: {}\n{}", now(), self.heard().join("\n"));
            std::thread::sleep(Duration::from_millis(50));
        }
        eprintln!("{:6.1} s  {what}, after {} ms", self.since.elapsed().as_secs_f32(), from.elapsed().as_millis());
        from.elapsed()
    }

    /// As a person in the terminal does.
    fn types(&self, keys: &[u8]) {
        self.ptys.typed(&self.tab, keys);
        self.ptys.write(&self.tab, keys).unwrap();
    }

    fn sends(&self, text: &str) {
        self.types(text.as_bytes());
        std::thread::sleep(Duration::from_millis(500));
        self.types(b"\r");
    }

    fn rests(&self) -> bool {
        self.ptys.doing(&self.tab) == Some(Doing::Rests)
    }

    /// The model was sent this by the session itself, and not by an agent of it.
    fn sent(&self, text: &str) -> bool {
        self.heard().iter().any(|l| l.contains(text) && !l.contains("\"child\": true"))
    }

    /// The person writes to all, and the session has read it.
    fn hears(&self, what: &str, text: &str, secs: u64) -> Duration {
        self.room.say(None, text).unwrap();
        self.until(what, secs, |s| s.heard().iter().any(|l| l.contains("from_the_person") && l.contains(text)))
    }
}

#[test]
fn news_reaches_the_real_claude() {
    let Ok(claude) = std::env::var("TETHER_REAL_CLAUDE") else { return };
    let root = (if cfg!(windows) { std::env::temp_dir() } else { PathBuf::from("/tmp") }).join(format!("tether-hears-{}", std::process::id()));
    std::fs::create_dir_all(root.join("files")).unwrap();
    std::fs::create_dir_all(root.join("work")).unwrap();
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
    let cwd = work.to_string_lossy().into_owned();
    let trusted = json!({ "hasTrustDialogAccepted": true });
    let state = json!({ "hasCompletedOnboarding": true, "theme": "dark", "customApiKeyResponses": { "approved": [KEY[KEY.len() - 20..]], "rejected": [] }, "projects": { cwd.replace('\\', "/"): trusted, cwd.clone(): trusted } });
    std::fs::write(home.join(".claude.json"), state.to_string()).unwrap();

    let ptys = PtyManager::default();
    lent::open(&ptys, &root.join("files"), lent::PLACE, env!("CARGO_BIN_EXE_tether")).unwrap();
    let args = ["--permission-mode", "default", "--allowedTools=Bash,PowerShell,Agent"].map(String::from).to_vec();
    let spec = PtySpec { machine: "local".into(), kind: "claude".into(), cwd: cwd.clone(), env_config_dir: None, args: Some(args), cols: 120, rows: 40 };
    let note = json!({ "title": "Work", "spec": { "kind": "claude", "machine": "local", "cwd": cwd, "args": spec.args } }).to_string();
    let tab = ptys.open_unseen(spec, note).unwrap();
    if cfg!(windows) {
        // It asks its terminal where the mark stands, and shows nothing before the answer.
        std::thread::sleep(Duration::from_secs(1));
        ptys.write(&tab, b"\x1b[1;1R").unwrap();
    }
    let room = Arc::new(Room::default());
    // As the sessions of a paired machine are reached. A window tells its own by the same `nudge` and hook.
    let p = ptys.clone();
    let lead = Lead::new(Arc::clone(&room), "window".into(), move |_, step, _| p.lent().serve(&p, step), || {});
    let s = Session { ptys, tab, room, lead, log, since: Instant::now() };
    s.until("the prompt", 90, Session::rests);
    let key = lent::key(HERE, &s.tab);
    s.until("the room", 60, |s| s.lead.join(&key, "Work").is_ok());
    s.lead.visit();
    std::thread::sleep(Duration::from_secs(2));

    s.sends("Ask the shelf");
    s.until("the question", 60, |s| s.ptys.shelf().all().len() == 1 && s.rests());
    s.sends("Start the agent");
    s.until("its turn is over and the agent works", 60, |s| s.rests() && s.ptys.beside(&s.tab) == Some(true));
    // Nothing changes while it is looked at, and nobody would lose the agent.
    std::thread::sleep(Duration::from_secs(3));
    assert!(s.rests() && !s.ptys.leavable(&s.tab, false) && s.ptys.leavable(&s.tab, true), "{:?}", s.ptys.doing(&s.tab));
    let took = s.hears("a word beside a background agent", "first word", 60);
    assert!(took < Duration::from_secs(20), "{took:?}");
    s.until("the prompt again", 60, Session::rests);

    s.ptys.shelf().answer(s.ptys.shelf().all()[0].uid(), Answer::choice("Blue")).unwrap();
    s.until("the answer of the shelf beside a background agent", 60, |s| s.heard().iter().any(|l| l.contains("answers_from_the_person") && l.contains("Blue")));
    s.until("the prompt again", 60, Session::rests);

    s.sends("Start the command");
    s.until("its turn is over and a command runs too", 60, |s| s.sent("Start the command") && s.rests());
    s.hears("a word beside a background command", "second word", 60);
    s.until("the prompt again", 60, Session::rests);

    // In the middle of a long turn, while a draft stands at the prompt.
    let steps = |s: &Session| s.heard().iter().filter(|l| l.contains("a step is done")).count();
    s.sends("Do the steps");
    s.until("two steps", 60, |s| steps(s) >= 2);
    s.types(b"half a draft");
    s.hears("a word in the middle of a turn", "third word", 60);
    assert!(steps(&s) < 10 && !s.rests(), "before its end: {}", steps(&s));
    s.until("the end of the turn", 120, |s| steps(s) >= 10 && s.rests());

    // At the end of a turn without a step, and a draft stands there again.
    s.types(&[0x7f; 12]);
    std::thread::sleep(Duration::from_millis(500));
    s.sends("Tell me word by word");
    s.until("its work", 30, |s| s.sent("Tell me word by word") && !s.rests());
    std::thread::sleep(Duration::from_secs(2));
    s.types(b"half a draft");
    s.hears("a word at the end of a turn", "fourth word", 180);
    assert!(!s.sent("half a draft"), "the draft was sent");
    s.until("the prompt again", 60, Session::rests);
    // Said once: nothing goes round.
    let asked = s.heard().len();
    std::thread::sleep(Duration::from_secs(8));
    let more: Vec<String> = s.heard().split_off(asked).into_iter().filter(|l| !l.contains("\"child\": true")).collect();
    assert!(more.is_empty(), "{more:#?}");

    s.ptys.kill_all();
    let _ = model.kill();
    let _ = model.wait();
    let _ = std::fs::remove_dir_all(&root);
}
