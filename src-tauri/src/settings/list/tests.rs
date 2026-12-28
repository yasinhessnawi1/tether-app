use super::*;

fn listed(n: usize) -> Listed {
    let one = |a: &str| (Word::new(a), Text::new(a));
    let two = |a: &str, b: &str| vec![one(a), one(b)];
    let item = |word: &str, part: &str, value: &str, to: Vec<(Word, Text)>| Item { word: Word::new(word), name: Text::new(&format!("The {word}")), part: Text::new(part), value: Word::new(value), now: Text::new(value), to, ..Item::default() };
    let mut settings = vec![item("theme", "look", "light", [two("system", "light"), vec![one("dark")]].concat()), item("contrast", "look", "off", two("on", "off")), Item { place: Text::new("tether pair"), ..item("machines", "machines", "2 machines", Vec::new()) }];
    settings.extend((0..n).map(|i| item(&format!("more-{i}"), "about", "on", two("on", "off"))));
    Listed { device: Text::new("Attic"), settings, ..Listed::default() }
}

/// What stands on the screen, without how.
fn plain(screen: &str) -> Vec<String> {
    let mut out = String::new();
    let mut c = screen.chars();
    while let Some(x) = c.next() {
        if x == '\x1b' {
            c.next();
            while c.next().is_some_and(|x| !x.is_ascii_alphabetic()) {}
        } else {
            out.push(x);
        }
    }
    out.split("\r\n").map(|l| l.trim_end().to_string()).collect()
}

#[test]
fn keys_come_as_letters_and_as_sequences() {
    assert_eq!(keys(b"\x1b[A\x1b[B\x1bOA\x1bOBjk"), [Key::Up, Key::Down, Key::Up, Key::Down, Key::Down, Key::Up]);
    assert_eq!(keys(b"\x1b[H\x1b[F\x1b[1~\x1b[4~\x1b[5~\x1b[6~"), [Key::First, Key::Last, Key::First, Key::Last, Key::PageUp, Key::PageDown]);
    assert_eq!(keys(b"\r \x1b[C\x1b[D"), [Key::Enter, Key::Enter, Key::Enter, Key::Back]);
    assert_eq!(keys(b"q\x03\x1b"), [Key::End, Key::End, Key::Back]);
    assert_eq!(keys("æ\x1b[1;5Pxvz\x1b[".as_bytes()), []);
}

#[test]
fn a_walk_through_the_list() {
    let mut s = Screen::new(listed(0));
    let screen = plain(&s.draw(60, 20));
    assert_eq!(screen[..6], ["Settings of Attic", "", "Look", "> The theme     light", "  The contrast  off", ""]);
    assert_eq!(screen[6..8], ["Machines", "  The machines  2 machines"]);
    assert_eq!((screen.len(), screen[18].as_str()), (20, "tether settings theme light"));

    // One of three: the choices open under it, and Esc closes only them.
    assert!(matches!(s.press(Key::Enter, 5), Do::Nothing));
    assert_eq!(plain(&s.draw(60, 20))[3..7], ["> The theme     light", "      system", "    > light  (now)", "      dark"]);
    assert!(matches!(s.press(Key::Back, 5), Do::Nothing) && s.open.is_none());
    s.press(Key::Enter, 5);
    s.press(Key::Down, 5);
    assert!(matches!(s.press(Key::Enter, 5), Do::Set(w, to, false) if w.is("theme") && to.is("dark")));

    // On or off at once.
    s.press(Key::Down, 5);
    assert!(matches!(s.press(Key::Enter, 5), Do::Set(w, to, false) if w.is("contrast") && to.is("on")));
    // One that is only shown says where it is done.
    s.press(Key::Last, 5);
    assert!(matches!(s.press(Key::Enter, 5), Do::Nothing));
    assert_eq!(plain(&s.draw(60, 20))[18], "Where it is done: tether pair");
    assert!(matches!(s.press(Key::Back, 5), Do::End) && matches!(s.press(Key::End, 5), Do::End));
}

#[test]
fn a_question_takes_only_a_yes() {
    let mut s = Screen::new(listed(0));
    assert!(matches!(s.press(Key::Yes, 5), Do::Nothing));
    let asked = Some((Word::new("contrast"), Word::new("off")));
    for key in [Key::Enter, Key::Down, Key::End] {
        s.asks = asked.clone();
        assert!(matches!(s.press(key, 5), Do::Nothing) && s.asks.is_none() && s.at == 0, "{key:?}");
    }
    s.asks = asked;
    assert!(plain(&s.draw(60, 20))[19].starts_with("y: yes"));
    assert!(matches!(s.press(Key::Yes, 5), Do::Set(w, to, true) if w.is("contrast") && to.is("off")));
    assert_eq!(keys(b"yY"), [Key::Yes, Key::Yes]);
}

#[test]
fn it_fits_narrow_and_low_ones_and_shows_what_is_chosen() {
    let mut s = Screen::new(listed(40));
    for (wide, high) in [(80, 24), (40, 12), (20, 6), (8, 3), (200, 60)] {
        for key in [Key::First, Key::Down, Key::Down, Key::PageDown, Key::PageDown, Key::Last, Key::Up, Key::PageUp, Key::First] {
            s.press(key, page(high));
            let screen = plain(&s.draw(wide, high));
            assert!(screen.len() <= high && screen.iter().all(|l| l.chars().count() <= wide), "{wide}x{high}");
            assert!(high < 6 || screen.iter().any(|l| l.starts_with("> ")), "{wide}x{high} {key:?}: {screen:?}");
        }
    }
    s.press(Key::First, 5);
    assert_eq!(plain(&s.draw(40, 12))[2], "Look", "its part stays in sight");
    let below = |s: &mut Screen, high| plain(&s.draw(40, high)).iter().any(|l| l == "  more below");
    assert!(below(&mut s, 10) && !below(&mut s, 60));
    s.press(Key::Last, 5);
    assert!(!below(&mut s, 10));
}

#[test]
fn what_somebody_else_changed_leaves_the_person_where_they_are() {
    let mut s = Screen::new(listed(3));
    s.press(Key::Down, 5);
    let mut next = listed(3);
    next.settings.remove(0);
    next.settings[0].now = Text::new("on");
    s.renew(next);
    assert!(s.now().unwrap().word.is("contrast") && &*s.now().unwrap().now == "on");
    s.say = Text::new("Contrast is now: on.");
    s.renew(s.all.clone());
    assert!(!s.say.is_empty());
    let mut other = s.all.clone();
    other.settings[0].value = Word::new("off");
    s.renew(other);
    assert!(s.say.is_empty(), "it says what is not so any more");
    s.renew(Listed::default());
    assert!(s.now().is_none() && matches!(s.press(Key::Enter, 5), Do::Nothing));
    s.draw(80, 24);
}

#[test]
fn nothing_that_another_device_says_steers_the_terminal() {
    for bad in crate::settings::tests::HOSTILE {
        let mut s = Screen::new(crate::settings::tests::hostile(bad));
        let mut seen = String::new();
        for _ in 0..3 {
            s.press(Key::Enter, 5);
            seen += &s.draw(80, 40);
            s.press(Key::Back, 5);
        }
        s.say = Text::new(bad);
        seen += &s.draw(80, 40);
        // What stands there without the ways to draw it, which are all of this file.
        for own in [BOLD, DIM, TURNED, PLAIN, "\x1b[H", "\x1b[K", "\x1b[J", "\r\n"] {
            seen = seen.replace(own, "");
        }
        assert!(!seen.contains(crate::unseen::is_unseen) && !seen.contains(['\n', '\r']), "{seen:?}");
        assert!(s.draw(80, 40).split("\r\n").count() <= 40);
    }
}
