// The app's own commands, declared so that they are permissions like any plugin's: only
// a window whose capability lists `allow-<command>` may call them. Without this list
// every page with a local origin could call every command, `pty_open` included.
//
// Three lists must name the same commands: this one, `generate_handler!` in src/app.rs
// and capabilities/default.json. A unit test in src/app.rs compares them.
#[cfg(feature = "gui")]
const COMMANDS: &[&str] = &[
    "frontend_log",
    "app_env",
    "app_exit",
    "app_quit_claim",
    "app_quit_keep",
    "list_machines",
    "add_machine",
    "remove_machine",
    "ssh_config_hosts",
    "list_profiles",
    "add_profile",
    "remove_profile",
    "list_sessions",
    "session_scan_notes",
    "pty_open",
    "pty_list",
    "pty_attach",
    "pty_running",
    "pty_kill_on",
    "pty_adopt",
    "pty_let_go",
    "peer_find",
    "peer_answer",
    "peer_new_code",
    "peer_wait",
    "peer_withdraw",
    "peer_list",
    "note_sign_in",
    "peer_remove",
    "machine_about",
    "pty_note",
    "pty_write",
    "pty_resize",
    "pty_kill",
    "pty_ack",
    "pty_pid",
    "pty_seen",
    "clipboard_write",
    "fs_home",
    "fs_list",
    "fs_read_text",
    "fs_write_text",
    "fs_local_path",
    "fs_stat",
    "fs_download",
    "export_pdf",
    "session_switch_account",
    "bridge_map",
    "set_remote_control",
    "remote_view_show",
    "remote_view_place",
    "remote_view_hide",
    "remote_view_close",
    "remote_view_url",
    "remote_view_navigate",
    "local_port_open",
    "idea_place",
    "memory_look",
    "update_state",
    "update_check",
    "update_restart",
    "update_shown",
    "notch_state",
    "notch_answer",
    "notch_height",
    "notch_later",
    "notch_open",
    "notch_say",
    "notch_hush",
];

fn main() {
    #[cfg(feature = "gui")]
    {
        let attributes = tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(COMMANDS));
        tauri_build::try_build(attributes).expect("failed to run tauri-build");
    }
}
