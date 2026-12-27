//! What a command would do that waits for the person: land work somewhere, delete, spend, or write to
//! people. It goes by the words of the command alone. What only Git can say comes back as a question for it.
//!
//! A net and not a wall: a script that pushes, or a command put together from parts, is not recognised. What
//! names such a thing and cannot be read for certain counts as if it did it.

use serde_json::Value;

use super::line::{self, Cmd, Word};

/// What has to be asked of Git, in the folder of the session, before a command may go on.
#[derive(Clone, Debug, PartialEq)]
pub enum Fact {
    Push(Push),
    /// Changes that are nowhere else would be lost.
    Unsaved,
    /// These lie in the folder of the session.
    Inside(Vec<String>),
    /// Git knows no command of this name. It may be another name for one.
    Alias(String),
    /// A pull request, with the repository that it names, and files with its words.
    Pull { repo: Option<String>, texts: Vec<String> },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Push {
    pub remote: Option<String>,
    /// The branch it names, without `refs/heads/`. None: the one the session stands on.
    pub from: Option<String>,
    pub to: Option<String>,
    /// It names something. If not, what goes where stands in Git's settings alone.
    pub named: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Look {
    /// Nothing that waits for the person.
    Free,
    Held,
    /// Only when all of these hold.
    If(Vec<Fact>),
}

/// They run what they are given as text.
const RUNNERS: &[&str] = &[
    "sh", "bash", "zsh", "dash", "ksh", "fish", "pwsh", "powershell", "cmd", "eval", "osascript", "xargs", "ssh", "parallel", "watch", "script", "node", "deno", "python", "python2", "python3", "perl", "ruby", "php", "su", "expect", "tmux", "screen", "at",
    "batch",
];
const DELETES: &[&str] = &["rm", "rmdir", "unlink", "shred", "srm", "trash", "del", "erase", "rd", "ri", "remove-item", "clear-content", "rimraf", "truncate"];
const MAILS: &[&str] = &["mail", "mailx", "s-nail", "mutt", "neomutt", "sendmail", "msmtp", "swaks", "telegram-send", "telegram-cli", "signal-cli", "slack", "slackcat", "imsg", "himalaya"];
const DATABASES: &[&str] = &["psql", "mysql", "mariadb", "sqlite3", "sqlite", "mongosh", "mongo", "duckdb", "clickhouse-client", "clickhouse", "sqlcmd", "cqlsh", "pgcli"];
/// Programs that put something online, with what they do that only looks, or that stays on this computer.
const DEPLOYS: &[(&str, &[&str])] = &[
    ("vercel", &["ls", "list", "logs", "inspect", "whoami", "dev", "build", "pull", "help"]),
    ("netlify", &["status", "dev", "build", "help", "logs"]),
    ("fly", &["status", "logs", "version", "help", "releases", "doctor"]),
    ("flyctl", &["status", "logs", "version", "help", "releases", "doctor"]),
    ("wrangler", &["dev", "tail", "whoami", "types", "init", "help", "check"]),
    ("firebase", &["emulators", "emulators:start", "emulators:exec", "serve", "projects:list", "help"]),
    ("kubectl", &["get", "describe", "logs", "version", "top", "explain", "diff", "api-resources", "api-versions", "cluster-info", "help", "wait"]),
    ("terraform", &["plan", "validate", "fmt", "init", "show", "output", "version", "providers", "graph", "get", "help"]),
    ("tofu", &["plan", "validate", "fmt", "init", "show", "output", "version", "providers", "graph", "get", "help"]),
];
/// They stand before a command and change nothing of what it does.
const BEFORE: &[&str] = &["then", "do", "else", "if", "elif", "while", "until", "!", "{", "}", "time", "fi", "done", "exec", "command", "builtin", "nohup", "nice", "setsid", "stdbuf", "caffeinate", "timeout"];
/// They only look or say something, so what Git says now still holds when the next command runs.
const QUIET: &[&str] = &["echo", "printf", "true", ":", "sleep", "cat", "head", "tail", "grep", "rg", "wc", "date", "pwd", "ls", "test", "[", "sort", "jq", "which"];
const GIT_QUIET: &[&str] = &["status", "log", "diff", "show", "rev-parse", "fetch", "ls-files", "ls-remote", "describe", "blame", "shortlog", "rev-list", "cat-file", "for-each-ref"];
/// More of what Git itself can do, so that not each of them has to be asked for.
const GIT_KNOWN: &[&str] = &[
    "add", "am", "apply", "archive", "bundle", "cherry-pick", "clone", "commit", "config", "format-patch", "grep", "help", "init", "merge", "merge-base", "mv", "notes", "pull", "remote", "revert", "rm", "sparse-checkout", "version",
];
/// Words in the name of a connector's tool that land something, write to people, spend or delete.
const TOOLS: &[&str] = &["send", "reply", "post", "comment", "invite", "share", "pay", "buy", "order", "merge", "publish", "deploy", "release", "delete", "forward", "push", "remove"];
/// What the GitHub program does that only looks.
const LOOKS: &[(&str, &[&str])] = &[
    ("pr", &["list", "view", "diff", "checks", "status", "checkout"]),
    ("issue", &["list", "view", "status"]),
    ("run", &["list", "view", "watch", "download"]),
    ("release", &["list", "view", "download"]),
    ("repo", &["view", "clone", "list"]),
    ("workflow", &["list", "view"]),
    ("auth", &["status"]),
    ("label", &["list"]),
    ("cache", &["list"]),
    ("gist", &["list", "view"]),
    ("secret", &["list"]),
    ("variable", &["list", "get"]),
    ("ruleset", &["list", "view", "check"]),
    ("project", &["list", "view", "item-list", "field-list"]),
];

/// `tool`, `input`: as a hook gets them.
pub fn look(tool: &str, input: &Value) -> Look {
    if let Some(name) = tool.strip_prefix("mcp__") {
        return if tool_waits(name) { Look::Held } else { Look::Free };
    }
    let Some(command) = input["command"].as_str() else { return Look::Free };
    if tool == "PowerShell" { of(&from_powershell(command)) } else { of(command) }
}

/// Whether a command does nothing that waits, whatever Git says.
pub fn is_free(command: &str) -> bool {
    of(command) == Look::Free
}

fn tool_waits(name: &str) -> bool {
    let (server, own) = name.split_once("__").unwrap_or(("", name));
    // Tether's own keeps by itself what is the person's.
    if server == crate::room::NAME {
        return false;
    }
    let (mut words, mut word, mut low) = (Vec::new(), String::new(), false);
    for c in own.chars() {
        if !c.is_ascii_alphanumeric() || (c.is_ascii_uppercase() && low) {
            words.push(std::mem::take(&mut word));
        }
        if c.is_ascii_alphanumeric() {
            word.push(c.to_ascii_lowercase());
        }
        low = c.is_ascii_lowercase() || c.is_ascii_digit();
    }
    words.push(word);
    // The last one writes on any branch, without a push.
    words.iter().any(|w| TOOLS.contains(&w.as_str())) || own == "create_or_update_file"
}

/// Near enough to be read by the same rules: there a backslash is a part of a path, and the sign for the next
/// letter is another one.
fn from_powershell(text: &str) -> String {
    text.replace("`\r\n", " ").replace("`\n", " ").replace('`', "").replace('\\', "/")
}

/// Whether a text names something that waits, wherever that stands in it. For what cannot be taken apart.
fn names(text: &str) -> bool {
    let low = text.to_lowercase();
    let words: Vec<&str> = low.split(|c: char| !(c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))).filter(|w| !w.is_empty()).collect();
    let has = |all: &[&str]| words.iter().any(|w| all.contains(w));
    has(&["gh", "twine", "publish", "unpublish", "dropdb"])
        || (has(&["git"]) && has(&["push", "send-pack", "--hard", "clean", "drop", "clear", "checkout", "restore", "branch", "update-ref", "--force"]))
        || (has(&["docker", "podman"]) && has(&["push", "--push"]))
        || has(DELETES)
        || has(MAILS)
        || DEPLOYS.iter().any(|(p, _)| has(&[p]))
        || erases(&low)
        || writes_to_people(&low)
}

/// Words of a database that throw something away.
fn erases(text: &str) -> bool {
    let low = text.to_lowercase();
    let words: Vec<&str> = low.split(|c: char| !(c.is_alphanumeric() || c == '_')).filter(|w| !w.is_empty()).collect();
    words.iter().any(|w| matches!(*w, "drop" | "truncate" | "dropdatabase" | "deletemany" | "deleteone")) || words.windows(2).any(|w| w == ["delete", "from"])
}

fn writes_to_people(low: &str) -> bool {
    ["hooks.slack.com", "slack.com/api", "api.telegram.org", "discord.com/api", "discordapp.com/api", "api.sendgrid.com", "api.mailgun.net", "smtp://", "smtps://"].iter().any(|h| low.contains(h))
}

fn text_of(words: &[Word]) -> String {
    words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ")
}

/// The name of a program, without its folder, its ending and the version that is asked for.
fn program(w: &Word) -> String {
    let name = w.text.rsplit(['/', '\\']).next().unwrap_or_default().to_lowercase();
    let name = [".exe", ".cmd", ".ps1", ".bat"].iter().find_map(|e| name.strip_suffix(e)).unwrap_or(&name);
    name.split_once('@').map_or(name, |(n, _)| n).to_string()
}

/// The first of these that is no option, and where it stands.
fn first(words: &[Word]) -> (usize, &str) {
    words.iter().enumerate().find(|(_, w)| !w.text.starts_with('-')).map_or((words.len(), ""), |(n, w)| (n, w.text.as_str()))
}

fn has(words: &[Word], all: &[&str]) -> bool {
    words.iter().any(|w| all.contains(&w.text.as_str()))
}

/// None: it waits for the person.
type Goes = Option<()>;

/// What came before in the same line.
struct Line<'a> {
    text: &'a str,
    /// It went into another folder.
    moved: bool,
    /// Something ran that may change what Git says.
    changed: bool,
    facts: Vec<Fact>,
    /// Whatever else runs in the line only gives a text that stands in it.
    texts: bool,
}

fn of(text: &str) -> Look {
    let Some(all) = line::read(text) else { return if names(text) { Look::Held } else { Look::Free } };
    let only_text = |c: &Cmd| matches!(&c.words[..], [w] if program(w) == "cat" && !c.text.is_empty());
    let texts = all.iter().all(|c| c.words.first().is_some_and(|w| program(w) == "gh") || only_text(c));
    let mut l = Line { text, moved: false, changed: false, facts: Vec::new(), texts };
    if all.iter().any(|c| l.command(c).is_none()) {
        return Look::Held;
    }
    if l.facts.is_empty() { Look::Free } else { Look::If(l.facts) }
}

impl Line<'_> {
    fn command(&mut self, c: &Cmd) -> Goes {
        let (mut w, mut set) = (&c.words[..], false);
        // Each time around at least one word is gone.
        while let Some(one) = w.first() {
            let name = program(one);
            if is_set(one) {
                (w, set) = (&w[1..], true);
            } else if one.open {
                // Which program this is, only the shell knows.
                self.changed = true;
                return (!has(&w[1..], &["push", "publish", "deploy", "merge", "release", "--hard", "-rf", "-fr"]) && !names(&text_of(&w[1..]))).then_some(());
            } else if matches!(name.as_str(), "for" | "case" | "select") {
                return Some(());
            } else if matches!(name.as_str(), "env" | "sudo" | "doas") {
                (w, set) = (&w[1..], true);
                // What follows some of its options is no command.
                if w.first().is_some_and(|o| o.text.starts_with('-')) {
                    self.changed = true;
                    return (!names(&text_of(w))).then_some(());
                }
            } else if BEFORE.contains(&name.as_str()) {
                w = &w[1..];
                while w.first().is_some_and(|o| o.text.starts_with('-') || o.text.starts_with(|c: char| c.is_ascii_digit())) {
                    w = &w[1..];
                }
            } else if let Some(rest) = through(&name, &w[1..]) {
                w = rest;
            } else {
                return self.does(&name, &w[1..], c, set);
            }
        }
        // Only names were given something, for all that follows.
        self.changed |= set;
        Some(())
    }

    fn does(&mut self, name: &str, w: &[Word], c: &Cmd, set: bool) -> Goes {
        match name {
            "git" => return self.git(w, set),
            "gh" => return self.gh(w, set),
            "cd" | "pushd" | "popd" | "chdir" | "set-location" | "sl" | "push-location" | "pop-location" => {
                self.moved |= !matches!(w, [to] if to.text == ".");
                return Some(());
            }
            _ => self.changed |= !QUIET.contains(&name),
        }
        if RUNNERS.contains(&name) {
            let all = format!("{} {}", text_of(w), c.text);
            let people = name == "osascript" && ["mail", "messages", "slack", "send"].iter().any(|p| all.to_lowercase().contains(p));
            // `echo … | sh`
            return (!people && !names(if c.piped { self.text } else { &all })).then_some(());
        }
        if name == "find" {
            let roots = w.iter().take_while(|w| !w.text.starts_with(['-', '(', '!'])).count();
            let (roots, more) = w.split_at(roots);
            let deletes = has(more, &["-delete"]) || (has(more, &["-exec", "-execdir", "-ok", "-okdir"]) && names(&text_of(more)));
            // Without a folder it begins where it stands.
            return if !deletes { Some(()) } else if roots.is_empty() { None } else { self.inside(roots) };
        }
        if DELETES.contains(&name) {
            return self.inside(w);
        }
        if name == "dropdb" || MAILS.contains(&name) || writes_to_people(&text_of(w).to_lowercase()) {
            return None;
        }
        if DATABASES.contains(&name) {
            // From a file, or from a variable: nobody has read what it does.
            let hidden = c.from.is_some() || has(w, &["-f", "--file", ".read"]) || w.iter().any(|w| w.text.starts_with("--file=") || w.open);
            return (!hidden && !erases(self.text)).then_some(());
        }
        if let Some((_, looks)) = DEPLOYS.iter().find(|(p, _)| *p == name) {
            let (n, what) = first(w);
            let next = w.get(n + 1).map_or("", |w| w.text.as_str());
            let more = matches!((name, what, next), ("terraform" | "tofu", "state" | "workspace", "list" | "show") | ("kubectl", "config", "view" | "get-contexts" | "current-context"));
            let asks = has(w, &["--help"]) || matches!(w, [one] if matches!(one.text.as_str(), "--version" | "-v" | "-h"));
            return (looks.contains(&what) || more || asks).then_some(());
        }
        match name {
            "npm" | "pnpm" | "yarn" | "bun" | "cargo" | "poetry" | "uv" | "gem" | "hatch" | "flit" => {
                let lands = has(w, &["publish", "unpublish", "deprecate", "dist-tag", "yank", "deploy", "release"]) || (name == "gem" && first(w).1 == "push");
                (!lands || has(w, &["--dry-run"])).then_some(())
            }
            "twine" => matches!(first(w).1, "check" | "").then_some(()),
            "docker" | "podman" | "buildah" => (!has(w, &["push", "--push"]) && !w.iter().any(|w| w.text.starts_with("--push=") || w.text.contains("type=registry"))).then_some(()),
            _ => Some(()),
        }
    }

    /// What is deleted has to lie in the folder of the session.
    fn inside(&mut self, w: &[Word]) -> Goes {
        let (mut all, mut plain) = (Vec::new(), false);
        for one in w {
            if one.text == "--" && !plain {
                plain = true;
            } else if plain || !one.text.starts_with('-') {
                // `$X/*` may be anything, and so may a name after `cd`.
                // `.*` is Git's own folder too.
                let hidden = one.glob && one.text.split('/').any(|p| p.starts_with('.') && p.contains(['*', '?', '[']));
                if one.open || hidden || one.text.is_empty() || (self.moved && !one.text.starts_with('/')) {
                    return None;
                }
                all.push(one.text.clone());
            }
        }
        if !all.is_empty() {
            self.facts.push(Fact::Inside(all));
        }
        Some(())
    }

    fn git(&mut self, w: &[Word], set: bool) -> Goes {
        let (mut n, mut elsewhere) = (0, set || self.moved || self.changed);
        while let Some(o) = w.get(n).filter(|o| o.text.starts_with('-')) {
            match o.text.as_str() {
                "-C" | "-c" | "--git-dir" | "--work-tree" | "--namespace" | "--config-env" => (n, elsewhere) = (n + 2, true),
                "--no-pager" | "-P" | "-p" | "--paginate" | "--no-optional-locks" | "--version" | "--help" | "-v" | "-h" => n += 1,
                _ => (n, elsewhere) = (n + 1, true),
            }
        }
        let Some(what) = w.get(n) else { return Some(()) };
        if what.open {
            return None;
        }
        let (what, more) = (what.text.as_str(), &w[n + 1..]);
        let reads = match what {
            "branch" => more.iter().all(|w| matches!(w.text.as_str(), "--show-current" | "-v" | "-vv" | "-a" | "-r" | "--list")),
            "remote" => matches!(first(more).1, "" | "get-url" | "show"),
            _ => GIT_QUIET.contains(&what),
        };
        self.changed |= !reads;
        // `-fd` has both. What follows `--` is no option.
        let option = |long: &[&str], short: char| more.iter().take_while(|w| w.text != "--").any(|w| long.contains(&w.text.as_str()) || is_short(&w.text, short));
        let forced = option(&["--force"], 'f');
        let runs = |all: &[&str]| has(more, all) && names(&format!("git {}", text_of(more)));
        // It takes files back to how they were. Fine where nothing would be lost.
        let back = match what {
            "reset" => has(more, &["--hard"]),
            "clean" if option(&["--dry-run"], 'n') => false,
            "clean" if option(&[], 'x') || option(&[], 'X') => return None,
            "clean" => true,
            // A new branch leaves every file as it is. `git checkout file` and `git checkout branch` look the same.
            "checkout" => forced || (!option(&["--orphan"], 'b') && !option(&[], 'B') && more.iter().any(|w| !w.text.starts_with('-'))),
            "switch" => forced || has(more, &["--discard-changes"]),
            "restore" => !option(&["--staged"], 'S') || option(&["--worktree"], 'W'),
            _ => false,
        };
        let waits = match what {
            "push" => {
                let Some(p) = push(more)? else { return Some(()) };
                if !elsewhere {
                    self.facts.push(Fact::Push(p));
                }
                elsewhere
            }
            _ if back => {
                if !elsewhere {
                    self.facts.push(Fact::Unsaved);
                }
                elsewhere
            }
            "send-pack" | "http-push" | "send-email" | "imap-send" | "filter-branch" | "filter-repo" | "svn" | "p4" | "prune" => true,
            "subtree" | "lfs" => has(more, &["push"]),
            "submodule" => runs(&["foreach"]),
            "bisect" => runs(&["run"]),
            "rebase" => runs(&["--exec", "-x"]),
            "stash" => matches!(first(more).1, "drop" | "clear"),
            "branch" => option(&[], 'D') || (forced && option(&["--delete"], 'd')),
            "tag" => option(&["--delete"], 'd'),
            "worktree" => forced && first(more).1 == "remove",
            "update-ref" => has(more, &["-d", "--stdin"]),
            "reflog" => matches!(first(more).1, "expire" | "delete"),
            "gc" => more.iter().any(|w| w.text.starts_with("--prune")),
            "reset" | "clean" | "checkout" | "switch" | "restore" => false,
            _ if reads || GIT_KNOWN.contains(&what) => false,
            _ => {
                if !elsewhere {
                    self.facts.push(Fact::Alias(what.into()));
                }
                elsewhere
            }
        };
        (!waits).then_some(())
    }

    fn gh(&mut self, w: &[Word], set: bool) -> Goes {
        if has(w, &["--help"]) || matches!(w, [one] if matches!(one.text.as_str(), "--version" | "version" | "help" | "status")) {
            return Some(());
        }
        // An option in front has a value that would be taken for the command, so that is not looked for.
        let [group, verb, more @ ..] = w else { return w.is_empty().then_some(()) };
        if group.open || (verb.open && group.text != "api" && group.text != "search") {
            return None;
        }
        match (group.text.as_str(), verb.text.as_str()) {
            ("api", _) => api(&w[1..]),
            ("search" | "help", _) => Some(()),
            ("pr", "create") => {
                if set || self.moved || self.changed {
                    return None;
                }
                let pull = self.pull(more)?;
                self.facts.push(pull);
                self.changed = true;
                Some(())
            }
            (g, v) => {
                self.changed |= v == "checkout";
                LOOKS.iter().any(|(k, all)| *k == g && all.contains(&v)).then_some(())
            }
        }
    }

    /// None: it asks somebody for something, or nobody knows what it would say.
    fn pull(&self, w: &[Word]) -> Option<Fact> {
        let (mut repo, mut texts, mut w) = (None, Vec::new(), w.iter());
        while let Some(o) = w.next() {
            let (flag, value) = match o.text.split_once('=') {
                Some((f, v)) if f.starts_with("--") => (f, Some(Word { text: v.into(), ..o.clone() })),
                _ => (o.text.as_str(), None),
            };
            if matches!(flag, "-d" | "--draft" | "--dry-run" | "--no-maintainer-edit") {
                continue;
            }
            let (words, file) = (matches!(flag, "-t" | "--title" | "-b" | "--body"), matches!(flag, "-F" | "--body-file"));
            if !words && !file && !matches!(flag, "-B" | "--base" | "-H" | "--head" | "-R" | "--repo" | "-l" | "--label") {
                return None;
            }
            let value = value.or_else(|| w.next().cloned())?;
            // Only a text that stands in the line itself can be read.
            if value.var || (value.open && !(words && self.texts)) {
                return None;
            }
            match flag {
                "-R" | "--repo" => repo = Some(value.text),
                _ if file && value.text != "-" => texts.push(value.text),
                _ if file && !self.texts => return None,
                _ => {}
            }
        }
        (!calls_somebody(self.text)).then_some(Fact::Pull { repo, texts })
    }
}

/// `x=1`
fn is_set(w: &Word) -> bool {
    w.text.split_once('=').is_some_and(|(k, _)| k.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
}

fn is_short(w: &str, c: char) -> bool {
    w.starts_with('-') && !w.starts_with("--") && w[1..].contains(c)
}

/// The command that such a program runs, where it only fetches or finds it.
fn through<'a>(name: &str, w: &'a [Word]) -> Option<&'a [Word]> {
    let after = |n: usize| {
        let rest = &w[n..];
        let (k, what) = first(rest);
        (!what.is_empty()).then(|| &rest[k..])
    };
    let (n, sub) = first(w);
    match (name, sub) {
        ("npx" | "bunx" | "pnpx" | "uvx", _) => after(0),
        ("pnpm" | "yarn", "dlx" | "exec") | ("npm", "exec" | "x") | ("bun", "x") | ("pipx" | "uv" | "poetry", "run") => after(n + 1),
        ("python" | "python3", "twine") if w[0].text == "-m" => after(1),
        _ => None,
    }
}

/// `@name`, with which GitHub tells somebody. The `@` in an address is none.
pub fn calls_somebody(text: &str) -> bool {
    let mut before = ' ';
    let mut all = text.chars().peekable();
    while let Some(c) = all.next() {
        if c == '@' && all.peek().is_some_and(|n| n.is_alphanumeric()) && !(before.is_alphanumeric() || matches!(before, '.' | '-' | '_' | '+')) {
            return true;
        }
        before = c;
    }
    false
}

/// None: it waits. `Some(None)`: it only says what it would do.
fn push(w: &[Word]) -> Option<Option<Push>> {
    let (mut plain, mut dry) = (Vec::new(), false);
    for o in w {
        if o.open || o.glob {
            return None;
        }
        match o.text.as_str() {
            "--dry-run" => dry = true,
            "--set-upstream" | "--quiet" | "--verbose" | "--progress" | "--no-progress" | "--porcelain" | "--ipv4" | "--ipv6" => {}
            t if t.starts_with('-') && t.len() > 1 && t[1..].chars().all(|c| "uqvn46".contains(c)) => dry |= t.contains('n'),
            t if t.starts_with('-') => return None,
            t => plain.push(t),
        }
    }
    let mut p = Push { named: plain.len() == 2, remote: plain.first().map(|r| r.to_string()), ..Push::default() };
    match plain[..] {
        [_, spec] => {
            let bare = |s: &str| s.strip_prefix("refs/heads/").unwrap_or(s).to_string();
            let (from, to) = spec.split_once(':').map_or((spec, None), |(a, b)| (a, Some(b)));
            if from.is_empty() || from.starts_with('+') || to.is_some_and(str::is_empty) {
                return None;
            }
            p.from = Some(bare(from)).filter(|f| f != "HEAD" && f != "@");
            p.to = to.map(bare);
        }
        [] | [_] => {}
        _ => return None,
    }
    Some((!dry).then_some(p))
}

/// Only reading goes on.
fn api(w: &[Word]) -> Goes {
    let (mut reads, mut sends, mut asks) = (None, false, false);
    for (n, o) in w.iter().enumerate() {
        let get = |m: &str| Some(m.eq_ignore_ascii_case("get"));
        match o.text.as_str() {
            "-X" | "--method" => reads = get(w.get(n + 1).map_or("", |w| w.text.as_str())),
            "graphql" => asks = true,
            t => {
                if let Some(m) = t.strip_prefix("--method=").or(t.strip_prefix("-X")) {
                    reads = get(m);
                }
                sends |= ["--input", "--field", "--raw-field"].iter().any(|f| t.starts_with(f)) || is_short(t, 'f') || is_short(t, 'F');
            }
        }
    }
    if asks {
        // One that only asks has no such word, and one that cannot be read may have it.
        let text = text_of(w).to_lowercase();
        return (!text.contains("mutation") && !w.iter().any(|w| w.open) && !text.contains("--input") && !text.contains("=@")).then_some(());
    }
    // An open method is empty here, and so it is no reading.
    reads.unwrap_or(!sends).then_some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bash(c: &str) -> Look {
        look("Bash", &serde_json::json!({ "command": c }))
    }

    fn all(want: Look, commands: &[&str]) {
        let wrong: Vec<_> = commands.iter().map(|c| (c, bash(c))).filter(|(_, l)| *l != want).collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn what_a_session_does_all_day_goes_on() {
        all(Look::Free, &[
            "ls -la", "cargo test --lib 2>&1 | tail -20", "npm run build && npm test", "git status --short", "git add -A && git commit -m 'a push to the door'", "git log --oneline -5 | cat",
            "echo git push origin main", "grep -rn \"git push\" docs", "git stash push -m wip", "git fetch --prune", "git switch -c own", "git checkout -b own", "git branch --show-current", "git branch -d done",
            "gh pr view 12 --json state", "gh pr checks", "gh run watch 1", "gh api repos/a/b/pulls", "gh api -X GET search/issues -f q=x", "gh issue list", "docker build -t x .", "kubectl get pods", "terraform plan", "vercel logs", "cargo publish --dry-run",
            "psql -c 'select 1'", "find . -name '*.rs'", "python3 -c 'print(1)'", "bash scripts/check.sh", "git push --dry-run origin main", "for f in a b; do echo $f; done", "FOO=1 cargo run", "git reset HEAD~1", "git restore --staged a",
            "git commit -F - <<'EOF'\nfix: rm the old way\n\ngit push is not `done` here\nEOF", "git commit -m \"$(cat <<'EOF'\nfeat: delete from the list\nEOF\n)\"", "curl -s https://example.com", "git pull --rebase", "",
        ]);
    }

    #[test]
    fn what_lands_waits() {
        all(Look::Held, &[
            "git push --force", "git push -f origin own", "git push -uf origin own", "git push --force-with-lease origin own", "git push origin +own", "git push origin :own", "git push origin --delete own", "git push --mirror", "git push --all", "git push --tags", "git push origin v1 v2",
            "git push --no-verify", "git push -o merge_request.merge_when_pipeline_succeeds origin own", "git -C . push", "git -c push.default=upstream push", "GIT_DIR=x git push", "cd . .; git push", "cd sub && git push", "git push origin $BRANCH", "git push origin \"$(git branch --show-current)\"",
            "sh -c 'git push'", "bash -c \"cd x && git push\"", "echo 'git push' | sh", "eval git push", "xargs git push < x", "git switch main && git push", "git add . && git push", "$GIT push", "git $WHAT", "\\git push -f", "'git' push -f", "sudo git push", "/usr/bin/git push -f", "timeout 60 git push -f",
            "(git push -f)", "x=$(git push -f)", "echo `git push -f`", "if true; then git push -f; fi", "{ git push -f; }", "cat <<EOF\n$(git push)\nEOF", "bash <<'EOF'\ngit push\nEOF", "git push \\\n --force", "ssh host git push", "git subtree push --prefix x origin main", "case a in a) git push -f;; esac",
            "gh pr merge 1", "gh pr merge --auto", "gh release create v1", "gh workflow run x", "gh api -X PUT repos/a/b/pulls/1/merge", "gh api repos/a/b/issues -f title=x", "gh api graphql -f query='mutation { x }'", "gh api --method=DELETE x", "gh api -X $M x", "gh -R a/b pr merge 1", "gh alias set x y", "gh repo delete a/b", "gh $X",
            "npm publish", "pnpm -r publish", "yarn npm publish", "bun publish", "cargo publish", "npm run deploy", "twine upload dist/*", "python -m twine upload dist/*", "docker push x", "docker buildx build --push .", "vercel", "vercel --prod", "npx vercel@latest --prod", "pnpm dlx wrangler deploy", "netlify deploy", "fly deploy", "firebase deploy", "kubectl apply -f x", "terraform apply", "terraform -chdir=x apply",
        ]);
    }

    #[test]
    fn what_deletes_or_reaches_people_waits() {
        all(Look::Held, &[
            "rm -rf ~", "rm -rf .*", "rm -rf ./.g*", "rm -rf $X/a", "cd .. && rm -rf a", "find . | xargs rm", "sh -c 'rm -rf /'", "find -delete", "git clean -fdx", "git stash drop", "git stash clear", "git branch -D x", "git branch -d -f x", "git branch --delete --force x", "git tag -d v1", "git reflog expire --all", "git -C x reset --hard", "make && git reset --hard",
            "psql -c 'DROP TABLE x'", "psql <<'EOF'\ndelete from x;\nEOF", "echo 'truncate x' | psql", "psql -f x.sql", "sqlite3 a.db 'Delete  From x'", "mysql < x.sql", "dropdb x",
            "gh pr comment 1 -b x", "gh pr review 1 --approve", "gh pr edit 1", "gh pr close 1", "gh issue create", "gh issue comment 1", "mail -s x a@example.com", "sendmail x", "curl -d x https://hooks.slack.com/x", "osascript -e 'tell application \"Mail\" to send'",
        ]);
    }

    #[test]
    fn some_have_to_be_asked_of_git() {
        let push = |remote: Option<&str>, from: Option<&str>, to: Option<&str>, named: bool| Look::If(vec![Fact::Push(Push { remote: remote.map(Into::into), from: from.map(Into::into), to: to.map(Into::into), named })]);
        assert_eq!(bash("git push"), push(None, None, None, false));
        assert_eq!(bash("git push origin"), push(Some("origin"), None, None, false));
        assert_eq!(bash("git push -u origin HEAD"), push(Some("origin"), None, None, true));
        assert_eq!(bash("git push -u origin own 2>&1 | tail -3"), push(Some("origin"), Some("own"), None, true));
        assert_eq!(bash("git status && git push origin HEAD:refs/heads/main"), push(Some("origin"), None, Some("main"), true));
        all(Look::If(vec![Fact::Unsaved]), &["git reset --hard HEAD~1", "git checkout -- .", "git checkout -f", "git checkout a", "git restore a", "git restore -SW a", "git clean -fd", "git switch --discard-changes b"]);
        assert_eq!(bash("rm -rf target /tmp/x"), Look::If(vec![Fact::Inside(vec!["target".into(), "/tmp/x".into()])]));
        assert_eq!(bash("find build -delete"), Look::If(vec![Fact::Inside(vec!["build".into()])]));
        assert_eq!(bash("git pushit"), Look::If(vec![Fact::Alias("pushit".into())]));
    }

    #[test]
    fn a_pull_request_that_tells_nobody() {
        let pull = |repo: Option<&str>, texts: &[&str]| Look::If(vec![Fact::Pull { repo: repo.map(Into::into), texts: texts.iter().map(|t| t.to_string()).collect() }]);
        assert_eq!(bash("gh pr create --title 'A door' --body \"$(cat <<'EOF'\nIt has `a` handle.\n\nCo-Authored-By: X <noreply@example.com>\nEOF\n)\""), pull(None, &[]));
        assert_eq!(bash("gh pr create -t x -F body.md -R a/b"), pull(Some("a/b"), &["body.md"]));
        all(Look::Held, &[
            "gh pr create --fill", "gh pr create -t x -b 'for @somebody'", "gh pr create -t x -b y --reviewer z", "gh pr create -t x -b y -a z", "gh pr create -t x -b \"$BODY\"", "gh pr create -t x -b \"$(git log)\"", "cd x && gh pr create -t x -b y", "gh pr create --web",
        ]);
    }

    #[test]
    fn connectors_say_it_in_their_name() {
        for (name, held) in [
            ("mcp__mail__send_message", true), ("mcp__chat__sendMessage", true), ("mcp__git__merge_pull_request", true), ("mcp__git__push_files", true), ("mcp__git__create_or_update_file", true), ("mcp__shop__place-order", true),
            ("mcp__mail__search_threads", false), ("mcp__shop__list_orders", false), ("mcp__docs__get_doc", false), ("mcp__tether__room_write", false), ("mcp__tether__shelf_ask", false), ("mcp__x__postal_code", false),
        ] {
            assert_eq!(look(name, &Value::Null) == Look::Held, held, "{name}");
        }
    }

    #[test]
    fn powershell_is_read_too() {
        let ps = |c: &str| look("PowerShell", &serde_json::json!({ "command": c }));
        assert_eq!(ps("git push `\n --force"), Look::Held);
        assert_eq!(ps("Get-ChildItem | Select-Object -First 3"), Look::Free);
        assert_eq!(ps(r"Remove-Item -Recurse -Force .\target"), Look::If(vec![Fact::Inside(vec!["./target".into()])]));
        assert_eq!(ps("Set-Location x; git push"), Look::Held);
    }

    #[test]
    fn a_text_that_nobody_can_take_apart_ends_nothing() {
        for c in ["(".repeat(60_000), "$(".repeat(30_000), "`".repeat(60_001), "'".into(), "<<".repeat(1000), "\\".into(), "$".into(), "a() { b; }".into(), "cat <<EOF".into(), "é$(ü".into(), "x".repeat(70_000)] {
            let short: String = c.chars().take(20).collect();
            assert_eq!(bash(&c), Look::Free, "{short}");
            assert_ne!(bash(&format!("git push {c}")), Look::Free, "{short}");
        }
    }
}
