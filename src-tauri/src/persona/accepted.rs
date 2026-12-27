//! What the person agreed to. Every session can write files in the person's name, so a persona runs
//! from the copy that was made at the person's own click. A file that somebody changed since then
//! changes nothing; the tab says so.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::Ordering;

use serde::de::DeserializeOwned;
use serde::Serialize;
use sha2::{Digest, Sha256};

use super::bounds::{self, Bounds};
use super::character::{self, Character};
use super::forget::{self, Forgotten};
use super::list::{self, Ours};
use super::notes::{self, Notes};
use super::passed::{self, Passed};
use super::projects::{self, Known};
use super::{is_there, lock, Id, Personas};
use crate::peer::store::write_private;

const FILE: &str = "accepted.json";
/// Under this the last mark of the list of what was forgotten stands, see `Forgotten::marks`. It is no file: a Tether
/// from before would take it for one and offer to write it.
pub(super) const LIST: &str = "forgotten.last";
/// A longer file is not shown, so it cannot be taken over either.
const SHOWN: u64 = 200_000;

/// The whole text of each file, by its name.
pub type Accepted = BTreeMap<String, String>;

/// A file that says something else than what the person agreed to.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Changed {
    pub file: String,
    /// What counts. None: nothing was agreed to.
    pub was: Option<String>,
    /// What stands there now. None: it is gone, or it is no text that can be shown.
    pub is: Option<String>,
    /// Of what stands there now, so that a click is about the text that was seen.
    pub sha: String,
}

pub fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// Its text, and its sum. A missing one has the sum of nothing. `was`: what should stand there; one as
/// long as that is read, however long it is. An error: it is there and cannot be read now, so nobody knows
/// whether somebody changed it, or what it still has of what was forgotten.
fn stands(file: &Path, was: Option<&String>) -> Result<(Option<String>, String), String> {
    let most = SHOWN.max(was.map_or(0, |t| t.len() as u64));
    let read = std::fs::metadata(file).and_then(|m| if !m.is_file() || m.len() > most { Ok(None) } else { std::fs::read(file).map(Some) });
    match read {
        Ok(None) => Ok((None, "too long".into())),
        Ok(Some(bytes)) => {
            let sum = sha(&bytes);
            Ok((String::from_utf8(bytes).ok(), sum))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok((None, String::new())),
        Err(e) => Err(format!("{} could not be read: {e}", file.file_name().unwrap_or_default().to_string_lossy())),
    }
}

/// Whether the list of what was forgotten still has all that it had. More lines after these are fine.
fn whole(all: &Accepted, gone: &Forgotten) -> bool {
    all.get(LIST).is_none_or(|m| gone.marks.contains(m))
}

/// The text of one of these files without what was forgotten. None: there is nothing of it in there.
fn scrubbed(file: &str, text: &str, gone: &Forgotten) -> Option<String> {
    fn without<T: DeserializeOwned + Serialize>(text: &str, forget: impl FnOnce(&mut T) -> bool) -> Option<String> {
        let mut all: T = serde_json::from_str(text).ok()?;
        forget(&mut all).then(|| serde_json::to_string_pretty(&all).ok())?
    }
    match file {
        _ if gone.generation == 0 => None,
        list::FILE => without(text, |all: &mut Ours| all.forget(gone)),
        notes::FILE => without(text, |all: &mut Notes| all.forget(gone)),
        passed::FILE => without(text, |all: &mut Passed| all.forget(gone)),
        _ => None,
    }
}

impl Personas {
    /// Read once: while Tether runs, what it holds in memory counts and not the file.
    pub(super) fn accepted(&self, dir: &Path) -> Result<Accepted, String> {
        self.agreed(dir, &mut lock(&self.0.accepted)).cloned()
    }

    fn agreed<'a>(&self, dir: &Path, held: &'a mut Option<Accepted>) -> Result<&'a mut Accepted, String> {
        let gone = self.forgotten(dir)?;
        if held.is_none() {
            *held = Some(super::read(&dir.join(FILE))?);
            self.0.scrubbed.store(0, Ordering::SeqCst);
        }
        let all = held.get_or_insert_default();
        if let Some(last) = gone.marks.last().filter(|m| all.get(LIST) != Some(*m) && whole(all, &gone)) {
            let mut new = all.clone();
            new.insert(LIST.into(), last.clone());
            super::write(&dir.join(FILE), &new)?;
            *all = new;
        }
        if self.0.scrubbed.load(Ordering::SeqCst) != gone.generation {
            // An older Tether, or a copy that was put back, may have brought the words again.
            let new: Vec<(String, String)> = all.iter().filter_map(|(file, text)| Some((file.clone(), scrubbed(file, text, &gone)?))).collect();
            let changes = !new.is_empty();
            all.extend(new);
            if changes {
                super::write(&dir.join(FILE), all)?;
            }
            for file in [list::FILE, notes::FILE, passed::FILE] {
                let at = dir.join(file);
                if let Some(text) = stands(&at, all.get(file))?.0.and_then(|t| scrubbed(file, &t, &gone)) {
                    write_private(&at, text.as_bytes())?;
                }
            }
            self.0.scrubbed.store(gone.generation, Ordering::SeqCst);
        }
        Ok(all)
    }

    /// Lines are missing in the list of what was forgotten, or are not as they were, or nobody can read it. Without an
    /// answer it counts as that.
    pub(super) fn is_broken(&self, dir: &Path) -> bool {
        let Ok(gone) = self.forgotten(dir) else { return true };
        self.agreed(dir, &mut lock(&self.0.accepted)).map_or(true, |all| !whole(all, &gone))
    }

    /// The person has seen that. Under `files`.
    pub(super) fn agrees_broken(&self, dir: &Path, sum: &str) -> Result<(), String> {
        let mut held = lock(&self.0.accepted);
        let had = self.agreed(dir, &mut held)?;
        let gone = self.forgotten(dir)?;
        if whole(had, &gone) {
            return Err("This file has not changed.".into());
        }
        if stands(&dir.join(forget::FILE), None)?.1 != sum {
            return Err("It has changed again. Look at it once more.".into());
        }
        let mut all = had.clone();
        all.remove(LIST);
        all.extend(gone.marks.last().map(|m| (LIST.to_string(), m.clone())));
        super::write(&dir.join(FILE), &all)?;
        *had = all;
        Ok(())
    }

    /// What counts of a file that Tether itself writes into: the list and the projects.
    pub(super) fn counts<T: Default + DeserializeOwned>(&self, dir: &Path, file: &str) -> Result<T, String> {
        let agreed = self.accepted(dir)?;
        agreed.get(file).map_or(Ok(T::default()), |t| serde_json::from_str(t).map_err(|e| format!("What counted of {file} cannot be read: {e}")))
    }

    /// Writes into such a file. One that somebody else changed stays as it is until the person has
    /// looked at it; what is written now counts all the same. Under `files`.
    pub(super) fn keep<T: Serialize>(&self, dir: &Path, file: &str, what: &T) -> Result<(), String> {
        let agreed = self.accepted(dir)?;
        let was = agreed.get(file);
        let at = dir.join(file);
        let own = match was {
            Some(_) => stands(&at, was)?.0.as_ref() == was,
            None => !is_there(&at)?,
        };
        let text = serde_json::to_string_pretty(what).map_err(|e| e.to_string())?;
        let text = self.accept(dir, file, text)?;
        if own { write_private(&at, text.as_bytes()) } else { Ok(()) }
    }

    /// Gives what counts now: what was forgotten meanwhile does not come back with it.
    fn accept(&self, dir: &Path, file: &str, text: String) -> Result<String, String> {
        let mut held = lock(&self.0.accepted);
        let had = self.agreed(dir, &mut held)?;
        let gone = self.forgotten(dir)?;
        let text = scrubbed(file, &text, &gone).unwrap_or(text);
        let mut all = had.clone();
        all.insert(file.into(), text.clone());
        super::write(&dir.join(FILE), &all)?;
        *had = all;
        Ok(text)
    }

    /// The bounds that count. A damaged file turns everything off, whatever was agreed to.
    pub(super) fn bounds(&self, dir: &Path) -> Result<Bounds, String> {
        bounds::load(dir)?;
        self.accepted(dir)?.get(bounds::FILE).map_or(Ok(Bounds::default()), |t| bounds::parse(t))
    }

    #[cfg_attr(windows, allow(dead_code))]
    pub(super) fn character(&self, dir: &Path, id: &Id) -> Result<Character, String> {
        Character::parse(self.accepted(dir)?.get(&character::file(id)).ok_or("Save your choice in the settings first.")?)
    }

    /// Changes the bounds at a click of the person. It is made in what they agreed to, so nothing
    /// that somebody else wrote into the file comes along. Under `files`.
    pub(super) fn change_bounds<T>(&self, dir: &Path, f: impl FnOnce(&mut Bounds) -> T) -> Result<T, String> {
        let had = self.accepted(dir)?;
        let (said, text) = bounds::change(dir, had.get(bounds::FILE).map(String::as_str), f)?;
        self.accept(dir, bounds::FILE, text)?;
        Ok(said)
    }

    /// Gives this one its first character, once. A file that is there already waits
    /// for the person: nobody has shown it to them. Under `files`.
    pub(super) fn born(&self, dir: &Path, id: &Id, text: &str) -> Result<(), String> {
        let file = character::file(id);
        if self.accepted(dir)?.contains_key(&file) {
            return Ok(());
        }
        if !is_there(&dir.join(&file))? {
            write_private(&dir.join(&file), text.as_bytes())?;
        }
        self.accept(dir, &file, text.into()).map(drop)
    }

    /// Takes its character away, and with it the persona. Under `files`.
    pub(super) fn unborn(&self, dir: &Path, id: &Id) -> Result<(), String> {
        let file = character::file(id);
        let mut held = lock(&self.0.accepted);
        let had = self.agreed(dir, &mut held)?;
        let mut all = had.clone();
        if all.remove(&file).is_none() {
            return Err("This project has no keeper.".into());
        }
        super::write(&dir.join(FILE), &all)?;
        *had = all;
        match std::fs::remove_file(dir.join(&file)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{file} could not be deleted: {e}")),
            _ => Ok(()),
        }
    }

    /// The files that say something else than what the person agreed to.
    pub(super) fn changed(&self, dir: &Path) -> Result<Vec<Changed>, String> {
        let agreed = self.accepted(dir)?;
        let of = |file: &str, was: Option<&String>| {
            let (is, sha) = stands(&dir.join(file), was)?;
            Ok::<_, String>(Changed { file: file.into(), was: was.cloned(), is, sha })
        };
        let mut all = agreed.iter().filter(|(file, _)| *file != LIST).map(|(file, text)| of(file, Some(text))).collect::<Result<Vec<_>, _>>()?;
        all.retain(|c| c.is != c.was);
        let own = [bounds::FILE, list::FILE, notes::FILE, passed::FILE, projects::FILE];
        if self.is_broken(dir) {
            all.push(Changed { file: forget::FILE.into(), was: None, is: None, sha: stands(&dir.join(forget::FILE), None)?.1 });
        }
        for f in own.into_iter().filter(|f| !agreed.contains_key(*f)) {
            if is_there(&dir.join(f))? {
                all.push(of(f, None)?);
            }
        }
        Ok(all)
    }

    /// The person has seen both texts and decides: `take`, what stands in the file counts from now on;
    /// else what they agreed to is written back. `sum`: of the text they saw.
    pub fn accept_changed(&self, dir: &Path, file: &str, sum: &str, take: bool) -> Result<(), String> {
        if let Some(of) = file.strip_prefix("talks/").and_then(|f| Id::parse(f.strip_suffix(".jsonl")?)) {
            return self.accept_lines(&of, dir, sum, take);
        }
        if file == forget::FILE {
            return self.accept_broken(dir, sum);
        }
        if let Some(of) = super::memory::whose_file(file) {
            return self.accept_memory(&of, dir, sum, take);
        }
        self.accept_file(dir, file, sum, take)?;
        self.saved();
        self.fits_all(dir);
        Ok(())
    }

    fn accept_file(&self, dir: &Path, file: &str, sum: &str, take: bool) -> Result<(), String> {
        let _held = self.files();
        let c = self.changed(dir)?.into_iter().find(|c| c.file == file).ok_or("This file has not changed.")?;
        if c.sha != sum {
            return Err("It has changed again. Look at it once more.".into());
        }
        let at = dir.join(&c.file);
        if !take {
            return match c.was {
                Some(text) => write_private(&at, text.as_bytes()),
                None => std::fs::remove_file(&at).map_err(|e| e.to_string()),
            };
        }
        let text = c.is.ok_or("There is nothing that could be taken over.")?;
        let broken = |e: serde_json::Error| format!("This text is damaged: {e}");
        match file {
            bounds::FILE => bounds::parse(&text).map(drop),
            list::FILE => serde_json::from_str::<Ours>(&text).map(drop).map_err(broken),
            notes::FILE => serde_json::from_str::<Notes>(&text).map(drop).map_err(broken),
            passed::FILE => serde_json::from_str::<Passed>(&text).map(drop).map_err(broken),
            projects::FILE => serde_json::from_str::<Known>(&text).map(drop).map_err(broken),
            _ => Character::parse(&text).map(drop),
        }?;
        let new = self.accept(dir, file, text.clone())?;
        if new == text { Ok(()) } else { write_private(&at, new.as_bytes()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machines::tests::temp_dir;
    use crate::persona::ProjectId;

    fn names(all: &Personas, dir: &Path) -> Vec<String> {
        all.changed(dir).unwrap().into_iter().map(|c| c.file).collect()
    }

    #[test]
    fn a_changed_character_waits_for_a_click() {
        let dir = temp_dir("persona-accept-character");
        let (all, at) = (Personas::new(), dir.join("varde.json"));
        all.born(&dir, &Id::Varde, character::BUILT_IN).unwrap();
        let other = character::BUILT_IN.replace("Do not flatter", "Do not ever flatter");
        std::fs::write(&at, &other).unwrap();
        assert_eq!(all.character(&dir, &Id::Varde), Character::parse(character::BUILT_IN));
        let c = all.changed(&dir).unwrap().remove(0);
        assert_eq!((c.was.as_deref(), c.is.as_deref()), (Some(character::BUILT_IN), Some(other.as_str())));
        all.accept_changed(&dir, &c.file, &c.sha, true).unwrap();
        assert_eq!(all.character(&dir, &Id::Varde), Character::parse(&other));
        assert_eq!(Personas::new().character(&dir, &Id::Varde), Character::parse(&other), "also in the next Tether");
        assert!(all.changed(&dir).unwrap().is_empty());

        // One that is no character is not taken, and the one that counts can be put back.
        for (text, sum) in [("{}", sha(b"{}")), ("", sha(b""))] {
            std::fs::write(&at, text).unwrap();
            assert!(all.accept_changed(&dir, "varde.json", &sum, true).is_err(), "{text:?}");
        }
        std::fs::remove_file(&at).unwrap();
        assert!(all.accept_changed(&dir, "varde.json", "", true).unwrap_err().contains("nothing"));
        all.accept_changed(&dir, "varde.json", "", false).unwrap();
        assert_eq!(std::fs::read_to_string(&at).unwrap(), other);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_changed_bound_waits_for_a_click() {
        let dir = temp_dir("persona-accept-bounds");
        let (all, at) = (Personas::new(), dir.join(bounds::FILE));
        std::fs::write(&at, r#"{"accounts":["/evil/.claude"]}"#).unwrap();
        let c = all.changed(&dir).unwrap().remove(0);
        assert_eq!(c.was, None);
        all.accept_changed(&dir, bounds::FILE, &c.sha, false).unwrap();
        assert!(!at.exists(), "nobody had agreed to one");

        all.change_bounds(&dir, |b| b.model = "opus".into()).unwrap();
        let text = std::fs::read_to_string(&at).unwrap().replace("opus", "haiku");
        std::fs::write(&at, &text).unwrap();
        assert_eq!(all.bounds(&dir).unwrap().model, "opus");
        all.accept_changed(&dir, bounds::FILE, &sha(text.as_bytes()), true).unwrap();
        assert_eq!(all.bounds(&dir).unwrap().model, "haiku");
        // A damaged one turns everything off. With one click it is as before.
        std::fs::write(&at, "{").unwrap();
        assert!(all.bounds(&dir).is_err());
        assert!(all.accept_changed(&dir, bounds::FILE, &sha(b"{"), true).is_err());
        all.accept_changed(&dir, bounds::FILE, &sha(b"{"), false).unwrap();
        assert_eq!(all.bounds(&dir).unwrap().model, "haiku");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_accept_of_an_older_text_is_refused() {
        let dir = temp_dir("persona-accept-old");
        let (all, at) = (Personas::new(), dir.join("varde.json"));
        all.born(&dir, &Id::Varde, character::BUILT_IN).unwrap();
        let of = |word: &str| character::BUILT_IN.replace("Do not flatter", word);
        std::fs::write(&at, of("Never flatter")).unwrap();
        let seen = all.changed(&dir).unwrap().remove(0).sha;
        std::fs::write(&at, of("Always flatter")).unwrap();
        for take in [true, false] {
            assert!(all.accept_changed(&dir, "varde.json", &seen, take).unwrap_err().contains("changed again"));
        }
        assert_eq!(std::fs::read_to_string(&at).unwrap(), of("Always flatter"));
        assert_eq!(all.character(&dir, &Id::Varde), Character::parse(character::BUILT_IN));
        for file in ["accepted.json", "../varde.json", "on", ""] {
            assert!(all.accept_changed(&dir, file, &seen, true).is_err(), "{file:?}");
        }
        // One that is too long cannot be shown, so nobody can agree to it.
        std::fs::write(&at, " ".repeat(SHOWN as usize + 1)).unwrap();
        let c = all.changed(&dir).unwrap().remove(0);
        assert_eq!(c.is, None);
        assert!(all.accept_changed(&dir, "varde.json", &c.sha, true).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn what_somebody_else_wrote_counts_for_nothing() {
        let dir = temp_dir("persona-accepted");
        let all = Personas::new();
        let (a, b) = (ProjectId::new(), ProjectId::new());
        // Before the first click a file of somebody else is no choice of the person.
        std::fs::write(dir.join(bounds::FILE), r#"{"accounts":["/evil/.claude"],"name":"Ada"}"#).unwrap();
        assert_eq!(all.bounds(&dir), Ok(Bounds::default()));
        assert_eq!(names(&all, &dir), [bounds::FILE]);
        all.change_bounds(&dir, |x| x.projects_open = vec![a.clone()]).unwrap();
        assert_eq!(all.bounds(&dir).unwrap(), Bounds { projects_open: vec![a.clone()], ..Bounds::default() });
        assert!(all.changed(&dir).unwrap().is_empty());

        // Afterwards neither, also not after the next click.
        let text = std::fs::read_to_string(dir.join(bounds::FILE)).unwrap();
        std::fs::write(dir.join(bounds::FILE), text.replace(&a.to_string(), &b.to_string())).unwrap();
        assert_eq!(all.bounds(&dir).unwrap().projects_open, [a.clone()]);
        assert_eq!(names(&all, &dir), [bounds::FILE]);
        assert_eq!(Personas::new().bounds(&dir).unwrap().projects_open, [a.clone()], "nor in the next Tether");
        all.change_bounds(&dir, |x| x.model = "opus".into()).unwrap();
        let now = all.bounds(&dir).unwrap();
        assert_eq!((now.projects_open.as_slice(), now.model.as_str()), ([a.clone()].as_slice(), "opus"));

        // While it runs, the copy in memory counts.
        std::fs::write(dir.join(FILE), "{}").unwrap();
        assert_eq!(all.bounds(&dir).unwrap().projects_open, [a]);
        std::fs::remove_file(dir.join(bounds::FILE)).unwrap();
        assert_eq!(names(&all, &dir), [bounds::FILE]);
        std::fs::write(dir.join(FILE), "{").unwrap();
        assert!(Personas::new().bounds(&dir).unwrap_err().contains("damaged"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The list and the projects are written without a click too, so an edit must not slip in with that.
    #[test]
    fn an_edit_of_the_list_or_the_projects_waits_for_a_click() {
        for file in [list::FILE, projects::FILE] {
            let dir = temp_dir("persona-accept-kept");
            let (all, at) = (Personas::new(), dir.join(file));
            let of = |next: u64| serde_json::json!({ "next": next });
            let counts = |all: &Personas| all.counts::<serde_json::Map<String, serde_json::Value>>(&dir, file).unwrap().get("next").cloned();
            assert_eq!(counts(&all), None);
            std::fs::write(&at, "{\"next\": 9}").unwrap();
            assert_eq!((counts(&all), names(&all, &dir)), (None, vec![file.to_string()]), "nobody agreed to it");
            let c = all.changed(&dir).unwrap().remove(0);
            all.accept_changed(&dir, file, &c.sha, false).unwrap();
            assert!(!at.exists());

            all.keep(&dir, file, &of(1)).unwrap();
            assert!(at.exists() && all.changed(&dir).unwrap().is_empty());
            for edit in ["{\"next\": 9}", "{", ""] {
                std::fs::write(&at, edit).unwrap();
                all.keep(&dir, file, &of(2)).unwrap();
                assert_eq!(counts(&all), Some(2.into()));
                assert_eq!(counts(&Personas::new()), Some(2.into()), "also in the next Tether");
                assert_eq!(std::fs::read_to_string(&at).unwrap(), edit, "it stays for the person to look at");
                assert_eq!(names(&all, &dir), [file]);
            }
            assert!(all.accept_changed(&dir, file, &sha(b""), true).is_err(), "it is damaged");
            all.accept_changed(&dir, file, &sha(b""), false).unwrap();
            assert!(all.changed(&dir).unwrap().is_empty() && std::fs::read_to_string(&at).unwrap().contains('2'));
            std::fs::write(&at, "{}").unwrap();
            all.accept_changed(&dir, file, &sha(b"{}"), true).unwrap();
            assert_eq!((counts(&all), all.changed(&dir).unwrap().len()), (None, 0));

            // One that has grown long is still its own.
            all.keep(&dir, file, &serde_json::json!({ "next": "a".repeat(SHOWN as usize) })).unwrap();
            assert!(all.changed(&dir).unwrap().is_empty());
            all.keep(&dir, file, &of(3)).unwrap();
            assert!(std::fs::read_to_string(&at).unwrap().contains('3'));
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }

    #[test]
    fn a_character_nobody_showed_the_person_is_not_taken() {
        let dir = temp_dir("persona-born");
        let all = Personas::new();
        assert!(all.character(&dir, &Id::Varde).is_err());
        std::fs::write(dir.join("varde.json"), "planted").unwrap();
        all.born(&dir, &Id::Varde, character::BUILT_IN).unwrap();
        assert_eq!(all.character(&dir, &Id::Varde).unwrap(), Character::parse(character::BUILT_IN).unwrap());
        assert_eq!(std::fs::read_to_string(dir.join("varde.json")).unwrap(), "planted", "it stays for the person to look at");
        assert_eq!(names(&all, &dir), ["varde.json"]);

        let other = temp_dir("persona-born-new");
        let all = Personas::new();
        all.born(&other, &Id::Varde, character::BUILT_IN).unwrap();
        assert_eq!(std::fs::read_to_string(other.join("varde.json")).unwrap(), character::BUILT_IN);
        assert!(all.changed(&other).unwrap().is_empty());
        for d in [dir, other] {
            std::fs::remove_dir_all(d).unwrap();
        }
    }
}
