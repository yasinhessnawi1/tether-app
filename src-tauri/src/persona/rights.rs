//! The right that the person gives a project: its sessions may push, merge when the checks passed, and deploy to
//! test and dev, also in a turn that the person did not begin. What is test and what is production is not guessed:
//! the person marks each branch and each deploy that is found here, and what is not marked waits. With a right the
//! guard looks at all these turns.
//!
//! It is off until the person clicks in the window, and off again when Tether starts anew. It is in force in the
//! memory of this Tether alone. No tool, no session and no paired machine can ask for it, and it counts for
//! sessions that run on this computer.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;
use serde_json::json;

use super::accepted::sha;
use super::projects::{self, Known};
use super::{Personas, ProjectId};
use crate::desk::HERE;
use crate::guard::{self, Guard, Leads, Mark, Marks, Passed, Right, GAPS};
use crate::{shelf, util};

const WITHIN: Duration = Duration::from_secs(5);
/// So many of what was let through are shown.
const LAST: usize = 100;
/// More of these are not looked through in one repository.
const PACKAGES: usize = 50;
const OTHERS: usize = 300;
const TREES: usize = 40;
/// Changed when the card says something else than before of what is given, so that no older click counts for it.
const TERMS: u32 = 2;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Place {
    pub folder: String,
    pub worktree: bool,
    /// It lies outside of the folder that it belongs to.
    pub elsewhere: bool,
}

/// Something that lands or goes online, which the person marks.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Way {
    /// How the guard knows it: "branch main", or the words of a command.
    pub key: String,
    /// "branch", "workflow", "script" or "command".
    pub kind: &'static str,
    /// The workflows that start at a push to it, and not at every one.
    pub starts: Vec<String>,
    /// Of a workflow that has to be marked by itself.
    pub why: Option<&'static str>,
    /// A session wanted it.
    pub wanted: bool,
    /// Without a mark it goes through all the same.
    pub free: bool,
    pub mark: Option<Mark>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Gap {
    pub what: &'static str,
    pub such_as: &'static [&'static str],
}

/// All that the person is shown before they click.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Card {
    pub project: ProjectId,
    pub name: String,
    /// `owner/name` on GitHub, or the whole address.
    pub repo: Option<String>,
    pub folders: Vec<Place>,
    pub ways: Vec<Way>,
    /// The other branches over there. A push to one goes through, so the person can mark one of these too: that
    /// something goes out from it Tether cannot see where another service follows it.
    pub others: Vec<String>,
    /// "none", "given", or "ended" when Tether has started again since.
    pub is: &'static str,
    pub since: Option<u64>,
    /// What is not as it was when it was given.
    pub changed: Vec<String>,
    pub why_not: Option<String>,
    pub through: Passed,
    pub gaps: Vec<Gap>,
    /// Sessions that a persona started and that the guard does not hold as the others.
    pub loose: Vec<String>,
    /// A persona may tell sessions here to go on while the person is away.
    pub goes: bool,
    /// Who would do that.
    pub goer: String,
    /// Why nobody would, on this computer.
    pub goes_not: Option<&'static str>,
    /// The sum of what is given. A click names it.
    pub seen: String,
    pub problem: Option<String>,
}

fn git(at: &str, args: &[&str]) -> Option<String> {
    guard::said(Path::new(at), args, None, WITHIN).map(|out| String::from_utf8_lossy(&out).into_owned())
}

/// Where Git would send a push from there. Err: why nobody can say, without the address when it has a password.
fn address(at: &str) -> Result<String, String> {
    git(at, &["remote"]).ok_or(format!("{at} is no Git folder."))?;
    let remote = remote_of(at).ok_or(format!("{at} has no address that a push would go to."))?;
    let to = git(at, &["remote", "get-url", "--push", "--all", &remote]).unwrap_or_default();
    let mut to = to.lines();
    match (to.next(), to.next()) {
        (Some(one), None) => match guard::leads_to(Path::new(at), one, WITHIN) {
            Leads::GitHub(repo) => Ok(repo),
            // As in https://name:password@example.com/x.
            _ if one.split_once("://").is_some_and(|(_, rest)| rest.split('/').next().is_some_and(|host| host.contains('@') && !one.starts_with("ssh://"))) => Err(format!("The address in {at} has a name or a password in it. Take that out first.")),
            Leads::Nowhere => Err(format!("Nobody can say here to which computer the address in {at} leads, so Tether cannot know what a push there does.")),
            _ => Ok(one.into()),
        },
        (Some(_), Some(_)) => Err(format!("A push from {at} goes to more than one address.")),
        _ => Err(format!("{at} has no address that a push would go to.")),
    }
}

fn remote_of(at: &str) -> Option<String> {
    let all = git(at, &["remote"])?;
    let all: Vec<&str> = all.lines().collect();
    all.iter().find(|r| **r == "origin").or(if let [one] = &all[..] { Some(one) } else { None }).map(|r| r.to_string())
}

/// The folders of a project on this computer that are there, each followed by its worktrees.
fn places(folders: &[String], home: &str) -> Vec<Place> {
    let mut all: Vec<Place> = Vec::new();
    for f in folders.iter().filter(|f| Path::new(f).is_dir()) {
        let top = shelf::project_of(f, home);
        if top.is_empty() || top == home || !Path::new(&top).is_dir() || all.iter().any(|p| p.folder == top) {
            continue;
        }
        let trees = git(&top, &["worktree", "list", "--porcelain"]).unwrap_or_default();
        let real = |p: &str| crate::os::canonical(p).unwrap_or_else(|_| PathBuf::from(p));
        let own = real(&top);
        all.push(Place { folder: top, worktree: false, elsewhere: false });
        for t in trees.lines().filter_map(|l| l.strip_prefix("worktree ")) {
            let at = real(t);
            if at != own && at.is_dir() && !all.iter().any(|p| real(&p.folder) == at) {
                all.push(Place { folder: crate::os::slashes(t), worktree: true, elsewhere: !at.starts_with(&own) });
            }
        }
    }
    all
}

/// The one repository of all these folders.
fn repo_of(places: &[Place]) -> Result<String, String> {
    let mut found: Vec<String> = Vec::new();
    for p in places.iter().filter(|p| !p.worktree) {
        let one = address(&p.folder)?;
        if !found.iter().any(|f| f.eq_ignore_ascii_case(&one)) {
            found.push(one);
        }
    }
    match &found[..] {
        [one] => Ok(one.clone()),
        [] => Err("Its folder is not on this computer.".into()),
        more => Err(format!("Its folders lead to different repositories: {}. One right is for one repository.", more.join(", "))),
    }
}

/// All that has to be marked, and the names of the other branches over there. What a session wanted is taken in its words, as the guard has written them.
fn ways(places: &[Place], wanted: &[String], marks: &Marks) -> (Vec<Way>, Vec<String>) {
    let mut all: Vec<Way> = Vec::new();
    let mut others: Vec<String> = Vec::new();
    let mut add = |key: String, kind: &'static str, starts: Vec<String>, why: Option<&'static str>, needs: bool| {
        if !all.iter().any(|w| w.key == key) {
            all.push(Way { mark: marks.get(&key).copied(), wanted: wanted.contains(&key), free: guard::goes(None, needs), key, kind, starts, why });
        }
    };
    for p in places.iter().filter(|p| !p.worktree) {
        let at = p.folder.as_str();
        let far = git(at, &["for-each-ref", "--format=%(refname:strip=3) %(symref:strip=3)", "refs/remotes"]).unwrap_or_default();
        // The first branch stands there as `HEAD main`.
        let first = far.lines().find_map(|l| l.strip_prefix("HEAD ")).unwrap_or_default().to_string();
        let mut names: Vec<&str> = far.lines().map(|l| l.split(' ').next().unwrap_or_default()).filter(|b| !b.is_empty() && *b != "HEAD").collect();
        names.sort_by_key(|b| (*b != first, *b));
        let remote = remote_of(at).unwrap_or_default();
        let default = git(at, &["config", "init.defaultBranch"]).unwrap_or_default();
        let default = Some(default.trim()).filter(|d| !d.is_empty());
        // As they stand here, in the first branch over there and in the branch itself. The guard reads what is pushed.
        let tree = |of: &str| guard::workflows(Path::new(at), of, WITHIN).unwrap_or_default();
        let known = [tree("HEAD"), tree(&format!("refs/remotes/{remote}/{first}"))];
        let (own, unread) = trees_of(at, &remote, &names);
        let mut every: BTreeMap<String, &'static str> = BTreeMap::new();
        let mut merge = std::collections::BTreeSet::new();
        for b in names {
            let trees: Vec<guard::Tree> = known.iter().chain(own.get(b)).cloned().collect();
            let w = guard::wants(b, &first, default, &trees);
            every.extend(w.every);
            merge.extend(w.merge);
            if w.branch {
                add(guard::branch_key(b), "branch", w.named, None, true);
            } else if !unread.contains(&b) && !others.iter().any(|o| o == b) {
                others.push(b.into());
            }
        }
        for (file, why) in every {
            add(guard::push_key(&file), "workflow", Vec::new(), Some(why), true);
        }
        for file in merge {
            add(guard::merge_key(&file), "workflow", Vec::new(), Some("It starts when a pull request is merged or closed. A push that brings its commits into the branch does that too."), true);
        }
        // Another branch is another one, and the card asks about it once a session wants it.
        let by_hand: std::collections::BTreeSet<&String> = known.iter().flatten().filter(|(_, t)| t.as_ref().is_none_or(|t| t.contains("workflow_dispatch"))).map(|(n, _)| n).collect();
        for file in by_hand.into_iter().filter(|_| !first.is_empty()) {
            add(guard::workflow(file, &first), "workflow", Vec::new(), None, true);
        }
        let packages = git(at, &["ls-files", "-z", "--", "package.json", "*/package.json"]).unwrap_or_default();
        for file in packages.split('\0').filter(|f| !f.is_empty()).take(PACKAGES) {
            let package = std::fs::read_to_string(Path::new(at).join(file)).unwrap_or_default();
            let folder = file.rsplit_once('/').map_or(".", |(f, _)| f);
            let known: serde_json::Value = serde_json::from_str(&package).unwrap_or_default();
            for name in known["scripts"].as_object().into_iter().flat_map(|s| s.keys()).filter(|n| guard::deploys(n)) {
                // One that runs before or after another is a part of that.
                let part = ["pre", "post"].iter().any(|b| name.strip_prefix(b).is_some_and(|n| !known["scripts"][n].is_null()));
                if let Some(key) = guard::script_key(&package, name).filter(|_| !part) {
                    add(guard::in_folder(&key, folder), "script", Vec::new(), None, true);
                }
            }
        }
    }
    let kind = |key: &str| [("branch ", "branch"), ("gh workflow run ", "workflow"), ("every push, by ", "workflow"), ("every merge, by ", "workflow"), ("script ", "script")].iter().find(|(b, _)| key.starts_with(b)).map_or("command", |(_, k)| k);
    for w in wanted {
        add(w.clone(), kind(w), Vec::new(), None, true);
    }
    // What was marked once stays, also when nothing here names it any more. Then such a branch needs no mark.
    for key in marks.keys() {
        let gone = kind(key) != "branch";
        add(key.clone(), kind(key), Vec::new(), gone.then_some("It was marked before, and is not found here any more."), gone);
    }
    let own = |b: &String| all.iter().any(|w| w.key == guard::branch_key(b));
    others.retain(|b| !own(b));
    others.truncate(OTHERS);
    (all, others)
}

/// The workflows of each of these branches over there, and the branches of which they are not read. Most have the same
/// ones, so few have to be read.
fn trees_of<'a>(at: &str, remote: &str, names: &[&'a str]) -> (BTreeMap<&'a str, guard::Tree>, Vec<&'a str>) {
    let asked: String = names.iter().map(|b| format!("refs/remotes/{remote}/{b}:.github/workflows\n")).collect();
    let said = guard::said(Path::new(at), &["cat-file", "--batch-check=%(objectname)"], Some(asked.as_bytes()), WITHIN).unwrap_or_default();
    let said = String::from_utf8_lossy(&said).into_owned();
    let mut read: BTreeMap<&str, guard::Tree> = BTreeMap::new();
    let (mut all, mut unread) = (BTreeMap::new(), Vec::new());
    for (b, id) in names.iter().zip(said.lines()).filter(|(_, id)| !id.contains(' ')) {
        if !read.contains_key(id) && read.len() < TREES {
            read.insert(id, guard::workflows(Path::new(at), &format!("refs/remotes/{remote}/{b}"), WITHIN).unwrap_or_default());
        }
        match read.get(id) {
            Some(tree) => drop(all.insert(*b, tree.clone())),
            None => unread.push(*b),
        }
    }
    (all, unread)
}

/// What is not as it was when the person gave it.
fn changed(right: &Right, repo: Option<&str>, places: &[Place]) -> Vec<String> {
    let mut all = Vec::new();
    let was = right.own.as_deref().or(right.was.as_deref()).unwrap_or_default();
    match repo {
        Some(now) if !now.eq_ignore_ascii_case(was) => all.push(format!("It was given for {was}. Its folder leads to {now} now.")),
        None => all.push(format!("It was given for {was}. Its folder leads there no more.")),
        _ => {}
    }
    let real = |p: &str| crate::os::canonical(p).unwrap_or_else(|_| PathBuf::from(p));
    for p in places.iter().filter(|p| !p.worktree) {
        let at = real(&p.folder);
        if !right.folders.iter().any(|f| at.starts_with(f)) {
            all.push(format!("{} came later and is not part of it.", p.folder));
        }
    }
    all
}

impl Personas {
    /// `door`: where the guard writes what it lets through.
    pub fn right_card(&self, dir: &Path, guard: &Guard, door: &Path, project: &ProjectId) -> Result<Card, String> {
        let known: Known = self.counts(dir, projects::FILE)?;
        let p = known.get(project).ok_or("This project is not here any more.")?;
        let folders = places(p.folders.get(HERE).map_or(&[][..], |f| f.as_slice()), &util::home());
        let (repo, why_not) = match repo_of(&folders) {
            Ok(r) => (Some(r), None),
            Err(why) => (None, Some(why)),
        };
        let right = guard.rights().into_iter().find(|r| r.project == project.to_string());
        let (through, problem) = match guard::passed(door, &project.to_string(), LAST) {
            Ok(t) => (t, None),
            Err(why) => (Passed::default(), Some(why)),
        };
        let none = Marks::new();
        let (ways, others) = ways(&folders, &through.unmarked, right.as_ref().map_or(&none, |r| &r.marks));
        // Without the marks: those are given with the click.
        let seen = sha(json!([TERMS, project, repo, folders, ways.iter().map(|w| &w.key).collect::<Vec<_>>()]).to_string().as_bytes());
        Ok(Card {
            project: project.clone(),
            name: p.name.clone(),
            is: right.as_ref().map_or("none", |r| if r.own.is_some() { "given" } else { "ended" }),
            since: right.as_ref().map(|r| r.at),
            changed: right.as_ref().map(|r| changed(r, repo.as_deref(), &folders)).unwrap_or_default(),
            repo,
            others,
            folders,
            ways,
            why_not,
            through,
            goes: right.as_ref().is_some_and(|r| r.goes && r.own.is_some()),
            goer: self.who_acts(dir, project).map_or_else(|_| "The persona".into(), |(_, name)| name),
            goes_not: (!cfg!(any(target_os = "macos", windows))).then_some("Here Tether cannot see that you are away, so it does nothing yet."),
            loose: guard.loose(),
            gaps: GAPS.iter().map(|(what, such_as)| Gap { what, such_as }).collect(),
            seen,
            problem,
        })
    }

    /// The person has read the card and clicked. `seen`: of what they read. `marks`: as they stood there.
    pub fn right_give(&self, dir: &Path, guard: &Guard, door: &Path, project: &ProjectId, seen: &str, marks: Marks, goes: bool) -> Result<(), String> {
        let card = self.right_card(dir, guard, door, project)?;
        if let Some(why) = card.why_not {
            return Err(why);
        }
        if card.seen != seen {
            return Err("Something on this card has changed. Read it once more.".into());
        }
        if marks.keys().any(|k| !card.ways.iter().any(|w| w.key == *k) && !card.others.iter().any(|b| guard::branch_key(b) == *k)) {
            return Err("Something is marked that is not on this card. Read it once more.".into());
        }
        let folders = card.folders.iter().map(|p| PathBuf::from(&p.folder)).collect();
        guard.grant(Right { project: project.to_string(), at: shelf::now(), folders, own: card.repo, marks, goes, ..Right::default() })
    }
}

/// For the row of each project: "given" or "ended".
pub fn rights_of(guard: &Guard) -> BTreeMap<String, &'static str> {
    guard.rights().into_iter().map(|r| (r.project, if r.own.is_some() { "given" } else { "ended" })).collect()
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;
    use crate::machines::tests::temp_dir;
    use crate::persona::projects::Project;

    fn run(at: &Path, args: &[&str]) {
        let out = Command::new("git").current_dir(at).args(["-c", "user.name=T", "-c", "user.email=t@example.com"]).args(args).output().unwrap();
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }

    struct Set {
        dir: PathBuf,
        all: Personas,
        guard: Guard,
        id: ProjectId,
    }

    impl Set {
        fn new(name: &str) -> Set {
            let dir = crate::os::canonical(temp_dir(name)).unwrap();
            for shop in ["shop", "other"] {
                std::fs::create_dir_all(dir.join(shop)).unwrap();
                run(&dir.join(shop), &["init", "-q", "-b", "main"]);
                run(&dir.join(shop), &["commit", "-q", "--allow-empty", "-m", "one"]);
            }
            run(&dir.join("shop"), &["remote", "add", "origin", "git@github.com:Some/Shop.git"]);
            let set = Set { all: Personas::new(), guard: Guard::default(), id: ProjectId::new(), dir };
            set.guard.begin(&set.dir);
            set.folders(&["shop"]);
            set
        }

        fn folders(&self, names: &[&str]) {
            let folders = names.iter().map(|n| self.dir.join(n).to_string_lossy().into_owned()).collect();
            let known: Known = [(self.id.clone(), Project { name: "Shop".into(), folders: [(HERE.to_string(), folders)].into(), ..Project::default() })].into();
            let _held = self.all.files();
            self.all.keep(&self.dir, projects::FILE, &known).unwrap();
        }

        fn card(&self) -> Card {
            self.all.right_card(&self.dir, &self.guard, &self.dir, &self.id).unwrap()
        }

        fn give(&self, seen: &str) -> Result<(), String> {
            self.mark(seen, &[])
        }

        fn mark(&self, seen: &str, marks: &[(&str, Mark)]) -> Result<(), String> {
            self.all.right_give(&self.dir, &self.guard, &self.dir, &self.id, seen, marks.iter().map(|(k, m)| (k.to_string(), *m)).collect(), false)
        }
    }

    #[test]
    fn it_is_off_until_a_click_on_exactly_what_was_shown() {
        let s = Set::new("rights-click");
        let card = s.card();
        assert_eq!((card.is, card.repo.as_deref(), card.why_not.as_deref(), card.folders.len()), ("none", Some("Some/Shop"), None, 1));
        assert_eq!(card.gaps.len(), GAPS.len());
        assert!(s.give("").is_err() && s.guard.rights().is_empty());
        // The folder leads elsewhere since the person read it.
        run(&s.dir.join("shop"), &["remote", "set-url", "origin", "git@github.com:some/else.git"]);
        assert!(s.give(&card.seen).unwrap_err().contains("Read it once more") && s.guard.rights().is_empty());
        run(&s.dir.join("shop"), &["remote", "set-url", "origin", "https://github.com/Some/Shop"]);
        s.give(&card.seen).unwrap();
        let r = &s.guard.rights()[0];
        assert_eq!((r.project.clone(), r.own.as_deref(), r.unasked, r.folders.clone()), (s.id.to_string(), Some("Some/Shop"), false, vec![s.dir.join("shop")]));
        assert_eq!((s.card().is, rights_of(&s.guard)[&s.id.to_string()]), ("given", "given"));
        // A right alone sets nothing going. That is a tick of its own, and it is taken back the same way.
        assert!(!s.guard.rights()[0].goes && !s.card().goes);
        for goes in [true, false] {
            s.all.right_give(&s.dir, &s.guard, &s.dir, &s.id, &s.card().seen, Marks::new(), goes).unwrap();
            assert_eq!((s.guard.rights()[0].goes, s.card().goes), (goes, goes));
        }
        // What changed since then is said, and what is in force stays what was clicked.
        run(&s.dir.join("shop"), &["remote", "set-url", "origin", "git@github.com:some/else.git"]);
        s.folders(&["shop", "other"]);
        let now = s.card();
        assert!(now.changed.len() == 2 && now.changed[0].contains("no more") && now.changed[1].contains("came later"), "{:?}", now.changed);
        assert_eq!(s.guard.rights()[0].own.as_deref(), Some("Some/Shop"));
        s.guard.take(&s.id.to_string()).unwrap();
        assert_eq!((s.card().is, s.guard.rights().len()), ("none", 0));
        std::fs::remove_dir_all(&s.dir).unwrap();
    }

    #[test]
    fn the_person_marks_what_is_found_and_nothing_is_guessed() {
        let s = Set::new("rights-marks");
        let shop = s.dir.join("shop");
        std::fs::create_dir_all(shop.join(".github/workflows")).unwrap();
        std::fs::write(shop.join(".github/workflows/live.yml"), "on:\n  push:\n    branches: [live]\n").unwrap();
        std::fs::write(shop.join(".github/workflows/put.yml"), "on: workflow_dispatch\n").unwrap();
        std::fs::write(shop.join(".github/workflows/ci.yml"), "on: [push]\n").unwrap();
        std::fs::write(shop.join(".github/workflows/after.yml"), "on:\n  pull_request:\n    types: [closed]\n").unwrap();
        std::fs::create_dir_all(shop.join("web")).unwrap();
        std::fs::write(shop.join("web/package.json"), r#"{ "scripts": { "deploy": "put web" } }"#).unwrap();
        std::fs::write(shop.join("package.json"), r#"{ "scripts": { "build": "x", "deploy:dev": "put dev", "predeploy:dev": "x", "deploy-and-publish": "y" } }"#).unwrap();
        run(&shop, &["add", "."]);
        run(&shop, &["commit", "-q", "-m", "two"]);
        for b in ["trunk-2", "live", "own", "release/1"] {
            run(&shop, &["update-ref", &format!("refs/remotes/origin/{b}"), "HEAD"]);
        }
        run(&shop, &["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/trunk-2"]);
        std::fs::write(s.dir.join("let-through.jsonl"), format!("{}\n", json!({ "at": 1, "project": s.id, "what": "unmarked", "of": "make deploy-dev" }))).unwrap();
        let card = s.card();
        let said: Vec<_> = card.ways.iter().map(|w| (w.key.as_str(), w.kind, w.wanted, w.starts.len())).collect();
        assert_eq!(said, [
            ("branch trunk-2", "branch", false, 0),
            ("branch live", "branch", false, 1),
            ("branch release/1", "branch", false, 0),
            ("every push, by ci.yml", "workflow", false, 0),
            ("every merge, by after.yml", "workflow", false, 0),
            ("gh workflow run put.yml --ref trunk-2", "workflow", false, 0),
            ("script deploy:dev: x ; put dev", "script", false, 0),
            ("script deploy: put web [in web]", "script", false, 0),
            ("make deploy-dev", "command", true, 0),
        ]);
        assert!(card.ways.iter().all(|w| w.mark.is_none()), "no name says it");
        assert_eq!(card.ways[3].why, Some("It starts at every push."));
        assert_eq!(card.others, ["own"]);
        assert!(s.mark(&card.seen, &[("branch other", Mark::Test)]).is_err() && s.guard.rights().is_empty());
        s.mark(&card.seen, &[("branch trunk-2", Mark::Test), ("branch live", Mark::Production)]).unwrap();
        let marks = |s: &Set| s.card().ways.iter().filter_map(|w| Some((w.key.clone(), w.mark?))).collect::<Vec<_>>();
        let two = [("branch trunk-2".to_string(), Mark::Test), ("branch live".to_string(), Mark::Production)];
        assert_eq!(marks(&s), two);
        // Of another branch only the person can know that something goes out from it.
        let card = s.card();
        s.mark(&card.seen, &[("branch trunk-2", Mark::Test), ("branch live", Mark::Production), ("branch own", Mark::Production)]).unwrap();
        assert_eq!((marks(&s).len(), s.card().others.len()), (3, 0));
        assert_eq!(s.card().ways.iter().filter(|w| w.free).map(|w| w.key.as_str()).collect::<Vec<_>>(), ["branch own"], "without its mark that one goes through");
        s.mark(&s.card().seen, &[("branch trunk-2", Mark::Test), ("branch live", Mark::Production)]).unwrap();
        let card = s.card();
        // The person is not asked for them again after a restart, and has to give the right again.
        let next = Set { guard: Guard::default(), all: Personas::new(), id: s.id.clone(), dir: s.dir.clone() };
        next.guard.begin(&s.dir);
        assert_eq!((marks(&next), next.card().is), (two.to_vec(), "ended"));
        // Something new stands there since they read it.
        std::fs::write(shop.join("package.json"), r#"{ "scripts": { "deploy:dev": "put production" } }"#).unwrap();
        assert!(next.give(&card.seen).unwrap_err().contains("Read it once more"));
        std::fs::remove_dir_all(&s.dir).unwrap();
    }

    /// For every kind of line, with each of the marks: what the card says of it is what the guard does.
    #[cfg(unix)]
    #[test]
    fn the_card_says_what_the_guard_does() {
        let s = Set::new("rights-same");
        let shop = s.dir.join("shop");
        std::fs::create_dir_all(shop.join(".github/workflows")).unwrap();
        for (name, text) in [("live.yml", "on:\n  push:\n    branches: [live]\n"), ("put.yml", "on: workflow_dispatch\n"), ("ci.yml", "on: [push]\n"), ("after.yml", "on:\n  pull_request:\n    types: [closed]\n")] {
            std::fs::write(shop.join(".github/workflows").join(name), text).unwrap();
        }
        std::fs::create_dir_all(shop.join("web")).unwrap();
        std::fs::write(shop.join("web/package.json"), r#"{ "scripts": { "deploy": "put web" } }"#).unwrap();
        std::fs::write(shop.join("package.json"), r#"{ "scripts": { "deploy:dev": "put dev" } }"#).unwrap();
        run(&shop, &["add", "."]);
        run(&shop, &["commit", "-q", "-m", "two"]);
        for b in ["trunk-2", "live", "own", "side", "release/1"] {
            run(&shop, &["update-ref", &format!("refs/remotes/origin/{b}"), "HEAD"]);
        }
        run(&shop, &["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/trunk-2"]);
        let at = |of: &str| git(shop.to_str().unwrap(), &["rev-parse", of]).unwrap().trim().to_string();
        let base = at("HEAD");
        run(&shop, &["switch", "-qc", "own"]);
        std::fs::write(shop.join("c"), "1").unwrap();
        run(&shop, &["add", "."]);
        run(&shop, &["commit", "-q", "-m", "three"]);
        let head = at("HEAD");
        let check = json!({ "__typename": "CheckRun", "name": "a", "status": "COMPLETED", "conclusion": "SUCCESS", "checkSuite": { "workflowRun": null } });
        let last = json!({ "oid": head, "message": "three", "checkSuites": { "pageInfo": { "hasNextPage": false }, "nodes": [] }, "statusCheckRollup": { "contexts": { "pageInfo": { "hasNextPage": false }, "nodes": [check] } } });
        let pr = json!({ "title": "t", "body": "", "all": { "totalCount": 1, "nodes": [{ "commit": { "message": "three" } }] }, "state": "OPEN", "baseRefName": "trunk-2", "baseRef": { "target": { "oid": base } }, "headRefOid": head, "isCrossRepository": false, "mergeQueue": null, "changedFiles": 1, "files": { "nodes": [{ "path": "c", "changeType": "ADDED" }] }, "commits": { "nodes": [{ "commit": last }] } });
        std::fs::write(s.dir.join("said"), guard::over("trunk-2", json!([]), json!([])).to_string()).unwrap();
        std::fs::write(s.dir.join("pulls"), json!({ "data": { "repository": { "defaultBranchRef": { "name": "trunk-2", "target": { "oid": base } }, "p7": pr } } }).to_string()).unwrap();
        let gh = guard::stand_in(&s.dir);
        std::fs::write(s.dir.join("let-through.jsonl"), format!("{}\n", json!({ "at": 1, "project": s.id, "what": "unmarked", "of": "make deploy-dev" }))).unwrap();
        s.mark(&s.card().seen, &[("branch side", Mark::Test)]).unwrap();
        let card = s.card();
        assert_eq!((card.ways.len(), &card.others[..]), (10, &["own".to_string()][..]));
        let does = |key: &str, mark: Option<Mark>| {
            // The others are out of the way.
            let mut marks: Marks = card.ways.iter().filter(|w| w.key != key && !w.free).map(|w| (w.key.clone(), Mark::Test)).collect();
            marks.extend(mark.map(|m| (key.to_string(), m)));
            let (folder, command) = match key {
                k if k.starts_with("branch ") => {
                    run(&shop, &["switch", "-qC", &k[7..], &head]);
                    (shop.clone(), format!("git push origin {}", &k[7..]))
                }
                k if k.starts_with("every push, by ") => {
                    run(&shop, &["switch", "-qC", "own", &head]);
                    (shop.clone(), "git push origin own".into())
                }
                k if k.starts_with("every merge, by ") => (shop.clone(), format!("gh pr merge 7 --squash --match-head-commit {head}")),
                k if k.starts_with("script deploy:dev: ") => (shop.clone(), "npm run deploy:dev".into()),
                k if k.starts_with("script deploy: ") => (shop.join("web"), "npm run deploy".into()),
                k => (shop.clone(), k.into()),
            };
            guard::goes_on(&folder, &shop, "Some/Shop", &marks, &gh, &command)
        };
        let others = card.others.iter().map(|b| (guard::branch_key(b), true));
        for (key, free) in card.ways.iter().map(|w| (w.key.clone(), w.free)).chain(others) {
            for mark in [None, Some(Mark::Test), Some(Mark::Production)] {
                assert_eq!(does(&key, mark), guard::goes(mark, !free), "{key} with {mark:?}");
            }
        }
        std::fs::remove_dir_all(&s.dir).unwrap();
    }

    #[test]
    fn a_new_start_asks_again() {
        let s = Set::new("rights-start");
        s.give(&s.card().seen).unwrap();
        let next = Set { guard: Guard::default(), all: Personas::new(), id: s.id.clone(), dir: s.dir.clone() };
        next.guard.begin(&s.dir);
        let card = next.card();
        assert_eq!((card.is, card.changed.len(), next.guard.rights()[0].own.as_deref()), ("ended", 0, None));
        next.give(&card.seen).unwrap();
        assert_eq!((next.card().is, next.guard.rights().len()), ("given", 1));
        std::fs::remove_dir_all(&s.dir).unwrap();
    }

    #[test]
    fn worktrees_are_named_and_what_has_no_one_address_gets_nothing() {
        let s = Set::new("rights-places");
        run(&s.dir.join("shop"), &["worktree", "add", "-q", "-b", "a", "../far"]);
        run(&s.dir.join("shop"), &["worktree", "add", "-q", "-b", "b", ".trees/near"]);
        s.folders(&["shop", "far", "gone"]);
        let card = s.card();
        let said: Vec<_> = card.folders.iter().map(|p| (crate::os::slashes(&p.folder).strip_prefix(&format!("{}/", crate::os::slashes(&s.dir.to_string_lossy()))).unwrap().to_string(), p.worktree, p.elsewhere)).collect();
        assert_eq!(said, [("shop".to_string(), false, false), ("far".into(), true, true), ("shop/.trees/near".into(), true, false)]);
        s.folders(&["shop", "other"]);
        assert!(s.card().why_not.unwrap().contains("no address"));
        run(&s.dir.join("other"), &["remote", "add", "origin", "git@github.com:a/b.git"]);
        assert!(s.card().why_not.unwrap().contains("Some/Shop, a/b"));
        s.folders(&["other"]);
        for (to, why) in [("https://me:secret@example.com/a/b", "password"), ("https://secret@example.com/a", "password")] {
            run(&s.dir.join("other"), &["remote", "set-url", "origin", to]);
            let card = s.card();
            assert!(card.why_not.as_ref().unwrap().contains(why) && !serde_json::to_string(&card).unwrap().contains("secret@"), "{to}");
            assert!(s.give(&card.seen).is_err());
        }
        for to in ["https://example.com?@github.com/a/b", "http://github.com/a/b", "https://github.com:8443/a/b"] {
            run(&s.dir.join("other"), &["remote", "set-url", "origin", to]);
            let card = s.card();
            assert!(card.why_not.is_some() && card.repo.is_none() && s.give(&card.seen).is_err(), "{to}");
        }
        run(&s.dir.join("other"), &["remote", "set-url", "origin", "ssh://git@example.com/a/b"]);
        assert_eq!(s.card().repo.as_deref(), Some("ssh://git@example.com/a/b"));
        run(&s.dir.join("other"), &["remote", "set-url", "--add", "origin", "git@github.com:c/d.git"]);
        assert!(s.card().why_not.unwrap().contains("more than one"));
        s.folders(&["gone"]);
        assert!(s.card().why_not.unwrap().contains("not on this computer"));
        std::fs::remove_dir_all(&s.dir).unwrap();
    }
}
