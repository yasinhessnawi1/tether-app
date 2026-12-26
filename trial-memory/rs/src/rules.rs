//! Who may write what, versions, going back, forgetting and the log. Reading a chain and writing it is
//! one transaction, so a second writer can never come in between.

use rusqlite::{params, params_from_iter, Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

pub struct Chunk {
    pub id: String,
    pub logical: String,
    pub text: String,
    pub meta: Value,
    pub source: String,
    pub at: String,
    pub by: Option<String>,
}

impl Chunk {
    pub fn new(id: &str, text: &str, meta: Value, source: &str, at: &str, by: Option<&str>) -> Chunk {
        Chunk { id: id.into(), logical: id.into(), text: text.into(), meta, source: source.into(), at: at.into(), by: by.map(Into::into) }
    }
}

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

const SELF: &str = "PersonaSelfWriteForbiddenError";
const CHAIN: &str = "BrokenVersionChainError";

/// persona.stores.policy, with the tables of the three stores.
fn may(kind: &str, source: &str, force: bool, reason: Option<&str>, meta: &Value) -> Result<(), No> {
    if kind == "episodic" || source == "user" {
        return Ok(());
    }
    let ok = match source {
        "persona_self" => {
            let sure = || meta["confidence"].as_str().and_then(|c| c.trim().parse::<f64>().ok()).is_some_and(|c| c >= 0.8);
            let tagged = || meta["epistemic"].as_str().is_some_and(|t| !t.trim().is_empty());
            force && reason.is_some_and(|r| !r.trim().is_empty()) && if kind == "self_facts" { sure() } else { tagged() }
        }
        _ => force,
    };
    if ok { Ok(()) } else { Err(No::Rule(if source == "persona_self" { SELF } else { "RuntimeWriteForbiddenError" })) }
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

pub fn fingerprint(text: &str, meta: &Value) -> String {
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
    format!("{:x}", Sha256::new().chain_update(text).chain_update([0]).chain_update(list).finalize())
}

pub fn insert(db: &Connection, who: &str, kind: &str, c: &Chunk) -> rusqlite::Result<()> {
    put(db, who, kind, c, 1, None)
}

fn put(db: &Connection, who: &str, kind: &str, c: &Chunk, version: i64, reason: Option<&str>) -> rusqlite::Result<()> {
    db.prepare_cached(
        "INSERT INTO memory_chunks (persona_id,kind,id,text,content_hash,metadata,logical_id,version,prov_source,written_at,written_by,reason,created_at) \
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?10)",
    )?
    .execute(params![who, kind, c.id, c.text, fingerprint(&c.text, &c.meta), c.meta.to_string(), c.logical, version, c.source, c.at, c.by, reason])?;
    Ok(())
}

pub struct Store<'a> {
    pub db: &'a mut Connection,
    pub who: &'a str,
    pub kind: &'a str,
}

/// What stands in the log.
struct Did<'a> {
    action: &'a str,
    source: &'a str,
    by: Option<&'a str>,
    reason: Option<&'a str>,
    ids: Vec<String>,
    logical: Vec<&'a str>,
    more: Value,
}

fn log(db: &Connection, who: &str, kind: &str, d: Did) -> rusqlite::Result<()> {
    let e = json!({
        "timestamp": crate::iso(crate::now()), "persona_id": who, "action": d.action, "store": kind, "source": d.source, "written_by": d.by,
        "reason": d.reason, "chunk_ids": d.ids, "logical_ids": d.logical, "metadata": d.more,
    });
    db.prepare_cached("INSERT INTO audit (persona_id,event) VALUES (?,?)")?.execute([who, &e.to_string()])?;
    Ok(())
}

impl Store<'_> {
    fn begin(&mut self) -> rusqlite::Result<Transaction<'_>> {
        self.db.transaction_with_behavior(TransactionBehavior::Immediate)
    }

    /// As a new version of its chain, or the first.
    fn append(tx: &Connection, who: &str, kind: &str, c: &mut Chunk, reason: Option<&str>) -> rusqlite::Result<()> {
        let chain: Vec<(String, i64)> = tx
            .prepare_cached("SELECT id, version FROM memory_chunks WHERE persona_id=? AND kind=? AND logical_id=?")?
            .query_map([who, kind, &c.logical], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        let next = chain.iter().map(|c| c.1).max().unwrap_or(0) + 1;
        if chain.iter().any(|old| old.0 == c.id) {
            c.id = format!("{who}::{kind}::{}::v{next:04}::{}", c.logical, &fingerprint(&c.text, &c.meta)[..16]);
        }
        tx.prepare_cached("UPDATE memory_chunks SET superseded_by=? WHERE persona_id=? AND kind=? AND logical_id=? AND superseded_by IS NULL")?
            .execute([&c.id, who, kind, &c.logical])?;
        put(tx, who, kind, c, next, reason)
    }

    pub fn write(&mut self, mut c: Chunk, force: bool, reason: Option<&str>) -> Result<(), No> {
        may(self.kind, &c.source, force, reason, &c.meta)?;
        let (who, kind) = (self.who, self.kind);
        let tx = self.begin()?;
        Self::append(&tx, who, kind, &mut c, reason)?;
        log(&tx, who, kind, Did { action: "write", source: &c.source, by: c.by.as_deref(), reason, ids: vec![c.id.clone()], logical: vec![&c.logical], more: json!({}) })?;
        Ok(tx.commit()?)
    }

    pub fn history(&self, logical: &str) -> rusqlite::Result<Vec<i64>> {
        let mut q = self.db.prepare_cached("SELECT version FROM memory_chunks WHERE persona_id=? AND kind=? AND logical_id=? ORDER BY version")?;
        let all = q.query_map([self.who, self.kind, logical], |r| r.get(0))?.collect();
        all
    }

    /// An older text comes forward as a new version. What another part finds a row by stays behind.
    #[allow(clippy::too_many_arguments)]
    pub fn back(&mut self, logical: &str, to: i64, source: &str, by: Option<&str>, force: bool, reason: Option<&str>, at: &str) -> Result<(), No> {
        let (who, kind) = (self.who, self.kind);
        let tx = self.begin()?;
        let old: Option<(String, String)> = tx
            .query_row("SELECT text, metadata FROM memory_chunks WHERE persona_id=? AND kind=? AND logical_id=? AND version=?", params![who, kind, logical, to], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        let (text, meta) = old.ok_or(No::Rule(CHAIN))?;
        let mut meta: Map<String, Value> = serde_json::from_str(&meta).unwrap_or_default();
        meta.retain(|k, _| k != "conversation_id" && k != "session_id");
        let meta = Value::Object(meta);
        may(kind, source, force, reason, &meta)?;
        let next: i64 = tx.query_row("SELECT max(version)+1 FROM memory_chunks WHERE persona_id=? AND kind=? AND logical_id=?", [who, kind, logical], |r| r.get(0))?;
        let said = reason.map_or_else(|| format!("rollback to version {to}"), Into::into);
        let mut c = Chunk { logical: logical.into(), ..Chunk::new(&format!("{who}::{kind}::{logical}::back-{next}"), &text, meta, source, at, by) };
        Self::append(&tx, who, kind, &mut c, Some(&said))?;
        log(&tx, who, kind, Did { action: "rollback", source, by, reason: Some(&said), ids: vec![c.id], logical: vec![logical], more: json!({ "to_version": to.to_string() }) })?;
        Ok(tx.commit()?)
    }

    /// Every version of what these belong to.
    pub fn forget(&mut self, ids: &[String]) -> Result<(), No> {
        if ids.is_empty() {
            return Ok(());
        }
        let (who, kind) = (self.who, self.kind);
        let tx = self.begin()?;
        let marks = vec!["?"; ids.len()].join(",");
        let q = format!(
            "DELETE FROM memory_chunks WHERE persona_id=? AND kind=? AND logical_id IN \
             (SELECT logical_id FROM memory_chunks WHERE persona_id=? AND kind=? AND id IN ({marks})) RETURNING id"
        );
        let args = [who, kind, who, kind].into_iter().chain(ids.iter().map(String::as_str));
        let gone = tx.prepare(&q)?.query_map(params_from_iter(args), |r| r.get(0))?.collect::<Result<Vec<String>, _>>()?;
        log(&tx, who, kind, Did { action: "remove_documents", source: "user", by: None, reason: None, ids: gone, logical: vec![], more: json!({}) })?;
        Ok(tx.commit()?)
    }

    /// All of them, or nothing when the first is there.
    pub fn once(&mut self, all: &[Chunk]) -> rusqlite::Result<bool> {
        let (who, kind) = (self.who, self.kind);
        let tx = self.begin()?;
        if tx.query_row("SELECT 1 FROM memory_chunks WHERE id=?", [&all[0].id], |_| Ok(())).optional()?.is_some() {
            return Ok(false);
        }
        for c in all {
            put(&tx, who, kind, c, 1, None)?;
            log(&tx, who, kind, Did { action: "write", source: &c.source, by: c.by.as_deref(), reason: None, ids: vec![c.id.clone()], logical: vec![&c.logical], more: json!({}) })?;
        }
        tx.commit()?;
        Ok(true)
    }

    pub fn recalled(&mut self, ids: &[String], at: &str) -> rusqlite::Result<()> {
        let (who, kind) = (self.who, self.kind);
        let tx = self.begin()?;
        for id in ids {
            tx.prepare_cached("UPDATE memory_chunks SET strength=strength+1, last_recalled_at=? WHERE persona_id=? AND kind=? AND id=?")?.execute([at, who, kind, id])?;
        }
        log(&tx, who, kind, Did { action: "reinforce", source: "system", by: Some("episodic.reinforce"), reason: None, ids: ids.to_vec(), logical: vec![], more: json!({}) })?;
        tx.commit()
    }
}

/// One case of rules.json, answered in the same words as py/engine.py.
pub fn case(db: &mut Connection, case: &Value) -> rusqlite::Result<Value> {
    let (name, kind) = (case["name"].as_str().unwrap(), case["store"].as_str().unwrap());
    let who = format!("case-{name}");
    let own = |v: &Value| v.as_str().map(|i| format!("{name}/{i}"));
    let ok = |r: Result<(), No>| match r {
        Ok(()) => Ok(json!("ok")),
        Err(No::Rule(r)) => Ok(json!(r)),
        Err(No::Db(e)) => Err(e),
    };
    let mut did: Vec<Value> = Vec::new();
    for s in case["steps"].as_array().unwrap() {
        let at = crate::iso(1_767_225_600.0 + 60.0 * did.len() as f64);
        let source = match s["source"].as_str() {
            Some("self") => "persona_self",
            Some("system") => "system",
            _ => "user",
        };
        let (by, reason, force) = (s["by"].as_str(), s["reason"].as_str(), s["force"] == true);
        let chunk = || {
            let meta = if s["meta"].is_object() { s["meta"].clone() } else { json!({}) };
            let mut c = Chunk::new(&own(&s["id"]).unwrap(), s["text"].as_str().unwrap(), meta, source, &at, by);
            if let Some(of) = own(&s["of"]) {
                c.logical = of;
            }
            c
        };
        let of = own(&s["of"]).unwrap_or_default();
        let mut store = Store { db: &mut *db, who: &who, kind };
        did.push(match s["do"].as_str().unwrap() {
            "write" => ok(store.write(chunk(), force, reason))?,
            "rollback" => ok(store.back(&of, s["to"].as_i64().unwrap(), source, by, force, reason, &at))?,
            "history" => json!(store.history(&of)?),
            "once" => json!(store.once(&[chunk()])?),
            "reinforce" => {
                let ids: Vec<String> = s["ids"].as_array().unwrap().iter().filter_map(own).collect();
                store.recalled(&ids, &at)?;
                json!("ok")
            }
            _ => {
                let mut ids: Vec<String> = Vec::new();
                for w in s["which"].as_array().unwrap() {
                    let q = "SELECT id FROM memory_chunks WHERE persona_id=? AND kind=? AND logical_id=? AND version=?";
                    ids.extend(store.db.query_row(q, params![who, kind, own(&w[0]), w[1].as_i64()], |r| r.get::<_, String>(0)).optional()?);
                }
                ok(store.forget(&ids))?
            }
        });
    }
    let left: Vec<Value> = db
        .prepare(
            "SELECT c.logical_id, c.version, n.version, c.text, c.metadata, c.prov_source, c.written_by, c.reason, c.content_hash, c.strength FROM memory_chunks c \
             LEFT JOIN memory_chunks n ON n.id=c.superseded_by WHERE c.persona_id=? AND c.kind=? ORDER BY c.logical_id, c.version",
        )?
        .query_map([who.as_str(), kind], |r| {
            let t = |n: usize| r.get::<_, Option<String>>(n);
            let i = |n: usize| r.get::<_, Option<i64>>(n);
            let meta: Value = serde_json::from_str(&t(4)?.unwrap_or_default()).unwrap_or_default();
            Ok(json!([t(0)?, i(1)?, i(2)?, t(3)?, meta, t(5)?, t(6)?, t(7)?, t(8)?, i(9)?]))
        })?
        .collect::<Result<_, _>>()?;
    let log: Vec<Value> = db
        .prepare("SELECT event FROM audit WHERE persona_id=? ORDER BY n")?
        .query_map([who.as_str()], |r| {
            let e: Value = serde_json::from_str(&r.get::<_, String>(0)?).unwrap_or_default();
            Ok(json!([e["action"], e["source"], e["written_by"], e["reason"], e["chunk_ids"].as_array().map_or(0, Vec::len), e["logical_ids"], e["metadata"]]))
        })?
        .collect::<Result<_, _>>()?;
    Ok(json!({ "name": name, "did": did, "left": left, "log": log }))
}
