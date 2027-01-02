//! What the person has forgotten: a message with its answer, or a note. First it is written down that
//! something was forgotten, without a word of it. Everything that holds words of the talk goes by that:
//! the talk, the memory, the list, the notes and what a keeper left. So nothing brings them back, whether that is another
//! Tether that still has them, an older one, or a copy that was put back.

use std::collections::{BTreeMap, HashSet};
use std::io::ErrorKind::NotFound;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use super::awake::transcript;
use super::list::{self, Ours};
use super::notes::{self, Notes};
use super::passed;
use super::speak::{has_key, mark, name};
use super::tab::Account;
use super::talk::{Part, Turn};
use super::{lock, pictures, said, Id, Personas};
use crate::shelf;

pub(super) const FILE: &str = "forgotten.jsonl";
/// Of a message in the list of the page, in characters.
const SHORT: usize = 280;
/// Of an answer there. It is a line that opens, so nearly all of them are whole.
const WHOLE: usize = 8000;
/// Another program may hold a file for a moment. So often it is tried again, and so long apart.
const TRIES: usize = 3;
const APART: Duration = Duration::from_millis(20);
/// A file that is being written is not older than this.
const WRITTEN: Duration = Duration::from_secs(60);

/// One line of the file. It has names and times, and no words.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Line {
    at: u64,
    /// As `speak::name` has it. It is made with a secret of this computer.
    #[serde(skip_serializing_if = "Option::is_none")]
    turn: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
    /// Items that were put on the list with it: the id, and since when.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    items: Vec<(String, u64)>,
    /// When the note at the end of its talk was written.
    #[serde(skip_serializing_if = "Option::is_none")]
    closing: Option<u64>,
}

#[derive(Debug, Default)]
pub struct Forgotten {
    pub turns: HashSet<String>,
    pub notes: HashSet<String>,
    pub items: HashSet<(String, u64)>,
    pub closing: HashSet<u64>,
    /// It rises when something new was forgotten. Whoever goes by this compares it with the one they know.
    pub generation: usize,
    /// A mark for each line of the file, made over that line and the mark before. So one of them stands for all
    /// lines up to it, in their order.
    pub marks: Vec<String>,
}

impl Forgotten {
    /// While Tether runs it only grows, whatever becomes of the file.
    fn after(mut self, had: Option<&Forgotten>) -> Forgotten {
        let all = |f: &Forgotten| f.turns.len() + f.notes.len() + f.items.len() + f.closing.len();
        let (mut was, mut before) = (0, 0);
        if let Some(had) = had {
            self.turns.extend(had.turns.iter().cloned());
            self.notes.extend(had.notes.iter().cloned());
            self.items.extend(had.items.iter().cloned());
            self.closing.extend(had.closing.iter().copied());
            (was, before) = (all(had), had.generation);
        }
        self.generation = before + usize::from(all(&self) > was);
        self
    }
}

/// How the file stood when it was read.
type Stood = Option<(u64, Option<SystemTime>)>;
pub type Read = (Stood, Arc<Forgotten>);

/// Without a key nothing was ever written, so nothing is found.
pub(super) fn key_or_none(dir: &Path) -> Result<String, String> {
    has_key(dir).map(Option::unwrap_or_default)
}

fn stood(dir: &Path) -> Result<Stood, String> {
    match std::fs::metadata(dir.join(FILE)) {
        Ok(m) => Ok(Some((m.len(), m.modified().ok()))),
        Err(e) if e.kind() == NotFound => Ok(None),
        Err(e) => Err(format!("{FILE} could not be looked at: {e}")),
    }
}

/// Only lines with Tether's mark count: any program could write another one. An error: it is there, and nobody can
/// say now what stands in it. Only a missing one says that nothing was forgotten.
fn read(dir: &Path) -> Result<Forgotten, String> {
    let (mut all, at) = (Forgotten::default(), dir.join(FILE));
    let text = match std::fs::read(&at) {
        Ok(b) => b,
        // A folder in its place is no list. That one is missing then is noticed, see `is_broken`.
        Err(e) if e.kind() == NotFound || at.is_dir() => return Ok(all),
        Err(e) => return Err(format!("{FILE} could not be read: {e}")),
    };
    let text = String::from_utf8_lossy(&text);
    let Some(key) = has_key(dir)? else { return Ok(all) };
    for line in text.lines() {
        let Some((sum, line)) = line.split_once(' ').filter(|(sum, l)| mark(&key, FILE, l) == *sum) else { continue };
        let before = all.marks.last().map_or("", String::as_str);
        all.marks.push(mark(&key, FILE, &format!("{before}\n{sum}")));
        let Ok(l) = serde_json::from_str::<Line>(line) else { continue };
        all.turns.extend(l.turn);
        all.notes.extend(l.note);
        all.items.extend(l.items);
        all.closing.extend(l.closing);
    }
    Ok(all)
}

fn append(dir: &Path, key: &str, line: &Line) -> Result<(), String> {
    let write = || {
        let at = dir.join(FILE);
        let text = serde_json::to_string(line)?;
        // After one that was cut off it begins a line of its own.
        let whole = match std::fs::read(&at) {
            Ok(b) => b.is_empty() || b.ends_with(b"\n"),
            Err(e) if e.kind() == NotFound => true,
            Err(e) => return Err(e),
        };
        let mut options = std::fs::OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&at)?;
        file.write_all(format!("{}{} {text}\n", if whole { "" } else { "\n" }, mark(key, FILE, &text)).as_bytes())?;
        file.sync_all()
    };
    let done: std::io::Result<()> = write();
    done.map_err(|e| format!("It could not be written down, so nothing was forgotten: {e}"))
}

/// Halves of files that a Tether left when it ended in the middle of writing.
fn sweep(folder: &Path) {
    let old = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|t| t > WRITTEN);
    for e in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let half = e.path().extension().is_some_and(|x| x.to_string_lossy().starts_with("tmp-"));
        if half && old(&e.path()) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// A message of the person, for the page.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Said {
    pub n: u64,
    pub at: u64,
    pub text: String,
    /// How many parts of it were pasted.
    pub pasted: usize,
    pub answer: Option<String>,
    /// What the short names in the answer stood for, in words.
    pub names: BTreeMap<String, String>,
}

#[derive(Debug, Serialize)]
pub struct Known {
    pub notes: Vec<notes::View>,
    pub said: Vec<Said>,
    /// There are older ones.
    pub more: bool,
}

/// What goes with a message, and what stays.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Goes {
    pub notes: Vec<String>,
    /// What it put on the list by itself while it answered.
    pub items: Vec<String>,
    /// What a keeper left for the one above while it answered.
    pub passed: Vec<String>,
    /// Its own note at the end of that talk.
    pub closing: bool,
    /// Damaged files of the memory, which hold the talk too.
    pub damaged: bool,
    /// Claude's own files that still have the words.
    pub transcripts: Vec<String>,
    /// Claude has a conversation that goes on, or could.
    pub in_head: bool,
}

fn said(t: &Turn) -> Said {
    let of = |pasted: bool| t.parts.iter().filter(move |p| if pasted { matches!(p, Part::Pasted(_)) } else { matches!(p, Part::Typed(_)) }).map(Part::text);
    let typed = of(false).collect::<Vec<_>>().join("\n");
    let text = if typed.is_empty() { of(true).collect::<Vec<_>>().join("\n") } else { typed };
    let text = if text.is_empty() { "A picture".into() } else { text };
    Said { n: t.n, at: t.at, text: said::cut(&text, SHORT).0, pasted: of(true).count(), answer: t.answer.as_ref().map(|(_, a)| said::cut(a, WHOLE).0), names: t.names.clone() }
}

impl Personas {
    /// What was forgotten so far, by all Tethers on this folder. An error: nobody can say it now. Then nothing that is
    /// kept may be shown, used or written again, since it may be what was forgotten. What was known stays, and the next
    /// call tries it again.
    pub(super) fn forgotten(&self, dir: &Path) -> Result<Arc<Forgotten>, String> {
        let mut held = lock(&self.0.forgotten);
        let mut look = || {
            let stands = stood(dir)?;
            if let Some((_, all)) = held.as_ref().filter(|(was, _)| *was == stands) {
                return Ok(Arc::clone(all));
            }
            let new = Arc::new(read(dir)?.after(held.as_ref().map(|h| &*h.1)));
            *held = Some((stands, Arc::clone(&new)));
            Ok(new)
        };
        let mut all = look();
        for _ in 1..TRIES {
            if all.is_ok() {
                break;
            }
            std::thread::sleep(APART);
            all = look();
        }
        all.map_err(|why: String| format!("What you had forgotten cannot be looked up now: {why}. Until it can, nothing that was kept is shown or used. It is tried again."))
    }

    /// The person has seen that the list is not whole: what stands there now counts, and the talks have all the words
    /// of their files again, see `kept`. `sum`: of the file they were told of.
    pub(super) fn accept_broken(&self, dir: &Path, sum: &str) -> Result<(), String> {
        // Held, so that none starts meanwhile and goes on in what is read anew here.
        let awake = lock(&self.0.awake);
        let _held = self.files();
        if lock(&self.0.talks).iter().any(|(id, k)| k.holds_back() && awake.contains_key(id)) {
            return Err("Put it to sleep first.".into());
        }
        self.agrees_broken(dir, sum)
    }

    /// The page "What it knows": the notes, and the messages that have all of `words`, the newest first.
    pub fn known_to(&self, id: &Id, dir: &Path, words: &str, before: Option<u64>, count: usize) -> Result<Known, String> {
        let open = self.open(id, dir)?.1;
        let words: Vec<String> = words.to_lowercase().split_whitespace().map(Into::into).collect();
        let has = |t: &&Turn| {
            let text = t.parts.iter().map(Part::text).chain(t.answer.iter().map(|a| a.1.as_str())).collect::<Vec<_>>().join("\n").to_lowercase();
            words.iter().all(|w| text.contains(w))
        };
        let count = count.clamp(1, 100);
        let mut found: Vec<Said> = self.kept(id, dir, |k| k.talk.theirs().filter(|t| before.is_none_or(|b| t.n < b)).filter(has).take(count + 1).map(said).collect())?;
        let more = found.len() > count;
        found.truncate(count);
        Ok(Known { notes: self.noted(id, dir, &open, shelf::now())?, said: found, more })
    }

    /// What would go with this message. Nothing is changed.
    pub fn goes(&self, id: &Id, dir: &Path, n: u64, accounts: &[Account]) -> Result<Goes, String> {
        self.with_it(id, dir, n, accounts).map(|(_, goes)| goes)
    }

    fn with_it(&self, id: &Id, dir: &Path, n: u64, accounts: &[Account]) -> Result<(Line, Goes), String> {
        let (key, who, now) = (key_or_none(dir)?, id.file(), shelf::now());
        let mine = self.counts::<Ours>(dir, list::FILE)?;
        let closed = mine.closed(id);
        let (turn, same, been, in_head) = self
            .kept(id, dir, |k| {
                let t = k.talk.theirs().find(|t| t.n == n)?.clone();
                let same = closed.as_ref().is_some_and(|(at, quotes)| quotes.contains(&t.at) || k.talk.session_at(*at).is_some_and(|s| t.went.iter().any(|w| w == s)));
                let been: Vec<String> = t.went.iter().flat_map(|s| k.talk.been(s)).collect();
                Some((t, same, been, k.talk.has_one(now)))
            })?
            .ok_or("This message is not there any more.")?;
        let its = name(turn.at, &turn.parts, &key, &who);
        let added = turn.sent.map(|from| mine.added(from, turn.answer.as_ref().map_or(from, |a| a.0))).unwrap_or_default();
        let closing = closed.filter(|_| same).map(|c| c.0);
        let mut folders: Vec<&str> = accounts.iter().map(|a| a.config_dir.as_str()).chain(been.iter().map(String::as_str)).collect();
        folders.sort_unstable();
        folders.dedup();
        let files = turn.went.iter().flat_map(|s| folders.iter().filter_map(move |a| transcript(a, s)));
        // Accounts may share one file.
        let mut seen: Vec<PathBuf> = Vec::new();
        let mut transcripts = Vec::new();
        for f in files {
            let real = crate::os::canonical(&f).unwrap_or_else(|_| f.clone());
            if !seen.contains(&real) {
                transcripts.push(real.to_string_lossy().into_owned());
                seen.push(real);
            }
        }
        let goes = Goes {
            notes: self.counts::<Notes>(dir, notes::FILE)?.of(&its),
            passed: self.passed_at(dir, &its)?,
            items: added.iter().map(|i| i.2.clone()).collect(),
            closing: closing.is_some(),
            damaged: super::memory::has_damaged(dir)?,
            transcripts,
            in_head,
        };
        let items = added.into_iter().map(|(id, since, _)| (id, since)).collect();
        Ok((Line { at: now, turn: Some(its), note: None, items, closing }, goes))
    }

    /// Takes the words of this message and of its answer out of everything that Tether keeps. `at`: when
    /// the person said it, so that a click is about the message they saw.
    pub fn forget(&self, id: &Id, dir: &Path, n: u64, at: u64, accounts: &[Account]) -> Result<Goes, String> {
        if self.busy(id) {
            return Err("Words are on their way. Wait for the answer first.".into());
        }
        let goes = {
            let _held = self.files();
            self.all_agreed(id, dir)?;
            self.kept(id, dir, |k| k.talk.get(n).is_some_and(|t| t.at == at))?.then_some(()).ok_or("This message is not there any more.")?;
            let (line, goes) = self.with_it(id, dir, n, accounts)?;
            let shown = self.kept(id, dir, |k| k.talk.get(n).map(|t| pictures::names(&t.parts)))?.unwrap_or_default();
            append(dir, &self.kept(id, dir, |k| k.key())??, &line)?;
            pictures::remove(dir, &shown)?;
            goes
        };
        self.goes_out(id, dir)?;
        Ok(goes)
    }

    /// Takes a note out, with the sentence in it, or one that a keeper left. The message it is from stays.
    pub fn forget_note(&self, id: &Id, dir: &Path, note: &str) -> Result<(), String> {
        {
            let _held = self.files();
            self.all_agreed(id, dir)?;
            if !self.has_note(id, dir, note)? && !self.has_passed(id, dir, note)? {
                return Err("This note is not there any more.".into());
            }
            append(dir, &self.kept(id, dir, |k| k.key())??, &Line { at: shelf::now(), note: Some(note.into()), ..Line::default() })?;
        }
        let out = self.goes_out(id, dir);
        // It may stand on more than one page.
        self.passed_changed(None);
        out
    }

    /// A file that somebody else changed may have the same words, and stays as it is until the person has
    /// looked at it.
    fn all_agreed(&self, id: &Id, dir: &Path) -> Result<(), String> {
        let mut all: Vec<String> = self.changed(dir)?.into_iter().map(|c| c.file).filter(|f| [list::FILE, notes::FILE, passed::FILE, FILE].contains(&f.as_str())).collect();
        all.extend(self.foreign(id, dir)?.map(|c| c.file));
        all.extend(self.memory_shown(id, dir).1.into_iter().map(|c| c.file));
        if all.is_empty() {
            return Ok(());
        }
        Err(format!("Another program changed {}. Say above the talk first whether that counts; until then the words could stay in there.", all.join(" and ")))
    }

    /// Every place goes by what is written down now. What cannot be done is tried again at the next use.
    fn goes_out(&self, id: &Id, dir: &Path) -> Result<(), String> {
        let not_yet = |left: String| format!("It is forgotten, but its words are not out of every file yet: {left}");
        let gone = self.forgotten(dir).map_err(not_yet)?;
        let mut left = Vec::new();
        if !self.kept(id, dir, |k| k.has_forgotten(&gone))? {
            left.push(self.talk_problem(id).unwrap_or_else(|| "its file could not be written".into()));
        }
        left.extend(self.counts::<Notes>(dir, notes::FILE).err());
        left.extend(self.memory_forgets(id, dir).err());
        for folder in [dir.to_path_buf(), dir.join("talks"), dir.join("memory")] {
            sweep(&folder);
        }
        if left.is_empty() {
            return Ok(());
        }
        Err(not_yet(left.join(" ")))
    }
}

#[cfg(all(test, feature = "memory"))]
mod tests {
    use super::*;
    use crate::machines::tests::temp_dir;
    use crate::persona::memory::tests::{done, shut, typed, World, HOUR, ID};
    use crate::persona::notes::Act;
    use crate::persona::speak::{file, Event};
    use crate::persona::talk::{By, End};
    use serde_json::json;

    const WORD: &str = "rhinoceros77";

    /// The files of this folder that have the word, or the pieces of it that an index has.
    fn has(dir: &Path) -> Vec<String> {
        let mut out = Vec::new();
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            if e.path().is_dir() {
                out.extend(has(&e.path()));
                continue;
            }
            let all = std::fs::read(e.path()).unwrap().to_ascii_lowercase();
            let index = e.path().extension().is_some_and(|x| x == "sqlite") && all.windows(3).any(|w| w == b"rhi");
            if index || all.windows(WORD.len()).any(|w| w == WORD.as_bytes()) {
                out.push(e.file_name().to_string_lossy().into_owned());
            }
        }
        out.sort();
        out
    }

    impl World {
        /// The number and the time of the newest message with the word.
        fn at(&self) -> (u64, u64) {
            let s = self.all.known_to(&ID, &self.dir, WORD, None, 1).unwrap().said.remove(0);
            (s.n, s.at)
        }

        fn forgets(&self) -> Goes {
            let (n, at) = self.at();
            self.all.forget(&ID, &self.dir, n, at, &[]).unwrap()
        }

        fn knows(&self) -> bool {
            let page = serde_json::to_string(&self.all.page(&ID, &self.dir, None, 100).unwrap()).unwrap();
            let start = self.all.before_talk(&ID, &self.dir, false).unwrap();
            (page + &start).to_lowercase().contains(WORD) || self.finds(WORD) > 0 || !self.all.known_to(&ID, &self.dir, WORD, None, 9).unwrap().said.is_empty()
        }

        fn call(&self, tool: &str, what: serde_json::Value) {
            let r = self.all.tool(&ID, &self.dir, &Default::default(), tool, &what);
            assert_eq!(r["ok"], true, "{r}");
        }
    }

    /// A talk with the word in every place that Tether has.
    fn full(dir: &Path) -> World {
        let (w, now) = (World::new(dir), shelf::now());
        w.turn("The shed is green.", "I see.", now - 3 * HOUR);
        w.says("one", typed("My code is Rhinoceros77. From now on, call it Rhinoceros77."), now - 1000);
        w.call("note", json!({ "quote": "From now on, call it Rhinoceros77.", "text": "The name is Rhinoceros77" }));
        w.call("list", json!({ "do": "add", "items": [{ "text": "Change Rhinoceros77" }] }));
        w.call("close_talk", json!({ "lines": [{ "text": "The code is Rhinoceros77", "quote": "My code is Rhinoceros77." }] }));
        w.all.talk(&ID, dir, |t| t.stopped("Rhinoceros77, then.", shelf::now() + 1)).unwrap();
        w.turn("Is the garden dry?", "Yes.", now + 2000);
        w
    }

    #[test]
    fn no_file_has_the_words_of_what_was_forgotten() {
        let dir = temp_dir("forget-all");
        let w = full(&dir);
        std::fs::write(dir.join("memory/varde-damaged-2026-01-01.sqlite"), "Rhinoceros77").unwrap();
        assert_eq!(has(&dir), ["accepted.json", "list.json", "notes.json", "varde-damaged-2026-01-01.sqlite", "varde.jsonl", "varde.sqlite"]);
        let (n, at) = w.at();
        let told = w.all.goes(&ID, &dir, n, &[]).unwrap();
        assert_eq!((told.notes.as_slice(), told.items.as_slice()), (["The name is Rhinoceros77".to_string()].as_slice(), ["Change Rhinoceros77".to_string()].as_slice()));
        assert!(told.closing && told.damaged && told.in_head && told.transcripts.is_empty(), "{told:?}");
        assert_eq!(has(&dir).len(), 6, "to look changes nothing");
        assert!(w.all.forget(&ID, &dir, n, at + 1, &[]).is_err(), "another message than the one that was seen");
        assert_eq!(w.all.forget(&ID, &dir, n, at, &[]).unwrap(), told);
        assert_eq!(has(&dir), [""; 0]);
        assert!(!w.knows() && w.all.forget(&ID, &dir, n, at, &[]).is_err());
        // The rest is as it was, and that there was a message can be seen.
        assert_eq!((w.finds("shed"), w.finds("garden")), (1, 1));
        let page = w.all.page(&ID, &dir, None, 9).unwrap().turns;
        assert_eq!(page.iter().map(|t| (t.n, t.parts.len(), t.answer.is_some())).collect::<Vec<_>>(), [(1, 1, true), (2, 0, false), (3, 1, true)]);
        let left = std::fs::read_to_string(dir.join(FILE)).unwrap();
        assert!(left.lines().count() == 1 && left.contains("\"turn\":\"t-"), "{left}");
        done(vec![w]);
    }

    #[test]
    fn forgotten_is_forgotten_after_a_restart_and_when_the_memory_is_made_anew() {
        let dir = temp_dir("forget-again");
        let w = full(&dir);
        let keep = ["talks/varde.jsonl", "accepted.json", "list.json", "notes.json", "memory/varde.sqlite"];
        let had: Vec<Vec<u8>> = keep.iter().map(|f| std::fs::read(dir.join(f)).unwrap()).collect();
        w.forgets();
        drop(w);
        let w = World::new(&dir);
        assert!(!w.knows() && has(&dir).is_empty());
        drop(w);
        std::fs::remove_dir_all(dir.join("memory")).unwrap();
        let w = World::new(&dir);
        assert!(!w.knows() && w.finds("shed") == 1 && has(&dir).is_empty());

        // An older Tether, or somebody with a copy, puts all of it back as it was.
        drop(w);
        for (f, b) in keep.iter().zip(&had) {
            std::fs::write(dir.join(f), b).unwrap();
        }
        assert_eq!(has(&dir).len(), keep.len());
        let w = World::new(&dir);
        assert!(!w.knows());
        assert_eq!(has(&dir), [""; 0]);
        assert!(w.finds("shed") == 1 && w.all.changed(&dir).unwrap().is_empty());
        // Only the talk, and the memory is filled from that.
        drop(w);
        std::fs::remove_dir_all(dir.join("memory")).unwrap();
        std::fs::write(dir.join(keep[0]), &had[0]).unwrap();
        let w = World::new(&dir);
        assert!(w.finds(WORD) == 0 && w.finds("shed") == 1 && has(&dir).is_empty());
        done(vec![w]);
    }

    #[test]
    fn two_tethers_forget_together() {
        let dir = temp_dir("forget-two");
        let a = full(&dir);
        // The other one has read everything, and has all of it in its head.
        let b = World::new(&dir);
        assert!(b.knows());
        b.turn("Water the roses.", "Yes.", shelf::now() + 5000);
        a.forgets();
        // It changes the list and says something before it was asked for anything else.
        b.call("list", json!({ "do": "add", "items": [{ "text": "Buy nails" }] }));
        b.turn("And the fence?", "It stands.", shelf::now() + 6000);
        assert!(!b.knows());
        assert_eq!(has(&dir), [""; 0]);
        // An answer is under way in the one when the other forgets its message.
        b.says("one", typed("Again Rhinoceros77"), shelf::now() + 7000);
        let c = World::new(&dir);
        c.forgets();
        b.all.talk(&ID, &dir, |t| t.stopped("Yes, Rhinoceros77.", shelf::now() + 8000)).unwrap();
        assert!(!b.knows());
        for w in [&a, &b, &c] {
            assert!(!w.knows());
        }
        assert_eq!(has(&dir), [""; 0]);
        drop((a, b));
        let d = World::new(&dir);
        assert!(!d.knows() && d.finds("roses") == 1 && d.finds("fence") == 1 && has(&dir).is_empty());
        done(vec![c, d]);
    }

    /// The disk was full when the answer came. The message is in the file, the answer is not yet.
    #[test]
    fn an_answer_that_waits_for_the_disk_does_not_bring_it_back() {
        let dir = temp_dir("forget-unsaved");
        let w = World::new(&dir);
        w.says("one", typed("My code is Rhinoceros77."), shelf::now());
        let (at, aside) = (dir.join(file(&ID)), dir.join("aside"));
        std::fs::rename(&at, &aside).unwrap();
        std::fs::create_dir(&at).unwrap();
        w.all.talk(&ID, &dir, |t| t.stopped("Rhinoceros77, then.", shelf::now())).unwrap();
        assert!(w.all.talk_problem(&ID).is_some());
        std::fs::remove_dir(&at).unwrap();
        std::fs::rename(&aside, &at).unwrap();
        w.forgets();
        w.turn("Is it dry?", "Yes.", shelf::now() + 9);
        assert!(has(&dir).is_empty() && !World::new(&dir).knows());
        done(vec![w]);
    }

    #[test]
    fn one_that_never_went_out_is_gone_for_older_tethers_too() {
        let dir = temp_dir("forget-unsent");
        let w = World::new(&dir);
        w.turn("The shed is green.", "I see.", shelf::now() - HOUR);
        w.all.talk(&ID, &dir, |t| t.say(typed("My code is Rhinoceros77."), None, 7)).unwrap().0.unwrap();
        let (n, at) = w.at();
        assert!(w.all.forget(&ID, &dir, n, at, &[]).unwrap_err().contains("on their way"));
        w.all.talk(&ID, &dir, |t| t.hold_all(End::Stopped)).unwrap();
        let told: Arc<std::sync::Mutex<Vec<Event>>> = Arc::default();
        let to = Arc::clone(&told);
        w.all.watch_talk(&ID, &dir, Box::new(move |e| lock(&to).push(e))).unwrap();
        w.all.talk(&ID, &dir, |t| t.send(n)).unwrap().0.ok();
        w.all.talk(&ID, &dir, |t| t.hold_all(End::Failed { why: "x".into() })).unwrap();
        w.forgets();
        assert!(lock(&told).contains(&Event::Gone { n }), "{told:?}");
        let text = std::fs::read_to_string(dir.join(file(&ID))).unwrap();
        // An older one leaves a message out that was taken back.
        assert!(text.contains(&format!("\"t\":\"back\",\"n\":{n}")) && has(&dir).is_empty(), "{text}");
        w.turn("Next.", "Yes.", shelf::now());
        for w in [&w, &World::new(&dir)] {
            assert_eq!(w.all.page(&ID, &dir, None, 9).unwrap().turns.iter().map(|t| t.n).collect::<Vec<_>>(), [1, 3]);
        }
        done(vec![w]);
    }

    #[test]
    fn nobody_else_can_have_something_forgotten() {
        let dir = temp_dir("forget-others");
        let w = full(&dir);
        let (key, (n, at)) = (key_or_none(&dir).unwrap(), w.at());
        let turn = w.all.kept(&ID, &dir, |k| k.talk.get(n).map(|t| name(t.at, &t.parts, &key, "varde"))).unwrap();
        let line = serde_json::to_string(&Line { at, turn, ..Line::default() }).unwrap();
        std::fs::write(dir.join(FILE), format!("{line}\n{} {line}\n", mark("other", FILE, &line))).unwrap();
        assert!(w.knows() && World::new(&dir).knows());
        // While a changed file waits for the person it may have the words too.
        let list = std::fs::read_to_string(dir.join("list.json")).unwrap();
        std::fs::write(dir.join("list.json"), list.replace("Change", "Sell")).unwrap();
        assert!(w.all.forget(&ID, &dir, n, at, &[]).unwrap_err().contains("list.json"));
        assert!(w.knows());
        std::fs::write(dir.join("list.json"), list).unwrap();
        w.forgets();
        assert!(has(&dir).is_empty());
        done(vec![w]);
    }

    #[test]
    fn a_forgotten_note_does_not_come_back() {
        let dir = temp_dir("forget-note");
        let w = World::new(&dir);
        w.says("one", typed("From now on, call it Rhinoceros77."), shelf::now() - HOUR);
        let what = json!({ "quote": "From now on, call it Rhinoceros77.", "text": "The name" });
        w.call("note", what.clone());
        w.all.talk(&ID, &dir, |t| t.stopped("Yes.", shelf::now() - HOUR)).unwrap();
        let its = w.all.known_to(&ID, &dir, "", None, 9).unwrap().notes.remove(0).id;
        w.all.forget_note(&ID, &dir, &its).unwrap();
        assert_eq!(has(&dir), ["varde.jsonl", "varde.sqlite"], "the message stays");
        for w in [&w, &World::new(&dir)] {
            assert!(w.all.known_to(&ID, &dir, "", None, 9).unwrap().notes.is_empty());
            w.says("one", typed("And now?"), shelf::now());
            // Also not with another reading.
            let what = json!({ "quote": what["quote"], "text": "Something else" });
            assert_eq!(w.all.tool(&ID, &dir, &Default::default(), "note", &what)["ok"], false);
            assert!(w.all.change_note(&ID, &dir, &its, Act::Use).is_err());
        }
        done(vec![w]);
    }

    #[test]
    fn where_claude_has_it_is_said_and_a_new_talk_begins() {
        let dir = temp_dir("forget-claude");
        let session = "11111111-1111-4111-8111-111111111111";
        let w = World::new(&dir.join("persona"));
        let account = |name: &str| Account { name: name.into(), config_dir: dir.join(name).to_string_lossy().into_owned(), logged_in: true, env: None };
        for a in ["one", "two"] {
            std::fs::create_dir_all(dir.join(a).join("projects/x")).unwrap();
        }
        let file = dir.join("two/projects/x").join(format!("{session}.jsonl"));
        std::fs::write(&file, "Rhinoceros77").unwrap();
        w.begins(session, &[]);
        w.turn("My code is Rhinoceros77.", "Yes.", shelf::now());
        let (n, at) = w.at();
        // It was never on this account by what the talk says, but it is there.
        let goes = w.all.forget(&ID, &w.dir, n, at, &[account("one"), account("two")]).unwrap();
        assert_eq!(goes.transcripts, [crate::os::canonical(&file).unwrap().to_string_lossy()]);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "Rhinoceros77", "it is Claude's");
        assert!(goes.in_head);
        w.all.talk(&ID, &w.dir, |t| t.ended(session, By::Tether, shelf::now())).unwrap();
        w.all.anew(&ID, &w.dir).unwrap();
        for w in [&w, &World { all: Personas::new(), dir: w.dir.clone() }] {
            assert!(!w.all.kept(&ID, &w.dir, |k| k.talk.has_one(shelf::now())).unwrap());
        }
        drop(w);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn forgetting_reaches_the_file_of_a_closed_project() {
        use crate::persona::memory::tests::{shop_and_barn, ticks};
        let dir = temp_dir("forget-project");
        let (w, now) = (World::new(&dir), shelf::now());
        let [shop, barn] = shop_and_barn(&w);
        w.turn(&format!("In Shop the word is {WORD}"), &format!("{WORD}."), now - HOUR);
        w.turn("In the barn we keep hay", "Hay.", now - HOUR / 2);
        ticks(&w, &[]);
        // A damaged one beside another file may be from before the turn was sorted.
        std::fs::write(dir.join(format!("memory/{barn}-damaged-2026-01-01.sqlite")), WORD).unwrap();
        drop(w);
        // Nothing is open yet in this one.
        let w = World::new(&dir);
        assert!(has(&dir).contains(&format!("{shop}.sqlite")), "{:?}", has(&dir));
        assert!(w.forgets().damaged);
        assert_eq!(has(&dir), Vec::<String>::new());
        // It does not come back with the tick, nor in another Tether.
        ticks(&w, &[shop.clone(), barn]);
        for w in [&w, &World::new(&dir)] {
            assert_eq!(w.recall(json!({ "words": [WORD], "project": shop }))["found"], json!([]));
        }
        assert_eq!(has(&dir), Vec::<String>::new());
        done(vec![w]);
    }

    /// One turn that stays and one that was forgotten. Gives the talk as it was before.
    fn forgotten_one(dir: &Path) -> (World, Vec<u8>) {
        let w = World::new(dir);
        w.turn("The garden gate is green", "Good.", shelf::now() - 3 * HOUR);
        w.turn(&format!("The code is {WORD}"), "I see.", shelf::now() - 2 * HOUR);
        let old = std::fs::read(dir.join(file(&ID))).unwrap();
        w.forgets();
        (w, old)
    }

    fn broken(w: &World) -> Option<String> {
        w.all.changed(&w.dir).unwrap().into_iter().find(|c| c.file == FILE).map(|c| c.sha)
    }

    /// For each message on the page: its words are held back.
    fn aside(w: &World) -> Vec<bool> {
        w.all.page(&ID, &w.dir, None, 20).unwrap().turns.iter().map(|t| t.aside).collect()
    }

    #[test]
    fn what_is_held_back_is_there_to_be_seen() {
        let dir = temp_dir("forget-aside");
        let (w, old) = forgotten_one(&dir);
        w.turn("The shed is blue", "Fine.", shelf::now() - HOUR);
        let s = w.all.known_to(&ID, &dir, "shed", None, 1).unwrap().said.remove(0);
        w.all.forget(&ID, &dir, s.n, s.at, &[]).unwrap();
        // One that never went out.
        w.all.talk(&ID, &dir, |t| t.say(typed("Later, the marmot"), None, shelf::now())).unwrap().0.unwrap();
        w.all.talk(&ID, &dir, |t| t.hold_all(End::Stopped)).unwrap();
        let text = std::fs::read_to_string(dir.join(file(&ID))).unwrap();
        drop(w);
        // The last line of the list is lost, and the words of the first one are put back.
        let list = std::fs::read_to_string(dir.join(FILE)).unwrap();
        std::fs::write(dir.join(FILE), format!("{}\n", list.lines().next().unwrap())).unwrap();
        let last = text.lines().filter(|l| l.contains("marmot")).collect::<Vec<_>>().join("\n");
        std::fs::write(dir.join(file(&ID)), format!("{}{last}\n", String::from_utf8(old).unwrap())).unwrap();
        let w = World::new(&dir);
        assert!(broken(&w).is_some());
        assert_eq!(aside(&w), [false, false, true], "what the list still has was forgotten, and the last one is no less there");
        assert_eq!((said(&w, WORD), said(&w, "marmot")), (0, 0));
        let v = w.all.page(&ID, &dir, None, 1).unwrap().turns.remove(0);
        assert!(v.parts.is_empty() && v.state == "over" && w.all.talk(&ID, &dir, |t| t.send(v.n)).unwrap().0.is_err());
        w.all.talk(&ID, &dir, |t| t.ended("one", By::Person, shelf::now())).unwrap();
        w.all.accept_changed(&dir, FILE, &broken(&w).unwrap(), true).unwrap();
        assert_eq!((said(&w, "marmot"), aside(&w)), (1, vec![false; 3]));
        done(vec![w]);
    }

    fn said(w: &World, word: &str) -> usize {
        w.all.known_to(&ID, &w.dir, word, None, 5).unwrap().said.len()
    }

    #[test]
    fn a_list_that_is_not_whole_is_noticed() {
        let line = |n: usize| Line { at: n as u64, turn: Some(format!("t-{n}-aaaaaaaa")), ..Line::default() };
        type Harm = fn(&Path, &[&str]);
        let all: [(&str, Harm); 6] = [
            ("gone", |at, _| std::fs::remove_file(at).unwrap()),
            ("emptied", |at, _| std::fs::write(at, "").unwrap()),
            ("unreadable", |at, _| {
                std::fs::remove_file(at).unwrap();
                std::fs::create_dir(at).unwrap();
            }),
            // As many lines as before, and yet not the same.
            ("doubled for another", |at, l| std::fs::write(at, format!("{}\n{}\n{}\n", l[0], l[0], l[2])).unwrap()),
            ("swapped", |at, l| std::fs::write(at, format!("{}\n{}\n{}\n", l[1], l[0], l[2])).unwrap()),
            ("one gone and a new one", |at, l| std::fs::write(at, format!("{}\n{}\n{}\n", l[0], l[1], l[3])).unwrap()),
        ];
        for (name, harm) in all {
            let dir = temp_dir(&format!("forget-list-{}", name.replace(' ', "-")));
            let w = World::new(&dir);
            let key = super::super::speak::make_key(&dir).unwrap();
            for n in 0..4 {
                append(&dir, &key, &line(n)).unwrap();
            }
            let four = std::fs::read_to_string(dir.join(FILE)).unwrap();
            let four: Vec<&str> = four.lines().collect();
            std::fs::write(dir.join(FILE), format!("{}\n", four[..3].join("\n"))).unwrap();
            assert_eq!(broken(&w), None, "{name}");
            let was = w.all.forgotten(&dir).unwrap();
            harm(&dir.join(FILE), &four);
            assert!(broken(&w).is_some(), "{name}");
            // What this one knew goes on. It is another generation only when there is more.
            let is = w.all.forgotten(&dir).unwrap();
            assert!(is.turns.is_superset(&was.turns), "{name}");
            assert_eq!(is.generation - was.generation, is.turns.len() - was.turns.len(), "{name}");
            // The next one notices it too, and after the click it is what counts.
            let next = World::new(&dir);
            let sum = broken(&next).expect(name);
            assert!(next.all.accept_changed(&dir, FILE, "another", true).is_err(), "{name}");
            next.all.accept_changed(&dir, FILE, &sum, true).unwrap();
            assert_eq!((broken(&next), broken(&World::new(&dir))), (None, None), "{name}");
            done(vec![w, next]);
        }
    }

    #[test]
    fn two_that_forget_at_once_lose_nothing() {
        let dir = temp_dir("forget-list-two");
        let two = [World::new(&dir), World::new(&dir)];
        let key = super::super::speak::make_key(&dir).unwrap();
        std::thread::scope(|s| {
            for (i, w) in two.iter().enumerate() {
                let key = &key;
                s.spawn(move || {
                    let mut last = None;
                    for n in 0..20 {
                        append(&w.dir, key, &Line { turn: Some(format!("t-{n}-{i}")), ..Line::default() }).unwrap();
                        // What this one saw last is still on the way through the file.
                        let is = w.all.forgotten(&w.dir).unwrap();
                        assert!(last.is_none_or(|l| is.marks.contains(&l)));
                        last = is.marks.last().cloned();
                    }
                });
            }
        });
        for w in &two {
            let all = w.all.forgotten(&dir).unwrap();
            assert_eq!((broken(w), all.turns.len(), all.marks.len()), (None, 40, 40));
        }
        done(two.into());
    }

    #[test]
    fn lines_from_before_the_list_was_watched_count() {
        let dir = temp_dir("forget-list-old");
        let (w, old) = forgotten_one(&dir);
        drop(w);
        // As the version before left it: the same lines, and nothing about them in what was agreed to.
        let text = std::fs::read_to_string(dir.join(FILE)).unwrap();
        let (sum, line) = text.trim_end().split_once(' ').unwrap();
        assert_eq!((text.lines().count(), sum), (1, mark(&key_or_none(&dir).unwrap(), FILE, line).as_str()));
        let agreed = dir.join("accepted.json");
        let mut all: std::collections::BTreeMap<String, String> = serde_json::from_slice(&std::fs::read(&agreed).unwrap()).unwrap();
        assert!(all.remove(super::super::accepted::LIST).is_some());
        std::fs::write(&agreed, serde_json::to_string(&all).unwrap()).unwrap();
        std::fs::write(dir.join(file(&ID)), old).unwrap();
        let w = World::new(&dir);
        assert_eq!((broken(&w), said(&w, WORD), w.finds(WORD), said(&w, "gate")), (None, 0, 0, 1));
        // From now on it is watched.
        drop(w);
        std::fs::remove_file(dir.join(FILE)).unwrap();
        let w = World::new(&dir);
        assert!(broken(&w).is_some());
        done(vec![w]);
    }

    #[test]
    fn a_broken_list_brings_nothing_back_before_the_click() {
        let dir = temp_dir("forget-list-back");
        let (w, old) = forgotten_one(&dir);
        // In the one that runs it stays forgotten.
        let list = std::fs::read(dir.join(FILE)).unwrap();
        std::fs::remove_file(dir.join(FILE)).unwrap();
        std::fs::write(dir.join(file(&ID)), &old).unwrap();
        assert!(broken(&w).is_some() && (said(&w, WORD), w.finds(WORD)) == (0, 0));
        drop(w);

        // The next one has what the memory has, and nothing more.
        let w = World::new(&dir);
        assert_eq!((said(&w, WORD), w.finds(WORD), said(&w, "gate"), w.finds("gate")), (0, 0, 1, 1));
        // The page says that it is held back, and not that the person had it forgotten.
        assert_eq!(aside(&w), [false, true]);
        w.turn("The shed is blue", "Fine.", shelf::now() - HOUR);
        assert_eq!((said(&w, "shed"), w.finds("shed"), w.finds(WORD)), (1, 1, 0), "the talk goes on");
        let s = w.all.known_to(&ID, &dir, "gate", None, 1).unwrap().said.remove(0);
        assert!(w.all.forget(&ID, &dir, s.n, s.at, &[]).is_err(), "first the list");
        // The list is put back: nothing is held any more, and it is heeded.
        std::fs::write(dir.join(FILE), list).unwrap();
        assert_eq!((broken(&w), said(&w, WORD), said(&w, "gate"), said(&w, "shed")), (None, 0, 1, 1));
        assert_eq!(aside(&w), [false; 3], "now it is known that it was forgotten");
        drop(w);

        // The person clicks. Then it is as the files say.
        std::fs::remove_file(dir.join(FILE)).unwrap();
        std::fs::write(dir.join(file(&ID)), &old).unwrap();
        let w = World::new(&dir);
        assert_eq!(said(&w, WORD), 0);
        w.all.accept_changed(&dir, FILE, &broken(&w).unwrap(), true).unwrap();
        assert_eq!((broken(&w), said(&w, WORD)), (None, 0), "the talk that runs goes on as it is");
        w.all.talk(&ID, &dir, |t| t.ended("one", By::Person, shelf::now())).unwrap();
        assert_eq!(said(&w, WORD), 1);
        w.forgets();
        assert_eq!((said(&w, WORD), w.finds(WORD), broken(&w)), (0, 0, None));
        done(vec![w]);
    }

    /// Nothing that is kept comes out of it now, and each place says why.
    fn holds_all_back(w: &World, file: &str) {
        let says = |e: String| assert!(e.contains(file) && e.contains("could not be read"), "{e}");
        says(w.all.forgotten(&w.dir).map(drop).unwrap_err());
        says(w.all.page(&ID, &w.dir, None, 20).map(drop).unwrap_err());
        says(w.all.known_to(&ID, &w.dir, "", None, 5).map(drop).unwrap_err());
        says(w.all.before_talk(&ID, &w.dir, false).map(drop).unwrap_err());
        says(w.all.changed(&w.dir).map(drop).unwrap_err());
        says(w.all.counts::<Notes>(&w.dir, notes::FILE).map(drop).unwrap_err());
        says(w.recall(json!({ "words": ["gate"] })).to_string());
        says(w.told());
    }

    #[test]
    fn a_list_that_cannot_be_read_now_brings_nothing_back() {
        for held in [FILE, "key"] {
            let dir = temp_dir(&format!("forget-shut-{}", &held[..3]));
            let (w, old) = forgotten_one(&dir);
            drop(w);
            // The words are in the file again, as in a copy that was put back.
            std::fs::write(dir.join(file(&ID)), &old).unwrap();
            let w = World { all: Personas::new(), dir: dir.clone() };
            let shut = shut(&dir.join(held));
            holds_all_back(&w, held);
            assert!(w.all.talk(&ID, &dir, |t| t.say(typed("Hello"), None, shelf::now())).is_err());
            assert_eq!(std::fs::read(dir.join(file(&ID))).unwrap(), old, "nothing is written either");
            drop(shut);
            // The same Tether, a moment later.
            assert_eq!((said(&w, WORD), w.finds(WORD), said(&w, "gate"), w.finds("gate"), broken(&w)), (0, 0, 1, 1, None), "{held}");
            assert_eq!((has(&dir), w.told()), (Vec::<String>::new(), String::new()));
            done(vec![w]);
        }
    }

    #[test]
    fn what_is_said_while_the_list_cannot_be_read_goes_by_it_later() {
        let dir = temp_dir("forget-shut-later");
        let w = World::new(&dir);
        w.turn("The garden gate is green", "Good.", shelf::now() - 3 * HOUR);
        w.says("one", typed(&format!("The code is {WORD}")), shelf::now() - HOUR);
        {
            // What it has read already is known for certain, as long as the file is the same.
            w.all.forget_line(&dir, "t-1-aaaaaaaa");
            assert!(w.all.page(&ID, &dir, None, 5).is_ok());
            let _shut = shut(&dir.join(FILE));
            assert!(w.all.page(&ID, &dir, None, 5).is_ok());
        }
        // Another Tether has it forgotten while it is answered here.
        let other = World { all: Personas::new(), dir: dir.clone() };
        other.forgets();
        let was = std::fs::read(dir.join(file(&ID))).unwrap();
        let shut = shut(&dir.join(FILE));
        holds_all_back(&w, FILE);
        w.all.tells(&ID, &dir, |t| t.stopped(&format!("I keep {WORD}"), shelf::now())).unwrap();
        w.all.tells(&ID, &dir, |t| t.ended("one", By::Person, shelf::now())).unwrap();
        assert!(!w.all.busy(&ID), "it does not wait for ever");
        assert_eq!(std::fs::read(dir.join(file(&ID))).unwrap(), was, "not written before anybody knows");
        drop(shut);
        assert_eq!((said(&w, WORD), w.finds(WORD), said(&w, "gate")), (0, 0, 1));
        assert_eq!(has(&dir), Vec::<String>::new());
        // What was not forgotten is written down then.
        w.begins("two", &[]);
        w.says("two", typed("The shed is blue"), shelf::now());
        w.all.forget_line(&dir, "t-2-aaaaaaaa");
        let shut = self::shut(&dir.join(FILE));
        w.all.tells(&ID, &dir, |t| t.stopped("Like the marmot", shelf::now())).unwrap();
        assert!(!std::fs::read_to_string(dir.join(file(&ID))).unwrap().contains("marmot"));
        drop(shut);
        assert_eq!(said(&w, "marmot"), 1);
        assert!(std::fs::read_to_string(dir.join(file(&ID))).unwrap().contains("marmot"));
        done(vec![w, other]);
    }

    impl Personas {
        /// Another Tether has something forgotten.
        fn forget_line(&self, dir: &Path, turn: &str) {
            let key = super::super::speak::make_key(dir).unwrap();
            append(dir, &key, &Line { turn: Some(turn.into()), ..Line::default() }).unwrap();
        }
    }

    #[test]
    fn a_kept_file_that_cannot_be_read_now_is_not_called_clean() {
        let dir = temp_dir("forget-shut-kept");
        let w = full(&dir);
        let at = dir.join(list::FILE);
        let old = std::fs::read(&at).unwrap();
        w.forgets();
        drop(w);
        // The words are back in the list, and somebody holds it.
        std::fs::write(&at, &old).unwrap();
        let w = World { all: Personas::new(), dir: dir.clone() };
        let shut = shut(&at);
        assert!(w.all.changed(&dir).is_err_and(|e| e.contains(list::FILE)));
        assert!(w.all.keep(&dir, list::FILE, &Ours::default()).is_err_and(|e| e.contains(list::FILE)));
        drop(shut);
        assert!(w.all.changed(&dir).is_ok());
        assert_eq!(has(&dir), Vec::<String>::new());
        done(vec![w]);
    }

    #[test]
    fn a_first_start_has_no_list_and_no_key() {
        let dir = temp_dir("forget-first");
        let w = World { all: Personas::new(), dir: dir.clone() };
        assert_eq!((w.all.forgotten(&dir).unwrap().generation, broken(&w), said(&w, "")), (0, None, 0));
        assert!(!dir.join(FILE).exists() && !dir.join("key").exists());
        done(vec![w]);
    }

    #[test]
    fn only_a_row_with_tethers_mark_gives_a_name() {
        let dir = temp_dir("forget-list-names");
        let (w, old) = forgotten_one(&dir);
        let key = key_or_none(&dir).unwrap();
        let names = |key: &str| super::super::memory::names(&dir, key);
        assert_eq!((names(&key).len(), names("").len(), names("another").len()), (1, 0, 0));
        // Somebody gives a row of ours the name of what was forgotten.
        let gone = w.all.forgotten(&dir).unwrap().turns.iter().next().unwrap().clone();
        assert!(!names(&key).contains(&gone));
        drop(w);
        let db = rusqlite::Connection::open(dir.join("memory/varde.sqlite")).unwrap();
        db.execute("UPDATE memory_chunks SET logical_id = replace(logical_id, ?1, ?2)", [names(&key).iter().next().unwrap(), &gone]).unwrap();
        drop(db);
        assert!(names(&key).is_empty());
        std::fs::remove_file(dir.join(FILE)).unwrap();
        std::fs::write(dir.join(file(&ID)), &old).unwrap();
        let w = World::new(&dir);
        assert_eq!(said(&w, WORD), 0);
        done(vec![w]);
    }
}
