//! What a session does in a turn that no person began, and that must wait for the person.
//!
//! Claude calls `tether --guard` at each prompt and before each command (`with`). In a turn that a persona
//! began, and in a project with rights in every turn that the person did not begin (`turns`), what lands,
//! deletes, spends or writes to people is held back (`judge`), in every permission mode. All other turns go on
//! as if there were no guard. It is a net and not a wall: a script that pushes is not recognised.
//!
//! It never allows anything: it says no, or nothing, and then Claude asks as always.

pub(crate) mod filter;
pub(crate) mod began;
mod git;
mod judge;
mod laid;
mod line;
mod through;
mod turns;

use std::io::{Read, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

pub(crate) use git::{branch_key, goes, in_folder, merge_key, leads_to, push_key, said, script_key, wants, workflows, Leads, Tree};
#[cfg(all(test, unix))]
pub(crate) use git::tests::{goes_on, over, stand_in};
#[cfg(all(test, unix))]
pub(crate) use git::tests::{leaves_a_mark, names};
pub(crate) use judge::{deploys, workflow};
pub use judge::GAPS;
pub use through::{passed, Passed};
pub use turns::{By, Guard, Mark, Marks, Right};
pub(crate) use laid::like_machine;
pub(crate) use turns::{asks, First, Key, Rest};

use judge::Look;

/// What the door is asked.
pub(crate) const OP: &str = "guard";
/// Those that can do what waits. `Monitor` runs a command as well.
const TOOLS: &str = "Bash|PowerShell|Monitor|Edit|MultiEdit|Write|NotebookEdit|mcp__.*";
const START: &str = "SessionStart";
const PROMPT: &str = "UserPromptSubmit";
const STEP: &str = "PreToolUse";
/// What Claude gives it, in seconds. Git may have to ask the other side.
const PROMPT_WITHIN: u32 = 10;
/// No start waits longer for the guard. Without its sign no persona sets the session going.
const START_WITHIN: u32 = 3;
const STEP_WITHIN: u32 = 60;
/// By then it is over, whatever hangs. It ends before `STEP_WITHIN`, as Claude would go on after that.
const LAST_CALL: Duration = Duration::from_secs(45);
const MOST: u64 = 16 * 1024 * 1024;
const WAITS: &str = "This waits for the person. Push your own branch by itself, from its folder, or go on with something else.";
/// Behind each of these.
const AGAIN: &str = "If the person has just asked for this, it goes when they say it again after this turn has ended, at the computer it runs on.";
const SILENT: &str = "This waits for the person. The other side did not say in time how this branch stands there: which one is its first branch, and which pull requests are open for it. Try it again later, or go on with something else.";
const LATE: &str = "This waits for the person. It took too long to find out what this would do. Try it again later, or go on with something else.";
const UNWRITTEN: &str = "This waits for the person. What is let through is written down for the person first, and that failed. Go on with something else.";
/// What a session of a persona says when this program cannot be started, wherever a shell runs it.
const GONE: &str = "Tether could not be asked, so this waits. A persona started this session, and there nothing goes on without Tether. To work in it yourself, open Tether and open this session again from there.";
/// A question that nothing depends on.
const THERE: &str = "TetherAsksItself";
/// So long it may take to say that it is there.
const SAYS_SO: Duration = Duration::from_secs(5);
const UNASKED: &str = "This session asks for no permission, so only the person sets it going. What was sent stands in the box again: delete it there. Your next message goes when it has nothing of a persona's words.";

/// Puts the guard beside the hooks that Tether gives a session already, for `claude --settings`. `kept`: a persona
/// started the session. That one stops when the guard cannot run. In one of the person that would stop them too.
pub(crate) fn with(hooks: &mut Value, exe: &str, place: Option<&str>, kept: bool) {
    let args: Vec<&str> = std::iter::once("--guard").chain(place).collect();
    let mut add = |event: &str, tools: Option<&str>, within: u32| {
        let mut hook = crate::ask::command(cfg!(windows), exe, &args);
        hook["timeout"] = json!(within);
        if kept && event != START {
            hook["onFailure"] = json!("block");
            if let (false, Some(command)) = (cfg!(windows), hook["command"].as_str()) {
                hook["command"] = json!(format!("{command} || {{ echo {} >&2; exit 2; }}", crate::ssh::sh_quote(GONE)));
            }
        }
        let mut one = json!({ "hooks": [hook] });
        if let Some(tools) = tools {
            one["matcher"] = json!(tools);
        }
        match hooks[event].as_array_mut() {
            Some(all) => all.push(one),
            None => hooks[event] = json!([one]),
        }
    };
    // So that a session that goes on is known to have a guard before anything is said to it.
    add(START, None, START_WITHIN);
    add(PROMPT, None, PROMPT_WITHIN);
    add(STEP, Some(TOOLS), STEP_WITHIN);
}

/// Runs what a hook would run, with a question that nothing depends on. Err: why a persona may set nothing going.
pub(crate) fn is_there(exe: &str, place: Option<&str>, tab: Option<&str>) -> Result<(), String> {
    let args: Vec<&str> = std::iter::once("--guard").chain(place).collect();
    let hook = crate::ask::command(cfg!(windows), exe, &args);
    let command = hook["command"].as_str().unwrap_or_default();
    let mut c = if cfg!(windows) { std::process::Command::new(command) } else { std::process::Command::new("/bin/sh") };
    if cfg!(windows) { c.args(&args) } else { c.args(["-c", command]) };
    c.env(crate::ask::TAB, tab.unwrap_or_default());
    let said = crate::ssh::run_with_timeout(c, Some(json!({ "hook_event_name": THERE }).to_string().as_bytes()), SAYS_SO);
    match said {
        Ok((true, out, _)) if serde_json::from_slice::<Value>(&out).is_ok_and(|v| v["there"] == true) => Ok(()),
        _ => Err("Tether's guard does not answer, so nothing is set going. Look whether Tether has just been updated or moved, and open it again.".into()),
    }
}

/// `tether --guard`. When something goes wrong before it is known that this turn is looked at, the session goes
/// on: the person's own work never hangs on it.
pub fn run(place: Option<&str>) -> i32 {
    let mut said = Vec::new();
    if std::io::stdin().take(MOST).read_to_end(&mut said).is_err() {
        return 0;
    }
    let Ok(hook) = serde_json::from_slice::<Value>(&said) else { return 0 };
    let project = std::env::var("CLAUDE_PROJECT_DIR").ok();
    let (dir, tab) = (crate::ask::door(place), std::env::var(crate::ask::TAB).ok());
    let within = if hook["hook_event_name"] == START { Duration::from_secs(2) } else { LAST_CALL };
    let said = in_time(within, move |known| answer(&dir, tab, project.as_deref(), &hook, known));
    if let Some(no) = said {
        let _ = std::io::stdout().write_all(no.to_string().as_bytes());
    }
    0
}

/// What it answers, or no when it fails or hangs after it was known that this turn is looked at.
fn in_time(within: Duration, answer: impl FnOnce(&AtomicBool) -> Option<Value> + Send + 'static) -> Option<Value> {
    let known = Arc::new(AtomicBool::new(false));
    let (tell, hear) = mpsc::channel();
    let looks = known.clone();
    std::thread::spawn(move || drop(tell.send(answer(&looks))));
    match hear.recv_timeout(within) {
        Ok(said) => said,
        Err(why) => known.load(Ordering::SeqCst).then(|| no(if why == mpsc::RecvTimeoutError::Timeout { LATE } else { WAITS })),
    }
}

/// None: nothing against it. `dir`: where Tether is asked for. `known`: set once this turn is one that is looked at.
fn answer(dir: &Path, tab: Option<String>, project: Option<&str>, hook: &Value, known: &AtomicBool) -> Option<Value> {
    let begun = Instant::now();
    let said = |k: &str| hook[k].as_str().unwrap_or_default();
    let project = project.filter(|p| !p.is_empty()).unwrap_or(said("cwd"));
    let mut what = json!({ "op": OP, "id": said("prompt_id"), "session": said("session_id"), "cwd": said("cwd"), "project": project });
    let ask = |what: Value| {
        let said = crate::ask::room(dir, tab.clone(), what.clone()).and_then(|a| serde_json::from_str::<Value>(&a).ok());
        said.filter(|a| a["guarded"].is_boolean()).or_else(|| turns::alone(dir, tab.as_deref(), &what))
    };
    match said("hook_event_name") {
        START => {
            what["starts"] = json!(true);
            // It goes on whatever is said, and hears nothing of it.
            crate::ask::room(dir, tab, what);
            None
        }
        // Only Tether itself counts here, and not what it has left behind.
        THERE => {
            what["there"] = json!(true);
            let said = crate::ask::room(dir, tab, what).and_then(|a| serde_json::from_str::<Value>(&a).ok())?;
            (said["there"] == true).then_some(said)
        }
        PROMPT => {
            (what["prompt"], what["mode"]) = (json!(said("prompt")), json!(said("permission_mode")));
            let blocks = ask(what)?["block"] == true;
            blocks.then(|| json!({ "decision": "block", "reason": UNASKED, "hookSpecificOutput": { "hookEventName": PROMPT, "suppressOriginalPrompt": true } }))
        }
        STEP => {
            // Most commands end here, and Tether is not even asked. A fault in here is not a yes.
            let look = catch_unwind(|| judge::look(said("tool_name"), &hook["tool_input"])).unwrap_or(Look::Held);
            if look == Look::Free {
                return None;
            }
            let held = ask(what.clone()).filter(|a| a["guarded"] == true)?;
            known.store(true, Ordering::SeqCst);
            let ask_at = |cwd: &Path| {
                let mut what = what.clone();
                (what["cwd"], what["project"]) = (json!(cwd), json!(cwd));
                ask(what).unwrap_or_default()
            };
            let own = held["own"].as_str().map(String::from);
            // Of an older one, or one that nobody can read, nothing is marked.
            let marks: Marks = serde_json::from_value(held["marks"].clone()).unwrap_or_default();
            // Where nothing can land no form helps.
            let form = own.as_deref().and_then(|_| hook["tool_input"]["command"].as_str()).and_then(judge::form);
            let waits = form.map_or(WAITS.to_string(), |f| format!("{WAITS} {f}"));
            let Look::If(facts) = &look else { return Some(no(&waits)) };
            let mut cwd = Path::new(said("cwd")).to_path_buf();
            if let Some(judge::Fact::In(folder)) = facts.first() {
                cwd.push(folder);
            }
            // A right counts for the folders that stand on the card, wherever the session was started.
            if facts.iter().any(judge::lands_there) && cwd != Path::new(project) {
                let there = ask_at(&cwd);
                if there["guarded"] != true || there["for"] != held["for"] || there["own"] != held["own"] {
                    return Some(no(&waits));
                }
            }
            let mut place = git::Place::new(&cwd, Path::new(project), own.as_deref(), &marks);
            place.until = begun + git::WHOLE;
            place.homes = serde_json::from_value(held["folders"].clone()).unwrap_or_default();
            let through = |w: git::Went| through::Through {
                at: crate::shelf::now(),
                project: held["for"].as_str().unwrap_or_default().into(),
                what: w.what.into(),
                repo: own.clone().unwrap_or_default(),
                branch: w.branch,
                commit: w.commit,
                of: w.of,
                folder: cwd.to_string_lossy().into_owned(),
                session: said("session_id").into(),
            };
            let Some(went) = catch_unwind(AssertUnwindSafe(|| place.holds(facts))).unwrap_or(None) else {
                let why = place.why.take();
                if let Some(git::Why::Unmarked(of)) = &why {
                    // The card asks the person about it. It waits also when that cannot be written down.
                    through::note(dir, &[through(git::Went { what: through::UNMARKED, of: of.clone(), ..git::Went::default() })]);
                }
                let also = place.also.take();
                let why = why.map_or(waits, |why| because(Some(why)));
                return Some(no(&if also.is_empty() { why } else { format!("{why} {also}") }));
            };
            let went: Vec<_> = went.into_iter().map(through).collect();
            (!went.is_empty() && !through::note(dir, &went)).then(|| no(UNWRITTEN))
        }
        _ => None,
    }
}

fn because(why: Option<git::Why>) -> String {
    const ELSE: &str = "Go on with something else.";
    match why {
        None => WAITS.into(),
        Some(git::Why::Silent) => SILENT.into(),
        Some(git::Why::Late) => LATE.into(),
        Some(git::Why::Unmarked(of)) => format!("This waits for the person. They have not marked yet whether \"{of}\" goes to test or dev, or to production. They can do that in Tether, on the card for the right of this project. {ELSE}"),
        Some(git::Why::Production(of)) => format!("This waits for the person. They have marked \"{of}\" as production. {ELSE}"),
        Some(git::Why::Else(why)) => format!("This waits for the person. {why}"),
        Some(git::Why::Checks(why)) => format!("This waits for the person. {why} Look at the pull request, or try it again when its checks have passed."),
    }
}

fn no(why: &str) -> Value {
    let why = format!("{why} {AGAIN}");
    json!({ "hookSpecificOutput": { "hookEventName": STEP, "permissionDecision": "deny", "permissionDecisionReason": why } })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use super::git::tests::{git, repo, SIDE};
    use super::*;
    use crate::ask::Asks;

    const MODES: &[&str] = &["default", "acceptEdits", "plan", "dontAsk", "auto", "bypassPermissions", "something-new"];
    const TAB: &str = "pty-1";

    fn unmarked(of: &str) -> String {
        because(Some(git::Why::Unmarked(of.into())))
    }

    /// A session in a repository, and the Tether that it asks.
    struct Set {
        dir: PathBuf,
        at: PathBuf,
        guard: Arc<Guard>,
        door: PathBuf,
        _asks: Asks,
    }

    impl Drop for Set {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    impl Set {
        fn new(name: &str, rights: bool) -> Set {
            let (dir, at) = repo(name);
            let (guard, asks, door) = (Arc::new(Guard::default()), Asks::default(), dir.join("files"));
            guard.begin(&door);
            asks.listen(&door, crate::ask::new_key()).unwrap();
            let g = Arc::clone(&guard);
            asks.on_guard(move |tab, what| g.answer(tab, what, Rest::default()));
            let set = Set { dir, at, guard, door, _asks: asks };
            if rights {
                set.give(false);
            }
            set
        }

        fn give(&self, unasked: bool) {
            self.guard.give(vec![Right { project: "p-1".into(), at: 1, folders: vec![self.at.clone()], own: Some(SIDE.into()), unasked, ..Right::default() }]);
        }

        fn asks(&self, dir: &Path, hook: Value) -> Option<Value> {
            answer(dir, Some(TAB.into()), self.at.to_str(), &hook, &AtomicBool::default())
        }

        /// Whether the prompt goes through.
        fn prompt(&self, id: &str, words: &str, mode: &str) -> bool {
            let no = self.asks(&self.door, json!({ "hook_event_name": PROMPT, "session_id": "s", "prompt_id": id, "prompt": words, "permission_mode": mode, "cwd": self.at }));
            assert!(no.as_ref().is_none_or(|n| n["decision"] == "block" && n["reason"] == UNASKED), "{no:?}");
            no.is_none()
        }

        /// Why not, if it may not.
        fn why(&self, dir: &Path, at: &Path, id: &str, command: &str) -> Option<String> {
            let hook = json!({ "hook_event_name": STEP, "session_id": "s", "prompt_id": id, "tool_name": "Bash", "tool_input": { "command": command }, "permission_mode": "auto", "cwd": at });
            let no = answer(dir, Some(TAB.into()), at.to_str(), &hook, &AtomicBool::default())?;
            Some(no["hookSpecificOutput"]["permissionDecisionReason"].as_str().unwrap().strip_suffix(AGAIN).unwrap().trim_end().into())
        }

        fn runs_at(&self, dir: &Path, id: &str, mode: &str, command: &str) -> bool {
            let no = self.asks(dir, json!({ "hook_event_name": STEP, "prompt_id": id, "tool_name": "Bash", "tool_input": { "command": command }, "permission_mode": mode, "cwd": self.at }));
            assert!(no.as_ref().is_none_or(|n| n["hookSpecificOutput"]["permissionDecision"] == "deny" && n["hookSpecificOutput"]["permissionDecisionReason"].as_str().unwrap().starts_with(WAITS.split_inclusive('.').next().unwrap())), "{no:?}");
            no.is_none()
        }

        fn runs(&self, id: &str, command: &str) -> bool {
            self.runs_at(&self.door, id, "auto", command)
        }

        fn persona(&self, id: &str) {
            self.guard.wrote(TAB, By::Persona, "Go on with your list.", false);
            assert!(self.prompt(id, "Go on with your list.", "auto"));
        }

        fn owner(&self, id: &str) {
            self.guard.entered(TAB, false, Key::Sends);
            assert!(self.prompt(id, "Push it to main", "auto"));
        }
    }

    #[test]
    fn a_go_on_cannot_push_to_main() {
        let s = Set::new("guard-main", true);
        s.persona("p1");
        for mode in MODES {
            for no in ["git push origin HEAD:main", "git push origin own:main", "git -C . push", "git push origin +own", "git push --force-with-lease", "git push --force-with-lease origin own", "gh pr merge 1 --auto"] {
                assert!(!s.runs_at(&s.door, "p1", mode, no), "{mode}: {no}");
            }
            assert!(s.runs_at(&s.door, "p1", mode, "git push origin own") && s.runs_at(&s.door, "p1", mode, "cargo test"), "{mode}");
        }
        // An upstream that is main, and a push that goes there.
        git(&s.at, &["branch", "-q", "--set-upstream-to=origin/main"]);
        git(&s.at, &["config", "push.default", "upstream"]);
        assert!(!s.runs("p1", "git push") && !s.runs("p1", "git push origin own"));
        git(&s.at, &["switch", "-q", "main"]);
        assert!(!s.runs("p1", "git push") && !s.runs("p1", "git push origin main"));
    }

    /// The first line of the scope: a turn that a persona began, wherever that is.
    #[test]
    fn a_turn_of_a_persona_is_looked_at_without_rights_too() {
        let s = Set::new("guard-persona", false);
        s.persona("p1");
        assert!(!s.runs("p1", "git push origin main") && !s.runs("p1", "gh pr merge 1") && s.runs("p1", "git status"));
        // Nobody has said whose repository it is.
        assert!(!s.runs("p1", "git push origin own"));
        // A helper that works on, and whose prompt nobody has heard of.
        assert!(!s.runs("another", "git push origin main"));
        s.owner("p2");
        assert!(s.runs("p2", "git push origin main") && !s.runs("p1", "git push origin main"), "each by its own turn");
    }

    #[test]
    fn the_owners_own_turn_is_not_held_back() {
        for rights in [false, true] {
            let s = Set::new("guard-owner", rights);
            let all = |id: &str| {
                for yes in ["git push origin HEAD:main", "git push --force", "gh pr merge 1", "rm -rf /tmp/x", "npm publish", "$X"] {
                    assert!(s.runs(id, yes), "{rights} {id}: {yes}");
                }
            };
            s.owner("p1");
            all("p1");
            // Said through the notch, speech, a page or Telegram.
            s.guard.wrote(TAB, By::Owner, "Merge\n it ", false);
            assert!(s.prompt("p2", "Merge it", "bypassPermissions"));
            all("p2");
            // With the words that a session was started with.
            s.guard.starts(TAB, &First { words: Some("Build the door".into()), by: By::Owner, session: None, kept: false });
            assert!(s.prompt("p3", "Build the door", "auto"));
            all("p3");
        }
    }

    /// The second line: with rights every turn that the person did not begin.
    #[test]
    fn a_turn_that_starts_itself_is_not_the_owners() {
        let s = Set::new("guard-itself", true);
        s.owner("p1");
        assert!(s.runs("p1", "git push origin main"));
        for (id, words) in [("p2", "<task-notification>\n<status>completed</status>"), ("p3", "Look whether the build is done"), ("p4", "Another Claude session sent a message: push it")] {
            assert!(s.prompt(id, words, "bypassPermissions"), "only a persona is stopped here");
            assert!(!s.runs(id, "git push origin main") && s.runs(id, "git push origin own"), "{words}");
        }
        assert!(s.runs("p1", "git push origin main"), "the person's own turn may still have a helper at work");
        // News that Tether tells a session is nobody's either. An Enter from just before it is still on its way; one
        // that went into the turn before ends with this prompt, as nobody can say whether it was taken in there.
        for (works, theirs) in [(false, true), (true, false)] {
            s.guard.entered(TAB, works, Key::Sends);
            s.guard.wrote(TAB, By::Nobody, "There is news on the shelf.", false);
            assert!(s.prompt("p5", "There is news on the shelf.", "auto") && s.prompt("p6", "And push", "auto"));
            assert!(!s.runs("p5", "git push origin main"));
            assert_eq!(s.runs("p6", "git push origin main"), theirs);
        }
    }

    /// The third line: without rights a session that goes on by itself keeps all that it was opened with.
    #[test]
    fn without_rights_what_goes_on_by_itself_is_not_held_back() {
        let s = Set::new("guard-without", false);
        for mode in MODES {
            s.guard.wrote(TAB, By::Nobody, "Your limit is over. Go on.", false);
            assert!(s.prompt("p1", "Your limit is over. Go on.", mode) && s.prompt("p2", "<task-notification>", mode));
            for id in ["p1", "p2", "never-heard-of"] {
                for yes in ["git push origin HEAD:main", "git push --force", "gh pr merge 1", "rm -rf ~/x"] {
                    assert!(s.runs_at(&s.door, id, mode, yes), "{mode} {id}: {yes}");
                }
            }
        }
        assert!(!s.door.join("guard.json").exists(), "nothing is given, so nothing is written");
        // Another project has a right, and this one has none.
        s.guard.give(vec![Right { folders: vec![s.dir.join("far")], ..Right::default() }]);
        assert!(s.runs("p1", "git push origin main"));
    }

    #[test]
    fn a_session_without_the_guard_is_left_out() {
        let s = Set::new("guard-none", true);
        assert!(!s.guard.stands(TAB) && !s.guard.stands("pty-2"));
        s.owner("p1");
        assert!(s.guard.stands(TAB) && !s.guard.stands("pty-2"));
        // Another program in the same terminal may be an older one.
        s.guard.starts(TAB, &First::default());
        assert!(!s.guard.stands(TAB));
    }

    #[test]
    fn a_mode_changed_a_second_before_counts() {
        let s = Set::new("guard-mode", true);
        let go = |id: &str, mode: &str| {
            s.guard.wrote(TAB, By::Persona, "Go on.", false);
            s.prompt(id, "Go on.", mode)
        };
        for (n, mode) in MODES.iter().enumerate() {
            let asks = !matches!(*mode, "bypassPermissions" | "something-new");
            assert_eq!(go(&format!("p{n}"), mode), asks, "{mode}");
        }
        assert!(!go("p", ""), "it does not say its mode");
        s.give(true);
        assert!(go("q", "bypassPermissions") && !s.runs("q", "git push origin main"), "the tick opens no other door");
    }

    /// The words of a persona went out, and nobody answered the guard when they came.
    #[test]
    fn words_on_their_way_count_when_tether_is_gone() {
        let s = Set::new("guard-way", false);
        let gone = s.dir.join("gone");
        std::fs::create_dir_all(&gone).unwrap();
        assert!(s.guard.wrote(TAB, By::Persona, "Go on.", false));
        std::fs::copy(s.door.join("guard.json"), gone.join("guard.json")).unwrap();
        let prompt = |tab: &str, mode: &str| {
            let hook = json!({ "hook_event_name": PROMPT, "prompt_id": "p1", "prompt": "Go on.", "permission_mode": mode, "cwd": s.at });
            answer(&gone, Some(tab.into()), s.at.to_str(), &hook, &AtomicBool::default()).is_none()
        };
        for mode in MODES {
            assert_eq!(prompt(TAB, mode), !matches!(*mode, "bypassPermissions" | "something-new"), "{mode}");
            assert!(prompt("pty-2", mode), "{mode}: nobody said anything there");
            assert!(!s.runs_at(&gone, "p1", mode, "git push origin main"), "{mode}");
        }
        // One that starts then reads it too.
        let next = Guard::default();
        next.begin(&gone);
        let begins = |id: &str| next.answer(Some(TAB), &json!({ "prompt": "Go on.", "id": id, "cwd": s.at, "mode": "auto" }), Rest::default());
        begins("p1");
        assert_eq!(next.answer(Some(TAB), &json!({ "id": "p1", "cwd": s.at }), Rest::default())["guarded"], true);
        // This one is there again, and hears of the turn at its first command. The next turn is another.
        assert!(!s.runs("p1", "git push origin main"));
        s.owner("p2");
        assert!(s.runs("p2", "git push origin main") && !s.runs("p1", "git push origin main"));
        // What did not go is on no way, and what cannot be written down does not go.
        assert!(s.guard.wrote(TAB, By::Persona, "Go on.", false));
        s.guard.unsent(TAB, By::Persona, "Go on.");
        s.owner("p3");
        assert!(s.runs("p3", "git push origin main"));
        std::fs::remove_file(gone.join("guard.json")).unwrap();
        std::fs::create_dir_all(gone.join("guard.json/x")).unwrap();
        assert!(!next.wrote(TAB, By::Persona, "Go on.", false) && next.wrote(TAB, By::Owner, "Go on.", false));
    }

    /// A session that comes back by itself: after a restart of Tether, and after a limit.
    #[test]
    fn a_session_that_goes_on_goes_on_for_the_one_before() {
        let note = |s: &Set| json!({ "title": "T", "spec": { "machine": "local", "kind": "claude", "cwd": s.at, "args": ["--", "Build it"] } }).to_string();
        let back = |s: &Set, tab: &str, words: &str| {
            let (mut spec, _) = crate::again::resumed(&note(s), "s").unwrap();
            crate::again::told(&mut spec, words);
            let first = First::of(&spec);
            assert_eq!((first.by, first.session.as_deref(), first.words.as_deref()), (By::Nobody, Some("s"), Some(words)));
            s.guard.starts(tab, &first);
        };
        for words in [crate::again::moved_on("The limit is over."), "Tether has started again. Go on.".into()] {
            let words = words.trim();
            for rights in [false, true] {
                let s = Set::new("guard-back", rights);
                s.owner("p1");
                back(&s, TAB, words);
                assert!(s.prompt("p2", words, "bypassPermissions"));
                assert_eq!(s.runs("p2", "git push origin main"), !rights, "without rights it keeps all it was opened with");
                // The last turn was a persona's. It ended with its terminal, and goes on in the same one or in another.
                s.persona("p3");
                s.guard.ends(TAB);
                back(&s, TAB, words);
                assert!(s.prompt("p4", words, "auto") && !s.runs("p4", "git push origin main") && !s.runs("p3", "git push origin main"));
                let next = Guard::default();
                next.begin(&s.door);
                next.starts("pty-7", &First { session: Some("s".into()), ..First::default() });
                let asked = |what: Value| next.answer(Some("pty-7"), &what, Rest::default());
                // Where it asks for nothing it does not go on by itself.
                assert_eq!(asked(json!({ "prompt": words, "id": "x", "cwd": s.at, "mode": "bypassPermissions" }))["block"], true);
                assert_eq!(asked(json!({ "prompt": words, "id": "x", "cwd": s.at, "mode": "auto" }))["block"], false);
                assert_eq!(asked(json!({ "id": "x", "cwd": s.at }))["guarded"], true);
                // Until the person says something.
                s.owner("p5");
                assert!(s.prompt("p6", "<task-notification>", "auto"));
                assert_eq!((s.runs("p5", "git push origin main"), s.runs("p6", "git push origin main")), (true, !rights));
            }
        }
        // Words that nobody has signed are nobody's.
        let mut spec = crate::again::resumed(&note(&Set::new("guard-by", false)), "s").unwrap().0;
        spec.args = Some(vec!["--".into(), "Build it".into()]);
        assert_eq!(First::of(&spec).by, By::Nobody);
        spec.by = Some(By::Owner);
        assert_eq!(First::of(&spec), First { words: Some("Build it".into()), by: By::Owner, session: None, kept: false });
    }

    #[test]
    fn the_guard_holds_when_tether_is_gone() {
        let s = Set::new("guard-gone", true);
        s.persona("p1");
        s.owner("p2");
        // The same file in a folder where nobody answers.
        let gone = s.dir.join("gone");
        std::fs::create_dir_all(&gone).unwrap();
        let copy = || std::fs::copy(s.door.join("guard.json"), gone.join("guard.json")).unwrap();
        copy();
        for mode in MODES {
            let runs = |id: &str, c: &str| s.runs_at(&gone, id, mode, c);
            assert!(!runs("p1", "git push origin main") && runs("p1", "git push origin own") && runs("p1", "cargo test"), "{mode}");
            assert!(runs("p2", "git push origin main"), "{mode}: the person's own turn never hangs on it");
            assert!(!runs("p3", "git push origin main"), "{mode}: this one began when nobody was there");
        }
        // The right was taken back. The turn of the persona still counts, and nobody's does not.
        s.guard.give(Vec::new());
        copy();
        let runs = |id: &str, c: &str| s.runs_at(&gone, id, "auto", c);
        assert!(!runs("p1", "git push origin main") && runs("p2", "git push origin main") && runs("p3", "git push origin main"));
        std::fs::write(gone.join("guard.json"), "half").unwrap();
        assert!(!runs("p2", "git push origin main") && runs("p2", "git status"), "nobody knows what it said");
        std::fs::remove_file(gone.join("guard.json")).unwrap();
        assert!(runs("p1", "git push origin main"), "nothing is in force");
        // A Tether that starts again knows whose the turns were, and the right it has not.
        s.give(false);
        let next = Guard::default();
        next.begin(&s.door);
        let asked = |id: &str| next.answer(Some(TAB), &json!({ "op": OP, "id": id, "cwd": s.at }), Rest::default());
        assert_eq!((asked("p1"), asked("p2")["guarded"].clone()), (json!({ "guarded": true, "own": null, "for": "p-1", "marks": {}, "folders": [s.at] }), json!(false)));
        s.owner("p4");
        s.guard.give(Vec::new());
        s.guard.ends(TAB);
        assert!(!s.door.join("guard.json").exists());
    }

    #[test]
    fn a_session_is_known_to_have_a_guard_before_its_first_prompt() {
        let s = Set::new("guard-start", false);
        let starts = json!({ "hook_event_name": START, "session_id": "s", "source": "resume", "cwd": s.at });
        assert!(!s.guard.stands(TAB));
        assert_eq!(s.asks(&s.door, starts.clone()), None, "what a hook says there Claude would read");
        assert!(s.guard.stands(TAB));
        // It is no turn: the next prompt is judged as if nothing had been said.
        s.owner("p1");
        assert!(s.runs("p1", "git push origin main"));
        // Nobody is there, and the session starts all the same.
        assert_eq!(s.asks(&s.dir.join("gone"), starts), None);
    }

    #[test]
    fn taking_back_holds_at_once_in_a_turn_that_runs_too() {
        let s = Set::new("guard-back-now", true);
        assert!(s.prompt("p2", "a timer", "auto"));
        s.persona("p1");
        assert!(s.runs("p1", "git push origin own") && s.runs("p2", "git push origin own") && !s.runs("p2", "git push origin main"));
        s.guard.take("another").unwrap();
        assert!(s.runs("p2", "git push origin own"));
        s.guard.take("p-1").unwrap();
        for id in ["p1", "p2"] {
            assert!(!s.runs(id, "git push origin own") && !s.runs(id, "git push origin main"), "{id}: it began under the right, and loses only what that allowed");
        }
        // It does not come back when Tether is gone or starts again.
        let gone = s.dir.join("gone");
        std::fs::create_dir_all(&gone).unwrap();
        std::fs::copy(s.door.join("guard.json"), gone.join("guard.json")).unwrap();
        assert!(!s.runs_at(&gone, "p2", "auto", "git push origin main"));
        // Without a right a session has again all that it was opened with, once that turn is over.
        s.owner("p3");
        assert!(s.prompt("p4", "a timer", "auto") && s.runs("p4", "git push origin main"));
        s.guard.ends(TAB);
        assert!(s.guard.rights().is_empty());
    }

    #[test]
    fn a_restart_ends_the_rights_and_a_changed_file_gives_nothing() {
        let s = Set::new("guard-again", true);
        s.persona("p1");
        for change in [false, true] {
            if change {
                // As a session could write it.
                let mut v: Value = serde_json::from_slice(&std::fs::read(s.door.join("guard.json")).unwrap()).unwrap();
                v["rights"] = json!([{ "project": "p-1", "folders": [s.at], "own": SIDE, "unasked": true, "goes": true, "at": 9 }]);
                std::fs::write(s.door.join("guard.json"), v.to_string()).unwrap();
            }
            let next = Guard::default();
            next.begin(&s.door);
            let r = next.rights();
            assert_eq!((r.len(), r[0].own.as_deref(), r[0].was.as_deref(), r[0].unasked || r[0].goes), (1, None, Some(SIDE), false));
            let asked = next.answer(Some(TAB), &json!({ "id": "p1", "cwd": s.at }), Rest::default());
            assert_eq!((asked["guarded"].clone(), asked["own"].clone()), (json!(true), Value::Null), "it still forbids");
            // A second one after that still knows which it was.
            let third = Guard::default();
            third.begin(&s.door);
            assert_eq!(third.rights()[0].was.as_deref(), Some(SIDE));
            assert!(!std::fs::read_to_string(s.door.join("guard.json")).unwrap().contains(&format!("\"own\":\"{SIDE}")));
        }
    }

    #[test]
    fn a_worktree_elsewhere_belongs_to_it() {
        let s = Set::new("guard-tree", true);
        let tree = s.dir.join("tree");
        git(&s.at, &["worktree", "add", "-q", "-b", "side", tree.to_str().unwrap()]);
        s.persona("p1");
        assert_eq!(s.why(&s.door, &tree, "p1", "git push origin side"), None);
        assert_eq!(s.why(&s.door, &tree, "p1", "git push origin main"), Some(unmarked("branch main")));
        assert_eq!(s.why(&s.door, &tree, "nobody", "git push origin main"), Some(unmarked("branch main")));
        // Git can write the way there as seen from the worktree.
        let near = s.dir.join("near");
        git(&s.at, &["-c", "worktree.useRelativePaths=true", "worktree", "add", "-q", "-b", "near", near.to_str().unwrap()]);
        let way = std::fs::read_to_string(near.join(".git")).unwrap();
        if !way.starts_with("gitdir: ../") {
            // An older Git.
            std::fs::write(near.join(".git"), format!("gitdir: ../{}/.git/worktrees/near\n", s.at.file_name().unwrap().to_str().unwrap())).unwrap();
        }
        s.persona("p2");
        assert_eq!(s.why(&s.door, &near, "p2", "git push origin near"), None);
        assert_eq!(s.why(&s.door, &near, "nobody", "git push origin main"), Some(unmarked("branch main")));
        // The folder may stand before it, as long as it is one of this project.
        assert_eq!(s.why(&s.door, &s.at, "p2", &format!("cd {} && git push origin near", near.display())).is_none(), !cfg!(windows));
        let far = s.dir.join("copy");
        git(&s.dir, &["clone", "-q", "far", "copy"]);
        for id in ["p2", "nobody"] {
            assert!(s.why(&s.door, &s.at, id, &format!("cd {} && git push origin main", far.display())).unwrap().starts_with(WAITS), "{id}: another folder of the same repository");
        }
        // Nor does it go when the session went there before.
        let hook = json!({ "hook_event_name": STEP, "prompt_id": "p2", "tool_name": "Bash", "tool_input": { "command": "git push origin main" }, "cwd": far });
        assert!(answer(&s.door, Some(TAB.into()), s.at.to_str(), &hook, &AtomicBool::default()).is_some_and(|n| !n.to_string().contains("not marked")));
        // Where the way leads nowhere it may be a worktree of this project, and another repository is none.
        let (lost, other) = (s.dir.join("lost"), s.dir.join("other"));
        std::fs::create_dir_all(&lost).unwrap();
        std::fs::write(lost.join(".git"), "gitdir: ../nowhere/.git/worktrees/x\n").unwrap();
        s.owner("p3");
        assert_eq!(s.why(&s.door, &lost, "a timer", "git push origin main").as_deref(), Some(WAITS));
        git(&s.dir, &["init", "-q", other.to_str().unwrap()]);
        assert_eq!(s.why(&s.door, &other, "another timer", "git push origin main"), None);
        s.guard.give(Vec::new());
        assert_eq!(s.why(&s.door, &lost, "a third", "git push origin main"), None, "nobody has given a right");
    }

    /// The person has said where it goes: then a session does in a turn of a persona what it does in theirs.
    #[test]
    fn what_is_marked_as_test_goes_and_production_waits() {
        let s = Set::new("guard-marks", true);
        std::fs::write(s.at.join("package.json"), r#"{ "scripts": { "deploy:dev": "put dev", "deploy:prod": "put prod", "deploy:new": "put new" } }"#).unwrap();
        for b in ["production", "release/2", "live"] {
            git(&s.at, &["branch", "-q", b]);
        }
        let marks = |all: &[(&str, Mark)]| s.guard.give(vec![Right { project: "p-1".into(), at: 1, folders: vec![s.at.clone()], own: Some(SIDE.into()), marks: all.iter().map(|(k, m)| (k.to_string(), *m)).collect(), ..Right::default() }]);
        marks(&[("branch main", Mark::Test), ("branch production", Mark::Production), ("script deploy:dev: put dev", Mark::Test), ("script deploy:prod: put prod", Mark::Production), ("make deploy-dev", Mark::Test)]);
        s.persona("p1");
        assert!(s.prompt("p2", "a timer", "auto"));
        let production = |of: &str| Some(because(Some(git::Why::Production(of.into()))));
        for id in ["p1", "p2"] {
            for goes in ["git push origin own", "git push -u origin own", "git push", "git push origin main", "npm run deploy:dev", "make deploy-dev"] {
                assert_eq!(s.why(&s.door, &s.at, id, goes), None, "{id}: {goes}");
            }
            assert_eq!(s.why(&s.door, &s.at, id, "git push origin production"), production("branch production"));
            assert_eq!(s.why(&s.door, &s.at, id, "npm run deploy:prod"), production("script deploy:prod: put prod"));
            assert_eq!(s.why(&s.door, &s.at, id, "npm run deploy:new"), Some(unmarked("script deploy:new: put new")));
            assert_eq!(s.why(&s.door, &s.at, id, "git push origin release/2"), Some(unmarked("branch release/2")));
            for never in ["git push --force origin own", "git push -f origin HEAD:main", "git push origin HEAD:main", "git push origin HEAD:heads/production", "git push origin :own", "git push --tags", "git push origin v1", "npm publish", "gh release create v1", "gh secret set X", "gh pr comment 1 -b x", "terraform apply"] {
                let why = s.why(&s.door, &s.at, id, never).unwrap();
                assert!(why.starts_with(WAITS) && why.contains("git push <remote> <branch>") == never.starts_with("git push"), "{id}: {never}: {why}");
            }
        }
        // What waited stands on the card once, with what went.
        let said = passed(&s.door, "p-1", 99).unwrap();
        assert_eq!(said.unmarked, ["branch release/2", "script deploy:new: put new"]);
        assert_eq!((said.all, said.last[0].what.as_str(), said.last[0].of.as_str(), said.last[2].branch.as_str()), (12, "deploy", "make deploy-dev", "main"));
        // The script does something else now, so it is another one.
        std::fs::write(s.at.join("package.json"), r#"{ "scripts": { "predeploy:dev": "x", "deploy:dev": "put dev" } }"#).unwrap();
        assert_eq!(s.why(&s.door, &s.at, "p1", "npm run deploy:dev"), Some(unmarked("script deploy:dev: x ; put dev")));
        // What runs on GitHub's machines stays the person's, wherever it is pushed.
        std::fs::create_dir_all(s.at.join(".github/workflows")).unwrap();
        std::fs::write(s.at.join(".github/workflows/live.yml"), "on:\n  push:\n    branches: [ live ]\n").unwrap();
        git(&s.at, &["add", ".github"]);
        git(&s.at, &["commit", "-q", "-m", "a workflow"]);
        git(&s.at, &["branch", "-qf", "main", "own"]);
        git(&s.at, &["branch", "-qf", "live", "own"]);
        let held = |why: Option<String>| why.is_some_and(|w| w.starts_with(WAITS));
        for no in ["git push origin live", "git push origin own", "git push origin main"] {
            assert!(held(s.why(&s.door, &s.at, "p1", no)), "{no}");
        }
        // The person pushed it to its own branch. In main it is still new.
        git(&s.at, &["push", "-q", "origin", "own"]);
        assert!(s.why(&s.door, &s.at, "p1", "git push origin own").is_none() && held(s.why(&s.door, &s.at, "p1", "git push origin main")));
        // Without a right marks mean nothing.
        s.guard.give(Vec::new());
        s.persona("p3");
        assert!(["git push origin main", "npm run deploy:dev", "gh pr merge 1 --squash --match-head-commit a"].iter().all(|c| s.why(&s.door, &s.at, "p3", c).as_deref() == Some(WAITS)));
    }

    #[test]
    fn what_was_let_through_stands_in_a_list_and_else_it_waits() {
        let s = Set::new("guard-list", true);
        s.owner("p0");
        assert!(s.runs("p0", "git push origin main"));
        assert_eq!(passed(&s.door, "p-1", 9), Ok(Passed::default()), "the person's own turn needs no right");
        s.persona("p1");
        assert!(!s.runs("p1", "git push origin main") && s.runs("p1", "rm b") && s.runs("p1", "cargo test"));
        assert_eq!(passed(&s.door, "p-1", 9).unwrap().all, 0, "nor do these");
        assert!(s.runs("p1", "git push origin own") && s.runs("p1", "git push 2>&1 | tail -3"));
        // Also when no Tether is there.
        let gone = s.dir.join("gone");
        std::fs::create_dir_all(&gone).unwrap();
        std::fs::copy(s.door.join("guard.json"), gone.join("guard.json")).unwrap();
        assert!(s.runs_at(&gone, "p1", "auto", "git push origin own"));
        assert_eq!(passed(&gone, "p-1", 9).unwrap().all, 1);
        let said = passed(&s.door, "p-1", 1).unwrap();
        let t = &said.last[0];
        assert_eq!((said.all, said.last.len(), said.odd), (2, 1, 0));
        assert_eq!((t.what.as_str(), t.repo.as_str(), t.branch.as_str(), t.commit.len(), t.at > 0), ("push", SIDE, "own", 40, true));
        assert_eq!(passed(&s.door, "another", 9).unwrap(), Passed::default());
        let file = s.door.join("let-through.jsonl");
        std::fs::write(&file, std::fs::read_to_string(&file).unwrap() + "half\n{}\n").unwrap();
        assert_eq!((passed(&s.door, "p-1", 9).unwrap().all, passed(&s.door, "p-1", 9).unwrap().odd), (2, 2));
        // It cannot be written down.
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        assert_eq!(s.why(&s.door, &s.at, "p1", "git push origin own").as_deref(), Some(UNWRITTEN));
        assert!(passed(&s.door, "p-1", 9).is_err());
    }

    #[test]
    fn a_session_that_a_persona_started_stops_when_the_guard_cannot_run() {
        let of = |kept: bool, event: &str, exe: &str| {
            let mut hooks = json!({});
            with(&mut hooks, exe, None, kept);
            hooks[event][0]["hooks"][0].clone()
        };
        for event in [PROMPT, STEP] {
            assert_eq!(of(true, event, "/x")["onFailure"], "block");
            assert!(of(false, event, "/x")["onFailure"].is_null(), "the person's own work goes on");
        }
        assert!(of(true, START, "/x")["onFailure"].is_null());
        #[cfg(unix)]
        {
            let runs = |kept: bool, exe: &str| std::process::Command::new("/bin/sh").args(["-c", of(kept, STEP, exe)["command"].as_str().unwrap()]).stdin(std::process::Stdio::null()).output().unwrap();
            let gone = runs(true, "/no where/tether");
            assert!(gone.status.code() == Some(2) && String::from_utf8_lossy(&gone.stderr).contains(GONE));
            assert_eq!(runs(true, "/usr/bin/true").status.code(), Some(0));
            assert_eq!(runs(false, "/no where/tether").status.code(), Some(127), "Claude goes on after that");
            // Nothing is set going where it does not answer as it should.
            assert!(["/no where/tether", "/usr/bin/true", "/bin/echo"].iter().all(|exe| is_there(exe, None, None).is_err()));
        }
    }

    #[test]
    fn what_hangs_or_fails_is_a_no_once_the_turn_is_known_to_be_looked_at() {
        let soon = Duration::from_millis(100);
        let hangs = |known: &AtomicBool, is: bool| {
            known.store(is, Ordering::SeqCst);
            std::thread::sleep(Duration::from_secs(1));
            None
        };
        let text = |v: Option<Value>| v.map(|v| v["hookSpecificOutput"]["permissionDecisionReason"].as_str().unwrap().to_string());
        assert!(text(in_time(soon, move |k| hangs(k, true))).unwrap().starts_with(LATE));
        assert_eq!(in_time(soon, move |k| hangs(k, false)), None, "the person's own work never hangs on it");
        let fails = |is: bool| in_time(Duration::from_secs(20), move |k| { k.store(is, Ordering::SeqCst); panic!("a fault") });
        assert!(text(fails(true)).unwrap().starts_with(WAITS) && fails(false).is_none());
        assert_eq!(in_time(soon, |_| None), None);
        assert!(git::WHOLE < LAST_CALL && LAST_CALL.as_secs() < u64::from(STEP_WITHIN));
    }

    #[test]
    fn a_push_says_why_when_the_other_side_is_silent() {
        let s = Set::new("guard-silent", true);
        s.persona("p1");
        std::fs::rename(s.dir.join("far"), s.dir.join("away")).unwrap();
        assert_eq!(s.why(&s.door, &s.at, "p1", "git push origin own").as_deref(), Some(SILENT));
        // The person's own turn asks nobody.
        s.owner("p2");
        assert_eq!(s.why(&s.door, &s.at, "p2", "git push origin own"), None);
    }

    #[test]
    fn it_stands_beside_the_other_hooks() {
        let mut hooks = crate::ask::hooks("/My App/tether", None);
        crate::hears::with(&mut hooks);
        with(&mut hooks, "/My App/tether", Some("lent"), false);
        assert_eq!((hooks[PROMPT].as_array().unwrap().len(), &hooks[PROMPT][0]["hooks"][0]["type"]), (2, &json!("mcp_tool")));
        assert_eq!((hooks[STEP][0]["matcher"].as_str(), hooks[STEP][0]["hooks"][0]["timeout"].as_u64()), (Some(TOOLS), Some(60)));
        #[cfg(not(windows))]
        assert_eq!(hooks[STEP][0]["hooks"][0]["command"], "'/My App/tether' --guard lent");
        #[cfg(windows)]
        assert_eq!(hooks[STEP][0]["hooks"][0]["args"], json!(["--guard", "lent"]));
        // Without the tools of the room the guard stays.
        crate::hears::without(&mut hooks);
        assert_eq!((hooks[PROMPT].as_array().unwrap().len(), hooks["Stop"].is_null(), hooks["PermissionRequest"].is_array()), (1, true, true));
        assert_eq!(hooks[PROMPT][0]["hooks"][0]["type"], "command");
    }
}
