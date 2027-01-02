//! The gating backend checks. They run against a fixture home with synthetic
//! transcripts and registry files, a stand-in `claude` and a stand-in `ssh`
//! that runs the remote scripts on this Mac (tests/fixtures/bin). Nothing of
//! the owner's is read, no real claude starts and no network is used.
//!
//! One process and no test harness: HOME, PATH and SHELL are set before any
//! thread starts, and the library resolves its paths once per process.
//!
//!   cargo test --test hermetic                 every group
//!   cargo test --test hermetic -- remote       groups whose name contains "remote"
//!   cargo test --test hermetic -- --skip selftest
//!   TETHER_KEEP_FIXTURE=1 ...                  leave the fixture folder for a look

use std::collections::HashSet;
use std::fs;
use std::io::{Seek, SeekFrom, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant, SystemTime};

use base64::Engine;
use tether_lib::types::{PtyEvent, PtySpec, SessionInfo};
use tether_lib::peer::{self, code::Code, net::{Me, Net, Reach}, service::Local, store::{identity, Peer, Store}};
use tether_lib::own::{self, Met, Own, Said};
use tether_lib::talk::{work::Act, far::{Far, Step, STEP}, Facts, Message, State, Views};
use tether_lib::{again, carry, ssh_back, fsops, keeper, machines, moving, pdf, profiles, pty, remote, sessions, ssh, switch, talk, util};

// ---------------------------------------------------------------- fixture

const ID_PLAIN: &str = "aaaaaaaa-0000-4000-8000-000000000001";
const ID_SHARED: &str = "aaaaaaaa-0000-4000-8000-000000000002";
const ID_FAR: &str = "aaaaaaaa-0000-4000-8000-000000000003";
const ID_LINK: &str = "aaaaaaaa-0000-4000-8000-000000000004";
const ID_SPARSE: &str = "aaaaaaaa-0000-4000-8000-000000000005";
const ID_LIVE: &str = "aaaaaaaa-0000-4000-8000-000000000006";
const ID_BG: &str = "aaaaaaaa-0000-4000-8000-000000000007";
const ID_STUB: &str = "aaaaaaaa-0000-4000-8000-000000000008";
const RID_PLAIN: &str = "bbbbbbbb-0000-4000-8000-000000000001";
const RID_FAR: &str = "bbbbbbbb-0000-4000-8000-000000000002";
const RID_LINK: &str = "bbbbbbbb-0000-4000-8000-000000000003";
const BG_UPDATED_MS: u64 = 1_700_000_000_000;
/// What `--settings` gets when Remote Control is on.
const RC: &str = r#"--settings {"remoteControlAtStartup":true}"#;

struct Fx {
    root: PathBuf,
    home: String,
    /// A project folder that exists, and one that does not.
    alpha: String,
    gone: String,
    linked: String,
    main: String,
    personal: String,
    /// Without the trailing slash that AccountDeck's entry has.
    work: String,
    /// Home of the ssh machine `devvm`.
    rhome: String,
    sleeper: Child,
}

impl Drop for Fx {
    fn drop(&mut self) {
        // Our own child, started for the registry entry of the background session.
        let _ = self.sleeper.kill();
        let _ = self.sleeper.wait();
        if std::env::var_os("TETHER_KEEP_FIXTURE").is_none() {
            let _ = fs::remove_dir_all(&self.root);
        } else {
            println!("fixture kept at {}", self.root.display());
        }
    }
}

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn write(path: impl AsRef<Path>, bytes: impl AsRef<[u8]>) {
    let path = path.as_ref();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

fn make_exe(from: &Path, to: &Path) {
    fs::create_dir_all(to.parent().unwrap()).unwrap();
    fs::copy(from, to).unwrap();
    fs::set_permissions(to, fs::Permissions::from_mode(0o755)).unwrap();
}

fn set_age(path: impl AsRef<Path>, minutes_ago: u64) {
    let t = SystemTime::now() - Duration::from_secs(minutes_ago * 60);
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(t)
        .unwrap();
}

/// Claude Code's project folder name for a working directory.
fn encode_cwd(cwd: &str) -> String {
    cwd.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

fn user_line(text: &str, cwd: &str) -> String {
    format!(
        "{{\"type\":\"user\",\"message\":{{\"role\":\"user\",\"content\":{}}},\"cwd\":{},\"gitBranch\":\"main\"}}\n",
        serde_json::to_string(text).unwrap(),
        serde_json::to_string(cwd).unwrap()
    )
}

/// A record without a cwd, `bytes` long: what a queued paste looks like.
fn big_line(bytes: usize) -> String {
    format!(
        "{{\"type\":\"queue-operation\",\"content\":\"{}\"}}\n",
        "x".repeat(bytes)
    )
}

fn login_json(email: &str, org: &str, plan: &str) -> String {
    format!(
        "{{\"loggedIn\": true, \"authMethod\": \"claude.ai\", \"email\": \"{email}\", \"orgName\": \"{org}\", \"subscriptionType\": \"{plan}\"}}\n"
    )
}

/// Where the stand-in claude keeps the login of one exported config dir string.
fn login_file(home: &str, exported: &str) -> PathBuf {
    Path::new(home)
        .join(".fake-logins")
        .join(format!("{}.json", exported.replace('/', "%")))
}

fn build_fixture() -> Fx {
    let bins = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/bin");
    // Short on purpose: the ssh ControlPath must fit under the fixture home.
    let made = PathBuf::from(format!("/tmp/th{}", std::process::id()));
    let _ = fs::remove_dir_all(&made);
    fs::create_dir_all(&made).unwrap();
    let root = fs::canonicalize(&made).unwrap();
    let home = root.join("h");
    let rhome = root.join("remote/devvm");
    for d in ["h", "tmp", "log", "bin", "dashbin", "remote"] {
        fs::create_dir_all(root.join(d)).unwrap();
    }
    make_exe(&bins.join("ssh"), &root.join("bin/ssh"));
    make_exe(&bins.join("pbcopy"), &root.join("bin/pbcopy"));
    make_exe(&bins.join("browser"), &root.join("bin/fake-browser"));
    make_exe(&bins.join("claude"), &home.join(".local/bin/claude"));
    make_exe(&bins.join("claude"), &rhome.join(".local/bin/claude"));
    std::os::unix::fs::symlink("/bin/dash", root.join("dashbin/sh")).unwrap();

    // ---- this Mac: three AccountDeck accounts
    let home_s = s(&home);
    let alpha = home.join("code/alpha");
    let linked = home.join("code/linked");
    let gone = home.join("code/gone");
    fs::create_dir_all(&alpha).unwrap();
    fs::create_dir_all(&linked).unwrap();
    let (alpha_s, linked_s, gone_s) = (s(&alpha), s(&linked), s(&gone));
    write(alpha.join("README.md"), "# Alpha\n\nlinje to: æøå\n");

    let main = home.join(".claude");
    let personal = home.join(".accountdeck/claude/claude-personal");
    let work = home.join(".accountdeck/claude/claude-work");
    for d in [&main, &personal, &work] {
        fs::create_dir_all(d.join("projects")).unwrap();
        fs::create_dir_all(d.join("sessions")).unwrap();
    }
    write(
        home.join(".accountdeck/state.json"),
        serde_json::json!({
            "active": { "claude": "personal", "codex": "x" },
            "accounts": [
                { "service": "claude", "id": "main", "name": "Main", "dir": "~/.claude" },
                { "service": "claude", "id": "personal", "name": "Personal", "dir": s(&personal) },
                // The trailing slash is part of the login's key.
                { "service": "claude", "id": "work", "name": "Work", "dir": format!("{}/", s(&work)) },
                { "service": "codex", "id": "x", "name": "Other tool", "dir": "~/.codex" },
            ]
        })
        .to_string(),
    );
    write(login_file(&home_s, &s(&main)), login_json("main@example.test", "Main Org", "max"));
    write(login_file(&home_s, &s(&personal)), login_json("personal@example.test", "", "pro"));
    // Work is logged out under the string AccountDeck exports. The same folder
    // without the slash is another login, which must never be shown.
    write(login_file(&home_s, &s(&work)), login_json("wrong@example.test", "Wrong", "pro"));

    // ---- transcripts
    let enc_alpha = encode_cwd(&alpha_s);
    let enc_gone = encode_cwd(&gone_s);
    let enc_linked = encode_cwd(&linked_s);
    let main_p = main.join("projects");

    let plain = main_p.join(&enc_alpha).join(format!("{ID_PLAIN}.jsonl"));
    write(
        &plain,
        user_line("set up the gate", &alpha_s)
            + "{\"type\":\"ai-title\",\"aiTitle\":\"Gate setup\"}\n"
            + "{\"type\":\"bridge-session\",\"bridgeSessionId\":\"cse_01PLAIN\"}\n",
    );
    // Shared with Personal through a symlinked project folder; its folder is gone.
    let shared = main_p.join(&enc_gone).join(format!("{ID_SHARED}.jsonl"));
    write(
        &shared,
        user_line("old work", &gone_s)
            + "{\"type\":\"ai-title\",\"aiTitle\":\"Auto name\"}\n"
            + "{\"type\":\"custom-title\",\"customTitle\":\"Renamed by hand\"}\n",
    );
    std::os::unix::fs::symlink(main_p.join(&enc_gone), personal.join("projects").join(&enc_gone)).unwrap();
    // The first cwd lies past the first 96 KB.
    let far = main_p.join(&enc_alpha).join(format!("{ID_FAR}.jsonl"));
    write(
        &far,
        big_line(130_000)
            + &user_line("big paste", &alpha_s)
            + &big_line(300_000)
            + "{\"type\":\"last-prompt\",\"lastPrompt\":\"and then?\"}\n",
    );
    // One file, two names: an account switch made a hard link.
    let link_a = personal.join("projects").join(&enc_linked).join(format!("{ID_LINK}.jsonl"));
    let link_b = work.join("projects").join(&enc_linked).join(format!("{ID_LINK}.jsonl"));
    write(&link_a, user_line("linked work", &linked_s));
    fs::create_dir_all(link_b.parent().unwrap()).unwrap();
    fs::hard_link(&link_a, &link_b).unwrap();
    // 150 MB with a hole in the middle; the cwd is in the tail only.
    let sparse = main_p.join(&enc_alpha).join(format!("{ID_SPARSE}.jsonl"));
    {
        let mut f = fs::File::create(&sparse).unwrap();
        f.write_all(big_line(100_000).as_bytes()).unwrap();
        f.seek(SeekFrom::Start(150 * 1024 * 1024)).unwrap();
        f.write_all(b"\n").unwrap();
        f.write_all(user_line("late", &alpha_s).as_bytes()).unwrap();
        f.write_all(b"{\"type\":\"ai-title\",\"aiTitle\":\"Sparse giant\"}\n").unwrap();
    }
    // Running under Personal: the registry entry names this test process.
    let live = personal.join("projects").join(&enc_alpha).join(format!("{ID_LIVE}.jsonl"));
    write(
        &live,
        user_line("live work", &alpha_s) + "{\"type\":\"ai-title\",\"aiTitle\":\"Live auto\"}\n",
    );
    let pid = std::process::id();
    write(
        personal.join(format!("sessions/{pid}.json")),
        serde_json::json!({
            "pid": pid, "sessionId": ID_LIVE, "cwd": alpha_s, "kind": "interactive",
            "status": "waiting", "name": "live-name", "bridgeSessionId": "session_01LIVE"
        })
        .to_string(),
    );
    // A background session that has written nothing yet: a child of ours plays its process.
    let sleeper = Command::new("/bin/sleep")
        .arg("900")
        .stdin(Stdio::null())
        .spawn()
        .expect("start /bin/sleep");
    write(
        main.join(format!("sessions/{}.json", sleeper.id())),
        serde_json::json!({
            "pid": sleeper.id(), "sessionId": ID_BG, "cwd": alpha_s, "kind": "bg",
            "status": "busy", "jobId": "job-7", "updatedAt": BG_UPDATED_MS
        })
        .to_string(),
    );
    // Left behind by a process that is gone, and one whose id is not an id.
    write(
        main.join("sessions/999999.json"),
        serde_json::json!({ "pid": 999999, "sessionId": ID_PLAIN, "cwd": alpha_s, "status": "busy" }).to_string(),
    );
    write(
        work.join(format!("sessions/{pid}.json")),
        serde_json::json!({ "pid": pid, "sessionId": "$(touch /tmp/x)", "cwd": alpha_s }).to_string(),
    );
    // Not sessions: a stub without a conversation, a subagent file, another name.
    write(
        main_p.join(&enc_alpha).join(format!("{ID_STUB}.jsonl")),
        "{\"type\":\"mode\",\"mode\":\"x\"}\n",
    );
    write(
        main_p.join(&enc_alpha).join(ID_PLAIN).join("subagents/agent-1.jsonl"),
        user_line("sub", &alpha_s),
    );
    write(main_p.join(&enc_alpha).join("notes.jsonl"), user_line("no", &alpha_s));

    set_age(&live, 1);
    set_age(&plain, 10);
    set_age(&far, 20);
    set_age(&shared, 30);
    set_age(&link_a, 40);
    set_age(&sparse, 50);

    // ---- the ssh machine `devvm`
    let rhome_s = s(&rhome);
    let rclaude = rhome.join(".claude");
    let ralt = rhome.join("alt");
    write(rclaude.join(".claude.json"), "{}\n");
    fs::create_dir_all(ralt.join("projects")).unwrap();
    write(login_file(&rhome_s, &s(&rclaude)), login_json("remote@example.test", "Remote Org", "team"));
    let rp = rclaude.join("projects");
    let r_plain = rp.join("-srv-app").join(format!("{RID_PLAIN}.jsonl"));
    write(
        &r_plain,
        user_line("deploy the app", "/srv/app") + "{\"type\":\"ai-title\",\"aiTitle\":\"Deploy\"}\n",
    );
    let r_far = rp.join("-srv-app").join(format!("{RID_FAR}.jsonl"));
    write(
        &r_far,
        big_line(130_000)
            + &user_line("remote paste", "/srv/app")
            + &big_line(300_000)
            + "{\"type\":\"bridge-session\",\"bridgeSessionId\":\"cse_01RFAR\"}\n"
            + "{\"type\":\"last-prompt\",\"lastPrompt\":\"what next?\"}\n",
    );
    let r_link = rp.join("-srv-lib").join(format!("{RID_LINK}.jsonl"));
    write(&r_link, user_line("shared lib", "/srv/lib"));
    fs::create_dir_all(ralt.join("projects/-srv-lib")).unwrap();
    fs::hard_link(&r_link, ralt.join("projects/-srv-lib").join(format!("{RID_LINK}.jsonl"))).unwrap();
    write(
        rclaude.join(format!("sessions/{pid}.json")),
        serde_json::json!({
            "pid": pid, "sessionId": RID_PLAIN, "cwd": "/srv/app", "status": "busy",
            "bridgeSessionId": "session_01REMOTE"
        })
        .to_string(),
    );
    // A config dir that no profile names: the bridge map finds it by `~/.claude*`.
    write(
        rhome.join(format!(".claude-extra/sessions/{pid}.json")),
        serde_json::json!({
            "pid": pid, "sessionId": RID_LINK, "cwd": "/srv/lib", "bridgeSessionId": "session_01EXTRA"
        })
        .to_string(),
    );
    set_age(&r_plain, 5);
    set_age(&r_far, 15);
    set_age(&r_link, 25);

    let files = rhome.join("files");
    write(files.join("notes.md"), "# Notes\nlinje to: æøå\n");
    write(files.join("latin1.txt"), [b'b', b'l', 0xE5, b'b', 0xE6, b'r', b'\n']);
    write(files.join("big.txt"), "0123456789abcdef".repeat(320));
    write(files.join("tab\tname.txt"), "tab");
    write(files.join("..dots"), "dots");
    write(files.join("sub/inner.txt"), "inner");
    write(files.join("script.sh"), "#!/bin/sh\necho hi\n");
    fs::set_permissions(files.join("script.sh"), fs::Permissions::from_mode(0o755)).unwrap();
    std::os::unix::fs::symlink("notes.md", files.join("link.md")).unwrap();
    let mut blob = Vec::with_capacity(300_000);
    let mut x: u32 = 0x1234_5678;
    for _ in 0..300_000 {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        blob.push((x >> 24) as u8);
    }
    write(files.join("data.bin"), &blob);
    write(files.join("empty.bin"), "");

    // ---- other machines
    fs::create_dir_all(root.join("remote/bare/.claude/projects")).unwrap();
    // 400 small transcripts: the scan lists the newest 300 and says so.
    let many = root.join("remote/many");
    make_exe(&bins.join("claude"), &many.join(".local/bin/claude"));
    let many_p = many.join(".claude/projects/-srv-many");
    fs::create_dir_all(&many_p).unwrap();
    for i in 0..400u32 {
        let f = many_p.join(format!("cccccccc-0000-4000-8000-{i:012}.jsonl"));
        fs::write(&f, user_line(&format!("job {i}"), "/srv/many")).unwrap();
        set_age(&f, u64::from(i) + 1);
    }

    Fx {
        root,
        home: home_s,
        alpha: alpha_s,
        gone: gone_s,
        linked: linked_s,
        main: s(&main),
        personal: s(&personal),
        work: s(&work),
        rhome: rhome_s,
        sleeper,
    }
}

/// Points this process at the fixture. Called before any thread exists.
fn enter(fx: &Fx) {
    let names: Vec<String> = std::env::vars_os()
        .map(|(k, _)| k.to_string_lossy().into_owned())
        .collect();
    for k in names {
        // Session markers, account exports, shell start-up hooks, test overrides.
        let drop = k.starts_with("CLAUDE")
            || k.starts_with("ANTHROPIC")
            || k.starts_with("TETHER_")
            || k.starts_with("XDG_")
            || k.starts_with("SSH_")
            || matches!(k.as_str(), "ENV" | "BASH_ENV" | "ZDOTDIR" | "TERM_PROGRAM" | "AI_AGENT");
        if drop && k != "TETHER_KEEP_FIXTURE" {
            std::env::remove_var(&k);
        }
    }
    std::env::set_var("HOME", &fx.home);
    std::env::set_var("PATH", format!("{}/bin:/usr/bin:/bin:/usr/sbin:/sbin", fx.root.display()));
    // No start-up file of the owner's shell is read: sh under the fixture home.
    std::env::set_var("SHELL", "/bin/sh");
    // Started from a shell: the PATH above stays in front of the login shell's.
    std::env::set_var("SHLVL", "1");
    std::env::set_var("TMPDIR", fx.root.join("tmp"));
    std::env::set_var("LANG", "en_US.UTF-8");
    // Long enough for 40 transcripts on a busy machine; one check waits it out.
    std::env::set_var("TETHER_SSH_TIMEOUT_MS", "8000");
    // What a Claude Code session exports to its children must not reach a tab.
    std::env::set_var("CLAUDECODE", "1");
    std::env::set_var("CLAUDE_CODE_ENTRYPOINT", "cli");
    std::env::set_var("CLAUDE_CONFIG_DIR", "/nonexistent/exported-by-a-start-up-file");
}

// ---------------------------------------------------------------- helpers

fn read_log(path: PathBuf) -> Vec<(String, String, String)> {
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let mut it = l.splitn(3, '\t');
            Some((it.next()?.to_string(), it.next()?.to_string(), it.next().unwrap_or("").to_string()))
        })
        .collect()
}

/// (host, "tty" or "batch", options) of every call of the stand-in ssh.
fn ssh_log(fx: &Fx) -> Vec<(String, String, String)> {
    read_log(fx.root.join("log/ssh.log"))
}

fn ssh_calls(fx: &Fx, host: &str) -> usize {
    ssh_log(fx).iter().filter(|(h, _, _)| h == host).count()
}

/// (exported config dir, cwd, arguments) of every start of the stand-in claude under `home`.
fn claude_log(home: &str) -> Vec<(String, String, String)> {
    read_log(Path::new(home).join(".fake-claude.log"))
}

fn auth_checks(home: &str) -> usize {
    claude_log(home).iter().filter(|(_, _, a)| a == "auth status --json").count()
}

fn row<'a>(rows: &'a [SessionInfo], id: &str) -> &'a SessionInfo {
    let found: Vec<&SessionInfo> = rows.iter().filter(|r| r.session_id == id).collect();
    assert_eq!(found.len(), 1, "rows for {id}: {found:#?}");
    found[0]
}

fn names_in(dir: &str) -> HashSet<String> {
    fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect()
}

fn pid_alive(pid: i32) -> bool {
    // Signal 0 delivers nothing; it only asks whether the process exists.
    unsafe { libc::kill(pid, 0) == 0 }
}

fn wait_gone(pid: i32, secs: u64) -> bool {
    let end = Instant::now() + Duration::from_secs(secs);
    while pid_alive(pid) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
    !pid_alive(pid)
}

/// A PTY tab with a consumer that acknowledges what it has read, like the page.
struct Term {
    mgr: pty::PtyManager,
    id: String,
    rx: Receiver<PtyEvent>,
    out: Vec<u8>,
    exit: Option<Option<i32>>,
    ack: bool,
    /// another page shows it now
    taken: bool,
    /// what it was told about the program in the terminal
    runs: Vec<(String, bool)>,
}

impl Term {
    fn open(mgr: &pty::PtyManager, spec: PtySpec) -> Result<Term, String> {
        let (tx, rx) = mpsc::channel::<PtyEvent>();
        let id = mgr.open(
            spec,
            "a note".into(),
            Box::new(move |e| {
                let _ = tx.send(e);
            }),
        )?;
        Ok(Term { mgr: mgr.clone(), id, rx, out: Vec::new(), exit: None, ack: true, taken: false, runs: Vec::new() })
    }

    fn take(&mut self, e: PtyEvent) {
        match e {
            PtyEvent::Data { data } | PtyEvent::Replay { data, .. } => {
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(data.as_bytes())
                    .expect("event data is base64");
                if self.ack {
                    self.mgr.ack(&self.id, bytes.len() as u64);
                }
                self.out.extend_from_slice(&bytes);
            }
            PtyEvent::Exit { code } => self.exit = Some(code),
            PtyEvent::Taken => self.taken = true,
            PtyEvent::Runs { note, anew } => self.runs.push((note, anew)),
        }
    }

    /// Reads what has arrived, waiting at most `wait` for the first event.
    fn pump(&mut self, wait: Duration) {
        if let Ok(e) = self.rx.recv_timeout(wait) {
            self.take(e);
        }
        while let Ok(e) = self.rx.try_recv() {
            self.take(e);
        }
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.out).into_owned()
    }

    fn wait_for(&mut self, needle: &str, secs: f64) -> bool {
        let end = Instant::now() + Duration::from_secs_f64(secs);
        loop {
            if self.text().contains(needle) {
                return true;
            }
            if Instant::now() >= end {
                return false;
            }
            self.pump(Duration::from_millis(40));
        }
    }

    fn wait_exit(&mut self, secs: f64) -> Option<Option<i32>> {
        let end = Instant::now() + Duration::from_secs_f64(secs);
        while self.exit.is_none() && Instant::now() < end {
            self.pump(Duration::from_millis(40));
        }
        self.exit
    }

    fn send(&self, text: &str) {
        self.mgr.write(&self.id, text.as_bytes()).expect("pty write");
    }
}

fn spec(machine: &str, kind: &str, cwd: &str, config: Option<&str>, args: &[&str]) -> PtySpec {
    PtySpec {
        machine: machine.into(),
        kind: kind.into(),
        cwd: cwd.into(),
        env_config_dir: config.map(str::to_string),
        args: if args.is_empty() { None } else { Some(args.iter().map(|a| a.to_string()).collect()) },
        by: None,
        cols: 100,
        rows: 30,
    }
}

// ---------------------------------------------------------------- groups

/// The run must not be able to reach the owner's data, whatever follows.
/// A claude the 'bare' remote would find although its home has none: the remote
/// scripts put /opt/homebrew/bin and /usr/local/bin on PATH, and the login shell's
/// /etc/profile adds the folders of /etc/paths. The checks of a machine without
/// claude are left out then, because they would start that real claude.
fn system_claude() -> Option<PathBuf> {
    let mut dirs: Vec<String> = vec!["/opt/homebrew/bin".into(), "/usr/local/bin".into()];
    let mut lists = vec![PathBuf::from("/etc/paths")];
    if let Ok(rd) = fs::read_dir("/etc/paths.d") {
        lists.extend(rd.flatten().map(|e| e.path()));
    }
    for list in lists {
        if let Ok(text) = fs::read_to_string(list) {
            dirs.extend(text.lines().map(str::trim).filter(|l| l.starts_with('/')).map(String::from));
        }
    }
    dirs.into_iter().map(|d| Path::new(&d).join("claude")).find(|p| p.exists())
}

fn skip_bare() -> bool {
    match system_claude() {
        Some(p) => {
            println!("     skip bare: a system claude exists at {}", p.display());
            true
        }
        None => false,
    }
}

fn guard(fx: &Fx) {
    assert_eq!(util::home(), fx.home);
    assert_eq!(util::claude_bin(), format!("{}/.local/bin/claude", fx.home));
    assert!(machines::config_path().starts_with(&fx.home), "{:?}", machines::config_path());
    let env = util::base_env();
    let get = |k: &str| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
    let path = get("PATH").unwrap_or_default();
    assert!(
        path.starts_with(&format!("{}/bin:", fx.root.display())),
        "the stand-in ssh is not first on the child PATH: {path}"
    );
    assert_eq!(get("HOME").as_deref(), Some(fx.home.as_str()));
    // Session markers and the account a start-up file exported do not reach children.
    for k in ["CLAUDECODE", "CLAUDE_CODE_ENTRYPOINT", "CLAUDE_CONFIG_DIR"] {
        assert_eq!(get(k), None, "{k} reaches child processes");
    }
    assert_eq!(get("TERM_PROGRAM").as_deref(), Some("Tether"));
    assert_eq!(get("COLORTERM").as_deref(), Some("truecolor"));
    assert_eq!(ssh::remote_timeout(), Duration::from_secs(8));
}

fn local_profiles(fx: &Fx) {
    profiles::reset_caches();
    let before = auth_checks(&fx.home);
    let ps = profiles::list_profiles_impl("local").unwrap();
    let got: Vec<(&str, &str, Option<&str>, bool, Option<&str>, Option<&str>, bool, bool)> = ps
        .iter()
        .map(|p| {
            (
                p.name.as_str(),
                p.config_dir.as_str(),
                p.env_config_dir.as_deref(),
                p.logged_in,
                p.email.as_deref(),
                p.plan.as_deref(),
                p.active,
                p.removable,
            )
        })
        .collect();
    let work_env = format!("{}/", fx.work);
    assert_eq!(
        got,
        [
            ("Main", fx.main.as_str(), Some(fx.main.as_str()), true, Some("main@example.test"), Some("max"), false, false),
            ("Personal", fx.personal.as_str(), Some(fx.personal.as_str()), true, Some("personal@example.test"), Some("pro"), true, false),
            // Exported exactly as AccountDeck wrote it; the login of the string without the slash is not shown.
            ("Work", fx.work.as_str(), Some(work_env.as_str()), false, None, None, false, false),
        ]
    );
    assert_eq!(ps[0].org.as_deref(), Some("Main Org"));
    assert_eq!(ps[1].org, None);
    // One check per profile, each under the profile's own exported string, from the home folder.
    let log = claude_log(&fx.home);
    let checks: Vec<&(String, String, String)> = log.iter().filter(|(_, _, a)| a == "auth status --json").collect();
    assert_eq!(checks.len() - before, 3);
    let dirs: HashSet<&str> = checks.iter().map(|(d, _, _)| d.as_str()).collect();
    assert_eq!(dirs, HashSet::from([fx.main.as_str(), fx.personal.as_str(), work_env.as_str()]));
    assert!(checks.iter().all(|(_, cwd, _)| *cwd == fx.home));

    // A second listing is answered from the cache.
    profiles::list_profiles_impl("local").unwrap();
    assert_eq!(auth_checks(&fx.home) - before, 3);
}

fn login_rules(fx: &Fx) {
    profiles::reset_caches();
    let work_env = format!("{}/", fx.work);
    let work = |ps: &[tether_lib::types::Profile]| ps.iter().find(|p| p.name == "Work").cloned().unwrap();
    assert!(!work(&profiles::list_profiles_impl("local").unwrap()).logged_in);

    // Log in from a tab, the way 'Log in' does it.
    let mgr = pty::PtyManager::default();
    let mut t = Term::open(&mgr, spec("local", "claude", &fx.home, Some(&work_env), &["auth", "login"])).unwrap();
    assert_eq!(t.wait_exit(10.0), Some(Some(0)), "{}", t.text());
    assert!(t.text().contains("Login successful."), "{}", t.text());

    // A logged-out answer is cached for a while; the forced refresh that follows a tab's exit asks again.
    assert!(!work(&profiles::list_profiles_with("local", false).unwrap()).logged_in);
    let w = work(&profiles::list_profiles_with("local", true).unwrap());
    assert_eq!((w.logged_in, w.email.as_deref(), w.plan.as_deref()), (true, Some("new@example.test"), Some("pro")));
    fs::remove_file(login_file(&fx.home, &work_env)).unwrap();

    // Overlapping forced refreshes share rounds of checks. A forced caller accepts only a
    // check that began after it did: the callers that arrive while the first round runs
    // share a second one, so four callers cost one or two rounds, never four.
    write(Path::new(&fx.home).join(".fake-auth-delay"), "0.3");
    let before = auth_checks(&fx.home);
    std::thread::scope(|sc| {
        for _ in 0..4 {
            sc.spawn(|| profiles::list_profiles_with("local", true).unwrap());
        }
    });
    fs::remove_file(Path::new(&fx.home).join(".fake-auth-delay")).unwrap();
    let n = auth_checks(&fx.home) - before;
    assert!(n == 3 || n == 6, "four callers at once: {n} checks");

    // A check that fails says nothing: the known login stays.
    let main_login = login_file(&fx.home, &fx.main);
    let saved = fs::read(&main_login).unwrap();
    fs::write(&main_login, "Error: could not reach the server\n").unwrap();
    let ps = profiles::list_profiles_with("local", true).unwrap();
    let m = ps.iter().find(|p| p.name == "Main").unwrap();
    assert_eq!((m.logged_in, m.email.as_deref()), (true, Some("main@example.test")));
    fs::write(&main_login, saved).unwrap();
    profiles::forget_logins("local");
}

fn local_sessions(fx: &Fx) {
    profiles::reset_caches();
    let rows = sessions::list_sessions_impl("local").unwrap();
    let work_env = format!("{}/", fx.work);
    let got: Vec<(&str, &str, &str, &str, bool, Option<&str>)> = rows
        .iter()
        .map(|r| {
            (
                r.session_id.as_str(),
                r.profile_name.as_str(),
                r.title.as_str(),
                r.cwd.as_str(),
                r.cwd_missing,
                r.live.as_ref().map(|l| l.status.as_str()),
            )
        })
        .collect();
    // One row per file, newest first; none dropped, the missing folder flagged.
    assert_eq!(
        got,
        [
            (ID_LIVE, "Personal", "live-name", fx.alpha.as_str(), false, Some("waiting")),
            (ID_PLAIN, "Main", "Gate setup", fx.alpha.as_str(), false, None),
            (ID_FAR, "Main", "and then?", fx.alpha.as_str(), false, None),
            (ID_SHARED, "Main", "Renamed by hand", fx.gone.as_str(), true, None),
            (ID_LINK, "Personal", "linked work", fx.linked.as_str(), false, None),
            (ID_SPARSE, "Main", "Sparse giant", fx.alpha.as_str(), false, None),
            (ID_BG, "Main", "Untitled session", fx.alpha.as_str(), false, Some("busy")),
        ],
        "{rows:#?}"
    );
    assert!(rows.iter().all(|r| r.machine == "local"));
    assert!(rows.iter().all(|r| r.session_id != ID_STUB));

    let r = row(&rows, ID_PLAIN);
    assert_eq!(r.transcript_path, format!("{}/projects/{}/{ID_PLAIN}.jsonl", fx.main, encode_cwd(&fx.alpha)));
    assert_eq!(r.git_branch.as_deref(), Some("main"));
    assert_eq!(r.env_config_dir.as_deref(), Some(fx.main.as_str()));
    assert_eq!(r.reachable_from, [fx.main.clone()]);
    assert_eq!(r.size_bytes, fs::metadata(&r.transcript_path).unwrap().len());

    // A symlinked project folder: one row, both accounts reach it.
    assert_eq!(row(&rows, ID_SHARED).reachable_from, [fx.main.clone(), fx.personal.clone()]);
    // A hard link: one row, both accounts reach it.
    assert_eq!(row(&rows, ID_LINK).reachable_from, [fx.personal.clone(), fx.work.clone()]);
    let sparse = row(&rows, ID_SPARSE);
    assert_eq!(sparse.size_bytes, fs::metadata(&sparse.transcript_path).unwrap().len());
    assert!(sparse.size_bytes > 150 * 1024 * 1024);
    assert_eq!(row(&rows, ID_FAR).last_prompt.as_deref(), Some("and then?"));

    // The running session carries the account it runs under.
    let r = row(&rows, ID_LIVE);
    let l = r.live.as_ref().unwrap();
    assert_eq!((l.pid, l.kind.as_str(), l.name.as_deref()), (std::process::id(), "interactive", Some("live-name")));
    assert_eq!(r.config_dir, fx.personal);
    // A background session without a transcript: the registry's kind, job id and time.
    let r = row(&rows, ID_BG);
    let l = r.live.as_ref().unwrap();
    assert_eq!((l.kind.as_str(), l.job_id.as_deref(), l.pid), ("bg", Some("job-7"), fx.sleeper.id()));
    assert_eq!((r.transcript_path.as_str(), r.updated_at), ("", BG_UPDATED_MS));
    // Work reaches one transcript and runs nothing; its exported string keeps the slash.
    assert!(rows.iter().all(|r| r.profile_name != "Work"));
    let ps = profiles::profile_dirs("local").unwrap();
    assert_eq!(ps[2].env.as_deref(), Some(work_env.as_str()));

    // The scan reads transcripts and registry files: it starts no claude.
    let before = claude_log(&fx.home).len();
    let again = sessions::list_sessions_impl("local").unwrap();
    assert_eq!(again.len(), rows.len());
    assert_eq!(claude_log(&fx.home).len(), before);
    assert!(sessions::scan_notes("local").is_empty(), "{:?}", sessions::scan_notes("local"));

    // Ended at the person's word: this process for this session, and no other.
    let mut other = Command::new("sleep").arg("60").spawn().unwrap();
    let pid = other.id();
    let file = format!("{}/sessions/{pid}.json", fx.main);
    write(&file, format!("{{\"pid\":{pid},\"sessionId\":\"{ID_FAR}\",\"cwd\":\"{}\",\"kind\":\"interactive\"}}", fx.alpha));
    assert!(sessions::end_impl("local", ID_BG, fx.sleeper.id()).unwrap_err().contains("background"));
    sessions::end_impl("local", ID_PLAIN, pid).unwrap(); // that process runs another session
    sessions::end_impl("local", ID_FAR, fx.sleeper.id()).unwrap();
    assert!(other.try_wait().unwrap().is_none() && pid_alive(fx.sleeper.id() as i32));
    let waits = std::thread::spawn(move || other.wait().unwrap());
    sessions::end_impl("local", ID_FAR, pid).unwrap();
    assert!(!waits.join().unwrap().success());
    fs::remove_file(file).unwrap();
}

/// The same for what ran over ssh. Before `comes_back`, which says that this Tether ends.
fn comes_back_over_ssh(fx: &Fx) {
    let id = "bbbbbbbb-0000-4000-8000-0000000000bb";
    let dir = format!("{}/files", fx.rhome);
    let said = format!("{}/.claude/projects/{}/{id}.jsonl", fx.rhome, encode_cwd(&dir));
    write(&said, user_line("a task", &dir));
    let one = |id: &str, tab: &str| {
        let note = serde_json::json!({ "v": 1, "pane": "claude", "key": tab, "title": "Far", "extra": { "far": { "id": id, "pid": 7 } },
            "spec": { "machine": "devvm", "kind": "claude", "cwd": dir, "args": ["--session-id", id, "--permission-mode", "plan", "--", "Build it"] } });
        serde_json::json!({ "session": id, "tab": tab, "note": note.to_string(), "works": true, "tries": 0 })
    };
    let file = machines::config_dir().join(ssh_back::WINDOW);
    // The second one still runs over there, and the third has said nothing yet.
    let at = |id: &str, tab: &str, host: &str| {
        let mut r = one(id, tab);
        r["note"] = r["note"].as_str().unwrap().replace("\"devvm\"", &format!("\"{host}\"")).into();
        r
    };
    let lost = [
        one(id, "pty-801"),
        one(RID_PLAIN, "pty-802"),
        one("bbbbbbbb-0000-4000-8000-0000000000cc", "pty-803"),
        at("bbbbbbbb-0000-4000-8000-0000000000dd", "pty-804", "devvm.newkey"),
        at("bbbbbbbb-0000-4000-8000-0000000000ee", "pty-805", "devvm.down"),
    ];
    write(&file, serde_json::to_vec(&lost).unwrap());
    let before = claude_log(&fx.rhome).len();
    let mgr = pty::PtyManager::default();
    let (tx, came) = mpsc::channel();
    ssh_back::keep(mgr.clone(), ssh_back::WINDOW, move |news| {
        if let again::News::Back(id) = news {
            let _ = tx.send(id);
        }
    });
    assert_eq!(came.recv_timeout(Duration::from_secs(20)).unwrap(), "pty-801", "in the terminal it had");
    let end = Instant::now() + Duration::from_secs(10);
    let runs = || claude_log(&fx.rhome)[before..].iter().map(|l| l.2.clone()).filter(|a| a != "--version").collect::<Vec<_>>();
    while runs().is_empty() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
    let args = runs().pop().expect("it started there");
    assert!(args.starts_with(&format!("--resume {id} --permission-mode plan ")) && args.contains("-- [From Tether, not typed by the person]") && !args.contains("Build it"), "{args}");
    assert!(mgr.expected("pty-802"), "it is waited for");
    let end = Instant::now() + Duration::from_secs(20);
    let stands = || {
        let mut all: Vec<_> = ssh_back::stands(&mgr).into_iter().map(|s| (s.tab, s.asks)).collect();
        all.sort();
        all
    };
    while stands().len() < 3 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(stands(), [("pty-802".to_string(), false), ("pty-804".to_string(), true), ("pty-805".to_string(), false)], "each tab stands there with its reason");
    mgr.kill("pty-804").unwrap();
    mgr.kill("pty-805").unwrap();
    assert_eq!(stands().len(), 1, "their tabs were closed");

    let kept = || -> Vec<String> {
        let all: Vec<serde_json::Value> = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        all.iter().map(|r| format!("{}-{}", &r["session"].as_str().unwrap()[34..], r["tries"])).collect()
    };
    let until = |want: &[&str], what: &str| {
        let end = Instant::now() + Duration::from_secs(12);
        while kept() != want {
            assert!(Instant::now() < end, "{what}: {:?}, not {want:?}", kept());
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    until(&["01-0", "bb-1"], "both are written down, and that one was tried once");
    assert_eq!(runs().len(), 1, "no second one beside one that runs");
    mgr.write("pty-801", b"/broke\r").unwrap();
    std::thread::sleep(Duration::from_secs(5));
    until(&["01-0", "bb-1"], "a line that broke is no end");
    mgr.kill("pty-801").unwrap();
    until(&["01-0"], "the person closed it");
    mgr.kill("pty-802").unwrap();
    until(&[], "closed before its turn");
    fs::remove_dir_all(Path::new(&said).parent().unwrap()).unwrap();
}

/// Tether, or the computer, went down while sessions ran: the next Tether resumes them.
fn comes_back(fx: &Fx) {
    let note = |cwd: &str, args: &str| {
        format!(r#"{{"v":1,"pane":"claude","key":"k","title":"Gate","spec":{{"machine":"local","kind":"claude","cwd":"{cwd}","envConfigDir":"{}","args":{args}}}}}"#, fx.personal)
    };
    let one = |id: &str, note: String, works: bool, tries: u32| serde_json::json!({ "session": id, "note": note, "works": works, "tries": tries });
    let of = |tab: &str, mut r: serde_json::Value| {
        r["tab"] = tab.into();
        r
    };
    let closed = "cccccccc-0000-4000-8000-000000000002";
    let said = format!("{}/projects/{}/{closed}.jsonl", fx.main, encode_cwd(&fx.alpha));
    write(&said, user_line("a task", &fx.alpha));
    // The one who led its move never said how that ended.
    let moved = "cccccccc-0000-4000-8000-000000000003";
    let gone = said.replace(closed, moved);
    write(&gone, user_line("a task", &fx.alpha));
    let away = machines::config_dir().join("moved.away.json");
    write(&away, serde_json::json!({ moved: { "file": gone, "size": fs::metadata(&gone).unwrap().len(), "by": ["key", 1] } }).to_string());
    let file = machines::config_dir().join(again::WINDOW);
    let lost = [
        // A paired device opened it here, and calls this machine by its key.
        of("pty-1", one(ID_FAR, note(&fx.alpha, "[]").replace(r#""machine":"local""#, r#""machine":"peer:x""#), false, 0)),
        of("pty-2", one(ID_PLAIN, note(&fx.alpha, r#"["--","Build it"]"#), true, 0)),
        of("pty-3", one(closed, note(&fx.alpha, "[]"), false, 0)),
        one(ID_LIVE, note(&fx.alpha, "[]"), true, 0), // it runs already
        of("pty-4", one(ID_LINK, note(&fx.gone, "[]"), true, 0)), // its folder is gone
        one(ID_SHARED, note(&fx.alpha, "[]"), true, 3), // it took the computer down three times
        one(moved, note(&fx.alpha, "[]").replace("Gate", "Moved"), true, 0),
        one("0b0f6c1e-0000-4000-8000-3f0a8f0e1c11", note(&fx.alpha, "[]"), true, 0), // nothing was said yet
    ];
    write(&file, serde_json::to_vec(&lost).unwrap());
    let before = claude_log(&fx.home).len();
    let mgr = pty::PtyManager::default();
    let (tx, came) = mpsc::channel();
    let (say, told) = mpsc::channel();
    again::keep(mgr.clone(), again::WINDOW, move |news| match news {
        again::News::Back(id) => drop(tx.send(id)),
        again::News::Lost(line) => drop(say.send(line)),
        _ => {}
    });

    // Whoever shows one on another device waits for it, or closes it.
    let shown = |tab: &str| mgr.attach_page(tab, Box::new(|_| ())).map(|_| ()).unwrap_err();
    assert!(shown("pty-1").contains("starting again") && shown("pty-9").contains("no such pty"));
    mgr.kill("pty-3").unwrap();
    assert!(shown("pty-3").contains("no such pty"));

    // The one that was working first, and it is told to go on. Never its first task again.
    let first = came.recv_timeout(Duration::from_secs(10)).unwrap();
    let second = came.recv_timeout(Duration::from_secs(20)).unwrap();
    assert!(came.recv_timeout(Duration::from_secs(5)).is_err());
    // Each in the terminal it had, whatever came first: the tab on the other device shows its own session.
    assert_eq!((first.as_str(), second.as_str()), ("pty-2", "pty-1"));
    assert!(shown("pty-4").contains("no such pty"));
    // Of each that does not come back the person hears which, why, and what to do. One that runs
    // elsewhere, or had said nothing yet, is not lost.
    let mut lines: Vec<String> = told.try_iter().collect();
    lines.sort();
    assert_eq!(lines.len(), 3, "{lines:?}");
    assert!(lines[0].starts_with("\"Gate\" did not come back: it went down 3 times") && lines[0].contains("open it from the list"), "{lines:?}");
    assert!(lines[1].contains(&format!("its folder {} is gone", fx.gone)), "{lines:?}");
    assert!(lines[2].starts_with("\"Moved\"") && lines[2].contains("whether it arrived. Look there first"), "{lines:?}");
    for f in [said, gone, away.to_string_lossy().into_owned()] {
        fs::remove_file(f).unwrap();
    }
    let ran = |n: usize| {
        let end = Instant::now() + Duration::from_secs(10);
        while claude_log(&fx.home).len() < before + n && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(50));
        }
        claude_log(&fx.home)[before..].iter().map(|l| l.2.clone()).collect::<Vec<_>>()
    };
    let log = ran(2);
    assert_eq!(log.len(), 2, "{log:?}");
    assert!(log[0].starts_with(&format!("--resume {ID_PLAIN} ")) && log[0].contains("-- [From Tether, not typed by the person]"), "{log:?}");
    assert!(!log[0].contains("Build it"), "{log:?}");
    assert!(log[1].starts_with(&format!("--resume {ID_FAR} ")) && !log[1].contains("From Tether"), "{log:?}");
    let all = mgr.list();
    assert_eq!(all.len(), 2);
    assert!(all.iter().all(|t| !t.note.contains("From Tether") && t.note.contains("Gate")), "{all:?}");

    // One that came back in a new process has its page as any other.
    let views = Views::default();
    mgr.write(&first, b"/runs idle\r").unwrap();
    views.open(&mgr, &first).unwrap();
    page_until(&mgr, &views, &first, "one that came back", |f| f.session.as_deref() == Some(ID_PLAIN) && f.missing.is_none());
    views.before(&first).expect("its conversation is found");
    mgr.write(&first, b"/runs gone\r").unwrap();

    // They stay written down while they run, and no longer once the person closes them.
    let kept = || -> HashSet<String> {
        let all: Vec<serde_json::Value> = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        all.iter().map(|r| r["session"].as_str().unwrap().to_string()).collect()
    };
    let until = |want: &[&str]| {
        let end = Instant::now() + Duration::from_secs(12);
        while kept() != want.iter().map(|s| s.to_string()).collect() {
            assert!(Instant::now() < end, "{:?}, not {want:?}", kept());
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    until(&[ID_PLAIN, ID_FAR]);
    mgr.kill(&second).unwrap();
    until(&[ID_PLAIN]);
    // Tether goes down with it: what ran stays written down.
    again::closing();
    mgr.kill(&first).unwrap();
    std::thread::sleep(Duration::from_secs(3));
    until(&[ID_PLAIN]);
    // The person stops everything: nothing does.
    again::forget(&mgr);
    assert!(!file.exists());
    // A name is never given twice, not even by the next Tether.
    let new = |mgr: &pty::PtyManager| mgr.open_unseen(spec("local", "shell", &fx.alpha, None, &[]), String::new()).unwrap();
    let (a, next) = (new(&mgr), pty::PtyManager::default());
    assert_ne!(a, new(&next));
}

/// A limit stops a session that a paired device opened here. Nobody looks, and it goes on under the
/// other account of its combination, in the same terminal.
fn carries_on(fx: &Fx) {
    profiles::reset_caches();
    let id = "cccccccc-0000-4000-8000-000000000001";
    let idle = Path::new(&fx.home).join(".fake-idle");
    write(&idle, "");
    let hit = |iso: &str, resets: u64| {
        let v = serde_json::json!({
            "type": "assistant", "error": "rate_limit", "isApiErrorMessage": true, "timestamp": iso,
            "quotaLimits": { "rateLimitType": "five_hour", "resetsAt": resets },
            "message": { "role": "assistant", "content": [{ "type": "text", "text": "You've hit your 5-hour limit" }] }
        });
        format!("{v}\n")
    };
    // 2026-12-12 10:30:31 UTC, and an hour later.
    const MET: u64 = 1_797_071_431;
    let place = |config: &str| format!("{config}/projects/{}/{id}.jsonl", encode_cwd(&fx.alpha));
    write(place(&fx.main), user_line("a long task", &fx.alpha) + &hit("2026-12-12T10:30:31.000Z", MET + 3600));
    let (at, reset) = (|s: u64| (MET + s) * 1000, MET + 3600);

    let mgr = pty::PtyManager::default();
    let note = serde_json::json!({
        "v": 1, "pane": "claude", "key": "k", "title": "Long",
        "spec": { "machine": "peer:x", "kind": "claude", "cwd": fx.alpha, "envConfigDir": fx.main, "args": ["--model", "opus", "--dangerously-skip-permissions"] },
        "extra": { "machine": "peer:x", "cwd": fx.alpha, "session": null, "keepWorkspace": false }
    });
    let tab = mgr.open_unseen(spec("local", "claude", &fx.alpha, Some(&fx.main), &["--model", "opus"]), note.to_string()).unwrap();
    let registered = |config: &str, started: u64| {
        let pid = mgr.pid(&tab).unwrap();
        let file = format!("{config}/sessions/{pid}.json");
        write(&file, serde_json::json!({ "pid": pid, "sessionId": id, "cwd": fx.alpha, "kind": "interactive", "status": "idle", "startedAt": started }).to_string());
        file
    };
    let rests = || {
        let end = Instant::now() + Duration::from_secs(10);
        while !mgr.leavable(&tab, false) {
            assert!(Instant::now() < end, "it never rests");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let mut files = vec![registered(&fx.main, at(0) - 60_000)];
    rests();
    let mut carry = carry::Carry::default();
    let mut round = |now: u64| {
        let stop = sessions::stopped(id).expect("it stands at a limit");
        let note = mgr.list()[0].note.clone();
        carry.round(&mgr, &[carry::At { tab: &tab, session: id, note: &note, stop }], now)
    };
    let starts = || claude_log(&fx.home).into_iter().filter(|l| l.2.starts_with(&format!("--resume {id} "))).collect::<Vec<_>>();
    let first = mgr.pid(&tab);

    // Without a combination nothing moves, and neither does it inside one of others.
    for sets in [vec![], vec![vec![fx.personal.clone(), fx.work.clone()]], vec![vec![fx.main.clone()]]] {
        carry::set_switch_sets_impl("local", sets).unwrap();
        assert!(round(at(10)).is_none());
    }
    assert!(starts().is_empty() && mgr.pid(&tab) == first && !Path::new(&place(&fx.personal)).exists());
    carry::set_switch_sets_impl("local", vec![vec![fx.main.clone(), fx.personal.clone(), fx.main.clone()]]).unwrap();
    assert_eq!(carry::switch_sets_impl("local").unwrap(), [[fx.main.clone(), fx.personal.clone()]]);
    assert!(carry::switch_sets_impl("devvm").is_err() && carry::set_switch_sets_impl("devvm", vec![]).is_err());

    let done = round(at(20)).expect("it goes on");
    assert!(done.tab == tab && done.failed.is_none(), "{:?}", done.failed);
    let wait_starts = |n: usize| {
        let end = Instant::now() + Duration::from_secs(10);
        while starts().len() < n && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(50));
        }
        starts()
    };
    let log = wait_starts(1);
    assert_eq!((log.len(), log[0].0.as_str(), log[0].1.as_str()), (1, fx.personal.as_str(), fx.alpha.as_str()), "{log:?}");
    assert!(log[0].2.contains("--model opus") && log[0].2.contains("-- [From Tether") && log[0].2.contains("another account"), "{log:?}");
    assert!(log[0].2.contains("--dangerously-skip-permissions"), "it goes on as it was opened: {log:?}");
    assert!(mgr.list().len() == 1 && mgr.pid(&tab) != first && !pid_alive(first.unwrap() as i32));
    let now: serde_json::Value = serde_json::from_str(&mgr.list()[0].note).unwrap();
    assert_eq!(now["spec"]["machine"], "peer:x");
    assert_eq!((now["spec"]["envConfigDir"].as_str(), now["account"].as_str()), (Some(fx.personal.as_str()), Some("Personal")));
    assert_eq!(now["extra"]["session"]["sessionId"], id);
    // Both accounts have the one conversation.
    let inode = |p: String| fs::metadata(p).unwrap().ino();
    assert_eq!(inode(place(&fx.main)), inode(place(&fx.personal)));

    // The same limit again does nothing. The other account meets its own, and the first is still full.
    files.push(registered(&fx.personal, at(60)));
    rests();
    assert!(round(at(90)).is_none());
    let mut f = fs::File::options().append(true).open(place(&fx.personal)).unwrap();
    f.write_all(hit("2026-12-12T10:40:31.000Z", reset + 600).as_bytes()).unwrap();
    drop(f);
    assert!(round(at(700)).is_none());
    assert_eq!(starts().len(), 1);
    // It could not be told that the limit is over, and starts again under the account it has.
    let end = reset - MET + 600;
    assert!(round(at(end + 60)).iter().all(|c| c.failed.is_none()));
    let done = round(at(end + 200));
    let log = wait_starts(2);
    assert!(log.len() == 2, "{log:?} {}", done.is_some());

    carry::set_switch_sets_impl("local", vec![]).unwrap();
    mgr.kill_all();
    for f in files.into_iter().chain([place(&fx.main), place(&fx.personal), s(&idle)]) {
        fs::remove_file(f).unwrap();
    }
}

fn local_pty(fx: &Fx) {
    let mgr = pty::PtyManager::default();
    assert_eq!(mgr.live_count(), 0);

    let mut sh = Term::open(&mgr, spec("local", "shell", &fx.alpha, None, &[])).unwrap();
    sh.send("echo shell-$((6*7))-$PWD\n");
    assert!(sh.wait_for(&format!("shell-42-{}", fx.alpha), 10.0), "{}", sh.text());
    sh.send("echo \"[$TERM_PROGRAM][$COLORTERM][${CLAUDECODE-}][${CLAUDE_CONFIG_DIR-}]\"\n");
    assert!(sh.wait_for("[Tether][truecolor][][]", 10.0), "{}", sh.text());
    assert_eq!(mgr.live_count(), 1);
    sh.send("exit 3\n");
    assert_eq!(sh.wait_exit(10.0), Some(Some(3)), "{}", sh.text());
    assert_eq!(mgr.live_count(), 0);

    // A session opens under its account, in its folder, with its arguments: the
    // same id, and Remote Control on for this one process.
    let before = claude_log(&fx.home).len();
    let mut c = Term::open(&mgr, spec("local", "claude", &fx.alpha, Some(&fx.personal), &["--resume", ID_PLAIN])).unwrap();
    assert!(c.wait_for("FAKE CLAUDE ready", 10.0), "{}", c.text());
    let text = c.text();
    assert!(!text.contains("--fork-session"), "{text}");
    for want in [
        format!("FAKE CLAUDE args=[--resume {ID_PLAIN} {RC}]"),
        format!("FAKE CLAUDE resume {ID_PLAIN}"),
        format!("config={}", fx.personal),
        format!("cwd={}", fx.alpha),
        "markers=[]".to_string(),
        "colorterm=truecolor term=xterm-256color program=Tether".to_string(),
    ] {
        assert!(text.contains(&want), "missing {want:?} in {text}");
    }
    let log = claude_log(&fx.home);
    assert_eq!(log.len() - before, 1);
    assert_eq!(log.last().unwrap().0, fx.personal);
    assert!(mgr.pid(&c.id).is_some_and(|p| pid_alive(p as i32)));
    assert_eq!(mgr.live_count(), 1);
    c.send("hello æøå\n");
    assert!(c.wait_for("GOT:hello æøå", 10.0), "{}", c.text());
    // Closing the tab ends the program.
    let pid = mgr.pid(&c.id).unwrap() as i32;
    mgr.kill(&c.id).unwrap();
    assert!(wait_gone(pid, 5), "the tab's program survived the close");
    assert_eq!(mgr.live_count(), 0);
    assert!(mgr.write(&c.id, b"x").is_err());

    // With the variable unset the default login is used.
    let mut d = Term::open(&mgr, spec("local", "claude", &fx.alpha, None, &[])).unwrap();
    assert!(d.wait_for("config=<unset>", 10.0), "{}", d.text());
    assert!(d.text().contains(&format!("FAKE CLAUDE args=[{RC}]")), "{}", d.text());
    d.send("/exit\n");
    assert_eq!(d.wait_exit(10.0), Some(Some(0)));

    // The account's opt-out, in Tether's own settings, takes the flag away, for
    // that account only; the Claude config dir is not touched.
    let personal_files = names_in(&fx.personal);
    let set = |on: bool| machines::update_config(|cfg| Ok((remote::set_rc(cfg, "local", Some(&fx.personal), on), ()))).unwrap();
    set(false);
    let mut e = Term::open(&mgr, spec("local", "claude", &fx.alpha, Some(&fx.personal), &["--resume", ID_PLAIN])).unwrap();
    assert!(e.wait_for("FAKE CLAUDE ready", 10.0), "{}", e.text());
    assert!(e.text().contains(&format!("FAKE CLAUDE args=[--resume {ID_PLAIN}]")), "{}", e.text());
    let p = profiles::list_profiles_impl("local").unwrap();
    let rc_of = |dir: &str| p.iter().find(|x| x.config_dir == dir).map(|x| x.remote_control);
    assert_eq!((rc_of(&fx.personal), rc_of(&fx.main)), (Some(false), Some(true)));
    e.send("/exit\n");
    assert_eq!(e.wait_exit(10.0), Some(Some(0)));
    set(true);
    assert_eq!(names_in(&fx.personal), personal_files);

    // One host per conversation: a session live in a process Tether did not start
    // (the registry names this test process) is never resumed beside it.
    let before = claude_log(&fx.home).len();
    let err = Term::open(&mgr, spec("local", "claude", &fx.alpha, Some(&fx.personal), &["--resume", ID_LIVE]))
        .err()
        .expect("refused");
    assert!(err.starts_with("LIVE_ELSEWHERE"), "{err}");
    assert!(err.contains(&format!("pid {}", std::process::id())), "{err}");
    // Under another account too: it is the same conversation.
    assert!(Term::open(&mgr, spec("local", "claude", &fx.alpha, Some(&fx.main), &["-r", ID_LIVE])).is_err());
    assert_eq!(claude_log(&fx.home).len(), before, "nothing was started");

    // A session whose folder is gone does not start somewhere else.
    let before = claude_log(&fx.home).len();
    let err = Term::open(&mgr, spec("local", "claude", &fx.gone, Some(&fx.main), &["--resume", ID_SHARED]))
        .err()
        .expect("refused");
    assert_eq!(err, format!("the session's folder no longer exists: {}", fx.gone));
    assert_eq!(claude_log(&fx.home).len(), before);
    assert!(Term::open(&mgr, spec("local", "editor", &fx.alpha, None, &[])).is_err());

    // kill_all, as the page-load hook and the quit path call it.
    let a = Term::open(&mgr, spec("local", "shell", &fx.home, None, &[])).unwrap();
    let b = Term::open(&mgr, spec("local", "claude", &fx.alpha, Some(&fx.main), &[])).unwrap();
    assert_eq!(mgr.live_count(), 2);
    mgr.kill_all();
    assert_eq!(mgr.live_count(), 0);
    assert!(mgr.pid(&a.id).is_none() && mgr.pid(&b.id).is_none());
}

/// What a session's page shows, once `ready` holds of it.
fn page_until(mgr: &pty::PtyManager, views: &Views, tab: &str, what: &str, ready: impl Fn(&Facts) -> bool) -> Facts {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        let f = views.look(mgr, tab, None).unwrap().facts;
        if ready(&f) {
            return f;
        }
        assert!(Instant::now() < end, "{what}: {f:?}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Pages are switched on after a session has begun. It has one at once, and one that is resumed after its
/// end too. Only by the person's press the first is started again, with the mod and with what it may do.
fn pages(fx: &Fx) {
    let id = "dddddddd-0000-4000-8000-000000000001";
    let said = format!("{}/projects/{}/{id}.jsonl", fx.main, encode_cwd(&fx.alpha));
    write(&said, r#"{"type":"user","uuid":"dddddddd-0000-4000-8000-000000000002","parentUuid":null,"message":{"role":"user","content":"Set up the gate"}}"#.to_string() + "\n");
    let idle = Path::new(&fx.home).join(".fake-idle");
    write(&idle, "");
    let config = machines::config_path();
    let was = fs::read(&config).ok();
    let _ = fs::remove_file(&config);
    assert!(!talk::is_on(), "off until the person switches it on");
    let args = ["--resume", id, "--dangerously-skip-permissions", "--model", "opus"];
    let note = serde_json::json!({ "v": 1, "pane": "claude", "key": "k", "title": "Gate", "spec": { "machine": "local", "kind": "claude", "cwd": fx.alpha, "args": args } }).to_string();
    let mgr = pty::PtyManager::default();
    let open = || {
        let tab = mgr.open_unseen(spec("local", "claude", &fx.alpha, None, &args), note.clone()).unwrap();
        let end = Instant::now() + Duration::from_secs(10);
        while !mgr.leavable(&tab, false) {
            assert!(Instant::now() < end, "it never rests");
            std::thread::sleep(Duration::from_millis(50));
        }
        tab
    };
    let starts = || claude_log(&fx.home).into_iter().filter(|l| l.2.starts_with(&format!("--resume {id} "))).map(|l| l.2).collect::<Vec<_>>();
    let says = |tab: &str, status: &str| mgr.write(tab, format!("/runs {status}\r").as_bytes()).unwrap();
    let before = starts().len();

    let tab = open();
    says(&tab, "idle");
    // Neither the file nor its lock is there yet.
    talk::switch(true).unwrap();
    assert!(talk::is_on());
    let views = Views::default();
    std::thread::sleep(Duration::from_millis(300));
    let first = views.open(&mgr, &tab).unwrap();
    assert!(!first.rows.is_empty(), "{first:?}");
    let f = page_until(&mgr, &views, &tab, "one that ran before", |f| f.session.as_deref() == Some(id) && f.version.is_some());
    assert_eq!((f.state, f.broken, f.missing), (State::Prompt, None, None));
    assert!(f.blocks.is_some_and(|b| b.restart));
    assert_eq!(starts().len(), before + 1, "nothing was started anew for that");
    assert!(!starts().last().unwrap().contains("--plugin-dir"));

    // Not while it works or asks. A turn is said in the terminal too, and the terminal is believed first.
    for status in ["busy", "waiting dialog open", "shell"] {
        let own = if status == "busy" { "working" } else { "idle" };
        mgr.write(&tab, format!("/state {own}\r").as_bytes()).unwrap();
        says(&tab, status);
        page_until(&mgr, &views, &tab, status, |f| f.state != State::Prompt || f.background);
        assert!(views.restart(&mgr, &tab).is_err(), "{status}");
    }
    // Its terminal rests, and its file has not followed yet: a command may still run.
    says(&tab, "busy");
    std::thread::sleep(Duration::from_millis(300));
    mgr.write(&tab, b"/state idle\r").unwrap();
    page_until(&mgr, &views, &tab, "the terminal rests", |f| f.state == State::Prompt);
    let why = views.restart(&mgr, &tab).unwrap_err();
    assert!(why.contains("does not say"), "{why}");
    says(&tab, "idle");
    page_until(&mgr, &views, &tab, "rest", |f| f.state == State::Prompt && !f.background);
    // Nor with words of the person in Claude's box.
    mgr.typed(&tab, b"half a");
    assert!(views.restart(&mgr, &tab).unwrap_err().contains("own box"));
    mgr.turn(&tab).unwrap().unwrap().touch(false);
    assert_eq!(starts().len(), before + 1, "nothing was restarted by itself");

    let pid = mgr.pid(&tab);
    says(&tab, "idle");
    std::thread::sleep(Duration::from_millis(200));
    views.restart(&mgr, &tab).unwrap();
    assert!(mgr.pid(&tab) != pid && !pid_alive(pid.unwrap() as i32));
    let end = Instant::now() + Duration::from_secs(10);
    while starts().len() < before + 2 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
    let last = starts().pop().unwrap();
    assert_eq!(starts().len(), before + 2);
    for want in ["--dangerously-skip-permissions", "--model opus", "--plugin-dir"] {
        assert!(last.contains(want), "{want}: {last}");
    }
    assert!(!last.contains("From Tether"), "it is told nothing: {last}");
    let now: serde_json::Value = serde_json::from_str(&mgr.note(&tab).unwrap()).unwrap();
    assert_eq!((now["spec"]["args"][0].as_str(), now["restarted"].as_bool()), (Some("--resume"), Some(true)));
    says(&tab, "idle");
    let f = page_until(&mgr, &views, &tab, "after the restart", |f| f.state == State::Prompt && f.session.as_deref() == Some(id));
    assert_eq!((f.missing, f.blocks), (None, None), "the mod is on its way");
    says(&tab, "gone");
    std::thread::sleep(Duration::from_millis(200));
    mgr.kill(&tab).unwrap();

    // Resumed after its end.
    let tab = open();
    says(&tab, "idle");
    std::thread::sleep(Duration::from_millis(300));
    assert!(!views.open(&mgr, &tab).unwrap().rows.is_empty());
    says(&tab, "gone");
    std::thread::sleep(Duration::from_millis(200));
    mgr.kill_all();

    // A file that cannot be read is no silence: the reason comes to whoever switches.
    write(&config, "{ \"machines\": [");
    assert!(talk::switch(true).unwrap_err().contains("config.json"));
    assert!(!talk::is_on());
    match was {
        Some(b) => write(&config, b),
        None => drop(fs::remove_file(&config)),
    }
    for f in [s(&idle), said] {
        fs::remove_file(f).unwrap();
    }
}

/// Quit and keep: the terminals go to a real `tether --keeper`, and come back.
fn keep_running(fx: &Fx) {
    let exe = Path::new(env!("CARGO_BIN_EXE_tether"));
    let dir = tether_lib::machines::config_path().parent().unwrap().to_path_buf();
    assert!(dir.starts_with(&fx.root), "{dir:?}");
    let sockets = || -> Vec<PathBuf> {
        fs::read_dir(&dir).unwrap().flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "sock")).collect()
    };
    let alive = |pid: u32| unsafe { libc::kill(pid as i32, 0) == 0 };
    let gone = |pid: u32| {
        let end = Instant::now() + Duration::from_secs(5);
        while alive(pid) && Instant::now() < end {
            // This process started it and, unlike a Tether that quit, is still here to collect it.
            unsafe { libc::waitpid(pid as i32, std::ptr::null_mut(), libc::WNOHANG) };
            std::thread::sleep(Duration::from_millis(20));
        }
        !alive(pid)
    };

    let mgr = pty::PtyManager::default();
    let mut sh = Term::open(&mgr, spec("local", "shell", &fx.home, None, &[])).unwrap();
    let mut cl = Term::open(&mgr, spec("local", "claude", &fx.alpha, Some(&fx.main), &[])).unwrap();
    sh.send("kept=yes; echo up-$((1+1))\n");
    assert!(sh.wait_for("up-2", 10.0), "{}", sh.text());
    assert!(cl.wait_for("FAKE CLAUDE ready", 10.0), "{}", cl.text());
    sh.send("(sleep 1; echo while-away) & seq 1 300000 | tail -1\n");
    let pids = [mgr.pid(&sh.id).unwrap(), mgr.pid(&cl.id).unwrap()];

    // A keeper that cannot start: nothing is lost, and nothing was detached.
    assert!(keeper::leave(&mgr, Path::new("/usr/bin/false")).is_err());
    assert!(keeper::leave(&mgr, Path::new("/nowhere/tether")).is_err());
    assert_eq!((mgr.live_count(), sockets().len()), (2, 0));

    keeper::leave(&mgr, exe).unwrap();
    assert_eq!(mgr.list().len(), 0);
    drop(mgr);
    let socket = sockets().pop().expect("a keeper listens");
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(fs::metadata(&socket).unwrap().permissions().mode() & 0o777, 0o600);

    // Somebody who asks and goes away without an answer takes nothing.
    drop(std::os::unix::net::UnixStream::connect(&socket).unwrap());
    std::thread::sleep(Duration::from_millis(1500));
    assert!(pids.iter().all(|p| alive(*p)), "a program ended with its Tether");
    // The name of a keeper that is no more is cleaned up on the way.
    let stale = dir.join("keep-1.sock");
    drop(std::os::unix::net::UnixListener::bind(&stale).unwrap());

    let mgr = pty::PtyManager::default();
    assert_eq!(keeper::claim(&mgr), 2);
    assert_eq!(keeper::claim(&mgr), 0);
    let list = mgr.list();
    assert_eq!(list.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), [sh.id.as_str(), cl.id.as_str()]);
    assert!(list.iter().all(|i| i.note == "a note"));
    assert_eq!([mgr.pid(&sh.id).unwrap(), mgr.pid(&cl.id).unwrap()], pids);
    for t in [&mut sh, &mut cl] {
        let (tx, rx) = mpsc::channel();
        mgr.attach(&t.id, Box::new(move |e| drop(tx.send(e)))).unwrap();
        (t.mgr, t.rx, t.out) = (mgr.clone(), rx, Vec::new());
    }
    assert!(sh.wait_for("while-away", 5.0), "{}", sh.text());
    assert!(sh.text().contains("up-2") && sh.text().contains("300000"), "{}", sh.text());
    sh.send("echo still-$kept\n");
    assert!(sh.wait_for("still-yes", 5.0), "{}", sh.text());
    assert!(cl.wait_for("FAKE CLAUDE ready", 5.0), "{}", cl.text());
    let end = Instant::now() + Duration::from_secs(3);
    while !sockets().is_empty() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(sockets().is_empty(), "{:?}", sockets());

    // A session that ends while no Tether runs is still shown, once.
    sh.send("sleep 0.5; exit 0\n");
    std::thread::sleep(Duration::from_millis(100));
    keeper::leave(&mgr, exe).unwrap();
    assert!(gone(pids[0]));
    std::thread::sleep(Duration::from_millis(300));
    let mgr = pty::PtyManager::default();
    assert_eq!(keeper::claim(&mgr), 2);
    assert_eq!(mgr.live_count(), 1);
    let (tx, rx) = mpsc::channel();
    mgr.attach(&sh.id, Box::new(move |e| drop(tx.send(e)))).unwrap();
    (sh.mgr, sh.rx, sh.exit) = (mgr.clone(), rx, None);
    assert!(sh.wait_exit(5.0).is_some());
    mgr.kill_all();
    assert!(gone(pids[1]));
}

fn flow_control(fx: &Fx) {
    const MIB: u64 = 1024 * 1024;
    let mgr = pty::PtyManager::default();
    let mut t = Term::open(&mgr, spec("local", "shell", &fx.home, None, &[])).unwrap();
    t.send("echo ready-$((1+1))\n");
    assert!(t.wait_for("ready-2", 10.0), "{}", t.text());

    // A page that stops reading: the backend stops sending.
    t.ack = false;
    t.out.clear();
    t.send("yes\n");
    let end = Instant::now() + Duration::from_millis(1500);
    let mut worst = 0u64;
    while Instant::now() < end {
        t.pump(Duration::from_millis(20));
        worst = worst.max(mgr.unacked(&t.id).unwrap_or(0));
    }
    let held = t.out.len() as u64;
    assert!(held >= 256 * 1024, "the flood never got going: {held} bytes");
    assert!(worst < MIB, "{worst} bytes unacknowledged");
    assert!(held < MIB, "{held} bytes were sent without an acknowledgement");
    std::thread::sleep(Duration::from_millis(300));
    t.pump(Duration::from_millis(20));
    assert_eq!(t.out.len() as u64, held, "output kept coming while nothing was acknowledged");

    // The page catches up: output flows again, and stays bounded.
    mgr.ack(&t.id, held);
    t.ack = true;
    let end = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < end {
        t.pump(Duration::from_millis(20));
        worst = worst.max(mgr.unacked(&t.id).unwrap_or(0));
    }
    assert!(t.out.len() as u64 > held + MIB, "only {} bytes after the acknowledgement", t.out.len() as u64 - held);
    assert!(worst < MIB, "{worst} bytes unacknowledged");

    // Ctrl+C gets through the flood and stops it within a second.
    t.send("\u{3}");
    let sent = Instant::now();
    let mut quiet_since = Instant::now();
    let mut seen = t.out.len();
    loop {
        t.pump(Duration::from_millis(20));
        if t.out.len() != seen {
            seen = t.out.len();
            quiet_since = Instant::now();
        }
        if quiet_since.elapsed() >= Duration::from_millis(250) {
            break;
        }
        assert!(sent.elapsed() < Duration::from_secs(5), "the flood did not stop");
    }
    let stopped_after = quiet_since.duration_since(sent);
    assert!(stopped_after < Duration::from_secs(1), "stopped after {stopped_after:?}");
    t.out.clear();
    t.send("echo after-$((2+2))\n");
    assert!(t.wait_for("after-4", 10.0), "{}", t.text());
    mgr.kill(&t.id).unwrap();
}

fn local_files(fx: &Fx) {
    assert_eq!(fsops::fs_home_impl("local").unwrap(), fx.home);
    let names: Vec<String> = fsops::fs_list_impl("local", &fx.alpha).unwrap().into_iter().map(|e| e.name).collect();
    assert_eq!(names, ["README.md"]);

    let path = format!("{}/README.md", fx.alpha);
    let t = fsops::fs_read_text_impl("local", &path, None).unwrap();
    assert_eq!((t.text.as_str(), t.truncated, t.lossy), ("# Alpha\n\nlinje to: æøå\n", false, false));
    let cut = fsops::fs_read_text_impl("local", &path, Some(7)).unwrap();
    assert_eq!((cut.text.as_str(), cut.truncated), ("# Alpha", true));

    // A save with the stamp of the read goes through and returns the new stamp.
    let stamp = fsops::Expected { mtime_ms: Some(t.mtime_ms), size: Some(t.size) };
    let new = fsops::fs_write_text_checked("local", &path, "# Alpha\n\nedited\n", stamp).unwrap();
    assert_eq!(new.size, 16);
    // Something else wrote the file since: nothing is overwritten.
    fs::write(&path, "written by claude\n").unwrap();
    let err = fsops::fs_write_text_checked("local", &path, "mine\n", stamp).unwrap_err();
    assert_eq!(err, fsops::CHANGED);
    assert_eq!(fs::read_to_string(&path).unwrap(), "written by claude\n");
    let st = fsops::fs_stat_impl("local", &path).unwrap();
    assert_eq!((st.exists, st.size), (true, 18));
    assert!(!fsops::fs_stat_impl("local", &format!("{}/nope", fx.alpha)).unwrap().exists);

    // Not UTF-8: readable, flagged, so the editor does not offer to save it.
    let latin = format!("{}/latin1.txt", fx.alpha);
    fs::write(&latin, [b'b', b'l', 0xE5, b'\n']).unwrap();
    let l = fsops::fs_read_text_impl("local", &latin, None).unwrap();
    assert!(l.lossy && l.text.contains('\u{FFFD}'), "{l:?}");
    fs::remove_file(&latin).unwrap();
    assert_eq!(fsops::fs_read_text_impl("local", "/bin/ls", None).unwrap_err(), "BINARY");
    fs::write(&path, "# Alpha\n\nlinje to: æøå\n").unwrap();
}

fn pdf_export(fx: &Fx) {
    let browser = s(&fx.root.join("bin/fake-browser"));
    let out = s(&fx.root.join("tmp/out.pdf"));
    fs::write(&out, "%PDF-1.4 the old export %%EOF").unwrap();
    let html = "<!doctype html><title>t</title><h1>Tether</h1>";

    let got = pdf::export_pdf_with(&browser, html, &out, Duration::from_secs(10)).unwrap();
    assert_eq!(got, out);
    let bytes = fs::read(&out).unwrap();
    assert!(bytes.starts_with(b"%PDF-1.4\n") && bytes.ends_with(b"%%EOF\n"));

    // A browser that prints nothing leaves the old export alone.
    let err = pdf::export_pdf_with("/usr/bin/true", html, &out, Duration::from_secs(10)).unwrap_err();
    assert_eq!(err, "the browser did not produce a PDF");
    assert_eq!(fs::read(&out).unwrap(), bytes);
    assert!(pdf::export_pdf_with("/nonexistent/browser", html, &out, Duration::from_secs(10))
        .unwrap_err()
        .starts_with("could not start the browser"));
    // No temp file is left beside the target or in the temp folder.
    let left = names_in(&s(&fx.root.join("tmp")));
    assert!(left.iter().all(|n| !n.contains("tether-pdf") && !n.ends_with(".tmp")), "{left:?}");

    // The command's own lookup takes the override.
    std::env::set_var("TETHER_BROWSER", &browser);
    let res = pdf::export_pdf_impl(html, &out);
    std::env::remove_var("TETHER_BROWSER");
    assert_eq!(res.unwrap(), out);
}

fn machines_and_accounts(fx: &Fx) {
    let ids = |ms: Vec<tether_lib::types::Machine>| ms.into_iter().map(|m| (m.id, m.kind)).collect::<Vec<_>>();
    assert_eq!(ids(machines::list_machines_impl().unwrap()), [("local".to_string(), "local".to_string())]);
    for bad in ["", "local", "-oProxyCommand=touch x", "dev vm", "a;b", "$(id)"] {
        assert!(machines::add_machine_impl(bad).is_err(), "{bad:?} was accepted");
    }
    assert_eq!(
        ids(machines::add_machine_impl("devvm").unwrap()),
        [("local".to_string(), "local".to_string()), ("devvm".to_string(), "ssh".to_string())]
    );
    machines::add_machine_impl("devvm").unwrap();
    assert_eq!(machines::list_machines_impl().unwrap().len(), 2);
    assert!(machines::config_path().is_file());

    // An account added in Tether can be removed there; AccountDeck's cannot.
    profiles::reset_caches();
    profiles::add_profile_impl("local", "~/.tether/accounts/lab/", "Lab").unwrap();
    let lab_dir = format!("{}/.tether/accounts/lab", fx.home);
    assert!(Path::new(&lab_dir).is_dir());
    let ps = profiles::list_profiles_impl("local").unwrap();
    let lab = ps.iter().find(|p| p.name == "Lab").expect("Lab is listed");
    assert_eq!(
        (lab.config_dir.as_str(), lab.env_config_dir.as_deref(), lab.removable, lab.logged_in),
        (lab_dir.as_str(), Some(lab_dir.as_str()), true, false)
    );
    assert_eq!(ps.iter().filter(|p| p.removable).count(), 1);
    assert_eq!(
        profiles::remove_profile_impl("local", &fx.main).unwrap_err(),
        "This account comes from AccountDeck or is the default and cannot be removed here."
    );
    profiles::remove_profile_impl("local", "~/.tether/accounts/lab").unwrap();
    assert!(profiles::list_profiles_impl("local").unwrap().iter().all(|p| p.name != "Lab"));

    machines::add_machine_impl("gone-host").unwrap();
    assert_eq!(machines::remove_machine_impl("gone-host").unwrap().len(), 2);
}

fn remote_transport(fx: &Fx) {
    // A host name that ssh would read as an option never reaches ssh.
    let before = ssh_log(fx).len();
    for bad in ["-oProxyCommand=touch x", "dev vm", "a;b", ""] {
        let err = ssh::run_remote(bad, "true", None).unwrap_err();
        assert!(err.starts_with("invalid ssh host"), "{err}");
        assert!(Term::open(&pty::PtyManager::default(), spec(bad, "shell", "~", None, &[])).is_err());
    }
    assert_eq!(ssh_log(fx).len(), before);

    // The script arrives whole, with its quotes, and its input on stdin.
    let out = ssh::run_remote(
        "devvm",
        "read -r a; printf '%s|%s|%s' \"$HOME\" \"it's a \\\"test\\\" \\\\ $a\" \"$(command -v claude)\"",
        Some(b"from stdin\n"),
    )
    .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out),
        format!("{0}|it's a \"test\" \\ from stdin|{0}/.local/bin/claude", fx.rhome)
    );
    let err = ssh::run_remote("devvm", "echo nope >&2; exit 3", None).unwrap_err();
    assert_eq!(err.trim(), "nope");

    // What ssh is asked for: a shared connection, no prompt, no option that the
    // user's config could turn against the call, and no connect timeout of ours.
    let log = ssh_log(fx);
    let (_, kind, opts) = log.iter().rev().find(|(h, _, _)| h == "devvm").unwrap();
    assert_eq!(kind, "batch");
    for want in [
        "ControlMaster=auto",
        "ControlPersist=600",
        "BatchMode=yes",
        "RemoteCommand=none",
        "ClearAllForwardings=yes",
        "ServerAliveInterval=10",
        "ServerAliveCountMax=2",
        " -T",
    ] {
        assert!(opts.contains(want), "missing {want} in {opts}");
    }
    assert!(!opts.contains("ConnectTimeout") && !opts.contains("EscapeChar"), "{opts}");
    let control = opts.split(' ').find(|o| o.starts_with("ControlPath=")).unwrap();
    assert_eq!(control, format!("ControlPath=\"{}/.ssh/t-%C\"", fx.home));
    assert!(format!("{}/.ssh/t-", fx.home).len() + 40 <= 86);
    let ssh_dir = fs::metadata(format!("{}/.ssh", fx.home)).unwrap();
    assert_eq!(ssh_dir.mode() & 0o777, 0o700);

    // Unreachable, not a POSIX host, unknown: each says what is wrong.
    let err = ssh::run_remote("devvm.down", "true", None).unwrap_err();
    assert!(err.contains("Connection refused"), "{err}");
    let err = ssh::run_remote("devvm.win", "true", None).unwrap_err();
    assert!(err.starts_with("This host has no POSIX shell"), "{err}");
    let err = sessions::list_sessions_impl("nowhere").unwrap_err();
    assert!(err.contains("Could not resolve hostname"), "{err}");

    // A host that never answers costs one deadline, and its ssh is not left behind.
    let t0 = Instant::now();
    let err = sessions::list_sessions_impl("devvm.hang").unwrap_err();
    let took = t0.elapsed();
    assert!(took >= Duration::from_millis(7900) && took < Duration::from_secs(13), "{took:?}: {err}");
    assert!(err.contains("timed out"), "{err}");
    let pid: i32 = fs::read_to_string(fx.root.join("log/hang.pid")).unwrap().trim().parse().unwrap();
    assert!(wait_gone(pid, 3), "the ssh process of the timed-out call is still running");
}

fn remote_profiles(fx: &Fx) {
    profiles::reset_caches();
    let default_dir = format!("{}/.claude", fx.rhome);
    let alt_dir = format!("{}/alt", fx.rhome);
    let local_before = claude_log(&fx.home).len();

    // `~` is the remote home, not this Mac's.
    profiles::add_profile_impl("devvm", "~/alt", "Alt").unwrap();
    let ps = profiles::list_profiles_impl("devvm").unwrap();
    let got: Vec<(&str, &str, Option<&str>, bool, Option<&str>, bool)> = ps
        .iter()
        .map(|p| (p.name.as_str(), p.config_dir.as_str(), p.env_config_dir.as_deref(), p.logged_in, p.email.as_deref(), p.removable))
        .collect();
    assert_eq!(
        got,
        [
            ("Default", default_dir.as_str(), Some(default_dir.as_str()), true, Some("remote@example.test"), false),
            ("Alt", alt_dir.as_str(), Some(alt_dir.as_str()), false, None, true),
        ]
    );
    assert!(ps.iter().all(|p| p.machine == "devvm"));
    assert_eq!(ps[0].plan.as_deref(), Some("team"));
    // The remote claude was asked for both, each under its own config dir; the local one was not.
    let checks: Vec<String> = claude_log(&fx.rhome)
        .into_iter()
        .filter(|(_, _, a)| a == "auth status --json")
        .map(|(d, _, _)| d)
        .collect();
    assert_eq!(checks, [default_dir.clone(), alt_dir.clone()]);
    assert_eq!(claude_log(&fx.home).len(), local_before);

    // The same entry is found again under the text the user typed.
    profiles::remove_profile_impl("devvm", "~/alt").unwrap();
    assert_eq!(profiles::list_profiles_impl("devvm").unwrap().len(), 1);
    profiles::add_profile_impl("devvm", "~/alt", "Alt").unwrap();

    // A machine without claude says so.
    if skip_bare() {
        return;
    }
    let ps = profiles::list_profiles_with("bare", true).unwrap();
    assert_eq!(ps.len(), 1);
    assert_eq!(ps[0].name, "Default");
    let notes = sessions::scan_notes("bare");
    assert!(notes.iter().any(|n| n.starts_with("claude not found on bare")), "{notes:?}");
}

fn remote_sessions(fx: &Fx) {
    profiles::reset_caches();
    profiles::add_profile_impl("devvm", "~/alt", "Alt").unwrap();
    let default_dir = format!("{}/.claude", fx.rhome);
    let alt_dir = format!("{}/alt", fx.rhome);
    let rows = sessions::list_sessions_impl("devvm").unwrap();
    let got: Vec<(&str, &str, &str, &str, Option<&str>)> = rows
        .iter()
        .map(|r| {
            (
                r.session_id.as_str(),
                r.profile_name.as_str(),
                r.title.as_str(),
                r.cwd.as_str(),
                r.live.as_ref().map(|l| l.status.as_str()),
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            (RID_PLAIN, "Default", "Deploy", "/srv/app", Some("busy")),
            // The first cwd lies past 96 KB: listed, with the right folder.
            (RID_FAR, "Default", "what next?", "/srv/app", None),
            // Hard-linked into a second account: one row.
            (RID_LINK, "Default", "shared lib", "/srv/lib", None),
        ],
        "{rows:#?}"
    );
    assert!(rows.iter().all(|r| r.machine == "devvm" && r.config_dir == default_dir));
    assert_eq!(row(&rows, RID_LINK).reachable_from, [default_dir.clone(), alt_dir]);
    let r = row(&rows, RID_PLAIN);
    assert_eq!(r.transcript_path, format!("{default_dir}/projects/-srv-app/{RID_PLAIN}.jsonl"));
    assert_eq!(r.git_branch.as_deref(), Some("main"));
    assert_eq!(r.size_bytes, fs::metadata(&r.transcript_path).unwrap().len());
    assert_eq!(r.live.as_ref().unwrap().pid, std::process::id());
    assert!(sessions::scan_notes("devvm").is_empty(), "{:?}", sessions::scan_notes("devvm"));

    // Nothing changed: the next scan lists again and reads no transcript.
    let before = ssh_calls(fx, "devvm");
    let again = sessions::list_sessions_impl("devvm").unwrap();
    assert_eq!(again.len(), 3);
    assert_eq!(ssh_calls(fx, "devvm") - before, 1, "an unchanged scan is one call");
    // The folders do not exist there, and the same call says so.
    assert!(rows.iter().all(|r| !r.cwd_missing), "not asked yet");
    assert!(again.iter().all(|r| r.cwd_missing), "{again:#?}");

    // The same scripts under dash, which is stricter than bash.
    let ids = |rs: &[SessionInfo]| rs.iter().map(|r| (r.session_id.clone(), r.title.clone(), r.cwd.clone())).collect::<Vec<_>>();
    let dash = sessions::list_sessions_impl("devvm.dash").unwrap();
    assert_eq!(ids(&dash), ids(&rows));
    // Start-up files that print do not corrupt the replies.
    let banner = sessions::list_sessions_impl("devvm.banner").unwrap();
    assert_eq!(ids(&banner), ids(&rows));
}

fn remote_cap_and_failed_chunk(fx: &Fx) {
    profiles::reset_caches();
    // Call 1 finds the profiles, 2 lists, 3 reads the first 40 transcripts, 4 fails.
    let host = "many.fail4";
    let rows = sessions::list_sessions_impl(host).unwrap();
    let notes = sessions::scan_notes(host);
    assert_eq!(rows.len(), 40, "{notes:?}");
    assert!(notes.iter().any(|n| n.contains("100 older sessions not listed")), "{notes:?}");
    assert!(notes.iter().any(|n| n.starts_with("260 sessions are not listed yet")), "{notes:?}");
    // The newest come first, so what is shown is the top of the list.
    assert_eq!(rows[0].title, "job 0");
    assert_eq!(rows[39].title, "job 39");
    assert_eq!(ssh_calls(fx, host), 4);

    // The next refresh keeps what it has and reads only the rest: 1 list + 7 chunks.
    let rows = sessions::list_sessions_impl(host).unwrap();
    let notes = sessions::scan_notes(host);
    assert_eq!(rows.len(), 300, "{notes:?}");
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].contains("100 older sessions not listed"), "{notes:?}");
    assert_eq!(ssh_calls(fx, host), 4 + 1 + 7);
    assert_eq!(rows[299].title, "job 299");
    let distinct: HashSet<&str> = rows.iter().map(|r| r.session_id.as_str()).collect();
    assert_eq!(distinct.len(), 300);
}

fn remote_files(fx: &Fx) {
    let dir = format!("{}/files", fx.rhome);
    let on_disk = |name: &str| fs::read(format!("{dir}/{name}")).unwrap();
    assert_eq!(fsops::fs_home_impl("devvm").unwrap(), fx.rhome);
    assert_eq!(fsops::fs_home_impl("devvm.banner").unwrap(), fx.rhome);

    let list = fsops::fs_list_impl("devvm", &dir).unwrap();
    let names: Vec<(&str, bool, u64)> = list.iter().map(|e| (e.name.as_str(), e.is_dir, e.size)).collect();
    // Folders first; names with a tab or two leading dots are listed as they are.
    assert_eq!((names[0].0, names[0].1), ("sub", true));
    let files: HashSet<(&str, u64)> = names.iter().filter(|n| !n.1).map(|n| (n.0, n.2)).collect();
    assert_eq!(
        files,
        HashSet::from([
            ("..dots", 4),
            ("big.txt", 5120),
            ("data.bin", 300_000),
            ("empty.bin", 0),
            ("latin1.txt", 7),
            ("link.md", 25),
            ("notes.md", 25),
            ("script.sh", 18),
            ("tab\tname.txt", 3),
        ]),
        "{names:?}"
    );
    assert!(list.iter().all(|e| e.path == format!("{dir}/{}", e.name)));
    assert_eq!(fsops::fs_list_limited("devvm", &dir, Some(3)).unwrap().len(), 4);
    assert_eq!(fsops::fs_list_impl("devvm.dash", &dir).unwrap().len(), list.len());
    assert!(fsops::fs_list_impl("devvm", &format!("{dir}/nope")).is_err());

    // Read: text, a size limit, bytes that are not UTF-8, a binary, through a banner.
    let notes = format!("{dir}/notes.md");
    let t = fsops::fs_read_text_impl("devvm", &notes, None).unwrap();
    assert_eq!((t.text.as_str(), t.truncated, t.lossy, t.size), ("# Notes\nlinje to: æøå\n", false, false, 25));
    assert_eq!(fsops::fs_read_text_impl("devvm.banner", &notes, None).unwrap().text, t.text);
    assert_eq!(fsops::fs_read_text_impl("devvm.dash", &notes, None).unwrap().text, t.text);
    let cut = fsops::fs_read_text_impl("devvm", &notes, Some(7)).unwrap();
    assert_eq!((cut.text.as_str(), cut.truncated), ("# Notes", true));
    assert!(fsops::fs_read_text_impl("devvm", &format!("{dir}/latin1.txt"), None).unwrap().lossy);
    assert_eq!(fsops::fs_read_text_impl("devvm", &format!("{dir}/data.bin"), None).unwrap_err(), "BINARY");
    assert_eq!(fsops::fs_read_text_impl("devvm", &format!("{dir}/empty.bin"), None).unwrap().text, "");

    let st = fsops::fs_stat_impl("devvm", &notes).unwrap();
    assert_eq!((st.exists, st.size, st.mtime_ms), (true, 25, t.mtime_ms));
    assert!(!fsops::fs_stat_impl("devvm", &format!("{dir}/nope")).unwrap().exists);
    assert!(fsops::fs_stat_impl("devvm.down", &notes).is_err(), "an unreachable host is not 'unchanged'");

    // Save with the stamp of the read; a stale stamp writes nothing.
    let stamp = fsops::Expected { mtime_ms: Some(t.mtime_ms), size: Some(t.size) };
    let edited = "# Notes\nendret: æøå ✓\n";
    let new = fsops::fs_write_text_checked("devvm", &notes, edited, stamp).unwrap();
    assert_eq!(on_disk("notes.md"), edited.as_bytes());
    assert_eq!(new.size, edited.len() as u64);
    assert_eq!(fsops::fs_write_text_checked("devvm", &notes, "stale\n", stamp).unwrap_err(), fsops::CHANGED);
    assert_eq!(on_disk("notes.md"), edited.as_bytes());
    // Through the link: the link stays a link and the target gets the text.
    fsops::fs_write_text_impl("devvm", &format!("{dir}/link.md"), "via link\n").unwrap();
    assert!(fs::symlink_metadata(format!("{dir}/link.md")).unwrap().file_type().is_symlink());
    assert_eq!(on_disk("notes.md"), b"via link\n");
    // The mode survives a save, and a new file can be created.
    fsops::fs_write_text_impl("devvm", &format!("{dir}/script.sh"), "#!/bin/sh\necho two\n").unwrap();
    assert_eq!(fs::metadata(format!("{dir}/script.sh")).unwrap().mode() & 0o777, 0o755);
    fsops::fs_write_text_impl("devvm.dash", &format!("{dir}/new.txt"), "new\n").unwrap();
    assert_eq!(on_disk("new.txt"), b"new\n");

    // The connection drops after 1,000 of 5,120 bytes: the file is as it was and nothing is left behind.
    let before = names_in(&dir);
    let err = fsops::fs_write_text_impl("devvm.cut1000", &format!("{dir}/big.txt"), &"X".repeat(5120)).unwrap_err();
    assert!(err.contains("incomplete upload"), "{err}");
    assert_eq!(on_disk("big.txt"), "0123456789abcdef".repeat(320).as_bytes());
    assert_eq!(names_in(&dir), before);

    // Download: the exact bytes, also behind a banner; a failure leaves the old copy.
    let dest = s(&fx.root.join("tmp/data.bin"));
    fsops::fs_download_impl("devvm", &format!("{dir}/data.bin"), &dest).unwrap();
    assert!(fs::read(&dest).unwrap() == on_disk("data.bin"), "downloaded bytes differ");
    fsops::fs_download_impl("devvm.banner", &format!("{dir}/data.bin"), &dest).unwrap();
    assert!(fs::read(&dest).unwrap() == on_disk("data.bin"), "bytes differ behind a banner");
    assert!(fsops::fs_download_impl("devvm", &format!("{dir}/nope.bin"), &dest).is_err());
    assert!(fsops::fs_download_impl("devvm.down", &format!("{dir}/data.bin"), &dest).is_err());
    assert!(fs::read(&dest).unwrap() == on_disk("data.bin"), "a failed download replaced the file");
    let empty = s(&fx.root.join("tmp/empty.bin"));
    fsops::fs_download_impl("devvm", &format!("{dir}/empty.bin"), &empty).unwrap();
    assert_eq!(fs::metadata(&empty).unwrap().len(), 0);

    // Opening a remote file for a viewer: cached under the fixture home, fetched once.
    let local = fsops::fs_local_path_impl("devvm", &format!("{dir}/data.bin")).unwrap();
    assert!(local.starts_with(&fx.home), "{local}");
    assert!(fs::read(&local).unwrap() == on_disk("data.bin"));
    let calls = ssh_calls(fx, "devvm");
    assert_eq!(fsops::fs_local_path_impl("devvm", &format!("{dir}/data.bin")).unwrap(), local);
    assert_eq!(ssh_calls(fx, "devvm") - calls, 1, "an unchanged file is one probe, no download");
    assert!(fsops::fs_local_path_max("devvm", &format!("{dir}/big.txt"), Some(1000)).is_err());
    assert_eq!(ssh_calls(fx, "devvm") - calls, 2, "a file over the limit is refused before any download");
}

fn remote_switch(fx: &Fx) {
    let from = format!("{}/.claude/projects/-srv-app/{RID_PLAIN}.jsonl", fx.rhome);
    let alt = format!("{}/alt", fx.rhome);
    let to = switch::switch_account_impl("devvm.banner", &from, &alt).unwrap();
    assert_eq!(to, format!("{alt}/projects/-srv-app/{RID_PLAIN}.jsonl"));
    let (a, b) = (fs::metadata(&from).unwrap(), fs::symlink_metadata(&to).unwrap());
    assert!(b.file_type().is_file() && a.ino() == b.ino(), "the other account does not hold the same file");
    // Again: nothing to do, same answer.
    assert_eq!(switch::switch_account_impl("devvm", &from, &alt).unwrap(), to);

    // A transcript that is gone is an error, not a dangling link.
    let missing = format!("{}/.claude/projects/-srv-app/{RID_LINK}.jsonl", fx.rhome);
    assert!(switch::switch_account_impl("devvm", &missing, &alt).is_err());
    assert!(fs::symlink_metadata(format!("{alt}/projects/-srv-app/{RID_LINK}.jsonl")).is_err());

    // The session is now one row that both accounts reach.
    profiles::reset_caches();
    profiles::add_profile_impl("devvm", "~/alt", "Alt").unwrap();
    let rows = sessions::list_sessions_impl("devvm").unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(row(&rows, RID_PLAIN).reachable_from, [format!("{}/.claude", fx.rhome), alt]);
}

fn remote_pty(fx: &Fx) {
    let mgr = pty::PtyManager::default();
    let dir = format!("{}/files", fx.rhome);
    let alt = format!("{}/alt", fx.rhome);

    let mut c = Term::open(&mgr, spec("devvm", "claude", &dir, Some(&alt), &["--resume", RID_PLAIN, "-n", "it's \"q\""])).unwrap();
    assert!(c.wait_for("FAKE CLAUDE ready", 15.0), "{}", c.text());
    let text = c.text();
    for want in [
        format!("FAKE CLAUDE args=[--resume {RID_PLAIN} -n it's \"q\" {RC}]"),
        format!("config={alt}"),
        format!("cwd={dir}"),
        "colorterm=truecolor".to_string(),
    ] {
        assert!(text.contains(&want), "missing {want:?} in {text}");
    }
    // The remote claude ran, under the remote home.
    let last = claude_log(&fx.rhome).pop().unwrap();
    assert_eq!((last.0.as_str(), last.1.as_str()), (alt.as_str(), dir.as_str()));
    // `~.` at the start of a line is input, not ssh's escape.
    let log = ssh_log(fx);
    let (_, kind, opts) = log.iter().rev().find(|(h, _, _)| h == "devvm").unwrap();
    assert_eq!(kind, "tty");
    assert!(opts.contains("EscapeChar=none") && opts.contains("-tt") && !opts.contains("BatchMode"), "{opts}");
    assert!(!opts.contains("ConnectTimeout"), "{opts}");
    c.send("~.ping\n");
    assert!(c.wait_for("GOT:~.ping", 10.0), "{}", c.text());
    c.send("/exit\n");
    assert_eq!(c.wait_exit(10.0), Some(Some(0)), "{}", c.text());

    // No file of it is here, and it has said with its start which key sends there and answers no question.
    let idle = Path::new(&fx.rhome).join(".fake-idle");
    write(&idle, "");
    let keys = Path::new(&fx.rhome).join(".claude/keybindings.json");
    let tells = |own: Option<&str>| {
        match own {
            Some(own) => write(&keys, own),
            None => drop(fs::remove_file(&keys)),
        }
        let mut t = Term::open(&mgr, spec("devvm", "claude", &dir, None, &["--resume", RID_PLAIN])).unwrap();
        mgr.set_note(&t.id, serde_json::json!({ "v": 1, "pane": "claude", "key": "k", "title": "App", "spec": { "machine": "devvm", "kind": "claude", "cwd": dir, "args": [] } }).to_string());
        assert!(t.wait_for("FAKE CLAUDE ready", 15.0), "{}", t.text());
        let end = std::time::Instant::now() + Duration::from_secs(10);
        while mgr.doing(&t.id) != Some(pty::Doing::Rests) {
            assert!(std::time::Instant::now() < end, "{}", t.text());
            std::thread::sleep(Duration::from_millis(50));
        }
        let told = mgr.nudge(&t.id, "go on over there");
        // The stand-in reads a line at a time.
        let shown = t.wait_for("go on over there", if told { 10.0 } else { 1.0 });
        mgr.kill(&t.id).unwrap();
        (told, shown)
    };
    assert_eq!(tells(None), (true, true));
    assert_eq!(tells(Some("{ broken")), (false, false), "without a key nothing is written");
    fs::remove_file(&keys).unwrap();
    goes_on_over_ssh(fx, &mgr, &dir);
    fs::remove_file(&idle).unwrap();

    // With no account given the variable stays unset on the remote side.
    let mut d = Term::open(&mgr, spec("devvm", "claude", &dir, None, &[])).unwrap();
    assert!(d.wait_for("config=<unset>", 15.0), "{}", d.text());
    mgr.kill(&d.id).unwrap();

    let mut sh = Term::open(&mgr, spec("devvm", "shell", &dir, None, &[])).unwrap();
    sh.send("echo remote-$((6*7))-$PWD-$COLORTERM\n");
    assert!(sh.wait_for(&format!("remote-42-{dir}-truecolor"), 15.0), "{}", sh.text());
    sh.send("exit\n");
    assert_eq!(sh.wait_exit(10.0), Some(Some(0)), "{}", sh.text());

    // A folder that is gone on the remote: said in the tab, nothing started elsewhere.
    let before = claude_log(&fx.rhome).len();
    let gone = format!("{}/nope", fx.rhome);
    let mut g = Term::open(&mgr, spec("devvm", "claude", &gone, None, &["--resume", RID_PLAIN])).unwrap();
    assert_eq!(g.wait_exit(15.0), Some(Some(1)), "{}", g.text());
    assert!(g.text().contains(&format!("the session's folder no longer exists: {gone}")), "{}", g.text());
    assert_eq!(claude_log(&fx.rhome).len(), before);

    // A machine without claude.
    if !skip_bare() {
        let mut n = Term::open(&mgr, spec("bare", "claude", "~", None, &[])).unwrap();
        assert_eq!(n.wait_exit(15.0), Some(Some(127)), "{}", n.text());
        assert!(n.text().contains("claude not found on bare"), "{}", n.text());
    }
    assert_eq!(mgr.live_count(), 0);
}

/// Over ssh: it goes on when its limit is over and after a broken answer, and only over a line that is open.
fn goes_on_over_ssh(fx: &Fx, mgr: &pty::PtyManager, dir: &str) {
    let id = "bbbbbbbb-0000-4000-8000-0000000000aa";
    let said = format!("{}/.claude/projects/{}/{id}.jsonl", fx.rhome, encode_cwd(dir));
    let mut t = Term::open(mgr, spec("devvm", "claude", dir, None, &["--resume", id])).unwrap();
    let tab = t.id.clone();
    mgr.set_note(&tab, serde_json::json!({ "v": 1, "pane": "claude", "key": "k", "title": "App", "spec": { "machine": "devvm", "kind": "claude", "cwd": dir, "args": [] } }).to_string());
    assert!(t.wait_for("FAKE CLAUDE ready", 15.0), "{}", t.text());
    let does = |want: pty::Doing| {
        let end = Instant::now() + Duration::from_secs(10);
        while mgr.doing(&tab) != Some(want) {
            assert!(Instant::now() < end, "{want:?}: {:?}", mgr.doing(&tab));
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let own = format!("{}/.claude/sessions", fx.rhome);
    let ours = || -> Vec<PathBuf> {
        let all = fs::read_dir(&own).into_iter().flatten().flatten().map(|f| f.path());
        all.filter(|p| fs::read_to_string(p).is_ok_and(|s| s.contains(id) && s.contains("\"idle\""))).collect()
    };
    mgr.write(&tab, b"/runs idle\r").unwrap();
    let end = Instant::now() + Duration::from_secs(10);
    while ours().is_empty() {
        assert!(Instant::now() < end, "its own file");
        std::thread::sleep(Duration::from_millis(50));
    }
    // What it says of itself opens and closes its box again after what was typed here.
    let settle = |state: &str, want: pty::Doing| {
        mgr.write(&tab, b"/state working\r").unwrap();
        does(pty::Doing::Works);
        mgr.write(&tab, format!("/state {state}\r").as_bytes()).unwrap();
        does(want);
    };
    settle("idle", pty::Doing::Rests);

    let now = 1_797_071_500;
    let add = |line: &str| write(Path::new(&said), format!("{line}\n"));
    let told = std::cell::RefCell::new(Vec::new());
    let tell = |_: &str, why: Option<&str>| told.borrow_mut().push(why.map(str::to_string));
    let looks = || ssh_log(fx).iter().filter(|(h, kind, _)| h == "devvm" && kind == "batch").count();

    add(&format!(r#"{{"type":"assistant","timestamp":"2026-12-12T10:30:31.000Z","isApiErrorMessage":true,"error":"rate_limit","quotaLimits":{{"resetsAt":{},"rateLimitType":"five_hour"}},"message":{{"content":[{{"type":"text","text":"You've hit your session limit"}}]}}}}"#, now + 3600));
    let mut all = tether_lib::over_ssh::All::default();
    let noline = fx.root.join("log/noline");
    write(&noline, "");
    let n = looks();
    all.round(mgr, now, &tell);
    all.round(mgr, now + 5, &tell);
    assert_eq!(looks(), n, "without an open line nothing is asked");
    fs::remove_file(&noline).unwrap();
    all.round(mgr, now + 70, &tell);
    assert_eq!(looks(), n + 1);
    all.round(mgr, now + 3500, &tell);
    assert_eq!(looks(), n + 1, "it waits for the end of the limit without looking");
    all.round(mgr, now + 3640, &tell);
    assert_eq!(looks(), n + 2);
    assert!(t.wait_for("The limit is over", 10.0), "{}", t.text());

    // An answer that broke off.
    settle("error", pty::Doing::Failed);
    add(r#"{"type":"assistant","timestamp":"2026-12-12T12:30:31.000Z","isApiErrorMessage":true,"error":"server_error","message":{"model":"<synthetic>","content":[{"type":"text","text":"API Error"}]}}"#);
    write(Path::new(&fx.rhome).join(".local/bin/getent"), "#!/bin/sh\nexit 0\n");
    fs::set_permissions(Path::new(&fx.rhome).join(".local/bin/getent"), fs::Permissions::from_mode(0o755)).unwrap();
    all.round(mgr, now + 4000, &tell);
    all.round(mgr, now + 4016, &tell);
    assert!(t.wait_for("Your last answer broke off", 10.0), "{}", t.text());
    fs::remove_file(Path::new(&fx.rhome).join(".local/bin/getent")).unwrap();
    assert!(told.borrow().is_empty(), "{:?}", told.borrow());

    mgr.kill(&tab).unwrap();
    fs::remove_dir_all(Path::new(&said).parent().unwrap()).unwrap();
    for f in ours() {
        fs::remove_file(f).unwrap();
    }
}

/// Remote Control ids mapped to where they run: registry files of every local
/// profile, of every profile and `~/.claude*` dir on an ssh machine, and the
/// `bridge-session` records of transcripts the scans have read.
/// A session on a paired machine as a page here: read, written to and started again there. An answer that is
/// lost costs no row and sends nothing twice, and an older Tether there is a reason and no page.
fn far_pages(fx: &Fx, mgr: &pty::PtyManager, there: &pty::PtyManager, machine: &str) {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;
    let id = "dddddddd-0000-4000-8000-000000000003";
    let said = format!("{}/projects/{}/{id}.jsonl", fx.main, encode_cwd(&fx.alpha));
    let line = |uuid: u32, text: &str| format!("{{\"type\":\"user\",\"uuid\":\"eeeeeeee-0000-4000-8000-{uuid:012}\",\"message\":{{\"role\":\"user\",\"content\":\"{text}\"}}}}\n");
    write(&said, line(1, "Set up the gate"));
    let idle = Path::new(&fx.home).join(".fake-idle");
    write(&idle, "");
    let args = ["--resume", id, "--dangerously-skip-permissions"];
    let mut t = Term::open(mgr, spec(machine, "claude", &fx.alpha, None, &args)).unwrap();
    assert!(t.wait_for("FAKE CLAUDE ready", 10.0), "{}", t.text());
    let tab = (0..50).find_map(|_| {
        std::thread::sleep(Duration::from_millis(100));
        mgr.far_places().unwrap_or_default().into_iter().find(|(here, ..)| *here == t.id).map(|(.., tab)| tab)
    }).expect("its terminal is known by the name it has there");
    // As the window here describes it: by the key of the machine it runs on.
    there.set_note(&tab, serde_json::json!({ "v": 1, "pane": "claude", "key": "k", "title": "Gate", "spec": { "machine": machine, "kind": "claude", "cwd": fx.alpha, "args": args } }).to_string());
    let says = |status: &str| there.write(&tab, format!("/runs {status}\r").as_bytes()).unwrap();
    says("idle");

    let lost = Arc::new(AtomicBool::new(false));
    let far = Arc::new(Far::by({
        let lost = Arc::clone(&lost);
        move |machine: &str, step: Step, wait: Duration| {
            let said = peer::ask_within(machine, STEP, serde_json::json!(step), wait).unwrap();
            // It was done there, and nobody here hears of it.
            if lost.load(Ordering::SeqCst) { Err("The connection to the other machine was lost.".into()) } else { said }
        }
    }));
    let shown = t.id.clone();
    let until = |what: &str, ready: &dyn Fn(&serde_json::Value) -> bool| {
        let end = Instant::now() + Duration::from_secs(15);
        loop {
            let v = far.look(mgr, &shown, None).unwrap();
            if ready(&v) {
                return v;
            }
            assert!(Instant::now() < end, "{what}: {}, held {:?}, does {:?}, rows {:?}", v["facts"], there.held(&tab), there.doing(&tab), v["rows"].as_array().and_then(|r| r.last()));
            std::thread::sleep(Duration::from_millis(40));
        }
    };
    let words = |v: &serde_json::Value| v["rows"].as_array().unwrap().iter().filter(|r| r["kind"] == "person").map(|r| r["text"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    std::thread::sleep(Duration::from_millis(400));
    let first = far.open(mgr, &t.id).unwrap();
    assert_eq!(words(&first), ["Set up the gate"], "{first}");
    let v = until("it rests", &|v| v["facts"]["state"] == "prompt" && v["facts"]["version"].is_string());
    assert_eq!(v["facts"]["blocks"]["restart"], true, "{}", v["facts"]);
    assert_eq!(v["facts"]["guessed"], false, "{}", v["facts"]);

    // Work beside the prompt there is no turn here: that machine says it, in its own words.
    says("shell");
    until("a command beside its prompt", &|v| v["facts"]["state"] == "prompt" && v["facts"]["background"] == true);
    assert!(far.restart(mgr, &t.id).unwrap_err().contains("background"));
    says("idle");
    until("the command is over", &|v| v["facts"]["background"] == false);

    // An answer is lost with a row in it. The next one has the row, and all of the end with it.
    fs::OpenOptions::new().append(true).open(&said).unwrap().write_all(line(2, "And paint it").replace("\"uuid\"", "\"parentUuid\":\"eeeeeeee-0000-4000-8000-000000000001\",\"uuid\"").as_bytes()).unwrap();
    lost.store(true, Ordering::SeqCst);
    let v = far.look(mgr, &t.id, None).unwrap();
    assert!(v["away"].is_string() && v.get("rows").is_none(), "{v}");
    assert!(far.look(mgr, &t.id, None).unwrap()["away"].is_string());
    lost.store(false, Ordering::SeqCst);
    let v = far.look(mgr, &t.id, None).unwrap();
    assert_eq!((v["again"].as_bool(), words(&v)), (Some(true), vec!["Set up the gate".to_string(), "And paint it".to_string()]), "{v}");
    assert!(far.look(mgr, &t.id, None).unwrap().get("again").is_none());

    // Started again from here, with the mod and with what it may do. That machine has pages switched off for itself.
    assert!(!talk::is_on());
    far.restart(mgr, &t.id).unwrap();
    let last = {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            let last = claude_log(&fx.home).pop().unwrap().2;
            if last.contains("--plugin-dir") || Instant::now() > end { break last }
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    assert!(last.starts_with(&format!("--resume {id} ")) && last.contains("--dangerously-skip-permissions") && last.contains("--plugin-dir"), "{last}");
    // The terminal here is still the one of that session, and shows the new program.
    assert!(t.wait_for("--plugin-dir", 10.0), "{}", t.text());
    assert!(mgr.far_places().unwrap().iter().any(|(here, _, at)| *here == t.id && *at == tab));
    assert!(there.note(&tab).is_some_and(|n| n.contains("peer:")), "it is still told to be another device's");
    std::thread::sleep(Duration::from_millis(500));
    says("idle");
    // Until Claude's own file is there it is still starting, and takes no message.
    until("after the restart", &|v| v["facts"]["state"] == "prompt" && v["facts"]["session"] == id && v["facts"]["guessed"] == false);

    // Said from here while the line breaks: it arrives once, and nobody says that it did.
    let told = Arc::new(AtomicUsize::new(0));
    far.listen(mgr, &t.id, { let told = Arc::clone(&told); move || { told.fetch_add(1, Ordering::SeqCst); } });
    lost.store(true, Ordering::SeqCst);
    let out = far.press(mgr, &t.id, |tab| Step::Send { tab, message: Message { text: "Oil the hinge".into(), empty: true, ..Message::default() } }).unwrap();
    assert_eq!(out, "unsure");
    lost.store(false, Ordering::SeqCst);
    far.listen(mgr, &t.id, { let told = Arc::clone(&told); move || { told.fetch_add(1, Ordering::SeqCst); } });
    // The stand-in only tells and takes no orders, so its session does not count as live.
    until("what is written", &|v| v["live"].as_array().is_some_and(|l| l.iter().any(|p| p["text"].as_str().unwrap().contains("Oil the hinge"))));
    until("the answer", &|v| v["facts"]["state"] == "prompt");
    assert_eq!(fs::read_to_string(&said).unwrap().matches(r#""content":"Oil the hinge""#).count(), 1);
    assert!(told.load(Ordering::SeqCst) > 0, "the page here heard that something was written there");

    // Nothing was sent where there is no line at all, and that is said.
    let none = Far::by(|_: &str, _: Step, _: Duration| Err(format!("Desk {}: timed out", peer::net::UNREACHED)));
    assert_eq!(none.press(mgr, &t.id, |tab| Step::Stop { tab }).unwrap(), "line");

    // Two ages of Tether. What an older one says is a reason, and what it is asked it refuses in plain words.
    let old = Far::by(|_: &str, _: Step, _: Duration| Err("The Tether on the other machine does not know \"talk_step\". Update it.".into()));
    let why = old.open(mgr, &t.id).unwrap_err();
    assert!(why.contains("older") && why.contains("terminal"), "{why}");
    let e = peer::ask::<serde_json::Value>(machine, STEP, serde_json::json!({ "do": "dance", "tab": "a word of a talk" })).unwrap().unwrap_err();
    assert!(e.contains("older or newer") && !e.contains("dance") && !e.contains("word"), "{e}");
    // One that has pages and not this part of them: the page goes on, and says where it can be done.
    let before = Far::by(|_: &str, _: Step, _: Duration| Err(peer::service::OTHER_VERSION.into()));
    let why = before.more(mgr, &t.id, |tab| Step::Mode { tab, mode: "plan".into() }).unwrap_err();
    assert!(why.contains("older") && why.contains("in the terminal"), "{why}");
    // The same for the steps that came after that. What it says to one that it does not know is seen above.
    for step in [
        serde_json::json!({ "do": "digit", "digit": 0, "at": null }),
        serde_json::json!({ "do": "file", "name": "a.csv", "data": "" }),
        serde_json::json!({ "do": "plugin", "change": { "act": "enable", "id": "gate@shed" } }),
    ] {
        let with = |tab: String| {
            let mut step = step.clone();
            step["tab"] = tab.into();
            serde_json::from_value::<Step>(step).unwrap()
        };
        let why = before.more(mgr, &t.id, with).unwrap_err();
        assert!(why.contains("older") && why.contains("in the terminal"), "{step}: {why}");
    }

    // What was said there before, and a picture that lies there. Without the mod no list of Claude's and no mode.
    let past = Path::new(&fx.home).join(".claude/history.jsonl");
    fs::write(&past, r#"{"display":"Water the beans","timestamp":5,"project":"/elsewhere","pastedContents":{}}"#).unwrap();
    let list = |what: &str| far.more(mgr, &t.id, |tab| Step::List { tab, what: what.into() });
    assert_eq!(list("history all").unwrap()[0]["text"], "Water the beans");
    assert_eq!(list("history").unwrap(), serde_json::json!([]));
    fs::remove_file(past).unwrap();
    assert!(list("servers").unwrap_err().contains("live link") && list("secrets").is_err());
    assert!(far.more(mgr, &t.id, |tab| Step::Mode { tab, mode: "plan".into() }).is_err());
    // Without the mod nobody knows whether the box is empty, so no digit goes there.
    // 1 does not even come that far: the stand-in does not say since when it rests, so an agent may run beside it.
    for (digit, why) in [(0, "nokey"), (1, "works")] {
        let said = far.more(mgr, &t.id, |tab| Step::Digit { tab, digit, at: None }).unwrap();
        assert_eq!(said["out"], why, "{digit}");
    }
    // What runs beside it there is read from here. Nothing of it is stopped without the mod.
    let mut talk = fs::OpenOptions::new().append(true).open(&said).unwrap();
    for line in [
        serde_json::json!({ "type": "assistant", "uuid": "w1", "message": { "content": [{ "type": "tool_use", "id": "toolu_w", "name": "Monitor", "input": { "description": "Watches the gate", "command": "watch" } }] } }),
        serde_json::json!({ "type": "user", "uuid": "w2", "timestamp": "2099-01-01T00:00:00.000Z", "toolUseResult": { "taskId": "m1", "timeoutMs": 1000, "persistent": false }, "message": { "content": [{ "type": "tool_result", "tool_use_id": "toolu_w", "content": "ok" }] } }),
        serde_json::json!({ "type": "queue-operation", "operation": "enqueue", "timestamp": "2099-01-01T00:00:01.000Z", "content": "<task-notification><task-id>m1</task-id><event>it squeaks</event></task-notification>" }),
    ] {
        writeln!(talk, "{line}").unwrap();
    }
    let work = list("work").unwrap();
    assert_eq!((work["can"].as_bool(), work["items"][0]["id"].as_str(), work["items"][0]["name"].as_str(), work["items"][0]["runs"].as_bool()), (Some(false), Some("m1"), Some("Watches the gate"), Some(true)), "{work}");
    let task = |act: Act| far.more(mgr, &t.id, |tab| Step::Task { tab, id: "m1".into(), act });
    assert_eq!(task(Act::Read { agent: None }).unwrap()["text"], "it squeaks");
    assert!(task(Act::Stop).unwrap_err().contains("live link"));
    // One that is older says that it does not know the list, and so does the page.
    let older = Far::by(|_: &str, _: Step, _: Duration| Ok(serde_json::json!({ "not": "This Tether does not know that list." })));
    assert!(older.more(mgr, &t.id, |tab| Step::List { tab, what: "work".into() }).unwrap_err().contains("in the terminal"));
    let name = far.more(mgr, &t.id, |tab| Step::Picture { tab, data: "iVBORw0KGgo=".into() }).unwrap();
    assert!(name.as_str().unwrap().ends_with(".png"), "{name}");
    // Any other file lies there as a copy, under its own name.
    let copy = far.more(mgr, &t.id, |tab| Step::File { tab, name: "../a note.txt".into(), data: "cmVlZHM=".into() }).unwrap();
    assert_eq!(fs::read_to_string(copy.as_str().unwrap()).unwrap(), "reeds");
    assert!(copy.as_str().unwrap().ends_with("a note.txt"), "{copy}");
    // It is not sent without the mod, and nothing of it stands there afterwards.
    let shows = Message { text: "Look".into(), empty: true, pictures: vec![name.as_str().unwrap().into()], ..Message::default() };
    assert!(far.press(mgr, &t.id, |tab| Step::Send { tab, message: shows }).unwrap_err().contains("live link"));

    // Its end. The conversation stays on the page, and nothing can be sent.
    says("gone");
    std::thread::sleep(Duration::from_millis(200));
    there.kill(&tab).unwrap();
    until("its end", &|v| v["facts"]["state"] == "ended");
    assert!(far.press(mgr, &t.id, |tab| Step::Send { tab, message: Message { text: "Hi".into(), empty: true, ..Message::default() } }).is_err());
    far.close(mgr, &t.id);
    let _ = mgr.kill(&t.id);
    for f in [s(&idle), said] {
        fs::remove_file(f).unwrap();
    }
}

/// Two Tethers in one process, over a real connection. Both see the same home, so what the
/// paired one answers must be what this one finds itself.
fn paired_machine(fx: &Fx) {
    profiles::reset_caches();
    let lookup = iroh::address_lookup::memory::MemoryLookup::new();
    let reach = || Reach::Loopback(lookup.clone());
    let (here, there) = (fx.root.join("peer-here"), fx.root.join("peer-there"));
    let mgr = pty::PtyManager::default();
    let far_mgr = pty::PtyManager::default();
    let me = |name: &str, server| Me { name: name.into(), server };

    // Nothing is asked of anybody before this machine is online.
    let nobody = peer::machine_id(&identity(&there).unwrap().public());
    assert_eq!(sessions::list_sessions_impl(&nobody).unwrap_err(), peer::OFFLINE);

    let on = peer::start(&here, reach(), me("mac", false), &mgr).unwrap();
    let store = std::sync::Arc::new(Store::open(&there).unwrap());
    let service = std::sync::Arc::new(Local { ptys: far_mgr.clone() });
    let far = on.rt.block_on(Net::start(identity(&there).unwrap(), reach(), me("box", true), store, service)).unwrap();
    let code = Code::generate();
    let offer = on.rt.spawn({
        let (far, code) = (far.clone(), code.clone());
        async move { far.offer(&code, Duration::from_secs(20), || {}).await }
    });
    let joining = (0..50)
        .find_map(|_| {
            std::thread::sleep(Duration::from_millis(100));
            on.rt.block_on(on.net.join(&code)).ok()
        })
        .expect("the code is found");
    on.rt.block_on(on.net.finish(joining, false)).unwrap();
    on.rt.block_on(offer).unwrap().unwrap();
    let machine = peer::machine_id(&far.id());
    let machine = machine.as_str();

    // Sessions, accounts and notes: the same, under the other machine's name.
    let json = |v: &dyn erased::Json| v.json();
    let mut mine = sessions::list_sessions_impl("local").unwrap();
    let theirs = sessions::list_sessions_impl(machine).unwrap();
    assert!(mine.len() > 3 && theirs.iter().all(|s| s.machine == machine));
    mine.iter_mut().for_each(|s| s.machine = machine.into());
    assert_eq!(json(&mine), json(&theirs));
    let mut mine = profiles::list_profiles_impl("local").unwrap();
    mine.iter_mut().for_each(|p| p.machine = machine.into());
    assert_eq!(json(&mine), json(&profiles::list_profiles_impl(machine).unwrap()));
    assert_eq!(remote::bridge_map_impl("local").unwrap().len(), remote::bridge_map_impl(machine).unwrap().len());

    // A room asks for a session that has not got the tools.
    let e = peer::ask::<serde_json::Value>(machine, "room_step", serde_json::json!({ "do": "take", "leader": "mac", "tab": "pty-1" })).unwrap().unwrap_err();
    assert!(e.contains("no way into the room"), "{e}");
    let v = peer::ask::<serde_json::Value>(machine, "room_step", serde_json::json!({ "do": "visit", "leader": "mac", "seats": [["pty-1", 1]], "answers": [], "waitMs": 1000 })).unwrap().unwrap();
    assert_eq!(v["gone"], serde_json::json!(["pty-1"]));

    // Tether's own settings go from one to the other once both allow it.
    let (mine, theirs) = (Own::at(here.clone()), own::here());
    let ask = |step: own::Step| peer::ask::<Said>(machine, "own_step", serde_json::json!(step)).unwrap();
    let was = |id: &str, name: &str| Some(serde_json::from_value(serde_json::json!([{ "kind": "name", "key": id, "value": name, "at": null }])).unwrap());
    let all = |own: &Own| serde_json::json!(own.open(None).unwrap())["all"].to_string();
    mine.open(was("s1", "Mine")).unwrap();
    mine.share(true).unwrap();
    assert!(matches!(mine.swap(ask), Met::Away(e) if e.contains("may control each other")));
    // The side that answers looks in the folder of this process, not in `there`.
    let notes = tether_lib::machines::config_dir();
    Store::open(&notes).unwrap().put(Peer { id: on.net.id(), name: "mac".into(), server: false, controls_me: true, i_control: true }).unwrap();
    assert_eq!(mine.swap(ask), Met::Waits);
    assert!(!notes.join("own-settings.json").exists(), "being asked writes nothing");
    theirs.open(was("s2", "Theirs")).unwrap();
    theirs.share(true).unwrap();
    assert_eq!(mine.swap(ask), Met::Together);
    assert_eq!(all(&mine), all(theirs));
    assert!(all(theirs).contains("Mine") && all(theirs).contains("Theirs"));
    for f in ["peers.json", "own-settings.json"] {
        fs::remove_file(notes.join(f)).unwrap();
    }

    // A session there uses this window, which shows its terminal, and asks something for the shelf.
    let mut shell = Term::open(&mgr, spec(machine, "shell", &fx.home, None, &[])).unwrap();
    let tab = (0..50).find_map(|_| {
        std::thread::sleep(Duration::from_millis(100));
        mgr.far_places().unwrap_or_default().into_iter().find(|(_, m, _)| m == machine).map(|(.., t)| t)
    }).expect("its terminal is known by the name it has there");
    let step = |method: &str, what: serde_json::Value| peer::ask::<serde_json::Value>(machine, method, what).unwrap().unwrap();
    let waits = std::thread::spawn({
        let (far, tab) = (far_mgr.clone(), tab.clone());
        move || tether_lib::drive::take(&far, Some(&tab), &serde_json::json!({ "op": "app", "steps": [{ "do": "look" }] })).unwrap()
    });
    let none = step("drive_step", serde_json::json!({ "do": "fetch", "tabs": ["pty-999"], "waitMs": 50 }));
    assert!(none.is_null(), "{none}");
    let wanted = step("drive_step", serde_json::json!({ "do": "fetch", "tabs": [tab], "waitMs": 3000 }));
    assert_eq!(wanted["steps"][0]["do"], "look", "{wanted}");
    let seen = format!("# top\n\u{1}jpeg:{}", "A".repeat(600_000));
    step("drive_step", serde_json::json!({ "do": "done", "id": wanted["id"], "text": seen, "wrong": false }));
    assert_eq!(waits.join().unwrap(), (seen, false));
    // The shelf is for Claude's sessions: here the shell passes for one.
    let ask = serde_json::json!({ "op": "shelf_ask", "kind": "question", "question": "Blue?", "options": [{ "label": "Yes" }, { "label": "No" }], "recommended": "Yes" });
    assert!(tether_lib::shelf::take(&far_mgr, Some(&tab), &ask).unwrap().1);
    far_mgr.set_note(&tab, serde_json::json!({ "v": 1, "pane": "claude", "title": "Shop", "spec": { "kind": "claude", "cwd": fx.home } }).to_string());
    tether_lib::shelf::take(&far_mgr, Some(&tab), &serde_json::json!({ "op": "hello", "shelf": true }));
    let (said, wrong) = tether_lib::shelf::take(&far_mgr, Some(&tab), &ask).unwrap();
    assert!(!wrong && said.contains("Q1"), "{said}");
    let all = step("shelf_step", serde_json::json!({ "do": "show" }));
    assert_eq!(all["all"][0]["ask"], "Blue?", "{all}");
    step("shelf_step", serde_json::json!({ "do": "answer", "uid": all["all"][0]["uid"], "answer": { "choice": "Yes", "comment": "Dark blue" } }));
    let all = step("shelf_step", serde_json::json!({ "do": "show" }));
    assert_eq!(all["all"][0]["answer"]["comment"], "Dark blue", "{all}");
    // What stops a session there, through the real helper: answered from here, and taken back.
    let place = fx.root.join("asks");
    far_mgr.asks().listen(&place.join("lent"), "key".into()).unwrap();
    let helper = || {
        let mut child = Command::new(env!("CARGO_BIN_EXE_tether")).args(["--ask", "lent"]).env("TETHER_CONFIG_DIR", &place).env("TETHER_TAB", &tab).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let hook = serde_json::json!({ "session_id": "s", "cwd": "/w/shop", "tool_name": "Bash", "tool_input": { "command": "make" } });
        std::io::Write::write_all(&mut child.stdin.take().unwrap(), hook.to_string().as_bytes()).unwrap();
        child
    };
    let first = helper();
    let open = step("ask_step", serde_json::json!({ "do": "show", "known": [], "waitMs": 10_000 }));
    let ask = &open["new"][0];
    assert_eq!((&ask["tab"], &ask["input"]["command"]), (&serde_json::json!(tab), &serde_json::json!("make")), "{open}");
    step("ask_step", serde_json::json!({ "do": "answer", "id": ask["id"], "at": ask["at"], "answer": { "kind": "allow" } }));
    let said = first.wait_with_output().unwrap().stdout;
    assert!(String::from_utf8_lossy(&said).contains(r#""behavior":"allow""#));
    let mut second = helper();
    let open = step("ask_step", serde_json::json!({ "do": "show", "known": [], "waitMs": 10_000 }));
    let known = open["open"].clone();
    assert_eq!(known.as_array().unwrap().len(), 1, "{open}");
    // Answered in its terminal: Claude ends the helper, and who waits hears of it at once.
    let waits = std::thread::spawn({
        let machine = machine.to_string();
        move || peer::ask::<serde_json::Value>(&machine, "ask_step", serde_json::json!({ "do": "show", "known": known, "waitMs": 20_000 })).unwrap().unwrap()
    });
    std::thread::sleep(Duration::from_millis(300));
    let since = Instant::now();
    second.kill().unwrap();
    second.wait().unwrap();
    assert_eq!(waits.join().unwrap()["open"], serde_json::json!([]));
    assert!(since.elapsed() < Duration::from_secs(5));
    shell.send("exit\n");
    shell.wait_exit(10.0);

    far_pages(fx, &mgr, &far_mgr, machine);

    // Signing in there: only what was signed in through Tether is signed out again.
    let work_env = format!("{}/", fx.work);
    let main_in = || profiles::list_profiles_with("local", true).unwrap().iter().filter(|p| p.logged_in).count();
    let before = main_in();
    profiles::note_sign_in_impl(machine, None).unwrap(); // it already is
    profiles::note_sign_in_impl(machine, Some(work_env.clone())).unwrap();
    let mut t = Term::open(&mgr, spec(machine, "claude", &fx.home, Some(&work_env), &["auth", "login"])).unwrap();
    assert_eq!(t.wait_exit(10.0), Some(Some(0)), "{}", t.text());
    assert_eq!(main_in(), before + 1);
    assert_eq!(profiles::sign_out_added(machine).unwrap(), Vec::<String>::new());
    assert_eq!(main_in(), before);
    assert!(!login_file(&fx.home, &work_env).exists());
    assert!(tether_lib::machines::load_config_or_default().signed_in.is_empty());

    // Files: listing, reading, saving with the check for a change, and a large download.
    let dir = fx.root.join("peer-files");
    fs::create_dir_all(&dir).unwrap();
    let at = |name: &str| s(&dir.join(name));
    fsops::fs_write_text_impl(machine, &at("a 'b\n.txt"), "hello").unwrap();
    assert_eq!(fsops::fs_list_impl(machine, &s(&dir)).unwrap()[0].name, "a 'b\n.txt");
    let got = fsops::fs_read_text_impl(machine, &at("a 'b\n.txt"), None).unwrap();
    assert_eq!((got.text.as_str(), got.size), ("hello", 5));
    let stale = fsops::Expected { mtime_ms: Some(got.mtime_ms), size: Some(4) };
    assert_eq!(fsops::fs_write_text_checked(machine, &at("a 'b\n.txt"), "x", stale).unwrap_err(), "CHANGED");
    assert!(!fsops::fs_stat_impl(machine, &at("none")).unwrap().exists);
    let big: Vec<u8> = (0..9_500_000u32).flat_map(|i| (i.wrapping_mul(2_654_435_761) >> 24).to_le_bytes()[..1].to_vec()).collect();
    write(at("big.bin"), &big);
    fsops::fs_download_impl(machine, &at("big.bin"), &at("copy.bin")).unwrap();
    assert!(fs::read(at("copy.bin")).unwrap() == big);
    assert!(fsops::fs_download_impl(machine, &at("none"), &at("no.bin")).is_err());
    assert!(!dir.join("no.bin").exists());

    // A session moves there with its project, goes on there, and comes back.
    let id = "abcdef01-2345-6789-abcd-ef0123456789";
    let (from, to) = (dir.canonicalize().unwrap().join("shop"), dir.canonicalize().unwrap().join("over there/shop"));
    let git = |at: &Path, args: &[&str]| {
        let out = Command::new("git").arg("-C").arg(at).args(["-c", "user.name=T", "-c", "user.email=t@localhost", "-c", "commit.gpgsign=false"]).args(args).output().unwrap();
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    fs::create_dir_all(&from).unwrap();
    git(&from, &["init", "-q", "-b", "main"]);
    // Larger than one part.
    write(s(&from.join("big.bin")), &big);
    write(s(&from.join("note")), b"one\n");
    write(s(&from.join(".gitignore")), b".env\n");
    git(&from, &["add", "-A"]);
    git(&from, &["commit", "-qm", "x"]);
    write(s(&from.join("note")), b"not committed\n");
    write(s(&from.join(".env")), b"key\n");
    let folder = |d: &Path| s(d).chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect::<String>();
    let said = |config: &str, d: &Path| Path::new(config).join("projects").join(folder(d)).join(format!("{id}.jsonl"));
    let line = |text: &str, d: &Path| format!("{}\n", serde_json::json!({ "type": "user", "cwd": s(d), "sessionId": id, "message": { "role": "user", "content": text } }));
    let first = said(&fx.main, &from);
    fs::create_dir_all(first.parent().unwrap()).unwrap();
    fs::write(&first, line("Move me", &from)).unwrap();
    let there_too = moving::Move { from: "local".into(), to: machine.into(), session: id.into(), transcript: s(&first), dir: s(&from), to_dir: s(&to), to_config: fx.personal.clone(), project: true };
    let moved = moving::move_impl(&there_too).unwrap();
    assert_eq!((moved.transcript.as_str(), moved.left.as_slice()), (s(&said(&fx.personal, &to)).as_str(), &[".env".to_string()][..]));
    assert!(fs::read(to.join("big.bin")).unwrap() == big && !to.join(".env").exists());
    assert_eq!(git(&to, &["status", "--porcelain"]), git(&from, &["status", "--porcelain"]));
    // Nothing was said there yet, and still the list knows its folder.
    let row = sessions::list_sessions_impl(machine).unwrap().into_iter().find(|r| r.session_id == id && r.transcript_path == moved.transcript).unwrap();
    assert_eq!((row.cwd.as_str(), row.cwd_missing), (s(&to).as_str(), false));
    git(&to, &["commit", "-qam", "there"]);
    let mut all = fs::read_to_string(&moved.transcript).unwrap();
    all += &line("Said there", &to);
    fs::write(&moved.transcript, &all).unwrap();
    let back = moving::Move { from: machine.into(), to: "local".into(), transcript: moved.transcript.clone(), dir: s(&to), to_dir: s(&from), to_config: fx.main.clone(), ..there_too };
    assert_eq!(moving::move_impl(&back).unwrap().transcript, s(&first));
    assert_eq!(fs::read_to_string(&first).unwrap(), all);
    assert_eq!((git(&from, &["status", "--porcelain"]).as_str(), git(&from, &["log", "-1", "--format=%s"]).trim()), ("", "there"));
    assert_eq!(fs::read(from.join(".env")).unwrap(), b"key\n");
    assert_eq!(fs::read_dir(tether_lib::machines::config_dir().join("moving")).unwrap().count(), 0);
    for t in [first.as_path(), Path::new(&moved.transcript)] {
        fs::remove_dir_all(t.parent().unwrap()).unwrap();
    }

    // The same with a folder that has no git, whatever the person told theirs to do with files.
    let (from, to) = (dir.canonicalize().unwrap().join("letters"), dir.canonicalize().unwrap().join("over there/letters"));
    let settings = Path::new(&fx.home).join(".gitconfig");
    let had = fs::read(&settings).ok();
    let hooks = dir.join("hooks");
    let trace = dir.join("a program ran");
    fs::create_dir_all(&hooks).unwrap();
    for hook in ["post-index-change", "reference-transaction", "post-checkout"] {
        let path = hooks.join(hook);
        fs::write(&path, format!("#!/bin/sh\necho {hook} >> '{}'\n", s(&trace))).unwrap();
        #[cfg(unix)]
        fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    }
    fs::write(dir.join("ignore"), "note\n").unwrap();
    fs::write(dir.join("attributes"), "* text eol=crlf filter=loud\n").unwrap();
    let quoted = |p: &Path| s(p).replace('\\', "/");
    fs::write(&settings, format!("[core]\n\tautocrlf = true\n\thooksPath = \"{}\"\n\texcludesFile = \"{}\"\n\tattributesFile = \"{}\"\n[filter \"loud\"]\n\tclean = tr a-z A-Z\n\tsmudge = tr a-z A-Z\n\trequired = true\n", quoted(&hooks), quoted(&dir.join("ignore")), quoted(&dir.join("attributes")))).unwrap();
    fs::create_dir_all(&from).unwrap();
    write(s(&from.join("big.bin")), &big);
    write(s(&from.join("note")), b"one\r\ntwo\n");
    write(s(&from.join(".env")), b"key\n");
    let first = said(&fx.main, &from);
    fs::create_dir_all(first.parent().unwrap()).unwrap();
    fs::write(&first, line("Move me", &from)).unwrap();
    let there_too = moving::Move { from: "local".into(), to: machine.into(), session: id.into(), transcript: s(&first), dir: s(&from), to_dir: s(&to), to_config: fx.personal.clone(), project: true };
    let moved = moving::move_impl(&there_too).unwrap();
    assert_eq!((moved.left.as_slice(), moved.plain), (&[".env".to_string()][..], true));
    assert!(fs::read(to.join("big.bin")).unwrap() == big && !to.join(".env").exists());
    assert_eq!(fs::read(to.join("note")).unwrap(), b"one\r\ntwo\n");
    write(s(&to.join("note")), b"there\r\n");
    let back = moving::Move { from: machine.into(), to: "local".into(), transcript: moved.transcript.clone(), dir: s(&to), to_dir: s(&from), to_config: fx.main.clone(), ..there_too };
    moving::move_impl(&back).unwrap();
    assert_eq!((fs::read(from.join("note")).unwrap(), fs::read(from.join(".env")).unwrap()), (b"there\r\n".to_vec(), b"key\n".to_vec()));
    assert!(!from.join(".git").exists() && !to.join(".git").exists() && !trace.exists());
    // The home folder is no project.
    let e = moving::move_impl(&moving::Move { dir: fx.home.clone(), to_dir: s(&dir.join("all of it")), to: machine.into(), from: "local".into(), transcript: s(&first), ..back }).unwrap_err();
    assert!(e.contains("home folder"), "{e}");
    assert!(!dir.join("all of it").exists());
    match had {
        Some(text) => fs::write(&settings, text).unwrap(),
        None => fs::remove_file(&settings).unwrap(),
    }
    for t in [first.as_path(), Path::new(&moved.transcript)] {
        fs::remove_dir_all(t.parent().unwrap()).unwrap();
    }

    // A terminal over there, that outlives the connection it is shown through.
    let mut sh = Term::open(&mgr, spec(machine, "shell", &fx.alpha, None, &[])).unwrap();
    assert_eq!((mgr.live_count(), far_mgr.live_count()), (1, 1));
    sh.send("stty size; echo far-$((6*7))-$PWD\n");
    assert!(sh.wait_for(&format!("far-42-{}", fx.alpha), 10.0), "{}", sh.text());
    assert!(sh.text().contains("30 100"), "{}", sh.text());
    sh.send("sleep 1; echo made-it-$((40+4))\n");
    std::thread::sleep(Duration::from_millis(300));
    on.net.hang_up();
    assert!(sh.wait_for("connection lost", 10.0), "{}", sh.text());
    assert!(sh.wait_for("made-it-44", 20.0), "{}", sh.text());
    mgr.resize(&sh.id, 90, 20).unwrap();
    sh.send("stty size\n");
    assert!(sh.wait_for("20 90", 10.0), "{}", sh.text());
    // More than the page may leave unacknowledged goes through whole.
    sh.send("head -c 3000000 /dev/zero | tr '\\0' z; echo; echo all-$((50+5))\n");
    assert!(sh.wait_for("all-55", 30.0));
    assert!(sh.out.iter().filter(|b| **b == b'z').count() >= 3_000_000);
    sh.send("exit 3\n");
    assert_eq!(sh.wait_exit(10.0), Some(Some(3)), "{}", sh.text());
    assert_eq!((mgr.live_count(), far_mgr.live_count()), (0, 0));

    // Between which accounts sessions may switch is kept by the machine that runs them.
    let sets = vec![vec![fx.main.clone(), fx.personal.clone()]];
    carry::set_switch_sets_impl(machine, sets.clone()).unwrap();
    assert_eq!(carry::switch_sets_impl(machine).unwrap(), sets);
    carry::set_switch_sets_impl(machine, Vec::new()).unwrap();

    // Claude itself, with the arguments and the account it would get here.
    let idle = Path::new(&fx.home).join(".fake-idle");
    write(&idle, "");
    let args = ["--resume", ID_PLAIN];
    let mut c = Term::open(&mgr, spec(machine, "claude", &fx.alpha, Some(&fx.personal), &args)).unwrap();
    assert!(c.wait_for("FAKE CLAUDE ready", 10.0), "{}", c.text());
    assert!(c.text().contains(&format!("FAKE CLAUDE args=[--resume {ID_PLAIN} {RC}]")), "{}", c.text());
    assert!(c.text().contains(&format!("config={}", fx.personal)), "{}", c.text());
    let e = Term::open(&mgr, spec(machine, "claude", &fx.gone, None, &[])).err().unwrap();
    assert!(e.contains("no longer exists"), "{e}");

    // A page reload: the program goes on, and the next page gets everything it has shown.
    mgr.detach_all();
    assert_eq!((mgr.list().len(), far_mgr.live_count()), (1, 1));
    assert_eq!(mgr.list()[0].note, "a note");
    let (tx, rx) = mpsc::channel();
    mgr.attach(&c.id, Box::new(move |e| drop(tx.send(e)))).unwrap();
    let mut c = Term { mgr: mgr.clone(), id: c.id, rx, out: Vec::new(), exit: None, ack: true, taken: false, runs: Vec::new() };
    assert!(c.wait_for("FAKE CLAUDE ready", 10.0), "{}", c.text());

    // A second device: it sees what runs there, takes the terminal over, and the first is told.
    let running = mgr.running_on(machine).unwrap();
    assert_eq!((running.len(), running[0].note.as_str(), running[0].shown), (1, "a note", true));
    let (tx, rx) = mpsc::channel();
    far_mgr.attach(&running[0].id, Box::new(move |e| drop(tx.send(e)))).unwrap();
    let mut there = Term { mgr: far_mgr.clone(), id: running[0].id.clone(), rx, out: Vec::new(), exit: None, ack: true, taken: false, runs: Vec::new() };
    assert!(there.wait_for("FAKE CLAUDE ready", 10.0), "{}", there.text());
    let end = Instant::now() + Duration::from_secs(10);
    while !c.taken && Instant::now() < end {
        c.pump(Duration::from_millis(40));
    }
    assert!(c.taken && c.exit.is_none() && !there.taken);
    // And back, under the same id here.
    assert_eq!(mgr.adopt_far(machine, &running[0].id, "a note".into()).unwrap(), c.id);
    let (tx, rx) = mpsc::channel();
    mgr.attach(&c.id, Box::new(move |e| drop(tx.send(e)))).unwrap();
    let mut c = Term { mgr: mgr.clone(), id: c.id, rx, out: Vec::new(), exit: None, ack: true, taken: false, runs: Vec::new() };
    assert!(c.wait_for("FAKE CLAUDE ready", 10.0), "{}", c.text());
    while !there.taken && Instant::now() < end {
        there.pump(Duration::from_millis(40));
    }
    assert!(there.taken);

    // Its session goes on under another account over there. The tab here stays, and is told.
    assert!(c.runs.iter().all(|r| *r == ("a note".to_string(), false)) && !c.runs.is_empty(), "{:?}", c.runs);
    let other = spec("local", "claude", &fx.alpha, Some(&fx.main), &args);
    assert_eq!(far_mgr.change(&running[0].id, other, "another note".into(), || true), Ok(true));
    assert!(c.wait_for(&format!("config={}", fx.main), 10.0) && c.wait_for("FAKE CLAUDE ready", 10.0), "{}", c.text());
    assert!(c.exit.is_none() && c.runs.contains(&("another note".to_string(), true)), "{:?}", c.runs);
    assert!(c.text().contains("\x1bc"), "the screen is cleared");
    fs::remove_file(&idle).unwrap();
    let about = peer::about(machine).unwrap();
    assert_eq!((about.os.as_str(), about.direct), (std::env::consts::OS, Some(true)));
    let extra = Term::open(&far_mgr, spec("local", "shell", &fx.alpha, None, &[])).unwrap();
    mgr.kill_on(machine, &extra.id).unwrap();
    assert_eq!(far_mgr.live_count(), 1);

    // The Tether over there starts again. For a moment it has none of its terminals; what it
    // says about them then must not end the tab here. First as versions before 0.5 answer,
    // which say that the terminal is gone, then as this one does.
    for old in [true, false] {
        let shown = c.text().matches("FAKE CLAUDE ready").count();
        let all = far_mgr.hand_over();
        assert_eq!(all.len(), 1);
        if old {
            far_mgr.adopt(Vec::new());
        }
        c.pump(Duration::from_secs(3));
        assert!(c.exit.is_none(), "given up: {}", c.text());
        assert!(fs::read_to_string(here.join("far-terminals.json")).unwrap().contains("a note"));
        far_mgr.adopt(all);
        let end = Instant::now() + Duration::from_secs(25);
        while !(c.text().matches("FAKE CLAUDE ready").count() > shown && mgr.running_on(machine).unwrap()[0].shown) {
            assert!(c.exit.is_none() && Instant::now() < end, "not back: {}", c.text());
            c.pump(Duration::from_millis(100));
        }
        assert!(mgr.running_on(machine).unwrap()[0].pid.is_some());
    }

    // Closing the tab ends it there too.
    mgr.kill(&c.id).unwrap();
    let end = Instant::now() + Duration::from_secs(10);
    while far_mgr.live_count() > 0 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!((mgr.live_count(), far_mgr.live_count()), (0, 0));

    // Keep running and quit: the note for the next Tether stays, and so does the program.
    let sh = Term::open(&mgr, spec(machine, "shell", &fx.alpha, None, &[])).unwrap();
    mgr.keep_far();
    mgr.kill_all();
    assert_eq!((mgr.live_count(), far_mgr.live_count()), (0, 1));
    assert!(fs::read_to_string(here.join("far-terminals.json")).unwrap().contains("a note"));
    drop(sh);
    far_mgr.kill_all();
    on.rt.block_on(far.stop());
}

/// Any value as JSON, for comparing what two machines answered.
mod erased {
    pub trait Json {
        fn json(&self) -> serde_json::Value;
    }
    impl<T: serde::Serialize> Json for T {
        fn json(&self) -> serde_json::Value {
            serde_json::to_value(self).unwrap()
        }
    }
}

fn bridge_map(fx: &Fx) {
    profiles::reset_caches();
    let me = std::process::id();

    // The list rows carry the id too: the registry's for a live session, else the transcript's.
    let rows = sessions::list_sessions_impl("local").unwrap();
    assert_eq!(row(&rows, ID_LIVE).bridge_session_id.as_deref(), Some("session_01LIVE"));
    assert_eq!(row(&rows, ID_LIVE).live.as_ref().unwrap().bridge_session_id.as_deref(), Some("session_01LIVE"));
    assert_eq!(row(&rows, ID_PLAIN).bridge_session_id.as_deref(), Some("cse_01PLAIN"));
    assert_eq!(row(&rows, ID_FAR).bridge_session_id, None);

    let before = claude_log(&fx.home).len();
    let local = remote::bridge_map_impl("local").unwrap();
    let got: Vec<(&str, &str, &str, &str, Option<u32>, bool, &str)> = local
        .iter()
        .map(|e| {
            (
                e.bridge_session_id.as_str(),
                e.profile_name.as_str(),
                e.session_id.as_str(),
                e.cwd.as_str(),
                e.pid,
                e.live,
                e.source.as_str(),
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            ("session_01LIVE", "Personal", ID_LIVE, fx.alpha.as_str(), Some(me), true, "registry"),
            ("cse_01PLAIN", "Main", ID_PLAIN, fx.alpha.as_str(), None, false, "transcript"),
        ],
        "{local:#?}"
    );
    assert!(local.iter().all(|e| e.machine == "local"));
    assert_eq!(local[0].env_config_dir.as_deref(), Some(fx.personal.as_str()));
    assert_eq!(claude_log(&fx.home).len(), before, "the map starts no claude");

    // Over ssh: the scan reads the transcripts once; the map then costs one call
    // for the registry files (plus the profile facts when they are not cached).
    profiles::add_profile_impl("devvm", "~/alt", "Alt").unwrap();
    sessions::list_sessions_impl("devvm").unwrap();
    let calls = ssh_calls(fx, "devvm");
    let remote_map = remote::bridge_map_impl("devvm").unwrap();
    assert!(ssh_calls(fx, "devvm") - calls <= 2, "{} calls", ssh_calls(fx, "devvm") - calls);
    let default_dir = format!("{}/.claude", fx.rhome);
    let got: Vec<(&str, &str, &str, &str, bool, &str)> = remote_map
        .iter()
        .map(|e| (e.bridge_session_id.as_str(), e.profile_name.as_str(), e.session_id.as_str(), e.cwd.as_str(), e.live, e.source.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            ("session_01REMOTE", "Default", RID_PLAIN, "/srv/app", true, "registry"),
            ("session_01EXTRA", ".claude-extra", RID_LINK, "/srv/lib", true, "registry"),
            ("cse_01RFAR", "Default", RID_FAR, "/srv/app", false, "transcript"),
        ],
        "{remote_map:#?}"
    );
    assert!(remote_map.iter().all(|e| e.machine == "devvm"));
    let r = remote_map.iter().find(|e| e.session_id == RID_PLAIN).unwrap();
    assert_eq!((r.config_dir.as_str(), r.pid), (default_dir.as_str(), Some(me)));
    // Under dash and with a talkative login shell the answer is the same.
    let ids = |m: &[tether_lib::types::BridgeEntry]| m.iter().map(|e| e.bridge_session_id.clone()).collect::<HashSet<_>>();
    let plain: HashSet<String> = ["session_01EXTRA", "session_01REMOTE"].iter().map(|s| s.to_string()).collect();
    assert!(ids(&remote::bridge_map_impl("devvm.dash").unwrap()).is_superset(&plain));
    assert!(ids(&remote::bridge_map_impl("devvm.banner").unwrap()).is_superset(&plain));
    // A host that cannot be reached is an error, not an empty map.
    assert!(remote::bridge_map_impl("devvm.down").is_err());
    assert!(remote::bridge_map_impl("-oProxyCommand=x").is_err());
    profiles::remove_profile_impl("devvm", "~/alt").unwrap();
}

/// `tether --selftest`, the binary itself, on the fixture.
fn selftest_binary(fx: &Fx) {
    let out = Command::new(env!("CARGO_BIN_EXE_tether"))
        .arg("--selftest")
        .env("TETHER_BROWSER", fx.root.join("bin/fake-browser"))
        .env("TETHER_SELFTEST_FLOOD_MS", "3000")
        .stdin(Stdio::null())
        .output()
        .expect("run tether --selftest");
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    println!("{}", text.lines().map(|l| format!("     | {l}")).collect::<Vec<_>>().join("\n"));
    assert!(out.status.success(), "exit {:?}\n{}", out.status.code(), String::from_utf8_lossy(&out.stderr));
    assert!(!text.contains("FAIL "), "a check failed");
    for want in [
        "ok   sessions: census: 6 transcripts with a cwd, all listed",
        "ok   pty claude --version: \"9.9.9 (Claude Code)\"",
        "ok   pty flood:",
        "ok   pdf:",
        "selftest: all checks passed",
    ] {
        assert!(text.contains(want), "missing line: {want}");
    }
}

// ---------------------------------------------------------------- runner

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut only: Vec<&str> = Vec::new();
    let mut skip: Vec<&str> = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--skip" => skip.extend(it.next().map(String::as_str)),
            // Flags cargo or an IDE may pass to a test binary.
            a if a.starts_with('-') => {}
            a => only.push(a),
        }
    }

    let fx = build_fixture();
    enter(&fx);

    type Group = (&'static str, fn(&Fx));
    let groups: [Group; 23] = [
        ("local_profiles", local_profiles),
        ("login_rules", login_rules),
        ("local_sessions", local_sessions),
        ("local_pty", local_pty),
        ("comes_back_over_ssh", comes_back_over_ssh),
        ("comes_back", comes_back),
        ("carries_on", carries_on),
        ("pages", pages),
        ("flow_control", flow_control),
        ("keep_running", keep_running),
        ("local_files", local_files),
        ("pdf_export", pdf_export),
        ("machines_and_accounts", machines_and_accounts),
        ("remote_transport", remote_transport),
        ("remote_profiles", remote_profiles),
        ("remote_sessions", remote_sessions),
        ("remote_cap_and_failed_chunk", remote_cap_and_failed_chunk),
        ("remote_files", remote_files),
        ("remote_switch", remote_switch),
        ("remote_pty", remote_pty),
        ("bridge_map", bridge_map),
        ("paired_machine", paired_machine),
        // Last: it starts the app binary, which has its own caches.
        ("selftest_binary", selftest_binary),
    ];
    let wanted = |name: &str| {
        (only.is_empty() || only.iter().any(|o| name.contains(o))) && !skip.iter().any(|x| name.contains(x))
    };

    // Failures are reported by the runner, once, with the group's name.
    std::panic::set_hook(Box::new(|info| {
        if let Some(l) = info.location() {
            println!("     at {}:{}", l.file(), l.line());
        }
    }));
    let message = |e: Box<dyn std::any::Any + Send>| -> String {
        e.downcast_ref::<String>()
            .cloned()
            .or_else(|| e.downcast_ref::<&str>().map(|m| m.to_string()))
            .unwrap_or_else(|| "panicked".to_string())
    };

    println!("hermetic: fixture home {}", fx.home);
    let started = Instant::now();
    if let Err(e) = catch_unwind(AssertUnwindSafe(|| guard(&fx))) {
        // Without the guard nothing else may run: it could reach the owner's data.
        println!("FAIL guard: {}", message(e));
        drop(fx);
        std::process::exit(1);
    }
    println!("ok   guard");

    let mut failed: Vec<&str> = Vec::new();
    let mut ran = 0;
    for (name, f) in groups {
        if !wanted(name) {
            continue;
        }
        ran += 1;
        let t0 = Instant::now();
        match catch_unwind(AssertUnwindSafe(|| f(&fx))) {
            Ok(()) => println!("ok   {name} ({} ms)", t0.elapsed().as_millis()),
            Err(e) => {
                println!("FAIL {name}: {}", message(e));
                failed.push(name);
            }
        }
    }

    let secs = started.elapsed().as_secs_f32();
    if failed.is_empty() {
        println!("hermetic: {ran} groups passed in {secs:.1} s");
    } else {
        println!("hermetic: {} of {ran} groups FAILED in {secs:.1} s: {}", failed.len(), failed.join(", "));
    }
    let code = i32::from(!failed.is_empty());
    drop(fx);
    std::process::exit(code);
}
