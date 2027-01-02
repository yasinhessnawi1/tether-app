//! Going back to an earlier message from the page of a session, with the real Claude Code against a scripted model on
//! the same machine: the look, the files, the undo, the talk, and what stays as it is. It runs only where
//! TETHER_REAL_CLAUDE names the program.

mod stage;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use tether_lib::pty::PtyManager;
use tether_lib::talk::back::Act;
use tether_lib::talk::rows::{Kind, Row};
use tether_lib::talk::send::{Do, Outcome};
use tether_lib::talk::{Facts, State, Views};
use tether_lib::types::PtySpec;

struct Page {
    ptys: PtyManager,
    views: Views,
    tab: String,
    work: PathBuf,
    rows: Vec<Row>,
}

impl Page {
    fn look(&mut self) -> Facts {
        let seen = self.views.look(&self.ptys, &self.tab, None).unwrap();
        if seen.anew {
            self.rows.clear();
        }
        self.rows.retain(|r| !seen.gone.contains(&r.id));
        self.rows.extend(seen.rows);
        seen.facts
    }

    fn until(&mut self, what: &str, f: impl Fn(&Facts, &[Row]) -> bool) {
        let t = Instant::now();
        loop {
            let facts = self.look();
            if f(&facts, &self.rows) {
                return eprintln!("{:5.1} s until {what}", t.elapsed().as_secs_f32());
            }
            assert!(t.elapsed() < Duration::from_secs(60), "waited for {what}: {facts:?}\n{:#?}\n{}", self.rows, stage::claudes_files());
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Says it, and waits for the answer. The name of the message.
    fn says(&mut self, text: &str) -> String {
        self.until("the prompt", |f, _| f.state == State::Prompt);
        assert_eq!(self.views.press(&self.ptys, &self.tab, Do::Say { text, empty: false, later: false }).unwrap(), Outcome::Sent, "{text}");
        let at = |rows: &[Row]| rows.iter().rposition(|r| r.kind == Kind::Person && r.text == text);
        self.until("the answer", |f, rows| f.state == State::Prompt && at(rows).is_some_and(|n| rows[n..].iter().any(|r| r.kind == Kind::Claude && !r.text.is_empty())));
        self.rows[at(&self.rows).unwrap()].id.clone()
    }

    fn uses(&mut self, name: &str, input: Value) -> String {
        self.says(&format!("Use this: {}", json!({ "name": name, "input": input })))
    }

    fn act(&self, act: Act) -> Result<Value, String> {
        let t = Instant::now();
        let out = self.views.back_for(&self.ptys, "", &self.tab, &act);
        eprintln!("{:5} ms {act:?}: {out:?}", t.elapsed().as_millis());
        out
    }

    fn go(&self, to: &str, mark: Option<&Value>, talk: bool) -> Value {
        self.act(Act::Go { to: to.into(), mark: mark.map(|m| m.as_str().unwrap().into()), talk }).unwrap()
    }

    fn text(&self, name: &str) -> Option<String> {
        std::fs::read_to_string(self.work.join(name)).ok().map(|t| t.replace("\r\n", "\n"))
    }
}

/// name and what happens to it, in order.
fn files(v: &Value) -> Vec<(String, String)> {
    let one = |f: &Value| (Path::new(f["path"].as_str().unwrap()).file_name().unwrap().to_string_lossy().into_owned(), f["how"].as_str().unwrap_or_default().to_string());
    let mut all: Vec<_> = v.as_array().unwrap_or_else(|| panic!("no list: {v}")).iter().map(one).collect();
    all.sort();
    all
}

fn is(all: &[(&str, &str)]) -> Vec<(String, String)> {
    all.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

#[test]
fn back_to_an_earlier_message_and_the_real_claude() {
    let Some(st) = stage::stage("back") else { return };
    std::fs::write(st.root.join("files/config.json"), r#"{"sessionView":true}"#).unwrap();
    let work = PathBuf::from(&st.work);
    std::fs::write(work.join("my bed.txt"), "bean\n").unwrap();
    let ptys = PtyManager::default();
    let args: Vec<String> = ["--permission-mode", "acceptEdits", "--allowedTools=Read,Edit,Write"].map(String::from).to_vec();
    let spec = PtySpec { machine: "local".into(), kind: "claude".into(), cwd: st.work.clone(), env_config_dir: None, args: Some(args), by: None, cols: 120, rows: 40 };
    let note = json!({ "title": "Garden", "spec": { "kind": "claude", "machine": "local", "cwd": st.work, "args": spec.args } }).to_string();
    let tab = ptys.open_unseen(spec, note).unwrap();
    let views = Views::default();
    views.open(&ptys, &tab).unwrap();
    let mut p = Page { ptys, views, tab, work: work.clone(), rows: Vec::new() };
    p.until("the mod", |f, _| f.live);

    let bed = work.join("my bed.txt");
    let first = p.says("Hello there");
    let read = p.uses("Read", json!({ "file_path": bed }));
    p.uses("Edit", json!({ "file_path": bed, "old_string": "bean", "new_string": "kale" }));
    let made = p.uses("Write", json!({ "file_path": work.join("new.txt"), "content": "by Claude\n" }));
    p.says("Thank you");
    assert_eq!((p.text("my bed.txt").as_deref(), p.text("new.txt").as_deref()), (Some("kale\n"), Some("by Claude\n")));

    // The look names each file and changes nothing.
    let look = |p: &Page, to: &str| p.act(Act::Look { to: to.into() }).unwrap();
    let rows = p.rows.len();
    let v = look(&p, &read);
    assert_eq!(files(&v["files"]), is(&[("my bed.txt", "changed"), ("new.txt", "deleted")]));
    assert_eq!(files(&look(&p, &made)["files"]), is(&[("new.txt", "deleted")]));
    p.look();
    assert_eq!((p.rows.len(), p.text("my bed.txt").as_deref(), p.text("new.txt").as_deref()), (rows, Some("kale\n"), Some("by Claude\n")));

    // Somebody writes there after the look: nothing is done, and it is shown again.
    std::fs::write(&bed, "kale\nmine\n").unwrap();
    let other = p.go(&read, Some(&v["mark"]), true);
    assert_eq!(files(&other["other"]["files"]), is(&[("my bed.txt", "changed"), ("new.txt", "deleted")]));
    assert_eq!((p.text("my bed.txt").as_deref(), p.text("new.txt").as_deref()), (Some("kale\nmine\n"), Some("by Claude\n")));

    // Before the first message there is no talk, and then the files stay too.
    let v = look(&p, &first);
    let why = p.act(Act::Go { to: first.clone(), mark: v["mark"].as_str().map(String::from), talk: true }).unwrap_err();
    assert!(why.contains("Before the first message"), "{why}");
    assert_eq!(p.text("my bed.txt").as_deref(), Some("kale\nmine\n"));

    // The files, and the undo of it.
    let v = p.go(&read, Some(&other["other"]["mark"]), false);
    assert_eq!((files(&v["done"]), v["left"].as_array().unwrap().len()), (is(&[("my bed.txt", "changed"), ("new.txt", "deleted")]), 0));
    assert_eq!((p.text("my bed.txt").as_deref(), p.text("new.txt")), (Some("bean\n"), None));
    let last = p.act(Act::Last).unwrap();
    assert_eq!(last["undo"], v["undo"]);
    let u = p.act(Act::Undo { id: v["undo"].as_str().unwrap().into() }).unwrap();
    assert_eq!((files(&u["done"]), u["left"].as_array().unwrap().len()), (is(&[("my bed.txt", "changed"), ("new.txt", "back")]), 0));
    assert_eq!((p.text("my bed.txt").as_deref(), p.text("new.txt").as_deref()), (Some("kale\nmine\n"), Some("by Claude\n")));

    // Not while it works.
    p.until("the prompt", |f, _| f.state == State::Prompt);
    assert_eq!(p.views.press(&p.ptys, &p.tab, Do::Say { text: "Tell me word by word", empty: false, later: false }).unwrap(), Outcome::Sent);
    p.until("its work", |f, _| f.state == State::Answers);
    let v = look(&p, &made);
    assert_eq!(p.look().state, State::Answers);
    let why = p.act(Act::Go { to: made.clone(), mark: v["mark"].as_str().map(String::from), talk: false }).unwrap_err();
    assert_eq!((p.look().state, why.as_str()), (State::Answers, "This session works now."));
    assert_eq!((p.text("my bed.txt").as_deref(), p.text("new.txt").as_deref()), (Some("kale\nmine\n"), Some("by Claude\n")));
    assert_eq!(p.views.press(&p.ptys, &p.tab, Do::Stop).unwrap(), Outcome::Stopped);
    p.until("the prompt after Stop", |f, _| f.state == State::Prompt);
    std::thread::sleep(Duration::from_secs(1));

    // Files and talk. What somebody has written into "my bed.txt" since goes too, and the look has named it. The session goes on.
    let v = look(&p, &made);
    let v = p.go(&made, Some(&v["mark"]), true);
    assert_eq!((files(&v["done"]), &v["talk"]), (is(&[("my bed.txt", "changed"), ("new.txt", "deleted")]), &json!(true)), "{v}");
    assert_eq!((p.text("my bed.txt").as_deref(), p.text("new.txt")), (Some("kale\n"), None));
    // Its page is shorter at once, and stays so while nothing is said.
    let said = |p: &Page| p.rows.iter().filter(|r| r.kind == Kind::Person).map(|r| r.text.clone()).collect::<Vec<_>>();
    p.until("the shorter page", |_, rows| !rows.iter().any(|r| r.text == "Thank you"));
    assert!(p.rows.iter().any(|r| r.text.contains("my bed.txt")) && !said(&p).iter().any(|t| t.contains("new.txt") || t == "Tell me word by word"), "{:#?}", said(&p));
    let short = said(&p);
    p.says("And on from here");
    assert_eq!(said(&p), [short, vec!["And on from here".to_string()]].concat());
    // Only the talk.
    let v = p.go(&read, None, true);
    assert_eq!((v["done"].as_array().unwrap().len(), &v["talk"]), (0, &json!(true)));
    assert_eq!(p.text("my bed.txt").as_deref(), Some("kale\n"));
    p.says("Once more");
    assert_eq!(p.rows.iter().filter(|r| r.kind == Kind::Person).map(|r| r.text.as_str()).collect::<Vec<_>>(), ["Hello there", "Once more"]);

    // It ends before the next message, and the person returns: Claude goes on from the shorter talk, and the page shows that.
    let v = p.go(&p.rows.iter().find(|r| r.text == "Once more").unwrap().id.clone(), None, true);
    assert_eq!(v["talk"], json!(true));
    p.until("the shorter page again", |_, rows| !rows.iter().any(|r| r.text == "Once more"));
    p.views.restart(&p.ptys, &p.tab).unwrap();
    p.until("the mod after the return", |f, _| f.live && f.state == State::Prompt);
    p.look();
    assert_eq!(said(&p), ["Hello there"]);
    let views = Views::default();
    assert_eq!(views.open(&p.ptys, &p.tab).unwrap().rows.iter().filter(|r| r.kind == Kind::Person).count(), 1, "a page that is opened then");
    p.says("Back again");
    assert_eq!(said(&p), ["Hello there", "Back again"]);
    p.ptys.kill_all();
}
