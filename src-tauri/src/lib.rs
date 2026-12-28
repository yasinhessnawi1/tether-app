//! Tether backend: session discovery, PTYs, files, PDF export, paired machines.
//!
//! Without the `gui` feature there is no window, for servers: the same program, driven from
//! the command line and by paired machines.

#[cfg(feature = "gui")]
pub mod app;
pub mod again;
pub mod ask;
pub mod autostart;
pub mod call;
pub mod carry;
pub mod cli;
pub mod desk;
pub mod disk;
pub mod drive;
#[cfg(feature = "gui")]
pub mod picture;
pub mod fsops;
pub mod form;
pub mod framed;
pub mod gate;
pub mod goahead;
pub mod guard;
#[cfg(feature = "gui")]
pub mod idea;
#[cfg(any(feature = "gui", test))]
pub mod prs;
#[cfg(any(windows, test))]
pub mod hold;
#[cfg_attr(not(unix), path = "keeper_windows.rs")]
pub mod keeper;
pub mod machines;
pub mod lent;
pub mod limits;
#[cfg(feature = "gui")]
pub mod memory;
#[cfg(feature = "gui")]
pub mod notch;
#[cfg(feature = "gui")]
pub mod dictate;
#[cfg(any(all(target_os = "macos", feature = "gui"), test))]
pub mod ear;
#[cfg(feature = "gui")]
pub mod speech;
#[cfg(any(feature = "gui", test))]
pub mod pdf;
pub mod os;
pub mod over_ssh;
pub mod own;
pub mod peer;
pub mod persona;
pub mod profiles;
pub mod pty;
pub mod remote;
#[cfg(feature = "gui")]
pub mod remote_view;
pub mod replay;
#[cfg(feature = "gui")]
pub mod selftest;
#[cfg(any(feature = "gui", test))]
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub mod served;
pub mod sessions;
pub mod settings;
pub mod news;
pub mod shelf;
#[cfg(any(feature = "gui", test))]
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub mod source;
pub mod ssh;
pub mod ssh_back;
pub mod hears;
pub mod standing;
pub mod status;
pub mod switch;
pub mod mind;
pub mod moving;
pub mod parcel;
pub mod plain;
pub mod room;
pub mod talk;
pub mod telegram;
pub mod tty;
pub mod types;
pub mod unseen;
pub mod update;
pub mod util;
#[cfg(all(windows, feature = "gui"))]
pub mod word;
pub mod link;
pub mod written;
