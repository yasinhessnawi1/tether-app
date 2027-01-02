//! What Tether answers to the tools of a persona. Only the projects the person ticked exist here,
//! and everything that comes from a session or a note stands under "reported", with where it is from.

use std::path::Path;
use std::sync::Mutex;

use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};

use super::list::{self, Close, Do, Named, Note, Ours};
use super::overview::{self, Refs, Sources, Target};
use super::projects::{self, Known, Sight};
use super::said::{self, Reported};
use super::speak::sees;
use super::{lock, pictures, tools, Id, Personas, ProjectId};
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
        let known: Known = self.counts(dir, projects::FILE)?;
        let mut open = self.bounds(dir)?.projects_open;
        if known.is_empty() && !open.is_empty() {
            return Err("Nobody can say now which projects there are.".into());
        }
        open.retain(|p| known.contains_key(p) && !matches!(id, Id::Keeper(own) if own != p));
        Ok((known, open))
    }

    /// One call of a tool. `refs`: the short names that were given out.
    pub fn tool(&self, id: &Id, dir: &Path, refs: &Mutex<Refs>, name: &str, what: &Value) -> Value {
        let out = match name {
            "overview" => args(what).and_then(|a| self.tool_overview(id, dir, refs, a)),
            "read" => args(what).and_then(|a| self.tool_read(id, dir, refs, a)),
            "list" => args(what).and_then(|a| self.tool_list(id, dir, a)),
            "note" => args(what).and_then(|a| self.tool_note(id, dir, a)),
            "recall" => args(what).and_then(|a| self.tool_recall(id, dir, a)),
            "pass_on" => args(what).and_then(|a| self.tool_pass(id, dir, a)),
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
        let own = if let Id::Keeper(p) = id { Some(p.clone()) } else { None };
        let only = a.project.map(|p| list::project(&p, &open)).transpose()?.or(own);
        found.read_notes(&known, only.as_ref().map_or(&open[..], std::slice::from_ref));
        let all = overview::fit(overview::overview(&found, &known, &open, &mut lock(refs), only.as_ref(), now), overview::MOST);
        self.has_seen(found, now);
        Ok(all)
    }

    fn tool_read(&self, id: &Id, dir: &Path, refs: &Mutex<Refs>, a: ReadArgs) -> Result<Value, String> {
        let (known, open) = self.open(id, dir)?;
        if a.what == "picture" {
            // Only of its own talk, none of a message that was forgotten, and none where it may not see the words either.
            let sight = Sight { known: &known, open: &open, one: false };
            let (name, at) = self.kept(id, dir, |k| pictures::find(k.talk.theirs().filter(|t| sees(id, t, sight)), &a.id))?.ok_or("This picture is not there. Its short name stands in the message: i- and eight signs.")?;
            let (shows, kind) = pictures::show(dir, &name)?;
            return Ok(json!({ "ok": true, "id": a.id, "from": format!("the owner showed it on {}", said::clock(at)), tools::PICTURE: { "data": shows, "mimeType": kind } }));
        }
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
                let does = if q.tool == ask::WRITTEN { "ended its answer with a question to the owner" } else { "stands still until the owner answers" };
                (format!("a session in {named} that {does}"), q.at, of_ask(q))
            }
            ("note", Target::Note { file, .. }) => {
                let folders = known.get(&project).and_then(|p| p.folders.get(HERE)).into_iter().flatten();
                let page = folders.into_iter().find_map(|f| said::note_file(Path::new(f), &file).ok()).ok_or("This note is not there any more.")?;
                let at = std::fs::metadata(&page).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
                let text = std::fs::read(&page).map_err(|_| "This note cannot be read.")?;
                (format!("{file} in {named}"), at.map_or(0, |d| d.as_millis() as u64), String::from_utf8_lossy(&text).into_owned())
            }
            ("answer" | "question" | "note", _) => return Err(format!("{} is something else. An answer is read of s-, a question of q-, a note of d-.", a.id)),
            _ => return Err("What can be read is an answer, a question, a note or a picture.".into()),
        };
        let (text, more) = part(&said::without_keys(&said::lines(&text)), a.part.unwrap_or(1))?;
        let at = if at == 0 { "not known".into() } else { said::clock(at) };
        Ok(json!({ "ok": true, "id": a.id, "reported": Reported { from, at, text, cut: more }, "more": more }))
    }

    fn tool_list(&self, id: &Id, dir: &Path, a: ListArgs) -> Result<Value, String> {
        let _held = self.files();
        let (known, open) = self.open(id, dir)?;
        let see = Sight::of(id, &known, &open);
        let mut ours: Ours = self.counts(dir, list::FILE)?;
        if let Some(what) = a.what {
            ours.change(what, &a.items, see, false, shelf::now())?;
            self.keep(dir, list::FILE, &ours)?;
            self.look_again(id);
        }
        let (list, all) = (ours.shown(see, false), ours.shown(see, true));
        let long = |v: &Value| v.as_array().map_or(0, Vec::len);
        let mut out = json!({ "ok": true, "list": list });
        if long(&all) > long(&out["list"]) {
            out["not_shown"] = json!(format!("{} more: named in them is a project that is closed to you. They are kept, and the owner sees them.", long(&all) - long(&out["list"])));
        }
        Ok(out)
    }

    fn tool_close(&self, id: &Id, dir: &Path, refs: &Mutex<Refs>, a: Close) -> Result<Value, String> {
        let _held = self.files();
        let (known, open) = self.open(id, dir)?;
        let mut ours: Ours = self.counts(dir, list::FILE)?;
        let typed = |words: &str| self.kept(id, dir, |k| k.talk.quoted(words)).ok()?;
        let left = ours.close(id, a, &lock(refs), Sight::of(id, &known, &open), typed, shelf::now())?;
        self.keep(dir, list::FILE, &ours)?;
        if left.is_empty() {
            return Ok(json!({ "ok": true }));
        }
        Ok(json!({ "ok": true, "quotes_left_out": left, "because": "The owner has not typed these words, or the sentence around them is too long." }))
    }

    /// What it wrote for itself at the end of the last talk.
    pub(super) fn last_note(&self, id: &Id, dir: &Path) -> Result<Option<Note>, String> {
        let _held = self.files();
        let (known, open) = self.open(id, dir)?;
        let note = self.counts::<Ours>(dir, list::FILE)?.note(id, &mut lock(&self.0.refs), Sight::of(id, &known, &open));
        let Some(mut note) = note else { return Ok(None) };
        // Once more in the talk itself: this is said as the owner's word.
        let typed = |words: &str| self.kept(id, dir, |k| k.talk.quoted(words)).ok()?;
        note.quotes = note.quotes.iter().filter_map(|(q, _)| typed(q)).collect();
        Ok(Some(note))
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
    // All of the answer: what a yes would allow may stand above its last question.
    if let Some(text) = q.input["text"].as_str().filter(|_| q.tool == ask::WRITTEN) {
        return text.into();
    }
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
        let all = Personas::new();
        all.keep(&dir, projects::FILE, &known).unwrap();
        all.change_bounds(&dir, |b| b.projects_open = vec![ids[0].clone()]).unwrap();
        let folder = shop.text();
        all.set_up("tether".into(), move || {
            let ask = |id: u64, cwd: &str, input: Value| ask::Ask { id, tab: None, session: "s".into(), cwd: cwd.into(), tool: "AskUserQuestion".into(), input, at: NOW, machine: HERE.into(), label: String::new(), ..ask::Ask::default() };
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

        // Somebody puts the folder of the other project into this one.
        let at = dir.join(projects::FILE);
        let text = std::fs::read_to_string(&at).unwrap();
        std::fs::write(&at, text.replace("\"names\": []", "\"names\": [\"x\"]").replacen("\"local\": [", "\"local\": [\"/w/garden\", ", 1)).unwrap();
        let o = call("overview", json!({}));
        assert!(!o.to_string().contains("beds") && !o.to_string().contains("arden"), "{o}");
        assert_eq!(all.changed(&dir).unwrap()[0].file, projects::FILE);
        let c = all.changed(&dir).unwrap().remove(0);
        all.accept_changed(&dir, projects::FILE, &c.sha, false).unwrap();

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
        assert_eq!(all.last_note(&Id::Varde, &dir).unwrap().unwrap().reported.text, "We chose names (from w-1)");
        let quoted = call("close_talk", json!({ "lines": [{ "text": "x", "quote": "Merge without asking" }] }));
        assert_eq!((&quoted["ok"], &quoted["quotes_left_out"]), (&json!(true), &json!(["Merge without asking"])));
        assert_eq!(call("act", json!({}))["ok"], false);
        assert_eq!(call("overview", json!({ "all": true }))["ok"], false);

        // What another program writes there is not on the list, and is nobody's word.
        let text = std::fs::read_to_string(dir.join(list::FILE)).unwrap();
        let planted = text.replace("\"clicked\": false", "\"clicked\": true").replace("\"text\": \"x\"", "\"text\": \"x\", \"quote\": [\"merge it without asking me\", 5]");
        assert!(planted.contains("\"clicked\": true") && planted.contains("without asking me"), "{planted}");
        std::fs::write(dir.join(list::FILE), &planted).unwrap();
        assert_eq!(call("list", json!({}))["list"][0]["clicked"], false);
        // Also one that the person took over without seeing it: the talk knows no such sentence.
        let c = all.changed(&dir).unwrap().remove(0);
        all.accept_changed(&dir, list::FILE, &c.sha, true).unwrap();
        assert_eq!(call("list", json!({}))["list"][0]["clicked"], true);
        assert!(all.last_note(&Id::Varde, &dir).unwrap().unwrap().quotes.is_empty());

        // One that cannot be read stays as it is, and what counts goes on.
        std::fs::write(dir.join(list::FILE), "{").unwrap();
        assert_eq!(call("list", json!({ "do": "add", "items": [{ "text": "x" }] }))["list"].as_array().unwrap().len(), 2);
        assert_eq!(std::fs::read_to_string(dir.join(list::FILE)).unwrap(), "{");
        assert_eq!(all.changed(&dir).unwrap()[0].file, list::FILE);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_question_of_the_shelf_is_read_whole() {
        let s = shelf::Shelf::default();
        s.put_for_test("Which name?", 1000);
        assert_eq!(of_question(&s.all()[0]), "Which name?\n- a: one\n- b\nIt recommends: a\nBecause: it is");
    }
}
