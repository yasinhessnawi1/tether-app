//! A transcript, read as it grows. Only read: what Claude writes there is Claude's.
//!
//! A long one opens from its end, and what came before is read when the person scrolls up to it.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::rows::{self, Row, Says, LONGEST};

/// So many messages of the person are read at first, and with each step back.
const TURNS: usize = 60;
/// The first look at the end of a transcript, and the most that is read for one step back.
const FIRST: u64 = 1024 * 1024;
const FARTHEST: u64 = 32 * 1024 * 1024;
/// The most that is read of what is new in one go.
const STEP: u64 = 8 * 1024 * 1024;
/// A line that has grown to this without an end is none.
const NO_LINE: u64 = 64 * 1024 * 1024;

/// What a look at the file has brought.
#[derive(Debug, Default, PartialEq)]
pub struct News {
    pub rows: Vec<Row>,
    /// Rows that are no longer part of the conversation, because the person went back before them.
    pub gone: Vec<String>,
    /// The file was begun anew: everything shown so far is void.
    pub anew: bool,
}

/// Where a line hangs, and what it is.
struct Link {
    parent: Option<String>,
    begins: bool,
    beside: bool,
}

#[derive(Default)]
struct Chain {
    links: HashMap<String, Link>,
    /// Lines with the rows they became, in the order they came.
    lines: Vec<(String, Vec<String>)>,
}

impl Chain {
    fn add(&mut self, line: &rows::Line) {
        self.links.insert(line.id.clone(), Link { parent: line.parent.clone(), begins: line.begins, beside: line.beside });
        self.lines.push((line.id.clone(), line.rows.iter().map(|r| r.id.clone()).collect()));
    }

    /// The person wrote on from `parent`: what hangs below it is over. Its rows are returned and forgotten.
    ///
    /// Claude may put a note of its own first where the person went back to, and hang the message on that. So other
    /// messages beside such notes are over too. The second: the line all of this hangs on, when it stands before what was read.
    fn back_to(&mut self, parent: &str, from_earlier: bool) -> (Vec<String>, Option<String>) {
        let mut notes: Vec<String> = Vec::new();
        let mut at = Some(parent.to_string());
        while let Some(link) = at.as_ref().and_then(|a| self.links.get(a).filter(|l| l.beside && !notes.contains(a))) {
            notes.extend(at.take());
            at = link.parent.clone();
        }
        // It stands before what was read: all of this came after it. The first line that was read hangs there anyway.
        let first = |n: &String| self.lines.first().is_some_and(|(id, _)| id == n);
        let unread = at.filter(|a| !self.links.contains_key(a) && !notes.last().is_some_and(first));
        if unread.is_some() && !from_earlier {
            return (Vec::new(), None);
        }
        let mut below: HashSet<String> = HashSet::new();
        for (id, _) in self.lines.iter().filter(|(id, _)| !notes.contains(id)) {
            let Some(link) = self.links.get(id) else { continue };
            let over = |up: &str| up == parent || below.contains(up) || ((link.begins || link.beside) && self.after_notes(&notes, up));
            if unread.is_some() || link.parent.as_deref().is_some_and(over) {
                below.insert(id.clone());
            }
        }
        let mut gone = Vec::new();
        self.lines.retain_mut(|(id, rows)| {
            let stays = !below.contains(id);
            if !stays {
                gone.append(rows);
            }
            stays
        });
        self.links.retain(|id, _| !below.contains(id));
        (gone, unread)
    }

    /// One of these notes hangs on `up`.
    fn after_notes(&self, notes: &[String], up: &str) -> bool {
        notes.iter().any(|n| self.links.get(n).is_some_and(|l| l.parent.as_deref() == Some(up)))
    }
}

pub struct Reader {
    pub path: PathBuf,
    /// Up to here everything was read.
    at: u64,
    /// From here on; 0 when nothing stands before it.
    start: u64,
    chain: Chain,
    /// The first line hangs here, when the person wrote it.
    hangs: Option<String>,
    pub says: Says,
    /// Complete lines that could not be read, and those that could.
    bad: usize,
    good: usize,
    /// Where the last message begins that the person has written.
    said_at: u64,
    /// Lines that are over since Tether itself took the talk back.
    over: HashSet<String>,
    /// The person wrote on from one of those: they are not over.
    again: bool,
}

/// The complete lines of `bytes`, each with its offset, and how long they are together.
pub(super) fn lines(bytes: &[u8]) -> (Vec<(usize, &[u8])>, usize) {
    let mut all = Vec::new();
    let mut from = 0;
    while let Some(n) = bytes[from..].iter().position(|b| *b == b'\n') {
        all.push((from, &bytes[from..from + n]));
        from += n + 1;
    }
    (all, from)
}

pub(super) fn part(path: &Path, from: u64, to: u64) -> std::io::Result<Vec<u8>> {
    let mut f = File::open(path)?;
    f.seek(SeekFrom::Start(from))?;
    let mut b = Vec::new();
    f.take(to.saturating_sub(from)).read_to_end(&mut b)?;
    Ok(b)
}

/// What has come since the file was so long.
pub(super) fn tail(path: &Path, from: u64) -> std::io::Result<Vec<u8>> {
    part(path, from, from + STEP)
}

/// The person began an answer with this line. Without reading the whole of it.
fn begins(line: &[u8]) -> bool {
    // Most lines are results and answers, and some of them are megabytes.
    let has = |word: &[u8]| line.windows(word.len()).any(|w| w == word);
    if !has(b"\"user\"") || has(b"\"tool_result\"") {
        return false;
    }
    serde_json::from_slice::<Value>(line).ok().and_then(|v| rows::line(&v, 64)).is_some_and(|l| l.begins)
}

/// The piece that ends at `end` and holds so many messages of the person, from the first of them on.
fn window(path: &Path, end: u64) -> std::io::Result<(u64, Vec<u8>)> {
    let mut size = FIRST;
    loop {
        let from = end.saturating_sub(size);
        let mut b = part(path, from, end)?;
        let starts: Vec<usize> = {
            let (all, _) = lines(&b);
            // The first one may have been cut.
            let skip = usize::from(from > 0);
            all.into_iter().skip(skip).filter(|(_, l)| begins(l)).map(|(at, _)| at).collect()
        };
        if from == 0 && starts.len() <= TURNS {
            return Ok((0, b));
        }
        if starts.len() >= TURNS || size >= FARTHEST {
            // One answer longer than all this: from its first whole line on.
            let cut = starts.len().checked_sub(TURNS).map(|n| starts[n]).or(starts.first().copied());
            let cut = cut.or_else(|| b.iter().position(|c| *c == b'\n').map(|n| n + 1)).unwrap_or(0);
            return Ok((from + cut as u64, b.split_off(cut)));
        }
        size *= 4;
    }
}

impl Reader {
    /// Reads the end of the transcript.
    pub fn open(path: PathBuf) -> std::io::Result<(Reader, News)> {
        let end = std::fs::metadata(&path)?.len();
        let (start, bytes) = window(&path, end)?;
        let mut r = Reader { path, at: start, start, chain: Chain::default(), hangs: None, says: Says::default(), bad: 0, good: 0, said_at: 0, over: HashSet::new(), again: false };
        let news = r.take(&bytes);
        Ok((r, news))
    }

    /// Something stands before what was read.
    pub fn earlier(&self) -> bool {
        self.start > 0
    }

    /// Nothing in this file is what a transcript was until now.
    pub fn broken(&self) -> bool {
        self.bad > self.good
    }

    fn take(&mut self, bytes: &[u8]) -> News {
        let (all, whole) = lines(bytes);
        let mut news = News::default();
        for (at, text) in all {
            if text.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            let Ok(v) = serde_json::from_slice::<Value>(text) else {
                self.bad += 1;
                continue;
            };
            self.good += 1;
            // Beside the conversation, and the newest word on it.
            if v["type"] == "permission-mode" {
                self.says.mode = v["permissionMode"].as_str().map(String::from).or(self.says.mode.take());
            }
            let Some(line) = rows::line(&v, LONGEST) else { continue };
            if self.chain.links.contains_key(&line.id) {
                continue;
            }
            if line.begins {
                self.said_at = self.at + at as u64;
            }
            if line.parent.as_ref().is_some_and(|p| self.over.contains(p)) {
                self.again |= line.begins;
                self.over.insert(line.id);
                continue;
            }
            if let (true, Some(parent)) = (line.begins, &line.parent) {
                let (gone, unread) = self.chain.back_to(parent, self.start > 0);
                self.hangs = unread.or(self.hangs.take());
                news.rows.retain(|r| !gone.contains(&r.id));
                news.gone.extend(gone);
            }
            if self.chain.lines.is_empty() {
                self.hangs = line.parent.clone().filter(|_| line.begins);
            }
            self.chain.add(&line);
            let Says { model, context, mode, branch } = line.says;
            self.says = Says { model: model.or(self.says.model.take()), context: context.or(self.says.context), mode: mode.or(self.says.mode.take()), branch: branch.or(self.says.branch.take()) };
            if line.rows.iter().any(|r| r.kind == rows::Kind::Compact) {
                self.says.context = None;
            }
            news.rows.extend(line.rows);
        }
        self.at += whole as u64;
        news
    }

    /// What was written since. A line that is not finished waits for the next look.
    pub fn more(&mut self) -> std::io::Result<News> {
        let len = std::fs::metadata(&self.path)?.len();
        if len < self.at {
            return self.anew();
        }
        if len == self.at {
            return Ok(News::default());
        }
        let mut step = STEP;
        loop {
            let bytes = part(&self.path, self.at, len.min(self.at + step))?;
            if bytes.contains(&b'\n') || self.at + step >= len {
                let news = self.take(&bytes);
                return if self.again { self.anew() } else { Ok(news) };
            }
            if step >= NO_LINE {
                self.at += step;
                self.bad += 1;
                return Ok(News::default());
            }
            step *= 2;
        }
    }

    fn anew(&mut self) -> std::io::Result<News> {
        let (new, mut news) = Reader::open(self.path.clone())?;
        *self = new;
        news.anew = true;
        Ok(news)
    }

    /// Tether took the talk back to before the message `to` when the file was `at` long. Claude writes that down with the
    /// next message, and then the file says it itself.
    pub fn leave(&mut self, to: &str, at: u64, news: &mut News) -> std::io::Result<()> {
        if self.said_at >= at || self.over.contains(to) {
            return Ok(());
        }
        if !self.chain.links.contains_key(to) && self.start > 0 {
            // All that is shown came after it.
            *news = self.anew()?;
            while !self.chain.links.contains_key(to) && self.start > 0 {
                let mut rows = self.before()?;
                rows.append(&mut news.rows);
                news.rows = rows;
            }
        }
        self.over.insert(to.into());
        for (id, rows) in &self.chain.lines {
            let up = self.chain.links.get(id).and_then(|l| l.parent.as_ref());
            if id == to || up.is_some_and(|p| self.over.contains(p)) {
                self.over.insert(id.clone());
                news.gone.extend(rows.iter().cloned());
            }
        }
        self.chain.lines.retain(|(id, _)| !self.over.contains(id));
        self.chain.links.retain(|id, _| !self.over.contains(id));
        news.rows.retain(|r| !news.gone.contains(&r.id));
        Ok(())
    }

    /// It shows less than the file says.
    pub fn left(&self, at: u64) -> bool {
        !self.over.is_empty() && self.said_at < at
    }

    /// The messages before the first one that is shown.
    pub fn before(&mut self) -> std::io::Result<Vec<Row>> {
        if self.start == 0 {
            return Ok(Vec::new());
        }
        let (start, bytes) = window(&self.path, self.start)?;
        let mut r = Reader { path: self.path.clone(), at: start, start, chain: Chain::default(), hangs: None, says: Says::default(), bad: 0, good: 0, said_at: 0, over: HashSet::new(), again: false };
        let mut news = r.take(&bytes);
        if let Some(parent) = &self.hangs {
            let (gone, _) = r.chain.back_to(parent, false);
            news.rows.retain(|x| !gone.contains(&x.id));
        }
        self.hangs = r.hangs;
        self.start = start;
        // The person may go back to one of these too.
        r.chain.lines.append(&mut self.chain.lines);
        self.chain.lines = r.chain.lines;
        self.chain.links.extend(r.chain.links);
        Ok(news.rows)
    }

    /// One row with its whole text, up to `most` bytes.
    pub fn whole(&self, id: &str, most: usize) -> std::io::Result<Option<Row>> {
        let line_id = id.split('.').next().unwrap_or(id);
        let word = format!("\"uuid\":\"{line_id}\"");
        let bytes = part(&self.path, self.start, self.at)?;
        for (_, text) in lines(&bytes).0 {
            if text.windows(word.len()).any(|w| w == word.as_bytes()) {
                let line = serde_json::from_slice::<Value>(text).ok().and_then(|v| rows::line(&v, most));
                if let Some(row) = line.filter(|l| l.id == line_id).and_then(|l| l.rows.into_iter().find(|r| r.id == id)) {
                    return Ok(Some(row));
                }
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::super::rows::Kind;
    use super::*;
    use serde_json::json;
    use std::io::Write;

    struct Made {
        dir: PathBuf,
        path: PathBuf,
    }

    impl Drop for Made {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn made(name: &str) -> Made {
        let dir = std::env::temp_dir().join(format!("tether-talk-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Made { path: dir.join("t.jsonl"), dir }
    }

    impl Made {
        fn write(&self, text: &str) {
            std::fs::OpenOptions::new().create(true).append(true).open(&self.path).unwrap().write_all(text.as_bytes()).unwrap();
        }
        fn put(&self, all: &[String]) {
            self.write(&all.iter().map(|l| format!("{l}\n")).collect::<String>());
        }
    }

    fn person(id: &str, parent: Option<&str>, text: &str) -> String {
        json!({ "type": "user", "uuid": id, "parentUuid": parent, "origin": { "kind": "human" }, "message": { "content": text } }).to_string()
    }
    fn claude(id: &str, parent: &str, text: &str) -> String {
        json!({ "type": "assistant", "uuid": id, "parentUuid": parent, "message": { "model": "m", "usage": { "input_tokens": 5 }, "content": [{ "type": "text", "text": text }] } }).to_string()
    }
    fn tool(id: &str, parent: &str, call: &str) -> String {
        json!({ "type": "assistant", "uuid": id, "parentUuid": parent, "message": { "content": [{ "type": "tool_use", "id": call, "name": "Bash", "input": {} }] } }).to_string()
    }
    fn result(id: &str, parent: &str, call: &str) -> String {
        json!({ "type": "user", "uuid": id, "parentUuid": parent, "message": { "content": [{ "type": "tool_result", "tool_use_id": call, "content": "ok" }] } }).to_string()
    }
    fn ids(rows: &[Row]) -> Vec<&str> {
        rows.iter().map(|r| r.id.as_str()).collect()
    }

    #[test]
    fn it_grows_and_a_half_line_waits() {
        let m = made("grows");
        m.put(&[person("a", None, "Hi"), json!({ "type": "mode" }).to_string()]);
        let (mut r, news) = Reader::open(m.path.clone()).unwrap();
        assert_eq!((ids(&news.rows), r.earlier()), (vec!["a"], false));
        let line = claude("b", "a", "Hello å");
        // cut in the middle of a character
        let cut = line.len() - line.bytes().rev().position(|b| b == 0xc3).unwrap();
        std::fs::OpenOptions::new().append(true).open(&m.path).unwrap().write_all(&line.as_bytes()[..cut]).unwrap();
        assert_eq!(r.more().unwrap(), News::default());
        std::fs::OpenOptions::new().append(true).open(&m.path).unwrap().write_all(&line.as_bytes()[cut..]).unwrap();
        m.write("\n");
        let news = r.more().unwrap();
        assert_eq!((ids(&news.rows), news.rows[0].text.as_str(), r.says.context), (vec!["b"], "Hello å", Some(5)));
        assert_eq!(r.more().unwrap(), News::default());
    }

    #[test]
    fn going_back_takes_away_what_came_after() {
        let m = made("back");
        m.put(&[person("a", None, "1"), claude("b", "a", "2"), person("c", Some("b"), "3"), claude("d", "c", "4")]);
        let (mut r, _) = Reader::open(m.path.clone()).unwrap();
        m.put(&[person("e", Some("b"), "3 again"), claude("f", "e", "5")]);
        let news = r.more().unwrap();
        assert_eq!((ids(&news.rows), news.gone), (vec!["e", "f"], vec!["c".to_string(), "d".into()]));
        // and all of it at once
        let (_, news) = Reader::open(m.path.clone()).unwrap();
        assert_eq!(ids(&news.rows), ["a", "b", "e", "f"]);
    }

    /// Claude's own line, like the note that a talk went back, or how long an answer took.
    fn note(id: &str, parent: &str) -> String {
        json!({ "type": "system", "subtype": "informational", "uuid": id, "parentUuid": parent, "content": "went back" }).to_string()
    }

    #[test]
    fn going_back_with_a_note_of_claude_before_the_message() {
        let m = made("back-note");
        m.put(&[person("a", None, "1"), claude("b", "a", "2"), note("n", "b"), person("c", Some("n"), "3"), claude("d", "c", "4"), note("o", "d")]);
        let (mut r, news) = Reader::open(m.path.clone()).unwrap();
        assert_eq!((ids(&news.rows), news.gone.len()), (vec!["a", "b", "n", "c", "d", "o"], 0));
        // On the note after an answer, on the answer itself, and twice from the same place.
        m.put(&[note("x", "n"), person("e", Some("x"), "3 again")]);
        let news = r.more().unwrap();
        assert_eq!((ids(&news.rows), news.gone), (vec!["x", "e"], vec!["c".to_string(), "d".into(), "o".into()]));
        m.put(&[claude("f", "e", "5"), note("y", "b"), person("g", Some("y"), "2 again")]);
        assert_eq!(r.more().unwrap().gone, ["n", "x", "e", "f"]);
        m.put(&[note("z", "b"), note("zz", "z"), person("h", Some("zz"), "and again")]);
        assert_eq!(r.more().unwrap().gone, ["y", "g"]);
        let (_, news) = Reader::open(m.path.clone()).unwrap();
        assert_eq!(ids(&news.rows), ["a", "b", "z", "zz", "h"]);
    }

    #[test]
    fn a_talk_that_tether_took_back_is_shorter_at_once() {
        let m = made("leave");
        m.put(&[person("a", None, "1"), claude("b", "a", "2"), person("c", Some("b"), "3"), claude("d", "c", "4")]);
        let long = |m: &Made| std::fs::metadata(&m.path).unwrap().len();
        let at = long(&m);
        let (mut r, _) = Reader::open(m.path.clone()).unwrap();
        let mut news = News::default();
        r.leave("c", at, &mut news).unwrap();
        assert_eq!((news.gone, r.left(at)), (vec!["c".to_string(), "d".into()], true));
        // Once is enough, and what is still written about the old part is not shown.
        let mut news = News::default();
        r.leave("c", at, &mut news).unwrap();
        assert_eq!(news, News::default());
        m.put(&[note("late", "d"), note("n", "b")]);
        assert_eq!(ids(&r.more().unwrap().rows), ["n"]);
        // Somebody opens it now.
        let (mut other, mut news) = Reader::open(m.path.clone()).unwrap();
        other.leave("c", at, &mut news).unwrap();
        assert_eq!(ids(&news.rows), ["a", "b", "n"]);
        // The next message. From then on the file says it itself.
        m.put(&[person("e", Some("n"), "3 again"), claude("f", "e", "5")]);
        let news = r.more().unwrap();
        assert_eq!((ids(&news.rows), news.gone.len(), news.anew, r.left(at)), (vec!["e", "f"], 0, false, false));
        let (mut other, mut news) = Reader::open(m.path.clone()).unwrap();
        other.leave("c", at, &mut news).unwrap();
        assert_eq!((ids(&news.rows), other.left(at)), (vec!["a", "b", "n", "e", "f"], false));
    }

    #[test]
    fn a_talk_that_went_on_as_it_was_is_shown_whole() {
        let m = made("leave-not");
        m.put(&[person("a", None, "1"), claude("b", "a", "2"), person("c", Some("b"), "3"), claude("d", "c", "4")]);
        let at = std::fs::metadata(&m.path).unwrap().len();
        let (mut r, _) = Reader::open(m.path.clone()).unwrap();
        r.leave("c", at, &mut News::default()).unwrap();
        m.put(&[person("e", Some("d"), "5")]);
        let news = r.more().unwrap();
        assert_eq!((ids(&news.rows), news.anew), (vec!["a", "b", "c", "d", "e"], true));
        let mut news = News::default();
        r.leave("c", at, &mut news).unwrap();
        assert_eq!(news, News::default());
    }

    #[test]
    fn a_talk_taken_back_to_before_the_window() {
        let m = made("leave-far");
        let all: Vec<String> = (0..80).flat_map(|n| [person(&format!("p{n}"), (n > 0).then(|| format!("c{}", n - 1)).as_deref(), "go"), claude(&format!("c{n}"), &format!("p{n}"), "ok")]).collect();
        m.put(&all);
        let at = std::fs::metadata(&m.path).unwrap().len();
        let (mut r, _) = Reader::open(m.path.clone()).unwrap();
        let mut news = News::default();
        r.leave("p2", at, &mut news).unwrap();
        assert_eq!((ids(&news.rows), news.anew, r.earlier()), (vec!["p0", "c0", "p1", "c1"], true, false));
    }

    #[test]
    fn a_note_beside_tools_takes_none_of_them_away() {
        let m = made("side-note");
        m.put(&[person("a", None, "1"), tool("t1", "a", "x"), tool("t2", "t1", "y"), result("r1", "t1", "x"), note("n", "t1"), person("c", Some("n"), "next")]);
        let (_, news) = Reader::open(m.path.clone()).unwrap();
        assert_eq!((ids(&news.rows), news.gone.len()), (vec!["a", "t1", "t2", "r1", "n", "c"], 0));
    }

    #[test]
    fn tools_that_ran_side_by_side_all_stay() {
        let m = made("side");
        m.put(&[person("a", None, "1"), tool("t1", "a", "x"), tool("t2", "t1", "y"), result("r1", "t1", "x"), result("r2", "t2", "y"), claude("b", "r1", "done"), person("c", Some("b"), "next")]);
        let (_, news) = Reader::open(m.path.clone()).unwrap();
        assert_eq!((ids(&news.rows), news.gone.len()), (vec!["a", "t1", "t2", "r1", "r2", "b", "c"], 0));
    }

    #[test]
    fn a_compacted_conversation_goes_on() {
        let m = made("compact");
        m.put(&[person("a", None, "1"), claude("b", "a", "2")]);
        m.put(&[json!({ "type": "system", "subtype": "compact_boundary", "uuid": "c", "parentUuid": null, "logicalParentUuid": "b", "compactMetadata": { "preTokens": 900, "postTokens": 30 } }).to_string()]);
        m.put(&[person("d", Some("c"), "3")]);
        let (r, news) = Reader::open(m.path.clone()).unwrap();
        assert_eq!((ids(&news.rows), r.says.context), (vec!["a", "b", "c", "d"], None));
        assert_eq!(news.rows[2].more, Some(json!({ "before": 900, "after": 30 })));
    }

    #[test]
    fn a_long_one_opens_from_its_end_and_goes_back_to_its_start() {
        let m = made("long");
        let filler = "x".repeat(20_000);
        let mut all = Vec::new();
        for n in 0..400 {
            let before = (n > 0).then(|| format!("c{}", n - 1));
            all.push(person(&format!("p{n}"), before.as_deref(), "go"));
            all.push(claude(&format!("c{n}"), &format!("p{n}"), &filler));
        }
        m.put(&all);
        assert!(std::fs::metadata(&m.path).unwrap().len() > 7_000_000);
        let (mut r, news) = Reader::open(m.path.clone()).unwrap();
        let mut seen: Vec<String> = news.rows.iter().map(|x| x.id.clone()).collect();
        assert_eq!((seen.len(), seen[0].as_str(), r.earlier()), (TURNS * 2, "p340", true));
        let mut steps = 0;
        while r.earlier() {
            let mut more: Vec<String> = r.before().unwrap().iter().map(|x| x.id.clone()).collect();
            assert!(!more.is_empty());
            more.append(&mut seen);
            seen = more;
            steps += 1;
        }
        let want: Vec<String> = (0..400).flat_map(|n| [format!("p{n}"), format!("c{n}")]).collect();
        assert_eq!((seen == want, steps), (true, 6));
        // back to a message that was read later than the end
        m.put(&[person("z", Some("c1"), "other way")]);
        assert_eq!(r.more().unwrap().gone.len(), 796);
    }

    #[test]
    fn going_back_to_before_the_window() {
        let m = made("far-back");
        let all: Vec<String> = (0..80).flat_map(|n| [person(&format!("p{n}"), (n > 0).then(|| format!("c{}", n - 1)).as_deref(), "go"), claude(&format!("c{n}"), &format!("p{n}"), "ok")]).collect();
        m.put(&all);
        let (mut r, news) = Reader::open(m.path.clone()).unwrap();
        assert_eq!((news.rows.len(), r.earlier()), (120, true));
        m.put(&[person("z", Some("c3"), "other way")]);
        assert_eq!(r.more().unwrap().gone.len(), 120);
        assert_eq!(ids(&r.before().unwrap()), ["p0", "c0", "p1", "c1", "p2", "c2", "p3", "c3"]);

        // The same with a note of Claude before the message.
        std::fs::remove_file(&m.path).unwrap();
        m.put(&all);
        let (mut r, _) = Reader::open(m.path.clone()).unwrap();
        m.put(&[note("n", "c3"), person("z", Some("n"), "other way")]);
        let news = r.more().unwrap();
        assert_eq!((ids(&news.rows), news.gone.len()), (vec!["n", "z"], 120));
        assert_eq!(ids(&r.before().unwrap()), ["p0", "c0", "p1", "c1", "p2", "c2", "p3", "c3"]);
    }

    #[test]
    fn a_file_that_begins_anew_and_one_that_is_none() {
        let m = made("anew");
        m.put(&[person("a", None, "1"), claude("b", "a", "2")]);
        let (mut r, _) = Reader::open(m.path.clone()).unwrap();
        std::fs::write(&m.path, person("z", None, "n") + "\n").unwrap();
        let news = r.more().unwrap();
        assert_eq!((ids(&news.rows), news.anew), (vec!["z"], true));
        // one bad line is left out, a file of them is no transcript
        m.write("{half\n");
        assert!(r.more().unwrap().rows.is_empty() && !r.broken());
        m.write("nonsense\n\u{0}\u{1}\n");
        assert!(r.more().unwrap().rows.is_empty() && r.broken());
        std::fs::remove_file(&m.path).unwrap();
        assert!(r.more().is_err());
    }

    #[test]
    fn a_cut_text_can_be_had_whole() {
        let m = made("whole");
        let long = "word ".repeat(30_000);
        m.put(&[person("a", None, &long), claude("b", "a", "ok")]);
        let (r, news) = Reader::open(m.path.clone()).unwrap();
        assert_eq!((news.rows[0].kind, news.rows[0].whole), (Kind::Person, long.len()));
        assert_eq!(r.whole("a", 10_000_000).unwrap().unwrap().text, long);
        assert!(r.whole("nobody", 1000).unwrap().is_none());
    }
}
