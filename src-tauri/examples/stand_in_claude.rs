//! Stand-in for claude in the window run on Windows, as tests/fixtures/bin/claude is on a Mac. It asks nobody and
//! keeps everything in the home folder. A program and no script: cmd would read the arguments of a script once more,
//! and Tether knows a session by the process it started.
#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    on_windows::main()
}

/// As the mod of a session writes to Tether.
#[cfg(windows)]
#[allow(dead_code)]
#[path = "../src/talk/seal.rs"]
mod seal;
#[cfg(windows)]
use tether_lib::ask;

#[cfg(windows)]
mod on_windows {
    use std::{
        env, fs,
        io::{Read, Write},
        path::{Path, PathBuf},
        process::{exit, Command, Stdio},
        thread::sleep,
        time::{Duration, SystemTime, UNIX_EPOCH},
    };
    use windows_sys::Win32::System::Console::{
        GetConsoleMode, GetStdHandle, SetConsoleCP, SetConsoleMode, SetConsoleOutputCP, ENABLE_PROCESSED_INPUT, ENABLE_VIRTUAL_TERMINAL_INPUT, ENABLE_VIRTUAL_TERMINAL_PROCESSING, STD_INPUT_HANDLE,
        STD_OUTPUT_HANDLE,
    };

    fn say(text: &str) {
        let mut out = std::io::stdout().lock();
        let _ = out.write_all(text.as_bytes()).and_then(|()| out.flush());
    }

    fn var(name: &str) -> Option<String> {
        env::var(name).ok()
    }

    fn slashes(p: &Path) -> String {
        p.to_string_lossy().replace('\\', "/")
    }

    /// As in a text of JSON.
    fn quoted(text: &str) -> String {
        text.replace('\\', "\\\\").replace('"', "\\\"")
    }

    fn append(file: &Path, text: &str) {
        let _ = file.parent().map(fs::create_dir_all);
        if let Ok(mut f) = fs::OpenOptions::new().append(true).create(true).open(file) {
            let _ = f.write_all(text.as_bytes());
        }
    }

    /// Now, as 2026-12-28T05:00:00Z.
    fn now() -> String {
        let all = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) as i64;
        let (days, s) = (all.div_euclid(86_400), all.rem_euclid(86_400));
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
        let y = yoe + era * 400 + i64::from(m <= 2);
        format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", s / 3600, s / 60 % 60, s % 60)
    }

    struct Claude {
        account: PathBuf,
        id: String,
        cwd: PathBuf,
        transcript: PathBuf,
        turns: usize,
        place: String,
    }

    impl Claude {
        /// Claude's own file about its process.
        fn is(&self, status: &str, waits: &str) {
            let pid = std::process::id();
            let at = self.account.join("sessions").join(format!("{pid}.json"));
            if status == "gone" {
                let _ = fs::remove_file(at);
                return;
            }
            let text = format!(
                r#"{{"pid":{pid},"sessionId":"{}","cwd":"{}","kind":"interactive","status":"{status}","waitingFor":"{waits}","version":"2.1.358"}}"#,
                self.id,
                quoted(&self.cwd.to_string_lossy())
            );
            let new = at.with_extension("new");
            let _ = fs::write(&new, text).and_then(|()| fs::rename(&new, &at));
        }

        /// What is written, while it is written: `items` as the mod says them, to the port that Tether's file names.
        fn writes(&self, items: &str) {
            let told = env::var("TETHER_VIEW").ok().and_then(|f| fs::read(f).ok()).and_then(|t| serde_json::from_slice::<serde_json::Value>(&t).ok());
            let Some((port, key)) = told.as_ref().and_then(|t| Some((t["port"].as_u64()? as u16, t["key"].as_str()?))) else { return };
            let body = crate::seal::Keys::new(key).to_tether.close("/in", items.as_bytes());
            if let Ok(mut line) = std::net::TcpStream::connect(("127.0.0.1", port)) {
                let _ = line.set_read_timeout(Some(Duration::from_secs(2)));
                let _ = write!(line, "POST /in HTTP/1.1\r\ncontent-length: {}\r\n\r\n{body}", body.len());
                let _ = line.read_to_end(&mut Vec::new());
            }
        }

        fn piece(&self, text: &str) {
            self.writes(&serde_json::json!([{ "what": "piece", "block": self.turns.to_string(), "text": text }]).to_string());
        }

        /// A message: it is said, worked on, and answered.
        fn answer(&mut self, text: &str) {
            self.turns += 1;
            let (n, at) = (self.turns, now());
            say("\x1b]7501;state=working\x07");
            self.is("busy", "");
            append(&self.transcript, &format!("{{\"type\":\"user\",\"uuid\":\"cccccccc-0000-4000-8000-{n:012}\",\"timestamp\":\"{at}\",\"message\":{{\"role\":\"user\",\"content\":\"{text}\"}}}}\n"));
            sleep(Duration::from_secs(1));
            self.piece("Done: ");
            sleep(Duration::from_secs(1));
            self.piece(text);
            sleep(Duration::from_secs(4));
            append(
                &self.transcript,
                &format!("{{\"type\":\"assistant\",\"uuid\":\"dddddddd-0000-4000-8000-{n:012}\",\"timestamp\":\"{at}\",\"message\":{{\"role\":\"assistant\",\"content\":[{{\"type\":\"text\",\"text\":\"Done: {text}\"}}]}}}}\n"),
            );
            self.writes(r#"[{"what":"end"},{"what":"over"}]"#);
            self.is("idle", "");
            say("\x1b]7501;state=idle\x07");
        }

        fn line(&mut self, line: &str) {
            if let Some(text) = line.strip_prefix("\x1b[200~").and_then(|l| l.strip_suffix("\x1b[201~\x18")) {
                return self.answer(text);
            }
            let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
            match (word, rest) {
                ("/exit", "") => exit(0),
                ("/broke", "") => exit(255),
                ("/asks", _) => {
                    let (tether, file) = rest.split_once(' ').unwrap_or((rest, ""));
                    say("\x1b]7501;state=blocked:kind=permission\x07");
                    let said = through(tether, &["--ask", &self.place], &fs::read(file).unwrap_or_default(), 0);
                    say(&format!("\x1b]7501;state=idle\x07SAID:{said}\r\n"));
                }
                ("/tool", _) => {
                    let (tether, asked) = rest.split_once(' ').unwrap_or((rest, ""));
                    say(&format!("TOLD:{}\r\n", through(tether, &["--room", &self.place], format!("{asked}\n").as_bytes(), 1)));
                }
                // Escape is written \e, and the bell \a.
                ("/prints", _) => say(&format!("{}\r\n", rest.replace("\\e", "\x1b").replace("\\a", "\x07"))),
                ("/state", _) => say(&format!("\x1b]7501;state={rest}\x07")),
                ("/runs", _) => {
                    let (status, waits) = rest.split_once(' ').unwrap_or((rest, ""));
                    self.is(status, waits);
                }
                ("/writes", _) => append(&self.transcript, &fs::read_to_string(rest).unwrap_or_default()),
                _ => say(&format!("GOT:{line}\r\n")),
            }
        }
    }

    /// What Tether's own program says to this. Its input stays open for `wait` seconds.
    fn through(tether: &str, how: &[&str], input: &[u8], wait: u64) -> String {
        let Ok(mut child) = Command::new(tether).args(how).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn() else { return format!("{tether} did not start") };
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(input);
            sleep(Duration::from_secs(wait));
        }
        child.wait_with_output().map(|o| String::from_utf8_lossy(&o.stdout).trim_end().to_string()).unwrap_or_default()
    }

    /// Every key comes as it is, also Escape, which Windows would take for "clear the line".
    fn raw() {
        // SAFETY: plain calls about this program's own console.
        unsafe {
            SetConsoleCP(65001);
            SetConsoleOutputCP(65001);
            SetConsoleMode(GetStdHandle(STD_INPUT_HANDLE), ENABLE_PROCESSED_INPUT | ENABLE_VIRTUAL_TERMINAL_INPUT);
            let (out, mut mode) = (GetStdHandle(STD_OUTPUT_HANDLE), 0);
            if GetConsoleMode(out, &mut mode) != 0 {
                SetConsoleMode(out, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING);
            }
        }
    }

    pub fn main() {
        let args: Vec<String> = env::args().skip(1).collect();
        let home = PathBuf::from(var("USERPROFILE").unwrap_or_default());
        let config = var("CLAUDE_CONFIG_DIR");
        let cwd = env::current_dir().unwrap_or_default();
        append(&home.join(".fake-claude.log"), &format!("{}\t{}\t{}\n", config.as_deref().unwrap_or("<unset>"), slashes(&cwd), args.join(" ")));
        let key = config.as_ref().map_or("unset".into(), |c| c.replace(['/', '\\', ':'], "%"));
        let login = home.join(".fake-logins").join(format!("{key}.json"));
        match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
            ["--version", ..] => return println!("9.9.9 (Claude Code)"),
            ["auth", "status", ..] => match fs::read_to_string(&login) {
                Ok(text) => return print!("{text}"),
                Err(_) => {
                    println!(r#"{{"loggedIn": false, "authMethod": "none"}}"#);
                    exit(1)
                }
            },
            ["auth", "login", ..] => {
                let _ = fs::write(&login, r#"{"loggedIn": true, "email": "new@example.test", "orgName": "New Org", "subscriptionType": "pro"}"#);
                return println!("Login successful.");
            }
            ["auth", "logout", ..] => {
                let _ = fs::remove_file(&login);
                return println!("Successfully logged out.");
            }
            _ => {}
        }
        raw();
        let has = |n: &str| var(n).unwrap_or_default();
        let id = args.iter().position(|a| a == "--resume").and_then(|i| args.get(i + 1)).cloned().unwrap_or_default();
        say(&format!("FAKE CLAUDE args=[{}]\r\n", args.join(" ")));
        if !id.is_empty() {
            say(&format!("FAKE CLAUDE resume {id}\r\n"));
        }
        say(&format!("config={}\r\ncwd={}\r\n", config.as_deref().unwrap_or("<unset>"), slashes(&cwd)));
        say(&format!("markers=[{}{}{}]\r\n", has("CLAUDECODE"), has("CLAUDE_CODE_ENTRYPOINT"), has("CLAUDE_CODE_SESSION_ID")));
        say(&format!("colorterm={} term={} program={}\r\nFAKE CLAUDE ready\r\n", has("COLORTERM"), has("TERM"), has("TERM_PROGRAM")));
        if home.join(".fake-idle").exists() {
            say("\x1b]7501;state=idle\x07");
        }
        let account = config.map_or_else(|| home.join(".claude"), PathBuf::from);
        let project: String = cwd.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
        let transcript = account.join("projects").join(project).join(format!("{id}.jsonl"));
        let turns = fs::read_to_string(&transcript).unwrap_or_default().matches("\"uuid\":\"cccccccc").count();
        // Where Tether listens, as it stands beside "--ask" in the settings it gave.
        let place = args.iter().find_map(|a| a.split_once("\"--ask\",\"")?.1.split_once('"')).map(|(p, _)| p.to_string()).unwrap_or_default();
        let mut it = Claude { account, id, cwd, transcript, turns, place };
        let (mut line, mut part) = (Vec::new(), [0u8; 4096]);
        while let Ok(n @ 1..) = std::io::stdin().read(&mut part) {
            for &b in &part[..n] {
                match b {
                    b'\r' | b'\n' => {
                        say("\r\n");
                        it.line(&String::from_utf8_lossy(&std::mem::take(&mut line)));
                    }
                    8 | 127 => drop(line.pop()),
                    _ => {
                        line.push(b);
                        // As a terminal shows what is typed: Escape is ^[.
                        match b {
                            0..32 => say(&format!("^{}", char::from(b + 64))),
                            32..127 => say(&char::from(b).to_string()),
                            _ => {}
                        }
                    }
                }
            }
        }
    }
}
