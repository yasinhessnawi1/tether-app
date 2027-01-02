//! Shapes shared with the frontend (src/api.ts). CONTRACT FILE.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Machine {
    pub id: String,
    pub label: String,
    /// "local" | "ssh"
    pub kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub machine: String,
    pub name: String,
    pub config_dir: String,
    /// What to export as CLAUDE_CONFIG_DIR when running claude for this profile; None = leave it unset.
    pub env_config_dir: Option<String>,
    pub logged_in: bool,
    pub email: Option<String>,
    pub org: Option<String>,
    pub plan: Option<String>,
    /// True only for accounts added in Tether (its own config file).
    #[serde(default)]
    pub removable: bool,
    /// True for the account that is active in AccountDeck.
    #[serde(default)]
    pub active: bool,
    /// Tether starts this account's sessions with Remote Control on (the default;
    /// the opt-out is kept in Tether's own config, never in the Claude config dir).
    #[serde(default = "default_true")]
    pub remote_control: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveInfo {
    pub pid: u32,
    pub status: String,
    pub kind: String,
    pub name: Option<String>,
    /// Background sessions only: the id `claude attach` takes.
    #[serde(default)]
    pub job_id: Option<String>,
    /// The Remote Control session this process hosts (registry `bridgeSessionId`),
    /// e.g. `session_01…`; the claude.ai URL is `https://claude.ai/code/<id>`.
    #[serde(default)]
    pub bridge_session_id: Option<String>,
    /// When `status` last changed, in ms since the epoch. An older machine does not say it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_at: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    pub machine: String,
    pub profile_name: String,
    pub config_dir: String,
    pub env_config_dir: Option<String>,
    pub session_id: String,
    pub cwd: String,
    pub title: String,
    pub last_prompt: Option<String>,
    pub git_branch: Option<String>,
    /// ms since epoch
    pub updated_at: u64,
    pub size_bytes: u64,
    pub transcript_path: String,
    pub live: Option<LiveInfo>,
    /// Config dirs of every profile whose projects folder reaches this transcript.
    #[serde(default)]
    pub reachable_from: Vec<String>,
    /// The session's folder does not exist. On an ssh machine this is known from
    /// the second scan of the session on.
    #[serde(default)]
    pub cwd_missing: bool,
    /// The Remote Control session linked to this conversation: the live process's
    /// registry entry when it runs, else the transcript's last `bridge-session` record.
    #[serde(default)]
    pub bridge_session_id: Option<String>,
    /// The conversation stopped at a usage limit and nothing has been answered since.
    /// It stays set after `resets_at`; whether it still holds is the reader's clock.
    #[serde(default)]
    pub limit: Option<SessionLimit>,
    /// A program asked Claude (`claude -p`); no person sat at it. False when not known.
    #[serde(default)]
    pub program: bool,
    /// The folder of the project: that of the main checkout, for a worktree. None: it is `cwd`, or the
    /// machine does not tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// Where its repository comes from, as "host/owner/name", so that it is the same on every machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SessionLimit {
    /// "5-hour limit", "weekly limit", or a model's own.
    pub label: String,
    /// The whole account is limited, not one model of it.
    pub account_wide: bool,
    /// ms since epoch; some limits come without a time.
    pub resets_at: Option<u64>,
    /// ms since epoch
    pub hit_at: u64,
    /// The account that is limited, only when that is certain: transcripts do not
    /// name it, and a transcript can be shared by several accounts.
    pub config_dir: Option<String>,
}

/// One known Remote Control session: where it runs, or last ran.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BridgeEntry {
    pub bridge_session_id: String,
    pub machine: String,
    pub profile_name: String,
    pub config_dir: String,
    pub env_config_dir: Option<String>,
    pub session_id: String,
    pub cwd: String,
    /// The hosting process, when the registry names one.
    pub pid: Option<u32>,
    /// That process is alive (checked by pid and start time).
    pub live: bool,
    /// "registry" (a `sessions/<pid>.json` file) or "transcript" (a `bridge-session` record).
    pub source: String,
    /// ms since epoch: registry update time, or the transcript's mtime.
    pub updated_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    /// ms since epoch
    pub mtime: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PtySpec {
    pub machine: String,
    /// "claude" | "shell" | "persona", which only `persona` itself opens
    pub kind: String,
    pub cwd: String,
    #[serde(default)]
    pub env_config_dir: Option<String>,
    #[serde(default)]
    pub args: Option<Vec<String>>,
    /// Who says the words after "--" in `args`. None: nobody, see `guard`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<crate::guard::By>,
    pub cols: u16,
    pub rows: u16,
}

/// A terminal that a page can attach to.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PtyInfo {
    pub id: String,
    /// what the page that opened it left for the page that shows it next
    pub note: String,
    /// a page has it on screen, here or on a paired machine
    #[serde(default)]
    pub shown: bool,
    /// of the program, on the machine that runs it; versions before 0.5 do not tell
    #[serde(default)]
    pub pid: Option<u32>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PtyEvent {
    /// base64 (standard alphabet) of raw PTY bytes
    Data { data: String },
    /// Everything a terminal of this size has shown so far, for one that starts empty
    Replay { data: String, cols: u16, rows: u16 },
    Exit { code: Option<i32> },
    /// Another device shows this terminal now; its program runs on
    Taken,
    /// The description of what runs in it. `anew`: it has just taken the place of the program before
    Runs { note: String, anew: bool },
}
