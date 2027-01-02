// Only the program with a window: the one for the terminal would have no terminal to write to.
#![cfg_attr(all(not(debug_assertions), feature = "gui"), windows_subsystem = "windows")]

fn main() {
    #[cfg(windows)]
    tether_lib::os::keep_handles();
    #[cfg(unix)]
    tether_lib::link::through();
    let args: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    // A Claude Code from before May 2026 knows no arguments of a hook. It asks in its terminal, and
    // starts no second Tether.
    #[cfg(windows)]
    if args.is_empty() && std::env::var_os(tether_lib::ask::TAB).is_some() && std::env::var_os("CLAUDE_PROJECT_DIR").is_some() {
        return;
    }
    #[cfg(feature = "gui")]
    if args.iter().any(|a| a == "--selftest") {
        std::process::exit(tether_lib::selftest::run());
    }
    if args.first().is_some_and(|a| a == "--ask") {
        std::process::exit(tether_lib::ask::run(args.get(1).map(String::as_str)));
    }
    if args.first().is_some_and(|a| a == "--guard") {
        std::process::exit(tether_lib::guard::run(args.get(1).map(String::as_str)));
    }
    // The programs of a persona. Each gets the path of its door, as it is.
    #[cfg(unix)]
    {
        let raw: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
        let door = |n: usize| std::path::PathBuf::from(raw.get(n).cloned().unwrap_or_default());
        match (args.first().map(String::as_str), args.get(1).map(String::as_str)) {
            (Some("--persona-hook"), _) => std::process::exit(tether_lib::persona::hook::run(&door(1))),
            (Some("--persona-tools"), _) => std::process::exit(tether_lib::persona::tools::run(&door(1))),
            (Some("--status-line"), Some("persona")) => std::process::exit(tether_lib::persona::hook::status(&door(2))),
            _ => {}
        }
    }
    if args.first().is_some_and(|a| a == "--status-line") {
        std::process::exit(tether_lib::limits::run());
    }
    if args.first().is_some_and(|a| a == "--room") {
        std::process::exit(tether_lib::room::run(args.get(1).map(String::as_str)));
    }
    if args.first().is_some_and(|a| a == "app") {
        std::process::exit(tether_lib::drive::run(args.get(1).cloned()));
    }
    if args.first().is_some_and(|a| a == "--keeper") {
        let path = std::env::args_os().nth(2).unwrap_or_default();
        std::process::exit(tether_lib::keeper::run(path.as_ref()));
    }
    #[cfg(windows)]
    if args.first().is_some_and(|a| a == "--hold") {
        std::process::exit(tether_lib::hold::run());
    }
    if args.first().is_some_and(|a| a == "--swap") {
        std::process::exit(tether_lib::update::run_swap(&args[1..]));
    }
    #[cfg(all(windows, feature = "gui"))]
    if args.first().is_some_and(|a| a == "--no-word") {
        std::process::exit(tether_lib::word::remove());
    }
    #[cfg(all(windows, feature = "gui"))]
    if args.first().is_some_and(|a| a == "--gone") {
        std::process::exit(tether_lib::cli::gone());
    }
    // A program with a window has no terminal of its own: it says and asks in the one it was typed in.
    #[cfg(all(windows, feature = "gui"))]
    if args.first().is_some_and(|a| !a.starts_with('-')) {
        tether_lib::os::use_terminal();
    }
    if let Some(code) = tether_lib::cli::run(&args) {
        std::process::exit(code);
    }
    #[cfg(feature = "gui")]
    tether_lib::app::run()
}
