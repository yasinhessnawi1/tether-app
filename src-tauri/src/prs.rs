//! The open pull requests of a project's repositories, through the person's own `gh`.
//!
//! Every account that `gh` is signed in with is asked. Its key goes from one `gh` to the next
//! inside a shell and is never seen here. A merge happens only on the person's own click, under
//! the account that may do it, and only while the branch is what the person was shown.

use std::collections::HashMap;
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{ssh, util};

const WAIT: Duration = Duration::from_secs(30);
/// Small ones, a few at once: GitHub works out for each pull request whether it can be merged.
const PAGE: usize = 25;
const AT_ONCE: usize = 4;
const PAGES: usize = 12;
const MOST_REPOS: usize = 60;
/// For the page, that says what to do then.
#[cfg(feature = "gui")]
const NO_GH: &str = "NO_GH";
const SIGNED_OUT: &str = "SIGNED_OUT";
/// GitHub was asked to merge, and what came of it could not be seen.
const NOT_KNOWN: &str = "NOT_KNOWN";

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pr {
    id: String,
    repo: String,
    number: u64,
    title: String,
    url: String,
    author: String,
    branch: String,
    base: String,
    head: String,
    draft: bool,
    created: String,
    updated: String,
    added: u64,
    removed: u64,
    comments: u64,
    /// GitHub's words: CLEAN, UNSTABLE, BLOCKED, BEHIND, DIRTY, UNKNOWN, HAS_HOOKS, DRAFT.
    state: String,
    /// SUCCESS, FAILURE, ERROR, PENDING, EXPECTED; empty without checks.
    checks: String,
    /// APPROVED, CHANGES_REQUESTED, REVIEW_REQUIRED; empty when nobody has to.
    review: String,
    /// Who is asked for a review.
    asked: Vec<String>,
    /// MERGE, SQUASH or REBASE: what the repository does by itself.
    method: String,
    /// The `gh` account that may merge it; empty when none may.
    account: String,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    prs: Vec<Pr>,
    /// The person's own names on GitHub.
    me: Vec<String>,
    /// Organisations of which every repository counts.
    orgs: Vec<String>,
    /// There are more than were fetched.
    more: bool,
    /// Accounts that could not be asked, and why.
    problems: Vec<String>,
}

/// What starts `gh`, so that a test can put something else in its place.
struct Gh {
    bin: String,
    env: Vec<(String, String)>,
    /// Between two looks at the same pull request.
    pause: Duration,
}

struct Wrong {
    said: String,
    /// GitHub itself said no. Otherwise it may have done, or still be doing, what was asked.
    refused: bool,
}

fn is_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 100 && !s.starts_with('-') && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)) && !s.bytes().all(|b| b == b'.')
}

fn is_repo(s: &str) -> bool {
    s.split_once('/').is_some_and(|(o, n)| is_name(o) && is_name(n))
}

impl Gh {
    #[cfg(feature = "gui")]
    fn here() -> Result<Gh, String> {
        let env = util::base_env();
        let bin = util::find_gh(&env).ok_or(NO_GH)?;
        Ok(Gh { bin, env, pause: Duration::from_secs(2) })
    }

    fn command(&self, program: &str) -> Command {
        let mut c = Command::new(program);
        c.env_clear().envs(self.env.iter().map(|(k, v)| (k, v)));
        c.env("GH_PROMPT_DISABLED", "1").env("GH_NO_UPDATE_NOTIFIER", "1").env("NO_COLOR", "1").current_dir(util::home());
        c
    }

    /// The accounts on github.com, the one in use first.
    fn accounts(&self) -> Result<Vec<String>, String> {
        let mut c = self.command(&self.bin);
        c.args(["auth", "status", "--hostname", "github.com"]);
        // It fails when only one of them is signed out, and older ones write to the other stream.
        let (_, out, err) = ssh::run_with_timeout(c, None, WAIT)?;
        let list = accounts_in(&format!("{}\n{}", String::from_utf8_lossy(&out), String::from_utf8_lossy(&err)));
        if list.is_empty() { Err(SIGNED_OUT.into()) } else { Ok(list) }
    }

    /// One question under `account`. `None`: the account in use.
    fn ask(&self, account: Option<&str>, query: &str, vars: Value) -> Result<Value, String> {
        self.put(account, query, vars).map_err(|w| w.said)
    }

    fn put(&self, account: Option<&str>, query: &str, vars: Value) -> Result<Value, Wrong> {
        let body = json!({ "query": query, "variables": vars }).to_string();
        let c = match account {
            Some(a) if cfg!(unix) => {
                let mut c = self.command("/bin/sh");
                // Without its key `gh` would silently act as the account in use.
                c.args(["-c", r#"t=$("$0" auth token --hostname github.com --user "$1") && [ -n "$t" ] || exit 9; GH_TOKEN=$t exec "$0" api graphql --input -"#, &self.bin, a]);
                c
            }
            _ => {
                let mut c = self.command(&self.bin);
                c.args(["api", "graphql", "--input", "-"]);
                c
            }
        };
        let (_, out, err) = ssh::run_with_timeout(c, Some(body.as_bytes()), WAIT).map_err(|said| Wrong { said, refused: false })?;
        let answer: Value = serde_json::from_slice(&out).unwrap_or(Value::Null);
        // A repository that one account cannot see comes with the answer about the others.
        if answer["data"].is_object() && answer["data"].as_object().is_some_and(|d| d.values().any(|v| !v.is_null())) {
            return Ok(answer);
        }
        let err = String::from_utf8_lossy(&err);
        // When GitHub itself ran out of time it answers with a message too, but without a type.
        let refused = answer["errors"][0]["type"].is_string() || err.contains("(HTTP 4");
        let said = answer["errors"][0]["message"].as_str().map(String::from);
        let said = said.unwrap_or_else(|| err.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_string());
        Err(Wrong { said: if said.is_empty() { "GitHub gave no answer.".into() } else { said }, refused })
    }
}

/// `✓ Logged in to github.com account NAME (keyring)`, and the older `… as NAME (…)`.
fn accounts_in(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        if line.contains("Active account: true") && out.len() > 1 {
            let last = out.pop().unwrap_or_default();
            out.insert(0, last);
        }
        let Some((_, rest)) = line.split_once("Logged in to github.com ") else { continue };
        let mut words = rest.split_whitespace();
        if let (Some("account" | "as"), Some(name)) = (words.next(), words.next()) {
            if is_name(name) && !out.iter().any(|n| n == name) {
                out.push(name.into());
            }
        }
    }
    out
}

const FIELDS: &str = "number id title url isDraft createdAt updatedAt additions deletions baseRefName headRefName headRefOid mergeStateStatus reviewDecision \
    author{login} comments{totalCount} reviewRequests(first:20){nodes{requestedReviewer{... on User{login}}}} \
    repository{nameWithOwner viewerPermission viewerDefaultMergeMethod} commits(last:1){nodes{commit{statusCheckRollup{state}}}}";

fn text(v: &Value) -> String {
    v.as_str().unwrap_or("").into()
}

fn read(n: &Value, account: &str) -> Option<Pr> {
    let may = matches!(n["repository"]["viewerPermission"].as_str(), Some("ADMIN" | "MAINTAIN" | "WRITE"));
    Some(Pr {
        id: n["id"].as_str()?.into(),
        repo: n["repository"]["nameWithOwner"].as_str()?.into(),
        number: n["number"].as_u64()?,
        title: text(&n["title"]),
        url: n["url"].as_str().filter(|u| u.starts_with("https://github.com/"))?.into(),
        // An account that was deleted.
        author: n["author"]["login"].as_str().unwrap_or("ghost").into(),
        branch: text(&n["headRefName"]),
        base: text(&n["baseRefName"]),
        head: text(&n["headRefOid"]),
        draft: n["isDraft"].as_bool().unwrap_or(false),
        created: text(&n["createdAt"]),
        updated: text(&n["updatedAt"]),
        added: n["additions"].as_u64().unwrap_or(0),
        removed: n["deletions"].as_u64().unwrap_or(0),
        comments: n["comments"]["totalCount"].as_u64().unwrap_or(0),
        state: text(&n["mergeStateStatus"]),
        checks: text(&n["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["state"]),
        review: text(&n["reviewDecision"]),
        asked: n["reviewRequests"]["nodes"].as_array().into_iter().flatten().filter_map(|r| r["requestedReviewer"]["login"].as_str()).map(String::from).collect(),
        method: text(&n["repository"]["viewerDefaultMergeMethod"]),
        account: if may { account.into() } else { String::new() },
    })
}

/// GitHub's mark for the place after the first `n` answers.
fn after(n: usize) -> Value {
    if n == 0 { Value::Null } else { json!(base64::engine::general_purpose::STANDARD.encode(format!("cursor:{n}"))) }
}

/// The account's own name, and which of the owners are organisations it is in. Asked once.
fn who(gh: &Gh, account: Option<&str>, owners: &[&str]) -> Result<(String, Vec<String>), String> {
    type Known = HashMap<String, (String, Vec<String>)>;
    static KNOWN: Mutex<Option<Known>> = Mutex::new(None);
    let key = format!("{} {account:?} {}", gh.bin, owners.join(" "));
    // Without a name the account in use may be another one the next time.
    if let Some(k) = account.and_then(|_| KNOWN.lock().ok()?.as_ref()?.get(&key).cloned()) {
        return Ok(k);
    }
    let parts: String = (0..owners.len()).map(|i| format!(" o{i}:repositoryOwner(login:$o{i}){{login ... on Organization{{viewerIsAMember}}}}")).collect();
    let heads: String = (0..owners.len()).map(|i| format!("$o{i}:String!")).collect::<Vec<_>>().join(",");
    let vars: serde_json::Map<String, Value> = owners.iter().enumerate().map(|(i, o)| (format!("o{i}"), json!(o))).collect();
    let got = gh.ask(account, &format!("query({heads}){{viewer{{login}}{parts}}}"), Value::Object(vars))?;
    let orgs = (0..owners.len()).map(|i| &got["data"][format!("o{i}")]).filter(|o| o["viewerIsAMember"] == json!(true)).map(|o| text(&o["login"])).collect();
    let is = (text(&got["data"]["viewer"]["login"]), orgs);
    if let Ok(mut k) = KNOWN.lock() {
        k.get_or_insert_with(HashMap::new).insert(key, is.clone());
    }
    Ok(is)
}

/// The pull requests one account sees.
fn under(gh: &Gh, account: Option<&str>, repos: &[String]) -> Result<(String, Vec<String>, Vec<Pr>, bool), String> {
    let mut owners: Vec<&str> = repos.iter().filter_map(|r| r.split_once('/')).map(|(o, _)| o).collect();
    owners.sort_by_key(|o| o.to_lowercase());
    owners.dedup_by_key(|o| o.to_lowercase());
    // Of an organisation the person is in, every repository counts. Of any other only those named.
    let (me, orgs) = who(gh, account, &owners)?;
    let mut places: Vec<String> = orgs.iter().map(|o| format!("org:{o}")).collect();
    places.extend(repos.iter().filter(|r| !orgs.iter().any(|o| r.split('/').next().is_some_and(|w| w.eq_ignore_ascii_case(o)))).map(|r| format!("repo:{r}")));
    let query = format!("query($q:String!,$after:String){{search(query:$q,type:ISSUE,first:{PAGE},after:$after){{pageInfo{{hasNextPage endCursor}} nodes{{... on PullRequest{{{FIELDS}}}}}}}}}");
    let (mut prs, mut more) = (Vec::new(), false);
    for some in places.chunks(20) {
        let q = format!("is:pr is:open archived:false sort:updated-desc {}", some.join(" "));
        let page = |n: usize| gh.ask(account, &query, json!({ "q": q, "after": after(n * PAGE) }));
        for first in (0..PAGES).step_by(AT_ONCE) {
            let got: Vec<_> = std::thread::scope(|s| {
                let all: Vec<_> = (first..first + AT_ONCE).map(|n| s.spawn(move || page(n))).collect();
                all.into_iter().map(|t| t.join().unwrap_or_else(|_| Err("It stopped half way.".into()))).collect::<Result<_, _>>()
            })?;
            let mut last = false;
            for (n, g) in got.iter().enumerate() {
                let s = &g["data"]["search"];
                prs.extend(s["nodes"].as_array().into_iter().flatten().filter_map(|n| read(n, &me)));
                last |= s["pageInfo"]["hasNextPage"] != json!(true);
                if !last && s["pageInfo"]["endCursor"] != after((first + n + 1) * PAGE) {
                    return Err("GitHub counts its pages in a new way. Update Tether.".into());
                }
            }
            more |= !last && first + AT_ONCE >= PAGES;
            if last {
                break;
            }
        }
    }
    Ok((me, orgs, prs, more))
}

fn list(gh: &Gh, repos: &[String]) -> Result<Found, String> {
    if repos.is_empty() || repos.len() > MOST_REPOS || !repos.iter().all(|r| is_repo(r)) {
        return Err("No repository on GitHub to look in.".into());
    }
    let accounts = gh.accounts()?;
    let asked: Vec<Option<&str>> = if cfg!(unix) { accounts.iter().map(|a| Some(a.as_str())).collect() } else { vec![None] };
    let answers: Vec<_> = std::thread::scope(|s| {
        let all: Vec<_> = asked.iter().map(|a| s.spawn(move || under(gh, *a, repos))).collect();
        all.into_iter().map(|t| t.join().unwrap_or_else(|_| Err("It stopped half way.".into()))).collect()
    });
    let mut found = Found::default();
    let mut at: HashMap<String, usize> = HashMap::new();
    for (account, answer) in accounts.iter().zip(answers) {
        let (me, orgs, prs, more) = match answer {
            Ok(a) => a,
            Err(e) => {
                found.problems.push(format!("{account}: {e}"));
                continue;
            }
        };
        found.me.push(me);
        found.more |= more;
        for o in orgs {
            if !found.orgs.contains(&o) {
                found.orgs.push(o);
            }
        }
        for p in prs {
            match at.get(&p.id) {
                // The account that may merge counts.
                Some(i) if found.prs[*i].account.is_empty() => found.prs[*i] = p,
                Some(_) => {}
                None => {
                    at.insert(p.id.clone(), found.prs.len());
                    found.prs.push(p);
                }
            }
        }
    }
    if found.me.is_empty() {
        return Err(found.problems.join("\n"));
    }
    found.prs.sort_by(|a, b| b.updated.cmp(&a.updated));
    Ok(found)
}

#[derive(Debug, Deserialize)]
pub struct Merge {
    account: String,
    id: String,
    /// The last commit the person was shown.
    head: String,
    /// The branch it goes into and GitHub's word for its state, as the person was shown them.
    base: String,
    state: String,
    method: String,
}

/// What speaks against the merge now. The list may be old: checks fail and branches change meanwhile.
fn objection(now: &Value, shown: &Merge) -> Option<String> {
    let base = text(&now["baseRefName"]);
    if now["merged"] == json!(true) {
        return Some("somebody had merged it already.".into());
    }
    if base != shown.base {
        return Some(format!("it goes into {base} now, not into {}.", shown.base));
    }
    match now["mergeStateStatus"].as_str().unwrap_or("") {
        "CLEAN" | "HAS_HOOKS" => None,
        "UNSTABLE" if shown.state == "UNSTABLE" => None,
        "UNSTABLE" => Some("not every check has passed any more.".into()),
        "UNKNOWN" => Some("GitHub is still looking whether it can be. Try again in a moment.".into()),
        _ => Some("GitHub does not allow it any more.".into()),
    }
}

fn merge(gh: &Gh, m: &Merge) -> Result<(), String> {
    let hex = m.head.len() >= 40 && m.head.bytes().all(|b| b.is_ascii_hexdigit());
    if !is_name(&m.account) || !hex || m.id.is_empty() || !["MERGE", "SQUASH", "REBASE"].contains(&m.method.as_str()) {
        return Err("This pull request cannot be merged from here.".into());
    }
    // Elsewhere only the account in use can be asked, and it may have changed since.
    if cfg!(not(unix)) && gh.accounts()?.first() != Some(&m.account) {
        return Err("Another GitHub account is in use now. Refresh the list.".into());
    }
    let see = || gh.ask(Some(&m.account), "query($id:ID!){node(id:$id){... on PullRequest{merged baseRefName mergeStateStatus}}}", json!({ "id": m.id })).map(|v| v["data"]["node"].clone());
    let mut now = see()?;
    // It begins to look when it is asked, and is done after some seconds.
    for _ in 0..4 {
        if now["merged"] == json!(true) || now["mergeStateStatus"] != json!("UNKNOWN") {
            break;
        }
        std::thread::sleep(gh.pause);
        now = see()?;
    }
    if let Some(why) = objection(&now, m) {
        return Err(why);
    }
    let query = "mutation($id:ID!,$head:GitObjectID!,$method:PullRequestMergeMethod!){mergePullRequest(input:{pullRequestId:$id,expectedHeadOid:$head,mergeMethod:$method}){pullRequest{merged}}}";
    let refused = match gh.put(Some(&m.account), query, json!({ "id": m.id, "head": m.head, "method": m.method })) {
        Ok(got) if got["data"]["mergePullRequest"]["pullRequest"]["merged"] == json!(true) => return Ok(()),
        Err(w) if w.refused => Some(w.said),
        _ => None,
    };
    // The answer may be all that was lost, and a large one is merged some seconds later. That it is
    // not merged yet says nothing then.
    let asked = Instant::now();
    loop {
        if see().is_ok_and(|n| n["merged"] == json!(true)) {
            return Ok(());
        }
        if let Some(why) = refused {
            return Err(why);
        }
        if asked.elapsed() >= gh.pause * 10 {
            return Err(NOT_KNOWN.into());
        }
        std::thread::sleep(gh.pause);
    }
}

/// What GitHub itself does for the main branch of a repository.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Main {
    pub branch: Option<String>,
    /// "yes": nothing lands there without a pull request or its checks, whoever pushes. "part": there are rules, and
    /// the person may get around them. "no". "unknown": it could not be read.
    pub is: &'static str,
}

const UNKNOWN: Main = Main { branch: None, is: "unknown" };
const MAIN: &str = "query($o:String!,$n:String!){repository(owner:$o,name:$n){defaultBranchRef{name branchProtectionRule{isAdminEnforced requiresApprovingReviews requiresStatusChecks bypassPullRequestAllowances(first:1){totalCount}} \
    rules(first:100){pageInfo{hasNextPage} nodes{type repositoryRuleset{bypassActors(first:1){totalCount}}}}}}}";

/// The rules of a branch, as GitHub names them. An account that may not see who gets around them does not see
/// that number either, and then it counts as somebody.
fn guarded(main: &Value) -> Main {
    let Some(branch) = main["name"].as_str() else { return UNKNOWN };
    let (old, new) = (&main["branchProtectionRule"], main["rules"]["nodes"].as_array());
    // Neither is there: this GitHub does not say it.
    if new.is_none() && !old.is_object() {
        return Main { branch: Some(branch.into()), ..UNKNOWN };
    }
    let new = new.map_or(&[][..], |n| n.as_slice());
    let on = |k: &str| old[k] == json!(true);
    let stops = |r: &Value| matches!(r["type"].as_str(), Some("PULL_REQUEST" | "REQUIRED_STATUS_CHECKS" | "UPDATE"));
    let nobody_passes = old["bypassPullRequestAllowances"]["totalCount"] == json!(0);
    let whole = (on("isAdminEnforced") && nobody_passes && (on("requiresApprovingReviews") || on("requiresStatusChecks"))) || new.iter().any(|r| stops(r) && r["repositoryRuleset"]["bypassActors"]["totalCount"] == json!(0));
    let more = main["rules"]["pageInfo"]["hasNextPage"] == json!(true);
    let is = if whole { "yes" } else if old.is_object() || !new.is_empty() || more { "part" } else { "no" };
    Main { branch: Some(branch.into()), is }
}

fn main_with(gh: &Gh, repo: &str) -> Main {
    let Some((owner, name)) = repo.split_once('/').filter(|_| is_repo(repo)) else { return UNKNOWN };
    let Ok(accounts) = gh.accounts() else { return UNKNOWN };
    // One that may see more says it better.
    let mut best = UNKNOWN;
    for a in accounts {
        let Ok(got) = gh.ask(Some(&a), MAIN, json!({ "o": owner, "n": name })) else { continue };
        let said = guarded(&got["data"]["repository"]["defaultBranchRef"]);
        if said.is == "yes" {
            return said;
        }
        if best.is == "unknown" {
            best = said;
        }
    }
    best
}

#[cfg(feature = "gui")]
pub fn main_of(repo: &str) -> Main {
    Gh::here().map_or(UNKNOWN, |gh| main_with(&gh, repo))
}

#[cfg(feature = "gui")]
#[tauri::command]
pub async fn prs_list(repos: Vec<String>) -> Result<Found, String> {
    tauri::async_runtime::spawn_blocking(move || list(&Gh::here()?, &repos)).await.map_err(|e| e.to_string())?
}

#[cfg(feature = "gui")]
#[tauri::command]
pub async fn prs_merge(pr: Merge) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || merge(&Gh::here()?, &pr)).await.map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accounts_are_read_from_what_gh_says() {
        let new = "github.com\n  ✓ Logged in to github.com account one (keyring)\n  - Active account: false\n\n  ✓ Logged in to github.com account two-2 (/x/hosts.yml)\n  - Active account: true\n";
        assert_eq!(accounts_in(new), ["two-2", "one"]);
        assert_eq!(accounts_in("  ✓ Logged in to github.com as old (oauth_token)"), ["old"]);
        assert!(accounts_in("X Failed to log in to github.com account gone (keyring)\nLogged in to github.com account $(x) (y)").is_empty());
    }

    #[test]
    fn only_real_names_are_asked_for() {
        assert!(is_repo("a-b/.docs") && is_repo("A/b_c.d"));
        for bad in ["a", "a/", "/b", "a/b/c", "a/b c", "a/..", "-a/b", "a/b\" org:x", ""] {
            assert!(!is_repo(bad), "{bad}");
        }
    }

    #[test]
    fn what_github_says_of_the_main_branch() {
        let rule = |kind: &str, around: Value| json!({ "type": kind, "repositoryRuleset": { "bypassActors": around } });
        let none = json!({ "totalCount": 0 });
        for (old, new, is) in [
            (Value::Null, json!([]), "no"),
            (Value::Null, Value::Null, "unknown"),
            (json!({ "isAdminEnforced": true, "requiresApprovingReviews": true, "bypassPullRequestAllowances": none }), json!([]), "yes"),
            (json!({ "isAdminEnforced": true, "requiresStatusChecks": true, "bypassPullRequestAllowances": none }), Value::Null, "yes"),
            // Somebody need not wait for a review there, or nobody can say so.
            (json!({ "isAdminEnforced": true, "requiresApprovingReviews": true, "bypassPullRequestAllowances": { "totalCount": 1 } }), json!([]), "part"),
            (json!({ "isAdminEnforced": true, "requiresApprovingReviews": true, "bypassPullRequestAllowances": null }), json!([]), "part"),
            (json!({ "isAdminEnforced": true, "requiresApprovingReviews": true }), json!([]), "part"),
            // The person is an admin there, and so are their sessions.
            (json!({ "isAdminEnforced": false, "requiresApprovingReviews": true }), json!([]), "part"),
            (json!({ "isAdminEnforced": true, "requiresApprovingReviews": false, "bypassPullRequestAllowances": none }), json!([]), "part"),
            (Value::Null, json!([rule("DELETION", none.clone()), rule("NON_FAST_FORWARD", none.clone())]), "part"),
            (Value::Null, json!([rule("DELETION", none.clone()), rule("PULL_REQUEST", none)]), "yes"),
            (Value::Null, json!([rule("PULL_REQUEST", json!({ "totalCount": 1 }))]), "part"),
            (Value::Null, json!([rule("PULL_REQUEST", Value::Null)]), "part"),
        ] {
            let said = guarded(&json!({ "name": "trunk", "branchProtectionRule": old, "rules": { "nodes": new } }));
            assert_eq!((said.branch.as_deref(), said.is), (Some("trunk"), is), "{old} {new}");
        }
        // An empty repository has none, and one that nobody may see says nothing.
        assert_eq!(guarded(&Value::Null), UNKNOWN);
    }

    #[cfg(unix)]
    mod asked {
        use super::*;
        use std::os::unix::fs::PermissionsExt;

        /// A `gh` that knows two accounts. `boss` may merge; `guest` sees one more and may not.
        const FAKE: &str = r#"#!/bin/sh
d=$(dirname "$0")
case "$1 $2" in
"auth status") printf '  ✓ Logged in to github.com account guest (keyring)\n  - Active account: true\n  ✓ Logged in to github.com account boss (keyring)\n  - Active account: false\n'; exit 1;;
"auth token") shift 4; [ "$2" = none ] || [ -e "$d/out-$2" ] || echo "key-of-$2"; exit 0;;
"api graphql")
  who=${GH_TOKEN#key-of-}; in=$(cat); printf '%s %s\n' "$who" "$in" >> "$d/log"
  pr() { printf '{"id":"%s","number":%s,"title":"T","url":"https://github.com/Org/%s/pull/%s","isDraft":false,"updatedAt":"%s","headRefOid":"x","mergeStateStatus":"CLEAN","author":null,"repository":{"nameWithOwner":"Org/%s","viewerPermission":"%s","viewerDefaultMergeMethod":"SQUASH"}}' "$1" "$2" "$3" "$2" "$4" "$3" "$5"; }
  case "$in" in
  *'node(id'*) [ -e "$d/down" ] && exit 1
     m=false; [ -e "$d/merged" ] && m=true
     printf '{"data":{"node":{"merged":%s,"baseRefName":"%s","mergeStateStatus":"%s"}}}' $m "$(cat "$d/base")" "$(cat "$d/state")"
     [ -e "$d/later" ] && mv "$d/later" "$d/merged"; exit 0;;
  *mergePullRequest*) [ -e "$d/cut" ] && { mv "$d/cut" "$d/$(cat "$d/cut")"; cat "$d/lost" 2>/dev/null || echo "error connecting to api.github.com" >&2; exit 1; }
     [ "$who" = boss ] && [ ! -e "$d/moved" ] && echo '{"data":{"mergePullRequest":{"pullRequest":{"merged":true}}}}' || { echo '{"data":{"mergePullRequest":null},"errors":[{"type":"UNPROCESSABLE","message":"Head branch was modified. Review and try the merge again."}]}'; exit 1; };;
  *defaultBranchRef*) [ "$who" = boss ] && n=0 || n=null
     printf '{"data":{"repository":{"defaultBranchRef":{"name":"main","branchProtectionRule":null,"rules":{"nodes":[{"type":"PULL_REQUEST","repositoryRuleset":{"bypassActors":{"totalCount":%s}}}]}}}}}' $n;;
  *viewerIsAMember*) printf '{"data":{"viewer":{"login":"%s"},"o0":{"login":"Org","viewerIsAMember":true},"o1":{"login":"solo"}}}' "$who";;
  *Y3Vyc29yO*) echo '{"data":{"search":{"pageInfo":{"hasNextPage":false},"nodes":[]}}}';;
  *) p=READ; [ "$who" = boss ] && p=WRITE
     printf '{"data":{"search":{"pageInfo":{"hasNextPage":false},"nodes":['; pr A 1 shop 2026-01-01 $p
     [ "$who" = guest ] && { printf ,; pr B 2 blog 2026-02-01 $p; }
     printf ',{}]}}}';;
  esac;;
esac
"#;

        fn fake(name: &str) -> (std::path::PathBuf, Gh) {
            let dir = std::env::temp_dir().join(format!("tether-prs-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let bin = dir.join("gh");
            std::fs::write(&bin, FAKE).unwrap();
            std::fs::set_permissions(&bin, PermissionsExt::from_mode(0o755)).unwrap();
            // A program that another test starts at this moment holds the file open for writing until it runs.
            while std::process::Command::new(&bin).output().is_err_and(|e| e.kind() == std::io::ErrorKind::ExecutableFileBusy) {
                std::thread::yield_now();
            }
            (dir, Gh { bin: bin.display().to_string(), env: vec![("PATH".into(), "/usr/bin:/bin".into())], pause: Duration::from_millis(100) })
        }

        #[test]
        fn both_accounts_are_asked_and_the_one_that_may_merge_is_named() {
            let (dir, gh) = fake("list");
            let repos = ["Org/shop".to_string(), "solo/x".to_string()];
            let f = list(&gh, &repos).unwrap();
            assert_eq!(f.prs.iter().map(|p| (p.id.as_str(), p.account.as_str(), p.author.as_str())).collect::<Vec<_>>(), [("B", "", "ghost"), ("A", "boss", "ghost")]);
            assert_eq!((f.me, f.orgs, f.more, f.problems.len()), (vec!["guest".into(), "boss".into()], vec!["Org".to_string()], false, 0));
            let log = std::fs::read_to_string(dir.join("log")).unwrap();
            assert!(log.contains("org:Org repo:solo/x") && !log.contains("repo:Org/shop"), "{log}");
            // One whose key is gone is named, and never asked as somebody else.
            std::fs::write(dir.join("out-boss"), "").unwrap();
            let f = list(&gh, &repos).unwrap();
            assert_eq!((f.me, f.problems.len()), (vec!["guest".to_string()], 1));
            assert!(list(&gh, &["x\" org:y/z".into()]).is_err());
            std::fs::remove_dir_all(dir).unwrap();
        }

        #[test]
        fn the_main_branch_is_only_asked_about() {
            let (dir, gh) = fake("main");
            assert_eq!(main_with(&gh, "Org/shop"), Main { branch: Some("main".into()), is: "yes" });
            let log = std::fs::read_to_string(dir.join("log")).unwrap();
            assert!(log.lines().count() == 2 && !log.contains("mutation"), "{log}");
            std::fs::write(dir.join("out-boss"), "").unwrap();
            assert_eq!(main_with(&gh, "Org/shop").is, "part", "this one may not see who gets around it");
            for bad in ["../far", "a", "a/b\" x"] {
                assert_eq!(main_with(&gh, bad), UNKNOWN);
            }
            std::fs::remove_dir_all(dir).unwrap();
        }

        #[test]
        fn a_merge_names_what_the_person_saw() {
            let (dir, gh) = fake("merge");
            let head = "a".repeat(40);
            let put = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
            put("base", "main");
            put("state", "CLEAN");
            let shown = |state: &str, account: &str, head: &str, method: &str| Merge { account: account.into(), id: "A".into(), head: head.into(), base: "main".into(), state: state.into(), method: method.into() };
            let m = |account: &str, head: &str, method: &str| merge(&gh, &shown("CLEAN", account, head, method));
            m("boss", &head, "SQUASH").unwrap();
            let log = std::fs::read_to_string(dir.join("log")).unwrap();
            assert!(log.lines().all(|l| l.starts_with("boss ")) && log.contains(&head) && log.contains("expectedHeadOid:$head"), "{log}");
            // What changed since the person was shown it: then GitHub is not asked to merge.
            std::fs::remove_file(dir.join("log")).unwrap();
            for (base, state, why) in [("main", "UNSTABLE", "not every check"), ("main", "BLOCKED", "does not allow"), ("live", "CLEAN", "goes into live now, not into main")] {
                put("base", base);
                put("state", state);
                assert!(m("boss", &head, "MERGE").unwrap_err().contains(why), "{state}");
            }
            assert!(!std::fs::read_to_string(dir.join("log")).unwrap().contains("mergePullRequest"));
            put("base", "main");
            put("state", "UNSTABLE");
            merge(&gh, &shown("UNSTABLE", "boss", &head, "MERGE")).unwrap();
            put("state", "CLEAN");
            // The line breaks after the question arrived: merged, at once or a little later, or nobody can say.
            for when in ["merged", "later"] {
                put("cut", when);
                m("boss", &head, "MERGE").unwrap();
                std::fs::remove_file(dir.join("merged")).unwrap();
            }
            put("cut", "down");
            assert_eq!(m("boss", &head, "MERGE").unwrap_err(), NOT_KNOWN);
            std::fs::remove_file(dir.join("down")).unwrap();
            put("cut", "nothing");
            assert_eq!(m("boss", &head, "MERGE").unwrap_err(), NOT_KNOWN);
            // GitHub ran out of time itself.
            put("lost", r#"{"data":null,"errors":[{"message":"Something went wrong while executing your query."}]}"#);
            put("cut", "later");
            m("boss", &head, "MERGE").unwrap();
            std::fs::remove_file(dir.join("merged")).unwrap();
            put("moved", "");
            assert!(m("boss", &head, "MERGE").unwrap_err().contains("was modified"));
            for (a, h, how) in [("boss", "main", "MERGE"), ("boss", head.as_str(), "FORCE"), ("", head.as_str(), "MERGE")] {
                assert!(m(a, h, how).unwrap_err().contains("cannot be merged from here"));
            }
            std::fs::remove_dir_all(dir).unwrap();
        }
    }
}
