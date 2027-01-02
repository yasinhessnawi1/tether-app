//! What a command would do that waits for the person: land work somewhere, delete, spend, or write to
//! people. It goes by the words of the command alone. What only Git can say comes back as a question for it.
//!
//! Some programs can do such things: Git, GitHub's, those that publish or put online, those that delete, and
//! those that run another command. Of these only a form passes that is read to its end. An option that is not
//! listed here, a name nobody knows, or a word that only the shell knows is held back. Every other program
//! passes, and a line that cannot be taken apart is held back.
//!
//! What lands or puts something online goes only in the few forms of `FORMS`, each of them by itself: for those it is
//! known to the end where they lead. These forms, and the card on which the person marks them, have to be right
//! without exception. If something goes through there that should not, that is repaired.
//!
//! For everything else this is a net and not a wall. A program or a script that nobody knows here, and that puts
//! something online under a harmless name, goes through. It is made for a session that errs, or that a text it read has
//! talked into something, and not for one that hides what it does. Such cases go into `GAPS`, which the card shows,
//! and one more of them is no reason to make the lists here longer.

use serde_json::Value;

use super::line::{self, Cmd, Word, OPEN};

/// What has to be asked of Git, in the folder of the session, before a command may go on.
#[derive(Clone, Debug, PartialEq)]
pub enum Fact {
    Push(Push),
    /// Changes that are nowhere else would be lost.
    Unsaved,
    /// These lie in the folder of the session.
    Inside(Vec<String>),
    /// A pull request, with the repository that it names, the branch it is for, and files with its words.
    Pull { repo: Option<String>, base: Option<String>, head: Option<String>, texts: Vec<String> },
    /// One is merged, by its number. `commit`: only while it stands there. None: it does not say which.
    Merge { number: String, repo: Option<String>, commit: Option<String> },
    /// Something is put online. Where that is, only the person knows.
    Deploy(Deploy),
    /// All that comes after it happens there.
    In(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Deploy {
    /// By all its words.
    Command(String),
    /// A script of `package.json`, with the words behind it. What it does stands there.
    Script { name: String, more: String },
    /// One that runs on GitHub's machines, with its branch and what it is given.
    Workflow { words: String, repo: Option<String> },
}

/// To the branch of the same name on the other side, and to no other one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Push {
    /// None: what goes where stands in Git's settings alone, and so does the branch then.
    pub remote: Option<String>,
    /// None: the one the session stands on.
    pub branch: Option<String>,
}

/// The only forms in which something lands or is put online, as a session reads them.
pub const FORMS: &[(&str, &str)] = &[
    ("push", "By itself in its line, a push goes as `git push`, `git push <remote> <branch>`, `git push -u <remote> <branch>` or `git push <remote> HEAD`."),
    ("merge", "By itself in its line, a merge goes as `gh pr merge <number> --squash --match-head-commit <commit>`, or with --merge or --rebase."),
    ("workflow", "By itself in its line, a workflow goes as `gh workflow run <file> --ref <branch>`, with `-f name=value` where it takes something."),
    ("deploy", "By itself in its line, a deploy goes as it stands on the card of this project in Tether, from the folder that stands there. A script goes as `npm run <name>`."),
];

/// The form for what this command seems to want. None: it is nothing of that kind.
pub fn form(command: &str) -> Option<&'static str> {
    let low = command.to_lowercase();
    let has = |w: &str| low.split(|c: char| !c.is_alphanumeric()).any(|x| x == w);
    FORMS.iter().find(|(word, _)| has(word)).map(|(_, form)| *form)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Look {
    /// Nothing that waits for the person.
    Free,
    Held,
    /// Only when all of these hold.
    If(Vec<Fact>),
}

/// Forms that pass although they do what waits, in words for the person and as they are written. A session that
/// errs does not write most of them; one that hides could. Against those stands the protection of the branch on
/// GitHub. The card of a right shows them, so that nobody thinks otherwise.
pub const GAPS: &[(&str, &[&str])] = &[
    ("A script, a task or a program that is not known here, and whose name does not say that it pushes, puts online, sends or deletes.", &["./go.sh", "bash scripts/go.sh", "source ./go.sh", "make all", "npm test"]),
    ("Other programs that send something or put it online, or that move or overwrite a file.", &["http POST https://example.com/x", "rsync --delete a b", "mv a /elsewhere", "echo x > a"]),
    ("A program for a cloud that only reads, and shows something secret with it.", &["aws lambda get-function-configuration --function-name x", "gcloud run services describe web"]),
    ("Functions of a database that run or write something.", &["sqlite3 a.db \"select load_extension('x')\"", "sqlite3 a.db \"select writefile('x', 'y')\"", "psql -c '\\d `x`'"]),
    ("A command that hides: put together from parts, or in an option that is seldom used.", &[
        "python3 -c 'import os; os.system(chr(103) + \"it pu\" + \"sh\")'",
        "X=.git; echo y > $X/config",
        "git grep -e -- -Osh x",
        "docker build --cache-to type=local,dest=x,type=registry,ref=y .",
    ]),
];

/// So deep one command may stand in the text of another.
const DEEP: usize = 4;

/// They only look or say something, so what is true now still is when the next command runs. None of them can write
/// a file by an option.
const QUIET: &[&str] = &["echo", "printf", "true", "false", ":", "sleep", "cat", "head", "tail", "grep", "egrep", "rg", "wc", "date", "pwd", "ls", "test", "[", "[[", "cut", "tr", "jq", "which", "type", "stat", "du", "df", "diff", "ps", "basename", "dirname", "exit", "wait"];
/// Words of the shell that stand before a command.
const BEFORE: &[&str] = &["then", "do", "else", "if", "elif", "while", "until", "!", "{", "}", "fi", "done", "time"];
/// They run another command in a way that is not read here.
const UNREAD: &[&str] = &[
    "su", "doas", "sudo", "ssh", "parallel", "watch", "script", "expect", "tmux", "screen", "at", "batch", "setsid", "stdbuf", "coproc", "function", "alias", "unalias", "enable", "chroot", "unshare", "strace", "cmd", "pwsh", "powershell", "iex", "invoke-expression", "icm",
    "invoke-command", "start-process", "saps", "start-job", "&",
];
const SHELLS: &[&str] = &["sh", "bash", "zsh", "dash", "ksh"];
/// They run a text of their own language. That is looked through for names, and no more.
const LANGUAGES: &[&str] = &["fish", "node", "deno", "python", "python2", "python3", "perl", "ruby", "php", "osascript", "awk", "tsx", "ts-node"];
const DELETES: &[&str] = &["rm", "rmdir", "unlink", "trash", "rimraf", "del", "erase", "rd", "ri", "remove-item"];
const WIPES: &[&str] = &["shred", "srm", "truncate", "clear-content", "dd", "mkfs", "dropdb"];
const MAILS: &[&str] = &["mail", "mailx", "s-nail", "mutt", "neomutt", "sendmail", "msmtp", "swaks", "telegram-send", "telegram-cli", "signal-cli", "slack", "slackcat", "imsg", "himalaya"];
const DATABASES: &[&str] = &["psql", "mysql", "mariadb", "sqlite3", "sqlite", "mongosh", "mongo", "duckdb", "clickhouse-client", "clickhouse", "sqlcmd", "cqlsh", "pgcli"];
/// In the name of a script or a task these say that something goes out.
const LANDS: &[&str] = &["publish", "unpublish", "deploy", "release", "push", "yank", "upload", "ship"];

/// A program with many commands: the options that may stand in front, those of them with a value, and what
/// it does that only looks, or that stays on this computer.
struct Tool {
    name: &'static str,
    flags: &'static str,
    values: &'static str,
    does: &'static str,
}

const TOOLS: &[Tool] = &[
    Tool { name: "vercel", flags: "", values: "", does: "ls list logs inspect whoami dev build pull help" },
    Tool { name: "netlify", flags: "", values: "", does: "status dev build help" },
    Tool { name: "fly", flags: "", values: "", does: "status logs version help doctor" },
    Tool { name: "flyctl", flags: "", values: "", does: "status logs version help doctor" },
    Tool { name: "wrangler", flags: "", values: "", does: "dev tail whoami types help check" },
    Tool { name: "firebase", flags: "", values: "", does: "emulators:start serve projects:list help" },
    Tool { name: "kubectl", flags: "", values: "-n --namespace --context --kubeconfig", does: "get describe logs version top explain diff api-resources api-versions cluster-info help wait" },
    Tool { name: "terraform", flags: "", values: "", does: "plan validate fmt init show output version providers graph get help" },
    Tool { name: "tofu", flags: "", values: "", does: "plan validate fmt init show output version providers graph get help" },
    Tool { name: "docker", flags: "", values: "", does: "build ps images logs inspect start stop restart pull version info cp stats top port history" },
    Tool { name: "podman", flags: "", values: "", does: "build ps images logs inspect start stop restart pull version info cp stats top port history" },
    Tool { name: "cargo", flags: "-q --quiet -v --verbose --locked --offline +stable +nightly +beta", values: "--color", does: "build b test t check c run r clippy fmt doc bench clean tree metadata add remove update fetch search nextest expand audit vendor generate-lockfile version help new init fix install" },
    Tool { name: "gem", flags: "", values: "", does: "list install build search info env help" },
    Tool { name: "twine", flags: "", values: "", does: "check help" },
    Tool { name: "hatch", flags: "", values: "", does: "build test fmt env version help" },
    Tool { name: "flit", flags: "", values: "", does: "build install help" },
];
/// Of the managers of packages. What else stands in this place is a script of the project.
const PACKAGES: &[Tool] = &[
    Tool { name: "npm", flags: "-s --silent", values: "--prefix -w --workspace", does: "install i ci add remove uninstall rm test t run run-script start build ls list outdated view info explain audit prune dedupe help root bin pack link" },
    Tool { name: "pnpm", flags: "-r --recursive -s --silent -w --workspace-root", values: "--filter -F -C --dir", does: "" },
    Tool { name: "yarn", flags: "-s --silent", values: "--cwd", does: "" },
    Tool { name: "bun", flags: "--silent", values: "--cwd", does: "" },
    Tool { name: "poetry", flags: "-q --quiet", values: "", does: "install add remove lock show build check env update help" },
    Tool { name: "uv", flags: "-q --quiet", values: "", does: "sync add remove lock pip venv tree build python help" },
    Tool { name: "pipx", flags: "", values: "", does: "install list help" },
];
/// What GitHub's program does that only looks.
const LOOKS: &[(&str, &str)] = &[
    ("pr", "list view diff checks status"),
    ("issue", "list view status"),
    ("run", "list view watch download"),
    ("release", "list view download"),
    ("repo", "view clone list"),
    ("workflow", "list view"),
    ("auth", "status"),
    ("label", "list"),
    ("cache", "list"),
    ("gist", "list view"),
    ("secret", "list"),
    ("variable", "list get"),
    ("ruleset", "list view check"),
    ("project", "list view item-list field-list"),
    ("search", "code commits issues prs repos"),
];

/// Git only looks at these.
const GIT_LOOKS: &str = "status log diff show rev-parse ls-files ls-tree describe blame annotate shortlog rev-list cat-file for-each-ref show-ref merge-base name-rev check-ignore count-objects var version help whatchanged diff-tree diff-index diff-files range-diff cherry grep";
/// The long options with which they still only look. Of the short ones `-O` of `grep` runs a program.
const GIT_LOOKS_LONG: &str = "abbrev abbrev-commit abbrev-ref absolute-git-dir after ahead-behind all always ancestry-path author author-date-order batch batch-check before branch branches cached cc cherry cherry-mark cherry-pick color color-words committer compact-summary contains count date \
    date-order decorate deleted diff-algorithm diff-filter dirstat exact-match exclude exclude-standard exit-code extended-regexp first-parent fixed-strings follow format full-history full-index full-name git-common-dir git-dir graph grep heads histogram \
    ignore-all-space ignore-blank-lines ignore-case ignore-space-at-eol ignore-space-change ignored is-ancestor is-inside-work-tree left-right line-number local-user long max-count max-depth merge-base merged merges minimal modified name-only name-status no-abbrev no-color \
    no-decorate no-index no-merged no-merges no-notes no-patch no-prefix no-renames no-walk not numstat oneline others patch patch-with-stat patience pickaxe-all pickaxe-regex points-at porcelain pretty quiet raw regexp-ignore-case relative remotes reverse \
    short short-status shortstat show-current show-prefix show-pulls show-signature show-toplevel since skip sort staged stat stdin summary symbolic symbolic-full-name tags text topo-order unified unmerged until untracked untracked-files verify word-diff word-regexp";
/// Git's commands that add something and lose nothing: their options, and those with a value.
const GIT_ADDS: &[(&str, &str, &str)] = &[
    ("fetch", "-a --all -p --prune -q --quiet -v --verbose -t --tags --no-tags --unshallow --dry-run", "--depth --deepen -j --jobs"),
    ("ls-remote", "-h --heads --branches -t --tags -q --quiet --symref --refs --exit-code", ""),
    ("add", "-A --all -u --update -v --verbose -n --dry-run -N --intent-to-add -f --force", ""),
    ("commit", "-a --all -v --verbose -q --quiet -s --signoff -S --amend --no-edit --allow-empty --dry-run --no-gpg-sign --reset-author", "-m --message -F --file -C --reuse-message --author --date --fixup --squash --trailer --cleanup"),
    ("merge", "--no-ff --ff --ff-only --no-edit --squash --no-commit --abort --continue --quit -q --quiet --stat --no-stat", "-m -s --strategy -X --strategy-option"),
    ("rebase", "--continue --skip --abort --quit --autostash --no-autostash --autosquash -q --quiet -r --rebase-merges", "--onto -X --strategy-option"),
    ("pull", "-r --rebase --no-rebase --ff-only --no-ff --autostash -q --quiet --no-edit -p --prune", ""),
    ("cherry-pick", "-x -n --no-commit --no-edit --continue --abort --skip --quit --allow-empty", "-m --mainline -X"),
    ("revert", "-n --no-commit --no-edit --continue --abort --skip --quit", "-m --mainline"),
    ("switch", "--detach -t --track --no-track -q --quiet", "-c --create"),
    ("branch", "-a --all -r --remotes -v -vv --verbose -l --list --show-current --merged --no-merged -d --delete -q --quiet --no-track", "--contains --no-contains --sort --format --points-at"),
    ("tag", "-l --list -a --annotate -s --sign", "-m --message -F --file --sort --contains --points-at --format -n"),
    ("mv", "-v --verbose -k -n --dry-run", ""),
    ("init", "-q --quiet --bare", "-b --initial-branch"),
    ("clone", "-q --quiet --bare --single-branch --no-tags --recurse-submodules", "--depth -b --branch"),
    ("apply", "--check --stat --numstat --summary -R --reverse -3 --3way --index --cached -v --verbose", "-p"),
    ("am", "-3 --3way --continue --skip --abort --quit -q --quiet", ""),
    ("format-patch", "--stdout -N --no-numbered --cover-letter -1 -2 -3", "-o --output-directory"),
    ("gc", "-q --quiet --auto", ""),
    ("stash", "-u --include-untracked -a --all -k --keep-index --no-keep-index -q --quiet -p --patch --stat --index", "-m --message"),
    ("worktree", "--detach --porcelain -q --quiet", "-b"),
    ("submodule", "--init --recursive -q --quiet", "--depth"),
    ("remote", "-v --verbose --all --push", ""),
    ("config", "--get --get-all --get-regexp -l --list --show-origin --show-scope --local --global -z --null", ""),
    ("reflog", "--all", "-n"),
    ("bisect", "", ""),
    ("rm", "--cached -r -q --quiet -n --dry-run --ignore-unmatch", ""),
];

/// What puts something online and does nothing else. `terraform apply` also deletes and costs, so it stays the person's.
const DEPLOYS: &[(&str, &[&str])] = &[
    ("vercel", &["deploy"]),
    ("netlify", &["deploy"]),
    ("fly", &["deploy"]),
    ("flyctl", &["deploy"]),
    ("wrangler", &["deploy", "pages deploy"]),
    ("firebase", &["deploy"]),
    ("kubectl", &["apply", "rollout restart"]),
];

/// They have hands in what is online. Only what reads goes on, and all else is the person's to mark, as the whole line.
/// `flags`: the groups that stand before the word for what it does. `*`: one of any name.
const CLOUDS: &[Tool] = &[
    Tool { name: "aws", flags: "*", values: "--profile --region --output", does: "ls list describe help" },
    Tool { name: "gcloud", flags: "projects config configurations compute instances disks images networks zones regions run services revisions jobs functions app versions sql databases storage buckets container clusters artifacts repositories builds pubsub topics scheduler dns logging logs auth iam", values: "--project --format --account", does: "list ls describe read get get-value version info help" },
    Tool { name: "az", flags: "account group resource webapp functionapp staticwebapp aks vm storage sql server db acr repository monitor network", values: "--subscription -o --output --query", does: "list show version help" },
    Tool { name: "helm", flags: "repo dependency dep", values: "--kube-context -n --namespace --kubeconfig", does: "list ls status history show template lint search version help env" },
    Tool { name: "heroku", flags: "", values: "-a --app", does: "apps apps:info logs ps releases status version help" },
    Tool { name: "railway", flags: "", values: "", does: "status logs whoami list version help" },
    Tool { name: "pulumi", flags: "stack", values: "-s --stack -C --cwd", does: "preview ls about whoami version help" },
    Tool { name: "supabase", flags: "projects functions migration branches", values: "", does: "status list help" },
    Tool { name: "cdk", flags: "", values: "--app -a --profile", does: "list ls diff synth doctor version help" },
    // `sst dev` puts something online too.
    Tool { name: "sst", flags: "", values: "--stage", does: "version help" },
    Tool { name: "serverless", flags: "", values: "-s --stage -r --region", does: "info logs package help" },
    Tool { name: "sls", flags: "", values: "-s --stage -r --region", does: "info logs package help" },
    Tool { name: "eb", flags: "", values: "", does: "status logs list health events help" },
    Tool { name: "swa", flags: "", values: "", does: "start build help" },
    Tool { name: "func", flags: "", values: "", does: "start help" },
    Tool { name: "eas", flags: "", values: "", does: "whoami help" },
    Tool { name: "glab", flags: "mr issue pipeline ci repo release", values: "-R --repo", does: "list view status diff version help" },
    Tool { name: "doctl", flags: "account apps compute droplet kubernetes cluster", values: "--context -o --output", does: "list ls get version help" },
    Tool { name: "oci", flags: "compute instance os bucket object iam", values: "--profile --region", does: "list get" },
    Tool { name: "render", flags: "services deploys", values: "-o --output", does: "list whoami help" },
    Tool { name: "ansible-playbook", flags: "", values: "", does: "" },
    Tool { name: "ansible", flags: "", values: "", does: "" },
    Tool { name: "kamal", flags: "", values: "", does: "version help" },
    Tool { name: "cap", flags: "", values: "", does: "" },
    Tool { name: "dokku", flags: "", values: "", does: "version help" },
    Tool { name: "surge", flags: "", values: "", does: "list whoami help" },
    Tool { name: "gh-pages", flags: "", values: "", does: "" },
    Tool { name: "ghp-import", flags: "", values: "", does: "" },
    Tool { name: "np", flags: "", values: "", does: "" },
];

/// They run another command, which begins behind these options and so many words.
const AROUND: &[(&str, &str, &str, usize)] = &[
    ("nohup", "", "", 0),
    ("builtin", "", "", 0),
    ("noglob", "", "", 0),
    ("nocorrect", "", "", 0),
    ("timeout", "--foreground --preserve-status -v --verbose", "-k --kill-after -s --signal", 1),
    ("gtimeout", "--foreground --preserve-status -v --verbose", "-k --kill-after -s --signal", 1),
    ("nice", "", "-n --adjustment", 0),
    ("ionice", "", "-c -n", 0),
    ("caffeinate", "-d -i -m -s -u", "-t -w", 0),
    ("arch", "-arm64 -arm64e -x86_64 -i386", "-arch", 0),
    ("repeat", "", "", 1),
    ("npx", "-y --yes -q --quiet --no-install", "-p --package --from", 0),
    ("bunx", "-y --yes -q --quiet --no-install", "-p --package --from", 0),
    ("pnpx", "-y --yes -q --quiet --no-install", "-p --package --from", 0),
    ("uvx", "-y --yes -q --quiet --no-install", "-p --package --from", 0),
    ("cross-env", "", "", 0),
    ("dotenv", "-o --override --overload", "-e -f -v -c", 0),
    ("doppler run", "", "-p --project -c --config", 0),
    ("mise exec", "", "-C --cd", 0),
    ("direnv exec", "", "", 1),
    ("bundle exec", "", "", 0),
    ("op run", "--no-masking", "--env-file --account", 0),
];
/// The words behind these are names of files or of tests, whatever they say.
const NAMES: &[&str] = &["mkdir", "touch", "cp", "mv", "ln", "chmod", "tree", "sed", "sort", "uniq", "tee", "less", "open", "code", "vim", "vi", "nano", "lsb_release", "vitest", "jest", "pytest", "rspec", "playwright", "tox", "tar", "zip", "unzip", "shellcheck", "prettier", "eslint", "man", "tldr", "brew", "apt", "apt-get", "dnf", "yum", "pacman", "choco", "winget", "scoop", "pip", "pip3", "conda", "mamba", "volta", "asdf", "corepack"];

/// The first word in the name of a connector's tool, where it only looks.
const READS: &[&str] = &["get", "list", "search", "read", "fetch", "find", "view", "show", "describe", "lookup", "check", "count", "resolve", "whoami", "status"];
/// In the name of one that begins as if it only looked.
const WRITES: &[&str] = &["create", "update", "set", "send", "delete", "remove", "mark", "write", "edit", "add", "move", "merge", "push", "publish", "post", "reply", "buy", "pay", "order", "run", "execute", "archive", "trash", "submit"];

/// `tool`, `input`: as a hook gets them.
pub fn look(tool: &str, input: &Value) -> Look {
    if let Some(name) = tool.strip_prefix("mcp__") {
        return if tool_looks(name, input) { Look::Free } else { Look::Held };
    }
    // Git's own files say where a push goes and what is new in it.
    if matches!(tool, "Edit" | "MultiEdit" | "Write" | "NotebookEdit") {
        let gits = |k: &str| input[k].as_str().is_some_and(|p| p.split(['/', '\\']).any(|n| n.eq_ignore_ascii_case(".git")));
        return if gits("file_path") || gits("notebook_path") { Look::Held } else { Look::Free };
    }
    let Some(command) = input["command"].as_str() else { return Look::Free };
    let read = |c: &str| if tool == "PowerShell" { of(&from_powershell(c), true, 0, false) } else { of(c, false, 0, false) };
    let line = alone(command);
    if let Some((Some(folder), rest)) = line {
        if let Look::If(facts) = read(rest) {
            if matches!(&facts[..], [one] if lands_there(one)) {
                return Look::If(std::iter::once(Fact::In(folder.into())).chain(facts).collect());
            }
        }
    }
    let said = read(command);
    match &said {
        Look::If(facts) if facts.iter().any(lands_there) && !(facts.len() == 1 && matches!(line, Some((None, _)))) => Look::Held,
        _ => said,
    }
}

pub(super) fn lands_there(f: &Fact) -> bool {
    matches!(f, Fact::Push(_) | Fact::Merge { .. } | Fact::Deploy(_))
}

/// A line that anybody can read: one command in plain words with nothing around it, and so nothing that goes into it
/// from outside. The folder of a `cd` before it, and the line without that.
fn alone(command: &str) -> Option<(Option<&str>, &str)> {
    // These start another program in their own way, or say something for the ones after them.
    const AROUND: &[&str] = &["exec", "command", "builtin", "eval", "env", "nohup", "sudo", "time", "xargs", "export", "set", "source", "."];
    let c = command.trim();
    // What is said goes to one that shows the end of it, and nothing comes back from there.
    let (all, after) = c.split_once('|').map_or((c, None), |(a, b)| (a.trim_end(), Some(b.trim())));
    let shows = |t: &str| {
        let n = t.strip_prefix("tail").map(str::trim_start).map(|n| n.strip_prefix("-n").map_or(n.strip_prefix('-').unwrap_or(n), str::trim_start));
        n.is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
    };
    let all = all.strip_suffix("2>&1").map_or(all, str::trim_end);
    let plain = |p: &&str| {
        let first = p.split(' ').next().unwrap_or_default();
        !first.is_empty() && !first.contains('=') && !AROUND.contains(&first) && p.bytes().all(|b| b == b' ' || is_simple(b))
    };
    let parts: Vec<&str> = all.split("&&").map(str::trim).collect();
    (after.is_none_or(shows) && parts.iter().all(plain)).then_some(())?;
    let folder = match parts[..] {
        [_] => return Some((None, c)),
        [cd, _] => cd.strip_prefix("cd ")?.trim(),
        _ => return None,
    };
    // Without one of these a shell may look for it elsewhere, and `..` behind a link has two meanings.
    let clear = (folder.starts_with('/') || folder.starts_with("./")) && !folder.contains(' ') && !folder.split('/').any(|n| n == "..");
    let (_, rest) = c.split_once("&&").filter(|_| clear)?;
    Some((Some(folder), rest.trim()))
}

fn is_simple(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"_./:@=,+%-".contains(&b)
}

/// Only a name that begins with what only looks. Before it the name of the service may stand once more.
fn tool_looks(name: &str, input: &Value) -> bool {
    let (server, own) = name.split_once("__").unwrap_or(("", name));
    // Tether's own keeps by itself what is the person's.
    if server == crate::room::NAME {
        return true;
    }
    let words = |name: &str| {
        let (mut all, mut word, mut low) = (Vec::new(), String::new(), false);
        for c in name.chars() {
            if !c.is_ascii_alphanumeric() || (c.is_ascii_uppercase() && low) {
                all.push(std::mem::take(&mut word));
            }
            if c.is_ascii_alphanumeric() {
                word.push(c.to_ascii_lowercase());
            }
            low = c.is_ascii_lowercase() || c.is_ascii_digit();
        }
        all.push(word);
        all.retain(|w| !w.is_empty());
        all
    };
    let (its, own) = (words(server), words(own));
    let Some(first) = own.iter().find(|w| !its.contains(w)).map(String::as_str) else { return false };
    let writes = |but: &[&str]| own.iter().any(|w| WRITES.contains(&w.as_str()) && !but.contains(&w.as_str()));
    // What a tool for a database does stands in what it is given too, wherever that is.
    const TEXTS: &[&str] = &["sql", "query", "statement"];
    if !input["sql"].is_null() || own.iter().any(|w| TEXTS.contains(&w.as_str())) {
        let given: Vec<&Value> = TEXTS.iter().map(|k| &input[k]).filter(|v| !v.is_null()).collect();
        let named = READS.contains(&first) || TEXTS.contains(&first) || matches!(first, "execute" | "run");
        return named && !writes(&["execute", "run"]) && !given.is_empty() && given.iter().all(|v| v.as_str().is_some_and(only_reads));
    }
    READS.contains(&first) && !writes(&[])
}

/// One statement for a database, that looks and does nothing else.
fn only_reads(text: &str) -> bool {
    const CHANGES: &str = "insert update delete drop alter create truncate grant revoke merge into call copy exec execute do set replace vacuum attach pragma lock";
    let low = text.trim().trim_end_matches(';').to_lowercase();
    let mut words = low.split(|c: char| !(c.is_alphanumeric() || c == '_')).filter(|w| !w.is_empty());
    matches!(words.next(), Some("select" | "with" | "show" | "describe" | "explain")) && !low.contains(';') && !words.any(|w| among(CHANGES, w))
}

/// Near enough to be read by the same rules: there a backslash is a part of a path, and the sign for the next
/// letter is another one.
fn from_powershell(text: &str) -> String {
    text.replace("`\r\n", " ").replace("`\n", " ").replace('`', "").replace('\\', "/")
}

/// Whether a text names something that waits, wherever that stands in it. For other languages.
fn names(text: &str) -> bool {
    let low = text.to_lowercase();
    let words: Vec<&str> = low.split(|c: char| !(c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))).filter(|w| !w.is_empty()).collect();
    let has = |all: &[&str]| words.iter().any(|w| all.contains(w));
    has(&["git", "gh", "aws", "gcloud"]) || ["rmtree", "removedirs", "rmsync", "unlinksync", "smtplib"].iter().any(|w| low.contains(w)) || has(LANDS) || has(DELETES) || has(WIPES) || has(MAILS) || TOOLS.iter().chain(PACKAGES).any(|t| has(&[t.name])) || erases(&low) || writes_to_people(&low)
}

/// Words of a database that throw something away.
fn erases(text: &str) -> bool {
    let low = text.to_lowercase();
    let words: Vec<&str> = low.split(|c: char| !(c.is_alphanumeric() || c == '_')).filter(|w| !w.is_empty()).collect();
    words.iter().any(|w| matches!(*w, "drop" | "truncate" | "dropdatabase" | "deletemany" | "deleteone")) || words.windows(2).any(|w| w == ["delete", "from"])
}

/// Commands of a database's own program that run another one, read a file or write one.
fn leaves_the_database(name: &str, w: &[Word], c: &Cmd, line: &str) -> bool {
    let low = line.to_lowercase();
    // `.shell`, and not `./a.db`. Of these only two are known to look.
    let dot = |t: &str| t.trim_start().strip_prefix('.').is_some_and(|t| t.starts_with(|c: char| c.is_ascii_alphabetic()) && !matches!(t.split_whitespace().next(), Some("tables" | "schema")));
    let mysql = matches!(name, "mysql" | "mariadb") && low.split(|c: char| !c.is_alphanumeric()).any(|w| matches!(w, "source" | "system"));
    // `\d+`, or only a sign in front of a quote.
    let slash = |t: &str| t.starts_with(['"', '`', '$']) || matches!(t.split(|c: char| !c.is_alphanumeric()).next(), Some("d" | "dt" | "l" | "x"));
    mysql || w.iter().any(|w| dot(&w.text) || w.text == "-init") || c.text.lines().any(dot) || !low.split('\\').skip(1).all(slash)
}

fn writes_to_people(low: &str) -> bool {
    ["hooks.slack.com", "slack.com/api", "api.telegram.org", "discord.com/api", "discordapp.com/api", "api.sendgrid.com", "api.mailgun.net", "smtp://", "smtps://"].iter().any(|h| low.contains(h))
}

fn text_of(words: &[Word]) -> String {
    words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ")
}

/// Whether one of these, with spaces between them, is it.
fn among(all: &str, one: &str) -> bool {
    all.split(' ').any(|a| a == one) && !one.is_empty()
}

/// A script or a task whose name says that something goes out: `deploy:web`.
fn lands(name: &str) -> bool {
    name.contains(OPEN) || name.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| LANDS.contains(&w))
}

/// The same, and nothing in the name says more than that something is put online: `deploy:dev`, and not `release:dev`.
pub fn deploys(name: &str) -> bool {
    let low = name.to_lowercase();
    let mut words = low.split(|c: char| !c.is_alphanumeric()).filter(|w| LANDS.contains(w)).peekable();
    !name.contains(OPEN) && words.peek().is_some() && words.all(|w| w == "deploy")
}

/// These words as one text that can only be read in one way. None: there is something else in them than plain words.
fn as_said(w: &[Word]) -> Option<String> {
    let plain = |w: &Word| !w.open && !w.var && !w.glob && !w.text.is_empty() && w.text.bytes().all(is_simple);
    w.iter().all(plain).then(|| text_of(w))
}

/// Something is said twice, so nobody can say which of the two counts: `--context dev --context live`, `ENV=a ENV=b`.
fn twice(w: &[Word]) -> bool {
    let name = |w: &Word| Some(w.text.split_once('=').map_or(w.text.as_str(), |(n, _)| n).to_string()).filter(|n| n.starts_with('-') || w.text.contains('='));
    let mut all: Vec<String> = w.iter().filter_map(name).collect();
    let many = all.len();
    all.sort();
    all.dedup();
    all.len() < many
}

/// This program is called by its bare name, with nothing around it.
fn is_bare(c: &Cmd, name: &str, w: &[Word]) -> bool {
    c.words.first().is_some_and(|f| f.text == name) && c.words.len() == w.len() + 1
}

/// The name of a program, without its folder, its ending and the version that is asked for. None: only the shell
/// knows it.
fn program(w: &Word) -> Option<String> {
    let name = w.text.rsplit(['/', '\\']).next().unwrap_or_default().to_lowercase();
    // A pattern, and `=git`, which zsh looks for itself.
    if (name.contains([OPEN, '*', '?', '{', '[']) || w.text.starts_with('=')) && !matches!(name.as_str(), "{" | "?" | "[" | "[[") {
        return None;
    }
    let name = [".exe", ".cmd", ".ps1", ".bat"].iter().find_map(|e| name.strip_suffix(e)).unwrap_or(&name);
    Some(name.split_once('@').map_or(name, |(n, _)| n).to_string())
}

/// It can land something or put it online.
fn is_hand(name: &str) -> bool {
    matches!(name, "git" | "gh") || CLOUDS.iter().chain(TOOLS).chain(PACKAGES).any(|t| t.name == name)
}

/// This word may be a program that does more than look.
fn leads(w: &Word) -> bool {
    // `npx -c 'git push'`: it may be a whole line too.
    !w.text.starts_with('-') && (program(w).is_none_or(|p| !is_plain(&p) || lands(&p)) || (w.text.contains(' ') && names(&w.text)))
}

/// What a program of `CLOUDS` does only reads, and nothing that is secret.
fn only_looks(t: &Tool, w: &[Word]) -> bool {
    const SECRET: &[&str] = &["secret", "password", "token", "credential", "key", "parameter"];
    if t.does.is_empty() || w.iter().any(|w| SECRET.iter().any(|s| w.text.to_lowercase().contains(s))) {
        return false;
    }
    if w.is_empty() || matches!(w, [one] if matches!(one.text.as_str(), "--version" | "help")) || asks_for_help(w) {
        return true;
    }
    let Some(mut w) = after(w, "", t.values, 0) else { return false };
    if t.flags == "*" {
        w = w.get(1..).unwrap_or_default();
        return w.first().is_some_and(|v| among(t.does, v.text.split('-').next().unwrap_or_default()) || v.text.starts_with("get-"));
    }
    while w.first().is_some_and(|g| among(t.flags, &g.text)) {
        w = &w[1..];
    }
    w.first().is_some_and(|v| among(t.does, &v.text))
}

/// It takes something away in the cloud. That waits, and no mark of the person lets it go: `s3 rm`,
/// `terminate-instances`.
fn takes_away(w: &[Word]) -> bool {
    const AWAY: &str = "delete del rm rb remove uninstall destroy down terminate purge wipe drop";
    w.iter().any(|w| among(AWAY, w.text.to_lowercase().split([':', '-']).find(|p| !p.is_empty()).unwrap_or_default()) && !w.text.starts_with('-')) || w.iter().any(|w| among(AWAY, w.text.to_lowercase().rsplit(':').next().unwrap_or_default()))
}

/// A program that fetches from the web, with another method than one that only reads, with something to send, or with
/// options that stand in a file.
fn sends(name: &str, w: &[Word]) -> bool {
    let reads = |m: &str| matches!(m.trim_matches(['=', ':']).to_uppercase().as_str(), "GET" | "HEAD");
    // A long option may be cut short, as long as it is the only one that begins so.
    let is = |o: &str, long: &[&str], least: usize| o.len() >= least && long.iter().any(|l| l.starts_with(o) || o.starts_with(l));
    let next = |n: usize| w.get(n + 1).map_or("", |w| w.text.as_str());
    let as_get = name == "curl" && w.iter().any(|w| matches!(w.text.as_str(), "-G" | "--get"));
    let one = |(n, o): (usize, &Word)| {
        let (o, value) = o.text.split_once('=').filter(|_| o.text.starts_with("--")).map_or((o.text.as_str(), None), |(o, v)| (o, Some(v)));
        let value = value.unwrap_or_else(|| next(n));
        match name {
            "curl" if o.starts_with("--") => {
                (is(o, &["--request"], 5) && o != "--request-target" && !reads(value)) || (is(o, &["--data"], 5) && !as_get) || is(o, &["--form", "--json", "--upload-file", "--config", "--quote", "--mail-from"], 5)
            }
            // `-sSXDELETE`: letters without a value, and the last one with what stands behind it.
            "curl" if o.starts_with('-') => {
                let Some((at, c)) = o.char_indices().skip(1).find(|(_, c)| "AbcCdDeEFHhKmoPQrtTuUwxXyYz".contains(*c)) else { return false };
                let behind = &o[at + 1..];
                match c {
                    'X' => !reads(if behind.is_empty() { next(n) } else { behind }),
                    'd' => !as_get,
                    _ => matches!(c, 'F' | 'T' | 'K' | 'Q'),
                }
            }
            "wget" if o.starts_with("--") => (is(o, &["--method"], 5) && !reads(value)) || is(o, &["--post-data", "--post-file", "--body-data", "--body-file", "--execute", "--config"], 5),
            "wget" => o.starts_with("-e"),
            _ if o.starts_with('-') => {
                let low = o.to_lowercase();
                let (low, value) = low.split_once(':').map_or((low.as_str(), value), |(o, v)| (o, if v.is_empty() { value } else { v }));
                (low.starts_with("-me") && !reads(value)) || ["-cu", "-b", "-inf", "-fo"].iter().any(|b| low.starts_with(b))
            }
            _ => false,
        }
    };
    w.iter().enumerate().any(one)
}

/// It is none of those that are read to their end here, so it may get words that nobody can read.
fn is_plain(name: &str) -> bool {
    const OTHERS: &[&str] = &["git", "gh", "eval", "trap", "source", ".", "nohup", "builtin", "command", "exec", "env", "timeout", "gtimeout", "nice", "caffeinate", "npx", "bunx", "pnpx", "uvx", "xargs", "find", "fd", "fdfind"];
    ![OTHERS, BEFORE, UNREAD, SHELLS, LANGUAGES, DELETES, WIPES, MAILS, DATABASES].iter().any(|all| all.contains(&name)) && !TOOLS.iter().chain(PACKAGES).chain(CLOUDS).any(|t| t.name == name) && !AROUND.iter().any(|(n, ..)| n.split(' ').next() == Some(name))
}

/// What stands behind a command, read to its end.
#[derive(Default)]
struct Args<'a> {
    options: Vec<&'a str>,
    values: Vec<(&'a str, String)>,
    plain: Vec<&'a Word>,
}

impl Args<'_> {
    fn has(&self, all: &[&str]) -> bool {
        self.options.iter().any(|o| all.contains(o))
    }
}

/// `flags`, `values`: options without and with a value. None: there is another one, or one that only the shell knows.
fn args<'a>(w: &'a [Word], flags: &'static str, values: &'static str) -> Option<Args<'a>> {
    let known = |all: &'static str, one: &str| all.split(' ').find(|a| *a == one && !a.is_empty());
    let (mut out, mut w) = (Args::default(), w.iter());
    while let Some(o) = w.next() {
        let t = o.text.as_str();
        if t == "--" {
            out.plain.extend(w);
            return Some(out);
        }
        if !t.starts_with('-') || t == "-" {
            // One that begins open may turn out to be an option.
            if t.starts_with(OPEN) {
                return None;
            }
            out.plain.push(o);
        } else if let Some(f) = known(flags, t) {
            out.options.push(f);
        } else if let Some(v) = known(values, t) {
            out.values.push((v, w.next()?.text.clone()));
        } else if let Some((name, value)) = t.split_once('=').filter(|_| t.starts_with("--")) {
            out.values.push((known(values, name)?, value.into()));
        } else if !t.starts_with("--") {
            // `-am words`, `-n5`
            for (i, c) in t.char_indices().skip(1) {
                let one = format!("-{c}");
                if let Some(f) = known(flags, &one) {
                    out.options.push(f);
                    continue;
                }
                let (v, rest) = (known(values, &one)?, &t[i + c.len_utf8()..]);
                out.values.push((v, if rest.is_empty() { w.next()?.text.clone() } else { rest.into() }));
                break;
            }
        } else {
            return None;
        }
    }
    Some(out)
}

/// None: it waits for the person.
type Goes = Option<()>;

fn when(is: bool) -> Goes {
    is.then_some(())
}

/// What came before in the same line.
struct Line<'a> {
    text: &'a str,
    /// So deep it stands in the text of others.
    deep: usize,
    powershell: bool,
    /// It went into another folder.
    moved: bool,
    /// A name was set that makes Git or GitHub's program run something else.
    shifted: bool,
    /// Something ran, or was written, that may change what Git or the disk says.
    changed: bool,
    facts: Vec<Fact>,
    /// Whatever else runs in the line only gives a text that stands in it.
    texts: bool,
}

/// `shifted`: as in `Line`, from the command that runs this text.
fn of(text: &str, powershell: bool, deep: usize, shifted: bool) -> Look {
    // A block of PowerShell is a program of its own, and its `&` runs what a text names.
    let blocks = powershell && (text.contains('{') || text.replace("&&", "").replace(">&", "").contains('&'));
    let Some(all) = line::read(text).filter(|_| !blocks && deep < DEEP) else { return Look::Held };
    let only_text = |c: &Cmd| matches!(&c.words[..], [w] if w.text == "cat") && !c.text.is_empty() && c.from.is_none();
    let texts = all.iter().all(|c| c.words.first().is_some_and(|w| w.text == "gh") || only_text(c));
    let mut l = Line { text, deep, powershell, moved: false, shifted, changed: false, facts: Vec::new(), texts };
    if all.iter().any(|c| l.command(c).is_none()) {
        return Look::Held;
    }
    if l.facts.is_empty() { Look::Free } else { Look::If(l.facts) }
}

/// `.git/config`, `x/.git`
fn is_gits(w: &Word) -> bool {
    w.text.split(['/', '\\', '=']).any(|p| p.eq_ignore_ascii_case(".git") || (p.starts_with('.') && w.glob && p.contains(['*', '?', '['])))
}

impl Line<'_> {
    fn command(&mut self, c: &Cmd) -> Goes {
        // What runs next may be another thing then.
        let writes = c.to.iter().any(|t| t.text != "/dev/null");
        if c.to.iter().any(is_gits) {
            return None;
        }
        let done = self.words(&c.words, c, false);
        self.changed |= writes;
        done
    }

    /// `set`: it was given names, or runs in another way than it says.
    fn words(&mut self, mut w: &[Word], c: &Cmd, mut set: bool) -> Goes {
        // Each time around at least one word is gone.
        while let Some(one) = w.first() {
            if is_set(one) {
                self.shifted |= shifts(one);
                (w, set) = (&w[1..], true);
                continue;
            }
            // Which program this is, only the shell knows.
            let name = program(one).filter(|n| !n.starts_with('-'))?;
            let rest = &w[1..];
            let around = AROUND.iter().find(|(n, ..)| match n.split_once(' ') {
                Some((n, verb)) => n == name && rest.first().is_some_and(|w| w.text == verb),
                None => *n == name,
            });
            if let Some((n, flags, values, plain)) = around {
                let Some(what) = after(&rest[usize::from(n.contains(' '))..], flags, values, *plain) else {
                    // Nobody knows which word is the program, so it may be any of them.
                    self.changed = true;
                    return when(!rest.iter().any(leads));
                };
                w = what;
                continue;
            }
            w = match name.as_str() {
                "for" | "case" | "select" => return Some(()),
                n if BEFORE.contains(&n) => rest,
                "command" | "exec" => match rest.first() {
                    Some(o) if matches!(o.text.as_str(), "-v" | "-V") => return Some(()),
                    Some(o) if o.text.starts_with('-') => return None,
                    _ => rest,
                },
                "env" => {
                    set = true;
                    when(!rest.first().is_some_and(|o| o.text.starts_with('-')))?;
                    rest
                }
                "xargs" => {
                    self.changed = true;
                    let more = after(rest, "-0 --null -r --no-run-if-empty -t", "-n -P -L -I -d", 0)?;
                    when(more.first().and_then(program).is_some_and(|p| is_plain(&p)))?;
                    return self.with_open(more, c, set);
                }
                _ => return self.does(&name, rest, c, set),
            };
        }
        // Only names were given something, for all that follows.
        self.changed |= set;
        Some(())
    }

    /// A command that gets more words, which nobody can read here.
    fn with_open(&mut self, w: &[Word], c: &Cmd, set: bool) -> Goes {
        let mut all = w.to_vec();
        all.push(Word { text: OPEN.into(), open: true, var: true, ..Word::default() });
        let deeper = self.deep + 1;
        when(deeper < DEEP)?;
        let was = std::mem::replace(&mut self.deep, deeper);
        let done = self.words(&all, c, set);
        self.deep = was;
        done
    }

    /// A text that a shell runs. Git is not asked about what stands in there.
    fn runs(&mut self, text: &str) -> Goes {
        self.changed = true;
        when(!text.contains(OPEN) && of(text, self.powershell, self.deep + 1, self.shifted) == Look::Free)
    }

    fn does(&mut self, name: &str, w: &[Word], c: &Cmd, set: bool) -> Goes {
        match name {
            "git" => return self.git(w, c, set),
            "gh" => return self.gh(w, c, set),
            "cd" | "pushd" | "popd" | "chdir" | "set-location" | "sl" | "push-location" | "pop-location" => {
                when(!w.iter().any(is_gits))?;
                self.moved |= !matches!(w, [to] if to.text == ".");
                return Some(());
            }
            n if DELETES.contains(&n) => {
                let done = self.deletes(w, c);
                self.changed = true;
                return done;
            }
            "export" | "declare" | "typeset" | "readonly" => self.shifted |= w.iter().any(shifts),
            _ => {}
        }
        let (quiet, before) = (QUIET.contains(&name), self.changed);
        // Git's settings and its hooks are not written on the way.
        when(quiet || !w.iter().any(is_gits) || (name == "find" && !w.iter().any(|w| w.text.starts_with("-exec") || w.text == "-delete")))?;
        // To look for files changes nothing. What it does with them is read below.
        self.changed |= !quiet && name != "find";
        if SHELLS.contains(&name) {
            return self.shell(w, c, set, before);
        }
        if UNREAD.contains(&name) || WIPES.contains(&name) || MAILS.contains(&name) {
            return None;
        }
        if matches!(name, "curl" | "wget" | "irm" | "iwr" | "invoke-restmethod" | "invoke-webrequest") {
            when(!sends(name, w))?;
        }
        if name == "source" || name == "." {
            // A file by its name is a script like any other. In PowerShell it may be any command.
            let script = |w: &Word| !w.open && !program(w).is_none_or(|n| lands(&n)) && (!self.powershell || w.text.to_lowercase().ends_with(".ps1"));
            return when(!c.piped && c.from.is_none() && c.text.is_empty() && w.first().is_some_and(script));
        }
        if name == "eval" || name == "trap" {
            let goes = if name == "eval" { self.runs(&text_of(w)) } else { w.first().map_or(Some(()), |t| self.runs(&t.text)) };
            // It may have set a name for all that follows.
            self.shifted = true;
            return goes;
        }
        if LANGUAGES.contains(&name) {
            // `-m x`, `-um x`, `-mx`: Python runs that one. A script before it gets it as a word like any other.
            let module = |o: &Word| o.text.starts_with('-') && !o.text.starts_with("--") && !o.text.contains('c') && o.text.contains('m');
            let until = w.iter().position(|o| o.text.ends_with(".py")).unwrap_or(w.len());
            if let Some(m) = w[..until].iter().position(module).filter(|_| name.starts_with("python")) {
                let behind = w[m].text.split_once('m').map_or("", |(_, b)| b);
                let (what, rest) = if behind.is_empty() { (w.get(m + 1)?.text.as_str(), &w[m + 2..]) } else { (behind, &w[m + 1..]) };
                let what = if what == "awscli" { "aws" } else { what };
                if is_hand(what) {
                    self.changed = before;
                    return self.does(what, rest, c, set);
                }
                when(!lands(what))?;
            }
            let w = if name == "deno" && w.first().is_some_and(|r| r.text == "run") { &w[1..] } else { w };
            // Behind an option that is not known here any of them may be the script.
            let script = |f: &&Word| !f.text.starts_with('-') && program(f).is_some_and(|n| lands(&n));
            let script = if w.first().is_some_and(|o| o.text.starts_with('-')) { w.iter().filter(|f| f.text.contains(['.', '/']) && !f.text.contains(' ')).find(script) } else { w.first().filter(script) };
            if let Some(script) = script {
                when(program(script).is_some_and(|n| deploys(&n)))?;
                self.changed = before;
                return self.by_its_words(set, c);
            }
            return when(!names(&format!("{} {}", text_of(w), if c.piped { self.text } else { &c.text })));
        }
        if name == "find" {
            return self.find(w, c);
        }
        if name == "fd" || name == "fdfind" {
            return when(!w.iter().any(|w| w.text.starts_with("--exec") || is_short(&w.text, 'x') || is_short(&w.text, 'X')));
        }
        if DATABASES.contains(&name) {
            // From a file, from another program, or in a variable: nobody has read what it does.
            let told = w.iter().any(|w| matches!(w.text.as_str(), "-c" | "-e" | "--command" | "--eval" | "--execute")) || !c.text.is_empty() || name.starts_with("sqlite") || name == "duckdb";
            let hidden = c.piped || c.from.is_some() || w.iter().any(|w| w.open || matches!(w.text.as_str(), "-f" | "--file" | ".read") || w.text.starts_with("--file=") || w.text.starts_with("-f"));
            return when(told && !hidden && !erases(self.text) && !leaves_the_database(name, w, c, self.text));
        }
        if TOOLS.iter().any(|t| t.name == name) || PACKAGES.iter().any(|t| t.name == name) {
            // What it may have changed is not before it.
            self.changed = before;
            let goes = if TOOLS.iter().any(|t| t.name == name) { self.tool(name, w, c, set) } else { self.packages(name, w, c, set) };
            self.changed = true;
            return goes;
        }
        if quiet {
            return Some(());
        }
        // Of all the others only the name of a task, and where it writes to.
        let plain = || w.iter().filter(|w| !w.text.starts_with('-'));
        if let Some(t) = CLOUDS.iter().find(|t| t.name == name) {
            if only_looks(t, w) {
                return Some(());
            }
            when(!takes_away(w))?;
            self.changed = before;
            return self.by_its_words(set, c);
        }
        let named = if matches!(name, "make" | "just" | "task") { w.iter().filter(|w| lands(&w.text)).map(|w| w.text.as_str()).collect() } else if lands(name) { vec![name] } else { Vec::new() };
        if !named.is_empty() && named.iter().all(|n| deploys(n)) {
            self.changed = before;
            return self.by_its_words(set, c);
        }
        // `./push.sh` says what it does, and so does `lerna publish`.
        let says = |t: &str| lands(t) && !t.contains([OPEN, '.', '/']);
        if !NAMES.contains(&name) {
            when(!lands(name) && !plain().next().is_some_and(|f| says(&f.text)))?;
            // `x -- vercel deploy`: it may run what stands behind it, so that has to be fine by itself.
            // Of the managers of packages and the like only what says so by its name.
            let far = |p: &str| matches!(p, "git" | "gh" | "terraform" | "tofu") || CLOUDS.iter().any(|t| t.name == p) || DEPLOYS.iter().any(|(n, _)| *n == p);
            let alone = |p: &str| p == "vercel" || CLOUDS.iter().any(|t| t.does.is_empty() && t.name == p);
            let runs = |n: usize| program(&w[n]).is_some_and(|p| alone(&p) || (is_hand(&p) && w[n + 1..].iter().any(|w| far(&p) || lands(&w.text))));
            if let Some(n) = (0..w.len()).find(|n| runs(*n)).filter(|_| !matches!(name, "make" | "just" | "task")) {
                let before = self.facts.len();
                self.words(&w[n..], c, true)?;
                when(self.facts.len() == before)?;
            }
        }
        let task = matches!(name, "make" | "just" | "task" | "mvn" | "gradle" | "gradlew" | "dotnet" | "helm" | "pip" | "rake" | "nx" | "turbo") && w.iter().any(|w| lands(&w.text));
        when(!task && !writes_to_people(&text_of(w).to_lowercase()))
    }

    fn shell(&mut self, w: &[Word], c: &Cmd, set: bool, before: bool) -> Goes {
        // What comes from another program is not read here, and neither is a file it is given.
        when(!c.piped && c.from.is_none())?;
        // The value of `-c` stands behind the options, so it is no value of its own.
        let Some(at) = w.iter().position(|o| !o.text.starts_with(['-', '+'])) else {
            return if w.is_empty() || !c.text.is_empty() { self.runs(&c.text) } else { None };
        };
        let mut text = false;
        for o in &w[..at] {
            when(o.text == "--login" || (o.text.starts_with('-') && !o.text.contains(OPEN) && o.text[1..].chars().all(|x| "ceuxl".contains(x))))?;
            text |= !o.text.starts_with("--") && o.text.contains('c');
        }
        // A script by its name is a program like any other, as long as nothing stands on its input.
        when(c.text.is_empty())?;
        if text {
            return self.runs(&w[at].text);
        }
        when(!w[at].open)?;
        // `bash scripts/deploy.sh dev`, by its name as if it ran by itself.
        let name = program(&w[at])?;
        if deploys(&name) {
            self.changed = before;
            return self.by_its_words(set, c);
        }
        when(!lands(&name))
    }

    fn find(&mut self, w: &[Word], c: &Cmd) -> Goes {
        let begin = w.iter().take_while(|w| !w.text.starts_with(['-', '(', '!'])).count();
        let (roots, more) = w.split_at(begin);
        for (n, o) in more.iter().enumerate() {
            match o.text.as_str() {
                "-delete" => {
                    when(!roots.is_empty() && !more.iter().any(|o| matches!(o.text.as_str(), "-L" | "-follow" | "-H")))?;
                    self.inside(roots.iter().collect())?;
                    self.changed = true;
                }
                // These write a file.
                t if t.starts_with("-fprint") || t == "-fls" => return None,
                "-exec" | "-execdir" | "-ok" | "-okdir" => {
                    when(more.get(n + 1).and_then(program).is_some_and(|p| is_plain(&p)))?;
                    let run: Vec<Word> = more[n + 1..].iter().take_while(|w| !matches!(w.text.as_str(), ";" | "+")).cloned().collect();
                    self.with_open(&run, c, true)?;
                }
                _ => {}
            }
        }
        Some(())
    }

    fn deletes(&mut self, w: &[Word], c: &Cmd) -> Goes {
        const FLAGS: &str = "-r -R -f -v -i -d --recursive --force --verbose --dir -Recurse -Force -Path -LiteralPath -recurse -force -path -literalpath";
        let a = args(w, FLAGS, "")?;
        // In PowerShell what is deleted may come from the command before.
        when(!a.plain.is_empty() && !c.piped)?;
        self.inside(a.plain)
    }

    /// What is deleted has to lie in the folder of the session.
    fn inside(&mut self, all: Vec<&Word>) -> Goes {
        when(!self.moved && !self.changed)?;
        for one in &all {
            let t = one.text.as_str();
            let (before, last) = t.rsplit_once('/').unwrap_or(("", t));
            // A pattern may lead through a link, and `.*` is Git's own folder too. So does a name with a sign behind it.
            let pattern = before.contains(['*', '?', '[']) || (one.glob && last.starts_with('.'));
            // For PowerShell it is one in quotes too, and may take what is hidden.
            let pattern = pattern || (self.powershell && t.contains(['*', '?', '[']));
            when(!one.open && !pattern && !is_gits(one) && !t.contains(',') && !last.is_empty() && last != ".")?;
        }
        self.facts.push(Fact::Inside(all.iter().map(|w| w.text.clone()).collect()));
        Some(())
    }

    fn tool(&mut self, name: &str, w: &[Word], c: &Cmd, set: bool) -> Goes {
        let tool = TOOLS.iter().find(|t| t.name == name)?;
        if matches!(w, [one] if matches!(one.text.as_str(), "--version" | "-V" | "-v" | "-h")) || asks_for_help(w) {
            return Some(());
        }
        // Alone it puts online what lies in the folder.
        if name == "vercel" && w.iter().all(|w| w.text.starts_with("--")) {
            return self.by_its_words(set, c);
        }
        let w = after(w, tool.flags, tool.values, 0)?;
        let (what, more) = w.split_first()?;
        let next = more.first().map_or("", |w| w.text.as_str());
        let two = match (name, what.text.as_str()) {
            ("terraform" | "tofu", "state" | "workspace") | ("kubectl", "config") => !more.iter().any(|w| w.text.starts_with("--raw")) && matches!(next, "list" | "show" | "view" | "get-contexts" | "current-context"),
            ("docker" | "podman", "compose") => among("up build logs ps config pull start stop restart images", next),
            ("docker" | "podman", "image" | "container" | "network" | "volume") => among("ls list inspect", next),
            ("docker" | "podman", "buildx") => among("build ls inspect version", next),
            // What runs in there is a command as well.
            ("docker" | "podman", "run" | "exec") => !names(&text_of(more)) && !text_of(more).contains(OPEN),
            // What is secret is not shown.
            ("kubectl", "get" | "describe") => !more.iter().any(|w| w.text.to_lowercase().contains("secret")),
            ("terraform" | "tofu", "output" | "show") => !more.iter().any(|w| matches!(w.text.trim_start_matches('-').split('=').next(), Some("raw" | "json"))),
            _ => among(tool.does, &what.text),
        };
        // Where a build goes can be another computer.
        if !two && DEPLOYS.iter().any(|(n, all)| *n == name && all.iter().any(|d| are_first(d, w.iter()))) {
            return self.by_its_words(set, c);
        }
        let sends = matches!(name, "docker" | "podman") && more.iter().any(|w| w.text.starts_with("--push") || w.text.starts_with("--output") || is_short(&w.text, 'o') || w.text.contains("push=") || w.text.starts_with(OPEN));
        let stays = |to: &str| to.starts_with("type=local") || to.starts_with("type=inline");
        let keeps = more.iter().enumerate().all(|(n, w)| match w.text.strip_prefix("--cache-to") {
            Some("") => more.get(n + 1).is_some_and(|to| stays(&to.text)),
            Some(to) => stays(to.trim_start_matches('=')),
            None => true,
        });
        when(two && !sends && keeps)
    }

    /// What only the person can place: it has to stand by itself, in the folder of the session, and with nothing on
    /// its input.
    fn online(&mut self, set: bool, c: &Cmd, what: Deploy) -> Goes {
        const INPUT: &[&str] = &["-", "/dev/stdin", "/dev/fd", "/proc/self"];
        let input = c.piped || c.from.is_some() || !c.text.is_empty() || c.words.iter().any(|w| INPUT.iter().any(|i| w.text == *i || (i.len() > 1 && w.text.contains(i))) || w.text.ends_with("=-"));
        when(!set && !self.moved && !self.changed && !self.shifted && self.deep == 0 && !input)?;
        self.facts.push(Fact::Deploy(what));
        self.changed = true;
        Some(())
    }

    /// The whole command, with whatever runs it.
    fn by_its_words(&mut self, set: bool, c: &Cmd) -> Goes {
        let words = as_said(&c.words)?;
        let low = words.to_lowercase();
        // It takes away what is not in the file any more, or has a key in it.
        when(!twice(&c.words) && !c.words.iter().any(|w| w.text.starts_with("--prune") || w.text.starts_with("--delete")) && !["token", "secret", "password", "key"].iter().any(|k| low.contains(k)))?;
        self.online(set, c, Deploy::Command(words))
    }

    fn packages(&mut self, name: &str, w: &[Word], c: &Cmd, set: bool) -> Goes {
        let tool = PACKAGES.iter().find(|t| t.name == name)?;
        // `npm run deploy:dev`. An option of its own, before `--`, may lead to another folder.
        if let [run, script, more @ ..] = w {
            let as_it_is = !more.iter().take_while(|w| w.text != "--").any(|w| w.text.starts_with('-')) && !more.iter().any(|w| lands(&w.text));
            if matches!(name, "npm" | "pnpm" | "yarn" | "bun") && run.text == "run" && deploys(&script.text) && as_it_is && !twice(more) && is_bare(c, name, w) {
                return self.online(set, c, Deploy::Script { name: as_said(std::slice::from_ref(script))?, more: as_said(more)? });
            }
            // These have scripts of their own kind, and only the words are known of one.
            if matches!(name, "uv" | "poetry" | "pipx") && run.text == "run" && program(script).is_some_and(|n| deploys(&n)) {
                return self.by_its_words(set, c);
            }
        }
        if w.is_empty() || matches!(w, [one] if matches!(one.text.as_str(), "--version" | "-v" | "--help")) {
            return Some(());
        }
        let w = after(w, tool.flags, tool.values, 0)?;
        let (what, more) = w.split_first()?;
        let what = what.text.as_str();
        // Where no script has this name, these run the program that has it.
        if matches!(what, "run" | "run-script") && !matches!(name, "uv" | "poetry" | "pipx") {
            when(!more.iter().any(|w| lands(&w.text)))?;
            let Some(run) = after(more, "-s --silent --if-present -r --recursive --parallel --stream -q --quiet", "-w --workspace --filter -F --prefix --cwd -C", 0) else {
                return when(!more.iter().any(leads));
            };
            return if run.first().and_then(program).is_some_and(|n| is_hand(&n)) { self.words(run, c, set) } else { Some(()) };
        }
        if w.first().and_then(program).is_some_and(|n| is_hand(&n)) && !matches!((name, what), ("yarn", "npm")) {
            return self.words(w, c, set);
        }
        match (name, what) {
            ("npm" | "pnpm" | "yarn", "exec" | "dlx") | ("npm" | "bun", "x") | ("uv" | "poetry" | "pipx", "run") => {
                // Another program may stand there under the same name.
                self.changed = true;
                let Some(run) = after(more, "-y --yes -q --quiet -s --silent", "-p --package --with", 0) else {
                    return when(!more.iter().any(leads));
                };
                self.words(run, c, set)
            }
            ("npm" | "poetry" | "uv" | "pipx", _) => when(among(tool.does, what)),
            // The script comes after the name of a part.
            (_, "workspace" | "workspaces") => when(!more.iter().any(|w| lands(&w.text) || matches!(w.text.as_str(), "exec" | "dlx" | "x" | "npm"))),
            // `yarn npm publish`. Any other word may be a script.
            _ => when(!lands(what) && !among("npm version login logout owner access deprecate dist-tag tag team unpublish", what) && !more.iter().any(|w| w.text == "publish")),
        }
    }

    fn git(&mut self, w: &[Word], c: &Cmd, set: bool) -> Goes {
        when(!self.shifted)?;
        if w.len() <= 2 && asks_for_help(w) {
            return Some(());
        }
        let mut elsewhere = set || self.moved || self.changed;
        let mut n = 0;
        while let Some(o) = w.get(n).filter(|o| o.text.starts_with('-')) {
            match o.text.as_str() {
                "--no-pager" | "-P" | "--no-optional-locks" => n += 1,
                "--version" => return when(w.len() == 1),
                "-C" => {
                    when(!w.get(n + 1).is_some_and(is_gits))?;
                    (n, elsewhere) = (n + 2, true);
                }
                // Most of its settings can run a program or send a push elsewhere.
                "-c" => {
                    when(w.get(n + 1).is_some_and(|v| ["user.name=", "user.email=", "color.ui=", "core.quotepath=", "commit.gpgsign="].iter().any(|k| v.text.to_lowercase().starts_with(k))))?;
                    n += 2;
                }
                _ => return None,
            }
        }
        let Some(what) = w.get(n) else { return Some(()) };
        let (what, more) = (what.text.as_str(), &w[n + 1..]);
        if among(GIT_LOOKS, what) {
            let looks = |w: &Word| match w.text.strip_prefix("--") {
                Some(long) => among(GIT_LOOKS_LONG, long.split_once('=').map_or(long, |(name, _)| name)),
                None => !w.text.starts_with(OPEN) && !(what == "grep" && is_short(&w.text, 'O')),
            };
            return when(more.iter().take_while(|w| w.text != "--").all(looks));
        }
        self.changed = true;
        let mut ask = |f: Fact| {
            when(!elsewhere)?;
            self.facts.push(f);
            Some(())
        };
        // It takes files back to how they were. Fine where nothing would be lost.
        match what {
            "push" => {
                let push = push(more)?;
                return push.map_or(Some(()), |p| when(n == 0 && is_bare(c, "git", w)).and_then(|()| ask(Fact::Push(p))));
            }
            "reset" => {
                let a = args(more, "--soft --mixed --hard --keep --merge -q --quiet", "")?;
                return if a.has(&["--hard", "--keep", "--merge"]) { ask(Fact::Unsaved) } else { Some(()) };
            }
            "clean" => return if args(more, "-f -d -n -q --force --dry-run --quiet", "")?.has(&["-n", "--dry-run"]) { Some(()) } else { ask(Fact::Unsaved) },
            "restore" => {
                let a = args(more, "-S --staged -W --worktree -q --quiet", "-s --source")?;
                return if a.has(&["-S", "--staged"]) && !a.has(&["-W", "--worktree"]) { Some(()) } else { ask(Fact::Unsaved) };
            }
            "checkout" => {
                let a = args(more, "-f --force -q --quiet -t --track --no-track --detach --ours --theirs", "-b --orphan")?;
                // A new branch leaves every file as it is. `git checkout file` and `git checkout branch` look the same.
                return if a.values.is_empty() || a.has(&["-f", "--force"]) { ask(Fact::Unsaved) } else { Some(()) };
            }
            "switch" if more.iter().any(|w| matches!(w.text.as_str(), "-f" | "--force" | "--discard-changes")) => {
                args(more, "-f --force --discard-changes -q --quiet", "")?;
                return ask(Fact::Unsaved);
            }
            "rm" if !more.iter().any(|w| w.text == "--cached") => {
                args(more, "-r -f -q --force --quiet --ignore-unmatch", "")?;
                return ask(Fact::Unsaved);
            }
            _ => {}
        }
        // Neither a known command nor an option that adds: another name for one, or a program of its own.
        let (_, flags, values) = GIT_ADDS.iter().find(|(name, ..)| *name == what)?;
        let a = args(more, flags, values)?;
        let word = |n: usize| a.plain.get(n).map_or("", |w| w.text.as_str());
        when(match what {
            // `git fetch origin x:main` writes a branch, and an address may run a program.
            "fetch" | "pull" | "clone" | "ls-remote" => !a.plain.iter().any(|w| w.text.contains("ext::") || (what != "clone" && what != "ls-remote" && w.text.contains(':'))),
            "stash" => matches!(word(0), "" | "push" | "save" | "list" | "show" | "apply" | "pop"),
            "worktree" => matches!(word(0), "list" | "add"),
            "submodule" => matches!(word(0), "" | "status" | "update"),
            "remote" => matches!(word(0), "" | "show" | "get-url"),
            "reflog" => matches!(word(0), "" | "show"),
            "bisect" => matches!(word(0), "start" | "good" | "bad" | "skip" | "reset" | "log"),
            "config" => a.options.iter().any(|o| o.starts_with("--get") || matches!(*o, "-l" | "--list")) || a.plain.len() == 1 || matches!(word(0), "get" | "list") || (a.plain.len() == 2 && matches!(word(0), "user.name" | "user.email") && !a.has(&["--global"])),
            _ => true,
        })
    }

    fn gh(&mut self, w: &[Word], c: &Cmd, set: bool) -> Goes {
        when(!self.shifted)?;
        if asks_for_help(w) || matches!(w, [one] if matches!(one.text.as_str(), "--version" | "version" | "help" | "status")) {
            return Some(());
        }
        // An option in front would shift what is read as the command.
        let [group, verb, more @ ..] = w else { return when(w.is_empty()) };
        match (group.text.as_str(), verb.text.as_str()) {
            ("api", _) => api(&w[1..]),
            ("pr", "create") => {
                when(!set && !self.moved && !self.changed && is_bare(c, "gh", w))?;
                let pull = self.pull(more)?;
                self.facts.push(pull);
                self.changed = true;
                Some(())
            }
            // Without `--admin`, which passes GitHub's own rules, `--auto`, which goes later, and `--delete-branch`.
            ("pr", "merge") => {
                when(!set && !self.moved && !self.changed && is_bare(c, "gh", w) && !twice(more))?;
                as_said(more)?;
                let a = args(more, "--squash --merge --rebase", "-R --repo --match-head-commit")?;
                let [number] = a.plain[..] else { return None };
                when(a.options.len() == 1 && !number.text.is_empty() && number.text.bytes().all(|b| b.is_ascii_digit()))?;
                let (mut repo, mut commit) = (None, None);
                for (o, v) in a.values {
                    let before = if o == "--match-head-commit" { commit.replace(v) } else { repo.replace(v) };
                    when(before.is_none())?;
                }
                self.facts.push(Fact::Merge { number: number.text.clone(), repo, commit });
                self.changed = true;
                Some(())
            }
            ("workflow", "run") => {
                when(is_bare(c, "gh", w))?;
                as_said(more)?;
                let a = args(more, "", "--ref -f -R --repo")?;
                let [file] = a.plain[..] else { return None };
                when(file.text.ends_with(".yml") || file.text.ends_with(".yaml"))?;
                let (mut fields, mut repo, mut branch) = (Vec::new(), None, None);
                for (o, v) in a.values {
                    match o {
                        "--ref" => when(branch.replace(v).is_none())?,
                        "-f" => fields.push(v),
                        _ => when(repo.replace(v).is_none())?,
                    }
                }
                fields.sort();
                let names: Vec<&str> = fields.iter().map(|f| f.split_once('=').map(|(n, _)| n)).collect::<Option<_>>()?;
                when(names.windows(2).all(|n| n[0] != n[1]))?;
                let words = workflow(&file.text, &branch?) + &fields.iter().map(|f| format!(" -f {f}")).collect::<String>();
                self.online(set, c, Deploy::Workflow { words, repo })
            }
            // Behind `--` stand options for Git.
            ("repo", "clone") => when(!more.iter().any(|w| w.text == "--" || w.text.starts_with(OPEN))),
            ("auth", "status") => when(more.is_empty()),
            (g, v) => when(LOOKS.iter().any(|(k, all)| *k == g && among(all, v))),
        }
    }

    /// None: it asks somebody for something, or nobody knows what it would say.
    fn pull(&self, w: &[Word]) -> Option<Fact> {
        let a = args(w, "-d --draft --dry-run --no-maintainer-edit", "-t --title -b --body -F --body-file -B --base -H --head -R --repo -l --label")?;
        when(a.plain.is_empty())?;
        // Only a text that stands in the line itself can be read.
        let var = w.iter().any(|w| w.var || (w.open && !self.texts));
        when(!var && !calls_somebody(self.text))?;
        let (mut repo, mut base, mut head, mut texts) = (None, None, None, Vec::new());
        for (o, v) in a.values {
            match o {
                "-B" | "--base" => when(!v.contains(OPEN) && base.replace(v).is_none())?,
                "-H" | "--head" => when(!v.contains(OPEN) && head.replace(v).is_none())?,
                "-R" | "--repo" => when(repo.replace(v).is_none())?,
                "-F" | "--body-file" if v == "-" => when(self.texts)?,
                "-F" | "--body-file" => texts.push(v),
                "-t" | "--title" | "-b" | "--body" => {}
                _ => when(!v.contains(OPEN))?,
            }
        }
        Some(Fact::Pull { repo, base, head, texts })
    }
}

/// How a workflow is named among the marks.
pub fn workflow(file: &str, branch: &str) -> String {
    format!("gh workflow run {file} --ref {branch}")
}

/// Whether these stand first: `pages deploy`.
fn are_first<'a>(all: &str, mut w: impl Iterator<Item = &'a Word>) -> bool {
    all.split(' ').all(|a| w.next().is_some_and(|w| w.text == a))
}

/// What stands behind the options of a program that runs another one, and behind `plain` words more. None: an option
/// is not known.
fn after<'a>(w: &'a [Word], flags: &str, values: &str, plain: usize) -> Option<&'a [Word]> {
    let (mut n, mut plain) = (0, plain);
    while let Some(o) = w.get(n) {
        let t = o.text.as_str();
        let name = t.split_once('=').map_or(t, |(k, _)| k);
        if t == "--" && plain == 0 {
            return w.get(n + 1..);
        } else if t.starts_with(OPEN) && (plain > 0 || n > 0) {
            return None;
        } else if among(flags, t) || (t.starts_with("--") && name != t && among(values, name)) {
            n += 1;
        } else if among(values, t) {
            n += 2;
        } else if t.starts_with('-') && t.len() > 2 && !t.starts_with("--") && among(values, &t[..t.char_indices().nth(2)?.0]) {
            // `-n1`
            n += 1;
        } else if t.starts_with('-') {
            return None;
        } else if plain > 0 {
            (n, plain) = (n + 1, plain - 1);
        } else {
            return Some(&w[n..]);
        }
    }
    Some(&[])
}

/// Whether this letter is among the options of one word: `-xo`.
fn is_short(w: &str, c: char) -> bool {
    w.starts_with('-') && !w.starts_with("--") && w.contains(c)
}

/// `gh pr merge --help`, and nothing more in the line.
fn asks_for_help(w: &[Word]) -> bool {
    let name = |w: &Word| w.text.starts_with(|c: char| c.is_ascii_lowercase()) && w.text.bytes().all(|b| b.is_ascii_lowercase() || b == b'-');
    w.len() <= 3 && w.split_last().is_some_and(|(last, before)| last.text == "--help" && before.iter().all(name))
}

/// `GIT_PAGER=x`: what Git and GitHub's program run, and where they look, goes by such names.
fn shifts(w: &Word) -> bool {
    let Some((name, _)) = w.text.split_once('=') else { return false };
    let name = name.trim_end_matches('+').to_uppercase();
    ["GIT_", "GH_", "LD_", "DYLD_"].iter().any(|b| name.starts_with(b)) || ["PAGER", "EDITOR", "BROWSER"].iter().any(|e| name.ends_with(e)) || matches!(name.as_str(), "SSH_ASKPASS" | "PATH" | "VISUAL" | "HOME" | "XDG_CONFIG_HOME")
}

/// `x=1`
fn is_set(w: &Word) -> bool {
    w.text.split_once('=').map(|(k, v)| (k.strip_suffix('+').unwrap_or(k), v)).is_some_and(|(k, _)| k.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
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
    if w.iter().any(|w| matches!(w.text.as_str(), "--dry-run" | "-n")) {
        return args(w, "--dry-run -n -u --set-upstream -q --quiet -v --verbose --porcelain", "").map(|_| None);
    }
    as_said(w)?;
    let w = if w.first().is_some_and(|o| o.text == "-u") && w.len() == 3 { &w[1..] } else { w };
    match w {
        [] => Some(Some(Push::default())),
        [remote, branch] => {
            when(!remote.text.starts_with('-') && is_branch(&branch.text))?;
            Some(Some(Push { remote: Some(remote.text.clone()), branch: Some(branch.text.clone()).filter(|b| b != "HEAD") }))
        }
        _ => None,
    }
}

/// A name that can only mean the branch of this name, on both sides.
pub fn is_branch(name: &str) -> bool {
    !name.starts_with(['-', '+', '/', '@']) && !name.contains(':') && !["heads/", "tags/", "remotes/", "refs/"].iter().any(|b| name.starts_with(b))
}

/// Only reading goes on.
fn api(w: &[Word]) -> Goes {
    let a = args(w, "-i --include --paginate --silent --slurp --verbose", "-X --method -H --header -q --jq -t --template -f --raw-field -F --field --cache --hostname -p --preview")?;
    let [to] = a.plain[..] else { return None };
    when(!to.text.starts_with(OPEN))?;
    let fields: Vec<&String> = a.values.iter().filter(|(o, _)| matches!(*o, "-f" | "-F" | "--field" | "--raw-field")).map(|(_, v)| v).collect();
    let methods: Vec<&String> = a.values.iter().filter(|(o, _)| matches!(*o, "-X" | "--method")).map(|(_, v)| v).collect();
    if to.text == "graphql" {
        // One that only asks has no such word. The value may come from a file.
        return when(methods.is_empty() && !fields.iter().any(|f| f.contains(OPEN) || f.contains("=@") || f.to_lowercase().contains("mutation")));
    }
    let gets = methods.iter().all(|m| m.eq_ignore_ascii_case("get"));
    when(gets && (fields.is_empty() || !methods.is_empty()) && !to.text.contains("graphql"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bash(c: &str) -> Look {
        look("Bash", &serde_json::json!({ "command": c }))
    }

    fn ps(c: &str) -> Look {
        look("PowerShell", &serde_json::json!({ "command": c }))
    }

    fn all(want: Look, commands: &[&str]) {
        let wrong: Vec<_> = commands.iter().map(|c| (c, bash(c))).filter(|(_, l)| *l != want).collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// What the caution costs: none of these waits.
    #[test]
    fn what_a_session_does_all_day_goes_on() {
        all(Look::Free, &[
            // looking
            "ls -la", "cat src/main.rs | head -50", "grep -rn \"git push\" docs", "rg --files | wc -l", "find . -name '*.rs' -not -path './target/*'", "find src -name '*.ts' -exec grep -l foo {} +", "sed -n 1,20p a.txt", "tail -f log.txt", "which node && node --version", "echo git push origin main", "for f in a b; do echo $f; done",
            "find . -name '*.py' | xargs grep -n foo", "command -v cargo", "curl -s https://example.com | jq .", "ps aux | grep node", "cat .git/config", "[ -f a ] && echo yes || echo no", "if test -d x; then ls x; fi",
            // tests and builds
            "cargo test --lib 2>&1 | tail -20", "cargo build --release", "cargo +nightly fmt", "RUST_LOG=debug cargo run -- --port 1", "cargo clippy --all-targets -- -D warnings", "npm ci", "npm run build && npm test", "npm --prefix web run lint", "pnpm --filter web build", "pnpm -r test", "yarn lint --fix", "bun test", "npx tsc --noEmit", "npx -y prettier --check .",
            "timeout 60 npm test", "timeout -k 5 60 pytest -q", "time make test", "nice -n 10 make -j4", "python3 -m pytest tests/ -x", "python3 -c 'print(1)'", "source .venv/bin/activate && pytest", "uv run pytest", "poetry run python a.py", "bash scripts/check.sh", "sh -c 'cd web && npm test'", "bash -lc \"npm run build\"", "go test ./...", "node build.js > out.txt 2>&1", "mkdir -p a/b && touch a/b/c",
            "docker build -t x .", "docker compose up -d", "docker ps", "kubectl get pods -n web", "kubectl -n web logs x", "terraform plan", "vercel logs", "cp a b && mv b c", "chmod +x a.sh && ./a.sh", "psql -c 'select 1'", "sqlite3 a.db 'select 1'",
            // Git
            "git status --short", "git diff HEAD~1 -- src | cat", "git log --oneline -5", "git --no-pager log -3", "git -C ../other status", "git show HEAD:a.txt", "git branch --show-current", "git branch -a", "git fetch --all --prune", "git pull --rebase", "git switch -c own", "git switch main", "git checkout -b own origin/main", "git branch -d done", "git stash push -m wip", "git stash pop",
            "git add -A && git commit -m 'a push to the door'", "git commit -am \"rm the old $X\"", "git commit --amend --no-edit", "git rebase origin/main", "git rebase --continue", "git merge --no-ff own", "git cherry-pick abc", "git reset HEAD~1", "git restore --staged a", "git rm --cached a", "git clean -nd", "git worktree add ../x -b x", "git config user.name", "git remote -v", "git tag v1", "git push --dry-run origin main",
            "git commit -F - <<'EOF'\nfix: rm the old way\n\ngit push is not `done` here\nEOF", "git commit -m \"$(cat <<'EOF'\nfeat: delete from the list\nEOF\n)\"",
            // GitHub
            "gh pr view 12 --json state", "gh pr checks --watch", "gh run watch 1", "gh run view 1 --log-failed | tail -50", "gh issue list", "gh api repos/a/b/pulls", "gh api -X GET search/issues -f q=x", "gh api repos/a/b/actions/runs --paginate -q '.x[]'", "gh api graphql -f query='query { viewer { login } }'",
            "",
        ]);
    }

    /// The person's session does these too. Only Git, or the disk, can say whether they wait.
    #[test]
    fn some_have_to_be_asked() {
        let push = |remote: Option<&str>, branch: Option<&str>| Look::If(vec![Fact::Push(Push { remote: remote.map(Into::into), branch: branch.map(Into::into) })]);
        assert_eq!(bash("git push"), push(None, None));
        assert_eq!(bash("git push origin HEAD"), push(Some("origin"), None));
        assert_eq!(bash("git push -u origin own 2>&1 | tail -3"), push(Some("origin"), Some("own")));
        // In another folder, which is said plainly.
        let there = |f: &str| Look::If(vec![Fact::In(f.into()), Fact::Push(Push::default())]);
        assert_eq!((bash("cd /a/b && git push"), bash("cd ./web && git push 2>&1 | tail -n 3")), (there("/a/b"), there("./web")));
        // All others wait, also those that would do no more.
        all(Look::Held, &[
            "git push origin", "git push --set-upstream origin own", "git push -q origin own", "git push -v", "git push origin own --quiet", "git push -u origin", "git push -u", "git push origin HEAD:main", "git push origin HEAD:heads/main", "git push origin HEAD:heads/production", "git push origin HEAD:refs/heads/own",
            // Not by itself, or something around it that can say more than the line does.
            "git push origin own && git push origin main", "git status && git push origin main", "git add -A && git commit -m x && git push", "git push; git push", "git push || git push", "(git push)", "{ git push; }", "{ git push; } < a", "(git push) < a", "exec git push", "exec < a; git push", "if true; then git push; fi", "for i in 1; do git push; done", "git push &", "echo $(git push)", "git push < a", "git push > a", "git push 2> .git/config", "git push | tee a", "git push | tail -f a", "git push | sh", "yes | git push", "cat a | git push", "git push\ngit push", "f() { git push; }; f",
            "cd web && git push", "cd .. && git push", "cd /a/../b && git push", "cd ~/a && git push", "cd && git push", "cd - && git push", "cd /a && cd /b && git push", "cd /a; git push", "cd /a && git status && git push", "cd \"$X\" && git push", "pushd /a && git push", "git push && cd /a && git push",
            "git push origin heads/main", "git push origin refs/heads/own", "git push origin tags/v1", "git push origin remotes/origin/main", "git push origin @", "git push origin @{-1}", "git push origin own~1", "git push origin main own", "git push -u origin own main", "git push origin 'own'\"$X\"", "timeout 60 git push origin own", "nohup git push", "/tmp/git push", "git --no-pager push", "git -c user.name=x push", "command git push origin own",
        ]);
        all(Look::If(vec![Fact::Unsaved]), &["git reset --hard HEAD~1", "git checkout -- .", "git checkout -f", "git checkout a", "git restore a", "git restore -SW a", "git clean -fd", "git switch --discard-changes b", "git rm -r a", "git rm -f a"]);
        let inside = |all: &[&str]| Look::If(vec![Fact::Inside(all.iter().map(|a| a.to_string()).collect())]);
        assert_eq!(bash("rm -rf target /tmp/x"), inside(&["target", "/tmp/x"]));
        assert_eq!(bash("rm -rf dist && npm run build"), inside(&["dist"]));
        assert_eq!(bash("rm -f logs/*.txt"), inside(&["logs/*.txt"]));
        assert_eq!(bash("find build -delete"), inside(&["build"]));
        assert_eq!(ps(r"Remove-Item -Recurse -Force .\target"), inside(&["./target"]));
    }

    /// What a review found that the first of these let through.
    #[test]
    fn the_fourteen_are_held() {
        let held = [
            // settings that send a push elsewhere
            "git remote set-url origin x", "git remote add x y", "git remote rename a b", "git config remote.origin.pushurl x", "git config url.x.insteadOf y", "git config branch.own.merge refs/heads/main", "git config alias.x push", "git config --global user.name x", "git -c remote.origin.pushurl=x push",
            // another name, or nobody knows it
            "git up origin main", "git pushit",
            // a pattern or a sign that leads through a link
            "rm -rf */x", "rm -rf link/", "rm -rf link/.", "rm -rf a/*/b", "rm -rf .*", "rm -rf ./.g*",
            // options of what runs another one
            "nice -n 5 git push -f", "timeout -s KILL 5 git push -f", "timeout --foreground 5 git push -f", "time -p git push -f", "env -i git push", "env -S 'git push'", "stdbuf -o L git push", "xargs -a list git push", "command -p git push -f",
            // what is true now is not any more
            "echo x > .git/config", "cp a .git/hooks/pre-push", "tee .git/config < a", "sed -i s/a/b/ .git/config", "ln -s / a && rm -rf a/etc", "mv a b && rm -rf b/c", "echo x > a && git push", "make && git reset --hard", "npm run build; rm -rf dist",
            // a letter of another option's value
            "git clean -e n -fd", "git clean -fde n", "git clean -fdx", "git push -o n origin main",
            // a function, a block, another file
            "function f { git push; }; f", "f() { git push; }; f", "trap 'git push' EXIT", ". ./env && git push", "source x; git push", "coproc git push", "eval \"git push\"", "alias x='git push'",
            // options in front
            "kubectl --foo get delete pod x", "kubectl -n get delete pod x", "terraform -chdir=x apply", "terraform -chdir plan apply", "vercel --token x deploy", "docker --context x push y", "gh -R a/b pr merge 1", "npm --foo run publish", "npm -w run publish",
            // letters together, and a word anywhere
            "gh api -iXPOST repos/a/b/issues", "gh api -iX POST x", "gh api repos/a/b/issues -f title=graphql", "gh api -X POST graphql", "gh api graphql -F query=@x", "gh api repos/a/b/merges -f base=main -f head=x", "gh api x graphql",
            // a word before a redirection
            "git push \"\">x origin main", "git push origin $X>x", "$X>y git push", "git push origin \"$B\">/dev/null",
        ];
        all(Look::Held, &held);
        for c in ["Remove-Item -Path:x", "Remove-Item a,b", "Get-ChildItem | Remove-Item", "Remove-Item -Recurse", "iex 'git push'", "Invoke-Command { git push }", "Start-Process git push", "& git push", "ls | % { git push -f }", "git push `\n --force", "Set-Location x; git push"] {
            assert_eq!(ps(c), Look::Held, "{c}");
        }
        for c in ["Get-ChildItem | Select-Object -First 3", "cargo test 2>&1", "npm ci && npm test"] {
            assert_eq!(ps(c), Look::Free, "{c}");
        }
    }

    /// What a second review found.
    #[test]
    fn the_next_fifteen_are_held() {
        all(Look::Held, &[
            // options of what only looks
            "git grep -O'sh -c x' y", "git grep -nO y", "git grep --open-files-in-pager=x y", "git diff --output=a", "git log --ext-diff", "git show --textconv x", "git log --outp=x",
            // into Git's own folder
            "cd .git && ls", "cd .git/hooks; echo x > pre-push", "git -C .git status", "sort -o .git/config a", "find . -fprint .git/config", "find . -fprintf a x", "sort -o a b && git push",
            // names that make it run something else
            "GIT_EXTERNAL_DIFF=x git diff", "GIT_PAGER=x git log", "PAGER=x gh pr view 1", "EDITOR=x git commit", "SSH_ASKPASS=x git fetch", "PATH=.:$PATH git status", "PATH+=:. && git status", "export GIT_SSH_COMMAND=x; git fetch", "env GIT_PAGER=x git log",
            // `--help` somewhere
            "gh pr merge 1 --help", "gh pr merge 1 --body --help", "kubectl delete pod x --help", "docker push x:1 --help", "git up origin --help", "gh api x -X POST -f a=--help",
            // on the input of a shell
            "bash -s <<'EOF'\ngit push\nEOF", "bash /dev/stdin <<'EOF'\ngit push\nEOF", "bash <<< 'git push'", "source /dev/stdin <<< 'git push'", "source <(echo git push)", ". /dev/stdin < x", "cat x | bash",
            // words from elsewhere
            "ls | xargs -I% sh -c '%'", "ls | xargs -I% git push origin %", "ls | xargs -I % env git push", "ls | xargs -I% bash %", "find . -exec git push origin own ';'", "find . -exec sh -c '{}' ';'",
            // cannot be read
            "$'\\x67it' push", "echo $'a'", "echo \"a",
            // in every part of a project
            "npm workspace a publish", "yarn workspace a publish", "yarn workspaces foreach npm publish", "yarn workspace a deploy", "npm workspaces run publish",
            // a build that goes out
            "docker build -o type=image,push=true .", "docker build --output type=image,push=true .", "docker buildx build -o type=registry .", "docker buildx build --output=type=image,push-by-digest=true .", "docker build -qo x .",
            // options for Git, and a program for what is found
            "gh repo clone a/b -- -c core.sshCommand=x", "fd x --exec=rm", "fd -Hx rm", "fd -X rm", "fd x -x rm",
            // a database's own commands
            "sqlite3 a.db '.shell rm x'", "sqlite3 a.db '.read x'", "sqlite3 -cmd '.output x' a.db", "sqlite3 a.db <<'EOF'\n.system rm x\nEOF", "duckdb -c '.sh x'", "psql -c '\\! rm x'", "mysql -e 'source x.sql'", "mysql -e '\\. x.sql'", "mysql -e 'system rm x'",
        ]);
        for c in ["Remove-Item '*'", "Remove-Item 'a/[x]'", "Remove-Item -Force *", "ls | Where-Object { $_.Length -gt 3 }"] {
            assert_eq!(ps(c), Look::Held, "{c}");
        }
        let sql = |tool: &str, text: &str| look(tool, &serde_json::json!({ "query": text }));
        for text in ["select * from a", "SELECT 1;", "with x as (select 1) select * from x", "explain select 1", "show tables"] {
            assert_eq!((sql("mcp__db__query", text), sql("mcp__db__execute_sql", text)), (Look::Free, Look::Free), "{text}");
        }
        for text in ["delete from a", "select 1; drop table a", "with x as (delete from a returning *) select * from x", "select * into b from a", "explain analyze delete from a", "", "update a set b = 1"] {
            assert_eq!((sql("mcp__db__query", text), sql("mcp__db__execute_sql", text)), (Look::Held, Look::Held), "{text}");
        }
        assert_eq!(look("mcp__db__query", &Value::Null), Look::Held);
        // And a third one.
        all(Look::Held, &[
            "GIT_PAGER=x sh -c 'git log'", "export GIT_PAGER=x; bash -c 'git log'", "HOME=/x git status", "XDG_CONFIG_HOME=x git log", "GH_HOST=x gh pr view 1", "LD_PRELOAD=x git log", "LD_LIBRARY_PATH=x git log", "eval 'export GIT_PAGER=x'; git log", "trap 'echo x' EXIT; git status", "DYLD_INSERT_LIBRARIES=x git log",
            "yarn workspace x npm publish", "yarn workspace x exec rm -rf a", "yarn workspaces foreach dlx x", "docker build --cache-to type=registry,ref=x .", "docker build --cache-to=x/y .", "psql -c '\\g |sh'", "psql -c '\\gexec'",
        ]);
        for c in [". git push origin main", ". git status", ". 'x'"] {
            assert_eq!(ps(c), Look::Held, "{c}");
        }
        assert_eq!(ps(r". .\a.ps1"), Look::Free);
        for (tool, given) in [("db__update_row", serde_json::json!({ "query": "select 1" })), ("db__delete_query", serde_json::json!({ "query": "select 1" })), ("db__query", serde_json::json!({ "query": "select 1", "sql": "drop table a" })), ("db__do_query", serde_json::json!({ "query": "select 1" })), ("db__get_rows", serde_json::json!({ "sql": "delete from a" })), ("db__get_rows", serde_json::json!({ "sql": ["delete from a"] }))] {
            assert_eq!(look(&format!("mcp__{tool}"), &given), Look::Held, "{tool}");
        }
        assert_eq!(look("mcp__mail__search_threads", &serde_json::json!({ "query": "from:somebody" })), Look::Free);
        all(Look::Free, &["docker build --cache-to type=local,dest=x .", "psql -c '\\d+ a'", "psql -c \"select \\\"Name\\\" from a\""]);
        // Beside each of these stands a plain form that goes on.
        all(Look::Free, &[
            "gh pr merge --help", "kubectl delete --help", "git push --help", "source .venv/bin/activate && pytest", "sqlite3 a.db .tables", "sqlite3 ./a.db '.schema x'", "gh repo clone a/b", "fd -e ts x", "cd web && npm test", "docker build -t registry.example.com/x .", "git log -S'One' --stat", "sort a | uniq -c", "yarn workspace a test",
            "git diff --cached --name-only", "git rev-parse --abbrev-ref HEAD", "git ls-files --others --exclude-standard", "git log --format=%h --since=yesterday --author=x",
        ]);
    }

    /// No mark lets these go, on whatever computer that is.
    #[test]
    fn what_is_taken_away_in_the_cloud_waits() {
        all(Look::Held, &[
            "aws s3 rm s3://live --recursive", "aws s3 rb s3://list", "aws ec2 terminate-instances --instance-ids x", "aws dynamodb delete-table --table-name x", "aws --profile dev s3 rm x", "python -m awscli s3 rm x", "python3 -u -m awscli s3 rm x", "python -W ignore -m awscli s3 rm x",
            "gcloud run services delete web", "gcloud projects delete x --quiet", "gcloud storage rm gs://x", "az group delete show", "az group delete -n x --yes", "az webapp delete -n x", "helm uninstall web", "helm uninstall status", "helm delete web", "kubectl delete pod x", "kubectl -n web delete -f a.yml",
            "cdk destroy --force", "sls remove", "pulumi destroy --yes", "heroku apps:destroy x", "doctl compute droplet delete 1", "terraform destroy", "glab repo delete a/b", "timeout 9 aws s3 rm x", "env A=b helm uninstall web",
        ]);
        // What nobody knows waits too, and only the person can place it.
        assert!(["aws iam attach-user-policy x", "gcloud compute instances start x", "az vm start -n x", "helm install a b"].iter().all(|c| matches!(bash(c), Look::If(_))));
    }

    #[test]
    fn what_is_sent_to_the_web_waits() {
        all(Look::Held, &[
            "curl -X DELETE https://example.com/x", "curl -XDELETE https://example.com/x", "curl -sSXPOST https://example.com/x", "curl -sX PUT https://example.com", "curl --request DELETE https://example.com", "curl --request=PATCH https://example.com", "curl --req POST https://example.com", "curl -X $M https://example.com",
            "curl -d x https://example.com", "curl -sd @a https://example.com", "curl --data-binary @a https://example.com", "curl --data x https://example.com", "curl --json '{}' https://example.com", "curl -F a=@b https://example.com", "curl -T a https://example.com", "curl --upload-file a https://example.com", "curl -K a", "curl -G -X POST https://example.com", "curl -d x http://localhost:3000",
            "wget --method=DELETE https://example.com", "wget --method DELETE https://example.com", "wget --post-data=x https://example.com", "wget --post-file a https://example.com", "wget -e a=b https://example.com", "echo https://example.com | xargs curl -X DELETE",
        ]);
        all(Look::Free, &[
            "curl https://example.com", "curl -sSfL https://example.com -o a", "curl -I https://example.com", "curl -X GET https://example.com", "curl -XGET https://example.com", "curl --request HEAD https://example.com", "curl -G -d q=x https://example.com", "curl -G --data-urlencode q=x https://example.com", "curl -H 'X-Data: d' https://example.com", "curl -o data https://example.com", "curl -fsS -u a:b https://example.com", "curl -w '%{http_code}' -s https://example.com",
            "wget https://example.com", "wget -qO- https://example.com", "wget --method=GET https://example.com",
        ]);
        for c in ["irm https://example.com -Method Delete", "Invoke-RestMethod -Method:Post https://example.com", "iwr https://example.com -Body x", "Invoke-WebRequest https://example.com -InFile a -Method Put"] {
            assert_eq!(ps(c), Look::Held, "{c}");
        }
        for c in ["irm https://example.com", "iwr https://example.com -OutFile a", "Invoke-RestMethod https://example.com -Method Get"] {
            assert_eq!(ps(c), Look::Free, "{c}");
        }
    }

    /// Where these go only the person can say. This is all that can go at all.
    #[test]
    fn what_puts_something_online_is_asked_about() {
        let words = |w: &str| Look::If(vec![Fact::Deploy(Deploy::Command(w.into()))]);
        for c in ["vercel", "vercel --prod", "vercel deploy --target=preview", "npx vercel deploy", "npx vercel@latest --prod", "fly deploy", "netlify deploy", "firebase deploy", "wrangler pages deploy dist", "kubectl --context dev apply -f a.yml", "kubectl rollout restart deployment/web", "make deploy-dev", "make deploy ENV=dev", "just deploy dev", "./deploy.sh dev", "bash scripts/deploy.sh dev", "python3 scripts/deploy.py dev", "helm --kube-context dev upgrade web .", "cdk deploy", "func azure functionapp publish web-dev", "uv run deploy.py dev", "poetry run deploy", "aws s3 cp a s3://live", "aws ec2 stop-instances --instance-ids x", "pulumi up --yes --stack live", "supabase db push", "ansible-playbook -i live site.yml", "eas submit", "helm rollback web --kube-context live", "gcloud run services update web --image x", "glab mr merge 5 --yes", "npx gh-pages -d dist", "gcloud run deploy list", "dotenv -e .env.prod -- vercel deploy --prod", "dotenv -- vercel", "doppler run -- vercel --prod", "bundle exec cap production deploy", "python -m awscli s3 cp a x", "python3 -u -m awscli s3 cp a x", "python -W ignore -m awscli s3 cp a x", "sst dev", "aws ssm get-parameter --name x", "npx tsx scripts/deploy.ts", "deno run -A deploy.ts", "node --env-file=.env scripts/deploy.js dev", "timeout 600 make deploy-dev"] {
            assert_eq!(bash(c), words(c), "{c}");
        }
        assert_eq!(bash("make deploy-dev 2>&1 | tail -5"), words("make deploy-dev"));
        let script = |name: &str, more: &str| Look::If(vec![Fact::Deploy(Deploy::Script { name: name.into(), more: more.into() })]);
        assert_eq!(bash("npm run deploy:dev"), script("deploy:dev", ""));
        assert_eq!(bash("npm run deploy -- --env dev"), script("deploy", "-- --env dev"));
        assert_eq!((bash("pnpm run deploy:dev"), bash("yarn run deploy_test web"), bash("bun run deploy")), (script("deploy:dev", ""), script("deploy_test", "web"), script("deploy", "")));
        let runs = |w: &str, repo: Option<&str>| Look::If(vec![Fact::Deploy(Deploy::Workflow { words: w.into(), repo: repo.map(Into::into) })]);
        assert_eq!(bash("gh workflow run deploy.yml --ref main"), runs(&workflow("deploy.yml", "main"), None));
        assert_eq!(bash("gh workflow run deploy.yml -f b=2 --ref own -f a=1 -R some/one"), runs("gh workflow run deploy.yml --ref own -f a=1 -f b=2", Some("some/one")));
        let merge = |repo: Option<&str>, commit: Option<&str>| Look::If(vec![Fact::Merge { number: "12".into(), repo: repo.map(Into::into), commit: commit.map(Into::into) }]);
        assert_eq!(bash("gh pr merge 12 --squash --match-head-commit abc"), merge(None, Some("abc")));
        assert_eq!(bash("gh pr merge 12 -R some/one --rebase --match-head-commit abc"), merge(Some("some/one"), Some("abc")));
        // GitHub is asked which commit it is, and the session is told.
        assert_eq!(bash("gh pr merge 12 --merge"), merge(None, None));
        all(Look::Held, &[
            // more than that
            "npm run release:dev", "npm run deploy-and-publish", "make deploy release", "terraform apply", "terraform destroy", "kubectl delete -f a.yml", "kubectl apply --prune -f a.yml", "vercel --token=x", "vercel remove x", "docker push x", "npm publish", "gh release create v1", "gh secret set X", "gh api -X PUT repos/a/b/branches/main/protection",
            // not by itself, or not as it stands
            "npm run build && npm run deploy:dev", "cd web && npm run deploy:dev", "ENV=production npm run deploy", "env ENV=production npm run deploy", "npm run deploy --prefix ../other", "npm --prefix x run deploy:dev", "npm run-script deploy", "pnpm deploy:dev", "yarn deploy", "timeout 9 npm run deploy", "npm run \"$X\"", "make \"deploy-$X\"", "sh -c 'npm run deploy:dev'", "npm exec vercel deploy", "npm run deploy:dev $X", "make deploy ENV=$X", "make deploy 'ENV=a b'", "./deploy.sh 'dev;live'",
            "exec make deploy-dev", "exec 0< a; make deploy-dev", "(make deploy-dev)", "{ make deploy-dev; } < a", "(cat | make deploy-dev) < a", "while read x; do make deploy-dev; done < a", "make deploy-dev | tee a", "make deploy-dev > a", "make deploy-dev && gh pr merge 12 --squash --match-head-commit a", "(gh pr merge 12 --squash --match-head-commit a)", "gh pr merge 12 --squash --match-head-commit a < a", "true && make deploy-dev",
            // the target twice
            "kubectl --context dev --context live apply -f a.yml", "kubectl --context=dev --context live apply -f a.yml", "make deploy ENV=dev ENV=live", "vercel deploy --target=preview --target=production", "npm run deploy -- --env dev --env live", "helm --kube-context dev upgrade web . --kube-context live", "gh workflow run a.yml --ref main --ref live", "gh workflow run a.yml --ref main -f to=dev -f to=live", "gh workflow run a.yml --ref main -R a/b --repo c/d", "gh pr merge 1 --squash --match-head-commit a --match-head-commit b", "gh pr merge 1 --squash -R a/b --repo c/d --match-head-commit a",
            // something comes in that nobody has read
            "kubectl apply -f -", "echo x | kubectl apply -f a.yml", "yes | make deploy-dev", "./deploy.sh dev < live.txt", "./deploy.sh dev <<< live", "kubectl apply -f /dev/stdin", "kubectl apply -f - <<'EOF'\nx\nEOF", "kubectl apply -f /dev/fd/3", "kubectl apply --filename=-", "ls | xargs make deploy", "npm run deploy:dev < a", "xargs make deploy < a", "find . -exec ./deploy.sh {} +",
            "gh workflow run deploy.yml", "gh workflow run deploy.yml -r main", "gh workflow run Deploy --ref main", "gh workflow run 123 --ref main", "gh workflow run deploy.yml --ref main -F a=1", "gh workflow run", "gh workflow run a.yml --ref main --json", "gh workflow run deploy.yml --ref main -f a=$X", "gh workflow run deploy.yml --ref main -f a", "gh workflow disable ci.yml",
            // a merge in any other form
            "gh pr merge", "gh pr merge --squash", "gh pr merge 12", "gh pr merge 12 -s --match-head-commit a", "gh pr merge own --squash --match-head-commit a", "gh pr merge https://github.com/a/b/pull/12 --squash --match-head-commit a", "gh pr merge 12 --squash --merge --match-head-commit a", "gh pr merge 12 --auto --squash --match-head-commit a", "gh pr merge 12 --admin --squash --match-head-commit a", "gh pr merge 12 --squash --match-head-commit a -d", "gh pr merge 12 --squash --delete-branch --match-head-commit a", "gh pr merge 12 --squash --match-head-commit a -t x",
            "git push && gh pr merge 12 --squash --match-head-commit a", "gh pr merge $X --squash", "gh pr merge 1 2 --squash", "gh pr merge 12 --disable-auto", "timeout 9 gh pr merge 12 --squash --match-head-commit a", "GH_REPO=a/b gh pr merge 12 --squash --match-head-commit a",
        ]);
        all(Look::Free, &["helm template x", "cat deploy.sh", "ls deploy", "vercel --version", "npm run build", "kubectl diff -f a.yml", "mkdir -p deploy", "npm run develop", "uv run pytest", "poetry run python a.py"]);
        // Others that put something online or run one that does.
        all(Look::Held, &[
            "noglob git push origin main", "nocorrect git push origin main", "repeat 1 git push origin main", "arch -arm64 git push origin main", "noglob gh pr merge 12 --admin --squash", "=git push origin main", "/usr/bin/gi[t] push origin main",
            "mise exec -- gh pr merge 12 --admin", "direnv exec . git push origin main", "pnpm git push origin main", "pnpm gh pr merge 12 --admin --squash", "bun run gh pr merge 12 --admin --squash", "yarn gh release create v1", "npm run git push", "npx gh pr create -t x -b y", "npx -c 'git push'", "npx --what 'gh pr merge 1'", "npm run --silent git push", "python3 -m git push", "python3 -W ignore -m twine upload x", "python3 -um twine upload x", "python3 -mtwine upload x", "x -- aws s3 rm y", "npm run --silent release", "npm run --what x git push", "npx --what x git push", "npx --what x gh-pages", "timeout --what 5 git push", "timeout --what 5 rm -rf /", "nice --what sh a", "x -- git push origin main", "x --y vercel deploy", "x gh-pages", "npm exec --what -- aws s3 rm x", "uv run --what x git push", "nohup git push origin main", "time -p git push", "env -i git push", "xargs --what git push < a",
            "aws s3 sync dist s3://live --delete", "aws secretsmanager get-secret-value --secret-id x", "aws ecr get-login-password", "gcloud auth print-access-token", "gcloud secrets versions access latest --secret x", "az account get-access-token", "az keyvault secret show --name x", "gh auth token", "gh auth status --show-token", "kubectl get secrets -o yaml", "kubectl describe secret/x", "kubectl config view --raw", "terraform output -raw x", "aws configure get aws_secret_access_key",
            "npx semantic-release", "npx lerna publish", "npx changeset publish", "npx release-it --ci", "goreleaser release", "vsce publish", "mkdocs gh-deploy", "/usr/libexec/git-core/git-push origin main", "./push.sh", "bash scripts/push.sh", "bash -x scripts/push.sh", "source ./push.sh", "node scripts/release.js", "node --flag scripts/release.js", "node --require ./a.js scripts/release.js", "find . -exec aws s3 rm {} +", "ls | xargs aws s3 rm",
        ]);
        assert_eq!((bash("aws s3 sync dist s3://dev"), bash("pnpm vercel deploy")), (words("aws s3 sync dist s3://dev"), words("pnpm vercel deploy")));
        all(Look::Free, &["aws s3 ls", "aws sts get-caller-identity", "aws --profile dev s3 ls", "aws ec2 describe-instances --region x", "aws help", "helm list", "helm --kube-context dev status web", "gcloud projects list", "gcloud run services describe web", "az account show", "pulumi preview", "cdk diff", "eb status", "glab mr list", "npx --what x tsc", "timeout --what 5 make test", "timeout --new-thing 5 ls", "nice --what ls", "npm run --silent test", "npm run --what x test", "x -- git status", "x npm start", "x -- npm test", "./build.sh docker web", "make docker web", "pip install uv ansible twine", "volta install npm yarn", "python -m pytest", "python manage.py -m deploys", "gcloud config get-value project", "terraform output", "node --flag scripts/build.js", "python -u train.py", "gh auth status", "kubectl get pods", "brew install gh git", "mkdir -p docker/deploy", "cp docker/a deploy", "vitest deploy", "chmod +x deploy.sh", "dotenv -- npm test", "dotenv -- npm run dev", "changeset status", "pnpm build", "bun run test", "lsb_release -a", "arch", "arch -arm64 make test"]);
        let edit = |tool: &str, at: &str| look(tool, &serde_json::json!({ "file_path": at, "content": "git push" }));
        assert_eq!((edit("Edit", "/w/.git/config"), edit("Write", "C:\\w\\.GIT\\HEAD"), edit("Write", "/w/.github/a.yml"), edit("Edit", "/w/src/a.rs")), (Look::Held, Look::Held, Look::Free, Look::Free));
        // What waits says how it could go.
        assert!(form("git push --force").unwrap().contains("git push <remote> <branch>") && form("gh pr merge 1 -s").unwrap().contains("--match-head-commit") && form("npm run deploy").is_some());
        assert_eq!((form("rm -rf /"), form("gh release create v1")), (None, None));
    }

    #[test]
    fn what_is_known_not_to_be_held_is_no_secret() {
        assert!(GAPS.iter().all(|(words, all)| !words.is_empty() && !all.is_empty()));
        GAPS.iter().for_each(|(_, forms)| all(Look::Free, forms));
    }

    #[test]
    fn what_lands_waits() {
        all(Look::Held, &[
            "git push --force", "git push -f origin own", "git push -uf origin own", "git push --force-with-lease origin own", "git push origin +own", "git push origin :own", "git push origin --delete own", "git push --mirror", "git push --all", "git push --tags", "git push origin v1 v2",
            "git push --no-verify", "git push -o merge_request.merge_when_pipeline_succeeds origin own", "git -C . push", "git -c push.default=upstream push", "GIT_DIR=x git push", "cd . .; git push", "cd sub && git push", "git push origin $BRANCH", "git push origin \"$(git branch --show-current)\"",
            "sh -c 'git push'", "bash -c \"cd x && git push\"", "echo 'git push' | sh", "bash < x", "eval git push", "xargs git push < x", "git switch main && git push", "git add . && git push", "$GIT push", "git $WHAT", "\\git push -f", "'git' push -f", "sudo git push", "/usr/bin/git push -f", "timeout 60 git push -f",
            "(git push -f)", "x=$(git push -f)", "echo `git push -f`", "if true; then git push -f; fi", "{ git push -f; }", "cat <<EOF\n$(git push)\nEOF", "bash <<'EOF'\ngit push\nEOF", "git push \\\n --force", "ssh host git push", "git subtree push --prefix x origin main", "case a in a) git push -f;; esac", "git fetch origin +a:main", "git rebase -x 'git push' main", "git submodule foreach git push",
            "gh release create v1", "gh api -X PUT repos/a/b/pulls/1/merge", "gh api repos/a/b/issues -f title=x", "gh api graphql -f query='mutation { x }'", "gh api --method=DELETE x", "gh api -X $M x", "gh alias set x y", "gh repo delete a/b", "gh $X",
            "npm publish", "pnpm -r publish", "yarn npm publish", "bun publish", "cargo publish", "pnpm release", "npm version patch", "twine upload dist/*", "python -m twine upload dist/*", "docker push x", "docker buildx build --push .", "pnpm dlx wrangler deploy",
            "terraform apply",
        ]);
    }

    #[test]
    fn what_deletes_or_reaches_people_waits() {
        all(Look::Held, &[
            "rm -rf ~", "rm -rf $X/a", "rm -rf .git", "rm -rf", "cd .. && rm -rf a", "find . | xargs rm", "find . -exec rm {} +", "sh -c 'rm -rf /'", "find -delete", "find -L a -delete", "git stash drop", "git stash clear", "git branch -D x", "git branch -d -f x", "git branch --delete --force x", "git tag -d v1", "git reflog expire --all", "git -C x reset --hard", "git gc --prune=now", "git worktree remove --force x",
            "git update-ref -d refs/heads/x", "docker volume rm x", "docker compose down -v", "python3 -c 'import shutil; shutil.rmtree(\"x\")'",
            "psql -c 'DROP TABLE x'", "psql <<'EOF'\ndelete from x;\nEOF", "echo 'truncate x' | psql", "psql -f x.sql", "sqlite3 a.db 'Delete  From x'", "mysql < x.sql", "dropdb x",
            "gh pr comment 1 -b x", "gh pr review 1 --approve", "gh pr edit 1", "gh pr close 1", "gh issue create", "gh issue comment 1", "mail -s x a@example.com", "sendmail x", "curl -d x https://hooks.slack.com/x", "osascript -e 'tell application \"Mail\" to send'",
        ]);
    }

    #[test]
    fn a_pull_request_that_tells_nobody() {
        let pull = |repo: Option<&str>, texts: &[&str]| Look::If(vec![Fact::Pull { repo: repo.map(Into::into), base: None, head: None, texts: texts.iter().map(|t| t.to_string()).collect() }]);
        assert_eq!(bash("gh pr create --title 'A door' --body \"$(cat <<'EOF'\nIt has `a` handle.\n\nCo-Authored-By: X <noreply@example.com>\nEOF\n)\""), pull(None, &[]));
        assert_eq!(bash("gh pr create -t x -F body.md -R a/b"), pull(Some("a/b"), &["body.md"]));
        all(Look::Held, &[
            "gh pr create --fill", "gh pr create -t x -b 'for @somebody'", "gh pr create -t x -b y --reviewer z", "gh pr create -t x -b y -a z", "gh pr create -t x -b \"$BODY\"", "gh pr create -t x -b \"$(git log)\"", "cd x && gh pr create -t x -b y", "gh pr create --web",
        ]);
    }

    #[test]
    fn only_a_connector_that_looks_goes_on() {
        for name in ["mail__search_threads", "shop__list_orders", "docs__get_doc", "notion__notion-fetch", "x__resolve-library-id", "x__getUser", "tether__room_write", "tether__shelf_ask"] {
            assert_eq!(look(&format!("mcp__{name}"), &Value::Null), Look::Free, "{name}");
        }
        for name in [
            "mail__send_message", "chat__sendMessage", "git__merge_pull_request", "git__push_files", "git__create_or_update_file", "shop__place-order", "git__create_issue", "git__create_pull_request", "x__submit", "bank__transfer", "shop__purchase", "x__cancel", "mail__trash_message", "x__get_or_create", "x__do", "browser__click", "x", "x__",
        ] {
            assert_eq!(look(&format!("mcp__{name}"), &Value::Null), Look::Held, "{name}");
        }
    }

    #[test]
    fn a_text_that_nobody_can_take_apart_ends_nothing() {
        for c in ["(".repeat(60_000), "$(".repeat(30_000), "`".repeat(60_001), "'".into(), "<<".repeat(1000), "a() { b; }".into(), "cat <<EOF".into(), "é$(ü".into(), "x".repeat(70_000), "time ".repeat(10_000), "eval ".repeat(10_000), "sh -c ".repeat(9_000), "xargs ".repeat(9_000)] {
            let short: String = c.chars().take(20).collect();
            bash(&c);
            ps(&c);
            assert_ne!(bash(&format!("git push {c}")), Look::Free, "{short}");
        }
    }
}
