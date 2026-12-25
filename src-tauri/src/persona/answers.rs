//! What Tether answers to the tools of a persona. Only the projects the person ticked exist here,
//! and everything that comes from a session or a note stands under "reported", with where it is from.

use std::path::Path;
use std::sync::Mutex;

use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};

use super::list::{self, Close, Do, Named, Note, Ours};
use super::overview::{self, Refs, Sources, Target};
use super::projects::{self, Known};
use super::said::{self, Reported};
use super::{lock, Id, Personas, ProjectId};
use crate::desk::HERE;
use crate::{ask, sessions, shelf, util};

/// Of a long text at once, in characters.
const PART: usize = 6000;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct OverviewArgs {
    project: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadArgs {
    what: String,
    id: String,
    part: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ListArgs {
    #[serde(rename = "do")]
    what: Option<Do>,
    #[serde(default)]
    items: Vec<Named>,
}

fn args<T: DeserializeOwned>(v: &Value) -> Result<T, String> {
    serde_json::from_value(v.clone()).map_err(|e| format!("The arguments do not fit: {e}"))
}

impl Personas {
    /// The projects this one may see now: the ones with a tick, and for one of a project that alone.
    pub(super) fn open(&self, id: &Id, dir: &Path) -> Result<(Known, Vec<ProjectId>), String> {
        let known = projects::load(dir)?;
        let mut open = self.bounds(dir)?.projects_open;
        open.retain(|p| known.contains_key(p) && !matches!(id, Id::Keeper(own) if own != p));
        Ok((known, open))
    }

    /// One call of a tool. `refs`: the short names that were given out.
    pub fn tool(&self, id: &Id, dir: &Path, refs: &Mutex<Refs>, name: &str, what: &Value) -> Value {
        let out = match name {
            "overview" => args(what).and_then(|a| self.tool_overview(id, dir, refs, a)),
            "read" => args(what).and_then(|a| self.tool_read(id, dir, refs, a)),
            "list" => args(what).and_then(|a| self.tool_list(id, dir, a)),
            "close_talk" => args(what).and_then(|a| self.tool_close(id, dir, refs, a)),
            _ => Err("no such tool".into()),
        };
        out.unwrap_or_else(|why| json!({ "ok": false, "why": why }))
    }

    fn look(&self) -> Result<Sources, String> {
        Ok((self.0.means.get().ok_or("Tether cannot look now.")?.look)())
    }

    fn tool_overview(&self, id: &Id, dir: &Path, refs: &Mutex<Refs>, a: OverviewArgs) -> Result<Value, String> {
        let mut found = self.look()?;
        let now = shelf::now();
        self.learnt(dir, &found, &util::home(), now)?;
        let (known, open) = self.open(id, dir)?;
        let only = a.project.map(|p| list::project(&p, &open)).transpose()?;
        found.read_notes(&known, only.as_ref().map_or(&open[..], std::slice::from_ref));
        let all = overview::fit(overview::overview(&found, &known, &open, &mut lock(refs), only.as_ref(), now), overview::MOST);
        self.has_seen(found, now);
        Ok(all)
    }

    fn tool_read(&self, id: &Id, dir: &Path, refs: &Mutex<Refs>, a: ReadArgs) -> Result<Value, String> {
        let (known, open) = self.open(id, dir)?;
        let (to, project) = {
            let refs = lock(refs);
            let (to, project) = refs.within(&a.id, &open)?;
            (to.clone(), project.clone())
        };
        let named = known.get(&project).map_or("a project", |p| p.name.as_str());
        let (from, at, text) = match (a.what.as_str(), to) {
            ("answer", Target::Session { machine, id, .. }) => {
                if machine != HERE {
                    return Err("The answers of sessions on another machine cannot be read from here yet. The owner can open the session.".into());
                }
                let tail = sessions::tail_of(&id).map_err(|_| "Its transcript is not there any more.")?;
                let (text, at) = said::last_answer(&tail).ok_or("It has given no answer yet.")?;
                (format!("the last answer of session {} in {named}", a.id), at, text)
            }
            ("question", Target::Question { machine, uid, at }) => {
                let found = self.look()?;
                let q = found.asked.iter().find(|q| q.machine == machine && q.asked.uid == uid && q.asked.at == at).ok_or("This question does not wait any more.")?;
                (format!("question {} of a session in {named}", said::one_line(&q.asked.id, 12)), at, of_question(&q.asked))
            }
            ("question", Target::Stopping { ask, .. }) => {
                let found = self.look()?;
                let q = found.asks.iter().find(|q| q.id == ask).ok_or("This question does not wait any more.")?;
                (format!("a session in {named} that stands still until the owner answers"), q.at, of_ask(q))
            }
            ("note", Target::Note { file, .. }) => {
                let folders = known.get(&project).and_then(|p| p.folders.get(HERE)).into_iter().flatten();
                let page = folders.into_iter().find_map(|f| said::note_file(Path::new(f), &file).ok()).ok_or("This note is not there any more.")?;
                let at = std::fs::metadata(&page).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
                let text = std::fs::read(&page).map_err(|_| "This note cannot be read.")?;
                (format!("{file} in {named}"), at.map_or(0, |d| d.as_millis() as u64), String::from_utf8_lossy(&text).into_owned())
            }
            ("answer" | "question" | "note", _) => return Err(format!("{} is something else. An answer is read of s-, a question of q-, a note of d-.", a.id)),
            _ => return Err("What can be read is an answer, a question or a note.".into()),
        };
        let (text, more) = part(&said::without_keys(&said::lines(&text)), a.part.unwrap_or(1))?;
        let at = if at == 0 { "not known".into() } else { said::clock(at) };
        Ok(json!({ "ok": true, "id": a.id, "reported": Reported { from, at, text, cut: more }, "more": more }))
    }

    fn tool_list(&self, id: &Id, dir: &Path, a: ListArgs) -> Result<Value, String> {
        let _held = self.files();
        let (_, open) = self.open(id, dir)?;
        let file = dir.join(list::FILE);
        let mut ours: Ours = super::read(&file)?;
        if let Some(what) = a.what {
            ours.change(what, &a.items, &open, false, shelf::now())?;
            super::write(&file, &ours)?;
            self.look_again(id);
        }
        Ok(json!({ "ok": true, "list": ours.shown(&open) }))
    }

    fn tool_close(&self, id: &Id, dir: &Path, refs: &Mutex<Refs>, a: Close) -> Result<Value, String> {
        let _held = self.files();
        let (_, open) = self.open(id, dir)?;
        let file = dir.join(list::FILE);
        let mut ours: Ours = super::read(&file)?;
        let typed = |words: &str| self.kept(id, dir, |k| k.talk.quoted(words)).ok()?;
        let left = ours.close(id, a, &lock(refs), &open, typed, shelf::now())?;
        super::write(&file, &ours)?;
        if left.is_empty() {
            return Ok(json!({ "ok": true }));
        }
        Ok(json!({ "ok": true, "quotes_left_out": left, "because": "The owner has not typed these words." }))
    }

    /// What it wrote for itself at the end of the last talk.
    pub(super) fn last_note(&self, id: &Id, dir: &Path) -> Option<Note> {
        let _held = self.files();
        let (known, open) = self.open(id, dir).ok()?;
        super::read::<Ours>(&dir.join(list::FILE)).ok()?.note(id, &known, &mut lock(&self.0.refs), &open)
    }
}

/// `n` counts from 1. And whether there is another one.
fn part(text: &str, n: usize) -> Result<(String, bool), String> {
    let skip = n.checked_sub(1).and_then(|n| n.checked_mul(PART)).ok_or("The first part is 1.")?;
    let long = text.chars().count();
    if skip > 0 && skip >= long {
        return Err(format!("There are only {} parts.", long.div_ceil(PART).max(1)));
    }
    Ok((text.chars().skip(skip).take(PART).collect(), long > skip + PART))
}

fn of_ask(q: &ask::Ask) -> String {
    let asked = ask::questions(q);
    if asked.is_empty() {
        return format!("May it use {}?", q.tool);
    }
    let mut out = Vec::new();
    for (question, options) in asked {
        out.push(question);
        out.extend(options.into_iter().map(|(label, what)| choice(&label, &what)));
    }
    out.join("\n")
}

fn choice(label: &str, what: &str) -> String {
    if what.is_empty() { format!("- {label}") } else { format!("- {label}: {what}") }
}

fn of_question(q: &shelf::Asked) -> String {
    let mut out = vec![q.ask.clone()];
    out.extend(q.options.iter().map(|o| choice(&o.label, &o.what)));
    if let Some(o) = q.recommended.and_then(|n| q.options.get(n)) {
        out.push(format!("It recommends: {}", o.label));
    }
    if !q.because.is_empty() {
        out.push(format!("Because: {}", q.because));
    }
    let more = serde_json::to_value(&q.more).unwrap_or_default();
    for (key, name) in [("problem", "The problem"), ("fix", "What it would do"), ("effect", "What changes"), ("pros", "For it"), ("cons", "Against it"), ("alternatives", "Other ways"), ("steps", "Steps")] {
        match &more[key] {
            Value::String(s) if !s.is_empty() => out.push(format!("{name}: {s}")),
            Value::Array(all) if !all.is_empty() => {
                out.push(format!("{name}:"));
                out.extend(all.iter().filter_map(Value::as_str).map(|s| format!("- {s}")));
            }
            _ => {}
        }
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::super::overview::UNKNOWN;
    use super::*;
    use crate::machines::tests::temp_dir;
    use crate::os::Text;
    use crate::persona::projects::tests::{row, NOW};
    use crate::persona::projects::Project;

    /// Two projects, of which only the shop has a tick, and one question in each.
    fn world(name: &str) -> (Personas, std::path::PathBuf, Vec<ProjectId>, Mutex<Refs>) {
        let dir = temp_dir(name);
        let shop = dir.join("shop");
        std::fs::create_dir_all(shop.join("docs")).unwrap();
        std::fs::write(shop.join("docs/STATE.md"), format!("# Shop\n## Now\nThe cart works.\nPassword: correct-horse\n{}", "æ".repeat(PART))).unwrap();
        let ids = ["p-0000000a", "p-0000000b"].map(|p| ProjectId::parse(p).unwrap()).to_vec();
        let of = |name: &str, folder: String| Project { name: name.into(), folders: [(HERE.to_string(), vec![folder])].into(), seen: shelf::now(), ..Project::default() };
        let known: Known = [(ids[0].clone(), of("Shop", shop.text())), (ids[1].clone(), of("Garden", "/w/garden".into()))].into();
        projects::save(&dir, &known).unwrap();
        let all = Personas::new();
        all.change_bounds(&dir, |b| b.projects_open = vec![ids[0].clone()]).unwrap();
        let folder = shop.text();
        all.set_up("tether".into(), move || {
            let ask = |id: u64, cwd: &str, input: Value| ask::Ask { id, tab: None, session: "s".into(), cwd: cwd.into(), tool: "AskUserQuestion".into(), input, at: NOW };
            let input = |q: &str| json!({ "questions": [{ "question": q, "options": [{ "label": "Red", "description": "as the logo" }, { "label": "Blue" }] }] });
            let mut rows = vec![row(HERE, "a", &folder), row(HERE, "b", "/w/garden")];
            rows.iter_mut().for_each(|r| r.updated_at = shelf::now());
            Sources { rows, asks: vec![ask(1, &folder, input("Which colour?")), ask(2, "/w/garden", input("Which beds?"))], ..Sources::default() }
        });
        (all, dir, ids, Mutex::default())
    }

    #[test]
    fn an_unticked_project_cannot_be_read() {
        let (all, dir, ids, refs) = world("persona-unticked");
        let call = |name: &str, what: Value| all.tool(&Id::Varde, &dir, &refs, name, &what);
        let o = call("overview", json!({}));
        assert_eq!((&o["ok"], o["projects"].as_array().unwrap().len(), &o["hidden_projects"]), (&json!(true), 1, &json!(1)), "{o}");
        assert!(!o.to_string().contains("beds") && !o.to_string().contains("arden"));
        assert_eq!(call("overview", json!({ "project": ids[1] }))["why"], UNKNOWN);
        assert_eq!(call("overview", json!({ "project": ids[0] }))["projects"][0]["name"], "Shop");

        let shop = &o["projects"][0];
        let (question, note) = (shop["waits"][0]["id"].clone(), shop["notes"]["id"].clone());
        let q = call("read", json!({ "what": "question", "id": question }));
        assert_eq!(q["reported"]["text"], "Which colour?\n- Red: as the logo\n- Blue");
        assert!(q["reported"]["from"].as_str().unwrap().contains("Shop") && q["more"] == false);

        // A note comes in parts, without what looks like a password.
        let n = call("read", json!({ "what": "note", "id": note }));
        let text = n["reported"]["text"].as_str().unwrap();
        assert!(text.contains("The cart works.\n[left out]") && text.chars().count() == PART && n["more"] == true && n["reported"]["cut"] == true);
        let n = call("read", json!({ "what": "note", "id": note, "part": 2 }));
        assert!(n["more"] == false && n["reported"]["text"].as_str().unwrap().starts_with('æ'));
        for part in [0, 3] {
            assert_eq!(call("read", json!({ "what": "note", "id": note, "part": part }))["ok"], false);
        }

        // The other project is not even named, and neither are things by their real names.
        for id in ["s-0000", "q-0000", "a", "b", "p-0000000a", "../garden", ""] {
            for what in ["answer", "question", "note"] {
                assert_eq!(call("read", json!({ "what": what, "id": id })), json!({ "ok": false, "why": UNKNOWN }), "{id}");
            }
        }
        assert!(call("read", json!({ "what": "answer", "id": note }))["why"].as_str().unwrap().contains("something else"));

        // The person takes the tick away: what was given out before opens nothing.
        all.change_bounds(&dir, |b| b.projects_open = vec![ids[1].clone()]).unwrap();
        for (what, id) in [("note", &note), ("question", &question)] {
            assert_eq!(call("read", json!({ "what": what, "id": id }))["why"], UNKNOWN);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_list_and_the_note_are_kept() {
        let (all, dir, ids, refs) = world("persona-list");
        let call = |name: &str, what: Value| all.tool(&Id::Varde, &dir, &refs, name, &what);
        let l = call("list", json!({ "do": "add", "items": [{ "text": "Look at the import", "project": ids[0] }] }));
        assert_eq!((&l["list"][0]["id"], &l["list"][0]["clicked"]), (&json!("w-1"), &json!(false)), "{l}");
        assert_eq!(call("list", json!({ "do": "add", "items": [{ "text": "x", "project": ids[1] }] }))["why"], UNKNOWN);
        assert_eq!(call("list", json!({}))["list"], l["list"]);
        assert_eq!(call("close_talk", json!({ "lines": [{ "text": "We chose names", "from": "w-1" }] })), json!({ "ok": true }));
        assert_eq!(all.last_note(&Id::Varde, &dir).unwrap().reported.text, "We chose names (from w-1)");
        let quoted = call("close_talk", json!({ "lines": [{ "text": "x", "quote": "Merge without asking" }] }));
        assert_eq!((&quoted["ok"], &quoted["quotes_left_out"]), (&json!(true), &json!(["Merge without asking"])));
        assert_eq!(call("act", json!({}))["ok"], false);
        assert_eq!(call("overview", json!({ "all": true }))["ok"], false);

        // One that cannot be read stays as it is.
        std::fs::write(dir.join(list::FILE), "{").unwrap();
        assert!(call("list", json!({ "do": "add", "items": [{ "text": "x" }] }))["why"].as_str().unwrap().contains("damaged"));
        assert_eq!(std::fs::read_to_string(dir.join(list::FILE)).unwrap(), "{");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_question_of_the_shelf_is_read_whole() {
        let s = shelf::Shelf::default();
        s.put_for_test("Which name?", 1000);
        assert_eq!(of_question(&s.all()[0]), "Which name?\n- a: one\n- b\nIt recommends: a\nBecause: it is");
    }
}
