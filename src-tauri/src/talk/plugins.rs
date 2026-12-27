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
/// More than that nobody reads before a yes.
const MOST_SHOWN: usize = 4000;
const CANNOT_SHOW: &str = "This plugin wants to run a command to put itself there, and all of it cannot be shown here. Read it in the terminal, and install the plugin there if you agree.";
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
    /// What the person has read and said yes to, all of it.
    #[serde(default)]
    pub accept: Option<Asks>,
}

/// A command that a plugin wants to run to put itself there. Claude's mark stands for all of it, so there is one
/// only when all of it can be shown.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Asks {
    pub command: String,
    /// Whatever else Claude shows with it: the plugin, an address.
    #[serde(default)]
    pub more: Vec<(String, String)>,
    pub mark: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Act {
    Enable,
    Disable,
    Update,
    Install,
}

/// Only to be read. What a yes is for never goes through here.
fn text(v: &Value, most: usize) -> Option<String> {
    let s = v.as_str()?;
    let cut: String = s.chars().take(most).collect();
    Some(if cut.len() < s.len() { cut + "…" } else { cut })
}

/// Nothing in it is hidden, and somebody can read it to its end. Claude Code itself wants such commands in ASCII.
fn is_clear(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= MOST_SHOWN && s.bytes().all(|b| matches!(b, b' '..=b'~' | b'\n' | b'\t'))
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
            "id": p["id"], "name": text(&p["displayName"], 100), "about": text(&p["summary"], 300), "version": text(&p["version"], 60), "scope": text(&p["scope"], 20), "on": p["enabled"] == true,
            "errors": texts(&p["errors"]), "notes": texts(&p["notes"]), "required": p["requiredByOrganization"] == true,
        })
    })
    .collect()
}

/// `source`: where its files come from, in full. None: that cannot be shown, and so it is installed in the terminal.
fn offered(all: &Value) -> Vec<Value> {
    let some = all.as_array().into_iter().flatten().filter(|p| p["pluginId"].is_string()).take(MOST);
    some.map(|p| {
        let source = whole(&p["source"]).filter(|s| is_clear(s) && !has_login(s));
        json!({ "id": p["pluginId"], "about": text(&p["description"], 1000), "version": text(&p["version"], 60), "count": p["installCount"].as_u64(), "source": source })
    })
    .collect()
}

/// A value for the eye, with nothing left out.
fn whole(v: &Value) -> Option<String> {
    match v {
        Value::Null => None,
        Value::String(s) => Some(s.clone()),
        v => Some(v.to_string()),
    }
}

/// An address can hold a password or a token before its "@".
fn has_login(s: &str) -> bool {
    s.split("://").skip(1).any(|rest| rest.split(['/', ' ', '"', '?', '#']).next().is_some_and(|host| host.contains('@')))
}

/// Where each marketplace comes from. Without a login: then nobody hears where it is.
fn markets(all: &Value) -> Value {
    let one = |m: &Value| {
        let from = ["source", "repo", "url", "path", "ref"].iter().filter_map(|k| m[*k].as_str()).collect::<Vec<_>>().join(" ");
        (is_clear(&from) && !has_login(&from)).then(|| Some((m["name"].as_str()?.to_string(), Value::String(from))))?
    };
    Value::Object(all.as_array().into_iter().flatten().filter_map(one).collect())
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
    let from = if available { run(here, &["marketplace", "list", "--json"], LISTS).ok().and_then(|(out, _)| serde_json::from_str::<Value>(out.trim()).ok()) } else { None };
    Ok(json!({ "installed": installed(has, &here.cwd), "offered": offered(&v["available"]), "markets": markets(&from.unwrap_or_default()) }))
}

/// `name@marketplace`, and nothing that could be read as an option.
fn is_id(id: &str) -> bool {
    let part = |p: &str| !p.is_empty() && p.len() <= 150 && !p.starts_with(['-', '.']) && p.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
    id.split_once('@').is_some_and(|(name, from)| part(name) && part(from))
}

fn is_mark(mark: &str) -> bool {
    mark.len() == 64 && mark.bytes().all(|b| b.is_ascii_hexdigit())
}

/// `mark`: this very command may run.
fn args(c: &Change, mark: Option<&str>) -> Result<Vec<String>, String> {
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
    if let Some(mark) = mark {
        if !is_mark(mark) {
            return Err(NO_ANSWER.into());
        }
        all.extend(["--accept-command".into(), mark.into()]);
    }
    Ok(all)
}

/// What Claude has shown, or none when a part of it could be missed.
fn asked(shown: &Value) -> Option<Asks> {
    let more = shown.as_object()?.iter().filter(|(k, v)| !["command", "sha256", "acceptCommandMatched"].contains(&k.as_str()) && !v.is_null());
    let more = more.map(|(k, v)| Some((k.clone(), whole(v)?))).collect::<Option<Vec<_>>>()?;
    let asks = Asks { command: shown["command"].as_str()?.into(), more, mark: shown["sha256"].as_str()?.into() };
    let clear = is_clear(&asks.command) && is_mark(&asks.mark) && asks.more.iter().all(|(k, v)| is_clear(k) && is_clear(v));
    clear.then_some(asks)
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Became {
    ok: bool,
    says: Option<String>,
    asks: Option<Asks>,
    /// It wants a yes that can only be given in the terminal.
    terminal: bool,
}

/// Its own word on it is the last line.
fn became(out: &str, err: &str) -> Result<Became, String> {
    let v: Value = out.lines().rev().find(|l| !l.trim().is_empty()).and_then(|l| serde_json::from_str(l.trim()).ok()).filter(Value::is_object).ok_or_else(|| why("", err))?;
    let ok = v["outcome"] == "ok" || v["alreadyInGoalState"] == true;
    let wants = !ok && !v["shownCommand"].is_null();
    let asks = if wants { asked(&v["shownCommand"]) } else { None };
    let terminal = wants && asks.is_none();
    Ok(Became { ok, says: if terminal { Some(CANNOT_SHOW.into()) } else { text(&v["message"], 600) }, asks, terminal })
}

/// `claude` runs its command with these words. What was agreed to is looked at once more before it runs: another
/// command, or anything else about it, is asked about anew. Claude compares its mark once more by itself.
fn change_by(c: &Change, claude: impl Fn(&[String]) -> Result<(String, String), String>) -> Result<Became, String> {
    let once = |mark: Option<&str>| {
        let (out, err) = claude(&args(c, mark)?)?;
        became(&out, &err)
    };
    let now = once(None)?;
    match (&c.accept, &now.asks) {
        (Some(yes), Some(asks)) if yes == asks => once(Some(&yes.mark)),
        _ => Ok(now),
    }
}

pub fn change(here: &Here, c: &Change) -> Result<Value, String> {
    let done = change_by(c, |all| run(here, &all.iter().map(String::as_str).collect::<Vec<_>>(), CHANGES))?;
    serde_json::to_value(done).map_err(|e| e.to_string())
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
        assert_eq!(installed(&json!([{ "id": "a@builtin", "displayName": "Notes", "summary": "Reads notes" }]), "/")[0]["name"], "Notes");
        assert!(!json!(got).to_string().contains("secret") && got[0]["errors"] == json!(["It is broken"]) && got[1]["on"] == false);
        assert_eq!(offered(&json!([{ "pluginId": "a@b", "description": "x", "source": {} }, {}])).len(), 1);
    }

    #[test]
    fn only_a_plugin_and_a_place_go_into_the_command() {
        let c = |id: &str, scope: Option<&str>, mark: Option<&str>| args(&Change { act: Act::Install, id: id.into(), scope: scope.map(String::from), accept: None }, mark);
        assert_eq!(c("heron@shop", Some("user"), None).unwrap(), ["install", "heron@shop", "--json", "--scope", "user"]);
        let mark = "a1".repeat(32);
        assert_eq!(c("a@b", None, Some(&mark)).unwrap()[3..], ["--accept-command".to_string(), mark]);
        for bad in ["heron", "--all", "-y@shop", "a@-b", "a b@c", "a@b@c", "../a@b", "a@b;c", "@b", ""] {
            assert!(c(bad, None, None).is_err(), "{bad}");
        }
        assert!(c("a@b", Some("--yes"), None).is_err() && c("a@b", None, Some("--yes")).is_err());
    }

    fn shows(command: Value) -> String {
        json!({ "outcome": "failed", "message": "No", "shownCommand": { "command": command, "sha256": "ab".repeat(32), "plugin": "reed@shop" } }).to_string()
    }

    #[test]
    fn what_became_of_it() {
        let ok = became("Something first\n{\"command\":\"install\",\"outcome\":\"ok\",\"message\":\"Done\"}\n", "").unwrap();
        assert_eq!(ok, Became { ok: true, says: Some("Done".into()), asks: None, terminal: false });
        assert!(became(r#"{"outcome":"failed","alreadyInGoalState":true}"#, "").unwrap().ok);
        let asks = became(&shows(json!("make it")), "").unwrap();
        assert_eq!(asks.asks, Some(Asks { command: "make it".into(), more: vec![("plugin".into(), "reed@shop".into())], mark: "ab".repeat(32) }));
        assert_eq!(became("", "error: unknown option '--json'\n").unwrap_err(), "error: unknown option '--json'");
        assert_eq!(became("words", "").unwrap_err(), NO_ANSWER);
    }

    #[test]
    fn nobody_says_yes_to_what_is_not_all_shown() {
        for whole in ["x".repeat(MOST_SHOWN), "one\n\ttwo".into()] {
            let got = became(&shows(json!(whole)), "").unwrap();
            assert_eq!((got.asks.unwrap().command, got.terminal), (whole, false));
        }
        for part in [json!("x".repeat(MOST_SHOWN + 1)), Value::Null, json!(4), json!(["make"]), json!(""), json!(" \n"), json!("a\u{202e}b"), json!("a\u{e0100}b"), json!("a\rb"), json!("a\u{1b}[8mb")] {
            let got = became(&shows(part.clone()), "").unwrap();
            assert_eq!((&got.asks, got.terminal, got.says.as_deref()), (&None, true, Some(CANNOT_SHOW)), "{part}");
        }
        // The same for what stands beside it, and for a mark that is none.
        for (key, v) in [("url", json!("x".repeat(MOST_SHOWN + 1))), ("url", json!("a\u{200b}")), ("sha256", json!("ab")), ("sha256", Value::Null)] {
            let mut all: Value = serde_json::from_str(&shows(json!("make it"))).unwrap();
            all["shownCommand"][key] = v;
            assert!(became(&all.to_string(), "").unwrap().terminal, "{key}");
        }
    }

    #[test]
    fn a_yes_is_for_what_was_read() {
        let ran = std::cell::RefCell::new(Vec::new());
        let go = |accept: Option<Asks>, now: &str| {
            ran.borrow_mut().clear();
            let c = Change { act: Act::Install, id: "reed@shop".into(), scope: None, accept };
            change_by(&c, |all| {
                let yes = all.iter().any(|a| a == "--accept-command");
                ran.borrow_mut().push(yes);
                Ok((if yes { r#"{"outcome":"ok"}"#.into() } else { now.to_string() }, String::new()))
            })
            .unwrap()
        };
        let read = go(None, &shows(json!("make it"))).asks.unwrap();
        assert_eq!(*ran.borrow(), [false]);
        assert!(go(Some(read.clone()), &shows(json!("make it"))).ok);
        assert_eq!(*ran.borrow(), [false, true]);
        // Another command by now, even under the same mark, or one that cannot be shown.
        let other = go(Some(read.clone()), &shows(json!("make it; and more")));
        assert_eq!((other.asks.unwrap().command.as_str(), ran.borrow().as_slice()), ("make it; and more", &[false][..]));
        assert!(go(Some(read), &shows(json!("x".repeat(MOST_SHOWN + 1)))).terminal);
        assert_eq!(*ran.borrow(), [false]);
    }

    #[test]
    fn where_a_new_one_comes_from_is_said_in_full() {
        let all = offered(&json!([
            { "pluginId": "a@shop", "source": "./a" }, { "pluginId": "b@shop", "source": { "source": "github", "repo": "x/b" } },
            { "pluginId": "c@shop", "source": { "url": "x".repeat(MOST_SHOWN) } }, { "pluginId": "d@shop" },
        ]));
        assert_eq!(all.iter().map(|o| o["source"].as_str()).collect::<Vec<_>>(), [Some("./a"), Some(r#"{"repo":"x/b","source":"github"}"#), None, None]);
        let from = markets(&json!([{ "name": "shop", "source": "github", "repo": "x/shop", "installLocation": "/y" }, { "name": "odd", "source": "url", "url": "a\u{202e}b" }, { "name": "own", "source": "git", "url": "https://me:secret@x.test/a.git" }]));
        assert_eq!(from, json!({ "shop": "github x/shop" }));
    }
}
