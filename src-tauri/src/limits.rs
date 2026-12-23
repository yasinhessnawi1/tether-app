//! How much of each account's usage is gone, from what Claude Code left on this disk. Nobody
//! is asked: the numbers are as old as the account's last use, and say so.

use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde_json::Value;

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

fn json(path: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// `limits` maps a window's name to its numbers; one that has been reset since is left out.
fn windows(limits: &Value, percent: &str, at: u64, now: u64) -> Vec<Window> {
    let read = |(key, name): (&str, &'static str)| {
        let w = &limits[key];
        let resets_at = w["resets_at"].as_u64();
        let long: u64 = if key == "five_hour" { 5 * 3600 } else { 7 * 24 * 3600 };
        let over = resets_at.map_or(at + long <= now, |r| r <= now);
        let percent = w[percent].as_f64().filter(|_| !over)?;
        Some(Window { name, percent: percent.clamp(0.0, 100.0), resets_at })
    };
    WINDOWS.into_iter().filter_map(read).collect()
}

/// The newest of what the account's status line saved and what Claude Code remembers itself.
fn of(dir: &Path, home: Option<&Path>, now: u64) -> Option<(u64, Vec<Window>)> {
    let saved = dir.join(".accountdeck-status.json");
    let status = std::fs::metadata(&saved).and_then(|m| m.modified()).ok().and_then(|t| {
        let at = seconds(t);
        Some((at, windows(&json(&saved)?["rate_limits"], "used_percentage", at, now)))
    });
    let own = [Some(dir), home].into_iter().flatten().filter_map(|d| {
        let all = json(&d.join(".claude.json"))?;
        let used = &all["cachedUsageUtilization"];
        let at = used["fetchedAtMs"].as_u64()? / 1000;
        Some((at, windows(&used["utilization"], "utilization", at, now)))
    });
    status.into_iter().chain(own).filter(|(at, w)| !w.is_empty() && at + OLD.as_secs() > now).max_by_key(|(at, _)| *at)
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
            let (at, windows) = of(Path::new(&p.dir), outside, now)?;
            Some(Limits { account: p.name, windows, at })
        })
        .collect();
    let most = |l: &Limits| l.windows.iter().map(|w| w.percent).fold(0.0, f64::max);
    out.sort_by(|a, b| most(b).total_cmp(&most(a)));
    out
}

/// From here on a window counts as nearly used up.
const NEAR: f64 = 90.0;

fn nearly(account: &str, windows: &[Window]) -> Option<String> {
    let w = windows.iter().filter(|w| w.percent >= NEAR).max_by(|a, b| a.percent.total_cmp(&b.percent))?;
    let what = if w.name == "week" { "weekly" } else { "5-hour" };
    Some(format!("The account \"{account}\" has used {NEAR}% or more of its {what} limit."))
}

/// One of these accounts is close to its limit: which one, in words that stay the same while it
/// is. `envs` are config folders as sessions are started with them; None is the usual one.
pub fn near(envs: &[Option<String>]) -> Option<String> {
    let now = seconds(SystemTime::now());
    let home = crate::util::home();
    let same = |a: &Option<String>, b: &Option<String>| a.as_deref().map(|d| d.trim_end_matches(['/', '\\'])) == b.as_deref().map(|d| d.trim_end_matches(['/', '\\']));
    crate::profiles::profile_dirs("local").unwrap_or_default().into_iter().filter(|p| envs.iter().any(|e| same(e, &p.env))).find_map(|p| {
        let outside = p.env.is_none().then(|| Path::new(&home));
        nearly(&p.name, &of(Path::new(&p.dir), outside, now)?.1)
    })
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
        let l = json!({ "five_hour": { "utilization": 5, "resets_at": "2026-12-17T04:59:59Z" }, "seven_day": null });
        assert_eq!(windows(&l, "utilization", 1000, 2000).len(), 1);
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
        assert_eq!(of(&dir, None, now).unwrap().1[0].percent, 9.0);
        let status = json!({ "rate_limits": { "seven_day": { "used_percentage": 13, "resets_at": now + 60 } } });
        std::fs::write(dir.join(".accountdeck-status.json"), status.to_string()).unwrap();
        assert_eq!(of(&dir, None, now + 1).unwrap().1[0].percent, 13.0);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
