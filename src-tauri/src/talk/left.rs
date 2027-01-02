//! The words of tabs that are gone, until their session is opened again. What they mean, and how many are kept, only
//! the page knows (`src/talk/left.ts`): here they are a file of Tether's own, that goes with an uninstall.
use serde_json::Value;
use std::io::ErrorKind::NotFound;
use std::path::Path;

pub const FILE: &str = "drafts.json";
const MOST: usize = 16 * 1024 * 1024;

pub fn read(dir: &Path) -> Value {
    std::fs::read(dir.join(FILE)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_else(|| Value::Array(Vec::new()))
}

pub fn write(dir: &Path, all: &Value) -> Result<(), String> {
    let list = all.as_array().ok_or("this is no list")?;
    if list.is_empty() {
        return match std::fs::remove_file(dir.join(FILE)) {
            Err(e) if e.kind() != NotFound => Err(e.to_string()),
            _ => Ok(()),
        };
    }
    let text = serde_json::to_vec(all).map_err(|e| e.to_string())?;
    if text.len() > MOST {
        return Err("this is too much to keep".into());
    }
    crate::peer::store::write_private(&dir.join(FILE), &text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn what_was_written_is_kept_for_the_person_alone_and_goes_when_it_is_empty() {
        let dir = std::env::temp_dir().join(format!("tether-left-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(read(&dir), json!([]));
        write(&dir, &json!([{ "draft": "half a line" }])).unwrap();
        assert_eq!(read(&dir)[0]["draft"], "half a line");
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(dir.join(FILE)).unwrap().permissions()) & 0o777, 0o600);
        assert!(write(&dir, &json!("x")).is_err());
        write(&dir, &json!([])).unwrap();
        assert!(!dir.join(FILE).exists());
        write(&dir, &json!([])).unwrap();
        std::fs::write(dir.join(FILE), "broken").unwrap();
        assert_eq!(read(&dir), json!([]));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
