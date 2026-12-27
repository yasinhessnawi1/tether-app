//! Whether a push to a branch starts something on GitHub's machines. It reads of a workflow only what stands under
//! `on`, in the ways that people write it. Whatever else stands there counts as yes.

/// `text`: of the file. `new`: the branch may not be there yet.
pub fn starts(text: &str, branch: &str) -> bool {
    pushes(text).is_none_or(|p| match p {
        Pushes::Never => false,
        Pushes::Always => true,
        Pushes::To(all) => goes_to(&all, branch),
        Pushes::NotTo(all) => !all.iter().any(|p| fits(p, branch) == Some(true)),
    })
}

/// It starts at a push to whatever branch, so its name says nothing about one of them.
pub fn starts_anywhere(text: &str) -> bool {
    // A name that nobody would give.
    starts(text, "x7q/any-9f3")
}

/// It starts when a pull request is closed, and so when it is merged.
pub fn starts_at_a_merge(text: &str) -> bool {
    let has = |w: &str| text.split(|c: char| !c.is_alphanumeric() && c != '_').any(|x| x == w);
    (has("pull_request") || has("pull_request_target")) && has("closed")
}

#[derive(Debug, PartialEq)]
enum Pushes {
    Never,
    Always,
    To(Vec<String>),
    NotTo(Vec<String>),
}

/// The last pattern that fits counts.
fn goes_to(all: &[String], branch: &str) -> bool {
    let mut goes = false;
    for p in all {
        match p.strip_prefix('!') {
            // One that nobody can read takes nothing out.
            Some(no) => goes &= fits(no, branch) != Some(true),
            None => goes |= fits(p, branch) != Some(false),
        }
    }
    goes
}

/// GitHub's own patterns: `*` without a `/`, `**`, and `?` and `+` for the sign before them. None: another one.
fn fits(pattern: &str, name: &str) -> Option<bool> {
    #[derive(Clone, Copy, PartialEq)]
    enum One {
        Is(char),
        /// Any number of them, over a `/` or not.
        Any(bool),
    }
    let mut all: Vec<(One, char)> = Vec::new();
    for c in pattern.chars() {
        match c {
            '*' => match all.last_mut() {
                Some((One::Any(over), ' ')) => *over = true,
                _ => all.push((One::Any(false), ' ')),
            },
            '?' | '+' => match all.last_mut() {
                Some((One::Is(_), how @ ' ')) => *how = c,
                _ => return None,
            },
            '[' | ']' | '\\' => return None,
            _ => all.push((One::Is(c), ' ')),
        }
    }
    fn rest(all: &[(One, char)], name: &[char]) -> bool {
        let Some(((one, how), more)) = all.split_first() else { return name.is_empty() };
        match one {
            One::Any(over) => (0..=name.len()).take_while(|n| *over || !name[..*n].contains(&'/')).any(|n| rest(more, &name[n..])),
            One::Is(c) => {
                let many = name.iter().take_while(|n| *n == c).count();
                let (least, most) = match how {
                    '?' => (0, many.min(1)),
                    '+' => (1, many),
                    _ => (1, many.min(1)),
                };
                (least..=most).any(|n| rest(more, &name[n..]))
            }
        }
    }
    // Longer than any name of a branch, and slow.
    (pattern.len() <= 200 && all.iter().filter(|(o, _)| matches!(o, One::Any(_))).count() <= 6).then(|| rest(&all, &name.chars().collect::<Vec<_>>()))
}

/// None: it cannot be read.
fn pushes(text: &str) -> Option<Pushes> {
    let mut lines = Vec::new();
    for l in text.lines() {
        let l = without_comment(l.trim_end_matches('\r'));
        let bare = l.trim();
        if bare.is_empty() || bare == "---" {
            continue;
        }
        // More than one text in a file, and what YAML does not take either.
        if l.contains('\t') || bare == "..." {
            return None;
        }
        lines.push((l.len() - l.trim_start().len(), bare));
    }
    let tops: Vec<usize> = (0..lines.len()).filter(|n| lines[*n].0 == 0 && is_key(lines[*n].1, "on")).collect();
    let [at] = tops[..] else { return None };
    let given = lines[at].1.split_once(':')?.1.trim();
    let below: Vec<(usize, &str)> = lines[at + 1..].iter().take_while(|(n, l)| *n > 0 || l.starts_with("- ")).copied().collect();
    if !given.is_empty() {
        // `on: push`, `on: [push, pull_request]`
        let all = if given.starts_with('[') { listed(given)? } else { vec![word(given)?] };
        return below.is_empty().then(|| if all.iter().any(|e| begins(e)) { Pushes::Always } else { Pushes::Never });
    }
    let deep = below.first()?.0;
    if below[0].1.starts_with("- ") {
        let all: Vec<String> = below.iter().map(|(n, l)| word(l.strip_prefix("- ").filter(|_| *n == deep)?)).collect::<Option<_>>()?;
        return Some(if all.iter().any(|e| begins(e)) { Pushes::Always } else { Pushes::Never });
    }
    let (mut found, mut n) = (Pushes::Never, 0);
    while n < below.len() {
        let (_, l) = below[n];
        let own: Vec<(usize, &str)> = below[n + 1..].iter().take_while(|(d, l)| *d > deep || (*d == deep && l.starts_with("- "))).copied().collect();
        let (name, given) = l.split_once(':')?;
        if below[n].0 != deep {
            return None;
        }
        let name = word(name)?;
        if AFTER.contains(&name.as_str()) || (name == "push" && found != Pushes::Never) {
            return Some(Pushes::Always);
        }
        if name == "push" {
            found = if given.trim().is_empty() { filter(&own)? } else { return None };
        } else if name == "<<" {
            return None;
        }
        n += 1 + own.len();
    }
    Some(found)
}

/// A push does it, or what a push has started has ended or said something: then the next one goes on, on whatever branch.
fn begins(event: &str) -> bool {
    event == "push" || AFTER.contains(&event)
}

const AFTER: &[&str] = &["create", "workflow_run", "check_run", "check_suite", "status", "deployment", "deployment_status", "page_build", "registry_package"];

/// What stands under `push`.
fn filter(own: &[(usize, &str)]) -> Option<Pushes> {
    let Some((deep, _)) = own.first().copied() else { return Some(Pushes::Always) };
    let (mut to, mut not, mut tags, mut n) = (None, None, false, 0);
    while n < own.len() {
        let (d, l) = own[n];
        let (name, given) = l.split_once(':').filter(|_| d == deep)?;
        // A list may stand as deep as its name.
        let below: Vec<(usize, &str)> = own[n + 1..].iter().take_while(|(d, l)| *d > deep || (*d == deep && l.starts_with("- "))).copied().collect();
        let all = || match given.trim() {
            "" => below.iter().map(|(d, l)| word(l.strip_prefix("- ").filter(|_| *d == below[0].0)?)).collect::<Option<Vec<String>>>(),
            one if one.starts_with('[') => listed(one).filter(|_| below.is_empty()),
            one => word(one).filter(|_| below.is_empty()).map(|w| vec![w]),
        };
        match name.trim() {
            "branches" if to.is_none() => to = Some(all()?),
            "branches-ignore" if not.is_none() => not = Some(all()?),
            "tags" | "tags-ignore" => tags = true,
            // It says which files count. Then it starts now and then.
            "paths" | "paths-ignore" => {}
            _ => return None,
        }
        n += 1 + below.len();
    }
    match (to, not) {
        (Some(to), None) => Some(Pushes::To(to)),
        (None, Some(not)) => Some(Pushes::NotTo(not)),
        // With tags alone it starts at no branch.
        (None, None) => Some(if tags { Pushes::Never } else { Pushes::Always }),
        _ => None,
    }
}

fn is_key(line: &str, key: &str) -> bool {
    line.split_once(':').is_some_and(|(name, _)| word(name).as_deref() == Some(key))
}

/// One word, in quotes or not. None: something that YAML reads in its own way.
fn word(text: &str) -> Option<String> {
    let t = text.trim();
    for q in ['"', '\''] {
        if let Some(inner) = t.strip_prefix(q) {
            return inner.strip_suffix(q).filter(|i| !i.contains([q, '\\'])).map(Into::into);
        }
    }
    // `*x` and `&x` are names of other parts, and `!x` a kind.
    (!t.is_empty() && !t.starts_with(['*', '&', '!', '|', '>', '%', '@', '`', '{', '[', '-']) && !t.contains([':', '{', '}', '"', '\'', ',']) && !t.contains(char::is_whitespace)).then(|| t.into())
}

/// `[a, 'b/**']`, on one line.
fn listed(text: &str) -> Option<Vec<String>> {
    let inner = text.strip_prefix('[')?.strip_suffix(']')?.trim();
    if inner.contains(['[', ']']) {
        return None;
    }
    inner.trim_end_matches(',').split(',').filter(|_| !inner.is_empty()).map(word).collect()
}

/// A `#` behind a space or at the beginning, and not in quotes.
fn without_comment(line: &str) -> &str {
    let (mut quote, mut before) = (None, ' ');
    for (n, c) in line.char_indices() {
        match quote {
            Some(q) if q == c => quote = None,
            Some(_) => {}
            None if c == '#' && before.is_whitespace() => return line[..n].trim_end(),
            None if matches!(c, '"' | '\'') && matches!(before, ' ' | '[' | ',') => quote = Some(c),
            None => {}
        }
        before = c;
    }
    line.trim_end()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pattern_fits_as_github_says() {
        for (pattern, yes, no) in [
            ("main", &["main"][..], &["main2", "a/main", "mai"][..]),
            ("*", &["main", "a-b"], &["a/b"]),
            ("**", &["main", "a/b/c"], &[]),
            ("releases/**", &["releases/1", "releases/a/b", "releases/"], &["releases", "x/releases/1"]),
            ("releases/*", &["releases/1"], &["releases/a/b"]),
            ("**-live", &["a/b-live", "x-live"], &["x-live2"]),
            ("mai?n", &["main", "man"], &["maiin"]),
            ("v1+", &["v1", "v111"], &["v", "v12"]),
            ("*/live", &["a/live"], &["live", "a/b/live"]),
        ] {
            assert!(yes.iter().all(|b| fits(pattern, b) == Some(true)), "{pattern}");
            assert!(no.iter().all(|b| fits(pattern, b) == Some(false)), "{pattern}");
        }
        assert_eq!([fits("v[12]", "v1"), fits("a\\*", "a*"), fits("*?", "a")], [None; 3]);
    }

    #[test]
    fn what_a_push_starts_and_in_doubt_it_does() {
        let on = |under: &str| format!("name: x\n\non:\n{under}\njobs:\n  a:\n    runs-on: x\n    steps:\n      - run: git push\n");
        // The text, a branch for which it starts, and one for which it does not.
        for (text, yes, no) in [
            ("on: push\njobs: x\n".to_string(), Some("own"), None),
            ("\"on\": [pull_request, push]\n".into(), Some("own"), None),
            ("on: [pull_request, workflow_dispatch]\n".into(), None, Some("main")),
            ("on: workflow_dispatch\n".into(), None, Some("main")),
            ("on:\n- push\n- pull_request\n".into(), Some("own"), None),
            (on("  - pull_request\n  - workflow_call"), None, Some("main")),
            (on("  push:\n  pull_request:"), Some("own"), None),
            (on("  pull_request:\n    branches: [main]"), None, Some("main")),
            (on("  push:\n    branches: [main, 'releases/**']  # what goes out"), Some("releases/a/b"), Some("own")),
            (on("  push:\n    branches:\n      - main\n      - \"live\"\n  schedule:\n    - cron: '0 5 * * *'"), Some("live"), Some("own")),
            (on("  push:\n    branches:\n    - main\n    paths:\n    - src/**"), Some("main"), Some("own")),
            (on("  push:\n    branches: main"), Some("main"), Some("own")),
            (on("  push:\n    branches: ['**', '!own', '!no/**']"), Some("main"), Some("no/a/b")),
            (on("  push:\n    branches: ['**', '!own/**', 'own/live']"), Some("own/live"), Some("own/x")),
            (on("  push:\n    branches-ignore: [main, 'x/*']"), Some("own"), Some("x/a")),
            (on("  push:\n    tags: ['v*']"), None, Some("main")),
            (on("  push:\n    tags: ['v*']\n    branches: [live]"), Some("live"), Some("main")),
            (on("  push:\n    paths: [src/**]"), Some("own"), None),
            (on("  create:"), Some("own"), None),
            // The one before it has ended.
            (on("  workflow_run:\n    workflows: [ci]\n    types: [completed]"), Some("own"), None),
            ("on: [workflow_dispatch, deployment_status]\n".into(), Some("own"), None),
            // Nobody reads these here.
            (on("  push: { branches: [main] }"), Some("own"), None),
            (on("  push:\n    branches: [main,\n      live]"), Some("own"), None),
            (on("  push:\n    branches: *some"), Some("own"), None),
            (on("  push:\n    branches: ['v[12]']"), Some("own"), None),
            (on("  push: *some"), Some("own"), None),
            (on("  <<: *some"), Some("own"), None),
            (on("  push:\n    branches: [main]\n    branches-ignore: [own]"), Some("own"), None),
            (on("  push:\n    branches: [main]\n  push:\n    branches: [live]"), Some("own"), None),
            ("on: { push: { branches: [main] } }\n".into(), Some("own"), None),
            ("on:\n  push:\n    branches: [main]\non: push\n".into(), Some("own"), None),
            ("on:\n\tpush:\n".into(), Some("own"), None),
            ("jobs: x\n".into(), Some("own"), None),
            (String::new(), Some("own"), None),
        ] {
            assert!(yes.is_none_or(|b| starts(&text, b)), "{yes:?}\n{text}");
            assert!(no.is_none_or(|b| !starts(&text, b)), "{no:?}\n{text}");
        }
        assert!(starts_at_a_merge(&on("  pull_request:\n    types: [closed]")) && !starts_at_a_merge(&on("  pull_request:")));
        assert!(starts_anywhere("on: push\n") && !starts_anywhere("on:\n  push:\n    branches: [main]\n"));
    }
}
