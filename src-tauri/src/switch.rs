//! Continue a session under another Claude account.
//!
//! A session's transcript lives in the config dir of the account that started
//! it. To resume it under another account the transcript is hard-linked into
//! that account's projects folder, so both accounts append to the same file
//! and the session keeps its id and history.
use crate::os::Text;
use crate::{os, peer, ssh, util};
use serde_json::json;
use std::path::{Path, PathBuf};

pub(crate) fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::metadata(a), std::fs::metadata(b)) {
        (Ok(x), Ok(y)) => os::file_id(a, &x) == os::file_id(b, &y),
        _ => false,
    }
}

/// The session's side folder (`<id>/`: subagent transcripts, stored tool results)
/// may exist on either side, depending on which account first needed it. When
/// exactly one side has it, the other gets a symlink; two real folders are left alone.
pub(crate) fn link_side_folder(a: &Path, b: &Path) {
    let absent = |p: &Path| std::fs::symlink_metadata(p).is_err();
    if a.is_dir() && absent(b) {
        let _ = os::link_dir(a, b);
    } else if b.is_dir() && absent(a) {
        let _ = os::link_dir(b, a);
    }
}

const REMOTE_SWITCH: &str = r#"
[ -f "$src" ] || { echo "no such transcript: $src" >&2; exit 1; }
proj=$(basename "$(dirname "$src")"); f=$(basename "$src"); d="$to/projects/$proj"
mkdir -p "$d" || exit 1
if [ -e "$d/$f" ]; then
  [ "$d/$f" -ef "$src" ] || { echo "$d/$f exists and is a different file" >&2; exit 1; }
else
  ln "$src" "$d/$f" 2>/dev/null || ln -s "$src" "$d/$f" || exit 1
fi
a="${src%.jsonl}"; b="$d/$(basename "$a")"
if [ -d "$a" ] && [ ! -e "$b" ] && [ ! -L "$b" ]; then ln -s "$a" "$b"
elif [ -d "$b" ] && [ ! -e "$a" ] && [ ! -L "$a" ]; then ln -s "$b" "$a"
fi
printf '@@TETHER\n%s' "$d/$f"
"#;

/// The reply after the marker line; anything the remote shell's start-up files
/// printed before it is dropped.
fn after_marker(out: &[u8]) -> Option<String> {
    const MARK: &[u8] = b"@@TETHER\n";
    let at = out.windows(MARK.len()).rposition(|w| w == MARK)?;
    let v = String::from_utf8_lossy(&out[at + MARK.len()..]).trim().to_string();
    Some(v).filter(|v| !v.is_empty())
}

/// Returns the transcript's path inside `to_config_dir`.
pub fn switch_account_impl(machine: &str, transcript_path: &str, to_config_dir: &str) -> Result<String, String> {
    if let Some(r) = peer::ask(machine, "session_switch_account", json!({ "transcriptPath": transcript_path, "toConfigDir": to_config_dir })) {
        return r;
    }
    if transcript_path.is_empty() {
        return Err("This session has no transcript on disk yet.".into());
    }
    if to_config_dir.trim().is_empty() {
        return Err("No account folder was given.".into());
    }
    if !ssh::is_local(machine) {
        let script = format!(
            "src={}; to={}{REMOTE_SWITCH}",
            ssh::sh_quote(transcript_path),
            ssh::sh_quote(to_config_dir.trim_end_matches('/')),
        );
        let out = ssh::run_remote(machine, &script, None)?;
        return after_marker(&out)
            .ok_or_else(|| format!("{machine}: unexpected reply to the account switch"));
    }

    let given = PathBuf::from(util::expand_tilde(transcript_path));
    let file = given.file_name().ok_or("bad transcript path")?.to_owned();
    let project = given
        .parent()
        .and_then(|p| p.file_name())
        .ok_or("bad transcript path")?
        .to_owned();
    let src = os::canonical(&given).map_err(|e| format!("{}: {e}", given.display()))?;
    if !src.is_file() {
        return Err(format!("{} is not a transcript file", src.display()));
    }
    let dest_dir = PathBuf::from(util::expand_tilde(to_config_dir)).join("projects").join(project);
    let dest = dest_dir.join(&file);

    if std::fs::symlink_metadata(&dest).is_ok() {
        if !same_file(&dest, &src) {
            return Err(format!("{} already exists and is a different file", dest.display()));
        }
    } else {
        std::fs::create_dir_all(&dest_dir).map_err(|e| format!("{}: {e}", dest_dir.display()))?;
        std::fs::hard_link(&src, &dest)
            .or_else(|_| os::link_file(&src, &dest))
            .map_err(|e| format!("could not share the transcript: {e}"))?;
    }

    // Also on the already-linked path: the folder may have appeared since.
    if let (Some(stem), Some(src_parent)) = (given.file_stem(), src.parent()) {
        link_side_folder(&src_parent.join(stem), &dest_dir.join(stem));
    }
    Ok(dest.text())
}

#[cfg_attr(feature = "gui", tauri::command)]
pub async fn session_switch_account(machine: String, transcript_path: String, to_config_dir: String) -> Result<String, String> {
    // Links files and, for a remote, waits on ssh: not on an async worker.
    tokio::task::spawn_blocking(move || {
        switch_account_impl(&machine, &transcript_path, &to_config_dir)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machines::tests::temp_dir;
    use std::process::Command;

    const ID: &str = "11111111-2222-3333-4444-555555555555";

    fn setup(tag: &str) -> (PathBuf, PathBuf, PathBuf) {
        let root = crate::os::canonical(temp_dir(tag)).unwrap();
        let a = root.join("a");
        let b = root.join("b");
        std::fs::create_dir_all(a.join("projects/-p")).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(a.join(format!("projects/-p/{ID}.jsonl")), "{}\n").unwrap();
        (root, a, b)
    }

    #[test]
    fn local_switch_links_and_shares_the_side_folder_both_ways() {
        let (root, a, b) = setup("switch");
        let src = a.join(format!("projects/-p/{ID}.jsonl"));
        let dest = switch_account_impl("local", &src.text(), &b.text()).unwrap();
        assert_eq!(dest, b.join(format!("projects/-p/{ID}.jsonl")).text());
        assert!(same_file(Path::new(&dest), &src));
        assert!(std::fs::symlink_metadata(b.join(format!("projects/-p/{ID}"))).is_err());

        // The side folder appears under B; switching back must share it with A.
        std::fs::create_dir_all(b.join(format!("projects/-p/{ID}/subagents"))).unwrap();
        let back = switch_account_impl("local", &dest, &a.text()).unwrap();
        assert_eq!(back, src.text());
        assert!(a.join(format!("projects/-p/{ID}/subagents")).is_dir());

        // A different file with the same name is never replaced.
        let c = root.join("c");
        std::fs::create_dir_all(c.join("projects/-p")).unwrap();
        std::fs::write(c.join(format!("projects/-p/{ID}.jsonl")), "other\n").unwrap();
        assert!(switch_account_impl("local", &src.text(), &c.text()).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    fn run_remote_script(src: &Path, to: &Path) -> (bool, Vec<u8>) {
        let script = format!(
            "echo banner from a start-up file\nsrc={}; to={}{REMOTE_SWITCH}",
            ssh::sh_quote(&src.text()),
            ssh::sh_quote(&to.text()),
        );
        let out = Command::new("sh").arg("-c").arg(script).output().unwrap();
        (out.status.success(), out.stdout)
    }

    #[cfg(unix)]
    #[test]
    fn remote_script_frames_its_reply_and_refuses_a_missing_transcript() {
        let (root, a, b) = setup("switch-sh");
        let src = a.join(format!("projects/-p/{ID}.jsonl"));
        let (ok, out) = run_remote_script(&src, &b);
        assert!(ok);
        let dest = b.join(format!("projects/-p/{ID}.jsonl"));
        assert_eq!(after_marker(&out).unwrap(), dest.text());
        assert!(same_file(&dest, &src));

        // Second run on the linked path: side folder made under B is shared with A.
        std::fs::create_dir_all(b.join(format!("projects/-p/{ID}"))).unwrap();
        let (ok, _) = run_remote_script(&dest, &a);
        assert!(ok);
        assert!(a.join(format!("projects/-p/{ID}")).is_dir());

        let gone = a.join("projects/-p/99999999-2222-3333-4444-555555555555.jsonl");
        let c = root.join("c");
        let (ok, out) = run_remote_script(&gone, &c);
        assert!(!ok);
        assert!(after_marker(&out).is_none());
        assert!(std::fs::symlink_metadata(c.join("projects/-p/99999999-2222-3333-4444-555555555555.jsonl")).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}
