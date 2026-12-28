//! What the file system and the process table call things on each kind of machine.

use std::fs::{Metadata, OpenOptions};
use std::path::{Path, PathBuf};
use std::process::Command;

pub use imp::*;

/// The real path. On Windows without the `\\?\` in front, which no other program writes.
pub fn canonical(p: impl AsRef<Path>) -> std::io::Result<PathBuf> {
    std::fs::canonicalize(p).map(plain)
}

#[cfg(not(windows))]
fn plain(p: PathBuf) -> PathBuf {
    p
}

#[cfg(any(windows, test))]
fn without_prefix(p: &str) -> Option<String> {
    let rest = p.strip_prefix(r"\\?\")?;
    match rest.strip_prefix(r"UNC\") {
        Some(share) => Some(format!(r"\\{share}")),
        // Only a drive has an ordinary spelling.
        None => (rest.as_bytes().get(1) == Some(&b':')).then(|| rest.to_string()),
    }
}

#[cfg(windows)]
fn plain(p: PathBuf) -> PathBuf {
    p.to_str().and_then(without_prefix).map(PathBuf::from).unwrap_or(p)
}

/// Tether writes every path with `/`, on Windows too, where the system takes both: one way to
/// split and compare them, for this machine's and for a paired one's.
pub trait Text {
    fn text(&self) -> String;
}

impl<T: AsRef<std::ffi::OsStr> + ?Sized> Text for T {
    fn text(&self) -> String {
        slashes(&self.as_ref().to_string_lossy())
    }
}

/// `C:\a\b` is `C:/a/b`. A path that does not look like one of Windows is left alone: a
/// backslash is an ordinary letter elsewhere.
pub fn slashes(p: &str) -> String {
    let b = p.as_bytes();
    let drive = b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\';
    if cfg!(windows) || drive || p.starts_with(r"\\") {
        return p.replace('\\', "/");
    }
    p.to_string()
}

/// How programs on this machine write a path: what they are started with.
pub fn native(p: &str) -> String {
    if cfg!(windows) { p.replace('/', "\\") } else { p.to_string() }
}

/// From the root, or from a drive.
pub fn is_absolute(p: &str) -> bool {
    let b = p.as_bytes();
    p.starts_with('/') || (b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'/')
}

/// Whether a file lies in a folder, as Windows sees it: large and small letters are the same.
#[cfg(any(windows, test))]
fn lies_in(file: &Path, dir: &Path) -> bool {
    let parts = |p: &Path| p.components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect::<Vec<_>>();
    let (file, dir) = (parts(file), parts(dir));
    file.len() > dir.len() && file.starts_with(&dir)
}

#[cfg(unix)]
mod imp {
    use super::*;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
    use std::os::unix::process::CommandExt;

    pub const PATH_SEP: char = ':';

    /// Two names of one file have the same id.
    pub fn file_id(_: &Path, m: &Metadata) -> (u64, u64) {
        (m.dev(), m.ino())
    }

    pub fn names(_: &Path, m: &Metadata) -> u64 {
        m.nlink()
    }

    /// A file made with these options is for this user only.
    pub fn private(o: &mut OpenOptions) -> &mut OpenOptions {
        o.mode(0o600)
    }

    pub fn set_mode(f: &std::fs::File, mode: u32) -> std::io::Result<()> {
        f.set_permissions(std::fs::Permissions::from_mode(mode))
    }

    pub fn may_write(p: &Path) -> bool {
        use std::os::unix::ffi::OsStrExt;
        match std::ffi::CString::new(p.as_os_str().as_bytes()) {
            // SAFETY: `c` is a valid NUL-terminated string for the duration of the call.
            Ok(c) => unsafe { libc::access(c.as_ptr(), libc::W_OK) == 0 },
            Err(_) => false,
        }
    }

    pub fn may_run(p: &Path) -> bool {
        std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }

    pub fn link_dir(to: &Path, at: &Path) -> std::io::Result<()> {
        std::os::unix::fs::symlink(to, at)
    }

    pub fn link_file(to: &Path, at: &Path) -> std::io::Result<()> {
        std::os::unix::fs::symlink(to, at)
    }

    pub fn alive(pid: u32) -> bool {
        // SAFETY: signal 0 only checks for existence; nothing is delivered to the process.
        pid != 0 && pid <= i32::MAX as u32 && unsafe { libc::kill(pid as i32, 0) == 0 }
    }

    /// Asks a process to end, as closing its terminal does. False when it could not be asked.
    pub fn end(pid: u32) -> bool {
        // SAFETY: a signal to one process; 0 and what would be a group are left out.
        pid > 1 && pid <= i32::MAX as u32 && unsafe { libc::kill(pid as i32, libc::SIGTERM) == 0 }
    }

    pub fn quiet(_: &mut Command) {}

    /// Starts a program that lives on when this one, or the session it runs in, ends.
    pub fn spawn_free(cmd: &mut Command) -> std::io::Result<std::process::Child> {
        detach(cmd);
        cmd.spawn()
    }

    /// Out of this program's session and away from its terminal.
    pub fn detach(cmd: &mut Command) {
        // SAFETY: setsid is async-signal-safe and is the only call made between fork and exec.
        unsafe {
            cmd.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::Foundation::{SetHandleInformation, FILETIME, HANDLE_FLAG_INHERIT, HWND, INVALID_HANDLE_VALUE, LPARAM, STILL_ACTIVE};
    use windows_sys::Win32::System::Console::{AttachConsole, GetStdHandle, SetConsoleCtrlHandler, SetStdHandle, ATTACH_PARENT_PROCESS, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE};
    use windows_sys::Win32::System::SystemInformation::GetTickCount;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowThreadProcessId, IsIconic, IsWindowVisible, SetForegroundWindow, ShowWindow, SW_RESTORE,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, GetFileType, BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, FILE_TYPE_UNKNOWN,
    };
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, TerminateProcess, CREATE_BREAKAWAY_FROM_JOB,
        CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW,
        PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
    };

    pub const PATH_SEP: char = ';';

    fn about(p: &Path) -> Option<BY_HANDLE_FILE_INFORMATION> {
        // No access is asked for, so a file that another program holds is no problem.
        let f = OpenOptions::new().access_mode(0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(p).ok()?;
        // SAFETY: plain data for which all zeroes is a value.
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: an open handle and a struct of the right type.
        (unsafe { GetFileInformationByHandle(f.as_raw_handle(), &mut info) } != 0).then_some(info)
    }

    /// Two names of one file have the same id.
    pub fn file_id(p: &Path, _: &Metadata) -> (u64, u64) {
        use std::hash::{DefaultHasher, Hash, Hasher};
        match about(p) {
            Some(i) => (i.dwVolumeSerialNumber.into(), u64::from(i.nFileIndexHigh) << 32 | u64::from(i.nFileIndexLow)),
            // Unknown, and still not the same as another file.
            None => {
                let mut h = DefaultHasher::new();
                p.hash(&mut h);
                (u64::MAX, h.finish())
            }
        }
    }

    pub fn names(p: &Path, _: &Metadata) -> u64 {
        about(p).map_or(1, |i| i.nNumberOfLinks.into())
    }

    /// The user's own folders are closed to others here; a file takes that over.
    pub fn private(o: &mut OpenOptions) -> &mut OpenOptions {
        o
    }

    pub fn set_mode(_: &std::fs::File, _: u32) -> std::io::Result<()> {
        Ok(())
    }

    pub fn may_write(p: &Path) -> bool {
        std::fs::metadata(p).is_ok_and(|m| !m.permissions().readonly()) && OpenOptions::new().write(true).open(p).is_ok()
    }

    pub fn may_run(p: &Path) -> bool {
        p.is_file()
    }

    /// A junction: a symlink needs rights that an ordinary user does not have.
    pub fn link_dir(to: &Path, at: &Path) -> std::io::Result<()> {
        // cmd reads these inside quotes too, and has no way to write them.
        let plain = |p: &Path| p.to_str().is_some_and(|s| !s.contains(['"', '%', '\r', '\n']));
        if !plain(to) || !plain(at) {
            return Err(std::io::Error::other("a folder name that cannot be linked"));
        }
        let line = format!("/d /c mklink /J \"{}\" \"{}\"", at.display(), to.display());
        let ok = Command::new("cmd").raw_arg(line).creation_flags(CREATE_NO_WINDOW).output()?.status.success();
        if ok { Ok(()) } else { Err(std::io::Error::other("the folder could not be linked")) }
    }

    pub fn link_file(to: &Path, at: &Path) -> std::io::Result<()> {
        std::os::windows::fs::symlink_file(to, at)
    }

    fn process(pid: u32, access: u32) -> Option<OwnedHandle> {
        if pid == 0 {
            return None;
        }
        // SAFETY: only takes numbers.
        let h = unsafe { OpenProcess(access, 0, pid) };
        // SAFETY: a new handle that belongs to nobody else.
        (!h.is_null()).then(|| unsafe { OwnedHandle::from_raw_handle(h) })
    }

    pub fn alive(pid: u32) -> bool {
        let mut code = 0;
        process(pid, PROCESS_QUERY_LIMITED_INFORMATION)
            // SAFETY: an open handle and a valid out-pointer.
            .is_some_and(|h| unsafe { GetExitCodeProcess(h.as_raw_handle(), &mut code) } != 0 && code == STILL_ACTIVE as u32)
    }

    /// Ends a process. Windows has no way to ask a program in a terminal of somebody else.
    pub fn end(pid: u32) -> bool {
        // SAFETY: an open handle with the right to end that process.
        process(pid, PROCESS_TERMINATE).is_some_and(|h| unsafe { TerminateProcess(h.as_raw_handle(), 1) } != 0)
    }

    /// When the process started, in seconds since 1970.
    pub fn started_secs(pid: u32) -> Option<i64> {
        let h = process(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
        let mut t = [FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 }; 4];
        let [born, a, b, c] = &mut t;
        // SAFETY: an open handle and four valid out-pointers.
        if unsafe { GetProcessTimes(h.as_raw_handle(), born, a, b, c) } == 0 {
            return None;
        }
        // Steps of 100 ns since 1601.
        let steps = u64::from(born.dwHighDateTime) << 32 | u64::from(born.dwLowDateTime);
        Some((steps / 10_000_000) as i64 - 11_644_473_600)
    }

    /// Every process and its parent.
    fn processes() -> Vec<(u32, u32)> {
        let mut found = Vec::new();
        // SAFETY: only takes numbers.
        let all = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if all == INVALID_HANDLE_VALUE {
            return found;
        }
        // SAFETY: a new handle that belongs to nobody else.
        let all = unsafe { OwnedHandle::from_raw_handle(all) };
        // SAFETY: plain data for which all zeroes is a value.
        let mut e: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        // SAFETY: an open snapshot and an entry that says its size.
        let mut more = unsafe { Process32FirstW(all.as_raw_handle(), &mut e) };
        while more != 0 {
            found.push((e.th32ProcessID, e.th32ParentProcessID));
            // SAFETY: as above.
            more = unsafe { Process32NextW(all.as_raw_handle(), &mut e) };
        }
        found
    }

    pub fn parent_pid(pid: u32) -> Option<u32> {
        let (_, parent) = processes().into_iter().find(|(p, _)| *p == pid)?;
        // Windows keeps the number of a parent that is gone, and gives it out again.
        (parent > 0 && started_secs(parent)? <= started_secs(pid)?).then_some(parent)
    }

    /// The file a process runs. None for one of somebody else.
    pub fn program_of(pid: u32) -> Option<PathBuf> {
        use std::os::windows::ffi::OsStringExt;
        let h = process(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
        let mut name = vec![0u16; 32 * 1024];
        let mut len = name.len() as u32;
        // SAFETY: an open handle, and `len` says how much room there is; it comes back as what was written.
        let ok = unsafe { QueryFullProcessImageNameW(h.as_raw_handle(), 0, name.as_mut_ptr(), &mut len) } != 0;
        ok.then(|| std::ffi::OsString::from_wide(&name[..len as usize]).into())
    }

    /// The processes that run a file in this folder.
    pub fn programs_in(dir: &Path) -> Vec<u32> {
        let real = |p: PathBuf| canonical(&p).unwrap_or(p);
        let dir = real(dir.into());
        processes().into_iter().map(|(pid, _)| pid).filter(|p| program_of(*p).is_some_and(|f| lies_in(&real(f), &dir))).collect()
    }

    pub fn terminate(pid: u32) {
        if let Some(h) = process(pid, PROCESS_TERMINATE) {
            // SAFETY: an open handle.
            unsafe { TerminateProcess(h.as_raw_handle(), 1) };
        }
    }

    /// Passes nothing on that this program was given by accident. A new program gets every handle
    /// that may be passed on, known or not: with those of an ssh session in a program that lives
    /// on, the session waits for its end. Only at the start: later such a handle can be meant for
    /// a program that is just being started.
    pub fn keep_handles() {
        // Handles are multiples of 4, given out from the lowest; at the start there are few.
        for h in (4..0x4000usize).step_by(4) {
            // SAFETY: only changes a flag of a handle of this process; a missing one is refused.
            unsafe { SetHandleInformation(h as _, HANDLE_FLAG_INHERIT, 0) };
        }
    }

    /// Starts a program that lives on when this one, or the session it runs in, ends. ssh ends
    /// all that belongs to a session, unless it is allowed to leave.
    pub fn spawn_free(cmd: &mut Command) -> std::io::Result<std::process::Child> {
        const ALONE: u32 = CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP;
        cmd.creation_flags(ALONE | CREATE_BREAKAWAY_FROM_JOB).spawn().or_else(|_| cmd.creation_flags(ALONE).spawn())
    }

    /// The programs started from now on stop on Ctrl+C. What `spawn_free` starts would not, nor anything under it,
    /// and the holder of every terminal is started like that.
    pub fn stops_on_ctrl_c() {
        // SAFETY: only takes numbers.
        unsafe { SetConsoleCtrlHandler(None, 0) };
    }

    /// Reads and writes in the terminal of the program that started this one. What was sent to a
    /// file or another program stays as it is.
    pub fn use_terminal() {
        use std::os::windows::io::IntoRawHandle;
        let none = |which| {
            // SAFETY: only asks about a handle of this process; one that is none is unknown.
            unsafe { GetFileType(GetStdHandle(which)) == FILE_TYPE_UNKNOWN }
        };
        let open = [(STD_INPUT_HANDLE, "CONIN$"), (STD_OUTPUT_HANDLE, "CONOUT$"), (STD_ERROR_HANDLE, "CONOUT$")].into_iter().filter(|(which, _)| none(*which)).collect::<Vec<_>>();
        // SAFETY: only takes a number. Without a terminal, or with one, it changes nothing.
        unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
        for (which, name) in open {
            if let Ok(f) = OpenOptions::new().read(true).write(true).open(name) {
                // SAFETY: an open handle that is never closed again.
                unsafe { SetStdHandle(which, f.into_raw_handle()) };
            }
        }
    }

    /// Everything this program says goes to a file from now on.
    pub fn log_to(path: &Path) -> std::io::Result<()> {
        use std::os::windows::io::IntoRawHandle;
        let f = std::fs::File::create(path)?;
        for which in [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            // SAFETY: an open handle that is never closed again.
            unsafe { SetStdHandle(which, f.try_clone()?.into_raw_handle()) };
        }
        Ok(())
    }

    /// Seconds since the last key or pointer event of this person.
    pub fn idle_seconds() -> f64 {
        let mut last = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        // SAFETY: a struct that says its size; the second call takes nothing.
        unsafe {
            if GetLastInputInfo(&mut last) == 0 {
                return 0.0;
            }
            f64::from(GetTickCount().wrapping_sub(last.dwTime)) / 1000.0
        }
    }

    /// Brings the window of another process to the front.
    pub fn show_window_of(pid: u32) -> bool {
        unsafe extern "system" fn each(w: HWND, find: LPARAM) -> i32 {
            // SAFETY: `find` is the pair below, which outlives the enumeration.
            let find = unsafe { &mut *(find as *mut (u32, HWND)) };
            let mut owner = 0;
            // SAFETY: a window handle from the system and a valid out-pointer.
            unsafe { GetWindowThreadProcessId(w, &mut owner) };
            // SAFETY: as above.
            if owner == find.0 && unsafe { IsWindowVisible(w) } != 0 {
                find.1 = w;
                return 0;
            }
            1
        }
        let mut find: (u32, HWND) = (pid, std::ptr::null_mut());
        // SAFETY: the callback only runs during the call, and the handle is only passed on.
        unsafe {
            EnumWindows(Some(each), &mut find as *mut _ as LPARAM);
            if find.1.is_null() {
                return false;
            }
            if IsIconic(find.1) != 0 {
                ShowWindow(find.1, SW_RESTORE);
            }
            SetForegroundWindow(find.1) != 0
        }
    }

    /// Without a console window of its own, which would flash up on the screen.
    pub fn quiet(cmd: &mut Command) {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machines::tests::temp_dir;

    #[test]
    fn windows_paths_are_written_as_people_write_them() {
        assert_eq!(without_prefix(r"\\?\C:\Users\a b").as_deref(), Some(r"C:\Users\a b"));
        assert_eq!(without_prefix(r"\\?\UNC\server\share").as_deref(), Some(r"\\server\share"));
        for same in [r"C:\Users", r"\\?\Volume{1}\x", "/home/a"] {
            assert_eq!(without_prefix(same), None);
        }
    }

    #[test]
    fn paths_are_written_with_slashes() {
        assert_eq!(slashes(r"C:\Users\a b"), "C:/Users/a b");
        assert_eq!(slashes(r"\\server\share"), "//server/share");
        assert_eq!(slashes("/w/proj"), "/w/proj");
        #[cfg(unix)]
        assert_eq!((slashes(r"/w/a\b"), native("/w/a")), (r"/w/a\b".into(), "/w/a".into()));
        #[cfg(windows)]
        assert_eq!(native("C:/Users/a"), r"C:\Users\a");
        assert!(is_absolute("/") && is_absolute("C:/") && !is_absolute("C:") && !is_absolute("~/a") && !is_absolute("a/b"));
    }

    #[test]
    fn a_file_lies_in_its_folder_and_in_no_other() {
        let is = |f: &str, d: &str| lies_in(Path::new(f), Path::new(d));
        assert!(is("/a/Tether/hold/holder-1.exe", "/a/tether/Hold"));
        for (f, d) in [("/a/hold-2/x.exe", "/a/hold"), ("/a/hold", "/a/hold"), ("/a/x.exe", "/a/hold"), ("/b/a/hold/x.exe", "/a/hold")] {
            assert!(!is(f, d), "{f} in {d}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_program_is_known_by_its_file() {
        let (me, exe) = (std::process::id(), std::env::current_exe().unwrap());
        assert_eq!(canonical(program_of(me).unwrap()).unwrap(), canonical(&exe).unwrap());
        assert!(programs_in(exe.parent().unwrap()).contains(&me));
        let other = temp_dir("programs");
        assert!(programs_in(&other).is_empty());
        std::fs::remove_dir_all(&other).unwrap();
    }

    #[test]
    fn two_names_of_one_file_are_one_file() {
        let dir = temp_dir("os");
        let (a, b, c) = (dir.join("a"), dir.join("b"), dir.join("c"));
        std::fs::write(&a, "x").unwrap();
        std::fs::write(&c, "x").unwrap();
        let id = |p: &Path| file_id(p, &std::fs::metadata(p).unwrap());
        assert_eq!(names(&a, &std::fs::metadata(&a).unwrap()), 1);
        std::fs::hard_link(&a, &b).unwrap();
        assert_eq!(id(&a), id(&b));
        assert_ne!(id(&a), id(&c));
        assert_eq!(names(&a, &std::fs::metadata(&a).unwrap()), 2);

        let (real, link) = (dir.join("real dir"), dir.join("link"));
        std::fs::create_dir(&real).unwrap();
        std::fs::write(real.join("in"), "y").unwrap();
        link_dir(&real, &link).unwrap();
        assert_eq!(std::fs::read_to_string(link.join("in")).unwrap(), "y");
        assert_eq!(canonical(&link).unwrap(), canonical(&real).unwrap());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn this_process_is_alive_and_has_a_parent() {
        let me = std::process::id();
        assert!(alive(me) && !alive(0));
        assert!(crate::remote::parent_pid(me).is_some_and(|p| p != me));
    }
}
