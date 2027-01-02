//! Pictures that the person shows to a persona. They lie beside its talk, under names that nobody else
//! chose, and a persona sees only those in its own talk: it has no way to any other file.

use std::io::{ErrorKind, Read};
use std::path::Path;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde::Serialize;

use super::talk::{Part, Turn};
use crate::peer::store::write_private;
use crate::talk::lists;

const DIR: &str = "pictures";
/// In the answer to a tool: a picture, which Claude gets as one.
pub const IN_ANSWER: &str = "picture";
/// In bytes. The page makes a larger one smaller, and the way to the persona's tools takes no more.
pub const MOST: usize = 1_200_000;
/// Of a file before the page has made it smaller.
const FILE: u64 = 10 * 1024 * 1024;
/// More than fits into a message.
const TEXT: usize = 256 * 1024;
const ID: usize = 24;
const KINDS: [(&str, &str); 4] = [("png", "image/png"), ("jpg", "image/jpeg"), ("gif", "image/gif"), ("webp", "image/webp")];

/// Its kind, when Tether gave this name.
fn kind(name: &str) -> Option<&'static str> {
    let (id, end) = name.split_once('.')?;
    let ours = id.len() == ID && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    KINDS.iter().find(|k| ours && k.0 == end).map(|k| k.1)
}

/// What it is called before the persona.
pub fn called(name: &str) -> String {
    format!("i-{}", name.get(..8).unwrap_or(name))
}

/// Keeps one. `data`: as the page has it. Its name.
pub fn keep(dir: &Path, data: &str) -> Result<String, String> {
    let (bytes, kind) = lists::picture_of(data, MOST)?;
    let name = format!("{}.{kind}", &crate::ask::new_key()[..ID]);
    write_private(&dir.join(DIR).join(&name), &bytes)?;
    Ok(name)
}

/// What it shows, and its kind.
pub fn show(dir: &Path, name: &str) -> Result<(String, &'static str), String> {
    let kind = kind(name).ok_or("This is no picture of Tether.")?;
    let bytes = std::fs::read(dir.join(DIR).join(name)).map_err(|_| "This picture is not there any more.")?;
    Ok((STANDARD.encode(bytes), kind))
}

pub fn names(parts: &[Part]) -> Vec<String> {
    parts.iter().filter_map(|p| if let Part::Picture(n) = p { Some(n.clone()) } else { None }).collect()
}

/// Of the turns of one talk: the one that is called so.
pub fn find<'a>(mut turns: impl Iterator<Item = &'a Turn>, called_so: &str) -> Option<(String, u64)> {
    turns.find_map(|t| Some((names(&t.parts).into_iter().find(|n| called(n) == called_so)?, t.at)))
}

pub fn remove(dir: &Path, names: &[String]) -> Result<(), String> {
    for name in names.iter().filter(|n| kind(n).is_some()) {
        match std::fs::remove_file(dir.join(DIR).join(name)) {
            Err(e) if e.kind() != ErrorKind::NotFound => return Err(format!("A picture of this message is still there: {e}")),
            _ => {}
        }
    }
    Ok(())
}

/// A file that the person gives: what it shows, or what it says.
#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Given {
    Picture(String),
    Text(String),
}

pub fn give(path: &Path) -> Result<Given, String> {
    const NOT: &str = "It can look at pictures (PNG, JPEG, GIF, WebP) and read text files. This is something else.";
    let about = std::fs::metadata(path).map_err(|_| "This file cannot be read.")?;
    // Anything else could have no end.
    if !about.is_file() {
        return Err(NOT.into());
    }
    if about.len() > FILE {
        return Err("This file is larger than 10 MB.".into());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path).and_then(|f| f.take(FILE + 1).read_to_end(&mut bytes)).map_err(|_| "This file cannot be read.")?;
    let data = STANDARD.encode(&bytes);
    if lists::picture_of(&data, FILE as usize).is_ok() {
        return Ok(Given::Picture(data));
    }
    let text = String::from_utf8(bytes).ok().filter(|t| !t.contains('\0')).ok_or(NOT)?;
    if text.len() > TEXT {
        return Err("This text is too long for a message.".into());
    }
    Ok(Given::Text(text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machines::tests::temp_dir;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nbeds";

    #[test]
    fn one_is_kept_shown_and_taken_away() {
        let dir = temp_dir("persona-pictures");
        let name = keep(&dir, &STANDARD.encode(PNG)).unwrap();
        assert_eq!(show(&dir, &name).unwrap(), (STANDARD.encode(PNG), "image/png"));
        assert!(called(&name).len() == 10 && name.starts_with(&called(&name)[2..]));
        assert!(keep(&dir, &STANDARD.encode("words")).is_err() && keep(&dir, "?").is_err());
        let mut large = PNG.to_vec();
        large.resize(MOST + 1, 0);
        assert!(keep(&dir, &STANDARD.encode(&large)).unwrap_err().contains("larger"));
        // Nothing but a picture of its own, whatever a name says.
        std::fs::write(dir.join("secret.png"), PNG).unwrap();
        for no in ["../secret.png", "secret.png", "", "a", "0123456789abcdef01234567.txt", "0123456789abcdef01234567/../../secret.png"] {
            assert!(show(&dir, no).is_err(), "{no}");
            remove(&dir, &[no.into()]).unwrap();
        }
        assert!(dir.join("secret.png").exists());
        remove(&dir, &[name.clone(), name.clone()]).unwrap();
        assert!(show(&dir, &name).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_is_a_picture_or_a_text() {
        let dir = temp_dir("persona-given");
        let put = |name: &str, what: &[u8]| {
            std::fs::write(dir.join(name), what).unwrap();
            give(&dir.join(name))
        };
        assert_eq!(put("a.txt", PNG), Ok(Given::Picture(STANDARD.encode(PNG))));
        assert_eq!(put("b.png", "Æ: water\n".as_bytes()), Ok(Given::Text("Æ: water\n".into())));
        assert!(put("c.pdf", b"%PDF-1.7\n\xff\xfe\0").unwrap_err().contains("something else"));
        assert!(put("d.txt", &vec![b'a'; TEXT + 1]).unwrap_err().contains("too long"));
        assert!(give(&dir).is_err() && give(&dir.join("none")).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
