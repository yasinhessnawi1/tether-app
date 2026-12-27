//! `tether --selftest`: exercises the backend without a window, on the home
//! folder it is started with.
//!
//! On the owner's data it is a diagnostic: it checks properties (the calls
//! answer, the list is sorted, no transcript is dropped) and prints counts as
//! information, because how many accounts, sessions and files there are is a
//! fact about the machine, not about the code. The gating checks, with exact
//! expected values, are in tests/hermetic.rs, which also runs this binary on
//! its fixture home.
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime};

use base64::Engine;

use crate::os::Text;
use crate::types::{PtyEvent, PtySpec, SessionInfo};
use crate::{fsops, machines, pdf, profiles, pty, sessions, util};

#[derive(Default)]
struct Report {
    passed: u32,
    failed: u32,
    skipped: u32,
}

impl Report {
    fn check(&mut self, ok: bool, what: &str) {
        if ok {
            println!("ok   {what}");
            self.passed += 1;
        } else {
            println!("FAIL {what}");
            self.failed += 1;
        }
    }

    /// Something this machine cannot show. Not a pass: the code did not run.
    fn skip(&mut self, what: &str) {
        println!("skip {what}");
        self.skipped += 1;
    }
}

fn info(what: &str) {
    println!("     {what}");
}

fn short(s: &str, max: usize) -> String {
    let flat: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    if flat.chars().count() > max {
        let cut: String = flat.chars().take(max).collect();
        format!("{cut}...")
    } else {
        flat
    }
}

fn shell_spec() -> PtySpec {
    PtySpec {
        machine: "local".into(),
        kind: "shell".into(),
        cwd: util::home(),
        env_config_dir: None,
        args: None,
        by: None,
        cols: 100,
        rows: 30,
    }
}

/// A PTY whose output is read and acknowledged here, the way the page does it.
struct Tab<'a> {
    mgr: &'a pty::PtyManager,
    id: String,
    rx: mpsc::Receiver<PtyEvent>,
    out: Vec<u8>,
    /// Every byte ever received, also after `out` was cleared.
    total: u64,
    exit: Option<Option<i32>>,
}

impl<'a> Tab<'a> {
    fn open(mgr: &'a pty::PtyManager, spec: PtySpec) -> Result<Tab<'a>, String> {
        let (tx, rx) = mpsc::channel::<PtyEvent>();
        let id = mgr.open(
            spec,
            String::new(),
            Box::new(move |e| {
                let _ = tx.send(e);
            }),
        )?;
        Ok(Tab { mgr, id, rx, out: Vec::new(), total: 0, exit: None })
    }

    /// Reads what has arrived, waiting at most `wait` for the first event.
    fn pump(&mut self, wait: Duration) -> Result<(), String> {
        let mut next = self.rx.recv_timeout(wait).ok();
        while let Some(e) = next {
            match e {
                PtyEvent::Data { data } => {
                    let bytes = base64::engine::general_purpose::STANDARD
                        .decode(data.as_bytes())
                        .map_err(|e| format!("event data is not base64: {e}"))?;
                    self.mgr.ack(&self.id, bytes.len() as u64);
                    self.total += bytes.len() as u64;
                    self.out.extend_from_slice(&bytes);
                }
                PtyEvent::Replay { .. } => return Err("a replay nobody asked for".into()),
                PtyEvent::Exit { code } => self.exit = Some(code),
                PtyEvent::Taken => return Err("taken by nobody".into()),
                PtyEvent::Runs { .. } => {}
            }
            next = self.rx.try_recv().ok();
        }
        Ok(())
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.out).into_owned()
    }

    fn wait_for(&mut self, needle: &str, secs: u64) -> Result<bool, String> {
        let end = Instant::now() + Duration::from_secs(secs);
        loop {
            if self.text().contains(needle) {
                return Ok(true);
            }
            if Instant::now() >= end || self.exit.is_some() {
                return Ok(false);
            }
            self.pump(Duration::from_millis(40))?;
        }
    }

    fn wait_exit(&mut self, secs: u64) -> Result<Option<Option<i32>>, String> {
        let end = Instant::now() + Duration::from_secs(secs);
        while self.exit.is_none() && Instant::now() < end {
            self.pump(Duration::from_millis(40))?;
        }
        Ok(self.exit)
    }

    fn send(&self, text: &str) -> Result<(), String> {
        self.mgr.write(&self.id, text.as_bytes())
    }
}

impl Drop for Tab<'_> {
    fn drop(&mut self) {
        let _ = self.mgr.kill(&self.id);
    }
}

// ---------------------------------------------------------------- sessions

fn is_uuid(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}

/// Whether a transcript records a working directory anywhere. Reads the whole
/// file, unlike the scanner, which is what makes this an independent count.
fn has_cwd(path: &Path) -> bool {
    const PAT: &[u8] = br#""cwd":""#;
    let Ok(mut f) = std::fs::File::open(path) else { return false };
    let mut buf = vec![0u8; 1 << 20];
    // The pattern and the byte after it may straddle two reads.
    let mut carry: Vec<u8> = Vec::new();
    loop {
        let n = match f.read(&mut buf) {
            Ok(0) | Err(_) => return false,
            Ok(n) => n,
        };
        carry.extend_from_slice(&buf[..n]);
        let mut from = 0;
        while let Some(p) = carry[from..].windows(PAT.len()).position(|w| w == PAT) {
            let after = from + p + PAT.len();
            match carry.get(after) {
                // An empty value is not a folder.
                Some(b'"') => from = after,
                Some(_) => return true,
                None => break,
            }
        }
        let keep = carry.len().saturating_sub(PAT.len());
        carry.drain(..keep);
    }
}

/// Every transcript file the profiles reach that holds a cwd, one entry per
/// file on disk: (device, inode) -> one of its paths. Files written after
/// `since` (the start of the scan) are left out and returned apart: a running
/// claude creates and extends them, and the scan cannot have seen that.
fn census(
    dirs: &[profiles::ProfileDir],
    since: SystemTime,
) -> (HashMap<(u64, u64), String>, HashSet<(u64, u64)>) {
    let mut found: HashMap<(u64, u64), String> = HashMap::new();
    let mut seen: HashSet<(u64, u64)> = HashSet::new();
    let mut changed: HashSet<(u64, u64)> = HashSet::new();
    for d in dirs {
        let Ok(projects) = std::fs::read_dir(Path::new(&d.dir).join("projects")) else { continue };
        for project in projects.flatten() {
            let Ok(files) = std::fs::read_dir(project.path()) else { continue };
            for f in files.flatten() {
                let name = f.file_name().text();
                if !name.strip_suffix(".jsonl").is_some_and(is_uuid) {
                    continue;
                }
                let path = f.path();
                let Ok(meta) = std::fs::metadata(&path) else { continue };
                let key = crate::os::file_id(&path, &meta);
                if !meta.is_file() || !seen.insert(key) {
                    continue;
                }
                if meta.modified().map(|m| m > since).unwrap_or(false) {
                    changed.insert(key);
                    continue;
                }
                if has_cwd(&path) {
                    found.insert(key, path.text());
                }
            }
        }
    }
    (found, changed)
}

fn check_sessions(r: &mut Report) {
    let t0 = Instant::now();
    let scan_started = SystemTime::now();
    let cold = sessions::list_sessions_impl("local");
    let cold_ms = t0.elapsed().as_millis();
    let t1 = Instant::now();
    let warm = sessions::list_sessions_impl("local");
    let warm_ms = t1.elapsed().as_millis();
    let (ss, ws) = match (cold, warm) {
        (Ok(ss), Ok(ws)) => (ss, ws),
        (Err(e), _) | (_, Err(e)) => return r.check(false, &format!("sessions: {e}")),
    };
    let live = ss.iter().filter(|s| s.live.is_some()).count();
    let untitled = ss.iter().filter(|s| s.title == "Untitled session").count();
    let missing = ss.iter().filter(|s| s.cwd_missing).count();
    r.check(true, &format!("sessions: listed in {cold_ms} ms cold, {warm_ms} ms warm"));
    info(&format!(
        "{} sessions, {live} live, {untitled} untitled, {missing} whose folder is gone",
        ss.len()
    ));
    for s in ss.iter().take(3) {
        info(&format!(
            "session [{}] \"{}\" cwd={} live={}",
            s.profile_name,
            short(&s.title, 80),
            s.cwd,
            s.live.as_ref().map(|l| l.status.clone()).unwrap_or_else(|| "-".into())
        ));
    }
    let empty_titles = ss.iter().filter(|s| s.title.trim().is_empty()).count();
    r.check(empty_titles == 0, &format!("sessions: {empty_titles} with an empty title"));
    let sorted = ss.windows(2).all(|w| w[0].updated_at >= w[1].updated_at);
    r.check(sorted, "sessions: returned newest first");
    r.check(ws.len() == ss.len(), &format!("sessions: warm call returns the same count ({})", ws.len()));
    let unknown_account = ss.iter().filter(|s| !s.reachable_from.contains(&s.config_dir)).count();
    r.check(unknown_account == 0, &format!("sessions: {unknown_account} listed under an account that does not reach them"));

    // The census: every transcript that records a folder is listed, once.
    let dirs = match profiles::profile_dirs("local") {
        Ok(d) => d,
        Err(e) => return r.check(false, &format!("sessions: census: {e}")),
    };
    let t2 = Instant::now();
    let (on_disk, changed) = census(&dirs, scan_started);
    if !changed.is_empty() {
        info(&format!("{} transcripts changed during the check and are not counted", changed.len()));
    }
    let mut listed: HashMap<(u64, u64), Vec<&SessionInfo>> = HashMap::new();
    for s in ss.iter().filter(|s| !s.transcript_path.is_empty()) {
        if let Ok(m) = std::fs::metadata(&s.transcript_path) {
            listed.entry(crate::os::file_id(Path::new(&s.transcript_path), &m)).or_default().push(s);
        }
    }
    let dropped: Vec<&String> = on_disk
        .iter()
        .filter(|(k, _)| !listed.contains_key(k))
        .map(|(_, p)| p)
        .collect();
    let twice = listed.values().filter(|rows| rows.len() > 1).count();
    // A row whose file has no cwd is legitimate only when it runs or says so.
    let unfounded = listed
        .iter()
        .filter(|(k, rows)| {
            !on_disk.contains_key(k)
                && !changed.contains(k)
                && rows.iter().any(|s| s.live.is_none() && !s.cwd.is_empty())
        })
        .count();
    let ok = dropped.is_empty() && twice == 0 && unfounded == 0;
    if ok {
        r.check(
            true,
            &format!(
                "sessions: census: {} transcripts with a cwd, all listed ({} ms)",
                on_disk.len(),
                t2.elapsed().as_millis()
            ),
        );
    } else {
        r.check(
            false,
            &format!(
                "sessions: census: {} transcripts with a cwd, {} not listed, {twice} listed twice, {unfounded} listed with a folder the file does not record",
                on_disk.len(),
                dropped.len()
            ),
        );
        for p in dropped.iter().take(5) {
            info(&format!("not listed: {p}"));
        }
    }
}

// ---------------------------------------------------------------- pty

fn check_shell(r: &mut Report, mgr: &pty::PtyManager) -> Result<(), String> {
    let mut t = Tab::open(mgr, shell_spec())?;
    t.pump(Duration::from_millis(700))?;
    t.send("echo selftest-$((6*7))\n")?;
    let seen = t.wait_for("selftest-42", 10)?;
    r.check(seen, &format!("pty shell: output has selftest-42 ({} bytes)", t.out.len()));
    if !seen {
        let tail: String = t.text().chars().rev().take(300).collect::<String>().chars().rev().collect();
        info(&format!("output tail: {}", short(&tail, 300)));
    }
    t.send("exit\n")?;
    let exit = t.wait_exit(8)?;
    r.check(exit.is_some(), &format!("pty shell: Exit event {exit:?}"));
    Ok(())
}

fn check_claude_version(r: &mut Report, mgr: &pty::PtyManager, env_config_dir: Option<String>) -> Result<(), String> {
    let bin = util::claude_bin();
    if !Path::new(&bin).is_file() {
        r.skip("pty claude --version: no claude binary on this machine");
        return Ok(());
    }
    let spec = PtySpec {
        machine: "local".into(),
        kind: "claude".into(),
        cwd: util::home(),
        env_config_dir,
        args: Some(vec!["--version".into()]),
        by: None,
        cols: 100,
        rows: 30,
    };
    let mut t = Tab::open(mgr, spec)?;
    let exit = t.wait_exit(15)?;
    let out = t.text();
    r.check(out.contains("Claude Code"), &format!("pty claude --version: \"{}\"", short(out.trim(), 60)));
    r.check(exit == Some(Some(0)), &format!("pty claude --version: Exit event {exit:?}"));
    Ok(())
}

/// `yes` in a shell tab: unacknowledged output stays bounded while the page
/// keeps up at its own pace, and Ctrl+C still gets through.
fn check_flood(r: &mut Report, mgr: &pty::PtyManager, run_for: Duration) -> Result<(), String> {
    const MIB: u64 = 1024 * 1024;
    let mut t = Tab::open(mgr, shell_spec())?;
    t.pump(Duration::from_millis(700))?;
    t.send("yes\n")?;
    let before = t.total;
    let end = Instant::now() + run_for;
    let mut worst = 0u64;
    while Instant::now() < end && t.exit.is_none() {
        // The page acknowledges in steps, not byte by byte.
        std::thread::sleep(Duration::from_millis(20));
        worst = worst.max(mgr.unacked(&t.id).unwrap_or(0));
        t.pump(Duration::from_millis(1))?;
        // Only the count matters here.
        t.out.clear();
    }
    let read = t.total - before;

    t.send("\u{3}")?;
    let sent = Instant::now();
    let mut quiet_since = Instant::now();
    let mut seen = t.total;
    while quiet_since.elapsed() < Duration::from_millis(250) && sent.elapsed() < Duration::from_secs(5) {
        t.pump(Duration::from_millis(20))?;
        if t.total != seen {
            seen = t.total;
            quiet_since = Instant::now();
        }
    }
    let stopped = quiet_since.duration_since(sent);
    t.out.clear();
    t.send("echo flood-$((40+2))-over\n")?;
    let answered = t.wait_for("flood-42-over", 5)?;
    r.check(
        read > MIB && worst < MIB && stopped < Duration::from_secs(1) && answered,
        &format!(
            "pty flood: {:.1} s of `yes`, {} MiB read, at most {} KiB unacknowledged, quiet {} ms after Ctrl+C, shell answers: {answered}",
            run_for.as_secs_f32(),
            read / MIB,
            worst / 1024,
            stopped.as_millis()
        ),
    );
    Ok(())
}

// ---------------------------------------------------------------- files, pdf

fn check_files(r: &mut Report) {
    match fsops::fs_home_impl("local") {
        Ok(h) => {
            r.check(h == util::home() && h.starts_with('/'), &format!("fs_home: {h}"));
            match fsops::fs_list_impl("local", &h) {
                Ok(es) => {
                    let dirs = es.iter().filter(|e| e.is_dir).count();
                    info(&format!("home has {} entries, {dirs} folders", es.len()));
                    r.check(
                        es.iter().all(|e| e.path.starts_with('/') && !e.name.is_empty()),
                        "fs_list home: every entry has a name and an absolute path",
                    );
                }
                Err(e) => r.check(false, &format!("fs_list home: {e}")),
            }
        }
        Err(e) => r.check(false, &format!("fs_home: {e}")),
    }
    let tmp = std::env::temp_dir().join(format!("tether-selftest-{}.txt", std::process::id()));
    let tmp_s = tmp.text();
    let body = "tether selftest\nlinje to: æøå ✓\n";
    match fsops::fs_write_text_impl("local", &tmp_s, body) {
        Ok(()) => match fsops::fs_read_text_impl("local", &tmp_s, None) {
            Ok(t) => {
                r.check(
                    t.text == body && !t.truncated && !t.lossy && t.size == body.len() as u64,
                    &format!("fs write + read back: {} bytes", t.size),
                );
                match fsops::fs_read_text_impl("local", &tmp_s, Some(6)) {
                    Ok(t2) => r.check(
                        t2.truncated && t2.text == "tether",
                        &format!("fs read with maxBytes=6: \"{}\" truncated={}", t2.text, t2.truncated),
                    ),
                    Err(e) => r.check(false, &format!("fs read with maxBytes: {e}")),
                }
                // A save that carries the stamp of an older read must not go through.
                let stale = fsops::Expected { mtime_ms: Some(t.mtime_ms), size: Some(t.size + 1) };
                let res = fsops::fs_write_text_checked("local", &tmp_s, "overwritten", stale);
                let kept = std::fs::read_to_string(&tmp).map(|now| now == body).unwrap_or(false);
                r.check(
                    res.as_ref().err().map(String::as_str) == Some(fsops::CHANGED) && kept,
                    "fs write with a stale stamp: refused with CHANGED, file untouched",
                );
            }
            Err(e) => r.check(false, &format!("fs read back: {e}")),
        },
        Err(e) => r.check(false, &format!("fs write: {e}")),
    }
    match fsops::fs_local_path_impl("local", &tmp_s) {
        Ok(p) => r.check(p == tmp_s, "fs_local_path local: the path itself"),
        Err(e) => r.check(false, &format!("fs_local_path local: {e}")),
    }
    let _ = std::fs::remove_file(&tmp);
    r.check(!tmp.exists(), "fs temp file deleted");
    match fsops::fs_read_text_impl("local", "/bin/ls", None) {
        Err(e) if e == "BINARY" => r.check(true, "fs_read_text /bin/ls: Err(BINARY)"),
        other => r.check(false, &format!("fs_read_text /bin/ls: expected Err(BINARY), got {:?}", other.map(|t| t.size))),
    }
}

fn check_pdf(r: &mut Report) {
    let pdf_out = std::env::temp_dir().join(format!("tether-selftest-{}.pdf", std::process::id()));
    let pdf_s = pdf_out.text();
    let html = "<!doctype html><html><head><meta charset=\"utf-8\"><title>Tether</title></head><body><h1>Tether selftest</h1><p>æøå</p></body></html>";
    let tp = Instant::now();
    match pdf::export_pdf_impl(html, &pdf_s) {
        Ok(p) => {
            let head = std::fs::read(&p).map(|b| b.starts_with(b"%PDF")).unwrap_or(false);
            let size = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
            r.check(head, &format!("pdf: {} ({} bytes, {} ms) starts with %PDF", p, size, tp.elapsed().as_millis()));
            let _ = std::fs::remove_file(&p);
        }
        // The export never ran, so this says nothing about it.
        Err(e) if e == "NO_BROWSER" => r.skip("pdf: no Chromium-family browser on this machine (NO_BROWSER)"),
        Err(e) => r.check(false, &format!("pdf: {e}")),
    }
}

// ---------------------------------------------------------------- entry

pub fn run() -> i32 {
    let mut r = Report::default();
    info(&format!("home {} · claude {}", util::home(), util::claude_bin()));

    match machines::list_machines_impl() {
        Ok(ms) => {
            let first = ms.first().map(|m| format!("{} ({}, {})", m.id, m.label, m.kind));
            r.check(
                !ms.is_empty() && ms[0].id == "local" && ms[0].kind == "local",
                &format!("machines: {} listed, first = {}", ms.len(), first.unwrap_or_default()),
            );
        }
        Err(e) => r.check(false, &format!("machines: {e}")),
    }

    let mut first_env: Option<String> = None;
    match profiles::list_profiles_impl("local") {
        Ok(ps) => {
            for p in &ps {
                info(&format!(
                    "profile name={} configDir={} envConfigDir={:?} loggedIn={} plan={:?} active={}",
                    p.name, p.config_dir, p.env_config_dir, p.logged_in, p.plan, p.active
                ));
            }
            first_env = ps.first().and_then(|p| p.env_config_dir.clone());
            let logged = ps.iter().filter(|p| p.logged_in).count();
            r.check(
                ps.iter().all(|p| p.config_dir.starts_with('/') && !p.name.trim().is_empty()),
                &format!("profiles: {} listed, {logged} logged in; each has a name and an absolute folder", ps.len()),
            );
        }
        Err(e) => r.check(false, &format!("profiles: {e}")),
    }

    check_sessions(&mut r);

    let mgr = pty::PtyManager::default();
    if let Err(e) = check_shell(&mut r, &mgr) {
        r.check(false, &format!("pty shell: {e}"));
    }
    if let Err(e) = check_claude_version(&mut r, &mgr, first_env) {
        r.check(false, &format!("pty claude: {e}"));
    }
    r.check(mgr.write("pty-nope", b"x").is_err(), "pty: write to an unknown id is an error");
    let flood_ms = std::env::var("TETHER_SELFTEST_FLOOD_MS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(10_000);
    if flood_ms == 0 {
        r.skip("pty flood: switched off with TETHER_SELFTEST_FLOOD_MS=0");
    } else if let Err(e) = check_flood(&mut r, &mgr, Duration::from_millis(flood_ms)) {
        r.check(false, &format!("pty flood: {e}"));
    }
    r.check(mgr.live_count() == 0, &format!("pty: {} tabs still running at the end", mgr.live_count()));

    check_files(&mut r);
    check_pdf(&mut r);

    if r.failed == 0 {
        println!("selftest: all checks passed ({} ok, {} skipped)", r.passed, r.skipped);
        0
    } else {
        println!("selftest: {} check(s) FAILED ({} ok, {} skipped)", r.failed, r.passed, r.skipped);
        1
    }
}
