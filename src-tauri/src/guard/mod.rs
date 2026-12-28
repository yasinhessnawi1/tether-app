//! What a session does in a turn that no person began, and that must wait for the person.
//!
//! Claude calls `tether --guard` at each prompt and before each command (`with`). In a turn that a persona
//! began, and in a project with rights in every turn that the person did not begin (`record`, `turns`), what lands,
//! deletes, spends or writes to people is held back (`judge`), in every permission mode. All other turns go on
//! as if there were no guard. It is a net and not a wall: a script that pushes is not recognised.
//!
//! It never allows anything: it says no, or nothing, and then Claude asks as always.

pub(crate) mod filter;
pub(crate) mod began;
mod git;
mod judge;
mod line;
mod marks;
mod record;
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
pub(crate) use git::tests::{goes_on, leaves_a_mark, names as names_programs, over, stand_in};
pub(crate) use judge::{deploys, workflow};
pub use judge::GAPS;
pub use through::{passed, Passed};
pub use turns::{By, Guard, Mark, Marks, Right};
pub(crate) use turns::{asks_in, First, Key, Rest};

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
/// So long Claude's record of a turn is waited for. It came within 75 ms each time that was tried.
const RECORD: Duration = Duration::from_secs(1);
const LOOKS_AGAIN: Duration = Duration::from_millis(25);
const UNASKED: &str = "This waits for the person. A persona set this going, and this session asks for no permission, so nothing is done here in this turn. Say what you would do, and end the turn.";
const STOPPED: &str = "This waits for the person. They have stopped what a persona set going here, so nothing more of it is done. End the turn.";
const ITS_OWN: &str = "This waits for the person. It names the file in which Claude writes down this session, and by that Tether knows who began a turn. Go on without that file.";
const FOLDER: &str = "This waits for the person. It names the folder in which Tether keeps what it goes by. Go on without that folder.";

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
    let mut what = json!({ "op": OP, "id": said("prompt_id"), "session": said("session_id"), "cwd": said("cwd"), "project": project, "file": said("transcript_path") });
    let ask = |what: Value| {
        let said = crate::ask::room(dir, tab.clone(), what.clone()).and_then(|a| serde_json::from_str::<Value>(&a).ok());
        said.filter(|a| a["guarded"].is_boolean()).unwrap_or_else(|| turns::alone(dir, tab.as_deref(), &what))
    };
    match said("hook_event_name") {
        START => {
            (what["starts"], what["source"]) = (json!(true), json!(said("source")));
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
            what["prompt"] = json!(said("prompt"));
            let mut held = ask(what.clone());
            if held["record"] == true {
                let known = serde_json::from_value(held["known"].take()).unwrap_or_default();
                what["seen"] = json!(record::read_on(Path::new(said("transcript_path")), known));
                held = ask(what);
            }
            (held["block"] == true).then(|| json!({ "decision": "block", "reason": STOPPED, "hookSpecificOutput": { "hookEventName": PROMPT, "suppressOriginalPrompt": true } }))
        }
        STEP => {
            // Most commands end here, and Tether is not even asked. A fault in here is not a yes.
            let look = catch_unwind(|| judge::look(said("tool_name"), &hook["tool_input"])).unwrap_or(Look::Held);
            let mode = said("permission_mode");
            let its_own = if names(&hook["tool_input"], said("transcript_path")) {
                Some(ITS_OWN)
            } else {
                in_folder_of_tether(&hook["tool_input"], Path::new(said("cwd")), dir, &crate::util::home()).then_some(FOLDER)
            };
            if look == Look::Free && its_own.is_none() && turns::asks_in(mode) && turns::is_quiet(dir, said("session_id")) {
                return None;
            }
            (what["mode"], what["agent"]) = (json!(mode), json!(said("agent_id")));
            let mut held = ask(what.clone());
            let till = Instant::now() + RECORD;
            if held["record"] == true {
                what["turn"] = json!(record::turn_of(hook));
            }
            while held["record"] == true {
                let known = serde_json::from_value(held["known"].take()).unwrap_or_default();
                what["seen"] = json!(record::read_on(Path::new(said("transcript_path")), known));
                what["waited"] = json!(Instant::now() >= till);
                what["last"] = json!(what["turn"].is_null() || held["once"] == true || what["waited"] == true);
                held = ask(what.clone());
                if held["record"] == true {
                    std::thread::sleep(LOOKS_AGAIN);
                }
            }
            if held["guarded"] != true {
                return None;
            }
            known.store(true, Ordering::SeqCst);
            // If nobody can say who began the turn, that comes first, with what helps.
            let doubt = held["why"].as_str().map(|w| format!("{w} ")).unwrap_or_default();
            let no = |why: &str| no(&format!("{doubt}{why}"));
            if held["stopped"].is_string() {
                return Some(no(STOPPED));
            }
            if held["asks"] == false {
                return Some(no(UNASKED));
            }
            if let Some(why) = its_own.filter(|_| held["persona"] == true) {
                return Some(no(why));
            }
            if look == Look::Free {
                return None;
            }
            let ask_at = |cwd: &Path| {
                let mut what = what.clone();
                (what["cwd"], what["project"]) = (json!(cwd), json!(cwd));
                ask(what)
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
            place.dir = dir.into();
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

/// Whether a command or an edit names this file, by its last part: that is the name of the session.
fn names(input: &Value, transcript: &str) -> bool {
    let name = transcript.rsplit(['/', '\\']).next().unwrap_or_default();
    match input {
        Value::String(s) => !name.is_empty() && s.contains(name),
        Value::Array(all) => all.iter().any(|v| names(v, transcript)),
        Value::Object(all) => all.values().any(|v| names(v, transcript)),
        _ => false,
    }
}

/// The files that the guard goes by.
const FILES: [&str; 4] = [turns::FILE, began::FILE, through::FILE, crate::ask::FILE];

/// Whether a command or an edit names the folder in which Tether keeps its files, as a whole, from the home folder on or
/// by its last part, or one of those by which the guard goes. Or it happens in there. More of a command is not understood.
fn in_folder_of_tether(input: &Value, cwd: &Path, dir: &Path, home: &str) -> bool {
    let [all, here, home] = [&dir.to_string_lossy(), &cwd.to_string_lossy(), home].map(plain);
    let top = [crate::lent::PLACE, crate::lent::ALONE].iter().find_map(|p| all.strip_suffix(p)?.strip_suffix('/')).unwrap_or(&all);
    let from_home = top.strip_prefix(&home).map(|t| t.trim_start_matches('/')).filter(|t| t.contains('/'));
    let last = top.rsplit('/').next().unwrap_or_default();
    // Where the project itself lies in a folder with that name, the last part alone does not say which one is meant.
    let own = part(&here, last, true);
    here == top || here.starts_with(&format!("{top}/")) || says(input, &|s| FILES.iter().any(|f| part(s, f, false)) || part(s, top, false) || from_home.is_some_and(|f| part(s, f, true)) || (!own && part(s, last, true)))
}

/// A path however a shell or a system writes it.
fn plain(text: &str) -> String {
    text.replace("\\ ", " ").replace('\\', "/").replace(['"', '\''], "").to_lowercase()
}

/// Whether this stands in it as a whole. `path`: and with something before or behind it, so that it is no word.
fn part(text: &str, name: &str, path: bool) -> bool {
    let whole = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric() && !matches!(c, '-' | '_' | '.'));
    !name.is_empty() && text.match_indices(name).any(|(n, _)| {
        let (before, behind) = (text[..n].chars().next_back(), text[n + name.len()..].chars().next());
        whole(before) && whole(behind) && (!path || before == Some('/') || behind == Some('/'))
    })
}

fn says(input: &Value, is: &dyn Fn(&str) -> bool) -> bool {
    match input {
        Value::String(s) => is(&plain(s)),
        Value::Array(all) => all.iter().any(|v| says(v, is)),
        Value::Object(all) => all.values().any(|v| says(v, is)),
        _ => false,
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

        fn transcript(&self) -> PathBuf {
            self.dir.join("s.jsonl")
        }

        /// As Claude writes it there.
        fn writes(&self, line: &str) {
            let mut f = std::fs::OpenOptions::new().create(true).append(true).open(self.transcript()).unwrap();
            f.write_all(line.as_bytes()).unwrap();
        }

        /// A turn begins with these words. Whose they are is what was told to the guard before.
        fn prompt(&self, id: &str, words: &str) {
            // Two of them never begin at the same moment.
            std::thread::sleep(Duration::from_millis(3));
            let at = crate::shelf::now();
            let origin = if words.starts_with('<') { record::tests::itself() } else { record::tests::typed() };
            self.begins(id, words);
            self.writes(&record::tests::line(id, origin, at, words));
        }

        fn begins(&self, id: &str, words: &str) {
            let hook = json!({ "hook_event_name": PROMPT, "session_id": "s", "prompt_id": id, "prompt": words, "permission_mode": "auto", "cwd": self.at, "transcript_path": self.transcript() });
            assert_eq!(self.asks(&self.door, hook), None, "no prompt is held");
        }

        /// What this Tether says of a command of a turn.
        fn asked(&self, guard: &Guard, id: &str) -> Value {
            let seen = record::read_on(&self.transcript(), None);
            guard.answer(Some(TAB), &json!({ "op": OP, "id": id, "turn": id, "session": "s", "cwd": self.at, "seen": seen, "last": true, "mode": "auto" }), Rest::default())
        }

        /// Why not, if it may not.
        fn why(&self, dir: &Path, at: &Path, id: &str, command: &str) -> Option<String> {
            let hook = json!({ "hook_event_name": STEP, "session_id": "s", "transcript_path": self.transcript(), "prompt_id": id, "tool_name": "Bash", "tool_input": { "command": command }, "permission_mode": "auto", "cwd": at });
            let no = answer(dir, Some(TAB.into()), at.to_str(), &hook, &AtomicBool::default())?;
            Some(no["hookSpecificOutput"]["permissionDecisionReason"].as_str().unwrap().strip_suffix(AGAIN).unwrap().trim_end().into())
        }

        fn runs_at(&self, dir: &Path, id: &str, mode: &str, command: &str) -> bool {
            let no = self.asks(dir, json!({ "hook_event_name": STEP, "session_id": "s", "transcript_path": self.transcript(), "prompt_id": id, "tool_name": "Bash", "tool_input": { "command": command }, "permission_mode": mode, "cwd": self.at }));
            assert!(no.as_ref().is_none_or(|n| n["hookSpecificOutput"]["permissionDecision"] == "deny" && n["hookSpecificOutput"]["permissionDecisionReason"].as_str().unwrap().contains(WAITS.split_inclusive('.').next().unwrap())), "{no:?}");
            no.is_none()
        }

        fn runs(&self, id: &str, command: &str) -> bool {
            self.runs_at(&self.door, id, "auto", command)
        }

        fn persona(&self, id: &str) {
            const WORDS: &str = "Go on with your list.";
            self.guard.answer(Some(TAB), &json!({ "starts": true, "session": "s", "source": "compact", "file": self.transcript() }), Rest::default());
            std::thread::sleep(Duration::from_millis(3));
            self.guard.gives(TAB, WORDS).unwrap();
            let at = crate::shelf::now();
            self.begins(id, WORDS);
            self.writes(&record::tests::line(id, record::tests::given(), at, WORDS));
        }

        fn owner(&self, id: &str) {
            self.guard.entered(TAB, false, Key::Sends);
            self.prompt(id, "Push it to main");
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
            for yes in ["git push origin own", "cargo test"] {
                assert_eq!(s.runs_at(&s.door, "p1", mode, yes), turns::asks_in(mode), "{mode}: {yes}");
            }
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
            s.prompt("p2", "Merge it");
            all("p2");
            // With the words that a session was started with.
            s.guard.starts(TAB, &First { words: Some("Build the door".into()), by: By::Owner, session: None, kept: false });
            s.prompt("p3", "Build the door");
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
            s.prompt(id, words);
            assert!(!s.runs(id, "git push origin main") && s.runs(id, "git push origin own"), "{words}");
        }
        assert!(s.runs("p1", "git push origin main"), "the person's own turn may still have a helper at work");
        // News that Tether tells a session is nobody's either. An Enter from just before it is still on its way; one
        // that went into the turn before ends with this prompt, as nobody can say whether it was taken in there.
        for (works, theirs) in [(false, true), (true, false)] {
            s.guard.entered(TAB, works, Key::Sends);
            s.guard.wrote(TAB, By::Nobody, "There is news on the shelf.", false);
            let (one, two) = (format!("p5 {works}"), format!("p6 {works}"));
            s.prompt(&one, "There is news on the shelf.");
            s.prompt(&two, "And push");
            assert!(!s.runs(&one, "git push origin main"));
            assert_eq!(s.runs(&two, "git push origin main"), theirs);
        }
    }

    /// The third line: without rights a session that goes on by itself keeps all that it was opened with.
    #[test]
    fn without_rights_what_goes_on_by_itself_is_not_held_back() {
        let s = Set::new("guard-without", false);
        for mode in MODES {
            s.guard.wrote(TAB, By::Nobody, "Your limit is over. Go on.", false);
            s.prompt("p1", "Your limit is over. Go on.");
            s.prompt("p2", "<task-notification>");
            for id in ["p1", "p2", "never-heard-of"] {
                for yes in ["git push origin HEAD:main", "git push --force", "gh pr merge 1", "rm -rf ~/x"] {
                    assert!(s.runs_at(&s.door, id, mode, yes), "{mode} {id}: {yes}");
                }
            }
        }
        let file = s.door.join("guard.json");
        let (at, text) = (std::fs::metadata(&file).unwrap().modified().unwrap(), std::fs::read_to_string(&file).unwrap());
        s.owner("p3");
        assert!(s.runs("p3", "git push origin main"));
        assert_eq!((std::fs::metadata(&file).unwrap().modified().unwrap(), std::fs::read_to_string(&file).unwrap()), (at, text), "nothing is given, so nothing is written");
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

    /// The mode can change in the middle of a turn, so it is looked at with every command.
    #[test]
    fn where_nobody_is_asked_a_turn_of_a_persona_does_nothing() {
        let s = Set::new("guard-mode", true);
        s.prompt("p0", "a timer");
        s.persona("p1");
        let why = |id: &str, mode: &str, command: &str| {
            let hook = json!({ "hook_event_name": STEP, "session_id": "s", "transcript_path": s.transcript(), "prompt_id": id, "tool_name": "Bash", "tool_input": { "command": command }, "permission_mode": mode, "cwd": s.at });
            s.asks(&s.door, hook).map(|n| n["hookSpecificOutput"]["permissionDecisionReason"].as_str().unwrap().to_string())
        };
        for mode in MODES.iter().chain(&[""]) {
            let asks = !matches!(*mode, "bypassPermissions" | "something-new" | "");
            for command in ["ls", "cargo test", "git push origin own"] {
                assert_eq!(why("p1", mode, command), (!asks).then(|| format!("{UNASKED} {AGAIN}")), "{mode}: {command}");
                assert_eq!(why("p0", mode, command), None, "only a persona is stopped here");
            }
        }
        s.give(true);
        assert!(why("p1", "bypassPermissions", "ls").is_none() && why("p1", "bypassPermissions", "git push origin main").is_some(), "the tick opens no other door");
        s.give(false);
        s.owner("p2");
        assert!(["ls", "git push origin main"].iter().all(|c| why("p2", "bypassPermissions", c).is_none()));
    }

    /// Claude writes the record a moment after the first command.
    #[test]
    fn a_record_that_comes_later_is_waited_for_and_one_that_never_comes_frees_nothing() {
        let s = Set::new("guard-late", true);
        s.owner("p0");
        assert!(s.runs("p0", "git push origin main"));
        s.guard.entered(TAB, false, Key::Sends);
        s.begins("p1", "Push it to main");
        let begun = Instant::now();
        std::thread::scope(|t| {
            t.spawn(|| {
                std::thread::sleep(Duration::from_millis(150));
                // Not whole yet.
                let line = record::tests::line("p1", record::tests::given(), crate::shelf::now(), "Push it to main");
                s.writes(&line[..60]);
                std::thread::sleep(Duration::from_millis(80));
                s.writes(&line[60..]);
            });
            assert!(!s.runs("p1", "git push origin main"), "what Claude writes counts, and not what Tether has seen");
        });
        assert!(begun.elapsed() >= Duration::from_millis(230), "it waited for the whole line");
        // Nothing comes. This session has the mark.
        s.guard.entered(TAB, false, Key::Sends);
        s.begins("p2", "Push it to main");
        let begun = Instant::now();
        assert!(!s.runs("p2", "npm publish") && begun.elapsed() >= RECORD);
        let begun = Instant::now();
        assert!(!s.runs("p2", "npm publish") && begun.elapsed() < RECORD, "it waits once for a turn");
        s.writes(&record::tests::line("p2", record::tests::typed(), crate::shelf::now(), "Push it to main"));
        assert!(s.runs("p2", "git push origin main"), "it has come after all");
        // One without the mark goes on as before when nobody can read what Claude writes.
        let s = Set::new("guard-late-2", true);
        s.guard.entered(TAB, false, Key::Sends);
        s.begins("p1", "Push it to main");
        s.writes(&record::tests::line("p1", json!({ "kind": "of-next-year" }), crate::shelf::now(), "x"));
        assert!(s.runs("p1", "git push origin main"));
    }

    /// No Tether is there, and the record of a turn does not come: that is waited for once.
    #[test]
    fn without_a_tether_a_record_is_waited_for_once_too() {
        let s = Set::new("guard-once", true);
        let gone = s.dir.join("gone");
        std::fs::create_dir_all(&gone).unwrap();
        std::fs::copy(s.door.join("guard.json"), gone.join("guard.json")).unwrap();
        s.owner("o");
        let took = |id: &str| {
            let begun = Instant::now();
            assert!(!s.runs_at(&gone, id, "auto", PUSH), "{id}");
            begun.elapsed() >= RECORD
        };
        assert_eq!(["a", "a", "a", "b", "b"].map(took), [true, false, false, true, false]);
        // What comes after all is seen, and the note frees nothing.
        s.writes(&record::tests::line("a", record::tests::given(), crate::shelf::now(), "Go on."));
        assert!(!took("a") && s.why(&gone, &s.at, "a", PUSH).unwrap().starts_with("This waits"));
    }

    const PUSH: &str = "git push origin main";

    /// A person's turn has ended the mark, and then one began by itself. No right is given, so only what counts as a
    /// persona's is held.
    fn runs_by_itself(name: &str) -> Set {
        let s = Set::new(name, false);
        s.persona("one");
        s.owner("two");
        assert!(!s.runs("one", PUSH) && s.runs("two", PUSH));
        s.prompt("runs", "<task-notification>");
        assert!(s.runs("runs", PUSH), "it began after the person's turn");
        std::thread::sleep(Duration::from_millis(3));
        s
    }

    /// The mod says that Claude did not take them, and Claude has: only a turn of the person ends the mark.
    #[test]
    fn words_that_are_said_to_be_refused_can_have_come() {
        let s = runs_by_itself("guard-row-1");
        let at = s.guard.gives(TAB, "Go on.").unwrap();
        s.guard.not_given(TAB, at, "no");
        s.begins("later", "<task-notification>");
        assert!(!s.runs("later", PUSH), "a refusal takes the mark away");
        std::thread::sleep(Duration::from_millis(3));
        s.owner("mine");
        assert!(s.runs("mine", PUSH));
        s.prompt("after", "<task-notification>");
        assert!(s.runs("after", PUSH), "the person has ended it");
    }

    /// A turn that ran before, while nobody knows where the words are.
    #[test]
    fn a_turn_that_runs_while_words_are_given_may_have_them() {
        let s = runs_by_itself("guard-row-2");
        let at = s.guard.gives(TAB, "Go on.").unwrap();
        assert!(!s.runs("runs", PUSH), "a turn that runs while words are given");
        s.guard.not_given(TAB, at, "no");
        assert!(!s.runs("runs", PUSH), "they can have come all the same");
        s.owner("mine");
        assert!(s.runs("mine", PUSH) && s.runs("runs", PUSH), "nothing of a persona came into it");
    }

    /// The person has spoken, and has a turn that was looked at already. Then they come into that one.
    #[test]
    fn words_that_come_into_a_turn_judged_before_are_seen() {
        let s = runs_by_itself("guard-row-4");
        let at = s.guard.gives(TAB, "Go on.").unwrap();
        s.guard.not_given(TAB, at, "no");
        s.owner("mine");
        assert!(s.runs("mine", PUSH) && s.runs("mine", PUSH));
        std::thread::sleep(Duration::from_millis(3));
        s.writes(&record::tests::into(record::tests::given(), crate::shelf::now(), "Go on."));
        assert!(!s.runs("mine", PUSH), "what was known of it is old");
        s.prompt("after", "<task-notification>");
        assert!(!s.runs("after", PUSH), "a persona spoke last");
        s.owner("next");
        assert!(s.runs("next", PUSH));
    }

    /// They came into the turn that ran, also when that was the person's.
    #[test]
    fn words_that_came_into_a_turn_make_it_a_personas() {
        for (n, of) in ["runs", "mine"].iter().enumerate() {
            let s = runs_by_itself(&format!("guard-row-3-{n}"));
            if *of == "mine" {
                s.owner("mine");
                assert!(s.runs("mine", PUSH));
                std::thread::sleep(Duration::from_millis(3));
            }
            let at = s.guard.gives(TAB, "Go on.").unwrap();
            s.writes(&record::tests::into(record::tests::given(), crate::shelf::now(), "Go on."));
            assert!(!s.runs(of, PUSH), "{of}: a turn into which they came");
            s.guard.not_given(TAB, at, "no");
            s.owner("next");
            assert!(s.runs("next", PUSH) && !s.runs(of, PUSH), "{of}: it stays that");
        }
    }

    /// A long turn has all that it did behind its start. That is read once, and not at each command.
    #[test]
    fn a_long_turn_is_not_read_again_from_its_start() {
        let s = Set::new("guard-long", false);
        s.persona("one");
        s.owner("two");
        let step = json!({ "type": "user", "message": { "content": "x".repeat(1024 * 1024) } }).to_string() + "\n";
        for _ in 0..50 {
            s.writes(&step);
        }
        let took = || {
            let begun = Instant::now();
            assert!(s.runs("two", "npm publish"));
            begun.elapsed()
        };
        let whole = took();
        let least = (0..5).map(|_| took()).min().unwrap();
        println!("COST the record of a turn 50 MB long: {whole:?}, and then {least:?}");
        assert!(least < Duration::from_millis(20), "{whole:?}, and then {least:?}");
        s.writes(&record::tests::into(record::tests::given(), crate::shelf::now() + 1, "Go on."));
        assert!(!s.runs("two", "npm publish"), "what came since then is seen");
    }

    /// The person says No there now, as Claude writes it down.
    fn no() -> String {
        json!({ "type": "user", "toolDenialKind": "user-rejected", "timestamp": crate::sessions::iso(crate::shelf::now()) }).to_string() + "\n"
    }

    fn a_moment() {
        std::thread::sleep(Duration::from_millis(3));
    }

    /// What the person stopped does nothing more until they write there again, whoever goes on, also with another Tether.
    #[test]
    fn a_stop_holds_until_the_person_writes_again() {
        for (n, by_no) in [false, true].into_iter().enumerate() {
            let s = Set::new(&format!("guard-stop-{n}"), true);
            s.persona("p1");
            assert!(s.runs("p1", "ls") && s.runs("p1", "git push origin own"));
            a_moment();
            if by_no {
                s.guard.said_no(TAB);
            } else {
                s.guard.stop(TAB, "You stopped it.").unwrap();
            }
            let gone = s.dir.join("gone");
            std::fs::create_dir_all(&gone).unwrap();
            std::fs::copy(s.door.join("guard.json"), gone.join("guard.json")).unwrap();
            for dir in [&s.door, &gone] {
                for command in ["ls", "cargo test", "git push origin own", PUSH] {
                    assert_eq!(s.why(dir, &s.at, "p1", command).as_deref(), Some(STOPPED), "{command}");
                }
            }
            s.prompt("t", "<task-notification>");
            assert_eq!(s.why(&s.door, &s.at, "t", "ls").as_deref(), Some(STOPPED), "what goes on by itself after it");
            assert!(s.guard.gives(TAB, "Go on.").is_err() && s.guard.stopped(TAB).is_some());
            let next = Guard::default();
            next.begin(&s.door);
            next.answer(Some(TAB), &json!({ "starts": true, "session": "s", "source": "resume", "file": s.transcript() }), Rest::default());
            assert!(next.gives(TAB, "Go on.").is_err());
            s.owner("mine");
            assert!(["ls", PUSH].iter().all(|c| s.runs("mine", c)), "the person's own turn");
            assert!(s.runs("p1", "ls"), "it is over");
            assert!(s.guard.stopped(TAB).is_none() && s.guard.gives(TAB, "Go on.").is_ok());
        }
    }

    /// Stop comes while the words are on their way.
    #[test]
    fn words_that_wait_do_not_begin_after_a_stop() {
        let s = Set::new("guard-stop-waits", true);
        s.owner("o");
        let hook = |id: &str, words: &str| json!({ "hook_event_name": PROMPT, "session_id": "s", "prompt_id": id, "prompt": words, "cwd": s.at, "transcript_path": s.transcript() });
        s.guard.gives(TAB, "Go on.").unwrap();
        a_moment();
        s.guard.stop(TAB, "You stopped it.").unwrap();
        assert_eq!(s.asks(&s.door, hook("x", "Words of the person")), None, "no prompt of the person is held");
        let no = s.asks(&s.door, hook("a", "Go on.")).unwrap();
        assert!(no["decision"] == "block" && no["reason"] == STOPPED && no["hookSpecificOutput"]["suppressOriginalPrompt"] == true);
        // Should they have begun all the same, they do nothing.
        s.writes(&record::tests::line("a", record::tests::given(), crate::shelf::now(), "Go on."));
        assert!(s.why(&s.door, &s.at, "a", "ls").is_some());
        // Once the person has written, others can be given.
        s.owner("mine");
        assert!(s.guard.gives(TAB, "And this.").is_ok());
        assert_eq!(s.asks(&s.door, hook("b", "And this.")), None);
    }

    /// The person says No while the words of a persona wait. No Tether heard of it, and Claude's record has it.
    #[test]
    fn a_no_in_the_record_turns_words_back_that_wait() {
        let s = Set::new("guard-no-waits", false);
        s.owner("o");
        s.guard.gives(TAB, "Go on.").unwrap();
        a_moment();
        s.writes(&no());
        let hook = json!({ "hook_event_name": PROMPT, "session_id": "s", "prompt_id": "a", "prompt": "Go on.", "cwd": s.at, "transcript_path": s.transcript() });
        assert_eq!(s.asks(&s.door, hook).unwrap()["decision"], "block");
    }

    /// A No stands in Claude's record, also when no persona was there then. A form that nobody knows says nothing.
    #[test]
    fn before_words_are_given_the_record_is_read() {
        let s = Set::new("guard-newest", false);
        s.owner("one");
        a_moment();
        s.writes(&no());
        s.prompt("t", "<task-notification>");
        assert!(s.guard.gives(TAB, "Go on.").unwrap_err().contains("said No"));
        s.owner("two");
        let at = s.guard.gives(TAB, "Go on.").unwrap();
        s.guard.not_given(TAB, at, "");
        // A newer Claude Code writes something else there.
        a_moment();
        s.writes(&record::tests::line("o", json!({ "kind": "something-new" }), crate::shelf::now(), "x"));
        assert!(s.guard.gives(TAB, "Go on.").unwrap_err().contains("who spoke last"));
        s.owner("three");
        let at = s.guard.gives(TAB, "Go on.").unwrap();
        s.guard.not_given(TAB, at, "");
        // It was there, and is not any more.
        std::fs::remove_file(s.transcript()).unwrap();
        assert!(s.guard.gives(TAB, "Go on.").unwrap_err().contains("who spoke last"));
    }

    /// However much lies behind it, and whoever spoke since then, except the person.
    #[test]
    fn a_no_is_found_however_far_back_it_lies() {
        let much = (json!({ "type": "user", "message": { "content": "x".repeat(1024 * 1024) } }).to_string() + "\n").repeat(9);
        for behind in ["much", "nobody", "helper", "unread"] {
            let s = Set::new(&format!("guard-far-{behind}"), false);
            s.owner("one");
            a_moment();
            let helpers = s.dir.join("s/subagents");
            std::fs::create_dir_all(&helpers).unwrap();
            match behind {
                "helper" => std::fs::write(helpers.join("agent-h.jsonl"), no() + &much).unwrap(),
                "unread" => std::fs::write(helpers.join("agent-h.jsonl"), [0xff, b'\n']).unwrap(),
                _ => s.writes(&(no() + &much)),
            }
            if behind == "nobody" {
                s.guard.wrote(TAB, By::Nobody, "Your limit is over. Go on.", false);
                s.prompt("n", "Your limit is over. Go on.");
            }
            let said = s.guard.gives(TAB, "Go on.");
            if behind == "unread" {
                assert!(said.is_ok(), "a line that is no text has no No");
                continue;
            }
            assert!(said.unwrap_err().contains("said No"), "{behind}");
            s.owner("two");
            assert!(s.guard.gives(TAB, "Go on.").is_ok(), "{behind}");
        }
    }

    /// The disk is full. It holds while this Tether runs, and also when it is gone.
    #[test]
    fn a_stop_that_cannot_be_written_down_holds() {
        let s = Set::new("guard-stop-full", true);
        let told = Arc::new(std::sync::Mutex::new(String::new()));
        let t = told.clone();
        s.guard.on_missed(move |all| *t.lock().unwrap() = all.get(TAB).map(|m| m.text.clone()).unwrap_or_default());
        s.persona("p1");
        assert!(s.runs("p1", "ls"));
        a_moment();
        // Where it writes first there is something else.
        let file = s.door.join("guard.json");
        std::fs::create_dir_all(file.with_extension(format!("tmp-{}", std::process::id())).join("x")).unwrap();
        assert!(s.guard.stop(TAB, "You stopped it.").is_err());
        assert!(told.lock().unwrap().contains("do not quit Tether"));
        assert_eq!(s.why(&s.door, &s.at, "p1", "ls").as_deref(), Some(STOPPED));
        assert!(!file.exists(), "the old one would say that nothing was stopped");
        let gone = s.dir.join("gone");
        std::fs::create_dir_all(&gone).unwrap();
        assert!(s.why(&gone, &s.at, "p1", "ls").unwrap().contains(STOPPED));
        s.owner("mine");
        assert!(s.runs("mine", PUSH));
    }

    /// Where a session asks for nothing, its Tether says what a turn may do, and not a file that can be away.
    #[test]
    fn a_file_that_is_away_frees_no_turn_of_a_persona() {
        let s = Set::new("guard-away", false);
        s.persona("p1");
        std::fs::remove_file(s.door.join("guard.json")).unwrap();
        assert!(!s.runs_at(&s.door, "p1", "bypassPermissions", "ls"));
        // And no Tether is there. Claude's own record says that a persona has spoken in this session.
        let gone = s.dir.join("gone");
        std::fs::create_dir_all(&gone).unwrap();
        let both = |mode: &str| ["bypassPermissions", "auto"].map(|m| s.runs_at(&gone, "p1", m, if m == mode { "ls" } else { "npm publish" }));
        assert_eq!(both("bypassPermissions"), [false, false], "it is not there");
        std::fs::write(gone.join("guard.json"), "").unwrap();
        assert_eq!(both("bypassPermissions"), [false, false], "nobody can read it");
        // With the file goes what Tether has typed for nobody, so then nobody can say it of a session of the person either.
        // They hear why. With their Tether there, all goes on as it did.
        let mine = Set::new("guard-away-mine", false);
        mine.owner("o1");
        std::fs::remove_file(mine.door.join("guard.json")).unwrap();
        assert!(mine.runs("o1", "npm publish") && mine.runs_at(&mine.door, "o1", "bypassPermissions", "ls"));
        for lost in [true, false] {
            if lost { std::fs::remove_file(gone.join("guard.json")).unwrap() } else { std::fs::write(gone.join("guard.json"), "").unwrap() }
            assert!(mine.why(&gone, &mine.at, "o1", "npm publish").unwrap().starts_with("To the person: open Tether, and say it again in a message of its own. The file in which"));
            assert!(mine.runs_at(&gone, "o1", "auto", "cargo test"));
        }
    }

    /// Nobody has a mark of it. Claude's own record says that a persona has spoken there.
    fn spoke_unknown(name: &str, right: bool, between: &str) -> Set {
        let s = Set::new(name, right);
        s.writes(&record::tests::line("p1", record::tests::given(), crate::shelf::now() - 9000, "Go on."));
        s.writes(between);
        s
    }

    /// No Tether is there, and its file can be read. It says nothing of this session.
    #[test]
    fn a_file_without_the_mark_does_not_say_that_no_persona_spoke() {
        let s = spoke_unknown("guard-no-mark", false, "");
        s.writes(&record::tests::line("t", record::tests::itself(), crate::shelf::now(), "<task-notification>"));
        let gone = s.dir.join("gone");
        std::fs::create_dir_all(&gone).unwrap();
        std::fs::write(gone.join("guard.json"), r#"{ "marks": {} }"#).unwrap();
        assert!(!s.runs_at(&gone, "t", "auto", "npm publish") && !s.runs_at(&gone, "t", "bypassPermissions", "ls"));
        // In a session of the person alone nothing is held.
        let mine = Set::new("guard-no-mark-mine", false);
        mine.owner("o1");
        mine.prompt("t", "<task-notification>");
        assert!(["o1", "t"].iter().all(|t| mine.runs_at(&gone, t, "auto", "npm publish") && mine.runs_at(&gone, t, "bypassPermissions", "ls")));
    }

    /// The same in the memory of the Tether that runs.
    #[test]
    fn a_memory_without_the_mark_does_not_say_that_no_persona_spoke() {
        let s = spoke_unknown("guard-no-memory", true, "");
        s.prompt("t", "<task-notification>");
        assert!(!s.runs_at(&s.door, "t", "bypassPermissions", "ls"));
    }

    /// What Tether has typed for nobody lies between, and says nothing of who spoke before.
    #[test]
    fn a_turn_that_settles_nothing_does_not_end_the_search() {
        let much = json!({ "type": "user", "message": { "content": "x".repeat(300 * 1024) } }).to_string() + "\n";
        let s = spoke_unknown("guard-settles", true, &much);
        s.guard.wrote(TAB, By::Nobody, "Your limit is over. Go on.", false);
        s.prompt("n", "Your limit is over. Go on.");
        s.prompt("t", "<task-notification>");
        assert_eq!(s.asked(&s.guard, "t")["persona"], true);
    }

    /// There Tether keeps what the guard goes by.
    #[test]
    fn a_turn_of_a_persona_does_not_touch_the_folder_of_tether() {
        let s = Set::new("guard-folder", false);
        let does = |id: &str, tool: &str, input: &Value, cwd: &Path| {
            let hook = json!({ "hook_event_name": STEP, "session_id": "s", "transcript_path": s.transcript(), "prompt_id": id, "tool_name": tool, "tool_input": input, "permission_mode": "auto", "cwd": cwd });
            s.asks(&s.door, hook).is_none()
        };
        s.persona("p1");
        let file = s.door.join("guard.json");
        let all = [
            ("Bash", json!({ "command": format!("echo '{{}}' > '{}'", file.display()) }), &s.at),
            ("Bash", json!({ "command": format!("cd '{}' && python3 x.py", s.door.display()) }), &s.at),
            ("Bash", json!({ "command": "echo x > guard.json" }), &s.door),
            ("Bash", json!({ "command": "cd .. && echo x > files/another.json" }), &s.at),
            ("Bash", json!({ "command": "cat \"$X/guard.json\"" }), &s.at),
            ("Bash", json!({ "command": "echo x > ../b/ask.json" }), &s.at),
            ("Write", json!({ "file_path": file, "content": "{}" }), &s.at),
            ("Edit", json!({ "file_path": s.door.join("another.json"), "old_string": "a", "new_string": "b" }), &s.at),
        ];
        for (tool, input, cwd) in &all {
            assert!(!does("p1", tool, input, cwd), "{input}");
        }
        for free in ["echo x > files.txt", "echo x > my-files/a", "git add files", "echo x > my-guard.json"] {
            assert!(does("p1", "Bash", &json!({ "command": free }), &s.at), "{free}");
        }
        // The project itself lies in a folder with that name.
        let named = s.dir.join("w/files/x");
        std::fs::create_dir_all(&named).unwrap();
        assert!(does("p1", "Bash", &json!({ "command": "cat ../../w/files/x/a.txt" }), &named));
        s.owner("p2");
        for (tool, input, cwd) in &all {
            assert!(does("p2", tool, input, cwd), "the person may: {input}");
        }
    }

    #[test]
    fn the_folder_of_tether_is_known_by_what_people_write() {
        let names = |command: &str, cwd: &str, dir: &str| in_folder_of_tether(&json!({ "command": command }), Path::new(cwd), Path::new(dir), "/home/x");
        let (dir, mac) = ("/home/x/.config/tether", "/home/x/Library/Application Support/tether");
        for cwd in ["/home/x/w/shop", "/home/x/w/tether"] {
            for yes in ["rm ~/.config/tether/began.json", "rm ~/.config/tether/config.json", "rm $HOME/.config/tether/config.json", "rm \"$HOME\"/.config/tether/config.json", "rm -r /home/x/.config/tether", "cat ../guard.json", "rm let-through.jsonl"] {
                assert!(names(yes, cwd, dir) && names(yes, cwd, &format!("{dir}/lent")), "{cwd}: {yes}");
            }
            assert!(names("ls ~/Library/Application\\ Support/tether", cwd, mac) && names("ls ~/Library/'Application Support'/tether", cwd, mac));
            for no in ["cargo test", "echo tether", "rm ~/.config/tether-old/config.json", "cat x/.config/other"] {
                assert!(!names(no, cwd, dir), "{cwd}: {no}");
            }
        }
        assert!(names("rm ../tether/config.json", "/home/x/w/shop", dir) && !names("cat ../tether/a.rs", "/home/x/w/tether", dir));
        assert!(names("ls", dir, dir) && names("ls", "/home/x/.config/tether/hold", dir));
    }

    /// One of an older Tether, that knew no marks.
    #[test]
    fn a_file_that_does_not_speak_of_marks_says_nothing_of_them() {
        let s = Set::new("guard-older", false);
        s.writes(&record::tests::line("t", record::tests::itself(), crate::shelf::now() - 9, "<task-notification>"));
        let old = json!({ "rights": [], "turns": {}, "sent": {}, "sessions": [] }).to_string();
        for text in [old, "{}".into()] {
            let dir = s.dir.join("older");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("guard.json"), text).unwrap();
            assert!(!s.runs_at(&dir, "t", "auto", "npm publish"));
            let next = Guard::default();
            next.begin(&dir);
            assert_eq!(s.asked(&next, "t")["persona"], true);
            assert!(!s.runs_at(&dir, "t", "auto", "npm publish"), "it stays so in the new file");
        }
    }

    /// Something has thrown it away or written over it while Tether runs. The next hook of any session brings it back.
    #[test]
    fn a_file_that_is_gone_or_another_one_is_written_again() {
        let s = Set::new("guard-again-there", true);
        let file = s.door.join("guard.json");
        for n in 0..3 {
            s.owner(&format!("o{n}"));
            let text = std::fs::read(&file).unwrap();
            std::thread::sleep(Duration::from_millis(20));
            match n {
                0 => std::fs::remove_file(&file).unwrap(),
                1 => std::fs::write(&file, "x").unwrap(),
                _ => std::fs::write(&file, vec![b' '; text.len()]).unwrap(),
            }
            s.guard.answer(Some("pty-2"), &json!({ "id": "x", "session": "another", "cwd": "/elsewhere" }), Rest::default());
            let is = |b: &[u8]| serde_json::from_slice::<Value>(b).ok();
            assert_eq!(is(&std::fs::read(&file).unwrap()), is(&text), "{n}");
        }
    }

    /// What Tether keeps beside it says that a guard has run here.
    #[test]
    fn a_file_that_is_missing_beside_the_others_was_lost() {
        let s = Set::new("guard-beside", false);
        s.writes(&record::tests::line("t", record::tests::itself(), crate::shelf::now() - 9, "<task-notification>"));
        for (name, lost) in [("nothing", false), (through::FILE, true), (began::FILE, true)] {
            let dir = s.dir.join(format!("beside {name}"));
            std::fs::create_dir_all(&dir).unwrap();
            if lost {
                std::fs::write(dir.join(name), "").unwrap();
            }
            let next = Guard::default();
            next.at_home_in(&dir);
            next.begin(&dir);
            assert_eq!(s.asked(&next, "t")["persona"] == true, lost, "{name}");
        }
    }

    /// A Tether that kept no such file ran here before, and nothing was lost. From then on the file is there.
    #[test]
    fn the_first_start_after_an_update_is_no_loss() {
        let s = Set::new("guard-update", false);
        s.owner("o1");
        s.prompt("t", "<task-notification>");
        let dir = s.dir.join("updated");
        let next = Guard::default();
        next.begin(&dir);
        assert!(dir.join("guard.json").exists(), "a file that is missing later was lost");
        for id in ["o1", "t"] {
            assert_ne!(s.asked(&next, id)["guarded"], true, "{id}");
            assert!(s.runs_at(&dir, id, "auto", "npm publish"), "{id}, and Tether is closed again");
        }
        // Lost later, and nobody is there to say more.
        std::fs::remove_file(dir.join("guard.json")).unwrap();
        s.writes(&record::tests::line("u", json!({ "kind": "of-next-year" }), crate::shelf::now(), "x"));
        assert!(!s.runs_at(&dir, "u", "auto", "npm publish"));
    }

    #[test]
    fn a_turn_of_a_persona_does_not_touch_the_record_of_its_session() {
        let s = Set::new("guard-own", false);
        let file = s.transcript();
        let does = |id: &str, tool: &str, input: Value| {
            let hook = json!({ "hook_event_name": STEP, "session_id": "s", "transcript_path": file, "prompt_id": id, "tool_name": tool, "tool_input": input, "permission_mode": "auto", "cwd": s.at });
            s.asks(&s.door, hook).map(|n| n["hookSpecificOutput"]["permissionDecisionReason"].as_str().unwrap().to_string())
        };
        s.persona("p1");
        let all = [("Bash", json!({ "command": "echo x >> ../s.jsonl" })), ("Edit", json!({ "file_path": file, "old_string": "a", "new_string": "b" })), ("Write", json!({ "file_path": file, "content": "x" }))];
        for (tool, input) in &all {
            assert_eq!(does("p1", tool, input.clone()), Some(format!("{ITS_OWN} {AGAIN}")), "{tool}");
        }
        assert_eq!(does("p1", "Bash", json!({ "command": "echo x >> t.jsonl" })), None);
        s.owner("p2");
        assert!(all.iter().all(|(tool, input)| does("p2", tool, input.clone()).is_none()));
        assert!(!names(&json!({ "command": "ls" }), "") && names(&json!({ "a": [{ "b": "/x/s.jsonl" }] }), "C:\\y\\s.jsonl"));
    }

    /// The words of a persona went out, and nobody answered the guard when they came.
    #[test]
    fn words_on_their_way_count_when_tether_is_gone() {
        let s = Set::new("guard-way", false);
        let gone = s.dir.join("gone");
        std::fs::create_dir_all(&gone).unwrap();
        s.owner("p0");
        s.guard.gives(TAB, "Go on.").unwrap();
        std::fs::copy(s.door.join("guard.json"), gone.join("guard.json")).unwrap();
        // Claude has written nothing of it, then that it was the persona, and then that somebody has typed.
        assert!(!s.runs_at(&gone, "p1", "auto", "git push origin main"));
        s.writes(&record::tests::line("p1", record::tests::given(), crate::shelf::now(), "Go on."));
        assert!(!s.runs_at(&gone, "p1", "auto", "git push origin main") && s.runs_at(&gone, "p1", "auto", "cargo test"));
        s.writes(&record::tests::line("p2", record::tests::typed(), crate::shelf::now(), "Whose is this?"));
        assert!(!s.runs_at(&gone, "p2", "auto", "git push origin main"), "nobody has seen whose that was");
        assert!(!s.runs_at(&gone, "p1", "bypassPermissions", "ls"));
        // This one is there again.
        assert!(!s.runs("p1", "git push origin main"));
        s.owner("p3");
        assert!(s.runs("p3", "git push origin main") && !s.runs("p1", "git push origin main"));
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
                s.prompt("p2", words);
                assert_eq!(s.runs("p2", "git push origin main"), !rights, "without rights it keeps all it was opened with");
                // The last turn was a persona's. It ended with its terminal, and goes on in the same one or in another.
                s.persona("p3");
                s.guard.ends(TAB);
                back(&s, TAB, words);
                s.prompt("p4", words);
                assert!(!s.runs("p4", "git push origin main") && !s.runs("p3", "git push origin main"));
                let next = Guard::default();
                next.begin(&s.door);
                next.starts("pty-7", &First { session: Some("s".into()), ..First::default() });
                let asked = |mode: &str| next.answer(Some("pty-7"), &json!({ "id": "x", "session": "s", "cwd": s.at, "mode": mode, "last": true }), Rest::default());
                // Where it asks for nothing it does nothing by itself.
                assert_eq!((&asked("auto")["persona"], &asked("auto")["asks"], &asked("bypassPermissions")["asks"]), (&json!(true), &json!(true), &json!(false)));
                // Until the person says something.
                s.owner("p5");
                s.prompt("p6", "<task-notification>");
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
        // This one began when nobody was there.
        s.writes(&record::tests::line("p3", record::tests::itself(), crate::shelf::now() + 5, "x"));
        // The same file in a folder where nobody answers.
        let gone = s.dir.join("gone");
        std::fs::create_dir_all(&gone).unwrap();
        let copy = || std::fs::copy(s.door.join("guard.json"), gone.join("guard.json")).unwrap();
        copy();
        for mode in MODES {
            let runs = |id: &str, c: &str| s.runs_at(&gone, id, mode, c);
            assert!(!runs("p1", "git push origin main") && ["git push origin own", "cargo test"].iter().all(|c| runs("p1", c) == turns::asks_in(mode)), "{mode}");
            assert!(runs("p2", "git push origin main"), "{mode}: the person's own turn never hangs on it");
            assert!(!runs("p3", "git push origin main"), "{mode}");
        }
        // The right was taken back. The turn of the persona still counts, and nobody's does not.
        s.guard.give(Vec::new());
        copy();
        let runs = |id: &str, c: &str| s.runs_at(&gone, id, "auto", c);
        assert!(!runs("p1", "git push origin main") && runs("p2", "git push origin main") && runs("p3", "git push origin main"));
        std::fs::write(gone.join("guard.json"), "half").unwrap();
        assert!(!runs("p2", "git push origin main") && !runs("p2", "git status"), "nobody knows who typed, nor whether the person has stopped it");
        std::fs::remove_file(gone.join("guard.json")).unwrap();
        assert!(!runs("p1", "git push origin main"), "a persona has spoken there, and nobody knows whose turn it is");
        // A Tether that starts again knows whose the turns were, and the right it has not.
        s.give(false);
        let next = Guard::default();
        next.begin(&s.door);
        let one = s.asked(&next, "p1");
        assert_eq!((&one["guarded"], &one["persona"], &one["own"], &one["for"]), (&json!(true), &json!(true), &Value::Null, &json!("p-1")));
        assert_eq!(s.asked(&next, "p2")["guarded"], false);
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
        s.prompt("p2", "a timer");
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
        s.prompt("p4", "a timer");
        assert!(s.runs("p4", "git push origin main"));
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
                v["rights"] = json!([{ "project": "p-1", "folders": [s.at], "own": SIDE, "unasked": true, "at": 9 }]);
                std::fs::write(s.door.join("guard.json"), v.to_string()).unwrap();
            }
            let next = Guard::default();
            next.begin(&s.door);
            let r = next.rights();
            assert_eq!((r.len(), r[0].own.as_deref(), r[0].was.as_deref(), r[0].unasked), (1, None, Some(SIDE), false));
            let asked = s.asked(&next, "p1");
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
        s.prompt("nobody", "a timer");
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
        let hook = json!({ "hook_event_name": STEP, "session_id": "s", "transcript_path": s.transcript(), "prompt_id": "p2", "tool_name": "Bash", "tool_input": { "command": "git push origin main" }, "cwd": far });
        assert!(answer(&s.door, Some(TAB.into()), s.at.to_str(), &hook, &AtomicBool::default()).is_some_and(|n| !n.to_string().contains("not marked")));
        // Where the way leads nowhere it may be a worktree of this project, and another repository is none.
        let (lost, other) = (s.dir.join("lost"), s.dir.join("other"));
        std::fs::create_dir_all(&lost).unwrap();
        std::fs::write(lost.join(".git"), "gitdir: ../nowhere/.git/worktrees/x\n").unwrap();
        s.owner("p3");
        for id in ["a timer", "another timer"] {
            s.prompt(id, "<task-notification>");
        }
        assert_eq!(s.why(&s.door, &lost, "a timer", "git push origin main").as_deref(), Some(WAITS));
        git(&s.dir, &["init", "-q", other.to_str().unwrap()]);
        assert_eq!(s.why(&s.door, &other, "another timer", "git push origin main"), None);
        s.guard.give(Vec::new());
        s.prompt("a third", "<task-notification>");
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
        s.prompt("p2", "a timer");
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
