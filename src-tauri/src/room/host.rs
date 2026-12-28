//! Serves the rooms of this computer: all that its sessions ask, who comes in and who has ended, and who is told.
//! A window does this for as long as it runs. Nothing here needs one, so it is tested without.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::{now, Room, NEWS};
use crate::lent::{self, Lead, Step};
use crate::pty::{claude_title, PtyManager};

/// How often a session that was busy is looked at again.
const AGAIN: Duration = Duration::from_secs(3);
/// How often it is looked whether a session of another machine has a tab here now.
const LOOK: Duration = Duration::from_secs(30);
/// One that cannot come in, because its Tether is an older one or keeps it itself, is tried again less and less.
const LATER: Duration = Duration::from_secs(900);

/// Not while an update moves the terminals: the rooms would be empty after it.
pub fn keep(room: &Room, ptys: &PtyManager) {
    if let Some(there) = ptys.seats() {
        // One on another machine is in the rooms for as long as it has a tab here. Whether it
        // still runs is asked there.
        let far = ptys.far_places();
        room.keep(|t, pid| match lent::split(t) {
            Some((machine, tab)) => far.as_ref().is_none_or(|all| all.iter().any(|(_, m, r)| m == machine && r == tab)),
            None => there.get(t) == Some(&pid),
        });
    }
}

/// Looks at the limits of the accounts in the rooms.
pub fn limits(room: &Room, ptys: &PtyManager, lead: Option<&Lead>) {
    let tabs = room.tabs();
    let mut near = crate::limits::near(&super::envs(ptys, |id| tabs.iter().any(|t| t == id)));
    for n in lead.map(Lead::near).unwrap_or_default() {
        if !near.contains(&n) {
            near.push(n);
        }
    }
    room.limit(near);
}

/// The conversation that a program was started with.
fn started(note: &str) -> Option<String> {
    let n: Value = serde_json::from_str(note).ok()?;
    let args: Vec<String> = serde_json::from_value(n["spec"]["args"].clone()).ok()?;
    crate::remote::started_id(&args).map(String::from)
}

/// The conversations of a session of this machine that are known: the one it began with, and the one it is in now.
pub fn ids(ptys: &PtyManager, tab: &str) -> BTreeSet<String> {
    let now = crate::shelf::by_tab(ptys, tab).and_then(|by| by.session);
    ptys.note(tab).and_then(|n| started(&n)).into_iter().chain(now).collect()
}

/// A session of this machine that has the tools comes in by itself. Not one that is in the rooms of another computer.
fn enter(room: &Room, ptys: &PtyManager, tab: &str) {
    let Some(title) = ptys.note(tab).and_then(|n| claude_title(&n)) else { return };
    if room.wants(tab, &title) && !ptys.lent().holds(tab) {
        room.enter(tab, &title, ids(ptys, tab));
    }
}

/// So do those of other machines that have a tab here.
#[derive(Default)]
struct Far(HashMap<String, (Instant, Duration)>);

impl Far {
    fn enter(&mut self, room: &Room, ptys: &PtyManager, lead: &Lead) {
        let places = ptys.far_places().unwrap_or_default();
        self.0.retain(|k, _| places.iter().any(|(_, m, r)| lent::key(m, r) == *k));
        if places.is_empty() {
            return;
        }
        let (inside, all) = (room.tabs(), ptys.list());
        for (here, machine, tab) in places {
            let key = lent::key(&machine, &tab);
            let Some(note) = all.iter().find(|p| p.id == here).map(|p| &p.note) else { continue };
            let Some(title) = claude_title(note) else { continue };
            let ids: BTreeSet<String> = started(note).into_iter().collect();
            if inside.contains(&key) {
                if room.wants(&key, &title) {
                    room.enter(&key, &title, ids);
                }
                continue;
            }
            if room.is_out(&key, &ids) || self.0.get(&key).is_some_and(|(at, wait)| at.elapsed() < *wait) {
                continue;
            }
            let wait = self.0.get(&key).map_or(LOOK, |(_, wait)| (*wait * 2).min(LATER));
            self.0.insert(key.clone(), (Instant::now(), wait));
            let lead = lead.clone();
            std::thread::spawn(move || lead.enter(&key, &title, ids));
        }
    }
}

/// For as long as this Tether runs. `changed`: something is new in the rooms.
pub fn open(room: &Arc<Room>, ptys: &PtyManager, me: String, call: impl Fn(&str, Step, Duration) -> Result<Value, String> + Send + Sync + 'static, changed: impl Fn() + Send + Sync + 'static) -> Lead {
    let own: Arc<OnceLock<Lead>> = Arc::default();
    let (r, p, l) = (Arc::clone(room), ptys.clone(), Arc::clone(&own));
    let lead = Lead::new(Arc::clone(room), me, call, move || limits(&r, &p, l.get()));
    let _ = own.set(lead.clone());
    let r = Arc::clone(room);
    ptys.lent().own(move |tab| r.tabs().iter().any(|t| t == tab));

    let (tx, rx) = channel::<()>();
    let first = tx.clone();
    room.on_change(move || {
        changed();
        let _ = tx.send(());
    });
    let (r, p, l) = (Arc::clone(room), ptys.clone(), lead.clone());
    ptys.asks().on_room(move |tab, what| answer(&r, &p, &l, tab, what));
    let (room, ptys, lead_) = (Arc::clone(room), ptys.clone(), lead.clone());
    std::thread::spawn(move || {
        let mut far = Far::default();
        let mut left = false;
        loop {
            if rx.recv_timeout(if left { AGAIN } else { LOOK }) == Err(RecvTimeoutError::Disconnected) {
                return;
            }
            while rx.try_recv().is_ok() {}
            keep(&room, &ptys);
            room.all_ready().iter().filter(|t| lent::split(t).is_none()).for_each(|t| enter(&room, &ptys, t));
            far.enter(&room, &ptys, &lead_);
            room.tidy(now());
            lead_.visit();
            left = ring(&room, &ptys, &lead_) || room.asking();
        }
    });
    // The rooms from before may have sessions on other machines in them.
    let _ = first.send(());
    lead
}

/// Tells who rests, once. True while somebody is still to be told.
fn ring(room: &Room, ptys: &PtyManager, lead: &Lead) -> bool {
    let far = RefCell::new(Vec::new());
    let left = room.ring(|t| {
        if lent::split(t).is_some() {
            // That takes a moment, and says so itself when it is done.
            far.borrow_mut().push(t.to_string());
            return false;
        }
        if room.spoken_to(t) { ptys.nudge(t, NEWS) } else { ptys.nudge_news(t, NEWS) }
    });
    lead.nudge(far.into_inner());
    left
}

/// What a session here asks of its Tether, and what it hears.
fn answer(room: &Room, ptys: &PtyManager, lead: &Lead, tab: Option<&str>, what: &Value) -> (String, bool) {
    let lent = ptys.lent();
    // First of all: each step of a session waits for it.
    if let (Some(tab), Some(id)) = (tab, crate::hears::session(what)) {
        room.runs(tab, id);
    }
    if let Some(answer) = crate::hears::take(ptys, tab, what, |t, at| if lent.has(t) { lent.tells(t, at) } else { room.tells(t, at) }) {
        return answer;
    }
    if let Some(answer) = crate::peer::check::take(what).or_else(|| crate::settings::take(ptys, tab, what)).or_else(|| crate::shelf::take(ptys, tab, what)).or_else(|| crate::drive::take(ptys, tab, what)).or_else(|| crate::news::take(ptys, tab, what)) {
        return answer;
    }
    // Whoever calls has the tools.
    let seat = tab.and_then(|t| ptys.seat(t));
    if let (Some(tab), Some(seat)) = (tab, seat) {
        room.ready(tab, seat);
        lent.ready(tab, seat);
        enter(room, ptys, tab);
    }
    if what["op"] == "hello" {
        if let Some(tab) = tab {
            room.begins(tab);
            lent.begins(tab);
        }
        return (String::new(), seat.is_none());
    }
    if tab.is_some_and(|t| lent.has(t)) {
        return lent.ask(tab, what);
    }
    if what["op"] == "write" || what["op"] == "make" {
        limits(room, ptys, Some(lead));
    }
    room.ask(tab, what)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use serde_json::json;

    fn until(what: impl Fn() -> bool) {
        for _ in 0..1000 {
            if what() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("it did not come");
    }

    fn quiet(ptys: &PtyManager, tab: &str) {
        ptys.quiet_file(tab, &std::env::temp_dir().join(format!("tether-host-files-{}", std::process::id())));
    }

    /// A program at a prompt that says it is a session of Claude.
    fn session(ptys: &PtyManager, title: &str, args: &[&str]) -> String {
        let spec = serde_json::from_value(json!({ "machine": "local", "kind": "shell", "cwd": "/", "cols": 200, "rows": 20 })).unwrap();
        let note = json!({ "title": title, "spec": { "kind": "claude", "machine": "local", "cwd": "/", "args": args } }).to_string();
        let tab = ptys.open_unseen(spec, note).unwrap();
        ptys.write(&tab, b"stty -echo; printf '\\033]7501;state=idle\\007'; exec cat\r").unwrap();
        quiet(ptys, &tab);
        until(|| ptys.held(&tab).is_none());
        ptys.rests_long(&tab);
        tab
    }

    #[test]
    fn all_sessions_come_in_by_themselves_and_nobody_whom_the_person_keeps_out() {
        let dir = std::env::temp_dir().join(format!("tether-host-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (room, ptys) = (Arc::new(Room::default()), PtyManager::default());
        room.load(&dir);
        open(&room, &ptys, "mac".into(), |_, _, _| Err("nobody".into()), || ());
        ptys.asks().listen(&dir, "k".into()).unwrap();
        let ask = |tab: &str, what: Value| crate::room::carry(&dir, Some(tab.into()), what).unwrap();
        let id = "11111111-2222-4333-8444-555555555555";
        let (a, b) = (session(&ptys, "Shop", &[]), session(&ptys, "Shop", &["--resume", id]));
        for t in [&a, &b] {
            assert_eq!(ask(t, json!({ "op": "hello" })), (String::new(), false));
        }
        let who = ask(&a, json!({ "op": "who" })).0;
        assert!(who.contains("You are \"Shop\"") && who.contains("\"Shop 2\""), "{who}");

        // To all wakes nobody. One that begins to work hears of it, and one that works.
        assert!(ask(&a, json!({ "op": "write", "text": "for all" })).0.contains("Nobody was woken"));
        let hook = |event: &str| json!({ "op": "hook", "event": event, "agent": "", "active": "false", "last": "", "session": "s-2" });
        std::thread::sleep(AGAIN + Duration::from_millis(500));
        assert_eq!(ask(&b, hook("Stop")).0, "{}");
        assert!(ask(&b, hook("UserPromptSubmit")).0.contains(crate::room::QUIET));
        assert_eq!(ask(&b, hook("PostToolBatch")).0, "{}", "once");
        assert!(ask(&b, json!({ "op": "read" })).0.contains("for all"));
        // To one does, once its file says that the turn is over that has just begun.
        quiet(&ptys, &b);
        ask(&a, json!({ "op": "write", "to": "Shop 2", "text": "for you" }));
        until(|| room.show().members.iter().any(|m| m.tab == b && m.unread == 1) && !room.ring(|_| false));
        assert!(ask(&b, json!({ "op": "read" })).0.contains("for you"));

        // Kept out, it stays out, also when the conversation it is in by now is opened again.
        room.take_out(0, &b, ids(&ptys, &b));
        assert!(ask(&b, json!({ "op": "join", "room": "Everyone" })).1 && ask(&b, json!({ "op": "hello" })).0.is_empty());
        for resumed in [id, "s-2"] {
            let c = session(&ptys, "Again", &["--resume", resumed]);
            ask(&c, json!({ "op": "hello" }));
            assert!(ask(&c, json!({ "op": "who" })).1, "{resumed}");
        }
        assert_eq!(room.tabs(), [a]);
        ptys.kill_all();
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(std::env::temp_dir().join(format!("tether-host-files-{}", std::process::id())));
    }
}
