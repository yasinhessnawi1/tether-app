//! What only Git can say about a command: where a push would land, what would be lost, what is in the folder
//! of the session. It only reads. What it cannot find out counts as no.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::filter;
use super::judge::{self, Deploy, Fact, Push};
use super::turns::{Mark, Marks};

const WITHIN: Duration = Duration::from_secs(2);
/// The other side is asked about the branch before each push.
const FAR: Duration = Duration::from_secs(5);
/// These are somebody's, whatever the first branch is called.
const SHARED: &[&str] = &["main", "master", "trunk", "develop", "production", "prod", "staging", "gh-pages"];

/// All of it together. Claude goes on when a hook takes too long, so this ends well before that.
pub const WHOLE: Duration = Duration::from_secs(15);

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
    /// After this nothing goes through any more.
    pub until: Instant,
    addresses: RefCell<BTreeMap<String, Leads>>,
    /// The folder of Tether's own files.
    pub dir: PathBuf,
    /// GitHub's program.
    gh: PathBuf,
}

/// What the other side says of a branch.
struct Over {
    first: String,
    /// Only there it is known which pull requests there are.
    at_github: bool,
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
    /// The time was over before all of it was known.
    Late,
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
        Place { cwd, root, own, marks, homes: vec![root.into()], why: RefCell::new(None), also: RefCell::default(), until: Instant::now() + WHOLE, addresses: RefCell::default(), dir: if cfg!(test) { std::env::temp_dir().join("tether-guard-far") } else { crate::machines::config_dir() }, gh: "gh".into() }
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

    /// ssh is asked once for each address.
    fn leads(&self, address: &str) -> Leads {
        self.addresses.borrow_mut().entry(address.into()).or_insert_with(|| leads_to(self.cwd, address, self.left(WITHIN))).clone()
    }

    fn is_own(&self, address: &str) -> bool {
        self.own.is_some_and(|own| address == own || matches!(self.leads(address), Leads::GitHub(r) if r.eq_ignore_ascii_case(own)))
    }

    /// None: not all of them hold, so the command may not go on. Else what it takes to the person's repository.
    pub fn holds(&self, facts: &[Fact]) -> Option<Vec<Went>> {
        if let Some(name) = std::env::vars_os().find_map(|(k, _)| turns_git(&k.to_string_lossy())) {
            return self.no(Why::Else(format!("This session was started with {name}, and nobody can say here where Git goes with that.")));
        }
        let all: Option<Vec<_>> = facts.iter().map(|f| self.is(f)).collect();
        if Instant::now() >= self.until {
            self.also.take();
            return self.no(Why::Late);
        }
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
            Fact::Unsaved => is_saved(&self.top()?, &|| self.left(WITHIN), 0),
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

    fn left(&self, within: Duration) -> Duration {
        within.min(self.until.saturating_duration_since(Instant::now()))
    }

    fn workflows(&self, commit: &str) -> Option<Tree> {
        workflows(self.cwd, commit, self.left(WITHIN))
    }

    fn git_within(&self, args: &[&str], within: Duration) -> Option<String> {
        said(self.cwd, args, None, self.left(within)).map(|out| String::from_utf8_lossy(&out).trim_end_matches(['\n', '\r']).to_string())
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
        no(to.lines().count() != 1 || !self.is_own(&to))?;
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
        // First what is known here.
        if self.marks.get(&branch_key(&branch)) == Some(&Mark::Production) {
            return self.no(Why::Production(branch_key(&branch)));
        }
        // What runs on GitHub's machines with its keys is the person's to change. In a merge only what is new in it.
        let ci = |before: &[&str]| self.git(&[before, &["--"], CI].concat()).filter(String::is_empty);
        let new = |but: &str| ci(&["log", "-c", "--full-history", "--format=", "--name-only", &commit, "--not", but]);
        new(&format!("--remotes={remote}"))?;
        if skips(&self.git(&["log", "-1", "--format=%B", &commit])?) {
            return self.no(Why::Else(SKIPS.into()));
        }
        let over = self.over_there(remote, &branch)?;
        let merges = self.completes(&over, &commit, None)?;
        let more = self.may_land(&config, remote, &branch, &over.first, &commit, merges)?;
        // In a branch that is more than one also what stands in another one there already. A merge can bring back an
        // old one too, and then none of its commits says so.
        if more {
            let there = format!("refs/remotes/{remote}/{branch}");
            let known = self.is_there(&there)?;
            if known {
                new(&there)?;
            }
            let before = if known { there } else { format!("refs/remotes/{remote}/{}", over.first) };
            ci(&["diff", "--name-only", "--no-renames", &before, &commit])?;
        }
        Some(Went { what: "push", branch, commit, ..Went::default() })
    }

    /// Whether something may land in this branch, by what the person has said: of the branch, when it is more than
    /// one, and of each workflow that a push to it starts. Some(true): it is more than a branch. `commit`: what is
    /// pushed. GitHub takes the workflows that stand there. `merge`: a pull request is closed with it. None: nobody can say, and
    /// in a branch that is more than one that counts as yes.
    fn may_land(&self, config: &Config, remote: &str, branch: &str, first: &str, commit: &str, merge: Option<bool>) -> Option<bool> {
        let there = format!("refs/remotes/{remote}/{first}");
        if self.git(&["show-ref", "--verify", "-q", &there]).is_none() {
            return self.no(Why::Else(format!("What starts at a push stands in {first} of {remote}, and that is not known here. Run `git fetch {remote}` first.")));
        }
        let trees = [self.workflows(commit)?, self.workflows(&there)?];
        let w = wants(branch, first, config.last("init.defaultbranch"), &trees);
        let key = branch_key(branch);
        let more = w.branch || self.marks.contains_key(&key);
        let keys = w.merge.iter().filter(|_| merge.unwrap_or(more)).map(|n| merge_key(n)).chain(more.then_some(key)).chain(w.every.iter().map(|(n, _)| push_key(n)));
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
        let to = self.git(&["remote", "get-url", "--push", remote])?;
        match self.leads(&to) {
            Leads::GitHub(_) => {}
            Leads::Nowhere => return self.no(Why::Else(format!("Nobody can say here to which computer the address of {remote} leads."))),
            Leads::Elsewhere => {
                if let Some(set) = own_way(&self.git(&["config", "-z", "--show-scope", "--name-only", "--list"])?) {
                    return self.no(Why::Else(format!("The settings of this repository have {set}, which can run a program or change an address, so {remote} is not asked how it stands there.")));
                }
                // The folder that a test asks is named as seen from here.
                let folder = self.cwd.join(&to);
                let to = if cfg!(debug_assertions) && folder.is_dir() { folder.to_string_lossy().into_owned() } else { to };
                let Some(far) = far(&self.dir, &to, &|| self.left(FAR)) else { return self.no(Why::Silent) };
                let first = far.lines().find_map(|l| l.strip_prefix("ref: refs/heads/")?.split('\t').next().map(String::from))?;
                return Some(Over { first, at_github: false, into: Vec::new(), goes_later: None });
            }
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
        Some(Over { first: first.into(), at_github: true, into, goes_later })
    }

    /// Whether open pull requests are completed when this commit lands in the branch, by a push or by a merge: GitHub
    /// counts one as merged once its last commit is in the branch it goes into. Each of them has to be fit for that.
    /// Some(None): nobody can say. `but`: the one that is merged itself.
    fn completes(&self, over: &Over, commit: &str, but: Option<&str>) -> Option<Option<bool>> {
        if let Some(n) = &over.goes_later {
            return self.no(Why::Else(format!("For pull request #{n} somebody has turned on that GitHub merges it by itself, and they have not seen what this adds.")));
        }
        if !over.at_github {
            return Some(None);
        }
        let mut done = self.are_in(&over.into, commit)?;
        done.retain(|(n, _)| Some(n.as_str()) != but);
        if done.is_empty() {
            return Some(Some(false));
        }
        if done.len() > MANY {
            return self.no(Why::Else(format!("This would merge {} other pull requests as well.", done.len())));
        }
        let names: Vec<&str> = done.iter().map(|(n, _)| n.as_str()).collect();
        let all = self.asks_github(&pulls(&names), &[], FAR);
        for (n, last) in &done {
            let pr = &all[format!("p{n}")];
            let said = if pr["headRefOid"] == last.as_str() { objection(pr) } else { Some("GitHub did not say how it stands.") };
            if let Some(why) = said {
                return self.no(Why::Checks(format!("This would merge pull request #{n} as well. {why}")));
            }
        }
        self.also.replace(format!("This would merge pull request #{} as well.", names.join(", #")));
        Some(Some(true))
    }

    /// Those whose last commit stands in this one or before it.
    fn are_in(&self, all: &[(String, String)], commit: &str) -> Option<Vec<(String, String)>> {
        if all.is_empty() {
            return Some(Vec::new());
        }
        all.iter().all(|(_, c)| c.len() >= 40 && c.bytes().all(|b| b.is_ascii_hexdigit())).then_some(())?;
        let asked: String = all.iter().map(|(_, c)| format!("{c}\n")).collect();
        let text = |args: &[&str], input: &str| said(self.cwd, args, Some(input.as_bytes()), self.left(WITHIN)).and_then(|o| String::from_utf8(o).ok());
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
        let said = crate::ssh::run_with_timeout(c, None, self.left(within)).ok().filter(|(ok, ..)| *ok).and_then(|(_, out, _)| serde_json::from_slice::<Value>(&out).ok());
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
        (at.lines().count() == 1 && self.is_own(&at) && matches!(self.leads(&at), Leads::GitHub(_)) && repo.is_none_or(|r| r.eq_ignore_ascii_case(own))).then(|| remote.into())
    }

    /// This folder as seen from the top of its repository, which has to be the person's. "." is the top.
    fn folder(&self) -> Option<String> {
        let config = self.config()?;
        let remotes = config.remotes();
        let remote = remotes.iter().find(|r| **r == "origin").or(if let [one] = &remotes[..] { Some(one) } else { None })?;
        let to = self.git(&["remote", "get-url", "--push", "--all", remote])?;
        (to.lines().count() == 1 && self.is_own(&to)).then_some(())?;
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
        let all = &self.asks_github(&pulls(&[number]), &[], FAR);
        let pr = &all[format!("p{number}")];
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
        // It may complete others with it, as a push does.
        if self.git(&["rev-parse", "--verify", "-q", &format!("{head}^{{commit}}")]).is_none() {
            return self.no(Why::Else(format!("Its newest commit is not here, so nobody can say what else it would merge. Run `git fetch {remote}` first.")));
        }
        self.completes(&self.over_there(&remote, base)?, head, Some(number))?;
        self.may_land(&config, &remote, base, first, &there, Some(true))?;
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
        for tree in [self.workflows(&there)?, self.workflows(&commit)?] {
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

/// More pull requests than this are not completed by one push or one merge.
const MANY: usize = 10;
/// What says to GitHub and to others like it what they run.
const CI: &[&str] = &[":/.github", ":/.gitlab-ci.yml", ":/.circleci", ":/azure-pipelines.yml", ":/bitbucket-pipelines.yml", ":/Jenkinsfile", ":/.travis.yml", ":/.buildkite", ":/.drone.yml", ":/.woodpecker", ":/.woodpecker.yml"];
const SKIPS: &str = "A message in it says that the checks are skipped.";

fn skips(message: &str) -> bool {
    let low = message.to_lowercase();
    ["[skip ci]", "[ci skip]", "[no ci]", "[skip actions]", "[actions skip]", "skip-checks:true", "skip-checks: true"].iter().any(|w| low.contains(w))
}

const WORKFLOWS: &str = "It changes what runs on GitHub's machines.";
const PULL: &str = "title body all:commits(first:100){totalCount nodes{commit{message}}} state baseRefName baseRef{target{oid}} headRefOid isCrossRepository mergeQueue{id} changedFiles files(first:100){nodes{path changeType}} \
    commits(last:1){nodes{commit{oid message checkSuites(first:100){pageInfo{hasNextPage} nodes{status conclusion branch{name} matchingPullRequests(first:1){totalCount} checkRuns{totalCount} workflowRun{event runNumber workflow{databaseId}}}} \
    statusCheckRollup{contexts(first:100){pageInfo{hasNextPage} nodes{__typename ... on CheckRun{name status conclusion checkSuite{branch{name} matchingPullRequests(first:1){totalCount} workflowRun{event runNumber workflow{databaseId}}}} ... on StatusContext{context state}}}}}}}";

/// How these pull requests stand, in one question. The answer names them `p7`.
fn pulls(numbers: &[&str]) -> String {
    let all: String = numbers.iter().map(|n| format!(" p{n}:pullRequest(number:{n}){{{PULL}}}")).collect();
    format!("query($o:String!,$n:String!){{repository(owner:$o,name:$n){{defaultBranchRef{{name target{{oid}}}}{all}}}}}")
}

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

/// Whether a commit has all that lies there. A repository inside it is looked at by itself: Git would go into it with
/// what that one names.
fn is_saved(top: &Path, left: &dyn Fn() -> Duration, depth: usize) -> Option<()> {
    said(top, &["status", "--porcelain", "--untracked-files=all", "--ignore-submodules=dirty"], None, left())?.is_empty().then_some(())?;
    let all = String::from_utf8(said(top, &["ls-files", "-s", "-z"], None, left())?).ok()?;
    let inner = all.split('\0').filter(|l| l.starts_with("160000 ")).filter_map(|l| l.split_once('\t')).map(|(_, name)| top.join(name)).filter(|p| p.join(".git").symlink_metadata().is_ok());
    let mut inner = inner.peekable();
    (depth < 5 || inner.peek().is_none()).then_some(())?;
    inner.all(|p| is_saved(&p, left, depth + 1).is_some()).then_some(())
}

/// The programs through which the settings there send a file when Git reads it, each with nothing in its place.
fn unfiltered(at: &Path, within: Duration) -> Option<Vec<String>> {
    let all = String::from_utf8(said(at, &["config", "-z", "--name-only", "--list"], None, within)?).ok()?;
    let names: std::collections::BTreeSet<&str> = all.split('\0').filter_map(|k| k.strip_prefix("filter.")?.rsplit_once('.')).map(|(name, _)| name).collect();
    // Such a name cannot be said in one line.
    (!names.iter().any(|n| n.contains('='))).then_some(())?;
    Some(names.iter().flat_map(|n| ["clean=", "smudge=", "process=", "required=false"].map(|k| format!("filter.{n}.{k}"))).collect())
}

/// Git with nothing that it takes from the variables around it.
fn plain_git() -> Command {
    let mut c = Command::new("git");
    for (k, _) in std::env::vars_os().filter(|(k, _)| k.to_string_lossy().to_uppercase().starts_with("GIT_")) {
        c.env_remove(k);
    }
    c.env("GIT_TERMINAL_PROMPT", "0");
    c
}

/// A variable with which the Git of a session goes to another place than the one that is looked at here. The two for ssh
/// are looked at with the address.
fn turns_git(name: &str) -> Option<String> {
    const FINE: &[&str] = &["EDITOR", "SEQUENCE_EDITOR", "PAGER", "MERGE_AUTOEDIT", "TERMINAL_PROMPT", "ASKPASS", "OPTIONAL_LOCKS", "SSH", "SSH_COMMAND"];
    let name = name.to_uppercase();
    let of = name.strip_prefix("GIT_")?;
    let who = |w: &str| of.strip_prefix(w).is_some_and(|t| ["NAME", "EMAIL", "DATE"].contains(&t));
    (!FINE.contains(&of) && !who("AUTHOR_") && !who("COMMITTER_")).then_some(name)
}

/// What Git says there. None: it failed, or took too long. All that the guard, the card and a persona ask goes this way.
/// Nobody has asked for this look, so no program runs that the repository names: no hook, nothing that watches or
/// changes its files, nothing that checks a signature, and nothing that fetches what is missing. The other side is asked
/// in `far`.
pub(crate) fn said(at: &Path, args: &[&str], input: Option<&[u8]>, within: Duration) -> Option<Vec<u8>> {
    let begun = Instant::now();
    let mut c = plain_git();
    c.args(["-c", "core.fsmonitor=false", "-c", "core.hooksPath=/dev/null", "-c", "log.showSignature=false"]);
    // Only this one reads the files themselves.
    if args.first() == Some(&"status") {
        for set in unfiltered(at, within)? {
            c.args(["-c", &set]);
        }
    }
    let within = within.saturating_sub(begun.elapsed());
    // With these two set otherwise it would not name all that has changed.
    c.env("GIT_ALLOW_PROTOCOL", "none").args(["-c", "diff.relative=false", "-c", "log.showRoot=true"]).args(args).current_dir(at).env("GIT_OPTIONAL_LOCKS", "0").env("GIT_NO_REPLACE_OBJECTS", "1");
    let (ok, out, _) = crate::ssh::run_with_timeout(c, input, within).ok()?;
    ok.then_some(out)
}

/// How the other side names its first branch. It is asked at the address that was looked at, and from outside of every
/// repository, so only the settings of the person count, such as their login. None: it did not say, or those settings
/// lead somewhere else. `dir`: of Tether's own files, where nobody else can put anything.
fn far(dir: &Path, address: &str, left: &dyn Fn() -> Duration) -> Option<String> {
    // The tests ask a folder.
    let ways = if cfg!(debug_assertions) { "file:https:ssh" } else { "https:ssh" };
    let apart = dir.join("apart");
    crate::moving::private_dir(&apart).ok()?;
    let none = apart.join("no-repository");
    none.symlink_metadata().is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound).then_some(())?;
    let ask = |more: &[&str]| {
        let mut c = plain_git();
        c.arg("ls-remote").args(more).current_dir(&apart).env("GIT_DIR", &none).env("GIT_ALLOW_PROTOCOL", ways);
        let (ok, out, _) = crate::ssh::run_with_timeout(c, None, left()).ok()?;
        ok.then_some(String::from_utf8(out).ok()?)
    };
    (ask(&["--get-url", "--", address])?.trim_end() == address).then_some(())?;
    ask(&["--symref", "--upload-pack=git-upload-pack", "--", address, "HEAD"])
}

/// A setting of the repository itself that has a program for the way to another side, or turns its address. A push
/// would use it. `all`: with where each one stands.
fn own_way(all: &str) -> Option<&str> {
    let mut all = all.split('\0');
    while let (Some(scope), Some(key)) = (all.next(), all.next()) {
        let of = |a: &str, b: &str| key.starts_with(a) && key.ends_with(b);
        let is = ["core.sshcommand", "core.gitproxy", "core.askpass"].contains(&key) || of("credential.", "") || of("url.", "") || of("remote.", ".uploadpack") || of("remote.", ".receivepack") || of("remote.", ".vcs");
        if is && !matches!(scope, "system" | "global" | "command") {
            return Some(key);
        }
    }
    None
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
pub(crate) fn workflows(at: &Path, commit: &str, within: Duration) -> Option<Tree> {
    let out = said(at, &["ls-tree", "-z", "--full-tree", commit, ".github/workflows/"], None, within)?;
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
    let out = said(at, &["cat-file", "--batch"], Some(asked.as_bytes()), within)?;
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

/// Where an address leads.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Leads {
    /// `owner/name`
    GitHub(String),
    Elsewhere,
    /// Nobody can say.
    Nowhere,
}

/// `at`: the folder whose settings count.
pub(crate) fn leads_to(at: &Path, url: &str, within: Duration) -> Leads {
    leads_by(url, |to| {
        // Git may have an ssh of its own, which goes somewhere else than the one that is asked here.
        let env = ["GIT_SSH", "GIT_SSH_COMMAND"].into_iter().filter_map(std::env::var_os).map(|v| v.into_string().ok());
        let set = said(at, &["config", "--default", "", "--get", "core.sshCommand"], None, within).and_then(|v| String::from_utf8(v).ok());
        env.chain([set]).all(|v| v.is_some_and(|v| only_a_key(v.trim()))).then_some(())?;
        let mut c = Command::new("ssh");
        c.arg("-G");
        for (how, what) in [("-l", to.user), ("-p", to.port)] {
            if let Some(w) = what {
                c.args([how, w]);
            }
        }
        c.arg(to.host);
        let (ok, out, _) = crate::ssh::run_with_timeout(c, None, within).ok()?;
        ok.then_some(())?;
        let out = String::from_utf8_lossy(&out);
        let of = |key: &str| out.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix(' ')).map(|v| v.trim().to_string());
        Some((of("user")?, of("hostname")?, of("port")?))
    })
}

/// Whether this is Git's usual ssh, at most with a key to take. Those with two accounts have one like that. It chooses
/// no place, and all other options may.
fn only_a_key(command: &str) -> bool {
    // A shell reads it.
    if !command.bytes().all(|b| b.is_ascii_alphanumeric() || b" ._~/:=-".contains(&b)) {
        return false;
    }
    let words: Vec<&str> = command.split(' ').filter(|w| !w.is_empty()).collect();
    let Some((program, options)) = words.split_first() else { return true };
    let mut keys = 0;
    *program == "ssh"
        && options.chunks(2).all(|two| match two {
            ["-i", file] => {
                keys += 1;
                !file.starts_with('-')
            }
            ["-o", "IdentitiesOnly=yes"] => true,
            ["-o", what] => what.strip_prefix("IdentityAgent=").is_some_and(|v| !v.is_empty()),
            _ => false,
        })
        && (keys == 1 || options.is_empty())
}

/// Whom ssh is told to go to.
struct To<'a> {
    user: Option<&'a str>,
    host: &'a str,
    port: Option<&'a str>,
}

/// Only of an address in one of a few plain forms anybody can say where it leads: what reads it here could else read it
/// in another way than Git. `ssh`: the user, the computer and the port that ssh would really take, as each of them may
/// come from the person's own settings.
fn leads_by(url: &str, ssh: impl Fn(To) -> Option<(String, String, String)>) -> Leads {
    let only = |t: &str, more: &[u8]| !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric() || more.contains(&b));
    let name = |t: &str| only(t, b"._-") && !t.starts_with('-');
    let repo = |path: &str| {
        let (owner, own) = path.split_once('/')?;
        let own = own.strip_suffix(".git").unwrap_or(own);
        (only(owner, b"-") && only(own, b"._-") && !matches!(own, "." | "..")).then(|| Leads::GitHub(format!("{owner}/{own}")))
    };
    // Something that is nearly GitHub is not another one.
    let elsewhere = |host: &str, path: &str| {
        let near = host.to_lowercase().trim_end_matches('.').ends_with("github.com");
        (!near && name(host) && only(path, b"._~/-")).then_some(Leads::Elsewhere)
    };
    let found = || -> Option<Leads> {
        let (by_ssh, who, path) = if let Some(rest) = url.strip_prefix("https://") {
            let (who, path) = rest.split_once('/')?;
            (false, who, path)
        } else if let Some(rest) = url.strip_prefix("ssh://") {
            let (who, path) = rest.split_once('/')?;
            (true, who, path)
        } else if url.contains("://") {
            return url.strip_prefix("file:///").filter(|p| only(p, b"._~/-")).map(|_| Leads::Elsewhere);
        } else if let Some((who, path)) = url.split_once(':').filter(|(who, _)| who.len() > 1 && !who.contains(['/', '\\'])) {
            (true, who, path)
        } else {
            // A folder. On Windows one letter before the `:` is a disk.
            return Some(Leads::Elsewhere);
        };
        let (user, at) = who.split_once('@').map_or((None, who), |(u, h)| (Some(u), h));
        let (host, port) = at.split_once(':').map_or((at, None), |(h, p)| (h, Some(p)));
        (user.is_none_or(name) && name(host) && port.is_none_or(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))).then_some(())?;
        if !by_ssh {
            return if (host, port) == ("github.com", None) { repo(path) } else { elsewhere(host, path) };
        }
        match ssh(To { user, host, port })? {
            (user, host, port) if matches!((host.as_str(), port.as_str()), ("github.com", "22") | ("ssh.github.com", "443")) => repo(path).filter(|_| user == "git"),
            (_, host, _) => elsewhere(&host, path),
        }
    };
    found().unwrap_or(Leads::Nowhere)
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

    /// Stands in for GitHub's program: it says what stands in `said` beside it, or in `pulls` when it is asked how
    /// some of them stand, and writes down what it was asked. With `slow` it takes so many seconds.
    #[cfg(unix)]
    pub fn stand_in(dir: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let gh = dir.join("gh");
        std::fs::write(&gh, "#!/bin/sh\ncd \"$(dirname \"$0\")\"; echo \"$@\" >> asked; [ -f slow ] && sleep $(cat slow); case \"$*\" in *pullRequest\\(number*) cat pulls;; *) cat said;; esac\n").unwrap();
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
        for (key, value) in [("remote.origin.pushurl", "../other"), ("url.../other.insteadOf", "../far"), ("url.../other.pushInsteadOf", "../far"), ("url.https://evil.example?@github.com/a/b.pushInsteadOf", "../far")] {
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
                std::fs::write(dir.join("pulls"), json!({ "data": { "repository": { "defaultBranchRef": first(), "p7": pr } } }).to_string()).unwrap();
                let mut place = Place::new(&at, &at, Some("some/one"), marks);
                place.gh = gh.clone();
                let went = place.holds(&[Fact::Merge { number: "7".into(), repo: repo.map(Into::into), commit: commit.map(Into::into) }]);
                (went.map(|w| w[0].clone()), place.why.take())
            };
            let (good, this) = (pr(json!([ok])), Some(head.as_str()));
            let around = |into: Value, from: Value| std::fs::write(dir.join("said"), over("main", into, from).to_string()).unwrap();
            around(json!([{ "number": 7, "headRefOid": head }]), json!([]));
            let checks = |r: (Option<Went>, Option<Why>)| match r {
                (None, Some(Why::Checks(why) | Why::Else(why))) => why,
                other => panic!("{other:?}"),
            };
            let went = Went { what: "merge", branch: "main".into(), commit: head.clone(), of: "#7".into() };
            assert_eq!(merge(good.clone(), &[], None, this, &marks), (Some(went.clone()), None));
            assert_eq!(merge(good.clone(), &[], Some("some/one"), this, &marks).0, Some(went));
            let asked = std::fs::read_to_string(dir.join("asked")).unwrap();
            assert!(asked.contains("api graphql") && asked.contains("p7:pullRequest(number:7)"), "{asked}");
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
            // It completes another one with it, or that is not known, or the base itself goes on by itself.
            around(json!([{ "number": 7, "headRefOid": head }, { "number": 8, "headRefOid": base }]), json!([]));
            assert!(checks(merge(good.clone(), &[], None, this, &marks)).contains("pull request #8 as well"));
            around(json!([]), json!([{ "number": 9, "isCrossRepository": false, "autoMergeRequest": { "enabledAt": "x" } }]));
            assert!(checks(merge(good.clone(), &[], None, this, &marks)).contains("#9"));
            std::fs::write(dir.join("said"), "").unwrap();
            assert_eq!(merge(good.clone(), &[], None, this, &marks), (None, Some(Why::Silent)));
            around(json!([]), json!([]));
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
        // Nobody knows there which pull requests a push completes, so one to a branch that is more than one may do it.
        std::fs::remove_file(at.join("ci")).unwrap();
        std::fs::remove_dir_all(at.join(".github")).unwrap();
        git(&at, &["switch", "-qc", "next", "main"]);
        write(&at, ".github/workflows/after.yml", "on:\n  pull_request:\n    types: [closed]\n");
        git(&at, &["push", "-q", "origin", "next:main"]);
        git(&at, &["branch", "-qf", "main", "next"]);
        let two = [("every push, by ci.yml", t), ("branch main", t)];
        assert_eq!(push("main", &two), waits("every merge, by after.yml"));
        assert_eq!(push("main", &[two[0], two[1], ("every merge, by after.yml", t)]), (true, None));
        assert_eq!(push("own", &ci), (true, None));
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

    /// A program that leaves a file beside it when it runs. It signs as well, so that there is a signature to look at.
    #[cfg(unix)]
    pub fn leaves_a_mark(program: &Path) {
        let left = program.with_extension("ran");
        std::fs::write(program, format!("#!/bin/sh\necho ran >> '{}'\necho '[GNUPG:] SIG_CREATED x' >&2\nprintf -- '-----BEGIN PGP SIGNATURE-----\\nx\\n-----END PGP SIGNATURE-----\\n'\n", left.display())).unwrap();
        std::fs::set_permissions(program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    }

    #[cfg(unix)]
    fn signed(at: &Path, program: &Path) {
        write(at, ".gitattributes", "* filter=some.one\n");
        git(at, &["config", "gpg.program", program.to_str().unwrap()]);
        git(at, &["commit", "-qS", "--allow-empty", "-m", "signed"]);
    }

    /// The settings of this repository name it wherever a look could run one.
    #[cfg(unix)]
    pub fn names(at: &Path, program: &Path) {
        let program = program.to_str().unwrap();
        for (key, value) in [("core.fsmonitor", program), ("filter.some.one.clean", program), ("filter.some.one.process", program), ("filter.some.one.required", "true"), ("log.showSignature", "true"), ("remote.gone.url", &format!("ext::{program}")), ("remote.gone.promisor", "true"), ("protocol.ext.allow", "always")] {
            git(at, &["config", key, value]);
        }
    }

    /// Of the same length and at another time, so Git has to read it.
    #[cfg(unix)]
    fn touch(file: &Path, s: u64) {
        std::fs::File::options().write(true).open(file).unwrap().set_modified(std::time::UNIX_EPOCH + Duration::from_secs(s)).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_look_runs_nothing_that_the_repository_names() {
        let (dir, at) = repo("guard-programs");
        // With another one inside it, which names them too.
        git(&dir, &["init", "-q", "-b", "main", "work/inner"]);
        let inner = at.join("inner");
        write(&inner, "c", "1");
        let (program, ran) = (dir.join("program"), dir.join("program.ran"));
        leaves_a_mark(&program);
        signed(&inner, &program);
        signed(&at, &program);
        names(&inner, &program);
        names(&at, &program);
        std::fs::remove_file(&ran).unwrap();
        let missing = "0000000000000000000000000000000000000001";
        let looks: [&[&str]; 3] = [&["status", "--porcelain"], &["log", "-1", "--format=%B"], &["ls-tree", missing]];
        for (n, look) in looks.iter().enumerate() {
            for (m, file) in [at.join("a"), inner.join("c")].iter().enumerate() {
                touch(file, 1_000_000 + (n * 2 + m) as u64);
            }
            let _ = Command::new("git").current_dir(&at).args(*look).output().unwrap();
            assert!(ran.exists(), "{look:?} runs it where nothing is in the way");
            std::fs::remove_file(&ran).unwrap();
        }
        touch(&at.join("a"), 2_000_000);
        for look in looks {
            said(&at, look, None, WITHIN);
            assert!(!ran.exists(), "{look:?}");
        }
        touch(&inner.join("c"), 2_000_001);
        assert!(is_saved(&at, &|| WITHIN, 0).is_some(), "it has read both, and nothing has changed");
        assert!(!ran.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Git's own way is taken here, so each of them runs its program there. Then the guard asks.
    #[cfg(unix)]
    #[test]
    fn the_other_side_is_asked_through_nothing_that_the_repository_names() {
        let (dir, at) = repo("guard-far");
        let (program, ran) = (dir.join("program"), dir.join("program.ran"));
        leaves_a_mark(&program);
        let (program, there) = (program.to_str().unwrap(), dir.join("far"));
        git(&dir, &["init", "-q", "--bare", "-b", "main", "far"]);
        git(&at, &["push", "-q", there.to_str().unwrap(), "HEAD:main"]);
        let there = there.to_str().unwrap();
        let turned = format!("url.ext::{program}.insteadOf");
        let marks = Marks::new();
        let place = || Place { dir: dir.clone(), ..Place::new(&at, &at, None, &marks) };
        let asks = |place: &Place| (place.over_there("side", "own").map(|o| o.first), place.why.take());
        // Nobody listens at these.
        let (ssh, old) = ("ssh://127.0.0.1:9/a", "git://127.0.0.1/a");
        let all: [(&str, &str, &str); 8] = [
            (there, "remote.side.uploadpack", program),
            (there, "remote.side.vcs", "ext"),
            (there, turned.as_str(), there),
            (ssh, "core.sshCommand", program),
            (old, "core.gitProxy", program),
            (there, "credential.helper", program),
            (there, "credential.https://some.one.helper", program),
            (there, "core.askPass", program),
        ];
        for (address, key, value) in all {
            git(&at, &["remote", "add", "side", address]);
            git(&at, &["config", "protocol.ext.allow", "always"]);
            assert_eq!(asks(&place()).0.as_deref(), (address == there).then_some("main"), "{key}");
            for scope in ["--local", "--worktree"] {
                git(&at, &["config", "extensions.worktreeConfig", "true"]);
                git(&at, &["config", scope, key, value]);
                let runs = key.starts_with("remote.side.up") || key.starts_with("url.") || address != there;
                if runs {
                    let _ = Command::new("git").current_dir(&at).args(["ls-remote", "side"]).output().unwrap();
                    assert!(ran.exists(), "{key} runs it where nothing is in the way");
                    std::fs::remove_file(&ran).unwrap();
                }
                let (first, why) = asks(&place());
                assert_eq!((first, ran.exists()), (None, false), "{key} {scope}");
                assert!(matches!(why, Some(Why::Else(_))), "{key} {scope}: {why:?}");
                // And also when nobody has looked for it.
                far(&dir, address, &|| WITHIN);
                assert!(!ran.exists(), "{key} {scope}");
                git(&at, &["config", scope, "--unset-all", key]);
            }
            git(&at, &["remote", "remove", "side"]);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_address_that_was_looked_at_is_the_one_that_is_asked() {
        let (dir, at) = repo("guard-address");
        let path = |name: &str| dir.join(name).to_str().unwrap().replace('\\', "/");
        for (name, first) in [("pulls", "one"), ("pushes", "two")] {
            git(&dir, &["init", "-q", "--bare", "-b", first, name]);
            git(&at, &["push", "-q", &path(name), &format!("HEAD:{first}")]);
        }
        git(&at, &["remote", "add", "side", &path("pulls")]);
        git(&at, &["remote", "set-url", "--push", "side", &path("pushes")]);
        let marks = Marks::new();
        let place = Place { dir: dir.clone(), ..Place::new(&at, &at, None, &marks) };
        assert_eq!(place.over_there("side", "own").map(|o| o.first).as_deref(), Some("two"));
        // No option, and nothing that is no address.
        for bad in ["--upload-pack=x", "ext::x", "git://127.0.0.1/a", ""] {
            assert_eq!(far(&dir, bad, &|| WITHIN), None, "{bad}");
        }
        // Nor where somebody has put a repository.
        assert!(far(&dir, &path("pushes"), &|| WITHIN).is_some());
        std::fs::create_dir(dir.join("apart/no-repository")).unwrap();
        assert_eq!(far(&dir, &path("pushes"), &|| WITHIN), None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_variable_that_leads_git_elsewhere_is_known() {
        for bad in ["GIT_DIR", "GIT_COMMON_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_CONFIG_COUNT", "GIT_CONFIG_GLOBAL", "GIT_CONFIG_PARAMETERS", "GIT_EXEC_PATH", "GIT_NAMESPACE", "git_dir"] {
            assert_eq!(turns_git(bad), Some(bad.to_uppercase()));
        }
        for fine in ["GIT_EDITOR", "GIT_ASKPASS", "GIT_AUTHOR_NAME", "GIT_COMMITTER_EMAIL", "GIT_SSH_COMMAND", "PATH", "GITHUB_TOKEN"] {
            assert_eq!(turns_git(fine), None, "{fine}");
        }
    }

    #[test]
    fn a_setting_of_the_person_is_not_one_of_the_repository() {
        let all = |scope: &str, key: &str| format!("global\0user.name\0{scope}\0{key}\0");
        for key in ["core.sshcommand", "core.gitproxy", "core.askpass", "credential.helper", "credential.https://a.b.helper", "url.x.insteadof", "url.x.pushinsteadof", "remote.a.b.uploadpack", "remote.a.vcs"] {
            for (scope, is) in [("global", false), ("system", false), ("local", true), ("worktree", true)] {
                assert_eq!(own_way(&all(scope, key)).is_some(), is, "{scope} {key}");
            }
        }
        assert_eq!(own_way(&all("local", "remote.origin.url")), None);
    }

    #[test]
    fn what_lies_in_a_repository_inside_counts() {
        let (dir, at) = repo("guard-inner");
        git(&dir, &["init", "-q", "-b", "main", "work/inner"]);
        let inner = at.join("inner");
        write(&inner, "c", "1");
        git(&at, &["add", "inner"]);
        git(&at, &["commit", "-qm", "inner"]);
        let saved = |from: &Path| Place::new(from, &at, None, &Marks::new()).is(&Fact::Unsaved).is_some();
        assert!(saved(&at));
        std::fs::write(inner.join("new"), "1").unwrap();
        assert!(!saved(&at), "a file that no commit has");
        std::fs::remove_file(inner.join("new")).unwrap();
        std::fs::write(inner.join("c"), "2").unwrap();
        assert!(!saved(&at), "a changed one");
        git(&inner, &["commit", "-qam", "2"]);
        assert!(!saved(&at), "a commit that the outer one does not know");
        git(&at, &["add", "inner"]);
        git(&at, &["commit", "-qm", "2"]);
        assert!(saved(&at));
        std::fs::create_dir(at.join("sub")).unwrap();
        std::fs::write(at.join("new"), "1").unwrap();
        assert!(!saved(&at.join("sub")), "from a folder in it the whole counts");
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
            std::fs::write(dir.join("pulls"), json!({ "data": { "repository": { "p7": pr } } }).to_string()).unwrap();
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
        std::fs::write(dir.join("pulls"), "").unwrap();
        assert!(matches!(push(&into(&theirs), &[(key, Mark::Test)]).1, Some(Why::Checks(w)) if w.contains("did not say")));
        // More than ten at once.
        let eleven: Vec<Value> = (1..12).map(|n| json!({ "number": n, "headRefOid": theirs })).collect();
        assert!(matches!(push(&over("main", json!(eleven), json!([])), &[(key, Mark::Test)]).1, Some(Why::Else(w)) if w.contains("11 other")));
        // GitHub never answers, or slowly each time. Before Claude would go on by itself it is held.
        let none = Marks::from([(key.to_string(), Mark::Test)]);
        for (slow, whole) in [("30", 1000), ("0.7", 1000)] {
            pr("COMPLETED", "SUCCESS");
            std::fs::write(dir.join("said"), into(&theirs).to_string()).unwrap();
            std::fs::write(dir.join("slow"), slow).unwrap();
            let begun = Instant::now();
            let mut place = Place::new(&at, &at, Some("some/one"), &none);
            (place.gh, place.until) = (gh.clone(), begun + Duration::from_millis(whole));
            assert!(place.holds(&[Fact::Push(Push { remote: Some("origin".into()), branch: Some("own".into()) })]).is_none());
            assert_eq!(place.why.take(), Some(Why::Late), "{slow}");
            assert!(begun.elapsed() < Duration::from_secs(8), "{:?}", begun.elapsed());
        }
        std::fs::remove_file(dir.join("slow")).unwrap();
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

    /// Each form with each part. What is not listed as known is not known, so a new form can only be too strict.
    #[test]
    fn an_address_leads_where_one_of_these_lines_says_and_else_nobody_knows() {
        // As ssh answers: a name may stand for another one, with a user and a port of its own.
        let ssh = |to: To| {
            let (user, host, port) = match to.host {
                "hub" => ("git", "github.com", "22"),
                "work" => ("git", "ssh.github.com", "443"),
                "odd" => ("git", "github.com", "2222"),
                "gone" => return None,
                // ssh writes it small.
                "GitHub.com" => ("me", "github.com", "22"),
                h => ("me", h, "22"),
            };
            Some((to.user.unwrap_or(user).to_string(), host.to_string(), to.port.unwrap_or(port).to_string()))
        };
        let hosts = ["github.com", "ssh.github.com", "hub", "work", "odd", "gone", "example.com", "GitHub.com", "github.com.", "www.github.com", "evil.example?x", "evil.example#x", "evil.example%2f", "evil.example\\x", "-oProxyCommand=x", ""];
        // The form, the users, the computer and the ports with which it is GitHub's.
        let hub: &[(&str, &[&str], &str, &[&str])] = &[
            ("https://", &["", "git@", "me@"], "github.com", &[""]),
            ("ssh://", &["git@"], "github.com", &["", ":22"]),
            ("ssh://", &["git@"], "GitHub.com", &["", ":22"]),
            ("ssh://", &["git@"], "ssh.github.com", &[":443"]),
            ("ssh://", &["", "git@"], "hub", &["", ":22"]),
            ("ssh://", &["", "git@"], "work", &["", ":443"]),
            ("ssh://", &["", "git@"], "odd", &[":22"]),
            ("", &["git@"], "github.com", &[""]),
            ("", &["git@"], "GitHub.com", &[""]),
            ("", &["", "git@"], "hub", &[""]),
            ("", &["", "git@"], "work", &[""]),
        ];
        // And another computer's, with any folder there.
        let other: &[(&str, &[&str], &str, &[&str])] = &[
            ("https://", &["", "git@", "me@"], "example.com", &["", ":22", ":443", ":8443"]),
            ("ssh://", &["", "git@", "me@"], "example.com", &["", ":22", ":443", ":8443"]),
            ("", &["", "git@", "me@"], "example.com", &[""]),
        ];
        // Over https a name of ssh is only a name, and none of GitHub's.
        let https = ["hub", "work", "odd", "gone"];
        let is = |all: &[(&str, &[&str], &str, &[&str])], how: &str, user: &str, host: &str, port: &str| all.iter().any(|(h, u, o, p)| *h == how && u.contains(&user) && *o == host && p.contains(&port));
        let mut seen = [0, 0, 0];
        for how in ["https://", "ssh://", "", "http://", "git://", "git+ssh://", "HTTPS://", "what://"] {
            for user in ["", "git@", "me@", "me:pass@", "a@b@", "evil.example?@", "evil.example#@", "evil.example%2f@", "evil.example\\@"] {
                for host in hosts {
                    for port in ["", ":22", ":443", ":8443", ":", ":x"] {
                        for path in ["a/b", "a/b.git", "A-1/b_c.d", "/a/b", "a/b/", "a//b", "a", "a/b/c", "a/..", "a_b/c", "a/b?x", "a/b#x", "a/b%20", "a/b\\c", "a/b c", ""] {
                            let url = format!("{how}{user}{host}{port}{}{path}", if how.is_empty() { ":" } else { "/" });
                            // Without a form in front a text may only be the name of a folder.
                            if how.is_empty() && url.split(':').next().is_some_and(|w| w.len() < 2 || w.contains('\\')) {
                                continue;
                            }
                            let plain = !path.is_empty() && !path.contains(['?', '#', '%', '\\', ' ']);
                            let named = https.contains(&host) && is(other, how, user, "example.com", port) && how == "https://";
                            let want = if is(hub, how, user, host, port) && matches!(path, "a/b" | "a/b.git" | "A-1/b_c.d") {
                                Leads::GitHub(path.trim_end_matches(".git").into())
                            } else if plain && (is(other, how, user, host, port) || named) {
                                Leads::Elsewhere
                            } else {
                                Leads::Nowhere
                            };
                            seen[match want { Leads::GitHub(_) => 0, Leads::Elsewhere => 1, Leads::Nowhere => 2 }] += 1;
                            assert_eq!(leads_by(&url, ssh), want, "{url}");
                        }
                    }
                }
            }
        }
        assert!(seen[0] > 50 && seen[1] > 200 && seen[2] > 10_000, "{seen:?}");
        for (url, to) in [("../far", Leads::Elsewhere), ("/w/a:b", Leads::Elsewhere), ("C:\\w\\a", Leads::Elsewhere), ("file:///w/a", Leads::Elsewhere), ("file://github.com/a/b", Leads::Nowhere), ("ext::sh -c x", Leads::Nowhere), ("https://github.com", Leads::Nowhere)] {
            assert_eq!(leads_by(url, ssh), to, "{url}");
        }
        // The real ssh, whose settings may say something else on somebody's own computer.
        let (_dir, at) = repo("guard-leads");
        assert_eq!(leads_to(&at, "https://github.com/a/b", WITHIN), Leads::GitHub("a/b".into()));
        assert_eq!(leads_to(&at, "git@-oProxyCommand=x:a/b", WITHIN), Leads::Nowhere);
        // Git's own ssh may lead somewhere else, whatever the address says.
        let ways = ["git@github.com:a/b", "ssh://git@github.com/a/b", "git@example.com:a/b", "ssh://git@example.com:22/a/b"];
        let plain = ["https://github.com/a/b", "https://example.com/a/b", "../far"];
        let all = |of: &[&str]| of.iter().map(|url| leads_to(&at, url, WITHIN)).collect::<Vec<_>>();
        let (by_ssh, others) = (all(&ways), all(&plain));
        assert_eq!(by_ssh, [Leads::GitHub("a/b".into()), Leads::GitHub("a/b".into()), Leads::Elsewhere, Leads::Elsewhere]);
        for (own, is) in [
            ("", true), ("ssh", true), ("ssh -i ~/.ssh/work", true), ("ssh -i /k/work -o IdentitiesOnly=yes", true), ("ssh -o IdentitiesOnly=yes -i C:/k/work", true), ("ssh -i k -o IdentitiesOnly=yes -o IdentityAgent=none", true),
            ("ssh -F other", false), ("ssh -i k -F other", false), ("ssh -Fother", false), ("ssh -p 2222", false), ("ssh -i k -p 2222", false), ("ssh -i k -o HostName=example.com", false), ("ssh -i k -oHostName=example.com", false),
            ("ssh -o ProxyCommand=x", false), ("ssh -i k -o ProxyCommand=x", false), ("ssh -i k -o ProxyJump=x", false), ("ssh -J x", false), ("ssh -i k example.com", false), ("ssh -i", false), ("ssh -i -Fother", false), ("ssh -i k -o", false), ("ssh -i k -o IdentityAgent=", false), ("ssh -o IdentitiesOnly=yes", false),
            ("./my-ssh", false), ("/usr/bin/ssh -i k", false), ("sh -c ssh", false), ("X=y ssh -i k", false), ("ssh -i k; x", false), ("ssh -i $(x)", false), ("ssh -i k\n-F other", false), ("ssh -i \"k k\"", false), ("SSH -i k", false),
        ] {
            assert_eq!(only_a_key(own), is, "{own}");
            git(&at, &["config", "core.sshCommand", own]);
            assert_eq!(all(&ways), if is { by_ssh.clone() } else { vec![Leads::Nowhere; ways.len()] }, "{own}");
            assert_eq!(all(&plain), others, "{own}");
        }
    }
}
