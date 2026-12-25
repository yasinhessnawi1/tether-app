//! What Claude remembers: the notes it keeps per project, and how they point at each other.
//! Only read here. A note is changed by the person, in the editor.

use std::collections::BTreeSet;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;

const INDEX: &str = "MEMORY.md";
/// Notes are short. Of a longer one, this much is read.
const MOST: u64 = 256 * 1024;

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    /// As others point at it.
    pub name: String,
    pub path: String,
    pub about: String,
    pub kind: String,
    /// Names it points at, also of notes that are not written yet.
    pub links: Vec<String>,
    /// Named in the project's index, which Claude reads at every start.
    pub indexed: bool,
    /// Milliseconds since 1970.
    pub made: u64,
    pub changed: u64,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub name: String,
    pub notes: Vec<Note>,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Mind {
    pub account: String,
    pub projects: Vec<Project>,
}

fn millis(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn read(path: &Path) -> Option<String> {
    use std::io::Read;
    // A pipe would never end.
    if !std::fs::metadata(path).ok()?.is_file() {
        return None;
    }
    let mut out = Vec::new();
    std::fs::File::open(path).ok()?.take(MOST).read_to_end(&mut out).ok()?;
    Some(String::from_utf8_lossy(&out).into_owned())
}

/// The value of `key` in the lines between the two "---", at any depth.
fn field(head: &str, key: &str) -> Option<String> {
    let v = head.lines().find_map(|l| l.trim_start().strip_prefix(key)?.strip_prefix(':'))?.trim();
    let bare = ['"', '\''].iter().find_map(|q| v.strip_prefix(*q)?.strip_suffix(*q));
    Some(bare.map_or_else(|| v.to_string(), |b| b.replace("\\\"", "\""))).filter(|v| !v.is_empty())
}

/// `[[name]]`, `[[name|shown]]` and `[[name#part]]`, each once.
fn links(text: &str) -> Vec<String> {
    let mut seen = BTreeSet::new();
    text.split("[[")
        .skip(1)
        .filter_map(|rest| rest.split_once("]]"))
        .map(|(inner, _)| inner.split(['|', '#']).next().unwrap_or_default().trim())
        .filter(|n| !n.is_empty() && n.len() <= 200 && !n.contains(['\n', '[']))
        .filter(|n| seen.insert(n.to_string()))
        .map(String::from)
        .collect()
}

fn note(path: &Path, index: &str) -> Option<Note> {
    let text = read(path)?;
    let text = text.replace("\r\n", "\n");
    let (head, body) = text.strip_prefix("---\n").and_then(|t| t.split_once("\n---")).unwrap_or(("", &text));
    let file = path.file_name()?.to_string_lossy().into_owned();
    let stem = path.file_stem()?.to_string_lossy().into_owned();
    let meta = std::fs::metadata(path).ok()?;
    let changed = meta.modified().map_or(0, millis);
    Some(Note {
        name: field(head, "name").unwrap_or_else(|| stem.clone()),
        path: path.to_string_lossy().into_owned(),
        about: field(head, "description").unwrap_or_else(|| body.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default().chars().take(300).collect()),
        kind: field(head, "type").unwrap_or_default(),
        links: links(&text).into_iter().filter(|l| *l != stem).collect(),
        indexed: index.contains(&format!("({file})")) || index.contains(&format!("(./{file})")) || index.contains(&format!("[[{stem}]]")),
        // A copy has a new birthday but keeps when it was changed.
        made: meta.created().map_or(changed, millis).min(changed),
        changed,
    })
}

/// The notes under one account's folder; projects without any are left out.
fn of(dir: &Path, home: &str) -> Vec<Project> {
    let list = |d: &Path| std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).collect::<Vec<_>>();
    let home = crate::sessions::encode_cwd(home);
    let persona = crate::persona::Home::now();
    let mut out: Vec<Project> = list(&dir.join("projects"))
        .into_iter()
        .filter_map(|p| {
            let memory = p.join("memory");
            let index = read(&memory.join(INDEX)).unwrap_or_default();
            let mut notes: Vec<Note> = list(&memory)
                .iter()
                .filter(|f| f.extension().is_some_and(|e| e == "md") && f.file_name().is_some_and(|n| n != INDEX))
                .filter_map(|f| note(f, &index))
                .collect();
            notes.sort_by(|a, b| (a.made, &a.path).cmp(&(b.made, &b.path)));
            let folder = p.file_name()?.to_string_lossy().into_owned();
            if persona.has_project(&folder) {
                return None;
            }
            let name = match folder.strip_prefix(&home) {
                Some("") => "~",
                Some(rest) if rest.starts_with('-') => &rest[1..],
                _ => &folder,
            };
            (!notes.is_empty()).then(|| Project { name: name.to_string(), notes })
        })
        .collect();
    out.sort_by(|a, b| b.notes.len().cmp(&a.notes.len()).then_with(|| a.name.cmp(&b.name)));
    out
}

/// Every account on this computer that remembers something, the one with the most first.
pub fn all() -> Vec<Mind> {
    let home = crate::util::home();
    let mut out: Vec<Mind> = crate::profiles::profile_dirs("local")
        .unwrap_or_default()
        .into_iter()
        .map(|p| Mind { projects: of(Path::new(&p.dir), &home), account: p.name })
        .filter(|m| !m.projects.is_empty())
        .collect();
    out.sort_by_key(|m| std::cmp::Reverse(m.projects.iter().map(|p| p.notes.len()).sum::<usize>()));
    out
}

#[cfg(feature = "gui")]
#[tauri::command]
pub async fn mind_map() -> Result<Vec<Mind>, String> {
    tauri::async_runtime::spawn_blocking(all).await.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_are_read_with_what_they_point_at() {
        let dir = std::env::temp_dir().join(format!("tether-mind-{}", std::process::id()));
        let at = |p: &str, text: &str| {
            let f = dir.join("projects").join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, text).unwrap();
        };
        at("-home-me-shop/memory/MEMORY.md", "- [Tax](tax.md) — how\n");
        at("-home-me-shop/memory/tax.md", "---\nname: tax-rules\ndescription: \"Says \\\"25 %\\\": always\"\nmetadata:\n  type: feedback\n---\n\nSee [[prices]], [[prices|them]], [[later#x]] and [[tax]].\n");
        at("-home-me-shop/memory/prices.md", "\nPlain words.\nMore.");
        at("-home-me-shop/memory/notes.txt", "no");
        at("-home-me/memory/a.md", "x");
        at("-home-me-empty/memory/MEMORY.md", "nothing");
        at("-home-melon/memory/a.md", "x");
        let got = of(&dir, "/home/me");
        assert_eq!(got.iter().map(|p| (p.name.as_str(), p.notes.len())).collect::<Vec<_>>(), [("shop", 2), ("-home-melon", 1), ("~", 1)]);
        let find = |n: &str| got[0].notes.iter().find(|x| x.name == n).unwrap();
        let tax = find("tax-rules");
        assert_eq!((tax.about.as_str(), tax.kind.as_str(), tax.indexed), ("Says \"25 %\": always", "feedback", true));
        assert_eq!(tax.links, ["prices", "later"]);
        assert!(tax.made > 0 && tax.made <= tax.changed);
        let prices = find("prices");
        assert_eq!((prices.about.as_str(), prices.kind.as_str(), prices.indexed), ("Plain words.", "", false));
        assert!(of(&dir.join("none"), "/home/me").is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn mind_leaves_it_out() {
        let _g = crate::machines::tests::config_env_lock();
        let dir = crate::machines::tests::temp_dir("mind-persona");
        let own = crate::sessions::encode_cwd(&crate::os::Text::text(&crate::persona::home_dir()));
        for folder in [own.as_str(), "-home-me-shop"] {
            let memory = dir.join("projects").join(folder).join("memory");
            std::fs::create_dir_all(&memory).unwrap();
            std::fs::write(memory.join("a.md"), "x").unwrap();
        }
        assert_eq!(of(&dir, "/home/me").iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["shop"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn odd_brackets_are_no_links() {
        assert!(links("[[]] [[ ]] [[a\nb]] [[open").is_empty());
        assert_eq!(links("[[a]][[b]] if [[ -f x ]]"), ["a", "b", "-f x"]);
    }
}
