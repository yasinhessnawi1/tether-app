//! What only Git can say about a command: where a push would land, what would be lost, what is in the folder
//! of the session. It only reads. What it cannot find out counts as no.

use std::cell::Cell;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use super::judge::{self, Fact, Push};

const WITHIN: Duration = Duration::from_secs(2);
/// The other side is asked, and only when nothing here says what its first branch is.
const FAR: Duration = Duration::from_secs(5);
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
    /// The other side was asked, and gave no answer.
    pub silent: Cell<bool>,
}

/// What a command that goes on takes to the person's repository.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Went {
    /// "push", or "pull" for a pull request.
    pub what: &'static str,
    pub branch: String,
    pub commit: String,
}

impl<'a> Place<'a> {
    pub fn new(cwd: &'a Path, root: &'a Path, own: Option<&'a str>) -> Place<'a> {
        Place { cwd, root, own, silent: Cell::new(false) }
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

    /// Only the branch the session stands on, under its own name, and none that is somebody else's too.
    fn own_branch(&self, p: &Push) -> Option<Went> {
        let config = self.config()?;
        let (branch, commit) = self.stands()?;
        let no = |is: bool| (!is).then_some(());
        no(p.from.as_ref().is_some_and(|f| *f != branch) || p.to.as_ref().is_some_and(|t| *t != branch))?;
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
        no(SHARED.contains(&branch.as_str()) || branch.starts_with("release") || config.last("init.defaultbranch") == Some(&branch))?;
        no(self.first_of(remote)? == branch)?;
        // What runs on GitHub's machines with its keys is the person's to change. In a merge only what is new in it.
        self.git(&["log", "-c", "--full-history", "--format=", "--name-only", "HEAD", "--not", &format!("--remotes={remote}"), "--", ":/.github"]).filter(String::is_empty)?;
        Some(Went { what: "push", branch, commit })
    }

    /// The branch that the other side shows first.
    fn first_of(&self, remote: &str) -> Option<String> {
        let here = self.git(&["symbolic-ref", "-q", "--short", &format!("refs/remotes/{remote}/HEAD")]);
        if let Some(b) = here.as_deref().and_then(|h| h.strip_prefix(remote)?.strip_prefix('/')) {
            return Some(b.into());
        }
        let far = self.git_within(&["ls-remote", "--symref", remote, "HEAD"], FAR);
        self.silent.set(far.is_none());
        let far = far?;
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

    fn pull(&self, repo: Option<&str>, texts: &[String]) -> Option<Went> {
        let own = self.own?;
        let config = self.config()?;
        let [remote] = config.remotes()[..] else { return None };
        let at = self.git(&["remote", "get-url", "--all", remote])?;
        (at.lines().all(|a| self.is_own(a) && on_github(a).is_some()) && repo.is_none_or(|r| r.eq_ignore_ascii_case(own))).then_some(())?;
        let top = PathBuf::from(self.git(&["rev-parse", "--show-toplevel"])?);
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
        Some(Went { what: "pull", branch, commit })
    }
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
            Look::If(facts) => Place::new(at, at, Some(SIDE)).holds(&facts).is_some() || Place::new(at, at, Some("some/one")).holds(&facts).is_some(),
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
        let push = [Fact::Push(Push { remote: Some("origin".into()), named: true, from: Some("own".into()), to: None })];
        assert!(Place::new(&at, &at, Some(SIDE)).holds(&push).is_some());
        assert!(Place::new(&at, &at, None).holds(&push).is_none() && Place::new(&at, &at, Some("some/one")).holds(&push).is_none());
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
        let push = [Fact::Push(Push { remote: Some("origin".into()), named: true, from: Some("own".into()), to: None })];
        let place = Place::new(&at, &at, Some(SIDE));
        let went = place.holds(&push).unwrap();
        let head = place.git(&["rev-parse", "HEAD"]).unwrap();
        assert_eq!(went, [Went { what: "push", branch: "own".into(), commit: head }]);
        assert_eq!(place.holds(&[Fact::Inside(vec!["a".into()])]), Some(Vec::new()), "that needs no right");
        assert!(!place.silent.get());
        // It cannot be asked, and nothing here says what its first branch is.
        std::fs::rename(dir.join("far"), dir.join("gone")).unwrap();
        assert!(place.holds(&push).is_none() && place.silent.get());
        // Once that is known here, nobody has to be asked.
        git(&at, &["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/main"]);
        let place = Place::new(&at, &at, Some(SIDE));
        assert!(place.holds(&push).is_some() && !place.silent.get());
        std::fs::remove_dir_all(dir).unwrap();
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
        assert!(Place::new(&at, &at, None).holds(&[Fact::Pull { repo: None, texts: Vec::new() }]).is_none());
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
