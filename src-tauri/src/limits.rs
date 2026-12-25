//! How much of each account's usage is gone, from what Claude Code left on this disk. Nobody
//! is asked: the numbers are as old as the account's last use, and say so.
//!
//! Claude tells them to its status line only. So a session that Tether starts gets `tether
//! --status-line` there: it saves the numbers among Tether's own files, and then runs the status
//! line the person has set, which gets and shows what it always did.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::os::Text;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Window {
    /// "5 hours" or "week".
    pub name: &'static str,
    pub percent: f64,
    /// Seconds since 1970.
    pub resets_at: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Limits {
    pub account: String,
    pub windows: Vec<Window>,
    /// Seconds since 1970.
    pub at: u64,
}

const WINDOWS: [(&str, &str); 2] = [("five_hour", "5 hours"), ("seven_day", "week")];
/// Older than this it says nothing about today.
const OLD: Duration = Duration::from_secs(8 * 24 * 3600);

fn seconds(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Among Tether's own files.
pub const PLACE: &str = "limits";
const MAX_STATUS: u64 = 4 * 1024 * 1024;

fn saved_in(config: &Path, account: &str) -> PathBuf {
    let sum = Sha256::digest(account.trim_end_matches(['/', '\\']).as_bytes());
    config.join(PLACE).join(sum.iter().take(16).map(|b| format!("{b:02x}")).collect::<String>() + ".json")
}

/// What two sessions of one account say about it. One that was idle repeats old numbers, and
/// until a window starts again its number only grows.
fn newest(had: &Value, new: &Value) -> Value {
    let mut out = json!({});
    for (key, _) in WINDOWS {
        let (a, b) = (&had[key], &new[key]);
        let of = |w: &Value| (w["resets_at"].as_u64().unwrap_or(0), w["used_percentage"].as_f64().unwrap_or(-1.0));
        let ((ra, pa), (rb, pb)) = (of(a), of(b));
        // The same window may be named a few seconds apart.
        let old = if ra.abs_diff(rb) < 120 { pa > pb } else { ra > rb };
        let w = if old { a } else { b };
        if w.is_object() {
            out[key] = w.clone();
        }
    }
    out
}

/// The status line that the person has set: in the project, or for the account.
pub fn theirs(account: &Path, project: Option<&Path>) -> Option<Value> {
    let near = project.into_iter().flat_map(|p| [p.join(".claude/settings.local.json"), p.join(".claude/settings.json")]);
    near.chain([account.join("settings.json")]).find_map(|f| json(&f)?.get("statusLine").filter(|s| s["command"].is_string()).cloned())
}

/// For `claude --settings`: the helper, with everything else the person has set about theirs.
pub fn status_line(exe: &str, theirs: Option<Value>) -> Value {
    let mut line = theirs.unwrap_or_else(|| json!({}));
    line["type"] = json!("command");
    line["command"] = json!(format!("{} --status-line", crate::ssh::sh_quote(exe)));
    line
}

fn save(config: &Path, account: &str, status: &Value) {
    let new = &status["rate_limits"];
    if !new.is_object() {
        return; // before the first answer
    }
    let path = saved_in(config, account);
    let had = json(&path).unwrap_or(Value::Null);
    let all = json!({ "rate_limits": newest(&had["rate_limits"], new) });
    let _ = crate::peer::store::write_private(&path, all.to_string().as_bytes());
}

/// What Claude tells its status line, as it came and read, after its numbers were saved for the
/// account, which is the last one.
pub fn heard() -> Option<(Vec<u8>, Value, String)> {
    let mut said = Vec::new();
    std::io::stdin().take(MAX_STATUS).read_to_end(&mut said).ok()?;
    let status: Value = serde_json::from_slice(&said).unwrap_or(Value::Null);
    let account = std::env::var("CLAUDE_CONFIG_DIR").ok().filter(|d| !d.is_empty()).unwrap_or_else(|| crate::util::home() + "/.claude");
    save(&crate::machines::config_dir(), &account, &status);
    Some((said, status, account))
}

/// `tether --status-line`.
pub fn run() -> i32 {
    let Some((said, status, account)) = heard() else { return 0 };
    let project = status["workspace"]["project_dir"].as_str().or(status["cwd"].as_str());
    let Some(line) = theirs(Path::new(&account), project.map(Path::new)) else { return 0 };
    let child = Command::new("/bin/sh").arg("-c").arg(line["command"].as_str().unwrap_or("")).stdin(Stdio::piped()).spawn();
    let Ok(mut child) = child else { return 0 };
    if let Some(mut to) = child.stdin.take() {
        let _ = to.write_all(&said);
    }
    child.wait().ok().and_then(|s| s.code()).unwrap_or(0)
}

fn json(path: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// `limits` maps a window's name to its numbers; one that has been reset since is left out.
fn windows(limits: &Value, percent: &str, at: u64, now: u64) -> Vec<Window> {
    let read = |(key, name): (&str, &'static str)| {
        let w = &limits[key];
        // The status line has seconds, Claude's own file has words.
        let words = || Some(crate::sessions::parse_iso_ms(&w["resets_at"].as_str()?.replace("+00:00", "Z"))? / 1000);
        let resets_at = w["resets_at"].as_u64().or_else(words);
        let long: u64 = if key == "five_hour" { 5 * 3600 } else { 7 * 24 * 3600 };
        let over = resets_at.map_or(at + long <= now, |r| r <= now);
        let percent = w[percent].as_f64().filter(|_| !over)?;
        Some(Window { name, percent: percent.clamp(0.0, 100.0), resets_at })
    };
    WINDOWS.into_iter().filter_map(read).collect()
}

/// The newest of what the account's status line saved, Tether's or AccountDeck's, and what
/// Claude Code remembers itself. `config`: Tether's own folder.
fn of(config: &Path, dir: &Path, home: Option<&Path>, now: u64) -> Option<(u64, Vec<Window>)> {
    let status = [saved_in(config, &dir.text()), dir.join(".accountdeck-status.json")].into_iter().filter_map(|saved| {
        let at = seconds(std::fs::metadata(&saved).and_then(|m| m.modified()).ok()?);
        Some((at, windows(&json(&saved)?["rate_limits"], "used_percentage", at, now)))
    });
    let own = [Some(dir), home].into_iter().flatten().filter_map(|d| {
        let all = json(&d.join(".claude.json"))?;
        let used = &all["cachedUsageUtilization"];
        let at = used["fetchedAtMs"].as_u64()? / 1000;
        Some((at, windows(&used["utilization"], "utilization", at, now)))
    });
    status.chain(own).filter(|(at, w)| !w.is_empty() && at + OLD.as_secs() > now).max_by_key(|(at, _)| *at)
}

/// What is known of the account in this folder. Empty: nothing, which says nothing about its room.
/// `alone`: it has no folder of its own, so its login's file is in the home folder.
pub fn known(dir: &str, alone: bool) -> Vec<Window> {
    let home = crate::util::home();
    let outside = alone.then(|| Path::new(&home));
    of(&crate::machines::config_dir(), Path::new(dir), outside, seconds(SystemTime::now())).map(|(_, w)| w).unwrap_or_default()
}

/// Every account on this computer that says something, fullest first.
pub fn all() -> Vec<Limits> {
    let now = seconds(SystemTime::now());
    let home = crate::util::home();
    let mut out: Vec<Limits> = crate::profiles::profile_dirs("local")
        .unwrap_or_default()
        .into_iter()
        .filter_map(|p| {
            // Without a folder of its own the login's file is in the home folder.
            let outside = p.env.is_none().then(|| Path::new(&home));
            let (at, windows) = of(&crate::machines::config_dir(), Path::new(&p.dir), outside, now)?;
            Some(Limits { account: p.name, windows, at })
        })
        .collect();
    let most = |l: &Limits| l.windows.iter().map(|w| w.percent).fold(0.0, f64::max);
    out.sort_by(|a, b| most(b).total_cmp(&most(a)));
    out
}

/// From here on a window counts as nearly used up.
pub const NEAR: f64 = 90.0;

fn nearly(account: &str, windows: &[Window]) -> Option<String> {
    let w = windows.iter().filter(|w| w.percent >= NEAR).max_by(|a, b| a.percent.total_cmp(&b.percent))?;
    let [week, hours] = said_of(account);
    Some(if w.name == "week" { week } else { hours })
}

/// All that is ever said of an account that is close to a limit.
pub(crate) fn said_of(account: &str) -> [String; 2] {
    ["weekly", "5-hour"].map(|what| format!("The account \"{account}\" has used {NEAR}% or more of its {what} limit."))
}

/// Which of these accounts are close to a limit, in words that stay the same while they are. `envs` are config folders as sessions are started with them; None is the usual one.
pub fn near(envs: &[Option<String>]) -> Vec<String> {
    let now = seconds(SystemTime::now());
    let home = crate::util::home();
    let same = |a: &Option<String>, b: &Option<String>| a.as_deref().map(|d| d.trim_end_matches(['/', '\\'])) == b.as_deref().map(|d| d.trim_end_matches(['/', '\\']));
    crate::profiles::profile_dirs("local").unwrap_or_default().into_iter().filter(|p| envs.iter().any(|e| same(e, &p.env))).filter_map(|p| {
        let outside = p.env.is_none().then(|| Path::new(&home));
        nearly(&p.name, &of(&crate::machines::config_dir(), Path::new(&p.dir), outside, now)?.1)
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_window_that_was_reset_says_nothing() {
        let l = json!({ "five_hour": { "used_percentage": 40, "resets_at": 900 }, "seven_day": { "used_percentage": 120, "resets_at": 2000 } });
        assert_eq!(windows(&l, "used_percentage", 800, 1000), [Window { name: "week", percent: 100.0, resets_at: Some(2000) }]);
        assert_eq!(windows(&l, "used_percentage", 800, 850).len(), 2);
        // Without a time it lasts as long as its window.
        let l = json!({ "five_hour": { "utilization": 5, "resets_at": "1970-01-01T05:16:40.5+00:00" }, "seven_day": null });
        assert_eq!(windows(&l, "utilization", 1000, 2000)[0].resets_at, Some(19000));
        assert!(windows(&l, "utilization", 1000, 1000 + 5 * 3600).is_empty());
    }

    #[test]
    fn a_limit_that_comes_near_is_named() {
        let w = |name, percent| Window { name, percent, resets_at: None };
        assert_eq!(nearly("a", &[w("5 hours", 89.9), w("week", 12.0)]), None);
        let said = nearly("a", &[w("5 hours", 91.0), w("week", 97.0)]).unwrap();
        assert!(said.contains("\"a\"") && said.contains("weekly"));
        assert_eq!(nearly("a", &[w("week", 99.0)]), Some(said), "the same words while it lasts");
    }

    #[test]
    fn the_newest_source_counts() {
        let dir = std::env::temp_dir().join(format!("tether-limits-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let now = seconds(SystemTime::now());
        let own = |at: u64| json!({ "cachedUsageUtilization": { "fetchedAtMs": at * 1000, "utilization": { "seven_day": { "utilization": 9 } } } }).to_string();
        std::fs::write(dir.join(".claude.json"), own(now - 60)).unwrap();
        assert_eq!(of(&dir, &dir, None, now).unwrap().1[0].percent, 9.0);
        let status = json!({ "rate_limits": { "seven_day": { "used_percentage": 13, "resets_at": now + 60 } } });
        std::fs::write(dir.join(".accountdeck-status.json"), status.to_string()).unwrap();
        assert_eq!(of(&dir, &dir, None, now + 1).unwrap().1[0].percent, 13.0);
        // What Tether's own status line saved.
        let config = dir.join("tether");
        let say = |p: u32, resets: u64| save(&config, &format!("{}/", dir.text()), &json!({ "rate_limits": { "seven_day": { "used_percentage": p, "resets_at": resets } } }));
        let is = || of(&config, &dir, None, now + 2).unwrap().1[0].percent;
        std::fs::remove_file(dir.join(".accountdeck-status.json")).unwrap();
        say(20, now + 600);
        assert_eq!(is(), 20.0);
        // An idle session repeats what it heard last.
        say(15, now + 601);
        save(&config, &dir.text(), &json!({ "model": {} }));
        assert_eq!(is(), 20.0);
        say(1, now + 9000);
        say(20, now + 600);
        assert_eq!(is(), 1.0, "a new week");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_person_keeps_their_own_status_line() {
        let dir = std::env::temp_dir().join(format!("tether-line-{}", std::process::id()));
        let write = |p: &str, v: Value| {
            std::fs::create_dir_all(dir.join(p).parent().unwrap()).unwrap();
            std::fs::write(dir.join(p), v.to_string()).unwrap();
        };
        assert_eq!(theirs(&dir, None), None);
        write("settings.json", json!({ "statusLine": { "type": "command", "command": "mine", "padding": 2 } }));
        let line = status_line("/a b/tether", theirs(&dir, Some(&dir.join("p"))));
        assert_eq!(line, json!({ "type": "command", "command": "'/a b/tether' --status-line", "padding": 2 }));
        write("p/.claude/settings.json", json!({ "statusLine": { "type": "command", "command": "the project's" } }));
        write("p/.claude/settings.local.json", json!({ "model": "x" }));
        assert_eq!(theirs(&dir, Some(&dir.join("p"))).unwrap()["command"], "the project's");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
