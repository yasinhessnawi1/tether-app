//! Profiles: one profile = one Claude config dir on a machine.

use crate::os::Text;
use crate::machines::{self, AppConfig, ExtraProfile};
use crate::types::Profile;
use crate::{os, peer, sessions, ssh, util};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProfileDir {
    pub name: String,
    /// Absolute, without a trailing slash: what Tether reads and keys on.
    pub dir: String,
    /// What to export as CLAUDE_CONFIG_DIR; None = leave it unset. Kept exactly
    /// as its source wrote it: claude derives the login's storage key from the
    /// string, so a path that differs by one trailing slash is a logged-out profile.
    pub env: Option<String>,
    /// Came from Tether's own config, so Tether can remove it.
    pub removable: bool,
    /// The account AccountDeck has active.
    pub active: bool,
}

// A login only changes through a claude process. The ones Tether starts are
// followed by a forced refresh; logins done elsewhere show after Refresh or
// when the entry expires.
const LOGIN_TTL_OK: Duration = Duration::from_secs(2 * 3600);
const LOGIN_TTL_OUT: Duration = Duration::from_secs(120);
/// After a check that failed. Twice as long each time it fails again, up to the longest.
const LOGIN_TTL_FAIL: Duration = Duration::from_secs(30);
const LOGIN_TTL_FAIL_MOST: Duration = Duration::from_secs(15 * 60);
/// A sign-in that a paired machine began and that has not gone through for so long is none of its any more.
const SIGN_IN_TAKES: u64 = 3600;
const REMOTE_FACTS_TTL: Duration = Duration::from_secs(60);
/// The binary is about 320 MB; more than two at once starves an 8 GB machine.
const LOCAL_LOGIN_CHECKS_AT_ONCE: usize = 2;

#[derive(Debug, Clone, Default, PartialEq)]
struct Login {
    logged_in: bool,
    email: Option<String>,
    org: Option<String>,
    plan: Option<String>,
}

#[derive(Debug, Clone, Default)]
struct RemoteFacts {
    home: String,
    has_claude_dir: bool,
    inner_json: bool,
    home_json: bool,
    inner_newer: bool,
    state: String,
}

/// What the last check of an account said.
#[derive(Debug, Clone, PartialEq)]
struct Known {
    /// When that check began.
    at: Instant,
    ttl: Duration,
    login: Login,
    /// Checks in a row that said nothing.
    failed: u32,
    /// When its files were last written, as the check ended. Only for this machine.
    written: Option<std::time::SystemTime>,
}

impl Known {
    fn new(at: Instant, fresh: Option<Login>, previous: Option<&Known>) -> Known {
        let (ttl, failed, login) = match fresh {
            Some(l) if l.logged_in => (LOGIN_TTL_OK, 0, l),
            Some(l) => (LOGIN_TTL_OUT, 0, l),
            // A check that failed or timed out says nothing about the login: keep
            // what was known and ask again soon.
            None => {
                let before = previous.map_or(0, |p| p.failed);
                ((LOGIN_TTL_FAIL * (1 << before.min(5))).min(LOGIN_TTL_FAIL_MOST), before + 1, previous.map(|p| p.login.clone()).unwrap_or_default())
            }
        };
        Known { at, ttl, login, failed, written: None }
    }

    /// Still good after `age`. That an account is signed out stays true until something is written
    /// there: Claude need not be started again and again to say so.
    fn holds(&self, age: Duration, written: impl FnOnce() -> Option<std::time::SystemTime>) -> bool {
        age < self.ttl || (self.written.is_some() && !self.login.logged_in && self.failed == 0 && age < LOGIN_TTL_OK && self.written == written())
    }
}

/// When the files that a sign-in changes were last written.
fn written(d: &ProfileDir) -> Option<std::time::SystemTime> {
    let own = if d.env.is_some() { format!("{}/.claude.json", d.dir) } else { format!("{}/.claude.json", util::home()) };
    mtime(&own).max(mtime(&format!("{}/.credentials.json", d.dir)))
}

type LoginCache = Mutex<HashMap<String, Known>>;

fn login_cache() -> &'static LoginCache {
    static C: OnceLock<LoginCache> = OnceLock::new();
    C.get_or_init(Default::default)
}

fn facts_cache() -> &'static Mutex<HashMap<String, (Instant, RemoteFacts)>> {
    static C: OnceLock<Mutex<HashMap<String, (Instant, RemoteFacts)>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// One lock per machine: overlapping callers share one round of login checks,
/// and a slow ssh host does not hold up this Mac's.
fn check_lock(machine: &str) -> Arc<Mutex<()>> {
    static L: OnceLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = OnceLock::new();
    let mut g = L
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    g.entry(machine.to_string()).or_default().clone()
}

fn login_key(machine: &str, d: &ProfileDir) -> String {
    // The same folder with and without the variable set is two logins.
    format!("{machine}\u{0}{}\u{0}{}", d.dir, d.env.as_deref().unwrap_or(""))
}

/// Drops every cached login of a machine, so the next listing asks claude again.
pub fn forget_logins(machine: &str) {
    let prefix = format!("{machine}\u{0}");
    if let Ok(mut g) = login_cache().lock() {
        g.retain(|k, _| !k.starts_with(&prefix));
    }
}

/// For tests: forget everything this process has cached about profiles and sessions.
#[doc(hidden)]
pub fn reset_caches() {
    if let Ok(mut g) = login_cache().lock() {
        g.clear();
    }
    if let Ok(mut g) = facts_cache().lock() {
        g.clear();
    }
    sessions::reset_cache();
}

fn canon(p: &str) -> String {
    crate::os::canonical(p)
        .map(|p| p.text())
        .unwrap_or_else(|_| p.to_string())
}

fn strip_slash(p: &str) -> String {
    if p.len() > 1 {
        p.trim_end_matches('/').to_string()
    } else {
        p.to_string()
    }
}

fn base_name(p: &str) -> String {
    p.trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or(p)
        .to_string()
}

struct DeckAccount {
    name: String,
    dir: String,
    active: bool,
}

/// Every claude account in an accountdeck state.json text.
fn parse_accountdeck(text: &str) -> Vec<DeckAccount> {
    let mut out = Vec::new();
    let v: Value = match serde_json::from_str(text.trim()) {
        Ok(v) => v,
        Err(_) => return out,
    };
    // `active` maps a service to the id of its active account.
    let active_id = v
        .get("active")
        .and_then(|a| a.get("claude"))
        .and_then(Value::as_str);
    if let Some(accounts) = v.get("accounts").and_then(Value::as_array) {
        for a in accounts {
            if a.get("service").and_then(Value::as_str) != Some("claude") {
                continue;
            }
            let dir = match a.get("dir").and_then(Value::as_str) {
                Some(d) if !d.trim().is_empty() => d.to_string(),
                _ => continue,
            };
            let id = a.get("id").and_then(Value::as_str);
            let name = a
                .get("name")
                .and_then(Value::as_str)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .or_else(|| id.map(str::to_string))
                .unwrap_or_else(|| base_name(dir.trim()));
            out.push(DeckAccount {
                name,
                dir,
                active: id.is_some() && id == active_id,
            });
        }
    }
    out
}

fn mtime(path: &str) -> Option<std::time::SystemTime> {
    fs::metadata(path).ok().and_then(|m| m.modified().ok())
}

/// Where a profile entry comes from decides how its CLAUDE_CONFIG_DIR is chosen.
#[derive(Clone, Copy, PartialEq)]
enum Source {
    /// AccountDeck's state.json: its env.sh always exports the directory.
    Deck,
    /// `~/.claude` found without anyone listing it.
    Implicit,
    /// Added in Tether.
    Extra,
}

fn extra_name(e: &ExtraProfile) -> String {
    if e.name.trim().is_empty() {
        base_name(&e.config_dir)
    } else {
        e.name.clone()
    }
}

/// `deck_state` is the text of `<home>/.accountdeck/state.json`, when there is one.
fn local_profile_dirs_in(home: &str, deck_state: Option<&str>, cfg: &AppConfig) -> Vec<ProfileDir> {
    let expand = |p: &str| -> String {
        if p == "~" {
            home.to_string()
        } else if let Some(rest) = p.strip_prefix("~/") {
            format!("{home}/{rest}")
        } else {
            p.to_string()
        }
    };
    let default_dir = format!("{home}/.claude");
    let mut out: Vec<ProfileDir> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut push = |name: String, raw: &str, src: Source, active: bool| {
        let as_written = expand(raw);
        let dir = strip_slash(as_written.trim());
        if !fs::metadata(&dir).map(|m| m.is_dir()).unwrap_or(false) {
            return;
        }
        let c = canon(&dir);
        if !seen.insert(c.clone()) {
            return;
        }
        let env = match src {
            Source::Deck => Some(as_written),
            Source::Extra => Some(dir.clone()),
            // Nobody says how this folder is used. With the variable unset claude
            // keeps the login in ~/.claude.json, with it set in ~/.claude/.claude.json:
            // take the one used last.
            Source::Implicit => {
                let inner = mtime(&format!("{default_dir}/.claude.json"));
                let outer = mtime(&format!("{home}/.claude.json"));
                match (inner, outer) {
                    (None, _) => None,
                    (Some(_), None) => Some(dir.clone()),
                    (Some(i), Some(o)) => (o < i).then(|| dir.clone()),
                }
            }
        };
        out.push(ProfileDir {
            name,
            dir,
            env,
            removable: src == Source::Extra,
            active,
        });
    };

    for a in deck_state.map(parse_accountdeck).unwrap_or_default() {
        push(a.name, &a.dir, Source::Deck, a.active);
    }
    push("Default".to_string(), &default_dir, Source::Implicit, false);
    if let Some(extra) = cfg.extra_profiles.get("local") {
        for e in extra {
            push(extra_name(e), &e.config_dir, Source::Extra, false);
        }
    }
    out
}

fn local_profile_dirs() -> Vec<ProfileDir> {
    let home = util::home();
    let state = fs::read_to_string(format!("{home}/.accountdeck/state.json")).ok();
    local_profile_dirs_in(&home, state.as_deref(), &machines::load_config_or_default())
}

const REMOTE_DISCOVERY: &str = r#"printf '@@HOME\t%s\n' "$HOME"
[ -d "$HOME/.claude" ] && printf '@@HAS\tclaude_dir\n'
[ -f "$HOME/.claude/.claude.json" ] && printf '@@HAS\tinner_json\n'
[ -f "$HOME/.claude.json" ] && printf '@@HAS\thome_json\n'
[ "$HOME/.claude/.claude.json" -nt "$HOME/.claude.json" ] 2>/dev/null && printf '@@HAS\tinner_newer\n'
printf '@@STATE_BEGIN\n'
[ -f "$HOME/.accountdeck/state.json" ] && cat "$HOME/.accountdeck/state.json" 2>/dev/null
printf '\n@@STATE_END\n'
true"#;

fn parse_remote_facts(text: &str) -> RemoteFacts {
    let mut f = RemoteFacts::default();
    let mut in_state = false;
    for line in text.lines() {
        if in_state {
            if line == "@@STATE_END" {
                in_state = false;
            } else {
                f.state.push_str(line);
                f.state.push('\n');
            }
            continue;
        }
        if let Some(h) = line.strip_prefix("@@HOME\t") {
            f.home = strip_slash(h.trim());
        } else if let Some(k) = line.strip_prefix("@@HAS\t") {
            match k.trim() {
                "claude_dir" => f.has_claude_dir = true,
                "inner_json" => f.inner_json = true,
                "home_json" => f.home_json = true,
                "inner_newer" => f.inner_newer = true,
                _ => {}
            }
        } else if line == "@@STATE_BEGIN" {
            in_state = true;
        }
    }
    f
}

fn remote_facts(host: &str) -> Result<RemoteFacts, String> {
    if let Ok(g) = facts_cache().lock() {
        if let Some((at, f)) = g.get(host) {
            if at.elapsed() < REMOTE_FACTS_TTL {
                return Ok(f.clone());
            }
        }
    }
    let out = ssh::run_remote(host, REMOTE_DISCOVERY, None)?;
    let f = parse_remote_facts(&String::from_utf8_lossy(&out));
    if f.home.is_empty() {
        return Err(format!("{host}: could not determine the remote home directory"));
    }
    if let Ok(mut g) = facts_cache().lock() {
        g.insert(host.to_string(), (Instant::now(), f.clone()));
    }
    Ok(f)
}

fn remote_expand(p: &str, home: &str) -> String {
    let p = p.trim();
    if p == "~" {
        home.to_string()
    } else if let Some(rest) = p.strip_prefix("~/") {
        format!("{home}/{rest}")
    } else {
        p.to_string()
    }
}

fn remote_profile_dirs_in(f: &RemoteFacts, extra: &[ExtraProfile]) -> Vec<ProfileDir> {
    let default_dir = format!("{}/.claude", f.home);
    let mut out: Vec<ProfileDir> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut push = |name: String, raw: &str, src: Source, active: bool| {
        let as_written = if raw.trim_start().starts_with('~') {
            remote_expand(raw, &f.home)
        } else {
            raw.to_string()
        };
        let dir = strip_slash(as_written.trim());
        if dir.is_empty() || !os::is_absolute(&dir) || !seen.insert(dir.clone()) {
            return;
        }
        let env = match src {
            Source::Deck => Some(as_written),
            Source::Extra => Some(dir.clone()),
            Source::Implicit => {
                (f.inner_json && (!f.home_json || f.inner_newer)).then(|| dir.clone())
            }
        };
        out.push(ProfileDir {
            name,
            dir,
            env,
            removable: src == Source::Extra,
            active,
        });
    };

    for a in parse_accountdeck(&f.state) {
        if strip_slash(&remote_expand(&a.dir, &f.home)) == default_dir && !f.has_claude_dir {
            continue;
        }
        push(a.name, &a.dir, Source::Deck, a.active);
    }
    if f.has_claude_dir {
        push("Default".to_string(), &default_dir, Source::Implicit, false);
    }
    for e in extra {
        push(extra_name(e), &e.config_dir, Source::Extra, false);
    }
    out
}

fn remote_profile_dirs(host: &str) -> Result<Vec<ProfileDir>, String> {
    let f = remote_facts(host)?;
    let cfg = machines::load_config_or_default();
    let extra = cfg.extra_profiles.get(host).cloned().unwrap_or_default();
    Ok(remote_profile_dirs_in(&f, &extra))
}

/// Discovery only, no login check.
pub fn profile_dirs(machine: &str) -> Result<Vec<ProfileDir>, String> {
    if let Some(r) = peer::ask(machine, "profile_dirs", json!({})) {
        return r;
    }
    if ssh::is_local(machine) {
        Ok(local_profile_dirs())
    } else {
        remote_profile_dirs(machine)
    }
}

fn parse_login(text: &str) -> Option<Login> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    if end < start {
        return None;
    }
    let v: Value = serde_json::from_str(&text[start..=end]).ok()?;
    let s = |k: &str| {
        v.get(k)
            .and_then(Value::as_str)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    };
    Some(Login {
        logged_in: v.get("loggedIn").and_then(Value::as_bool)?,
        email: s("email"),
        org: s("orgName"),
        plan: s("subscriptionType"),
    })
}

fn local_login(env_dir: Option<&str>) -> Option<Login> {
    let mut cmd = Command::new(os::native(&util::claude_bin()));
    cmd.args(["auth", "status", "--json"]);
    cmd.env_clear().envs(util::claude_env(env_dir));
    cmd.current_dir(util::home());
    let (_ok, out, _err) = ssh::run_with_timeout(cmd, None, Duration::from_secs(12)).ok()?;
    parse_login(&String::from_utf8_lossy(&out))
}

/// A few checks at a time, never one process per profile at once.
fn local_logins(dirs: &[ProfileDir], idxs: &[usize]) -> HashMap<usize, Login> {
    let next = AtomicUsize::new(0);
    let found: Mutex<HashMap<usize, Login>> = Mutex::new(HashMap::new());
    thread::scope(|s| {
        for _ in 0..LOCAL_LOGIN_CHECKS_AT_ONCE.min(idxs.len()) {
            s.spawn(|| loop {
                let Some(&i) = idxs.get(next.fetch_add(1, Ordering::SeqCst)) else { break };
                if let Some(l) = local_login(dirs[i].env.as_deref()) {
                    if let Ok(mut g) = found.lock() {
                        g.insert(i, l);
                    }
                }
            });
        }
    });
    found.into_inner().unwrap_or_default()
}

/// Looks claude up with the path prefix only: there is no terminal here, and a
/// login shell's start-up output would end up inside the JSON.
fn remote_login_script(dirs: &[ProfileDir], idxs: &[usize]) -> String {
    let mut script = String::from(
        "if ! command -v claude >/dev/null 2>&1; then printf '@@NOCLAUDE\\n'; exit 0; fi\n",
    );
    for &i in idxs {
        script.push_str(&format!("printf '@@P\\t{i}\\n'\n"));
        match &dirs[i].env {
            Some(d) => script.push_str(&format!(
                "CLAUDE_CONFIG_DIR={} claude auth status --json 2>/dev/null </dev/null\n",
                ssh::sh_quote(d)
            )),
            None => script.push_str("claude auth status --json 2>/dev/null </dev/null\n"),
        }
        script.push_str("printf '\\n'\n");
    }
    script.push_str("printf '@@END\\n'\ntrue\n");
    script
}

/// (claude was found, the logins that parsed)
fn parse_remote_logins(text: &str) -> (bool, HashMap<usize, Login>) {
    let mut res = HashMap::new();
    let mut cur: Option<usize> = None;
    let mut buf = String::new();
    for line in text.lines() {
        if line == "@@NOCLAUDE" {
            return (false, res);
        }
        let marker = line.starts_with("@@P\t") || line == "@@END";
        if marker {
            if let Some(i) = cur.take() {
                if let Some(l) = parse_login(&buf) {
                    res.insert(i, l);
                }
            }
            buf.clear();
            if let Some(n) = line.strip_prefix("@@P\t") {
                cur = n.trim().parse::<usize>().ok();
            }
        } else if cur.is_some() {
            buf.push_str(line);
            buf.push('\n');
        }
    }
    (true, res)
}

fn remote_logins(host: &str, dirs: &[ProfileDir], idxs: &[usize]) -> HashMap<usize, Login> {
    let (found, logins) = match ssh::run_remote(host, &remote_login_script(dirs, idxs), None) {
        Ok(out) => parse_remote_logins(&String::from_utf8_lossy(&out)),
        // The session scan reports an unreachable host; nothing to add here.
        Err(_) => (true, HashMap::new()),
    };
    let notes = if found {
        Vec::new()
    } else {
        vec![format!(
            "claude not found on {host}: accounts there cannot be checked or opened"
        )]
    };
    sessions::set_notes(host, sessions::NOTES_LOGINS, notes);
    logins
}

/// `force` asks claude again even when a cached answer is still fresh.
pub fn list_profiles_with(machine: &str, force: bool) -> Result<Vec<Profile>, String> {
    if let Some(r) = peer::ask::<Vec<Profile>>(machine, "list_profiles", json!({ "force": force })) {
        return r.map(|all| all.into_iter().map(|p| Profile { machine: machine.into(), ..p }).collect());
    }
    let dirs = profile_dirs(machine)?;
    let called = Instant::now();
    // An entry from a check that began after this call began is as fresh as a
    // forced caller needs, so callers that overlap share one round of checks.
    let usable = |k: &Known, d: &ProfileDir| k.at >= called || (!force && k.holds(k.at.elapsed(), || written(d)));
    let read = |logins: &mut Vec<Option<Login>>| {
        if let Ok(g) = login_cache().lock() {
            for (i, d) in dirs.iter().enumerate() {
                if let Some(k) = g.get(&login_key(machine, d)).filter(|k| usable(k, d)) {
                    logins[i] = Some(k.login.clone());
                }
            }
        }
    };

    let mut logins: Vec<Option<Login>> = vec![None; dirs.len()];
    read(&mut logins);
    if logins.iter().any(Option::is_none) {
        let lock = check_lock(machine);
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        read(&mut logins);
        let missing: Vec<usize> = (0..dirs.len()).filter(|&i| logins[i].is_none()).collect();
        if !missing.is_empty() {
            // Stamp with the start of the check: `at >= called` must mean the
            // check began after a forced caller did, so it saw that caller's state.
            let started = Instant::now();
            let here = ssh::is_local(machine);
            let mut fresh = if here { local_logins(&dirs, &missing) } else { remote_logins(machine, &dirs, &missing) };
            if here && !machines::load_config_or_default().signing_in.is_empty() {
                let said: HashMap<&str, bool> = fresh.iter().map(|(i, l)| (dirs[*i].env.as_deref().unwrap_or(""), l.logged_in)).collect();
                if let Err(e) = machines::update_config(|cfg| Ok((settle_sign_ins(cfg, &said, now()), ()))) {
                    eprintln!("a sign-in could not be written down: {e}");
                }
            }
            let mut g = login_cache().lock().unwrap_or_else(|e| e.into_inner());
            for &i in &missing {
                let key = login_key(machine, &dirs[i]);
                let mut known = Known::new(started, fresh.remove(&i), g.get(&key));
                known.written = if here { written(&dirs[i]) } else { None };
                logins[i] = Some(known.login.clone());
                g.insert(key, known);
            }
        }
    }

    let cfg = machines::load_config_or_default();
    Ok(dirs
        .into_iter()
        .zip(logins)
        .map(|(d, l)| {
            let l = l.unwrap_or_default();
            let remote_control = crate::remote::rc_enabled(&cfg, machine, d.env.as_deref());
            Profile {
                machine: machine.to_string(),
                name: d.name,
                config_dir: d.dir,
                env_config_dir: d.env,
                logged_in: l.logged_in,
                email: l.email,
                org: l.org,
                plan: l.plan,
                removable: d.removable,
                active: d.active,
                remote_control,
            }
        })
        .collect())
}

pub fn list_profiles_impl(machine: &str) -> Result<Vec<Profile>, String> {
    list_profiles_with(machine, false)
}

/// The form a config dir is stored and compared in. For an ssh machine `~` is
/// expanded with the remote home when the host answers; when it does not, the
/// text is kept as typed so that add and remove still work offline.
fn normalize_dir(machine: &str, config_dir: &str, remote_home: Option<&str>) -> String {
    let d = config_dir.trim();
    if ssh::is_local(machine) {
        strip_slash(&util::expand_tilde(d))
    } else {
        match remote_home {
            Some(h) => strip_slash(&remote_expand(d, h)),
            None => strip_slash(d),
        }
    }
}

fn remote_home(machine: &str) -> Option<String> {
    if ssh::is_local(machine) {
        None
    } else {
        // A stale home still expands `~` correctly: homes do not move, and a
        // host that is down must not make a stored `~/...` entry unremovable.
        remote_facts(machine).ok().map(|f| f.home).or_else(|| {
            facts_cache()
                .lock()
                .ok()
                .and_then(|g| g.get(machine).map(|(_, f)| f.home.clone()))
        })
    }
}

fn add_profile_to(
    cfg: &mut AppConfig,
    machine: &str,
    config_dir: &str,
    name: &str,
    home: Option<&str>,
) -> Result<(), String> {
    let dir = normalize_dir(machine, config_dir, home);
    if dir.is_empty() {
        return Err("config dir is empty".into());
    }
    if ssh::is_local(machine) {
        if !os::is_absolute(&dir) {
            return Err(format!("config dir must be an absolute path: {dir}"));
        }
    } else if !(os::is_absolute(&dir) || dir == "~" || dir.starts_with("~/")) {
        return Err(format!("config dir must be absolute or start with ~/: {dir}"));
    }
    let name = if name.trim().is_empty() {
        base_name(&dir)
    } else {
        name.trim().to_string()
    };
    let list = cfg.extra_profiles.entry(machine.to_string()).or_default();
    match list
        .iter_mut()
        .find(|e| normalize_dir(machine, &e.config_dir, home) == dir)
    {
        Some(e) => {
            e.name = name;
            e.config_dir = dir;
        }
        None => list.push(ExtraProfile {
            config_dir: dir,
            name,
        }),
    }
    Ok(())
}

/// Returns whether an entry was removed.
fn remove_profile_from(cfg: &mut AppConfig, machine: &str, config_dir: &str, home: Option<&str>) -> bool {
    let raw = strip_slash(config_dir.trim());
    let dir = normalize_dir(machine, config_dir, home);
    let Some(list) = cfg.extra_profiles.get_mut(machine) else { return false };
    let before = list.len();
    list.retain(|e| {
        let d = normalize_dir(machine, &e.config_dir, home);
        !(d == dir
            || strip_slash(e.config_dir.trim()) == raw
            || (ssh::is_local(machine) && canon(&d) == canon(&dir)))
    });
    let changed = list.len() != before;
    if list.is_empty() {
        cfg.extra_profiles.remove(machine);
    }
    changed
}

pub fn add_profile_impl(machine: &str, config_dir: &str, name: &str) -> Result<(), String> {
    if let Some(r) = peer::ask(machine, "add_profile", json!({ "configDir": config_dir, "name": name })) {
        return r;
    }
    let home = remote_home(machine);
    machines::update_config(|cfg| {
        add_profile_to(cfg, machine, config_dir, name, home.as_deref())?;
        if ssh::is_local(machine) {
            let dir = normalize_dir(machine, config_dir, None);
            if !fs::metadata(&dir).map(|m| m.is_dir()).unwrap_or(false) {
                fs::create_dir_all(&dir).map_err(|e| format!("{dir}: {e}"))?;
            }
        }
        Ok((true, ()))
    })
}

pub fn remove_profile_impl(machine: &str, config_dir: &str) -> Result<(), String> {
    if let Some(r) = peer::ask(machine, "remove_profile", json!({ "configDir": config_dir })) {
        return r;
    }
    let home = remote_home(machine);
    machines::update_config(|cfg| {
        if remove_profile_from(cfg, machine, config_dir, home.as_deref()) {
            Ok((true, ()))
        } else if !ssh::is_local(machine) && home.is_none() {
            Err(format!(
                "{machine} could not be reached, so this account could not be matched. Try again when the host is up."
            ))
        } else {
            Err("This account comes from AccountDeck or is the default and cannot be removed here.".into())
        }
    })
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// What Claude has just said about the accounts for which a paired machine began a sign-in. Anybody may
/// ask that while the browser is still open there, so "not signed in" ends none before its time: that it
/// was given up shows when its terminal ends. Returns whether anything changed.
fn settle_sign_ins(cfg: &mut AppConfig, said: &HashMap<&str, bool>, now: u64) -> bool {
    let before = cfg.signing_in.len();
    for (env, s) in std::mem::take(&mut cfg.signing_in) {
        match said.get(env.as_str()) {
            Some(true) => went_through(cfg, env, s),
            Some(false) if now.saturating_sub(s.at) > SIGN_IN_TAKES => {}
            _ => {
                cfg.signing_in.insert(env, s);
            }
        }
    }
    cfg.signing_in.len() != before
}

fn went_through(cfg: &mut AppConfig, env: String, s: machines::SigningIn) {
    if let Some(by) = s.by {
        cfg.signed_in_by.insert(env.clone(), by);
    }
    cfg.signed_in.insert(env);
}

/// The account that a terminal of this machine with this description signs in, as in `AppConfig::signed_in`.
pub(crate) fn signs_in(note: &str) -> Option<String> {
    let n: Value = serde_json::from_str(note).ok()?;
    let spec = &n["spec"];
    let here = spec["machine"].as_str().is_some_and(|m| m == "local" || peer::id_of(m).is_some());
    let login = spec["kind"] == "claude" && spec["args"][0] == "auth" && spec["args"][1] == "login";
    (here && login).then(|| spec["envConfigDir"].as_str().unwrap_or_default().to_string())
}

/// The terminal that signed in this account has ended. Where a paired machine had begun that, Claude is
/// asked now how it went, also when nobody is there any more to ask. `another`: one is still open for it.
pub(crate) fn sign_in_over(env: &str, another: impl Fn() -> bool) {
    let Some(begun) = machines::load_config_or_default().signing_in.remove(env) else { return };
    // No answer says nothing. The next look at the accounts may have one.
    let Some(login) = local_login(Some(env).filter(|e| !e.is_empty())) else { return };
    if !login.logged_in && another() {
        return;
    }
    if let Err(e) = machines::update_config(|cfg| Ok((settle_one(cfg, env, &begun, login.logged_in), ()))) {
        eprintln!("a sign-in could not be written down: {e}");
    }
}

/// One that was given up is forgotten: a later sign-in at this machine is the person's own.
fn settle_one(cfg: &mut AppConfig, env: &str, begun: &machines::SigningIn, went: bool) -> bool {
    // It may have been begun again since.
    if cfg.signing_in.get(env) != Some(begun) {
        return false;
    }
    if let Some(s) = cfg.signing_in.remove(env).filter(|_| went) {
        went_through(cfg, env.into(), s);
    }
    true
}

/// Asks Claude whether the sign-ins that were begun went through.
fn look_at_begun() -> Result<(), String> {
    if !machines::load_config_or_default().signing_in.is_empty() {
        list_profiles_with("local", true)?;
    }
    Ok(())
}

/// How many accounts of this machine paired ones have signed in.
pub fn added_here() -> Result<usize, String> {
    look_at_begun()?;
    Ok(machines::load_config_or_default().signed_in.len())
}

/// The accounts that `by` signed in, and those of which nobody knows who did. None: all.
fn added_by(cfg: &AppConfig, by: Option<&str>) -> Vec<String> {
    let theirs = |n: &String| by.is_none() || cfg.signed_in_by.get(n).is_none_or(|b| Some(b.as_str()) == by);
    cfg.signed_in.iter().filter(|n| theirs(n)).cloned().collect()
}

/// A paired machine is about to sign in an account here. One that was signed in before
/// is not Tether's to sign out later.
pub fn note_sign_in_impl(machine: &str, env: Option<String>) -> Result<(), String> {
    if let Some(r) = peer::ask(machine, "note_sign_in", json!({ "envConfigDir": env })) {
        return r;
    }
    note_sign_in_by(None, env)
}

/// `by`: the key of the machine that asks.
pub fn note_sign_in_by(by: Option<String>, env: Option<String>) -> Result<(), String> {
    // Not guessed: a wrong note would later sign out a login that is not Tether's.
    match local_login(env.as_deref()) {
        None => return Err("Claude Code on that machine did not say whether this account is signed in.".into()),
        Some(l) if l.logged_in => return Ok(()),
        Some(_) => {}
    }
    machines::update_config(|cfg| {
        cfg.signing_in.insert(env.unwrap_or_default(), machines::SigningIn { by, at: now() });
        Ok((true, ()))
    })
}

/// Signs out the accounts that were signed in through Tether, with Claude's own command.
/// Returns those that are still signed in.
pub fn sign_out_added(machine: &str) -> Result<Vec<String>, String> {
    // One account after the other, each up to half a minute: on a slow machine that adds up.
    if let Some(r) = peer::ask_within(machine, "sign_out_added", json!({}), Duration::from_secs(5 * 60)) {
        return r;
    }
    sign_out_of(None)
}

/// Those that this machine signed in; the ones of another paired machine stay. None: all.
pub fn sign_out_of(by: Option<&str>) -> Result<Vec<String>, String> {
    look_at_begun()?;
    let mut left = Vec::new();
    for name in added_by(&machines::load_config_or_default(), by) {
        let env = Some(name.as_str()).filter(|n| !n.is_empty());
        let mut cmd = Command::new(os::native(&util::claude_bin()));
        cmd.args(["auth", "logout"]);
        cmd.env_clear().envs(util::claude_env(env));
        cmd.current_dir(util::home());
        let ran = ssh::run_with_timeout(cmd, None, Duration::from_secs(12));
        // Its own word for it, not the exit code alone.
        if ran.is_err() || local_login(env).is_none_or(|l| l.logged_in) {
            left.push(if name.is_empty() { "the default account".into() } else { name });
            continue;
        }
        machines::update_config(|cfg| {
            cfg.signed_in_by.remove(&name);
            Ok((cfg.signed_in.remove(&name), ()))
        })?;
    }
    forget_logins("local");
    Ok(left)
}

#[cfg(feature = "gui")]
#[tauri::command]
pub async fn note_sign_in(machine: String, env_config_dir: Option<String>) -> Result<(), String> {
    blocking(move || note_sign_in_impl(&machine, env_config_dir)).await
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())?
}

#[cfg_attr(feature = "gui", tauri::command)]
pub async fn list_profiles(machine: String, force: Option<bool>) -> Result<Vec<Profile>, String> {
    blocking(move || list_profiles_with(&machine, force.unwrap_or(false))).await
}

#[cfg_attr(feature = "gui", tauri::command)]
pub async fn add_profile(machine: String, config_dir: String, name: String) -> Result<(), String> {
    blocking(move || add_profile_impl(&machine, &config_dir, &name)).await
}

#[cfg_attr(feature = "gui", tauri::command)]
pub async fn remove_profile(machine: String, config_dir: String) -> Result<(), String> {
    blocking(move || remove_profile_impl(&machine, &config_dir)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machines::tests::temp_dir;

    fn extra(dir: &str, name: &str) -> ExtraProfile {
        ExtraProfile {
            config_dir: dir.into(),
            name: name.into(),
        }
    }

    #[test]
    fn accountdeck_profiles_always_export_their_dir_as_written() {
        let home = crate::os::canonical(temp_dir("prof")).unwrap();
        let h = home.text();
        for d in [".claude", "deck/personal", "deck/work", "mine"] {
            fs::create_dir_all(home.join(d)).unwrap();
        }
        // The outer login file is newer: the mtime rule alone would unset the variable.
        fs::write(home.join(".claude/.claude.json"), "{}").unwrap();
        std::thread::sleep(Duration::from_millis(20));
        fs::write(home.join(".claude.json"), "{}").unwrap();

        let state = format!(
            r#"{{"accounts":[
                {{"id":"claude-main","name":"Main","service":"claude","dir":"{h}/.claude"}},
                {{"id":"claude-personal","name":"personal","service":"claude","dir":"{h}/deck/personal/"}},
                {{"id":"codex-x","name":"x","service":"codex","dir":"{h}/deck/work"}},
                {{"id":"claude-gone","name":"gone","service":"claude","dir":"{h}/deck/gone"}}],
              "active":{{"claude":"claude-personal","codex":"codex-x"}}}}"#
        );
        let mut cfg = AppConfig::default();
        cfg.extra_profiles.insert(
            "local".into(),
            vec![extra(&format!("{h}/mine"), ""), extra(&format!("{h}/.claude"), "dup")],
        );
        let got = local_profile_dirs_in(&h, Some(&state), &cfg);
        let names: Vec<&str> = got.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["Main", "personal", "mine"]);
        assert_eq!(got[0].env.as_deref(), Some(format!("{h}/.claude").as_str()));
        // Listed without the slash, exported with it: the string claude was logged in under.
        assert_eq!(got[1].dir, format!("{h}/deck/personal"));
        assert_eq!(got[1].env.as_deref(), Some(format!("{h}/deck/personal/").as_str()));
        assert_eq!(
            got.iter().map(|d| (d.active, d.removable)).collect::<Vec<_>>(),
            [(false, false), (true, false), (false, true)]
        );

        // Without AccountDeck the implicit entry follows the newer login file.
        let got = local_profile_dirs_in(&h, None, &AppConfig::default());
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].name.as_str(), got[0].env.clone()), ("Default", None));
        std::thread::sleep(Duration::from_millis(20));
        fs::write(home.join(".claude/.claude.json"), "{}").unwrap();
        let got = local_profile_dirs_in(&h, None, &AppConfig::default());
        assert_eq!(got[0].env.as_deref(), Some(format!("{h}/.claude").as_str()));
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn remote_profiles() {
        let f = parse_remote_facts(
            "motd line\n@@HOME\t/home/u/\n@@HAS\tclaude_dir\n@@HAS\tinner_json\n@@HAS\thome_json\n@@STATE_BEGIN\n{\"accounts\":[{\"id\":\"a\",\"service\":\"claude\",\"dir\":\"/home/u/.claude\"}],\"active\":{\"claude\":\"a\"}}\n\n@@STATE_END\n",
        );
        assert_eq!(f.home, "/home/u");
        let got = remote_profile_dirs_in(&f, &[extra("~/.tether/accounts/work", "work"), extra("relative", "")]);
        assert_eq!(got.len(), 2);
        // Listed by AccountDeck: exported although the outer login file is newer.
        assert_eq!(got[0].env.as_deref(), Some("/home/u/.claude"));
        assert!(got[0].active && !got[0].removable);
        assert_eq!(got[1].dir, "/home/u/.tether/accounts/work");
        assert!(got[1].removable);

        let mut bare = f.clone();
        bare.state.clear();
        let got = remote_profile_dirs_in(&bare, &[]);
        assert_eq!((got[0].name.as_str(), got[0].env.clone()), ("Default", None));
    }

    #[test]
    fn remote_account_with_tilde_can_be_removed() {
        // Added while the host was down (stored as typed), removed with the
        // expanded path the listing shows.
        let mut cfg = AppConfig::default();
        add_profile_to(&mut cfg, "vm", "~/.tether/accounts/work/", "work", None).unwrap();
        assert_eq!(cfg.extra_profiles["vm"][0].config_dir, "~/.tether/accounts/work");
        assert!(remove_profile_from(&mut cfg, "vm", "/home/u/.tether/accounts/work", Some("/home/u")));
        assert!(cfg.extra_profiles.get("vm").is_none());

        // Added with the host up (stored expanded), removed while it is down.
        add_profile_to(&mut cfg, "vm", "~/.tether/accounts/work", "", Some("/home/u")).unwrap();
        assert_eq!(cfg.extra_profiles["vm"][0].config_dir, "/home/u/.tether/accounts/work");
        assert_eq!(cfg.extra_profiles["vm"][0].name, "work");
        assert!(remove_profile_from(&mut cfg, "vm", "/home/u/.tether/accounts/work", None));

        // Nothing matched: the caller turns this into an error.
        assert!(!remove_profile_from(&mut cfg, "vm", "/home/u/.claude", Some("/home/u")));
        assert!(add_profile_to(&mut cfg, "vm", "relative/dir", "", None).is_err());
    }

    #[test]
    fn login_parsing_and_cache_rules() {
        let l = parse_login("warning\n{\"loggedIn\":true,\"email\":\"a@b.c\",\"subscriptionType\":\"max\"}\n").unwrap();
        assert!(l.logged_in);
        assert_eq!(l.email.as_deref(), Some("a@b.c"));
        assert!(!parse_login("{\"loggedIn\":false}").unwrap().logged_in);
        // JSON that is not an auth status is a failed check, not "logged out".
        assert!(parse_login("{\"error\":\"x\"}").is_none());
        assert!(parse_login("claude: not found").is_none());

        let at = Instant::now();
        let known = Known::new(at, Some(l.clone()), None);
        assert_eq!((known.ttl, &known.login), (LOGIN_TTL_OK, &l));
        assert_eq!(Known::new(at, Some(Login::default()), Some(&known)).ttl, LOGIN_TTL_OUT);
        // A failed check keeps the known state, and is made again ever more slowly.
        let mut k = Known::new(at, None, Some(&known));
        assert_eq!((k.ttl, &k.login), (LOGIN_TTL_FAIL, &l));
        k = Known::new(at, None, Some(&k));
        assert_eq!(k.ttl, LOGIN_TTL_FAIL * 2);
        for _ in 0..40 {
            k = Known::new(at, None, Some(&k));
        }
        assert_eq!((k.ttl, &k.login), (LOGIN_TTL_FAIL_MOST, &l));
        assert_eq!(Known::new(at, Some(l.clone()), Some(&k)).failed, 0);
        let k = Known::new(at, None, None);
        assert_eq!((k.ttl, k.login), (LOGIN_TTL_FAIL, Login::default()));
    }

    #[test]
    fn a_signed_out_account_is_asked_again_once_its_files_change() {
        let dir = temp_dir("signed-out");
        let d = ProfileDir { name: "p".into(), dir: dir.display().to_string(), env: Some(dir.display().to_string()), removable: false, active: false };
        fs::write(dir.join(".claude.json"), "{}").unwrap();
        let mut k = Known::new(Instant::now(), Some(Login::default()), None);
        k.written = written(&d);
        assert!(k.written.is_some());
        let later = LOGIN_TTL_OUT * 5;
        assert!(k.holds(later, || written(&d)) && !k.holds(LOGIN_TTL_OK, || written(&d)));
        let after = std::time::SystemTime::now() + Duration::from_secs(5);
        fs::File::options().write(true).open(dir.join(".claude.json")).unwrap().set_modified(after).unwrap();
        assert!(!k.holds(later, || written(&d)) && k.holds(LOGIN_TTL_OUT / 2, || written(&d)));
        // One that is signed in, a check that failed, and another machine: as long as they are meant to.
        k.written = None;
        assert!(!k.holds(later, || None));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_a_sign_in_that_went_through_is_the_other_machines() {
        let mut cfg = AppConfig::default();
        let begin = |cfg: &mut AppConfig, env: &str, by: Option<&str>| {
            cfg.signing_in.insert(env.into(), machines::SigningIn { by: by.map(String::from), at: 1000 });
        };
        begin(&mut cfg, "/a", Some("one"));
        begin(&mut cfg, "/b", Some("two"));
        begin(&mut cfg, "/c", Some("one"));
        assert!(cfg.signed_in.is_empty(), "nothing is signed in yet");
        // The page of another device lists the accounts while the sign-in goes on. /c did not answer.
        assert!(!settle_sign_ins(&mut cfg, &HashMap::from([("/a", false), ("/b", false)]), 1010));
        assert!(settle_sign_ins(&mut cfg, &HashMap::from([("/a", true), ("/b", false)]), 1020));
        assert_eq!((cfg.signed_in.len(), cfg.signing_in.len()), (1, 2));
        // Given up there: its terminal has ended. That the owner signs in here later is no news about it.
        let b = cfg.signing_in["/b"].clone();
        assert!(settle_one(&mut cfg, "/b", &b, false) && !settle_one(&mut cfg, "/b", &b, true));
        assert!(!settle_sign_ins(&mut cfg, &HashMap::from([("/b", true)]), 1030));
        assert_eq!(cfg.signed_in.iter().collect::<Vec<_>>(), ["/a"]);
        // Begun again while Claude was asked about the one before.
        begin(&mut cfg, "/b", Some("one"));
        assert!(!settle_one(&mut cfg, "/b", &b, false));
        // Nobody saw how these ended. The next word of Claude about them counts, also a late one.
        let late = 1000 + SIGN_IN_TAKES + 1;
        assert!(!settle_sign_ins(&mut cfg, &HashMap::from([("/a", true)]), late), "it said nothing about them");
        assert!(settle_sign_ins(&mut cfg, &HashMap::from([("/b", false), ("/c", true)]), late));
        assert!(cfg.signing_in.is_empty());
        assert_eq!(cfg.signed_in.iter().collect::<Vec<_>>(), ["/a", "/c"]);
        // As its terminal ends, whether or not anybody is there to ask.
        begin(&mut cfg, "/d", Some("two"));
        let d = cfg.signing_in["/d"].clone();
        assert!(settle_one(&mut cfg, "/d", &d, true) && cfg.signed_in.contains("/d"));
        assert_eq!(cfg.signed_in_by["/d"], "two");
        cfg.signed_in.retain(|n| n == "/a");

        // Who leaves takes its own, and those written down before anybody noted whose they are.
        cfg.signed_in.extend(["/old".to_string(), "/two".to_string()]);
        cfg.signed_in_by.insert("/two".into(), "two".into());
        assert_eq!(added_by(&cfg, Some("one")), ["/a", "/old"]);
        assert_eq!(added_by(&cfg, Some("two")), ["/old", "/two"]);
        assert_eq!(added_by(&cfg, None), ["/a", "/old", "/two"]);
        let back: AppConfig = serde_json::from_str(&serde_json::to_string(&cfg).unwrap()).unwrap();
        assert_eq!((back.signed_in, back.signed_in_by), (cfg.signed_in, cfg.signed_in_by));
    }

    #[test]
    fn a_terminal_that_signs_in_says_which_account() {
        let peer = peer::machine_id(&iroh::SecretKey::generate().public());
        let note = |machine: &str, env: Value, args: &str| json!({ "spec": { "machine": machine, "kind": "claude", "envConfigDir": env, "args": args.split(' ').collect::<Vec<_>>() } }).to_string();
        assert_eq!(signs_in(&note(&peer, json!("/w/"), "auth login --email a@b.c")).as_deref(), Some("/w/"));
        assert_eq!(signs_in(&note("local", Value::Null, "auth login")).as_deref(), Some(""));
        for other in [note("vm", Value::Null, "auth login"), note("local", Value::Null, "auth logout"), note("local", Value::Null, "--resume x"), "x".into()] {
            assert_eq!(signs_in(&other), None, "{other}");
        }
    }

    #[test]
    fn remote_login_replies() {
        let (found, logins) = parse_remote_logins(
            "@@P\t0\n{\"loggedIn\":true,\"email\":\"a@b.c\"}\n\n@@P\t2\n\n@@P\t3\n{\"loggedIn\":false}\n\n@@END\n",
        );
        assert!(found);
        assert_eq!(logins.len(), 2);
        assert!(logins[&0].logged_in && !logins[&3].logged_in);
        let (found, logins) = parse_remote_logins("banner\n@@NOCLAUDE\n");
        assert!(!found && logins.is_empty());

        let dirs = vec![ProfileDir {
            name: "p".into(),
            dir: "/h/it's".into(),
            env: Some("/h/it's".into()),
            removable: false,
            active: false,
        }];
        let script = remote_login_script(&dirs, &[0]);
        assert!(script.starts_with("if ! command -v claude"));
        assert!(script.contains("CLAUDE_CONFIG_DIR='/h/it'\\''s' claude auth status --json"));
    }

    #[test]
    fn forget_logins_is_per_machine() {
        let d = ProfileDir {
            name: "p".into(),
            dir: "/x/forget-test".into(),
            env: None,
            removable: false,
            active: false,
        };
        let set = d.clone();
        let with_env = ProfileDir { env: Some(d.dir.clone()), ..set };
        assert_ne!(login_key("m1", &d), login_key("m1", &with_env));
        {
            let mut g = login_cache().lock().unwrap();
            g.insert(login_key("forget-m1", &d), Known::new(Instant::now(), None, None));
            g.insert(login_key("forget-m2", &d), Known::new(Instant::now(), None, None));
        }
        forget_logins("forget-m1");
        let g = login_cache().lock().unwrap();
        assert!(!g.contains_key(&login_key("forget-m1", &d)));
        assert!(g.contains_key(&login_key("forget-m2", &d)));
    }
}
