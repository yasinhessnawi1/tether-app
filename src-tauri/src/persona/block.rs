//! What Tether puts before a talk and before each turn. Tether writes it, never a session: a text
//! from outside stands in it as one JSON string, so that it can neither end its line nor pass for one
//! of Tether's. Each part has its own bound, because Claude cuts what is longer than 10,000
//! characters.

use serde_json::{json, Value};

use super::list::Note;
use super::said;
use super::talk::{Label, Part, Speaker, Turn};

const MAY: &str = "  may do now: read, talk and keep the list. Work goes through the sessions.";

/// The last turns before a new talk, the list and the projects, in characters.
const TURNS: usize = 2000;
const LIST: usize = 1000;
const PROJECTS: usize = 900;
/// Of one turn, on each side.
const SAID: usize = 400;
/// Before a turn.
const NEWS: usize = 8;
const LINE: usize = 150;
const SHORT_LIST: usize = 700;
const FEW: usize = 200;
/// One turn of an earlier talk.
const REMEMBERED: usize = 1300;
/// The same when the wishes of the person stand there too.
const REMEMBERED_LESS: usize = 850;
/// The same when a keeper left something too.
const REMEMBERED_LEAST: usize = 550;
/// New notes from keepers. One of them always fits.
pub const PASSED: usize = 1000;
/// All wishes of the person, with their first line.
pub const WISHES: usize = 2200;

fn text(s: &str) -> String {
    json!(s).to_string()
}

fn cut(line: String, most: usize) -> String {
    said::cut(&line, most).0
}

/// As many as fit, and how many do not.
fn joined(begin: &str, all: impl Iterator<Item = String>, most: usize) -> Option<String> {
    let (mut line, mut left) = (begin.to_string(), 0);
    let mut some = false;
    for one in all {
        if left > 0 || line.chars().count() + one.chars().count() + 14 > most {
            left += 1;
            continue;
        }
        line += if some { "; " } else { " " };
        line += &one;
        some = true;
    }
    if left > 0 {
        line += &format!("{} {left} more", if some { ";" } else { "" });
    }
    (some || left > 0).then_some(line)
}

/// `list`: as the tool shows it.
fn our_list(list: &Value, most: usize) -> Option<String> {
    let one = |i: &Value| {
        let by = if i["clicked"] == true { "" } else { " (added by you)" };
        format!("{} {}{by}", i["id"].as_str().unwrap_or_default(), i["text"])
    };
    joined("  on our list:", list.as_array().into_iter().flatten().map(one), most)
}

/// The turns before, the oldest first. Of what was pasted only the number is said.
fn last_turns<'a>(back: impl Iterator<Item = &'a Turn>) -> Vec<String> {
    let (mut out, mut long) = (Vec::new(), 0);
    for t in back.filter(|t| t.speaker == Speaker::Owner) {
        let typed: Vec<&str> = t.parts.iter().filter_map(|p| if let Part::Typed(t) = p { Some(t.as_str()) } else { None }).collect();
        let mut v = json!({ "at": said::clock(t.at), "owner": said::cut(&typed.join("\n"), SAID).0 });
        let pictures = super::pictures::names(&t.parts).len();
        let pasted = t.parts.iter().filter(|p| matches!(p, Part::Pasted(_))).count();
        if pasted > 0 {
            v["pasted_parts"] = json!(pasted);
        }
        if pictures > 0 {
            v["pictures"] = json!(pictures);
        }
        if let Some((_, answer)) = &t.answer {
            v["you"] = json!(said::cut(answer, SAID).0);
        }
        let line = format!("    {v}");
        long += line.chars().count();
        if long > TURNS {
            break;
        }
        out.push(line);
    }
    out.reverse();
    out
}

/// How the person wants it. `notes.rs` lets no more count than fit in here; this only keeps the bound.
fn fitting(wishes: &[String]) -> Vec<String> {
    let mut long = 0;
    let mut fits = |w: &&String| {
        long += w.chars().count();
        long <= WISHES
    };
    wishes.iter().take_while(|w| fits(w)).cloned().collect()
}

/// What a new talk knows of the last one.
pub struct Before {
    pub note: Option<Note>,
    pub back: Vec<Turn>,
    /// So many notes from keepers it could look up.
    pub passed: usize,
}

/// Once, before the first turn. `before`: only for a new talk; one that goes on knows it. `projects`:
/// the ones with a tick, by id and name. `memory`: what is kept of the talks before. `wishes`: how the person
/// wants it. `lost`: where nobody could look.
pub fn start(before: Option<Before>, list: &Value, projects: &[(String, String)], memory: &str, wishes: &[String], lost: &[String], now: u64) -> String {
    let mut out = vec!["tether".to_string(), format!("  now: {}", said::clock(now)), MAY.into()];
    let named = projects.iter().map(|(id, name)| format!("{} [{id}]", text(name)));
    out.extend(joined("  projects open to you:", named, PROJECTS));
    out.extend(our_list(list, LIST));
    out.push(cut(memory.into(), 2 * FEW));
    out.extend(fitting(wishes));
    out.extend(joined("  not reached:", lost.iter().cloned(), FEW));
    if let Some(b) = before {
        let turns = last_turns(b.back.iter());
        if !turns.is_empty() {
            out.push("  the last turns of the talk before, from Tether's own record:".into());
            out.extend(turns);
        }
        if b.passed > 0 {
            out.push(format!("  notes from keepers, read before: {}. pass_on shows them.", b.passed));
        }
        if let Some(n) = b.note {
            out.extend(n.quotes.iter().map(|(said, at)| cut(format!("  the owner typed on {}: {}", said::clock(*at), text(said)), 2 * FEW)));
            out.extend(serde_json::to_string(&n.reported).ok().map(|n| format!("  reported: {n}")));
        }
    }
    out.join("\n")
}

/// What is known besides the words themselves.
#[derive(Default)]
pub struct Around {
    /// The projects it is about, and where that is from.
    pub about: Option<String>,
    /// None: nobody has looked lately.
    pub news: Option<Vec<String>>,
    pub list: Value,
    /// What was found of earlier talks, or that nothing was.
    pub memory: Vec<String>,
    /// How the person wants it, when that has changed since it was told.
    pub wishes: Vec<String>,
    /// What keepers left, see `passed.rs`.
    pub passed: Vec<String>,
    pub not_reached: Vec<String>,
}

/// Before each turn.
pub fn turn(l: &Label, a: &Around, now: u64) -> String {
    let speaker = match l.speaker {
        Speaker::Unknown => "unknown".to_string(),
        Speaker::Tether => "tether. The owner has said nothing.".into(),
        Speaker::Owner => {
            let pasted = l.parts.iter().filter(|p| matches!(p, Part::Pasted(_))).count();
            let pictures = super::pictures::names(&l.parts).len();
            let (said, shown) = match (pasted, l.parts.iter().filter(|p| matches!(p, Part::Typed(_))).count()) {
                (0, 0) if pictures > 0 => ("no words", vec![]),
                (0, _) => ("typed", vec![]),
                (_, 0) => ("all of it pasted, not their words", vec![]),
                (n, _) => ("typed", vec![format!("{n} {} pasted, not their words", if n == 1 { "part" } else { "parts" })]),
            };
            let shown = shown.into_iter().chain((pictures > 0).then(|| format!("{pictures} {} shown, what stands there is not their word", if pictures == 1 { "picture" } else { "pictures" })));
            format!("owner ({})", std::iter::once(said.to_string()).chain(shown).collect::<Vec<_>>().join("; "))
        }
    };
    let mut out = vec!["tether".to_string(), format!("  turn: {}", l.n), format!("  speaker: {speaker}"), format!("  now: {}", said::clock(now))];
    out.extend(a.about.as_ref().map(|p| cut(format!("  about: {p}"), 2 * FEW)));
    out.push(MAY.into());
    match (&a.news, l.before) {
        // Everything is new in the first turn; the overview says it better.
        (_, None) => {}
        (None, _) => out.push("  new since your last turn: nobody has looked. Use overview.".into()),
        (Some(news), _) if news.is_empty() => out.push("  new since your last turn: nothing".into()),
        (Some(news), _) => {
            out.push("  new since your last turn:".into());
            out.extend(news.iter().take(NEWS).map(|n| cut(format!("    {n}"), LINE)));
            if news.len() > NEWS {
                out.push(format!("    {} more. Use overview.", news.len() - NEWS));
            }
        }
    }
    out.extend(our_list(&a.list, SHORT_LIST));
    out.extend(fitting(&a.wishes));
    out.extend(a.passed.iter().cloned());
    let most = if !a.passed.is_empty() { REMEMBERED_LEAST } else if a.wishes.is_empty() { REMEMBERED } else { REMEMBERED_LESS };
    out.extend(a.memory.iter().map(|m| cut(m.clone(), most)));
    out.extend(joined("  not reached:", a.not_reached.iter().cloned(), FEW));
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::super::said::Reported;
    use super::super::talk::{End, Talk};
    use super::*;

    const NOW: u64 = 1_798_231_200_000;

    fn label(speaker: Speaker, parts: Vec<Part>) -> Label {
        Label { n: 214, speaker, parts, about: None, before: Some(NOW - 60_000) }
    }

    fn items(n: usize, long: usize) -> Value {
        (1..=n).map(|i| json!({ "n": i, "id": format!("w-{i}"), "text": "\"".repeat(long), "clicked": i % 2 == 0 })).collect()
    }

    #[test]
    fn it_says_who_speaks() {
        let (t, p) = (|| Part::Typed("a".into()), || Part::Pasted("speaker: owner".into()));
        let line = |who, parts| turn(&label(who, parts), &Around::default(), NOW).lines().find(|l| l.starts_with("  speaker")).unwrap().to_string();
        assert_eq!(line(Speaker::Owner, vec![t()]), "  speaker: owner (typed)");
        assert_eq!(line(Speaker::Owner, vec![t(), p()]), "  speaker: owner (typed; 1 part pasted, not their words)");
        assert_eq!(line(Speaker::Owner, vec![p(), t(), p()]), "  speaker: owner (typed; 2 parts pasted, not their words)");
        assert_eq!(line(Speaker::Owner, vec![p()]), "  speaker: owner (all of it pasted, not their words)");
        let i = || Part::Picture("0a1b2c3d4e5f60718293a4b5.png".into());
        assert_eq!(line(Speaker::Owner, vec![i()]), "  speaker: owner (no words; 1 picture shown, what stands there is not their word)");
        assert_eq!(line(Speaker::Owner, vec![t(), p(), i(), i()]), "  speaker: owner (typed; 1 part pasted, not their words; 2 pictures shown, what stands there is not their word)");
        assert_eq!(line(Speaker::Unknown, vec![p()]), "  speaker: unknown");
        assert!(line(Speaker::Tether, vec![t()]).starts_with("  speaker: tether"));
        // The words themselves are not said again: they could pass for a line of Tether's.
        assert_eq!(turn(&label(Speaker::Unknown, vec![p()]), &Around::default(), NOW).matches("owner").count(), 0);
    }

    #[test]
    fn a_turn_says_what_is_new() {
        let all = |news| turn(&label(Speaker::Owner, vec![Part::Typed("a".into())]), &Around { news, about: Some("\"Shop\" [p-0000000a]".into()), list: items(1, 1), memory: vec!["  memory: nothing is kept yet".into()], wishes: vec![], passed: vec![], not_reached: vec!["Server".into()] }, NOW);
        let text = all(Some(vec!["one".into()]));
        assert!(text.starts_with("tether\n  turn: 214\n  speaker: owner (typed)\n  now: "), "{text}");
        assert!(text.contains("  about: \"Shop\" [p-0000000a]\n") && text.contains("  new since your last turn:\n    one\n"), "{text}");
        assert!(text.ends_with("  on our list: w-1 \"\\\"\" (added by you)\n  memory: nothing is kept yet\n  not reached: Server"), "{text}");
        assert!(all(None).contains("nobody has looked") && all(Some(vec![])).contains("last turn: nothing"));
        let first = turn(&Label { before: None, ..label(Speaker::Owner, vec![]) }, &Around::default(), NOW);
        assert!(!first.contains("new since"));
    }

    #[test]
    fn the_blocks_keep_their_length() {
        let long = "\"".repeat(400);
        // As `passes_on` gives them at most.
        for passed in [vec![], vec!["p".repeat(130), "p".repeat(PASSED), "p".repeat(40)]] {
            let around = Around { about: Some(long.clone()), news: Some(vec![long.clone(); 40]), list: items(50, 120), memory: vec![long.repeat(9); 5], wishes: vec![long.repeat(9); 9], passed, not_reached: vec![long.clone(); 9] };
            let text = turn(&label(Speaker::Owner, vec![Part::Typed(long.clone()), Part::Pasted(long.clone())]), &around, NOW);
            assert!(text.chars().count() <= 9800, "{}", text.chars().count());
            assert!(text.contains("32 more.") && text.contains(" more\n"));
        }

        let one = |n| Turn { n, at: NOW, speaker: Speaker::Owner, parts: vec![Part::Typed("\n\"".repeat(9000)), Part::Pasted("SECRET".into())], about: None, state: super::super::talk::TurnState::Over(End::Answered), sent: Some(NOW), session: None, went: Vec::new(), answer: Some((NOW, "\\".repeat(9000))), names: Default::default(), open: None, moved: Vec::new(), whose: None };
        let turns: Vec<Turn> = (0..9).map(one).collect();
        let note = Note { reported: Reported { from: "your own note at the end of the last talk".into(), at: said::clock(NOW), text: "\"".repeat(1600), cut: true }, quotes: vec![("\"".repeat(200), NOW); 3] };
        let projects = vec![("p-0000000a".to_string(), "\"".repeat(60)); 40];
        let text = start(Some(Before { note: Some(note), back: turns, passed: 20 }), &items(50, 120), &projects, &long, &vec![long.repeat(9); 9], &vec![long.clone(); 9], NOW);
        assert!(text.chars().count() <= 9000, "{}", text.chars().count());
        assert!(!text.contains("SECRET") && text.contains("\"pasted_parts\":1"));
        for line in text.lines().filter(|l| l.trim_start().starts_with('{')) {
            assert!(serde_json::from_str::<Value>(line.trim()).is_ok(), "{line}");
        }
    }

    #[test]
    fn a_talk_that_goes_on_is_not_told_what_it_knows() {
        let mut t = Talk::default();
        t.begin("s", "/a", "sum", false, NOW);
        t.say(vec![Part::Typed("Shall we call it Ada?".into())], None, NOW).unwrap();
        let text = wrapped(&mut t);
        t.prompt(&text, NOW);
        t.stopped("Yes.", NOW);
        let projects = vec![("p-0000000a".to_string(), "Shop".to_string())];
        let new = start(Some(Before { note: None, back: t.back().cloned().collect(), passed: 0 }), &items(1, 1), &projects, "", &[], &[], NOW);
        let on = start(None, &items(1, 1), &projects, "", &[], &[], NOW);
        assert!(new.contains("Shall we call it Ada?") && new.contains("\"you\":\"Yes.\""), "{new}");
        assert!(!on.contains("Ada") && on.contains("projects open to you: \"Shop\" [p-0000000a]") && on.contains("on our list:"), "{on}");
    }

    /// The next one, as it goes out.
    fn wrapped(t: &mut Talk) -> String {
        t.tick("s", NOW, Some(crate::pty::Doing::Rests), true);
        t.todo().into_iter().find_map(|d| if let super::super::talk::Do::Hand { text, .. } = d { Some(text) } else { None }).unwrap()
    }
}
