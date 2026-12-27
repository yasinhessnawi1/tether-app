//! What the person writes in the room and answers on the shelf reaches the real Claude Code, against a scripted
//! model on the same machine: beside a background agent and a background command, in the middle of a long turn, and
//! at the end of one while a draft stands at the prompt. It runs only where TETHER_REAL_CLAUDE names the
//! program, which is on GitHub's machines.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

mod stage;

use stage::{claude, stage};
use tether_lib::lent::{self, Lead};
use tether_lib::pty::{Doing, PtyManager};
use tether_lib::room::Room;
use tether_lib::shelf::Answer;

const HERE: &str = "peer:here";

struct Session {
    ptys: PtyManager,
    tab: String,
    room: Arc<Room>,
    lead: Lead,
    /// What the model was sent, one request a line.
    log: PathBuf,
    since: Instant,
}

impl Session {
    fn heard(&self) -> Vec<String> {
        std::fs::read_to_string(&self.log).unwrap_or_default().lines().map(String::from).collect()
    }

    /// Goes on with the room meanwhile, as a window does.
    fn until(&self, what: &str, secs: u64, f: impl Fn(&Session) -> bool) -> Duration {
        let from = Instant::now();
        let mut rang = None::<Instant>;
        while !f(self) {
            if rang.is_none_or(|t| t.elapsed() > Duration::from_secs(3)) {
                let far = std::cell::RefCell::new(Vec::new());
                self.room.ring(|k| {
                    far.borrow_mut().push(k.to_string());
                    false
                });
                self.lead.nudge(far.into_inner());
                rang = Some(Instant::now());
            }
            let now = || format!("{:?}, beside {:?}, held {:?}, named {:?}", self.ptys.doing(&self.tab), self.ptys.beside(&self.tab), self.ptys.held(&self.tab), self.ptys.work().named(&self.tab));
            assert!(from.elapsed() < Duration::from_secs(secs), "waited for {what}: {}\n{}", now(), self.heard().join("\n"));
            std::thread::sleep(Duration::from_millis(50));
        }
        eprintln!("{:6.1} s  {what}, after {} ms", self.since.elapsed().as_secs_f32(), from.elapsed().as_millis());
        from.elapsed()
    }

    /// As a person in the terminal does.
    fn types(&self, keys: &[u8]) {
        self.ptys.typed(&self.tab, keys);
        self.ptys.write(&self.tab, keys).unwrap();
    }

    fn sends(&self, text: &str) {
        self.types(text.as_bytes());
        std::thread::sleep(Duration::from_millis(500));
        self.types(b"\r");
    }

    fn rests(&self) -> bool {
        self.ptys.doing(&self.tab) == Some(Doing::Rests)
    }

    /// The model was sent this by the session itself, and not by an agent of it.
    fn sent(&self, text: &str) -> bool {
        self.heard().iter().any(|l| l.contains(text) && !l.contains("\"child\": true"))
    }

    /// The person writes to all and wakes them, and the session has read it.
    fn hears(&self, what: &str, text: &str, secs: u64) -> Duration {
        self.room.say(0, None, text, true).unwrap();
        self.until(what, secs, |s| s.heard().iter().any(|l| l.contains("from_the_person") && l.contains(text)))
    }
}

#[test]
fn news_reaches_the_real_claude() {
    let Some(st) = stage("hears") else { return };
    let ptys = PtyManager::default();
    lent::open(&ptys, &st.root.join("files"), lent::PLACE, env!("CARGO_BIN_EXE_tether")).unwrap();
    let tab = claude(&ptys, "Work", &st.work);
    let room = Arc::new(Room::default());
    // As the sessions of a paired machine are reached. A window tells its own by the same `nudge` and hook.
    let p = ptys.clone();
    let lead = Lead::new(Arc::clone(&room), "window".into(), move |_, step, _| p.lent().serve(&p, step), || {});
    let s = Session { ptys, tab, room, lead, log: st.log.clone(), since: Instant::now() };
    s.until("the prompt", 90, Session::rests);
    let key = lent::key(HERE, &s.tab);
    s.until("the room", 60, |s| s.lead.join(&key, "Work").is_ok());
    s.lead.visit();
    std::thread::sleep(Duration::from_secs(2));

    s.sends("Ask the shelf");
    s.until("the question", 60, |s| s.ptys.shelf().all().len() == 1 && s.rests());
    // What Claude says at the end of each turn of what runs beside it.
    s.until("that nothing runs", 10, |s| s.ptys.work().named(&s.tab) == Some(vec![]));
    s.sends("Start the agent");
    s.until("its turn is over and the agent works", 60, |s| s.rests() && s.ptys.beside(&s.tab) == Some(true));
    // Nothing changes while it is looked at, and nobody would lose the agent.
    std::thread::sleep(Duration::from_secs(3));
    assert!(s.rests() && !s.ptys.leavable(&s.tab, false) && s.ptys.leavable(&s.tab, true), "{:?}", s.ptys.doing(&s.tab));
    let took = s.hears("a word beside a background agent", "first word", 60);
    assert!(took < Duration::from_secs(20), "{took:?}");
    s.until("the prompt again", 60, Session::rests);

    s.ptys.shelf().answer(s.ptys.shelf().all()[0].uid(), Answer::choice("Blue")).unwrap();
    s.until("the answer of the shelf beside a background agent", 60, |s| s.heard().iter().any(|l| l.contains("answers_from_the_person") && l.contains("Blue")));
    s.until("the prompt again", 60, Session::rests);

    s.sends("Start the command");
    s.until("its turn is over and a command runs too", 60, |s| s.sent("Start the command") && s.rests());
    s.hears("a word beside a background command", "second word", 60);
    s.until("the prompt again", 60, Session::rests);

    s.until("that both run", 10, |s| {
        let mut names = s.ptys.work().named(&s.tab).unwrap_or_default();
        names.sort();
        names == ["Looks", "Waits"]
    });

    // In the middle of a long turn, while a draft stands at the prompt.
    let steps = |s: &Session| s.heard().iter().filter(|l| l.contains("a step is done")).count();
    s.sends("Do the steps");
    s.until("two steps", 60, |s| steps(s) >= 2);
    s.types(b"half a draft");
    s.hears("a word in the middle of a turn", "third word", 60);
    assert!(steps(&s) < 10 && !s.rests(), "before its end: {}", steps(&s));
    s.until("the end of the turn", 120, |s| steps(s) >= 10 && s.rests());

    // At the end of a turn without a step, and a draft stands there again.
    s.types(&[0x7f; 12]);
    std::thread::sleep(Duration::from_millis(500));
    s.sends("Tell me word by word");
    s.until("its work", 30, |s| s.sent("Tell me word by word") && !s.rests());
    std::thread::sleep(Duration::from_secs(2));
    s.types(b"half a draft");
    s.hears("a word at the end of a turn", "fourth word", 180);
    assert!(!s.sent("half a draft"), "the draft was sent");
    s.until("the prompt again", 60, Session::rests);
    // Said once: nothing goes round.
    let asked = s.heard().len();
    std::thread::sleep(Duration::from_secs(8));
    let more: Vec<String> = s.heard().split_off(asked).into_iter().filter(|l| !l.contains("\"child\": true")).collect();
    assert!(more.is_empty(), "{more:#?}");

    s.ptys.kill_all();
}
