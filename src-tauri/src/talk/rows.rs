//! One line of a transcript, as what the page shows of it. The lines are untrusted text: this takes
//! known fields out of them and passes on nothing it does not know, except the name of its kind.

use serde::Serialize;
use serde_json::Value;

use super::map;
use crate::sessions::parse_iso_ms;

/// Longer texts are cut; the page asks for the whole when the person opens it.
pub const LONGEST: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Person,
    Claude,
    Thinking,
    Tool,
    Result,
    /// What the person ran with `!`.
    Shell,
    Command,
    /// What a command or `!` printed.
    Output,
    Notice,
    Compact,
    /// The end of an answer, with how long it took.
    Turn,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub id: String,
    /// When, in ms since 1970; 0 when the line does not say.
    pub at: u64,
    pub kind: Kind,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// Of a tool, a command, or a kind of line that is not known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// How a tool is shown, see `map::shape`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shape: Option<&'static str>,
    /// Joins a tool and its result.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub call: Option<String>,
    /// What a tool was asked, or what is worth knowing of its result.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub more: Option<Value>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub failed: bool,
    #[serde(skip_serializing_if = "is_zero")]
    pub pictures: usize,
    /// How long the text was before it was cut.
    #[serde(skip_serializing_if = "is_zero")]
    pub whole: usize,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// What a line says of the session beside what it shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Says {
    pub model: Option<String>,
    /// Tokens the last answer was made from.
    pub context: Option<u64>,
    pub mode: Option<String>,
    pub branch: Option<String>,
}

/// A line that counts, with its place in the conversation.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub id: String,
    pub parent: Option<String>,
    /// The person wrote it. What came after its parent is no longer part of the conversation.
    pub begins: bool,
    /// Neither the person nor Claude said it: a note of the program.
    pub beside: bool,
    /// Claude's note that a mod took the talk back to where it hangs. Claude goes on from it, also after a restart.
    pub back: bool,
    pub rows: Vec<Row>,
    pub says: Says,
}

/// Up to `most` bytes, never through a character. The second: how long it was, if it was cut.
fn cut(text: &str, most: usize) -> (String, usize) {
    if text.len() <= most {
        return (text.into(), 0);
    }
    let end = (0..=most).rev().find(|i| text.is_char_boundary(*i)).unwrap_or(0);
    (text[..end].into(), text.len())
}

/// The same for every text in a value.
fn cut_all(v: &Value, most: usize) -> Value {
    match v {
        Value::String(s) => cut(s, most).0.into(),
        Value::Array(all) => all.iter().map(|v| cut_all(v, most)).collect(),
        Value::Object(all) => all.iter().map(|(k, v)| (k.clone(), cut_all(v, most))).collect::<serde_json::Map<_, _>>().into(),
        _ => v.clone(),
    }
}

/// Without colours and other terminal codes.
pub(super) fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text.chars().peekable();
    while let Some(c) = rest.next() {
        if c != '\u{1b}' {
            if c == '\n' || c == '\t' || !c.is_control() {
                out.push(c);
            }
            continue;
        }
        match rest.next() {
            Some('[') => while rest.next().is_some_and(|c| !('@'..='~').contains(&c)) {},
            // a link or a title: up to BEL or ESC \
            Some(']') => {
                while let Some(c) = rest.next() {
                    if c == '\u{7}' || (c == '\u{1b}' && rest.next_if_eq(&'\\').is_some()) {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// What stands between `<name>` and `</name>`.
pub(super) fn between<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let from = text.find(&format!("<{name}>"))? + name.len() + 2;
    let to = text[from..].rfind(&format!("</{name}>"))? + from;
    Some(&text[from..to])
}

/// Claude wraps what was pasted. The person sees what they pasted.
pub fn unwrapped(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(from) = rest.find("<pasted_content id=\"") {
        let inner = rest[from..].find(">\n").map(|n| from + n + 2);
        let Some(inner) = inner else { break };
        let id = &rest[from + "<pasted_content ".len()..inner - 2];
        let close = format!("\n</pasted_content {id}>");
        let Some(to) = rest[inner..].find(&close).map(|n| inner + n) else { break };
        let before = &rest[..from];
        out.push_str(if before.trim().is_empty() { "" } else { before });
        out.push_str(&rest[inner..to]);
        rest = &rest[to + close.len()..];
        if rest.trim().is_empty() {
            rest = "";
        }
    }
    out.push_str(rest);
    out
}

struct Making {
    id: String,
    at: u64,
    most: usize,
    rows: Vec<Row>,
}

impl Making {
    fn put(&mut self, kind: Kind, text: &str) -> &mut Row {
        let (text, whole) = cut(text, self.most);
        let n = self.rows.len();
        let id = if n == 0 { self.id.clone() } else { format!("{}.{n}", self.id) };
        self.rows.push(Row { id, at: self.at, kind, text, name: None, shape: None, call: None, more: None, failed: false, pictures: 0, whole });
        self.rows.last_mut().expect("just put there")
    }

    fn unknown(&mut self, kind: String) {
        self.put(Kind::Unknown, "").name = Some(kind.chars().take(80).collect());
    }

    /// Text that a terminal command, `!` or a program left in the person's place. False: the person wrote it.
    fn left_by_program(&mut self, text: &str) -> bool {
        let t = text.trim_start();
        if t.starts_with("<local-command-caveat>") {
            return true;
        }
        if t.starts_with("<command-name>") || t.starts_with("<command-message>") {
            let name = between(t, "command-name").unwrap_or("").trim().to_string();
            let args = between(t, "command-args").unwrap_or("").to_string();
            self.put(Kind::Command, args.trim()).name = Some(name);
            return true;
        }
        for (name, failed) in [("local-command-stdout", false), ("local-command-stderr", true)] {
            if t.starts_with(&format!("<{name}>")) {
                let said = plain(between(t, name).unwrap_or(""));
                if !said.trim().is_empty() {
                    self.put(Kind::Output, said.trim_matches('\n')).failed = failed;
                }
                return true;
            }
        }
        if t.starts_with("<bash-input>") {
            self.put(Kind::Shell, between(t, "bash-input").unwrap_or("").trim());
            return true;
        }
        if t.starts_with("<bash-stdout>") || t.starts_with("<bash-stderr>") {
            for (name, failed) in [("bash-stdout", false), ("bash-stderr", true)] {
                let said = plain(between(t, name).unwrap_or(""));
                if !said.trim().is_empty() {
                    self.put(Kind::Output, said.trim_matches('\n')).failed = failed;
                }
            }
            return true;
        }
        if t.starts_with("<task-notification>") {
            let said = between(t, "summary").unwrap_or("Something in the background has news").to_string();
            self.put(Kind::Notice, &said).name = Some("background".into());
            return true;
        }
        if t.starts_with("[Request interrupted by user") {
            self.put(Kind::Notice, "Stopped").name = Some("stopped".into());
            return true;
        }
        false
    }

    /// What stands in the person's place. True: the person wrote it.
    fn person(&mut self, content: &Value, origin: Option<&str>) -> bool {
        let mut text = String::new();
        let mut pictures = 0;
        match content {
            Value::String(s) => text = s.clone(),
            Value::Array(blocks) => {
                for b in blocks {
                    match b["type"].as_str() {
                        Some("text") => {
                            if !text.is_empty() {
                                text.push('\n');
                            }
                            text.push_str(b["text"].as_str().unwrap_or(""));
                        }
                        Some("image" | "document") => pictures += 1,
                        Some("tool_result") => {}
                        other => self.unknown(format!("user/{}", other.unwrap_or("?"))),
                    }
                }
            }
            _ => return false,
        }
        if text.trim().is_empty() && pictures == 0 {
            return false;
        }
        if self.left_by_program(&text) {
            // A skill the person called begins an answer as their message does.
            return origin == Some("human");
        }
        match origin {
            None | Some("human") => {
                self.put(Kind::Person, &unwrapped(&text)).pictures = pictures;
                true
            }
            Some(from) => {
                self.put(Kind::Notice, &text).name = Some(from.chars().take(80).collect());
                false
            }
        }
    }

    fn results(&mut self, content: &Value, extra: &Value) {
        for b in content.as_array().into_iter().flatten().filter(|b| b["type"] == "tool_result") {
            let mut pictures = 0;
            let text = match &b["content"] {
                Value::String(s) => s.clone(),
                Value::Array(parts) => {
                    pictures = parts.iter().filter(|p| p["type"] == "image").count();
                    parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n")
                }
                _ => String::new(),
            };
            let most = self.most;
            let row = self.put(Kind::Result, &plain(&text));
            row.call = b["tool_use_id"].as_str().map(String::from);
            row.failed = b["is_error"] == true;
            row.pictures = pictures;
            // Only what the page has a place for; the rest may be large, and is not known.
            let known = ["structuredPatch", "type", "interrupted", "backgroundTaskId", "answers", "numFiles", "userModified"];
            let kept: serde_json::Map<String, Value> = known.iter().filter_map(|k| Some((k.to_string(), cut_all(extra.get(k)?, most)))).collect();
            row.more = (!kept.is_empty()).then(|| patch_within(kept, most));
        }
    }

    fn assistant(&mut self, v: &Value) {
        let error = v["isApiErrorMessage"] == true;
        for b in v["message"]["content"].as_array().into_iter().flatten() {
            let text = |k: &str| b[k].as_str().unwrap_or("").to_string();
            match b["type"].as_str().unwrap_or("?") {
                "text" if error => {
                    let row = self.put(Kind::Notice, &text("text"));
                    (row.name, row.failed) = (Some("error".into()), true);
                }
                "text" if text("text").trim().is_empty() => {}
                "text" => {
                    self.put(Kind::Claude, &text("text"));
                }
                "thinking" if text("thinking").trim().is_empty() => {}
                "thinking" => {
                    self.put(Kind::Thinking, &text("thinking"));
                }
                "redacted_thinking" => {}
                "tool_use" | "server_tool_use" => {
                    let (name, most) = (text("name"), self.most);
                    let row = self.put(Kind::Tool, "");
                    row.shape = Some(map::shape(&name));
                    row.name = Some(name.chars().take(200).collect());
                    row.call = b["id"].as_str().map(String::from);
                    row.more = Some(cut_all(&b["input"], most / 4));
                }
                // What a tool of Anthropic's own servers gave back, which has no line of its own.
                "advisor_tool_result" | "web_search_tool_result" | "web_fetch_tool_result" => {
                    let c = &b["content"];
                    let row = self.put(Kind::Result, &plain(c["text"].as_str().or(c.as_str()).unwrap_or("")));
                    row.call = b["tool_use_id"].as_str().map(String::from);
                    row.failed = c["type"].as_str().is_some_and(|t| t.ends_with("_error"));
                }
                other => self.unknown(format!("assistant/{other}")),
            }
        }
    }
}

/// A change to a large file can be many times the text around it: its first parts then.
fn patch_within(mut kept: serde_json::Map<String, Value>, most: usize) -> Value {
    if let Some(Value::Array(parts)) = kept.get_mut("structuredPatch") {
        let mut left = most;
        let had = parts.len();
        parts.retain(|p| {
            let size = p.to_string().len();
            let fits = size <= left;
            left = if fits { left - size } else { 0 };
            fits
        });
        if parts.len() < had {
            kept.insert("patchCut".into(), true.into());
        }
    }
    kept.into()
}

/// The line as a line of the conversation; None for one that has no place in it. `most`: longer texts are cut.
pub fn line(v: &Value, most: usize) -> Option<Line> {
    // Claude keeps books in lines without an id.
    let id = v["uuid"].as_str()?.to_string();
    let kind = v["type"].as_str().unwrap_or("?");
    let mut says = Says { branch: v["gitBranch"].as_str().filter(|b| !b.is_empty() && *b != "HEAD").map(String::from), ..Says::default() };
    let mut m = Making { id: id.clone(), at: v["timestamp"].as_str().and_then(parse_iso_ms).unwrap_or(0), most, rows: Vec::new() };
    let origin = v["origin"]["kind"].as_str();
    let mut begins = false;
    // What an agent did stands beside the conversation.
    if v["isSidechain"] != true {
        match kind {
            "user" if v["isCompactSummary"] == true => {
                let text = match &v["message"]["content"] {
                    Value::String(s) => s.clone(),
                    blocks => blocks.as_array().into_iter().flatten().filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("\n"),
                };
                m.put(Kind::Compact, &text).name = Some("summary".into());
            }
            "user" if v["isMeta"] == true => {}
            "user" => {
                let content = &v["message"]["content"];
                m.results(content, &v["toolUseResult"]);
                begins = m.person(content, origin);
                says.mode = v["permissionMode"].as_str().map(String::from);
            }
            "assistant" => {
                m.assistant(v);
                let msg = &v["message"];
                // What Tether or Claude Code wrote itself has no model.
                says.model = msg["model"].as_str().filter(|m| !m.starts_with('<')).map(String::from);
                let n = |k: &str| msg["usage"][k].as_u64().unwrap_or(0);
                let all = n("input_tokens") + n("cache_read_input_tokens") + n("cache_creation_input_tokens");
                says.context = (all > 0 && says.model.is_some()).then_some(all);
            }
            "system" => match v["subtype"].as_str().unwrap_or("?") {
                "compact_boundary" => {
                    let of = &v["compactMetadata"];
                    let row = m.put(Kind::Compact, "");
                    row.name = Some("boundary".into());
                    row.more = Some(serde_json::json!({ "before": of["preTokens"].as_u64(), "after": of["postTokens"].as_u64() }));
                }
                "turn_duration" => {
                    m.put(Kind::Turn, "").more = Some(serde_json::json!({ "ms": v["durationMs"].as_u64(), "agents": v["pendingBackgroundAgentCount"].as_u64() }));
                }
                "local_command" => {
                    let text = v["content"].as_str().unwrap_or("");
                    if !m.left_by_program(text) && !text.trim().is_empty() {
                        m.put(Kind::Output, plain(text).trim());
                    }
                }
                sub @ ("informational" | "api_error" | "away_summary" | "bridge_status") => {
                    let text = v["content"].as_str().or(v["error"]["message"].as_str()).unwrap_or("");
                    if !text.trim().is_empty() {
                        let row = m.put(Kind::Notice, plain(text).trim());
                        row.failed = sub == "api_error" || v["level"] == "error";
                        row.name = Some(if sub == "api_error" { "error" } else { "note" }.into());
                        if sub == "away_summary" {
                            row.more = Some(serde_json::json!({ "recap": true }));
                        }
                    }
                }
                sub => {
                    if !map::knows_row(&format!("system/{sub}")) {
                        m.unknown(format!("system/{sub}"));
                    }
                }
            },
            "attachment" => match v["attachment"]["type"].as_str().unwrap_or("?") {
                // Written while Claude worked: it stands in the middle of an answer and begins none.
                "queued_command" => {
                    let a = &v["attachment"];
                    let from = a["origin"]["kind"].as_str().or(if a["humanTurn"] == true { Some("human") } else { origin });
                    m.person(&a["prompt"], from);
                }
                sub @ ("hook_non_blocking_error" | "hook_cancelled" | "max_turns_reached") => {
                    let a = &v["attachment"];
                    let hook = a["hookName"].as_str().unwrap_or("?");
                    let text = match sub {
                        "max_turns_reached" => format!("Stopped after {} steps, the most it was allowed", a["maxTurns"].as_u64().unwrap_or(0)),
                        "hook_cancelled" => format!("A hook ({hook}) {}", if a["timedOut"] == true { "took too long and was stopped" } else { "was stopped" }),
                        _ => format!("A hook ({hook}) failed: {}", a["stderr"].as_str().and_then(|e| e.lines().find(|l| !l.trim().is_empty())).unwrap_or("it did not say why")),
                    };
                    m.put(Kind::Notice, plain(&text).trim()).name = Some("note".into());
                }
                sub => {
                    if !map::knows_row(&format!("attachment/{sub}")) {
                        m.unknown(format!("attachment/{sub}"));
                    }
                }
            },
            // Older versions wrote what a running tool said into the conversation.
            "progress" => {}
            other => {
                if !map::knows_row(other) {
                    m.unknown(other.into());
                }
            }
        }
    }
    let parent = v["parentUuid"].as_str().map(String::from);
    let back = kind == "system" && v["subtype"] == "informational" && v["content"].as_str().is_some_and(|t| t.ends_with(": rewound the conversation"));
    Some(Line { id, parent, begins, back, beside: matches!(kind, "system" | "attachment"), rows: m.rows, says })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn of(v: Value) -> Line {
        let mut v = v;
        v["uuid"] = "u1".into();
        line(&v, LONGEST).unwrap()
    }
    fn said(content: Value) -> Line {
        of(json!({ "type": "user", "message": { "content": content }, "origin": { "kind": "human" } }))
    }
    fn first(l: &Line) -> (Kind, &str) {
        (l.rows[0].kind, l.rows[0].text.as_str())
    }

    #[test]
    fn who_wrote_what() {
        let p = said(json!("Look at this"));
        assert_eq!((first(&p), p.begins), ((Kind::Person, "Look at this"), true));
        let c = of(json!({ "type": "assistant", "message": { "model": "claude-x", "usage": { "input_tokens": 3, "cache_read_input_tokens": 40 }, "content": [{ "type": "text", "text": "Yes" }] } }));
        assert_eq!((first(&c), c.begins, c.says.context, c.says.model.as_deref()), ((Kind::Claude, "Yes"), false, Some(43), Some("claude-x")));
        let t = of(json!({ "type": "assistant", "message": { "content": [{ "type": "thinking", "thinking": "Hm" }, { "type": "tool_use", "id": "t1", "name": "Bash", "input": { "command": "ls" } }] } }));
        assert_eq!(t.rows.iter().map(|r| (r.id.as_str(), r.kind)).collect::<Vec<_>>(), [("u1", Kind::Thinking), ("u1.1", Kind::Tool)]);
        assert_eq!((t.rows[1].shape, t.rows[1].call.as_deref()), (Some("command"), Some("t1")));
    }

    #[test]
    fn what_a_program_left_in_the_persons_place_is_not_theirs() {
        let command = of(json!({ "type": "user", "message": { "content": "<command-name>/effort</command-name>\n   <command-message>effort</command-message>\n  <command-args>high</command-args>" } }));
        assert_eq!((first(&command), command.rows[0].name.as_deref(), command.begins), ((Kind::Command, "high"), Some("/effort"), false));
        let skill = said(json!("<command-message>tidy</command-message>\n<command-name>/tidy</command-name>\n<command-args>all</command-args>"));
        assert_eq!((first(&skill), skill.begins), ((Kind::Command, "all"), true));
        let out = of(json!({ "type": "system", "subtype": "local_command", "content": "<local-command-stdout>\u{1b}[1mUsed\u{1b}[22m 3 \u{1b}]8;;x\u{7}of\u{1b}]8;;\u{1b}\\ 4</local-command-stdout>" }));
        assert_eq!(first(&out), (Kind::Output, "Used 3 of 4"));
        assert!(of(json!({ "type": "system", "subtype": "local_command", "content": "<local-command-stdout></local-command-stdout>" })).rows.is_empty());
        let shell = of(json!({ "type": "user", "message": { "content": "<bash-input>ls</bash-input>" } }));
        assert_eq!(first(&shell), (Kind::Shell, "ls"));
        let printed = of(json!({ "type": "user", "message": { "content": "<bash-stdout>a\nb</bash-stdout><bash-stderr>no</bash-stderr>" } }));
        assert_eq!(printed.rows.iter().map(|r| (r.text.as_str(), r.failed)).collect::<Vec<_>>(), [("a\nb", false), ("no", true)]);
        let news = of(json!({ "type": "user", "origin": { "kind": "task-notification" }, "message": { "content": "<task-notification>\n<task-id>x</task-id>\n<summary>The build is done</summary>\n</task-notification>" } }));
        assert_eq!((first(&news), news.begins), ((Kind::Notice, "The build is done"), false));
        let other = of(json!({ "type": "user", "origin": { "kind": "channel" }, "message": { "content": "hello" } }));
        assert_eq!((first(&other), other.begins), ((Kind::Notice, "hello"), false));
        assert_eq!(first(&said(json!([{ "type": "text", "text": "[Request interrupted by user for tool use]" }]))).0, Kind::Notice);
        assert!(of(json!({ "type": "user", "isMeta": true, "message": { "content": "not for the person" } })).rows.is_empty());
        assert!(of(json!({ "type": "assistant", "isSidechain": true, "message": { "content": [{ "type": "text", "text": "an agent" }] } })).rows.is_empty());
    }

    #[test]
    fn a_paste_reads_as_it_was_pasted() {
        let l = said(json!("\n\n<pasted_content id=\"4a\">\none\ntwo\n</pasted_content id=\"4a\">\n"));
        assert_eq!(first(&l), (Kind::Person, "one\ntwo"));
        assert_eq!(unwrapped("see <pasted_content id=\"1\">\na\n</pasted_content id=\"1\"> there"), "see a there");
        // one that never closes, or closes as another, stays as it is
        for odd in ["<pasted_content id=\"1\">\na", "<pasted_content id=\"1\">\na\n</pasted_content id=\"2\">", "<pasted_content id=\""] {
            assert_eq!(unwrapped(odd), odd);
        }
    }

    #[test]
    fn a_result_keeps_what_the_page_has_a_place_for() {
        let l = of(json!({ "type": "user", "toolUseResult": { "structuredPatch": [{ "lines": ["+a"] }], "originalFile": "secret of the file", "type": "update" },
            "message": { "content": [{ "type": "tool_result", "tool_use_id": "t1", "is_error": true, "content": [{ "type": "text", "text": "no" }, { "type": "image" }] }] } }));
        let r = &l.rows[0];
        assert_eq!((r.kind, r.text.as_str(), r.failed, r.pictures, r.call.as_deref(), l.begins), (Kind::Result, "no", true, 1, Some("t1"), false));
        let more = r.more.clone().unwrap();
        assert!(more.get("originalFile").is_none() && more["type"] == "update" && more["structuredPatch"][0]["lines"][0] == "+a");
        // the form other tools use: only a text
        assert!(of(json!({ "type": "user", "toolUseResult": "Error: x", "message": { "content": [{ "type": "tool_result", "tool_use_id": "t", "content": "Error: x" }] } })).rows[0].more.is_none());
    }

    #[test]
    fn long_texts_are_cut_between_characters() {
        let long = "å".repeat(LONGEST);
        let l = said(json!(long));
        assert!(l.rows[0].text.len() <= LONGEST && l.rows[0].whole == long.len());
        assert_eq!(cut("åå", 3), ("å".into(), 4));
        let patch = json!([{ "lines": ["x".repeat(LONGEST / 2)] }, { "lines": ["y".repeat(LONGEST / 2 + 9)] }]);
        let l = of(json!({ "type": "user", "toolUseResult": { "structuredPatch": patch }, "message": { "content": [{ "type": "tool_result", "tool_use_id": "t", "content": "ok" }] } }));
        let more = l.rows[0].more.clone().unwrap();
        assert!(more["structuredPatch"].as_array().unwrap().len() == 1 && more["patchCut"] == true);
    }

    #[test]
    fn what_nobody_knows_is_named_and_nothing_more() {
        for (v, name) in [
            (json!({ "type": "hologram", "secret": "x" }), "hologram"),
            (json!({ "type": "system", "subtype": "tomorrow", "content": "x" }), "system/tomorrow"),
            (json!({ "type": "attachment", "attachment": { "type": "smell" } }), "attachment/smell"),
            (json!({ "type": "assistant", "message": { "content": [{ "type": "video", "x": 1 }] } }), "assistant/video"),
        ] {
            let l = of(v);
            assert_eq!((first(&l), l.rows[0].name.as_deref()), ((Kind::Unknown, ""), Some(name)));
        }
        for quiet in ["date", "async_hook_response", "task_status", "output_style"] {
            assert!(of(json!({ "type": "attachment", "attachment": { "type": quiet, "stdout": "x" } })).rows.is_empty(), "{quiet}");
        }
        assert!(line(&json!({ "type": "last-prompt" }), LONGEST).is_none());
    }

    #[test]
    fn a_hook_that_fails_is_told_in_one_line() {
        let says = |a: Value| of(json!({ "type": "attachment", "attachment": a })).rows[0].text.clone();
        assert_eq!(says(json!({ "type": "hook_non_blocking_error", "hookName": "Stop", "stderr": "\n\u{1b}[31mno such file\nmore" })), "A hook (Stop) failed: no such file");
        assert_eq!(says(json!({ "type": "hook_non_blocking_error" })), "A hook (?) failed: it did not say why");
        assert_eq!(says(json!({ "type": "hook_cancelled", "hookName": "PostToolUse:Bash", "timedOut": true })), "A hook (PostToolUse:Bash) took too long and was stopped");
        assert_eq!(says(json!({ "type": "max_turns_reached", "maxTurns": 45 })), "Stopped after 45 steps, the most it was allowed");
    }

    #[test]
    fn what_a_server_tool_gave_belongs_to_its_call() {
        let l = of(json!({ "type": "assistant", "message": { "content": [{ "type": "server_tool_use", "id": "s1", "name": "advisor", "input": {} }, { "type": "advisor_tool_result", "tool_use_id": "s1", "content": { "type": "advisor_result", "text": "Look twice" } }] } }));
        assert_eq!((l.rows[0].kind, l.rows[1].kind, l.rows[1].call.as_deref(), l.rows[1].text.as_str(), l.rows[1].failed), (Kind::Tool, Kind::Result, Some("s1"), "Look twice", false));
    }

    #[test]
    fn written_while_claude_worked() {
        let l = of(json!({ "type": "attachment", "attachment": { "type": "queued_command", "prompt": "And the other", "humanTurn": true } }));
        assert_eq!((first(&l), l.begins), ((Kind::Person, "And the other"), false));
        let l = of(json!({ "type": "attachment", "attachment": { "type": "queued_command", "prompt": "<task-notification><summary>Done</summary></task-notification>", "origin": { "kind": "task-notification" } } }));
        assert_eq!(first(&l), (Kind::Notice, "Done"));
    }

    #[test]
    fn odd_lines_break_nothing() {
        for v in [json!({}), json!([]), json!("x"), json!({ "uuid": 4 }), json!({ "uuid": "a" }), json!({ "uuid": "a", "type": "user" }), json!({ "uuid": "a", "type": "user", "message": { "content": 5 } }), json!({ "uuid": "a", "type": "assistant", "message": { "content": "text" } }), json!({ "uuid": "a", "type": "user", "message": { "content": [1, null, { "type": 3 }] } })] {
            let _ = line(&v, LONGEST);
        }
        assert_eq!(plain("a\u{1b}"), "a");
        assert_eq!(plain("a\u{1b}[31"), "a");
        assert_eq!(plain("a\u{1b}]0;title"), "a");
    }
}
