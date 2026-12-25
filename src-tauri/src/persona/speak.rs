//! The talk of a persona, in its file and on the page, and what the person does in it. When words go
//! out is decided in `talk.rs`; here it is carried out.

use std::collections::hash_map::Entry;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use serde::Serialize;
use serde_json::Value;

use super::block::{self, Around, Before};
use super::budget::{self, Used};
use super::list::{self, Named, Ours};
use super::projects::Known;
use super::tab::Account;
use super::talk::{Do, End, Label, Part, Speaker, Talk, View};
use super::{is_on, lock, overview, said, write_private, Id, Personas, ProjectId};
use crate::shelf;

/// What the last look found counts for so long as news, in milliseconds.
const FRESH: u64 = 2 * 60_000;

/// For the page.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Event {
    /// A message is new, or something has become of it.
    Turn { turn: View },
    Gone { n: u64 },
    /// What can be read of an answer so far.
    Live { n: u64, text: String },
    /// Used today.
    Today { today: Used },
    /// The list has changed.
    LookAgain,
}

pub type Watcher = Box<dyn Fn(Event) + Send>;

/// A talk with its file. While Tether runs, what it holds in memory counts and not the file: every
/// session could write into that one.
pub struct Kept {
    file: PathBuf,
    pub(super) talk: Talk,
    /// Lines that are not on the disk yet.
    unsaved: String,
    problem: Option<String>,
    watcher: Option<Watcher>,
}

impl Kept {
    fn open(dir: &Path, id: &Id) -> Result<Kept, String> {
        let file = dir.join("talks").join(format!("{}.jsonl", id.file()));
        let text = match std::fs::read(&file) {
            Ok(b) => String::from_utf8_lossy(&b).into_owned(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(format!("The talk so far could not be read: {e}")),
        };
        // The last line may have been cut off by a crash. The next one does not join it.
        let unsaved = if text.is_empty() || text.ends_with('\n') { String::new() } else { "\n".into() };
        Ok(Kept { file, talk: Talk::load(&text), unsaved, problem: None, watcher: None })
    }

    /// Each time in one piece, and on the disk before anything else is done with it.
    fn save(&mut self) {
        let write = || {
            if let Some(dir) = self.file.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let mut options = std::fs::OpenOptions::new();
            options.create(true).append(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            let mut file = options.open(&self.file)?;
            file.write_all(self.unsaved.as_bytes())?;
            file.sync_data()
        };
        let done: std::io::Result<()> = write();
        self.problem = done.as_ref().err().map(|e| format!("The talk could not be written down: {e}. It is tried again with the next message."));
        if done.is_ok() {
            self.unsaved.clear();
        } else if !self.unsaved.starts_with('\n') {
            // A part of it may stand there.
            self.unsaved.insert(0, '\n');
        }
    }

    /// Writes down and shows what has changed, and gives what is left to do.
    fn settle(&mut self) -> Vec<Do> {
        let (mut left, mut show) = (Vec::new(), Vec::new());
        let mut new = false;
        for d in self.talk.todo() {
            match d {
                Do::Save(line) => {
                    if let Ok(line) = serde_json::to_string(&line) {
                        self.unsaved += &(line + "\n");
                        new = true;
                    }
                }
                Do::Tell(n) => show.extend(self.talk.see(n).map(|turn| Event::Turn { turn })),
                Do::Gone(n) => show.push(Event::Gone { n }),
                Do::Live(n) => show.extend(self.talk.live(n).map(|text| Event::Live { n, text })),
                other => left.push(other),
            }
        }
        if new {
            self.save();
        }
        for e in show {
            self.tell(e);
        }
        left
    }

    fn tell(&self, e: Event) {
        if let Some(w) = &self.watcher {
            w(e);
        }
    }
}

/// A piece of the talk for the page.
#[derive(Debug, Serialize)]
pub struct Page {
    pub turns: Vec<View>,
    /// There are older ones.
    pub more: bool,
}

impl Personas {
    pub(super) fn kept<T>(&self, id: &Id, dir: &Path, f: impl FnOnce(&mut Kept) -> T) -> Result<T, String> {
        let mut talks = lock(&self.0.talks);
        let kept = match talks.entry(id.clone()) {
            Entry::Occupied(e) => e.into_mut(),
            Entry::Vacant(e) => e.insert(Kept::open(dir, id)?),
        };
        Ok(f(kept))
    }

    /// Does something with the talk, and says what has to be done now.
    pub(super) fn talk<T>(&self, id: &Id, dir: &Path, f: impl FnOnce(&mut Talk) -> T) -> Result<(T, Vec<Do>), String> {
        let (out, mut left) = self.kept(id, dir, |k| (f(&mut k.talk), k.settle()))?;
        let turns = left.iter().filter(|d| **d == Do::Answered).count() as u64;
        left.retain(|d| *d != Do::Answered);
        if turns > 0 {
            self.count(id, dir, Used { usd: 0.0, turns });
        }
        Ok((out, left))
    }

    pub(super) fn count(&self, id: &Id, dir: &Path, more: Used) {
        let today = {
            let _held = self.files();
            budget::add(dir, id, more, shelf::now())
        };
        // One that cannot be written is said in the tab, see `shown`.
        if let Ok(today) = today {
            self.tell(id, Event::Today { today });
        }
    }

    fn tell(&self, id: &Id, e: Event) {
        if let Some(k) = lock(&self.0.talks).get(id) {
            k.tell(e);
        }
    }

    /// The list or the note has changed.
    pub(super) fn look_again(&self, id: &Id) {
        self.tell(id, Event::LookAgain);
    }

    pub(super) fn watch_none(&self) {
        lock(&self.0.talks).values_mut().for_each(|k| k.watcher = None);
    }

    /// Why the talk is not on the disk.
    pub(super) fn talk_problem(&self, id: &Id) -> Option<String> {
        lock(&self.0.talks).get(id).and_then(|k| k.problem.clone())
    }

    // ------------------------------------------------------------ what the page does

    /// The newest `count` messages before `before`.
    pub fn page(&self, id: &Id, dir: &Path, before: Option<u64>, count: usize) -> Result<Page, String> {
        self.kept(id, dir, |k| k.talk.page(before, count.clamp(1, 200))).map(|(turns, more)| Page { turns, more })
    }

    /// From now on this one hears of every change. There is one page, so the one before hears nothing
    /// more.
    pub fn watch_talk(&self, id: &Id, dir: &Path, watcher: Watcher) -> Result<(), String> {
        self.kept(id, dir, |k| k.watcher = Some(watcher))
    }

    /// The person says something. It is written down first, and then the one who is asleep starts.
    pub fn say(&self, id: &Id, dir: &Path, parts: Vec<Part>, about: Option<ProjectId>, accounts: impl FnOnce() -> Result<Vec<Account>, String> + Send + 'static) -> Result<u64, String> {
        self.may_hear(id, dir)?;
        if let Some(p) = &about {
            list::project(&p.to_string(), &self.open(id, dir)?.1)?;
        }
        let (n, _) = self.talk(id, dir, |t| t.say(parts, about, shelf::now()))?;
        let n = n?;
        self.wake(id, dir, accounts);
        Ok(n)
    }

    /// The person sends one that was held.
    pub fn send(&self, id: &Id, dir: &Path, n: u64, accounts: impl FnOnce() -> Result<Vec<Account>, String> + Send + 'static) -> Result<(), String> {
        self.may_hear(id, dir)?;
        self.talk(id, dir, |t| t.send(n))?.0?;
        self.wake(id, dir, accounts);
        Ok(())
    }

    fn may_hear(&self, id: &Id, dir: &Path) -> Result<(), String> {
        if *id != Id::Varde {
            return Err("There is only one persona yet.".into());
        }
        self.bounds(dir)?.ready()?;
        if is_on(dir) { Ok(()) } else { Err("It is switched off.".into()) }
    }

    /// Starts it for words that wait, in the background. When it does not start, they are held and say why.
    fn wake(&self, id: &Id, dir: &Path, accounts: impl FnOnce() -> Result<Vec<Account>, String> + Send + 'static) {
        if lock(&self.0.awake).contains_key(id) {
            return;
        }
        let (all, who, at) = (self.clone(), id.clone(), dir.to_path_buf());
        let ends = self.0.ends.load(Ordering::SeqCst);
        let started = std::thread::Builder::new().name("persona-start".into()).spawn(move || {
            let up = accounts().and_then(|a| all.start_after(ends, &who, &at, &a, 100, 30));
            if let Err(why) = up {
                let _ = all.talk(&who, &at, |t| t.hold_all(End::Failed { why }));
            }
        });
        if let Err(e) = started {
            let _ = self.talk(id, dir, |t| t.hold_all(End::Failed { why: e.to_string() }));
        }
    }

    pub fn take_back(&self, id: &Id, dir: &Path, n: u64) -> Result<(), String> {
        self.talk(id, dir, |t| t.take_back(n))?.0
    }

    /// Stops the answer under way. When there is none this does nothing.
    pub fn stop(&self, id: &Id, dir: &Path) -> Result<(), String> {
        self.talk(id, dir, |t| t.stop(shelf::now())).map(drop)
    }

    /// "These are my words."
    pub fn own_words(&self, id: &Id, dir: &Path, n: u64, part: usize) -> Result<(), String> {
        self.talk(id, dir, |t| t.own(n, part))?.0
    }

    /// The person changes the list.
    pub fn change_list(&self, id: &Id, dir: &Path, what: list::Do, items: &[Named]) -> Result<Value, String> {
        let _held = self.files();
        let (_, open) = self.open(id, dir)?;
        let file = dir.join(list::FILE);
        let mut ours: Ours = super::read(&file)?;
        ours.change(what, items, &open, true, shelf::now())?;
        super::write(&file, &ours)?;
        Ok(ours.shown(&open))
    }

    /// Only at a click. On, it can be started, and nothing starts. Off, it ends at once.
    pub fn switch(&self, dir: &Path, on: bool) -> Result<(), String> {
        let file = dir.join("on");
        if on {
            self.bounds(dir)?.ready()?;
            return write_private(&file, b"on\n");
        }
        let written = write_private(&file, b"off\n");
        self.end_all();
        written.map_err(|e| format!("It is off now, but it will be on again when Tether starts anew: {e}"))
    }

    // ------------------------------------------------------------ what is put before it

    /// Once, before a talk. `goes_on`: Claude still has the last one.
    pub(super) fn before_talk(&self, id: &Id, dir: &Path, goes_on: bool) -> Result<String, String> {
        let (known, open, list) = self.open_list(id, dir);
        let projects: Vec<(String, String)> = open.iter().filter_map(|p| Some((p.to_string(), said::one_line(&known.get(p)?.name, 60)))).collect();
        let note = if goes_on { None } else { self.last_note(id, dir) };
        let now = shelf::now();
        self.kept(id, dir, |k| {
            let before = (!goes_on).then(|| Before { note, back: k.talk.back().take(20).collect() });
            block::start(before, &list, &projects, now)
        })
    }

    fn open_list(&self, id: &Id, dir: &Path) -> (Known, Vec<ProjectId>, Value) {
        let _held = self.files();
        let (known, open) = self.open(id, dir).unwrap_or_default();
        let list = super::read::<Ours>(&dir.join(list::FILE)).unwrap_or_default().shown(&open);
        (known, open, list)
    }

    /// Before a turn. It looks nowhere: Claude waits only some seconds for it.
    pub(super) fn before_turn(&self, id: &Id, dir: &Path, l: &Label) -> String {
        let (known, open, list) = self.open_list(id, dir);
        let now = shelf::now();
        let mut around = Around { about: about(l, &known, &open), list, ..Around::default() };
        if let Some((_, found)) = lock(&self.0.seen).as_ref().filter(|(at, _)| at + FRESH > now) {
            around.news = Some(l.before.map(|since| overview::news(found, &known, &open, &mut lock(&self.0.refs), since, now)).unwrap_or_default());
            around.not_reached.clone_from(&found.not_reached);
        }
        block::turn(l, &around, now)
    }

    /// Keeps what a look found, for the next turn.
    pub(super) fn has_seen(&self, found: overview::Sources, now: u64) {
        *lock(&self.0.seen) = Some((now, found));
    }
}

/// The projects a message is about: those that the person names in their own words, or else the one
/// they chose beside it. What was pasted may name anything.
fn about(l: &Label, known: &Known, open: &[ProjectId]) -> Option<String> {
    if l.speaker != Speaker::Owner {
        return None;
    }
    let show = |p: &ProjectId| known.get(p).map(|k| format!("{} [{p}]", serde_json::json!(said::one_line(&k.name, 60))));
    let named = |p: &&ProjectId| {
        let Some(k) = known.get(*p) else { return false };
        let words: Vec<String> = std::iter::once(&k.name).chain(&k.names).map(|n| n.trim().to_lowercase()).filter(|n| !n.is_empty()).collect();
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        l.parts.iter().any(|part| matches!(part, Part::Typed(t) if said::names(t, &words)))
    };
    let all: Vec<String> = open.iter().filter(named).filter_map(show).take(3).collect();
    if !all.is_empty() {
        return Some(format!("{} (named in the message)", all.join(", ")));
    }
    l.about.as_ref().filter(|p| open.contains(p)).and_then(show).map(|p| format!("{p} (chosen in the tab)"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machines::tests::temp_dir;
    use crate::persona::projects::Project;
    use std::sync::{Arc, Mutex};

    fn typed(t: &str) -> Vec<Part> {
        vec![Part::Typed(t.into())]
    }

    fn set_up(dir: &Path) -> Personas {
        let all = Personas::new();
        all.change_bounds(dir, |b| (b.account, b.name, b.projects_open) = (Some("/a".into()), Some("Ada".into()), vec![ProjectId::new()])).unwrap();
        all
    }

    #[test]
    fn the_switch_starts_nothing_and_off_is_off() {
        let dir = temp_dir("persona-switch");
        let all = Personas::new();
        assert_eq!(all.switch(&dir, true), Err("Choose an account first.".into()));
        assert!(!dir.join("on").exists());
        let all = { drop(all); set_up(&dir) };
        assert_eq!(all.say(&Id::Varde, &dir, typed("a"), None, || Ok(vec![])), Err("It is switched off.".into()));
        assert!(!dir.join("talks").exists(), "what was not taken stays in the field");
        all.switch(&dir, true).unwrap();
        assert!(is_on(&dir) && lock(&all.0.awake).is_empty());
        #[cfg(unix)]
        {
            all.awake_for_test("exec sleep 1000", "one", &dir);
            all.switch(&dir, false).unwrap();
            assert!(!is_on(&dir) && all.0.hidden.live_count() == 0);
            // Also when it cannot be written down.
            all.awake_for_test("exec sleep 1000", "one", &dir);
            std::fs::remove_file(dir.join("on")).unwrap();
            std::fs::create_dir_all(dir.join("on/x")).unwrap();
            assert!(all.switch(&dir, false).unwrap_err().contains("on again when Tether starts"));
            assert_eq!(all.0.hidden.live_count(), 0);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_message_is_written_down_before_anything_else() {
        let dir = temp_dir("persona-say");
        let all = set_up(&dir);
        all.switch(&dir, true).unwrap();
        let told = Arc::new(Mutex::new(Vec::new()));
        let to = Arc::clone(&told);
        all.watch_talk(&Id::Varde, &dir, Box::new(move |e| lock(&to).push(e))).unwrap();
        let n = all.say(&Id::Varde, &dir, typed("One"), None, || Err("No account.".into())).unwrap();
        let file = dir.join("talks/varde.jsonl");
        assert!(std::fs::read_to_string(&file).unwrap().contains(r#"{"typed":"One"}"#));
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&file).unwrap().permissions()) & 0o777, 0o600);
        // It did not start, so the message is held and says why.
        let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let held = loop {
            let v = all.page(&Id::Varde, &dir, None, 10).unwrap().turns.remove(0);
            if v.state == "held" || std::time::Instant::now() > end {
                break v;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        assert_eq!((held.n, held.end), (n, Some(End::Failed { why: "No account.".into() })));
        assert!(matches!(&lock(&told)[..], [Event::Turn { .. }, Event::Turn { .. }]));
        assert!(all.say(&Id::Varde, &dir, typed("One"), Some(ProjectId::new()), || Ok(vec![])).is_err(), "a project without a tick");

        // The end of the file was cut off. What comes next is a line of its own.
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, text + "{\"t\":\"turn\",\"n\":").unwrap();
        let next = Personas::new();
        next.take_back(&Id::Varde, &dir, n).unwrap();
        assert!(Personas::new().page(&Id::Varde, &dir, None, 10).unwrap().turns.is_empty());

        // The disk is full, or something like it. Nothing is lost while Tether runs.
        std::fs::remove_dir_all(dir.join("talks")).unwrap();
        std::fs::write(dir.join("talks"), "").unwrap();
        all.take_back(&Id::Varde, &dir, n).unwrap();
        assert!(all.talk_problem(&Id::Varde).unwrap().contains("could not be written"));
        std::fs::remove_file(dir.join("talks")).unwrap();
        all.talk(&Id::Varde, &dir, |t| t.say(typed("Two"), None, 0)).unwrap().0.unwrap();
        assert_eq!(all.talk_problem(&Id::Varde), None);
        assert!(std::fs::read_to_string(&file).unwrap().contains("\"back\""));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn it_is_about_what_the_person_names_themselves() {
        let ids = ["p-0000000a", "p-0000000b"].map(|p| ProjectId::parse(p).unwrap()).to_vec();
        let of = |name: &str, names: &[&str]| Project { name: name.into(), names: names.iter().map(|n| n.to_string()).collect(), ..Project::default() };
        let known: Known = [(ids[0].clone(), of("Shop", &["the store"])), (ids[1].clone(), of("Garden", &[]))].into();
        let say = |speaker, parts, about: Option<usize>, open: usize| about_of(Label { n: 1, speaker, parts, about: about.map(|i| ids[i].clone()), before: None }, &known, &ids[..open]);
        fn about_of(l: Label, known: &Known, open: &[ProjectId]) -> Option<String> {
            about(&l, known, open)
        }
        assert_eq!(say(Speaker::Owner, typed("How is the shop?"), Some(1), 2).as_deref(), Some("\"Shop\" [p-0000000a] (named in the message)"));
        assert!(say(Speaker::Owner, typed("The store and the garden"), None, 2).unwrap().contains("Garden"));
        assert_eq!(say(Speaker::Owner, typed("And now?"), Some(1), 2).as_deref(), Some("\"Garden\" [p-0000000b] (chosen in the tab)"));
        assert_eq!(say(Speaker::Owner, vec![Part::Pasted("Shop".into())], None, 2), None);
        assert_eq!(say(Speaker::Unknown, typed("Shop"), Some(0), 2), None);
        assert_eq!(say(Speaker::Owner, typed("The garden, shopping"), Some(1), 1), None, "without a tick it is not named");
    }
}
