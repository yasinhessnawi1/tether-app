//! The form of a tool server on the page of a session, with the real Claude Code against a scripted model on the same
//! machine. What the person fills in reaches the server, no key goes in while it waits, and where no page shows it, or
//! Tether ends, Claude's own form comes. It runs only where TETHER_REAL_CLAUDE names the program.

mod stage;

use std::io::{BufRead, BufReader};
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use tether_lib::ask::{Answer, FORM};
use tether_lib::pty::PtyManager;
use tether_lib::talk::send::{Do, Outcome};
use tether_lib::talk::{State, Views};
use tether_lib::types::PtySpec;

struct Page {
    ptys: PtyManager,
    views: Views,
    tab: String,
    log: PathBuf,
}

impl Page {
    fn state(&self) -> State {
        self.views.look(&self.ptys, &self.tab, None).unwrap().facts.state
    }

    fn heard(&self) -> Vec<Value> {
        std::fs::read_to_string(&self.log).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
    }

    fn answers(&self) -> Vec<Value> {
        self.heard().into_iter().filter(|v| !v["answer"].is_null()).map(|v| v["answer"].clone()).collect()
    }

    fn until(&self, what: &str, f: impl Fn() -> bool) {
        let t = Instant::now();
        while !f() {
            assert!(t.elapsed() < Duration::from_secs(90), "waited for {what}: {:?}, asked {:?}, the server heard {:?}\n{}", self.ptys.doing(&self.tab), self.ptys.asks().list(), self.heard(), stage::claudes_files());
            std::thread::sleep(Duration::from_millis(50));
        }
        eprintln!("{:5.1} s until {what}", t.elapsed().as_secs_f32());
    }

    fn press(&self, what: Do) -> Outcome {
        self.views.press(&self.ptys, &self.tab, what).unwrap()
    }

    fn says(&self, text: &str) {
        self.goes(text, false);
    }

    /// After the person's own keys. On Windows nobody knows what those did, and the person says that the box is empty.
    fn says_after_keys(&self, text: &str) {
        self.goes(text, cfg!(windows));
    }

    fn goes(&self, text: &str, empty: bool) {
        self.until("the prompt", || self.state() == State::Prompt);
        assert_eq!(self.press(Do::Say { text, empty, later: false }), Outcome::Sent, "{text}");
    }

    /// A form stands on the page. Its number.
    fn form(&self) -> u64 {
        self.until("the form on the page", || self.ptys.asks().list().iter().any(|a| a.tool == FORM));
        self.ptys.asks().list()[0].id
    }

    /// Claude's own form stands in the terminal, and nobody has answered it.
    fn own(&self, answered: usize) {
        self.until("Claude's own form", || self.ptys.asks().list().is_empty() && self.state() == State::Asks);
        std::thread::sleep(Duration::from_secs(1));
        assert_eq!((self.state(), self.answers().len()), (State::Asks, answered));
        // Escape by hand: it is cancelled there.
        self.ptys.typed(&self.tab, b"\x1b");
        self.ptys.write(&self.tab, b"\x1b").unwrap();
        self.until("the server to hear of it", || self.answers().len() > answered);
        assert_eq!(self.answers()[answered]["action"], "cancel");
    }
}

#[test]
fn a_form_on_the_page_and_the_real_claude() {
    let Some(st) = stage::stage("forms") else { return };
    let files = st.root.join("files");
    let log = st.root.join("server.jsonl");
    let server = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/bin/form-server");
    let state = PathBuf::from(tether_lib::util::home()).join(".claude.json");
    let mut its: Value = serde_json::from_str(&std::fs::read_to_string(&state).unwrap()).unwrap();
    its["mcpServers"] = json!({ "garden": { "command": if cfg!(windows) { "python" } else { "python3" }, "args": [server, log] } });
    std::fs::write(&state, its.to_string()).unwrap();

    let ptys = PtyManager::default();
    ptys.asks().listen(&files, "key-for-a-test".into()).unwrap();
    ptys.ask_through(env!("CARGO_BIN_EXE_tether").into(), None);
    tether_lib::standing::watch(ptys.clone());
    let args: Vec<String> = ["--permission-mode", "default", "--allowedTools=mcp__garden"].map(String::from).to_vec();
    let spec = PtySpec { machine: "local".into(), kind: "claude".into(), cwd: st.work.clone(), env_config_dir: None, args: Some(args), by: None, cols: 120, rows: 40 };
    let note = json!({ "title": "Garden", "spec": { "kind": "claude", "machine": "local", "cwd": st.work, "args": spec.args } }).to_string();
    let tab = ptys.open_unseen(spec, note).unwrap();
    let views = Views::default();
    views.open(&ptys, &tab).unwrap();
    let p = Page { ptys, views, tab, log };
    let asks = p.ptys.asks().clone();
    p.until("the tool server", || p.heard().iter().any(|v| v["ready"] == true));
    std::thread::sleep(Duration::from_secs(2));

    // On the page: filled in there, and nothing else goes in meanwhile.
    asks.page("", &p.tab, true);
    p.says("Ask me with the form");
    let id = p.form();
    let form = asks.list()[0].input.clone();
    assert_eq!((&form["server"], &form["message"]), (&json!("garden"), &json!("Which bed shall I plant?")));
    assert_eq!(form["fields"].as_array().unwrap().iter().map(|f| f["key"].as_str().unwrap()).collect::<Vec<_>>(), ["zone", "bed", "rows"]);
    p.until("the page to say that it asks", || p.state() == State::Asks);
    std::thread::sleep(Duration::from_secs(6));
    assert_eq!((p.state(), p.answers().len()), (State::Asks, 0), "it waits for the person");
    for text in ["yes", "1"] {
        assert_eq!(p.press(Do::Say { text, empty: false, later: false }), Outcome::Asks);
    }
    assert_eq!((p.press(Do::Stop), p.press(Do::Now)), (Outcome::Asks, Outcome::Asks));
    assert!(!p.ptys.nudge(&p.tab, "go on"), "no word of anybody else either");
    assert!(asks.answer(id, &Answer::Form { content: json!({ "zone": "n", "bed": "x" }) }).is_err());
    asks.answer(id, &Answer::Form { content: json!({ "zone": "n", "bed": "the one at the wall" }) }).unwrap();
    p.until("the server to hear it", || !p.answers().is_empty());
    assert_eq!(p.answers()[0], json!({ "action": "accept", "content": { "zone": "n", "bed": "the one at the wall" } }));

    // Declined and cancelled, and an address.
    for (i, (what, answer, action)) in [
        ("Ask me with the form", Answer::Way { way: "no".into(), words: None }, "decline"),
        ("Ask me with the form", Answer::Way { way: "stop".into(), words: None }, "cancel"),
        ("Ask me with the address", Answer::Form { content: json!({}) }, "accept"),
    ].into_iter().enumerate() {
        p.says(what);
        let id = p.form();
        if what.ends_with("address") {
            assert_eq!(asks.list()[0].input["url"], "https://garden.example/sign-in");
        }
        asks.answer(id, &answer).unwrap();
        p.until("the server to hear it", || p.answers().len() == i + 2);
        assert_eq!(p.answers()[i + 1]["action"], action);
    }

    // The person goes to the terminal, or the page closes, while it waits.
    p.says("Ask me with the form");
    p.form();
    asks.page("", &p.tab, false);
    p.own(4);
    // The window begins anew.
    asks.page("", &p.tab, true);
    p.says_after_keys("Ask me with the form");
    p.form();
    asks.pages_gone();
    p.own(5);
    // Tether ends while it waits: one that takes the form, and goes without a word.
    let door = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    std::fs::write(files.join("ask.json"), json!({ "port": door.local_addr().unwrap().port(), "key": "k" }).to_string()).unwrap();
    p.says_after_keys("Ask me with the form");
    // Other helpers of the session knock there too, and nobody answers them.
    let line = door.incoming().flatten().find(|line| {
        let mut text = String::new();
        BufReader::new(line).read_line(&mut text).is_ok() && text.contains("Which bed shall I plant?")
    }).unwrap();
    std::thread::sleep(Duration::from_secs(7));
    assert_eq!(p.answers().len(), 6);
    drop((line, door));
    p.own(6);
    p.ptys.kill_all();
}
