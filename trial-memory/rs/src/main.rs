//! The rules of persona-core's typed stores, written anew on the same table. A trial.

mod rules;

use std::collections::HashSet;
use std::io::{BufRead, Write};

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

use rules::{fingerprint, Chunk, Store};

const P: &str = "trial";

/// Seconds since 1970 as "2026-01-01T00:00:00.000000Z", and back.
pub fn iso(t: f64) -> String {
    let us = (t * 1e6).round() as i64;
    let (days, us) = (us.div_euclid(86_400_000_000), us.rem_euclid(86_400_000_000));
    let z = days + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + i64::from(m <= 2);
    let s = us / 1_000_000;
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:06}Z", s / 3600, s / 60 % 60, s % 60, us % 1_000_000)
}

pub fn seconds(s: &str) -> f64 {
    let n = |a: usize, b: usize| s.get(a..b).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
    let (y, m, d) = (n(0, 4), n(5, 7), n(8, 10));
    let y = if m <= 2 { y - 1 } else { y };
    let (era, yoe) = (y.div_euclid(400), y.rem_euclid(400));
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    (days * 86_400 + n(11, 13) * 3600 + n(14, 16) * 60 + n(17, 19)) as f64 + n(20, 26) as f64 / 1e6
}

fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64()
}

fn words_of(text: &str, how: &str) -> Vec<String> {
    let little: HashSet<&str> = include_str!("../../little.txt").split_whitespace().collect();
    let text = text.to_lowercase();
    let mut out: Vec<String> = Vec::new();
    for w in text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty() && (how == "words" || !little.contains(w))) {
        let c: Vec<char> = w.chars().collect();
        match how {
            "grams" => out.extend(c.windows(3).map(|g| g.iter().collect())),
            "stems" if c.len() > 4 => out.push(c[..c.len() - if c.len() > 5 { 2 } else { 1 }].iter().collect()),
            _ => out.push(w.into()),
        }
    }
    let mut seen = HashSet::new();
    out.retain(|w| w.chars().count() >= 3 && seen.insert(w.clone()));
    out
}

struct Hit {
    id: String,
    text: String,
    created: String,
    alike: f64,
    kept: f64,
    weight: f64,
}

/// The best `most` by words, each with how much is left of it (persona.stores.lifecycle.retention).
fn found(db: &Connection, kind: &str, text: &str, how: &str, most: usize) -> rusqlite::Result<Vec<Hit>> {
    let words: Vec<String> = words_of(text, how).iter().map(|w| format!("\"{w}\"")).collect();
    if words.is_empty() {
        return Ok(vec![]);
    }
    let mut q = db.prepare_cached(
        "SELECT c.id, c.text, c.created_at, c.strength, c.last_recalled_at, f.r, c.metadata FROM (SELECT m.n n, bm25(memory_words) r \
         FROM memory_words JOIN memory_chunks m ON m.n=memory_words.rowid WHERE memory_words MATCH ? AND m.persona_id=? \
         AND m.kind=? AND m.superseded_by IS NULL ORDER BY r, m.n LIMIT ?) f JOIN memory_chunks c ON c.n=f.n ORDER BY f.r, f.n",
    )?;
    let (mut best, t) = (None, now());
    let rows = q.query_map(params![words.join(" OR "), P, kind, most as i64], |r| {
        let (created, strength, again, rank): (String, f64, Option<String>, f64) = (r.get(2)?, r.get::<_, i64>(3)? as f64, r.get(4)?, r.get(5)?);
        let hours = ((t - seconds(again.as_deref().unwrap_or(&created))) / 3600.0).max(0.0);
        let meta: Value = serde_json::from_str(&r.get::<_, String>(6)?).unwrap_or_default();
        let weight = meta["importance"].as_str().and_then(|w| w.trim().parse::<f64>().ok()).unwrap_or(0.0).clamp(0.0, 1.0);
        Ok(Hit { id: r.get(0)?, text: r.get(1)?, created, alike: 0.9 * (rank / *best.get_or_insert(rank)), kept: (-hours / (168.0 * strength.max(1.0))).exp(), weight })
    })?;
    rows.collect()
}

/// `old`: EpisodicStore.query. `sum`: persona.recall's composite. Else as found.
fn recall(db: &Connection, text: &str, how: &str, rank: &str, k: usize) -> rusqlite::Result<Vec<Hit>> {
    // The stores ask for three times as many, twice.
    let mut all = found(db, "episodic", text, how, if rank == "old" { 9 * k } else { 9 * k / 3 })?;
    all.truncate(3 * k);
    let score = |h: &Hit| match rank {
        "old" => h.alike * h.kept.max(0.1),
        "sum" => h.alike + 0.35 * h.kept + 0.35 * h.weight,
        _ => h.alike,
    };
    all.sort_by(|a, b| score(b).total_cmp(&score(a)));
    all.truncate(k);
    Ok(all)
}

fn answer(db: &mut Connection, q: &Value) -> rusqlite::Result<Value> {
    let s = |k: &str| q[k].as_str().unwrap_or_default();
    let how = q["how"].as_str().unwrap_or("stems");
    Ok(match s("op") {
        "load" => {
            let tx = db.transaction()?;
            for line in std::fs::read_to_string(s("file")).unwrap().lines() {
                let e: Value = serde_json::from_str(line).unwrap();
                let id = e["id"].as_str().unwrap();
                let t = iso(now() - e["days"].as_f64().unwrap() * 86_400.0);
                rules::insert(&tx, P, "episodic", &Chunk::new(id, e["text"].as_str().unwrap(), json!({}), "user", &t, Some("load")))?;
            }
            tx.commit()?;
            for i in 0..30 {
                let c = Chunk::new(&format!("{P}::self_facts::{i:04}"), &format!("Short answers, please, and the reason after them ({i})."), json!({}), "user", &iso(now()), None);
                let _ = Store { db, who: P, kind: "self_facts" }.write(c, false, None);
            }
            json!({ "rows": db.query_row("SELECT count(*) FROM memory_chunks WHERE kind='episodic'", [], |r| r.get::<_, i64>(0))? })
        }
        "save" => {
            let t = iso(now());
            let one = |who: &str, src: &str| Chunk::new(&format!("{P}::episodic::t-{}-{who}", q["turn"]), s(who), json!({}), src, &t, Some("turn"));
            json!({ "new": Store { db, who: P, kind: "episodic" }.once(&[one("owner", "user"), one("persona", "persona_self")])? })
        }
        "forget" => {
            let ids: Vec<String> = q["ids"].as_array().unwrap().iter().map(|i| format!("{P}::episodic::{}", i.as_str().unwrap())).collect();
            json!({ "gone": Store { db, who: P, kind: "episodic" }.forget(&ids).is_ok() })
        }
        "recall" => {
            let k = q["k"].as_u64().unwrap_or(8) as usize;
            json!({ "ids": recall(db, s("text"), how, q["rank"].as_str().unwrap_or("old"), k)?.into_iter().map(|h| h.id).collect::<Vec<_>>() })
        }
        "prepare" => {
            let texts = |kind: &str, more: &str| -> rusqlite::Result<Vec<(String, String, String)>> {
                let mut q = db.prepare_cached(&format!("SELECT id, text, created_at FROM memory_chunks WHERE persona_id=? AND kind=? AND superseded_by IS NULL {more}"))?;
                let rows = q.query_map([P, kind], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect();
                rows
            };
            let holds: Vec<String> = texts("self_facts", "")?.into_iter().map(|h| h.1).collect();
            let mut said: Vec<_> = recall(db, s("text"), how, "old", 8)?.into_iter().map(|h| (h.id, h.text, h.created)).collect();
            for new in texts("episodic", "ORDER BY created_at DESC, id DESC LIMIT 2")? {
                if said.iter().all(|x| x.0 != new.0) {
                    said.push(new);
                }
            }
            json!({ "holds": holds, "said": said.iter().map(|x| json!({ "at": x.2, "text": x.1 })).collect::<Vec<_>>() })
        }
        // What the index cannot find: words of one or two letters. A look at every row.
        "short" => {
            let mut q = db.prepare_cached("SELECT text FROM memory_chunks WHERE persona_id=? AND kind='episodic' AND superseded_by IS NULL AND text LIKE ?")?;
            let word = s("text").to_lowercase();
            let rows = q.query_map(params![P, format!("%{word}%")], |r| r.get::<_, String>(0))?;
            let n = rows.filter(|t| t.as_ref().is_ok_and(|t| t.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| w == word))).count();
            json!({ "found": n })
        }
        "rules" => json!({ "out": q["cases"].as_array().unwrap().iter().map(|c| rules::case(db, c)).collect::<rusqlite::Result<Vec<_>>>()? }),
        _ => json!({ "sqlite": rusqlite::version(), "packages": [], "sum": fingerprint("", &json!({})) }),
    })
}

fn main() {
    // `engine [delete] <file>`: with "delete" nothing that is forgotten stays in a second file.
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut db = Connection::open(args.last().expect("a file")).unwrap();
    let journal = if args.len() > 1 { "DELETE" } else { "WAL" };
    db.execute_batch(&format!("PRAGMA journal_mode={journal}; PRAGMA secure_delete=ON;")).unwrap();
    let there = db.query_row("SELECT 1 FROM sqlite_master WHERE name='memory_chunks'", [], |_| Ok(())).optional().unwrap();
    if there.is_none() {
        db.execute_batch(include_str!("../../table.sql")).unwrap();
        db.execute_batch("INSERT INTO memory_words(memory_words, rank) VALUES ('secure-delete', 1);").unwrap();
    }
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let mut out = answer(&mut db, &serde_json::from_str(&line).unwrap()).unwrap();
        out["ok"] = json!(true);
        println!("{out}");
        let _ = std::io::stdout().flush();
    }
}
