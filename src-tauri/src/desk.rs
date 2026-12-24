//! Every question that was put aside for the person, on this machine and on the paired ones: one
//! list for the notch and the phone. The shelf of its machine decides about an answer, so
//! whichever comes first counts, wherever it was given.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::json;

use crate::shelf::{Answer, Asked, Shelf, Shown, Step};

pub const HERE: &str = "local";
const LOOK: Duration = Duration::from_secs(20);
/// For a machine that did not answer.
const LATER: Duration = Duration::from_secs(120);

/// A question, and the machine it lies on.
#[derive(Clone, Debug, Serialize)]
pub struct Put {
    pub machine: String,
    /// Empty for this one.
    pub label: String,
    #[serde(flatten)]
    pub asked: Asked,
}

type OnChange = Box<dyn Fn(&str) + Send + Sync>;

struct Inner {
    shelf: Shelf,
    /// What paired machines said last, with their names.
    far: Mutex<BTreeMap<String, (String, Vec<Asked>)>>,
    changed: Mutex<Option<OnChange>>,
}

#[derive(Clone)]
pub struct Desk(Arc<Inner>);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

impl Desk {
    pub fn new(shelf: Shelf) -> Desk {
        Desk(Arc::new(Inner { shelf, far: Mutex::default(), changed: Mutex::default() }))
    }

    /// `f` hears which paired machine has news. The shelf here has its own.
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
        let done = crate::peer::ask_within::<serde_json::Value>(machine, "shelf_step", json!(Step::Answer { uid, answer }), LOOK).ok_or(GONE)?;
        self.look(machine);
        done.map(|_| ())
    }

    /// Asks one paired machine again. False: it did not answer.
    pub fn look(&self, machine: &str) -> bool {
        let Some(m) = crate::peer::machines().into_iter().find(|m| m.id == machine) else { return false };
        match crate::peer::ask_within::<Shown>(machine, "shelf_step", json!(Step::Show), LOOK) {
            Some(Ok(shown)) => {
                self.heard(machine, &m.label, shown.all.into_iter().map(|s| s.asked).collect());
                true
            }
            // One that is away keeps what it last said.
            _ => false,
        }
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

    /// Looks at the paired machines for as long as Tether runs.
    pub fn watch(&self) {
        let desk = self.clone();
        std::thread::spawn(move || {
            let mut next: BTreeMap<String, Instant> = BTreeMap::new();
            loop {
                let there: Vec<String> = crate::peer::machines().into_iter().map(|m| m.id).collect();
                let gone: Vec<String> = lock(&desk.0.far).keys().filter(|k| !there.contains(k)).cloned().collect();
                for id in gone {
                    lock(&desk.0.far).remove(&id);
                    desk.told(&id);
                }
                for id in there {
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
        let shelf = Shelf::default();
        shelf.put_for_test("Here?", 20);
        let desk = Desk::new(shelf.clone());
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
}
