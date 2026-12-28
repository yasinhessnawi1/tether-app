//! `tether` in the person's own terminals, for the app on a Mac: a link in a folder of their own that
//! their shell looks in already. Made by their click alone, and nothing else is changed for it. The app
//! is replaced in its place, so the link leads to each new version.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::os;

/// Folders for programs of the person's own. Others in their home belong to a tool that fills and empties them.
const FOLDERS: [&str; 3] = [".local/bin", "bin", ".bin"];
const INSIDE: &str = "Tether.app/Contents/MacOS/tether";

/// Says where a link leads, when it is one of ours: to this app, or to a Tether that is not there any more.
fn is_ours(link: &Path, exe: &Path) -> bool {
    std::fs::read_link(link).is_ok_and(|to| to == exe || to.ends_with(INSIDE) && !to.exists())
}

/// Takes the link away from wherever it may have been put. Returns the ones that were there.
pub fn remove(home: &Path, exe: &Path) -> Vec<Result<PathBuf, String>> {
    let links = FOLDERS.iter().map(|f| home.join(f).join("tether")).filter(|l| is_ours(l, exe));
    links.map(|l| std::fs::remove_file(&l).map(|()| l.clone()).map_err(|e| format!("{}: {e}", l.display()))).collect()
}

/// On a Mac a program started by a link takes the link for its own place, and would find neither its app
/// nor what is beside it. So it starts again as itself, in the same process.
#[cfg(unix)]
pub fn through() {
    use std::os::unix::process::CommandExt;
    let Ok(exe) = std::env::current_exe() else { return };
    if !exe.is_symlink() {
        return;
    }
    if let Ok(real) = os::canonical(&exe).map_err(|e| eprintln!("tether: {}: {e}", exe.display())) {
        eprintln!("tether: {}", std::process::Command::new(real).args(std::env::args_os().skip(1)).exec());
    }
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum Found {
    /// The terminals find Tether, here.
    Found { at: String },
    /// They find another program of that name.
    Other { at: String },
    /// Not found, and a link would go here.
    Add { at: String },
    /// Not found, and something that is not ours is where the link would go.
    Taken { at: String },
    /// Not found, and none of the folders is one they look in: this line in that file changes it.
    Line { line: String, file: String },
    /// The shell did not say where it looks.
    Unknown,
    /// It runs from a disk image or the like, which is gone tomorrow.
    NotInstalled,
}

/// `path`: where the person's own terminals look for programs. `shell`: the one they run.
#[cfg(any(feature = "gui", all(test, unix)))]
fn look(home: &Path, exe: &Path, path: &str, shell: &str) -> Found {
    let text = |p: &Path| p.strip_prefix(home).map_or_else(|_| p.display().to_string(), |rest| format!("~/{}", rest.display()));
    let dirs: Vec<&Path> = path.split(os::PATH_SEP).map(Path::new).filter(|d| d.is_absolute()).collect();
    if let Some(at) = dirs.iter().map(|d| d.join("tether")).find(|p| os::may_run(p)) {
        let real = os::canonical(&at).unwrap_or_else(|_| at.clone());
        let is_tether = real.ends_with(INSIDE) || os::canonical(exe).is_ok_and(|e| e == real);
        return if is_tether { Found::Found { at: text(&at) } } else { Found::Other { at: text(&at) } };
    }
    let fits = |d: &PathBuf| dirs.contains(&d.as_path()) && (!d.exists() || d.is_dir() && os::may_write(d));
    let Some(dir) = FOLDERS.iter().map(|f| home.join(f)).find(fits) else {
        let fish = shell.ends_with("/fish");
        let line = if fish { "fish_add_path ~/.local/bin" } else { "export PATH=\"$HOME/.local/bin:$PATH\"" };
        let file = if fish { "~/.config/fish/config.fish" } else if shell.ends_with("/bash") { "~/.bash_profile" } else { "~/.zshrc" };
        return Found::Line { line: line.into(), file: file.into() };
    };
    let at = dir.join("tether");
    if at.symlink_metadata().is_ok() && !is_ours(&at, exe) { Found::Taken { at: text(&at) } } else { Found::Add { at: text(&at) } }
}

/// The person has clicked. What is there by now and is not ours stays, also when it has come just now.
#[cfg(any(feature = "gui", all(test, unix)))]
fn add(home: &Path, exe: &Path, path: &str, shell: &str) -> Result<Found, String> {
    let now = look(home, exe, path, shell);
    let Found::Add { at } = &now else { return Ok(now) };
    let link = home.join(at.trim_start_matches("~/"));
    let failed = |e: std::io::Error| format!("The link {at} could not be made: {e}");
    std::fs::create_dir_all(link.parent().unwrap_or(home)).map_err(failed)?;
    if is_ours(&link, exe) {
        std::fs::remove_file(&link).map_err(failed)?;
    }
    os::link_file(exe, &link).map_err(failed)?;
    Ok(look(home, exe, path, shell))
}

#[cfg(feature = "gui")]
pub mod commands {
    use super::*;
    use crate::{update, util};

    #[tauri::command]
    pub async fn command_look() -> Result<Found, String> {
        asked(|home, exe, path, shell| Ok(look(home, exe, path, shell))).await
    }

    #[tauri::command]
    pub async fn command_add() -> Result<Found, String> {
        asked(add).await
    }

    async fn asked(f: fn(&Path, &Path, &str, &str) -> Result<Found, String>) -> Result<Found, String> {
        let it = move || {
            if !cfg!(target_os = "macos") {
                return Err("Only the app on a Mac needs that.".into());
            }
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            if update::installed_app().is_none() {
                return Ok(Found::NotInstalled);
            }
            let Some((shell, path)) = util::own_path() else { return Ok(Found::Unknown) };
            f(Path::new(&util::home()), &exe, &path, &shell)
        };
        tauri::async_runtime::spawn_blocking(it).await.map_err(|e| e.to_string())?
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    struct Home(PathBuf);

    impl Home {
        fn new(tag: &str) -> Home {
            let dir = std::env::temp_dir().join(format!("tether-link-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("home")).unwrap();
            // As the link says it after it was followed.
            let home = Home(os::canonical(&dir).unwrap());
            home.program(&home.exe(), "one");
            home
        }
        fn at(&self, p: &str) -> PathBuf {
            self.0.join("home").join(p)
        }
        fn exe(&self) -> PathBuf {
            self.0.join("Applications").join(INSIDE)
        }
        fn program(&self, at: &Path, says: &str) {
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, format!("#!/bin/sh\necho {says}\n")).unwrap();
            std::fs::set_permissions(at, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        /// The folders of the home that are looked in, after those of the system.
        fn path(&self, own: &[&str]) -> String {
            let own = own.iter().map(|f| self.at(f).display().to_string());
            [self.0.join("system").display().to_string()].into_iter().chain(own).collect::<Vec<_>>().join(":")
        }
        fn look(&self, own: &[&str]) -> Found {
            look(&self.at(""), &self.exe(), &self.path(own), "/bin/zsh")
        }
        fn add(&self, own: &[&str]) -> Result<Found, String> {
            add(&self.at(""), &self.exe(), &self.path(own), "/bin/zsh")
        }
        fn remove(&self) -> usize {
            remove(&self.at(""), &self.exe()).into_iter().map(Result::unwrap).count()
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn at(p: &str) -> String {
        p.into()
    }

    #[test]
    fn the_click_puts_a_link_that_leads_to_each_new_version() {
        let h = Home::new("add");
        assert_eq!(h.look(&["bin", ".local/bin"]), Found::Add { at: at("~/.local/bin/tether") });
        assert!(!h.at(".local").exists(), "looking changes nothing");
        // A folder that is looked in and not there yet is made.
        assert_eq!(h.add(&["bin", ".local/bin"]), Ok(Found::Found { at: at("~/.local/bin/tether") }));
        assert_eq!(h.add(&["bin", ".local/bin"]), Ok(Found::Found { at: at("~/.local/bin/tether") }), "once more changes nothing");
        assert!(!h.at("bin").exists());
        let says = || String::from_utf8(std::process::Command::new(h.at(".local/bin/tether")).output().unwrap().stdout).unwrap();
        assert_eq!(says(), "one\n");
        // An update puts another app in the same place.
        std::fs::rename(h.0.join("Applications/Tether.app"), h.0.join("before.app")).unwrap();
        h.program(&h.exe(), "two");
        assert_eq!(says(), "two\n");
        assert_eq!(h.remove(), 1);
        assert_eq!(h.remove(), 0);
        assert!(h.exe().exists() && h.at(".local/bin").exists() && !h.at(".local/bin/tether").is_symlink());
    }

    #[test]
    fn nothing_that_is_not_ours_is_touched() {
        let h = Home::new("other");
        let other = h.at(".local/bin/tether");
        h.program(&other, "other");
        assert_eq!(h.look(&[".local/bin"]), Found::Other { at: at("~/.local/bin/tether") });
        // Nor hidden by a link in a folder that is looked in before.
        assert_eq!(h.add(&["bin", ".local/bin"]), Ok(Found::Other { at: at("~/.local/bin/tether") }));
        assert!(!h.at("bin/tether").is_symlink());
        // One that does not run, a link to something else, and one that leads nowhere.
        std::fs::set_permissions(&other, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(h.add(&[".local/bin"]), Ok(Found::Taken { at: at("~/.local/bin/tether") }));
        assert_eq!(h.remove(), 0);
        assert!(std::fs::read_to_string(&other).unwrap().contains("other"));
        std::fs::remove_file(&other).unwrap();
        for to in [h.at("notes.txt"), h.at("nowhere")] {
            std::fs::write(h.at("notes.txt"), "mine").unwrap();
            os::link_file(&to, &other).unwrap();
            assert_eq!(h.add(&[".local/bin"]), Ok(Found::Taken { at: at("~/.local/bin/tether") }));
            assert_eq!(h.remove(), 0);
            assert_eq!(std::fs::read_link(&other).unwrap(), to);
            std::fs::remove_file(&other).unwrap();
        }
        // Another Tether that is there: found, and not this one's to take away.
        let second = h.0.join("Second").join(INSIDE);
        h.program(&second, "second");
        os::link_file(&second, &other).unwrap();
        assert_eq!(h.look(&[".local/bin"]), Found::Found { at: at("~/.local/bin/tether") });
        assert_eq!(h.remove(), 0);
        // Gone since: the link leads nowhere, and may be made anew.
        std::fs::remove_dir_all(h.0.join("Second")).unwrap();
        assert_eq!(h.look(&[".local/bin"]), Found::Add { at: at("~/.local/bin/tether") });
        assert_eq!(h.add(&[".local/bin"]), Ok(Found::Found { at: at("~/.local/bin/tether") }));
        assert_eq!(std::fs::read_link(&other).unwrap(), h.exe());
    }

    #[test]
    fn without_a_folder_of_their_own_the_line_is_said() {
        let h = Home::new("line");
        // Folders of a tool, and one that is named from where the shell stands.
        let path = format!("{}:.local/bin:~/.local/bin:", h.path(&[".cargo/bin", ".nvm/versions/node/v1/bin"]));
        let line = |shell: &str| match add(&h.at(""), &h.exe(), &path, shell) {
            Ok(Found::Line { line, file }) => (line, file),
            x => panic!("{x:?}"),
        };
        assert_eq!(line("/bin/zsh"), (at("export PATH=\"$HOME/.local/bin:$PATH\""), at("~/.zshrc")));
        assert_eq!(line("/bin/bash").1, "~/.bash_profile");
        assert_eq!(line("/opt/homebrew/bin/fish"), (at("fish_add_path ~/.local/bin"), at("~/.config/fish/config.fish")));
        assert_eq!(std::fs::read_dir(h.at("")).unwrap().count(), 0, "nothing was made or changed");
        // A file where the folder should be is no folder.
        std::fs::write(h.at("bin"), "").unwrap();
        assert!(matches!(h.look(&["bin"]), Found::Line { .. }));
    }
}
