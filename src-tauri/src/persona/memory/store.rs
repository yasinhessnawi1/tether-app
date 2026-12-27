//! The file of a memory: opened, looked through, written and searched. An error never carries the
//! words of SQLite, because those can hold words of a talk.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use rusqlite::types::Value as Sql;
use rusqlite::{params, params_from_iter, Connection, ErrorCode, OpenFlags, TransactionBehavior};
use serde_json::{json, Value};

use super::rules::{self, Chunk, How, No, Store, COLUMNS};
use super::{Bad, Best, Facts, Said, Search, Turn};
use crate::persona::forget::Forgotten;
use crate::persona::{said, Id};
use crate::sessions::{iso, parse_iso_ms};
use crate::shelf;

/// What was said, among persona-core's kinds of memory.
const KIND: &str = "episodic";
/// A newer Tether may change the table. This one then leaves it alone.
const VERSION: i64 = 1;
/// Another Tether may be writing. Claude waits only some seconds for a hook.
const BUSY: Duration = Duration::from_millis(1000);
/// So many pieces are looked at to find the best ones.
const LOOKS: i64 = 300;
/// How alike the best one is, by words alone. persona-core gives 1 to what also means the same.
const BEST: f64 = 0.9;
/// A word of one or two letters says less. The index does not know it.
const SHORT: f64 = 0.7;

impl From<rusqlite::Error> for Bad {
    fn from(e: rusqlite::Error) -> Bad {
        let other = |why: &str| Bad::Other(why.into());
        match e.sqlite_error_code() {
            Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase) => Bad::Damaged,
            Some(ErrorCode::DiskFull) => other("the disk is full"),
            Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => other("another program is writing into it"),
            Some(ErrorCode::ReadOnly | ErrorCode::PermissionDenied | ErrorCode::AuthorizationForStatementDenied) => other("it may not be written"),
            Some(ErrorCode::CannotOpen) => other("it cannot be opened"),
            Some(ErrorCode::SystemIoFailure) => other("the disk does not answer as it should"),
            _ => Bad::Other(format!("error {}", e.sqlite_error().map_or(0, |e| e.extended_code))),
        }
    }
}

impl From<No> for Bad {
    fn from(e: No) -> Bad {
        match e {
            No::Rule(r) => Bad::Other(r.into()),
            No::Db(e) => e.into(),
        }
    }
}

/// Which file it is, so that another one in its place is noticed. On Windows an open one stays.
type Which = Option<(u64, u64)>;

fn which(at: &Path) -> Which {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(at).ok().map(|m| (m.dev(), m.ino()))
    }
    #[cfg(not(unix))]
    at.exists().then_some((0, 0))
}

pub struct Memory {
    pub(super) db: Connection,
    at: PathBuf,
    is: Which,
    who: String,
    key: String,
    /// Raised by SQLite when somebody else has written.
    seen: i64,
    /// The turns that are in it, as they were then.
    has: HashSet<(String, usize, bool)>,
    /// Turns that belong into another file, and are not in this one.
    apart: HashSet<String>,
    /// So many lines about what was forgotten were heeded in it.
    gone: usize,
}

fn place(dir: &Path, who: &str) -> PathBuf {
    dir.join("memory").join(format!("{who}.sqlite"))
}

/// All that lie there, also damaged ones, by whose they are.
pub fn there(dir: &Path) -> std::io::Result<BTreeSet<Id>> {
    let names = crate::persona::who::files_in(&dir.join("memory"))?;
    Ok(names.iter().filter_map(|n| Id::parse(n.strip_suffix(".sqlite")?.split("-damaged-").next()?)).collect())
}

/// Files that were damaged and lie beside it.
pub fn damaged(dir: &Path, who: &str) -> Vec<String> {
    let begin = format!("{who}-damaged-");
    let names = std::fs::read_dir(dir.join("memory")).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned());
    let mut all: Vec<String> = names.filter(|n| n.starts_with(&begin) && n.ends_with(".sqlite")).collect();
    all.sort();
    all
}

/// They hold the words of the talk, and nobody can take single ones out of them.
pub fn drop_damaged(dir: &Path, who: &str) -> std::io::Result<()> {
    for name in damaged(dir, who) {
        let at = dir.join("memory").join(name);
        for end in ["-journal", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{end}", at.display()));
        }
        std::fs::remove_file(at)?;
    }
    Ok(())
}

/// Gives a damaged file another name, one that is free. What SQLite keeps beside it goes along.
fn put_aside(at: &Path, who: &str) -> Result<(), Bad> {
    let folder = at.parent().unwrap_or(at);
    let free = |n: usize| {
        let name = format!("{who}-damaged-{}{}.sqlite", said::day(shelf::now()), if n > 1 { format!("-{n}") } else { String::new() });
        Some(folder.join(name)).filter(|p| std::fs::symlink_metadata(p).is_err())
    };
    let to = (1..1000).find_map(free).ok_or(Bad::Other("it is damaged, and there are too many damaged ones beside it".into()))?;
    let beside = |p: &Path, end: &str| PathBuf::from(format!("{}{end}", p.display()));
    for end in ["-journal", "-wal", "-shm"] {
        let _ = std::fs::rename(beside(at, end), beside(&to, end));
    }
    std::fs::rename(at, &to).map_err(|e| Bad::Other(format!("it is damaged and cannot be put aside: {}", e.kind())))
}

impl Memory {
    /// `told`: what the person should know about it.
    pub fn open(dir: &Path, who: &str, key: &str, told: &mut Vec<String>) -> Result<Memory, Bad> {
        let at = place(dir, who);
        for _ in 0..2 {
            let was = which(&at);
            match Memory::try_open(dir, &at, who, key, told) {
                // Somebody else may have put it aside in the meantime.
                Err(Bad::Damaged) if which(&at) == was => put_aside(&at, who)?,
                Err(Bad::Damaged) => {}
                other => return other,
            }
        }
        Err(Bad::Other("it is damaged".into()))
    }

    fn try_open(dir: &Path, at: &Path, who: &str, key: &str, told: &mut Vec<String>) -> Result<Memory, Bad> {
        let cannot = |e: std::io::Error| Bad::Other(format!("its file cannot be made: {}", e.kind()));
        let (folder, file) = (dir.join("memory"), at.exists());
        // It says that there was one. Another Tether may be making the first at this moment.
        let made = folder.join(format!("{who}.made"));
        std::fs::create_dir_all(&folder).map_err(cannot)?;
        if !file {
            let mut new = std::fs::OpenOptions::new();
            new.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut new, 0o600);
            match new.open(at) {
                Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(cannot(e)),
                _ => {}
            }
        }
        let is = which(at);
        let mut db = Connection::open_with_flags(at, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
        db.busy_timeout(BUSY)?;
        // What is forgotten is gone from the file at once: overwritten there, and in no second file. The
        // rest keeps words out of other files, and it small.
        db.execute_batch("PRAGMA secure_delete=ON; PRAGMA temp_store=MEMORY; PRAGMA cache_size=-1000;")?;
        db.query_row("PRAGMA journal_mode=DELETE", [], |_| Ok(()))?;
        if Memory::make(&mut db)? && made.exists() && damaged(dir, who).is_empty() {
            told.push("The file of its memory was taken away or emptied. A new one was filled from the talk.".into());
        }
        if !made.exists() {
            let _ = std::fs::write(&made, "");
        }
        let sound: String = db.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
        if sound != "ok" || db.prepare(&format!("SELECT {COLUMNS} FROM memory_chunks")).is_err() {
            return Err(Bad::Damaged);
        }
        // The index can be made anew from the texts.
        if db.execute("INSERT INTO memory_words(memory_words, rank) VALUES ('integrity-check', 1)", []).is_err_and(|e| matches!(Bad::from(e), Bad::Damaged)) {
            db.execute("INSERT INTO memory_words(memory_words) VALUES ('rebuild')", [])?;
        }
        let mut m = Memory { db, at: at.into(), is, who: who.into(), key: key.into(), seen: 0, has: HashSet::new(), apart: HashSet::new(), gone: 0 };
        m.look_through(told)?;
        Ok(m)
    }

    /// Makes the tables in an empty file. True: it was empty.
    fn make(db: &mut Connection) -> Result<bool, Bad> {
        // Two Tethers may do this at once.
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version: i64 = tx.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        let tables: i64 = tx.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get(0))?;
        match (version, tables) {
            (VERSION, 1..) => return Ok(false),
            (0, 0) => {}
            (v, _) if v > VERSION => return Err(Bad::Other("a newer Tether has made it".into())),
            _ => return Err(Bad::Damaged),
        }
        tx.execute_batch(include_str!("table.sql"))?;
        tx.pragma_update(None, "user_version", VERSION)?;
        tx.commit()?;
        Ok(true)
    }

    fn data_version(&self) -> Result<i64, Bad> {
        Ok(self.db.query_row("PRAGMA data_version", [], |r| r.get(0))?)
    }

    /// Before each use. False: another file lies there, or none, so it has to be opened anew.
    pub fn ready(&mut self, key: &str, told: &mut Vec<String>) -> Result<bool, Bad> {
        if which(&self.at) != self.is || self.key != key {
            return Ok(false);
        }
        if self.data_version()? != self.seen {
            self.look_through(told)?;
        }
        Ok(true)
    }

    /// Somebody else has written, another Tether or any program that runs as the person. Only what has
    /// Tether's mark stays in it. The rest is put aside in the same file until the person has seen it.
    fn look_through(&mut self, told: &mut Vec<String>) -> Result<(), Bad> {
        self.seen = self.data_version()?;
        self.has.clear();
        self.apart.clear();
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let s = Store { db: &tx, who: &self.who, kind: KIND, key: &self.key };
        let (mut there, mut foreign) = (HashSet::new(), Vec::new());
        {
            let mut q = tx.prepare(&format!("SELECT {COLUMNS} FROM memory_chunks WHERE persona_id=? AND kind=?"))?;
            for c in q.query_map([self.who.as_str(), KIND], Chunk::read)? {
                let c = c?;
                let own = c.is_own(&s);
                there.insert(c.id.clone());
                if !own {
                    foreign.push(c);
                }
            }
        }
        for c in &foreign {
            let row = json!({ "id": c.id, "logical": c.logical, "text": c.text, "meta": c.meta, "source": c.source, "at": c.at });
            tx.execute("INSERT INTO memory_foreign (persona_id, row) VALUES (?,?)", [&self.who, &row.to_string()])?;
            tx.execute("DELETE FROM memory_chunks WHERE n=?", [c.n])?;
        }
        let gone: Vec<String> = s.logged()?.into_iter().filter(|id| !there.contains(id)).collect();
        if !gone.is_empty() {
            told.push(format!("{} of its memory had been taken out by another program. What the talk still has of it is back.", pieces(gone.len())));
        }
        s.sets_aside(gone, "it was gone")?;
        s.sets_aside(foreign.into_iter().map(|c| c.id).collect(), "not written by Tether")?;
        s.repair()?;
        tx.commit()?;
        Ok(())
    }

    // ------------------------------------------------------------ what is said goes in

    pub fn lacks(&self, t: &Said) -> bool {
        !self.has.contains(&t.state())
    }

    /// Takes out what was forgotten, in every version, and what somebody else wrote in its place.
    pub fn forget(&mut self, gone: &Forgotten) -> Result<(), Bad> {
        if gone.count == self.gone {
            return Ok(());
        }
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let s = Store { db: &tx, who: &self.who, kind: KIND, key: &self.key };
        let mut ids = Vec::new();
        for turn in &gone.turns {
            for side in ["owner", "reply"] {
                let logical = format!("{}::{KIND}::{turn}-{side}", self.who);
                let mut q = tx.prepare_cached("SELECT id FROM memory_chunks WHERE persona_id=? AND kind=? AND logical_id=? LIMIT 1")?;
                ids.extend(q.query_map([self.who.as_str(), KIND, &logical], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?);
                tx.execute("DELETE FROM memory_foreign WHERE persona_id=? AND json_extract(row,'$.logical')=?", [&self.who, &logical])?;
            }
        }
        s.forget(&ids)?;
        tx.commit()?;
        self.gone = gone.count;
        Ok(())
    }

    /// Nobody has looked yet whether this one is out of the file.
    pub fn may_have(&self, turn: &str) -> bool {
        !self.apart.contains(turn)
    }

    /// Takes these turns out, because they belong into another file. What somebody else wrote stays aside
    /// until the person has seen it.
    pub fn moves(&mut self, turns: Vec<String>) -> Result<(), Bad> {
        if turns.is_empty() {
            return Ok(());
        }
        let turns: HashSet<String> = turns.into_iter().collect();
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let s = Store { db: &tx, who: &self.who, kind: KIND, key: &self.key };
        let begin = format!("{}::{KIND}::", self.who);
        let mut ids = Vec::new();
        for row in tx.prepare_cached("SELECT id, logical_id FROM memory_chunks WHERE persona_id=? AND kind=?")?.query_map([self.who.as_str(), KIND], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
            let (id, logical) = row?;
            if turn_of(&logical).strip_prefix(&begin).is_some_and(|t| turns.contains(t)) {
                ids.push(id);
            }
        }
        s.forget(&ids)?;
        tx.commit()?;
        self.has.retain(|(turn, ..)| !turns.contains(turn));
        self.apart.extend(turns);
        Ok(())
    }

    /// Each side of a turn once, however often this is called. `gone`: asked once nobody else can write.
    /// Another Tether may have forgotten one of these since they were read.
    pub fn save(&mut self, turns: Vec<Said>, gone: impl Fn() -> Arc<Forgotten>) -> Result<(), Bad> {
        if turns.is_empty() {
            return Ok(());
        }
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let s = Store { db: &tx, who: &self.who, kind: KIND, key: &self.key };
        let (mut new, gone) = (Vec::new(), gone());
        for t in turns.into_iter().filter(|t| !gone.turns.contains(&t.key)) {
            let state = t.state();
            let meta: BTreeMap<&str, String> = [
                ("session_id", t.session.clone().unwrap_or_default()),
                ("open", t.open.as_deref().map(list).unwrap_or_default()),
                ("about", t.about.clone().unwrap_or_default()),
                ("to", t.to.clone().unwrap_or_default()),
                ("whose", list(&t.whose)),
                ("pasted", if t.pasted > 0 { t.pasted.to_string() } else { String::new() }),
            ]
            .into_iter()
            .filter(|(_, v)| !v.is_empty())
            .collect();
            let id = |side: &str| format!("{}::{KIND}::{}-{side}", self.who, t.key);
            let chunk = |side: &str, text: &str, source: &str, at: u64| Chunk::new(&id(side), text, json!(meta), source, &iso(at), Some("turn"));
            if let Some(typed) = &t.typed {
                let c = chunk("owner", typed, "user", t.at);
                match head(&s, &c.logical)? {
                    None => drop(s.once(c)?),
                    // The person has said since then that a pasted part is their own words. What they took
                    // over from somebody else stays.
                    Some(h) if h.text != c.text && h.by == c.by => s.write(vec![c], How { force: false, reason: Some("the person said that these are their words") })?,
                    Some(_) => {}
                }
            }
            if let Some((at, text)) = &t.reply {
                let c = chunk("reply", text, "persona_self", *at);
                if head(&s, &c.logical)?.is_none() {
                    s.once(c)?;
                }
            }
            new.push(state);
        }
        tx.commit()?;
        for (turn, ..) in &new {
            self.apart.remove(turn);
        }
        self.has.extend(new);
        Ok(())
    }

    // ------------------------------------------------------------ and is found again

    /// How many turns there are, and since when.
    pub fn turns(&self) -> Result<(usize, u64), Bad> {
        let q = "SELECT count(DISTINCT substr(logical_id, 1, length(logical_id)-6)), min(created_at) FROM memory_chunks WHERE persona_id=? AND kind=? AND superseded_by IS NULL";
        let (n, since): (i64, Option<String>) = self.db.prepare_cached(q)?.query_row([self.who.as_str(), KIND], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok((n as usize, since.as_deref().and_then(parse_iso_ms).unwrap_or(0)))
    }

    /// The current pieces that these words find in this file.
    pub fn look(&self, q: &Search) -> Result<Looked, Bad> {
        const HERE: &str = "c.persona_id=?1 AND c.kind=?2 AND c.superseded_by IS NULL AND (?3 IS NULL OR (c.created_at >= date(?3,'-1 day') AND c.created_at < date(?4,'+2 day')))";
        let columns: String = COLUMNS.split(", ").map(|c| format!("c.{c}")).collect::<Vec<_>>().join(", ");
        let (from, until) = q.days.clone().unzip();
        let text = |s: &str| Sql::Text(s.into());
        let args = |last: Sql| vec![text(&self.who), text(KIND), from.clone().map_or(Sql::Null, Sql::Text), until.clone().map_or(Sql::Null, Sql::Text), last];
        let days = |c: &Chunk| q.days.as_ref().is_none_or(|(a, b)| parse_iso_ms(&c.at).map(said::day).is_some_and(|d| *a <= d && d <= *b));
        let mut found: HashMap<i64, Chunk> = HashMap::new();
        if q.words.is_empty() && q.short.is_empty() {
            let sql = format!("SELECT {columns} FROM memory_chunks c WHERE {HERE} ORDER BY c.created_at DESC, c.n DESC LIMIT ?5");
            for c in self.db.prepare_cached(&sql)?.query_map(params_from_iter(args(Sql::Integer(LOOKS))), Chunk::read)? {
                let c = c?;
                found.insert(c.n, c);
            }
        }
        let mut have = vec![0; q.words.len()];
        if !q.words.is_empty() {
            let any = q.words.iter().map(|w| format!("\"{w}\"")).collect::<Vec<_>>().join(" OR ");
            let sql = format!("SELECT {columns} FROM (SELECT c.n n, bm25(memory_words) r FROM memory_words JOIN memory_chunks c ON c.n=memory_words.rowid WHERE memory_words MATCH ?5 AND {HERE} ORDER BY r, c.n LIMIT {LOOKS}) f JOIN memory_chunks c ON c.n=f.n");
            for c in self.db.prepare_cached(&sql)?.query_map(params_from_iter(args(Sql::Text(any))), Chunk::read)? {
                let c = c?;
                found.insert(c.n, c);
            }
            // A word that is everywhere says little. How often it is there counts over all files.
            let mut q1 = self.db.prepare_cached("SELECT count(*) FROM memory_words WHERE memory_words MATCH ?")?;
            for (n, w) in have.iter_mut().zip(&q.words).filter(|_| !found.is_empty()) {
                *n = q1.query_row([format!("\"{w}\"")], |r| r.get::<_, i64>(0))? as usize;
            }
        }
        for w in &q.short {
            // SQLite knows small and capital letters only of these.
            let like = if w.is_ascii() { format!("%{w}%") } else { "%".into() };
            let sql = format!("SELECT {columns} FROM memory_chunks c WHERE {HERE} AND c.text LIKE ?5");
            let mut n = 0;
            for c in self.db.prepare_cached(&sql)?.query_map(params_from_iter(args(Sql::Text(like))), Chunk::read)? {
                let c = c?;
                if n < LOOKS && said::names(&c.text, &[w]) {
                    n += 1;
                    found.entry(c.n).or_insert(c);
                }
            }
        }
        let s = Store { db: &self.db, who: &self.who, kind: KIND, key: &self.key };
        let all = found.into_values().filter(|c| days(c) && c.is_own(&s)).collect();
        let pieces: i64 = self.db.prepare_cached("SELECT count(*) FROM memory_chunks")?.query_row([], |r| r.get(0))?;
        Ok(Looked { all, have, pieces: pieces as usize })
    }

    /// Both sides of a turn, as this one may see them.
    pub fn turn(&self, turn: &str, q: &Search) -> Result<Option<Turn>, Bad> {
        let s = Store { db: &self.db, who: &self.who, kind: KIND, key: &self.key };
        let side = |side: &str| -> Result<Option<Chunk>, Bad> { Ok(head(&s, &format!("{turn}-{side}"))?.filter(|c| c.is_own(&s))) };
        let (owner, reply) = (side("owner")?, side("reply")?);
        // One side may know more than the other: it was written anew since.
        if owner.iter().chain(&reply).any(|c| shut(c, q)) {
            return Ok(None);
        }
        let reply = reply.filter(|c| !elsewhere(c, q));
        // What the person took over from somebody else may be a piece by itself.
        let alone = if owner.is_none() && reply.is_none() { head(&s, turn)?.filter(|c| c.is_own(&s)) } else { None };
        let (owner, reply) = match alone {
            Some(c) if c.source == "user" => (Some(c), None),
            Some(c) => (None, Some(c)),
            None => (owner, reply),
        };
        let Some(any) = owner.as_ref().or(reply.as_ref()) else { return Ok(None) };
        let hides = reply.as_ref().is_some_and(|c| closed(c, q));
        Ok(Some(Turn {
            at: turn.rsplit("::t-").next().and_then(|t| t.split('-').next()?.parse().ok()).or(parse_iso_ms(&any.at)).unwrap_or(0),
            pasted: any.meta["pasted"].as_str().and_then(|n| n.parse().ok()).unwrap_or(0),
            to: any.meta["to"].as_str().map(Into::into),
            owner: owner.map(|c| c.text),
            reply: reply.filter(|_| !hides).map(|c| c.text),
            hides,
        }))
    }

    /// These were of use, so they stay longer.
    pub fn recalled(&mut self, ids: &[String]) -> Result<(), Bad> {
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        Store { db: &tx, who: &self.who, kind: KIND, key: &self.key }.recalled(ids, &iso(shelf::now()))?;
        Ok(tx.commit()?)
    }

    // ------------------------------------------------------------ what somebody else wrote

    /// One line for each, as they came.
    pub fn foreign(&self) -> Result<String, Bad> {
        let mut q = self.db.prepare_cached("SELECT row FROM memory_foreign WHERE persona_id=? ORDER BY n")?;
        let all = q.query_map([&self.who], |r| Ok(r.get::<_, String>(0)? + "\n"))?.collect::<Result<_, _>>()?;
        Ok(all)
    }

    /// The person has seen them. `take`: they count from now on, each as the newest version of what it
    /// says it is. `still`: they are the ones that were seen.
    pub fn decide(&mut self, take: bool, still: impl Fn(&str) -> bool) -> Result<bool, Bad> {
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let s = Store { db: &tx, who: &self.who, kind: KIND, key: &self.key };
        let rows: Vec<String> = tx.prepare("SELECT row FROM memory_foreign WHERE persona_id=? ORDER BY n")?.query_map([&self.who], |r| r.get(0))?.collect::<Result<_, _>>()?;
        if !still(&rows.iter().map(|r| format!("{r}\n")).collect::<String>()) {
            return Ok(false);
        }
        for row in rows.iter().filter(|_| take) {
            let v: Value = serde_json::from_str(row).unwrap_or_default();
            let t = |k: &str| v[k].as_str().unwrap_or_default();
            // One that is there and says the same needs no second version.
            if head(&s, t("logical"))?.is_some_and(|h| h.text == t("text")) {
                continue;
            }
            let meta = if v["meta"].is_object() { v["meta"].clone() } else { json!({}) };
            let at = parse_iso_ms(t("at")).map_or_else(|| iso(shelf::now()), iso);
            let mut c = Chunk::new(t("id"), t("text"), meta, if t("source") == "persona_self" { "persona_self" } else { "user" }, &at, Some("outside"));
            c.logical = t("logical").into();
            if tx.prepare_cached("SELECT 1 FROM memory_chunks WHERE id=? AND logical_id<>?")?.exists([&c.id, &c.logical])? {
                c.id = format!("{}::{KIND}::outside-{}", self.who, crate::persona::who::random_hex(8));
            }
            s.write(vec![c], How { force: false, reason: Some("the person took it over") })?;
        }
        tx.execute("DELETE FROM memory_foreign WHERE persona_id=?", params![self.who])?;
        tx.commit()?;
        Ok(true)
    }
}

/// What one file has for some words.
pub struct Looked {
    all: Vec<Chunk>,
    /// In so many pieces each of the words stands.
    have: Vec<usize>,
    pieces: usize,
}

/// Ids as they stand beside a piece. None of them is said too, so that a missing field means that nobody knows.
fn list(ids: &[String]) -> String {
    if ids.is_empty() { "-".into() } else { ids.join(",") }
}

fn listed(v: &Value) -> Option<Vec<&str>> {
    v.as_str().filter(|s| !s.is_empty()).map(|s| if s == "-" { Vec::new() } else { s.split(',').collect() })
}

/// What the talk itself says of the turn that this piece is from.
fn talk_of<'a>(c: &Chunk, q: &'a Search) -> Option<&'a Facts> {
    q.now.get(turn_of(&c.logical).rsplit("::").next().unwrap_or_default())
}

/// The person has looked at it and said that it counts.
fn taken(c: &Chunk) -> bool {
    c.by.as_deref() == Some("outside")
}

/// It is about a project that is closed now, or nobody can say that it is not. The talk is asked first. Another
/// Tether may have written more beside the piece than this one knows, so both have to allow it.
fn shut(c: &Chunk, q: &Search) -> bool {
    let is_open = |p: &str| q.open.iter().any(|o| o == p);
    let (talk, beside) = (talk_of(c, q), listed(&c.meta["whose"]));
    if talk.is_none() && beside.is_none() && !taken(c) {
        return true;
    }
    let file = c.logical.split("::").next().unwrap_or_default();
    let named = talk.is_some_and(|t| t.file != file || !t.whose.iter().all(|p| is_open(p)));
    if named || beside.is_some_and(|w| !w.into_iter().all(is_open)) {
        return true;
    }
    // A name that nobody knew when it was said. What the person says to the one of a project itself is for that one.
    let to_itself = q.single && !elsewhere(c, q) && talk.is_some_and(|t| t.to == file);
    !to_itself && q.closed.iter().any(|k| k.is_named(&c.text))
}

/// A reply that was given while a project was open that is closed now may be about that one. So may one of
/// which nobody knows what was open.
fn closed(c: &Chunk, q: &Search) -> bool {
    if !c.logical.ends_with("-reply") {
        return false;
    }
    let all = |open: Vec<&str>| open.iter().all(|p| q.open.iter().any(|o| o == p));
    match talk_of(c, q) {
        Some(t) => !t.open.as_ref().is_some_and(|o| all(o.iter().map(String::as_str).collect())),
        None => !taken(c) && !listed(&c.meta["open"]).is_some_and(all),
    }
}

/// What another persona answered, for one that sees a single project: that one may know of others.
fn elsewhere(c: &Chunk, q: &Search) -> bool {
    let file = c.logical.split("::").next().unwrap_or_default();
    let other = match talk_of(c, q) {
        Some(t) => t.to != file,
        None => !c.meta["to"].is_null() || taken(c),
    };
    q.single && c.source == "persona_self" && other
}

/// The best turns of all files together, as if they were one. The number says which file.
pub fn best(files: &[Looked], q: &Search) -> Best {
    let now = shelf::now();
    let mut out = Best::default();
    // How alike the words are, as SQLite does it for one file (bm25).
    let pieces: usize = files.iter().map(|f| f.pieces).sum();
    let rare = |i: usize| {
        let n = files.iter().map(|f| f.have[i]).sum::<usize>() as f64;
        ((pieces as f64 - n + 0.5) / (n + 0.5)).ln().max(1e-6)
    };
    let rare: Vec<f64> = (0..q.words.len()).map(rare).collect();
    let each = || files.iter().enumerate().flat_map(|(f, l)| l.all.iter().map(move |c| (f, c)));
    let long = |c: &Chunk| c.text.chars().count() as f64;
    let middle = each().map(|(_, c)| long(c)).sum::<f64>() / each().count().max(1) as f64;
    let words = |c: &Chunk| {
        let text = c.text.to_lowercase();
        let one = |(w, rare): (&String, &f64)| {
            let n = text.matches(w.as_str()).count() as f64;
            rare * n * 2.2 / (n + 1.2 * (0.25 + 0.75 * long(c) / middle.max(1.0)))
        };
        q.words.iter().zip(&rare).map(one).sum::<f64>()
    };
    let all: Vec<(usize, &Chunk, f64)> = each().map(|(f, c)| (f, c, words(c))).collect();
    let most = all.iter().map(|a| a.2).fold(0.0, f64::max);
    let none = q.words.is_empty() && q.short.is_empty();
    let mut turns: BTreeMap<(String, usize), (f64, Vec<String>)> = BTreeMap::new();
    let (mut hidden, mut away) = (HashSet::new(), HashSet::new());
    for (f, c, words) in all {
        if elsewhere(c, q) {
            continue;
        }
        // The scope in front of it does not count: the time comes first.
        let turn = (turn_of(&c.logical).to_string(), f);
        if shut(c, q) {
            away.insert(turn);
            continue;
        }
        if closed(c, q) {
            hidden.insert(turn);
            continue;
        }
        if q.not_in.as_deref().is_some_and(|s| c.meta["session_id"] == s) {
            out.here = true;
            continue;
        }
        let mut alike = if none { BEST } else if most > 0.0 { BEST * words / most } else { 0.0 };
        if q.short.iter().any(|w| said::names(&c.text, &[w])) {
            alike = alike.max(SHORT);
        }
        let last = c.again.as_deref().and_then(parse_iso_ms).or(parse_iso_ms(&c.at)).unwrap_or(0);
        let hours = now.saturating_sub(last) as f64 / 3_600_000.0;
        let sum = rules::sum(alike, rules::kept(hours, c.strength), c.meta["importance"].as_str());
        let e = turns.entry(turn).or_insert((sum, Vec::new()));
        e.0 = e.0.max(sum);
        e.1.push(c.id.clone());
    }
    out.shut = away.len();
    out.hidden = hidden.iter().filter(|t| !turns.contains_key(*t)).count();
    let mut order: Vec<((String, usize), (f64, Vec<String>))> = turns.into_iter().collect();
    let when = |t: &(String, usize)| t.0.rsplit("::").next().unwrap_or_default().to_string();
    order.sort_by(|a, b| {
        let newer = when(&b.0).cmp(&when(&a.0));
        // Only a time was asked for: the newest of it, by the clock.
        if none { newer } else { b.1 .0.total_cmp(&a.1 .0).then(newer) }
    });
    out.more = order.len().saturating_sub(q.most);
    order.truncate(q.most);
    out.turns = order.into_iter().map(|((turn, file), (_, ids))| (file, turn, ids)).collect();
    out
}

/// The version that counts.
fn head(s: &Store, logical: &str) -> Result<Option<Chunk>, Bad> {
    Ok(s.select("persona_id=? AND kind=? AND logical_id=? AND superseded_by IS NULL", [s.who, s.kind, logical])?.pop())
}

/// Both sides have as many letters.
fn turn_of(logical: &str) -> &str {
    logical.strip_suffix("-owner").or(logical.strip_suffix("-reply")).unwrap_or(logical)
}

fn pieces(n: usize) -> String {
    if n == 1 { "One piece".into() } else { format!("{n} pieces") }
}
