//! The rules of a memory: who may write what, versions, going back, forgetting, repair, and what comes
//! first when something is looked for. They are the rules of persona-core (MIT, see the README), and
//! its own stores say what has to come out: `tests/memory/rules.json`.
//!
//! Every function works inside a transaction that the caller has begun for writing. So a chain is read
//! and written in one go, and no second writer comes in between.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{params, Connection, Row};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use super::mark;
use crate::sessions::iso;
use crate::shelf;

/// What a chain is found by belongs to the talk it was said in, not to the words.
#[cfg_attr(not(test), allow(dead_code))]
const OF_ITS_TALK: [&str; 2] = ["conversation_id", "session_id"];
/// Hours after which a third is left of what nobody recalled.
const FADES: f64 = 168.0;
/// What is alike comes first; what is new or weighs more decides between equals.
const NEW: f64 = 0.35;
const WEIGHS: f64 = 0.35;

pub const COLUMNS: &str = "id, logical_id, version, text, metadata, prov_source, written_by, reason, created_at, content_hash, superseded_by, strength, last_recalled_at, mark, n";

/// One version of one piece.
#[derive(Clone, Debug, Default)]
pub struct Chunk {
    pub id: String,
    pub logical: String,
    pub text: String,
    pub meta: Value,
    /// `user`, `persona_self` or `system`.
    pub source: String,
    pub by: Option<String>,
    pub reason: Option<String>,
    pub at: String,
    // From here on only of one that was read.
    pub version: i64,
    pub next: Option<String>,
    pub strength: i64,
    pub again: Option<String>,
    hash: String,
    mark: String,
    pub n: i64,
}

impl Chunk {
    pub fn new(id: &str, text: &str, meta: Value, source: &str, at: &str, by: Option<&str>) -> Chunk {
        Chunk { id: id.into(), logical: id.into(), text: text.into(), meta, source: source.into(), at: at.into(), by: by.map(Into::into), ..Chunk::default() }
    }

    /// In the order of `COLUMNS`. What cannot be read is empty; its mark does not fit then.
    pub fn read(r: &Row) -> rusqlite::Result<Chunk> {
        let t = |n: usize| r.get::<_, Option<String>>(n).unwrap_or_default();
        let s = |n: usize| t(n).unwrap_or_default();
        let i = |n: usize| r.get::<_, i64>(n).unwrap_or_default();
        Ok(Chunk {
            id: s(0),
            logical: s(1),
            version: i(2),
            text: s(3),
            meta: serde_json::from_str(&s(4)).unwrap_or_default(),
            source: s(5),
            by: t(6),
            reason: t(7),
            at: s(8),
            hash: s(9),
            next: t(10),
            strength: i(11),
            again: t(12),
            mark: s(13),
            n: i(14),
        })
    }

    /// All that somebody could change to say something else. Not how often it was recalled.
    fn whole(&self, kind: &str) -> String {
        // In one order, however the row was read.
        let meta: Option<BTreeMap<_, _>> = self.meta.as_object().map(|m| m.iter().collect());
        json!([kind, self.id, self.logical, self.version, self.text, meta, self.source, self.by, self.reason, self.at]).to_string()
    }

    /// Tether has written it, as it stands there.
    pub fn is_own(&self, s: &Store) -> bool {
        self.hash == fingerprint(&self.text, &self.meta) && self.mark == mark(s.key, s.who, &self.whole(s.kind))
    }
}

#[derive(Debug)]
pub enum No {
    /// The rule that says no, by persona-core's own name for it.
    Rule(&'static str),
    Db(rusqlite::Error),
}

impl From<rusqlite::Error> for No {
    fn from(e: rusqlite::Error) -> No {
        No::Db(e)
    }
}

const NOT_ITSELF: No = No::Rule("PersonaSelfWriteForbiddenError");
const NOT_NOW: No = No::Rule("RuntimeWriteForbiddenError");
#[cfg_attr(not(test), allow(dead_code))]
const CHAIN: No = No::Rule("BrokenVersionChainError");

/// How somebody writes: `force` and a reason are asked of whoever is not the person.
#[derive(Clone, Copy, Default)]
pub struct How<'a> {
    pub force: bool,
    pub reason: Option<&'a str>,
}

/// What was said may be written down by all. What it is and holds to be true is the person's; it may
/// change that itself only with a reason, and when it is sure or says how it knows.
fn may(kind: &str, source: &str, how: How, meta: &Value) -> Result<(), No> {
    if kind == "episodic" || source == "user" {
        return Ok(());
    }
    if source != "persona_self" {
        return if how.force { Ok(()) } else { Err(NOT_NOW) };
    }
    let sure = || meta["confidence"].as_str().and_then(number).is_some_and(|c| c >= 0.8);
    let knows = || meta["epistemic"].as_str().is_some_and(|t| !t.trim().is_empty());
    let ok = how.force && how.reason.is_some_and(|r| !r.trim().is_empty()) && if kind == "self_facts" { sure() } else { knows() };
    if ok { Ok(()) } else { Err(NOT_ITSELF) }
}

fn number(s: &str) -> Option<f64> {
    s.trim().parse().ok()
}

/// As Python writes a text down in a list.
fn repr(s: &str, out: &mut String) {
    let q = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
    out.push(q);
    for c in s.chars() {
        match (c, c as u32) {
            ('\\', _) => out.push_str("\\\\"),
            ('\n', _) => out.push_str("\\n"),
            ('\r', _) => out.push_str("\\r"),
            ('\t', _) => out.push_str("\\t"),
            (c, _) if c == q => out.extend(['\\', c]),
            (_, n @ (0..=0x1f | 0x7f..=0xa0 | 0xad)) => *out += &format!("\\x{n:02x}"),
            // Not all that Python leaves out: enough for what Tether itself writes here.
            (_, n @ (0x2000..=0x200f | 0x2028..=0x202f | 0x205f..=0x206f | 0x3000 | 0xe000..=0xf8ff | 0xfeff)) => *out += &format!("\\u{n:04x}"),
            (c, _) => out.push(c),
        }
    }
    out.push(q);
}

/// The same as persona-core makes of it, so that one memory could be moved to the other.
fn fingerprint(text: &str, meta: &Value) -> String {
    let mut all: Vec<(&String, &str)> = meta.as_object().into_iter().flatten().map(|(k, v)| (k, v.as_str().unwrap_or_default())).collect();
    all.sort();
    let mut list = String::from("[");
    for (i, (k, v)) in all.into_iter().enumerate() {
        list += if i > 0 { ", (" } else { "(" };
        repr(k, &mut list);
        list += ", ";
        repr(v, &mut list);
        list.push(')');
    }
    list.push(']');
    let sum = Sha256::new().chain_update(text).chain_update([0]).chain_update(list).finalize();
    sum.iter().map(|b| format!("{b:02x}")).collect()
}

// ---------------------------------------------------------------- one chain

/// What is wrong with the versions of one piece.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Defect {
    None,
    /// One points to a version that is not there. Its order is known, so it can be put right.
    Dangling,
    /// A version is missing in the middle, or two have the same number. Nobody can say what it was.
    Missing,
    Twice,
    Crossed,
}

/// The versions in their order, and the links that are not as they should be.
fn diagnose(chain: &[Chunk]) -> (Defect, Vec<(String, Option<String>)>) {
    let is = |id: &String| chain.iter().any(|c| c.id == *id);
    let should = |i: usize| chain.get(i + 1).map(|c| c.id.clone());
    let wrong: Vec<(String, Option<String>)> = chain.iter().enumerate().filter(|(i, c)| c.next != should(*i)).map(|(i, c)| (c.id.clone(), should(i))).collect();
    let crossed = || chain.iter().enumerate().any(|(i, c)| c.next != should(i) && c.next.as_ref().is_some_and(is));
    let defect = if chain.windows(2).any(|w| w[0].version == w[1].version) {
        Defect::Twice
    } else if chain.iter().enumerate().any(|(i, c)| c.version != i as i64 + 1) {
        Defect::Missing
    } else if crossed() {
        Defect::Crossed
    } else if wrong.is_empty() {
        Defect::None
    } else {
        // Two that are both the newest: the table refuses them.
        Defect::Dangling
    };
    (defect, wrong)
}

// ---------------------------------------------------------------- the store

/// What stands in the log. It has no word of what was said.
struct Did<'a> {
    action: &'a str,
    source: &'a str,
    by: Option<&'a str>,
    reason: Option<&'a str>,
    ids: Vec<String>,
    logical: Vec<&'a str>,
    more: Value,
}

/// One kind of memory of one persona.
#[derive(Clone, Copy)]
pub struct Store<'a> {
    pub db: &'a Connection,
    pub who: &'a str,
    pub kind: &'a str,
    /// What Tether marks its own lines with.
    pub key: &'a str,
}

impl Store<'_> {
    fn log(&self, d: Did) -> rusqlite::Result<()> {
        let e = json!({
            "timestamp": iso(shelf::now()), "persona_id": self.who, "action": d.action, "store": self.kind, "source": d.source, "written_by": d.by,
            "reason": d.reason, "chunk_ids": d.ids, "logical_ids": d.logical, "metadata": d.more,
        });
        self.db.prepare_cached("INSERT INTO audit (persona_id,event) VALUES (?,?)")?.execute([self.who, &e.to_string()])?;
        Ok(())
    }

    fn put(&self, c: &Chunk) -> rusqlite::Result<()> {
        let sum = mark(self.key, self.who, &c.whole(self.kind));
        self.db
            .prepare_cached(
                "INSERT INTO memory_chunks (persona_id,kind,id,text,content_hash,metadata,logical_id,version,prov_source,written_at,written_by,reason,created_at,mark) \
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?10,?13)",
            )?
            .execute(params![self.who, self.kind, c.id, c.text, fingerprint(&c.text, &c.meta), c.meta.to_string(), c.logical, c.version, c.source, c.at, c.by, c.reason, sum])?;
        Ok(())
    }

    pub fn select(&self, which: &str, args: impl rusqlite::Params) -> rusqlite::Result<Vec<Chunk>> {
        let mut q = self.db.prepare_cached(&format!("SELECT {COLUMNS} FROM memory_chunks WHERE {which}"))?;
        let all = q.query_map(args, Chunk::read)?.collect();
        all
    }

    fn chain(&self, logical: &str) -> rusqlite::Result<Vec<Chunk>> {
        self.select("persona_id=? AND kind=? AND logical_id=? ORDER BY version", [self.who, self.kind, logical])
    }

    /// As a new version of its chain, or as the first.
    fn append(&self, c: &mut Chunk) -> rusqlite::Result<()> {
        let chain = self.chain(&c.logical)?;
        c.version = chain.iter().map(|c| c.version).max().unwrap_or(0) + 1;
        if chain.iter().any(|old| old.id == c.id) {
            c.id = format!("{}::{}::{}::v{:04}::{}", self.who, self.kind, c.logical, c.version, &fingerprint(&c.text, &c.meta)[..16]);
        }
        self.db
            .prepare_cached("UPDATE memory_chunks SET superseded_by=? WHERE persona_id=? AND kind=? AND logical_id=? AND superseded_by IS NULL")?
            .execute([&c.id, self.who, self.kind, &c.logical])?;
        self.put(c)
    }

    /// All of them, or none.
    pub fn write(&self, mut all: Vec<Chunk>, how: How) -> Result<(), No> {
        for c in &all {
            may(self.kind, &c.source, how, &c.meta)?;
        }
        for c in &mut all {
            c.reason = how.reason.map(Into::into);
            self.append(c)?;
        }
        let Some(first) = all.first() else { return Ok(()) };
        let ids = all.iter().map(|c| c.id.clone()).collect();
        self.log(Did { action: "write", source: &first.source, by: first.by.as_deref(), reason: how.reason, ids, logical: all.iter().map(|c| c.logical.as_str()).collect(), more: json!({}) })?;
        Ok(())
    }

    /// False: it is there already, in whatever version.
    pub fn once(&self, mut c: Chunk) -> rusqlite::Result<bool> {
        if self.db.prepare_cached("SELECT 1 FROM memory_chunks WHERE id=?")?.exists([&c.id])? {
            return Ok(false);
        }
        c.version = 1;
        self.put(&c)?;
        self.log(Did { action: "write", source: &c.source, by: c.by.as_deref(), reason: None, ids: vec![c.id.clone()], logical: vec![&c.logical], more: json!({}) })?;
        Ok(true)
    }

    #[cfg_attr(not(test), allow(dead_code))] // comes into use with what the person can do there
    pub fn history(&self, logical: &str) -> Result<Vec<Chunk>, No> {
        let chain = self.chain(logical)?;
        if diagnose(&chain).0 == Defect::None { Ok(chain) } else { Err(CHAIN) }
    }

    /// An older text comes forward as a new version. What another part finds a row by stays behind.
    #[cfg_attr(not(test), allow(dead_code))] // comes into use with what the person can do there
    pub fn back(&self, logical: &str, to: i64, source: &str, by: Option<&str>, how: How, at: &str) -> Result<(), No> {
        let chain = self.history(logical)?;
        let old = chain.iter().find(|c| c.version == to).ok_or(CHAIN)?;
        let mut meta: Map<String, Value> = old.meta.as_object().cloned().unwrap_or_default();
        meta.retain(|k, _| !OF_ITS_TALK.contains(&k.as_str()));
        let meta = Value::Object(meta);
        may(self.kind, source, how, &meta)?;
        let said = how.reason.map_or_else(|| format!("rollback to version {to}"), Into::into);
        let id = format!("{}::{}::{logical}::back-{}", self.who, self.kind, chain.len() + 1);
        let mut c = Chunk { logical: logical.into(), reason: Some(said.clone()), ..Chunk::new(&id, &old.text, meta, source, at, by) };
        self.append(&mut c)?;
        self.log(Did { action: "rollback", source, by, reason: Some(&said), ids: vec![c.id], logical: vec![logical], more: json!({ "to_version": to.to_string() }) })?;
        Ok(())
    }

    /// Every version of what these belong to.
    #[cfg_attr(not(test), allow(dead_code))] // comes into use with what the person can do there
    pub fn forget(&self, ids: &[String]) -> rusqlite::Result<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let mut gone: BTreeSet<String> = ids.iter().cloned().collect();
        for id in ids {
            let mut q = self.db.prepare_cached(
                "DELETE FROM memory_chunks WHERE persona_id=?1 AND kind=?2 AND logical_id=(SELECT logical_id FROM memory_chunks WHERE persona_id=?1 AND kind=?2 AND id=?3) RETURNING id",
            )?;
            for one in q.query_map([self.who, self.kind, id], |r| r.get(0))? {
                gone.insert(one?);
            }
        }
        self.log(Did { action: "remove_documents", source: "user", by: None, reason: None, ids: gone.into_iter().collect(), logical: vec![], more: json!({}) })
    }

    pub fn recalled(&self, ids: &[String], at: &str) -> rusqlite::Result<()> {
        if ids.is_empty() {
            return Ok(());
        }
        for id in ids {
            self.db.prepare_cached("UPDATE memory_chunks SET strength=strength+1, last_recalled_at=? WHERE persona_id=? AND kind=? AND id=?")?.execute([at, self.who, self.kind, id])?;
        }
        self.log(Did { action: "reinforce", source: "system", by: Some("episodic.reinforce"), reason: None, ids: ids.to_vec(), logical: vec![], more: json!({}) })
    }

    /// Puts right what can be put right without guessing, and leaves the rest as it is. How many it were.
    pub fn repair(&self) -> rusqlite::Result<usize> {
        // Only one that points somewhere can point nowhere.
        let which = "SELECT logical_id FROM memory_chunks WHERE persona_id=? AND kind=? GROUP BY logical_id HAVING count(superseded_by) > 0 ORDER BY min(n)";
        let all: Vec<String> = self.db.prepare_cached(which)?.query_map([self.who, self.kind], |r| r.get(0))?.collect::<Result<_, _>>()?;
        let mut done = 0;
        for logical in &all {
            let (defect, mut links) = diagnose(&self.chain(logical)?);
            if defect != Defect::Dangling {
                continue;
            }
            for (id, to) in &links {
                self.db.prepare_cached("UPDATE memory_chunks SET superseded_by=? WHERE persona_id=? AND kind=? AND id=?")?.execute(params![to, self.who, self.kind, id])?;
            }
            links.sort();
            let ids = links.into_iter().map(|l| l.0).collect();
            let why = "repaired a dangling_link version chain";
            self.log(Did { action: "repair", source: "user", by: Some("repair"), reason: Some(why), ids, logical: vec![logical], more: json!({ "defect": "dangling_link" }) })?;
            done += 1;
        }
        Ok(done)
    }

    /// Takes these out of the memory: Tether has not written them. Or they are gone, and it says so once.
    pub fn sets_aside(&self, ids: Vec<String>, why: &str) -> rusqlite::Result<()> {
        if ids.is_empty() {
            return Ok(());
        }
        self.log(Did { action: "remove_documents", source: "system", by: Some("outside"), reason: Some(why), ids, logical: vec![], more: json!({}) })
    }

    /// What should be there by the log.
    pub fn logged(&self) -> rusqlite::Result<BTreeSet<String>> {
        let mut there = BTreeSet::new();
        let mut q = self.db.prepare_cached("SELECT event FROM audit WHERE persona_id=? ORDER BY n")?;
        for e in q.query_map([self.who], |r| Ok(r.get::<_, String>(0).unwrap_or_default()))? {
            let e: Value = serde_json::from_str(&e?).unwrap_or_default();
            let ids = || e["chunk_ids"].as_array().into_iter().flatten().filter_map(Value::as_str);
            match e["action"].as_str().filter(|_| e["store"] == self.kind) {
                Some("write" | "rollback") => there.extend(ids().map(String::from)),
                Some("remove_documents") => ids().for_each(|i| {
                    there.remove(i);
                }),
                _ => {}
            }
        }
        Ok(there)
    }
}

// ---------------------------------------------------------------- what comes first

/// How much is left of it, from 1 down. A recall begins that anew, and each makes it fade slower.
pub fn kept(hours: f64, strength: i64) -> f64 {
    (-hours.max(0.0) / (FADES * strength.max(1) as f64)).exp()
}

/// `importance`: as it was written down with it, from 0 to 1.
pub fn sum(alike: f64, kept: f64, importance: Option<&str>) -> f64 {
    let weighs = importance.and_then(number).map_or(0.0, |w| 0_f64.max(1_f64.min(w)));
    alike + NEW * kept + WEIGHS * weighs
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The table as the store makes it.
    fn table() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("table.sql")).unwrap();
        db
    }

    fn text(v: &Value) -> Option<String> {
        v.as_str().map(Into::into)
    }

    /// One step of a case. What it gives is said in the same words as in `make_rules.py`.
    fn step(s: &Store, name: &str, step: &Value, now: &str) -> Result<Value, No> {
        let own = |v: &Value| v.as_str().map(|i| format!("{name}/{i}"));
        let source = match step["source"].as_str() {
            Some("self") => "persona_self",
            Some("system") => "system",
            _ => "user",
        };
        let how = How { force: step["force"] == true, reason: step["reason"].as_str() };
        let by = step["by"].as_str();
        let chunk = |c: &Value| {
            let meta = if c["meta"].is_object() { c["meta"].clone() } else { json!({}) };
            let mut new = Chunk::new(&own(&c["id"]).unwrap(), c["text"].as_str().unwrap(), meta, source, now, by);
            if let Some(of) = own(&c["of"]) {
                new.logical = of;
            }
            new
        };
        let at = |w: &Value| -> rusqlite::Result<String> { Ok(s.chain(&own(&w[0]).unwrap())?.into_iter().find(|c| Some(c.version) == w[1].as_i64()).unwrap().id) };
        let all = |k: &str| step[k].as_array().cloned().unwrap_or_default();
        let of = own(&step["of"]).unwrap_or_default();
        match step["do"].as_str().unwrap() {
            "write" => s.write(vec![chunk(step)], how)?,
            "batch" => s.write(all("all").iter().map(chunk).collect(), how)?,
            "rollback" => s.back(&of, step["to"].as_i64().unwrap(), source, by, how, now)?,
            "history" => return Ok(json!(s.history(&of)?.iter().map(|c| c.version).collect::<Vec<_>>())),
            "once" => return Ok(json!(s.once(chunk(step))?)),
            "reinforce" => s.recalled(&all("ids").iter().filter_map(own).collect::<Vec<_>>(), now)?,
            "forget" => {
                let mut ids = all("which").iter().map(at).collect::<Result<Vec<_>, _>>()?;
                ids.extend(all("ids").iter().filter_map(own));
                s.forget(&ids)?;
            }
            "repair" => return Ok(json!(s.repair()?)),
            // What a reader sees. persona-core reads a chain that has no newest version any more by its
            // highest one; Tether repairs it first, and then this is the same.
            "current" => {
                let rows = s.select("persona_id=? AND kind=? ORDER BY logical_id, version", [s.who, s.kind])?;
                let head = |c: &&Chunk| match rows.iter().any(|o| o.logical == c.logical && o.next.is_none()) {
                    true => c.next.is_none(),
                    false => rows.iter().all(|o| o.logical != c.logical || o.version <= c.version),
                };
                return Ok(json!(rows.iter().filter(head).map(|c| json!([c.logical, c.version])).collect::<Vec<_>>()));
            }
            "link" => {
                let to = if step["to"].is_array() { at(&step["to"])? } else { text(&step["to"]).unwrap() };
                s.db.execute("UPDATE memory_chunks SET superseded_by=? WHERE id=?", [to, at(&step["which"])?])?;
            }
            "lose" => drop(s.db.execute("DELETE FROM memory_chunks WHERE id=?", [at(&step["which"])?])?),
            other => panic!("{other}"),
        }
        Ok(json!("ok"))
    }

    fn outcome(case: &Value) -> Value {
        let (name, kind) = (case["name"].as_str().unwrap(), case["store"].as_str().unwrap());
        let (mut db, who) = (table(), format!("case-{name}"));
        let mut did = Vec::new();
        for one in case["steps"].as_array().unwrap() {
            let tx = db.transaction().unwrap();
            let s = Store { db: &tx, who: &who, kind, key: "key" };
            did.push(match step(&s, name, one, &iso(1_767_225_600_000 + 60_000 * did.len() as u64)) {
                Ok(v) => {
                    tx.commit().unwrap();
                    v
                }
                Err(No::Rule(r)) => json!(r),
                Err(No::Db(e)) => panic!("{name}: {e}"),
            });
        }
        let s = Store { db: &db, who: &who, kind, key: "key" };
        let rows = s.select("persona_id=? AND kind=? ORDER BY logical_id, version", [&who, kind]).unwrap();
        assert!(rows.iter().all(|c| c.is_own(&s)), "{name}");
        let next = |c: &Chunk| rows.iter().find(|o| Some(&o.id) == c.next.as_ref()).map(|o| o.version);
        let left: Vec<Value> = rows.iter().map(|c| json!([c.logical, c.version, next(c), c.text, c.meta, c.source, c.by, c.reason, c.hash, c.strength])).collect();
        let events: Vec<Value> = db.prepare("SELECT event FROM audit ORDER BY n").unwrap().query_map([], |r| r.get::<_, String>(0)).unwrap().map(|e| serde_json::from_str(&e.unwrap()).unwrap()).collect();
        let log: Vec<Value> = events.iter().map(|e| json!([e["action"], e["source"], e["written_by"], e["reason"], e["chunk_ids"].as_array().unwrap().len(), e["logical_ids"], e["metadata"]])).collect();
        json!({ "name": name, "did": did, "left": left, "log": log })
    }

    #[test]
    fn the_rules_are_those_of_persona_core() {
        let rules: Value = serde_json::from_str(include_str!("../../../tests/memory/rules.json")).unwrap();
        let (cases, out) = (rules["cases"].as_array().unwrap(), rules["out"].as_array().unwrap());
        assert!(cases.len() == out.len() && cases.len() >= 177);
        for (case, should) in cases.iter().zip(out) {
            assert_eq!(&outcome(case), should);
        }
    }

    #[test]
    fn what_comes_first_is_the_same_as_there() {
        let rules: Value = serde_json::from_str(include_str!("../../../tests/memory/rules.json")).unwrap();
        let near = |a: f64, b: &Value| (a - b.as_f64().unwrap()).abs() < 1e-9;
        for set in rules["scores"].as_array().unwrap() {
            let mut all: Vec<(usize, f64)> = Vec::new();
            for (i, c) in set["of"].as_array().unwrap().iter().enumerate() {
                let left = kept(c["again"].as_f64().or(c["hours"].as_f64()).unwrap(), c["strength"].as_i64().unwrap());
                assert!(near(left, &set["kept"][i]), "{c}");
                all.push((i, sum(c["relevance"].as_f64().unwrap(), left, c["importance"].as_str())));
            }
            all.sort_by(|a, b| b.1.total_cmp(&a.1));
            assert_eq!(json!(all.iter().map(|a| a.0).collect::<Vec<_>>()), set["order"], "{set}");
            assert!(all.iter().zip(set["score"].as_array().unwrap()).all(|(a, b)| near(a.1, b)), "{set}");
        }
    }
}
