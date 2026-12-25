//! What a persona has used, by list price, as Claude's own status line says it. It is only counted
//! and shown; nothing is held back by it.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::{said, Id};

const FILE: &str = "usage.json";
/// Days that are kept.
const DAYS: usize = 60;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Used {
    pub usd: f64,
    /// Turns that were answered.
    pub turns: u64,
}

/// By day, by the clock of this computer.
type Usage = BTreeMap<String, BTreeMap<Id, Used>>;

pub fn today(dir: &Path, id: &Id, now: u64) -> Result<Used, String> {
    let all: Usage = super::read(&dir.join(FILE))?;
    Ok(all.get(&said::day(now)).and_then(|d| d.get(id)).copied().unwrap_or_default())
}

/// Gives what was used today. Under `files`.
pub fn add(dir: &Path, id: &Id, more: Used, now: u64) -> Result<Used, String> {
    let file = dir.join(FILE);
    let mut all: Usage = super::read(&file)?;
    let one = all.entry(said::day(now)).or_default().entry(id.clone()).or_default();
    one.usd += more.usd;
    one.turns += more.turns;
    let is = *one;
    while all.len() > DAYS {
        all.pop_first();
    }
    super::write(&file, &all)?;
    Ok(is)
}

/// Claude says what a whole conversation has cost so far, also when it goes on in a new process. This
/// makes of it what is new.
#[derive(Clone, Copy, Debug, Default)]
pub struct Meter {
    /// Up to here it is counted.
    counted: f64,
    /// The conversation is older than this process, and nothing was heard in it yet.
    old: bool,
}

impl Meter {
    /// `before`: for a conversation that goes on, what it had cost.
    pub fn new(goes_on: bool, before: Option<f64>) -> Meter {
        Meter { counted: before.unwrap_or(0.0), old: goes_on }
    }

    /// `unused`: no turn has begun in this process, so nothing of `total` can be from it.
    pub fn heard(&mut self, total: f64, unused: bool) -> f64 {
        if !total.is_finite() || total < 0.0 {
            return 0.0;
        }
        // Less than before: Claude has begun to count anew.
        if (std::mem::take(&mut self.old) && unused) || total < self.counted {
            self.counted = if unused { total } else { 0.0 };
        }
        let new = total - self.counted;
        self.counted = total;
        new
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machines::tests::temp_dir;

    const NOW: u64 = 1_798_231_200_000;
    const DAY: u64 = 24 * 3_600_000;

    #[test]
    fn the_count_is_the_difference() {
        let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-9, "{a} {b}");
        // A new conversation begins at nothing.
        let mut m = Meter::new(false, None);
        near(m.heard(0.0, true), 0.0);
        near(m.heard(0.12, false), 0.12);
        near(m.heard(0.12, false), 0.0);
        near(m.heard(0.42, false), 0.30);
        // One that goes on may begin with what it had cost.
        let mut m = Meter::new(true, Some(0.42));
        near(m.heard(0.42, true), 0.0);
        near(m.heard(0.50, false), 0.08);
        // Something was used in it elsewhere: that was counted there, or nobody knows of it.
        near(Meter::new(true, Some(0.42)).heard(0.60, true), 0.0);
        // Nothing was heard before its first turn: the last known sum counts.
        near(Meter::new(true, Some(0.42)).heard(0.50, false), 0.08);
        // Or it begins at nothing again.
        let mut m = Meter::new(true, Some(0.42));
        near(m.heard(0.0, true), 0.0);
        near(m.heard(0.05, false), 0.05);
        near(Meter::new(true, Some(0.42)).heard(0.05, false), 0.05);
        for odd in [f64::NAN, f64::INFINITY, -1.0] {
            near(Meter::new(false, None).heard(odd, false), 0.0);
        }
    }

    #[test]
    fn it_is_kept_by_day_and_not_for_ever() {
        let dir = temp_dir("persona-usage");
        assert_eq!(today(&dir, &Id::Varde, NOW), Ok(Used::default()));
        for n in 0..70 {
            add(&dir, &Id::Varde, Used { usd: 0.5, turns: 1 }, NOW + n * DAY).unwrap();
        }
        let last = NOW + 69 * DAY;
        assert_eq!(add(&dir, &Id::Varde, Used { usd: 0.25, turns: 0 }, last), Ok(Used { usd: 0.75, turns: 1 }));
        assert_eq!(today(&dir, &Id::Varde, last), Ok(Used { usd: 0.75, turns: 1 }));
        assert_eq!(today(&dir, &Id::Keeper(super::super::ProjectId::new()), last), Ok(Used::default()));
        assert_eq!(today(&dir, &Id::Varde, NOW), Ok(Used::default()));
        let all: Usage = super::super::read(&dir.join(FILE)).unwrap();
        assert_eq!(all.len(), DAYS);
        // One that cannot be read is said and left.
        std::fs::write(dir.join(FILE), "{").unwrap();
        assert!(add(&dir, &Id::Varde, Used::default(), last).unwrap_err().contains("damaged"));
        assert_eq!(std::fs::read_to_string(dir.join(FILE)).unwrap(), "{");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
