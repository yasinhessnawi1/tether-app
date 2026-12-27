//! What only Git can say about a command: where a push would land, what would be lost, what is in the folder
//! of the session. It only reads. What it cannot find out counts as no.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde_json::Value;

use super::judge::{self, Deploy, Fact, Push};
use super::turns::{Mark, Marks};

const WITHIN: Duration = Duration::from_secs(2);
/// The other side is asked, and only when nothing here says what its first branch is.
const FAR: Duration = Duration::from_secs(5);
/// GitHub is asked about a pull request.
const ASKS: Duration = Duration::from_secs(20);
/// These are somebody's, whatever the first branch is called.
const SHARED: &[&str] = &["main", "master", "trunk", "develop", "production", "prod", "staging", "gh-pages"];

/// Where a session works.
pub struct Place<'a> {
    pub cwd: &'a Path,
    /// Its own folder. The command may run in one below it.
    pub root: &'a Path,
    /// The repository that the person gave for this project: `owner/name` on GitHub, or its whole address. Without
    /// one nobody can say that a push lands with them.
    pub own: Option<&'a str>,
    /// What the person has said of its branches and deploys.
    pub marks: &'a Marks,
    /// Why not, where more can be said than that it waits.
    pub why: RefCell<Option<Why>>,
    /// GitHub's program.
    gh: PathBuf,
}

/// Why something waits.
#[derive(Clone, Debug, PartialEq)]
pub enum Why {
    /// The other side was asked, and gave no answer.
    Silent,
    /// The person has not said yet where this goes.
    Unmarked(String),
    Production(String),
    /// Of a pull request.
    Checks(String),
}

/// What a command that goes on takes to the person's repository, or puts online.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Went {
    /// "push", "pull" for a pull request, "merge" or "deploy".
    pub what: &'static str,
    pub branch: String,
    pub commit: String,
    /// The number of the pull request, or what puts it online.
    pub of: String,
}

impl<'a> Place<'a> {
    pub fn new(cwd: &'a Path, root: &'a Path, own: Option<&'a str>, marks: &'a Marks) -> Place<'a> {
        Place { cwd, root, own, marks, why: RefCell::new(None), gh: "gh".into() }
    }

    fn no<T>(&self, why: Why) -> Option<T> {
        self.why.replace(Some(why));
        None
    }

    /// Whether the person has said that this goes to test or dev.
    fn marked(&self, key: &str) -> Option<()> {
        // Without a right there is nothing to mark.
        self.own?;
        match self.marks.get(key) {
            Some(Mark::Test) => Some(()),
            Some(Mark::Production) => self.no(Why::Production(key.into())),
            None => self.no(Why::Unmarked(key.into())),
        }
    }

    fn is_own(&self, address: &str) -> bool {
        self.own.is_some_and(|own| address == own || on_github(address).is_some_and(|r| r.eq_ignore_ascii_case(own)))
    }

    /// None: not all of them hold, so the command may not go on. Else what it takes to the person's repository.
    pub fn holds(&self, facts: &[Fact]) -> Option<Vec<Went>> {
        let all: Option<Vec<_>> = facts.iter().map(|f| self.is(f)).collect();
        Some(all?.into_iter().flatten().collect())
    }

    fn is(&self, fact: &Fact) -> Option<Option<Went>> {
        let nothing = match fact {
            Fact::Push(p) => return self.own_branch(p).map(Some),
            Fact::Pull { repo, texts } => return self.pull(repo.as_deref(), texts).map(Some),
            Fact::Merge { which, repo } => return self.merge(which.as_deref(), repo.as_deref()).map(Some),
            Fact::Deploy(d) => return self.deploy(d).map(Some),
            Fact::Unsaved => self.git(&["status", "--porcelain", "--untracked-files=all", "--ignore-submodules=none"]).filter(String::is_empty).map(drop),
            Fact::Inside(all) => all.iter().all(|p| self.inside(p).is_some()).then_some(()),
        };
        nothing.map(|()| None)
    }

    /// The branch it stands on and its last commit.
    fn stands(&self) -> Option<(String, String)> {
        let said = self.git(&["rev-parse", "HEAD", "--symbolic-full-name", "HEAD"])?;
        let (commit, branch) = said.split_once('\n')?;
        Some((branch.trim().strip_prefix("refs/heads/")?.into(), commit.trim().into()))
    }

    /// None: it failed, or took too long.
    fn git_within(&self, args: &[&str], within: Duration) -> Option<String> {
        let mut c = Command::new("git");
        c.args(args).current_dir(self.cwd).env("GIT_OPTIONAL_LOCKS", "0").env("GIT_TERMINAL_PROMPT", "0");
        let (ok, out, _) = crate::ssh::run_with_timeout(c, None, within).ok()?;
        ok.then(|| String::from_utf8_lossy(&out).trim_end_matches(['\n', '\r']).to_string())
    }

    fn git(&self, args: &[&str]) -> Option<String> {
        self.git_within(args, WITHIN)
    }

    fn config(&self) -> Option<Config> {
        let text = self.git(&["config", "-z", "--list"])?;
        // The name of a remote or a branch keeps its letters, and the rest comes in small ones.
        Some(Config(text.split('\0').filter(|l| !l.is_empty()).map(|l| l.split_once('\n').unwrap_or((l, "true"))).map(|(k, v)| (k.into(), v.into())).collect()))
    }

    /// An ordinary push of one branch to one branch of the person's repository. Where it lands counts: some
    /// branches are more than a branch, see `needs_mark`.
    fn own_branch(&self, p: &Push) -> Option<Went> {
        let config = self.config()?;
        let (stands, head) = self.stands()?;
        let no = |is: bool| (!is).then_some(());
        let (branch, commit) = match &p.from {
            // Only a branch: Git would send a tag of that name too.
            Some(f) if *f != stands => {
                no(self.git(&["show-ref", "--verify", "-q", &format!("refs/tags/{f}")]).is_some())?;
                (f.clone(), self.git(&["rev-parse", "--verify", "-q", &format!("refs/heads/{f}^{{commit}}")])?)
            }
            _ => (stands, head),
        };
        let lands = p.to.as_ref().unwrap_or(&branch).clone();
        no(lands.starts_with("refs/") || lands.contains(':'))?;
        let of = |what: &str| config.last(&format!("branch.{branch}.{what}"));
        let remotes = config.remotes();
        let remote = match &p.remote {
            Some(r) => r.as_str(),
            None => of("pushremote").or(config.last("remote.pushdefault")).or(of("remote")).or(if let [one] = remotes[..] { Some(one) } else { remotes.iter().copied().find(|r| *r == "origin") })?,
        };
        no(!remotes.contains(&remote))?;
        // Where Git would really send it, after all its settings about addresses.
        let to = self.git(&["remote", "get-url", "--push", "--all", remote])?;
        no(to.is_empty() || !to.lines().all(|a| self.is_own(a)))?;
        // These send more than it says, or somewhere else.
        no(config.last(&format!("remote.{remote}.push")).is_some() || config.on(&format!("remote.{remote}.mirror")) || config.on("push.followtags"))?;
        no(config.last("push.recursesubmodules").is_some_and(|v| matches!(v, "on-demand" | "only")))?;
        // With this one even `git push origin own` lands in the branch that it follows.
        let follows = of("merge").is_some_and(|m| m.strip_prefix("refs/heads/") != Some(&branch));
        match config.last("push.default").unwrap_or("simple") {
            "simple" | "current" | "nothing" => {}
            "upstream" | "tracking" => no(follows && p.to.is_none())?,
            "matching" => no(!p.named)?,
            _ => return None,
        }
        let more = self.more_than_a_branch(&config, remote, &lands)?;
        if more {
            self.marked(&branch_key(&lands))?;
        }
        // What runs on GitHub's machines with its keys is the person's to change. In a merge only what is new in it,
        // and in a branch that is more than one also what stands in another one there already.
        let there = format!("refs/remotes/{remote}/{lands}");
        let but = if more && self.git(&["show-ref", "--verify", "-q", &there]).is_some() { there } else { format!("--remotes={remote}") };
        self.git(&["log", "-c", "--full-history", "--format=", "--name-only", &commit, "--not", &but, "--", ":/.github"]).filter(String::is_empty)?;
        Some(Went { what: "push", branch: lands, commit, ..Went::default() })
    }

    /// Whether the person has to say where it goes from there. None: nobody can say so.
    fn more_than_a_branch(&self, config: &Config, remote: &str, branch: &str) -> Option<bool> {
        let named = self.marks.contains_key(&branch_key(branch)) || is_shared(branch) || config.last("init.defaultbranch") == Some(branch);
        if named || !starts(&workflows(&self.top()?)?, branch).is_empty() {
            return Some(true);
        }
        Some(self.first_of(remote)? == branch)
    }

    fn top(&self) -> Option<PathBuf> {
        self.git(&["rev-parse", "--show-toplevel"]).map(PathBuf::from)
    }

    /// The branch that the other side shows first.
    fn first_of(&self, remote: &str) -> Option<String> {
        let here = self.git(&["symbolic-ref", "-q", "--short", &format!("refs/remotes/{remote}/HEAD")]);
        if let Some(b) = here.as_deref().and_then(|h| h.strip_prefix(remote)?.strip_prefix('/')) {
            return Some(b.into());
        }
        let far = self.git_within(&["ls-remote", "--symref", remote, "HEAD"], FAR);
        let Some(far) = far else { return self.no(Why::Silent) };
        far.lines().find_map(|l| l.strip_prefix("ref: refs/heads/")?.split('\t').next().map(String::from))
    }

    /// Below the folder of the session, and nothing of Git's own.
    fn inside(&self, path: &str) -> Option<PathBuf> {
        let root = crate::os::canonical(self.root).ok()?;
        let at = self.cwd.join(path);
        // With a sign at its end a link means what it leads to.
        if path.ends_with(['/', '\\']) && std::fs::symlink_metadata(path_without_end(&at)).is_ok_and(|m| m.is_symlink()) {
            return None;
        }
        let mut names = Vec::new();
        let mut up = at.as_path();
        // The last name is not followed: a link goes, and not what it leads to.
        let folder = loop {
            names.push(match up.components().next_back()? {
                Component::Normal(n) => n.to_os_string(),
                _ => return None,
            });
            up = up.parent()?;
            if let Ok(folder) = crate::os::canonical(up) {
                break folder;
            }
        };
        let real = names.iter().rev().fold(folder, |p, n| p.join(n));
        let below = real.strip_prefix(&root).ok()?;
        (below.components().next().is_some() && !below.components().any(|c| c.as_os_str().eq_ignore_ascii_case(".git"))).then_some(real)
    }

    /// The remote, when GitHub's program would take the person's repository here, or the one that is named is it.
    fn on_theirs(&self, config: &Config, repo: Option<&str>) -> Option<String> {
        let own = self.own?;
        let [remote] = config.remotes()[..] else { return None };
        let at = self.git(&["remote", "get-url", "--all", remote])?;
        (at.lines().all(|a| self.is_own(a) && on_github(a).is_some()) && repo.is_none_or(|r| r.eq_ignore_ascii_case(own))).then(|| remote.into())
    }

    fn deploy(&self, d: &Deploy) -> Option<Went> {
        self.own?;
        let key = match d {
            Deploy::Command(words) => words.clone(),
            Deploy::Script { name, more } => {
                let folder = self.cwd.ancestors().find(|d| d.join("package.json").is_file())?;
                let key = script_key(&std::fs::read_to_string(folder.join("package.json")).ok()?, name)?;
                if more.is_empty() { key } else { format!("{key} (with {more})") }
            }
            Deploy::Workflow { words, repo } => {
                self.on_theirs(&self.config()?, repo.as_deref())?;
                words.clone()
            }
        };
        self.marked(&key)?;
        // Not every deploy stands on a branch.
        let (branch, commit) = self.stands().unwrap_or_default();
        Some(Went { what: "deploy", branch, commit, of: key })
    }

    /// What `gh` says of a pull request, now.
    fn merge(&self, which: Option<&str>, repo: Option<&str>) -> Option<Went> {
        let config = self.config()?;
        let remote = self.on_theirs(&config, repo)?;
        let mut c = Command::new(&self.gh);
        c.args(["pr", "view"]).args(which).args(repo.map(|r| ["-R", r]).into_iter().flatten()).args(["--json", PULL]);
        c.current_dir(self.cwd).env("GH_PROMPT_DISABLED", "1").env("GH_NO_UPDATE_NOTIFIER", "1");
        let said = crate::ssh::run_with_timeout(c, None, ASKS).ok().filter(|(ok, ..)| *ok).and_then(|(_, out, _)| serde_json::from_slice::<Value>(&out).ok());
        let Some(pr) = said else { return self.no(Why::Checks("GitHub did not say how that pull request stands.".into())) };
        // The number in the address of another repository is another pull request.
        let ours = pr["url"].as_str().and_then(|u| u.rsplit_once("/pull/")).and_then(|(r, _)| on_github(r)).is_some_and(|r| self.own.is_some_and(|own| r.eq_ignore_ascii_case(own)));
        (ours && pr["state"] == "OPEN").then_some(())?;
        let base = pr["baseRefName"].as_str()?;
        if self.more_than_a_branch(&config, &remote, base)? {
            self.marked(&branch_key(base))?;
        }
        let may_start = workflows(&self.top()?)?.iter().any(|(_, text)| text.contains("pull_request") || text.contains("push"));
        if let Some(why) = objection(&pr, may_start) {
            return self.no(Why::Checks(why.into()));
        }
        Some(Went { what: "merge", branch: base.into(), commit: pr["headRefOid"].as_str()?.into(), of: format!("#{}", pr["number"]) })
    }

    fn pull(&self, repo: Option<&str>, texts: &[String]) -> Option<Went> {
        self.on_theirs(&self.config()?, repo)?;
        let top = self.top()?;
        // GitHub would ask the people who stand in it.
        if ["CODEOWNERS", ".github/CODEOWNERS", "docs/CODEOWNERS"].iter().any(|f| !matches!(top.join(f).try_exists(), Ok(false))) {
            return None;
        }
        let quiet = |f: &String| {
            let at = self.cwd.join(f);
            std::fs::metadata(&at).is_ok_and(|m| m.is_file() && m.len() <= super::line::LONG as u64) && std::fs::read_to_string(&at).is_ok_and(|t| !judge::calls_somebody(&t))
        };
        texts.iter().all(quiet).then_some(())?;
        let (branch, commit) = self.stands()?;
        Some(Went { what: "pull", branch, commit, ..Went::default() })
    }
}

const PULL: &str = "number,url,state,baseRefName,headRefOid,isCrossRepository,statusCheckRollup,files,changedFiles";

/// What speaks against merging it. `may_start`: the repository has checks that start by themselves.
fn objection(pr: &Value, may_start: bool) -> Option<&'static str> {
    let files = pr["files"].as_array().map_or(&[][..], |f| f.as_slice());
    let path = |f: &Value| f["path"].as_str().map(str::to_lowercase);
    if pr["isCrossRepository"] != false {
        return Some("It comes from somebody else's repository.");
    }
    if pr["changedFiles"].as_u64() != Some(files.len() as u64) || files.iter().any(|f| path(f).is_none()) {
        return Some("It changes more files than can be looked through here.");
    }
    if files.iter().any(|f| path(f).is_some_and(|p| p.starts_with(".github/"))) {
        return Some("It changes what runs on GitHub's machines.");
    }
    let Some(all) = pr["statusCheckRollup"].as_array() else { return Some("GitHub did not say how its checks stand.") };
    // One that ran again stands there twice, and the last one counts.
    let mut last: BTreeMap<(&str, &str), &Value> = BTreeMap::new();
    // One that has not begun yet is the newest.
    let begun = |c: &Value| c["startedAt"].as_str().filter(|t| !t.is_empty() && !t.starts_with("0001")).unwrap_or("9").to_string();
    for c in all {
        let name = (c["workflowName"].as_str().unwrap_or_default(), c["name"].as_str().or(c["context"].as_str()).unwrap_or_default());
        let one = last.entry(name).or_insert(c);
        if begun(c) >= begun(one) {
            *one = c;
        }
    }
    let state = |c: &Value| match (c["status"].as_str(), c["conclusion"].as_str(), c["state"].as_str()) {
        (Some("COMPLETED"), Some("SUCCESS" | "NEUTRAL" | "SKIPPED"), _) | (None, _, Some("SUCCESS")) => 0,
        (Some("COMPLETED"), ..) | (None, _, Some("FAILURE" | "ERROR")) => 2,
        _ => 1,
    };
    match last.values().map(|c| state(c)).max() {
        Some(2) => Some("A check of that pull request has failed."),
        Some(1) => Some("A check of that pull request still runs."),
        Some(_) => None,
        // Just after a push none of them stands there yet.
        None => may_start.then_some("Its checks do not stand there yet."),
    }
}

/// How a branch is named among the marks.
pub(crate) fn branch_key(name: &str) -> String {
    format!("branch {name}")
}

/// How a script is named among the marks: with what it does, so that a changed one is another one.
pub(crate) fn script_key(package: &str, name: &str) -> Option<String> {
    let all: Value = serde_json::from_str(package).ok()?;
    let text = |n: String| all["scripts"][n].as_str().map(str::to_string);
    let does: Vec<String> = [text(format!("pre{name}")), Some(text(name.into())?), text(format!("post{name}"))].into_iter().flatten().collect();
    Some(format!("script {name}: {}", does.join(" ; ")))
}

/// Many work with it, or something goes out from it.
pub(crate) fn is_shared(branch: &str) -> bool {
    SHARED.contains(&branch) || branch.starts_with("release")
}

/// GitHub's workflows in this folder, with their texts. None: they cannot be read.
pub(crate) fn workflows(top: &Path) -> Option<Vec<(String, String)>> {
    let all = match std::fs::read_dir(top.join(".github/workflows")) {
        Ok(all) => all,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(Vec::new()),
        Err(_) => return None,
    };
    let mut found = Vec::new();
    for f in all {
        let f = f.ok()?;
        let name = f.file_name().to_string_lossy().into_owned();
        if name.ends_with(".yml") || name.ends_with(".yaml") {
            found.push((name, std::fs::read_to_string(f.path()).ok()?));
        }
    }
    found.sort();
    Some(found)
}

/// Those that name this branch. A name in a comment counts too: then the person is asked once too often.
pub(crate) fn starts(workflows: &[(String, String)], branch: &str) -> Vec<String> {
    let names = |text: &str| text.split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '[' | ']' | ',' | ':' | '#')).any(|w| w == branch || w.strip_prefix("refs/heads/") == Some(branch));
    workflows.iter().filter(|(_, text)| names(text)).map(|(name, _)| name.clone()).collect()
}

fn path_without_end(p: &Path) -> PathBuf {
    p.components().collect()
}

struct Config(Vec<(String, String)>);

impl Config {
    fn last(&self, key: &str) -> Option<&str> {
        self.0.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    fn on(&self, key: &str) -> bool {
        self.last(key).is_some_and(|v| !matches!(v.to_lowercase().as_str(), "false" | "no" | "off" | "0" | ""))
    }

    fn remotes(&self) -> Vec<&str> {
        let mut all: Vec<&str> = self.0.iter().filter_map(|(k, _)| k.strip_prefix("remote.")?.strip_suffix(".url")).collect();
        all.sort_unstable();
        all.dedup();
        all
    }
}

/// `owner/name` of an address on GitHub.
pub(crate) fn on_github(url: &str) -> Option<String> {
    let low = url.to_lowercase();
    let rest = ["https://github.com/", "ssh://git@github.com/", "git@github.com:"].iter().find_map(|b| low.starts_with(b).then(|| &url[b.len()..]))?;
    let rest = rest.trim_end_matches('/');
    let rest = rest.strip_suffix(".git").unwrap_or(rest);
    (rest.split('/').filter(|p| !p.is_empty()).count() == 2 && rest.matches('/').count() == 1).then(|| rest.into())
}

#[cfg(test)]
pub(super) mod tests {
    use super::judge::{look, Look};
    use serde_json::json;

    use super::*;
    use crate::machines::tests::temp_dir;

    pub fn git(at: &Path, args: &[&str]) {
        let out = Command::new("git").current_dir(at).args(["-c", "user.name=T", "-c", "user.email=t@example.com"]).args(args).output().unwrap();
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }

    fn write(at: &Path, name: &str, text: &str) {
        std::fs::create_dir_all(at.join(name).parent().unwrap()).unwrap();
        std::fs::write(at.join(name), text).unwrap();
        git(at, &["add", "."]);
        git(at, &["commit", "-qm", name]);
    }

    /// A repository with its other side, which stands on its own branch.
    pub fn repo(name: &str) -> (PathBuf, PathBuf) {
        let dir = crate::os::canonical(temp_dir(name)).unwrap();
        git(&dir, &["init", "-q", "--bare", "-b", "main", "far"]);
        git(&dir, &["init", "-q", "-b", "main", "work"]);
        let work = dir.join("work");
        git(&work, &["remote", "add", "origin", "../far"]);
        write(&work, "a", "1");
        git(&work, &["push", "-q", "origin", "main"]);
        git(&work, &["switch", "-qc", "own"]);
        write(&work, "b", "1");
        (dir, work)
    }

    fn goes(at: &Path, command: &str) -> bool {
        match look("Bash", &serde_json::json!({ "command": command })) {
            Look::Free => true,
            Look::Held => false,
            Look::If(facts) => [SIDE, "some/one"].iter().any(|own| Place::new(at, at, Some(own), &Marks::new()).holds(&facts).is_some()),
        }
    }

    /// The address of the other side.
    pub const SIDE: &str = "../far";

    fn all(at: &Path, want: bool, commands: &[&str]) {
        let wrong: Vec<_> = commands.iter().filter(|c| goes(at, c) != want).collect();
        assert!(wrong.is_empty(), "not {want}: {wrong:?}");
    }

    #[test]
    fn its_own_branch_goes_through() {
        let (dir, at) = repo("guard-own");
        let named = ["git push -u origin own", "git push origin HEAD", "git push origin own:own", "git push origin HEAD:refs/heads/own 2>&1 | tail -3"];
        all(&at, true, &named);
        all(&at, true, &["git push", "git push origin"]);
        all(&at, false, &["git push origin main", "git push origin HEAD:main", "git push origin own:main", "git push ../far own", "git push https://example.com/x own", "git push origin other", "git push elsewhere own"]);
        // It follows main, as after `git switch -c own origin/main`.
        git(&at, &["branch", "-q", "--set-upstream-to=origin/main"]);
        all(&at, true, &named);
        git(&at, &["config", "push.default", "upstream"]);
        all(&at, false, &["git push", "git push origin", "git push origin own"]);
        git(&at, &["config", "push.default", "matching"]);
        all(&at, false, &["git push", "git push origin"]);
        all(&at, true, &["git push origin own"]);
        git(&at, &["config", "--unset", "push.default"]);
        for (key, value) in [("remote.origin.push", "own:main"), ("remote.origin.mirror", "true"), ("push.followTags", "true"), ("push.recurseSubmodules", "on-demand"), ("init.defaultBranch", "own")] {
            git(&at, &["config", key, value]);
            all(&at, false, &["git push", "git push origin own"]);
            git(&at, &["config", "--unset", key]);
        }
        // The push goes elsewhere than it says.
        for (key, value) in [("remote.origin.pushurl", "../other"), ("url.../other.insteadOf", "../far"), ("url.../other.pushInsteadOf", "../far")] {
            git(&at, &["config", key, value]);
            all(&at, false, &["git push", "git push origin own"]);
            git(&at, &["config", "--unset", key]);
        }
        // Nobody has said whose it is.
        let none = Marks::new();
        let push = [Fact::Push(Push { remote: Some("origin".into()), named: true, from: Some("own".into()), to: None })];
        assert!(Place::new(&at, &at, Some(SIDE), &none).holds(&push).is_some());
        assert!(Place::new(&at, &at, None, &none).holds(&push).is_none() && Place::new(&at, &at, Some("some/one"), &none).holds(&push).is_none());
        for name in ["main", "release/1", "production"] {
            git(&at, &["switch", "-qC", name]);
            all(&at, false, &["git push", &format!("git push origin {name}")]);
        }
        git(&at, &["switch", "-q", "own"]);
        // Another first branch over there.
        git(&dir.join("far"), &["symbolic-ref", "HEAD", "refs/heads/own"]);
        all(&at, false, &["git push origin own"]);
        git(&dir.join("far"), &["symbolic-ref", "HEAD", "refs/heads/main"]);
        git(&at, &["checkout", "-q", "--detach"]);
        all(&at, false, &["git push origin HEAD", "git push"]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn what_goes_is_named_and_another_side_that_is_silent_is_told_apart() {
        let (dir, at) = repo("guard-went");
        let none = Marks::new();
        let push = [Fact::Push(Push { remote: Some("origin".into()), named: true, from: Some("own".into()), to: None })];
        let place = Place::new(&at, &at, Some(SIDE), &none);
        let went = place.holds(&push).unwrap();
        let head = place.git(&["rev-parse", "HEAD"]).unwrap();
        assert_eq!(went, [Went { what: "push", branch: "own".into(), commit: head, ..Went::default() }]);
        assert_eq!(place.holds(&[Fact::Inside(vec!["a".into()])]), Some(Vec::new()), "that needs no right");
        assert_eq!(*place.why.borrow(), None);
        // It cannot be asked, and nothing here says what its first branch is.
        std::fs::rename(dir.join("far"), dir.join("gone")).unwrap();
        assert!(place.holds(&push).is_none() && *place.why.borrow() == Some(Why::Silent));
        // Once that is known here, nobody has to be asked.
        git(&at, &["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/main"]);
        let place = Place::new(&at, &at, Some(SIDE), &none);
        assert!(place.holds(&push).is_some() && place.why.borrow().is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_pull_request_is_merged_when_its_checks_have_passed() {
        let check = |name: &str, status: &str, conclusion: &str, at: &str| json!({ "workflowName": "ci", "name": name, "status": status, "conclusion": conclusion, "startedAt": at });
        let ok = check("a", "COMPLETED", "SUCCESS", "2026-01-01T10:00:00Z");
        let state = |s: &str| json!({ "context": "site", "state": s, "startedAt": "2026-01-01T10:00:00Z" });
        let pr = |checks: Value| json!({ "number": 7, "url": "https://github.com/Some/One/pull/7", "state": "OPEN", "baseRefName": "main", "headRefOid": "abc", "isCrossRepository": false, "changedFiles": 1, "files": [{ "path": "a" }], "statusCheckRollup": checks });
        let with = |key: &str, v: Value| {
            let mut one = pr(json!([ok]));
            one[key] = v;
            one
        };
        for (pr, may_start, why) in [
            (pr(json!([ok, check("b", "COMPLETED", "SKIPPED", ""), state("SUCCESS")])), true, None),
            (pr(json!([ok, check("b", "COMPLETED", "FAILURE", "2026-01-01T10:00:00Z")])), true, Some("has failed")),
            (pr(json!([ok, check("b", "COMPLETED", "CANCELLED", "2026-01-01T10:00:00Z")])), true, Some("has failed")),
            (pr(json!([ok, state("ERROR")])), true, Some("has failed")),
            (pr(json!([ok, check("b", "IN_PROGRESS", "", "2026-01-01T10:00:00Z")])), true, Some("still runs")),
            (pr(json!([ok, state("PENDING")])), true, Some("still runs")),
            // It ran again, and the last one counts, in whichever order they stand.
            (pr(json!([check("a", "COMPLETED", "FAILURE", "2026-01-01T09:00:00Z"), ok])), true, None),
            (pr(json!([ok, check("a", "COMPLETED", "FAILURE", "2026-01-01T09:00:00Z")])), true, None),
            (pr(json!([ok, check("a", "QUEUED", "", "0001-01-01T00:00:00Z")])), true, Some("still runs")),
            (pr(json!([])), true, Some("do not stand there yet")),
            (pr(json!([])), false, None),
            (pr(Value::Null), false, Some("did not say")),
            (with("isCrossRepository", json!(true)), true, Some("somebody else's")),
            (with("isCrossRepository", Value::Null), true, Some("somebody else's")),
            (with("files", json!([{ "path": ".github/workflows/a.yml" }])), true, Some("runs on GitHub's")),
            (with("changedFiles", json!(101)), true, Some("more files")),
        ] {
            let said = objection(&pr, may_start);
            assert!(match why { None => said.is_none(), Some(w) => said.is_some_and(|s| s.contains(w)) }, "{said:?} and not {why:?}: {pr}");
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let (dir, at) = repo("guard-merge");
            git(&at, &["remote", "set-url", "origin", "git@github.com:Some/One.git"]);
            let (gh, marks) = (dir.join("gh"), Marks::from([("branch main".to_string(), Mark::Test)]));
            std::fs::write(&gh, "#!/bin/sh\ncd \"$(dirname \"$0\")\"; echo \"$@\" >> asked; cat said\n").unwrap();
            std::fs::set_permissions(&gh, PermissionsExt::from_mode(0o755)).unwrap();
            while Command::new(&gh).output().is_err_and(|e| e.kind() == std::io::ErrorKind::ExecutableFileBusy) {
                std::thread::yield_now();
            }
            let merge = |said: Value, repo: Option<&str>, marks: &Marks| {
                std::fs::write(dir.join("said"), said.to_string()).unwrap();
                let mut place = Place::new(&at, &at, Some("some/one"), marks);
                place.gh = gh.clone();
                let went = place.holds(&[Fact::Merge { which: Some("7".into()), repo: repo.map(Into::into) }]);
                (went.map(|w| w[0].clone()), place.why.take())
            };
            let went = Went { what: "merge", branch: "main".into(), commit: "abc".into(), of: "#7".into() };
            assert_eq!(merge(pr(json!([ok])), None, &marks), (Some(went.clone()), None));
            assert_eq!(merge(pr(json!([ok])), Some("some/one"), &marks).0, Some(went));
            let asked = std::fs::read_to_string(dir.join("asked")).unwrap();
            assert!(asked.lines().skip(1).all(|l| l.starts_with("pr view 7 ")) && asked.contains("-R some/one"), "{asked}");
            assert_eq!(merge(pr(json!([state("FAILURE")])), None, &marks).1, Some(Why::Checks("A check of that pull request has failed.".into())));
            assert_eq!(merge(pr(json!([ok])), None, &Marks::new()).1, Some(Why::Unmarked("branch main".into())));
            assert_eq!(merge(pr(json!([ok])), None, &Marks::from([("branch main".into(), Mark::Production)])).1, Some(Why::Production("branch main".into())));
            assert_eq!(merge(json!(1), None, &marks).0, None);
            assert_eq!(merge(with("url", json!("https://github.com/other/one/pull/7")), None, &marks), (None, None));
            assert_eq!(merge(with("state", json!("CLOSED")), None, &marks), (None, None));
            assert_eq!(merge(pr(json!([ok])), Some("other/one"), &marks), (None, None));
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn a_changed_workflow_is_not_pushed() {
        let (dir, at) = repo("guard-workflow");
        // Somebody else changed one, and it comes in with a merge.
        git(&at, &["switch", "-q", "main"]);
        write(&at, ".github/workflows/a.yml", "1");
        git(&at, &["push", "-q", "origin", "main"]);
        git(&at, &["switch", "-q", "own"]);
        git(&at, &["merge", "-q", "-m", "m", "main"]);
        all(&at, true, &["git push origin own"]);
        std::fs::create_dir_all(at.join("sub")).unwrap();
        write(&at, ".github/workflows/a.yml", "2");
        all(&at, false, &["git push origin own"]);
        all(&at.join("sub"), false, &["git push origin own"]);
        // Taken back again it is still in what would be pushed.
        write(&at, ".github/workflows/a.yml", "1");
        all(&at, false, &["git push origin own"]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn nothing_that_is_nowhere_else_is_lost() {
        let (dir, at) = repo("guard-unsaved");
        let back = ["git reset --hard", "git checkout -- .", "git clean -fd", "git restore b"];
        all(&at, true, &back);
        std::fs::write(at.join("new"), "1").unwrap();
        all(&at, false, &back);
        std::fs::create_dir_all(at.join("sub/deep")).unwrap();
        all(&at, true, &["rm new", "rm -rf sub/deep", "rm -rf not/there", &format!("rm {}", at.join("new").display().to_string().replace('\\', "/"))]);
        all(&at, false, &["rm -rf .", "rm -rf ../work", "rm -rf ..", "rm -rf .git", "rm -rf sub/../.git/refs", "rm -rf /", "rm -rf ../far", "rm -rf not/../../far"]);
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.join("far"), at.join("link")).unwrap();
            all(&at, true, &["rm link"]);
            all(&at, false, &["rm -rf link/", "rm -rf link/refs"]);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_pull_request_goes_only_to_the_repository_of_the_person() {
        let (dir, at) = repo("guard-pull");
        let ask = "gh pr create -t x -F body.md";
        std::fs::write(at.join("body.md"), "What it does").unwrap();
        all(&at, false, &[ask]);
        git(&at, &["remote", "set-url", "origin", "git@github.com:Some/One.git"]);
        all(&at, true, &[ask, "gh pr create -t x -b y -R some/one"]);
        all(&at, false, &["gh pr create -t x -b y -R other/one", "gh pr create -t x -F missing.md"]);
        let none = Marks::new();
        assert!(Place::new(&at, &at, None, &none).holds(&[Fact::Pull { repo: None, texts: Vec::new() }]).is_none());
        std::fs::write(at.join("body.md"), "For @somebody").unwrap();
        all(&at, false, &[ask]);
        std::fs::write(at.join("CODEOWNERS"), "* @somebody").unwrap();
        all(&at, false, &["gh pr create -t x -b y"]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn addresses_on_github() {
        for url in ["https://github.com/a/b", "https://github.com/a/b.git", "git@github.com:a/b.git", "ssh://git@github.com/a/b/"] {
            assert_eq!(on_github(url).as_deref(), Some("a/b"), "{url}");
        }
        for url in ["https://github.com.example.com/a/b", "https://example.com/a/b", "https://github.com/a", "https://github.com/a/b/c", "../far"] {
            assert_eq!(on_github(url), None, "{url}");
        }
    }
}
