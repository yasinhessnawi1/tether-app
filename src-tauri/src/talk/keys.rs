//! The keys the view may press, from the person's own bindings. Read only.
//!
//! An action without a key, or with one that is not understood, has none: then nothing is pressed.

use std::path::Path;

use serde_json::Value;

/// Claude Code's own keys, where the person has not said otherwise.
const OWN: [(&str, &str); 4] = [("ctrl+x enter", SEND), ("escape", STOP), ("shift+tab", MODE), ("ctrl+x ctrl+s", NOW)];
const SEND: &str = "chat:queueSubmit";
const STOP: &str = "chat:cancel";
const MODE: &str = "chat:cycleMode";
const NOW: &str = "chat:sendNow";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Keys {
    /// Sends what stands in the box, and never answers a prompt. Plain Enter does, so it is never this.
    pub send: Option<Vec<u8>>,
    pub stop: Option<Vec<u8>>,
    /// One step to the next permission mode. In a permission prompt the same key can mean yes.
    pub mode: Option<Vec<u8>>,
    /// What waits in Claude goes at once.
    pub now: Option<Vec<u8>>,
    /// Letters are commands there, until the person writes.
    pub vim: bool,
}

/// One key as a terminal sends it.
fn stroke(name: &str) -> Option<Vec<u8>> {
    let mut parts: Vec<&str> = name.split('+').map(str::trim).collect();
    let key = parts.pop()?;
    let (mut ctrl, mut alt, mut shift) = (false, false, false);
    for p in parts {
        match p {
            "ctrl" | "control" => ctrl = true,
            "alt" | "opt" | "option" | "meta" => alt = true,
            "shift" => shift = true,
            _ => return None,
        }
    }
    let one = |c: char| c.is_ascii_alphabetic().then_some(c as u8);
    let mut chars = key.chars();
    let letter = chars.next().filter(|_| chars.next().is_none()).and_then(one);
    match (ctrl, alt, shift, key, letter) {
        (true, false, false, _, Some(c)) => Some(vec![c & 0x1f]),
        (false, true, false, _, Some(c)) => Some(vec![0x1b, c]),
        (false, false, false, "enter" | "return", _) => Some(b"\r".to_vec()),
        (false, false, false, "escape" | "esc", _) => Some(b"\x1b".to_vec()),
        (false, false, false, "tab", _) => Some(b"\t".to_vec()),
        (false, false, true, "tab", _) => Some(b"\x1b[Z".to_vec()),
        (false, false, false, _, Some(c)) => Some(vec![c]),
        _ => None,
    }
}

/// A key, or some after each other.
fn chord(name: &str) -> Option<Vec<u8>> {
    let all: Vec<Vec<u8>> = name.split_whitespace().map(stroke).collect::<Option<_>>()?;
    // A letter alone would be typed.
    let types = |k: &Vec<u8>| k.len() == 1 && k[0].is_ascii_graphic();
    (!all.is_empty() && !types(&all[0])).then(|| all.concat())
}

fn named(name: &str) -> String {
    let n = name.trim().to_lowercase();
    n.split_whitespace().map(|k| if k == "esc" { "escape" } else if k == "ctrl+return" { "ctrl+enter" } else { k }).collect::<Vec<_>>().join(" ")
}

/// `bindings`: the person's file, `settings`: theirs, the later ones win.
fn keys_of(bindings: Option<&str>, settings: &[String]) -> Keys {
    let mut all: Vec<(String, Option<String>)> = OWN.iter().map(|(k, a)| (k.to_string(), Some(a.to_string()))).collect();
    if let Some(text) = bindings {
        // Broken: nobody knows what Claude makes of it.
        let Ok(v) = serde_json::from_str::<Value>(text) else { return Keys::default() };
        for part in v["bindings"].as_array().into_iter().flatten().filter(|p| p["context"] == "Chat" || p["context"] == "Global") {
            for (key, action) in part["bindings"].as_object().into_iter().flatten() {
                let key = named(key);
                all.retain(|(k, _)| *k != key);
                all.push((key, action.as_str().map(String::from)));
            }
        }
    }
    let find = |action: &str, fits: fn(&[u8]) -> bool| all.iter().filter(|(_, a)| a.as_deref() == Some(action)).find_map(|(k, _)| chord(k).filter(|b| fits(b)));
    // Alone, Enter is a yes; Ctrl+M and Ctrl+J are the same key to a terminal.
    let send = find(SEND, |b| b != b"\r" && b != b"\n");
    let vim = settings.iter().rev().find_map(|s| serde_json::from_str::<Value>(s).ok()?["editorMode"].as_str().map(|m| m == "vim")).unwrap_or(false);
    // There Escape only leaves the typing mode, and Ctrl+C cannot be given away.
    let stop = if vim { Some(b"\x03".to_vec()) } else { find(STOP, |b| b != b"\r" && b != b"\n") };
    let mode = find(MODE, |b| b != b"\r" && b != b"\n" && b != b"\x1b");
    let now = find(NOW, |b| b != b"\r" && b != b"\n" && b != b"\x1b");
    Keys { send, stop, mode, now, vim }
}

/// The keys of a session. `config`: its config folder, `cwd`: where it runs.
pub fn of(config: &Path, cwd: &Path) -> Keys {
    let read = |p: std::path::PathBuf| std::fs::read_to_string(p);
    let settings: Vec<String> = [config.join("settings.json"), cwd.join(".claude/settings.json"), cwd.join(".claude/settings.local.json")].into_iter().filter_map(|p| read(p).ok()).collect();
    match read(config.join("keybindings.json")) {
        Ok(t) => keys_of(Some(&t), &settings),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => keys_of(None, &settings),
        Err(_) => Keys::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(bindings: Value) -> Keys {
        keys_of(Some(&serde_json::json!({ "bindings": [{ "context": "Chat", "bindings": bindings }] }).to_string()), &[])
    }

    #[test]
    fn claudes_own_keys() {
        assert_eq!(keys_of(None, &[]), Keys { send: Some(b"\x18\r".to_vec()), stop: Some(b"\x1b".to_vec()), mode: Some(b"\x1b[Z".to_vec()), now: Some(b"\x18\x13".to_vec()), vim: false });
        assert_eq!(keys_of(None, &[r#"{"editorMode":"vim"}"#.into()]).stop, Some(b"\x03".to_vec()));
        assert_eq!(keys_of(None, &[r#"{"editorMode":"vim"}"#.into(), r#"{"editorMode":"normal"}"#.into()]).stop, Some(b"\x1b".to_vec()));
    }

    #[test]
    fn the_persons_keys_count() {
        let k = with(serde_json::json!({ "ctrl+x enter": null, "ctrl+x ctrl+m": "chat:queueSubmit", "Esc": null, "ctrl+g": "chat:cancel" }));
        assert_eq!((k.send, k.stop), (Some(b"\x18\r".to_vec()), Some(b"\x07".to_vec())));
        assert_eq!(with(serde_json::json!({ "shift+tab": null })).mode, None);
        assert_eq!(with(serde_json::json!({ "shift+tab": null, "enter": "chat:cycleMode" })).mode, None);
        assert_eq!(with(serde_json::json!({ "ctrl+x enter": "chat:stash" })).send, None, "given to something else");
        assert_eq!(with(serde_json::json!({ "escape": null })).stop, None);
        assert_eq!(with(serde_json::json!({ "alt+s": "chat:queueSubmit", "ctrl+x enter": null })).send, Some(b"\x1bs".to_vec()));
    }

    /// Enter alone says yes to a permission prompt.
    #[test]
    fn enter_alone_never_sends() {
        for key in ["enter", "return", "ctrl+m", "ctrl+j", "Enter", "s", "shift+enter", "ctrl+enter", "f5", "ctrl+", "", "x enter"] {
            assert_eq!(with(serde_json::json!({ "ctrl+x enter": null, key: "chat:queueSubmit" })).send, None, "{key:?}");
        }
    }

    #[test]
    fn a_file_nobody_understands_gives_no_key() {
        assert_eq!(keys_of(Some("{ broken"), &[]), Keys::default());
    }
}
