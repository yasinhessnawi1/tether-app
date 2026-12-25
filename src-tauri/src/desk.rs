//! Every question for the person, on this machine and on the paired ones: what was put aside, and
//! what stops a session. One list of each for the window, the notch and the phone. The machine a
//! question stands on decides about an answer, so whichever comes first counts, wherever it was
//! given.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{json, Value};

use crate::ask::{self, Ask};
use crate::pty::PtyManager;
use crate::shelf::{Answer, Asked, Seen, Shelf, Shown, Step};

pub const HERE: &str = "local";
const LOOK: Duration = Duration::from_secs(20);
/// For a machine that did not answer.
const LATER: Duration = Duration::from_secs(120);
/// So many of a paired machine are remembered.
const KEPT: usize = 1000;
/// For the call that waits there until there is news.
const CALL: Duration = Duration::from_secs(40);
/// Between two of them, so that a machine that never waits cannot make this one spin.
const BREATH: Duration = Duration::from_millis(300);
const AGAIN: Duration = Duration::from_secs(2);
const AGAIN_LAST: Duration = Duration::from_secs(60);

/// A question, and the machine it lies on.
#[derive(Clone, Debug, Serialize)]
pub struct Put {
    pub machine: String,
    /// Empty for this one.
    pub label: String,
    #[serde(flatten)]
    pub asked: Asked,
}

/// One that stops a session on a paired machine. Its number and its terminal there say nothing
/// here: `ask` has a number of this machine, and no terminal.
struct FarAsk {
    there: u64,
    tab: Option<String>,
    ask: Ask,
}

#[derive(Default)]
struct FarAsks {
    all: Vec<FarAsk>,
    /// It did not answer the last time: they are what it said before.
    away: bool,
}

type OnChange = Box<dyn Fn(&str) + Send + Sync>;
/// Machine, method, parameters, and how long to wait.
type Call = Box<dyn Fn(&str, &str, Value, Duration) -> Result<Value, String> + Send + Sync>;

struct Inner {
    ptys: PtyManager,
    shelf: Shelf,
    call: Call,
    /// What paired machines said last, with their names.
    far: Mutex<BTreeMap<String, (String, Vec<Asked>)>>,
    far_asks: Mutex<BTreeMap<String, FarAsks>>,
    /// Machines that are being listened to.
    heard: Mutex<BTreeSet<String>>,
    changed: Mutex<Option<OnChange>>,
}

#[derive(Clone)]
pub struct Desk(Arc<Inner>);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// The terminal here that shows this one of a paired machine.
fn shown_here(places: &[(String, String, String)], machine: &str, tab: Option<&str>) -> Option<String> {
    places.iter().find(|(_, m, t)| m == machine && Some(t.as_str()) == tab).map(|(here, ..)| here.clone())
}

impl Desk {
    pub fn new(ptys: PtyManager) -> Desk {
        Desk::with(ptys, |machine, method, params, wait| crate::peer::ask_within(machine, method, params, wait).unwrap_or_else(|| Err("not a paired machine".into())))
    }

    pub(crate) fn with(ptys: PtyManager, call: impl Fn(&str, &str, Value, Duration) -> Result<Value, String> + Send + Sync + 'static) -> Desk {
        let shelf = ptys.shelf().clone();
        Desk(Arc::new(Inner { ptys, shelf, call: Box::new(call), far: Mutex::default(), far_asks: Mutex::default(), heard: Mutex::default(), changed: Mutex::default() }))
    }

    /// `f` hears which paired machine has news. The shelf and the questions here have their own.
    pub fn on_change(&self, f: impl Fn(&str) + Send + Sync + 'static) {
        *lock(&self.0.changed) = Some(Box::new(f));
    }

    /// What waits, the oldest first.
    pub fn waiting(&self) -> Vec<Put> {
        let put = |machine: &str, label: &str, all: Vec<Asked>| -> Vec<Put> { all.into_iter().filter(Asked::waits).map(|asked| Put { machine: machine.into(), label: label.into(), asked }).collect() };
        let mut all = put(HERE, "", self.0.shelf.all());
        for (id, (label, there)) in &*lock(&self.0.far) {
            all.extend(put(id, label, there.clone()));
        }
        all.sort_by_key(|p| p.asked.at);
        all
    }

    /// As it is now. None: it is gone. An error: nothing is known of that machine yet.
    pub fn find(&self, machine: &str, uid: u64, at: u64) -> Result<Option<Asked>, ()> {
        let all = if machine == HERE { self.0.shelf.all() } else { lock(&self.0.far).get(machine).ok_or(())?.1.clone() };
        // Numbers begin anew with a new shelf; the time tells such two apart.
        Ok(all.into_iter().find(|q| q.uid == uid && q.at == at))
    }

    /// The person's own answer. Another machine takes a moment.
    pub fn answer(&self, machine: &str, uid: u64, at: u64, answer: Answer) -> Result<(), String> {
        const GONE: &str = "This question is not here any more.";
        if self.find(machine, uid, at).map_err(|()| GONE)?.is_none() {
            return Err(GONE.into());
        }
        if machine == HERE {
            return self.0.shelf.answer(uid, answer);
        }
        let done = (self.0.call)(machine, "shelf_step", json!(Step::Answer { uid, answer }), LOOK);
        self.look(machine);
        done.map(|_| ())
    }

    /// Asks one paired machine again. False: it did not answer.
    pub fn look(&self, machine: &str) -> bool {
        let Some(m) = crate::peer::machines().into_iter().find(|m| m.id == machine) else { return false };
        self.look_at(machine, &m.label)
    }

    /// Everything on a paired machine, for the window. None: it is no paired one.
    pub fn show(&self, machine: &str) -> Option<Result<Shown, String>> {
        if crate::peer::id_of(machine).is_none() {
            return None;
        }
        let there = crate::peer::machines().into_iter().find(|m| m.id == machine);
        Some(there.ok_or_else(|| "not a paired machine".into()).and_then(|m| self.show_at(machine, &m.label)))
    }

    fn show_at(&self, machine: &str, label: &str) -> Result<Shown, String> {
        let said = self.fetch(machine, label, false)?;
        let mut new: BTreeMap<(u64, u64), Seen> = said.all.into_iter().map(|s| ((s.asked.uid, s.asked.at), s)).collect();
        let all = lock(&self.0.far).get(machine).map(|(_, all)| all.clone()).unwrap_or_default();
        // Where its session is matters only until it is over.
        let all = all.into_iter().map(|asked| new.remove(&(asked.uid, asked.at)).unwrap_or(Seen { asked, tab: None, held: None })).collect();
        Ok(Shown { all, problem: said.problem })
    }

    fn look_at(&self, machine: &str, label: &str) -> bool {
        // One that is away keeps what it last said.
        self.fetch(machine, label, false).is_ok()
    }

    /// Everything the first time, and then only what is new: a shelf grows for as long as it is used.
    fn fetch(&self, machine: &str, label: &str, whole: bool) -> Result<Shown, String> {
        let had = lock(&self.0.far).get(machine).filter(|_| !whole).map(|(_, all)| all.clone());
        let known: Option<Vec<(u64, u64)>> = had.as_ref().map(|all| all.iter().filter(|q| !q.over()).map(|q| (q.uid, q.at)).collect());
        let after = had.and_then(|all| all.iter().map(|q| q.uid).max());
        let said = (self.0.call)(machine, "shelf_step", json!(Step::Show { known: known.clone(), after }), LOOK)?;
        let said: Shown = serde_json::from_value(said).map_err(|e| format!("unexpected answer from the other machine: {e}"))?;
        let mut now: Vec<Asked> = said.all.iter().map(|s| s.asked.clone()).collect();
        if let Some(asked_for) = known {
            let had = lock(&self.0.far).get(machine).map(|(_, all)| all.clone()).unwrap_or_default();
            let there: BTreeMap<u64, u64> = now.iter().map(|q| (q.uid, q.at)).collect();
            if had.iter().any(|q| there.get(&q.uid).is_some_and(|at| *at != q.at)) {
                // A new shelf, whose numbers begin anew.
                return self.fetch(machine, label, true);
            }
            // One that was not over and is not named any more is gone. The others stay as they were.
            now.extend(had.into_iter().filter(|q| !there.contains_key(&q.uid) && !asked_for.contains(&(q.uid, q.at))));
        }
        now.sort_by_key(|q| std::cmp::Reverse((q.waits(), q.at, q.uid)));
        now.truncate(KEPT);
        self.heard(machine, label, now);
        Ok(said)
    }

    fn heard(&self, machine: &str, label: &str, all: Vec<Asked>) {
        let new = (label.to_string(), all);
        let old = lock(&self.0.far).insert(machine.into(), new.clone());
        if old.as_ref() != Some(&new) {
            self.told(machine);
        }
    }

    fn told(&self, machine: &str) {
        if let Some(f) = &*lock(&self.0.changed) {
            f(machine);
        }
    }

    /// What stops a session now, here and on paired machines, the first one heard of first, and
    /// after them the questions at the end of an answer, which hold nothing up. Those
    /// whose machine does not answer come last: nobody can answer them now.
    pub fn asks(&self) -> Vec<Ask> {
        let mut all = self.0.ptys.asks().list();
        let places = self.0.ptys.far_places().unwrap_or_default();
        for (machine, there) in &*lock(&self.0.far_asks) {
            all.extend(there.all.iter().map(|f| Ask { tab: shown_here(&places, machine, f.tab.as_deref()), away: there.away, ..f.ask.clone() }));
        }
        all.sort_by_key(|a| (a.away, a.tool == ask::WRITTEN, a.id));
        all
    }

    /// Whether `asks` says what is open on this machine. Not before a paired one has been heard.
    pub fn knows(&self, machine: &str) -> bool {
        machine == HERE || lock(&self.0.far_asks).contains_key(machine)
    }

    /// The person's own answer to one of `asks`. Blocks: another machine takes a moment. Never
    /// sent twice; after an error the question stays until its machine says what is true.
    pub fn answer_ask(&self, id: u64, answer: &ask::Answer) -> Result<(), String> {
        let far = lock(&self.0.far_asks).iter().find_map(|(m, far)| far.all.iter().find(|f| f.ask.id == id).map(|f| (m.clone(), f.there, f.ask.at)));
        let Some((machine, there, at)) = far else { return self.0.ptys.asks().answer(id, answer) };
        (self.0.call)(&machine, "ask_step", json!(ask::Step::Answer { id: there, at, answer: answer.clone() }), LOOK)?;
        if let Some(far) = lock(&self.0.far_asks).get_mut(&machine) {
            far.all.retain(|f| f.ask.id != id);
        }
        self.told(&machine);
        Ok(())
    }

    /// Waits until this machine has other questions than are known here. False: it did not answer.
    pub(crate) fn listen(&self, machine: &str, label: &str) -> bool {
        let known = lock(&self.0.far_asks).get(machine).map(|far| far.all.iter().map(|f| (f.there, f.ask.at)).collect()).unwrap_or_default();
        let step = ask::Step::Show { known, wait_ms: ask::VISIT.as_millis() as u64 };
        match (self.0.call)(machine, "ask_step", json!(step), CALL).map(serde_json::from_value::<ask::Standing>) {
            Ok(Ok(now)) => {
                self.heard_asks(machine, label, now);
                true
            }
            // One that is away keeps what it last said, and an older one never said anything.
            _ => {
                let news = lock(&self.0.far_asks).get_mut(machine).is_some_and(|far| !far.all.is_empty() && !std::mem::replace(&mut far.away, true));
                if news {
                    self.told(machine);
                }
                false
            }
        }
    }

    fn heard_asks(&self, machine: &str, label: &str, now: ask::Standing) {
        let told = |far: &FarAsks| (far.away, far.all.iter().map(|f| (f.ask.id, f.ask.label.clone())).collect::<Vec<_>>());
        let news = {
            let mut far = lock(&self.0.far_asks);
            let mut old = far.remove(machine).unwrap_or_default();
            let before = told(&old);
            let mut new = now.new;
            let mut all = Vec::new();
            for (there, at) in now.open.into_iter().take(ask::MOST) {
                if let Some(i) = old.all.iter().position(|o| (o.there, o.ask.at) == (there, at)) {
                    let mut had = old.all.swap_remove(i);
                    had.ask.label = label.into();
                    all.push(had);
                } else if let Some(i) = new.iter().position(|a| (a.id, a.at) == (there, at)) {
                    let Some(mut ask) = ask::from_afar(new.swap_remove(i)) else { continue };
                    let tab = ask.tab.take();
                    (ask.id, ask.machine, ask.label) = (self.0.ptys.asks().number(), machine.into(), label.into());
                    all.push(FarAsk { there, tab, ask });
                }
                // Neither: it was answered from here while this was on its way, or it comes in full
                // with the next one.
            }
            let new = FarAsks { all, away: false };
            let news = told(&new) != before;
            far.insert(machine.into(), new);
            news
        };
        if news {
            self.told(machine);
        }
    }

    /// Nothing of a machine that is not paired any more.
    fn forget(&self, machine: &str) {
        let shelf = lock(&self.0.far).remove(machine).is_some();
        let asks = lock(&self.0.far_asks).remove(machine).is_some();
        if shelf || asks {
            self.told(machine);
        }
    }

    /// Hears what stops a session on this machine, for as long as it is paired.
    fn stay(&self, machine: &str) {
        let mut pause = AGAIN;
        while let Some(m) = crate::peer::machines().into_iter().find(|m| m.id == machine) {
            if self.listen(machine, &m.label) {
                pause = AGAIN;
                std::thread::sleep(BREATH);
            } else {
                std::thread::sleep(pause);
                pause = (pause * 2).min(AGAIN_LAST);
            }
        }
        self.forget(machine);
        lock(&self.0.heard).remove(machine);
    }

    /// Looks at the paired machines for as long as Tether runs.
    pub fn watch(&self) {
        let desk = self.clone();
        std::thread::spawn(move || {
            let mut next: BTreeMap<String, Instant> = BTreeMap::new();
            loop {
                let there: Vec<String> = crate::peer::machines().into_iter().map(|m| m.id).collect();
                let known: BTreeSet<String> = lock(&desk.0.far).keys().chain(lock(&desk.0.far_asks).keys()).cloned().collect();
                for id in known.iter().filter(|k| !there.contains(k)) {
                    desk.forget(id);
                }
                for id in there {
                    if lock(&desk.0.heard).insert(id.clone()) {
                        let (desk, id) = (desk.clone(), id.clone());
                        std::thread::spawn(move || desk.stay(&id));
                    }
                    if next.get(&id).is_none_or(|t| *t <= Instant::now()) {
                        let wait = if desk.look(&id) { LOOK } else { LATER };
                        next.insert(id, Instant::now() + wait);
                    }
                }
                std::thread::sleep(Duration::from_secs(5));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_machines_make_one_list_and_a_machine_that_is_away_is_no_answer() {
        let ptys = PtyManager::default();
        ptys.shelf().put_for_test("Here?", 20);
        let desk = Desk::new(ptys);
        let news = Arc::new(Mutex::new(Vec::new()));
        let n = Arc::clone(&news);
        desk.on_change(move |m| lock(&n).push(m.to_string()));
        let far = Shelf::default();
        far.put_for_test("There?", 10);
        assert_eq!(desk.find("peer", 1, 10), Err(()), "not asked yet");
        desk.heard("peer", "box", far.all());
        desk.heard("peer", "box", far.all());
        assert_eq!(*lock(&news), ["peer"], "the same again is no news");
        let all: Vec<_> = desk.waiting().into_iter().map(|p| (p.machine, p.label, p.asked.uid)).collect();
        assert_eq!(all, [("peer".into(), "box".into(), 1), (HERE.into(), String::new(), 1)]);
        assert!(desk.answer(HERE, 1, 19, Answer::choice("a")).is_err(), "a number of an older shelf");
        desk.answer(HERE, 1, 20, Answer::choice("a")).unwrap();
        assert!(desk.answer(HERE, 1, 20, Answer::choice("b")).unwrap_err().contains("closed"), "the first one counts");
        far.answer(1, Answer::words("w")).unwrap();
        desk.heard("peer", "box", far.all());
        assert!(desk.waiting().is_empty());
        assert_eq!(desk.find("peer", 1, 10).unwrap().unwrap().ended(), "w");
    }

    const BOX: &str = "peer:box";

    #[test]
    fn only_the_first_look_fetches_the_whole_shelf() {
        let far = PtyManager::default();
        for n in 1..=20 {
            far.shelf().stopped(Default::default(), vec![(format!("Old {n}"), Vec::new())], Some(vec!["a".into()]), n);
        }
        far.shelf().put_for_test("New?", 30);
        let sent = Arc::new(Mutex::new(Vec::new()));
        let (f, s) = (far.clone(), Arc::clone(&sent));
        let desk = Desk::with(PtyManager::default(), move |_, _, params, _| {
            let said = crate::shelf::step(&f, serde_json::from_value(params).unwrap())?;
            lock(&s).push(said["all"].as_array().map_or(0, Vec::len));
            Ok(said)
        });
        let open = || desk.waiting().iter().map(|p| p.asked.uid).collect::<Vec<_>>();
        assert!(desk.look_at(BOX, "box") && desk.look_at(BOX, "box"));
        assert_eq!((lock(&sent).clone(), open()), (vec![21, 1], vec![21]));
        assert_eq!(desk.find(BOX, 3, 3).unwrap().unwrap().ended(), "a", "an old one is still known");
        // Answered there, and another one asked meanwhile.
        far.shelf().answer(21, Answer::words("w")).unwrap();
        far.shelf().put_for_test("And this?", 40);
        desk.look_at(BOX, "box");
        assert_eq!((open(), desk.find(BOX, 21, 30).unwrap().unwrap().ended()), (vec![22], "w".into()));
        // Taken back: it waits again.
        far.shelf().undo(21).unwrap();
        desk.look_at(BOX, "box");
        assert_eq!(open(), [21, 22]);
        assert_eq!(*lock(&sent), [21, 1, 2, 2]);
        // The window has all of it, and no more comes over the line. One that came and ended between two looks is there too.
        far.shelf().stopped(Default::default(), vec![("Between".into(), Vec::new())], None, 50);
        let shown = desk.show_at(BOX, "box").unwrap().all;
        assert_eq!((shown.len(), shown.iter().filter(|s| s.asked.ask == "Between").count()), (23, 1));
        assert_eq!(desk.show_at(BOX, "box").unwrap().all.len(), 23);
        assert_eq!(lock(&sent)[4..], [3, 2]);
    }

    #[test]
    fn a_new_shelf_there_takes_the_place_of_the_old_one() {
        let far = Arc::new(Mutex::new(PtyManager::default()));
        let f = Arc::clone(&far);
        let desk = Desk::with(PtyManager::default(), move |_, _, params, _| crate::shelf::step(&lock(&f), serde_json::from_value(params).unwrap()));
        for n in 1..=3 {
            lock(&far).shelf().stopped(Default::default(), vec![("Old".into(), Vec::new())], None, n);
        }
        assert_eq!(desk.show_at(BOX, "box").unwrap().all.len(), 3);
        *lock(&far) = PtyManager::default();
        lock(&far).shelf().put_for_test("New?", 90);
        let all: Vec<_> = desk.show_at(BOX, "box").unwrap().all.into_iter().map(|s| s.asked.ask).collect();
        assert_eq!(all, ["New?"]);
    }

    /// This machine, and a paired one that stops for questions.
    struct Two {
        desk: Desk,
        far: Arc<Mutex<PtyManager>>,
        dir: std::path::PathBuf,
        /// What the link says instead of the other machine.
        broken: Arc<Mutex<Option<&'static str>>>,
        news: Arc<Mutex<Vec<String>>>,
    }

    type Hears = std::sync::mpsc::Receiver<Option<String>>;

    impl Two {
        fn new(name: &str) -> Two {
            let dir = std::env::temp_dir().join(format!("tether-desk-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let far = Arc::new(Mutex::new(PtyManager::default()));
            let (broken, news) = (Arc::new(Mutex::new(None::<&str>)), Arc::new(Mutex::new(Vec::new())));
            let (f, b) = (Arc::clone(&far), Arc::clone(&broken));
            let desk = Desk::with(PtyManager::default(), move |machine, method, params, _| {
                assert_eq!(machine, BOX);
                if let Some(why) = *lock(&b) {
                    return Err(why.into());
                }
                // As it goes over the link.
                let far = crate::peer::service::Local { ptys: lock(&f).clone() };
                let said = crate::peer::net::Service::call(&far, &iroh::SecretKey::from_bytes(&[7; 32]).public(), method, serde_json::from_str(&params.to_string()).unwrap())?;
                Ok(serde_json::from_str(&said.to_string()).unwrap())
            });
            let n = Arc::clone(&news);
            desk.on_change(move |m| lock(&n).push(m.to_string()));
            let two = Two { desk, far, dir, broken, news };
            two.start_far();
            two
        }

        /// Another Tether there, whose numbers begin anew.
        fn start_far(&self) {
            let new = PtyManager::default();
            new.asks().listen(&self.dir, crate::ask::new_key()).unwrap();
            *lock(&self.far) = new;
        }

        fn far(&self) -> PtyManager {
            lock(&self.far).clone()
        }

        /// A session there stops for this. What it hears comes later.
        fn stops(&self, command: &str) -> Hears {
            let (tx, rx) = std::sync::mpsc::channel();
            let n = self.far().asks().list().len();
            let (dir, hook) = (self.dir.clone(), json!({ "session_id": "s", "cwd": "/w/shop", "tool_name": "Bash", "tool_input": { "command": command } }).to_string());
            std::thread::spawn(move || tx.send(ask::put(&dir, Some("pty-1".into()), &hook)));
            until(|| self.far().asks().list().len() > n);
            rx
        }

        fn listen(&self) -> bool {
            self.desk.listen(BOX, "box")
        }
    }

    fn until(what: impl Fn() -> bool) {
        for _ in 0..500 {
            if what() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("it did not come");
    }

    #[test]
    fn a_session_that_stops_elsewhere_is_answered_from_here() {
        let two = Two::new("answer");
        // One here stands first in the list, with the same number and the same terminal.
        let here = std::env::temp_dir().join(format!("tether-desk-here-{}", std::process::id()));
        std::fs::create_dir_all(&here).unwrap();
        two.desk.0.ptys.asks().listen(&here, "k".into()).unwrap();
        let own = std::thread::spawn(move || ask::put(&here, Some("pty-1".into()), &json!({ "tool_name": "Bash" }).to_string()));
        until(|| two.desk.asks().len() == 1);

        let hears = two.stops("make");
        assert!(two.listen());
        let all = two.desk.asks();
        let seen: Vec<_> = all.iter().map(|a| (a.machine.as_str(), a.label.as_str(), a.tab.as_deref())).collect();
        assert_eq!(seen, [(HERE, "", Some("pty-1")), (BOX, "box", None)], "its terminal is none of this machine");
        assert_eq!(all[1].input["command"], "make");
        assert_ne!(all[0].id, all[1].id);
        assert_eq!(*lock(&two.news), [BOX]);

        two.desk.answer_ask(all[1].id, &ask::Answer::Allow).unwrap();
        assert!(hears.recv_timeout(Duration::from_secs(5)).unwrap().unwrap().contains(r#""behavior":"allow""#));
        assert_eq!(two.desk.asks().len(), 1, "gone at once, and only that one");
        assert!(two.far().asks().list().is_empty());
        assert!(two.desk.answer_ask(all[1].id, &ask::Answer::Deny).is_err(), "the first answer counts");
        assert_eq!(two.desk.asks().len(), 1);
        two.desk.answer_ask(all[0].id, &ask::Answer::Deny).unwrap();
        assert!(own.join().unwrap().unwrap().contains("deny"));
    }

    #[test]
    fn a_question_at_the_end_of_an_answer_elsewhere_takes_words_from_here() {
        let two = Two::new("written");
        let typed = Arc::new(Mutex::new(Vec::new()));
        let t = Arc::clone(&typed);
        two.far().asks().on_words(move |ask, text| {
            lock(&t).push((ask.tab.clone(), text.to_string()));
            Ok(())
        });
        let answer = crate::sessions::LastAnswer { id: "a".into(), at_ms: 0, text: "It is green. Shall I merge it?".into() };
        two.far().asks().put_written("pty-1", "s", "/w/shop", "Shall I merge it?", &answer).unwrap();
        let _hears = two.stops("make");
        assert!(!two.desk.knows(BOX));
        two.listen();
        assert!(two.desk.knows(BOX));
        let all = two.desk.asks();
        assert_eq!(all.iter().map(|a| a.tool.as_str()).collect::<Vec<_>>(), ["Bash", ask::WRITTEN], "what holds a session comes first");
        assert_eq!(all[1].input["text"], "It is green. Shall I merge it?");
        assert!(two.desk.answer_ask(all[1].id, &ask::Answer::Allow).is_err(), "a yes that nobody wrote");
        two.desk.answer_ask(all[1].id, &ask::Answer::Words { text: "yes, merge it".into() }).unwrap();
        assert_eq!(*lock(&typed), [(Some("pty-1".to_string()), "yes, merge it".to_string())]);
        assert_eq!((two.desk.asks().len(), two.far().asks().list().len()), (1, 1));
    }

    #[test]
    fn what_is_answered_in_its_own_terminal_goes_here_too() {
        let two = Two::new("gone");
        let _first = two.stops("one");
        let second = two.stops("two");
        two.listen();
        let before = two.desk.asks();
        // Somebody answers the second one there, in the moment before this one tries.
        let there = two.far().asks().list()[1].id;
        two.far().asks().answer(there, &ask::Answer::Deny).unwrap();
        assert!(second.recv().unwrap().unwrap().contains("deny"));
        assert_eq!(two.desk.answer_ask(before[1].id, &ask::Answer::Allow).unwrap_err(), "This question is already answered.");
        two.listen();
        let now = two.desk.asks();
        assert_eq!((now.len(), now[0].id), (1, before[0].id), "the other one keeps its number");
    }

    #[test]
    fn an_old_click_does_not_answer_what_has_the_number_now() {
        let two = Two::new("restart");
        let _old = two.stops("ls");
        two.listen();
        let old = two.desk.asks()[0].clone();
        std::thread::sleep(Duration::from_millis(5));
        two.start_far();
        let _new = two.stops("rm -r /w");
        assert_eq!(two.far().asks().list()[0].id, 1, "the same number there");
        assert!(two.desk.answer_ask(old.id, &ask::Answer::Allow).is_err());
        assert_eq!(two.far().asks().list().len(), 1);
        two.listen();
        let new = &two.desk.asks()[0];
        assert_eq!(new.input["command"], "rm -r /w");
        assert_ne!(new.id, old.id);
    }

    #[test]
    fn a_machine_that_is_away_or_older_takes_nothing_away() {
        let two = Two::new("away");
        *lock(&two.broken) = Some("The Tether on the other machine does not know \"ask_step\". Update it.");
        assert!(!two.listen());
        assert!(two.desk.asks().is_empty() && lock(&two.news).is_empty());
        *lock(&two.broken) = None;
        let hears = two.stops("make");
        two.listen();
        let id = two.desk.asks()[0].id;
        *lock(&two.broken) = Some("box is not reachable.");
        assert!(!two.listen());
        assert_eq!(two.desk.answer_ask(id, &ask::Answer::Allow).unwrap_err(), "box is not reachable.");
        assert_eq!(two.desk.asks()[0].id, id, "away is no answer");

        // It hides nothing that can be answered: one of this machine that comes later stands first.
        assert!(two.desk.asks()[0].away);
        let here = std::env::temp_dir().join(format!("tether-desk-away-here-{}", std::process::id()));
        std::fs::create_dir_all(&here).unwrap();
        two.desk.0.ptys.asks().listen(&here, "k".into()).unwrap();
        std::thread::spawn(move || ask::put(&here, None, &json!({ "tool_name": "Bash" }).to_string()));
        until(|| two.desk.asks().len() == 2);
        let order = || two.desk.asks().iter().map(|a| (a.machine.clone(), a.away)).collect::<Vec<_>>();
        assert_eq!(order(), [(HERE.to_string(), false), (BOX.to_string(), true)]);
        lock(&two.news).clear();
        two.listen();
        assert!(lock(&two.news).is_empty(), "still away is no news");
        *lock(&two.broken) = None;
        two.listen();
        assert_eq!(*lock(&two.news), [BOX], "it is back");
        assert_eq!(order(), [(BOX.to_string(), false), (HERE.to_string(), false)]);
        two.desk.answer_ask(two.desk.asks()[1].id, &ask::Answer::Deny).unwrap();
        two.desk.answer_ask(id, &ask::Answer::Allow).unwrap();
        assert!(hears.recv().unwrap().is_some());

        // No pairing, no questions.
        let _more = two.stops("more");
        two.listen();
        lock(&two.news).clear();
        two.desk.forget(BOX);
        two.desk.forget(BOX);
        assert!(two.desk.asks().is_empty());
        assert_eq!(*lock(&two.news), [BOX]);
    }

    fn ask_of(id: u64, machine: &str, input: Value) -> Ask {
        serde_json::from_value(json!({ "id": id, "tab": "pty-1", "session": "s", "cwd": "/w", "tool": "Bash", "input": input, "at": 5, "machine": machine, "label": "" })).unwrap()
    }

    fn standing(new: Vec<Ask>) -> ask::Standing {
        ask::Standing { open: new.iter().map(|a| (a.id, a.at)).collect(), new }
    }

    #[test]
    fn an_older_reply_does_not_bring_back_what_was_answered() {
        let desk = Desk::with(PtyManager::default(), |_, _, _, _| Ok(Value::Null));
        desk.heard_asks(BOX, "box", standing(vec![ask_of(1, HERE, json!({}))]));
        desk.answer_ask(desk.asks()[0].id, &ask::Answer::Allow).unwrap();
        // Made there before the answer came, and here after it.
        desk.heard_asks(BOX, "box", ask::Standing { open: vec![(1, 5), (2, 5)], new: vec![ask_of(2, HERE, json!({}))] });
        assert_eq!(lock(&desk.0.far_asks)[BOX].all.iter().map(|f| f.there).collect::<Vec<_>>(), [2]);
    }

    #[test]
    fn a_machine_that_keeps_no_measure_does_not_fill_this_one() {
        let desk = Desk::with(PtyManager::default(), |_, _, _, _| Err(String::new()));
        let large = "x".repeat(600 * 1024);
        let mut all = vec![ask_of(1, HERE, json!({ "command": large })), Ask { cwd: large, ..ask_of(2, HERE, json!({})) }];
        all.extend((3..200).map(|id| ask_of(id, HERE, json!({}))));
        desk.heard_asks(BOX, "box", standing(all));
        let asks = desk.asks();
        assert_eq!((asks[0].long, &asks[0].input), (true, &Value::Null));
        assert_eq!(asks.len(), ask::MOST - 1, "nobody works in such a folder");
    }

    #[test]
    fn another_machine_cannot_say_that_it_is_this_one() {
        let desk = Desk::with(PtyManager::default(), |_, _, _, _| Err(String::new()));
        desk.heard_asks(BOX, "box", standing(vec![ask_of(1, HERE, json!({})), ask_of(2, "peer:other", json!({}))]));
        assert_eq!(desk.asks().len(), 2);
        assert!(desk.asks().iter().all(|a| a.machine == BOX && a.label == "box" && a.tab.is_none()));
        let places = [("far-1".to_string(), BOX.to_string(), "pty-1".to_string()), ("far-2".into(), "peer:other".into(), "pty-2".into())];
        let here = |tab: Option<&str>| shown_here(&places, BOX, tab);
        assert_eq!((here(Some("pty-1")).as_deref(), here(Some("pty-2")), here(None)), (Some("far-1"), None, None));
    }
}
