//! Keeping terminals when Tether quits, on Windows. They are in processes of their own already
//! (see `hold`), so Tether only has to let go of them, and the next one connects again.

use std::path::Path;
use std::time::{Duration, Instant};

use crate::hold::{self, Held, Refused};
use crate::machines;
use crate::pty::PtyManager;

/// The Tether before this one may still be on its way out.
const WAIT: Duration = Duration::from_secs(3);

pub fn leave(mgr: &PtyManager, _: &Path) -> Result<(), String> {
    mgr.leave_all();
    Ok(())
}

/// Connects to every terminal that no other Tether has. Returns how many came.
pub fn claim(mgr: &PtyManager) -> usize {
    let until = Instant::now() + WAIT;
    let mut found = Vec::new();
    for address in hold::all(&machines::config_dir()) {
        loop {
            match Held::attach(address.clone()) {
                Ok(one) => found.push(one),
                Err(Refused::Busy) if Instant::now() < until => {
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                }
                Err(Refused::Busy) => eprintln!("terminals: another Tether has the one of process {}", address.holder),
                Err(Refused::Gone(e)) => eprintln!("terminals: process {} does not answer: {e}", address.holder),
            }
            break;
        }
    }
    let n = found.len();
    mgr.adopt_held(found);
    n
}

/// Another system's way of keeping.
pub fn run(_: &Path) -> i32 {
    1
}
