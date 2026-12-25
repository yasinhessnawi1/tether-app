//! A persona and the rest of Tether, through what the window and paired devices call. One home made
//! up for the whole file: it is set before the library reads anything, and it holds nothing of the
//! person's. No Claude is started.
//!
//!   cargo test --no-default-features --test persona
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use tether_lib::ask::Asks;
use tether_lib::persona::overview::{self, Target};
use tether_lib::persona::tab::Account;
use tether_lib::types::PtySpec;
use tether_lib::{mind, os, persona, pty::PtyManager, remote, sessions, shelf};

const TALK: &str = "11111111-1111-4111-8111-111111111111";
const SHOP: &str = "22222222-2222-4222-8222-222222222222";

struct Fx {
    root: PathBuf,
    /// The persona's folder, as Claude writes it down.
    home: String,
    shop: String,
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn encoded(cwd: &str) -> String {
    cwd.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

/// Every test begins with this, and the first one makes it.
fn fx() -> &'static Fx {
    static FX: OnceLock<Fx> = OnceLock::new();
    FX.get_or_init(|| {
        let root = std::env::temp_dir().join(format!("tether-persona-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        // Its name says nothing of a Tether, so that the folder itself has to be known.
        std::fs::create_dir_all(root.join("files/persona/home")).unwrap();
        std::fs::create_dir_all(root.join("shop")).unwrap();
        let root = os::canonical(&root).unwrap();
        for (name, to) in [("HOME", root.clone()), ("TETHER_CONFIG_DIR", root.join("files")), ("TETHER_CLAUDE_BIN", root.join("no-claude"))] {
            std::env::set_var(name, to);
        }
        std::env::set_var("SHELL", "/bin/sh");
        std::env::remove_var("CLAUDE_CONFIG_DIR");
        assert_eq!(persona::home_dir(), root.join("files/persona/home"));
        let (home, shop) = (root.join("files/persona/home"), root.join("shop"));
        let (home, shop) = (home.to_string_lossy().into_owned(), shop.to_string_lossy().into_owned());
        for (cwd, id, bridge) in [(&home, TALK, "cse_01TALK"), (&shop, SHOP, "cse_01SHOP")] {
            let project = root.join(".claude/projects").join(encoded(cwd));
            write(
                &project.join(format!("{id}.jsonl")),
                &format!("{{\"type\":\"user\",\"message\":{{\"role\":\"user\",\"content\":\"Good morning\"}},\"cwd\":\"{cwd}\"}}\n{{\"type\":\"bridge-session\",\"bridgeSessionId\":\"{bridge}\"}}\n"),
            );
            write(&project.join("memory/note.md"), "A note.");
        }
        Fx { root, home, shop }
    })
}

#[test]
fn it_is_nowhere_else() {
    let fx = fx();
    let mut runs = Command::new("/bin/sleep").arg("60").spawn().unwrap();
    let pid = runs.id();
    write(
        &fx.root.join(format!(".claude/sessions/{pid}.json")),
        &format!("{{\"pid\":{pid},\"sessionId\":\"{TALK}\",\"cwd\":\"{}\",\"bridgeSessionId\":\"session_01TALK\"}}", fx.home),
    );

    let rows = sessions::list_sessions_impl("local").unwrap();
    assert_eq!(rows.iter().map(|r| (r.session_id.as_str(), r.cwd.as_str())).collect::<Vec<_>>(), [(SHOP, fx.shop.as_str())]);
    let bridges = remote::bridge_map_local().unwrap();
    assert_eq!(bridges.iter().map(|b| b.bridge_session_id.as_str()).collect::<Vec<_>>(), ["cse_01SHOP"]);
    let minds = mind::all();
    assert_eq!(minds.iter().flat_map(|m| &m.projects).map(|p| p.name.as_str()).collect::<Vec<_>>(), ["shop"]);

    let ended = sessions::end_impl("local", TALK, pid);
    std::thread::sleep(std::time::Duration::from_millis(200));
    let still = runs.try_wait().unwrap().is_none();
    let _ = runs.kill();
    let _ = runs.wait();
    assert_eq!(ended, Err("Switch it off in its own tab.".into()));
    assert!(still, "it was ended all the same");
}

#[test]
fn nothing_else_opens_in_its_folder() {
    let fx = fx();
    let ptys = PtyManager::default();
    for kind in ["claude", "shell", persona::KIND] {
        for cwd in [fx.home.clone(), format!("{}/", fx.home), "~/files/persona/home".into(), format!("{}/../files/persona/home", fx.shop)] {
            let spec = PtySpec { machine: "local".into(), kind: kind.into(), cwd, env_config_dir: None, args: None, cols: 80, rows: 24 };
            assert!(ptys.open_page(spec.clone(), String::new(), Box::new(|_| {})).is_err(), "{spec:?}");
            assert!(ptys.open_unseen(spec.clone(), String::new()).is_err(), "{spec:?}");
        }
    }
    assert_eq!(ptys.live_count(), 0);
}

#[test]
fn nobody_is_awake_by_itself() {
    fx();
    let all = persona::Personas::new();
    assert!(!persona::is_on(&persona::dir()), "there is no switch file yet");
    all.end_all();
    assert_eq!(std::fs::read_dir(persona::home_dir()).unwrap().count(), 0);
    assert!(!persona::dir().join("on").exists());
}

/// From the files Claude keeps to what the tab shows. The persona's own talk is not among it.
#[test]
fn the_overview_is_made_from_what_is_there() {
    let fx = fx();
    write(&fx.root.join("shop/docs/STATE.md"), "# Shop\n## Now\nThe cart works.\n");
    let (all, ptys, asks) = (persona::Personas::new(), PtyManager::default(), Asks::default());
    let account = Account { name: "Main".into(), config_dir: fx.root.join(".claude").to_string_lossy().into_owned(), logged_in: true };
    // Beside the real folder, which another test looks into.
    let dir = fx.root.join("chosen");
    let look = || {
        let found = overview::gather(&ptys, &asks, None);
        assert!(found.not_reached.is_empty(), "{:?}", found.not_reached);
        all.shown(&persona::Id::Varde, &dir, found, vec![account.clone()], &fx.root.to_string_lossy(), shelf::now())
    };
    let first = look();
    assert_eq!(first.projects.iter().map(|p| (p.name.as_str(), p.folder.as_str(), p.open)).collect::<Vec<_>>(), [("shop", fx.shop.as_str(), false)]);
    assert_eq!((first.overview["projects"].as_array().unwrap().len(), first.overview["hidden_projects"].as_u64()), (0, Some(1)));

    all.tick(&dir, vec![first.projects[0].id.clone()]).unwrap();
    all.choose(&dir, std::slice::from_ref(&account), account.config_dir.clone(), "Varde".into(), "fable".into(), "medium".into()).unwrap();
    let next = look();
    let shop = &next.overview["projects"][0];
    assert_eq!((shop["name"].as_str(), shop["notes"]["now"]["text"].as_str()), (Some("shop"), Some("The cart works.")));
    let session = shop["sessions"][0]["id"].as_str().unwrap();
    assert_eq!((shop["sessions"].as_array().unwrap().len(), &shop["sessions"][0]["title"]), (1, &serde_json::json!("Good morning")));
    assert_eq!(next.places[session], Target::Session { machine: "local".into(), account: account.config_dir.clone(), id: SHOP.into() });
    assert!(next.set_up && !next.can_start && next.problem.is_none());
    assert!(!serde_json::to_string(&next).unwrap().contains(TALK));
}
