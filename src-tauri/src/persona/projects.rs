//! Which projects there are: the folders in which sessions worked lately. The person ticks which of
//! them count; one that is found is never ticked by itself. A project keeps its id when its folders
//! or its name change, and it is kept when nobody works in it any more.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use super::{said, Id, ProjectId};
use crate::types::SessionInfo;
use crate::{os, shelf, ssh};

pub const FILE: &str = "projects.json";
const HOUR: u64 = 3_600_000;
/// Work that is longer ago does not make a project. In milliseconds, as every time here.
pub const RECENT: u64 = 30 * 24 * HOUR;

pub type Known = BTreeMap<ProjectId, Project>;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Project {
    pub name: String,
    /// For each machine: its folder, and those of its worktrees.
    pub folders: BTreeMap<String, Vec<String>>,
    /// What else the person calls it.
    pub names: Vec<String>,
    /// The last work in it, to the hour.
    pub seen: u64,
}

impl Project {
    /// The person calls it by one of its names here.
    pub fn is_named(&self, text: &str) -> bool {
        let words: Vec<String> = std::iter::once(&self.name).chain(&self.names).map(|n| n.trim().to_lowercase()).filter(|n| !n.is_empty()).collect();
        said::names(text, &words.iter().map(String::as_str).collect::<Vec<_>>())
    }

    fn has(&self, machine: &str, folder: &str) -> bool {
        self.folders.get(machine).is_some_and(|all| all.iter().any(|f| f == folder))
    }
}

/// What one persona may see now: every project by its names, and those that are open to it.
#[derive(Clone, Copy, Debug)]
pub struct Sight<'a> {
    pub known: &'a Known,
    pub open: &'a [ProjectId],
    /// It looks after one project, so an item of the list that names none is not for it.
    pub one: bool,
}

impl<'a> Sight<'a> {
    pub fn of(id: &Id, known: &'a Known, open: &'a [ProjectId]) -> Sight<'a> {
        Sight { known, open, one: *id != Id::Varde }
    }
}

/// The one answer to "may this be seen now?", for turns, pieces of the memory, notes and what is on the list.
/// `about`: the projects it is about, as that was written down. `texts`: its words, which may name a project that
/// nobody knew then. None, for `about` or for `now`: nobody can say, and that is always a No.
pub fn may_see(about: Option<&[ProjectId]>, texts: &[&str], now: Option<Sight>) -> bool {
    let Some(now) = now else { return false };
    let names = |(p, k): (&ProjectId, &Project)| !now.open.contains(p) && texts.iter().any(|t| k.is_named(t));
    all_open(about, now.open) && !now.known.iter().any(names)
}

/// The half of it that needs no words.
pub fn all_open(about: Option<&[ProjectId]>, open: &[ProjectId]) -> bool {
    about.is_some_and(|all| all.iter().all(|p| open.contains(p)))
}

fn tidy(cwd: &str) -> String {
    os::slashes(cwd).trim_end_matches('/').to_string()
}

/// Adds the projects of these sessions that are not known yet. True: there is something to save.
pub fn found(known: &mut Known, rows: &[SessionInfo], home: &str, now: u64) -> bool {
    let mut tops = HashMap::new();
    let mut new = false;
    for r in rows.iter().filter(|r| !r.program && r.updated_at + RECENT > now) {
        // The usual account lies in the home folder, also on a machine whose files cannot be read from here.
        let there = r.config_dir.strip_suffix("/.claude").unwrap_or_default();
        new |= place(known, &mut tops, &r.machine, &r.cwd, if ssh::is_local(&r.machine) { home } else { there }, r.updated_at);
    }
    new
}

/// The same for one folder, such as that of a question whose session is longer ago.
pub fn also(known: &mut Known, machine: &str, cwd: &str, home: &str, at: u64) -> bool {
    place(known, &mut HashMap::new(), machine, cwd, home, at)
}

fn place(known: &mut Known, tops: &mut HashMap<String, String>, machine: &str, cwd: &str, home: &str, at: u64) -> bool {
    let (cwd, home) = (tidy(cwd), tidy(home));
    // Work in the home folder itself is about no project.
    if cwd.is_empty() || cwd == home {
        return false;
    }
    let exact = known.iter().find(|(_, p)| p.has(machine, &cwd)).map(|(id, _)| id.clone());
    let (id, mut new) = match exact {
        Some(id) => (id, false),
        None => {
            // Elsewhere nobody can look for the `.git` that joins a worktree to its project.
            let top = if ssh::is_local(machine) { tops.entry(cwd.clone()).or_insert_with(|| shelf::project_of(&cwd, &home)).clone() } else { cwd.clone() };
            if top.is_empty() || top == home {
                return false;
            }
            let had = known.iter().find(|(_, p)| p.has(machine, &top)).map(|(id, _)| id.clone());
            let new = had.is_none();
            let id = had.unwrap_or_else(|| {
                let id = fresh(known);
                let name = said::one_line(top.rsplit('/').next().unwrap_or(&top), 60);
                known.insert(id.clone(), Project { name, folders: BTreeMap::from([(machine.to_string(), vec![top])]), names: Vec::new(), seen: at });
                id
            });
            (id, new)
        }
    };
    // A worktree beside the project, so that it is still known once it is deleted.
    let beside = of(known, machine, &cwd) != Some(&id);
    let Some(p) = known.get_mut(&id) else { return new };
    if beside && !p.has(machine, &cwd) {
        p.folders.entry(machine.to_string()).or_default().push(cwd);
        new = true;
    }
    if at > p.seen + HOUR {
        p.seen = at;
        new = true;
    }
    new
}

fn fresh(known: &Known) -> ProjectId {
    loop {
        let id = ProjectId::new();
        if !known.contains_key(&id) {
            return id;
        }
    }
}

/// The project a folder belongs to: the one that has it, or the nearest one above it.
pub fn of<'a>(known: &'a Known, machine: &str, cwd: &str) -> Option<&'a ProjectId> {
    let cwd = tidy(cwd);
    let lies = |f: &String| !f.is_empty() && cwd.strip_prefix(f.as_str()).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
    let near = |p: &Project| p.folders.get(machine)?.iter().filter(|f| lies(f)).map(String::len).max();
    known.iter().filter_map(|(id, p)| Some((near(p)?, id))).max_by_key(|(n, _)| *n).map(|(_, id)| id)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::machines::tests::temp_dir;
    use crate::os::Text;

    pub(crate) const NOW: u64 = 1_798_231_200_000;

    /// A session that rested an hour ago.
    pub(crate) fn row(machine: &str, id: &str, cwd: &str) -> SessionInfo {
        SessionInfo {
            machine: machine.into(),
            profile_name: "Main".into(),
            config_dir: "/home/me/.claude".into(),
            env_config_dir: None,
            session_id: id.into(),
            cwd: cwd.into(),
            title: format!("Work on {id}"),
            last_prompt: None,
            git_branch: None,
            updated_at: NOW - HOUR,
            size_bytes: 1,
            transcript_path: String::new(),
            live: None,
            reachable_from: Vec::new(),
            cwd_missing: false,
            bridge_session_id: None,
            limit: None,
            program: false,
            project: None,
            repo: None,
        }
    }

    fn named<'a>(known: &'a Known, name: &str) -> &'a ProjectId {
        let some: Vec<_> = known.iter().filter(|(_, p)| p.name == name).collect();
        assert_eq!(some.len(), 1, "{name}: {known:?}");
        some[0].0
    }

    #[test]
    fn what_nobody_can_say_is_a_no() {
        let [shop, barn] = [ProjectId::new(), ProjectId::new()];
        let known: Known = [(&shop, "Shop"), (&barn, "Barn")].map(|(p, n)| (p.clone(), Project { name: n.into(), ..Project::default() })).into();
        let open = [shop.clone()];
        let now = Some(Sight { known: &known, open: &open, one: false });
        let (own, other, both) = ([shop.clone()], [barn.clone()], [shop.clone(), barn.clone()]);
        for (about, text, now, may) in [
            (Some(&own[..]), "In the shop", now, true),
            (Some(&[]), "About nothing", now, true),
            (Some(&other[..]), "x", now, false),
            (Some(&both[..]), "x", now, false),
            (Some(&own[..]), "It goes to the barn", now, false),
            (Some(&[]), "It goes to the barn", now, false),
            (None, "x", now, false),
            (Some(&own[..]), "x", None, false),
            (Some(&[]), "x", None, false),
            (None, "x", None, false),
        ] {
            assert_eq!(may_see(about, &[text], now), may, "{about:?} {text} {now:?}");
        }
    }

    #[test]
    fn a_worktree_is_its_project() {
        let dir = temp_dir("persona-projects");
        let home = os::canonical(&dir).unwrap();
        let at = |p: &str| home.join(p).text();
        for d in ["Shop/.git/worktrees/x", "Shop/src/a", "Shop-x/src", "notes/day", "Garden/.git"] {
            std::fs::create_dir_all(home.join(d)).unwrap();
        }
        std::fs::write(home.join("Shop-x/.git"), format!("gitdir: {}\n", at("Shop/.git/worktrees/x"))).unwrap();
        let rows: Vec<_> = ["Shop/src/a", "Shop-x/src", "Shop", "notes/day", "notes", "Garden", ""].iter().map(|p| row("local", p, &at(p))).collect();

        let mut known = Known::new();
        assert!(found(&mut known, &rows, &home.text(), NOW));
        let shop = named(&known, "Shop").clone();
        assert_eq!(known.len(), 4, "the home folder is none: {known:?}");
        for (cwd, name) in [("Shop/src/a", "Shop"), ("Shop-x/src", "Shop"), ("Shop-x/src/deep", "Shop"), ("notes/day", "day"), ("notes", "notes"), ("notes/other", "notes"), ("Garden/", "Garden")] {
            assert_eq!(of(&known, "local", &at(cwd)), Some(named(&known, name)), "{cwd}");
        }
        assert_eq!(of(&known, "local", &at("Shopping")), None);
        assert_eq!(of(&known, "server", &at("Shop")), None, "the same path elsewhere is another folder");
        assert!(!found(&mut known, &rows, &home.text(), NOW), "nothing new the second time");

        // Deleted, it is still the project's.
        std::fs::remove_dir_all(home.join("Shop-x")).unwrap();
        assert!(!found(&mut known, &rows, &home.text(), NOW));
        assert_eq!(of(&known, "local", &at("Shop-x/src")), Some(&shop));

        // What the person joined by hand stays joined.
        let garden = known.remove(&named(&known, "Garden").clone()).unwrap();
        known.get_mut(&shop).unwrap().folders.get_mut("local").unwrap().extend(garden.folders["local"].clone());
        assert!(!found(&mut known, &rows, &home.text(), NOW));
        assert_eq!(of(&known, "local", &at("Garden")), Some(&shop));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_work_of_the_last_month_makes_a_project() {
        let mut known = Known::new();
        let mut rows = vec![row("server", "a", "/srv/shop"), row("server", "b", "/home/me"), row("server", "c", ""), row("server", "d", "/srv/old"), row("server", "e", "/srv/job")];
        rows[3].updated_at = NOW - RECENT;
        rows[4].program = true;
        assert!(found(&mut known, &rows, "/home/me", NOW));
        assert_eq!(known.values().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["shop"]);
        // An older question brings its project along.
        assert!(also(&mut known, "server", "/srv/old", "/home/me", NOW - RECENT));
        assert!(!also(&mut known, "local", "/home/me/", "/home/me", NOW));
        assert_eq!(known.len(), 2);
        // Newer work moves the time, but not at every look.
        let shop = named(&known, "shop").clone();
        rows[0].updated_at += HOUR / 2;
        assert!(!found(&mut known, &rows, "/home/me", NOW));
        rows[0].updated_at += HOUR;
        assert!(found(&mut known, &rows, "/home/me", NOW + HOUR));
        assert_eq!(known[&shop].seen, NOW + HOUR / 2);
    }

    #[test]
    fn a_broken_file_is_said_and_kept() {
        let dir = temp_dir("persona-files");
        let file = dir.join(FILE);
        let load = || super::super::read::<Known>(&file);
        assert_eq!(load(), Ok(Known::new()));
        let shop = Project { name: "Shop".into(), folders: BTreeMap::from([("local".into(), vec!["/x/shop".into()])]), names: Vec::new(), seen: 5 };
        let known = Known::from([(ProjectId::parse("p-7f3a91c2").unwrap(), shop)]);
        super::super::write(&file, &known).unwrap();
        assert_eq!(load(), Ok(known));
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(dir.join(FILE)).unwrap().permissions()) & 0o777, 0o600);
        for broken in ["", "{", "[]", r#"{"shop":{"name":"Shop"}}"#] {
            std::fs::write(dir.join(FILE), broken).unwrap();
            assert!(load().unwrap_err().contains("damaged"), "{broken:?}");
            assert_eq!(std::fs::read_to_string(dir.join(FILE)).unwrap(), broken);

            std::fs::write(dir.join("bounds.json"), broken).unwrap();
            assert!(super::super::bounds::load(&dir).unwrap_err().contains("damaged"), "{broken:?}");
            assert!(super::super::bounds::change(&dir, None, |b| b.quiet.clear()).is_err());
            assert_eq!(std::fs::read_to_string(dir.join("bounds.json")).unwrap(), broken);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
