//! The form that a tool server asks the person to fill in (MCP calls it an elicitation), as a card can show it, and
//! whether what the person wrote fits. Claude Code hands an answer of a hook to the server unchecked, so it is
//! checked here. What a card cannot show whole is answered in the terminal.

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Number, Value};

use crate::unseen::visible;

/// What a card shows without becoming a page of its own.
const MOST_FIELDS: usize = 40;
const MOST_CHOICES: usize = 200;
const MOST_TEXT: usize = 20_000;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Text,
    Number,
    Whole,
    YesNo,
    One,
    Some,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Choice {
    pub value: String,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Field {
    pub key: String,
    pub title: String,
    pub about: String,
    pub kind: Kind,
    pub required: bool,
    /// The fewest and the most: letters of a text, choices, or the number itself.
    pub min: Option<Number>,
    pub max: Option<Number>,
    /// email, uri, date or date-time.
    pub format: Option<String>,
    pub choices: Vec<Choice>,
    /// What the server suggests. It is shown, and never filled in by itself.
    pub suggests: Option<Value>,
}

/// What stands on the card.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Form {
    pub server: String,
    pub message: String,
    pub fields: Vec<Field>,
    /// The address that the server wants opened, instead of a form.
    pub url: Option<String>,
    /// It is answered in the terminal, because the card cannot show all of it.
    pub hidden: bool,
}

/// The event of Claude Code's hook for it.
pub const EVENT: &str = "Elicitation";
/// Where the helper puts the order of the fields: JSON as this program reads it has none.
pub const ORDER: &str = "tether_order";

/// The fields as the server has them one after the other.
pub fn order(hook: &str) -> Vec<String> {
    #[derive(Default)]
    struct Keys(Vec<String>);
    impl<'de> Deserialize<'de> for Keys {
        fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            struct All;
            impl<'de> serde::de::Visitor<'de> for All {
                type Value = Keys;
                fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                    f.write_str("the fields")
                }
                fn visit_map<A: serde::de::MapAccess<'de>>(self, mut m: A) -> Result<Keys, A::Error> {
                    let mut all = Vec::new();
                    while let Some((k, _)) = m.next_entry::<String, serde::de::IgnoredAny>()? {
                        all.push(k);
                    }
                    Ok(Keys(all))
                }
            }
            d.deserialize_map(All)
        }
    }
    #[derive(Deserialize)]
    struct Schema {
        #[serde(default)]
        properties: Keys,
    }
    #[derive(Deserialize)]
    struct Hook {
        requested_schema: Schema,
    }
    serde_json::from_str::<Hook>(hook).map(|h| h.requested_schema.properties.0).unwrap_or_default()
}

/// From what Claude Code says to its hook.
pub fn read(hook: &Value) -> Form {
    let said = |k: &str| hook[k].as_str().unwrap_or_default().to_string();
    let mut form = Form { server: said("mcp_server_name"), message: said("message"), ..Form::default() };
    let size = hook["requested_schema"].to_string().len() + form.message.len() + said("url").len();
    match hook["mode"].as_str() {
        _ if size > MOST_TEXT || form.server.is_empty() => form.hidden = true,
        Some("url") => match said("url") {
            url if address(&url) => form.url = Some(url),
            _ => form.hidden = true,
        },
        None | Some("form") => match fields(&hook["requested_schema"]) {
            Some(mut fields) => {
                let at = |f: &Field| hook[ORDER].as_array().and_then(|o| o.iter().position(|k| *k == *f.key));
                fields.sort_by_key(|f| at(f).unwrap_or(usize::MAX));
                form.fields = fields;
            }
            None => form.hidden = true,
        },
        Some(_) => form.hidden = true,
    }
    form
}

/// One that a browser opens as it is read: no other kind of address, nothing unseen, and nobody's name before the host.
fn address(url: &str) -> bool {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"));
    rest.is_some_and(|r| {
        let host = r.split(['/', '?', '#']).next().unwrap_or_default();
        !host.is_empty() && !host.contains('@') && !r.contains('\\') && url.chars().all(|c| c.is_ascii_graphic())
    })
}

/// None: something in it would not be shown.
fn fields(schema: &Value) -> Option<Vec<Field>> {
    let all = schema.as_object()?;
    if schema["type"] != "object" || !only(all, &["type", "properties", "required", "$schema"]) {
        return None;
    }
    let properties = schema["properties"].as_object()?;
    let required: Vec<&str> = match &schema["required"] {
        Value::Null => Vec::new(),
        r => r.as_array()?.iter().map(Value::as_str).collect::<Option<_>>()?,
    };
    if properties.len() > MOST_FIELDS || !required.iter().all(|r| properties.contains_key(*r)) {
        return None;
    }
    properties.iter().map(|(key, p)| field(key, p, required.contains(&key.as_str()))).collect()
}

fn only(o: &Map<String, Value>, known: &[&str]) -> bool {
    o.keys().all(|k| known.contains(&k.as_str()))
}

/// None when it is there and no text.
fn text(v: &Value) -> Option<String> {
    if v.is_null() { Some(String::new()) } else { v.as_str().map(String::from) }
}

fn number(v: &Value) -> Option<Option<Number>> {
    if v.is_null() { Some(None) } else { v.as_number().cloned().map(Some) }
}

/// How many of something.
fn count(v: &Value) -> Option<Option<Number>> {
    if v.is_null() { Some(None) } else { v.as_u64().map(|n| Some(n.into())) }
}

fn field(key: &str, p: &Value, required: bool) -> Option<Field> {
    let of = p.as_object()?;
    let known = |more: &[&str]| only(of, &[&["type", "title", "description", "default"], more].concat());
    let title = Some(text(&p["title"])?).filter(|t| !t.trim().is_empty()).unwrap_or_else(|| key.into());
    let mut f = Field { key: key.into(), title, about: text(&p["description"])?, kind: Kind::Text, required, min: None, max: None, format: None, choices: Vec::new(), suggests: None };
    match p["type"].as_str()? {
        "string" if of.contains_key("enum") || of.contains_key("oneOf") => {
            if !known(&["enum", "enumNames", "oneOf"]) || of.contains_key("enum") == of.contains_key("oneOf") {
                return None;
            }
            (f.kind, f.choices) = (Kind::One, choices(p, "oneOf")?);
        }
        "string" => {
            if !known(&["minLength", "maxLength", "format"]) {
                return None;
            }
            (f.min, f.max) = (count(&p["minLength"])?, count(&p["maxLength"])?);
            f.format = Some(text(&p["format"])?).filter(|t| !t.is_empty());
            if f.format.as_deref().is_some_and(|t| !matches!(t, "email" | "uri" | "date" | "date-time")) {
                return None;
            }
        }
        t @ ("number" | "integer") => {
            if !known(&["minimum", "maximum"]) {
                return None;
            }
            f.kind = if t == "integer" { Kind::Whole } else { Kind::Number };
            (f.min, f.max) = (number(&p["minimum"])?, number(&p["maximum"])?);
        }
        "boolean" => {
            if !known(&[]) {
                return None;
            }
            f.kind = Kind::YesNo;
        }
        "array" => {
            let items = p["items"].as_object()?;
            if !known(&["items", "minItems", "maxItems"]) || !only(items, &["type", "enum", "anyOf", "enumNames"]) || items.contains_key("enum") == items.contains_key("anyOf") || !matches!(p["items"]["type"].as_str(), None | Some("string")) {
                return None;
            }
            (f.kind, f.choices) = (Kind::Some, choices(&p["items"], "anyOf")?);
            (f.min, f.max) = (count(&p["minItems"])?, count(&p["maxItems"])?);
        }
        _ => return None,
    }
    // A suggestion that does not fit is none.
    f.suggests = Some(p["default"].clone()).filter(|d| !d.is_null() && value(&f, d).is_ok());
    Some(f)
}

fn choices(p: &Value, titled: &str) -> Option<Vec<Choice>> {
    let all: Vec<Choice> = if let Some(values) = p["enum"].as_array() {
        let names = match &p["enumNames"] {
            Value::Null => None,
            n => Some(n.as_array().filter(|n| n.len() == values.len())?),
        };
        values.iter().enumerate().map(|(i, v)| {
            let value = v.as_str()?;
            Some(Choice { value: value.into(), label: names.map_or(Some(value), |n| n[i].as_str())?.into() })
        }).collect::<Option<_>>()?
    } else {
        p[titled].as_array()?.iter().map(|o| {
            only(o.as_object()?, &["const", "title"]).then_some(())?;
            let value = o["const"].as_str()?;
            let label = Some(text(&o["title"])?).filter(|t| !t.is_empty()).unwrap_or_else(|| value.into());
            Some(Choice { value: value.into(), label })
        }).collect::<Option<_>>()?
    };
    // Two that look the same: nobody could say which one was chosen.
    let twice = all.iter().enumerate().any(|(i, c)| all[..i].iter().any(|o| o.value == c.value || visible(&o.label) == visible(&c.label)));
    (!all.is_empty() && all.len() <= MOST_CHOICES && !twice).then_some(all)
}

/// What the person has sent, with nothing else in it. The error says which field, and why.
pub fn check(form: &Form, content: &Value) -> Result<Value, String> {
    let given = content.as_object().ok_or("This is no answer to a form.")?;
    if form.hidden || form.url.is_some() {
        return Err("Answer this in the terminal.".into());
    }
    if given.keys().any(|k| !form.fields.iter().any(|f| f.key == *k)) {
        return Err("This form does not ask for that.".into());
    }
    let mut out = Map::new();
    for f in &form.fields {
        let name = visible(&f.title);
        match given.get(&f.key) {
            None if f.required => return Err(format!("{name}: this is needed.")),
            None => {}
            Some(v) => {
                value(f, v).map_err(|why| format!("{name}: {why}"))?;
                out.insert(f.key.clone(), v.clone());
            }
        }
    }
    Ok(Value::Object(out))
}

fn value(f: &Field, v: &Value) -> Result<(), String> {
    let within = |n: f64, of: &str| {
        let least = f.min.as_ref().filter(|m| m.as_f64().is_some_and(|m| n < m));
        let most = f.max.as_ref().filter(|m| m.as_f64().is_some_and(|m| n > m));
        match (least, most) {
            (Some(m), _) => Err(format!("at least {m}{of}.")),
            (_, Some(m)) => Err(format!("at most {m}{of}.")),
            _ => Ok(()),
        }
    };
    let one_of = |v: &Value| v.as_str().is_some_and(|v| f.choices.iter().any(|c| c.value == v));
    match f.kind {
        Kind::Text => {
            let t = v.as_str().ok_or("this takes a text.")?;
            within(t.chars().count() as f64, " letters")?;
            match f.format.as_deref() {
                Some("email") if !email(t) => Err("this is no e-mail address.".into()),
                Some("uri") if !uri(t) => Err("this is no address, such as https://example.com.".into()),
                Some("date") if !date(t) => Err("a day looks like 2030-01-31.".into()),
                Some("date-time") if !date_time(t) => Err("a time looks like 2030-01-31T09:30:00Z.".into()),
                _ => Ok(()),
            }
        }
        Kind::Number => within(v.as_f64().ok_or("this takes a number.")?, ""),
        Kind::Whole => within(v.as_i64().ok_or("this takes a whole number.")? as f64, ""),
        Kind::YesNo => v.as_bool().map(|_| ()).ok_or_else(|| "this takes yes or no.".into()),
        Kind::One => if one_of(v) { Ok(()) } else { Err("choose one of these.".into()) },
        Kind::Some => {
            let all = v.as_array().ok_or("choose from these.")?;
            if !all.iter().all(one_of) || all.iter().enumerate().any(|(i, c)| all[..i].contains(c)) {
                return Err("choose from these.".into());
            }
            within(all.len() as f64, " of these")
        }
    }
}

fn email(t: &str) -> bool {
    let plain = !t.chars().any(|c| c.is_whitespace() || c.is_control());
    plain && t.split_once('@').is_some_and(|(who, host)| !who.is_empty() && !host.is_empty() && !host.contains('@') && !host.starts_with('.') && !host.ends_with('.'))
}

fn uri(t: &str) -> bool {
    let plain = !t.chars().any(|c| c.is_whitespace() || c.is_control());
    plain && t.split_once(':').is_some_and(|(scheme, rest)| {
        !rest.is_empty() && scheme.starts_with(|c: char| c.is_ascii_alphabetic()) && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    })
}

/// So many digits, and nothing else.
fn digits(t: &str, n: usize) -> Option<u32> {
    (t.len() == n && t.bytes().all(|b| b.is_ascii_digit())).then(|| t.parse().ok())?
}

fn date(t: &str) -> bool {
    let mut parts = t.split('-');
    let (Some(y), Some(m), Some(d), None) = (parts.next().and_then(|p| digits(p, 4)), parts.next().and_then(|p| digits(p, 2)), parts.next().and_then(|p| digits(p, 2)), parts.next()) else { return false };
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let days = match m {
        2 => if leap { 29 } else { 28 },
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => 0,
    };
    (1..=days).contains(&d)
}

fn date_time(t: &str) -> bool {
    let Some((day, time)) = t.split_once(['T', 't']) else { return false };
    let clock = |t: &str| t.split_once(':').is_some_and(|(h, m)| digits(h, 2).is_some_and(|h| h < 24) && digits(m, 2).is_some_and(|m| m < 60));
    let Some(at) = time.find(['Z', 'z', '+', '-']) else { return false };
    let (time, zone) = time.split_at(at);
    let zone = matches!(zone, "Z" | "z") || (zone.len() == 6 && clock(&zone[1..]));
    let Some((hm, s)) = time.rsplit_once(':') else { return false };
    let (s, part) = s.split_once('.').map_or((s, "0"), |(s, p)| (s, p));
    date(day) && zone && clock(hm) && digits(s, 2).is_some_and(|s| s <= 60) && !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit())
}

/// What Claude hears. `content` is for a form alone.
pub fn reply(action: &str, content: Option<Value>) -> Value {
    let mut out = json!({ "hookEventName": EVENT, "action": action });
    if let Some(c) = content {
        out["content"] = c;
    }
    json!({ "hookSpecificOutput": out })
}

/// For where there are no fields to fill in: who asks, for what.
pub fn words(form: &Form) -> String {
    let mut all = vec![form.message.clone()];
    all.extend(form.url.clone());
    all.extend(form.fields.iter().map(|f| format!("• {}{}", f.title, if f.required { "" } else { " (if you like)" })));
    visible(&all.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asks(schema: Value) -> Form {
        read(&json!({ "mcp_server_name": "garden", "message": "Which bed?", "mode": "form", "requested_schema": schema }))
    }
    fn of(p: Value) -> Form {
        asks(json!({ "type": "object", "properties": { "a": p }, "required": ["a"] }))
    }
    fn takes(f: &Form, v: Value) -> bool {
        check(f, &json!({ "a": v })).is_ok()
    }

    #[test]
    fn every_kind_that_the_protocol_has_is_shown_and_checked() {
        let is = |p: Value, good: &[Value], bad: &[Value]| {
            let f = of(p.clone());
            assert!(!f.hidden, "{p}");
            for v in good {
                assert_eq!(check(&f, &json!({ "a": v })), Ok(json!({ "a": v })), "{p}");
            }
            for v in bad {
                assert!(!takes(&f, v.clone()), "{p} took {v}");
            }
        };
        is(json!({ "type": "string", "minLength": 2, "maxLength": 3 }), &[json!("ab"), json!("æøå")], &[json!("a"), json!("abcd"), json!(12), json!(null), json!(["ab"])]);
        is(json!({ "type": "integer", "minimum": 1, "maximum": 9 }), &[json!(1), json!(9)], &[json!(0), json!(10), json!(2.5), json!("3"), json!(true)]);
        is(json!({ "type": "number", "minimum": 0.5 }), &[json!(0.5), json!(7)], &[json!(0.4), json!("1")]);
        is(json!({ "type": "boolean" }), &[json!(true), json!(false)], &[json!("true"), json!(1)]);
        is(json!({ "type": "string", "enum": ["b", "k"], "enumNames": ["Beans", "Kale"] }), &[json!("b")], &[json!("Beans"), json!("x"), json!(["b"])]);
        is(json!({ "type": "string", "oneOf": [{ "const": "b", "title": "Bean" }] }), &[json!("b")], &[json!("Bean")]);
        is(json!({ "type": "array", "items": { "type": "string", "enum": ["r", "h"] }, "minItems": 1 }), &[json!(["r"]), json!(["h", "r"])], &[json!([]), json!(["r", "r"]), json!(["x"]), json!("r")]);
        is(json!({ "type": "array", "items": { "anyOf": [{ "const": "r", "title": "Rake" }, { "const": "h", "title": "Hoe" }] }, "maxItems": 1 }), &[json!([]), json!(["r"])], &[json!(["r", "h"])]);
        is(json!({ "type": "string", "format": "email" }), &[json!("a@b.example")], &[json!("a"), json!("@b"), json!("a@"), json!("a b@c.d"), json!("a@b@c")]);
        is(json!({ "type": "string", "format": "uri" }), &[json!("https://a.example/x"), json!("mailto:a@b")], &[json!("a.example"), json!(":x"), json!("1a:x"), json!("https://a b")]);
        is(json!({ "type": "string", "format": "date" }), &[json!("2028-02-29"), json!("2030-12-31")], &[json!("2030-02-29"), json!("2030-13-01"), json!("2030-1-1"), json!("2030-01-00"), json!("31.01.2030"), json!("+030-01-01")]);
        is(json!({ "type": "string", "format": "date-time" }), &[json!("2030-01-31T09:30:00Z"), json!("2030-01-31T09:30:00.5+02:00")], &[json!("2030-01-31"), json!("2030-01-31T09:30:00"), json!("2030-01-31T25:30:00Z"), json!("2030-01-31T09:30Z"), json!("2030-01-31T09:30:00.Z"), json!("2030-01-31T09:30:00+2")]);
    }

    #[test]
    fn what_is_missing_or_was_not_asked_for_does_not_go() {
        let f = asks(json!({ "type": "object", "properties": { "a": { "type": "string", "title": "Bed" }, "b": { "type": "integer" } }, "required": ["a"] }));
        assert_eq!(check(&f, &json!({})), Err("Bed: this is needed.".into()));
        assert_eq!(check(&f, &json!({ "a": "x" })), Ok(json!({ "a": "x" })), "what the person left out is not made up");
        assert!(check(&f, &json!({ "a": "x", "c": 1 })).is_err() && check(&f, &json!("x")).is_err() && check(&f, &json!({ "a": "x", "b": null })).is_err());
        assert_eq!(check(&asks(json!({ "type": "object", "properties": {} })), &json!({})), Ok(json!({})), "one that only wants a yes");
    }

    #[test]
    fn the_fields_stand_as_the_server_has_them() {
        let text = r#"{"mcp_server_name":"garden","message":"?","requested_schema":{"type":"object","properties":{"zone":{"type":"string"},"bed":{"type":"string"},"age":{"type":"integer"}}}}"#;
        let mut hook: Value = serde_json::from_str(text).unwrap();
        hook[ORDER] = json!(order(text));
        assert_eq!(read(&hook).fields.iter().map(|f| f.key.as_str()).collect::<Vec<_>>(), ["zone", "bed", "age"]);
        for odd in ["", "{}", r#"{"requested_schema":null}"#, r#"{"requested_schema":{"properties":[1]}}"#] {
            assert!(order(odd).is_empty());
        }
    }

    #[test]
    fn a_suggestion_is_shown_and_only_when_it_fits() {
        let suggests = |p: Value| of(p).fields[0].suggests.clone();
        assert_eq!(suggests(json!({ "type": "integer", "maximum": 9, "default": 3 })), Some(json!(3)));
        assert_eq!(suggests(json!({ "type": "integer", "maximum": 2, "default": 3 })), None);
        assert_eq!(suggests(json!({ "type": "boolean", "default": false })), Some(json!(false)));
        let f = asks(json!({ "type": "object", "properties": { "a": { "type": "integer", "default": 3 } }, "required": ["a"] }));
        assert!(check(&f, &json!({})).is_err(), "nothing is filled in by itself");
    }

    #[test]
    fn what_a_card_cannot_show_whole_is_for_the_terminal() {
        for p in [
            json!({ "type": "string", "pattern": "^a$" }),
            json!({ "type": "string", "format": "password" }),
            json!({ "type": "object", "properties": {} }),
            json!({ "type": ["string", "null"] }),
            json!({ "type": "string", "enum": ["a", "b"], "enumNames": ["A"] }),
            json!({ "type": "string", "enum": ["a", "a"] }),
            json!({ "type": "string", "enum": ["a", "b"], "enumNames": ["Same", "Same"] }),
            json!({ "type": "string", "enum": [1] }),
            json!({ "type": "string", "enum": [] }),
            json!({ "type": "integer", "minimum": "1" }),
            json!({ "type": "integer", "multipleOf": 2 }),
            json!({ "type": "array", "items": { "type": "string" } }),
            json!({ "type": "array", "items": { "type": "string", "enum": ["a"] }, "uniqueItems": true }),
            json!({ "type": "string", "title": 7 }),
        ] {
            let f = of(p.clone());
            assert!(f.hidden && f.fields.is_empty() && !takes(&f, json!("a")), "{p}");
        }
        assert!(asks(json!({ "type": "object", "properties": {}, "required": ["a"] })).hidden, "it needs what it does not ask for");
        assert!(asks(json!({ "type": "object", "properties": {}, "allOf": [] })).hidden && asks(json!(null)).hidden);
        assert!(of(json!({ "type": "string", "description": "x".repeat(MOST_TEXT) })).hidden);
        assert!(read(&json!({ "message": "?", "mode": "form", "requested_schema": { "type": "object", "properties": {} } })).hidden, "nobody says which server asks");
        assert!(read(&json!({ "mcp_server_name": "garden", "mode": "picture" })).hidden);
    }

    #[test]
    fn an_address_is_whole_and_leads_where_it_says() {
        let url = |u: &str| read(&json!({ "mcp_server_name": "garden", "message": "Sign in.", "mode": "url", "url": u }));
        for good in ["https://garden.example/sign-in?a=b#c", "http://127.0.0.1:8080/x"] {
            assert_eq!((url(good).url.as_deref(), url(good).hidden), (Some(good), false));
        }
        for bad in ["", "javascript:alert(1)", "file:///etc/passwd", "https://", "https://bank.example@evil.example/", "https://a.example/\u{202e}x", "https://b\u{e4}nk.example", "https://a.example\\@b", "https://a b"] {
            assert_eq!((url(bad).url, url(bad).hidden), (None, true), "{bad}");
        }
        assert!(check(&url("https://garden.example"), &json!({})).is_err());
    }
}
