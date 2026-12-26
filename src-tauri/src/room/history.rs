//! What was said in each room: a file for each, one message a line, the newest last.
//!
//! A line is added in one piece or taken back, so a full disk costs the newest message its place here
//! and nothing that was there before. A line that cannot be read, because somebody changed the file, is
//! left out and counted. The name of a file is the number of its room, never a name that somebody chose.

use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::Said;

/// So many messages of one room stay.
pub const KEPT: usize = 5000;
/// So many more before the file is written anew.
const SLACK: usize = 250;
/// The most that the window gets at once.
const PAGE: usize = 200;

/// Which part of a room's history is wanted: the newest, or what lies before or after a message.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Part {
    pub before: Option<u64>,
    pub after: Option<u64>,
    /// Only messages with this in their text or a name.
    pub find: String,
}

#[derive(Debug, Default, PartialEq, Serialize)]
pub struct Page {
    /// Oldest first.
    pub said: Vec<Said>,
    /// There is more on the side that was asked for.
    pub more: bool,
    /// Lines that could not be read.
    pub broken: usize,
}

/// Without a folder it is kept for as long as this Tether runs.
#[derive(Default)]
pub struct History {
    dir: Option<PathBuf>,
    here: BTreeMap<u32, Vec<Said>>,
}

fn lines(said: &[Said]) -> Vec<u8> {
    let mut out = Vec::new();
    for s in said {
        if serde_json::to_writer(&mut out, s).is_ok() {
            out.push(b'\n');
        }
    }
    out
}

fn append(file: &Path, line: &[u8]) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut f = options.open(file)?;
    let end = f.seek(SeekFrom::End(0))?;
    let mut out = Vec::with_capacity(line.len() + 1);
    if end > 0 {
        // One that broke off before must not take this one with it.
        let mut last = [0];
        f.seek(SeekFrom::End(-1))?;
        f.read_exact(&mut last)?;
        if last[0] != b'\n' {
            out.push(b'\n');
        }
    }
    out.extend_from_slice(line);
    let done = f.write_all(&out);
    if done.is_err() {
        let _ = f.set_len(end);
    }
    done
}

impl History {
    pub fn at(dir: PathBuf) -> History {
        History { dir: Some(dir), here: BTreeMap::new() }
    }

    fn file(&self, room: u32) -> Option<PathBuf> {
        self.dir.as_ref().map(|d| d.join(format!("{room}.jsonl")))
    }

    /// The highest number that a file here has: a new room never gets the messages of an old one.
    pub fn last_room(&self) -> u32 {
        let all = self.dir.iter().filter_map(|d| std::fs::read_dir(d).ok()).flatten().flatten();
        all.filter_map(|f| f.file_name().to_str()?.strip_suffix(".jsonl")?.parse().ok()).max().unwrap_or(0)
    }

    /// `count`: how many are there. Returns how many are there then.
    pub fn add(&mut self, room: u32, said: &Said, count: usize) -> Result<usize, String> {
        let Some(file) = self.file(room) else {
            let all = self.here.entry(room).or_default();
            all.push(said.clone());
            let over = all.len().saturating_sub(KEPT);
            all.drain(..over);
            return Ok(all.len());
        };
        if let Some(dir) = &self.dir {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        append(&file, &lines(std::slice::from_ref(said))).map_err(|e| format!("{}: {e}", file.display()))?;
        if count < KEPT + SLACK {
            return Ok(count + 1);
        }
        let (all, _) = self.all(room);
        let last = &all[all.len().saturating_sub(KEPT)..];
        crate::peer::store::write_private(&file, &lines(last))?;
        Ok(last.len())
    }

    /// Puts these in the place of what is there.
    pub fn replace(&mut self, room: u32, said: Vec<Said>) -> Result<(), String> {
        match self.file(room) {
            Some(file) => crate::peer::store::write_private(&file, &lines(&said)),
            None => {
                self.here.insert(room, said);
                Ok(())
            }
        }
    }

    pub fn remove(&mut self, room: u32) -> Result<(), String> {
        self.here.remove(&room);
        match self.file(room).map(|f| (std::fs::remove_file(&f), f)) {
            Some((Err(e), f)) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{}: {e}", f.display())),
            _ => Ok(()),
        }
    }

    /// All that can be read, and how many lines cannot.
    pub fn all(&self, room: u32) -> (Vec<Said>, usize) {
        let Some(file) = self.file(room) else { return (self.here.get(&room).cloned().unwrap_or_default(), 0) };
        let bytes = std::fs::read(file).unwrap_or_default();
        let mut broken = 0;
        let mut all: Vec<Said> = Vec::new();
        for line in bytes.split(|b| *b == b'\n').filter(|l| !l.trim_ascii().is_empty()) {
            match serde_json::from_slice(line) {
                Ok(said) => all.push(said),
                Err(_) => broken += 1,
            }
        }
        (all, broken)
    }

    pub fn page(&self, room: u32, part: &Part) -> Page {
        let (all, broken) = self.all(room);
        let all = &all[all.len().saturating_sub(KEPT)..];
        let find = part.find.trim().to_lowercase();
        let has = |t: &str| t.to_lowercase().contains(&find);
        let mut said: Vec<Said> = all
            .iter()
            .filter(|s| part.before.is_none_or(|n| s.n < n) && part.after.is_none_or(|n| s.n > n))
            .filter(|s| find.is_empty() || has(&s.text) || s.from.as_deref().is_some_and(has) || s.to.as_deref().is_some_and(has))
            .cloned()
            .collect();
        let over = said.len().saturating_sub(PAGE);
        if part.after.is_some() {
            said.truncate(PAGE);
        } else {
            said.drain(..over);
        }
        Page { said, more: over > 0, broken }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(n: u64, text: &str) -> Said {
        Said { n, from: Some("Shop".into()), text: text.into(), at: n, ..Said::default() }
    }

    fn place(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tether-history-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn it_is_read_page_by_page() {
        let dir = place("pages");
        for mut h in [History::default(), History::at(dir.clone())] {
            let mut count = 0;
            for n in 1..=450 {
                count = h.add(3, &said(n, if n % 100 == 0 { "a Round one" } else { "x\ny" }), count).unwrap();
            }
            assert_eq!(count, 450);
            let ns = |p: &Page| (p.said[0].n, p.said[p.said.len() - 1].n, p.more);
            assert_eq!(ns(&h.page(3, &Part::default())), (251, 450, true));
            assert_eq!(ns(&h.page(3, &Part { before: Some(251), ..Part::default() })), (51, 250, true));
            assert_eq!(ns(&h.page(3, &Part { before: Some(51), ..Part::default() })), (1, 50, false));
            assert_eq!(ns(&h.page(3, &Part { after: Some(448), ..Part::default() })), (449, 450, false));
            let found = h.page(3, &Part { find: " rOund ".into(), ..Part::default() });
            assert_eq!(found.said.iter().map(|s| s.n).collect::<Vec<_>>(), [100, 200, 300, 400]);
            assert_eq!(h.page(3, &Part { find: "SHOP".into(), ..Part::default() }).said.len(), 200);
            assert_eq!(h.page(4, &Part::default()), Page::default());
            h.remove(3).unwrap();
            h.remove(3).unwrap();
            assert_eq!(h.page(3, &Part::default()), Page::default());
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_line_that_somebody_broke_costs_only_itself() {
        let dir = place("broken");
        let mut h = History::at(dir.clone());
        h.add(0, &said(1, "one"), 0).unwrap();
        h.add(0, &said(2, "two"), 1).unwrap();
        let file = dir.join("0.jsonl");
        let had = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, format!("{}\nnonsense\n\u{fffd}\n{{\"n\":7", had.trim_end())).unwrap();
        h.add(0, &said(3, "three"), 2).unwrap();
        let page = h.page(0, &Part::default());
        assert_eq!((page.said.iter().map(|s| s.n).collect::<Vec<_>>(), page.broken), (vec![1, 2, 3], 3));
        assert_eq!(h.last_room(), 0);
        std::fs::write(dir.join("17.jsonl"), "").unwrap();
        std::fs::write(dir.join("notes.txt"), "").unwrap();
        assert_eq!(h.last_room(), 17);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_oldest_go() {
        let dir = place("oldest");
        let mut h = History::at(dir.clone());
        let many: Vec<Said> = (1..=(KEPT + SLACK) as u64).map(|n| said(n, "x")).collect();
        h.replace(1, many).unwrap();
        let count = h.add(1, &said(9999, "new"), KEPT + SLACK).unwrap();
        let (all, _) = h.all(1);
        assert_eq!((count, all.len(), all[0].n, all[KEPT - 1].n), (KEPT, KEPT, SLACK as u64 + 2, 9999));
        let _ = std::fs::remove_dir_all(dir);
    }
}
