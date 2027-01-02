//! What stops a session, answered on its card, with the real Claude Code against a scripted model on the same machine:
//! a permission, a question with choices, and a question at the end of an answer. It is opened as the app does off the
//! Mac and as the service does. Forms are in `forms_real`, the shelf in `hears_real`. It runs only where
//! TETHER_REAL_CLAUDE names the program.

mod stage;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::json;

use tether_lib::ask::{Answer, Ask, WRITTEN};
use tether_lib::lent;
use tether_lib::pty::{Doing, PtyManager};
use tether_lib::types::PtySpec;

struct Session {
    ptys: PtyManager,
    tab: String,
    /// What the model was sent, one request a line.
    log: PathBuf,
}

impl Session {
    fn until(&self, what: &str, f: impl Fn() -> bool) {
        let from = Instant::now();
        while !f() {
            let now = || format!("{:?}, held {:?}, asked {:?}", self.ptys.doing(&self.tab), self.ptys.held(&self.tab), self.ptys.asks().list());
            assert!(from.elapsed() < Duration::from_secs(90), "waited for {what}: {}\n{}\n{}", now(), self.heard(), stage::claudes_files());
            std::thread::sleep(Duration::from_millis(50));
        }
        eprintln!("{what}, after {} ms", from.elapsed().as_millis());
    }

    fn heard(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }

    /// As a person in the terminal does.
    fn sends(&self, text: &str) {
        self.until("the prompt", || self.ptys.doing(&self.tab) == Some(Doing::Rests));
        for (keys, wait) in [(text, 500), ("\r", 0)] {
            self.ptys.typed(&self.tab, keys.as_bytes());
            self.ptys.write(&self.tab, keys.as_bytes()).unwrap();
            std::thread::sleep(Duration::from_millis(wait));
        }
    }

    fn card(&self, tool: impl Fn(&str) -> bool) -> Ask {
        self.until("the card", || self.ptys.asks().list().iter().any(|a| tool(&a.tool)));
        let ask = self.ptys.asks().list().into_iter().find(|a| tool(&a.tool)).unwrap();
        assert_eq!(ask.tab.as_deref(), Some(self.tab.as_str()));
        ask
    }

    fn answers(&self, ask: &Ask, answer: Answer) {
        self.ptys.asks().answer(ask.id, &answer).unwrap();
        self.until("the card to go", || self.ptys.asks().list().is_empty());
    }
}

#[test]
fn what_stops_the_real_claude_is_answered_on_its_card() {
    let Some(st) = stage::stage("asks") else { return };
    let (files, made) = (st.root.join("files"), PathBuf::from(&st.work).join("made-by-the-model"));
    let ptys = PtyManager::default();
    lent::open(&ptys, &files, lent::ALONE, env!("CARGO_BIN_EXE_tether")).unwrap();
    // Nothing is allowed beforehand.
    let args = ["--permission-mode", "default"].map(String::from).to_vec();
    let spec = PtySpec { machine: "local".into(), kind: "claude".into(), cwd: st.work.clone(), env_config_dir: None, args: Some(args), by: None, cols: 120, rows: 40 };
    let note = json!({ "title": "Bridge", "spec": { "kind": "claude", "machine": "local", "cwd": st.work, "args": spec.args } }).to_string();
    let tab = ptys.open_unseen(spec, note).unwrap();
    let s = Session { ptys, tab, log: st.log.clone() };
    let shell = |tool: &str| tool == "Bash" || tool == "PowerShell";

    // No, with a reason: nothing is made, and Claude hears why.
    s.sends("make the file");
    let ask = s.card(shell);
    assert!(ask.input["command"].as_str().unwrap().contains("made-by-the-model"));
    s.answers(&ask, Answer::Way { way: "no".into(), words: Some("not in this folder".into()) });
    s.until("Claude to hear the reason", || s.heard().contains("not in this folder"));
    assert!(!made.exists());
    // Yes: it is made.
    s.sends("make the file");
    let ask = s.card(shell);
    std::thread::sleep(Duration::from_secs(2));
    assert!(!made.exists() && s.ptys.doing(&s.tab) == Some(Doing::Asks), "it waits for the person");
    s.answers(&ask, Answer::Way { way: "yes".into(), words: None });
    s.until("the file", || made.exists());

    // A question with choices.
    let asks = json!({ "name": "AskUserQuestion", "input": { "questions": [{ "question": "Which paint?", "header": "Paint", "multiSelect": false,
        "options": [{ "label": "Ochre", "description": "Warm" }, { "label": "Slate", "description": "Cold" }] }] } });
    s.sends(&format!("Use this: {asks}"));
    let ask = s.card(|t| t == "AskUserQuestion");
    s.answers(&ask, Answer::Choose { answers: BTreeMap::from([("Which paint?".to_string(), "Slate".to_string())]) });
    s.until("Claude to hear the choice", || s.heard().lines().any(|l| l.contains("tool_result") && l.contains("Which paint?") && l.contains("Slate")));

    // At the end of an answer: put away it stays away, and the next one is answered in the person's words.
    s.sends("end with a question");
    let ask = s.card(|t| t == WRITTEN);
    assert_eq!(ask.input["questions"][0]["question"], "The bridge is green. Shall I merge it?", "a short one comes with the sentence before it");
    s.answers(&ask, Answer::Deny);
    std::thread::sleep(Duration::from_secs(6));
    assert!(s.ptys.asks().list().is_empty(), "it was put away");
    s.sends("end with a question");
    let ask = s.card(|t| t == WRITTEN);
    s.answers(&ask, Answer::Words { text: "yes, and tell the harbour".into() });
    s.until("Claude to hear the words", || s.heard().contains("yes, and tell the harbour"));
    s.ptys.kill_all();
}
