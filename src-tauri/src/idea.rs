//! The place for something new: its folder, and the guide its notes are made from.

use std::path::{Component, Path};

use serde::Serialize;

use crate::os::Text;
use crate::{machines, util};

const GUIDE: &str = include_str!("../guide/ADOPT.md");

#[derive(Debug, Serialize, PartialEq)]
pub struct Place {
    /// Nothing is in it yet.
    fresh: bool,
    /// Where the guide is.
    guide: String,
}

/// Makes the folder when it is not there. Nothing in one that is there is touched.
fn place(home: &Path, config: &Path, folder: &str) -> Result<Place, String> {
    let dir = Path::new(folder);
    let inside = dir.strip_prefix(home).is_ok_and(|r| r.components().next().is_some() && r.components().all(|c| matches!(c, Component::Normal(_))));
    if !inside || folder.chars().any(char::is_control) {
        return Err("Choose a folder inside your home folder.".into());
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("{folder}: {e}"))?;
    let mut files = std::fs::read_dir(dir).map_err(|e| format!("{folder}: {e}"))?;
    let fresh = files.all(|f| f.is_ok_and(|f| f.file_name() == ".DS_Store"));
    Ok(Place { fresh, guide: guide(config)? })
}

/// Writes the guide into Tether's own folder and says where it is.
fn guide(config: &Path) -> Result<String, String> {
    let guide = config.join("guide.md");
    std::fs::create_dir_all(config).and_then(|_| std::fs::write(&guide, GUIDE)).map_err(|e| format!("{}: {e}", guide.display()))?;
    Ok(guide.text())
}

#[tauri::command]
pub async fn idea_place(folder: String) -> Result<Place, String> {
    tauri::async_runtime::spawn_blocking(move || place(Path::new(&util::home()), &machines::config_dir(), &folder)).await.map_err(|e| e.to_string())?
}

/// Only the guide, for a project that is there already, wherever it lies. Nothing in it is touched.
#[tauri::command]
pub async fn idea_guide() -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(|| guide(&machines::config_dir())).await.map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_made_inside_home_only_and_left_alone_when_it_is_there() {
        let home = std::env::temp_dir().join(format!("tether-idea-{}", std::process::id()));
        let conf = home.join("conf");
        let at = |f: &str| place(&home, &conf, f);
        let new = format!("{}/dev/new thing", home.display());
        assert!(at(&new).unwrap().fresh);
        std::fs::write(format!("{new}/a"), "x").unwrap();
        let again = at(&new).unwrap();
        assert!(!again.fresh);
        assert_eq!(std::fs::read_to_string(format!("{new}/a")).unwrap(), "x");
        assert!(std::fs::read_to_string(again.guide).unwrap().contains("docs.py"));
        for bad in ["/etc/x".to_string(), "dev/x".into(), home.display().to_string(), format!("{}/../x", home.display()), format!("{new}\n")] {
            assert!(at(&bad).is_err(), "{bad:?}");
        }
        // the guide alone asks for no place
        assert!(std::fs::read_to_string(guide(&home.join("other")).unwrap()).unwrap().contains("docs.py"));
        std::fs::remove_dir_all(home).unwrap();
    }
}
