//! The settings as a list to walk through. Only the colours the terminal has: bold, dim, and the other way round.

use std::time::Duration;

use super::console::Console;
use super::said::{Text, Word};
use super::{parts, said, stamp, visible, Item, Listed, Whose};

/// So soon the list shows what the window, or another computer, changed.
const LOOK: Duration = Duration::from_millis(500);
const BOLD: &str = "\x1b[1m";
const DIM: &str = "\x1b[2m";
const TURNED: &str = "\x1b[7m";
const PLAIN: &str = "\x1b[0m";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Key {
    Up,
    Down,
    PageUp,
    PageDown,
    First,
    Last,
    Enter,
    Back,
    End,
    Yes,
}

/// The keys in what was typed. What is none of them does nothing.
fn keys(typed: &[u8]) -> Vec<Key> {
    let mut out = Vec::new();
    let mut at = typed;
    while let Some((first, rest)) = at.split_first() {
        at = rest;
        out.extend(match first {
            b'\r' | b'\n' | b' ' => Some(Key::Enter),
            b'k' => Some(Key::Up),
            b'j' => Some(Key::Down),
            b'y' | b'Y' => Some(Key::Yes),
            b'q' | 3 | 4 => Some(Key::End),
            0x1b => match rest.first() {
                Some(b'[' | b'O') => {
                    let len = rest[1..].iter().position(|c| (0x40..=0x7e).contains(c)).map_or(rest.len(), |n| n + 2);
                    let (key, after) = rest.split_at(len);
                    at = after;
                    match &key[1..] {
                        b"A" => Some(Key::Up),
                        b"B" => Some(Key::Down),
                        b"C" => Some(Key::Enter),
                        b"D" => Some(Key::Back),
                        b"H" | b"1~" => Some(Key::First),
                        b"F" | b"4~" => Some(Key::Last),
                        b"5~" => Some(Key::PageUp),
                        b"6~" => Some(Key::PageDown),
                        _ => None,
                    }
                }
                _ => Some(Key::Back),
            },
            _ => None,
        });
    }
    out
}

enum Do {
    Nothing,
    End,
    /// With whether the person has said yes to what was asked.
    Set(Word, Word, bool),
}

struct Screen {
    all: Listed,
    /// The setting that is chosen, and what of it while its choices are open.
    at: usize,
    open: Option<usize>,
    top: usize,
    /// What waits for a yes.
    asks: Option<(Word, Word)>,
    /// How the last change went.
    say: Text,
}

impl Screen {
    fn new(all: Listed) -> Screen {
        let mut all = all;
        // As they stand below each other.
        let order: Vec<Text> = parts(&all).into_iter().map(|(id, _)| id).collect();
        all.settings.sort_by_key(|i| order.iter().position(|p| *p == i.part));
        let say = std::mem::take(&mut all.note);
        Screen { all, at: 0, open: None, top: 0, asks: None, say }
    }

    /// The same place in what there is now.
    fn renew(&mut self, all: Listed) {
        let mut next = Screen::new(all);
        let word = self.now().map(|i| i.word.clone());
        next.at = next.all.settings.iter().position(|i| Some(&i.word) == word.as_ref()).unwrap_or(0);
        next.open = self.open.filter(|n| next.now().is_some_and(|i| *n < i.to.len()));
        next.top = self.top;
        next.asks = self.asks.take();
        // What was said of the last change is not true any more once somebody else has changed something.
        let values = |s: &Screen| s.all.settings.iter().map(|i| (i.word.clone(), i.value.clone())).collect::<Vec<_>>();
        if next.asks.is_some() || values(&next) == values(self) {
            next.say = std::mem::take(&mut self.say);
        }
        *self = next;
    }

    fn now(&self) -> Option<&Item> {
        self.all.settings.get(self.at)
    }

    fn press(&mut self, key: Key, page: usize) -> Do {
        if let Some((word, to)) = self.asks.take() {
            self.say = Text::new(if key == Key::Yes { "" } else { "Nothing was changed." });
            return if key == Key::Yes { Do::Set(word, to, true) } else { Do::Nothing };
        }
        let last = match self.open {
            Some(_) => self.now().map_or(0, |i| i.to.len()),
            None => self.all.settings.len(),
        }
        .saturating_sub(1);
        let at = self.open.unwrap_or(self.at);
        let to = match key {
            Key::Up => at.saturating_sub(1),
            Key::Down => (at + 1).min(last),
            Key::PageUp => at.saturating_sub(page),
            Key::PageDown => (at + page).min(last),
            Key::First => 0,
            Key::Last => last,
            Key::End => return Do::End,
            Key::Yes => return Do::Nothing,
            Key::Back => return if self.open.take().is_some() { Do::Nothing } else { Do::End },
            Key::Enter => return self.enter(),
        };
        if self.open.is_some() {
            self.open = Some(to);
        } else {
            self.at = to;
            self.say = Text::default();
        }
        Do::Nothing
    }

    fn enter(&mut self) -> Do {
        let Some(i) = self.now() else { return Do::Nothing };
        let (word, to, value) = (i.word.clone(), i.to.clone(), i.value.clone());
        if let Some(n) = self.open.take() {
            return Do::Set(word, to[n].0.clone(), false);
        }
        match to.len() {
            0 => self.say = Text::default(),
            // On or off: there is nothing to choose from.
            2 => return Do::Set(word, to.into_iter().map(|(w, _)| w).find(|w| *w != value).unwrap_or_default(), false),
            _ => self.open = Some(to.iter().position(|(w, _)| *w == value).unwrap_or(0)),
        }
        Do::Nothing
    }

    /// The lines of the list, and which of them is chosen.
    fn rows(&self, wide: usize) -> (Vec<String>, usize) {
        let name = self.all.settings.iter().map(|i| i.name.chars().count()).max().unwrap_or(0).min((wide * 11 / 20).max(12));
        let (mut out, mut chosen) = (Vec::new(), 0);
        let line = |mark: &str, text: String, on: bool| {
            let text = cut(&format!("{mark}{text}"), wide);
            if on { format!("{TURNED}{text}{}{PLAIN}", " ".repeat(wide.saturating_sub(text.chars().count()))) } else { text }
        };
        let mut part = &Text::default();
        for (n, i) in self.all.settings.iter().enumerate() {
            if i.part != *part {
                part = &i.part;
                if !out.is_empty() {
                    out.push(String::new());
                }
                let title = parts(&self.all).into_iter().find(|(id, _)| *id == *part).map(|(_, t)| t).unwrap_or_default();
                out.push(format!("{BOLD}{}{PLAIN}", cut(&title, wide)));
            }
            let here = n == self.at;
            let on = here && self.open.is_none();
            if on {
                chosen = out.len();
            }
            let text = format!("{:name$}  {}", cut(&i.name, name), i.now);
            out.push(line(if here { "> " } else { "  " }, text, on));
            for (n, (_, text)) in i.to.iter().enumerate().filter(|_| here && self.open.is_some()) {
                let on = self.open == Some(n);
                if on {
                    chosen = out.len();
                }
                out.push(line(if on { "    > " } else { "      " }, format!("{text}{}", if i.to[n].0 == i.value { "  (now)" } else { "" }), on));
            }
        }
        (out, chosen)
    }

    /// The whole screen, `wide` and `high`.
    fn draw(&mut self, wide: usize, high: usize) -> String {
        let (rows, chosen) = self.rows(wide);
        let room = page(high);
        // The title of its part stays in sight with the first of it.
        self.top = self.top.min(chosen.saturating_sub(1)).max((chosen + 2).saturating_sub(room).min(chosen)).min(rows.len().saturating_sub(room));
        let more = rows.len() > self.top + room;
        let mut out = vec![format!("{BOLD}{}{PLAIN}", cut(&format!("Settings of {}", self.all.device), wide)), String::new()];
        out.extend(rows.into_iter().skip(self.top).take(room));
        out.resize(room + 2, String::new());
        let say = match self.now() {
            _ if !self.say.is_empty() => self.say.to_string(),
            Some(i) if i.to.is_empty() && !i.place.is_empty() => format!("Where it is done: {}", i.place),
            Some(i) if !i.to.is_empty() => format!("tether settings {} {}", i.word, i.value),
            _ => String::new(),
        };
        out.push(if more { format!("{DIM}{}{PLAIN}", cut("  more below", wide)) } else { String::new() });
        out.push(cut(&say, wide));
        let help = if self.asks.is_some() {
            "y: yes   any other key: no"
        } else if self.open.is_some() {
            "Enter: choose   Esc: back"
        } else {
            ["Up, Down   Enter: change   q: end", "Enter: change   q: end"].into_iter().find(|t| t.len() <= wide).unwrap_or("q: end")
        };
        out.push(format!("{DIM}{}{PLAIN}", cut(help, wide)));
        out.truncate(high);
        format!("\x1b[H{}\x1b[J", out.iter().map(|l| format!("{l}\x1b[K")).collect::<Vec<_>>().join("\r\n"))
    }
}

/// The lines for the list itself: the title and the foot take the others.
fn page(high: usize) -> usize {
    high.saturating_sub(5).max(1)
}

fn cut(text: &str, wide: usize) -> String {
    if text.chars().count() <= wide {
        return text.into();
    }
    text.chars().take(wide.saturating_sub(1)).chain(['…']).collect()
}

pub(super) fn walk(whose: &Whose, console: Console) -> Result<(), String> {
    if let Some(name) = whose.on {
        console.show(&format!("\x1b[HAsking {}…\x1b[J", visible(name)));
    }
    let mut seen = stamp();
    let mut screen = Screen::new(whose.list()?);
    let mut shown = String::new();
    loop {
        let (wide, high) = console.size();
        // The console of Windows loses what stands in its last column.
        let wide = wide.saturating_sub(1).max(1);
        let next = screen.draw(wide, high);
        if next != shown {
            console.show(&next);
            shown = next;
        }
        let Ok(typed) = console.read(LOOK) else { return Ok(()) };
        for key in keys(&typed.unwrap_or_default()) {
            match screen.press(key, page(high)) {
                Do::Nothing => {}
                Do::End => return Ok(()),
                Do::Set(word, to, sure) => {
                    if whose.on.is_some() {
                        screen.say = Text::new("Asking…");
                        console.show(&screen.draw(wide, high));
                        shown.clear();
                    }
                    match whose.set(&word, &to, sure) {
                        Ok(done) if !done.ask.is_empty() => {
                            screen.say = Text::new(&format!("{} Do it?", done.ask));
                            screen.asks = Some((word, to));
                        }
                        Ok(done) => {
                            // What was confirmed, and nothing before that.
                            if let Some(i) = screen.all.settings.iter_mut().find(|i| i.word == word) {
                                i.now = done.now.clone();
                                i.value = to;
                            }
                            screen.say = Text::new(&said(&done, None));
                        }
                        Err(e) => screen.say = Text::new(&e),
                    }
                }
            }
        }
        // Another computer is only asked when the person does something.
        let now = stamp();
        if whose.on.is_none() && now != seen {
            seen = now;
            if let Ok(all) = whose.list() {
                screen.renew(all);
            }
        }
    }
}

#[cfg(test)]
mod tests;
