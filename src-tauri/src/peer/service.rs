//! What a paired machine may ask of this one: the commands the page has, always for this
//! machine itself.

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use iroh::EndpointId;
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;

use super::net::Service;
use crate::pty::PtyManager;
use crate::{fsops, profiles, remote, sessions, switch};

const HERE: &str = "local";
/// The parameters are not understood. What was in them is not repeated.
pub const OTHER_VERSION: &str = "The Tether on the other machine is older or newer than this one. Update both.";

pub struct Local {
    pub ptys: PtyManager,
}

/// The parameters of a request, by name.
struct Params(Value);

impl Params {
    fn get<T: DeserializeOwned>(&self, name: &str) -> Result<T, String> {
        serde_json::from_value(self.0.get(name).cloned().unwrap_or(Value::Null)).map_err(|e| format!("{name}: {e}"))
    }

    fn text(&self, name: &str) -> Result<String, String> {
        self.get(name)
    }
}

fn reply<T: Serialize>(r: Result<T, String>) -> Result<Value, String> {
    serde_json::to_value(r?).map_err(|e| e.to_string())
}

impl Service for Local {
    fn call(&self, from: &EndpointId, method: &str, params: Value) -> Result<Value, String> {
        let p = Params(params);
        match method {
            "list_sessions" => reply(sessions::list_sessions_impl(HERE)),
            "session_end" => reply(sessions::end_impl(HERE, &p.text("id")?, p.get("pid")?)),
            "session_scan_notes" => reply(Ok(sessions::scan_notes(HERE))),
            "list_profiles" => reply(profiles::list_profiles_with(HERE, p.get("force")?)),
            "profile_dirs" => reply(profiles::profile_dirs(HERE)),
            "add_profile" => reply(profiles::add_profile_impl(HERE, &p.text("configDir")?, &p.text("name")?)),
            "remove_profile" => reply(profiles::remove_profile_impl(HERE, &p.text("configDir")?)),
            "note_sign_in" => reply(profiles::note_sign_in_by(Some(from.to_string()), p.get("envConfigDir")?)),
            "sign_out_added" => reply(profiles::sign_out_of(Some(&from.to_string()))),
            "bridge_map" => reply(remote::bridge_map_impl(HERE)),
            "set_remote_control" => reply(remote::set_remote_control_impl(HERE, p.get("envConfigDir")?, p.get("on")?)),
            "switch_sets" => reply(crate::carry::switch_sets_impl(HERE)),
            "set_switch_sets" => reply(crate::carry::set_switch_sets_impl(HERE, p.get("sets")?)),
            "session_switch_account" => {
                reply(switch::switch_account_impl(HERE, &p.text("transcriptPath")?, &p.text("toConfigDir")?))
            }
            "fs_home" => reply(fsops::fs_home_impl(HERE)),
            "fs_list" => reply(fsops::fs_list_limited(HERE, &p.text("path")?, p.get("limit")?)),
            "fs_stat" => reply(fsops::fs_stat_impl(HERE, &p.text("path")?)),
            "fs_read_text" => reply(fsops::fs_read_text_impl(HERE, &p.text("path")?, p.get("maxBytes")?)),
            "fs_write_text" => {
                let expected = fsops::Expected { mtime_ms: p.get("mtimeMs")?, size: p.get("size")? };
                reply(fsops::fs_write_text_checked(HERE, &p.text("path")?, &p.text("text")?, expected))
            }
            "fs_read_part" => {
                let (stamp, bytes) = fsops::read_part(&p.text("path")?, p.get("offset")?, p.get("len")?)?;
                reply(Ok((stamp, STANDARD.encode(bytes))))
            }
            "move_step" => crate::moving::serve(p.0),
            "room_step" => {
                let step = serde_json::from_value(p.0).map_err(|_| OTHER_VERSION)?;
                self.ptys.lent().serve(&self.ptys, step)
            }
            "shelf_step" => {
                let step = serde_json::from_value(p.0).map_err(|_| OTHER_VERSION)?;
                crate::shelf::step(&self.ptys, step)
            }
            "news_step" => {
                let step = serde_json::from_value(p.0).map_err(|_| OTHER_VERSION)?;
                crate::news::step(&self.ptys, step)
            }
            "ask_step" => {
                let step = serde_json::from_value(p.0).map_err(|_| OTHER_VERSION)?;
                crate::ask::step(&self.ptys, step)
            }
            "talk_step" => {
                let step = serde_json::from_value(p.0).map_err(|_| OTHER_VERSION)?;
                crate::talk::far::step(&self.ptys, &from.to_string(), step)
            }
            "drive_step" => {
                let step = serde_json::from_value(p.0).map_err(|_| OTHER_VERSION)?;
                crate::drive::step(&self.ptys, step)
            }
            "own_step" => {
                let step = serde_json::from_value(p.0).map_err(|_| OTHER_VERSION)?;
                reply(crate::own::here().answer(from, step))
            }
            "notes_step" => {
                let step = serde_json::from_value(p.0).map_err(|_| OTHER_VERSION)?;
                reply(crate::notes::here().answer(from, step))
            }
            "settings_step" => {
                let step = serde_json::from_value(p.0).map_err(|_| OTHER_VERSION)?;
                crate::settings::answer(from, step)
            }
            "about" => reply(Ok(super::About::here())),
            "disk" => reply(Ok(crate::disk::here())),
            "pty_list" => reply(Ok(self.ptys.list_here())),
            "pty_kill" => reply(self.ptys.kill(&p.text("id")?)),
            _ => Err(format!("The Tether on the other machine does not know \"{method}\". Update it.")),
        }
    }

    fn terminals(&self) -> Option<PtyManager> {
        Some(self.ptys.clone())
    }
}
