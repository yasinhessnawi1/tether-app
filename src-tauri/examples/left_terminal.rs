//! For install-smoke.sh: leaves one open terminal behind, as a Tether that quits does, and
//! prints the process id of its shell. Usage: left_terminal <tether program>
use tether_lib::{keeper, pty::PtyManager, types::PtySpec};

fn main() -> Result<(), String> {
    #[cfg(windows)]
    tether_lib::os::keep_handles();
    let exe = std::env::args().nth(1).ok_or("usage: left_terminal <tether program>")?;
    // This example is not Tether, which is what holds a terminal on Windows.
    std::env::set_var("TETHER_HOLDER", &exe);
    let ptys = PtyManager::default();
    let spec = PtySpec { machine: "local".into(), kind: "shell".into(), cwd: "~".into(), env_config_dir: None, args: None, cols: 80, rows: 24 };
    let id = ptys.open(spec, String::new(), Box::new(|_| ()))?;
    let pid = ptys.pid(&id).ok_or("the shell has no process id")?;
    keeper::leave(&ptys, exe.as_ref())?;
    println!("{pid}");
    // Not dropped: that would end its terminals.
    std::process::exit(0);
}
