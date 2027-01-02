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
use crate::shelf::{Answer, Asked, Seen, Shelf, Shown, Step, Watched};

pub const HERE: &str = "local";
/// How long a machine gets for its answer, and between two looks at one that cannot be waited at.
const LOOK: Duration = Duration::from_secs(20);
/// For the call that waits there until there is news.
const CALL: Duration = Duration::from_secs(40);
/// Between two of them, so that a machine that never waits cannot make this one spin.
const BREATH: Duration = Duration::from_millis(100);
const AGAIN: Duration = Duration::from_secs(2);
const AGAIN_LAST: Duration = Duration::from_secs(30);
/// More does not fit on a shelf, and no more of a paired machine is remembered.
const MOST_PUT: usize = 5000;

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

/// The shelf of a paired machine, as it said last.
#[derive(Default)]
struct FarShelf {
    label: String,
    /// Each with the print that machine has of it.
    all: Vec<(u64, Seen)>,
    problem: Option<String>,
    /// Some of it is still on its way: what is not here may well be there.
    part: bool,
    /// Counts what the person did there from here: a reply from before that is old.
    turns: u64,
}

type OnChange = Box<dyn Fn(&str) + Send + Sync>;
/// Machine, method, parameters, and how long to wait.
type Call = Box<dyn Fn(&str, &str, Value, Duration) -> Result<Value, String> + Send + Sync>;

struct Inner {
    ptys: PtyManager,
    shelf: Shelf,
    call: Call,
    far: Mutex<BTreeMap<String, FarShelf>>,
    far_asks: Mutex<BTreeMap<String, FarAsks>>,
    /// Machines that are being listened to: to what stops a session, and to the shelf.
    heard: Mutex<BTreeSet<(String, bool)>>,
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

/// What waits stays, where not all of it can.
fn fitting(mut all: Vec<(u64, Seen)>) -> Vec<(u64, Seen)> {
    if all.len() > MOST_PUT {
        all.sort_by_key(|(_, s)| !s.asked.waits());
        all.truncate(MOST_PUT);
    }
    all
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
        for (id, far) in &*lock(&self.0.far) {
            all.extend(put(id, &far.label, far.all.iter().map(|(_, s)| s.asked.clone()).collect()));
        }
        all.sort_by_key(|p| p.asked.at);
        all
    }

    /// As it is now. None: it is gone. An error: nothing is known of that machine yet.
    pub fn find(&self, machine: &str, uid: u64, at: u64) -> Result<Option<Asked>, ()> {
        // Numbers begin anew with a new shelf; the time tells such two apart.
        let it = |q: &Asked| q.uid == uid && q.at == at;
        if machine == HERE {
            return Ok(self.0.shelf.all().into_iter().find(it));
        }
        let far = lock(&self.0.far);
        let far = far.get(machine).ok_or(())?;
        let found = far.all.iter().map(|(_, s)| &s.asked).find(|q| it(q)).cloned();
        if found.is_none() && far.part { Err(()) } else { Ok(found) }
    }

    /// The person's own answer. Another machine takes a moment.
    pub fn answer(&self, machine: &str, uid: u64, at: u64, answer: Answer) -> Result<(), String> {
        const GONE: &str = "This question is not here any more.";
        if self.find(machine, uid, at).map_err(|()| GONE)?.is_none() {
            return Err(GONE.into());
        }
        if machine == HERE {
            return self.0.shelf.answer_of(uid, Some(at), answer);
        }
        self.step(machine, Step::Answer { uid, at: Some(at), answer }).map(|_| ())
    }

    /// What the window wants of the shelf of a paired machine. What is known of it is there at
    /// once, and what the person does there shows here as soon as that machine has taken it.
    pub fn step(&self, machine: &str, what: Step) -> Result<Value, String> {
        if let Step::Show = what {
            if !lock(&self.0.far).contains_key(machine) {
                self.ask_all(machine)?;
            }
            let far = lock(&self.0.far);
            let shown = far.get(machine).map(|f| Shown { all: f.all.iter().map(|(_, s)| s.clone()).collect(), problem: f.problem.clone() });
            return serde_json::to_value(shown.unwrap_or_default()).map_err(|e| e.to_string());
        }
        let done = (self.0.call)(machine, "shelf_step", json!(what), LOOK)?;
        let (uid, answer) = match what {
            Step::Answer { uid, answer, .. } => (uid, Some(answer)),
            Step::Undo { uid } => (uid, None),
            _ => return Ok(done),
        };
        if let Some(far) = lock(&self.0.far).get_mut(machine) {
            far.turns += 1;
            if let Some((print, seen)) = far.all.iter_mut().find(|(_, s)| s.asked.uid == uid) {
                seen.asked.takes(answer);
                // That machine has the last word on it.
                *print = 0;
            }
        }
        self.told(machine);
        Ok(done)
    }

    /// Asks one paired machine again. False: it did not answer.
    pub fn look(&self, machine: &str) -> bool {
        // One that is away keeps what it last said.
        self.ask_all(machine).is_ok()
    }

    fn ask_all(&self, machine: &str) -> Result<(), String> {
        let m = crate::peer::machines().into_iter().find(|m| m.id == machine).ok_or("not a paired machine")?;
        let turns = self.turns(machine);
        let said = (self.0.call)(machine, "shelf_step", json!(Step::Show), LOOK)?;
        let shown: Shown = serde_json::from_value(said).map_err(|e| format!("unexpected answer from the other machine: {e}"))?;
        // Without a print: it says them all again when it can be waited at.
        let count = shown.all.len();
        let all = fitting(shown.all.into_iter().map(|s| (0, s)).collect());
        let part = all.len() < count;
        self.heard_shelf(machine, &m.label, turns, all, part, shown.problem);
        Ok(())
    }

    fn turns(&self, machine: &str) -> u64 {
        lock(&self.0.far).get(machine).map_or(0, |f| f.turns)
    }

    fn heard_shelf(&self, machine: &str, label: &str, turns: u64, all: Vec<(u64, Seen)>, part: bool, problem: Option<String>) {
        let news = {
            let mut far = lock(&self.0.far);
            let old = far.get(machine);
            if old.is_some_and(|o| o.turns != turns) {
                // The person has answered there meanwhile. It is asked again at once.
                return;
            }
            let same = old.is_some_and(|o| o.label == label && o.problem == problem && o.all.iter().map(|a| &a.1).eq(all.iter().map(|a| &a.1)));
            // The rest that has come may say of one that it is over, and not only that it is not here.
            let whole = old.is_some_and(|o| o.part) && !part;
            far.insert(machine.into(), FarShelf { label: label.into(), all, problem, part, turns });
            !same || whole
        };
        if news {
            self.told(machine);
        }
    }

    #[cfg(test)]
    pub(crate) fn heard(&self, machine: &str, label: &str, all: Vec<Asked>) {
        self.heard_shelf(machine, label, self.turns(machine), all.into_iter().map(|asked| (0, Seen { asked, tab: None, held: None })).collect(), false, None);
    }

    /// Waits until the shelf of this machine is another than is known here. An error: it did not answer.
    pub(crate) fn listen_shelf(&self, machine: &str, label: &str) -> Result<(), String> {
        let turns = self.turns(machine);
        let known: Vec<(u64, u64)> = lock(&self.0.far).get(machine).map(|f| f.all.iter().map(|(print, s)| (s.asked.uid, *print)).collect()).unwrap_or_default();
        let step = Step::Watch { known, wait_ms: ask::VISIT.as_millis() as u64 };
        let said = (self.0.call)(machine, "shelf_step", json!(step), CALL)?;
        let now: Watched = serde_json::from_value(said).map_err(|e| format!("unexpected answer from the other machine: {e}"))?;
        let mut there: BTreeMap<u64, (u64, Seen)> = lock(&self.0.far).get(machine).map(|f| f.all.iter().map(|(print, s)| (s.asked.uid, (*print, s.clone()))).collect()).unwrap_or_default();
        let mut new: BTreeMap<u64, Seen> = now.new.into_iter().map(|s| (s.asked.uid, s)).collect();
        // What did not fit comes with the next one. Until then it stands as it was, under its old print.
        let count = now.all.len();
        let all = fitting(now.all.into_iter().filter_map(|(uid, print)| new.remove(&uid).map(|s| (print, s)).or_else(|| there.remove(&uid))).collect());
        let part = all.len() < count;
        self.heard_shelf(machine, label, turns, all, part, now.problem);
        Ok(())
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
        // One that was answered waits for nobody.
        all.sort_by_key(|a| (a.away, !a.waits(), a.tool == ask::WRITTEN, a.id));
        all
    }

    /// Whether `asks` says what is open on this machine. Not before a paired one has been heard.
    pub fn knows(&self, machine: &str) -> bool {
        machine == HERE || lock(&self.0.far_asks).contains_key(machine)
    }

    /// The person's own answer to one of `asks`. Blocks: another machine takes a moment. Never
    /// sent twice; after an error the question stays until its machine says what is true.
    pub fn answer_ask(&self, id: u64, answer: &ask::Answer) -> Result<(), String> {
        let far = lock(&self.0.far_asks).iter().find_map(|(m, far)| far.all.iter().find(|f| f.ask.id == id).map(|f| (m.clone(), f.there, f.ask.at, f.ask.sent.is_some())));
        if far.as_ref().is_some_and(|f| f.3) {
            return Err(ask::GONE.into());
        }
        let Some((machine, there, at, _)) = far else { return self.0.ptys.asks().answer(id, answer) };
        (self.0.call)(&machine, "ask_step", json!(ask::Step::Answer { id: there, at, answer: answer.clone() }), LOOK)?;
        if let Some(far) = lock(&self.0.far_asks).get_mut(&machine) {
            // It stays as sent until that machine says what became of it. An older one never does,
            // and offers no ways.
            let over = |a: &Ask| a.ways.is_empty() || a.tool == ask::WRITTEN || a.tool == ask::FORM || matches!(answer, ask::Answer::Way { way, .. } if way == ask::TERMINAL);
            far.all.retain(|f| f.ask.id != id || !over(&f.ask));
            if let Some(f) = far.all.iter_mut().find(|f| f.ask.id == id) {
                // Unless it has said so already.
                let said = ask::said(&f.ask.ways, answer);
                f.ask.sent.get_or_insert(said);
            }
        }
        self.told(&machine);
        Ok(())
    }

    /// Waits until this machine has other questions than are known here. False: it did not answer.
    pub(crate) fn listen(&self, machine: &str, label: &str) -> bool {
        let (known, turns) = lock(&self.0.far_asks).get(machine).map(|far| far.all.iter().map(|f| ((f.there, f.ask.at), (f.there, f.ask.turn))).unzip()).unwrap_or_default();
        let step = ask::Step::Show { known, wait_ms: ask::VISIT.as_millis() as u64, turns: Some(turns) };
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
        let told = |far: &FarAsks| (far.away, far.all.iter().map(|f| (f.ask.id, f.ask.label.clone(), f.ask.turn, f.ask.sent.clone())).collect::<Vec<_>>());
        let news = {
            let mut far = lock(&self.0.far_asks);
            let mut old = far.remove(machine).unwrap_or_default();
            let before = told(&old);
            let mut new = now.new;
            let mut all = Vec::new();
            for (there, at) in now.open.into_iter().take(ask::MOST) {
                if let Some(i) = old.all.iter().position(|o| (o.there, o.ask.at) == (there, at)) {
                    let mut had = old.all.swap_remove(i);
                    let changed = new.iter().position(|a| (a.id, a.at) == (there, at)).map(|i| new.swap_remove(i));
                    // A reply from before the answer says nothing new.
                    if let Some(mut ask) = changed.filter(|a| a.turn > had.ask.turn).and_then(ask::from_afar) {
                        had.tab = ask.tab.take();
                        (ask.id, ask.machine) = (had.ask.id, machine.into());
                        had.ask = ask;
                    }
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

    /// Hears what stops a session on this machine, or its shelf, for as long as it is paired.
    fn stay(&self, machine: &str, shelf: bool) {
        let mut pause = AGAIN;
        while let Some(m) = crate::peer::machines().into_iter().find(|m| m.id == machine) {
            let (began, before) = (Instant::now(), crate::peer::reached(machine));
            let done = if shelf { self.listen_shelf(machine, &m.label) } else if self.listen(machine, &m.label) { Ok(()) } else { Err(String::new()) };
            match done {
                Ok(()) => {
                    pause = AGAIN;
                    if began.elapsed() < Duration::from_secs(1) {
                        std::thread::sleep(BREATH);
                    }
                }
                // An older Tether, which does not know how to wait. It says so itself, and asks for an update.
                Err(why) if shelf && why.contains("Update") && self.look(machine) => std::thread::sleep(LOOK),
                Err(_) => {
                    // Not that long when somebody else reaches it before.
                    crate::peer::until_reached(machine, before, pause);
                    std::thread::sleep(BREATH);
                    pause = (pause * 2).min(AGAIN_LAST);
                }
            }
        }
        self.forget(machine);
        lock(&self.0.heard).remove(&(machine.to_string(), shelf));
    }

    /// Listens to the paired machines for as long as Tether runs.
    pub fn watch(&self) {
        let desk = self.clone();
        std::thread::spawn(move || loop {
            let there: Vec<String> = crate::peer::machines().into_iter().map(|m| m.id).collect();
            let known: BTreeSet<String> = lock(&desk.0.far).keys().chain(lock(&desk.0.far_asks).keys()).cloned().collect();
            for id in known.iter().filter(|k| !there.contains(k)) {
                desk.forget(id);
            }
            for id in there {
                for shelf in [false, true] {
                    if lock(&desk.0.heard).insert((id.clone(), shelf)) {
                        let (desk, id) = (desk.clone(), id.clone());
                        std::thread::spawn(move || desk.stay(&id, shelf));
                    }
                }
            }
            std::thread::sleep(Duration::from_secs(5));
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
        assert_eq!(two.desk.asks().iter().filter(|a| a.waits()).count(), 1, "answered at once, and only that one");
        assert!(two.far().asks().list().is_empty());
        assert!(two.desk.answer_ask(all[1].id, &ask::Answer::Deny).is_err(), "the first answer counts");
        // Over there Claude has stopped asking.
        assert!(two.listen());
        assert_eq!(two.desk.asks().len(), 1);
        two.desk.answer_ask(all[0].id, &ask::Answer::Deny).unwrap();
        assert!(own.join().unwrap().unwrap().contains("deny"));
    }

    #[test]
    fn the_shelf_of_another_machine_is_here_as_soon_as_it_changes() {
        let two = Two::new("shelf");
        let listen = || two.desk.listen_shelf(BOX, "box").unwrap();
        let far = two.far();
        far.shelf().put_for_test("Blue?", 10);
        far.shelf().put_for_test("Red?", 20);
        listen();
        let waits = || two.desk.waiting().into_iter().map(|p| p.asked.ask).collect::<Vec<_>>();
        assert_eq!(waits(), ["Blue?", "Red?"]);

        // It waits there, and is back when something changes, not at the next look.
        let (desk, began) = (two.desk.clone(), Instant::now());
        let waiting = std::thread::spawn(move || desk.listen_shelf(BOX, "box").map(|()| began.elapsed()));
        std::thread::sleep(Duration::from_millis(300));
        assert!(!waiting.is_finished());
        far.shelf().answer(1, Answer::choice("a")).unwrap();
        let took = waiting.join().unwrap().unwrap();
        assert!(took < Duration::from_secs(3), "{took:?}");
        assert_eq!(waits(), ["Red?"]);

        // Answered from here it is gone at once, also before that machine is heard again.
        lock(&two.news).clear();
        two.desk.answer(BOX, 2, 20, Answer::choice("b")).unwrap();
        assert!(waits().is_empty());
        assert_eq!(*lock(&two.news), [BOX]);
        assert!(two.desk.answer(BOX, 2, 20, Answer::choice("a")).unwrap_err().contains("closed"), "the first answer counts");
        // What was said there before the answer does not bring it back.
        let old = far.shelf().show(&far).all.into_iter().map(|s| (7, s)).collect();
        two.desk.heard_shelf(BOX, "box", 0, old, false, None);
        assert!(waits().is_empty());
        listen();
        assert!(waits().is_empty());
        two.desk.step(BOX, Step::Undo { uid: 2 }).unwrap();
        assert_eq!(waits(), ["Red?"]);
        let shown: Shown = serde_json::from_value(two.desk.step(BOX, Step::Show).unwrap()).unwrap();
        assert_eq!(shown.all.iter().map(|s| s.asked.uid).collect::<Vec<_>>(), [2, 1], "newest first, with the history");

        // A machine that is away takes nothing away, and one that begins anew says all of it.
        *lock(&two.broken) = Some("box is not reachable.");
        assert!(two.desk.listen_shelf(BOX, "box").is_err());
        assert_eq!(waits(), ["Red?"]);
        *lock(&two.broken) = None;
        two.start_far();
        two.far().shelf().put_for_test("Green?", 30);
        listen();
        assert_eq!(waits(), ["Green?"]);
    }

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
            lock(&s).push(said["new"].as_array().map_or(0, Vec::len));
            Ok(said)
        });
        let listen = || desk.listen_shelf(BOX, "box").unwrap();
        let open = || desk.waiting().iter().map(|p| p.asked.uid).collect::<Vec<_>>();
        listen();
        assert_eq!((lock(&sent).clone(), open()), (vec![21], vec![21]));
        assert_eq!(desk.find(BOX, 3, 3).unwrap().unwrap().ended(), "a", "an old one is still known");
        // Answered there, and another one asked meanwhile.
        far.shelf().answer(21, Answer::words("w")).unwrap();
        far.shelf().put_for_test("And this?", 40);
        listen();
        assert_eq!((open(), desk.find(BOX, 21, 30).unwrap().unwrap().ended()), (vec![22], "w".into()));
        // Taken back: it waits again.
        far.shelf().undo(21).unwrap();
        listen();
        assert_eq!(open(), [21, 22]);
        // The window has all of it, and no more comes over the line. One that came and ended between two looks is there too.
        far.shelf().stopped(Default::default(), vec![("Between".into(), Vec::new())], None, 50);
        listen();
        let shown: Shown = serde_json::from_value(desk.step(BOX, Step::Show).unwrap()).unwrap();
        assert_eq!((shown.all.len(), shown.all.iter().filter(|s| s.asked.ask == "Between").count()), (23, 1));
        assert_eq!(*lock(&sent), [21, 2, 1, 1]);
    }

    #[test]
    fn a_new_shelf_there_takes_the_place_of_the_old_one() {
        let two = Two::new("anew");
        for n in 1..=3 {
            two.far().shelf().stopped(Default::default(), vec![("Old".into(), Vec::new())], None, n);
        }
        let all = || {
            two.desk.listen_shelf(BOX, "box").unwrap();
            let shown: Shown = serde_json::from_value(two.desk.step(BOX, Step::Show).unwrap()).unwrap();
            shown.all.into_iter().map(|s| s.asked.ask).collect::<Vec<_>>()
        };
        assert_eq!(all().len(), 3);
        two.start_far();
        two.far().shelf().put_for_test("New?", 90);
        assert_eq!(all(), ["New?"]);
    }

    #[test]
    fn an_answer_goes_only_to_the_question_it_was_meant_for() {
        let two = Two::new("meant");
        two.far().shelf().put_for_test("Old?", 10);
        two.desk.listen_shelf(BOX, "box").unwrap();
        // The shelf there began anew, and here that is not known yet.
        two.start_far();
        two.far().shelf().put_for_test("New?", 90);
        assert!(two.desk.answer(BOX, 1, 10, Answer::choice("a")).unwrap_err().contains("not here any more"));
        assert!(two.far().shelf().all()[0].waits());
        // As an older Tether says it.
        let call = |what: Value| crate::shelf::step(&two.far(), serde_json::from_value(what).unwrap());
        let old = json!({ "do": "answer", "uid": 1, "answer": Answer::choice("a") });
        assert!(old["at"].is_null());
        call(old).unwrap();
        assert!(!two.far().shelf().all()[0].waits());
    }

    /// What the page and other machines send now, read as the 0.17.0 reads it.
    #[test]
    fn a_tether_that_knows_no_time_of_a_question_takes_the_answer() {
        #[derive(serde::Deserialize)]
        #[serde(tag = "do", rename_all = "camelCase")]
        enum Before {
            Answer { uid: u64, answer: Answer },
        }
        let new = json!(Step::Answer { uid: 3, at: Some(1_797_071_431_000), answer: Answer::choice("a") });
        assert_eq!(new["at"], 1_797_071_431_000u64);
        let Before::Answer { uid, answer } = serde_json::from_str(&new.to_string()).unwrap();
        assert_eq!((uid, json!(answer)), (3, new["answer"].clone()));
    }

    #[test]
    fn what_waits_is_remembered_first() {
        let shelf = Shelf::default();
        shelf.put_for_test("Waits?", 1);
        let waits = shelf.all().remove(0);
        let mut over = waits.clone();
        over.takes(Some(Answer::choice("a")));
        let seen = |asked: &Asked| (0, Seen { asked: asked.clone(), tab: None, held: None });
        let mut all: Vec<_> = (0..MOST_PUT).map(|_| seen(&over)).collect();
        all.push(seen(&waits));
        let all = fitting(all);
        assert_eq!((all.len(), all.iter().filter(|(_, s)| s.asked.waits()).count()), (MOST_PUT, 1));
    }

    #[test]
    fn a_shelf_that_comes_in_parts_loses_nothing_on_the_way() {
        let two = Two::new("parts");
        let far = two.far();
        for i in 0..4 {
            far.shelf().put_for_test(&format!("{i} {}", "x".repeat(200 * 1024)), 10 + i);
        }
        let listen = || two.desk.listen_shelf(BOX, "box").unwrap();
        listen();
        assert!(two.desk.waiting().len() < 4);
        assert_eq!(two.desk.find(BOX, 1, 10), Err(()), "not here yet, and not over");
        listen();
        assert_eq!(two.desk.waiting().len(), 4);
        assert_eq!(two.desk.find(BOX, 9, 10), Ok(None));
        // All without a print, as after a look: it is said again in parts, and stays complete.
        let all = far.shelf().show(&far).all.into_iter().map(|s| (0, s)).collect();
        two.desk.heard_shelf(BOX, "box", 0, all, false, None);
        listen();
        assert_eq!(two.desk.waiting().len(), 4);
    }

    #[test]
    fn a_question_at_the_end_of_an_answer_elsewhere_takes_words_from_here() {
        let two = Two::new("written");
        let typed = Arc::new(Mutex::new(Vec::new()));
        let t = Arc::clone(&typed);
        two.far().asks().on_words(move |ask, text, by| {
            assert_eq!(by, crate::guard::By::Nobody, "it comes from another machine");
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
    fn a_sent_answer_and_one_that_was_ignored_are_seen_on_the_other_machine_too() {
        let two = Two::new("sent");
        let there = Arc::new(Mutex::new(ask::Look { asks: Some(false), left: 0 }));
        let t = Arc::clone(&there);
        two.far().asks().on_look(move |_| *lock(&t));
        let hears = two.stops("rm -rf /w");
        two.listen();
        let id = two.desk.asks()[0].id;
        two.desk.answer_ask(id, &ask::Answer::Way { way: "yes".into(), words: None }).unwrap();
        assert!(hears.recv().unwrap().unwrap().contains("allow"));
        *lock(&there) = ask::Look { asks: Some(true), left: 0 };
        let ask = two.desk.asks().remove(0);
        assert_eq!((ask.id, ask.sent.as_deref(), ask.waits()), (id, Some("Allow once"), false));
        assert_eq!(two.desk.answer_ask(id, &ask::Answer::Deny).unwrap_err(), ask::GONE);
        while !two.desk.asks()[0].ignored {
            assert!(two.listen());
        }
        assert_eq!(two.desk.asks()[0].id, id, "the same card");
        *lock(&there) = ask::Look { asks: Some(false), left: 1 };
        while !two.desk.asks().is_empty() {
            assert!(two.listen());
        }
    }

    #[test]
    fn an_older_reply_does_not_make_a_sent_card_an_open_one() {
        let desk = Desk::with(PtyManager::default(), |_, _, _, _| Ok(Value::Null));
        let it = |turn: u64| Ask { ways: vec![ask::Way { id: "yes".into(), label: "Allow once".into(), ..Default::default() }], turn, ..ask_of(1, HERE, json!({})) };
        desk.heard_asks(BOX, "box", standing(vec![it(1)]));
        desk.answer_ask(desk.asks()[0].id, &ask::Answer::Way { way: "yes".into(), words: None }).unwrap();
        desk.heard_asks(BOX, "box", standing(vec![it(1)]));
        assert!(desk.asks()[0].sent.is_some());
        desk.heard_asks(BOX, "box", standing(vec![Ask { ignored: true, sent: Some("Allow once".into()), ..it(3) }]));
        assert!(desk.asks()[0].ignored);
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
