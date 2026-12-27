use super::*;
use crate::machines::tests::temp_dir;
use crate::peer::store::{identity, Peer};

fn home(tag: &str) -> (PathBuf, Own) {
    let dir = temp_dir(&format!("settings-{tag}"));
    (dir.clone(), Own::at(dir))
}

fn now(own: &Own, dir: &Path, word: &str) -> String {
    listed(own, dir, false, false).unwrap().settings.into_iter().find(|i| i.word.is(word)).unwrap().value.to_string()
}

fn set(own: &Own, dir: &Path, word: &str, to: &str, from: Option<&Text>, mend: bool) -> Result<Done, String> {
    super::set(own, dir, &Word::new(word), &Word::new(to), from, false, mend)
}

/// All of them, also those that this build has not.
fn all() -> impl Iterator<Item = (&'static Row, &'static Choice)> {
    table().iter().flat_map(|r| r.set.iter().map(move |c| (r, c)))
}

/// What the file of the settings can hold, for good. One more here is one more that a program could change
/// without the person: nothing that gives rights, or lets anybody in.
#[test]
fn nothing_that_gives_rights_can_be_set() {
    let words: Vec<&str> = all().map(|(_, c)| c.word.as_str()).collect();
    assert_eq!(
        words,
        [
            "theme", "text-size", "terminal-text", "more-contrast", "terminal-dark", "colours-before", "cursor-blinks", "nothing-moves", "session-pages", "archive-after", "sort-sessions", "sort-terminals",
            "same-settings", "starts-with-computer", "updates"
        ]
    );
    for r in table() {
        assert!(r.set.is_empty() != r.show.is_none(), "{}: set or shown", r.name);
        assert!(PARTS.iter().any(|(id, _)| *id == r.part), "{}", r.name);
    }
    let shown: Vec<&str> = table().iter().filter_map(|r| r.show.as_ref()).map(|s| s.word.as_str()).collect();
    for w in ["phone", "calls", "switch-at-limit", "accounts", "add-account", "machines", "add-machine", "connections", "apps", "project-buttons"] {
        assert!(shown.contains(&w), "{w} is only shown");
    }
    let (dir, own) = home("rights");
    for w in shown {
        assert!(set(&own, &dir, w, "on", None, false).is_err());
    }
    for (key, value) in [("rights", json!(true)), ("contrast", json!("on")), ("size", json!(111)), ("permissions", Value::Null)] {
        assert!(!fits(key, &value), "{key} {value}");
    }
    assert!(fits("contrast", &json!(true)) && fits("size", &json!(125)) && fits("size", &Value::Null));
}

#[test]
fn the_parts_are_those_of_the_window() {
    let page = include_str!("../../../src/settings/pure.ts");
    let from = page.find("export const PARTS").unwrap();
    let there: Vec<&str> = page[from..page.find("} as const").unwrap()].lines().skip(1).map(str::trim).collect();
    assert_eq!(there, PARTS.map(|(id, name)| format!("{id}: \"{name}\",")));
}

#[test]
fn each_one_is_changed_both_ways_and_says_what_it_was() {
    let (dir, own) = home("each");
    for (r, c) in all().filter(|(r, c)| c.at.0 != "config" && r.is_here(c.everywhere)) {
        assert_eq!(now(&own, &dir, &c.word), c.usual);
        let other = c.to.iter().find(|(w, ..)| *w != c.usual).unwrap();
        let usual = c.to.iter().find(|(w, ..)| *w == c.usual).unwrap();
        let done = set(&own, &dir, &c.word, &other.0, None, false).unwrap();
        assert_eq!((&*done.before, &*done.now), (usual.2.as_str(), other.2.as_str()), "{}", c.word);
        assert_eq!(now(&own, &dir, &c.word), other.0);
        let again = set(&own, &dir, &c.word, &other.0, None, false).unwrap();
        assert_eq!(again.before, again.now);
        assert_eq!(&*set(&own, &dir, &c.word, &c.usual, None, false).unwrap().before, other.2);
        assert_eq!(now(&own, &dir, &c.word), c.usual);
    }
    assert!(notes(&dir).is_empty(), "the person did it here");
}

#[cfg(feature = "gui")]
#[test]
fn what_the_page_writes_is_what_the_terminal_shows() {
    let (dir, own) = home("page");
    own.open(Some(serde_json::from_value(json!([{ "kind": "here", "key": "size", "value": 125, "at": null }, { "kind": "here", "key": "rights", "value": true, "at": null }])).unwrap())).unwrap();
    assert_eq!(now(&own, &dir, "text-size"), "125");
    let changes = |v: Value| serde_json::from_value(v).unwrap();
    own.put(changes(json!([{ "kind": "choice", "key": "theme", "value": "dark" }, { "kind": "here", "key": "calm", "value": true }]))).unwrap();
    assert_eq!((now(&own, &dir, "theme").as_str(), now(&own, &dir, "nothing-moves").as_str()), ("dark", "on"));
    assert!(own.put(changes(json!([{ "kind": "here", "key": "rights", "value": true }]))).is_err());
    set(&own, &dir, "theme", "light", None, false).unwrap();
    let shown = json!(own.open(None).unwrap());
    assert!(shown["all"].as_array().unwrap().contains(&json!(["choice", "theme", "light"])), "{shown}");
    assert!(!shown.to_string().contains("rights"));
}

#[test]
fn two_at_once_lose_nothing() {
    let (dir, own) = home("two");
    own.made().unwrap();
    std::thread::scope(|s| {
        for (key, values) in [("size", [json!(90), json!(110)]), ("apart", [json!(1), json!(2)]), ("calm", [json!(true), json!(false)])] {
            let own = Own::at(dir.clone());
            s.spawn(move || {
                for n in 0..20 {
                    own.set(HERE, key, values[n % 2].clone()).unwrap();
                }
            });
        }
    });
    let (kept, ..) = own.now(false).unwrap();
    assert_eq!([kept(HERE, "size"), kept(HERE, "apart"), kept(HERE, "calm")], [json!(110), json!(2), json!(false)]);
}

#[test]
fn a_damaged_file_is_kept_and_said() {
    let (dir, own) = home("damaged");
    std::fs::write(own.path(), "{ half").unwrap();
    let e = listed(&own, &dir, false, false).unwrap_err();
    assert!(e.contains("damaged") && set(&own, &dir, "archive-after", "7", None, false).is_err());
    assert_eq!(std::fs::read_to_string(own.path()).unwrap(), "{ half", "with a window that one says it");
    let all = listed(&own, &dir, false, true).unwrap();
    let kept = all.note.split("kept as ").nth(1).unwrap().trim_end_matches('.');
    assert_eq!(std::fs::read_to_string(kept).unwrap(), "{ half");
    assert!(listed(&own, &dir, false, false).unwrap().note.is_empty());
}

/// The place of the new file is taken: as on a full disk, it cannot be written.
#[test]
fn what_cannot_be_written_changes_nothing() {
    let (dir, own) = home("full");
    own.set(HERE, "size", json!(90)).unwrap_err();
    own.made().unwrap();
    own.set(HERE, "size", json!(90)).unwrap();
    let was = std::fs::read(own.path()).unwrap();
    std::fs::create_dir(own.path().with_extension(format!("tmp-{}", std::process::id()))).unwrap();
    assert!(own.set(HERE, "size", json!(110)).is_err());
    assert_eq!(std::fs::read(own.path()).unwrap(), was);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn another_computer_of_the_person_sets_it_and_that_is_noted_here() {
    let (dir, own) = home("far");
    let id = |tag: &str| identity(&temp_dir(&format!("settings-far-{tag}"))).unwrap().public();
    let (mine, server, one_way) = (id("mine"), id("server"), id("one-way"));
    let store = Store::open(&dir).unwrap();
    let peer = |id, name: &str, server, controls_me| Peer { id, name: name.into(), server, controls_me, i_control: true };
    store.put(peer(mine, "Lap\u{202e}top", false, true)).unwrap();
    store.put(peer(server, "Attic", true, true)).unwrap();
    store.put(peer(one_way, "Shed", false, false)).unwrap();
    let change = |word: &str, to: &str| Step::Set { word: Word::new(word), to: Word::new(to), sure: false };
    for who in [&server, &one_way, &id("stranger")] {
        assert!(serve(&own, &dir, who, Step::List).is_err());
        assert!(serve(&own, &dir, who, change("session-pages", "on")).is_err());
    }
    let list: Listed = serde_json::from_value(serve(&own, &dir, &mine, Step::List).unwrap()).unwrap();
    assert!(list.settings.iter().any(|i| i.word.is("session-pages") && !i.to.is_empty()));
    assert!(list.settings.iter().any(|i| i.word.is("machines") && i.now.starts_with("3 machines: ") && i.to.is_empty()));
    assert!(!json!(list).to_string().contains('\u{202e}'));
    if WINDOW {
        let done: Done = serde_json::from_value(serve(&own, &dir, &mine, change("theme", "dark")).unwrap()).unwrap();
        assert_eq!((&*done.before, &*done.now), ("as the system", "dark"));
        serve(&own, &dir, &mine, change("theme", "dark")).unwrap();
        assert_eq!(notes(&dir).iter().map(|n| &*n.text).collect::<Vec<_>>(), ["Theme changed to dark from Lap<U+202E>top"], "once, and as it is");
        let own_only = list.settings.iter().find(|i| i.word.is("same-settings")).unwrap();
        assert!(own_only.to.is_empty() && !own_only.place.is_empty());
        assert!(serve(&own, &dir, &mine, change("same-settings", "on")).is_err());
    } else {
        assert!(serve(&own, &dir, &mine, change("theme", "dark")).is_err(), "a server has no window");
    }
    assert!(serve(&own, &dir, &mine, change("machines", "none")).is_err());

    // Not to be reached any more after a restart: asked once, and there is nothing to ask when it is so already.
    if !MAC {
        let off = |sure| serde_json::from_value::<Done>(serve(&own, &dir, &mine, Step::Set { word: Word::new("starts-with-computer"), to: Word::new("off"), sure }).unwrap()).unwrap();
        let asked = off(false);
        assert!(asked.ask.contains("cannot be reached") && asked.now.is_empty());
        assert_eq!(now(&own, &dir, "starts-with-computer"), "on");
        let done = off(true);
        assert!(done.ask.is_empty() && &*done.now == "off" && !done.note.is_empty());
        assert_eq!(now(&own, &dir, "starts-with-computer"), "off");
        assert!(off(false).ask.is_empty());
        let on: Done = serde_json::from_value(serve(&own, &dir, &mine, change("starts-with-computer", "on")).unwrap()).unwrap();
        assert!(on.ask.is_empty() && on.note.is_empty() && &*on.now == "on");
    }
}

#[test]
fn the_notes_have_a_limit_and_a_time_each() {
    let (dir, own) = home("notes");
    for n in 0..NOTES + 5 {
        note(&own, &dir, &format!("{n} {}", "é".repeat(400))).unwrap();
    }
    let all = notes(&dir);
    assert_eq!(all.len(), NOTES);
    assert!(all[0].text.starts_with("5 ") && all.iter().all(|n| n.text.chars().count() <= NOTE_LONG));
    assert!(all.windows(2).all(|w| w[0].at < w[1].at));
}

#[test]
fn names_and_values_are_found_as_people_type_them() {
    let (dir, own) = home("names");
    let mut items = listed(&own, &dir, false, false).unwrap().settings;
    if !WINDOW {
        for (word, name, also) in [("theme", "Theme", "light dark system colours"), ("text-size", "Text size", "larger smaller zoom"), ("archive-after", "Archive inactive sessions", "days weeks")] {
            items.push(Item { word: Word::new(word), name: Text::new(name), also: Text::new(also), ..Item::default() });
        }
    }
    let word = |typed: &str| find(&items, typed).map(|i| i.word.to_string());
    assert_eq!(word("theme").unwrap(), "theme");
    assert_eq!([word("Text size").unwrap(), word("TEXT_SIZE").unwrap(), word("Sessions as pages").unwrap()], ["text-size", "text-size", "session-pages"]);
    for (typed, meant) in [("thme", "theme"), ("textsize", "text-size"), ("text-sise", "text-size"), ("zoom", "text-size"), ("archive", "archive-after"), ("session-page", "session-pages")] {
        let e = word(typed).unwrap_err();
        assert!(e.contains(&format!("Did you mean {meant}?")), "{typed}: {e}");
    }
    assert!(!word("qqqqqq").unwrap_err().contains("Did you mean"));
    let to = |v: &[(&str, &str)]| v.iter().map(|(a, b)| (Word::new(a), Text::new(b))).collect();
    let size = Item { name: Text::new("Text size"), to: to(&[("100", "100%"), ("110", "110%")]), ..Item::default() };
    assert_eq!([choose(&size, "110").unwrap(), choose(&size, "110%").unwrap()], [Word::new("110"), Word::new("110")]);
    assert!(choose(&size, "111").unwrap_err().contains("100, 110"));
    let archive = Item { name: Text::new("Archive"), to: to(&[("7", "after 1 week"), ("never", "never")]), ..Item::default() };
    assert!(choose(&archive, "After 1 week").unwrap().is("7"));
    assert!(choose(&archive, "nevr").unwrap_err().contains("Did you mean never?"));
    assert_eq!([apart("kitten", "sitting"), apart("", "ab"), apart("a", "a")], [3, 2, 0]);
}

#[test]
fn an_older_one_there_is_said_in_words() {
    let old = in_words(&Text::new("Attic"), "The Tether on the other machine does not know \"settings_step\". Update it.");
    assert!(old.contains("older") && old.contains("tether update"), "{old}");
    assert_eq!(&*in_words(&Text::new("Attic"), "The other machine did not answer in time."), "Attic: The other machine did not answer in time.");
}

#[test]
fn what_a_newer_one_there_has_is_shown_too() {
    let far: Listed = serde_json::from_value(json!({
        "device": "Attic", "more": 1,
        "settings": [{ "word": "hum", "name": "Hums", "part": "sound", "value": "on", "now": "on", "to": [["on", "on"], ["off", "off"]], "new": true }, { "word": "version", "name": "Version", "part": "about", "now": "9.0.0" }]
    }))
    .unwrap();
    assert_eq!(as_text(&far), "Settings of Attic\n\nAbout\n  version  9.0.0\n\nsound\n  hum      on\n");
    assert_eq!(about(&far.settings[0], Some("Attic")), "Hums: on\n* on\n  off\nChange it: tether settings hum <value> --on \"Attic\"\n");
}

#[test]
fn a_claude_is_known_by_its_program() {
    for (path, is) in [("/h/.local/bin/claude", true), ("/h/.local/share/claude/versions/2.1.358", true), ("/usr/bin/zsh", false), ("/h/claude/versions.sh", false), ("/Applications/Claude.app/Contents/MacOS/Claude", false)] {
        assert_eq!(is_claude(Path::new(path)), is, "{path}");
    }
    assert!(program_of(std::process::id()).is_some_and(|p| p.file_stem() == std::env::current_exe().unwrap().file_stem()));
}

/// A colour, a title for the window, another line, text that runs backwards, a one-byte escape, and one without end.
pub(super) const HOSTILE: [&str; 6] = ["\x1b[31mred", "\x1b]0;mine\x07", "one\r\ntwo\nthree", "a\u{202e}b\u{200b}c", "\u{9b}2J", concat!("x\x1b", "yyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyy", "yyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyy", "yyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyy", "yyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyy")];

/// A device that says this in each field.
pub(super) fn hostile(bad: &str) -> Listed {
    let item = |to: Value| json!({ "word": bad, "name": bad, "part": bad, "value": bad, "now": bad, "usual": bad, "to": to, "where": bad, "also": bad });
    let said = json!({ "device": bad, "note": bad, "changes": [{ "at": 1, "text": bad }], "settings": [item(json!([[bad, bad], ["b", bad], ["c", bad]])), item(json!([]))] });
    arrived(&Text::new(bad), Ok(said)).unwrap()
}

#[test]
fn what_another_device_says_is_clean_wherever_it_is_shown() {
    let clean = |text: &str| assert!(!text.contains(is_unseen) && !text.contains('\r'), "{text:?}");
    for bad in HOSTILE {
        let all = hostile(bad);
        let list = as_text(&all);
        clean(&list);
        // The title, the part and its two, and the change: a line break in a name makes no line.
        assert_eq!(list.lines().count(), 8, "{list}");
        for i in &all.settings {
            clean(&about(i, Some(bad)));
            clean(&place(i));
            assert!(i.name.chars().count() <= 301 && i.word.to_string().chars().count() <= 301);
        }
        assert_eq!(about(&all.settings[0], None).lines().count(), 5);
        let done: Done = arrived(&Text::new(bad), Ok(json!({ "word": bad, "name": bad, "before": bad, "now": "x", "note": bad }))).unwrap();
        clean(&said(&done, Some(&all.device)));
        assert_eq!(said(&done, None).lines().count(), 2);
        let e = arrived::<Done>(&Text::new(bad), Err(bad.into())).unwrap_err();
        clean(&e);
        assert_eq!(e.lines().count(), 1);
        clean(&arrived::<Done>(&Text::new(bad), Ok(json!([bad]))).unwrap_err());
        clean(&format!("{all:?}{done:?}"));
        for e in [find(&all.settings, "nothing").unwrap_err(), choose(&all.settings[0], "nothing").unwrap_err(), find(&all.settings, bad).map(|i| i.word.to_string()).unwrap_or_else(|e| e)] {
            clean(&e);
        }

        // JSON that a program can read, with the names as they came, and nothing in it that a terminal acts on.
        let text = pretty(&all).unwrap();
        clean(&text);
        let back: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(back["settings"][0]["word"], bad);
        // It is sent back as it came.
        assert_eq!(json!(Step::Set { word: all.settings[0].word.clone(), to: all.settings[0].value.clone(), sure: false }), json!({ "do": "set", "word": bad, "to": bad, "sure": false }));
    }
    // What was typed here, and the name of the device in it.
    for bad in &HOSTILE[..5] {
        clean(&run(&["--on", bad, "theme"]).unwrap_err());
        clean(&run(&[&format!("--{bad}")]).unwrap_err());
    }
}
