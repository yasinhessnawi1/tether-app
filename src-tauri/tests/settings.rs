//! `tether settings` as a person types it: the program itself, on a home of its own, in lines and in a real
//! terminal. One that Claude calls shows and changes nothing.
//!
//! No Claude is started. A copy of this program by that name stands in for it and calls Tether.
//!
//!   cargo test --no-default-features --test settings

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use portable_pty::{native_pty_system, CommandBuilder, PtySize};
use serde_json::Value;

const TETHER: &str = env!("CARGO_BIN_EXE_tether");
/// What a Claude leaves to its programs, also to these tests.
const MARKS: [&str; 3] = ["CLAUDE_PROJECT_DIR", "CLAUDECODE", "TETHER_TAB"];

struct Home(PathBuf);

impl Home {
    fn command(&self, program: &Path, args: &[&str]) -> Command {
        let mut c = Command::new(program);
        c.args(args).env("HOME", &self.0).env("USERPROFILE", &self.0).env("TETHER_CONFIG_DIR", self.0.join("files"));
        for m in MARKS {
            c.env_remove(m);
        }
        c
    }

    fn all(&self, args: &[&str]) -> (bool, String, String) {
        said(self.command(Path::new(TETHER), args))
    }

    fn ok(&self, args: &[&str]) -> String {
        let (ok, out, err) = self.all(args);
        assert!(ok, "{args:?}: {err}");
        assert!(!out.contains('\x1b'), "plain in a pipe");
        out
    }

    fn no(&self, args: &[&str]) -> String {
        let (ok, out, err) = self.all(args);
        assert!(!ok && out.is_empty(), "{args:?}: {out}");
        err
    }

    fn value(&self, word: &str) -> String {
        let v: Value = serde_json::from_str(&self.ok(&["settings", word, "--json"])).unwrap();
        v["value"].as_str().unwrap().into()
    }
}

fn said(mut c: Command) -> (bool, String, String) {
    let o = c.output().unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).replace("\r\n", "\n");
    (o.status.success(), text(&o.stdout), text(&o.stderr))
}

/// A terminal with `tether settings` in it, and all that it has written.
struct Term {
    out: Arc<Mutex<Vec<u8>>>,
    keys: Box<dyn Write + Send>,
    child: Box<dyn portable_pty::Child + Send + Sync>,
    _master: Box<dyn portable_pty::MasterPty + Send>,
}

impl Term {
    fn open(home: &Home, cols: u16, rows: u16) -> Term {
        let pair = native_pty_system().openpty(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 }).unwrap();
        let mut c = CommandBuilder::new(TETHER);
        c.arg("settings");
        c.env("HOME", &home.0);
        c.env("USERPROFILE", &home.0);
        c.env("TETHER_CONFIG_DIR", home.0.join("files"));
        c.env("TERM", "xterm-256color");
        for m in MARKS {
            c.env_remove(m);
        }
        let child = pair.slave.spawn_command(c).unwrap();
        let (mut from, keys) = (pair.master.try_clone_reader().unwrap(), pair.master.take_writer().unwrap());
        let out = Arc::new(Mutex::new(Vec::new()));
        let to = Arc::clone(&out);
        std::thread::spawn(move || {
            let mut buf = [0; 4096];
            while let Ok(n @ 1..) = from.read(&mut buf) {
                to.lock().unwrap().extend_from_slice(&buf[..n]);
            }
        });
        let mut t = Term { out, keys, child, _master: pair.master };
        // The console of Windows asks where the cursor is, and waits for the answer.
        if cfg!(windows) {
            t.press(b"\x1b[1;1R");
        }
        t
    }

    fn press(&mut self, keys: &[u8]) {
        self.keys.write_all(keys).unwrap();
        self.keys.flush().unwrap();
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.out.lock().unwrap()).into_owned()
    }

    fn until(&self, what: &str, is: impl Fn() -> bool) {
        let from = Instant::now();
        while !is() {
            assert!(from.elapsed() < Duration::from_secs(20), "waited for {what}: {:?}", self.text());
            std::thread::sleep(Duration::from_millis(30));
        }
    }

    fn ends(&mut self) {
        let from = Instant::now();
        loop {
            if let Some(s) = self.child.try_wait().unwrap() {
                assert!(s.success());
                return;
            }
            assert!(from.elapsed() < Duration::from_secs(20), "it does not end: {:?}", self.text());
            std::thread::sleep(Duration::from_millis(30));
        }
    }
}

fn main() {
    let me = std::env::current_exe().unwrap();
    if me.file_stem().is_some_and(|n| n == "claude") {
        // As a session that runs a command, and hides what it leaves to it.
        let mut c = Command::new(TETHER);
        c.args(std::env::args().skip(1));
        std::process::exit(c.status().unwrap().code().unwrap_or(1));
    }
    let root = std::env::temp_dir().join(format!("tether-settings-{}", std::process::id()));
    std::fs::create_dir_all(root.join("files")).unwrap();
    let home = Home(root.clone());

    // Nothing is there yet, and to look makes nothing.
    let list = home.ok(&["settings"]);
    assert!(list.starts_with("Settings of ") && list.contains("\nSessions\n") && list.contains("\nAbout\n"), "{list}");
    assert!(!root.join("files/own-settings.json").exists());

    // Both ways, in the plain words of the list, and what it was before.
    assert_eq!(home.value("session-pages"), "off");
    assert_eq!(home.ok(&["settings", "session-pages", "on"]), "Sessions as pages is now: on. Before: off.\n");
    assert_eq!(home.ok(&["settings", "Session-Pages", "ON"]), "Sessions as pages is on already.\n");
    let config = || std::fs::read_to_string(root.join("files/config.json")).unwrap();
    assert!(config().contains("\"sessionView\": true") || config().contains("\"session_view\": true"), "{}", config());
    assert!(home.ok(&["settings", "session-pages"]).contains("* on"));
    home.ok(&["settings", "session-pages", "off"]);
    assert_eq!(home.value("session-pages"), "off");
    assert_eq!(home.ok(&["settings", "updates", "only when I say"]), "Updates is now: only when I say. Before: by themselves.\n");
    std::fs::write(root.join("files/new-version.txt"), "99.0.0").unwrap();
    assert!(home.ok(&["settings", "version"]).contains(", and 99.0.0 is there"));
    assert!(home.ok(&["status"]).contains("Tether 99.0.0 is there"));
    std::fs::remove_file(root.join("files/new-version.txt")).unwrap();
    if cfg!(feature = "gui") {
        assert_eq!(home.ok(&["settings", "text-size", "125"]), "Text size is now: 125%. Before: 100%.\n");
        assert_eq!(home.value("text-size"), "125");
    }

    // What is not there, what cannot be, and what is only shown.
    assert!(home.no(&["settings", "session-page", "on"]).contains("Did you mean session-pages?"));
    assert!(home.no(&["settings", "session-pages", "perhaps"]).contains("on, off"));
    assert!(home.no(&["settings", "machines", "none"]).contains("tether remove"));
    assert!(home.no(&["settings", "--on", "Attic"]).contains("no paired machine is called Attic"));
    assert!(home.no(&["settings", "--loud"]).contains("--json"));
    let all: Value = serde_json::from_str(&home.ok(&["settings", "--json"])).unwrap();
    assert!(all["settings"].as_array().unwrap().iter().any(|i| i["word"] == "version" && i["now"] == env!("CARGO_PKG_VERSION")));

    // In a session of Claude: by what it leaves, and by the program above.
    let claude = root.join(format!("claude{}", std::env::consts::EXE_SUFFIX));
    std::fs::copy(&me, &claude).unwrap();
    let was = config();
    let marked = |name: &str, args: &[&str]| {
        let mut c = home.command(Path::new(TETHER), args);
        c.env(name, "1");
        said(c)
    };
    for args in [&["settings"][..], &["settings", "session-pages", "on"][..]] {
        for (ok, out, err) in [marked("CLAUDE_PROJECT_DIR", args), marked("CLAUDECODE", args), said(home.command(&claude, args))] {
            if args.len() == 1 {
                assert!(ok && out.contains("session-pages"), "it shows them: {err}");
            } else {
                assert!(!ok && out.is_empty() && err.contains("Claude session"), "{out}{err}");
            }
        }
    }
    assert_eq!(config(), was);
    // The person's own shell in a tab of Tether is none.
    let (ok, _, err) = {
        let mut c = home.command(Path::new(TETHER), &["settings", "session-pages", "on"]);
        c.env("TETHER_TAB", "7");
        said(c)
    };
    assert!(ok, "{err}");
    home.ok(&["settings", "session-pages", "off"]);

    // In a terminal: walked through by keys, while another one changes something.
    let mut t = Term::open(&home, 72, 20);
    t.until("the list", || t.text().contains("q: end"));
    let (word, keys, now, was) = if cfg!(feature = "gui") { ("theme", &b"\x1b[B\r"[..], "light", "system") } else { ("session-pages", &b""[..], "on", "off") };
    t.press(b"\x1b[B\x1b[H");
    std::thread::sleep(Duration::from_millis(300));
    keep_picture(&t, "first");
    // Of one with more than two the choices open under it.
    t.press(b"\r");
    std::thread::sleep(Duration::from_millis(300));
    keep_picture(&t, "open");
    t.press(keys);
    t.until("the change", || home.value(word) == now);
    if !cfg!(windows) {
        t.until("what it says of it", || t.text().contains(&format!("is now: {now}. Before: ")));
    }
    let from = t.text().len();
    home.ok(&["settings", word, was]);
    t.until("what the other one changed", || t.text().len() > from);
    keep_picture(&t, "wide");
    t.press(b"q");
    t.ends();
    t.until("the screen from before", || t.text().contains("\x1b[?1049l"));

    // Esc ends it too, and a narrow one holds it.
    let mut t = Term::open(&home, 32, 10);
    t.until("the narrow list", || t.text().contains("q: end"));
    keep_picture(&t, "narrow");
    t.press(b"\x1b");
    t.ends();

    #[cfg(unix)]
    by_the_link(&root);
    let _ = std::fs::remove_dir_all(&root);
    println!("settings: ok");
}

/// Started by the link that Settings makes on a Mac, from an app that is made up here, in a home that is too.
#[cfg(unix)]
fn by_the_link(root: &Path) {
    let root = root.canonicalize().unwrap();
    assert!(root.starts_with(std::env::temp_dir().canonicalize().unwrap()), "only a home that is made up: {}", root.display());
    let home = Home(root.join("linked"));
    let exe = home.0.join("Applications/Tether.app/Contents/MacOS/tether");
    let (link, other) = (home.0.join(".local/bin/tether"), home.0.join("bin/tether"));
    for f in [&exe, &link, &other] {
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
    }
    std::fs::copy(TETHER, &exe).unwrap();
    std::os::unix::fs::symlink(&exe, &link).unwrap();
    std::fs::write(&other, "not from Tether").unwrap();
    let by_link = |args: &[&str]| {
        let mut c = home.command(&link, args);
        for v in ["XDG_CONFIG_HOME", "XDG_CACHE_HOME", "XDG_DATA_HOME"] {
            c.env_remove(v);
        }
        let (ok, out, err) = said(c);
        assert!(ok, "{args:?}: {out}{err}");
        out
    };
    assert_eq!(by_link(&["version"]), format!("tether {}\n", env!("CARGO_PKG_VERSION")));
    assert!(by_link(&["settings"]).contains("session-pages"));
    assert!(by_link(&["settings", "session-pages", "on"]).contains("is now: on"));
    let out = by_link(&["uninstall", "--yes"]);
    assert!(out.contains("Tether is gone from this machine."), "{out}");
    assert!(!home.0.join("files/config.json").exists());
    assert_eq!(std::fs::read_to_string(&other).unwrap(), "not from Tether");
    if cfg!(target_os = "macos") {
        assert!(!link.is_symlink() && out.contains(&format!("The link {} is gone.", link.display())), "{out}");
    }
    if cfg!(feature = "gui") {
        // It knows its own place, and not only the link's.
        assert!(out.contains(&format!("Now delete the app itself: {}", exe.display())) && exe.exists(), "{out}");
    } else {
        assert!(!exe.exists());
    }
}

/// What a terminal got, to be looked at: `TETHER_PICTURES` is a folder.
fn keep_picture(t: &Term, name: &str) {
    if let Some(dir) = std::env::var_os("TETHER_PICTURES") {
        std::fs::write(PathBuf::from(dir).join(format!("{name}-{}.ansi", std::env::consts::OS)), &*t.out.lock().unwrap()).unwrap();
    }
}
