//! Whether an answer ends by asking for a go-ahead, as "Shall I merge it?" does. English only.
//!
//! It is read word for word and never guessed at: a question it does not know is left to its tab,
//! as before. What stands in code or in quotes is not said by Claude, and a question that Claude
//! answers itself is none.

/// The question alone, in characters. What a yes would allow may stand anywhere in the answer, so the
/// whole of it goes along, see `Asks::put_written`.
const MOST: usize = 600;
/// A question shorter than this is shown with the sentence before it: "Want me to?" says too little.
const SHORT: usize = 40;
/// So much may follow the question, in one sentence.
const AFTER: usize = 160;

enum Block {
    Prose(String),
    List(Vec<String>),
}

/// The question an answer ends with, with what belongs to it. None when it asks for no go-ahead.
pub fn go_ahead(text: &str) -> Option<String> {
    let all = blocks(text);
    let shown = match all.as_slice() {
        [.., Block::Prose(p), Block::List(items)] if p.ends_with([':', '?']) => {
            let colon = p.strip_suffix(':');
            match asks(&colon.map_or(p.clone(), |c| format!("{c}?")), "") {
                Some(q) => format!("{} {}", if colon.is_some() { q.trim_end_matches('?').to_string() + ":" } else { q }, joined(items)),
                None => list(items)?,
            }
        }
        [.., Block::List(items)] => list(items)?,
        [.., Block::Prose(before), Block::Prose(p)] => match asks(p, "") {
            Some(q) if q.chars().count() < SHORT => format!("{} {q}", last_sentence(before)),
            Some(q) => q,
            // "Shall I merge it?", and in a paragraph of its own "Or do you want to see it first?"
            None if p.to_lowercase().starts_with("or ") => asks(&format!("{before} {p}"), "")?,
            None if !p.contains('?') && sentences(&mask(p)).len() == 1 && p.chars().count() <= AFTER => format!("{} {}", asks(before, p)?, plain(p)),
            None => return None,
        },
        [.., Block::Prose(p)] => asks(p, "")?,
        _ => return None,
    };
    Some(cut(shown.trim()))
}

/// A list whose last point asks. Each point that is a question is shown.
fn list(items: &[String]) -> Option<String> {
    asks(items.last()?, "")?;
    Some(items.iter().filter(|i| i.contains('?')).map(|i| plain(i)).collect::<Vec<_>>().join(" "))
}

fn joined(items: &[String]) -> String {
    let mut out = String::new();
    for i in items {
        if !out.is_empty() {
            let goes_on = out.ends_with(" or") || out.ends_with(" and") || !out.ends_with(char::is_alphanumeric);
            out += if goes_on { " " } else { "; " };
        }
        out += &plain(i);
    }
    out
}

fn cut(s: &str) -> String {
    if s.chars().count() <= MOST {
        return s.into();
    }
    let some: String = s.chars().take(MOST - 2).collect();
    format!("{} …", some.rsplit_once(' ').map_or(some.as_str(), |(a, _)| a))
}

/// Without the signs of Markdown that only make letters fat or square.
fn plain(s: &str) -> String {
    s.replace("**", "").replace("__", "").replace('`', "")
}

// ---------------------------------------------------------------- what is prose

fn point(line: &str) -> Option<&str> {
    let rest = ["- ", "* ", "+ ", "• "].iter().find_map(|m| line.strip_prefix(m));
    rest.or_else(|| {
        let digits = line.bytes().take_while(u8::is_ascii_digit).count();
        let rest = line[digits..].strip_prefix(['.', ')'])?.strip_prefix(' ')?;
        (1..=3).contains(&digits).then_some(rest)
    })
    .map(str::trim)
}

/// Paragraphs and lists. Code, quotes, tables and headings are left out.
fn blocks(text: &str) -> Vec<Block> {
    let mut all: Vec<Block> = Vec::new();
    let mut code = None;
    // Whether the next line goes on with the last block; blank lines alone do not end a list.
    let (mut on, mut same_list) = (false, false);
    for line in text.lines() {
        let t = line.trim();
        if let Some(fence) = code {
            if t.starts_with(fence) {
                code = None;
            }
            continue;
        }
        code = ["```", "~~~"].into_iter().find(|f| t.starts_with(f));
        let rule = t.len() >= 3 && t.bytes().all(|b| matches!(b, b'-' | b'*' | b'_' | b'='));
        let heading = t.starts_with('#') && t.trim_start_matches('#').starts_with(' ');
        if code.is_some() || rule || heading || t.starts_with(['>', '|']) {
            (on, same_list) = (false, false);
        } else if t.is_empty() {
            on = false;
        } else if let Some(p) = point(t) {
            match all.last_mut() {
                Some(Block::List(items)) if same_list => items.push(p.into()),
                _ => all.push(Block::List(vec![p.into()])),
            }
            (on, same_list) = (true, true);
        } else {
            let goes_on = on || (same_list && line.starts_with("  "));
            match all.last_mut() {
                Some(Block::Prose(p)) if goes_on => *p += &format!(" {t}"),
                Some(Block::List(items)) if goes_on => {
                    if let Some(i) = items.last_mut() {
                        *i += &format!(" {t}");
                    }
                }
                _ => {
                    all.push(Block::Prose(t.into()));
                    same_list = false;
                }
            }
            on = true;
        }
    }
    all
}

/// The same characters, with an `x` for each one in code or in quotes.
fn mask(s: &str) -> Vec<char> {
    let c: Vec<char> = s.chars().collect();
    let mut out = c.clone();
    let mut i = 0;
    while i < c.len() {
        let starts = i == 0 || !c[i - 1].is_alphanumeric();
        let end = match c[i] {
            '`' | '"' => Some(c[i]),
            '“' => Some('”'),
            '‘' => Some('’'),
            '\'' if starts => Some('\''),
            _ => None,
        };
        // An apostrophe inside a word closes nothing.
        let closes = |j: &usize| Some(c[*j]) == end && (!matches!(c[*j], '\'' | '’') || c.get(j + 1).is_none_or(|n| !n.is_alphanumeric()));
        if let Some(j) = end.and_then(|_| (i + 1..c.len()).find(closes)) {
            out[i + 1..j].fill('x');
            i = j;
        }
        i += 1;
    }
    out
}

/// Where each sentence starts and ends.
fn sentences(c: &[char]) -> Vec<(usize, usize)> {
    let mut all = Vec::new();
    let (mut from, mut i) = (0, 0);
    while i < c.len() {
        let mut j = i + 1;
        if matches!(c[i], '.' | '?' | '!' | '…') {
            while j < c.len() && matches!(c[j], '.' | '?' | '!' | ')' | ']' | '"' | '”' | '\'' | '’' | '*' | '_' | '`') {
                j += 1;
            }
            let next = c[j..].iter().find(|n| !n.is_whitespace());
            // "e.g. this" goes on.
            let goes_on = c[i] != '?' && next.is_some_and(|n| n.is_lowercase());
            if (j == c.len() || c[j].is_whitespace()) && !goes_on {
                all.push((from, j));
                from = j;
            }
        }
        i = j;
    }
    if c[from..].iter().any(|c| c.is_alphanumeric()) {
        all.push((from, c.len()));
    }
    all
}

fn last_sentence(s: &str) -> String {
    let (masked, c) = (mask(s), s.chars().collect::<Vec<_>>());
    sentences(&masked).last().map(|(a, b)| plain(c[*a..*b].iter().collect::<String>().trim())).unwrap_or_default()
}

// ---------------------------------------------------------------- what is asked

/// The question of a paragraph, with what is said after it, and before it when it is short.
/// `next`: the paragraph that follows.
fn asks(paragraph: &str, next: &str) -> Option<String> {
    let (masked, c) = (mask(paragraph), paragraph.chars().collect::<Vec<_>>());
    let all = sentences(&masked);
    let asked = |(a, b): &(usize, usize)| masked[*a..*b].iter().rev().take_while(|c| !c.is_alphanumeric()).any(|c| *c == '?');
    let last = all.iter().rposition(asked)?;
    // "Shall I merge it? Or do you want to see it first?": questions in a row are one.
    let first = (0..last).rev().take_while(|i| asked(&all[*i])).last().unwrap_or(last);
    let (from, to) = (all[first].0, all[last].1);
    let after: Vec<char> = match (&all[last + 1..], next.is_empty()) {
        ([], _) => mask(next),
        ([(a, b)], true) if b - a <= AFTER => masked[*a..*b].to_vec(),
        _ => return None,
    };
    if answers_itself(&after) || !all[first..=last].iter().any(|(a, b)| is_go_ahead(&masked[*a..*b])) {
        return None;
    }
    let short = c[from..to].iter().collect::<String>().trim().chars().count() < SHORT;
    let from = if short && first > 0 { all[first - 1].0 } else { from };
    Some(plain(c[from..].iter().collect::<String>().trim()))
}

/// "Should I use a map? No, a list is enough."
fn answers_itself(after: &[char]) -> bool {
    let text = after.iter().collect::<String>().replace('’', "'").to_lowercase();
    let text = text.trim();
    let alone = ["no", "yes", "nope", "not really", "probably not", "of course", "a list"].iter().any(|w| text.strip_prefix(w).is_some_and(|r| r.is_empty() || r.starts_with([',', '.', ';', ':', '!'])));
    alone || ["because ", "i did", "i kept ", "i chose ", "i decided ", "i went ", "i left ", "in the end ", "turns out "].iter().any(|w| text.starts_with(w))
}

/// Said in passing: without them the words are easier to compare.
const PASSING: &[&str] = &["also", "still", "just", "now", "then", "instead", "first", "please", "maybe", "perhaps", "already", "really"];
/// Before the question itself.
const LEAD: &[&str] = &["so", "and", "or", "but", "otherwise", "next", "finally", "alternatively", "meanwhile", "great", "perfect", "alright", "well", "hey"];

fn words(clause: &[char]) -> Vec<String> {
    let text = clause.iter().collect::<String>().replace('’', "'").to_lowercase();
    let mut w: Vec<String> = text.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_string()).filter(|w| !w.is_empty() && !PASSING.contains(&w.as_str())).collect();
    let mut skip = 0;
    while skip + 1 < w.len() && (LEAD.contains(&w[skip].as_str()) || (matches!(w[skip].as_str(), "ok" | "okay") && !matches!(w[skip + 1].as_str(), "to" | "for" | "if" | "with"))) {
        skip += 1;
    }
    w.drain(..skip);
    w
}

fn is_go_ahead(sentence: &[char]) -> bool {
    let whole = words(sentence).join(" ");
    let no = ["anything else", "something else", "any questions", "any other questions", "any other question", "else i can"];
    if no.iter().any(|n| whole.contains(n)) {
        return false;
    }
    let mut told = false;
    sentence.split(|c| matches!(c, ',' | ';' | ':' | '–' | '—' | '(')).any(|clause| {
        let w = words(clause);
        let w: Vec<&str> = w.iter().map(String::as_str).collect();
        // "I asked myself: should I ...?"
        let told_before = told;
        told |= w.iter().any(|w| ["asked", "wondered", "asks", "said", "says", "wondering"].contains(w));
        !told_before && (offers(&w) || agrees(&w) || later(&w))
    })
}

/// "If that looks right shall I start": the question comes after a condition, without a comma.
fn later(w: &[&str]) -> bool {
    matches!(w.first(), Some(&("if" | "once" | "before" | "after" | "since" | "as" | "given" | "while"))) && (2..w.len()).any(|i| offers(&w[i..]))
}

/// "Shall I ...", "Want me to ...", "Would you like me to ...".
fn offers(w: &[&str]) -> bool {
    // To help is no step that waits for a yes.
    let real = |rest: &[&str]| !matches!(rest, ["help" | "assist" | "clarify", ..] | ["do", "for", "you", ..] | ["get" | "bring", "you", ..] | ["be", "of", ..]);
    match w {
        ["should", "i" | "we", "have" | "care" | "worry" | "know" | "be", ..] => false,
        ["shall" | "should" | "may" | "can" | "could" | "might", "i" | "we", rest @ ..] => real(rest),
        ["do" | "would" | "did", "you", rest @ ..] => match rest {
            ["want" | "like" | "need" | "prefer", "me" | "us", "to", rest @ ..] => real(rest),
            ["prefer" | "rather", "i" | "we", ..] | ["prefer" | "rather", "that", "i" | "we", ..] => true,
            ["want" | "like", "to", "proceed" | "continue" | "go" | "move", ..] => true,
            _ => false,
        },
        ["want" | "like" | "need", "me" | "us", "to", rest @ ..] => real(rest),
        _ => false,
    }
}

/// "Is it OK if I ...", "OK to ...", "Mind if I ...", "Sound good?".
fn agrees(w: &[&str]) -> bool {
    let fine = |w: &str| matches!(w, "ok" | "okay" | "alright" | "fine" | "good" | "safe" | "acceptable");
    let me = |rest: &[&str]| matches!(rest, ["to", ..] | ["if" | "that", "i" | "we", ..] | ["for", "me" | "us", ..] | ["with", "me" | "us", ..]);
    match w {
        ["is", "it" | "that" | "this", f, rest @ ..] if fine(f) => rest.is_empty() || me(rest) || matches!(rest, ["with" | "for", "you"]),
        ["are", "you", f, rest @ ..] if fine(f) || matches!(*f, "happy" | "comfortable") => me(rest),
        ["do" | "would", "you", "mind", "if", "i" | "we", ..] | ["mind", "if", "i" | "we", ..] => true,
        ["do", "i" | "we", "have", "your", ..] => true,
        ["do", "you", "approve" | "agree" | "confirm", ..] | ["can" | "could", "you", "confirm", ..] => true,
        ["any", "objection" | "objections"] | ["any", "objection" | "objections", "if" | "to", ..] | ["objections"] => true,
        ["permission", "to", ..] | ["go", "ahead", ..] | ["proceed", ..] | ["continue", "with", ..] | ["continue"] | ["approve" | "approved" | "confirm"] => true,
        ["sound" | "sounds", "good" | "right" | "ok" | "okay"] | ["does", "that" | "this" | "it", "sound", "good" | "right" | "ok" | "okay", ..] => true,
        ["ready", "to" | "for", ..] => true,
        [f, rest @ ..] if fine(f) => me(rest),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::go_ahead;

    #[test]
    fn a_question_for_a_go_ahead_is_found() {
        for text in [
            "All tests pass. Shall I merge it?",
            "Want me to push this to main?",
            "Should I go ahead and delete the old table?",
            "May I run the migration on production?",
            "I can also fix the second bug. Want me to?",
            "Would you like me to open a pull request?",
            "Would you also like me to update the docs?",
            "Is it OK if I restart the server?",
            "Is that okay?",
            "Is it fine to drop the column?",
            "OK to deploy?",
            "Okay if I force-push?",
            "OK, shall I start?",
            "Ok so should I do it now?",
            "Good to go?",
            "Ready to merge?",
            "Safe for me to delete the branch?",
            "Do you want me to continue with step 3, or stop here?",
            "Do you still want me to rename it?",
            "If that looks right, shall I start?",
            "If that looks right shall I start?",
            "Once the build is green, do you want me to release it?",
            "**Shall I proceed?**",
            "_Shall I proceed?_",
            "**Next step:** shall I proceed?",
            "Should I:\n- merge now, or\n- wait for review?",
            "Would you like me to:\n\n1. Merge it\n2. Leave it open",
            "Shall I go on with one of these?\n\n- the parser\n- the tests",
            "Shall I release it? It takes about ten minutes.",
            "Shall I release it?\n\nIt takes about ten minutes.",
            "Shall I merge it? No rush.",
            "Shall I merge it? I have tested it on staging.",
            "Do I have your go-ahead?",
            "Mind if I remove the unused files?",
            "Would you mind if I split this file?",
            "That is the plan. Sound good?",
            "That is the plan. Does that sound good?",
            "Before I touch the database: may I take a backup first?",
            "The migration is ready — should I run it?",
            "The migration is ready (should I run it?)",
            "Done.\n\nShall I run this?\n\n```sh\nmake release\n```",
            "Here is the text:\n\n> Dear all\n\nCan I send it?",
            "Two things are left:\n1. The changelog is empty.\n2. Shall I tag the release?",
            "- Shall I merge it?\n- Shall I delete the branch?",
            "Can I delete `old.rs`?",
            "Shall I rename \"foo\" to \"bar\"?",
            "Shall I rename it to 'bar?'?",
            "The button doesn't work on Safari. Should I fix that too?",
            "I didn’t touch the config. Do you want me to?",
            "Are you okay with me changing the schema?",
            "Are you happy for me to continue?",
            "Any objections if I squash the commits?",
            "Any objections?",
            "Proceed?",
            "Go ahead?",
            "Go ahead with the merge?",
            "Do you approve?",
            "Could you confirm that I may delete it?",
            "Do you want to proceed?",
            "Would you like to continue with the next step?",
            "Would you prefer that I keep both?",
            "Should we ship it today?",
            "Shall I bump v1.2 to v1.3, e.g. for the new flag?",
            "SHALL I MERGE IT?",
            "Want me to open the link https://example.com/?a=b and check?",
            "So: want me to?",
            "All green. Shall I merge it now? Or do you want to look at it first?",
            "Shall I merge it? Or would you like to review it first?",
            "Shall I merge it? What do you think?",
            "Which name do you like? And shall I rename it everywhere?",
            "Shall I merge it now?\n\nOr do you want to look at it first?",
        ] {
            assert!(go_ahead(text).is_some(), "missed: {text}");
        }
    }

    #[test]
    fn anything_else_is_left_alone() {
        for text in [
            "",
            "   \n\n",
            "?",
            "Done.",
            "Done. Let me know if you want anything else.",
            "Is there anything else I can help with?",
            "Is there anything else you want me to do?",
            "Want me to do anything else?",
            "How can I help?",
            "What can I do for you?",
            "Can I help with something else?",
            "Can I help you with the tests?",
            "Any questions?",
            "What should I name it?",
            "Which one should I use?",
            "When should I merge it?",
            "Where should I put the file?",
            "How should I proceed?",
            "Do you want to use Postgres or SQLite?",
            "Would this work for you?",
            "Could you paste the log?",
            "Can you tell me which port it uses?",
            "Did it work?",
            "Does it still crash?",
            "Why should I care about this? Because the cache is shared.",
            "Should I have used a map? A list is enough.",
            "Should I use a map? No, a list is enough.",
            "Should I use a map? No.",
            "Can I use it offline? Yes, since version 2.",
            "Should I worry about this? The tests say so.",
            "I asked myself: should I use a map? A list was enough, so I kept it. The change is in, and all tests pass.",
            "I wondered: should I use a map? A list was enough.",
            "Should I use a map?\n\nI kept the list.",
            "Shall I merge it? It is green. It is reviewed.",
            "Shall I merge it?\n\nI looked further and found that it is merged. Nothing is left to do.",
            "Shall I merge it?\n\nIt is merged.\n\nAll is done.",
            "The button now says \"Shall I continue?\".",
            "The button now says “Shall I continue?”",
            "The dialog asks 'Shall I continue?'",
            "It prints `Shall I continue?`",
            "The dialog asks: shall I continue?",
            "Done:\n```js\n// should I retry?\n```",
            "Done:\n```js\n// should I retry?",
            "> Shall I merge?\n\nYou wrote this earlier; it is merged.",
            "> Shall I merge?",
            "| Question | Answer |\n|---|---|\n| Shall I? | no |",
            "## Shall I merge?\n\nThis part of the guide says when to.",
            "You asked whether I should merge. I did.",
            "You asked if I can merge it. I did.",
            "I'll merge it when CI is green.",
            "I can merge it if you want me to.",
            "Tell me if I should merge it.",
            "Say the word and I start.",
            "Changes:\n- the parser\n- the tests",
            "FAQ:\n- Can I use it offline?\n- It works on every system.",
            "The test covers what happens when we ask should I stay or go.",
            "What do you think?",
            "Which of these do you prefer?\n- A\n- B",
            "How does that sound?",
            "Why is it slow?\n\nThe index was missing.",
            "Shall we say that the retry is what makes it slow. It is.",
            "Kan jeg slette den?",
            "Did it work? Does it still crash?",
            "What is slow? Is it the index? Or the network?",
            "I asked myself: should I use a map? Or a list?",
            "Shall I merge it? I did. Any questions?",
            "It is merged.\n\nOr do you want to look at it first?",
        ] {
            assert_eq!(go_ahead(text), None, "a false alarm: {text}");
        }
    }

    #[test]
    fn what_is_shown_can_be_understood() {
        let is = |text: &str, want: &str| assert_eq!(go_ahead(text).as_deref(), Some(want));
        is("I looked at it.\n\nThe second bug is in `parse.rs`. **Want me to?**", "The second bug is in parse.rs. Want me to?");
        is("The build is green.\n\nShall I merge it?", "The build is green. Shall I merge it?");
        is("The build is green. Shall I merge the branch into main and delete it afterwards?", "Shall I merge the branch into main and delete it afterwards?");
        // What a yes would mean stands after it as well.
        is("Shall I delete the old table with its rows? This cannot be undone.", "Shall I delete the old table with its rows? This cannot be undone.");
        is("Shall I delete the old table with its rows?\n\nThis cannot be undone.", "Shall I delete the old table with its rows? This cannot be undone.");
        is("Should I:\n- merge now, or\n- wait for review?", "Should I: merge now, or wait for review?");
        is("Would you like me to:\n1. Merge it\n2. Leave it open", "Would you like me to: Merge it; Leave it open");
        is("All green. Shall I merge it now? Or do you want to look at it first?", "Shall I merge it now? Or do you want to look at it first?");
        is("All green. Shall I merge it?\n\nOr wait?", "All green. Shall I merge it? Or wait?");
        is("- Shall I merge it?\n- It is green.\n- Shall I delete the branch?", "Shall I merge it? Shall I delete the branch?");
        is("Can I run `rm -r build` and `my_script`, too?", "Can I run rm -r build and my_script, too?");
        let long = go_ahead(&format!("Shall I {}?", "do this and ".repeat(200))).unwrap();
        assert!(long.chars().count() <= super::MOST && long.ends_with(" …"));
        // Letters of more than one byte, everywhere.
        is("Blåbær – 日本語. Shall I translate “日本?” → ‘x’?", "Blåbær – 日本語. Shall I translate “日本?” → ‘x’?");
    }
}
