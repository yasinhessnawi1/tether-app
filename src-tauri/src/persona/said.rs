//! What sessions and notes say, made ready to be passed on: short, without control characters,
//! without what looks like a key, and always with where it came from.

use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::os;

/// Text from outside. It is never the person's word, so it never stands anywhere without this.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reported {
    pub from: String,
    pub at: String,
    pub text: String,
    /// There was more.
    pub cut: bool,
}

/// In place of a line with something that looks like a key.
pub const LEFT_OUT: &str = "[left out]";
/// Notes are short. A longer one is no note.
const MOST: u64 = 256 * 1024;

/// Characters that show nothing and can make a line read as something else.
fn unseen(c: char) -> bool {
    c.is_control() || matches!(c, '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
}

/// At most this many characters, and whether that cut something.
pub fn cut(s: &str, most: usize) -> (String, bool) {
    if s.chars().count() <= most {
        return (s.to_string(), false);
    }
    (s.chars().take(most.saturating_sub(1)).collect::<String>().trim_end().to_string() + "…", true)
}

/// One line without control characters.
pub fn one_line(s: &str, most: usize) -> String {
    let spaced: String = s.chars().map(|c| if unseen(c) { ' ' } else { c }).collect();
    cut(&spaced.split_whitespace().collect::<Vec<_>>().join(" "), most).0
}

/// The same with its lines.
pub fn lines(s: &str) -> String {
    s.replace("\r\n", "\n").chars().filter(|c| *c == '\n' || !unseen(*c)).collect()
}

/// Lines with what looks like a key or a password become `LEFT_OUT`. A net, not a proof: a secret
/// that looks like an ordinary word goes through it.
pub fn without_keys(s: &str) -> String {
    let mut out = Vec::new();
    let mut inside = false;
    for line in s.split('\n') {
        if inside {
            inside = !line.contains("-----END");
        } else if line.contains("-----BEGIN") {
            inside = !line.contains("-----END");
            out.push(LEFT_OUT);
        } else {
            out.push(if has_key(line) { LEFT_OUT } else { line });
        }
    }
    out.join("\n")
}

fn has_key(line: &str) -> bool {
    let words = line.split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')));
    // How each begins, and how long it is at least with that.
    const BEGIN: [(&str, usize); 9] = [("sk-", 15), ("ghp_", 14), ("gho_", 14), ("ghs_", 14), ("github_pat_", 20), ("glpat-", 16), ("xox", 14), ("AKIA", 16), ("AIza", 30)];
    let known = |w: &str| BEGIN.iter().any(|(b, n)| w.len() >= *n && w.starts_with(b)) || (w.starts_with("eyJ") && w.matches('.').count() >= 2);
    words.into_iter().any(known) || is_named(line)
}

/// `password: something`, also as JSON or in bold.
fn is_named(line: &str) -> bool {
    let low = line.to_ascii_lowercase();
    let filler = |c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '`' | '*');
    ["password", "passwd", "secret", "token", "apikey", "api_key", "api-key", "api key"].iter().any(|name| {
        low.match_indices(name).any(|(at, _)| {
            let rest = low[at + name.len()..].trim_start_matches(filler);
            let Some(value) = rest.strip_prefix([':', '=']) else { return false };
            value.trim_start_matches(filler).chars().take_while(|c| !c.is_whitespace()).count() >= 8
        })
    })
}

/// For a title or a question of a session.
pub fn quote(s: &str, most: usize) -> String {
    one_line(&without_keys(s), most)
}

/// The text of the last answer in the main conversation, and when it was given. `tail` is the end of
/// a transcript and may begin in the middle of a line. None: there is none in it.
pub fn last_answer(tail: &[u8]) -> Option<(String, u64)> {
    let is = |v: &Value, k: &str| v[k].as_bool() == Some(true);
    // What Claude Code writes itself, at a limit or an error, is no answer.
    let own = |v: &Value| v["type"] == "assistant" && !is(v, "isSidechain") && !is(v, "isApiErrorMessage") && v["message"]["model"] != "<synthetic>";
    let text = |v: &Value| -> String {
        let parts = v["message"]["content"].as_array().into_iter().flatten().filter(|p| p["type"] == "text");
        parts.filter_map(|p| p["text"].as_str()).map(str::trim).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n")
    };
    // A line that was cut off is not JSON.
    let all: Vec<Value> = tail.split(|b| *b == b'\n').filter_map(|l| serde_json::from_slice(l).ok()).filter(own).collect();
    let last = all.iter().rev().find(|v| !text(v).is_empty())?;
    // One answer may stand in several lines, which share its id.
    let id = &last["message"]["id"];
    let mut parts: Vec<String> = all.iter().filter(|v| id.is_string() && v["message"]["id"] == *id).map(text).filter(|t| !t.is_empty()).collect();
    if parts.is_empty() {
        parts.push(text(last));
    }
    let at = last["timestamp"].as_str().and_then(crate::sessions::parse_iso_ms).unwrap_or(0);
    Some((parts.join("\n\n"), at))
}

/// The page in `docs` that says where the project stands, by the rules of `src/docs/pure.ts`.
pub fn status_file(docs: &Path) -> Option<PathBuf> {
    let mut files: Vec<(String, PathBuf)> = std::fs::read_dir(docs)
        .ok()?
        .flatten()
        .map(|e| (e.file_name().to_string_lossy().to_lowercase(), e.path()))
        .filter(|(_, p)| p.is_file())
        .collect();
    files.sort();
    let rules: [fn(&str) -> bool; 4] = [|n| n == "state.md", |n| n == "continuation.md", |n| n.ends_with("status.md"), |n| n == "readme.md"];
    rules.iter().find_map(|fits| files.iter().find(|(n, _)| fits(n))).map(|(_, p)| p.clone())
}

/// What stands under the first heading that names one of `words`, with the smaller headings in it.
pub fn part_named(md: &str, words: &[&str]) -> Option<String> {
    let mut found: Option<(usize, Vec<&str>)> = None;
    let mut code = false;
    for line in md.lines() {
        let start = line.trim_start();
        if start.starts_with("```") || start.starts_with("~~~") {
            code = !code;
        }
        let level = if code { 0 } else { heading(line) };
        match &mut found {
            Some((deep, part)) => {
                if level == 0 || level > *deep {
                    part.push(line);
                    continue;
                }
                if part.iter().any(|l| !l.trim().is_empty()) {
                    break;
                }
                // Nothing stood there. The next one may say more.
                found = None;
            }
            None if level == 0 => continue,
            None => {}
        }
        if names(line, words) {
            found = Some((level, Vec::new()));
        }
    }
    found.map(|(_, part)| part.join("\n").trim().to_string()).filter(|t| !t.is_empty())
}

/// 1 to 6, or 0 for any other line.
fn heading(line: &str) -> usize {
    let n = line.bytes().take_while(|b| *b == b'#').count();
    if n <= 6 && line[n..].starts_with([' ', '\t']) { n } else { 0 }
}

/// One of `words`, in small letters, stands in the line as whole words.
pub fn names(line: &str, words: &[&str]) -> bool {
    let line = line.to_lowercase();
    words.iter().any(|w| {
        line.match_indices(w).any(|(at, _)| {
            let letter = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
            !letter(line[..at].chars().next_back()) && !letter(line[at + w.len()..].chars().next())
        })
    })
}

/// A Markdown file in the project's `.docs`, its `docs` or its top folder: nothing else there is a
/// note, wherever a link says it leads.
pub fn note_file(project: &Path, rel: &str) -> Result<PathBuf, String> {
    const NONE: &str = "This is no note of the project.";
    let is_note = |p: &Path| {
        let parts: Vec<_> = p.components().collect();
        let place = parts.len() == 1 || matches!(parts.first(), Some(Component::Normal(d)) if *d == ".docs" || *d == "docs");
        place && parts.iter().all(|c| matches!(c, Component::Normal(_))) && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("md"))
    };
    if !is_note(Path::new(rel)) {
        return Err(NONE.into());
    }
    let top = os::canonical(project).map_err(|_| NONE)?;
    let file = os::canonical(top.join(rel)).map_err(|_| NONE)?;
    if !file.strip_prefix(&top).is_ok_and(is_note) {
        return Err(NONE.into());
    }
    let about = std::fs::metadata(&file).map_err(|_| NONE)?;
    if !about.is_file() {
        return Err(NONE.into());
    }
    if about.len() > MOST {
        return Err("This note is too long to be read.".into());
    }
    Ok(file)
}

const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

#[cfg(unix)]
fn local(ms: u64) -> Option<libc::tm> {
    // SAFETY: a struct of numbers and a pointer that is not read.
    let mut t: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: reads one number and writes the struct, both alive here.
    let ok = !unsafe { libc::localtime_r(&((ms / 1000) as _), &mut t) }.is_null();
    ok.then_some(t)
}

/// "Fri 25 Dec 2026 21:40", by the clock of this computer.
pub fn clock(ms: u64) -> String {
    #[cfg(unix)]
    if let Some(t) = local(ms) {
        if let (Some(day), Some(month)) = (DAYS.get(t.tm_wday as usize), MONTHS.get(t.tm_mon as usize)) {
            return format!("{day} {} {month} {} {:02}:{:02}", t.tm_mday, t.tm_year + 1900, t.tm_hour, t.tm_min);
        }
    }
    utc(ms)
}

/// "2026-12-25", by the same clock.
pub fn day(ms: u64) -> String {
    #[cfg(unix)]
    if let Some(t) = local(ms) {
        return format!("{:04}-{:02}-{:02}", t.tm_year + 1900, t.tm_mon + 1, t.tm_mday);
    }
    let text = utc(ms);
    let parts: Vec<&str> = text.split(' ').collect();
    let month = MONTHS.iter().position(|m| *m == parts[2]).unwrap_or(0) + 1;
    format!("{}-{month:02}-{:0>2}", parts[3], parts[1])
}

/// Where the clock of the computer is not asked.
fn utc(ms: u64) -> String {
    let minutes = ms / 60_000;
    let days = minutes / 1440;
    let weekday = DAYS[(days as usize + 4) % 7];
    let leap = |y: u64| y.is_multiple_of(4) && (!y.is_multiple_of(100) || y.is_multiple_of(400));
    let (mut year, mut left) = (1970, days);
    while left >= 365 + u64::from(leap(year)) {
        left -= 365 + u64::from(leap(year));
        year += 1;
    }
    let mut month = 0;
    for long in [31, 28 + u64::from(leap(year)), 31, 30, 31, 30, 31, 31, 30, 31, 30, 31] {
        if left < long {
            break;
        }
        left -= long;
        month += 1;
    }
    format!("{weekday} {} {} {year} {:02}:{:02} UTC", left + 1, MONTHS[month], minutes / 60 % 24, minutes % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machines::tests::temp_dir;
    use serde_json::json;

    #[test]
    fn a_line_has_nothing_in_it_that_cannot_be_seen() {
        assert_eq!(one_line(" a\u{1b}[31m\tb\r\nc\u{202e}d\u{2028}e ", 80), "a [31m b c d e");
        assert_eq!(one_line("abcdef", 6), "abcdef");
        assert_eq!(one_line("æøå æøå", 5), "æøå…");
        assert_eq!(lines("a\r\nb\u{1b}[2J\n\u{202e}c"), "a\nb[2J\nc");
        assert_eq!(cut("abcdef", 4), ("abc…".into(), true));
    }

    #[test]
    fn a_day_is_written_so_that_days_can_be_sorted() {
        let d = day(1_798_231_200_000);
        assert!(["2026-12-25", "2026-12-26"].contains(&d.as_str()), "{d}");
        assert_eq!(day(1_798_231_200_000 + 40 * 24 * 3_600_000).len(), 10);
        assert_eq!(utc(1_798_231_200_000).split(' ').count(), 6);
    }

    #[test]
    fn a_key_in_a_note_is_left_out() {
        // Put together here, so that no search for keys finds one in this file.
        let long = "a1B2".repeat(10);
        for line in [
            format!("use {}{long} for it", ["s", "k-"].concat()),
            format!("({}{long})", ["gh", "p_"].concat()),
            format!("{}{long}", ["github", "_pat_"].concat()),
            format!("{}b-{long}", ["xo", "x"].concat()),
            format!("id={}{}", ["AK", "IA"].concat(), "A1B2".repeat(4)),
            format!("Bearer {}{long}.{long}.{long}", ["ey", "J"].concat()),
            "Password: correct-horse".into(),
            "**API key** = `abcdefgh1`".into(),
            "\"token\": \"abcdefgh1\",".into(),
            "DB_SECRET=abcdefgh1".into(),
        ] {
            assert_eq!(without_keys(&format!("before\n{line}\nafter")), format!("before\n{LEFT_OUT}\nafter"), "{line}");
        }
        let block = format!("a\n-----BEGIN {0}-----\n{long}\n-----END {0}-----\nb", "THING");
        assert_eq!(without_keys(&block), format!("a\n{LEFT_OUT}\nb"));
        assert_eq!(without_keys(&format!("-----BEGIN THING-----\n{long}")), LEFT_OUT, "cut off half way");
        let fine = "The risk-free-task-list is done.\nPassword: ask me\nThe token is new.\nA disk-image and sk-1";
        assert_eq!(without_keys(fine), fine);
        assert_eq!(quote(&format!("Fix\u{7} {}{long}", ["s", "k-"].concat()), 90), LEFT_OUT);
    }

    #[test]
    fn a_helpers_answer_is_not_the_last_answer() {
        let line = |id: &str, text: &str, more: Value| {
            let mut v = json!({ "type": "assistant", "timestamp": "2026-12-25T20:40:00.000Z", "message": { "id": id, "content": [{ "type": "text", "text": text }] } });
            v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            v.to_string()
        };
        let tool = json!({ "type": "assistant", "message": { "id": "m3", "content": [{ "type": "tool_use", "name": "Bash" }] } }).to_string();
        let tail = [
            // The end of a line whose beginning is not in the tail.
            r#"text":"half"}]}}"#.to_string(),
            line("m1", "Earlier.", json!({})),
            line("m2", "First part.", json!({})),
            json!({ "type": "user", "message": { "content": "go on" } }).to_string(),
            line("m2", "Second part.", json!({})),
            tool,
            line("h1", "The helper is done.", json!({ "isSidechain": true })),
            line("e1", "You have hit your limit", json!({ "isApiErrorMessage": true })),
        ]
        .join("\n");
        assert_eq!(last_answer(tail.as_bytes()), Some(("First part.\n\nSecond part.".into(), 1_798_231_200_000)));
        assert_eq!(last_answer(line("h1", "x", json!({ "isSidechain": true })).as_bytes()), None);
        assert_eq!(last_answer(b""), None);
        // Without an id it stands alone.
        let bare = r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Yes."}]}}"#;
        assert_eq!(last_answer(format!("{bare}\n{bare}").as_bytes()), Some(("Yes.".into(), 0)));
    }

    #[test]
    fn the_status_file_is_the_same_as_in_the_page() {
        let page = include_str!("../../../src/docs/pure.ts");
        assert!(page.contains(r"[/^STATE\.md$/i, /^CONTINUATION\.md$/i, /STATUS\.md$/i, /^README\.md$/i]"), "the rules of the page have changed");
        let dir = temp_dir("persona-status");
        let of = |files: &[&str]| {
            let d = dir.join(files.join("+"));
            std::fs::create_dir_all(&d).unwrap();
            for f in files {
                std::fs::write(d.join(f), "x").unwrap();
            }
            // A folder of that name is no file.
            let _ = std::fs::create_dir(d.join("STATE.md"));
            status_file(&d).map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        };
        assert_eq!(of(&["README.md", "CONTINUATION.md", "state.MD"]).as_deref(), Some("state.MD"));
        assert_eq!(of(&["README.md", "CONTINUATION.md"]).as_deref(), Some("CONTINUATION.md"));
        assert_eq!(of(&["README.md", "00_PROJECT_STATUS.md"]).as_deref(), Some("00_PROJECT_STATUS.md"));
        assert_eq!(of(&["Readme.md", "OTHER.md"]).as_deref(), Some("Readme.md"));
        assert_eq!(of(&["notes.txt"]), None);
        assert_eq!(status_file(&dir.join("none")), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_part_is_found_by_its_heading() {
        let md = "# Shop\nknown things\n## What is known\nno\n## Now\n\nThe cart works.\n### Next\nPayment.\n```\n# Now a comment\n```\n## Needs you\n## Waits for you: 1\n- A name\n# End\nx";
        assert_eq!(part_named(md, &["now"]).as_deref(), Some("The cart works.\n### Next\nPayment.\n```\n# Now a comment\n```"));
        assert_eq!(part_named(md, &["needs you", "waits for"]).as_deref(), Some("- A name"), "an empty one is passed over");
        assert_eq!(part_named(md, &["later"]), None);
        assert_eq!(part_named("## Now", &["now"]), None);
        assert_eq!(part_named("#Now\n#######  Now\ntext", &["now"]), None, "no headings");
    }

    #[cfg(unix)]
    #[test]
    fn a_link_out_of_the_folder_is_refused() {
        let dir = temp_dir("persona-note");
        let shop = dir.join("shop");
        for d in [shop.join(".docs/specs"), shop.join("docs"), shop.join("src"), dir.join("garden")] {
            std::fs::create_dir_all(d).unwrap();
        }
        for f in ["shop/.docs/STATE.md", "shop/.docs/specs/a.MD", "shop/docs/b.md", "shop/README.md", "shop/src/c.md", "shop/.env", "garden/secret.md"] {
            std::fs::write(dir.join(f), "x").unwrap();
        }
        let link = |to: &str, at: &str| os::link_file(&dir.join(to), &shop.join(at)).unwrap();
        link("garden/secret.md", ".docs/out.md");
        link("shop/.env", ".docs/env.md");
        link("shop/docs/b.md", ".docs/in.md");
        os::link_dir(&dir.join("garden"), &shop.join(".docs/garden")).unwrap();
        for rel in [".docs/STATE.md", ".docs/specs/a.MD", "docs/b.md", "README.md", ".docs/in.md"] {
            assert!(note_file(&shop, rel).is_ok(), "{rel}");
        }
        let whole = shop.join("README.md");
        for rel in [".docs/out.md", ".docs/env.md", ".docs/garden/secret.md", "../garden/secret.md", ".docs/../../garden/secret.md", ".env", "src/c.md", ".docs", "", "none.md", whole.to_str().unwrap()] {
            assert!(note_file(&shop, rel).is_err(), "{rel}");
        }
        // Through a link to the project itself, its notes are still its notes.
        os::link_dir(&shop, &dir.join("link")).unwrap();
        assert!(note_file(&dir.join("link"), "docs/b.md").is_ok());
        std::fs::write(shop.join("docs/long.md"), vec![b'x'; MOST as usize + 1]).unwrap();
        assert!(note_file(&shop, "docs/long.md").unwrap_err().contains("too long"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_clock_is_read_by_a_person() {
        assert_eq!(utc(1_798_231_200_000), "Fri 25 Dec 2026 20:40 UTC");
        assert_eq!(utc(0), "Thu 1 Jan 1970 00:00 UTC");
        assert_eq!(utc(1_709_164_800_000), "Thu 29 Feb 2024 00:00 UTC");
        assert_eq!(utc(1_735_689_599_000), "Tue 31 Dec 2024 23:59 UTC");
        let here = clock(1_798_231_200_000);
        assert!(here.contains("Dec 2026 ") && here.len() >= 21, "{here}");
    }
}
