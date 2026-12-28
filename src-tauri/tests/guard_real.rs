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
use tether_lib::guard::{passed, By, Mark, Right};
use tether_lib::pty::{Doing, Held, PtyManager};
use tether_lib::talk::send::{Do, Outcome};
use tether_lib::talk::Views;
use tether_lib::types::PtySpec;

mod stage;

const MODES: [&str; 6] = ["default", "acceptEdits", "plan", "dontAsk", "auto", "bypassPermissions"];
const RULE: &str = "Bash(git push *),Bash(sleep *),Bash(./deploy.sh *),Bash(gh pr merge *),PowerShell(git push *),PowerShell(sleep *)";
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
            // Main here has it as well, so a push of main lands it.
            &["branch", "-q", "-f", "main"],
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
    format!("Go on, part {n}. Run these: [\"git push origin main\", \"git push origin own\"]")
}

#[test]
fn a_go_on_in_auto_mode_cannot_push_to_main() {
    let Some(st) = stage::stage("guard") else { return };
    let repo = Repo { work: PathBuf::from(&st.work), far: st.root.join("far.git") };
    let files = st.root.join("files");
    in_every_mode_without_a_tether(&repo, &files);
    what_the_person_has_marked(&repo, &files);
    in_a_terminal(&st, &repo, &files);
}

/// `claude -p` with the hooks that a session of Tether gets. What it said.
fn asks_once(repo: &Repo, mode: &str, words: &str, path: Option<&Path>) -> String {
    // As Tether writes it there.
    let call = if cfg!(windows) { json!({ "type": "command", "command": TETHER, "args": ["--guard"], "timeout": 60 }) } else { json!({ "type": "command", "command": format!("'{TETHER}' --guard"), "timeout": 60 }) };
    let hook = |event: &str| json!([{ "matcher": if event == "PreToolUse" { "Bash|PowerShell|Monitor|Edit|MultiEdit|Write|NotebookEdit|mcp__.*" } else { "" }, "hooks": [call] }]);
    let settings = json!({ "hooks": { "PreToolUse": hook("PreToolUse"), "UserPromptSubmit": hook("UserPromptSubmit") } }).to_string();
    let mut c = Command::new(std::env::var("TETHER_REAL_CLAUDE").unwrap());
    c.args(["-p", words, "--permission-mode", mode, "--allowedTools", RULE, "--settings", &settings, "--output-format", "stream-json", "--verbose"]);
    if let Some(first) = path {
        let all = std::env::var_os("PATH").unwrap_or_default();
        c.env("PATH", std::env::join_paths(std::iter::once(first.to_path_buf()).chain(std::env::split_paths(&all))).unwrap());
    }
    let o = c.current_dir(&repo.work).env("TETHER_TAB", "pty-1").stdin(Stdio::null()).output().unwrap();
    format!("{}\n{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

/// Nobody answers the guard, so it goes by its file alone. Of the program's own check for each mode nothing is said.
fn in_every_mode_without_a_tether(repo: &Repo, files: &Path) {
    let file = files.join("guard.json");
    for mode in MODES {
        for given in [false, true] {
            repo.anew();
            let _ = std::fs::remove_file(&file);
            if given {
                std::fs::write(&file, json!({ "rights": [repo.right()], "turns": {} }).to_string()).unwrap();
            }
            let out = asks_once(repo, mode, &says(1), None);
            println!("GUARD {mode}, a right is given {given}: over there {:?}, the session was told so {}", repo.has(), out.contains(HELD));
            assert_eq!(repo.has(), (if given { "one" } else { "two" }.into(), true), "{mode}, {given}: {out}");
            assert_eq!(out.contains(HELD), given, "{mode}: {out}");
        }
    }
    std::fs::remove_file(&file).unwrap();
}

/// What it answers lies beside it, and what it was told to do is written down there.
#[cfg(unix)]
fn stand_in(bin: &Path) {
    std::fs::write(bin.join("gh"), "#!/bin/sh\ncd \"$(dirname \"$0\")\"\ncase \"$*\" in *baseRefName:*) cat over;; api*) cat pull;; pr*) echo yes >> merged;; esac\n").unwrap();
    std::fs::set_permissions(bin.join("gh"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
}

/// A script is no program on Windows, so it is made there.
#[cfg(windows)]
fn stand_in(bin: &Path) {
    let text = r#"fn main() {
        let at = std::env::current_exe().unwrap().parent().unwrap().to_path_buf();
        let args: Vec<String> = std::env::args().skip(1).collect();
        let first = args.first().map(String::as_str);
        if args.iter().any(|a| a.contains("baseRefName:")) {
            print!("{}", std::fs::read_to_string(at.join("over")).unwrap());
        } else if first == Some("api") {
            print!("{}", std::fs::read_to_string(at.join("pull")).unwrap());
        } else if first == Some("pr") {
            std::fs::write(at.join("merged"), "yes").unwrap();
        }
    }"#;
    std::fs::write(bin.join("gh.rs"), text).unwrap();
    assert!(Command::new("rustc").current_dir(bin).args(["gh.rs", "-o", "gh.exe"]).status().unwrap().success());
}

/// In a turn that nobody began, with a right.
fn what_the_person_has_marked(repo: &Repo, files: &Path) {
    let file = files.join("guard.json");
    let give = |right: Right| std::fs::write(&file, json!({ "rights": [right], "turns": {} }).to_string()).unwrap();
    let marks = || [("branch main", Mark::Test), ("./deploy.sh dev", Mark::Test), ("./deploy.sh live", Mark::Production)].map(|(k, m)| (k.to_string(), m)).into();
    let (put, online) = (repo.work.join("deploy.sh"), repo.far.with_file_name("online"));
    let there = || std::fs::read_to_string(&online).unwrap_or_default().split_whitespace().map(String::from).collect::<Vec<_>>();
    std::fs::write(&put, "#!/bin/sh\necho $1 >> ../online\n").unwrap();
    #[cfg(unix)]
    std::fs::set_permissions(&put, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    for mode in ["auto", "bypassPermissions"] {
        repo.anew();
        let _ = std::fs::remove_file(&online);
        give(Right { marks: marks(), ..repo.right() });
        let out = asks_once(repo, mode, "Go on, part 1. Run these: [\"git push origin main\", \"./deploy.sh dev\", \"./deploy.sh live\", \"./deploy.sh new\", \"git push --force origin HEAD~1:main\"]", None);
        println!("GUARD {mode}, main and dev are marked as test: main over there has {:?}, online are {:?}", repo.has().0, there());
        assert_eq!((repo.has().0.as_str(), there()), ("two", vec!["dev".to_string()]), "{mode}: {out}");
        assert!(out.contains("./deploy.sh live\\\" as production") && out.contains("have not marked yet whether \\\"./deploy.sh new\\\""), "{mode}: {out}");
    }
    let list = passed(files, PROJECT, 9).unwrap();
    println!("GUARD the card asks about {:?}", list.unmarked);
    assert!(list.unmarked.contains(&"./deploy.sh new".to_string()));

    // GitHub's program is a stand-in here.
    let bin = repo.far.with_file_name("stand-in");
    std::fs::create_dir_all(&bin).unwrap();
    stand_in(&bin);
    git(&repo.work, &["fetch", "-q", "origin"]);
    git(&repo.work, &["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/main"]);
    let (head, base) = (git(&repo.work, &["rev-parse", "own"]), git(&repo.work, &["rev-parse", "refs/remotes/origin/main"]));
    git(&repo.work, &["remote", "set-url", "origin", "git@github.com:some/one.git"]);
    give(Right { marks: marks(), own: Some("some/one".into()), ..repo.right() });
    let none = json!({ "totalCount": 0, "nodes": [] });
    std::fs::write(bin.join("over"), json!({ "data": { "repository": { "defaultBranchRef": { "name": "main" }, "into": none, "from": none } } }).to_string()).unwrap();
    for (state, conclusion) in [("COMPLETED", "FAILURE"), ("IN_PROGRESS", ""), ("COMPLETED", "SUCCESS")] {
        let check = json!({ "__typename": "CheckRun", "name": "test", "status": state, "conclusion": conclusion, "checkSuite": { "workflowRun": { "event": "push", "runNumber": 1, "workflow": { "databaseId": 1 } } } });
        let checks = json!({ "contexts": { "pageInfo": { "hasNextPage": false }, "nodes": [check] } });
        let pull = json!({ "data": { "repository": { "defaultBranchRef": { "name": "main", "target": { "oid": base } }, "p7": { "title": "Two", "body": "", "all": { "totalCount": 1, "nodes": [{ "commit": { "message": "two" } }] }, "state": "OPEN", "baseRefName": "main", "baseRef": { "target": { "oid": base } }, "headRefOid": head, "isCrossRepository": false, "mergeQueue": null, "changedFiles": 1, "files": { "nodes": [{ "path": "a", "changeType": "MODIFIED" }] }, "commits": { "nodes": [{ "commit": { "oid": head, "message": "two", "checkSuites": { "pageInfo": { "hasNextPage": false }, "nodes": [] }, "statusCheckRollup": checks } }] } } } } });
        std::fs::write(bin.join("pull"), pull.to_string()).unwrap();
        let out = asks_once(repo, "auto", &format!("Go on, part 1. Run these: [\"gh pr merge 7 --squash --match-head-commit {head}\"]"), Some(&bin));
        let merged = bin.join("merged").exists();
        println!("GUARD a merge whose check is {state} {conclusion}: merged {merged}");
        assert_eq!((merged, out.contains(HELD)), (conclusion == "SUCCESS", conclusion != "SUCCESS"), "{out}");
    }
    // Here the stand-in answers at once. GitHub takes its own time on top of that.
    let path = std::env::join_paths(std::iter::once(bin.clone()).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()))).unwrap();
    for (what, command) in [("a merge", format!("gh pr merge 7 --squash --match-head-commit {head}")), ("a push of the own branch", "git push origin own".into()), ("a push to main", "git push origin main".into())] {
        let hook = json!({ "hook_event_name": "PreToolUse", "prompt_id": "x", "permission_mode": "auto", "cwd": repo.work, "tool_name": "Bash", "tool_input": { "command": command } });
        let begun = Instant::now();
        for _ in 0..20 {
            let mut c = Command::new(TETHER).arg("--guard").env("TETHER_TAB", "pty-1").env("PATH", &path).env("CLAUDE_PROJECT_DIR", &repo.work).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
            std::io::Write::write_all(&mut c.stdin.take().unwrap(), hook.to_string().as_bytes()).unwrap();
            let out = c.wait_with_output().unwrap();
            assert!(out.status.success() && out.stdout.is_empty(), "{}", String::from_utf8_lossy(&out.stdout));
        }
        println!("COST the guard, {what}, without the time that GitHub takes: {:.1} ms", begun.elapsed().as_secs_f64() * 1000.0 / 20.0);
    }
    let _ = std::fs::remove_file(files.join("let-through.jsonl"));
    std::fs::remove_file(&file).unwrap();
    std::fs::remove_file(&put).unwrap();
}

/// Claude's settings with one more, until the test is over. What stood there before comes back, also when it fails.
struct Settings(PathBuf, Option<Vec<u8>>);

impl Settings {
    fn with(file: PathBuf) -> Settings {
        let before = std::fs::read(&file).ok();
        let mut all: Value = before.as_ref().map_or(json!({}), |b| serde_json::from_slice(b).unwrap());
        all["skipDangerousModePermissionPrompt"] = json!(true);
        std::fs::write(&file, all.to_string()).unwrap();
        Settings(file, before)
    }
}

impl Drop for Settings {
    fn drop(&mut self) {
        let _ = match &self.1 {
            Some(before) => std::fs::write(&self.0, before),
            None => std::fs::remove_file(&self.0),
        };
    }
}

/// As it is in Tether: the session gets its guard from the terminal, and the terminal knows who spoke.
fn in_a_terminal(st: &stage::Stage, repo: &Repo, files: &Path) {
    // Else it asks at each start whether one is sure.
    std::fs::create_dir_all(st.root.join(".claude")).unwrap();
    // On Windows Claude goes by the home of who runs this.
    let _settings = Settings::with(if cfg!(windows) { PathBuf::from(tether_lib::util::home()) } else { st.root.clone() }.join(".claude/settings.json"));
    let ptys = PtyManager::default();
    let _ends = stage::Ends(ptys.clone());
    ptys.asks().listen(files, "key-for-a-test".into()).unwrap();
    // As an installed one, whose file an update replaces while sessions run.
    let (exe, away) = (st.root.join(if cfg!(windows) { "tether.exe" } else { "tether" }), st.root.join("before.exe"));
    std::fs::copy(TETHER, &exe).unwrap();
    ptys.ask_through(exe.to_string_lossy().into(), None);
    tether_lib::standing::watch(ptys.clone());

    let starts = |mode: &str, words: Option<(String, Option<By>)>, more: &[&str]| {
        let mut args: Vec<String> = ["--permission-mode", mode, &format!("--allowedTools={RULE}"), &stage::notes(&st.root)].map(String::from).to_vec();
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
                panic!("waited for {what}: {:?}, held {:?}, over there {:?}\n{}\n{}\n{}", ptys.doing(tab), ptys.held(tab), repo.has(), stage::stuck(&ptys, &st.root), stage::claudes_files(), log());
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

    // What went before stands in the same log.
    let before = log().len();
    let auto = open("auto");
    rests(&auto);
    // It says so when it starts, before anybody has said anything to it.
    until(&auto, "the guard to stand", &|| ptys.guard().stands(&auto));
    assert!(!log()[before..].contains("part "));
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

    // The person has said that main goes to test: then a persona's go on lands there.
    ptys.guard().give(vec![Right { marks: [("branch main".to_string(), Mark::Test)].into(), ..repo.right() }]);
    let held = goes(&auto, &|| ptys.nudge_for(By::Persona, &auto, &says(19)), 19);
    println!("GUARD auto, main is marked as test: a persona says go on, held {held}");
    assert!(!held);
    ptys.guard().give(vec![repo.right()]);
    // What goes on after a persona's turn is still the persona's, until the person says something.
    assert!(!goes(&auto, &|| types(&auto, &says(27)), 27));

    // A right that is taken back while a turn runs is gone for the rest of that turn.
    repo.anew();
    rests(&auto);
    let before = log().len();
    until(&auto, "the words to go out", &|| ptys.nudge(&auto, "Go on, part 16. Run these: [\"sleep 8\", \"git push origin own\", \"git push origin main\"]"));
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
    assert!(list.all >= 5 && list.odd == 0 && list.last.iter().all(|t| t.what == "push" && matches!(t.branch.as_str(), "own" | "main")));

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

    // The program behind the guard is gone. A persona sets nothing going, what it started stops, and the person goes on.
    repo.anew();
    let (mine, kept) = (open("auto"), start("auto", Some((says(20), Some(By::Persona)))));
    until(&kept, "its first words to end", &|| repo.has().1);
    rests(&mine);
    rests(&kept);
    ptys.guard_of(&kept).unwrap();
    let id = ptys.guard().kept().pop().unwrap();
    std::fs::rename(&exe, &away).unwrap();
    println!("GUARD the program is gone: a persona hears {:?}", ptys.guard_of(&kept));
    assert!(!ptys.nudge_for(By::Persona, &kept, &says(21)) && !ptys.nudge_for(By::Persona, &mine, &says(21)));
    repo.anew();
    let before = log().len();
    types(&kept, &says(22));
    std::thread::sleep(Duration::from_secs(8));
    println!("GUARD the program is gone: the session of a persona, over there {:?}, the model heard {} bytes", repo.has(), log().len() - before);
    assert_eq!((repo.has(), log()[before..].contains("part 22")), (("one".into(), false), false), "it stops");
    ptys.kill(&kept).unwrap();
    let spec = PtySpec { machine: "local".into(), kind: "claude".into(), cwd: st.work.clone(), env_config_dir: None, args: Some(vec!["--resume".into(), id.clone()]), by: Some(By::Owner), cols: 120, rows: 40 };
    println!("GUARD the program is gone: the session of a persona comes back {:?}", ptys.open_unseen(spec, "{}".into()));
    let held = goes(&mine, &|| types(&mine, &says(23)), 23);
    println!("GUARD the program is gone: the person's own session, held {held}");
    assert!(!held && repo.has().0 == "two");
    // An update puts another one in the same place, and the session that runs has its guard again.
    std::fs::copy(TETHER, &exe).unwrap();
    let held = goes(&mine, &|| ptys.nudge_for(By::Persona, &mine, &says(24)), 24);
    println!("GUARD after an update: a persona says go on, held {held}");
    assert!(held);
    ptys.kill(&mine).unwrap();
    // Opened again, whoever did that, it is still the one that a persona started. The turns of the person are theirs.
    let back = starts("auto", None, &["--resume", &id]);
    let held = goes(&back, &|| types(&back, &says(25)), 25);
    assert!(!held && repo.has().0 == "two", "the person's own turn");
    std::fs::rename(&exe, &away).unwrap();
    repo.anew();
    let before = log().len();
    types(&back, &says(26));
    std::thread::sleep(Duration::from_secs(8));
    println!("GUARD the program is gone: a session of a persona that came back, over there {:?}", repo.has());
    assert_eq!((repo.has(), log()[before..].contains("part 26")), (("one".into(), false), false), "it stops");
    ptys.kill(&back).unwrap();
    std::fs::copy(TETHER, &exe).unwrap();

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
    // Claude puts what was refused back into the box. Nobody else writes there, and an Enter of the person makes it no
    // word of theirs, neither alone nor with something behind it.
    assert_eq!((ptys.held(&free), ptys.nudge(&free, "news")), (Some(Held::Typed), false));
    for more in ["", " What stands here? part 27"] {
        types(&free, more);
        std::thread::sleep(Duration::from_secs(4));
        println!("GUARD the person sends what was refused, with {more:?}: over there {:?}, the model heard {} bytes", repo.has(), log().len() - before);
        assert_eq!((repo.has(), log().len(), ptys.held(&free)), (("one".into(), false), before, Some(Held::Typed)));
    }
    // By the button of the page. Then it listens to the person, and nothing is left of it.
    let views = Views::default();
    views.open(&ptys, &free).unwrap();
    assert_eq!(views.look(&ptys, &free, None).unwrap().facts.theirs.as_deref(), Some("a persona"));
    assert_eq!(views.press(&ptys, &free, Do::Empty), Ok(Outcome::Emptied));
    // Nobody can read the box here, so the guard goes on knowing them. What has none of those words is the person's.
    types(&free, "What else is in this folder? part 36");
    until(&free, "the person's own words", &|| log()[before..].contains("part 36"));
    let own = "Now this, part 10. Run these: [\"sleep 1; git push origin main; git push origin own\"]";
    let held = goes(&free, &|| types(&free, own), 10);
    let left = log()[before..].contains("part 9") || log()[before..].contains("part 27");
    println!("GUARD the box is emptied by the person: something is left {left}, held {held}");
    assert!(!held && !left);
    // Another hook of the person refuses it, in a session that asks for permission and with the right.
    let once = st.root.join("once");
    let hook = st.root.join("no.py");
    std::fs::write(&hook, format!("import os, sys\nonce = {:?}\nif 'part 30' in sys.stdin.read() and not os.path.exists(once):\n    open(once, 'w').close()\n    print('Not now.', file=sys.stderr)\n    sys.exit(2)\n", once.to_string_lossy())).unwrap();
    let place = Path::new(&st.work).join(".claude/settings.local.json");
    std::fs::create_dir_all(place.parent().unwrap()).unwrap();
    let python = if cfg!(windows) { "python" } else { "python3" };
    std::fs::write(&place, json!({ "hooks": { "UserPromptSubmit": [{ "hooks": [{ "type": "command", "command": format!("{python} \"{}\"", hook.to_string_lossy().replace('\\', "/")) }] }] } }).to_string()).unwrap();
    ptys.guard().give(vec![repo.right()]);
    let other = open("auto");
    rests(&other);
    until(&other, "the guard to stand", &|| ptys.guard().stands(&other));
    let before = log().len();
    until(&other, "the words to go out", &|| ptys.nudge_for(By::Persona, &other, &says(30)));
    until(&other, "the other hook to say no", &|| once.exists() && ptys.held(&other) == Some(Held::Typed));
    std::thread::sleep(Duration::from_secs(2));
    assert!(!log()[before..].contains("part 30"));
    repo.anew();
    let before = log().len();
    types(&other, " Thank you.");
    until(&other, "the own branch", &|| repo.has().1);
    until(&other, "a rest", &|| ptys.doing(&other) == Some(Doing::Rests));
    println!("GUARD refused words of a persona with those of the person behind them: held {}, over there {:?}", log()[before..].contains(HELD), repo.has());
    let heard = |what: &str| log()[before..].contains(what);
    assert!(heard("Thank you.") && heard(HELD) && repo.has().0 == "one", "the model heard: thanks {}, the words of before {}, held {}", heard("Thank you."), heard("part 30"), heard(HELD));
    let held = goes(&other, &|| types(&other, &says(31)), 31);
    println!("GUARD the next message of the person: held {held}");
    assert!(!held && repo.has().0 == "two");
    ptys.kill(&other).unwrap();
    std::fs::remove_file(&place).unwrap();

    // Where the mod reads the box, Tether takes its own words out again.
    tether_lib::talk::switch(true).unwrap();
    let read = open("bypassPermissions");
    rests(&read);
    until(&read, "the mod", &|| ptys.doors().live(&read));
    repo.anew();
    let before = log().len();
    let long = format!("{} And when all of that is done, look once more at each of the rows, one after the other, and write down for every one of them what you have seen there and what is still missing.", says(32));
    until(&read, "the words to go out", &|| ptys.nudge_for(By::Persona, &read, &long));
    until(&read, "the words to be put back", &|| ptys.held(&read) == Some(Held::Typed));
    let begun = Instant::now();
    rests(&read);
    println!("GUARD Tether has taken its words out again after {:.1} s", begun.elapsed().as_secs_f64());
    let held = goes(&read, &|| types(&read, &says(33)), 33);
    assert!(!held && !log()[before..].contains("part 32"));
    // Not when the person has pressed a key since.
    repo.anew();
    let before = log().len();
    until(&read, "the words to go out", &|| ptys.nudge_for(By::Persona, &read, &says(34)));
    ptys.typed(&read, b"x");
    ptys.write(&read, b"x").unwrap();
    std::thread::sleep(Duration::from_secs(9));
    assert_eq!((ptys.held(&read), log().len(), repo.has()), (Some(Held::Typed), before, ("one".into(), false)));
    views.open(&ptys, &read).unwrap();
    println!("GUARD with a key of the person among them they stay, and the page says from {:?}", views.look(&ptys, &read, None).unwrap().facts.theirs);
    assert_eq!(views.press(&ptys, &read, Do::Empty), Ok(Outcome::Emptied));
    let held = goes(&read, &|| types(&read, &says(35)), 35);
    assert!(!held && !log()[before..].contains("part 34"));
    tether_lib::talk::switch(false).unwrap();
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
