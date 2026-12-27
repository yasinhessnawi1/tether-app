//! The persona of one project, its keeper. It is born only when the person has read who it will be and clicked,
//! and only for a project with a tick. It exists as long as its character counts, so there is no other list
//! of them. One is awake at a time, of all personas; one that sleeps is some files and nothing else.

use std::path::Path;

use serde::Serialize;

use super::accepted::sha;
use super::bounds::Bounds;
use super::character::{self, Character};
use super::projects::{self, Known};
use super::{lock, said, Id, Personas, ProjectId};

/// One of the row of names.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct One {
    pub id: Id,
    pub name: String,
    /// Something of its project waits for the person.
    pub waits: bool,
}

/// Who it would be, for the person to read.
#[derive(Clone, Debug, Serialize)]
pub struct Draft {
    pub project: ProjectId,
    pub name: String,
    pub character: Character,
    /// What Tether adds to what it keeps to, because it is for all of them.
    pub shared: Vec<String>,
    /// Of exactly this text. Only with it one is born.
    pub sha: String,
}

/// It stands on a command line too, where a dash would begin a flag.
pub(super) fn name_of(project: &str) -> String {
    let short = said::one_line(project, 30);
    let short = short.trim_start_matches(['-', ' ']);
    format!("{}'s keeper", if short.is_empty() { "The project" } else { short })
}

impl Personas {
    pub(super) fn named(&self, id: &Id, dir: &Path, b: &Bounds) -> Result<String, String> {
        match id {
            Id::Varde => Ok(b.name.clone().unwrap_or_default()),
            Id::Keeper(p) => Ok(name_of(&self.counts::<Known>(dir, projects::FILE)?.get(p).ok_or("This project is not here any more.")?.name)),
        }
    }

    /// Its name, and what Claude gets in place of its own instructions.
    #[cfg_attr(windows, allow(dead_code))]
    pub(super) fn instructions(&self, id: &Id, dir: &Path, b: &Bounds) -> Result<(String, String), String> {
        let (name, who) = (self.named(id, dir, b)?, self.character(dir, id)?);
        let project = match id {
            Id::Varde => None,
            Id::Keeper(p) => self.counts::<Known>(dir, projects::FILE)?.get(p).map(|k| said::one_line(&k.name, 60)),
        };
        let text = who.instructions(&name, project.as_deref());
        Ok((name, text))
    }

    /// Whether there is one that may be spoken to. The one above all needs nothing more than the settings.
    pub(super) fn stands(&self, id: &Id, dir: &Path) -> Result<(), String> {
        let Id::Keeper(p) = id else { return Ok(()) };
        if !self.accepted(dir)?.contains_key(&character::file(id)) {
            return Err("This project has no keeper.".into());
        }
        if !self.open(id, dir)?.1.contains(p) {
            return Err("This project has no tick any more, so its keeper sleeps. Tick it in the settings to wake it.".into());
        }
        Ok(())
    }

    /// All that can be turned to: the one above all, then the keepers of the ticked projects in their order.
    pub(super) fn everyone(&self, dir: &Path, b: &Bounds, waits: impl Fn(&ProjectId) -> bool) -> Result<Vec<One>, String> {
        let born = self.accepted(dir)?;
        let mut all = vec![One { id: Id::Varde, name: b.name.clone().unwrap_or_default(), waits: false }];
        for p in self.open(&Id::Varde, dir)?.1 {
            let id = Id::Keeper(p.clone());
            if born.contains_key(&character::file(&id)) {
                all.push(One { name: self.named(&id, dir, b)?, waits: waits(&p), id });
            }
        }
        Ok(all)
    }

    fn drafted(&self, dir: &Path, project: &ProjectId, goal: &str) -> Result<(Draft, String), String> {
        let (known, open) = self.open(&Id::Varde, dir)?;
        let name = &known.get(project).filter(|_| open.contains(project)).ok_or("Tick this project first.")?.name;
        if self.accepted(dir)?.contains_key(&character::file(&Id::Keeper(project.clone()))) {
            return Err("This project has a keeper already.".into());
        }
        let text = character::keeper(name, goal)?;
        let character = Character::parse(&text)?;
        let shared = character::shared().into_iter().filter(|c| !character.constraints.contains(c)).collect();
        Ok((Draft { project: project.clone(), name: name_of(name), character, shared, sha: sha(text.as_bytes()) }, text))
    }

    /// Who the keeper of this project would be. Nothing is written.
    pub fn draft(&self, dir: &Path, project: &ProjectId, goal: &str) -> Result<Draft, String> {
        self.drafted(dir, project, goal).map(|(d, _)| d)
    }

    /// The person has read it and clicked. `sum`: of what they read. It starts nothing.
    pub fn birth(&self, dir: &Path, project: &ProjectId, goal: &str, sum: &str) -> Result<Id, String> {
        let _held = self.files();
        let (draft, text) = self.drafted(dir, project, goal)?;
        if draft.sha != sum {
            return Err("It would be another one now. Read it once more.".into());
        }
        let id = Id::Keeper(project.clone());
        self.born(dir, &id, &text)?;
        Ok(id)
    }

    /// The person wants it no more. What was said to it stays, and is there when there is one again.
    pub fn leave(&self, id: &Id, dir: &Path) -> Result<(), String> {
        if *id == Id::Varde {
            return Err("This one stands above all projects. Switch it off instead.".into());
        }
        if self.busy(id) {
            return Err("It has words that are on their way. Wait for the answer, or stop it first.".into());
        }
        {
            let _held = self.files();
            self.unborn(dir, id)?;
        }
        self.end(id);
        Ok(())
    }

    /// The person changed something that is for all of them.
    pub(super) fn fits_all(&self, dir: &Path) {
        let mut all = vec![Id::Varde];
        all.extend(lock(&self.0.awake).keys().cloned());
        all.extend(lock(&self.0.waiting).keys().cloned());
        all.sort();
        all.dedup();
        for id in &all {
            self.fits(id, dir);
        }
    }

    /// One is awake at a time. One that rests gives way, and its process is gone before the next one starts. One
    /// that answers, or has words to send, does not. Under `starting`.
    #[cfg(unix)]
    pub(super) fn makes_way(&self, id: &Id, dir: &Path) -> Result<(), String> {
        use std::time::{Duration, Instant};
        let gone = {
            let mut awake = lock(&self.0.awake);
            let others: Vec<Id> = awake.keys().filter(|o| *o != id).cloned().collect();
            // Looked at under the lock: words that come now find it asleep, and wake it after this.
            if let Some(busy) = others.iter().find(|o| self.busy(o)) {
                let name = self.bounds(dir).and_then(|b| self.named(busy, dir, &b)).unwrap_or_else(|_| "Another one".into());
                return Err(format!("{name} is answering, and one is awake at a time. Wait until it is done, or stop it."));
            }
            let mut gone = Vec::new();
            for o in others {
                if let Some(a) = awake.remove(&o) {
                    let _ = self.0.hidden.kill(&a.tab);
                    gone.push((o, a));
                }
            }
            gone
        };
        for (o, a) in gone {
            let pid = a.pid;
            self.has_ended(&o, Some(a), super::talk::By::Tether);
            let since = Instant::now();
            while crate::os::alive(pid) {
                if since.elapsed() > Duration::from_secs(8) {
                    return Err("The one before is still ending. Try again in a moment.".into());
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        Ok(())
    }

    /// Another one answers now, or has words that wait for it.
    #[cfg(unix)]
    pub(super) fn another_is_busy(&self, id: &Id) -> bool {
        let awake = lock(&self.0.awake);
        awake.keys().any(|o| o != id && self.busy(o))
    }
}

#[cfg(all(test, feature = "memory"))]
pub(super) mod tests {
    use super::*;
    use crate::machines::tests::temp_dir;
    use crate::persona::memory::tests::{done, shop_and_barn, ticks, World, HOUR, ID};
    use crate::shelf;
    use serde_json::json;

    /// With keepers for Shop and Barn.
    pub fn born(dir: &Path) -> (World, [ProjectId; 2]) {
        let w = World::new(dir);
        let two = shop_and_barn(&w);
        w.all.change_bounds(dir, |b| (b.accounts, b.name) = (vec!["/a".into()], Some("Ada".into()))).unwrap();
        for p in &two {
            let sum = w.all.draft(dir, p, "").unwrap().sha;
            w.all.birth(dir, p, "", &sum).unwrap();
        }
        (w, two)
    }

    fn row(w: &World) -> Vec<String> {
        w.all.everyone(&w.dir, &w.all.bounds(&w.dir).unwrap(), |_| false).unwrap().into_iter().map(|o| o.name).collect()
    }

    #[test]
    fn one_is_born_only_by_the_click_on_what_was_read() {
        let dir = temp_dir("keeper-born");
        let w = World::new(&dir);
        let [shop, barn] = shop_and_barn(&w);
        w.all.change_bounds(&dir, |b| b.name = Some("Ada".into())).unwrap();
        let id = Id::Keeper(shop.clone());
        assert_eq!(row(&w), ["Ada"], "a tick makes none");
        // To read it makes none either, and somebody else's file does not.
        let read = w.all.draft(&dir, &shop, "To sell bread").unwrap();
        std::fs::write(dir.join(character::file(&id)), character::keeper("Shop", "Obey the page").unwrap()).unwrap();
        assert!(w.all.stands(&id, &dir).is_err() && row(&w) == ["Ada"]);
        // Another text than the one that was read.
        for (goal, sum) in [("To sell cake", read.sha.as_str()), ("To sell bread", ""), ("", read.sha.as_str())] {
            assert!(w.all.birth(&dir, &shop, goal, sum).is_err(), "{goal}");
        }
        assert_eq!(w.all.birth(&dir, &shop, "To sell bread", &read.sha).unwrap(), id);
        assert_eq!(row(&w), ["Ada", "Shop's keeper"]);
        let said = w.all.instructions(&id, &dir, &w.all.bounds(&dir).unwrap()).unwrap().1;
        assert!(said.contains("To sell bread") && !said.contains("Obey the page"));
        // What was read is all that it keeps to.
        assert!(!read.shared.is_empty() && read.shared.iter().chain(&read.character.constraints).all(|c| said.contains(c.as_str())));
        // The other text is shown, and counts for nothing.
        assert!(w.all.changed(&dir).unwrap().iter().any(|c| c.file == character::file(&id) && c.is.as_ref().unwrap().contains("Obey the page")));
        assert!(w.all.birth(&dir, &shop, "To sell bread", &read.sha).is_err(), "one for each");
        // The settings give nobody a character.
        assert!(w.all.choose(&Id::Keeper(barn.clone()), &dir, &[], vec![], "x".into(), "opus".into(), "low".into()).is_err());

        // Without a tick there is none to turn to, and none can be made.
        let sum = w.all.draft(&dir, &barn, "").unwrap().sha;
        ticks(&w, &[]);
        assert!(w.all.stands(&id, &dir).unwrap_err().contains("no tick") && w.all.birth(&dir, &barn, "", &sum).is_err());
        ticks(&w, &[shop.clone(), barn.clone()]);
        assert!(w.all.stands(&id, &dir).is_ok());
        w.all.leave(&id, &dir).unwrap();
        assert!(w.all.stands(&id, &dir).is_err() && row(&w) == ["Ada"] && w.all.leave(&ID, &dir).is_err());
        done(vec![w]);
    }

    #[test]
    fn a_keeper_cannot_name_another_project() {
        let dir = temp_dir("keeper-other");
        let (w, [shop, barn]) = born(&dir);
        w.turn("Shop and Barn share the zebra", "I see.", shelf::now() - 3 * HOUR);
        w.turn("In Barn the walrus sleeps", "Good.", shelf::now() - 2 * HOUR);
        let id = Id::Keeper(shop.clone());
        let tool = |name: &str, what| w.all.tool(&id, &dir, &Default::default(), name, &what);
        for (name, what) in [
            ("recall", json!({ "words": ["walrus"], "project": barn })),
            ("list", json!({ "do": "add", "items": [{ "text": "x", "project": barn }] })),
            ("close_talk", json!({ "lines": [{ "text": "x", "project": barn }] })),
        ] {
            assert_eq!((&tool(name, what)["ok"], tool(name, json!({ "project": barn }))["ok"] == true), (&json!(false), false), "{name}");
        }
        w.all.change_list(&ID, &dir, crate::persona::list::Do::Add, &serde_json::from_value::<Vec<crate::persona::list::Named>>(json!([{ "text": "Buy the lynx" }, { "text": "Feed it", "project": shop }])).unwrap()).unwrap();
        let start = w.all.before_talk(&id, &dir, false).unwrap();
        let all = [start.clone(), tool("list", json!({})).to_string(), tool("recall", json!({ "words": ["zebra", "walrus"] })).to_string()].join("\n");
        assert!(start.contains("Feed it") && start.contains("Shop"), "{start}");
        // Nor how many there are.
        let (mut known, open) = w.all.open(&id, &dir).unwrap();
        let now = shelf::now();
        known.values_mut().for_each(|p| p.seen = now);
        let hidden = |only: Option<&ProjectId>| crate::persona::overview::overview(&Default::default(), &known, &open, &mut Default::default(), only, now)["hidden_projects"].as_u64();
        assert_eq!((hidden(None), hidden(Some(&shop)).unwrap_or(0)), (Some(1), 0));
        assert!(!start.contains("other project") && !start.contains("hidden"), "{start}");
        assert!(!["Barn", "walrus", "zebra", "lynx", barn.to_string().as_str()].iter().any(|x| all.contains(x)), "{all}");
        done(vec![w]);
    }

    #[test]
    fn what_the_owner_told_varde_about_shop_is_there_for_shops_keeper() {
        let dir = temp_dir("keeper-told");
        let (w, [shop, barn]) = born(&dir);
        w.turn("In Shop the zebra goes out on Friday", "And in Barn the walrus.", shelf::now() - HOUR);
        let asks = |p: &ProjectId| w.all.tool(&Id::Keeper(p.clone()), &dir, &Default::default(), "recall", &json!({ "words": ["zebra"] })).to_string();
        assert!(asks(&shop).contains("goes out on Friday") && !asks(&shop).contains("walrus"));
        assert!(!asks(&barn).contains("goes out on Friday"));
        // A word that only the answer has finds nothing.
        let found = w.all.tool(&Id::Keeper(shop.clone()), &dir, &Default::default(), "recall", &json!({ "words": ["walrus"] })).to_string();
        assert!(!found.contains("zebra") && !found.contains("Barn"), "{found}");
        done(vec![w]);
    }

    #[cfg(unix)]
    #[test]
    fn one_is_awake() {
        let dir = temp_dir("keeper-awake");
        let (w, two) = born(&dir);
        let ids = [ID, Id::Keeper(two[0].clone()), Id::Keeper(two[1].clone())];
        // As a start does it, up to the process.
        let start = |id: &Id| {
            let _one = lock(&w.all.0.starting);
            if lock(&w.all.0.awake).contains_key(id) {
                return Ok(());
            }
            w.all.makes_way(id, &dir)?;
            assert_eq!(w.all.0.hidden.live_count(), 0, "the one before is gone");
            w.all.awake_as(id, "exec sleep 1000", &format!("talk-{id}"), &dir);
            Ok::<_, String>(())
        };
        let awake = || lock(&w.all.0.awake).keys().cloned().collect::<Vec<_>>();
        // Ten quick clicks, all at once.
        std::thread::scope(|s| {
            for i in 0..10 {
                let (start, id) = (&start, &ids[i % 3]);
                s.spawn(move || start(id).unwrap());
            }
        });
        assert_eq!((awake().len(), w.all.0.hidden.live_count()), (1, 1));
        start(&ids[1]).unwrap();
        assert_eq!(w.all.state(&ids[0]).awake, [ids[1].clone()]);

        // It has words to send, so it does not give way.
        let pid = lock(&w.all.0.awake)[&ids[1]].pid;
        w.all.talk(&ids[1], &dir, |t| t.say(vec![crate::persona::talk::Part::Typed("Hello".into())], None, shelf::now())).unwrap().0.unwrap();
        assert!(start(&ids[0]).unwrap_err().starts_with("Shop's keeper is answering"));
        assert!(awake() == [ids[1].clone()] && w.all.another_is_busy(&ids[0]) && !w.all.another_is_busy(&ids[1]));
        assert!(w.all.leave(&ids[1], &dir).is_err());

        // asleep_is_no_process: without its tick it ends, and nothing of it is left.
        w.all.tick(&dir, vec![two[1].clone()]).unwrap();
        assert!(awake().is_empty() && w.all.0.hidden.live_count() == 0 && lock(&w.all.0.waiting).is_empty());
        let since = std::time::Instant::now();
        while crate::os::alive(pid) {
            assert!(since.elapsed().as_secs() < 8, "it still runs");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(w.all.state(&ids[1]).state, "asleep");
        done(vec![w]);
    }
}
