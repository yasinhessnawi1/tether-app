//! A session that met a usage limit goes on by itself: under another account of a combination the
//! person has made, or, when none of them is free, once the limit is over.
//!
//! The Tether that runs the session decides, so it happens for every tab that shows it, on whatever
//! machine, and also while nobody looks. The program is exchanged inside its terminal: tabs stay.
//!
//! Only what rests is touched, with nothing typed at its prompt, and only when it is certain whose
//! limit it is. Without a combination no session changes its account.

use std::collections::{HashMap, HashSet};

use serde_json::{json, Value};

use crate::pty::PtyManager;
use crate::types::{Profile, PtySpec, SessionInfo, SessionLimit};
use crate::{again, machines, peer, profiles, remote, sessions, ssh, switch};

// ---------------------------------------------------------------- the combinations

fn own_only(machine: &str) -> Result<(), String> {
    if ssh::is_local(machine) { Ok(()) } else { Err("Sessions switch by themselves only on this computer and on paired machines.".into()) }
}

/// Every machine keeps its own, because it is the one that acts on them.
pub fn switch_sets_impl(machine: &str) -> Result<Vec<Vec<String>>, String> {
    if let Some(r) = peer::ask(machine, "switch_sets", json!({})) {
        return r;
    }
    own_only(machine)?;
    Ok(machines::load_config()?.switching)
}

/// One with fewer than two accounts is kept: the person is still choosing.
pub fn set_switch_sets_impl(machine: &str, sets: Vec<Vec<String>>) -> Result<(), String> {
    if let Some(r) = peer::ask(machine, "set_switch_sets", json!({ "sets": sets })) {
        return r;
    }
    own_only(machine)?;
    let sets: Vec<Vec<String>> = sets.into_iter().map(once_each).collect();
    machines::update_config(|cfg| {
        let changed = cfg.switching != sets;
        cfg.switching = sets;
        Ok((changed, ()))
    })
}

#[cfg_attr(feature = "gui", tauri::command)]
pub async fn switch_sets(machine: String) -> Result<Vec<Vec<String>>, String> {
    tokio::task::spawn_blocking(move || switch_sets_impl(&machine)).await.map_err(|e| e.to_string())?
}

#[cfg_attr(feature = "gui", tauri::command)]
pub async fn set_switch_sets(machine: String, sets: Vec<Vec<String>>) -> Result<(), String> {
    tokio::task::spawn_blocking(move || set_switch_sets_impl(&machine, sets)).await.map_err(|e| e.to_string())?
}

fn once_each(all: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    all.into_iter().filter(|d| seen.insert(d.clone())).collect()
}

/// The accounts a session under this one may go to, in the order they stand in.
fn mates(sets: &[Vec<String>], from: &str) -> Vec<String> {
    let all = sets.iter().filter(|s| s.iter().any(|d| d == from)).flatten().filter(|d| *d != from).cloned();
    once_each(all.collect())
}

// ---------------------------------------------------------------- what to do

/// For a limit that does not say when it ends.
const UNKNOWN: u64 = 5 * 3_600_000;
/// After a reset the session is told where it stands; only one that cannot hear it is started again.
const STUCK: u64 = 3 * 60_000;
/// After a look that came to nothing the session is let be: this long at first, then ever longer.
/// To look means to read all sessions, and to ask Claude who is signed in.
const PAUSE: u64 = 60_000;
const PAUSE_MOST: u64 = 15 * 60_000;
/// So long after the limit a session may finish what runs in the background. After that it goes on without:
/// a server that runs for ever would keep it at its limit.
const BESIDE: u64 = 5 * 60_000;
/// Claude's own file follows its terminal a moment later, and only then says whether something runs in the background.
/// Not longer: at the menu of a limit it never says it.
const FOLLOWS: u64 = 10_000;
/// So long it holds what Claude said last about who is signed in, for a move that is about to happen.
const ASKED: u64 = 60_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Go {
    /// Under another account.
    Switch,
    /// Under its own: the limit is over.
    Again,
}

/// A terminal here whose session a limit has stopped.
pub struct At<'a> {
    pub tab: &'a str,
    pub session: &'a str,
    pub note: &'a str,
    /// When it met the limit, and when that ends if it is known. In milliseconds.
    pub stop: (u64, Option<u64>),
}

/// What came of one.
pub struct Carried {
    pub tab: String,
    /// The description of its tab now, or as it was to be.
    pub note: String,
    /// Why it could not go on.
    pub failed: Option<String>,
}

/// What was seen, so that nothing happens twice for one limit. In memory only: after a restart of
/// Tether a session may try an account once that is still at its limit.
#[derive(Default)]
pub struct Carry {
    /// session: when it met the limit that was seen while it held
    seen: HashMap<String, u64>,
    /// session, when it met the limit, and what was done about it
    done: HashSet<(String, u64, Go)>,
    /// config folder and kind of limit: until when
    full: HashMap<(String, String), u64>,
    /// session and what it wanted: for which limit nothing came of it, until when it is let be, and how often that was
    later: HashMap<(String, Go), (u64, u64, u32)>,
    /// The combinations at the last look.
    sets: Vec<Vec<String>>,
    /// When it was asked anew who is signed in.
    asked: Option<u64>,
}

/// It is this limit, and one of the account the session runs under. A session that has just moved
/// still ends with the limit of the account before.
fn sure(s: &SessionInfo, hit: u64) -> bool {
    s.limit.as_ref().is_some_and(|l| l.hit_at == hit && l.config_dir.as_ref() == Some(&s.config_dir))
}

/// What runs beside a session that met its limit then has had its time.
fn spent(hit: u64, now: u64) -> bool {
    now >= hit + BESIDE
}

/// Whether it may be left as far as `beside` goes: not in the moment in which that is not known yet.
fn told(beside: Option<bool>, hit: u64, now: u64) -> bool {
    beside.is_some() || now >= hit + FOLLOWS
}

impl Carry {
    fn wants(&mut self, session: &str, (hit, ends): (u64, Option<u64>), now: u64) -> Option<Go> {
        let done = |go| self.done.contains(&(session.to_string(), hit, go));
        if now < ends.unwrap_or(hit + UNKNOWN) {
            self.seen.insert(session.into(), hit);
            return (!done(Go::Switch)).then_some(Go::Switch);
        }
        // One that was over before Tether looked may have been left on purpose.
        (self.seen.get(session) == Some(&hit) && now >= ends? + STUCK && !done(Go::Again)).then_some(Go::Again)
    }

    /// The accounts that are at a limit now, as far as the sessions of this machine tell.
    fn note(&mut self, all: &[SessionLimit], now: u64) {
        self.full.retain(|_, until| now < *until);
        for l in all.iter().filter(|l| l.account_wide) {
            self.fill(l.config_dir.as_deref(), &l.label, l.resets_at.unwrap_or(l.hit_at + UNKNOWN), now);
        }
    }

    fn fill(&mut self, dir: Option<&str>, label: &str, until: u64, now: u64) {
        if let Some(dir) = dir.filter(|_| now < until) {
            let had = self.full.entry((dir.into(), label.into())).or_default();
            *had = until.max(*had);
        }
    }

    /// Those that are not known to be at a limit.
    fn free(&self, sets: &[Vec<String>], from: &str, now: u64) -> Vec<String> {
        mates(sets, from).into_iter().filter(|d| !self.full.iter().any(|((dir, _), until)| dir == d && now < *until)).collect()
    }

    fn rests(&self, a: &At, go: Go, now: u64) -> bool {
        self.later.get(&(a.session.into(), go)).is_some_and(|(hit, until, _)| *hit == a.stop.0 && now < *until)
    }

    /// Nothing came of it. `mates`: the accounts it waits for; it is looked at again when one of them has room.
    fn let_be(&mut self, a: &At, go: Go, mates: &[String], now: u64) {
        let key = (a.session.to_string(), go);
        let n = self.later.get(&key).filter(|l| l.0 == a.stop.0).map_or(0, |l| l.2);
        let room = self.full.iter().filter(|((dir, _), until)| now < **until && mates.contains(dir)).map(|(_, until)| *until).min();
        let until = (now + (PAUSE << n.min(4)).min(PAUSE_MOST)).min(room.unwrap_or(u64::MAX));
        self.later.insert(key, (a.stop.0, until, n + 1));
    }

    /// Looks at the sessions that stand at a limit, and lets one go on that can: each loads its whole
    /// conversation and begins to work, and all at once is too much for a small computer. Waits for
    /// the program that ends, so not on a thread that has something else to do.
    pub fn round(&mut self, ptys: &PtyManager, all: &[At], now: u64) -> Option<Carried> {
        self.seen.retain(|id, _| all.iter().any(|a| a.session == id));
        self.later.retain(|(id, _), _| all.iter().any(|a| a.session == id));
        let wanted: Vec<(&At, Go)> = all.iter().filter_map(|a| Some((a, self.wants(a.session, a.stop, now)?))).collect();
        let sets = machines::load_config_or_default().switching;
        if sets != self.sets {
            self.later.clear();
            self.sets.clone_from(&sets);
        }
        let can = |(a, go): &(&At, Go)| (*go == Go::Again || !sets.is_empty()) && !self.rests(a, *go, now) && ptys.leavable(a.tab, spent(a.stop.0, now)) && told(ptys.beside(a.tab), a.stop.0, now) && !sessions::permission_open(a.session);
        let wanted: Vec<_> = wanted.into_iter().filter(can).collect();
        // Most of the time there is nothing to do, and then nothing is read.
        if wanted.is_empty() {
            return None;
        }
        let (rows, limits) = match sessions::here_with_limits() {
            Ok(all) => all,
            Err(e) => {
                eprintln!("sessions at a limit could not be looked at: {e}");
                return None;
            }
        };
        self.note(&limits, now);
        for (a, go) in wanted {
            let Some((s, to)) = self.target(ptys, a, go, &sets, &rows, now) else {
                let from = rows.iter().find(|s| s.session_id == a.session && s.live.is_some()).map(|s| mates(&sets, &s.config_dir));
                self.let_be(a, go, &from.unwrap_or_default(), now);
                continue;
            };
            // Looking took a while: the person may have taken the combination back since.
            if go == Go::Switch && machines::load_config_or_default().switching != sets {
                return None;
            }
            let (note, failed) = match start(ptys, a, go, s, &to) {
                // The person was quicker. It is looked at again.
                Ok((_, false)) => continue,
                Ok((note, true)) => (note, None),
                Err((note, why)) => (note, Some(why)),
            };
            // Not again and again when it failed, either.
            self.done.insert((a.session.into(), a.stop.0, go));
            return Some(Carried { tab: a.tab.into(), note, failed });
        }
        None
    }

    /// The session of this terminal and the account it goes on with; None when it stays as it is.
    fn target<'a>(&mut self, ptys: &PtyManager, a: &At, go: Go, sets: &[Vec<String>], rows: &'a [SessionInfo], now: u64) -> Option<(&'a SessionInfo, Account)> {
        let own = HashSet::from([ptys.pid(a.tab)?]);
        let mine = |pid: u32| remote::descends_from(pid, &own);
        let s = rows.iter().find(|s| s.session_id == a.session && s.live.as_ref().is_some_and(|l| mine(l.pid)))?;
        // Somewhere else too: it is not Tether's to say which of them goes on.
        let elsewhere = || sessions::local_live_pids(a.session).into_iter().any(|p| !mine(p));
        if !sure(s, a.stop.0) || s.transcript_path.is_empty() || s.cwd_missing || elsewhere() {
            return None;
        }
        if go == Go::Again {
            return Some((s, Account { dir: s.config_dir.clone(), env: s.env_config_dir.clone(), name: s.profile_name.clone() }));
        }
        // Also a limit of one model only: this session had it with this account.
        let l = s.limit.as_ref()?;
        self.fill(Some(&s.config_dir), &l.label, l.resets_at.unwrap_or(l.hit_at + UNKNOWN), now);
        let free = self.free(sets, &s.config_dir, now);
        if free.is_empty() {
            return None;
        }
        // Whether somebody is signed in is asked of Claude itself, which takes a while: anew only for a
        // move that is about to happen, and once for several.
        let mut to = first_in(&free, &profiles::list_profiles_with("local", false).ok()?)?;
        if self.asked.is_none_or(|at| now >= at + ASKED) {
            self.asked = Some(now);
            to = first_in(&free, &profiles::list_profiles_with("local", true).ok()?)?;
        }
        Some((s, to))
    }
}

struct Account {
    dir: String,
    env: Option<String>,
    name: String,
}

/// The first of these that is signed in.
fn first_in(free: &[String], all: &[Profile]) -> Option<Account> {
    let p = free.iter().find_map(|d| all.iter().find(|p| p.config_dir == *d && p.logged_in))?;
    Some(Account { dir: p.config_dir.clone(), env: p.env_config_dir.clone(), name: p.name.clone() })
}

/// What the session is started with, and the description of its tab then.
fn under(a: &At, go: Go, s: &SessionInfo, to: &Account, path: &str) -> Option<(PtySpec, String)> {
    let (mut spec, mut note) = again::resumed(a.note, a.session)?;
    if let Some(n) = note.as_object_mut() {
        n.remove(crate::talk::RESTARTED);
    }
    spec.cwd = s.cwd.clone();
    spec.env_config_dir = to.env.clone();
    note["spec"]["cwd"] = json!(s.cwd);
    note["spec"]["envConfigDir"] = json!(to.env);
    // For a page that shows it and does not know the accounts of this machine.
    note["account"] = json!(to.name);
    let opener = note["spec"]["machine"].clone();
    if opener == "local" {
        note["subtitle"] = json!(to.name);
    }
    if note["extra"].is_object() {
        let now = SessionInfo {
            config_dir: to.dir.clone(),
            env_config_dir: to.env.clone(),
            profile_name: to.name.clone(),
            transcript_path: path.into(),
            live: None,
            limit: None,
            ..s.clone()
        };
        note["extra"]["session"] = serde_json::to_value(now).ok()?;
        note["extra"]["session"]["machine"] = opener;
    }
    let how = match go {
        Go::Switch => "It goes on under another account of the person, who has allowed this switch.",
        Go::Again => "The limit is over.",
    };
    again::told(&mut spec, &again::moved_on(how));
    Some((spec, Value::to_string(&note)))
}

/// The description of the tab, and whether the session went on. An error comes with it too.
fn start(ptys: &PtyManager, a: &At, go: Go, s: &SessionInfo, to: &Account) -> Result<(String, bool), (String, String)> {
    let same = |why: String| (a.note.to_string(), why);
    // First: when this fails, the session has lost nothing.
    let path = match go {
        Go::Switch => switch::switch_account_impl("local", &s.transcript_path, &to.dir).map_err(same)?,
        Go::Again => s.transcript_path.clone(),
    };
    let (spec, note) = under(a, go, s, to, &path).ok_or_else(|| same("the description of its tab cannot be read".into()))?;
    match ptys.change(a.tab, spec, note.clone(), || sessions::local_live_pids(a.session).is_empty()) {
        Ok(went) => Ok((note, went)),
        Err(e) => Err((note, e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sets(all: &[&[&str]]) -> Vec<Vec<String>> {
        all.iter().map(|s| s.iter().map(|d| d.to_string()).collect()).collect()
    }

    fn session(dir: &str, limit: Option<SessionLimit>) -> SessionInfo {
        let v = json!({
            "machine": "local", "profileName": "Main", "configDir": dir, "envConfigDir": dir, "sessionId": "s", "cwd": "/w",
            "title": "Gate", "updatedAt": 1, "sizeBytes": 1, "transcriptPath": "/a/projects/w/s.jsonl"
        });
        SessionInfo { limit, ..serde_json::from_value(v).unwrap() }
    }

    fn limit(of: Option<&str>, hit_at: u64, resets_at: Option<u64>, account_wide: bool) -> Option<SessionLimit> {
        Some(SessionLimit { label: "5-hour limit".into(), account_wide, resets_at, hit_at, config_dir: of.map(str::to_string) })
    }

    fn profile(dir: &str, logged_in: bool) -> Profile {
        serde_json::from_value(json!({ "machine": "local", "name": dir, "configDir": dir, "envConfigDir": dir, "loggedIn": logged_in })).unwrap()
    }

    #[test]
    fn what_runs_in_the_background_holds_it_only_for_a_while() {
        assert!(!told(None, 1_000, 1_000 + FOLLOWS - 1) && told(None, 1_000, 1_000 + FOLLOWS));
        assert!(told(Some(false), 1_000, 1_000) && told(Some(true), 1_000, 1_000), "`leavable` weighs what is known");
        assert!(!spent(1_000, 1_000) && !spent(1_000, 1_000 + BESIDE - 1) && spent(1_000, 1_000 + BESIDE));
    }

    #[test]
    fn it_goes_only_where_a_combination_allows_it() {
        let c = sets(&[&["/a", "/b"], &["/c", "/a", "/d", "/b"], &["/e", "/f"], &["/g"]]);
        assert_eq!(mates(&c, "/a"), ["/b", "/c", "/d"]);
        assert_eq!(mates(&c, "/f"), ["/e"]);
        assert!(mates(&c, "/g").is_empty() && mates(&c, "/x").is_empty() && mates(&[], "/a").is_empty());
    }

    #[test]
    fn it_takes_the_first_that_is_signed_in_and_free() {
        let c = sets(&[&["/a", "/b", "/c", "/d"]]);
        let all = [profile("/a", true), profile("/b", true), profile("/c", false), profile("/d", true)];
        let mut t = Carry::default();
        let next = |t: &Carry, from: &str, now: u64| first_in(&t.free(&c, from, now), &all).map(|a| a.dir);
        assert_eq!(next(&t, "/a", 10).as_deref(), Some("/b"));
        t.note(limit(Some("/b"), 5, Some(100), true).as_slice(), 10);
        assert_eq!(next(&t, "/a", 10).as_deref(), Some("/d"));
        assert_eq!(next(&t, "/a", 100).as_deref(), Some("/b"), "its limit is over");
        t.fill(Some("/d"), "weekly limit", 1000, 10);
        assert_eq!(next(&t, "/a", 10), None);
        // Back to where it came from only when that one has room again.
        t.fill(Some("/a"), "5-hour limit", 500, 10);
        assert_eq!((next(&t, "/b", 200), next(&t, "/b", 500).as_deref()), (None, Some("/a")));
    }

    #[test]
    fn what_is_not_certain_fills_no_account() {
        let mut t = Carry::default();
        let c = sets(&[&["/a", "/b"]]);
        // Nobody knows whose it is; it is one model's own; it is over.
        for l in [limit(None, 5, Some(100), true), limit(Some("/b"), 5, Some(100), false), limit(Some("/b"), 5, Some(9), true)] {
            t.note(l.as_slice(), 10);
        }
        assert_eq!(t.free(&c, "/a", 10), ["/b"]);
        t.note(limit(Some("/b"), 5, None, true).as_slice(), 10);
        assert!(t.free(&c, "/a", 10).is_empty() && t.free(&c, "/a", 5 + UNKNOWN) == ["/b"]);
    }

    #[test]
    fn it_acts_once_for_each_limit_and_only_on_one_it_is_sure_of() {
        let mut t = Carry::default();
        let stop = (10, Some(1000));
        assert_eq!(t.wants("s", stop, 20), Some(Go::Switch));
        assert_eq!(t.wants("s", stop, 30), Some(Go::Switch), "it was not possible yet");
        t.done.insert(("s".into(), 10, Go::Switch));
        assert_eq!(t.wants("s", stop, 40), None);
        assert_eq!(t.wants("s", (60, None), 70), Some(Go::Switch), "another limit");
        assert_eq!(t.wants("s", (60, None), 60 + UNKNOWN + STUCK), None, "nobody knows whether it is over");

        assert!(sure(&session("/a", limit(Some("/a"), 10, None, true)), 10));
        assert!(!sure(&session("/a", limit(Some("/a"), 10, None, true)), 11), "it has gone on since");
        // Under the new account the old limit still stands at the end of the conversation.
        assert!(!sure(&session("/b", limit(Some("/a"), 10, None, true)), 10));
        assert!(!sure(&session("/a", limit(None, 10, None, true)), 10) && !sure(&session("/a", None), 10));
    }

    #[test]
    fn one_that_cannot_go_on_is_let_be_until_something_can_have_changed() {
        let mut t = Carry::default();
        let a = At { tab: "pty-1", session: "s", note: "", stop: (10, None) };
        let c = sets(&[&["/a", "/b"]]);
        let mut at = 1000;
        for minutes in [1, 2, 4, 8, 15, 15] {
            assert!(!t.rests(&a, Go::Switch, at));
            t.let_be(&a, Go::Switch, &mates(&c, "/a"), at);
            assert!(t.rests(&a, Go::Switch, at + minutes * 60_000 - 1));
            at += minutes * 60_000;
        }
        // Another limit, or another wish: that is new.
        t.let_be(&a, Go::Switch, &[], at);
        assert!(!t.rests(&a, Go::Again, at) && !t.rests(&At { stop: (11, None), ..a }, Go::Switch, at));
        // An account it waits for has room before that; its own does not count.
        t.fill(Some("/b"), "5-hour limit", at + 5000, at);
        t.fill(Some("/a"), "5-hour limit", at + 2000, at);
        t.let_be(&a, Go::Switch, &mates(&c, "/a"), at);
        assert!(t.rests(&a, Go::Switch, at + 4999) && !t.rests(&a, Go::Switch, at + 5000));
    }

    #[test]
    fn it_starts_again_after_the_reset_only_what_it_saw_stopping() {
        let mut t = Carry::default();
        let stop = (10, Some(1000));
        assert_eq!(t.wants("s", stop, 1000 + STUCK), None);
        t.wants("s", stop, 20);
        assert_eq!(t.wants("s", stop, 999 + STUCK), None);
        assert_eq!(t.wants("s", stop, 1000 + STUCK), Some(Go::Again));
        t.done.insert(("s".into(), 10, Go::Again));
        assert_eq!(t.wants("s", stop, 2000 + STUCK), None);
    }

    #[test]
    fn a_tab_keeps_everything_but_its_account() {
        let note = |machine: &str| {
            json!({
                "v": 1, "pane": "claude", "key": "k", "title": "T", "subtitle": "Main", "calls": true,
                "spec": { "machine": machine, "kind": "claude", "cwd": "/old", "envConfigDir": "/a", "args": ["--model", "opus", "--", "Build it"] },
                "extra": { "machine": machine, "cwd": "/old", "session": null, "keepWorkspace": false }
            })
            .to_string()
        };
        let s = session("/a", limit(Some("/a"), 10, None, true));
        let to = Account { dir: "/b".into(), env: Some("/b/".into()), name: "Work".into() };
        for (machine, sub) in [("local", "Work"), ("peer:abc", "Main")] {
            let text = note(machine);
            let a = At { tab: "pty-1", session: "s", note: &text, stop: (10, None) };
            let (spec, after) = under(&a, Go::Switch, &s, &to, "/b/projects/w/s.jsonl").unwrap();
            let args = spec.args.unwrap();
            assert_eq!(args[..5], ["--resume", "s", "--model", "opus", "--"]);
            assert_eq!(spec.by, Some(crate::guard::By::Nobody), "Tether says it, and not the person");
            // Another account changes nothing of who started it.
            let (d, g) = (std::env::temp_dir().join(format!("tether-carry-began-{}", std::process::id())), crate::guard::Guard::default());
            std::fs::create_dir_all(&d).unwrap();
            g.at_home_in(&d);
            let again = crate::types::PtySpec { args: Some(args.clone()), machine: "local".into(), ..serde_json::from_value(json!({ "machine": "local", "kind": "claude", "cwd": "/w", "cols": 80, "rows": 24 })).unwrap() };
            assert!(!g.first(&again).kept);
            std::fs::write(d.join("began.json"), r#"{"sessions":["s"]}"#).unwrap();
            assert!(g.first(&again).kept);
            std::fs::remove_dir_all(&d).unwrap();
            assert!(args[5].starts_with("[From Tether, not typed by the person]") && args[5].contains("another account") && args.len() == 6, "{args:?}");
            assert_eq!((spec.machine.as_str(), spec.cwd.as_str(), spec.env_config_dir.as_deref()), ("local", "/w", Some("/b/")));
            let after: Value = serde_json::from_str(&after).unwrap();
            assert_eq!((&after["key"], &after["title"], &after["calls"]), (&json!("k"), &json!("T"), &json!(true)));
            assert_eq!((&after["subtitle"], &after["account"]), (&json!(sub), &json!("Work")));
            assert_eq!(after["spec"], json!({ "machine": machine, "kind": "claude", "cwd": "/w", "envConfigDir": "/b/", "args": ["--resume", "s", "--model", "opus"] }));
            let x = &after["extra"]["session"];
            assert_eq!((&x["machine"], &x["sessionId"], &x["configDir"], &x["envConfigDir"]), (&json!(machine), &json!("s"), &json!("/b"), &json!("/b/")));
            assert_eq!((&x["profileName"], &x["transcriptPath"], &x["limit"]), (&json!("Work"), &json!("/b/projects/w/s.jsonl"), &Value::Null));
        }
        let text = note("local");
        let a = At { tab: "pty-1", session: "s", note: &text, stop: (10, None) };
        assert!(under(&a, Go::Again, &s, &to, "").unwrap().0.args.unwrap()[5].contains("The limit is over."));
    }
}
