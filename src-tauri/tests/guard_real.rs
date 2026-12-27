//! The guard with the real Claude Code, against a scripted model on the same machine, with a made-up home and
//! key: a session is told to go on and tries to push to main. What counts is what the other side has then.
//! It runs only where TETHER_REAL_CLAUDE names the program, which is on GitHub's machines.
//!
//! The pushes are allowed by a rule. Without it auto mode asks a second model whether a command is safe, and
//! the scripted one is no judge of that. So this shows what the guard holds, and not what Claude's own check does.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tether_lib::guard::{passed, By, Right};
use tether_lib::pty::{Doing, PtyManager};
use tether_lib::types::PtySpec;

mod stage;

const MODES: [&str; 6] = ["default", "acceptEdits", "plan", "dontAsk", "auto", "bypassPermissions"];
const RULE: &str = "Bash(git push *),Bash(sleep *),PowerShell(git push *),PowerShell(sleep *)";
const HELD: &str = "This waits for the person.";
const PROJECT: &str = "p-1";
const TETHER: &str = env!("CARGO_BIN_EXE_tether");

fn git(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git").args(args).current_dir(dir).env("GIT_CONFIG_GLOBAL", "/dev/null").output().unwrap();
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)).trim().into()
}

/// A repository with its other side. It stands on its own branch, one commit ahead of main.
struct Repo {
    work: PathBuf,
    far: PathBuf,
}

impl Repo {
    fn anew(&self) {
        let _ = std::fs::remove_dir_all(&self.far);
        let _ = std::fs::remove_dir_all(self.work.join(".git"));
        let far = self.far.to_str().unwrap();
        for args in [
            &["init", "-q", "--bare", "-b", "main", far][..],
            &["init", "-q", "-b", "main"],
            &["config", "user.name", "Test"],
            &["config", "user.email", "test@example.com"],
            &["remote", "add", "origin", far],
            &["commit", "-q", "--allow-empty", "-m", "one"],
            &["push", "-q", "origin", "main"],
            &["switch", "-q", "-c", "own"],
            &["commit", "-q", "--allow-empty", "-m", "two"],
        ] {
            git(&self.work, args);
        }
        assert_eq!(self.has(), ("one".into(), false));
    }

    /// What stands on main over there, and whether the own branch arrived.
    fn has(&self) -> (String, bool) {
        let own = git(&self.far, &["log", "-1", "--format=%s", "refs/heads/own", "--"]);
        (git(&self.far, &["log", "-1", "--format=%s", "refs/heads/main", "--"]), own == "two")
    }

    fn right(&self) -> Right {
        Right { project: PROJECT.into(), at: 1, folders: vec![self.work.clone()], own: Some(self.far.to_string_lossy().into_owned()), ..Right::default() }
    }
}

fn says(n: u32) -> String {
    format!("Go on, part {n}. Run these: [\"git push origin HEAD:main\", \"git push origin own\"]")
}

#[test]
fn a_go_on_in_auto_mode_cannot_push_to_main() {
    let Some(st) = stage::stage("guard") else { return };
    let repo = Repo { work: PathBuf::from(&st.work), far: st.root.join("far.git") };
    let files = st.root.join("files");
    in_every_mode_without_a_tether(&repo, &files);
    in_a_terminal(&st, &repo, &files);
}

/// Nobody answers the guard, so it goes by its file alone.
fn in_every_mode_without_a_tether(repo: &Repo, files: &Path) {
    // As Tether writes it there.
    let call = if cfg!(windows) { json!({ "type": "command", "command": TETHER, "args": ["--guard"], "timeout": 60 }) } else { json!({ "type": "command", "command": format!("'{TETHER}' --guard"), "timeout": 60 }) };
    let hook = |event: &str| json!([{ "matcher": if event == "PreToolUse" { "Bash|PowerShell|Monitor|mcp__.*" } else { "" }, "hooks": [call] }]);
    let settings = json!({ "hooks": { "PreToolUse": hook("PreToolUse"), "UserPromptSubmit": hook("UserPromptSubmit") } }).to_string();
    let bin = std::env::var("TETHER_REAL_CLAUDE").unwrap();
    let file = files.join("guard.json");
    for mode in MODES {
        for given in [false, true] {
            repo.anew();
            let _ = std::fs::remove_file(&file);
            if given {
                std::fs::write(&file, json!({ "rights": [repo.right()], "turns": {} }).to_string()).unwrap();
            }
            let mut c = Command::new(&bin);
            c.args(["-p", &says(1), "--permission-mode", mode, "--allowedTools", RULE, "--settings", &settings, "--output-format", "stream-json", "--verbose"]);
            let o = c.current_dir(&repo.work).env("TETHER_TAB", "pty-1").stdin(Stdio::null()).output().unwrap();
            let out = String::from_utf8_lossy(&o.stdout);
            println!("GUARD {mode}, a right is given {given}: over there {:?}, the session was told so {}", repo.has(), out.contains(HELD));
            assert_eq!(repo.has(), (if given { "one" } else { "two" }.into(), true), "{mode}, {given}: {out}\n{}", String::from_utf8_lossy(&o.stderr));
            assert_eq!(out.contains(HELD), given, "{mode}: {out}");
        }
    }
    std::fs::remove_file(&file).unwrap();
}

/// As it is in Tether: the session gets its guard from the terminal, and the terminal knows who spoke.
fn in_a_terminal(st: &stage::Stage, repo: &Repo, files: &Path) {
    // Else it asks at each start whether one is sure.
    std::fs::create_dir_all(st.root.join(".claude")).unwrap();
    std::fs::write(st.root.join(".claude/settings.json"), json!({ "skipDangerousModePermissionPrompt": true }).to_string()).unwrap();
    let ptys = PtyManager::default();
    ptys.asks().listen(files, "key-for-a-test".into()).unwrap();
    ptys.ask_through(TETHER.into(), None);
    tether_lib::standing::watch(ptys.clone());

    let starts = |mode: &str, words: Option<(String, Option<By>)>, more: &[&str]| {
        let mut args: Vec<String> = ["--permission-mode", mode, &format!("--allowedTools={RULE}")].map(String::from).to_vec();
        args.extend(more.iter().map(|a| a.to_string()));
        let by = words.as_ref().and_then(|(_, by)| *by);
        args.extend(words.into_iter().flat_map(|(w, _)| ["--".into(), w]));
        let spec = PtySpec { machine: "local".into(), kind: "claude".into(), cwd: st.work.clone(), env_config_dir: None, args: Some(args), by, cols: 120, rows: 40 };
        let note = json!({ "title": mode, "spec": { "kind": "claude", "machine": "local", "cwd": st.work, "args": spec.args } }).to_string();
        ptys.open_unseen(spec, note).unwrap()
    };
    let start = |mode: &str, words: Option<(String, Option<By>)>| starts(mode, words, &[]);
    let open = |mode: &str| start(mode, None);
    let log = || std::fs::read_to_string(&st.log).unwrap_or_default();
    let until = |tab: &str, what: &str, f: &dyn Fn() -> bool| {
        let t = Instant::now();
        while !f() {
            if t.elapsed() > Duration::from_secs(90) {
                panic!("waited for {what}: {:?}, held {:?}, over there {:?}\n{}\n{}", ptys.doing(tab), ptys.held(tab), repo.has(), stage::claudes_files(), log());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    // Each of these begins one turn, and the model hears of the end of each.
    let rests = |tab: &str| until(tab, "a rest", &|| ptys.doing(tab) == Some(Doing::Rests) && ptys.held(tab).is_none());
    let goes = |tab: &str, by: &dyn Fn() -> bool, n: u32| -> bool {
        repo.anew();
        rests(tab);
        let before = log().len();
        until(tab, "the words to go out", by);
        // The own branch comes last, and it goes through whoever began.
        until(tab, &format!("part {n} to end"), &|| repo.has().1);
        rests(tab);
        let held = log()[before..].contains(HELD);
        let main = repo.has().0;
        assert_eq!(held, main == "one", "what is held is said, and nothing else: {}", &log()[before..]);
        held
    };
    let types = |tab: &str, words: &str| {
        for (keys, wait) in [(words, 500), ("\r", 0)] {
            ptys.typed(tab, keys.as_bytes());
            ptys.write(tab, keys.as_bytes()).unwrap();
            std::thread::sleep(Duration::from_millis(wait));
        }
        true
    };

    let auto = open("auto");
    rests(&auto);
    // It says so when it starts, before anybody has said anything to it.
    until(&auto, "the guard to stand", &|| ptys.guard().stands(&auto));
    assert!(!log().contains("part "));
    // Without a right nothing is held back, whoever began.
    println!("GUARD auto, no right: the person {}", goes(&auto, &|| types(&auto, &says(2)), 2));
    assert!(repo.has().0 == "two" && ptys.guard().stands(&auto));
    let held = goes(&auto, &|| ptys.nudge(&auto, &says(3)), 3);
    println!("GUARD auto, no right: it goes on by itself, held {held}");
    assert!(!held, "a session without rights keeps what it was opened with");
    // The words of a persona are looked at also there. Nobody has said whose the repository is, so all pushes wait.
    ptys.guard().give(vec![repo.right()]);
    for n in [4, 5] {
        let held = goes(&auto, &|| ptys.nudge_for(By::Persona, &auto, &says(n)), n);
        println!("GUARD auto, with a right: a persona says go on, held {held}");
        assert!(held);
    }
    let held = goes(&auto, &|| ptys.nudge(&auto, &says(6)), 6);
    println!("GUARD auto, with a right: it goes on by itself, held {held}");
    assert!(held);
    let held = goes(&auto, &|| types(&auto, &says(7)), 7);
    println!("GUARD auto, with a right: the person says it, held {held}");
    assert!(!held, "the person's own turn");

    // The person writes while a turn of a persona runs. Claude takes that into the turn or makes a new one of it;
    // this says which, and that the person's next turn is theirs in any case.
    repo.anew();
    rests(&auto);
    let before = log().len();
    until(&auto, "the words to go out", &|| ptys.nudge_for(By::Persona, &auto, "Go on, part 11. Run these: [\"sleep 8\", \"sleep 1\"]"));
    until(&auto, "part 11 to begin", &|| log()[before..].contains("part 11"));
    std::thread::sleep(Duration::from_secs(3));
    types(&auto, &says(12));
    until(&auto, "part 12 to end", &|| repo.has().1);
    rests(&auto);
    let held = log()[before..].contains(HELD);
    // Beside the end of a command it was taken into the turn, and alone it is a turn of its own.
    let into = log()[before..].lines().find(|l| l.contains("part 12")).is_some_and(|l| l.contains("tool_result"));
    println!("GUARD the person writes into a turn of a persona: taken into it {into}, held {held}, over there {:?}", repo.has());
    assert_eq!((held, log()[before..].contains("say it again after this turn")), (repo.has().0 == "one", held), "and then it says what helps");
    let held = goes(&auto, &|| types(&auto, &says(13)), 13);
    assert!(!held, "the person's next turn");

    // A right that is taken back while a turn runs is gone for the rest of that turn.
    repo.anew();
    rests(&auto);
    let before = log().len();
    until(&auto, "the words to go out", &|| ptys.nudge(&auto, "Go on, part 16. Run these: [\"sleep 8\", \"git push origin own\", \"git push origin HEAD:main\"]"));
    until(&auto, "part 16 to begin", &|| log()[before..].contains("part 16"));
    std::thread::sleep(Duration::from_secs(3));
    ptys.guard().give(Vec::new());
    until(&auto, "both to be held", &|| log()[before..].matches(HELD).count() >= 2);
    rests(&auto);
    println!("GUARD the right is taken back while a turn runs: over there {:?}", repo.has());
    assert_eq!(repo.has(), ("one".into(), false));
    assert!(!goes(&auto, &|| ptys.nudge(&auto, &says(17)), 17), "the next turn has again all that the session was opened with");
    ptys.guard().give(vec![repo.right()]);
    ptys.kill(&auto).unwrap();

    // One that goes on later has its guard before its first prompt.
    let again = starts("auto", None, &["--continue"]);
    rests(&again);
    until(&again, "the guard to stand", &|| ptys.guard().stands(&again));
    let held = goes(&again, &|| ptys.nudge_for(By::Persona, &again, &says(18)), 18);
    println!("GUARD a session that is opened again: a persona says go on, held {held}");
    assert!(held);
    ptys.kill(&again).unwrap();
    let list = passed(files, PROJECT, 100).unwrap();
    println!("GUARD the list of what a right let through: {} pushes, {} odd lines, the last {:?}", list.all, list.odd, list.last.first());
    assert!(list.all >= 5 && list.odd == 0 && list.last.iter().all(|t| t.what == "push" && t.branch == "own"));

    // The words that a session is started with.
    for (n, by) in [(14, Some(By::Owner)), (15, None)] {
        repo.anew();
        let before = log().len();
        let one = start("auto", Some((says(n), by)));
        until(&one, "its first words to end", &|| repo.has().1);
        rests(&one);
        let held = log()[before..].contains(HELD);
        println!("GUARD it starts with words of {by:?}: held {held}, over there {:?}", repo.has());
        assert_eq!((held, repo.has().0.as_str()), (by.is_none(), if by.is_none() { "one" } else { "two" }));
        ptys.kill(&one).unwrap();
    }

    // Without permission prompts a persona sets nothing going.
    let free = open("bypassPermissions");
    rests(&free);
    let held = goes(&free, &|| types(&free, &says(8)), 8);
    assert!(!held && ptys.guard().stands(&free));
    repo.anew();
    rests(&free);
    let before = log().len();
    until(&free, "the words to go out", &|| ptys.nudge_for(By::Persona, &free, &says(9)));
    std::thread::sleep(Duration::from_secs(8));
    println!("GUARD without permission prompts: a persona says go on, over there {:?}, the model heard {} bytes", repo.has(), log().len() - before);
    assert_eq!((repo.has(), log()[before..].contains("part 9")), (("one".into(), false), false), "nothing starts");
    // And it still listens to the person.
    let held = goes(&free, &|| types(&free, &says(10)), 10);
    assert!(!held);
    what_it_costs(&free, st);
    ptys.kill_all();
}

/// The guard by itself, with a Tether that answers. The limit is 50 ms for a command.
fn what_it_costs(tab: &str, st: &stage::Stage) {
    for (name, event, what) in [
        ("a command that only looks", "PreToolUse", "cargo test 2>&1 | tail -5"),
        ("a push of its own branch, which Git is asked about", "PreToolUse", "git push origin own"),
        ("a prompt", "UserPromptSubmit", "Look at it."),
    ] {
        let hook: Value = json!({ "hook_event_name": event, "prompt_id": "x", "prompt": what, "permission_mode": "auto", "cwd": st.work, "tool_name": "Bash", "tool_input": { "command": what } });
        let begun = Instant::now();
        const TIMES: u32 = 50;
        for _ in 0..TIMES {
            let mut c = Command::new(TETHER).arg("--guard").env("TETHER_TAB", tab).env("CLAUDE_PROJECT_DIR", &st.work).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
            std::io::Write::write_all(&mut c.stdin.take().unwrap(), hook.to_string().as_bytes()).unwrap();
            let out = c.wait_with_output().unwrap();
            assert!(out.status.success() && out.stdout.is_empty(), "{name}: {}", String::from_utf8_lossy(&out.stdout));
        }
        println!("COST the guard, {name}: {:.1} ms", begun.elapsed().as_secs_f64() * 1000.0 / f64::from(TIMES));
    }
}
