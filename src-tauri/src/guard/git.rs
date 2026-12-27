//! What only Git can say about a command: where a push would land, what would be lost, what is in the folder
//! of the session. It only reads. What it cannot find out counts as no.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde_json::Value;

use super::filter;
use super::judge::{self, Deploy, Fact, Push};
use super::turns::{Mark, Marks};

const WITHIN: Duration = Duration::from_secs(2);
/// The other side is asked about the branch before each push.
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
    /// The folders that the person gave: what lands has to come from a repository of theirs.
    pub homes: Vec<PathBuf>,
    /// Why not, where more can be said than that it waits.
    pub why: RefCell<Option<Why>>,
    /// What a session is told besides, or nothing.
    pub also: RefCell<String>,
    /// GitHub's program.
    gh: PathBuf,
}

/// What the other side says of a branch.
struct Over {
    first: String,
    /// The open pull requests that go into it, by their number and their last commit.
    into: Vec<(String, String)>,
    /// One from this branch that GitHub merges by itself.
    goes_later: Option<String>,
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
    Else(String),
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
        Place { cwd, root, own, marks, homes: vec![root.into()], why: RefCell::new(None), also: RefCell::default(), gh: "gh".into() }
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
            is if goes(is.copied(), true) => Some(()),
            Some(_) => self.no(Why::Production(key.into())),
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
        if judge::lands_there(fact) || matches!(fact, Fact::Pull { .. }) {
            self.own?;
            self.at_home()?;
        }
        let nothing = match fact {
            Fact::Push(p) => return self.own_branch(p).map(Some),
            Fact::Pull { repo, base, head, texts } => return self.pull(repo.as_deref(), base.as_deref(), head.as_deref(), texts).map(Some),
            Fact::Merge { number, repo, commit } => return self.merge(number, repo.as_deref(), commit.as_deref()).map(Some),
            Fact::Deploy(d) => return self.deploy(d).map(Some),
            Fact::Unsaved => self.git(&["status", "--porcelain", "--untracked-files=all", "--ignore-submodules=none"]).filter(String::is_empty).map(drop),
            Fact::In(_) => Some(()),
            Fact::Inside(all) => all.iter().all(|p| self.inside(p).is_some()).then_some(()),
        };
        nothing.map(|()| None)
    }

    /// This is a repository of the person's or a worktree of one. In a copy that a session has made, all that is
    /// asked here could be made up.
    fn at_home(&self) -> Option<()> {
        let said = self.git(&["rev-parse", "--is-bare-repository", "--git-common-dir"])?;
        let common = crate::os::canonical(self.cwd.join(said.strip_prefix("false\n")?)).ok()?;
        let is_it = |home: &PathBuf| {
            let own = home.join(".git");
            if own.is_dir() {
                return crate::os::canonical(own).is_ok_and(|o| o == common);
            }
            let at = Place::new(home, home, None, self.marks);
            at.git(&["rev-parse", "--git-common-dir"]).and_then(|c| crate::os::canonical(home.join(c)).ok()).is_some_and(|o| o == common)
        };
        self.homes.iter().any(is_it).then_some(())
    }

    /// None: Git did not say.
    fn is_there(&self, name: &str) -> Option<bool> {
        Some(self.git(&["for-each-ref", "--format=%(refname)", name])?.lines().any(|l| l == name))
    }

    /// The branch it stands on and its last commit.
    fn stands(&self) -> Option<(String, String)> {
        let said = self.git(&["rev-parse", "HEAD", "--symbolic-full-name", "HEAD"])?;
        let (commit, branch) = said.split_once('\n')?;
        Some((branch.trim().strip_prefix("refs/heads/")?.into(), commit.trim().into()))
    }

    fn git_within(&self, args: &[&str], within: Duration) -> Option<String> {
        said(self.cwd, args, None, within).map(|out| String::from_utf8_lossy(&out).trim_end_matches(['\n', '\r']).to_string())
    }

    fn git(&self, args: &[&str]) -> Option<String> {
        self.git_within(args, WITHIN)
    }

    fn config(&self) -> Option<Config> {
        let text = self.git(&["config", "-z", "--list"])?;
        // The name of a remote or a branch keeps its letters, and the rest comes in small ones.
        Some(Config(text.split('\0').filter(|l| !l.is_empty()).map(|l| l.split_once('\n').unwrap_or((l, "true"))).map(|(k, v)| (k.into(), v.into())).collect()))
    }

    /// A push of one branch to the branch of the same name in the person's repository. Where it lands counts: some
    /// branches are more than a branch, see `may_land`.
    fn own_branch(&self, p: &Push) -> Option<Went> {
        let config = self.config()?;
        let (stands, head) = self.stands()?;
        let no = |is: bool| (!is).then_some(());
        let (branch, commit) = match &p.branch {
            Some(b) if *b != stands => (b.clone(), self.git(&["rev-parse", "--verify", "-q", &format!("refs/heads/{b}^{{commit}}")])?),
            _ => (stands, head),
        };
        no(!judge::is_branch(&branch) || branch == "HEAD" || self.git(&["check-ref-format", "--branch", &branch])? != branch)?;
        // Git would not know which of the two is meant, or send that one.
        no(self.is_there(&format!("refs/tags/{branch}"))? || self.is_there("refs/tags/HEAD")?)?;
        // One that only points to another branch lands there.
        no(!self.git(&["for-each-ref", "--format=%(symref)", &format!("refs/heads/{branch}")])?.is_empty())?;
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
        no(config.last(&format!("remote.{remote}.push")).is_some() || config.on(&format!("remote.{remote}.mirror")) || config.on("push.followtags") || config.last("push.pushoption").is_some())?;
        no(config.on("submodule.recurse") || config.last("push.recursesubmodules").is_some_and(|v| matches!(v, "on-demand" | "only")))?;
        // With this one even `git push origin own` lands in the branch that it follows.
        let follows = of("merge").is_some_and(|m| m.strip_prefix("refs/heads/") != Some(&branch));
        match config.last("push.default").unwrap_or("simple") {
            "simple" | "current" | "nothing" => {}
            "upstream" | "tracking" => no(follows)?,
            "matching" => no(p.remote.is_none())?,
            _ => return None,
        }
        let over = self.over_there(remote, &branch)?;
        if let Some(n) = over.goes_later {
            return self.no(Why::Else(format!("For pull request #{n} somebody has turned on that GitHub merges it by itself, and they have not seen this commit.")));
        }
        // GitHub counts a pull request as merged once its last commit is in the branch it goes into.
        let merged = self.are_in(&over.into, &commit)?;
        for (n, last) in &merged {
            let pr = &self.asks_github(PULL, &[("-F", "p", n.as_str())], FAR)["pullRequest"];
            let said = if pr["headRefOid"] == last.as_str() { objection(pr) } else { Some("GitHub did not say how it stands.") };
            if let Some(why) = said {
                return self.no(Why::Checks(format!("This push would merge pull request #{n}. {why}")));
            }
            self.also.replace(format!("This push would merge pull request #{n}."));
        }
        let first = over.first;
        let more = self.may_land(&config, remote, &branch, &first, &commit, !merged.is_empty())?;
        // What runs on GitHub's machines with its keys is the person's to change. In a merge only what is new in it,
        // and in a branch that is more than one also what stands in another one there already.
        let there = format!("refs/remotes/{remote}/{branch}");
        let known = self.is_there(&there)?;
        let but = if more && known { there.clone() } else { format!("--remotes={remote}") };
        let ci = |before: &[&str]| self.git(&[before, &["--"], CI].concat()).filter(String::is_empty);
        ci(&["log", "-c", "--full-history", "--format=", "--name-only", &commit, "--not", &but])?;
        // A merge can also bring back an old one, and then none of its commits says so.
        if more {
            let before = if known { there } else { format!("refs/remotes/{remote}/{first}") };
            ci(&["diff", "--name-only", "--no-renames", &before, &commit])?;
        }
        if skips(&self.git(&["log", "-1", "--format=%B", &commit])?) {
            return self.no(Why::Else(SKIPS.into()));
        }
        Some(Went { what: "push", branch, commit, ..Went::default() })
    }

    /// Whether something may land in this branch, by what the person has said: of the branch, when it is more than
    /// one, and of each workflow that a push to it starts. Some(true): it is more than a branch. `commit`: what is
    /// pushed. GitHub takes the workflows that stand there. `merge`: a pull request is closed with it.
    fn may_land(&self, config: &Config, remote: &str, branch: &str, first: &str, commit: &str, merge: bool) -> Option<bool> {
        let there = format!("refs/remotes/{remote}/{first}");
        if self.git(&["show-ref", "--verify", "-q", &there]).is_none() {
            return self.no(Why::Else(format!("What starts at a push stands in {first} of {remote}, and that is not known here. Run `git fetch {remote}` first.")));
        }
        let trees = [workflows(self.cwd, commit)?, workflows(self.cwd, &there)?];
        let w = wants(branch, first, config.last("init.defaultbranch"), &trees);
        let key = branch_key(branch);
        let more = w.branch || self.marks.contains_key(&key);
        let keys = w.merge.iter().filter(|_| merge).map(|n| merge_key(n)).chain(more.then_some(key)).chain(w.every.iter().map(|(n, _)| push_key(n)));
        // What is production is said first.
        let keys: Vec<_> = keys.collect();
        if let Some(k) = keys.iter().find(|k| self.marks.get(*k) == Some(&Mark::Production)) {
            return self.no(Why::Production(k.clone()));
        }
        for k in &keys {
            self.marked(k)?;
        }
        Some(more)
    }

    /// What the other side says of a branch, now. What stands here of its first branch is as old as the copy, and no
    /// fetch changes it. Only GitHub has pull requests.
    fn over_there(&self, remote: &str, branch: &str) -> Option<Over> {
        const ASKED: &str = "query($o:String!,$n:String!,$b:String!){repository(owner:$o,name:$n){defaultBranchRef{name} \
            into:pullRequests(states:OPEN,baseRefName:$b,first:100){totalCount nodes{number headRefOid}} \
            from:pullRequests(states:OPEN,headRefName:$b,first:100){totalCount nodes{number isCrossRepository autoMergeRequest{enabledAt}}}}}";
        if on_github(&self.git(&["remote", "get-url", "--push", remote])?).is_none() {
            let far = self.git_within(&["ls-remote", "--symref", remote, "HEAD"], FAR);
            let Some(far) = far else { return self.no(Why::Silent) };
            let first = far.lines().find_map(|l| l.strip_prefix("ref: refs/heads/")?.split('\t').next().map(String::from))?;
            return Some(Over { first, into: Vec::new(), goes_later: None });
        }
        let all = self.asks_github(ASKED, &[("-f", "b", branch)], FAR);
        let list = |of: &str| all[of]["nodes"].as_array().filter(|l| all[of]["totalCount"].as_u64().is_some_and(|n| n >= l.len() as u64)).cloned();
        let (Some(first), Some(into), Some(from)) = (all["defaultBranchRef"]["name"].as_str(), list("into"), list("from")) else { return self.no(Why::Silent) };
        if [("into", &into), ("from", &from)].iter().any(|(of, l)| all[*of]["totalCount"] != l.len()) {
            return self.no(Why::Else("There are more open pull requests for this branch than can be looked through here.".into()));
        }
        let into = into.iter().map(|p| Some((p["number"].as_u64()?.to_string(), p["headRefOid"].as_str()?.to_string()))).collect::<Option<_>>()?;
        // One from another repository only has a branch of the same name.
        let goes_later = from.iter().find(|p| p["isCrossRepository"] != true && !p["autoMergeRequest"].is_null()).map(|p| p["number"].to_string());
        Some(Over { first: first.into(), into, goes_later })
    }

    /// Those whose last commit stands in this one or before it.
    fn are_in(&self, all: &[(String, String)], commit: &str) -> Option<Vec<(String, String)>> {
        if all.is_empty() {
            return Some(Vec::new());
        }
        all.iter().all(|(_, c)| c.len() >= 40 && c.bytes().all(|b| b.is_ascii_hexdigit())).then_some(())?;
        let asked: String = all.iter().map(|(_, c)| format!("{c}\n")).collect();
        let text = |args: &[&str], input: &str| said(self.cwd, args, Some(input.as_bytes()), WITHIN).and_then(|o| String::from_utf8(o).ok());
        // A commit that is not here cannot be in one that is.
        let here = text(&["cat-file", "--batch-check=%(objectname)"], &asked)?;
        let here: Vec<&str> = here.lines().filter(|l| !l.contains(' ')).collect();
        let outside = if here.is_empty() { String::new() } else { text(&["rev-list", "--stdin"], &format!("{}\n^{commit}\n", here.join("\n")))? };
        let outside: std::collections::BTreeSet<&str> = outside.lines().collect();
        Some(all.iter().filter(|(_, c)| here.contains(&c.as_str()) && !outside.contains(c.as_str())).cloned().collect())
    }

    /// What GitHub says of the person's repository. Null: nothing.
    fn asks_github(&self, query: &str, given: &[(&str, &str, &str)], within: Duration) -> Value {
        let Some((owner, name)) = self.own.and_then(|o| o.split_once('/')) else { return Value::Null };
        let mut c = Command::new(&self.gh);
        c.args(["api", "graphql", "--hostname", "github.com", "-f", &format!("query={query}")]);
        for (how, name, value) in [("-f", "o", owner), ("-f", "n", name)].iter().chain(given) {
            c.args([*how, &format!("{name}={value}")]);
        }
        c.current_dir(self.cwd).env("GH_PROMPT_DISABLED", "1").env("GH_NO_UPDATE_NOTIFIER", "1");
        let said = crate::ssh::run_with_timeout(c, None, within).ok().filter(|(ok, ..)| *ok).and_then(|(_, out, _)| serde_json::from_slice::<Value>(&out).ok());
        said.unwrap_or_default()["data"]["repository"].clone()
    }

    fn top(&self) -> Option<PathBuf> {
        self.git(&["rev-parse", "--show-toplevel"]).map(PathBuf::from)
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
        // What the person has told GitHub's program, or this session was started with.
        let leads = config.last(&format!("remote.{remote}.gh-resolved")).is_some_and(|r| r != "base") || ["GH_REPO", "GH_HOST"].iter().any(|n| std::env::var_os(n).is_some());
        if leads {
            return None;
        }
        let at = self.git(&["remote", "get-url", "--all", remote])?;
        (at.lines().all(|a| self.is_own(a) && on_github(a).is_some()) && repo.is_none_or(|r| r.eq_ignore_ascii_case(own))).then(|| remote.into())
    }

    /// This folder as seen from the top of its repository, which has to be the person's. "." is the top.
    fn folder(&self) -> Option<String> {
        let config = self.config()?;
        let remotes = config.remotes();
        let remote = remotes.iter().find(|r| **r == "origin").or(if let [one] = &remotes[..] { Some(one) } else { None })?;
        let to = self.git(&["remote", "get-url", "--push", "--all", remote])?;
        (!to.is_empty() && to.lines().all(|a| self.is_own(a))).then_some(())?;
        let below = self.git(&["rev-parse", "--show-prefix"])?;
        Some(if below.is_empty() { ".".into() } else { below.trim_end_matches('/').into() })
    }

    fn deploy(&self, d: &Deploy) -> Option<Went> {
        self.own?;
        let key = match d {
            Deploy::Command(words) => in_folder(words, &self.folder()?),
            Deploy::Script { name, more } => {
                let key = script_key(&std::fs::read_to_string(self.cwd.join("package.json")).ok()?, name)?;
                in_folder(&if more.is_empty() { key } else { format!("{key} (with {more})") }, &self.folder()?)
            }
            Deploy::Workflow { words, repo } => {
                self.on_theirs(&self.config()?, repo.as_deref())?;
                words.clone()
            }
        };
        // npm would take the script from elsewhere, or run it in its own way.
        let npm = |at: &Path| std::fs::read_to_string(at.join(".npmrc")).is_ok_and(|t| ["workspace", "script-shell", "shell-emulator", "prefix"].iter().any(|k| t.contains(k)));
        if matches!(d, Deploy::Script { .. }) && (npm(self.cwd) || npm(&self.top()?)) {
            return None;
        }
        self.marked(&key)?;
        // Not every deploy stands on a branch.
        let (branch, commit) = self.stands().unwrap_or_default();
        Some(Went { what: "deploy", branch, commit, of: key })
    }

    /// What GitHub says of a pull request, now.
    fn merge(&self, number: &str, repo: Option<&str>, commit: Option<&str>) -> Option<Went> {
        let config = self.config()?;
        let remote = self.on_theirs(&config, repo)?;
        let all = &self.asks_github(PULL, &[("-F", "p", number)], ASKS);
        let pr = &all["pullRequest"];
        let (Some(head), Some(base)) = (pr["headRefOid"].as_str(), pr["baseRefName"].as_str()) else {
            return self.no(Why::Checks("GitHub did not say how that pull request stands.".into()));
        };
        (pr["state"] == "OPEN" && judge::is_branch(base)).then_some(())?;
        if let Some(why) = objection(pr) {
            return self.no(Why::Checks(why.into()));
        }
        // It lands with the workflows of its base, as nothing in it changes one. They have to be known here as they
        // are there now.
        let there = format!("refs/remotes/{remote}/{base}");
        let first = &all["defaultBranchRef"];
        let (first, first_now) = (first["name"].as_str()?, first["target"]["oid"].as_str()?);
        for (branch, now) in [(base, pr["baseRef"]["target"]["oid"].as_str()?), (first, first_now)] {
            if self.git(&["rev-parse", "--verify", "-q", &format!("refs/remotes/{remote}/{branch}")]).as_deref() != Some(now) {
                return self.no(Why::Else(format!("{branch} is another one on GitHub than here. Run `git fetch {remote}` first.")));
            }
        }
        self.may_land(&config, &remote, base, first, &there, true)?;
        // Of a file with a new name GitHub says only that one.
        if pr["files"]["nodes"].as_array().is_some_and(|f| f.iter().any(|f| f["changeType"] != "ADDED" && f["changeType"] != "MODIFIED")) {
            let range = format!("{there}...{head}");
            let changed = self.git(&["diff", "--name-only", "--no-renames", &range, "--"].iter().copied().chain(CI.iter().copied()).collect::<Vec<_>>());
            match changed {
                None => return self.no(Why::Else(format!("Its newest commit is not here. Run `git fetch {remote}` first."))),
                Some(c) if !c.is_empty() => return self.no(Why::Checks(WORKFLOWS.into())),
                _ => {}
            }
        }
        match commit {
            Some(c) if c == head => Some(Went { what: "merge", branch: base.into(), commit: head.into(), of: format!("#{number}") }),
            // What was looked at is what has to be merged.
            Some(_) => self.no(Why::Checks(format!("That is not the newest commit of the pull request. It is {head}."))),
            None => self.no(Why::Checks(format!("Its checks have passed at one commit, so say which: --match-head-commit {head}"))),
        }
    }

    fn pull(&self, repo: Option<&str>, base: Option<&str>, head: Option<&str>, texts: &[String]) -> Option<Went> {
        let config = self.config()?;
        let remote = self.on_theirs(&config, repo)?;
        let (branch, commit) = self.stands()?;
        // Of another branch nothing is known here.
        head.is_none_or(|h| h == branch).then_some(())?;
        let base = base.or(config.last(&format!("branch.{branch}.gh-merge-base"))).map_or_else(|| Some(self.over_there(&remote, &branch)?.first), |b| Some(b.into()))?;
        let there = format!("refs/remotes/{remote}/{base}");
        if !judge::is_branch(&base) || self.git(&["show-ref", "--verify", "-q", &there]).is_none() {
            return self.no(Why::Else(format!("What starts at a pull request for {base} is not known here. Run `git fetch {remote}` first.")));
        }
        // GitHub takes them from both sides put together.
        for tree in [workflows(self.cwd, &there)?, workflows(self.cwd, &commit)?] {
            for (name, _) in tree.iter().filter(|(_, text)| filter::at_every_push(text.as_deref(), &tree).is_some()) {
                self.marked(&push_key(name))?;
            }
        }
        let top = self.top()?;
        // GitHub would ask the people who stand in it.
        if ["CODEOWNERS", ".github/CODEOWNERS", "docs/CODEOWNERS"].iter().any(|f| !matches!(top.join(f).try_exists(), Ok(false))) {
            return None;
        }
        self.git(&["ls-tree", "--full-tree", "--name-only", &there, "CODEOWNERS", ".github/CODEOWNERS", "docs/CODEOWNERS"]).filter(String::is_empty)?;
        let quiet = |f: &String| {
            let at = self.cwd.join(f);
            std::fs::metadata(&at).is_ok_and(|m| m.is_file() && m.len() <= super::line::LONG as u64) && std::fs::read_to_string(&at).is_ok_and(|t| !judge::calls_somebody(&t))
        };
        texts.iter().all(quiet).then_some(())?;
        Some(Went { what: "pull", branch, commit, ..Went::default() })
    }
}

/// What says to GitHub and to others like it what they run.
const CI: &[&str] = &[":/.github", ":/.gitlab-ci.yml", ":/.circleci", ":/azure-pipelines.yml", ":/bitbucket-pipelines.yml", ":/Jenkinsfile", ":/.travis.yml", ":/.buildkite", ":/.drone.yml", ":/.woodpecker", ":/.woodpecker.yml"];
const SKIPS: &str = "A message in it says that the checks are skipped.";

fn skips(message: &str) -> bool {
    let low = message.to_lowercase();
    ["[skip ci]", "[ci skip]", "[no ci]", "[skip actions]", "[actions skip]", "skip-checks:true", "skip-checks: true"].iter().any(|w| low.contains(w))
}

const WORKFLOWS: &str = "It changes what runs on GitHub's machines.";
const PULL: &str = "query($o:String!,$n:String!,$p:Int!){repository(owner:$o,name:$n){defaultBranchRef{name target{oid}} pullRequest(number:$p){title body all:commits(first:100){totalCount nodes{commit{message}}} state baseRefName baseRef{target{oid}} headRefOid isCrossRepository mergeQueue{id} changedFiles files(first:100){nodes{path changeType}} \
    commits(last:1){nodes{commit{oid message checkSuites(first:100){pageInfo{hasNextPage} nodes{status conclusion branch{name} matchingPullRequests(first:1){totalCount} checkRuns{totalCount} workflowRun{event runNumber workflow{databaseId}}}} \
    statusCheckRollup{contexts(first:100){pageInfo{hasNextPage} nodes{__typename ... on CheckRun{name status conclusion checkSuite{branch{name} matchingPullRequests(first:1){totalCount} workflowRun{event runNumber workflow{databaseId}}}} ... on StatusContext{context state}}}}}}}}}}";

/// What speaks against merging it.
fn objection(pr: &Value) -> Option<&'static str> {
    let files = pr["files"]["nodes"].as_array().map_or(&[][..], |f| f.as_slice());
    let path = |f: &Value| f["path"].as_str().map(str::to_lowercase);
    if pr["isCrossRepository"] != false {
        return Some("It comes from somebody else's repository.");
    }
    if pr["changedFiles"].as_u64() != Some(files.len() as u64) || files.iter().any(|f| path(f).is_none()) {
        return Some("It changes more files than can be looked through here.");
    }
    if files.iter().any(|f| path(f).is_some_and(|p| CI.iter().any(|c| c[2..].to_lowercase() == p || p.starts_with(&(c[2..].to_lowercase() + "/"))))) {
        return Some(WORKFLOWS);
    }
    let last = &pr["commits"]["nodes"][0]["commit"];
    if !last["oid"].is_string() || last["oid"] != pr["headRefOid"] {
        return Some("GitHub did not say how its checks stand.");
    }
    let all = pr["all"]["nodes"].as_array().map_or(&[][..], |a| a.as_slice());
    if pr["all"]["totalCount"].as_u64() != Some(all.len() as u64) {
        return Some("It has more commits than can be looked through here.");
    }
    // GitHub puts any of these into the message of what lands.
    if [&pr["title"], &pr["body"], &last["message"]].into_iter().chain(all.iter().map(|c| &c["commit"]["message"])).any(|m| m.as_str().is_none_or(skips)) {
        return Some(SKIPS);
    }
    // It would only be put into it, and land later as whatever it is then.
    if !pr["mergeQueue"].is_null() {
        return Some("Its branch has a merge queue, so it would land later.");
    }
    let suites = &last["checkSuites"];
    if suites["pageInfo"]["hasNextPage"] != false {
        return Some("It has more checks than can be looked through here.");
    }
    let checks = &last["statusCheckRollup"]["contexts"];
    if !last["statusCheckRollup"].is_null() && checks["pageInfo"]["hasNextPage"] != false {
        return Some("It has more checks than can be looked through here.");
    }
    let all = checks["nodes"].as_array().map_or(&[][..], |a| a.as_slice());
    // All of them stand at this commit. A run that failed counts no more when the same workflow ran again for the same
    // reason, on the same branch or for the same pull request, and what failed has passed then. In doubt all count.
    let run = |suite: &Value| {
        let r = &suite["workflowRun"];
        let (event, branch) = (r["event"].as_str()?, suite["branch"]["name"].as_str()?);
        let same = event == "push" || (matches!(event, "pull_request" | "pull_request_target") && suite["matchingPullRequests"]["totalCount"] == 1);
        same.then_some(((r["workflow"]["databaseId"].as_u64()?, event.to_string(), branch.to_string()), r["runNumber"].as_u64()?))
    };
    let state = |status: &Value, conclusion: &Value| match (status.as_str(), conclusion.as_str()) {
        (Some("COMPLETED"), Some("SUCCESS")) => 0,
        (Some("COMPLETED"), Some("NEUTRAL" | "SKIPPED")) => 1,
        (Some("COMPLETED"), _) => 3,
        _ => 2,
    };
    // An app that has nothing to say here leaves one that waits for ever. It has no run and no check.
    let suites: Vec<_> = suites["nodes"].as_array().map_or(&[][..], |a| a.as_slice()).iter().filter(|s| !s["workflowRun"].is_null() || s["checkRuns"]["totalCount"] != 0).map(|s| (run(s), "", state(&s["status"], &s["conclusion"]))).collect();
    let checks: Vec<_> = all.iter().map(|c| match (c["__typename"].as_str(), c["state"].as_str()) {
        (Some("CheckRun"), _) => (run(&c["checkSuite"]), c["name"].as_str().unwrap_or_default(), state(&c["status"], &c["conclusion"])),
        (Some("StatusContext"), Some("SUCCESS")) => (None, "", 0),
        (Some("StatusContext"), Some("FAILURE" | "ERROR")) => (None, "", 3),
        _ => (None, "", 2),
    }).collect();
    let mut newest: BTreeMap<(u64, String, String), u64> = BTreeMap::new();
    for (of, n) in suites.iter().chain(&checks).filter_map(|(r, ..)| r.clone()) {
        let m = newest.entry(of).or_insert(n);
        *m = n.max(*m);
    }
    let left = |all: &[(Option<((u64, String, String), u64)>, &str, i32)]| -> Vec<i32> {
        let again = |of: &(u64, String, String), name: &str| all.iter().any(|(r, n, is)| *is == 0 && *n == name && r.as_ref().is_some_and(|(o, n)| o == of && *n == newest[of]));
        all.iter().filter(|(r, name, is)| *is != 3 || !r.as_ref().is_some_and(|(of, n)| *n < newest[of] && again(of, name))).map(|(.., is)| *is).collect()
    };
    let (suites, checks) = (left(&suites), left(&checks));
    match suites.iter().chain(&checks).max() {
        Some(3) => Some("A check of that pull request has failed."),
        Some(2) => Some("A check of that pull request still runs."),
        // Just after a push none of them stands there yet, and one that was skipped has looked at nothing.
        _ if !checks.contains(&0) => Some("No check has passed at its newest commit."),
        _ => None,
    }
}

/// How a workflow that starts at every push is named among the marks.
pub(crate) fn push_key(file: &str) -> String {
    format!("every push, by {file}")
}

/// One that starts when a pull request is merged.
pub(crate) fn merge_key(file: &str) -> String {
    format!("every merge, by {file}")
}

/// A command counts for the folder in which it was marked.
pub(crate) fn in_folder(words: &str, folder: &str) -> String {
    if folder == "." { words.into() } else { format!("{words} [in {folder}]") }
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

/// What Git says there. None: it failed, or took too long. All that the guard and the card ask goes this way.
pub(crate) fn said(at: &Path, args: &[&str], input: Option<&[u8]>, within: Duration) -> Option<Vec<u8>> {
    let mut c = Command::new("git");
    // With these two set otherwise it would not name all that has changed.
    c.args(["-c", "diff.relative=false", "-c", "log.showRoot=true"]).args(args).current_dir(at).env("GIT_OPTIONAL_LOCKS", "0").env("GIT_TERMINAL_PROMPT", "0").env("GIT_NO_REPLACE_OBJECTS", "1");
    let (ok, out, _) = crate::ssh::run_with_timeout(c, input, within).ok()?;
    ok.then_some(out)
}

/// Whether something goes on in a turn that the person did not begin. `needs`: it has to be marked for that. The guard
/// and the card both ask here.
pub(crate) fn goes(mark: Option<Mark>, needs: bool) -> bool {
    match mark {
        Some(Mark::Test) => true,
        Some(Mark::Production) => false,
        None => !needs,
    }
}

/// The workflows of a commit, with their texts. None: one that cannot be read.
pub(crate) type Tree = Vec<(String, Option<String>)>;

/// What has to be marked before something lands in a branch.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Wants {
    /// The branch itself, as it is more than one.
    pub branch: bool,
    /// The workflows that name it.
    pub named: Vec<String>,
    /// Those that start at every push, and why they are asked about.
    pub every: Vec<(String, &'static str)>,
    /// Those that start at a merge.
    pub merge: Vec<String>,
}

/// `default`: how Git here calls a first branch. `trees`: of what is pushed and of the first branch over there.
pub(crate) fn wants(branch: &str, first: &str, default: Option<&str>, trees: &[Tree]) -> Wants {
    let mut w = Wants { branch: branch == first || is_shared(branch) || default == Some(branch), ..Wants::default() };
    for (tree, name, text) in trees.iter().flat_map(|t| t.iter().map(move |(name, text)| (t, name, text.as_deref()))) {
        if text.is_none_or(filter::starts_at_a_merge) && !w.merge.contains(name) {
            w.merge.push(name.clone());
        }
        if let Some(why) = filter::at_every_push(text, tree).filter(|_| !w.every.iter().any(|(n, _)| n == name)) {
            w.every.push((name.clone(), why));
        }
        // One that starts here and not everywhere is asked about with the branch.
        if text.is_some_and(|t| filter::starts(t, branch) && !filter::starts_anywhere(t)) && !w.named.contains(name) {
            w.named.push(name.clone());
        }
    }
    w.branch |= !w.named.is_empty();
    w
}

/// In one question for all of them, as Git takes its time to start.
pub(crate) fn workflows(at: &Path, commit: &str) -> Option<Tree> {
    let out = said(at, &["ls-tree", "-z", "--full-tree", commit, ".github/workflows/"], None, WITHIN)?;
    let mut names = Vec::new();
    for l in String::from_utf8(out).ok()?.split('\0').filter(|l| !l.is_empty()) {
        let (what, path) = l.split_once('\t')?;
        let name = path.rsplit('/').next()?;
        if name.ends_with(".yml") || name.ends_with(".yaml") {
            names.push((name.to_string(), what.split(' ').nth(2)?.to_string()));
        }
    }
    if names.is_empty() {
        return Some(Vec::new());
    }
    let asked: String = names.iter().map(|(_, n)| format!("{n}\n")).collect();
    let out = said(at, &["cat-file", "--batch"], Some(asked.as_bytes()), WITHIN)?;
    let (mut left, mut found) = (&out[..], Vec::new());
    for (name, _) in names {
        // `<number> blob <size>`, the text, and one more line end.
        let line = left.iter().position(|b| *b == b'\n')?;
        let size: usize = std::str::from_utf8(&left[..line]).ok()?.rsplit(' ').next()?.parse().ok()?;
        let text = left.get(line + 1..line + 1 + size)?;
        found.push((name, String::from_utf8(text.to_vec()).ok()));
        left = left.get(line + 2 + size..)?;
    }
    Some(found)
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
            Look::If(facts) => [SIDE, "some/one"].iter().any(|own| {
                let none = Marks::new();
                let mut place = Place::new(at, at, Some(own), &none);
                place.gh = at.with_file_name("gh");
                place.holds(&facts).is_some()
            }),
        }
    }

    /// What the guard does with a command that runs there. `gh`: what stands in for GitHub's program.
    #[cfg(unix)]
    pub fn goes_on(at: &Path, root: &Path, own: &str, marks: &Marks, gh: &Path, command: &str) -> bool {
        let Look::If(facts) = look("Bash", &json!({ "command": command })) else { panic!("{command} is not asked about") };
        let mut place = Place::new(at, root, Some(own), marks);
        place.gh = gh.into();
        place.holds(&facts).is_some()
    }

    /// Stands in for GitHub's program: it says what stands in `said` beside it, or in `said-7` of pull request 7, and
    /// writes down what it was asked.
    #[cfg(unix)]
    pub fn stand_in(dir: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let gh = dir.join("gh");
        std::fs::write(&gh, "#!/bin/sh\ncd \"$(dirname \"$0\")\"; echo \"$@\" >> asked; for a; do case $a in p=*) [ -f said-${a#p=} ] && exec cat said-${a#p=};; esac; done; cat said\n").unwrap();
        std::fs::set_permissions(&gh, PermissionsExt::from_mode(0o755)).unwrap();
        while Command::new(&gh).output().is_err_and(|e| e.kind() == std::io::ErrorKind::ExecutableFileBusy) {
            std::thread::yield_now();
        }
        let _ = std::fs::remove_file(dir.join("asked"));
        gh
    }

    /// The answer about a branch: the first one over there, and the pull requests.
    pub fn over(first: &str, into: Value, from: Value) -> Value {
        let list = |l: Value| json!({ "totalCount": l.as_array().unwrap().len(), "nodes": l });
        json!({ "data": { "repository": { "defaultBranchRef": { "name": first }, "into": list(into), "from": list(from) } } })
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
        let named = ["git push -u origin own", "git push origin HEAD", "git push origin own", "git push origin own 2>&1 | tail -3"];
        all(&at, true, &named);
        all(&at, true, &["git push"]);
        all(&at, false, &["git push origin main", "git push origin", "git push origin HEAD:main", "git push origin own:main", "git push ../far own", "git push https://example.com/x own", "git push origin other", "git push elsewhere own"]);
        // It follows main, as after `git switch -c own origin/main`.
        git(&at, &["branch", "-q", "--set-upstream-to=origin/main"]);
        all(&at, true, &named);
        git(&at, &["config", "push.default", "upstream"]);
        all(&at, false, &["git push", "git push origin own"]);
        git(&at, &["config", "push.default", "matching"]);
        all(&at, false, &["git push"]);
        all(&at, true, &["git push origin own"]);
        git(&at, &["config", "--unset", "push.default"]);
        for (key, value) in [("remote.origin.push", "own:main"), ("remote.origin.mirror", "true"), ("push.followTags", "true"), ("push.recurseSubmodules", "on-demand"), ("submodule.recurse", "true"), ("push.pushOption", "ci.skip"), ("init.defaultBranch", "own")] {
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
        // In a copy that a session has made, its files could say anything.
        git(&at, &["clone", "-q", "--bare", ".", "store"]);
        git(&at, &["clone", "-q", ".", "copy"]);
        for copy in ["store", "copy"] {
            git(&at.join(copy), &["remote", "set-url", "origin", dir.join("far").to_str().unwrap()]);
            git(&at.join(copy), &["fetch", "-q", "origin", "+refs/heads/*:refs/remotes/origin/*"]);
            let (far, marks) = (dir.join("far"), Marks::new());
            let push = [Fact::Push(Push { remote: Some("origin".into()), branch: Some("own".into()) })];
            let at_copy = at.join(copy);
            assert!(Place::new(&at_copy, &at, far.to_str(), &marks).holds(&push).is_none(), "{copy}");
        }
        std::fs::remove_dir_all(at.join("store")).unwrap();
        std::fs::remove_dir_all(at.join("copy")).unwrap();
        // Nobody has said whose it is.
        let none = Marks::new();
        let push = [Fact::Push(Push { remote: Some("origin".into()), branch: Some("own".into()) })];
        assert!(Place::new(&at, &at, Some(SIDE), &none).holds(&push).is_some());
        assert!(Place::new(&at, &at, None, &none).holds(&push).is_none() && Place::new(&at, &at, Some("some/one"), &none).holds(&push).is_none());
        // A name that means something else over there, or two things here.
        for name in ["heads/main", "tags/x", "refs/heads/main", "remotes/origin/main"] {
            git(&at, &["update-ref", &format!("refs/heads/{name}"), "HEAD"]);
            git(&at, &["symbolic-ref", "HEAD", &format!("refs/heads/{name}")]);
            all(&at, false, &["git push", "git push origin HEAD", &format!("git push origin {name}")]);
            git(&at, &["symbolic-ref", "HEAD", "refs/heads/own"]);
            git(&at, &["update-ref", "-d", &format!("refs/heads/{name}")]);
        }
        git(&at, &["tag", "own"]);
        all(&at, false, &["git push", "git push origin own", "git push origin HEAD"]);
        git(&at, &["tag", "-d", "own"]);
        git(&at, &["update-ref", "refs/tags/HEAD", "HEAD"]);
        all(&at, false, &["git push origin own", "git push origin HEAD"]);
        git(&at, &["update-ref", "-d", "refs/tags/HEAD"]);
        // One that points to main lands in main.
        git(&at, &["symbolic-ref", "refs/heads/own2", "refs/heads/main"]);
        all(&at, false, &["git push origin own2"]);
        git(&at, &["symbolic-ref", "-d", "refs/heads/own2"]);
        all(&at, true, &named);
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
        let push = [Fact::Push(Push { remote: Some("origin".into()), branch: Some("own".into()) })];
        let place = Place::new(&at, &at, Some(SIDE), &none);
        let went = place.holds(&push).unwrap();
        let head = place.git(&["rev-parse", "HEAD"]).unwrap();
        assert_eq!(went, [Went { what: "push", branch: "own".into(), commit: head, ..Went::default() }]);
        assert_eq!(place.holds(&[Fact::Inside(vec!["a".into()])]), Some(Vec::new()), "that needs no right");
        assert_eq!(*place.why.borrow(), None);
        // It cannot be asked, and nothing here says what its first branch is.
        std::fs::rename(dir.join("far"), dir.join("gone")).unwrap();
        assert!(place.holds(&push).is_none() && *place.why.borrow() == Some(Why::Silent));
        // What stands here of it may be old.
        git(&at, &["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/main"]);
        let place = Place::new(&at, &at, Some(SIDE), &none);
        assert!(place.holds(&push).is_none() && *place.why.borrow() == Some(Why::Silent));
        std::fs::rename(dir.join("gone"), dir.join("far")).unwrap();
        assert!(place.holds(&push).is_some());
        git(&at, &["push", "-q", "origin", "own"]);
        git(&dir.join("far"), &["symbolic-ref", "HEAD", "refs/heads/own"]);
        let place = Place::new(&at, &at, Some(SIDE), &none);
        assert!(place.holds(&push).is_none() && *place.why.borrow() == Some(Why::Unmarked("branch own".into())));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_pull_request_is_merged_when_its_checks_have_passed() {
        let run = |workflow: u64, event: &str, n: u64, name: &str, status: &str, conclusion: &str| {
            let of = json!({ "branch": { "name": "own" }, "matchingPullRequests": { "totalCount": 1 }, "workflowRun": { "event": event, "runNumber": n, "workflow": { "databaseId": workflow } } });
            json!({ "__typename": "CheckRun", "name": name, "status": status, "conclusion": conclusion, "checkSuite": of })
        };
        let changed = |mut one: Value, at: &str, to: Value| {
            *one.pointer_mut(at).unwrap() = to;
            one
        };
        let check = |name: &str, status: &str, conclusion: &str| run(1, "push", 5, name, status, conclusion);
        let ok = check("a", "COMPLETED", "SUCCESS");
        let state = |s: &str| json!({ "__typename": "StatusContext", "context": "site", "state": s });
        let suites = |all: Value| json!({ "pageInfo": { "hasNextPage": false }, "nodes": all });
        let suite = |workflow: u64, n: u64, status: &str, conclusion: &str| {
            json!({ "status": status, "conclusion": conclusion, "branch": { "name": "own" }, "matchingPullRequests": { "totalCount": 1 }, "checkRuns": { "totalCount": 1 }, "workflowRun": { "event": "push", "runNumber": n, "workflow": { "databaseId": workflow } } })
        };
        let checks = |all: Value, more: bool| json!({ "nodes": [{ "commit": { "oid": "abc", "message": "x", "checkSuites": suites(json!([])), "statusCheckRollup": { "contexts": { "pageInfo": { "hasNextPage": more }, "nodes": all } } } }] });
        let pr = |all: Value| json!({ "title": "t", "body": "", "all": { "totalCount": 1, "nodes": [{ "commit": { "message": "x" } }] }, "state": "OPEN", "baseRefName": "main", "headRefOid": "abc", "isCrossRepository": false, "changedFiles": 1, "files": { "nodes": [{ "path": "a", "changeType": "MODIFIED" }] }, "commits": checks(all, false), "mergeQueue": null });
        let with = |key: &str, v: Value| {
            let mut one = pr(json!([ok]));
            one[key] = v;
            one
        };
        let deep = |key: &str, v: Value| {
            let mut one = pr(json!([ok]));
            one["commits"]["nodes"][0]["commit"][key] = v;
            one
        };
        for (pr, why) in [
            (pr(json!([ok, check("b", "COMPLETED", "SKIPPED"), state("SUCCESS")])), None),
            (pr(json!([ok, check("b", "COMPLETED", "FAILURE")])), Some("has failed")),
            (pr(json!([ok, check("b", "COMPLETED", "CANCELLED")])), Some("has failed")),
            (pr(json!([ok, state("ERROR")])), Some("has failed")),
            (pr(json!([ok, check("b", "IN_PROGRESS", "")])), Some("still runs")),
            (pr(json!([ok, state("PENDING")])), Some("still runs")),
            (pr(json!([ok, { "__typename": "Something" }])), Some("still runs")),
            // The same workflow ran again for the same reason, in whichever order they stand.
            (pr(json!([run(1, "push", 4, "a", "COMPLETED", "FAILURE"), ok])), None),
            (pr(json!([ok, run(1, "push", 4, "a", "COMPLETED", "FAILURE")])), None),
            (pr(json!([check("a", "COMPLETED", "SKIPPED"), check("b", "COMPLETED", "NEUTRAL")])), Some("No check has passed")),
            // By hand it can be started for something else each time.
            (pr(json!([run(1, "workflow_dispatch", 4, "a", "COMPLETED", "FAILURE"), run(1, "workflow_dispatch", 5, "a", "COMPLETED", "SUCCESS")])), Some("has failed")),
            (pr(json!([changed(run(1, "push", 4, "a", "COMPLETED", "FAILURE"), "/checkSuite/branch/name", json!("other")), ok])), Some("has failed")),
            (pr(json!([changed(run(1, "push", 4, "a", "COMPLETED", "FAILURE"), "/checkSuite/branch", Value::Null), ok])), Some("has failed")),
            (pr(json!([run(1, "pull_request", 4, "a", "COMPLETED", "FAILURE"), run(1, "pull_request", 5, "a", "COMPLETED", "SUCCESS")])), None),
            (pr(json!([changed(run(1, "pull_request", 4, "a", "COMPLETED", "FAILURE"), "/checkSuite/matchingPullRequests/totalCount", json!(2)), run(1, "pull_request", 5, "a", "COMPLETED", "SUCCESS")])), Some("has failed")),
            (pr(json!([ok, run(1, "push", 6, "a", "QUEUED", "")])), Some("still runs")),
            // The same name, and another reason, another workflow, or nobody knows of what: none of them is dropped.
            (pr(json!([ok, run(1, "pull_request", 4, "a", "COMPLETED", "FAILURE")])), Some("has failed")),
            (pr(json!([ok, run(2, "push", 4, "a", "COMPLETED", "FAILURE")])), Some("has failed")),
            (pr(json!([ok, { "__typename": "CheckRun", "name": "a", "status": "COMPLETED", "conclusion": "FAILURE", "checkSuite": { "workflowRun": null } }])), Some("has failed")),
            (pr(json!([])), Some("No check has passed")),
            (with("commits", json!({ "nodes": [{ "commit": { "oid": "abc", "message": "x", "checkSuites": suites(json!([])), "statusCheckRollup": null } }] })), Some("No check has passed")),
            (with("commits", json!({ "nodes": [{ "commit": { "oid": "old", "statusCheckRollup": null } }] })), Some("did not say")),
            (with("commits", Value::Null), Some("did not say")),
            // A job that waits for another one has no check yet, and its workflow still runs.
            (deep("checkSuites", suites(json!([suite(1, 5, "IN_PROGRESS", "")]))), Some("still runs")),
            (deep("checkSuites", suites(json!([suite(9, 1, "QUEUED", "")]))), Some("still runs")),
            (deep("checkSuites", suites(json!([suite(9, 1, "COMPLETED", "STARTUP_FAILURE")]))), Some("has failed")),
            (deep("checkSuites", suites(json!([suite(1, 4, "COMPLETED", "FAILURE"), suite(1, 5, "COMPLETED", "SUCCESS")]))), None),
            (deep("checkSuites", suites(json!([suite(1, 4, "COMPLETED", "FAILURE"), suite(1, 5, "COMPLETED", "SKIPPED")]))), Some("has failed")),
            (deep("checkSuites", suites(json!([{ "status": "QUEUED", "conclusion": null, "workflowRun": null, "checkRuns": { "totalCount": 0 } }]))), None),
            (deep("checkSuites", Value::Null), Some("more checks")),
            (deep("message", json!("x\n\n[Skip CI]")), Some("skipped")),
            (deep("message", Value::Null), Some("skipped")),
            (with("mergeQueue", json!({ "id": "q" })), Some("merge queue")),
            // An older commit, the title and the text go into the message of what lands.
            (with("title", json!("x [skip ci]")), Some("skipped")),
            (with("body", json!("x\n[no ci]")), Some("skipped")),
            (with("body", Value::Null), Some("skipped")),
            (with("all", json!({ "totalCount": 2, "nodes": [{ "commit": { "message": "x [ci skip]" } }, { "commit": { "message": "y" } }] })), Some("skipped")),
            (with("all", json!({ "totalCount": 101, "nodes": [{ "commit": { "message": "x" } }] })), Some("more commits")),
            (with("all", Value::Null), Some("more commits")),
            // The newer run left out what had failed.
            (pr(json!([run(1, "push", 4, "a", "COMPLETED", "FAILURE"), run(1, "push", 5, "a", "COMPLETED", "SKIPPED"), run(1, "push", 5, "b", "COMPLETED", "SUCCESS")])), Some("has failed")),
            (with("files", json!({ "nodes": [{ "path": ".circleci/config.yml" }] })), Some("runs on GitHub's")),
            (with("commits", checks(json!([ok]), true)), Some("more checks")),
            (with("isCrossRepository", json!(true)), Some("somebody else's")),
            (with("isCrossRepository", Value::Null), Some("somebody else's")),
            (with("files", json!({ "nodes": [{ "path": ".github/workflows/a.yml" }] })), Some("runs on GitHub's")),
            (with("changedFiles", json!(101)), Some("more files")),
        ] {
            let said = objection(&pr);
            assert!(match why { None => said.is_none(), Some(w) => said.is_some_and(|s| s.contains(w)) }, "{said:?} and not {why:?}: {pr}");
        }
        #[cfg(unix)]
        {
            let (dir, at) = repo("guard-merge");
            let git_says = |args: &[&str]| String::from_utf8(Command::new("git").current_dir(&at).args(args).output().unwrap().stdout).unwrap().trim().to_string();
            let (base, head) = (git_says(&["rev-parse", "origin/main"]), git_says(&["rev-parse", "own"]));
            git(&at, &["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/main"]);
            git(&at, &["remote", "set-url", "origin", "git@github.com:Some/One.git"]);
            let (gh, marks) = (stand_in(&dir), Marks::from([("branch main".to_string(), Mark::Test)]));
            let now = RefCell::new(base.clone());
            let first = || json!({ "name": "main", "target": { "oid": now.borrow().as_str() } });
            let merge = |mut pr: Value, change: &[(&str, Value)], repo: Option<&str>, commit: Option<&str>, marks: &Marks| {
                pr["headRefOid"] = json!(head);
                pr["commits"]["nodes"][0]["commit"]["oid"] = json!(head);
                pr["baseRef"] = json!({ "target": { "oid": base } });
                for (k, v) in change {
                    pr[*k] = v.clone();
                }
                std::fs::write(dir.join("said"), json!({ "data": { "repository": { "defaultBranchRef": first(), "pullRequest": pr } } }).to_string()).unwrap();
                let mut place = Place::new(&at, &at, Some("some/one"), marks);
                place.gh = gh.clone();
                let went = place.holds(&[Fact::Merge { number: "7".into(), repo: repo.map(Into::into), commit: commit.map(Into::into) }]);
                (went.map(|w| w[0].clone()), place.why.take())
            };
            let (good, this) = (pr(json!([ok])), Some(head.as_str()));
            let checks = |r: (Option<Went>, Option<Why>)| match r {
                (None, Some(Why::Checks(why) | Why::Else(why))) => why,
                other => panic!("{other:?}"),
            };
            let went = Went { what: "merge", branch: "main".into(), commit: head.clone(), of: "#7".into() };
            assert_eq!(merge(good.clone(), &[], None, this, &marks), (Some(went.clone()), None));
            assert_eq!(merge(good.clone(), &[], Some("some/one"), this, &marks).0, Some(went));
            let asked = std::fs::read_to_string(dir.join("asked")).unwrap();
            assert!(asked.contains("api graphql") && asked.contains("-F p=7"), "{asked}");
            // It has to name the commit that was looked at, and is told which one that is.
            assert!(checks(merge(good.clone(), &[], None, None, &marks)).contains(&format!("--match-head-commit {head}")));
            assert!(checks(merge(good.clone(), &[], None, Some("abc"), &marks)).contains(&head));
            assert!(checks(merge(pr(json!([state("FAILURE")])), &[], None, this, &marks)).contains("has failed"));
            assert_eq!(merge(good.clone(), &[], None, this, &Marks::new()).1, Some(Why::Unmarked("branch main".into())));
            assert_eq!(merge(good.clone(), &[], None, this, &Marks::from([("branch main".into(), Mark::Production)])).1, Some(Why::Production("branch main".into())));
            assert!(checks(merge(good.clone(), &[("headRefOid", Value::Null)], None, this, &marks)).contains("did not say"));
            assert_eq!(merge(good.clone(), &[("state", json!("CLOSED"))], None, this, &marks), (None, None));
            assert_eq!(merge(good.clone(), &[], Some("other/one"), this, &marks), (None, None));
            // What starts there is known here only as it was then.
            assert!(checks(merge(good.clone(), &[("baseRef", json!({ "target": { "oid": "new" } }))], None, this, &marks)).contains("git fetch origin"));
            now.replace("new".into());
            assert!(checks(merge(good.clone(), &[], None, this, &marks)).contains("git fetch origin"), "the first branch counts too");
            now.replace(base.clone());
            // A file with a new name was perhaps one of those.
            let renamed = ("files", json!({ "nodes": [{ "path": "b", "changeType": "RENAMED" }] }));
            assert!(merge(good.clone(), &[renamed.clone()], None, this, &marks).0.is_some());
            let gone = [renamed, ("headRefOid", json!("1".repeat(40))), ("commits", { let mut c = good["commits"].clone(); c["nodes"][0]["commit"]["oid"] = json!("1".repeat(40)); c })];
            assert!(checks(merge(good.clone(), &gone, None, Some(&"1".repeat(40)), &marks)).contains("not here"));
            // GitHub's program was told of another repository.
            git(&at, &["config", "remote.origin.gh-resolved", "other/one"]);
            assert_eq!(merge(good.clone(), &[], None, this, &marks), (None, None));
            git(&at, &["config", "remote.origin.gh-resolved", "base"]);
            assert!(merge(good, &[], None, this, &marks).0.is_some());
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    /// The workflows count as they stand in what is pushed, and in the first branch over there.
    #[test]
    fn what_a_push_starts_is_marked_too() {
        let (dir, at) = repo("guard-starts");
        let push = |branch: &str, marks: &[(&str, Mark)]| {
            let marks: Marks = marks.iter().map(|(k, m)| (k.to_string(), *m)).collect();
            let place = Place::new(&at, &at, Some(SIDE), &marks);
            let went = place.holds(&[Fact::Push(Push { remote: Some("origin".into()), branch: Some(branch.into()) })]);
            (went.is_some(), place.why.take())
        };
        let waits = |k: &str| (false, Some(Why::Unmarked(k.into())));
        let t = Mark::Test;
        git(&at, &["switch", "-q", "main"]);
        write(&at, ".github/workflows/ci.yml", "on: push\n");
        write(&at, ".github/workflows/live.yml", "on:\n  push:\n    branches: ['live*']\n");
        git(&at, &["push", "-q", "origin", "main"]);
        git(&at, &["switch", "-q", "own"]);
        // The own branch does not have them, and over there they are.
        assert_eq!(push("own", &[]), waits("every push, by ci.yml"));
        assert_eq!(push("own", &[("every push, by ci.yml", Mark::Production)]), (false, Some(Why::Production("every push, by ci.yml".into()))));
        assert_eq!(push("own", &[("every push, by ci.yml", t)]), (true, None));
        // Tests at a pull request need no mark, and one that could do more does.
        git(&at, &["switch", "-q", "main"]);
        let ci = [("every push, by ci.yml", t)];
        write(&at, ".github/workflows/test.yml", "on: pull_request\njobs:\n  a:\n    steps:\n      - run: npm test\n");
        git(&at, &["push", "-q", "origin", "main"]);
        git(&at, &["switch", "-q", "own"]);
        assert_eq!(push("own", &ci), (true, None));
        git(&at, &["switch", "-q", "main"]);
        write(&at, ".github/workflows/see.yml", "on: pull_request\njobs:\n  a:\n    environment: see\n");
        git(&at, &["push", "-q", "origin", "main"]);
        git(&at, &["switch", "-q", "own"]);
        assert_eq!(push("own", &ci), waits("every push, by see.yml"));
        assert_eq!(push("own", &[ci[0], ("every push, by see.yml", t)]), (true, None));
        // A mark for that says nothing of a branch that the same one names.
        git(&at, &["switch", "-q", "main"]);
        write(&at, ".github/workflows/see.yml", "on:\n  pull_request:\n  push:\n    branches: [own]\njobs:\n  a:\n    environment: see\n");
        git(&at, &["push", "-q", "origin", "main"]);
        git(&at, &["switch", "-q", "own"]);
        assert_eq!(push("own", &[ci[0], ("every push, by see.yml", t)]), waits("branch own"));
        git(&at, &["switch", "-q", "main"]);
        git(&at, &["rm", "-q", ".github/workflows/see.yml", ".github/workflows/test.yml"]);
        git(&at, &["commit", "-qm", "gone"]);
        git(&at, &["push", "-q", "origin", "main"]);
        git(&at, &["switch", "-q", "own"]);
        // The first branch over there is not known here.
        git(&at, &["update-ref", "-d", "refs/remotes/origin/main"]);
        assert!(matches!(push("own", &ci), (false, Some(Why::Else(why))) if why.contains("git fetch origin")));
        git(&at, &["fetch", "-q", "origin"]);
        assert_eq!(push("own", &ci), (true, None));
        // What lies about in the folder says nothing.
        std::fs::write(at.join("ci"), "").unwrap();
        std::fs::create_dir_all(at.join(".github/workflows")).unwrap();
        std::fs::write(at.join(".github/workflows/ci.yml"), "on: workflow_dispatch\n").unwrap();
        assert_eq!(push("own", &[]), waits("every push, by ci.yml"));
        git(&at, &["branch", "-q", "live-2", "main"]);
        assert_eq!(push("live-2", &[("every push, by ci.yml", t)]), waits("branch live-2"));
        assert_eq!(push("live-2", &[("every push, by ci.yml", t), ("branch live-2", t)]), (true, None));
        // A branch that has a mark is more than a branch, whatever starts there.
        assert_eq!(push("own", &[ci[0], ("branch own", Mark::Production)]), (false, Some(Why::Production("branch own".into()))));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_command_counts_for_the_folder_in_which_it_was_marked() {
        let (dir, at) = repo("guard-folder");
        std::fs::create_dir_all(at.join("infra/live")).unwrap();
        let marks = Marks::from([("make deploy".to_string(), Mark::Test), ("make deploy [in infra/live]".to_string(), Mark::Production)]);
        let deploy = |cwd: &Path, own: &str| {
            let place = Place::new(cwd, &at, Some(own), &marks);
            let went = place.holds(&[Fact::Deploy(Deploy::Command("make deploy".into()))]);
            (went.map(|w| w[0].of.clone()), place.why.take())
        };
        assert_eq!(deploy(&at, SIDE), (Some("make deploy".into()), None));
        assert_eq!(deploy(&at.join("infra"), SIDE), (None, Some(Why::Unmarked("make deploy [in infra]".into()))));
        assert_eq!(deploy(&at.join("infra/live"), SIDE), (None, Some(Why::Production("make deploy [in infra/live]".into()))));
        // Outside of the project, and in another repository.
        assert_eq!((deploy(&dir, SIDE), deploy(&at, "some/one")), ((None, None), (None, None)));
        // npm is told to take the script of another part.
        std::fs::write(at.join("package.json"), r#"{ "scripts": { "deploy": "put dev" } }"#).unwrap();
        let marks = Marks::from([("script deploy: put dev".to_string(), Mark::Test)]);
        let script = [Fact::Deploy(Deploy::Script { name: "deploy".into(), more: String::new() })];
        assert!(Place::new(&at, &at, Some(SIDE), &marks).holds(&script).is_some());
        std::fs::write(at.join(".npmrc"), "workspace=live\n").unwrap();
        assert!(Place::new(&at, &at, Some(SIDE), &marks).holds(&script).is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_changed_workflow_is_not_pushed() {
        let (dir, at) = repo("guard-workflow");
        // Somebody else changed one, and it comes in with a merge.
        git(&at, &["switch", "-q", "main"]);
        write(&at, ".github/workflows/a.yml", "on: workflow_dispatch\n");
        git(&at, &["push", "-q", "origin", "main"]);
        git(&at, &["switch", "-q", "own"]);
        git(&at, &["merge", "-q", "-m", "m", "main"]);
        all(&at, true, &["git push origin own"]);
        std::fs::create_dir_all(at.join("sub")).unwrap();
        write(&at, ".github/workflows/a.yml", "on: workflow_dispatch\n# 2\n");
        all(&at, false, &["git push origin own"]);
        all(&at.join("sub"), false, &["git push origin own"]);
        // Others have such files elsewhere.
        git(&at, &["reset", "-q", "--hard", "HEAD~1"]);
        all(&at, true, &["git push origin own"]);
        write(&at, ".gitlab-ci.yml", "x: y\n");
        all(&at, false, &["git push origin own"]);
        git(&at, &["reset", "-q", "--hard", "HEAD~1"]);
        git(&at, &["commit", "-q", "--allow-empty", "-m", "x [skip ci]"]);
        all(&at, false, &["git push origin own"]);
        git(&at, &["reset", "-q", "--hard", "HEAD~1"]);
        write(&at, ".github/workflows/a.yml", "on: workflow_dispatch\n# 2\n");
        // Taken back again it is still in what would be pushed.
        write(&at, ".github/workflows/a.yml", "on: workflow_dispatch\n");
        all(&at, false, &["git push origin own"]);
        // Merged in a way that keeps the old files, main would get an old one back.
        git(&at, &["switch", "-q", "main"]);
        write(&at, ".github/workflows/a.yml", "on: workflow_dispatch\n# new\n");
        git(&at, &["push", "-q", "origin", "main"]);
        git(&at, &["reset", "-q", "--hard", "HEAD~1"]);
        git(&at, &["merge", "-q", "--no-ff", "-s", "ours", "-m", "m", "origin/main"]);
        let marks = Marks::from([("branch main".to_string(), Mark::Test)]);
        let push = [Fact::Push(Push { remote: Some("origin".into()), branch: Some("main".into()) })];
        assert!(Place::new(&at, &at, Some(SIDE), &marks).holds(&push).is_none());
        git(&at, &["reset", "-q", "--hard", "origin/main"]);
        write(&at, "c", "1");
        assert!(Place::new(&at, &at, Some(SIDE), &marks).holds(&push).is_some());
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

    /// Its commits can complete a pull request that goes into the branch. Then the push is a merge.
    #[cfg(unix)]
    #[test]
    fn a_push_that_completes_a_pull_request_is_a_merge() {
        let (dir, at) = repo("guard-base");
        git(&at, &["remote", "set-url", "origin", "git@github.com:Some/One.git"]);
        let gh = stand_in(&dir);
        let at_ref = |of: &str| String::from_utf8(Command::new("git").current_dir(&at).args(["rev-parse", of]).output().unwrap().stdout).unwrap().trim().to_string();
        git(&at, &["switch", "-qc", "theirs"]);
        write(&at, "c", "1");
        let theirs = at_ref("theirs");
        git(&at, &["switch", "-q", "main"]);
        write(&at, ".github/workflows/after.yml", "on:\n  pull_request:\n    types: [closed]\n");
        git(&at, &["update-ref", "refs/remotes/origin/main", "main"]);
        git(&at, &["switch", "-q", "own"]);
        let push = |said: &Value, marks: &[(&str, Mark)]| {
            std::fs::write(dir.join("said"), said.to_string()).unwrap();
            let _ = std::fs::remove_file(dir.join("asked"));
            let marks: Marks = marks.iter().map(|(k, m)| (k.to_string(), *m)).collect();
            let mut place = Place::new(&at, &at, Some("some/one"), &marks);
            place.gh = gh.clone();
            let went = place.holds(&[Fact::Push(Push { remote: Some("origin".into()), branch: Some("own".into()) })]);
            let asked = std::fs::read_to_string(dir.join("asked")).unwrap_or_default().lines().count();
            (went.is_some(), place.why.take(), place.also.take(), asked)
        };
        let into = |of: &str| over("main", json!([{ "number": 7, "headRefOid": of }]), json!([]));
        let pr = |state: &str, conclusion: &str| {
            let check = json!({ "__typename": "CheckRun", "name": "a", "status": state, "conclusion": conclusion, "checkSuite": { "workflowRun": null } });
            let checks = if state.is_empty() { Value::Null } else { json!({ "contexts": { "pageInfo": { "hasNextPage": false }, "nodes": [check] } }) };
            let last = json!({ "oid": theirs, "message": "c", "checkSuites": { "pageInfo": { "hasNextPage": false }, "nodes": [] }, "statusCheckRollup": checks });
            let pr = json!({ "title": "t", "body": "", "all": { "totalCount": 1, "nodes": [{ "commit": { "message": "c" } }] }, "headRefOid": theirs, "isCrossRepository": false, "changedFiles": 1, "files": { "nodes": [{ "path": "c", "changeType": "ADDED" }] }, "commits": { "nodes": [{ "commit": last }] }, "mergeQueue": null });
            std::fs::write(dir.join("said-7"), json!({ "data": { "repository": { "pullRequest": pr } } }).to_string()).unwrap();
        };
        let key = "every merge, by after.yml";
        pr("COMPLETED", "FAILURE");
        // No pull request goes into it, or one whose last commit is not in what is pushed, or is not here at all.
        assert_eq!(push(&over("main", json!([]), json!([])), &[]), (true, None, String::new(), 1));
        assert_eq!(push(&into(&theirs), &[]), (true, None, String::new(), 1));
        assert_eq!(push(&into(&"1".repeat(40)), &[]), (true, None, String::new(), 1));
        // Now it is in there.
        git(&at, &["merge", "-q", "--no-edit", "theirs"]);
        for (state, conclusion, says) in [("COMPLETED", "FAILURE", "has failed"), ("IN_PROGRESS", "", "still runs"), ("", "", "No check has passed")] {
            pr(state, conclusion);
            let (went, why, ..) = push(&into(&theirs), &[(key, Mark::Test)]);
            assert!(!went && matches!(&why, Some(Why::Checks(w)) if w.contains("pull request #7") && w.contains(says)), "{why:?}");
        }
        pr("COMPLETED", "SUCCESS");
        let (went, why, also, _) = push(&into(&theirs), &[]);
        assert!(!went && why == Some(Why::Unmarked(key.into())) && also.contains("pull request #7"), "{why:?} {also}");
        assert_eq!(push(&into(&theirs), &[(key, Mark::Production)]).1, Some(Why::Production(key.into())));
        assert!(push(&into(&theirs), &[(key, Mark::Test)]).0);
        std::fs::remove_file(dir.join("said-7")).unwrap();
        assert!(matches!(push(&into(&theirs), &[(key, Mark::Test)]).1, Some(Why::Checks(w)) if w.contains("did not say")));
        // GitHub merges its own one by itself, or that of another repository with a branch of this name.
        let later = |cross: bool, auto: Value| over("main", json!([]), json!([{ "number": 8, "isCrossRepository": cross, "autoMergeRequest": auto }]));
        let on = json!({ "enabledAt": "x" });
        assert!(matches!(push(&later(false, on.clone()), &[]).1, Some(Why::Else(w)) if w.contains("#8")));
        assert!(push(&later(true, on), &[]).0 && push(&later(false, Value::Null), &[]).0);
        // The first branch over there is this one now, whatever stands here.
        assert_eq!(push(&over("own", json!([]), json!([])), &[]).1, Some(Why::Else("What starts at a push stands in own of origin, and that is not known here. Run `git fetch origin` first.".into())));
        let mut many = into(&theirs);
        many["data"]["repository"]["into"]["totalCount"] = json!(101);
        assert!(matches!(push(&many, &[]).1, Some(Why::Else(w)) if w.contains("more open pull requests")));
        for silent in [json!(""), json!({}), json!({ "data": { "repository": null } }), json!({ "data": { "repository": { "defaultBranchRef": { "name": "main" } } } })] {
            assert_eq!(push(&silent, &[]).1, Some(Why::Silent), "{silent}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_pull_request_goes_only_to_the_repository_of_the_person() {
        let (dir, at) = repo("guard-pull");
        let ask = "gh pr create -t x -F body.md";
        std::fs::write(at.join("body.md"), "What it does").unwrap();
        all(&at, false, &[ask]);
        // One branch over there has a workflow that can do more than test.
        git(&at, &["switch", "-qc", "live", "main"]);
        write(&at, ".github/workflows/see.yml", "on: pull_request\njobs:\n  a:\n    environment: live\n");
        git(&at, &["push", "-q", "origin", "live"]);
        git(&at, &["switch", "-q", "own"]);
        git(&at, &["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/main"]);
        git(&at, &["remote", "set-url", "origin", "git@github.com:Some/One.git"]);
        std::fs::write(at.join("body.md"), "What it does").unwrap();
        stand_in(&dir);
        std::fs::write(dir.join("said"), over("main", json!([]), json!([])).to_string()).unwrap();
        all(&at, false, &["gh pr create -t x -b y -B live", "gh pr create -t x -b y -B none", "gh pr create -t x -b y -H live", "gh pr create -t x -b y -H other:own"]);
        all(&at, true, &["gh pr create -t x -b y -B main", "gh pr create -t x -b y -H own"]);
        all(&at, true, &[ask, "gh pr create -t x -b y -R some/one"]);
        all(&at, false, &["gh pr create -t x -b y -R other/one", "gh pr create -t x -F missing.md"]);
        let none = Marks::new();
        assert!(Place::new(&at, &at, None, &none).holds(&[Fact::Pull { repo: None, base: None, head: None, texts: Vec::new() }]).is_none());
        std::fs::write(at.join("body.md"), "For @somebody").unwrap();
        all(&at, false, &[ask]);
        std::fs::write(at.join("CODEOWNERS"), "* @somebody").unwrap();
        all(&at, false, &["gh pr create -t x -b y"]);
        std::fs::remove_file(at.join("CODEOWNERS")).unwrap();
        all(&at, true, &["gh pr create -t x -b y"]);
        // GitHub reads it where the pull request goes to.
        git(&at, &["stash", "-qu"]);
        git(&at, &["switch", "-q", "main"]);
        write(&at, "CODEOWNERS", "* @somebody");
        git(&at, &["update-ref", "refs/remotes/origin/main", "main"]);
        git(&at, &["switch", "-q", "own"]);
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
