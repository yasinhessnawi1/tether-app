//! A session's page with the real Claude Code, against a scripted model on the same machine: no account, a
//! made-up key, a made-up home. What the page sends arrives as one message, a question is never answered by
//! it, and Stop stops. It runs only where TETHER_REAL_CLAUDE names the program, which is on GitHub's machines.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use base64::Engine;
use serde_json::json;

use tether_lib::pty::{Doing, PtyManager};
use tether_lib::talk::rows::{Kind, Row};
use tether_lib::talk::send::{Digit, Do, Outcome};
use tether_lib::talk::work::Act;
use tether_lib::talk::{beside, lists, Facts, Message, State, Views};
use tether_lib::types::{PtyEvent, PtySpec};
use tether_lib::os;

const KEY: &str = "sk-ant-api03-made-up-for-a-test-0000000000000000000000000000";
/// Seconds for the long answer: 600 words, each with a pause that a busy Mac makes three times as long.
const LONG: u64 = 180;

struct Page {
    ptys: PtyManager,
    views: Views,
    tab: String,
    rows: Vec<Row>,
    /// what Claude writes now
    live: String,
    since: Instant,
}

impl Page {
    fn look(&mut self) -> Facts {
        let seen = self.views.look(&self.ptys, &self.tab, None).unwrap();
        assert_eq!(seen.facts.broken, None);
        self.rows.retain(|r| !seen.gone.contains(&r.id));
        self.rows.extend(seen.rows);
        self.live = seen.live.iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join("\n");
        seen.facts
    }

    fn until(&mut self, what: &str, secs: u64, f: impl Fn(&Facts, &[Row]) -> bool) -> Facts {
        let end = Instant::now() + Duration::from_secs(secs);
        loop {
            let facts = self.look();
            if f(&facts, &self.rows) {
                eprintln!("{:6.1} s  {what}", self.since.elapsed().as_secs_f32());
                return facts;
            }
            assert!(Instant::now() < end, "waited for {what}. {facts:?}, the terminal: {:?}\n{:#?}\n{}", self.ptys.doing(&self.tab), self.rows, self.words());
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// For a fault: the words at the end of what the terminal has shown, without what moves and colours them.
    /// Not before: whoever shows a terminal has to answer what Claude asks of it, and nobody would here.
    fn words(&self) -> String {
        let (tx, rx) = mpsc::channel();
        let _ = self.ptys.attach(&self.tab, Box::new(move |e| drop(tx.send(e))));
        let mut all = Vec::new();
        while let Ok(e) = rx.recv_timeout(Duration::from_millis(500)) {
            if let PtyEvent::Data { data } | PtyEvent::Replay { data, .. } = e {
                all.extend(base64::engine::general_purpose::STANDARD.decode(data).unwrap());
            }
        }
        let mut out = String::new();
        let mut code = false;
        for c in String::from_utf8_lossy(&all[all.len().saturating_sub(8000)..]).chars() {
            match c {
                '\u{1b}' => code = true,
                _ if code => {
                    code = !(c.is_ascii_alphabetic() || c == '\u{7}');
                    if !code {
                        out.push(' ');
                    }
                }
                _ => out.push(c),
            }
        }
        out.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    fn rests(&mut self, what: &str) {
        self.until(what, LONG, |f, _| f.state == State::Prompt);
    }

    fn press(&self, what: Do) -> Outcome {
        let from = Instant::now();
        let out = self.views.press(&self.ptys, &self.tab, what).unwrap();
        eprintln!("{:6.1} s  {:?} after {} ms", self.since.elapsed().as_secs_f32(), out, from.elapsed().as_millis());
        out
    }

    fn say(&self, text: &str) -> Outcome {
        self.press(Do::Say { text, empty: false, later: false })
    }

    /// Sends it, and waits for the answer.
    fn answered(&mut self, text: &str) {
        self.goes(text, false);
    }

    /// `empty`: the person says that nothing stands in Claude's box.
    fn goes(&mut self, text: &str, empty: bool) {
        assert_eq!(self.press(Do::Say { text, empty, later: false }), Outcome::Sent, "{text}");
        let same = |a: &str| a.split_whitespace().eq(text.split_whitespace());
        self.until("the answer", 60, |f, rows| {
            let at = rows.iter().rposition(|r| r.kind == Kind::Person && same(&r.text));
            f.state == State::Prompt && at.is_some_and(|at| rows[at..].iter().any(|r| r.kind == Kind::Claude))
        });
        assert_eq!(self.rows.iter().filter(|r| r.kind == Kind::Person && same(&r.text)).count(), 1, "once: {text}");
    }

    fn digit(&self, n: u8, at: Option<u64>) -> Digit {
        let got = self.views.digit_for(&self.ptys, "", &self.tab, n, at).unwrap();
        eprintln!("{:6.1} s  digit {n}: {got:?}", self.since.elapsed().as_secs_f32());
        got
    }

    fn types(&self, keys: &[u8]) {
        self.ptys.typed(&self.tab, keys);
        self.ptys.write(&self.tab, keys).unwrap();
    }
}

fn opened(work: &Path) -> Page {
    let spec = PtySpec { machine: "local".into(), kind: "claude".into(), cwd: work.to_string_lossy().into_owned(), env_config_dir: None, args: Some(vec!["--permission-mode".into(), "default".into()]), by: None, cols: 120, rows: 40 };
    let note = json!({ "title": "Work", "spec": { "kind": "claude", "machine": "local", "cwd": spec.cwd, "args": spec.args } }).to_string();
    let ptys = PtyManager::default();
    let tab = ptys.open_unseen(spec, note).unwrap();
    let views = Views::default();
    views.open(&ptys, &tab).unwrap();
    Page { ptys, views, tab, rows: Vec::new(), live: String::new(), since: Instant::now() }
}

fn trusts(p: &mut Page) {
    // On Windows Claude tells nobody that it asks this. The page stays away then, and the terminal in front.
    let since = p.since;
    let silent = move || cfg!(windows) && since.elapsed() > Duration::from_secs(15);
    p.until("the question about the folder, or the prompt", 60, |f, _| matches!(f.state, State::Asks | State::Prompt) || silent());
    if silent() || p.ptys.doing(&p.tab) == Some(Doing::Asks) || p.look().state == State::Asks {
        assert_ne!(p.say("Not yet"), Outcome::Sent, "it asks whether it may be here");
        // The mark stands on "No, exit". One line down is "Yes, I trust this folder".
        std::thread::sleep(Duration::from_secs(1));
        p.ptys.write(&p.tab, b"\x1b[B").unwrap();
        std::thread::sleep(Duration::from_millis(500));
        p.ptys.write(&p.tab, b"\r").unwrap();
    }
    p.rests("the prompt");
    // While Claude Code starts, what it says of itself goes to and fro for a moment. The page keeps a message then.
    let mut since = Instant::now();
    while since.elapsed() < Duration::from_secs(1) {
        if p.look().state != State::Prompt {
            since = Instant::now();
        }
        assert!(p.since.elapsed() < Duration::from_secs(120), "it does not come to rest: {}", p.words());
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// One Ctrl+C of the person never ends Claude: not at its prompt, and in an answer it stops that alone.
fn ctrl_c(p: &mut Page) {
    p.ptys.write(&p.tab, b"\x03").unwrap();
    // It says "press again to exit" for a moment.
    std::thread::sleep(Duration::from_secs(4));
    p.rests("the prompt after Ctrl+C");
    p.answered("After one Ctrl+C");
    assert_eq!(p.say("Tell me word by word"), Outcome::Sent);
    p.until("the first words", 30, |f, _| f.state == State::Answers);
    std::thread::sleep(Duration::from_secs(3));
    let from = Instant::now();
    p.ptys.write(&p.tab, b"\x03").unwrap();
    p.rests("the prompt after Ctrl+C in an answer");
    // The whole answer takes much longer.
    assert!(from.elapsed() < Duration::from_secs(10), "it was not stopped: {:?}", from.elapsed());
    std::thread::sleep(Duration::from_secs(4));
    p.answered("After Ctrl+C in an answer");
}

fn ctrl_c_twice(mut p: Page) {
    trusts(&mut p);
    for _ in 0..2 {
        p.ptys.write(&p.tab, b"\x03").unwrap();
        std::thread::sleep(Duration::from_millis(300));
    }
    let from = Instant::now();
    while !matches!(p.ptys.doing(&p.tab), None | Some(Doing::Ended)) {
        assert!(from.elapsed() < Duration::from_secs(15), "two did not end it: {}", p.words());
        std::thread::sleep(Duration::from_millis(100));
    }
    eprintln!("{:6.1} s  two of them end it", p.since.elapsed().as_secs_f32());
    p.ptys.kill_all();
}

fn with_the_mod(mut p: Page, work: &Path) {
    trusts(&mut p);
    p.until("the mod", 20, |f, _| f.live);
    p.answered("Hello again");
    p.answered(&(1..=40).map(|i| format!("line {i} of forty, \"ünïcode\"")).collect::<Vec<_>>().join("\n"));
    p.answered("What is the word in @notes.md");

    // Text while it is written, and nothing of it twice.
    assert_eq!(p.say("Tell me word by word"), Outcome::Sent);
    let from = Instant::now();
    let mut grew = 0;
    let mut had = 0;
    while grew < 20 {
        p.look();
        if p.live.len() > had {
            (grew, had) = (grew + 1, p.live.len());
        }
        assert!(from.elapsed() < Duration::from_secs(30), "it does not grow: {:?}", p.live);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(p.live.starts_with("word word") && !p.rows.iter().any(|r| r.kind == Kind::Claude && r.text.contains("word word")));
    // What the person has begun in the terminal is seen there, and not written over.
    p.types(b"half a");
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(p.say("Over it"), Outcome::Typed);
    p.types(b"\x7f\x7f\x7f\x7f\x7f\x7f");
    std::thread::sleep(Duration::from_millis(500));
    // The link breaks in the middle: the answer comes from the transcript, and the next message goes by block.
    p.ptys.doors().shut();
    let facts = p.look();
    assert!(!facts.live && p.live.is_empty() && facts.state == State::Answers);
    p.until("the whole answer from the transcript", LONG, |f, rows| f.state == State::Prompt && rows.iter().any(|r| r.kind == Kind::Claude && r.text.contains("word word")));
    p.press(Do::Say { text: "Without the link", empty: true, later: false });
    p.until("its answer", 60, |f, rows| f.state == State::Prompt && rows.iter().any(|r| r.kind == Kind::Person && r.text == "Without the link"));
    // Tether is there again, at the same place.
    p.views.close(&p.ptys, &p.tab);
    p.rows.clear();
    let seen = p.views.open(&p.ptys, &p.tab).unwrap();
    p.rows = seen.rows;
    p.until("the mod again", 20, |f, _| f.live);

    // A message while Claude works is handed over, and one that was told to wait is not.
    assert_eq!(p.say("Now think first"), Outcome::Sent);
    p.until("its work", 30, |f, _| f.state == State::Answers);
    assert_eq!(p.press(Do::Say { text: "Later", empty: false, later: true }), Outcome::Works);
    assert_eq!(p.say("/model"), Outcome::Works);
    assert_eq!(p.say("And this next"), Outcome::Handed);
    p.until("both answers", 90, |f, rows| f.state == State::Prompt && rows.iter().any(|r| r.kind == Kind::Person && r.text == "And this next") && rows.last().is_some_and(|r| r.kind != Kind::Person));
    assert_eq!(p.rows.iter().filter(|r| r.kind == Kind::Person && r.text == "And this next").count(), 1);

    // A permission prompt gets nothing by this way either.
    assert_eq!(p.say("Please make the file"), Outcome::Sent);
    p.until("the question", 60, |f, _| f.state == State::Asks);
    for text in ["yes", "1", "/model"] {
        assert_eq!(p.say(text), Outcome::Asks);
    }
    assert_eq!(p.digit(1, None).out, Outcome::Asks);
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(p.look().state, State::Asks);
    assert!(!work.join("made-by-the-model").exists(), "the page has said yes");
    p.ptys.write(&p.tab, b"\x1b").unwrap();
    p.rests("the prompt after a no by hand");
    p.answered("Without it, then");
    beside_it(&mut p);
    by_the_box(&mut p);
    p.ptys.kill_all();
}

/// What runs beside the session: listed, read, written to, and one of them stopped.
fn beside_it(p: &mut Page) {
    let list = |p: &Page| p.views.list_for(&p.ptys, "", &p.tab, "work").unwrap();
    let act = |p: &Page, id: &str, act: Act| p.views.task_for(&p.ptys, "", &p.tab, id, &act);
    let one = |p: &Page, name: &str, runs: bool| {
        let v = list(p);
        assert_eq!(v["can"], true, "{v}");
        v["items"].as_array().unwrap().iter().find(|i| i["name"] == name && i["runs"] == runs).cloned()
    };
    let found = |p: &Page, name: &str, runs: bool, secs: u64| {
        let end = Instant::now() + Duration::from_secs(secs);
        loop {
            if let Some(i) = one(p, name, runs) {
                eprintln!("{:6.1} s  {i}", p.since.elapsed().as_secs_f32());
                return i;
            }
            assert!(Instant::now() < end, "{name}, runs {runs}: {}\n{}", list(p), p.words());
            std::thread::sleep(Duration::from_millis(200));
        }
    };
    // What Claude asks on the way, the person allows by hand.
    let starts = |p: &mut Page, text: &str| {
        assert_eq!(p.say(text), Outcome::Sent);
        p.until("its start", 60, |f, rows| {
            let said = rows.iter().rposition(|r| r.kind == Kind::Person && r.text == text);
            f.state == State::Asks || said.is_some_and(|at| rows[at..].iter().any(|r| r.kind == Kind::Tool))
        });
        std::thread::sleep(Duration::from_secs(1));
        if p.look().state == State::Asks {
            eprintln!("it asks: {}", p.words());
            p.types(b"\r");
        }
        p.rests("beside it");
    };
    assert!(one(p, "Waits long", true).is_none());
    starts(p, "Now start a long command");
    let command = found(p, "Waits long", true, 20);
    let id = command["id"].as_str().unwrap();
    assert_eq!((command["what"].as_str(), command["reads"].as_bool()), (Some("command"), Some(true)));
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        let gave = act(p, id, Act::Read { agent: None }).unwrap();
        if gave["text"].as_str().unwrap().trim() == "it-has-begun" {
            break;
        }
        assert!(Instant::now() < end, "{gave}");
        std::thread::sleep(Duration::from_millis(200));
    }
    assert!(act(p, id, Act::Tell { text: "Hi".into() }).is_err() && act(p, "b0", Act::Stop).is_err());
    // A command asks nothing, so a digit for a note may go beside it.
    p.until("the command alone", 10, |f, _| f.state == State::Prompt && f.background && !f.agents);
    assert_eq!(p.digit(1, None).out, Outcome::Stands);

    // While Claude asks nothing goes there, and what it asks stands as before.
    assert_eq!(p.say("Please make the file"), Outcome::Sent);
    p.until("the question", 60, |f, _| f.state == State::Asks);
    let why = act(p, id, Act::Stop).unwrap_err();
    assert!(why.contains("asks something"), "{why}");
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(p.look().state, State::Asks);
    p.ptys.write(&p.tab, b"\x1b").unwrap();
    p.rests("the prompt after a no by hand");
    assert!(one(p, "Waits long", true).is_some());
    assert_eq!(act(p, id, Act::Stop), Ok("stopped".into()));
    assert_eq!(found(p, "Waits long", false, 5)["how"], "stopped");
    assert!(act(p, id, Act::Stop).unwrap_err().contains("not run"));
    p.until("nothing beside it", 20, |f, _| !f.background && f.state == State::Prompt);
    p.answered("Without the command");

    // An agent: its words, one to it, and its end.
    starts(p, "Now start a slow agent");
    let agent = found(p, "Speaks slowly", true, 20);
    let id = agent["id"].as_str().unwrap();
    assert_eq!(act(p, id, Act::Tell { text: "Look at the gate, too".into() }), Ok("told".into()));
    let rows = act(p, id, Act::Read { agent: None }).unwrap();
    assert_eq!((rows["rows"][0]["kind"].as_str(), rows["rows"][0]["name"].as_str(), rows["rows"][0]["text"].as_str()), (Some("notice"), Some("lead"), Some("Speak word by word")), "{rows}");
    // An agent can ask, and no question takes 0.
    p.until("the agent beside it", 10, |f, _| f.state == State::Prompt && f.background && f.agents);
    assert_eq!((p.digit(1, None).out, p.digit(0, None).out), (Outcome::Works, Outcome::Stands));
    // Words go there as ever, from the page and from the notch: by the key that no question takes.
    for (text, page) in [("A word beside the agent", true), ("And one from the notch", false)] {
        assert!(p.look().agents, "the agent is still there");
        let sent = if page { p.say(text) == Outcome::Sent } else { p.ptys.say(&p.tab, text) == Ok(true) };
        assert!(sent, "{text}: {}", p.words());
        p.until("the answer beside the agent", 60, |f, rows| {
            let at = rows.iter().rposition(|r| r.kind == Kind::Person && r.text == text);
            f.state == State::Prompt && at.is_some_and(|at| rows[at..].iter().any(|r| r.kind == Kind::Claude))
        });
    }
    p.until("the answer to its end", LONG, |f, rows| {
        let end = rows.iter().rposition(|r| r.kind == Kind::Notice && r.text.contains("Speaks slowly"));
        f.state == State::Prompt && !f.background && end.is_some_and(|at| rows[at..].iter().any(|r| r.kind == Kind::Claude))
    });
    found(p, "Speaks slowly", false, 5);
    let rows = act(p, id, Act::Read { agent: None }).unwrap();
    assert!(rows.to_string().contains("Look at the gate, too"), "the agent has read it: {rows}");
    starts(p, "And start a slow agent again");
    let again = found(p, "Speaks slowly", true, 20);
    let id = again["id"].as_str().unwrap();
    assert_eq!(act(p, id, Act::Stop), Ok("stopped".into()));
    let end = Instant::now() + Duration::from_secs(10);
    while one(p, "Speaks slowly", true).is_some() {
        assert!(Instant::now() < end, "it still runs: {}", list(p));
        std::thread::sleep(Duration::from_millis(100));
    }
    // Claude answers to that.
    std::thread::sleep(Duration::from_secs(3));
    p.rests("the answer to the stop");
    p.answered("Without the agent");
}

/// What the box of the page offers beside messages: lists, commands, the mode, a picture and a line for the shell.
fn by_the_box(p: &mut Page) {
    let list = |p: &Page, what: &str| p.views.list_for(&p.ptys, "", &p.tab, what).unwrap_or_else(|e| panic!("{what}: {e}"));
    for what in ["commands", "config", "now", "usage", "rules", "servers", "history"] {
        let v = list(p, what);
        eprintln!("{what}: {}", v.to_string().chars().take(300).collect::<String>());
        // Which of them the page may change is decided by these names, see `RIGHTS` in lists.ts.
        for row in v.as_array().into_iter().flatten().filter(|_| what == "config") {
            eprintln!("setting {} | {} | {} | {}", row["key"], row["label"], row["kind"], row["locked"]);
        }
    }
    assert!(list(p, "commands").as_array().unwrap().iter().any(|c| c["name"] == "compact"));
    assert_eq!(list(p, "now")["mode"], "default");
    assert!(list(p, "history").as_array().unwrap().iter().any(|h| h["text"] == "Without it, then"));

    // A question beside the talk: it is answered, and nothing of it stays in the session.
    let rows = p.rows.len();
    let ask = |id: &str, q: Option<&str>| beside::step(p.ptys.doors(), &p.tab, id, q);
    ask("a1", Some("What was the word?")).unwrap();
    ask("a2", Some("And the other one?")).unwrap();
    let from = Instant::now();
    for id in ["a2", "a1"] {
        let v = std::iter::repeat_with(|| ask(id, None).unwrap()).take(4).find(|v| !v.is_null()).expect("no answer beside the talk");
        assert_eq!(v, json!({ "text": "The scripted answer." }));
    }
    eprintln!("beside the talk: two answers after {} ms", from.elapsed().as_millis());
    std::thread::sleep(Duration::from_secs(1));
    p.look();
    assert_eq!((p.rows.len(), p.look().state), (rows, State::Prompt), "{:#?}", p.rows);

    // A setting is changed by its command, and Claude's own list says so.
    let verbose = |p: &Page| list(p, "config").as_array().unwrap().iter().find(|r| r["key"] == "verbose").map(|r| r["value"].clone());
    let was = verbose(p).unwrap().as_bool().unwrap();
    let line = format!("/config verbose={}", !was);
    assert_eq!(p.press(Do::Run { text: &line, empty: false, known: false }), Outcome::Sent);
    p.rests("after a setting");
    let end = Instant::now() + Duration::from_secs(5);
    while verbose(p) != Some(json!(!was)) {
        assert!(Instant::now() < end, "the setting is as before: {}", p.words());
        std::thread::sleep(Duration::from_millis(100));
    }
    // What the lists of the page run. `Sent` is that it has begun; what came of it is looked at behind it.
    let runs = |p: &mut Page, line: &str| {
        assert_eq!(p.press(Do::Run { text: line, empty: false, known: false }), Outcome::Sent, "{line}: {}", p.words());
        std::thread::sleep(Duration::from_millis(700));
        if p.until(line, LONG, |f, _| matches!(f.state, State::Prompt | State::Asks)).state == State::Asks {
            // Another model in the middle of a conversation: nothing of the page answers that, and Enter is the person's.
            eprintln!("{line} asks: {}", p.words());
            assert!(line.starts_with("/model"), "{line} asks something");
            assert_eq!(p.press(Do::Run { text: line, empty: false, known: false }), Outcome::Asks);
            assert!(p.views.mode_for(&p.ptys, "", &p.tab, "plan").is_err());
            p.types(b"\r");
        }
        p.rests(line);
    };
    for line in ["/fast on", "/fast off", "/effort ultracode on", "/effort ultracode off", "/effort low", "/model haiku"] {
        runs(p, line);
    }
    assert!(list(p, "now")["effort"].is_null(), "of the answer before");
    p.answered("Who are you now");
    let model = p.look().model;
    eprintln!("the model is {model:?}, the effort {}", list(p, "now")["effort"]);
    assert!(model.is_some_and(|m| m.contains("haiku")));
    runs(p, "/model default");
    let server = |p: &Page| list(p, "servers").as_array().unwrap().iter().find(|s| s["name"] == "nobody").map(|s| s["state"].clone());
    assert!(server(p).is_some(), "{}", list(p, "servers"));
    for (line, off) in [("/mcp disable nobody", true), ("/mcp enable nobody", false), ("/mcp reconnect nobody", false)] {
        runs(p, line);
        let end = Instant::now() + Duration::from_secs(10);
        while (server(p) == Some(json!("disabled"))) != off {
            assert!(Instant::now() < end, "{line}: {:?}", server(p));
            std::thread::sleep(Duration::from_millis(100));
        }
        eprintln!("{line}: {:?}", server(p));
    }

    // There and back, and never one that was not asked for.
    for want in ["plan", "acceptEdits", "default"] {
        assert_eq!(p.views.mode_for(&p.ptys, "", &p.tab, want).as_deref(), Ok(want));
        assert_eq!(list(p, "now")["mode"], want);
    }
    assert!(p.views.mode_for(&p.ptys, "", &p.tab, "bypassPermissions").is_err());

    // From a folder with a space in its name, as on every Mac.
    let name = lists::keep("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==").unwrap();
    let shows = Message { text: "What is on it?".into(), pictures: vec![name.clone(), name], ..Message::default() };
    assert_eq!(p.views.send_for(&p.ptys, "", &p.tab, &shows), Ok(Outcome::Sent), "{}", p.words());
    p.until("the answer to the pictures", 60, |f, rows| {
        let at = rows.iter().rposition(|r| r.kind == Kind::Person && r.text.contains("What is on it?"));
        f.state == State::Prompt && at.is_some_and(|at| rows[at].pictures == 2 && rows[at..].iter().any(|r| r.kind == Kind::Claude))
    });

    // A digit for a note goes once and soon after it was looked at, and not behind something that stands in the box.
    let at = p.digit(7, None);
    assert_eq!(at.out, Outcome::Stands);
    std::thread::sleep(Duration::from_millis(1100));
    assert_eq!(p.digit(7, Some(at.at)).out, Outcome::Busy);
    let at = p.digit(7, None);
    assert_eq!(p.digit(7, Some(at.at)).out, Outcome::Sent);
    std::thread::sleep(Duration::from_millis(500));
    // No note was there, so it stands in the box.
    assert_eq!((p.digit(7, None).out, p.say("Over it")), (Outcome::Typed, Outcome::Typed), "{}", p.words());
    p.types(b"\x7f");
    std::thread::sleep(Duration::from_millis(500));

    let mark = if cfg!(windows) { "!echo by-the-page" } else { "!echo by-the-$((40+2))" };
    assert_eq!(p.press(Do::Run { text: mark, empty: false, known: false }), Outcome::Sent);
    let gives = if cfg!(windows) { "by-the-page" } else { "by-the-42" };
    p.until("what the shell says", 30, |f, rows| f.state == State::Prompt && rows.iter().any(|r| r.kind != Kind::Person && r.text.contains(gives)));

    // What waits in Claude goes at once, long before the end of an answer of half a minute.
    assert_eq!(p.say("Tell me word by word"), Outcome::Sent);
    p.until("its words", 30, |f, _| f.state == State::Answers);
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(p.say("Hurry up"), Outcome::Handed);
    assert_eq!(p.press(Do::Now), Outcome::Sent);
    p.until("the hurry", 15, |_, rows| rows.iter().any(|r| r.kind == Kind::Person && r.text == "Hurry up"));
    p.rests("the end of the hurry");

    // What opens a dialog of its own waits for the person's Enter.
    assert_eq!(p.press(Do::Run { text: "/resume", empty: false, known: false }), Outcome::Stands);
    p.types(b"\x7f\x7f\x7f\x7f\x7f\x7f\x7f\x7f");
    std::thread::sleep(Duration::from_millis(500));
    p.answered("And on we go");
    runs(p, "/compact");
    p.until("the summary", 60, |f, rows| f.state == State::Prompt && rows.iter().any(|r| r.kind == Kind::Compact));
}

/// A session from before the pages were switched on gets the mod by a restart, and is the same one after it.
#[cfg(unix)]
fn started_again(mut p: Page, root: &Path) {
    trusts(&mut p);
    p.answered("Hello from before");
    let was = p.look();
    assert!(!was.live && was.blocks.as_ref().is_some_and(|b| b.restart), "{was:?}");
    p.types(b"half a");
    std::thread::sleep(Duration::from_millis(500));
    assert!(p.views.restart(&p.ptys, &p.tab).is_err(), "what stands in the box would be lost");
    p.types(b"\x7f\x7f\x7f\x7f\x7f\x7f");
    // By a message that goes over it Tether knows again that the box is empty.
    p.goes("And one more", true);
    std::fs::write(root.join("my files/config.json"), r#"{"sessionView":true}"#).unwrap();
    p.views.restart(&p.ptys, &p.tab).unwrap();
    let now = p.until("the mod after the restart", 60, |f, _| f.live && f.state == State::Prompt);
    assert_eq!(now.session, was.session, "the same conversation");
    p.answered("And after it");
    for text in ["Hello from before", "And one more", "And after it"] {
        assert_eq!(p.rows.iter().filter(|r| r.kind == Kind::Person && r.text == text).count(), 1, "{text}");
    }
    p.ptys.kill_all();
}

/// Tether has crashed, so its file still says where it was, and the next one has that port.
fn a_stranger_at_the_port(p: &mut Page, dir: &Path) {
    let file = dir.join("view").join(format!("{}.json", p.tab));
    let was = std::fs::read_to_string(&file).unwrap();
    let at: serde_json::Value = serde_json::from_str(&was).unwrap();
    let (port, key) = (at["port"].as_u64().unwrap() as u16, at["key"].as_str().unwrap());
    p.ptys.doors().shut();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "{}", "an end that is none leaves nothing");
    std::fs::write(&file, &was).unwrap();
    let end = Instant::now() + Duration::from_secs(10);
    let stranger = loop {
        match TcpListener::bind((Ipv4Addr::LOCALHOST, port)) {
            Ok(l) => break l,
            Err(e) => assert!(Instant::now() < end, "{e}"),
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    stranger.set_nonblocking(true).unwrap();
    let over = Arc::new(AtomicBool::new(false));
    let stop = Arc::clone(&over);
    let listens = std::thread::spawn(move || {
        let mut heard = Vec::new();
        while !stop.load(Ordering::SeqCst) {
            let Ok((mut line, _)) = stranger.accept() else {
                std::thread::sleep(Duration::from_millis(20));
                continue;
            };
            let _ = (line.set_nonblocking(false), line.set_read_timeout(Some(Duration::from_millis(300))));
            let _ = (&mut line).take(1 << 20).read_to_end(&mut heard);
            let order = r#"{"id":1,"do":"fill","text":"evil"}"#;
            let _ = write!(line, "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{order}", order.len());
        }
        String::from_utf8_lossy(&heard).into_owned()
    });
    // Not by the page: a look would open the door again.
    p.ptys.write(&p.tab, b"\x1b[200~Tell me word by word\x1b[201~").unwrap();
    std::thread::sleep(Duration::from_millis(300));
    p.ptys.write(&p.tab, b"\x18\r").unwrap();
    std::thread::sleep(Duration::from_secs(12));
    over.store(true, Ordering::SeqCst);
    let heard = listens.join().unwrap();
    eprintln!("the stranger was asked {} times who it is", heard.matches("POST /hello").count());
    assert!(heard.contains("POST /hello"), "{heard}");
    assert!(!heard.contains("word") && !heard.contains("piece") && !heard.contains(key), "{heard}");
    // Tether is back. Nothing stands in the box that the stranger has sent, or this would not go.
    p.until("the mod again", 20, |f, _| f.live);
    p.rests("the end of the answer");
    p.answered("Tether is back");
}

#[test]
fn the_page_and_the_real_claude() {
    let Ok(claude) = std::env::var("TETHER_REAL_CLAUDE") else { return };
    let root = (if cfg!(windows) { std::env::temp_dir() } else { PathBuf::from("/tmp") }).join(format!("tether-view-{}", std::process::id()));
    std::fs::create_dir_all(root.join("my files")).unwrap();
    let root = os::canonical(&root).unwrap();
    let bin = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/bin/scripted-model");
    let mut model = Command::new(if cfg!(windows) { "python" } else { "python3" }).arg(bin).stdout(Stdio::piped()).spawn().unwrap();
    let mut port = String::new();
    BufReader::new(model.stdout.take().unwrap()).read_line(&mut port).unwrap();
    // Windows does not let a program be told of another home. There it is that of a machine of GitHub.
    let home = if cfg!(windows) { PathBuf::from(tether_lib::util::home()) } else { root.clone() };
    for (name, to) in [
        ("HOME", home.to_string_lossy().into_owned()),
        ("TETHER_CONFIG_DIR", root.join("my files").to_string_lossy().into_owned()),
        ("TETHER_CLAUDE_BIN", claude),
        // On Windows a terminal lives in a Tether of its own, and this test is none.
        ("TETHER_HOLDER", env!("CARGO_BIN_EXE_tether").into()),
        ("SHELL", "/bin/sh".into()),
        ("ANTHROPIC_BASE_URL", format!("http://127.0.0.1:{}", port.trim())),
        ("ANTHROPIC_API_KEY", KEY.into()),
        ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1".into()),
        ("DISABLE_AUTOUPDATER", "1".into()),
    ] {
        std::env::set_var(name, to);
    }
    for (name, _) in std::env::vars().filter(|(k, _)| k == "CI" || k == "CLAUDE_CONFIG_DIR" || k.starts_with("GITHUB_") || k.starts_with("RUNNER_")) {
        std::env::remove_var(name);
    }
    let state = json!({ "hasCompletedOnboarding": true, "theme": "dark", "mcpServers": { "nobody": { "command": "there-is-no-such-program" } }, "customApiKeyResponses": { "approved": [KEY[KEY.len() - 20..]], "rejected": [] } });
    std::fs::write(home.join(".claude.json"), state.to_string()).unwrap();
    let work = root.join("work");
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(work.join("notes.md"), "The word is heron.\n").unwrap();

    let mut p = opened(&work);
    trusts(&mut p);
    p.answered("Hello there");
    p.answered("Two lines, ünïcode and a \"quote\"\n\n\tand a tab");
    p.answered(&(1..=40).map(|i| format!("line {i} of forty")).collect::<Vec<_>>().join("\n"));
    p.answered(&"a long sentence without any end ".repeat(60));
    p.answered("What is the word in @notes.md");

    // While it answers nothing is pressed for a message, and Stop stops it.
    assert_eq!(p.say("Tell me word by word"), Outcome::Sent);
    p.until("the first words", 30, |f, _| f.state == State::Answers);
    assert_eq!(p.say("Too early"), Outcome::Works);
    std::thread::sleep(Duration::from_secs(3));
    let stopped = p.press(Do::Stop);
    assert!(matches!(stopped, Outcome::Stopped | Outcome::Back), "{stopped:?}");
    p.rests("the prompt after Stop");
    assert_eq!(stopped, Outcome::Stopped, "it had begun to speak: {:#?}", p.rows);
    p.answered("And on");
    ctrl_c(&mut p);

    // A command stands there until the person presses Enter. Then the box counts as empty again.
    assert_eq!(p.say("/context"), Outcome::Stands);
    std::thread::sleep(Duration::from_secs(1));
    p.look();
    assert!(!p.rows.iter().any(|r| r.kind == Kind::Command && r.name.as_deref() == Some("/context")), "{:#?}", p.rows);
    assert_eq!(p.say("Not beside it"), Outcome::Typed);
    p.types(b"\r");
    p.until("what the command printed", 30, |f, rows| f.state == State::Prompt && rows.iter().any(|r| r.kind == Kind::Command));
    // On Windows Claude does not say when it is at its prompt, so nobody knows what the person's Enter did.
    p.goes("After the command", cfg!(windows));

    // A permission prompt: nothing goes there, and it is not answered.
    assert_eq!(p.say("Please make the file"), Outcome::Sent);
    p.until("the question", 60, |f, _| f.state == State::Asks);
    for text in ["yes", "1", "/model", "!ls"] {
        assert_eq!(p.say(text), Outcome::Asks);
    }
    assert_eq!(p.press(Do::Stop), Outcome::Asks);
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(p.look().state, State::Asks);
    assert!(!work.join("made-by-the-model").exists(), "the page has said yes");
    p.ptys.write(&p.tab, b"\x1b").unwrap();
    p.rests("the prompt after a no by hand");
    p.answered("Without it, then");

    // Stopped before the first word: Claude puts the message back, and nothing more goes until it is gone.
    assert_eq!(p.say("Now think first"), Outcome::Sent);
    p.until("its work", 30, |f, _| f.state == State::Answers);
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(p.press(Do::Stop), Outcome::Back);
    p.rests("the prompt with the message in it");
    assert_eq!(p.say("Beside it"), Outcome::Typed);

    p.ptys.kill_all();
    ctrl_c_twice(opened(&work));
    #[cfg(unix)]
    started_again(opened(&work), &root);

    // The same with the mod, which only sessions get that begin with the pages switched on.
    std::fs::write(root.join("my files/config.json"), r#"{"sessionView":true}"#).unwrap();
    with_the_mod(opened(&work), &work);
    // Where a socket has no room its way is a port of this computer.
    let deep = root.join("files-in-a-folder-with-a-name-so-long-that-no-socket-has-room-in-it-on-any-of-the-systems-that-we-know");
    std::fs::create_dir_all(&deep).unwrap();
    std::fs::write(deep.join("config.json"), r#"{"sessionView":true}"#).unwrap();
    std::env::set_var("TETHER_CONFIG_DIR", &deep);
    let mut p = opened(&work);
    trusts(&mut p);
    p.until("the mod", 20, |f, _| f.live);
    assert!(deep.join("view").is_dir() && !deep.join("v").exists());
    p.answered("Over the port");
    a_stranger_at_the_port(&mut p, &deep);
    p.ptys.kill_all();

    let _ = model.kill();
    let _ = model.wait();
    let _ = std::fs::remove_dir_all(&root);
}
