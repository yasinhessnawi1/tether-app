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

const PICTURES: &str = "pictures";
const FILES: &str = "files";
/// What the person gives to sessions lies in these, in Tether's folder.
const GIVEN: [&str; 2] = [PICTURES, FILES];

fn pictures() -> PathBuf {
    machines::config_dir().join(PICTURES)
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

/// Tether has named it: a picture of its own, one that was never finished, or the folder of one file. People have these
/// two folders under names that anybody could use, so nothing else in them is touched.
fn is_ours(e: &std::fs::DirEntry) -> bool {
    let name = e.file_name().to_string_lossy().into_owned();
    let (id, kind) = name.split_once('.').map_or((name.as_str(), None), |(id, kind)| (id, Some(kind)));
    let ours = id.len() == 24 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    let half = |k: &str| k.strip_prefix("tmp-").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    ours && e.file_type().is_ok_and(|t| match kind {
        None => t.is_dir(),
        Some(k) => t.is_file() && (["png", "jpg", "gif", "webp"].contains(&k) || half(k)),
    })
}

fn take_away(e: &std::fs::DirEntry) -> std::io::Result<()> {
    if e.file_type()?.is_dir() { std::fs::remove_dir_all(e.path()) } else { std::fs::remove_file(e.path()) }
}

fn ours_in(dir: &Path) -> impl Iterator<Item = std::fs::DirEntry> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().filter(is_ours)
}

/// One that waits for its message no longer.
fn clean(dir: &Path) {
    for old in ours_in(dir) {
        let age = old.metadata().and_then(|m| m.modified()).ok().and_then(|t| SystemTime::now().duration_since(t).ok());
        if age.is_some_and(|a| a > KEPT) {
            let _ = take_away(&old);
        }
    }
}

/// Cleans when Tether starts, and then each hour: a computer that sleeps does not count a whole day.
pub fn watch() {
    let _ = std::thread::Builder::new().name("given files".into()).spawn(|| loop {
        GIVEN.iter().for_each(|d| clean(&machines::config_dir().join(d)));
        std::thread::sleep(Duration::from_secs(60 * 60));
    });
}

/// For `tether uninstall`: all that people gave to sessions here, whatever its age. What could not be deleted.
pub fn delete_given(config: &Path) -> Vec<String> {
    let mut left = Vec::new();
    for dir in GIVEN.map(|d| config.join(d)) {
        for e in ours_in(&dir) {
            if let Err(why) = take_away(&e) {
                left.push(format!("{}: {why}", e.path().display()));
            }
        }
        // Only when nothing is in it.
        let _ = std::fs::remove_dir(&dir);
    }
    left
}

const TOO_BIG: &str = "This file is larger than 10 MB.";

/// A file that the person gives to a session, as its page gets it.
#[derive(Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Given {
    /// Where it lies, for the session.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// It is a picture: its name for `picture`, and what the page shows of it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<String>,
}

/// What lies at `path` on this computer, for a session here (`far` is None) or on another machine.
pub fn give(path: &str, far: Option<&dyn Fn(String, String) -> Result<String, String>>, picture: &dyn Fn(String) -> Result<String, String>) -> Result<Given, String> {
    use base64::Engine;
    if path.chars().any(char::is_control) || !Path::new(path).is_absolute() {
        return Err("This name cannot be given to Claude.".into());
    }
    let is = std::fs::metadata(path).map_err(|e| format!("It could not be read: {e}"))?;
    let here = || Ok(Given { path: Some(path.into()), picture: None, data: None });
    if !is.is_file() {
        return if far.is_none() { here() } else { Err("Only single files can be copied to the other computer.".into()) };
    }
    let mut first = Vec::new();
    std::fs::File::open(path).and_then(|f| std::io::Read::read_to_end(&mut std::io::Read::take(f, 16), &mut first)).map_err(|e| format!("It could not be read: {e}"))?;
    let shows = kind(&first).is_some() && is.len() <= MOST as u64;
    if far.is_none() && !shows {
        return here();
    }
    if is.len() > MOST as u64 {
        return Err(TOO_BIG.into());
    }
    let bytes = std::fs::read(path).map_err(|e| format!("It could not be read: {e}"))?;
    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
    match far {
        _ if shows => Ok(Given { path: None, picture: Some(picture(data.clone())?), data: Some(data) }),
        Some(copy) => {
            let name = Path::new(path).file_name().unwrap_or_default().to_string_lossy().into_owned();
            Ok(Given { path: Some(copy(name, data)?), picture: None, data: None })
        }
        None => here(),
    }
}

/// Lays a copy of a file where the session can read it. Its path.
pub fn copy(name: &str, data: &str) -> Result<String, String> {
    copy_in(&machines::config_dir().join(FILES), name, data)
}

fn copy_in(dir: &Path, name: &str, data: &str) -> Result<String, String> {
    use base64::Engine;
    if data.len() > MOST / 3 * 4 + 4 {
        return Err(TOO_BIG.into());
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(data).map_err(|_| "This file could not be read.")?;
    clean(dir);
    // Its own name, so that Claude knows what it is, in a folder of its own.
    let name: String = name.chars().map(|c| if c.is_alphanumeric() || "._- ".contains(c) || ('\u{300}'..='\u{36f}').contains(&c) { c } else { '-' }).take(100).collect();
    let name = name.trim_matches(['.', ' ']);
    let path = dir.join(&crate::ask::new_key()[..24]).join(if name.is_empty() { "file" } else { name });
    crate::peer::store::write_private(&path, &bytes)?;
    Ok(path.to_string_lossy().into_owned())
}

/// What is in a picture that came as text, and its kind. `most`: in bytes.
pub fn picture_of(data: &str, most: usize) -> Result<(Vec<u8>, &'static str), String> {
    use base64::Engine;
    let large = || format!("This picture is larger than {} MB.", most as f64 / if most < 1 << 21 { 1e6 } else { 1048576.0 });
    if data.len() > most / 3 * 4 + 4 {
        return Err(large());
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(data).map_err(|_| "This picture could not be read.")?;
    if bytes.len() > most {
        return Err(large());
    }
    let kind = kind(&bytes).ok_or("Claude Code takes PNG, JPEG, GIF and WebP. This is something else.")?;
    Ok((bytes, kind))
}

fn keep_in(dir: &Path, data: &str) -> Result<String, String> {
    let (bytes, kind) = picture_of(data, MOST)?;
    clean(dir);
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
    fn only_what_tether_has_named_goes_away() {
        let dir = std::env::temp_dir().join(format!("tether-given-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (p, f) = (dir.join(PICTURES), dir.join(FILES));
        let b64 = |b: &[u8]| base64::Engine::encode(&base64::engine::general_purpose::STANDARD, b);
        let id = |c: &str| c.repeat(24);
        let give = || {
            let picture = p.join(keep_in(&p, &b64(b"\x89PNG and more")).unwrap());
            (picture, PathBuf::from(copy_in(&f, "notes.txt", &b64(b"words")).unwrap()))
        };
        let (picture, file) = give();
        std::fs::write(p.join(id("a") + ".tmp-7"), "half").unwrap();
        // The person's own, some of them with names that are nearly like Tether's.
        let own = [p.join("holiday.png"), p.join(id("A") + ".png"), p.join(id("b") + ".txt"), p.join(id("b") + ".tmp-x"), p.join(id("b")), f.join("notes.txt"), f.join("mine/notes.txt"), f.join("abc/notes.txt")];
        for o in &own {
            std::fs::create_dir_all(o.parent().unwrap()).unwrap();
            std::fs::write(o, "mine").unwrap();
        }
        // Young: a session may still need it.
        for d in [&p, &f] {
            clean(d);
        }
        assert!(picture.exists() && file.exists());
        assert_eq!(delete_given(&dir), Vec::<String>::new());
        assert!(!picture.exists() && !file.parent().unwrap().exists() && !p.join(id("a") + ".tmp-7").exists());
        assert!(own.iter().all(|o| o.exists()), "{own:?}");
        for o in &own {
            std::fs::remove_file(o).unwrap();
        }
        for d in ["mine", "abc"] {
            std::fs::remove_dir(f.join(d)).unwrap();
        }
        give();
        assert_eq!(delete_given(&dir), Vec::<String>::new());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "an empty folder goes too");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn what_was_given_goes_after_a_week_and_nothing_else() {
        let dir = std::env::temp_dir().join(format!("tether-given-old-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let make = |name: &str, ago: Duration| {
            let at = dir.join(name);
            std::fs::write(&at, "x").unwrap();
            std::fs::File::options().write(true).open(&at).unwrap().set_modified(SystemTime::now() - ago).unwrap();
            at
        };
        let (hour, a, b) = (Duration::from_secs(3600), "a".repeat(24), "b".repeat(24));
        let (young, old, own) = (make(&(a + ".png"), KEPT - hour), make(&(b + ".png"), KEPT + hour), make("holiday.png", KEPT + hour));
        clean(&dir);
        assert!(young.exists() && !old.exists() && own.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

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
    fn a_file_is_given_by_its_path_or_as_a_copy() {
        use base64::Engine;
        let dir = std::env::temp_dir().join(format!("tether-files-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (text, seen) = (dir.join("a note.txt"), dir.join("b.png"));
        std::fs::write(&text, "reeds").unwrap();
        std::fs::write(&seen, b"\x89PNG and more").unwrap();
        let at = |p: &Path| p.to_string_lossy().into_owned();
        let picture = |_: String| Ok("abc.png".to_string());
        assert_eq!(give(&at(&text), None, &picture).unwrap(), Given { path: Some(at(&text)), picture: None, data: None });
        assert_eq!(give(&at(&dir), None, &picture).unwrap().path, Some(at(&dir)));
        let shown = give(&at(&seen), None, &picture).unwrap();
        assert!(shown.path.is_none() && shown.picture.as_deref() == Some("abc.png") && shown.data.is_some());
        let far = |name: String, data: String| copy_in(&dir.join("far"), &name, &data);
        let there = give(&at(&text), Some(&far), &picture).unwrap().path.unwrap();
        assert!(there.ends_with("a note.txt") && std::fs::read_to_string(&there).unwrap() == "reeds");
        for bad in ["note.txt", "/no/such/file", "/a\nb"] {
            assert!(give(bad, None, &picture).is_err(), "{bad}");
        }
        assert!(give(&at(&dir), Some(&far), &picture).is_err());
        let data = base64::engine::general_purpose::STANDARD.encode("x");
        for (name, is) in [("../../up", "-..-up"), ("..", "file"), ("", "file"), ("a/b\\c:d", "a-b-c-d"), ("bær på a\u{30a}ker.txt", "bær på a\u{30a}ker.txt"), ("a\nb\"c\u{202e}d", "a-b-c-d")] {
            let path = std::path::PathBuf::from(copy_in(&dir.join("c"), name, &data).unwrap());
            assert_eq!((path.file_name().unwrap().to_str(), path.parent().unwrap().parent()), (Some(is), Some(dir.join("c").as_path())), "{name}");
        }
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
