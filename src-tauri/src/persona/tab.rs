//! What the tab of a persona shows, and what the person sets there. No model has a part in it.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::MutexGuard;

use serde::Serialize;
use serde_json::Value;

use super::bounds::{Bounds, COUNTING, STILL};
use super::accepted::Changed;
use super::budget::{self, Used};
use super::overview::{self, Place, Sources, Still};
use super::list::{self, Ours};
use super::notes;
use super::passed;
use super::keepers::One;
use super::projects::{self, Known, Sight, RECENT};
use super::{character, counting, is_on, lock, which, Id, Personas, ProjectId};
use crate::desk::HERE;
use crate::types::Profile;

const OFF: &str = "It is switched off.";

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Shown {
    pub id: Id,
    pub name: String,
    /// All that can be turned to, the one above all first.
    pub everyone: Vec<One>,
    /// The person has chosen accounts, a name and a project.
    pub set_up: bool,
    /// None: the file cannot be read, see `problem`.
    pub bounds: Option<Bounds>,
    pub accounts: Vec<Account>,
    pub projects: Vec<Row>,
    /// Those to which the person has given a right, see `rights`.
    pub rights: BTreeMap<String, &'static str>,
    /// What was done without the person, the newest first, see `acts`.
    pub acts: Vec<super::acts::Shown>,
    pub overview: Value,
    pub still: Vec<Still>,
    /// What the short names stand for, those in the talk too, so that the page can open it.
    pub places: BTreeMap<String, Place>,
    /// Short names in answers from before this time mean nothing any more.
    pub since: u64,
    /// The list it keeps with the person.
    pub list: Value,
    /// How the person wants it: what it noted, the newest first.
    pub notes: Vec<notes::View>,
    /// What keepers left for the one above, the newest first. At a keeper only its own.
    pub passed: Vec<passed::View>,
    /// What was counted on this computer, at the one above all.
    pub counted: Option<counting::View>,
    /// The switch.
    pub on: bool,
    pub today: Used,
    /// Files that somebody changed since the person agreed to them.
    pub changed: Vec<Changed>,
    pub can_start: bool,
    pub why_not: Option<String>,
    pub problem: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub name: String,
    pub config_dir: String,
    pub logged_in: bool,
    /// What Claude gets as its folder, see `Profile::env_config_dir`.
    #[serde(skip)]
    pub env: Option<String>,
}

impl From<Profile> for Account {
    fn from(p: Profile) -> Account {
        Account { name: p.name, config_dir: p.config_dir, logged_in: p.logged_in, env: p.env_config_dir }
    }
}

/// A project that can be ticked.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Row {
    pub id: ProjectId,
    pub name: String,
    /// All of them: what lies there belongs to it.
    pub folders: Vec<Folder>,
    pub open: bool,
    pub seen: u64,
    /// So many sessions worked in it in the last month.
    pub sessions: usize,
    pub has_keeper: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Folder {
    pub machine: String,
    /// It is on this computer.
    pub here: bool,
    pub folder: String,
}

fn rows(known: &Known, open: &[ProjectId], machines: impl Fn(&str) -> String, now: u64) -> Vec<Row> {
    let row = |(id, p): (&ProjectId, &projects::Project)| {
        let each = p.folders.iter().flat_map(|(m, all)| all.iter().map(move |f| (m, f)));
        let folders = each.map(|(m, f)| Folder { machine: machines(m), here: m == HERE, folder: f.clone() }).collect();
        Row { id: id.clone(), name: p.name.clone(), folders, open: open.contains(id), seen: p.seen, sessions: 0, has_keeper: false }
    };
    known.iter().map(row).filter(|r| r.open || r.seen + RECENT > now).collect()
}

/// The accounts with a tick, in the order of the person, when everything is chosen and one of them can
/// be used. Those that are signed out are among them, to be named.
fn chosen<'a>(b: &Bounds, accounts: &'a [Account]) -> Result<Vec<&'a Account>, String> {
    b.ready()?;
    let all: Vec<&Account> = b.accounts.iter().filter_map(|d| accounts.iter().find(|a| a.config_dir == *d)).collect();
    if all.is_empty() {
        return Err("The accounts you chose are not here any more. Choose another one.".into());
    }
    if all.iter().any(|a| a.logged_in) { Ok(all) } else { Err(which::nobody(all.iter().map(|a| a.name.as_str()))) }
}

/// The accounts it may start on, or why it does not start.
pub(super) fn may_start<'a>(dir: &Path, b: &Bounds, accounts: &'a [Account]) -> Result<Vec<&'a Account>, String> {
    if cfg!(windows) {
        return Err("A persona cannot start on Windows yet.".into());
    }
    if !is_on(dir) {
        return Err(OFF.into());
    }
    chosen(b, accounts)
}

impl Personas {
    pub(super) fn files(&self) -> MutexGuard<'_, ()> {
        lock(&self.0.files)
    }

    /// Writes down the projects that are new, without a tick.
    pub(super) fn learnt(&self, dir: &Path, found: &Sources, home: &str, now: u64) -> Result<Known, String> {
        let _held = self.files();
        let mut known: Known = self.counts(dir, projects::FILE)?;
        if learn(&mut known, found, home, now) {
            self.keep(dir, projects::FILE, &known)?;
        }
        Ok(known)
    }

    /// Everything the tab shows, from what `overview::gather` found. New projects are written down,
    /// without a tick.
    pub fn shown(&self, id: &Id, dir: &Path, mut found: Sources, accounts: Vec<Account>, home: &str, now: u64) -> Shown {
        self.know(&accounts);
        let mut problem = Vec::new();
        let bounds = self.bounds(dir).map_err(|e| problem.push(e)).ok();
        let mut changed = self.changed(dir).map_err(|e| problem.push(e)).unwrap_or_default();
        changed.extend(self.foreign(id, dir).map_err(|e| problem.push(e)).unwrap_or_default());
        let today = budget::today(dir, id, now).map_err(|e| problem.push(e)).unwrap_or_default();
        problem.extend(self.talk_problem(id));
        let (told, theirs) = self.memory_shown(id, dir);
        problem.extend(told);
        changed.extend(theirs);
        let known = self.learnt(dir, &found, home, now).unwrap_or_else(|e| {
            problem.push(e);
            Known::new()
        });
        // Nothing is ticked when nobody can say what is.
        let open: Vec<ProjectId> = bounds.iter().flat_map(|b| &b.projects_open).filter(|p| known.contains_key(*p) && !matches!(id, Id::Keeper(own) if own != *p)).cloned().collect();
        let only = match id {
            Id::Varde => None,
            Id::Keeper(p) => Some(p),
        };
        found.read_notes(&known, &open);

        let notes = self.noted(id, dir, &open, now).unwrap_or_else(|e| {
            problem.push(e);
            Vec::new()
        });
        let passed = self.passed(id, dir).unwrap_or_else(|e| {
            problem.push(e);
            Vec::new()
        });
        let counted = (*id == Id::Varde).then(|| {
            self.counted(dir).unwrap_or_else(|e| {
                problem.push(e);
                counting::View::default()
            })
        });
        let ours: Ours = self.counts(dir, list::FILE).map_err(|e| problem.push(e)).unwrap_or_default();
        let listed = ours.projects();
        let mut refs = lock(&self.0.refs);
        let overview = overview::overview(&found, &known, &open, &mut refs, only, now);
        let quiet = bounds.as_ref().is_none_or(|b| b.is_quiet(STILL));
        let still = if quiet { Vec::new() } else { overview::stands_still(&found, &known, &open, &listed, &mut refs, now) };
        let still: Vec<Still> = still.into_iter().filter(|s| only.is_none_or(|p| *p == s.project)).collect();
        let places = refs.places(&open);
        drop(refs);
        self.call(id, &open);

        // What is missing first: the switch says nothing before everything is chosen.
        let ready = match &bounds {
            Some(b) => chosen(b, &accounts).and_then(|_| may_start(dir, b, &accounts)).map(drop).and_then(|()| self.stands(id, dir)),
            None => Err("What you chose cannot be read, so it is off.".into()),
        };
        let mut projects = rows(&known, &open, |m| found.machine(m), now);
        projects.retain(|r| only.is_none_or(|p| *p == r.id));
        let mut worked: BTreeMap<&ProjectId, usize> = BTreeMap::new();
        found.sessions(&known, now).for_each(|(p, _)| *worked.entry(p).or_default() += 1);
        let born = self.accepted(dir).unwrap_or_default();
        for r in &mut projects {
            r.sessions = worked.get(&r.id).copied().unwrap_or(0);
            r.has_keeper = born.contains_key(&character::file(&Id::Keeper(r.id.clone())));
        }
        let wait = overview::waiting(&found, &known);
        let everyone = bounds.as_ref().map_or(Ok(Vec::new()), |b| self.everyone(dir, b, |p| wait.contains(p))).unwrap_or_default();
        let name = bounds.as_ref().and_then(|b| self.named(id, dir, b).ok()).unwrap_or_default();
        // What somebody changed is shown where it belongs, and all of it at the one above.
        if *id != Id::Varde {
            changed.retain(|c| c.file.contains(&id.file()) || c.file == super::forget::FILE);
        }
        self.has_seen(found, now);
        // More than one of them may have failed at the same file.
        let mut said = std::collections::HashSet::new();
        problem.retain(|p| said.insert(p.clone()));
        Shown {
            id: id.clone(),
            name,
            everyone,
            rights: BTreeMap::new(),
            acts: Vec::new(),
            set_up: bounds.as_ref().is_some_and(|b| b.ready().is_ok()),
            projects,
            bounds,
            accounts,
            overview,
            still,
            places,
            since: self.0.began,
            list: ours.shown(Sight::of(id, &known, &open), true),
            notes,
            passed,
            counted,
            on: is_on(dir),
            today,
            changed,
            can_start: ready.is_ok(),
            why_not: ready.err(),
            problem: Some(problem.join(" ")).filter(|p| !p.is_empty()),
        }
    }

    /// Ticks exactly these projects.
    pub fn tick(&self, dir: &Path, open: Vec<ProjectId>) -> Result<(), String> {
        let held = self.files();
        let known: Known = self.counts(dir, projects::FILE)?;
        if open.iter().any(|id| !known.contains_key(id)) {
            return Err("One of these projects is not here any more.".into());
        }
        let mut each: Vec<ProjectId> = Vec::new();
        for id in open {
            if !each.contains(&id) {
                each.push(id);
            }
        }
        self.change_bounds(dir, |b| b.projects_open = each)?;
        drop(held);
        self.fits_all(dir);
        Ok(())
    }

    /// `on`: the accounts with a tick, in the order of the person. They are some of `accounts`, as the
    /// person sees them.
    #[allow(clippy::too_many_arguments)]
    pub fn choose(&self, id: &Id, dir: &Path, accounts: &[Account], on: Vec<String>, name: String, model: String, effort: String) -> Result<(), String> {
        // A keeper is born in another way, and has all of this from here.
        if *id != Id::Varde {
            return Err("These settings are for all of them. Change them at the one above all projects.".into());
        }
        let mut each: Vec<String> = Vec::new();
        for dir in on {
            if !accounts.iter().any(|a| a.config_dir == dir) {
                return Err("Choose among your accounts on this computer.".into());
            }
            if !each.contains(&dir) {
                each.push(dir);
            }
        }
        if each.is_empty() {
            return Err("Tick at least one account first.".into());
        }
        self.know(accounts);
        let held = self.files();
        self.change_bounds(dir, |b| (b.accounts, b.name, b.model, b.effort) = (each, Some(name.trim().to_string()), model, effort))?;
        self.born(dir, id, character::BUILT_IN)?;
        drop(held);
        self.saved();
        self.fits_all(dir);
        Ok(())
    }

    /// Closes a kind of line that comes by itself, or opens it again.
    pub fn quiet(&self, dir: &Path, kind: &str, on: bool) -> Result<(), String> {
        let held = self.files();
        self.change_bounds(dir, |b| b.set_quiet(kind, on))??;
        drop(held);
        // What lies between a no and the next yes is never counted.
        if kind == COUNTING { self.count_anew(dir) } else { Ok(()) }
    }
}

/// Also what waits belongs to a project, even when its session is longer ago than a month.
fn learn(known: &mut Known, found: &Sources, home: &str, now: u64) -> bool {
    let mut new = projects::found(known, &found.rows, home, now);
    let home_of = |machine: &str| {
        let there = || found.rows.iter().filter(|r| r.machine == machine).find_map(|r| r.config_dir.strip_suffix("/.claude")).unwrap_or_default();
        if machine == HERE { home } else { there() }
    };
    for a in &found.asks {
        new |= projects::also(known, &a.machine, &a.cwd, home_of(&a.machine), now);
    }
    for q in &found.asked {
        new |= projects::also(known, &q.machine, overview::place_of(q), home_of(&q.machine), now);
    }
    new
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desk::Put;
    use crate::machines::tests::temp_dir;
    use crate::persona::projects::tests::{row, NOW};

    fn accounts() -> Vec<Account> {
        vec![Account { name: "Main".into(), config_dir: "/a/.claude".into(), logged_in: true, env: None }, Account { name: "Work".into(), config_dir: "/a/.claude-work".into(), logged_in: false, env: None }]
    }

    fn sources() -> Sources {
        let far = [("server".to_string(), "Server".to_string())].into();
        Sources { rows: vec![row(HERE, "a", "/w/shop"), row("server", "b", "/srv/garden")], machines: far, ..Sources::default() }
    }

    #[test]
    fn a_new_project_is_not_ticked() {
        let dir = temp_dir("persona-tab");
        let all = Personas::new();
        let show = |found: Sources| all.shown(&Id::Varde, &dir, found, accounts(), "/home/me", NOW);

        let first = show(sources());
        assert_eq!(first.projects.iter().filter(|p| p.open).count(), 0);
        assert_eq!((first.set_up, first.can_start, first.problem.as_deref()), (false, false, None));
        assert_eq!(first.why_not.as_deref(), Some("Tick at least one account first."));
        assert_eq!((&first.overview["projects"], &first.overview["hidden_projects"]), (&serde_json::json!([]), &serde_json::json!(2)));
        assert!(!dir.join("bounds.json").exists(), "to look chooses nothing");
        let id = |s: &Shown, name: &str| s.projects.iter().find(|p| p.name == name).unwrap().id.clone();
        let garden = first.projects.iter().find(|p| p.name == "garden").unwrap();
        assert_eq!(garden.folders, [Folder { machine: "Server".into(), here: false, folder: "/srv/garden".into() }]);

        // The person chooses.
        let on = |on: &[&str], name: &str| all.choose(&Id::Varde, &dir, &accounts(), on.iter().map(|d| d.to_string()).collect(), name.into(), "fable".into(), "medium".into());
        let choose = |account: &str, name: &str| on(&[account], name);
        assert!(choose("/b/.claude", "Varde").is_err() && on(&["/a/.claude", "/b/.claude"], "Varde").is_err(), "an account that is not here");
        assert!(on(&[], "Varde").is_err());
        assert!(choose("/a/.claude", "  ").is_err());
        choose("/a/.claude", " Varde ").unwrap();
        assert!(all.tick(&dir, vec![ProjectId::new()]).is_err());
        all.tick(&dir, vec![id(&first, "shop"), id(&first, "shop")]).unwrap();

        // One that comes later stays without a tick, and those that were ticked keep theirs.
        let mut more = sources();
        more.rows.push(row(HERE, "c", "/w/import"));
        let next = show(more);
        assert_eq!(next.projects.iter().filter(|p| p.open).map(|p| p.name.as_str()).collect::<Vec<_>>(), ["shop"]);
        assert_eq!((next.projects.len(), next.set_up, next.why_not.as_deref()), (3, true, Some(if cfg!(windows) { "A persona cannot start on Windows yet." } else { OFF })));
        assert_eq!(id(&next, "shop"), id(&first, "shop"));
        let b = next.bounds.unwrap();
        assert_eq!((b.name.as_deref(), b.projects_open.len()), (Some("Varde"), 1));
        let r = next.overview["projects"][0]["sessions"][0]["id"].as_str().unwrap();
        assert_eq!(next.places[r], Place { to: overview::Target::Session { machine: HERE.into(), account: "/home/me/.claude".into(), id: "a".into() }, name: "Work on a".into() });
        // Its short name stays the same at the next look.
        assert_eq!(show(sources()).overview["projects"][0]["sessions"][0]["id"], r);

        #[cfg(unix)]
        {
            std::fs::write(dir.join("on"), "on").unwrap();
            let on = show(sources());
            assert_eq!((on.can_start, on.why_not, on.problem), (true, None, None));
        }

        choose("/a/.claude-work", "Varde").unwrap();
        assert_eq!(show(sources()).why_not.as_deref(), Some("Work is signed out. In the settings you can log in to it, or choose another one."));
        // One that is signed out does not hold back the others.
        on(&["/a/.claude-work", "/a/.claude", "/a/.claude-work"], "Varde").unwrap();
        let s = show(sources());
        assert_eq!((s.can_start, s.bounds.unwrap().accounts), (cfg!(unix), vec!["/a/.claude-work".to_string(), "/a/.claude".into()]));
        let gone = all.shown(&Id::Varde, &dir, sources(), Vec::new(), "/home/me", NOW);
        assert!(gone.why_not.unwrap().contains("not here any more"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_damaged_file_turns_it_off_and_is_said() {
        let dir = temp_dir("persona-tab-broken");
        let all = Personas::new();
        let show = || all.shown(&Id::Varde, &dir, sources(), accounts(), "/home/me", NOW);
        let shop = show().projects.iter().find(|p| p.name == "shop").unwrap().id.clone();
        all.tick(&dir, vec![shop]).unwrap();
        std::fs::write(dir.join("bounds.json"), "{").unwrap();
        let s = show();
        assert!(s.bounds.is_none() && !s.set_up && !s.can_start && s.still.is_empty());
        assert!(s.problem.unwrap().contains("bounds.json is damaged"));
        assert_eq!(s.overview["projects"], serde_json::json!([]), "nothing is ticked then");
        assert!(all.choose(&Id::Varde, &dir, &accounts(), vec!["/a/.claude".into()], "Varde".into(), "fable".into(), "medium".into()).is_err());

        // What was found so far goes on to count, and the person sees that the file says something else.
        std::fs::write(dir.join("projects.json"), "{").unwrap();
        let s = show();
        assert_eq!((s.projects.len(), s.changed.iter().map(|c| c.file.as_str()).collect::<Vec<_>>()), (2, vec!["bounds.json", "projects.json"]));
        for f in ["bounds.json", "projects.json"] {
            assert_eq!(std::fs::read_to_string(dir.join(f)).unwrap(), "{");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_line_about_what_stands_still_can_be_closed() {
        let dir = temp_dir("persona-tab-still");
        let all = Personas::new();
        let show = |id: &Id| {
            let mut found = sources();
            found.rows[0].updated_at = NOW - 3 * 3_600_000;
            found.broke.insert("a".into());
            all.shown(id, &dir, found, accounts(), "/home/me", NOW)
        };
        let first = show(&Id::Varde);
        assert!(first.still.is_empty(), "not of a project without a tick");
        let of = |name: &str| first.projects.iter().find(|p| p.name == name).unwrap().id.clone();
        all.tick(&dir, vec![of("shop"), of("garden")]).unwrap();
        let s = show(&Id::Varde);
        assert_eq!((s.still.len(), s.still[0].name.as_str()), (1, "shop"));
        assert!(s.places.contains_key(&s.still[0].id));
        // One for a single project sees that one.
        let one = show(&Id::Keeper(of("garden")));
        assert!(one.still.is_empty() && one.overview["projects"].as_array().unwrap().len() == 1);

        all.quiet(&dir, STILL, true).unwrap();
        assert!(show(&Id::Varde).still.is_empty());
        all.quiet(&dir, STILL, false).unwrap();
        assert_eq!(show(&Id::Varde).still.len(), 1);
        assert!(all.quiet(&dir, "limits", true).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// All that a tick opens can be seen beside it.
    #[test]
    fn a_project_shows_all_its_folders() {
        let folders = [("local".to_string(), vec!["/w/shop".to_string(), "/w/shop-x".into()]), ("server".into(), vec!["/srv/shop".into()])].into();
        let known: Known = [(ProjectId::new(), projects::Project { name: "Shop".into(), folders, seen: NOW, ..Default::default() })].into();
        let all: Vec<String> = rows(&known, &[], |m| m.into(), NOW)[0].folders.iter().map(|f| format!("{} {} {}", f.machine, f.here, f.folder)).collect();
        assert_eq!(all, ["local true /w/shop", "local true /w/shop-x", "server false /srv/shop"]);
    }

    #[test]
    fn what_waits_has_a_project_however_old_its_session_is() {
        let shelf = crate::shelf::Shelf::default();
        shelf.put_for_test("Which name?", 1000);
        let found = Sources { asked: vec![Put { machine: HERE.into(), label: String::new(), asked: shelf.all().remove(0) }], ..Sources::default() };
        let mut known = Known::new();
        assert!(learn(&mut known, &found, "/home/me", NOW));
        assert_eq!(known.values().map(|p| (p.name.as_str(), p.seen)).collect::<Vec<_>>(), [("shop", NOW)]);
        assert!(!learn(&mut known, &found, "/home/me", NOW));
    }

    /// `app.rs` is only built with the window, so this looks at the texts.
    #[test]
    fn the_commands_are_in_all_three_lists() {
        let found = |text: &str, begin: &str, dash: char| {
            let word = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == dash;
            let mut all: Vec<String> = text.split(|c: char| !word(c)).filter(|w| w.starts_with(begin)).map(|w| w.trim_start_matches("allow-").replace('-', "_")).collect();
            all.sort();
            all.dedup();
            all
        };
        let own: Vec<String> = {
            let text = include_str!("commands.rs");
            assert_eq!(text.matches("#[tauri::command]").count(), text.matches("own(&webview)?").count(), "each asks first who calls");
            let mut all: Vec<String> = text.split("pub async fn ").skip(1).map(|t| t.split('(').next().unwrap().to_string()).collect();
            all.sort();
            all
        };
        assert!(own.len() >= 20 && own.iter().all(|c| c.starts_with("persona_")), "{own:?}");
        let app = include_str!("../app.rs").split_once("generate_handler![").unwrap().1.split_once(']').unwrap().0;
        assert_eq!(found(app, "persona_", '_'), own, "app.rs");
        assert_eq!(found(include_str!("../../build.rs"), "persona_", '_'), own, "build.rs");
        assert_eq!(found(include_str!("../../capabilities/default.json"), "allow-persona-", '-'), own, "capabilities");
    }
}
