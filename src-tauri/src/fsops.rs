//! File access on the session's machine: std::fs locally, one-shot sh scripts over ssh remotely.

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Once;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::os::Text;
use crate::{os, peer, ssh};
use crate::types::DirEntry;
use crate::util;

const DEFAULT_MAX_BYTES: u64 = 2 * 1024 * 1024;
/// One request's worth of a file from a paired machine.
const PART_BYTES: u64 = 4 * 1024 * 1024;
const SNIFF_BYTES: usize = 8 * 1024;
const MAX_DOWNLOAD_BYTES: u64 = 300 * 1024 * 1024;
const DEFAULT_LIST_LIMIT: usize = 5000;

/// The write was refused: the file is not the one that was read (or it is gone).
pub const CHANGED: &str = "CHANGED";

/// Printed by remote scripts before their payload, so that anything the remote
/// shell's start-up files print first can be cut off.
const MARKER: &[u8] = b"@@TETHER\n";
/// Printed after a streamed download: proves the remote command ran to its end.
const END_MARKER: &[u8] = b"@@TETHER-END";

const CACHE_MAX_AGE: Duration = Duration::from_secs(30 * 24 * 3600);
const CACHE_MAX_BYTES: u64 = 500 * 1024 * 1024;

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// `st FILE` prints "mtime size links" of what FILE resolves to (GNU, then BSD stat). The time is in
/// seconds with three decimals; busybox has none. In the C locale the decimals follow a dot.
const ST_FN: &str = concat!(
    "st() { LC_ALL=C stat -L -c '%.3Y %s %h' \"$1\" 2>/dev/null || LC_ALL=C stat -L -f '%.3Fm %z %l' \"$1\" 2>/dev/null",
    " || { [ -f \"$1\" ] && echo \"0 $(( $(wc -c < \"$1\") + 0 )) 1\"; }; }; "
);

// ---------------------------------------------------------------- reply types

/// Reply of `fs_read_text`. `mtime_ms` and `size` are the stamp to hand back to `fs_write_text`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextFile {
    pub text: String,
    pub truncated: bool,
    pub size: u64,
    pub mtime_ms: u64,
    /// The bytes are not valid UTF-8; `text` is a lossy decoding and must not be saved.
    pub lossy: bool,
}

/// What a file looked like at one moment. Some hosts tell only whole seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileStamp {
    pub mtime_ms: u64,
    pub size: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileStat {
    pub exists: bool,
    pub mtime_ms: u64,
    pub size: u64,
}

/// The stamp a write must still find on disk. A `None` field is not compared.
#[derive(Debug, Clone, Copy, Default)]
pub struct Expected {
    pub mtime_ms: Option<u64>,
    pub size: Option<u64>,
}

impl Expected {
    fn is_set(&self) -> bool {
        self.mtime_ms.is_some() || self.size.is_some()
    }
}

// ---------------------------------------------------------------- helpers

/// A path as a remote sh word: quoted, except a leading `~` which must stay expandable.
fn rq(path: &str) -> String {
    if path == "~" {
        "\"$HOME\"".to_string()
    } else if let Some(rest) = path.strip_prefix("~/") {
        format!("\"$HOME\"/{}", ssh::sh_quote(rest))
    } else {
        ssh::sh_quote(path)
    }
}

fn join(dir: &str, name: &str) -> String {
    if dir.ends_with('/') {
        format!("{dir}{name}")
    } else {
        format!("{dir}/{name}")
    }
}

fn sort_entries(entries: &mut [DirEntry]) {
    entries.sort_by_cached_key(|e| (!e.is_dir, e.name.to_lowercase(), e.name.clone()));
}

fn has_nul(bytes: &[u8]) -> bool {
    bytes.iter().take(SNIFF_BYTES).any(|b| *b == 0)
}

fn mtime_ms_of(meta: &std::fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn stamp_of(meta: &std::fs::Metadata) -> FileStamp {
    FileStamp {
        mtime_ms: mtime_ms_of(meta),
        size: meta.len(),
    }
}

fn bad_reply() -> String {
    "unexpected reply from the remote host".to_string()
}

/// The bytes after the first marker line.
fn after_marker(out: &[u8]) -> Result<&[u8], String> {
    let mut from = 0;
    while let Some(i) = out[from..]
        .windows(MARKER.len())
        .position(|w| w == MARKER)
        .map(|i| i + from)
    {
        if i == 0 || out[i - 1] == b'\n' {
            return Ok(&out[i + MARKER.len()..]);
        }
        from = i + 1;
    }
    Err(bad_reply())
}

/// Parses the "mtime size [links]" line that `st` prints.
fn parse_st(line: &str) -> Result<FileStamp, String> {
    let mut it = line.split_whitespace();
    let time = it.next().and_then(|s| {
        let (secs, ms) = s.split_once('.').unwrap_or((s, "0"));
        Some(secs.parse::<u64>().ok()? * 1000 + ms.parse::<u64>().ok()?)
    });
    let size = it.next().and_then(|s| s.parse::<u64>().ok());
    match (time, size) {
        (Some(mtime_ms), Some(size)) => Ok(FileStamp { mtime_ms, size }),
        _ => Err(bad_reply()),
    }
}

/// Text for display plus whether the decoding lost bytes. A character cut in two
/// by the size limit is dropped and does not count as a loss.
fn decode_text(mut bytes: Vec<u8>, cut: bool) -> (String, bool) {
    match std::str::from_utf8(&bytes) {
        Ok(_) => {}
        Err(e) if cut && e.error_len().is_none() => bytes.truncate(e.valid_up_to()),
        Err(_) => return (String::from_utf8_lossy(&bytes).into_owned(), true),
    }
    // Checked above.
    (String::from_utf8(bytes).unwrap_or_default(), false)
}

fn unique_sibling(path: &Path, ext: &str) -> PathBuf {
    let n = TMP_COUNTER.fetch_add(1, Ordering::SeqCst);
    let mut name = path.as_os_str().to_os_string();
    name.push(format!(".tether-{}-{n}.{ext}", std::process::id()));
    PathBuf::from(name)
}

/// Creates a new private file beside `path`. O_EXCL: a planted file or symlink
/// at the temp name is never opened or followed.
fn create_sibling(path: &Path, ext: &str) -> std::io::Result<(File, PathBuf)> {
    let mut last = None;
    for _ in 0..16 {
        let tmp = unique_sibling(path, ext);
        match os::private(OpenOptions::new().write(true).create_new(true))
            .open(&tmp)
        {
            Ok(f) => return Ok((f, tmp)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => last = Some(e),
            Err(e) => return Err(e),
        }
    }
    Err(last.unwrap_or_else(|| std::io::Error::other("no free temporary name")))
}

/// Removes such a file again. In some folders of a Mac a new file gets an access list that forbids it.
fn drop_sibling(tmp: &Path) {
    if std::fs::remove_file(tmp).is_err() && cfg!(target_os = "macos") {
        let _ = Command::new("/bin/chmod").arg("-N").arg(tmp).stderr(Stdio::null()).status();
        let _ = std::fs::remove_file(tmp);
    }
}

fn is_changed_error(msg: &str) -> bool {
    msg.lines().any(|l| l.trim() == CHANGED)
}

// ---------------------------------------------------------------- home

pub fn fs_home_impl(machine: &str) -> Result<String, String> {
    if let Some(r) = peer::ask(machine, "fs_home", json!({})) {
        return r;
    }
    if ssh::is_local(machine) {
        return Ok(util::home());
    }
    let out = ssh::run_remote(machine, "printf '@@TETHER\\n%s' \"$HOME\"", None)?;
    let home = String::from_utf8_lossy(after_marker(&out)?)
        .trim()
        .to_string();
    if home.is_empty() {
        Err("remote home directory is unknown".to_string())
    } else {
        Ok(home)
    }
}

// ---------------------------------------------------------------- list

/// One line per entry: kind, size, then the name as the rest of the line, so a
/// tab in a name survives. `max` entries at most; the stat flavour is chosen once.
/// The sizes and times come as lines of their own (`s`), 200 at a time: a program for each
/// file took seconds in a large folder.
fn remote_list_script(path: &str, max: usize) -> String {
    format!(
        concat!(
            "d={}; lim={}; ",
            "[ -d \"$d\" ] || {{ echo \"not a directory: $d\" >&2; exit 1; }}; ",
            "T=$(printf '\\t'); ",
            "if stat -L -c %s / >/dev/null 2>&1; then so=-c; sf=\"s$T%s$T%Y$T%n\"; ",
            "elif stat -L -f %z / >/dev/null 2>&1; then so=-f; sf=\"s$T%z$T%m$T%N\"; else so=; fi; ",
            "NL=$(printf '\\nx'); NL=${{NL%x}}; i=0; set --; ",
            "printf '@@TETHER\\n'; printf 'p\\t%s\\n' \"$d\"; ",
            "for f in \"$d\"/* \"$d\"/.[!.]* \"$d\"/..?*; do ",
            "[ -e \"$f\" ] || [ -L \"$f\" ] || continue; ",
            "n=${{f##*/}}; ",
            "case $n in *\"$NL\"*|.DS_Store) continue;; esac; ",
            "i=$((i+1)); [ \"$i\" -gt \"$lim\" ] && break; ",
            "if [ -d \"$f\" ]; then printf 'd\\t0\\t%s\\n' \"$n\"; ",
            "else s=0; ",
            "if [ -f \"$f\" ]; then ",
            "if [ -n \"$so\" ]; then set -- \"$@\" \"$f\"; ",
            "else s=$(( $(wc -c < \"$f\" 2>/dev/null) + 0 )); fi; fi; ",
            "printf 'f\\t%s\\t%s\\n' \"${{s:-0}}\" \"$n\"; fi; ",
            "if [ $# -ge 200 ]; then stat -L \"$so\" \"$sf\" -- \"$@\" 2>/dev/null; set --; fi; ",
            "done; ",
            "if [ $# -gt 0 ]; then stat -L \"$so\" \"$sf\" -- \"$@\" 2>/dev/null; fi; exit 0"
        ),
        rq(path),
        max
    )
}

fn parse_remote_list(out: &[u8], path: &str) -> Result<Vec<DirEntry>, String> {
    let text = String::from_utf8_lossy(after_marker(out)?);
    let mut dir = path.to_string();
    let mut entries: Vec<DirEntry> = Vec::new();
    let mut place: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for line in text.split('\n') {
        let mut parts = line.splitn(3, '\t');
        match parts.next().unwrap_or("") {
            // The directory as the remote shell resolved it (expands a leading ~).
            "p" => {
                let rest = line.split_once('\t').map(|x| x.1).unwrap_or("");
                if !rest.is_empty() {
                    dir = rest.to_string();
                }
            }
            // The size and the time of a file that was named before, by its whole path.
            "s" => {
                let size = parts.next().and_then(|s| s.trim().parse::<u64>().ok());
                let (time, path) = parts.next().and_then(|p| p.split_once('\t')).unwrap_or_default();
                let name = path.rsplit('/').next().unwrap_or("");
                if let (Some(size), Some(i)) = (size, place.get(name)) {
                    entries[*i].size = size;
                    entries[*i].mtime = time.trim().parse::<u64>().unwrap_or(0) * 1000;
                }
            }
            kind @ ("d" | "f") => {
                let size = parts
                    .next()
                    .and_then(|s| s.trim().parse::<u64>().ok())
                    .unwrap_or(0);
                let name = parts.next().unwrap_or("");
                if name.is_empty() || name == ".DS_Store" {
                    continue;
                }
                place.insert(name.to_string(), entries.len());
                entries.push(DirEntry {
                    name: name.to_string(),
                    path: join(&dir, name),
                    is_dir: kind == "d",
                    size,
                    mtime: 0,
                });
            }
            _ => {}
        }
    }
    Ok(entries)
}

/// At most `limit + 1` entries (the first ones by name), so the caller can tell
/// "exactly `limit`" from "more than `limit`". Default limit: 5,000.
pub fn fs_list_limited(
    machine: &str,
    path: &str,
    limit: Option<usize>,
) -> Result<Vec<DirEntry>, String> {
    if let Some(r) = peer::ask(machine, "fs_list", json!({ "path": path, "limit": limit })) {
        return r;
    }
    let max = limit
        .filter(|l| *l > 0)
        .unwrap_or(DEFAULT_LIST_LIMIT)
        .saturating_add(1);
    let mut entries = Vec::new();
    if ssh::is_local(machine) {
        let dir = util::expand_tilde(path);
        let rd = std::fs::read_dir(&dir).map_err(|e| format!("{dir}: {e}"))?;
        // Names first (no stat), so only the entries that are returned are examined.
        let mut names: Vec<String> = rd
            .flatten()
            .map(|item| item.file_name().text())
            .filter(|name| name != ".DS_Store")
            .collect();
        if names.len() > max {
            names.sort_by_cached_key(|n| (n.to_lowercase(), n.clone()));
            names.truncate(max);
        }
        for name in names {
            let full = Path::new(&dir).join(&name);
            // Follows symlinks; a dangling link falls back to its own metadata.
            let meta = std::fs::metadata(&full)
                .ok()
                .or_else(|| std::fs::symlink_metadata(&full).ok());
            let (is_dir, size, mtime) = match meta {
                Some(m) => (
                    m.is_dir(),
                    if m.is_dir() { 0 } else { m.len() },
                    mtime_ms_of(&m),
                ),
                None => (false, 0, 0),
            };
            entries.push(DirEntry {
                path: join(&dir, &name),
                name,
                is_dir,
                size,
                mtime,
            });
        }
    } else {
        let out = ssh::run_remote(machine, &remote_list_script(path, max), None)?;
        entries = parse_remote_list(&out, path)?;
        entries.truncate(max);
    }
    sort_entries(&mut entries);
    Ok(entries)
}

pub fn fs_list_impl(machine: &str, path: &str) -> Result<Vec<DirEntry>, String> {
    fs_list_limited(machine, path, None)
}

// ---------------------------------------------------------------- stat

fn remote_stat_script(path: &str) -> String {
    format!(
        concat!(
            "p={}; {}",
            "printf '@@TETHER\\n'; ",
            "if [ -e \"$p\" ]; then st \"$p\" || {{ echo \"cannot stat: $p\" >&2; exit 1; }}; ",
            "else echo missing; fi"
        ),
        rq(path),
        ST_FN
    )
}

pub fn fs_stat_impl(machine: &str, path: &str) -> Result<FileStat, String> {
    if let Some(r) = peer::ask(machine, "fs_stat", json!({ "path": path })) {
        return r;
    }
    const GONE: FileStat = FileStat {
        exists: false,
        mtime_ms: 0,
        size: 0,
    };
    if ssh::is_local(machine) {
        let p = util::expand_tilde(path);
        return match std::fs::metadata(&p) {
            Ok(m) => Ok(FileStat {
                exists: true,
                mtime_ms: mtime_ms_of(&m),
                size: m.len(),
            }),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                ) =>
            {
                Ok(GONE)
            }
            // "Cannot tell" is an error, never "unchanged".
            Err(e) => Err(format!("{p}: {e}")),
        };
    }
    let out = ssh::run_remote(machine, &remote_stat_script(path), None)?;
    let reply = String::from_utf8_lossy(after_marker(&out)?)
        .trim()
        .to_string();
    if reply == "missing" {
        return Ok(GONE);
    }
    let st = parse_st(&reply)?;
    Ok(FileStat {
        exists: true,
        mtime_ms: st.mtime_ms,
        size: st.size,
    })
}

// ---------------------------------------------------------------- read

fn remote_read_script(path: &str, max: u64) -> String {
    format!(
        concat!(
            "p={}; {}",
            "[ -f \"$p\" ] || {{ echo \"not a file: $p\" >&2; exit 1; }}; ",
            "m=$(st \"$p\") || {{ echo \"cannot stat: $p\" >&2; exit 1; }}; ",
            "printf '@@TETHER\\n%s\\n' \"$m\"; ",
            "head -c {} \"$p\""
        ),
        rq(path),
        ST_FN,
        max
    )
}

fn parse_remote_read(out: &[u8]) -> Result<(Vec<u8>, FileStamp), String> {
    let body = after_marker(out)?;
    let nl = body
        .iter()
        .position(|b| *b == b'\n')
        .ok_or_else(bad_reply)?;
    let stamp = parse_st(&String::from_utf8_lossy(&body[..nl]))?;
    Ok((body[nl + 1..].to_vec(), stamp))
}

pub fn fs_read_text_impl(
    machine: &str,
    path: &str,
    max_bytes: Option<u64>,
) -> Result<TextFile, String> {
    if let Some(r) = peer::ask(machine, "fs_read_text", json!({ "path": path, "maxBytes": max_bytes })) {
        return r;
    }
    let max = max_bytes.filter(|m| *m > 0).unwrap_or(DEFAULT_MAX_BYTES);
    let (bytes, stamp) = if ssh::is_local(machine) {
        let p = util::expand_tilde(path);
        let meta = std::fs::metadata(&p).map_err(|e| format!("{p}: {e}"))?;
        if meta.is_dir() {
            return Err(format!("{p}: is a directory"));
        }
        // Opening a named pipe blocks until a writer appears; a device never ends.
        if !meta.is_file() {
            return Err(format!("{p}: not a regular file"));
        }
        let file = File::open(&p).map_err(|e| format!("{p}: {e}"))?;
        // The stamp of the file that is actually read.
        let meta = file.metadata().map_err(|e| format!("{p}: {e}"))?;
        let mut buf = Vec::new();
        file.take(max)
            .read_to_end(&mut buf)
            .map_err(|e| format!("{p}: {e}"))?;
        (buf, stamp_of(&meta))
    } else {
        let out = ssh::run_remote(machine, &remote_read_script(path, max), None)?;
        parse_remote_read(&out)?
    };
    if has_nul(&bytes) {
        return Err("BINARY".to_string());
    }
    let size = stamp.size.max(bytes.len() as u64);
    let truncated = size > bytes.len() as u64;
    let (text, lossy) = decode_text(bytes, truncated);
    Ok(TextFile {
        text,
        truncated,
        size,
        mtime_ms: stamp.mtime_ms,
        lossy,
    })
}

// ---------------------------------------------------------------- write

/// Writes into the file itself. It is never cut short before the new text is in it, and gets its
/// old text back when `put` fails, on a full disk for example.
fn write_in_place(target: &Path, put: impl FnOnce(&mut File) -> std::io::Result<()>) -> std::io::Result<()> {
    let mut f = OpenOptions::new().read(true).write(true).open(target)?;
    let mut old = Vec::new();
    f.read_to_end(&mut old)?;
    f.rewind()?;
    let done = put(&mut f)
        .and_then(|_| f.stream_position())
        .and_then(|end| f.set_len(end))
        .and_then(|_| f.sync_all());
    if done.is_err() {
        let _ = f.rewind().and_then(|_| f.write_all(&old)).and_then(|_| f.set_len(old.len() as u64));
    }
    done
}

/// Gives the file that takes the place of `target` its owner, group and access list. False: that
/// is not allowed, and `target` has to stay the file it is.
#[cfg(unix)]
fn take_over(new: &File, target: &Path, old: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::{fchown, MetadataExt};
    let Ok(m) = new.metadata() else { return false };
    let same = (m.uid(), m.gid()) == (old.uid(), old.gid());
    (same || fchown(new, Some(old.uid()), Some(old.gid())).is_ok()) && take_over_list(new, target)
}

#[cfg(not(unix))]
fn take_over(_: &File, _: &Path, _: &std::fs::Metadata) -> bool {
    true
}

/// With the extended attributes, where the Finder keeps its tags.
#[cfg(target_os = "macos")]
fn take_over_list(new: &File, target: &Path) -> bool {
    use std::os::fd::AsRawFd;
    let Ok(old) = File::open(target) else { return false };
    // SAFETY: both files are open during the call, and no state is wanted back.
    unsafe { libc::fcopyfile(old.as_raw_fd(), new.as_raw_fd(), std::ptr::null_mut(), libc::COPYFILE_ACL | libc::COPYFILE_XATTR) == 0 }
}

/// A file with a list of its own is rare: it is written in place.
#[cfg(all(unix, not(target_os = "macos")))]
fn take_over_list(_: &File, target: &Path) -> bool {
    let Ok(path) = std::ffi::CString::new(target.as_os_str().as_encoded_bytes()) else { return false };
    // SAFETY: both texts end with a NUL, and nothing is written with a length of 0.
    unsafe { libc::getxattr(path.as_ptr(), c"system.posix_acl_access".as_ptr(), std::ptr::null_mut(), 0) < 0 }
}

fn write_local(path: &str, bytes: &[u8], expected: Expected) -> Result<FileStamp, String> {
    write_local_then(path, bytes, expected, || {})
}

/// `ready` runs when the new text is on the disk and only has to take its place.
fn write_local_then(path: &str, bytes: &[u8], expected: Expected, ready: impl FnOnce()) -> Result<FileStamp, String> {
    let expanded = util::expand_tilde(path);
    // Write through a symlink instead of replacing the link itself.
    let target: PathBuf = match os::canonical(&expanded) {
        Ok(p) => p,
        Err(_) => match std::fs::symlink_metadata(&expanded) {
            Ok(m) if m.file_type().is_symlink() => {
                return Err(format!("cannot resolve link: {expanded}"))
            }
            _ => PathBuf::from(&expanded),
        },
    };
    let shown = target.text();
    let io = |e: std::io::Error| format!("{shown}: {e}");
    let old = std::fs::metadata(&target).ok();

    // Asked again right before the file is touched: writing the new text takes a while.
    let check = || {
        let same = !expected.is_set()
            || std::fs::metadata(&target).is_ok_and(|m| {
                expected.mtime_ms.is_none_or(|t| t == mtime_ms_of(&m))
                    && expected.size.is_none_or(|s| s == m.len())
            });
        if same { Ok(()) } else { Err(CHANGED.to_string()) }
    };
    check()?;

    match &old {
        None => {
            // A new file: nothing to lose, so no temp file. O_EXCL does not follow a link.
            let mut f = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&target)
                .map_err(io)?;
            if let Err(e) = f.write_all(bytes).and_then(|_| f.sync_all()) {
                let _ = std::fs::remove_file(&target);
                return Err(io(e));
            }
        }
        Some(m) => {
            if m.is_dir() {
                return Err(format!("{shown}: is a directory"));
            }
            if !m.is_file() {
                return Err(format!("{shown}: not a regular file"));
            }
            // Renaming a new file over it would silently replace a file the user may not change.
            if !os::may_write(&target) {
                return Err(format!("{shown}: the file is read-only"));
            }
            // A new inode would leave the other names with the old content.
            let fresh = if os::names(&target, m) > 1 {
                None
            } else {
                match create_sibling(&target, "tmp") {
                    Ok((f, tmp)) if take_over(&f, &target, m) => Some((f, tmp)),
                    Ok((_, tmp)) => {
                        drop_sibling(&tmp);
                        None
                    }
                    // A writable file in a folder that is not: no other way to save it.
                    Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => None,
                    Err(e) => return Err(io(e)),
                }
            };
            // An access list may allow to write and forbid to delete, and so to replace.
            let placed = |r: std::io::Result<()>| match r {
                Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => Ok(false),
                r => r.map(|_| true).map_err(io),
            };
            let replaced = if let Some((mut f, tmp)) = fresh {
                let written = f
                    .write_all(bytes)
                    .and_then(|_| f.set_permissions(m.permissions()))
                    .and_then(|_| f.sync_all());
                let done = placed(written).and_then(|written| {
                    ready();
                    check()?;
                    if written { placed(std::fs::rename(&tmp, &target)) } else { Ok(false) }
                });
                if !matches!(done, Ok(true)) {
                    drop_sibling(&tmp);
                }
                done?
            } else {
                ready();
                false
            };
            if !replaced {
                check()?;
                write_in_place(&target, |f| f.write_all(bytes)).map_err(io)?;
            }
        }
    }
    let meta = std::fs::metadata(&target).map_err(io)?;
    Ok(stamp_of(&meta))
}

/// Reads the new content on stdin. Order matters: resolve a link, compare the
/// stamp, upload to a temp file, count the bytes, compare again, and only then touch the target.
/// A cut-off upload ends `cat` normally, so the byte count is the only proof.
fn remote_write_script(path: &str, len: usize, expected: Expected) -> String {
    let opt = |v: Option<u64>| v.map(|n| n.to_string()).unwrap_or_default();
    format!(
        concat!(
            "p={path}; n={len}; em='{em}'; es='{es}'; {st}",
            "own() {{ stat -L -c %u:%g \"$1\" 2>/dev/null || stat -L -f %u:%g \"$1\"; }}; ",
            "changed() {{ echo CHANGED >&2; exit 3; }}; ",
            "if [ -L \"$p\" ]; then ",
            "r=$(readlink -f \"$p\" 2>/dev/null || realpath \"$p\" 2>/dev/null); ",
            "[ -n \"$r\" ] || {{ echo \"cannot resolve link: $p\" >&2; exit 1; }}; p=$r; fi; ",
            "[ -d \"$p\" ] && {{ echo \"is a directory: $p\" >&2; exit 1; }}; ",
            "cur=; if [ -e \"$p\" ]; then ",
            "[ -f \"$p\" ] || {{ echo \"not a regular file: $p\" >&2; exit 1; }}; ",
            "cur=$(st \"$p\"); fi; ",
            "set -- $cur; ",
            "if [ -n \"$em$es\" ]; then ",
            "[ -n \"$cur\" ] || changed; ",
            "[ -z \"$em\" ] || [ \"${{1%.000}}\" = \"$em\" ] || changed; ",
            "[ -z \"$es\" ] || [ \"$2\" = \"$es\" ] || changed; ",
            "fi; ",
            "if [ -e \"$p\" ] && [ ! -w \"$p\" ]; then ",
            "echo \"the file is read-only: $p\" >&2; exit 1; fi; ",
            // In place when the file has other hard links or an access list (the + of ls), when its
            // folder takes no new file, or when a new one could not be given its owner and group.
            // On a Mac an @ for attributes hides the +. They stay too, but for the one that nearly
            // every file there has.
            "inplace=0; t=; o=; [ \"${{3:-1}}\" -gt 1 ] 2>/dev/null && inplace=1; ",
            "[ -z \"$cur\" ] || case $(ls -ld \"$p\") in ??????????+*) inplace=1;; ??????????@*) ",
            "case $(ls -lde \"$p\" 2>/dev/null) in *\" 0: \"*) inplace=1;; esac; ",
            "xattr \"$p\" 2>/dev/null | grep -qvx com.apple.provenance && inplace=1;; esac; ",
            "[ \"$inplace\" = 1 ] || t=$(mktemp \"$p.XXXXXX\" 2>/dev/null) || inplace=1; ",
            "if [ -n \"$t\" ] && [ -n \"$cur\" ] && [ \"$(own \"$t\")\" != \"$(own \"$p\")\" ] ",
            "&& ! chown \"$(own \"$p\")\" \"$t\" 2>/dev/null; then rm -f \"$t\"; inplace=1; fi; ",
            "if [ \"$inplace\" = 1 ]; then ",
            "t=$(mktemp \"${{TMPDIR:-/tmp}}/tether.XXXXXX\") ",
            "|| {{ echo 'cannot create a temporary file' >&2; exit 1; }}; fi; ",
            // dash runs no EXIT trap when a signal kills it, and a dropped
            // connection brings HUP or PIPE: turn those into a plain exit.
            "trap 'rm -f \"$t\" ${{o:+\"$o\"}}' EXIT; trap 'exit 1' HUP PIPE TERM; ",
            "cat > \"$t\" || exit 1; ",
            "[ \"$(( $(wc -c < \"$t\") + 0 ))\" = \"$n\" ] ",
            "|| {{ rm -f \"$t\"; echo 'incomplete upload' >&2; exit 1; }}; ",
            // The old text is kept until the new one is in, for a disk that is full.
            "if [ \"$inplace\" = 1 ]; then if [ -e \"$p\" ]; then ",
            "o=$(mktemp \"${{TMPDIR:-/tmp}}/tether.XXXXXX\") && cat \"$p\" > \"$o\" ",
            "|| {{ echo 'no room to keep the old text meanwhile' >&2; exit 1; }}; fi; ",
            "else ",
            // mktemp creates 0600: carry the old mode over, or the umask's for a new file.
            "if [ -e \"$p\" ]; then ",
            // GNU and busybox stat take -c %a; BSD stat takes -f %Lp.
            "chmod \"$(stat -L -c %a \"$p\" 2>/dev/null || stat -L -f %Lp \"$p\")\" \"$t\" || exit 1; ",
            "else chmod \"$(printf '%o' $(( 0666 & ~0$(umask) )))\" \"$t\"; fi; ",
            "fi; ",
            "[ -z \"$em$es\" ] || [ \"$(st \"$p\")\" = \"$cur\" ] || changed; ",
            "if [ \"$inplace\" = 1 ]; then trap '' HUP PIPE TERM; ",
            "cat \"$t\" > \"$p\" || {{ [ -z \"$o\" ] || cat \"$o\" > \"$p\" ",
            "|| {{ echo \"the old text is in $o\" >&2; o=; }}; exit 1; }}; ",
            "else mv -f \"$t\" \"$p\" || exit 1; fi; ",
            "printf '@@TETHER\\n'; st \"$p\""
        ),
        path = rq(path),
        len = len,
        em = expected.mtime_ms.map(|ms| format!("{}.{:03}", ms / 1000, ms % 1000)).unwrap_or_default().trim_end_matches(".000"),
        es = opt(expected.size),
        st = ST_FN,
    )
}

/// Writes `text`, refusing with `CHANGED` when `expected` is set and the file on
/// disk has another stamp or is gone. Returns the stamp after the write.
pub fn fs_write_text_checked(
    machine: &str,
    path: &str,
    text: &str,
    expected: Expected,
) -> Result<FileStamp, String> {
    if let Some(r) = peer::ask(machine, "fs_write_text", json!({ "path": path, "text": text, "mtimeMs": expected.mtime_ms, "size": expected.size })) {
        return r;
    }
    if ssh::is_local(machine) {
        return write_local(path, text.as_bytes(), expected);
    }
    let script = remote_write_script(path, text.len(), expected);
    match ssh::run_remote(machine, &script, Some(text.as_bytes())) {
        Ok(out) => parse_st(&String::from_utf8_lossy(after_marker(&out)?)),
        Err(e) if is_changed_error(&e) => Err(CHANGED.to_string()),
        Err(e) => Err(e),
    }
}

/// Unconditional write (the shape the self test uses).
pub fn fs_write_text_impl(machine: &str, path: &str, text: &str) -> Result<(), String> {
    fs_write_text_checked(machine, path, text, Expected::default()).map(|_| ())
}

// ---------------------------------------------------------------- remote files on this Mac

/// The folder of the copies Tether can always make again.
pub fn cache_dir() -> PathBuf {
    dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("tether")
}

fn cache_root() -> PathBuf {
    cache_dir().join("files")
}

/// Deletes those copies, and nothing else: on Windows the app itself is installed in this folder.
pub fn delete_copies(dir: &Path) -> std::io::Result<()> {
    match std::fs::remove_dir_all(dir.join("files")) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    // Only when it is empty.
    let _ = std::fs::remove_dir(dir);
    Ok(())
}

/// A name of another machine as one that is only a name here. Windows would read a drive or more
/// folders in `C:` and `..\x`, and drops a dot or a space at the end. One that is changed gets a mark
/// made from the real name: `a?.png` must not take the place of `a_.png`.
fn plain_name(part: &str) -> String {
    let odd = |c: char| c.is_control() || r#"\:*?"<>|"#.contains(c);
    let mut name: String = part.chars().map(|c| if odd(c) { '_' } else { c }).collect();
    if name.ends_with(['.', ' ']) {
        name.pop();
        name.push('_');
    }
    if name != part {
        let mark: String = Sha256::digest(part.as_bytes()).iter().take(4).map(|b| format!("{b:02x}")).collect();
        // Before the ending, which says what kind of file it is.
        let at = name.rfind('.').unwrap_or(name.len());
        name.insert_str(at, &format!("-{mark}"));
    }
    name
}

/// Where the local copy of a remote file lives: `<root>/<machine>/<path>`.
fn cache_dest(root: &Path, machine: &str, path: &str) -> Result<PathBuf, String> {
    let mut host: String = machine
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '@') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if host.is_empty() || host.starts_with('.') {
        host.insert(0, '_');
    }
    let mut dest = root.join(host);
    let mut pushed = false;
    for part in path.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            continue;
        }
        dest.push(if part == "~" { "home".to_string() } else { plain_name(part) });
        pushed = true;
    }
    if pushed {
        Ok(dest)
    } else {
        Err(format!("{path}: not a file"))
    }
}

fn remote_probe_script(path: &str) -> String {
    format!(
        concat!(
            "p={}; {}",
            "[ -f \"$p\" ] || {{ echo \"not a file: $p\" >&2; exit 1; }}; ",
            "printf '@@TETHER\\n'; st \"$p\" || {{ echo \"cannot stat: $p\" >&2; exit 1; }}"
        ),
        rq(path),
        ST_FN
    )
}

fn probe_remote(machine: &str, path: &str) -> Result<FileStamp, String> {
    if peer::id_of(machine).is_some() {
        return ask_part(machine, path, 0, 0).map(|(stamp, _)| stamp);
    }
    let out = ssh::run_remote(machine, &remote_probe_script(path), None)?;
    parse_st(&String::from_utf8_lossy(after_marker(&out)?))
}

/// Exactly `size` bytes, then the end marker.
fn remote_cat_script(path: &str, size: u64) -> String {
    if size == 0 {
        // BSD head rejects a count of 0.
        return format!("[ -r {} ] && printf '@@TETHER-END'", rq(path));
    }
    format!("head -c {size} {} && printf '@@TETHER-END'", rq(path))
}

fn idle_timeout() -> Duration {
    std::env::var("TETHER_SSH_TIMEOUT_MS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|ms| *ms > 0)
        .map(Duration::from_millis)
        .unwrap_or(Duration::from_secs(60))
}

fn read_tail(path: &Path, n: u64) -> std::io::Result<Vec<u8>> {
    let mut f = File::open(path)?;
    let len = f.metadata()?.len();
    f.seek(SeekFrom::Start(len.saturating_sub(n)))?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf)?;
    Ok(buf)
}

/// `ssh <host> sh -c '<cat script>'`, built like `ssh::run_remote` builds its calls.
fn remote_cat_command(machine: &str, path: &str, size: u64) -> Result<Command, String> {
    let host = ssh::valid_host(machine)?;
    let args = ssh::ssh_args(host, false);
    let mut cmd = Command::new("ssh");
    os::quiet(&mut cmd);
    cmd.env_clear().envs(util::base_env());
    // After a `--` in front of the host, ssh takes a second one as part of the command.
    let terminated = args.iter().any(|a| a == "--");
    cmd.args(args);
    if !terminated {
        cmd.arg("--");
    }
    cmd.arg("sh")
        .arg("-c")
        .arg(ssh::sh_quote(&remote_cat_script(path, size)));
    Ok(cmd)
}

/// Runs `cmd`, which prints `size` bytes and the end marker, with its stdout
/// pointed at `out` (an open, empty file at `out_path`): the content goes from
/// ssh straight to the disk and never enters this process. The deadline is on
/// progress, not on the whole transfer.
fn stream_to_file(
    mut cmd: Command,
    host: &str,
    path: &str,
    size: u64,
    out: File,
    out_path: &Path,
    idle: Duration,
) -> Result<(), String> {
    let (err_file, err_path) =
        create_sibling(out_path, "err").map_err(|e| format!("{}: {e}", out_path.display()))?;
    let result = (|| {
        cmd.stdin(Stdio::null())
            .stdout(Stdio::from(out))
            .stderr(Stdio::from(err_file));
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("ssh {host}: cannot start process: {e}"))?;

        let mut seen = 0u64;
        let mut last_progress = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(st)) => break st,
                Ok(None) => {
                    let len = std::fs::metadata(out_path).map(|m| m.len()).unwrap_or(0);
                    if len != seen {
                        seen = len;
                        last_progress = Instant::now();
                    } else if last_progress.elapsed() >= idle {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(format!("ssh {host}: the download stalled"));
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("ssh {host}: wait failed: {e}"));
                }
            }
        };
        if !status.success() {
            let msg = read_tail(&err_path, 4096)
                .map(|b| String::from_utf8_lossy(&b).trim().to_string())
                .unwrap_or_default();
            return Err(if msg.is_empty() {
                format!("ssh {host}: download failed")
            } else {
                msg
            });
        }

        let io = |e: std::io::Error| format!("{}: {e}", out_path.display());
        let incomplete =
            || format!("{path}: incomplete download (the connection dropped or the file changed)");
        let marker = END_MARKER.len() as u64;
        let len = std::fs::metadata(out_path).map_err(io)?.len();
        if len < marker || read_tail(out_path, marker).map_err(io)? != END_MARKER {
            return Err(incomplete());
        }
        let body = len - marker;
        if body < size {
            return Err(incomplete());
        }
        let f = OpenOptions::new().write(true).open(out_path).map_err(io)?;
        f.set_len(body).map_err(io)?;
        if body > size {
            // The remote shell's start-up files printed something first: keep the last `size` bytes.
            let mut src = File::open(out_path).map_err(io)?;
            src.seek(SeekFrom::Start(body - size)).map_err(io)?;
            let (mut clean, clean_path) = create_sibling(out_path, "tmp").map_err(io)?;
            let copied = std::io::copy(&mut src, &mut clean)
                .and_then(|_| std::fs::rename(&clean_path, out_path));
            if let Err(e) = copied {
                let _ = std::fs::remove_file(&clean_path);
                return Err(io(e));
            }
        }
        Ok(())
    })();
    let _ = std::fs::remove_file(&err_path);
    result
}

/// Downloads to a temp file beside `dest`, then renames: a reader never sees
/// half a file. `download` fills the open temp file it is given.
fn fetch_with(
    dest: &Path,
    remote: FileStamp,
    mode: u32,
    download: impl FnOnce(File, &Path) -> Result<(), String>,
) -> Result<(), String> {
    let at = |e: std::io::Error| format!("{}: {e}", dest.display());
    if let Some(parent) = dest.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let (file, tmp) = create_sibling(dest, "part").map_err(at)?;
    let done = download(file, &tmp).and_then(|_| {
        let f = OpenOptions::new().write(true).open(&tmp).map_err(at)?;
        // The remote mtime on the local copy makes "is the copy current" an exact comparison.
        f.set_modified(UNIX_EPOCH + Duration::from_millis(remote.mtime_ms))
            .and_then(|_| os::set_mode(&f, mode))
            .and_then(|_| f.sync_all())
            .and_then(|_| std::fs::rename(&tmp, dest))
            .map_err(at)
    });
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}

/// One piece of a regular file, with the stamp of the file it was read from.
pub fn read_part(path: &str, offset: u64, len: u64) -> Result<(FileStamp, Vec<u8>), String> {
    let p = util::expand_tilde(path);
    let at = |e: std::io::Error| format!("{p}: {e}");
    if !std::fs::metadata(&p).map_err(at)?.is_file() {
        return Err(format!("not a file: {p}"));
    }
    let mut file = File::open(&p).map_err(at)?;
    let stamp = stamp_of(&file.metadata().map_err(at)?);
    file.seek(SeekFrom::Start(offset)).map_err(at)?;
    let mut bytes = Vec::new();
    file.take(len.min(PART_BYTES)).read_to_end(&mut bytes).map_err(at)?;
    Ok((stamp, bytes))
}

fn ask_part(machine: &str, path: &str, offset: u64, len: u64) -> Result<(FileStamp, Vec<u8>), String> {
    let params = json!({ "path": path, "offset": offset, "len": len });
    let (stamp, text): (FileStamp, String) = peer::ask(machine, "fs_read_part", params).ok_or_else(bad_reply)??;
    let bytes = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, text).map_err(|_| bad_reply())?;
    Ok((stamp, bytes))
}

/// Every piece must come from the file as `remote` describes it, so that a file that
/// changes on the way is an error and never a mix of two versions.
fn fetch_parts(machine: &str, path: &str, remote: FileStamp, mut out: File) -> Result<(), String> {
    let mut done = 0;
    while done < remote.size {
        let (stamp, bytes) = ask_part(machine, path, done, PART_BYTES)?;
        if stamp != remote || bytes.is_empty() {
            return Err(format!("{path}: the file changed during the download"));
        }
        out.write_all(&bytes).map_err(|e| e.to_string())?;
        done += bytes.len() as u64;
    }
    Ok(())
}

fn fetch_remote(
    machine: &str,
    path: &str,
    remote: FileStamp,
    dest: &Path,
    mode: u32,
) -> Result<(), String> {
    if peer::id_of(machine).is_some() {
        return fetch_with(dest, remote, mode, |file, _| fetch_parts(machine, path, remote, file));
    }
    let cmd = remote_cat_command(machine, path, remote.size)?;
    // The stream is an ssh channel like any other call to the host.
    let _slot = ssh::host_slot(machine)?;
    fetch_with(dest, remote, mode, |file, tmp| {
        stream_to_file(
            cmd,
            machine.trim(),
            path,
            remote.size,
            file,
            tmp,
            idle_timeout(),
        )
    })
}

fn too_large(size: u64, cap: u64) -> String {
    let mb = |b: u64| format!("{:.1}", b as f64 / (1024.0 * 1024.0));
    format!(
        "file is too large to open ({} MB, limit {} MB)",
        mb(size),
        mb(cap)
    )
}

/// Where a file can be read on this machine. `old`: the machine it is from did not answer, and this is
/// the copy fetched last, of the state that was written then.
#[derive(Debug, PartialEq, serde::Serialize)]
pub struct LocalFile {
    pub path: String,
    pub old: Option<u64>,
}

/// The cached copy at `dest`, downloaded only when it is not the file `probe`
/// describes. One probe per call; one fetch per change of the remote file.
fn local_copy_with(
    dest: &Path,
    max_bytes: Option<u64>,
    probe: impl FnOnce() -> Result<FileStamp, String>,
    fetch: impl FnOnce(FileStamp) -> Result<(), String>,
) -> Result<LocalFile, String> {
    let cap = max_bytes
        .filter(|m| *m > 0)
        .map_or(MAX_DOWNLOAD_BYTES, |m| m.min(MAX_DOWNLOAD_BYTES));
    let cached = std::fs::metadata(dest).ok().filter(|m| m.is_file());
    let remote = match probe() {
        Ok(st) => st,
        // The host said the file is gone: the copy is no longer a copy of anything.
        Err(e) if e.contains("not a file: ") => {
            let _ = std::fs::remove_file(dest);
            return Err(e);
        }
        // The host cannot be reached: an older copy is better than nothing.
        Err(e) => {
            return match cached {
                Some(m) if m.len() <= cap => Ok(LocalFile { path: dest.text(), old: Some(mtime_ms_of(&m)) }),
                _ => Err(e),
            }
        }
    };
    if remote.size > cap {
        return Err(too_large(remote.size, cap));
    }
    let current = cached.is_some_and(|m| {
        m.len() == remote.size && mtime_ms_of(&m) / 1000 == remote.mtime_ms / 1000
    });
    if !current {
        fetch(remote)?;
    }
    Ok(LocalFile { path: dest.text(), old: None })
}

/// A path on this Mac for the file: the file itself when local, otherwise a cached
/// copy that is downloaded only when the remote size or mtime differs from it.
/// A remote file over `max_bytes` (300 MB when not given) is refused, not fetched.
pub fn fs_local_path_max(
    machine: &str,
    path: &str,
    max_bytes: Option<u64>,
) -> Result<String, String> {
    local_file(machine, path, max_bytes).map(|f| f.path)
}

fn local_file(machine: &str, path: &str, max_bytes: Option<u64>) -> Result<LocalFile, String> {
    if ssh::is_local(machine) {
        let p = util::expand_tilde(path);
        // `max_bytes` bounds a download; a local file costs nothing to point at.
        return if Path::new(&p).exists() {
            Ok(LocalFile { path: p, old: None })
        } else {
            Err(format!("{p}: no such file"))
        };
    }
    prune_file_cache();
    let dest = cache_dest(&cache_root(), machine, path)?;
    local_copy_with(
        &dest,
        max_bytes,
        || probe_remote(machine, path),
        |remote| fetch_remote(machine, path, remote, &dest, 0o600),
    )
}

pub fn fs_local_path_impl(machine: &str, path: &str) -> Result<String, String> {
    fs_local_path_max(machine, path, None)
}

/// Copies a file of `machine` to `dest` on this Mac, replacing `dest` only once
/// the whole file has arrived.
pub fn fs_download_impl(machine: &str, path: &str, dest: &str) -> Result<(), String> {
    let dest_s = util::expand_tilde(dest);
    if dest_s.trim().is_empty() {
        return Err("no destination path".to_string());
    }
    let dest = PathBuf::from(&dest_s);
    if dest.is_dir() {
        return Err(format!("{dest_s}: is a directory"));
    }
    if ssh::is_local(machine) {
        let src = util::expand_tilde(path);
        let meta = std::fs::metadata(&src).map_err(|e| format!("{src}: {e}"))?;
        if !meta.is_file() {
            return Err(format!("{src}: not a regular file"));
        }
        let at = |e: std::io::Error| format!("{dest_s}: {e}");
        let (mut out, tmp) = create_sibling(&dest, "part").map_err(at)?;
        let done = File::open(&src)
            .and_then(|mut f| std::io::copy(&mut f, &mut out))
            .and_then(|_| os::set_mode(&out, 0o644))
            .and_then(|_| out.sync_all())
            .and_then(|_| std::fs::rename(&tmp, &dest));
        if let Err(e) = done {
            let _ = std::fs::remove_file(&tmp);
            return Err(at(e));
        }
        return Ok(());
    }
    let remote = probe_remote(machine, path)?;
    fetch_remote(machine, path, remote, &dest, 0o644)
}

// ---------------------------------------------------------------- cache pruning

/// Removes cached copies older than `max_age`, then the oldest ones until the
/// folder holds at most `max_total` bytes, then the folders left empty.
fn prune_dir(root: &Path, max_age: Duration, max_total: u64) {
    fn walk(dir: &Path, files: &mut Vec<(PathBuf, SystemTime, u64)>) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for item in rd.flatten() {
            let path = item.path();
            // Not followed: a link in the cache is never a reason to look elsewhere.
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.is_dir() {
                walk(&path, files);
                // Fails, as intended, unless the folder is empty by now.
                let _ = std::fs::remove_dir(&path);
            } else {
                // The mtime is the remote file's; the download time is the birth time.
                let at = meta
                    .created()
                    .or_else(|_| meta.modified())
                    .unwrap_or(UNIX_EPOCH);
                files.push((path, at, meta.len()));
            }
        }
    }

    let now = SystemTime::now();
    let older = |at: &SystemTime, age: Duration| now.duration_since(*at).is_ok_and(|a| a > age);
    let mut files = Vec::new();
    walk(root, &mut files);
    files.sort_by_key(|f| f.1);
    let mut total: u64 = files.iter().map(|f| f.2).sum();
    for (path, at, len) in &files {
        // A leftover of a download that a crash or a quit interrupted.
        let name = path.file_name().map(|n| n.text());
        let leftover = name.is_some_and(|n| {
            n.contains(".tether-") && [".part", ".err", ".tmp"].iter().any(|ext| n.ends_with(ext))
        }) && older(at, Duration::from_secs(3600));
        if (leftover || older(at, max_age) || total > max_total)
            && std::fs::remove_file(path).is_ok()
        {
            total = total.saturating_sub(*len);
        }
    }
    // Again, for the folders the deletions emptied.
    walk(root, &mut Vec::new());
}

/// Trims the folder of cached remote files, once per app run. Safe to call from
/// start-up; every remote open calls it too, so it runs even if start-up does not.
pub fn prune_file_cache() {
    static ONCE: Once = Once::new();
    // Not on a thread of its own: removing an empty folder must not race a download creating it.
    ONCE.call_once(|| prune_dir(&cache_root(), CACHE_MAX_AGE, CACHE_MAX_BYTES));
}

// ---------------------------------------------------------------- commands

/// File and ssh work blocks; it must not sit on an async worker.
async fn blocking<T, F>(f: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| format!("background task failed: {e}"))?
}

/// A whole number that crossed the IPC boundary as a JS number.
fn js_u64(v: Option<f64>) -> Option<u64> {
    v.filter(|n| n.is_finite() && *n >= 0.0)
        .map(|n| n.round() as u64)
}

#[cfg_attr(feature = "gui", tauri::command)]
pub async fn fs_home(machine: String) -> Result<String, String> {
    blocking(move || fs_home_impl(&machine)).await
}

#[cfg_attr(feature = "gui", tauri::command)]
pub async fn fs_list(
    machine: String,
    path: String,
    limit: Option<f64>,
) -> Result<Vec<DirEntry>, String> {
    blocking(move || fs_list_limited(&machine, &path, js_u64(limit).map(|l| l as usize))).await
}

#[cfg_attr(feature = "gui", tauri::command)]
pub async fn fs_stat(machine: String, path: String) -> Result<FileStat, String> {
    blocking(move || fs_stat_impl(&machine, &path)).await
}

#[cfg_attr(feature = "gui", tauri::command)]
pub async fn fs_read_text(
    machine: String,
    path: String,
    max_bytes: Option<f64>,
) -> Result<TextFile, String> {
    blocking(move || fs_read_text_impl(&machine, &path, js_u64(max_bytes))).await
}

#[cfg_attr(feature = "gui", tauri::command)]
pub async fn fs_write_text(
    machine: String,
    path: String,
    text: String,
    expected_mtime_ms: Option<f64>,
    expected_size: Option<f64>,
) -> Result<FileStamp, String> {
    let expected = Expected {
        mtime_ms: js_u64(expected_mtime_ms),
        size: js_u64(expected_size),
    };
    blocking(move || fs_write_text_checked(&machine, &path, &text, expected)).await
}

#[cfg_attr(feature = "gui", tauri::command)]
pub async fn fs_local_path(
    machine: String,
    path: String,
    max_bytes: Option<f64>,
) -> Result<LocalFile, String> {
    blocking(move || local_file(&machine, &path, js_u64(max_bytes))).await
}

#[cfg_attr(feature = "gui", tauri::command)]
pub async fn fs_download(machine: String, path: String, dest: String) -> Result<(), String> {
    blocking(move || fs_download_impl(&machine, &path, &dest)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use std::cell::Cell;

    /// A scratch folder that is removed when the test ends.
    struct Tmp(PathBuf);

    impl Tmp {
        fn new(name: &str) -> Tmp {
            let dir =
                std::env::temp_dir().join(format!("tether-fstest-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            // The real path: /var is a link on macOS and the tests compare paths.
            Tmp(os::canonical(&dir).unwrap())
        }
        fn path(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
        fn s(&self, name: &str) -> String {
            self.path(name).text()
        }
        fn put(&self, name: &str, bytes: &[u8]) -> String {
            std::fs::write(self.path(name), bytes).unwrap();
            self.s(name)
        }
        fn names(&self) -> Vec<String> {
            let mut v: Vec<String> = std::fs::read_dir(&self.0)
                .unwrap()
                .flatten()
                .map(|e| e.file_name().text())
                .collect();
            v.sort();
            v
        }
    }

    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[cfg(unix)]
    /// The shells a remote `sh` is likely to be: bash in sh mode and dash.
    fn shells() -> Vec<&'static str> {
        ["/bin/sh", "/bin/dash"]
            .into_iter()
            .filter(|s| Path::new(s).exists())
            .collect()
    }

    #[cfg(unix)]
    /// Runs a remote script here, the way sshd would: `sh -c <script>` with stdin.
    fn run(shell: &str, script: &str, stdin: &[u8]) -> (i32, Vec<u8>, String) {
        let mut child = Command::new(shell)
            .arg("-c")
            .arg(script)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut si = child.stdin.take().unwrap();
        // The script may exit without reading (a refused write): a broken pipe is fine.
        let _ = si.write_all(stdin);
        drop(si);
        let out = child.wait_with_output().unwrap();
        (
            out.status.code().unwrap_or(-1),
            out.stdout,
            String::from_utf8_lossy(&out.stderr).to_string(),
        )
    }

    #[cfg(unix)]
    fn mode_of(path: &str) -> u32 {
        std::fs::metadata(path).unwrap().permissions().mode() & 0o7777
    }

    #[cfg(unix)]
    fn set_mode(path: &str, mode: u32) {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    fn set_mtime(path: &str, secs: u64) {
        let f = OpenOptions::new().write(true).open(path).unwrap();
        f.set_modified(UNIX_EPOCH + Duration::from_secs(secs))
            .unwrap();
    }

    fn expect(st: FileStamp) -> Expected {
        Expected {
            mtime_ms: Some(st.mtime_ms),
            size: Some(st.size),
        }
    }

    #[cfg(unix)]
    fn remote_stamp(shell: &str, path: &str) -> FileStamp {
        let (code, out, err) = run(shell, &remote_stat_script(path), b"");
        assert_eq!(code, 0, "{err}");
        parse_st(&String::from_utf8_lossy(after_marker(&out).unwrap())).unwrap()
    }

    // ------------------------------------------------------------ pure helpers

    #[test]
    fn decode_keeps_utf8_and_flags_everything_else() {
        assert_eq!(
            decode_text("blåbær ✓".as_bytes().to_vec(), false),
            ("blåbær ✓".to_string(), false)
        );
        // Latin-1 "æøå".
        let (text, lossy) = decode_text(vec![b'a', 0xE6, 0xF8, 0xE5], false);
        assert!(lossy);
        assert_eq!(text, "a\u{FFFD}\u{FFFD}\u{FFFD}");
        // "å" is C3 A5: cut after C3 by the size limit.
        assert_eq!(
            decode_text(vec![b'a', 0xC3], true),
            ("a".to_string(), false)
        );
        // The same bytes as a whole file are a broken file.
        assert!(decode_text(vec![b'a', 0xC3], false).1);
        // A bad byte in the middle is not excused by the cut.
        assert!(decode_text(vec![0xE6, b'a', 0xC3], true).1);
    }

    #[test]
    fn marker_is_found_only_at_the_start_of_a_line() {
        assert_eq!(after_marker(b"@@TETHER\nx").unwrap(), b"x");
        assert_eq!(
            after_marker(b"motd\nmore\n@@TETHER\n12 3\n").unwrap(),
            b"12 3\n"
        );
        assert_eq!(
            after_marker(b"say @@TETHER\nno\n@@TETHER\nyes").unwrap(),
            b"yes"
        );
        assert!(after_marker(b"12 3\n").is_err());
        assert!(after_marker(b"").is_err());
    }

    #[test]
    fn st_lines_parse() {
        assert_eq!(
            parse_st("1700000000 42 1\n").unwrap(),
            FileStamp {
                mtime_ms: 1_700_000_000_000,
                size: 42
            }
        );
        assert_eq!(parse_st("1700000000.042 42 1\n").unwrap().mtime_ms, 1_700_000_000_042);
        assert!(parse_st("").is_err());
        assert!(parse_st("x 1").is_err());
        assert!(is_changed_error("CHANGED"));
        assert!(is_changed_error(
            "Warning: Permanently added host\nCHANGED\n"
        ));
        assert!(!is_changed_error("the file CHANGED.txt is read-only"));
    }

    #[test]
    fn cache_paths_stay_inside_the_cache() {
        let root = Path::new("/c");
        assert_eq!(
            cache_dest(root, "vm", "/srv/a b/x.png").unwrap(),
            Path::new("/c/vm/srv/a b/x.png")
        );
        assert_eq!(
            cache_dest(root, "vm", "~/x.png").unwrap(),
            Path::new("/c/vm/home/x.png")
        );
        assert_eq!(
            cache_dest(root, "vm", "/a/../../x").unwrap(),
            Path::new("/c/vm/a/x")
        );
        assert_eq!(
            cache_dest(root, "../up", "/x").unwrap(),
            Path::new("/c/_.._up/x")
        );
        assert_eq!(
            cache_dest(root, "user@host:22", "/x").unwrap(),
            Path::new("/c/user@host_22/x")
        );
        assert!(cache_dest(root, "vm", "/").is_err());
        // Names that are more than a name on Windows.
        for (path, want) in [
            ("C:/Users/x.png", "/c/vm/C_-82179da1/Users/x.png"),
            (r"/srv/..\..\x.png", "/c/vm/srv/.._.._x-9b1474d8.png"),
            (r"/srv/\Users\x.png", "/c/vm/srv/_Users_x-5edb5ad5.png"),
            ("/srv/.. /x.png", "/c/vm/srv/.-bafb5fcb._/x.png"),
        ] {
            assert_eq!(cache_dest(root, "vm", path).unwrap(), Path::new(want), "{path}");
        }
        // Two files there are two files here.
        let names = ["a?.png", "a*.png", "a_.png", "a ", "a.", "a_"];
        let here: std::collections::HashSet<_> = names.iter().map(|n| cache_dest(root, "vm", n).unwrap()).collect();
        assert_eq!(here.len(), names.len(), "{here:?}");
    }

    // ------------------------------------------------------------ local read and write

    #[test]
    fn local_round_trip_keeps_the_bytes() {
        let t = Tmp::new("roundtrip");
        for (name, body) in [
            ("utf8.txt", "linje én: æøå ✓\nlinje to\n".as_bytes()),
            ("crlf.txt", b"one\r\ntwo\r\n\r\nthree\r\n"),
            ("no-newline.txt", b"no newline at the end"),
            ("empty.txt", b""),
        ] {
            let p = t.put(name, body);
            let read = fs_read_text_impl("local", &p, None).unwrap();
            assert!(!read.lossy && !read.truncated, "{name}");
            assert_eq!(read.size, body.len() as u64, "{name}");
            let stamp = FileStamp {
                mtime_ms: read.mtime_ms,
                size: read.size,
            };
            let after = fs_write_text_checked("local", &p, &read.text, expect(stamp)).unwrap();
            assert_eq!(std::fs::read(&p).unwrap(), body, "{name}");
            assert_eq!(after.size, body.len() as u64, "{name}");
        }
        assert_eq!(t.names().len(), 4, "no temp file left: {:?}", t.names());
    }

    #[test]
    fn latin1_is_lossy_and_a_cut_character_is_not() {
        let t = Tmp::new("lossy");
        let latin1 = t.put("excel.csv", b"navn;by\nK\xE5re;Troms\xF8\n");
        let read = fs_read_text_impl("local", &latin1, None).unwrap();
        assert!(read.lossy);
        assert!(read.text.contains('\u{FFFD}'));

        let utf8 = t.put("cut.txt", "aå".as_bytes());
        let read = fs_read_text_impl("local", &utf8, Some(2)).unwrap();
        assert!(!read.lossy && read.truncated);
        assert_eq!(read.text, "a");
        assert_eq!(read.size, 3);
    }

    /// The checks `--selftest` makes, so a change here fails before the app is run.
    #[cfg(unix)]
    #[test]
    fn the_self_test_shape_holds() {
        let t = Tmp::new("selftest");
        let p = t.s("selftest.txt");
        let body = "tether selftest\nlinje to: æøå ✓\n";
        assert_eq!(fs_write_text_impl("local", &p, body), Ok(()));
        let read = fs_read_text_impl("local", &p, None).unwrap();
        assert!(read.text == body && !read.truncated && read.size == body.len() as u64);
        let cut = fs_read_text_impl("local", &p, Some(6)).unwrap();
        assert!(cut.truncated && cut.text == "tether" && !cut.lossy);
        assert_eq!(fs_local_path_impl("local", &p).unwrap(), p);
        assert_eq!(
            fs_read_text_impl("local", "/bin/ls", None).unwrap_err(),
            "BINARY"
        );
        assert_eq!(fs_home_impl("local").unwrap(), util::home());
    }

    #[test]
    fn local_stale_write_is_refused() {
        let t = Tmp::new("stale");
        let p = t.put("a.txt", b"first\n");
        let read = fs_read_text_impl("local", &p, None).unwrap();
        let old = FileStamp {
            mtime_ms: read.mtime_ms,
            size: read.size,
        };

        // Someone else writes: another size.
        std::fs::write(&p, b"written by claude\n").unwrap();
        assert_eq!(
            fs_write_text_checked("local", &p, "mine\n", expect(old)).unwrap_err(),
            CHANGED
        );
        assert_eq!(std::fs::read(&p).unwrap(), b"written by claude\n");

        // Same size, another time.
        std::fs::write(&p, b"FIRST\n").unwrap();
        set_mtime(&p, 1_600_000_000);
        assert_eq!(
            fs_write_text_checked("local", &p, "mine\n", expect(old)).unwrap_err(),
            CHANGED
        );
        assert_eq!(std::fs::read(&p).unwrap(), b"FIRST\n");

        // The stamp a write returns is the one the next write needs.
        let now = fs_stat_impl("local", &p).unwrap();
        assert!(now.exists);
        let s1 = fs_write_text_checked(
            "local",
            &p,
            "second\n",
            expect(FileStamp {
                mtime_ms: now.mtime_ms,
                size: now.size,
            }),
        )
        .unwrap();
        let s2 = fs_write_text_checked("local", &p, "third\n", expect(s1)).unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"third\n");
        assert_eq!(s2.size, 6);

        // A deleted target counts as changed, and is not created again.
        std::fs::remove_file(&p).unwrap();
        assert_eq!(
            fs_write_text_checked("local", &p, "mine\n", expect(s2)).unwrap_err(),
            CHANGED
        );
        assert!(!Path::new(&p).exists());
        assert!(!fs_stat_impl("local", &p).unwrap().exists);

        // Without a stamp the write is unconditional (the self test's shape).
        fs_write_text_impl("local", &p, "new\n").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"new\n");
        assert_eq!(t.names(), vec!["a.txt"]);
    }

    #[test]
    fn a_change_while_the_new_text_is_written_is_not_replaced() {
        let t = Tmp::new("meanwhile");
        let p = t.put("a.txt", b"first\n");
        std::fs::hard_link(t.put("b.txt", b"first\n"), t.path("c.txt")).unwrap();
        for p in [p, t.s("b.txt")] {
            let now = stamp_of(&std::fs::metadata(&p).unwrap());
            let meanwhile = || std::fs::write(&p, b"written by claude\n").unwrap();
            assert_eq!(write_local_then(&p, b"mine\n", expect(now), meanwhile).unwrap_err(), CHANGED);
            assert_eq!(std::fs::read(&p).unwrap(), b"written by claude\n");
        }
        assert_eq!(t.names(), vec!["a.txt", "b.txt", "c.txt"]);
    }

    #[test]
    fn a_write_in_place_that_fails_leaves_the_old_text() {
        let t = Tmp::new("inplace");
        for (old, new) in [("the old text\n", "new"), ("old", "a new and longer text\n")] {
            let p = t.path("f.txt");
            std::fs::write(&p, old).unwrap();
            let full = |f: &mut File| -> std::io::Result<()> {
                f.write_all(new.as_bytes())?;
                Err(std::io::Error::other("No space left on device"))
            };
            assert!(write_in_place(&p, full).is_err());
            assert_eq!(std::fs::read_to_string(&p).unwrap(), old);
            write_in_place(&p, |f| f.write_all(new.as_bytes())).unwrap();
            assert_eq!(std::fs::read_to_string(&p).unwrap(), new);
        }
    }

    /// Gives the file a group of the user that a new file there would not have, if there is one.
    #[cfg(unix)]
    fn other_group(path: &str) -> Option<u32> {
        let now = std::fs::metadata(path).unwrap().gid();
        let out = Command::new("id").arg("-G").output().unwrap();
        let gid = String::from_utf8_lossy(&out.stdout).split_whitespace().filter_map(|g| g.parse().ok()).find(|g| *g != now);
        if gid.is_none() {
            eprintln!("skip: this user is in one group only");
        }
        gid.filter(|g| std::os::unix::fs::chown(path, None, Some(*g)).is_ok())
    }

    #[cfg(unix)]
    #[test]
    fn a_save_keeps_the_group() {
        let t = Tmp::new("group");
        let p = t.put("app.env", b"old\n");
        let Some(gid) = other_group(&p) else { return };
        set_mode(&p, 0o640);
        fs_write_text_impl("local", &p, "new\n").unwrap();
        assert_eq!((std::fs::metadata(&p).unwrap().gid(), mode_of(&p)), (gid, 0o640));
        for shell in shells() {
            for (prefix, text) in [("", "far\n"), ("chown() { return 1; }; ", "in place\n")] {
                let before = std::fs::metadata(&p).unwrap().ino();
                let script = remote_write_script(&p, text.len(), Expected::default());
                let (code, _, err) = run(shell, &format!("{prefix}{script}"), text.as_bytes());
                assert_eq!(code, 0, "{shell}: {err}");
                assert_eq!(std::fs::read_to_string(&p).unwrap(), text, "{shell}");
                let m = std::fs::metadata(&p).unwrap();
                assert_eq!((m.gid(), mode_of(&p)), (gid, 0o640), "{shell}");
                assert_eq!(m.ino() == before, !prefix.is_empty(), "{shell}");
            }
        }
        assert_eq!(t.names(), vec!["app.env"]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_save_keeps_the_access_list_and_the_tags() {
        let t = Tmp::new("list-of-its-own");
        let p = t.put("a.txt", b"old\n");
        let ask = |bin: &str, args: &[&str]| String::from_utf8(Command::new(bin).args(args).arg(&p).output().unwrap().stdout).unwrap();
        ask("/bin/chmod", &["+a", "everyone allow execute"]);
        ask("/usr/bin/xattr", &["-w", "org.example.tag", "red"]);
        let kept = |how: &str| {
            assert!(ask("/bin/ls", &["-le"]).contains("everyone allow execute"), "{how}");
            assert_eq!(ask("/usr/bin/xattr", &["-p", "org.example.tag"]).trim(), "red", "{how}");
        };
        kept("before");
        fs_write_text_impl("local", &p, "new\n").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"new\n");
        kept("after");
        for shell in shells() {
            let (code, _, err) = run(shell, &remote_write_script(&p, 4, Expected::default()), b"far\n");
            assert_eq!((code, std::fs::read(&p).unwrap().as_slice()), (0, &b"far\n"[..]), "{shell}: {err}");
            kept(shell);
            // Each of the two alone.
            for (bin, off, on) in [("/bin/chmod", vec!["-N"], vec!["+a", "everyone allow execute"]), ("/usr/bin/xattr", vec!["-d", "org.example.tag"], vec!["-w", "org.example.tag", "red"])] {
                ask(bin, &off);
                let before = (ask("/bin/ls", &["-le"]).contains("everyone"), ask("/usr/bin/xattr", &[]).contains("example"));
                assert_ne!(before.0, before.1, "{shell}");
                let (code, _, err) = run(shell, &remote_write_script(&p, 4, Expected::default()), b"one\n");
                assert_eq!(code, 0, "{shell}: {err}");
                assert_eq!((ask("/bin/ls", &["-le"]).contains("everyone"), ask("/usr/bin/xattr", &[]).contains("example")), before, "{shell}");
                ask(bin, &on);
            }
        }
        ask("/bin/chmod", &["-N"]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_file_that_must_not_be_deleted_is_saved_and_leaves_no_copy() {
        let t = Tmp::new("not-deleted");
        let p = t.put("a.txt", b"old\n");
        let chmod = |what: &[&str], on: &str| assert!(Command::new("/bin/chmod").args(what).arg(on).status().unwrap().success());
        chmod(&["+a", "everyone deny delete"], &p);
        let saved = fs_write_text_impl("local", &p, "new\n");
        let list = String::from_utf8(Command::new("/bin/ls").args(["-le", &p]).output().unwrap().stdout).unwrap();
        chmod(&["-N"], &p);
        // The folder gives each new file such a list.
        chmod(&["+a", "everyone deny delete,file_inherit"], &t.0.text());
        let inherits = fs_write_text_impl("local", &p, "newer\n");
        chmod(&["-N"], &t.0.text());
        let names = t.names();
        for n in &names {
            chmod(&["-N"], &t.s(n));
        }
        saved.unwrap();
        inherits.unwrap();
        assert!(list.contains("deny delete"), "{list}");
        assert_eq!((names, std::fs::read(&p).unwrap()), (vec!["a.txt".to_string()], b"newer\n".to_vec()));
    }

    #[cfg(unix)]
    #[test]
    fn local_write_does_not_follow_a_planted_temp_link() {
        let t = Tmp::new("planted");
        let victim = t.put("victim", b"keep me\n");
        let p = t.put("setup.sh", b"old\n");
        set_mode(&p, 0o755);
        // The old fixed name, and the names the next writes could pick.
        std::os::unix::fs::symlink(&victim, format!("{p}.tether-tmp")).unwrap();
        let next = TMP_COUNTER.load(Ordering::SeqCst);
        let pid = std::process::id();
        for n in next..next + 4 {
            std::os::unix::fs::symlink(&victim, format!("{p}.tether-{pid}-{n}.tmp")).unwrap();
        }
        fs_write_text_impl("local", &p, "new\n").unwrap();
        assert_eq!(std::fs::read(&victim).unwrap(), b"keep me\n");
        assert_eq!(mode_of(&victim), 0o644);
        assert_eq!(std::fs::read(&p).unwrap(), b"new\n");
        assert!(!std::fs::symlink_metadata(&p)
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(mode_of(&p), 0o755, "the exec bit survives a save");
    }

    #[cfg(unix)]
    #[test]
    fn local_write_keeps_links_in_step() {
        let t = Tmp::new("links");
        // Hard link: both names must see the new text.
        let a = t.put("a.jsonl", b"old\n");
        let b = t.s("b.jsonl");
        std::fs::hard_link(&a, &b).unwrap();
        fs_write_text_impl("local", &a, "new\n").unwrap();
        assert_eq!(std::fs::read(&b).unwrap(), b"new\n");
        assert_eq!(
            std::fs::metadata(&a).unwrap().ino(),
            std::fs::metadata(&b).unwrap().ino()
        );

        // Symlink: the link stays a link and its target gets the text.
        let target = t.put("target.txt", b"old\n");
        let link = t.s("link.txt");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        fs_write_text_impl("local", &link, "through\n").unwrap();
        assert!(std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(std::fs::read(&target).unwrap(), b"through\n");

        // A dangling link is not replaced by a file.
        let dangling = t.s("dangling");
        std::os::unix::fs::symlink(t.path("nowhere/x"), &dangling).unwrap();
        assert!(fs_write_text_impl("local", &dangling, "x")
            .unwrap_err()
            .starts_with("cannot resolve link"));
        assert!(std::fs::symlink_metadata(&dangling)
            .unwrap()
            .file_type()
            .is_symlink());

        // A read-only file is refused, not replaced.
        let ro = t.put("ro.txt", b"locked\n");
        set_mode(&ro, 0o444);
        assert!(fs_write_text_impl("local", &ro, "x")
            .unwrap_err()
            .ends_with("the file is read-only"));
        assert_eq!(std::fs::read(&ro).unwrap(), b"locked\n");

        assert!(fs_write_text_impl("local", &t.0.text(), "x")
            .unwrap_err()
            .ends_with("is a directory"));
    }

    #[cfg(unix)]
    #[test]
    fn local_write_in_a_read_only_folder_writes_in_place() {
        let t = Tmp::new("rofolder");
        std::fs::create_dir(t.path("d")).unwrap();
        let p = t.put("d/f.txt", b"old\n");
        set_mode(&t.s("d"), 0o555);
        let result = fs_write_text_impl("local", &p, "new\n");
        set_mode(&t.s("d"), 0o755);
        result.unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"new\n");
    }

    #[cfg(unix)]
    #[test]
    fn a_named_pipe_is_refused_at_once() {
        let t = Tmp::new("fifo");
        let p = t.s("pipe");
        let c = std::ffi::CString::new(p.clone()).unwrap();
        // SAFETY: `c` is a valid NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        let started = Instant::now();
        let err = fs_read_text_impl("local", &p, None).unwrap_err();
        assert!(err.ends_with("not a regular file"), "{err}");
        assert!(started.elapsed() < Duration::from_secs(2));
        assert!(fs_read_text_impl("local", "/dev/zero", None).is_err());
        assert!(fs_read_text_impl("local", &t.0.text(), None)
            .unwrap_err()
            .ends_with("is a directory"));
    }

    #[test]
    fn local_list_is_capped_and_sorted() {
        let t = Tmp::new("list");
        for i in 0..30 {
            t.put(&format!("f{i:02}.txt"), b"x");
        }
        std::fs::create_dir(t.path("Zdir")).unwrap();
        std::fs::create_dir(t.path("adir")).unwrap();
        t.put(".DS_Store", b"x");
        let dir = t.0.text();

        let all = fs_list_impl("local", &dir).unwrap();
        assert_eq!(all.len(), 32);
        assert_eq!(all[0].name, "adir");
        assert_eq!(all[1].name, "Zdir");
        assert_eq!(all[2].name, "f00.txt");
        assert!(all[0].is_dir && !all[2].is_dir && all[2].size == 1 && all[2].mtime > 0);
        assert_eq!(all[2].path, format!("{dir}/f00.txt"));

        // limit + 1 entries say "there are more"; they are the first ones by name.
        let some = fs_list_limited("local", &dir, Some(10)).unwrap();
        assert_eq!(some.len(), 11);
        assert_eq!(some[0].name, "adir");
        assert_eq!(some.last().unwrap().name, "f09.txt");
        assert_eq!(fs_list_limited("local", &dir, Some(32)).unwrap().len(), 32);
    }

    // ------------------------------------------------------------ remote scripts, run by a local sh

    #[cfg(unix)]
    #[test]
    fn remote_list_handles_odd_names_and_the_cap() {
        for shell in shells() {
            let t = Tmp::new("rlist");
            t.put("plain.txt", b"12345");
            set_mtime(&t.s("plain.txt"), 1_700_000_000);
            t.put("tab\there.txt", b"123");
            set_mtime(&t.s("tab\there.txt"), 1_600_000_000);
            t.put("new\nline.txt", b"1");
            t.put("..foo", b"12");
            t.put(".hidden", b"1");
            t.put("space name.md", b"1234");
            t.put(".DS_Store", b"x");
            std::fs::create_dir(t.path("sub dir")).unwrap();
            std::os::unix::fs::symlink(t.path("gone"), t.path("dangling")).unwrap();
            let dir = t.0.text();

            let (code, out, err) = run(shell, &remote_list_script(&dir, 5001), b"");
            assert_eq!(code, 0, "{shell}: {err}");
            // Start-up noise in front must not matter.
            let mut noisy = b"Welcome to the machine\n".to_vec();
            noisy.extend_from_slice(&out);
            let mut entries = parse_remote_list(&noisy, &dir).unwrap();
            sort_entries(&mut entries);
            let got: Vec<(String, bool, u64)> = entries
                .iter()
                .map(|e| (e.name.clone(), e.is_dir, e.size))
                .collect();
            assert_eq!(
                got,
                vec![
                    ("sub dir".to_string(), true, 0),
                    ("..foo".to_string(), false, 2),
                    (".hidden".to_string(), false, 1),
                    ("dangling".to_string(), false, 0),
                    ("plain.txt".to_string(), false, 5),
                    ("space name.md".to_string(), false, 4),
                    ("tab\there.txt".to_string(), false, 3),
                ],
                "{shell}"
            );
            assert_eq!(entries[6].path, format!("{dir}/tab\there.txt"));
            assert_eq!((entries[4].mtime, entries[6].mtime), (1_700_000_000_000, 1_600_000_000_000), "{shell}");

            let (_, out, _) = run(shell, &remote_list_script(&dir, 3), b"");
            assert_eq!(parse_remote_list(&out, &dir).unwrap().len(), 3, "{shell}");

            let (code, _, err) = run(shell, &remote_list_script(&t.s("plain.txt"), 10), b"");
            assert_eq!(code, 1);
            assert!(err.contains("not a directory"), "{err}");
        }
    }

    #[cfg(unix)]
    #[test]
    #[ignore = "scripts/check.sh runs it on its own: beside other tests it measures them"]
    fn remote_list_of_2000_files_is_quick() {
        let t = Tmp::new("rlist2000");
        for i in 0..2000 {
            t.put(&format!("file-{i:04}.txt"), b"x");
        }
        let dir = t.0.text();
        let started = Instant::now();
        let (code, out, err) = run("/bin/sh", &remote_list_script(&dir, 5001), b"");
        let took = started.elapsed();
        assert_eq!(code, 0, "{err}");
        let entries = parse_remote_list(&out, &dir).unwrap();
        assert_eq!(entries.len(), 2000);
        assert!(entries.iter().all(|e| e.size == 1));
        // It took 12 to 17 s with a program for each file.
        println!("2000 files listed in {took:?}");
        assert!(took < Duration::from_secs(5), "took {took:?}");
    }

    #[cfg(unix)]
    #[test]
    fn remote_read_reports_stamp_and_content() {
        for shell in shells() {
            let t = Tmp::new("rread");
            let p = t.put("a b.txt", "hei æøå\n".as_bytes());
            set_mtime(&p, 1_700_000_000);
            let (code, out, err) = run(shell, &remote_read_script(&p, 1024), b"");
            assert_eq!(code, 0, "{shell}: {err}");
            let mut noisy = b"motd line\n".to_vec();
            noisy.extend_from_slice(&out);
            let (bytes, stamp) = parse_remote_read(&noisy).unwrap();
            assert_eq!(bytes, "hei æøå\n".as_bytes());
            assert_eq!(
                stamp,
                FileStamp {
                    mtime_ms: 1_700_000_000_000,
                    size: 11
                }
            );

            // Cut at the limit: the full size is still reported.
            let (_, out, _) = run(shell, &remote_read_script(&p, 3), b"");
            let (bytes, stamp) = parse_remote_read(&out).unwrap();
            assert_eq!((bytes.as_slice(), stamp.size), (&b"hei"[..], 11));

            // Through a link: the target's stamp, not the link's.
            let link = t.s("link");
            std::os::unix::fs::symlink(&p, &link).unwrap();
            assert_eq!(remote_stamp(shell, &link).size, 11);

            let (code, _, err) = run(shell, &remote_read_script(&t.s("missing"), 10), b"");
            assert_eq!(code, 1);
            assert!(err.contains("not a file"), "{err}");

            let (code, out, _) = run(shell, &remote_stat_script(&t.s("missing")), b"");
            assert_eq!(code, 0);
            assert_eq!(after_marker(&out).unwrap(), b"missing\n");
        }
    }

    #[cfg(unix)]
    #[test]
    fn remote_write_refuses_a_short_upload() {
        for shell in shells() {
            let t = Tmp::new("rshort");
            let p = t.put("notes.txt", b"the original text\n");
            let script = remote_write_script(&p, 20, Expected::default());
            let (code, _, err) = run(shell, &script, b"12345");
            assert_eq!(code, 1, "{shell}");
            assert!(err.contains("incomplete upload"), "{shell}: {err}");
            assert_eq!(
                std::fs::read(&p).unwrap(),
                b"the original text\n",
                "{shell}"
            );
            assert_eq!(t.names(), vec!["notes.txt"], "{shell}: no temp file left");

            // Nothing at all arrived (the connection died before the first byte).
            let (code, _, _) = run(shell, &script, b"");
            assert_eq!(code, 1, "{shell}");
            assert_eq!(
                std::fs::read(&p).unwrap(),
                b"the original text\n",
                "{shell}"
            );
            assert_eq!(t.names(), vec!["notes.txt"], "{shell}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn remote_write_keeps_mode_links_and_reports_the_stamp() {
        for shell in shells() {
            let t = Tmp::new("rwrite");
            let body = b"#!/bin/sh\necho twenty\n";
            let p = t.put("run me.sh", b"old\n");
            set_mode(&p, 0o750);
            let (code, out, err) = run(
                shell,
                &remote_write_script(&p, body.len(), Expected::default()),
                body,
            );
            assert_eq!(code, 0, "{shell}: {err}");
            assert_eq!(std::fs::read(&p).unwrap(), body, "{shell}");
            assert_eq!(mode_of(&p), 0o750, "{shell}: mode with the exec bit");
            let stamp = parse_st(&String::from_utf8_lossy(after_marker(&out).unwrap())).unwrap();
            assert_eq!(stamp, remote_stamp(shell, &p), "{shell}");
            assert_eq!(stamp.size, body.len() as u64);

            // A symlink: written through, still a link.
            let link = t.s("link.sh");
            std::os::unix::fs::symlink(&p, &link).unwrap();
            let (code, _, err) = run(
                shell,
                &remote_write_script(&link, 4, Expected::default()),
                b"via\n",
            );
            assert_eq!(code, 0, "{shell}: {err}");
            assert!(
                std::fs::symlink_metadata(&link)
                    .unwrap()
                    .file_type()
                    .is_symlink(),
                "{shell}"
            );
            assert_eq!(std::fs::read(&p).unwrap(), b"via\n", "{shell}");
            assert_eq!(mode_of(&p), 0o750, "{shell}");

            // A hard link: both names see the text.
            let a = t.put("a.jsonl", b"old\n");
            let b = t.s("b.jsonl");
            std::fs::hard_link(&a, &b).unwrap();
            let (code, _, err) = run(
                shell,
                &remote_write_script(&a, 4, Expected::default()),
                b"new\n",
            );
            assert_eq!(code, 0, "{shell}: {err}");
            assert_eq!(std::fs::read(&b).unwrap(), b"new\n", "{shell}");

            // A new file gets the umask's mode, not mktemp's 0600.
            let fresh = t.s("fresh.txt");
            let (code, _, err) = run(
                shell,
                &format!(
                    "umask 022; {}",
                    remote_write_script(&fresh, 3, Expected::default())
                ),
                b"hi\n",
            );
            assert_eq!(code, 0, "{shell}: {err}");
            assert_eq!(std::fs::read(&fresh).unwrap(), b"hi\n", "{shell}");
            assert_eq!(mode_of(&fresh), 0o644, "{shell}");

            // An empty file is a complete upload of zero bytes.
            let (code, _, err) = run(
                shell,
                &remote_write_script(&fresh, 0, Expected::default()),
                b"",
            );
            assert_eq!(code, 0, "{shell}: {err}");
            assert_eq!(std::fs::read(&fresh).unwrap(), b"", "{shell}");

            // A read-only file and a directory are refused.
            set_mode(&fresh, 0o444);
            let (code, _, err) = run(
                shell,
                &remote_write_script(&fresh, 1, Expected::default()),
                b"x",
            );
            assert_eq!(code, 1, "{shell}");
            assert!(err.contains("read-only"), "{shell}: {err}");
            let (code, _, err) = run(
                shell,
                &remote_write_script(&t.0.text(), 1, Expected::default()),
                b"x",
            );
            assert_eq!(code, 1, "{shell}");
            assert!(err.contains("is a directory"), "{shell}: {err}");

            let left: Vec<String> = t
                .names()
                .into_iter()
                .filter(|n| n.contains(".sh.") || n.contains(".txt.") || n.contains(".jsonl."))
                .collect();
            assert!(left.is_empty(), "{shell}: temp files left: {left:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn remote_write_sees_a_change_during_the_upload() {
        for shell in shells() {
            let t = Tmp::new("rmeanwhile");
            t.put("a.txt", b"first\n");
            std::fs::hard_link(t.put("b.txt", b"first\n"), t.path("c.txt")).unwrap();
            for p in [t.s("a.txt"), t.s("b.txt")] {
                // The first `cat` is the upload.
                let script = format!(
                    "cat() {{ [ -n \"$c\" ] || echo claude > '{p}'; c=1; command cat \"$@\"; }}; {}",
                    remote_write_script(&p, 5, expect(remote_stamp(shell, &p)))
                );
                let (code, _, err) = run(shell, &script, b"mine\n");
                assert_eq!((code, is_changed_error(&err)), (3, true), "{shell}: {err}");
                assert_eq!(std::fs::read(&p).unwrap(), b"claude\n", "{shell}");
            }
            assert_eq!(t.names(), vec!["a.txt", "b.txt", "c.txt"], "{shell}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn remote_write_in_place_that_fails_leaves_the_old_text() {
        for shell in shells() {
            let t = Tmp::new("rfull");
            let p = t.put("a.txt", b"the old text\n");
            std::fs::hard_link(&p, t.path("b.txt")).unwrap();
            // The upload, the copy of the old text, and then a disk that is full.
            let script = format!(
                "c=0; cat() {{ c=$((c+1)); [ $c = 3 ] || {{ command cat \"$@\"; return; }}; printf ne; return 1; }}; {}",
                remote_write_script(&p, 4, Expected::default())
            );
            let (code, _, err) = run(shell, &script, b"new\n");
            assert_eq!(code, 1, "{shell}: {err}");
            assert_eq!(std::fs::read(&p).unwrap(), b"the old text\n", "{shell}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn remote_write_cleans_up_when_the_connection_is_gone() {
        // The channel is gone: writing the error raises SIGPIPE, and dash runs no
        // EXIT trap when a signal ends it. No temp file may stay beside the file.
        for shell in shells() {
            let t = Tmp::new("rpipe");
            let p = t.put("f.txt", b"the original\n");
            let mut child = Command::new(shell)
                .arg("-c")
                .arg(remote_write_script(&p, 20, Expected::default()))
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            drop(child.stderr.take());
            let mut si = child.stdin.take().unwrap();
            let _ = si.write_all(b"12345");
            drop(si);
            let st = child.wait().unwrap();
            assert!(!st.success(), "{shell}");
            assert_eq!(std::fs::read(&p).unwrap(), b"the original\n", "{shell}");
            assert_eq!(t.names(), vec!["f.txt"], "{shell}: no temp file left");
        }
    }

    /// A GNU stat, as Linux and busybox hosts have, if this machine has one.
    fn gnu_stat() -> Option<&'static str> {
        [
            "/opt/homebrew/opt/coreutils/libexec/gnubin/stat",
            "/usr/local/opt/coreutils/libexec/gnubin/stat",
            "/usr/bin/stat",
        ]
        .into_iter()
        .find(|p| {
            Command::new(p)
                .args(["-L", "-c", "%a", "/"])
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false)
        })
    }

    #[cfg(unix)]
    #[test]
    fn remote_write_keeps_the_mode_with_gnu_stat() {
        let Some(gnu) = gnu_stat() else {
            eprintln!("skip: no GNU stat on this machine");
            return;
        };
        for shell in shells() {
            let t = Tmp::new("rgnu");
            // A stat that answers only the GNU form, as on a Linux or busybox
            // host, where `-f` means filesystem status.
            let bin = t.s("bin");
            std::fs::create_dir(&bin).unwrap();
            let fake = format!("{bin}/stat");
            std::fs::write(
                &fake,
                format!("#!/bin/sh\n[ \"$2\" = -c ] && exec '{gnu}' \"$@\"\nexit 1\n"),
            )
            .unwrap();
            set_mode(&fake, 0o755);
            let p = t.put("run.sh", b"old\n");
            set_mode(&p, 0o750);
            let script = format!(
                "PATH='{bin}':\"$PATH\"; {}",
                remote_write_script(&p, 4, Expected::default())
            );
            let (code, out, err) = run(shell, &script, b"new\n");
            assert_eq!(code, 0, "{shell}: {err}");
            assert_eq!(std::fs::read(&p).unwrap(), b"new\n", "{shell}");
            assert_eq!(mode_of(&p), 0o750, "{shell}");
            let stamp = parse_st(&String::from_utf8_lossy(after_marker(&out).unwrap())).unwrap();
            assert_eq!(stamp.size, 4, "{shell}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn remote_stale_write_is_refused() {
        for shell in shells() {
            let t = Tmp::new("rstale");
            let p = t.put("a.txt", b"first\n");
            set_mtime(&p, 1_700_000_000);
            let old = remote_stamp(shell, &p);
            assert_eq!(
                old,
                FileStamp {
                    mtime_ms: 1_700_000_000_000,
                    size: 6
                }
            );
            let write = |text: &[u8], expected: Expected| {
                run(shell, &remote_write_script(&p, text.len(), expected), text)
            };

            // Another size.
            std::fs::write(&p, b"written by claude\n").unwrap();
            set_mtime(&p, 1_700_000_000);
            let (code, _, err) = write(b"mine\n", expect(old));
            assert_eq!(code, 3, "{shell}");
            assert!(is_changed_error(&err), "{shell}: {err}");
            assert_eq!(
                std::fs::read(&p).unwrap(),
                b"written by claude\n",
                "{shell}"
            );

            // Same size, another second.
            std::fs::write(&p, b"FIRST\n").unwrap();
            set_mtime(&p, 1_700_000_001);
            let (code, _, err) = write(b"mine\n", expect(old));
            assert_eq!((code, is_changed_error(&err)), (3, true), "{shell}");
            assert_eq!(std::fs::read(&p).unwrap(), b"FIRST\n", "{shell}");

            // Same size, a moment later in the same second.
            let now = remote_stamp(shell, &p);
            let f = OpenOptions::new().write(true).open(&p).unwrap();
            f.set_modified(UNIX_EPOCH + Duration::from_millis(now.mtime_ms + 250)).unwrap();
            let (code, _, err) = write(b"mine\n", expect(now));
            assert_eq!((code, is_changed_error(&err)), (3, true), "{shell}");

            // The current stamp is accepted.
            let (code, out, err) = write(b"second\n", expect(remote_stamp(shell, &p)));
            assert_eq!(code, 0, "{shell}: {err}");
            let after = parse_st(&String::from_utf8_lossy(after_marker(&out).unwrap())).unwrap();
            assert_eq!(after.size, 7);
            assert_eq!(std::fs::read(&p).unwrap(), b"second\n", "{shell}");

            // Gone counts as changed, and is not created again.
            std::fs::remove_file(&p).unwrap();
            let (code, _, err) = write(b"mine\n", expect(after));
            assert_eq!((code, is_changed_error(&err)), (3, true), "{shell}");
            assert_eq!(t.names(), Vec::<String>::new(), "{shell}");
        }
    }

    // ------------------------------------------------------------ downloads and the cache

    /// The remote cat script run by a local sh instead of through ssh.
    fn cat_command(prefix: &str, path: &str, size: u64) -> Command {
        let mut cmd = Command::new("/bin/sh");
        cmd.arg("-c")
            .arg(format!("{prefix}{}", remote_cat_script(path, size)));
        cmd
    }

    fn download(
        prefix: &str,
        src: &str,
        size: u64,
        dest: &Path,
        idle_ms: u64,
    ) -> Result<(), String> {
        let stamp = FileStamp {
            mtime_ms: 1_700_000_000_000,
            size,
        };
        fetch_with(dest, stamp, 0o600, |file, tmp| {
            stream_to_file(
                cat_command(prefix, src, size),
                "fake",
                src,
                size,
                file,
                tmp,
                Duration::from_millis(idle_ms),
            )
        })
    }

    #[cfg(unix)]
    #[test]
    fn download_streams_the_exact_bytes() {
        let t = Tmp::new("download");
        // Binary content, with the markers inside it.
        let mut body: Vec<u8> = (0..=255u8).cycle().take(300_000).collect();
        body.extend_from_slice(b"\n@@TETHER\n@@TETHER-END");
        let src = t.put("src.bin", &body);
        let dest = t.path("out/copy.bin");

        download("", &src, body.len() as u64, &dest, 5000).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), body);
        assert_eq!(
            mtime_ms_of(&std::fs::metadata(&dest).unwrap()),
            1_700_000_000_000
        );
        assert_eq!(mode_of(&dest.text()), 0o600);

        // What the remote shell's start-up files print is not part of the file.
        download(
            "echo 'Last login: today'; ",
            &src,
            body.len() as u64,
            &dest,
            5000,
        )
        .unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), body);

        // An empty file.
        let empty = t.put("empty", b"");
        download("", &empty, 0, &dest, 5000).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"");
        assert_eq!(
            std::fs::read_dir(t.path("out")).unwrap().count(),
            1,
            "no temp file left"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_download_keeps_the_old_copy() {
        let t = Tmp::new("download-fail");
        let src = t.put("src.txt", b"0123456789");
        let dest = t.path("copy.txt");
        std::fs::write(&dest, b"old copy").unwrap();
        let kept = |why: &str| {
            assert_eq!(std::fs::read(&dest).unwrap(), b"old copy", "{why}");
            assert_eq!(
                t.names(),
                vec!["copy.txt", "src.txt"],
                "{why}: no temp file left"
            );
        };

        // The file shrank after it was measured (or the connection dropped).
        let err = download("", &src, 50, &dest, 5000).unwrap_err();
        assert!(err.contains("incomplete download"), "{err}");
        kept("short");

        // The remote command fails: its message is the error.
        let err = download("", &t.s("missing"), 10, &dest, 5000).unwrap_err();
        assert!(err.contains("missing"), "{err}");
        kept("missing");

        // The command ends without the end marker.
        let err = download("head -c 10 /dev/zero; exit 0; ", &src, 10, &dest, 5000).unwrap_err();
        assert!(err.contains("incomplete download"), "{err}");
        kept("no marker");

        // No progress: killed after the idle time, not after the 30 s.
        let started = Instant::now();
        let err = download("exec sleep 30; ", &src, 10, &dest, 300).unwrap_err();
        assert!(err.contains("stalled"), "{err}");
        assert!(started.elapsed() < Duration::from_secs(10));
        kept("stalled");
    }

    #[cfg(unix)]
    #[test]
    fn an_unchanged_remote_file_is_downloaded_once() {
        let t = Tmp::new("cache");
        let src = t.put("remote.png", b"picture one");
        set_mtime(&src, 1_700_000_000);
        let dest = cache_dest(&t.path("cache"), "vm", &src).unwrap();
        let probes = Cell::new(0);
        let fetches = Cell::new(0);
        let open = |max: Option<u64>| {
            local_copy_with(
                &dest,
                max,
                || {
                    probes.set(probes.get() + 1);
                    let (code, out, err) = run("/bin/sh", &remote_probe_script(&src), b"");
                    if code != 0 {
                        return Err(err.trim().to_string());
                    }
                    parse_st(&String::from_utf8_lossy(after_marker(&out)?))
                },
                |remote| {
                    fetches.set(fetches.get() + 1);
                    fetch_with(&dest, remote, 0o600, |file, tmp| {
                        stream_to_file(
                            cat_command("", &src, remote.size),
                            "fake",
                            &src,
                            remote.size,
                            file,
                            tmp,
                            Duration::from_secs(5),
                        )
                    })
                },
            )
        };

        let first = open(None).unwrap();
        assert_eq!(first, LocalFile { path: dest.text(), old: None });
        assert_eq!(std::fs::read(&dest).unwrap(), b"picture one");
        open(None).unwrap();
        open(Some(1024)).unwrap();
        assert_eq!(
            (probes.get(), fetches.get()),
            (3, 1),
            "one stat per open, one download"
        );

        // Same size, newer: downloaded again.
        std::fs::write(&src, b"picture two").unwrap();
        set_mtime(&src, 1_700_000_050);
        open(None).unwrap();
        assert_eq!(fetches.get(), 2);
        assert_eq!(std::fs::read(&dest).unwrap(), b"picture two");

        // Over the caller's limit: refused before any download.
        let err = open(Some(4)).unwrap_err();
        assert!(err.starts_with("file is too large to open"), "{err}");
        assert_eq!(fetches.get(), 2);

        // Gone on the remote: an error, and the copy goes too.
        std::fs::remove_file(&src).unwrap();
        let err = open(None).unwrap_err();
        assert!(err.contains("not a file"), "{err}");
        assert!(!dest.exists());
    }

    #[test]
    fn an_unreachable_host_falls_back_to_the_cached_copy() {
        let t = Tmp::new("offline");
        let dest = t.path("cache/vm/x.png");
        let unreachable = || Err::<FileStamp, String>("ssh vm: timed out after 45 s".to_string());
        let never = |_: FileStamp| -> Result<(), String> { panic!("no download without a probe") };

        assert_eq!(
            local_copy_with(&dest, None, unreachable, never).unwrap_err(),
            "ssh vm: timed out after 45 s"
        );
        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        std::fs::write(&dest, b"cached").unwrap();
        assert_eq!(
            local_copy_with(&dest, None, unreachable, never).unwrap(),
            LocalFile { path: dest.text(), old: Some(mtime_ms_of(&std::fs::metadata(&dest).unwrap())) }
        );
        // The caller's size limit holds for the cached copy too.
        assert!(local_copy_with(&dest, Some(3), unreachable, never).is_err());
    }

    #[test]
    fn local_download_and_local_path() {
        let t = Tmp::new("localdl");
        let src = t.put("src.txt", b"content");
        let dest = t.s("copy.txt");
        std::fs::write(&dest, b"old").unwrap();
        fs_download_impl("local", &src, &dest).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"content");
        assert_eq!(t.names(), vec!["copy.txt", "src.txt"]);
        assert!(fs_download_impl("local", &t.s("missing"), &dest).is_err());
        assert!(fs_download_impl("local", &src, &t.0.text())
            .unwrap_err()
            .ends_with("is a directory"));
        assert_eq!(std::fs::read(&dest).unwrap(), b"content");

        assert_eq!(fs_local_path_impl("local", &src).unwrap(), src);
        assert_eq!(fs_local_path_max("local", &src, Some(3)).unwrap(), src);
        assert!(fs_local_path_impl("local", &t.s("missing"))
            .unwrap_err()
            .ends_with("no such file"));
    }

    #[test]
    fn the_cache_is_pruned_by_size_oldest_first_and_by_age() {
        let t = Tmp::new("prune");
        let root = t.path("files");
        std::fs::create_dir_all(root.join("vm/a/b")).unwrap();
        std::fs::create_dir_all(root.join("vm/empty/deeper")).unwrap();
        for name in ["vm/a/1-oldest", "vm/a/b/2-middle", "vm/3-newest"] {
            std::fs::write(root.join(name), [0u8; 100]).unwrap();
            // Birth times must differ.
            std::thread::sleep(Duration::from_millis(20));
        }

        prune_dir(&root, Duration::from_secs(3600), 250);
        assert!(!root.join("vm/a/1-oldest").exists());
        assert!(root.join("vm/a/b/2-middle").exists() && root.join("vm/3-newest").exists());
        assert!(!root.join("vm/empty").exists(), "empty folders go");
        assert!(root.join("vm/a/b").exists());

        // Under the cap and young: nothing happens.
        prune_dir(&root, Duration::from_secs(3600), 250);
        assert!(root.join("vm/a/b/2-middle").exists());

        // Everything is older than no time at all.
        prune_dir(&root, Duration::ZERO, u64::MAX);
        assert!(!root.join("vm").exists());
        assert!(root.exists());

        // A missing cache folder is not an error.
        prune_dir(&t.path("nowhere"), Duration::ZERO, 0);
    }

    #[test]
    fn deleting_the_copies_leaves_the_app_beside_them() {
        let dir = crate::machines::tests::temp_dir("copies");
        for f in ["files/box/a.txt", "tether.exe"] {
            std::fs::create_dir_all(dir.join(f).parent().unwrap()).unwrap();
            std::fs::write(dir.join(f), "x").unwrap();
        }
        delete_copies(&dir).unwrap();
        assert!(!dir.join("files").exists() && dir.join("tether.exe").exists());
        std::fs::remove_file(dir.join("tether.exe")).unwrap();
        delete_copies(&dir).unwrap();
        assert!(!dir.exists());
        delete_copies(&dir).unwrap();
    }
}
