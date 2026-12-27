//! A command line, taken apart into its simple commands. It goes over the text once and calls nothing
//! again for what stands inside, so no text can make it run out of room. It knows what a shell does with
//! quotes, substitutions and texts that stand below a command, and says so when it does not know.

/// Longer than anything that is typed to do one thing.
pub const LONG: usize = 64 * 1024;
/// Deeper than anybody writes.
const DEEP: usize = 32;

/// Stands in the text of a word for what only the shell knows.
pub const OPEN: char = '\u{1}';

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Word {
    pub text: String,
    /// Something in it is known only once the shell runs it: a variable, a pattern, what another command says.
    pub open: bool,
    /// Not only what another command in the same line says: a variable, a home folder, several words in one.
    pub var: bool,
    /// A pattern for names of files.
    pub glob: bool,
    /// All or a part of it stood in quotes.
    pub quoted: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cmd {
    pub words: Vec<Word>,
    /// What it reads as its input, where that stands in the line: a text below it.
    pub text: String,
    /// It reads a file.
    pub from: Option<Word>,
    /// The files it writes.
    pub to: Vec<Word>,
    /// What stands before it goes into it.
    pub piped: bool,
}

impl Cmd {
    pub fn is_empty(&self) -> bool {
        self.words.is_empty() && self.text.is_empty() && self.to.is_empty()
    }
}

#[derive(Clone, Copy, PartialEq)]
enum End {
    /// `$(`, `(`, `<(`
    Paren,
    Tick,
    All,
}

/// One that is being read, and what it stands in.
struct Open {
    end: End,
    cmd: Cmd,
    word: Option<Word>,
    double: bool,
    /// The next word is no argument.
    to: Option<To>,
}

#[derive(Clone, Copy, PartialEq)]
enum To {
    /// Where it writes.
    Out,
    In,
    /// The word that ends the text below. `true`: tabs before it do not count.
    Below(bool),
    /// `<<<`
    Text,
}

impl Open {
    fn new(end: End) -> Open {
        Open { end, cmd: Cmd::default(), word: None, double: false, to: None }
    }

    fn word(&mut self) -> &mut Word {
        self.word.get_or_insert_default()
    }

    /// `var`: more than what another command in the line says.
    fn opens(&mut self, var: bool) {
        let w = self.word();
        w.text.push(OPEN);
        w.open = true;
        w.var |= var;
    }
}

/// Texts that are still to come, below the line.
struct Below {
    end: String,
    tabs: bool,
    /// Nothing in it is run.
    plain: bool,
    /// The command that gets it, by its number, and `usize::MAX` for one that is still being read.
    of: usize,
    depth: usize,
}

/// None: nobody can say for certain what it runs.
pub fn read(text: &str) -> Option<Vec<Cmd>> {
    if text.len() > LONG {
        return None;
    }
    let c: Vec<char> = text.chars().collect();
    let mut i = 0;
    let mut out: Vec<Cmd> = Vec::new();
    let mut open = vec![Open::new(End::All)];
    let mut below: Vec<Below> = Vec::new();
    let at = |i: usize| c.get(i).copied().unwrap_or('\0');

    while i < c.len() {
        let depth = open.len();
        let o = open.last_mut()?;
        let ch = c[i];
        i += 1;
        match ch {
            '\\' if at(i) == '\n' => i += 1,
            '\\' if o.double && !matches!(at(i), '"' | '\\' | '$' | '`') => o.word().text.push('\\'),
            '\\' => {
                if i < c.len() {
                    o.word().text.push(c[i]);
                    o.word().quoted = true;
                    i += 1;
                }
            }
            '"' => {
                o.double = !o.double;
                o.word().quoted = true;
            }
            '\'' if !o.double => {
                let end = c[i..].iter().position(|x| *x == '\'')?;
                o.word().text.extend(&c[i..i + end]);
                o.word().quoted = true;
                i += end + 1;
            }
            // `$'\x6d'` can spell anything.
            '$' if at(i) == '\'' && !o.double => return None,
            '$' if at(i) == '(' && at(i + 1) == '(' => {
                // A sum. What is run inside is read as well.
                o.opens(false);
                if depth + 1 >= DEEP {
                    return None;
                }
                open.push(Open::new(End::Paren));
                open.push(Open::new(End::Paren));
                i += 2;
            }
            '$' if at(i) == '(' => {
                o.opens(false);
                if depth >= DEEP {
                    return None;
                }
                open.push(Open::new(End::Paren));
                i += 1;
            }
            '$' if at(i) == '{' => {
                o.opens(true);
                // `${x:-$(…)}` runs something too.
                let end = c[i..].iter().position(|x| *x == '}')?;
                if c[i..i + end].iter().any(|x| matches!(x, '(' | '`' | '"' | '\'')) {
                    return None;
                }
                i += end + 1;
            }
            '$' if at(i).is_alphanumeric() || matches!(at(i), '_' | '?' | '!' | '#' | '@' | '*' | '$' | '-') => {
                o.opens(true);
                i += 1;
                while at(i).is_alphanumeric() || at(i) == '_' {
                    i += 1;
                }
            }
            '`' if o.end == End::Tick => {
                close(&mut open, &mut out, &mut below)?;
            }
            '`' => {
                // One inside the other needs signs in front, which are read above as a plain one.
                o.opens(false);
                if depth >= DEEP {
                    return None;
                }
                open.push(Open::new(End::Tick));
            }
            _ if o.double => o.word().text.push(ch),
            '#' if o.word.is_none() => {
                while i < c.len() && c[i] != '\n' {
                    i += 1;
                }
            }
            ' ' | '\t' | '\r' => ends_word(o, &mut below, depth),
            ')' if o.end == End::Paren => {
                close(&mut open, &mut out, &mut below)?;
            }
            // `case` has such ones. What follows is a command.
            ')' => ends(o, &mut out, &mut below, depth, false),
            '(' => {
                if o.word.is_some() && at(i) == ')' {
                    // A function. Its name says nothing of what it does later.
                    return None;
                }
                ends_word(o, &mut below, depth);
                if depth >= DEEP {
                    return None;
                }
                open.push(Open::new(End::Paren));
            }
            '\n' => {
                ends(o, &mut out, &mut below, depth, false);
                for b in std::mem::take(&mut below) {
                    let mut lines = String::new();
                    loop {
                        if i >= c.len() {
                            // It never ends, and nobody knows what the shell makes of that.
                            return None;
                        }
                        let end = c[i..].iter().position(|x| *x == '\n').map_or(c.len(), |n| i + n);
                        let line: String = c[i..end].iter().collect();
                        i = (end + 1).min(c.len());
                        let bare = if b.tabs { line.trim_start_matches('\t') } else { &line };
                        if bare == b.end {
                            break;
                        }
                        if end == c.len() {
                            return None;
                        }
                        lines.push_str(&line);
                        lines.push('\n');
                    }
                    if !b.plain && (lines.contains("$(") || lines.contains('`')) {
                        return None;
                    }
                    let to = if b.of == usize::MAX { open.get_mut(b.depth - 1).map(|o| &mut o.cmd) } else { out.get_mut(b.of) };
                    to?.text.push_str(&lines);
                }
            }
            ';' => ends(o, &mut out, &mut below, depth, false),
            '&' if at(i) == '>' => {
                ends_word(o, &mut below, depth);
                o.to = Some(To::Out);
                i += 1;
                i += usize::from(at(i) == '>');
            }
            '&' => {
                i += usize::from(at(i) == '&');
                ends(o, &mut out, &mut below, depth, false);
            }
            '|' => {
                let either = at(i) == '|';
                i += usize::from(either || at(i) == '&');
                ends(o, &mut out, &mut below, depth, !either);
            }
            '<' | '>' => {
                // `2>`: the number belongs to it.
                if o.word.as_ref().is_some_and(|w| !w.quoted && !w.open && !w.text.is_empty() && w.text.bytes().all(|b| b.is_ascii_digit())) {
                    o.word = None;
                }
                ends_word(o, &mut below, depth);
                if at(i) == '(' {
                    // A command that stands there as a file.
                    o.opens(true);
                    if depth >= DEEP {
                        return None;
                    }
                    open.push(Open::new(End::Paren));
                    i += 1;
                    continue;
                }
                let two = at(i) == ch;
                o.to = Some(match (ch, two, at(i + 1)) {
                    ('<', true, '<') => {
                        i += 2;
                        To::Text
                    }
                    ('<', true, next) => {
                        i += 1 + usize::from(next == '-');
                        To::Below(next == '-')
                    }
                    ('<', ..) => To::In,
                    _ => {
                        i += usize::from(two || at(i) == '|');
                        To::Out
                    }
                });
                // `>&2` and `<&0` name no file, and `>&name` does.
                if at(i) == '&' {
                    i += 1;
                    let end = c[i..].iter().position(|x| !(x.is_ascii_digit() || *x == '-')).map_or(c.len(), |n| i + n);
                    let number = end > i && matches!(at(end), '\0' | ' ' | '\t' | '\r' | '\n' | ';' | '&' | '|' | ')' | '<' | '>');
                    o.to = if number { None } else { Some(To::Out) };
                    i = if number { end } else { i };
                }
            }
            '*' | '?' | '[' => {
                let w = o.word();
                w.text.push(ch);
                w.glob = true;
            }
            '{' if o.word.is_some() || !at(i).is_whitespace() => {
                // `{a,b}` is several words.
                let w = o.word();
                w.text.push(ch);
                (w.open, w.var) = (true, true);
            }
            '~' if o.word.is_none() => {
                let w = o.word();
                w.text.push(ch);
                (w.open, w.var) = (true, true);
            }
            _ => o.word().text.push(ch),
        }
    }
    if open.len() != 1 || open[0].double {
        return None;
    }
    let o = open.last_mut()?;
    ends(o, &mut out, &mut below, 1, false);
    if !below.is_empty() {
        return None;
    }
    Some(out)
}

fn ends_word(o: &mut Open, below: &mut Vec<Below>, depth: usize) {
    let Some(w) = o.word.take() else { return };
    match o.to.take() {
        None => o.cmd.words.push(w),
        Some(To::Out) => o.cmd.to.push(w),
        Some(To::In) => o.cmd.from = Some(w),
        Some(To::Text) => {
            o.cmd.text.push_str(&w.text);
            o.cmd.text.push('\n');
            if w.open {
                o.cmd.from = Some(w);
            }
        }
        Some(To::Below(tabs)) => below.push(Below { end: w.text, tabs, plain: w.quoted, of: usize::MAX, depth }),
    }
}

/// A simple command is over.
fn ends(o: &mut Open, out: &mut Vec<Cmd>, below: &mut Vec<Below>, depth: usize, pipe: bool) {
    ends_word(o, below, depth);
    let next = Cmd { piped: pipe, ..Cmd::default() };
    let cmd = std::mem::replace(&mut o.cmd, next);
    for b in below.iter_mut().filter(|b| b.of == usize::MAX && b.depth == depth) {
        b.of = out.len();
    }
    if !cmd.is_empty() || cmd.from.is_some() || below.iter().any(|b| b.of == out.len()) {
        out.push(cmd);
    } else if cmd.piped {
        // `a | (b)`: whoever comes next still gets it.
        o.cmd.piped |= pipe;
    }
}

/// What stands in brackets is over.
fn close(open: &mut Vec<Open>, out: &mut Vec<Cmd>, below: &mut Vec<Below>) -> Option<()> {
    let depth = open.len();
    let mut o = open.pop()?;
    if o.double || depth < 2 {
        return None;
    }
    ends(&mut o, out, below, depth, false);
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(t: &str) -> Vec<Vec<String>> {
        read(t).unwrap().into_iter().map(|c| c.words.into_iter().map(|w| w.text.replace(OPEN, "?")).collect()).collect()
    }

    #[test]
    fn a_line_is_taken_apart() {
        for (line, is) in [
            ("a b;c", vec![vec!["a", "b"], vec!["c"]]),
            ("a 'b c' \"d e\" f\\ g", vec![vec!["a", "b c", "d e", "f g"]]),
            ("a && b | c || d & e\nf", vec![vec!["a"], vec!["b"], vec!["c"], vec!["d"], vec!["e"], vec!["f"]]),
            ("a $X \"$(b c)\"", vec![vec!["b", "c"], vec!["a", "?", "?"]]),
            ("a 2>&1 >x 2>>y <z b", vec![vec!["a", "b"]]),
            ("a # b", vec![vec!["a"]]),
            ("a <<'E' b\nc d\nE\nf", vec![vec!["a", "b"], vec!["f"]]),
        ] {
            assert_eq!(words(line), is, "{line}");
        }
    }

    #[test]
    fn only_a_number_before_a_redirection_belongs_to_it() {
        for (line, is) in [("a \"\">x", vec!["a", ""]), ("a '2'>x", vec!["a", "2"]), ("a $X>x", vec!["a", "?"]), ("a 2>x", vec!["a"]), ("a b2>x", vec!["a", "b2"])] {
            let all = read(line).unwrap();
            assert_eq!((words(line).remove(0), all[0].to[0].text.as_str()), (is.iter().map(|w| w.to_string()).collect(), "x"), "{line}");
        }
        assert!(read("a >&2 2>&- b").unwrap()[0].to.is_empty());
        assert_eq!(read("a >&x").unwrap()[0].to[0].text, "x");
    }
}
