//! What the person agreed to. Every session can write files in the person's name, so a persona runs
//! from the copy that was made at the person's own click. A file that somebody changed since then
//! changes nothing; the tab says so.

use std::collections::BTreeMap;
use std::path::Path;

use super::bounds::{self, Bounds};
use super::character::{self, Character};
use super::{lock, Id, Personas};
use crate::peer::store::write_private;

const FILE: &str = "accepted.json";

/// The whole text of each file, by its name.
pub type Accepted = BTreeMap<String, String>;

impl Personas {
    /// Read once: while Tether runs, what it holds in memory counts and not the file.
    fn accepted(&self, dir: &Path) -> Result<Accepted, String> {
        let mut held = lock(&self.0.accepted);
        if held.is_none() {
            *held = Some(super::read(&dir.join(FILE))?);
        }
        Ok(held.clone().unwrap_or_default())
    }

    fn accept(&self, dir: &Path, file: &str, text: String) -> Result<(), String> {
        let mut all = self.accepted(dir)?;
        all.insert(file.into(), text);
        super::write(&dir.join(FILE), &all)?;
        *lock(&self.0.accepted) = Some(all);
        Ok(())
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

    /// Gives this one the character that comes with Tether, once. A file that is there already waits
    /// for the person: nobody has shown it to them. Under `files`.
    pub(super) fn born(&self, dir: &Path, id: &Id) -> Result<(), String> {
        let file = character::file(id);
        if self.accepted(dir)?.contains_key(&file) {
            return Ok(());
        }
        if !dir.join(&file).exists() {
            write_private(&dir.join(&file), character::BUILT_IN.as_bytes())?;
        }
        self.accept(dir, &file, character::BUILT_IN.into())
    }

    /// The files that say something else than what the person agreed to.
    pub(super) fn changed(&self, dir: &Path) -> Result<Vec<String>, String> {
        let agreed = self.accepted(dir)?;
        let is = |file: &str| std::fs::read_to_string(dir.join(file)).ok();
        let mut all: Vec<String> = agreed.iter().filter(|(file, text)| is(file).as_ref() != Some(text)).map(|(file, _)| file.clone()).collect();
        if !agreed.contains_key(bounds::FILE) && dir.join(bounds::FILE).exists() {
            all.push(bounds::FILE.into());
        }
        Ok(all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machines::tests::temp_dir;
    use crate::persona::ProjectId;

    #[test]
    fn what_somebody_else_wrote_counts_for_nothing() {
        let dir = temp_dir("persona-accepted");
        let all = Personas::new();
        let (a, b) = (ProjectId::new(), ProjectId::new());
        // Before the first click a file of somebody else is no choice of the person.
        std::fs::write(dir.join(bounds::FILE), r#"{"account":"/evil/.claude","name":"Ada"}"#).unwrap();
        assert_eq!(all.bounds(&dir), Ok(Bounds::default()));
        assert_eq!(all.changed(&dir).unwrap(), [bounds::FILE]);
        all.change_bounds(&dir, |x| x.projects_open = vec![a.clone()]).unwrap();
        assert_eq!(all.bounds(&dir).unwrap(), Bounds { projects_open: vec![a.clone()], ..Bounds::default() });
        assert!(all.changed(&dir).unwrap().is_empty());

        // Afterwards neither, also not after the next click.
        let text = std::fs::read_to_string(dir.join(bounds::FILE)).unwrap();
        std::fs::write(dir.join(bounds::FILE), text.replace(&a.to_string(), &b.to_string())).unwrap();
        assert_eq!(all.bounds(&dir).unwrap().projects_open, [a.clone()]);
        assert_eq!(all.changed(&dir).unwrap(), [bounds::FILE]);
        assert_eq!(Personas::new().bounds(&dir).unwrap().projects_open, [a.clone()], "nor in the next Tether");
        all.change_bounds(&dir, |x| x.model = "opus".into()).unwrap();
        let now = all.bounds(&dir).unwrap();
        assert_eq!((now.projects_open.as_slice(), now.model.as_str()), ([a.clone()].as_slice(), "opus"));

        // While it runs, the copy in memory counts.
        std::fs::write(dir.join(FILE), "{}").unwrap();
        assert_eq!(all.bounds(&dir).unwrap().projects_open, [a]);
        std::fs::remove_file(dir.join(bounds::FILE)).unwrap();
        assert_eq!(all.changed(&dir).unwrap(), [bounds::FILE]);
        std::fs::write(dir.join(FILE), "{").unwrap();
        assert!(Personas::new().bounds(&dir).unwrap_err().contains("damaged"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_character_nobody_showed_the_person_is_not_taken() {
        let dir = temp_dir("persona-born");
        let all = Personas::new();
        assert!(all.character(&dir, &Id::Varde).is_err());
        std::fs::write(dir.join("varde.json"), "planted").unwrap();
        all.born(&dir, &Id::Varde).unwrap();
        assert_eq!(all.character(&dir, &Id::Varde).unwrap(), Character::parse(character::BUILT_IN).unwrap());
        assert_eq!(std::fs::read_to_string(dir.join("varde.json")).unwrap(), "planted", "it stays for the person to look at");
        assert_eq!(all.changed(&dir).unwrap(), ["varde.json"]);

        let other = temp_dir("persona-born-new");
        let all = Personas::new();
        all.born(&other, &Id::Varde).unwrap();
        assert_eq!(std::fs::read_to_string(other.join("varde.json")).unwrap(), character::BUILT_IN);
        assert!(all.changed(&other).unwrap().is_empty());
        for d in [dir, other] {
            std::fs::remove_dir_all(d).unwrap();
        }
    }
}
