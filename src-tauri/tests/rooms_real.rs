//! Two sessions of the real Claude Code on one computer, against a scripted model: one makes a room and the other
//! joins it, a message there wakes, one for all does not and is heard at the next turn, and a card arrives. It runs
//! only where TETHER_REAL_CLAUDE names the program, which is on GitHub's machines.

mod stage;

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::json;

use stage::{claude, stage};
use tether_lib::lent;
use tether_lib::pty::{Doing, PtyManager};
use tether_lib::room::{host, Room};

/// Two sessions of one computer and its rooms, served as a window does it.
#[test]
fn two_real_sessions_meet_in_rooms_and_one_has_news() {
    let Some(st) = stage("rooms") else { return };
    let files = st.root.join("files");
    let (room, ptys) = (Arc::new(Room::default()), PtyManager::default());
    let _ends = stage::Ends(ptys.clone());
    room.load(&files);
    ptys.shelf().open(&ptys, files.join(tether_lib::shelf::FILE));
    ptys.news().load(files.join(tether_lib::news::FILE));
    tether_lib::standing::watch(ptys.clone());
    host::open(&room, &ptys, "mac".into(), |_, _, _| Err("no other machine".into()), || ());
    let exe = env!("CARGO_BIN_EXE_tether");
    ptys.asks().listen(&files.join(lent::PLACE), "key-for-a-test".into()).unwrap();
    ptys.ask_through(exe.into(), Some(lent::PLACE));
    ptys.room_through(tether_lib::room::server(exe, Some(lent::PLACE)));
    let (shop, tide) = (claude(&ptys, "Shop", &st.work), claude(&ptys, "Tide", &st.other));

    let heard = |who: &str| -> Vec<String> {
        let all = std::fs::read_to_string(&st.log).unwrap_or_default();
        all.lines().filter(|l| l.contains("\"other\": true") == (who == tide)).map(String::from).collect()
    };
    let begun = Instant::now();
    let until = |what: &str, f: &dyn Fn() -> bool| {
        let from = Instant::now();
        while !f() {
            let now = |t: &str| format!("{:?}, held {:?}", ptys.doing(t), ptys.held(t));
            if from.elapsed() > Duration::from_secs(90) {
                let rooms = serde_json::to_string(&room.show()).unwrap();
                panic!("waited for {what}: Shop {}, Tide {}\n{rooms}\n{}\n{}\n{}", now(&shop), now(&tide), stage::stuck(&ptys, &st.root), stage::claudes_files(), std::fs::read_to_string(&st.log).unwrap_or_default());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        eprintln!("{:6.1} s  {what}, after {} ms", begun.elapsed().as_secs_f32(), from.elapsed().as_millis());
    };
    let rests = |t: &str| ptys.doing(t) == Some(Doing::Rests);
    let sends = |t: &str, text: &str| {
        for (keys, wait) in [(text, 500), ("\r", 0)] {
            ptys.typed(t, keys.as_bytes());
            ptys.write(t, keys.as_bytes()).unwrap();
            std::thread::sleep(Duration::from_millis(wait));
        }
    };
    // Its turn is over, and Claude has heard what came of it.
    let uses = |t: &str, name: &str, args: serde_json::Value, sees: &str| {
        sends(t, &format!("Use tool {name} {args}"));
        until(&format!("{name} said {sees:?}"), &|| rests(t) && heard(t).iter().any(|l| l.contains("tool_result") && l.contains(sees)));
    };

    until("both are at their prompts and in the rooms", &|| rests(&shop) && rests(&tide) && room.tabs().len() == 2);
    uses(&shop, "room_make", json!({ "room": "Legend", "for": "One legend for both", "wakes": true }), "is there");
    uses(&tide, "room_join", json!({ "room": "legend" }), "You are in");

    // At once: it wakes the one that rests.
    uses(&shop, "room_write", json!({ "room": "Legend", "text": "the first word" }), "Sent to 1");
    until("it woke and read it", &|| heard(&tide).iter().any(|l| l.contains("tool_result") && l.contains("the first word")));
    until("it rests again", &|| rests(&tide));

    // When it suits: nobody is woken, and the next turn begins with it.
    let before = heard(&tide).len();
    uses(&shop, "room_write", json!({ "text": "the second word" }), "Nobody was woken");
    std::thread::sleep(Duration::from_secs(15));
    assert_eq!(heard(&tide).len(), before, "it was woken: {:#?}", heard(&tide));
    assert!(rests(&tide));
    sends(&tide, "Good morning");
    until("it heard of it as its next turn began", &|| heard(&tide).iter().any(|l| l.contains("tool_result") && l.contains("the second word")));
    assert!(heard(&tide)[before].contains("Good morning") && heard(&tide)[before].contains("room_read tool"), "{}", heard(&tide)[before]);

    // To one by name it does, also in Everyone.
    until("it rests again", &|| rests(&tide));
    uses(&shop, "room_write", json!({ "to": "Tide", "text": "the third word" }), "Sent to 1");
    until("it woke for its name", &|| heard(&tide).iter().any(|l| l.contains("tool_result") && l.contains("the third word")));

    uses(&shop, "news_post", json!({ "title": "The legend is done", "text": "It fits on one page.", "kind": "finished" }), "under News");
    let news = tether_lib::news::step(&ptys, tether_lib::news::Step::Show { known: None }).unwrap();
    let card = &news["all"][0];
    assert_eq!((&card["title"], &card["by"]["title"], &card["tab"], &card["seen"]), (&json!("The legend is done"), &json!("Shop"), &json!(shop), &json!(false)));
    assert!(card["by"]["session"].is_string(), "{card}");

    ptys.kill_all();
}
