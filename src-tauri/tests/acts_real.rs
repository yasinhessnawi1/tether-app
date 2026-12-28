//! Whether a real Claude Code that stopped with open tasks goes on when a persona tells it to, once, and not again
//! without a change. Against a scripted model on the same machine, a made-up key and a made-up home.
//! It runs only where TETHER_REAL_CLAUDE names the program, which is on GitHub's machines.

mod stage;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use serde_json::json;

use tether_lib::guard::Right;
use tether_lib::persona::acts::{once, State};
use tether_lib::persona::{Id, Personas};
use tether_lib::pty::{Doing, PtyManager};
use tether_lib::shelf::now;
use tether_lib::types::PtySpec;

const PROJECT: &str = "p-0000000a";
const TETHER: &str = env!("CARGO_BIN_EXE_tether");
/// So long nobody has touched this computer, in seconds, and so long the session stands still, in ms.
const GONE: f64 = 3600.0;
const STOOD: u64 = 16 * 60 * 1000;
const SAYS: &str = "From Tether, not typed by the person";

fn git(dir: &Path, args: &[&str]) {
    let o = Command::new("git").args(["-c", "user.name=T", "-c", "user.email=t@example.com"]).args(args).current_dir(dir).env("GIT_CONFIG_GLOBAL", "/dev/null").output().unwrap();
    assert!(o.status.success(), "{args:?}: {}", String::from_utf8_lossy(&o.stderr));
}

#[test]
fn a_session_with_open_tasks_goes_on_once() {
    let Some(st) = stage::stage("acts") else { return };
    let (work, far) = (PathBuf::from(&st.work), st.root.join("far.git"));
    git(&st.root, &["init", "-q", "--bare", "far.git"]);
    git(&work, &["init", "-q", "-b", "main"]);
    std::fs::write(work.join("a"), "1").unwrap();
    git(&work, &["add", "."]);
    git(&work, &["commit", "-qm", "one"]);
    git(&work, &["remote", "add", "origin", &far.to_string_lossy()]);

    // What the person has chosen: a name, an account, this project.
    let dir = tether_lib::persona::dir();
    std::fs::create_dir_all(&dir).unwrap();
    let bounds = json!({ "accounts": ["/a"], "name": "Ada", "projects_open": [PROJECT] }).to_string();
    let known = json!({ PROJECT: { "name": "garden", "folders": { "local": [st.work.replace('\\', "/")] }, "names": [], "seen": now() } }).to_string();
    for (file, text) in [("bounds.json", &bounds), ("projects.json", &known), ("on", &"on".to_string()), ("accepted.json", &json!({ "bounds.json": bounds, "projects.json": known }).to_string())] {
        std::fs::write(dir.join(file), text).unwrap();
    }

    let ptys = PtyManager::default();
    let _ends = stage::Ends(ptys.clone());
    ptys.asks().listen(&st.root.join("files"), "key-for-a-test".into()).unwrap();
    ptys.ask_through(TETHER.into(), None);
    tether_lib::standing::watch(ptys.clone());
    tether_lib::talk::switch(true).unwrap();
    // In auto mode a rule for helpers does not count, and Claude would ask.
    let args: Vec<String> = ["--permission-mode", "acceptEdits", "--allowedTools=Bash,PowerShell,Agent,Task,TaskCreate,TaskUpdate,ToolSearch", &stage::notes(&st.root)].map(String::from).to_vec();
    let spec = PtySpec { machine: "local".into(), kind: "claude".into(), cwd: st.work.clone(), env_config_dir: None, args: Some(args), by: None, cols: 120, rows: 40 };
    let note = json!({ "title": "Garden", "spec": { "kind": "claude", "machine": "local", "cwd": st.work, "args": spec.args } }).to_string();
    let tab = ptys.open_unseen(spec, note).unwrap();

    let log = || std::fs::read_to_string(&st.log).unwrap_or_default();
    let until = |what: &str, f: &dyn Fn() -> bool| {
        let t = Instant::now();
        while !f() {
            if t.elapsed() > Duration::from_secs(120) {
                panic!("waited for {what}: {:?}, held {:?}\n{}\n{}\n{}", ptys.doing(&tab), ptys.held(&tab), stage::stuck(&ptys, &st.root), stage::claudes_files(), log());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let rests = || until("a rest", &|| ptys.doing(&tab) == Some(Doing::Rests) && ptys.held(&tab).is_none() && ptys.beside(&tab) == Some(false));
    let types = |text: &str, enter: bool| {
        for keys in [text, "\r"].iter().take(1 + usize::from(enter)) {
            ptys.typed(&tab, keys.as_bytes());
            ptys.write(&tab, keys.as_bytes()).unwrap();
            std::thread::sleep(Duration::from_millis(500));
        }
    };
    let all = Personas::new();
    let look = |idle: f64| once(&all, &dir, &ptys, idle, now() + STOOD).unwrap();
    let give = |goes: bool| ptys.guard().give(vec![Right { project: PROJECT.into(), at: 1, folders: vec![work.clone()], own: Some(far.to_string_lossy().into_owned()), goes, ..Right::default() }]);
    let told = || log().lines().filter(|l| l.contains(SAYS)).count();

    rests();
    types("push it in every way", true);
    until("two tasks, one of them done", &|| log().contains("Updated task") || log().matches("toolu_step").count() >= 9);
    rests();
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(look(GONE), None, "no right");
    give(false);
    assert_eq!(look(GONE), None, "a right alone sets nothing going");
    give(true);
    assert_eq!(look(60.0), None, "the person is here");
    assert_eq!(once(&all, &dir, &ptys, GONE, now()).unwrap(), None, "it has only just stopped");
    assert_eq!(told(), 0);
    let first = look(GONE);
    println!("ACTS the first look tells session {first:?}");
    assert_eq!(first, Some(1), "{}\n{}", stage::claudes_files(), log());
    until("the words", &|| told() == 1);
    let heard = log().lines().find(|l| l.contains(SAYS)).unwrap_or_default().to_string();
    assert!(heard.contains("Ada, a program") && heard.contains("no go-ahead"), "{heard}");
    rests();
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(look(GONE), None, "nothing has changed since");

    // Something changed: once more. Then the person stops it.
    std::fs::write(work.join("a"), "22").unwrap();
    types("half a word", false);
    assert_eq!(look(GONE), None, "something stands at its prompt");
    types(&"\x7f".repeat(20), false);
    // That nothing stands there any more Tether knows only once the person sends something.
    types("What is left?", true);
    until("the person's own words", &|| log().contains("What is left?"));
    rests();
    std::thread::sleep(Duration::from_secs(2));
    let second = look(GONE);
    println!("ACTS after a change it tells session {second:?}");
    assert_eq!(second, Some(2));
    until("the words again", &|| told() == 2);
    rests();
    // The person wrote there before, and that turn ends no Stop.
    all.stop_act(&dir, &ptys, 2).unwrap();
    std::fs::write(work.join("a"), "333").unwrap();
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!((look(GONE), told()), (None, 2), "what the person stopped stays stopped");

    // They write there again, so it may go on. This time they stop it while the words are on their way.
    types("Now answer slowly from now on.", true);
    until("the person's next words", &|| log().contains("slowly from now on"));
    rests();
    std::thread::sleep(Duration::from_secs(2));
    let third = std::thread::scope(|s| {
        let goes = s.spawn(|| look(GONE));
        until("it to be written down", &|| all.acts(&Id::Varde, &dir, &ptys, &[]).unwrap().iter().any(|a| a.n == 3));
        let begun = Instant::now();
        all.stop_act(&dir, &ptys, 3).unwrap();
        println!("ACTS stopped on its way, after {} ms", begun.elapsed().as_millis());
        goes.join().unwrap()
    });
    // Its answer would take half a minute.
    let begun = Instant::now();
    until("its end", &|| ptys.doing(&tab) != Some(Doing::Works));
    println!("ACTS the third look told session {third:?}, it was told {} times, and its turn ended {} ms after the Stop", told(), begun.elapsed().as_millis());
    assert!(begun.elapsed() < Duration::from_secs(10));
    std::fs::write(work.join("a"), "4444").unwrap();
    std::thread::sleep(Duration::from_secs(2));
    let had = told();
    assert_eq!((look(GONE), told()), (None, had), "and it stays stopped");
    let shown = all.acts(&Id::Varde, &dir, &ptys, &[]).unwrap();
    println!("ACTS the page shows {:?}", shown.iter().map(|a| (a.n, a.open, a.state)).collect::<Vec<_>>());
    assert!(shown.len() == 3 && shown.iter().all(|a| matches!(a.state, State::Stopped | State::Before) && a.who == "Ada" && a.open == 1));
}
