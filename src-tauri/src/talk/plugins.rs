//! The plugins of the account that a session runs with. Claude's own command lists and changes them, so Tether
//! writes in no file of Claude Code, and what Claude refuses stays refused.

use std::process::Command;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{os, ssh, util};

const LISTS: Duration = Duration::from_secs(40);
/// A plugin may come over a slow line. The page of a paired machine waits a little longer.
pub const CHANGES: Duration = Duration::from_secs(150);
const MOST: usize = 3000;
const NO_ANSWER: &str = "Claude Code did not say what came of it. Look at /plugin in the terminal.";

/// Where the session of a terminal runs.
pub struct Here {
    /// As the terminal was started with it. None: the default account.
    pub account: Option<String>,
    pub cwd: String,
}

/// What the person has pressed.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub act: Act,
    pub id: String,
    #[serde(default)]
    pub scope: Option<String>,
    /// The person has read the command that this plugin runs to install itself, and this is its mark.
    #[serde(default)]
    pub accept: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Act {
    Enable,
    Disable,
    Update,
    Install,
}

fn text(v: &Value, most: usize) -> Option<String> {
    v.as_str().map(|s| s.chars().take(most).collect())
}

fn texts(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(|e| text(e, 600)).take(10).collect()
}

/// Installed ones. The list also holds the settings of their servers, which may be secret: those stay here.
fn installed(all: &Value, cwd: &str) -> Vec<Value> {
    let cwd = os::slashes(cwd);
    let within = |p: &Value| p["projectPath"].as_str().map(os::slashes).is_none_or(|at| cwd == at || cwd.starts_with(&format!("{}/", at.trim_end_matches('/'))));
    let some = all.as_array().into_iter().flatten().filter(|p| p["id"].is_string() && within(p)).take(MOST);
    some.map(|p| {
        json!({
            "id": text(&p["id"], 300), "version": text(&p["version"], 60), "scope": text(&p["scope"], 20), "on": p["enabled"] == true,
            "errors": texts(&p["errors"]), "notes": texts(&p["notes"]), "required": p["requiredByOrganization"] == true,
        })
    })
    .collect()
}

fn offered(all: &Value) -> Vec<Value> {
    let some = all.as_array().into_iter().flatten().filter(|p| p["pluginId"].is_string()).take(MOST);
    some.map(|p| json!({ "id": text(&p["pluginId"], 300), "about": text(&p["description"], 300), "version": text(&p["version"], 60), "count": p["installCount"].as_u64() })).collect()
}

fn run(here: &Here, args: &[&str], within: Duration) -> Result<(String, String), String> {
    let mut cmd = Command::new(os::native(&util::claude_bin()));
    cmd.arg("plugin").args(args);
    cmd.env_clear().envs(util::claude_env(here.account.as_deref()));
    cmd.current_dir(os::native(&here.cwd));
    let (_, out, err) = ssh::run_with_timeout(cmd, None, within).map_err(|e| format!("Claude Code did not answer: {e}"))?;
    Ok((String::from_utf8_lossy(&out).into_owned(), String::from_utf8_lossy(&err).into_owned()))
}

/// The first line that says something, for a person.
fn why(out: &str, err: &str) -> String {
    let line = err.lines().chain(out.lines()).map(str::trim).find(|l| !l.is_empty());
    line.map_or_else(|| NO_ANSWER.into(), |l| l.chars().take(400).collect())
}

/// `available`: also what the marketplaces offer that is not installed. That asks nobody on the web by itself.
pub fn list(here: &Here, available: bool) -> Result<Value, String> {
    let (out, err) = run(here, if available { &["list", "--json", "--available"] } else { &["list", "--json"] }, LISTS)?;
    let start = out.find(['[', '{']).ok_or_else(|| why(&out, &err))?;
    let v: Value = serde_json::from_str(out[start..].trim()).map_err(|_| why("", &err))?;
    let has = if available { &v["installed"] } else { &v };
    Ok(json!({ "installed": installed(has, &here.cwd), "offered": offered(&v["available"]) }))
}

/// `name@marketplace`, and nothing that could be read as an option.
fn is_id(id: &str) -> bool {
    let part = |p: &str| !p.is_empty() && p.len() <= 150 && !p.starts_with(['-', '.']) && p.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
    id.split_once('@').is_some_and(|(name, from)| part(name) && part(from))
}

fn args(c: &Change) -> Result<Vec<String>, String> {
    if !is_id(&c.id) {
        return Err("This plugin has an unusual name. Change it in the terminal.".into());
    }
    let act = match c.act {
        Act::Enable => "enable",
        Act::Disable => "disable",
        Act::Update => "update",
        Act::Install => "install",
    };
    let mut all = vec![act.to_string(), c.id.clone(), "--json".into()];
    if let Some(scope) = &c.scope {
        if !["user", "project", "local", "managed"].contains(&scope.as_str()) {
            return Err("This plugin is switched where it came from. Look at /plugin in the terminal.".into());
        }
        all.extend(["--scope".into(), scope.clone()]);
    }
    if let Some(mark) = &c.accept {
        if mark.len() != 64 || !mark.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(NO_ANSWER.into());
        }
        all.extend(["--accept-command".into(), mark.clone()]);
    }
    Ok(all)
}

/// Its own word on it is the last line.
fn became(out: &str, err: &str) -> Result<Value, String> {
    let v: Value = out.lines().rev().find(|l| !l.trim().is_empty()).and_then(|l| serde_json::from_str(l.trim()).ok()).filter(Value::is_object).ok_or_else(|| why("", err))?;
    let shown = &v["shownCommand"];
    let asks = v["outcome"] != "ok" && shown["sha256"].is_string();
    Ok(json!({
        "ok": v["outcome"] == "ok" || v["alreadyInGoalState"] == true,
        "says": text(&v["message"], 600),
        "asks": asks.then(|| json!({ "command": text(&shown["command"], 4000), "mark": shown["sha256"] })),
    }))
}

pub fn change(here: &Here, c: &Change) -> Result<Value, String> {
    let all = args(c)?;
    let (out, err) = run(here, &all.iter().map(String::as_str).collect::<Vec<_>>(), CHANGES)?;
    became(&out, &err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_list_shows_and_what_stays() {
        let all = json!([
            { "id": "heron@shop", "version": "1.0.0", "scope": "user", "enabled": true, "installPath": "/x", "mcpServers": { "a": { "env": { "KEY": "secret" } } }, "errors": ["It is broken"] },
            { "id": "reed@shop", "scope": "project", "enabled": false, "projectPath": "/srv/garden" },
            { "id": "far@shop", "scope": "local", "enabled": true, "projectPath": "/srv/gar" },
            { "scope": "user" },
        ]);
        let got = installed(&all, "/srv/garden/beds");
        assert_eq!(got.iter().map(|p| p["id"].as_str().unwrap()).collect::<Vec<_>>(), ["heron@shop", "reed@shop"]);
        assert!(!json!(got).to_string().contains("secret") && got[0]["errors"] == json!(["It is broken"]) && got[1]["on"] == false);
        assert_eq!(offered(&json!([{ "pluginId": "a@b", "description": "x", "source": {} }, {}])).len(), 1);
    }

    #[test]
    fn only_a_plugin_and_a_place_go_into_the_command() {
        let c = |id: &str, scope: Option<&str>, accept: Option<&str>| args(&Change { act: Act::Install, id: id.into(), scope: scope.map(String::from), accept: accept.map(String::from) });
        assert_eq!(c("heron@shop", Some("user"), None).unwrap(), ["install", "heron@shop", "--json", "--scope", "user"]);
        let mark = "a1".repeat(32);
        assert_eq!(c("a@b", None, Some(&mark)).unwrap()[3..], ["--accept-command".to_string(), mark]);
        for bad in ["heron", "--all", "-y@shop", "a@-b", "a b@c", "a@b@c", "../a@b", "a@b;c", "@b", ""] {
            assert!(c(bad, None, None).is_err(), "{bad}");
        }
        assert!(c("a@b", Some("--yes"), None).is_err() && c("a@b", None, Some("--yes")).is_err());
    }

    #[test]
    fn what_became_of_it() {
        let ok = became("Something first\n{\"command\":\"install\",\"outcome\":\"ok\",\"message\":\"Done\"}\n", "").unwrap();
        assert_eq!(ok, json!({ "ok": true, "says": "Done", "asks": null }));
        assert_eq!(became(r#"{"outcome":"failed","alreadyInGoalState":true}"#, "").unwrap()["ok"], true);
        let asks = became(r#"{"outcome":"failed","message":"No","shownCommand":{"command":"make it","sha256":"ab"}}"#, "").unwrap();
        assert_eq!((&asks["ok"], &asks["asks"]), (&json!(false), &json!({ "command": "make it", "mark": "ab" })));
        assert_eq!(became("", "error: unknown option '--json'\n").unwrap_err(), "error: unknown option '--json'");
        assert_eq!(became("words", "").unwrap_err(), NO_ANSWER);
    }
}
