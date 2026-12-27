//! What the box of a page offers: Claude's own lists through the mod, what the person has said before, and
//! the pictures that go with a message. Claude's files are only read, and nothing here presses a key.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::Serialize;
use serde_json::{json, Value};

use crate::machines;
use crate::pty::PtyManager;

/// What the mod can be asked for, each word an order of its own there.
const OF_MOD: [&str; 6] = ["commands", "config", "now", "usage", "rules", "servers"];
const WITHIN: Duration = Duration::from_secs(3);
/// Said to the page, which then offers the terminal.
pub const NO_LINK: &str = "This needs the live link to the session, which is not there now.";
/// What a Tether answers that is older than the list.
pub(super) const NO_LIST: &str = "This Tether does not know that list.";
pub(super) const OLD_MOD: &str = "This session began with an older Tether. Start it again to see this here.";

/// So much of the end of the history is read, and so many lines of it are shown.
const HISTORY: u64 = 4 * 1024 * 1024;
const LINES: usize = 300;
const LONG: usize = 20_000;

/// `file`: Claude's own file about the process, `cwd`: where the session runs.
pub fn list(ptys: &PtyManager, tab: &str, file: &Path, cwd: &str, what: &str) -> Result<Value, String> {
    if what == "history" || what == "history all" {
        let config = file.parent().and_then(Path::parent).ok_or("Claude's folder was not found.")?;
        let said = history(&config.join("history.jsonl"), (what == "history").then_some(cwd)).map_err(|e| format!("The history could not be read: {e}"))?;
        return Ok(json!(said));
    }
    if !OF_MOD.contains(&what) {
        return Err(NO_LIST.into());
    }
    let v = ptys.doors().order(tab, json!({ "do": what }), WITHIN).ok_or(NO_LINK)?;
    match v["error"].as_str() {
        Some("unknown order") => Err(OLD_MOD.into()),
        Some(why) => Err(format!("Claude Code does not give this list: {}", why.chars().take(300).collect::<String>())),
        None => Ok(v),
    }
}

/// One thing the person has said before.
#[derive(Debug, PartialEq, Serialize)]
pub struct Said {
    pub text: String,
    /// ms since 1970; 0 when it is not known
    pub at: u64,
    pub folder: String,
}

/// The newest first, each text once. `cwd`: only of this folder.
fn history(path: &Path, cwd: Option<&str>) -> std::io::Result<Vec<Said>> {
    let mut f = match std::fs::File::open(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        f => f?,
    };
    let from = f.metadata()?.len().saturating_sub(HISTORY);
    f.seek(SeekFrom::Start(from))?;
    let mut bytes = Vec::new();
    f.take(HISTORY).read_to_end(&mut bytes)?;
    let mut out: Vec<Said> = Vec::new();
    for line in bytes.rsplit(|b| *b == b'\n') {
        // Cut at the beginning, or damaged: the others count all the same.
        let Ok(v) = serde_json::from_slice::<Value>(line) else { continue };
        let folder = crate::os::slashes(v["project"].as_str().unwrap_or_default());
        let Some(text) = v["display"].as_str().map(|t| unfolded(t, &v["pastedContents"])) else { continue };
        if text.trim().is_empty() || cwd.is_some_and(|c| c != folder) || out.iter().any(|s| s.text == text) {
            continue;
        }
        out.push(Said { text, at: v["timestamp"].as_u64().unwrap_or(0), folder });
        if out.len() == LINES {
            break;
        }
    }
    Ok(out)
}

/// With what was pasted in the place of its name, where Claude has kept that beside it.
fn unfolded(text: &str, pasted: &Value) -> String {
    let mut out = text.to_string();
    for (id, part) in pasted.as_object().into_iter().flatten() {
        let Some(content) = part["content"].as_str().filter(|_| part["type"] == "text") else { continue };
        let Some(at) = out.find(&format!("[Pasted text #{id}")) else { continue };
        let Some(end) = out[at..].find(']').map(|n| at + n + 1) else { continue };
        out.replace_range(at..end, content);
    }
    out.chars().take(LONG).collect()
}

fn pictures() -> PathBuf {
    machines::config_dir().join("pictures")
}

/// The kinds that Claude Code takes, by their first bytes.
fn kind(bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        [0x89, b'P', b'N', b'G', ..] => Some("png"),
        [0xff, 0xd8, 0xff, ..] => Some("jpg"),
        [b'G', b'I', b'F', b'8', ..] => Some("gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("webp"),
        _ => None,
    }
}

const MOST: usize = 10 * 1024 * 1024;
/// A message can wait so long before it goes.
const KEPT: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// Lays a picture where the session can read it. Its name, for `picture`.
pub fn keep(data: &str) -> Result<String, String> {
    keep_in(&pictures(), data)
}

fn keep_in(dir: &Path, data: &str) -> Result<String, String> {
    use base64::Engine;
    if data.len() > MOST / 3 * 4 + 4 {
        return Err("This picture is larger than 10 MB.".into());
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(data).map_err(|_| "This picture could not be read.")?;
    let kind = kind(&bytes).ok_or("Claude Code takes PNG, JPEG, GIF and WebP. This is something else.")?;
    for old in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let age = old.metadata().and_then(|m| m.modified()).ok().and_then(|t| SystemTime::now().duration_since(t).ok());
        if age.is_some_and(|a| a > KEPT) {
            let _ = std::fs::remove_file(old.path());
        }
    }
    let name = format!("{}.{kind}", &crate::ask::new_key()[..24]);
    crate::peer::store::write_private(&dir.join(&name), &bytes)?;
    Ok(name)
}

/// The path of a kept picture as it is typed, the way a file manager drops it into a terminal.
pub fn picture(name: &str) -> Result<String, String> {
    let (id, kind) = name.split_once('.').unwrap_or_default();
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_hexdigit()) || !["png", "jpg", "gif", "webp"].contains(&kind) {
        return Err("This is no picture of Tether.".into());
    }
    let path = pictures().join(name);
    if !path.is_file() {
        return Err("The picture is not there any more. Add it once more.".into());
    }
    let path = path.to_string_lossy();
    Ok(if cfg!(windows) { path.into_owned() } else { path.chars().flat_map(|c| (c == ' ' || c == '\\' || c == '(' || c == ')' || c == '\'').then_some('\\').into_iter().chain([c])).collect() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_said_before_comes_from_this_folder_and_once() {
        let dir = std::env::temp_dir().join(format!("tether-history-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("history.jsonl");
        assert_eq!(history(&f, None).unwrap(), []);
        let line = |text: &str, at: u64, project: &str| json!({ "display": text, "timestamp": at, "project": project, "pastedContents": {} }).to_string();
        let pasted = json!({ "display": "look [Pasted text #1 +2 lines] here", "timestamp": 5, "project": "/w", "pastedContents": { "1": { "id": 1, "type": "text", "content": "a\nb" } } }).to_string();
        std::fs::write(&f, [&line("one", 1, "/w"), "{ broken", &line("elsewhere", 2, "/x"), &line("two", 3, "/w"), &line("one", 4, "/w"), &pasted, ""].join("\n")).unwrap();
        let texts = |cwd: Option<&str>| history(&f, cwd).unwrap().into_iter().map(|s| s.text).collect::<Vec<_>>();
        assert_eq!(texts(Some("/w")), ["look a\nb here", "one", "two"]);
        assert_eq!(texts(None).len(), 4);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_picture_is_kept_under_a_name_of_ours() {
        use base64::Engine;
        let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
        let dir = std::env::temp_dir().join(format!("tether-pictures-{}", std::process::id()));
        let name = keep_in(&dir, &b64(b"\x89PNG and more")).unwrap();
        assert!(name.ends_with(".png") && std::fs::read(dir.join(&name)).unwrap().starts_with(b"\x89PNG"));
        assert!(keep_in(&dir, &b64(b"#!/bin/sh")).is_err() && keep_in(&dir, "no base64!").is_err());
        std::fs::remove_dir_all(&dir).unwrap();
        for bad in ["../../x.png", "a/b.png", "abc.sh", "", "abc", "..", "abc.png.sh"] {
            assert!(picture(bad).is_err(), "{bad}");
        }
    }
}
