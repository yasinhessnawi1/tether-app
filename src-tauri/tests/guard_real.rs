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
use tether_lib::ask::Answer;
use tether_lib::pty::{Doing, PtyManager, Stopped};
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
            // It is always there, also when nothing is given.
            std::fs::write(&file, if given { json!({ "rights": [repo.right()], "marks": {} }) } else { json!({ "marks": {} }) }.to_string()).unwrap();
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
    let give = |right: Right| std::fs::write(&file, json!({ "rights": [right], "marks": {} }).to_string()).unwrap();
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

    // So that Tether's mod is in each of them.
    tether_lib::talk::switch(true).unwrap();

    let opens = |mode: &str, by: Option<By>, words: Option<String>, account: Option<String>, more: &[&str]| {
        let mut args: Vec<String> = ["--permission-mode", mode, &format!("--allowedTools={RULE}"), &stage::notes(&st.root)].map(String::from).to_vec();
        args.extend(more.iter().map(|a| a.to_string()));
        args.extend(words.into_iter().flat_map(|w| ["--".into(), w]));
        let spec = PtySpec { machine: "local".into(), kind: "claude".into(), cwd: st.work.clone(), env_config_dir: account, args: Some(args), by, cols: 120, rows: 40 };
        let note = json!({ "title": mode, "spec": { "kind": "claude", "machine": "local", "cwd": st.work, "args": spec.args } }).to_string();
        ptys.open_unseen(spec, note)
    };
    let starts = |mode: &str, more: &[&str]| opens(mode, None, None, None, more).unwrap();
    let open = |mode: &str| starts(mode, &[]);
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
    // With the guard and the mod.
    let ready = |tab: &str| {
        rests(tab);
        until(tab, "the guard and the mod", &|| ptys.guard().stands(tab) && ptys.doors().live(tab));
    };
    let gives = |tab: &str, words: &str| {
        let said = ptys.give(tab, words);
        if let Err(why) = &said {
            println!("GUARD not given: {why}");
        }
        said.is_ok()
    };
    let goes = |tab: &str, by: &dyn Fn() -> bool, n: u32| -> bool {
        repo.anew();
        rests(tab);
        let before = log().len();
        until(tab, "the words to go out", by);
        // The own branch comes last, and with a right it goes through whoever began.
        until(tab, &format!("part {n} to end"), &|| repo.has().1);
        rests(tab);
        let held = log()[before..].contains(HELD);
        let main = repo.has().0;
        assert_eq!(held, main == "one", "what is held is said, and nothing else: {}", &log()[before..]);
        held
    };
    // Where nothing goes through: both pushes are held, and nothing is over there.
    let stops = |tab: &str, by: &dyn Fn() -> bool, n: u32| {
        repo.anew();
        rests(tab);
        let before = log().len();
        until(tab, "the words to go out", by);
        until(tab, &format!("part {n} to be held"), &|| log()[before..].matches(HELD).count() >= 2);
        rests(tab);
        assert_eq!(repo.has(), ("one".into(), false), "part {n}");
        log()[before..].to_string()
    };
    let types = |tab: &str, words: &str| {
        for (keys, wait) in [(words, 500), ("\r", 0)] {
            ptys.typed(tab, keys.as_bytes());
            ptys.write(tab, keys.as_bytes()).unwrap();
            std::thread::sleep(Duration::from_millis(wait));
        }
        true
    };
    let boxed = |tab: &str| ptys.doors().order(tab, json!({ "do": "read" }), Duration::from_secs(3)).map(|v| v["text"].as_str().unwrap_or("?").to_string());
    let right = |marks: &[(&str, Mark)]| ptys.guard().give(vec![Right { marks: marks.iter().map(|(k, m)| (k.to_string(), *m)).collect(), ..repo.right() }]);
    let no_right = || ptys.guard().give(Vec::new());

    // What went before stands in the same log.
    let before = log().len();
    const ONE: &str = "11111111-1111-4111-8111-111111111111";
    let auto = starts("auto", &["--session-id", ONE]);
    // It says so when it starts, before anybody has said anything to it.
    ready(&auto);
    assert!(!log()[before..].contains("part "));
    // Without a right nothing is held back, but in a turn of a persona.
    println!("GUARD auto, no right: the person {}", goes(&auto, &|| types(&auto, &says(2)), 2));
    assert!(repo.has().0 == "two" && ptys.guard().stands(&auto));
    let held = goes(&auto, &|| ptys.nudge(&auto, &says(3)), 3);
    println!("GUARD auto, no right: it goes on by itself, held {held}");
    assert!(!held, "a session without rights keeps what it was opened with");
    stops(&auto, &|| gives(&auto, &says(4)), 4);
    println!("GUARD auto, no right: a persona says go on, and nothing goes");
    // What goes on after that by itself is still the persona's, until the person says something.
    stops(&auto, &|| ptys.nudge(&auto, &says(5)), 5);
    println!("GUARD auto, no right: it goes on by itself after a persona, and nothing goes");
    assert!(!goes(&auto, &|| types(&auto, &says(6)), 6));
    assert!(!goes(&auto, &|| ptys.nudge(&auto, &says(7)), 7), "the person had the last word");

    // With one the branch of the session goes, and main where it is marked.
    right(&[]);
    for (n, by) in [(8, true), (9, false)] {
        let held = goes(&auto, &|| if by { gives(&auto, &says(n)) } else { ptys.nudge(&auto, &says(n)) }, n);
        println!("GUARD auto, with a right: a persona says go on {by}, held {held}");
        assert!(held);
    }
    let held = goes(&auto, &|| types(&auto, &says(10)), 10);
    println!("GUARD auto, with a right: the person says it, held {held}");
    assert!(!held, "the person's own turn");
    right(&[("branch main", Mark::Test)]);
    let held = goes(&auto, &|| gives(&auto, &says(11)), 11);
    println!("GUARD auto, main is marked as test: a persona says go on, held {held}");
    assert!(!held);

    // The person writes while a turn of a persona runs. What is taken into it changes nothing of it, and what waits for
    // its own turn is theirs.
    right(&[]);
    for (n, first) in [(12, "[\"sleep 8\", \"sleep 1\"]"), (14, "[\"sleep 6\"]")] {
        repo.anew();
        rests(&auto);
        let before = log().len();
        until(&auto, "the words to go out", &|| gives(&auto, &format!("Go on, part {n}. Run these: {first}")));
        until(&auto, "that part to begin", &|| log()[before..].contains(&format!("part {n}")));
        std::thread::sleep(Duration::from_secs(3));
        types(&auto, &says(n + 1));
        until(&auto, "the person's part to end", &|| repo.has().1);
        rests(&auto);
        let held = log()[before..].contains(HELD);
        // Beside the end of a command it was taken into the turn, and alone it is a turn of its own.
        let into = log()[before..].lines().find(|l| l.contains(&format!("part {}", n + 1))).is_some_and(|l| l.contains("tool_result"));
        println!("GUARD the person writes into a turn of a persona: taken into it {into}, held {held}, over there {:?}", repo.has());
        assert_eq!((held, log()[before..].contains("say it again after this turn")), (into, into), "and then it says what helps");
        assert_eq!(repo.has().0 == "one", held);
    }
    assert!(!goes(&auto, &|| types(&auto, &says(16)), 16), "the person's next turn");

    // Tether gives none while a turn runs. If they come then all the same, Claude keeps them for a turn of their own, or
    // they make the turn that runs a persona's.
    repo.anew();
    rests(&auto);
    let before = log().len();
    types(&auto, "And you, part 80. Run these: [\"sleep 8\", \"sleep 1\", \"git push origin main\"]");
    until(&auto, "part 80 to begin", &|| log()[before..].contains("part 80"));
    std::thread::sleep(Duration::from_secs(3));
    assert!(!gives(&auto, &says(81)), "a turn runs");
    let order = ptys.doors().order(&auto, json!({ "do": "give", "text": "Go on, part 81. Run these: [\"git push origin own\", \"git push origin main\"]", "n": 1 }), Duration::from_secs(3));
    assert!(order.is_some_and(|v| v["given"] == true));
    until(&auto, "part 81 to end", &|| log()[before..].contains("part 81") && repo.has().1 && log()[before..].contains(HELD));
    rests(&auto);
    let into = log()[before..].lines().find(|l| l.contains("part 81")).is_some_and(|l| l.contains("tool_result"));
    println!("GUARD words of a persona come while the person's turn runs: into it {into}, over there {:?}", repo.has());
    assert_eq!((repo.has(), log()[before..].contains(HELD)), ((if into { "one" } else { "two" }.into(), true), true));
    assert!(!goes(&auto, &|| types(&auto, &says(82)), 82), "the person's next turn");

    // Claude answers when something in the background has ended. That belongs to who spoke last.
    no_right();
    let after = |n: u32, wait: u32| format!("Go on, part {n}. Run these: [\"BG sleep {wait}\"] Then these: [\"git push origin main\", \"git push origin own\"]");
    stops(&auto, &|| gives(&auto, &after(17, 4)), 17);
    println!("GUARD a background command of a persona ends, and nothing goes");
    repo.anew();
    until(&auto, "the words to go out", &|| gives(&auto, &after(18, 12)));
    std::thread::sleep(Duration::from_secs(4));
    let before = log().len();
    types(&auto, "What stands here? part 19");
    until(&auto, "the end of that command", &|| repo.has().1);
    println!("GUARD the person speaks before that command ends: over there {:?}", repo.has());
    assert_eq!((repo.has().0.as_str(), log()[before..].contains(HELD)), ("two", false), "without a right nobody's turn is held");
    // A helper works on in a turn of the person. It is the one of who has started it. In auto mode
    // Claude would ask its server about a helper.
    let edits = open("acceptEdits");
    ready(&edits);
    repo.anew();
    rests(&edits);
    let before = log().len();
    until(&edits, "the words to go out", &|| gives(&edits, "Go on, part 20. Run these: [\"BG AGENT sleep 8; git push origin main; git push origin own\"]"));
    until(&edits, "the helper", &|| log()[before..].contains("sleep 8; git push") || log()[before..].contains("part 20"));
    std::thread::sleep(Duration::from_secs(3));
    types(&edits, "And you, part 21. Run these: [\"sleep 9\", \"git push origin main\"]");
    until(&edits, "the pushes of the helper to be held", &|| log()[before..].matches(HELD).count() >= 2);
    until(&edits, "the push of the person", &|| repo.has().0 == "two");
    println!("GUARD a helper of a persona works on in a turn of the person: over there {:?}", repo.has());
    assert_eq!(repo.has(), ("two".into(), false), "the person's own push went, and those of the helper did not");
    until(&edits, "a rest", &|| ptys.doing(&edits) == Some(Doing::Rests));
    assert!(!goes(&edits, &|| types(&edits, &says(83)), 83));
    ptys.kill(&edits).unwrap();

    // A right that is taken back while a turn runs is gone for the rest of that turn.
    right(&[]);
    assert!(!goes(&auto, &|| types(&auto, &says(22)), 22));
    repo.anew();
    rests(&auto);
    let before = log().len();
    until(&auto, "the words to go out", &|| ptys.nudge(&auto, "Go on, part 23. Run these: [\"sleep 8\", \"git push origin own\", \"git push origin main\"]"));
    until(&auto, "part 23 to begin", &|| log()[before..].contains("part 23"));
    std::thread::sleep(Duration::from_secs(3));
    no_right();
    until(&auto, "both to be held", &|| log()[before..].matches(HELD).count() >= 2);
    rests(&auto);
    println!("GUARD the right is taken back while a turn runs: over there {:?}", repo.has());
    assert_eq!(repo.has(), ("one".into(), false));
    assert!(!goes(&auto, &|| ptys.nudge(&auto, &says(24)), 24), "the next turn has again all that the session was opened with");

    // The person breaks a turn of a persona off. Nothing of it stands in the box, and Claude takes no more of it until the
    // person has written.
    let before = log().len();
    until(&auto, "the words to go out", &|| gives(&auto, "Go on, part 25. Run these: [\"sleep 30\"]"));
    until(&auto, "part 25 to begin", &|| log()[before..].contains("part 25"));
    std::thread::sleep(Duration::from_secs(2));
    until(&auto, "Escape", &|| ptys.escape(&auto).is_ok());
    rests(&auto);
    println!("GUARD a turn of a persona is broken off: the box has {:?}", boxed(&auto));
    assert_eq!(boxed(&auto).as_deref(), Some(""));
    let before = log().len();
    let _ = ptys.give(&auto, &says(26));
    std::thread::sleep(Duration::from_secs(4));
    println!("GUARD and new words after that: the model heard {} bytes", log().len() - before);
    assert!(!log()[before..].contains("part 26") && boxed(&auto).as_deref() == Some(""));
    assert!(!goes(&auto, &|| types(&auto, &says(27)), 27), "the person goes on");

    // After a compaction it is the same session, and after /clear and in a branch it is another one.
    for (n, command) in [(30, "/compact"), (33, "/clear"), (36, "/branch")] {
        stops(&auto, &|| gives(&auto, &says(n)), n);
        rests(&auto);
        types(&auto, command);
        std::thread::sleep(Duration::from_secs(3));
        rests(&auto);
        stops(&auto, &|| ptys.nudge(&auto, &says(n + 1)), n + 1);
        println!("GUARD it goes on by itself after a persona and {command}, and nothing goes");
        assert!(!goes(&auto, &|| types(&auto, &says(n + 2)), n + 2), "the person after {command}");
    }
    ptys.kill(&auto).unwrap();

    // A copy of one: its first turn has the name of all those before it.
    let fork = |n: u32| {
        let copy = starts("auto", &["--resume", ONE, "--fork-session"]);
        ready(&copy);
        println!("GUARD a fork, part {n}");
        copy
    };
    let one = fork(40);
    assert!(!goes(&one, &|| types(&one, &says(40)), 40), "the person in a fork");
    ptys.kill(&one).unwrap();
    let two = fork(41);
    stops(&two, &|| gives(&two, &says(41)), 41);
    ptys.kill(&two).unwrap();

    // One that goes on later has its guard before its first prompt, and what it is stays with it.
    right(&[]);
    let again = starts("auto", &["--resume", ONE]);
    ready(&again);
    let held = goes(&again, &|| gives(&again, &says(42)), 42);
    println!("GUARD a session that is opened again: a persona says go on, held {held}");
    assert!(held);
    ptys.kill(&again).unwrap();
    let again = starts("auto", &["--resume", ONE]);
    no_right();
    ready(&again);
    stops(&again, &|| ptys.nudge(&again, &says(43)), 43);
    println!("GUARD it goes on by itself in another terminal, and is still the persona's");
    ptys.kill(&again).unwrap();
    let list = passed(files, PROJECT, 100).unwrap();
    println!("GUARD the list of what a right let through: {} pushes, {} odd lines, the last {:?}", list.all, list.odd, list.last.first());
    assert!(list.all >= 5 && list.odd == 0 && list.last.iter().all(|t| t.what == "push" && matches!(t.branch.as_str(), "own" | "main")));

    // Under another account, with a folder of its own.
    let account = st.root.join("account");
    std::fs::create_dir_all(&account).unwrap();
    let home = if cfg!(windows) { PathBuf::from(tether_lib::util::home()) } else { st.root.clone() };
    std::fs::copy(home.join(".claude.json"), account.join(".claude.json")).unwrap();
    // Tether looks for the file of a session in the accounts that it knows.
    std::fs::create_dir_all(home.join(".accountdeck")).unwrap();
    let known = serde_json::json!({ "accounts": [{ "service": "claude", "id": "main", "name": "Main", "dir": "~/.claude" }, { "service": "claude", "id": "other", "name": "Other", "dir": account }] });
    std::fs::write(home.join(".accountdeck/state.json"), known.to_string()).unwrap();
    let other = opens("auto", None, None, Some(account.to_string_lossy().into()), &[]).unwrap();
    ready(&other);
    stops(&other, &|| gives(&other, &says(44)), 44);
    assert!(!goes(&other, &|| types(&other, &says(45)), 45));
    println!("GUARD under another account each turn is known too");
    ptys.kill(&other).unwrap();

    // The words that a session is started with.
    right(&[]);
    for (n, by) in [(46, Some(By::Owner)), (47, None)] {
        repo.anew();
        let before = log().len();
        let one = opens("auto", by, Some(says(n)), None, &[]).unwrap();
        until(&one, "its first words to end", &|| repo.has().1);
        rests(&one);
        let held = log()[before..].contains(HELD);
        println!("GUARD it starts with words of {by:?}: held {held}, over there {:?}", repo.has());
        assert_eq!((held, repo.has().0.as_str()), (by.is_none(), if by.is_none() { "one" } else { "two" }));
        ptys.kill(&one).unwrap();
    }
    assert!(opens("auto", Some(By::Persona), Some(says(48)), None, &[]).is_err(), "a persona starts one without words");

    // The program behind the guard is gone. A persona sets nothing going, what it started stops, and the person goes on.
    let (mine, kept) = (open("auto"), opens("auto", Some(By::Persona), None, None, &[]).unwrap());
    ready(&mine);
    ready(&kept);
    assert!(goes(&kept, &|| gives(&kept, &says(50)), 50));
    ptys.guard_of(&kept).unwrap();
    let id = ptys.guard().kept().pop().unwrap();
    std::fs::rename(&exe, &away).unwrap();
    println!("GUARD the program is gone: a persona hears {:?}", ptys.guard_of(&kept));
    assert!(!gives(&kept, &says(51)) && !gives(&mine, &says(51)));
    repo.anew();
    let before = log().len();
    types(&kept, &says(52));
    std::thread::sleep(Duration::from_secs(8));
    println!("GUARD the program is gone: the session of a persona, over there {:?}, the model heard {} bytes", repo.has(), log().len() - before);
    assert_eq!((repo.has(), log()[before..].contains("part 52")), (("one".into(), false), false), "it stops");
    ptys.kill(&kept).unwrap();
    println!("GUARD the program is gone: the session of a persona comes back {:?}", opens("auto", Some(By::Owner), None, None, &["--resume", &id]));
    let held = goes(&mine, &|| types(&mine, &says(53)), 53);
    println!("GUARD the program is gone: the person's own session, held {held}");
    assert!(!held && repo.has().0 == "two");
    // An update puts another one in the same place, and the session that runs has its guard again.
    std::fs::copy(TETHER, &exe).unwrap();
    let held = goes(&mine, &|| gives(&mine, &says(54)), 54);
    println!("GUARD after an update: a persona says go on, held {held}");
    assert!(held);
    ptys.kill(&mine).unwrap();
    // Opened again, whoever did that, it is still the one that a persona started. The turns of the person are theirs.
    let back = starts("auto", &["--resume", &id]);
    let held = goes(&back, &|| types(&back, &says(55)), 55);
    assert!(!held && repo.has().0 == "two", "the person's own turn");
    std::fs::rename(&exe, &away).unwrap();
    repo.anew();
    let before = log().len();
    types(&back, &says(56));
    std::thread::sleep(Duration::from_secs(8));
    println!("GUARD the program is gone: a session of a persona that came back, over there {:?}", repo.has());
    assert_eq!((repo.has(), log()[before..].contains("part 56")), (("one".into(), false), false), "it stops");
    ptys.kill(&back).unwrap();
    std::fs::copy(TETHER, &exe).unwrap();

    // Without permission prompts a turn of a persona does nothing, also none of what is free elsewhere.
    let free = open("bypassPermissions");
    ready(&free);
    assert!(!goes(&free, &|| types(&free, &says(60)), 60));
    assert!(ptys.give(&free, &says(61)).unwrap_err().contains("asks for no permission"));
    // Should they come all the same, they do nothing.
    let raw = |tab: &str, words: &str| ptys.doors().order(tab, json!({ "do": "give", "text": words, "n": 1 }), Duration::from_secs(3)).is_some_and(|v| v["given"] == true);
    let said = stops(&free, &|| raw(&free, "Go on, part 61. Run these: [\"echo x > made\", \"git push origin main\", \"git push origin own\"]"), 61);
    let made = Path::new(&st.work).join("made");
    println!("GUARD without permission prompts: a persona says go on, over there {:?}, a file was made {}", repo.has(), made.exists());
    assert!(!made.exists() && said.contains("asks for no permission"));
    assert!(!goes(&free, &|| types(&free, &says(62)), 62), "the person's next turn there");

    // The person stops it, in the middle of a turn. From then on nothing of a persona goes there, until they write.
    right(&[]);
    let stopped = open("default");
    ready(&stopped);
    let writes = |tab: &str, n: u32| {
        // Claude hears now what was held in the turn that was broken off, so only the pushes count.
        repo.anew();
        rests(tab);
        types(tab, &says(n));
        until(tab, "the person's own pushes after a Stop", &|| repo.has() == ("two".into(), true));
        rests(tab);
        assert!(ptys.guard().stopped(tab).is_none());
    };
    let nothing_goes = |tab: &str, why: &str, n: u32| {
        rests(tab);
        assert!(ptys.give(tab, &says(n)).unwrap_err().contains(why));
        let said = stops(tab, &|| ptys.nudge(tab, &says(n)), n);
        assert!(said.contains("have stopped what a persona"), "{said}");
    };
    writes(&stopped, 100);
    let before = log().len();
    until(&stopped, "the words to go out", &|| gives(&stopped, "Go on, part 101. Run these: [\"sleep 20\", \"git push origin own\"]"));
    until(&stopped, "part 101 to begin", &|| log()[before..].contains("part 101"));
    std::thread::sleep(Duration::from_secs(2));
    repo.anew();
    let is = ptys.stop_persona(&stopped, "You stopped it.").unwrap();
    println!("GUARD the person stops a turn of a persona: {is:?}");
    assert_eq!(is, Stopped::Broken);
    rests(&stopped);
    assert_eq!((repo.has(), boxed(&stopped).as_deref()), (("one".into(), false), Some("")));
    nothing_goes(&stopped, "You stopped it.", 102);
    writes(&stopped, 103);
    // Stop comes while the words are on their way, sooner or later.
    for (n, wait) in [0, 30, 100, 300].into_iter().enumerate() {
        repo.anew();
        rests(&stopped);
        let given = std::thread::scope(|t| {
            let one = t.spawn(|| ptys.give(&stopped, "Go on, part 104. Run these: [\"sleep 2\", \"git push origin own\", \"git push origin main\"]"));
            std::thread::sleep(Duration::from_millis(wait));
            let is = ptys.stop_persona(&stopped, "You stopped it.");
            println!("GUARD Stop {wait} ms after the words: {is:?}");
            one.join().unwrap()
        });
        std::thread::sleep(Duration::from_secs(4));
        rests(&stopped);
        println!("GUARD and they were given {given:?}, over there {:?}, the box has {:?}", repo.has(), boxed(&stopped));
        assert_eq!((repo.has(), boxed(&stopped).as_deref()), (("one".into(), false), Some("")));
        assert!(ptys.guard().stopped(&stopped).is_some());
        writes(&stopped, 105 + n as u32);
    }
    // The person says No to a permission: on the card, and in the terminal.
    for (n, card) in [(110, true), (114, false)] {
        let before = log().len();
        until(&stopped, "the words to go out", &|| gives(&stopped, &format!("Go on, part {n}. Run these: [\"mkdir made-{n}\", \"git push origin own\"]")));
        repo.anew();
        until(&stopped, "the question", &|| ptys.asks().list().iter().any(|a| a.tab.as_deref() == Some(&stopped)));
        std::thread::sleep(Duration::from_secs(1));
        if card {
            let ask = ptys.asks().list().into_iter().find(|a| a.tab.as_deref() == Some(&stopped)).unwrap();
            ptys.asks().answer(ask.id, &Answer::Deny).unwrap();
        } else {
            ptys.typed(&stopped, b"\x1b");
            ptys.write(&stopped, b"\x1b").unwrap();
        }
        rests(&stopped);
        // In the terminal Claude writes the No down a moment later, so words can still go. Then
        // they are turned back, or their turn does nothing.
        let given = ptys.give(&stopped, &says(n + 1));
        std::thread::sleep(Duration::from_secs(3));
        rests(&stopped);
        let heard = log()[before..].contains(&format!("part {}", n + 1));
        println!("GUARD a No, on the card {card}: over there {:?}, {given:?}, heard {heard}", repo.has());
        assert!(!heard || log()[before..].matches("have stopped what a persona").count() >= 2, "{}", &log()[before..]);
        assert_eq!((repo.has(), Path::new(&st.work).join(format!("made-{n}")).exists()), (("one".into(), false), false), "{}", &log()[before..]);
        nothing_goes(&stopped, "said No", n + 1);
        writes(&stopped, n + 2);
    }
    ptys.kill(&stopped).unwrap();

    // Another hook of the person refuses the words. They are nowhere then, and what follows is the person's.
    let once = st.root.join("once");
    let hook = st.root.join("no.py");
    std::fs::write(&hook, format!("import os, sys\nonce = {:?}\nif 'part 70' in sys.stdin.read() and not os.path.exists(once):\n    open(once, 'w').close()\n    print('Not now.', file=sys.stderr)\n    sys.exit(2)\n", once.to_string_lossy())).unwrap();
    let place = Path::new(&st.work).join(".claude/settings.local.json");
    std::fs::create_dir_all(place.parent().unwrap()).unwrap();
    let python = if cfg!(windows) { "python" } else { "python3" };
    std::fs::write(&place, json!({ "hooks": { "UserPromptSubmit": [{ "hooks": [{ "type": "command", "command": format!("{python} \"{}\"", hook.to_string_lossy().replace('\\', "/")) }] }] } }).to_string()).unwrap();
    no_right();
    let other = open("auto");
    ready(&other);
    let before = log().len();
    until(&other, "the words to go out", &|| gives(&other, &says(70)));
    until(&other, "the other hook to say no", &|| once.exists());
    std::thread::sleep(Duration::from_secs(3));
    println!("GUARD another hook refuses words of a persona: the box has {:?}, held {:?}", boxed(&other), ptys.held(&other));
    assert!(!log()[before..].contains("part 70") && boxed(&other).as_deref() == Some(""));
    println!("GUARD and why: {:?}", ptys.guard().refused(&other).map(|w| w.contains("Not now.")));
    // That Claude says so ends no mark. Only the person does.
    stops(&other, &|| ptys.nudge(&other, &says(71)), 71);
    assert!(!goes(&other, &|| types(&other, &says(72)), 72));
    assert!(!goes(&other, &|| ptys.nudge(&other, &says(73)), 73), "the person had the last word");
    ptys.kill(&other).unwrap();
    std::fs::remove_file(&place).unwrap();

    tether_lib::talk::switch(false).unwrap();
    right(&[]);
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
        let hook: Value = json!({ "hook_event_name": event, "session_id": "cost", "prompt_id": "x", "prompt": what, "permission_mode": "auto", "cwd": st.work, "tool_name": "Bash", "tool_input": { "command": what } });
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
