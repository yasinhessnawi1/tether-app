//! What the address of files (`asset:`) answers. The viewer of the app's own page gets pictures, films
//! and documents from it, in parts where it asks for parts. No other web view gets a file.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};

/// The most that goes out in one part.
const PART: u64 = 1000 * 1024;
/// So much of a file tells its kind.
const START: u64 = 8192;
/// Of Tether's own files these are the person's: what they gave to a session.
const GIVEN: [&str; 2] = ["pictures", "files"];

#[derive(Debug, Default)]
pub struct Answer {
    pub status: u16,
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
}

fn only(status: u16) -> Answer {
    Answer { status, ..Answer::default() }
}

/// The file the path of an address names: without the first `/`, percent signs decoded.
pub fn named(path: &str) -> Option<String> {
    let mut rest = path.strip_prefix('/')?.as_bytes();
    let mut out = Vec::with_capacity(rest.len());
    let hex = |c: u8| (c as char).to_digit(16);
    while let [first, tail @ ..] = rest {
        if *first != b'%' {
            out.push(*first);
            rest = tail;
            continue;
        }
        let [a, b, after @ ..] = tail else { return None };
        out.push((hex(*a)? * 16 + hex(*b)?) as u8);
        rest = after;
    }
    String::from_utf8(out).ok()
}

/// Whether a file is one of Tether's own, whatever name leads to it: settings, keys, the persona.
pub fn is_own(path: &Path, own: &Path) -> bool {
    let (Ok(path), Ok(own)) = (path.canonicalize(), own.canonicalize()) else { return false };
    let Ok(rest) = path.strip_prefix(&own) else { return false };
    !matches!(rest.components().next(), Some(Component::Normal(first)) if rest.components().count() > 1 && GIVEN.iter().any(|g| first == *g))
}

/// The first and the last byte that `range` asks for. None: all of it, also for several parts at once,
/// which no viewer asks for. An error: there is nothing there.
fn part(range: &str, len: u64) -> Result<Option<(u64, u64)>, ()> {
    let Some(range) = range.trim().strip_prefix("bytes=").filter(|r| !r.contains(',')) else { return Ok(None) };
    let (from, to) = range.trim().split_once('-').ok_or(())?;
    let number = |t: &str| t.trim().parse::<u64>().map_err(drop);
    let (from, to) = match (from.trim(), to.trim()) {
        ("", last) => (len.saturating_sub(number(last)?), len.saturating_sub(1)),
        (from, "") => (number(from)?, len.saturating_sub(1)),
        (from, to) => (number(from)?, number(to)?.min(len.saturating_sub(1))),
    };
    if from >= len || to < from {
        return Err(());
    }
    Ok(Some((from, to.min(from + PART - 1))))
}

/// `page`: the origin of the app's own page, when it is the one that asks. `kind` names the kind of a file
/// by its start and its name.
pub fn answer(path: &str, head: bool, range: Option<&str>, page: Option<&str>, allowed: impl Fn(&Path) -> bool, kind: impl Fn(&[u8], &str) -> String) -> Answer {
    let Some(page) = page else { return only(403) };
    let mut out = from_disk(path, head, range, allowed, kind).unwrap_or_else(|e| {
        only(match e.kind() {
            std::io::ErrorKind::NotFound => 404,
            std::io::ErrorKind::PermissionDenied => 403,
            _ => 500,
        })
    });
    // The page is not at home at this address, and reads documents from it.
    out.headers.push(("access-control-allow-origin", page.to_string()));
    out
}

fn from_disk(path: &str, head: bool, range: Option<&str>, allowed: impl Fn(&Path) -> bool, kind: impl Fn(&[u8], &str) -> String) -> std::io::Result<Answer> {
    let Some(name) = named(path) else { return Ok(only(403)) };
    let file = PathBuf::from(&name);
    if file.components().any(|c| c == Component::ParentDir) || !allowed(&file) {
        return Ok(only(403));
    }
    // A pipe would never answer.
    if !std::fs::metadata(&file)?.is_file() {
        return Ok(only(404));
    }
    let mut file = File::open(&file)?;
    let len = file.metadata()?.len();
    let mut start = Vec::new();
    (&mut file).take(START).read_to_end(&mut start)?;
    let mut headers = vec![("content-type", kind(&start, &name))];
    let found = match range.map(|r| part(r, len)) {
        Some(Err(())) => return Ok(Answer { status: 416, headers: vec![("content-range", format!("bytes */{len}"))], body: Vec::new() }),
        Some(Ok(part)) => {
            headers.push(("accept-ranges", "bytes".into()));
            headers.push(("access-control-expose-headers", "content-range".into()));
            part
        }
        None => None,
    };
    let mut body = Vec::new();
    let Some((from, to)) = found else {
        headers.push(("content-length", len.to_string()));
        if !head {
            file.rewind()?;
            file.read_to_end(&mut body)?;
        }
        return Ok(Answer { status: 200, headers, body });
    };
    file.seek(SeekFrom::Start(from))?;
    file.take(to + 1 - from).read_to_end(&mut body)?;
    headers.push(("content-range", format!("bytes {from}-{to}/{len}")));
    headers.push(("content-length", (to + 1 - from).to_string()));
    Ok(Answer { status: 206, headers, body })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: Option<&str> = Some("tauri://localhost");

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tether-served-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn address(path: &Path) -> String {
        path.to_str().unwrap().bytes().fold("/".to_string(), |all, b| all + &format!("%{b:02X}"))
    }

    fn ask(path: &Path, range: Option<&str>, page: Option<&str>) -> Answer {
        answer(&address(path), false, range, page, |_| true, |start, _| format!("kind/{}", start.len()))
    }

    fn head<'a>(a: &'a Answer, name: &str) -> Option<&'a str> {
        a.headers.iter().find(|h| h.0 == name).map(|h| h.1.as_str())
    }

    #[test]
    fn only_the_apps_own_page_gets_a_file() {
        let dir = folder("page");
        let file = dir.join("a plan \u{e6} 100%.txt");
        std::fs::write(&file, "beans").unwrap();
        let a = ask(&file, None, PAGE);
        assert_eq!((a.status, a.body.as_slice(), head(&a, "content-type"), head(&a, "content-length"), head(&a, "access-control-allow-origin")), (200, &b"beans"[..], Some("kind/5"), Some("5"), PAGE));
        for range in [None, Some("bytes=0-1")] {
            let other = ask(&file, range, None);
            assert!(other.status == 403 && other.body.is_empty() && other.headers.is_empty(), "{other:?}");
        }
        assert_eq!(ask(&dir.join("gone.txt"), None, PAGE).status, 404);
        assert_eq!(ask(&dir, None, PAGE).status, 404);
        assert_eq!(ask(&dir.join("x/../a plan \u{e6} 100%.txt"), None, PAGE).status, 403);
        let closed = answer(&address(&file), false, None, PAGE, |_| false, |_, _| String::new());
        assert!(closed.status == 403 && closed.body.is_empty());
        let about = answer(&address(&file), true, None, PAGE, |_| true, |_, _| String::new());
        assert_eq!((about.status, about.body.len(), head(&about, "content-length")), (200, 0, Some("5")));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_film_comes_in_parts() {
        let dir = folder("parts");
        let file = dir.join("film.mp4");
        // Larger than what fits in memory at once: only the asked part is read.
        let len = 6_000_000_000u64;
        let f = File::create(&file).unwrap();
        #[cfg(unix)]
        f.set_len(len).unwrap();
        #[cfg(not(unix))]
        let len = { f.set_len(3_000_000).unwrap(); let _ = len; 3_000_000u64 };
        drop(f);
        let of = |range: &str| {
            let a = ask(&file, Some(range), PAGE);
            (a.status, a.body.len() as u64, head(&a, "content-range").unwrap_or_default().to_string())
        };
        assert_eq!(of("bytes=0-1"), (206, 2, format!("bytes 0-1/{len}")));
        assert_eq!(of("bytes=0-"), (206, PART, format!("bytes 0-{}/{len}", PART - 1)));
        assert_eq!(of(&format!("bytes=0-{}", len - 1)), (206, PART, format!("bytes 0-{}/{len}", PART - 1)));
        assert_eq!(of("bytes=-3"), (206, 3, format!("bytes {}-{}/{len}", len - 3, len - 1)));
        assert_eq!(of(&format!("bytes={}-{}", len - 2, len + 9)), (206, 2, format!("bytes {}-{}/{len}", len - 2, len - 1)));
        for none in [format!("bytes={len}-"), "bytes=5-2".into(), "bytes=x".into(), "bytes=-0".into()] {
            assert_eq!(of(&none), (416, 0, format!("bytes */{len}")), "{none}");
        }
        let a = ask(&file, Some("bytes=5-6"), PAGE);
        assert_eq!((head(&a, "accept-ranges"), head(&a, "access-control-expose-headers"), head(&a, "content-length"), head(&a, "content-type")), (Some("bytes"), Some("content-range"), Some("2"), Some("kind/8192")));
        std::fs::write(&file, "0123456789").unwrap();
        assert_eq!(ask(&file, Some("bytes=3-5"), PAGE).body, b"345");
        assert_eq!(ask(&file, Some("bytes=-20"), PAGE).body, b"0123456789");
        // Several at once: all of it, which is a right answer to that too.
        assert_eq!((ask(&file, Some("bytes=0-1,4-5"), PAGE).status, ask(&file, Some("bytes=0-1,4-5"), PAGE).body.len()), (200, 10));
        std::fs::write(&file, "").unwrap();
        assert_eq!((ask(&file, None, PAGE).status, ask(&file, Some("bytes=0-"), PAGE).status), (200, 416));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn tethers_own_files_are_told_by_where_they_lie() {
        let dir = folder("own");
        let own = dir.join("tether");
        for f in ["tether/a.json", "tether/persona/home/b.md", "tether/pictures/c.png", "tether/files/1/d.txt", "tether/new/e.txt", "tethered/f.txt"] {
            std::fs::create_dir_all(dir.join(f).parent().unwrap()).unwrap();
            std::fs::write(dir.join(f), "x").unwrap();
        }
        for (f, is) in [("tether/a.json", true), ("tether/persona/home/b.md", true), ("tether/new/e.txt", true), ("tether/pictures", true), ("tether", true), ("tether/pictures/c.png", false), ("tether/files/1/d.txt", false), ("tethered/f.txt", false), ("gone", false)] {
            assert_eq!(is_own(&dir.join(f), &own), is, "{f}");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(own.join("a.json"), dir.join("link.txt")).unwrap();
            assert!(is_own(&dir.join("link.txt"), &own));
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
