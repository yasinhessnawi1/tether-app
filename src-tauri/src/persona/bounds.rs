//! What the person set for their personas: the accounts they think on, the name of the one above all
//! projects, and the projects they may see. Nothing of it is chosen for the person: without an
//! account, a name and a project, none can be started.

use std::path::Path;

use serde::{Deserialize, Deserializer, Serialize};

use super::{said, ProjectId};
use crate::peer::store::write_private;

pub const FILE: &str = "bounds.json";
/// The one line about sessions that stand still.
pub const STILL: &str = "still";
/// The small sums of `counting.rs`. Closed, nothing is counted.
pub const COUNTING: &str = "counting";
/// Kinds of lines that come without being asked for, and that the person can close.
const KINDS: [&str; 2] = [STILL, COUNTING];

/// Fields nobody knows are an error: they may be limits of a newer Tether.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Bounds {
    /// The folders of the accounts with a tick, in the order of the person. Empty: none is chosen. A file
    /// from before there could be several names one as `account`.
    #[serde(alias = "account", deserialize_with = "one_or_more")]
    pub accounts: Vec<String>,
    pub name: Option<String>,
    pub model: String,
    pub effort: String,
    pub projects_open: Vec<ProjectId>,
    /// Kept for later. Nothing is held back by it yet.
    pub share: Share,
    /// The same.
    pub stop_at: StopAt,
    pub quiet: Vec<String>,
}

fn one_or_more<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Which {
        All(Vec<String>),
        One(Option<String>),
    }
    Ok(match Which::deserialize(d)? {
        Which::All(all) => all,
        Which::One(one) => one.into_iter().collect(),
    })
}

/// In dollars, by list price.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Share {
    pub day: f64,
    pub away: f64,
}

/// In percent of the account's limits.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StopAt {
    pub five_hour: u8,
    pub week: u8,
}

impl Default for Share {
    fn default() -> Self {
        Share { day: 10.0, away: 4.5 }
    }
}

impl Default for StopAt {
    fn default() -> Self {
        StopAt { five_hour: 80, week: 70 }
    }
}

impl Default for Bounds {
    fn default() -> Self {
        Bounds { accounts: Vec::new(), name: None, model: "fable".into(), effort: "medium".into(), projects_open: Vec::new(), share: Share::default(), stop_at: StopAt::default(), quiet: Vec::new() }
    }
}

impl Bounds {
    /// Whether the person has chosen everything, or the first thing that is missing.
    pub fn ready(&self) -> Result<(), String> {
        match self {
            Bounds { accounts, .. } if accounts.is_empty() => Err("Tick at least one account first.".into()),
            Bounds { name: None, .. } => Err("Give it a name first.".into()),
            Bounds { projects_open, .. } if projects_open.is_empty() => Err("Tick at least one project first.".into()),
            _ => Ok(()),
        }
    }

    /// These words are shown, and stand on a command line later.
    fn sound(&self) -> Result<(), String> {
        let word = |s: &str| (1..=40).contains(&s.len()) && !s.starts_with('-') && s.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'.' | b'-'));
        if self.name.as_ref().is_some_and(|n| n.is_empty() || said::one_line(n, 40) != *n) {
            return Err("A name has 1 to 40 characters, on one line.".into());
        }
        // Claude would take it for a flag.
        if self.name.as_ref().is_some_and(|n| n.starts_with('-')) {
            return Err("A name does not begin with a dash.".into());
        }
        if !word(&self.model) || !word(&self.effort) {
            return Err("The model and the effort are single words, such as \"fable\" and \"medium\".".into());
        }
        Ok(())
    }

    pub fn is_quiet(&self, kind: &str) -> bool {
        self.quiet.iter().any(|k| k == kind)
    }

    /// Closes a kind of line, or opens it again.
    pub fn set_quiet(&mut self, kind: &str, on: bool) -> Result<(), String> {
        if !KINDS.contains(&kind) {
            return Err(format!("There is no kind {kind:?}."));
        }
        self.quiet.retain(|k| k != kind);
        if on {
            self.quiet.push(kind.into());
        }
        Ok(())
    }
}

/// Missing, it is what a new one begins with. One that cannot be read is an error and stays as it is.
pub fn load(dir: &Path) -> Result<Bounds, String> {
    let bounds: Bounds = super::read(&dir.join(FILE))?;
    bounds.sound()?;
    Ok(bounds)
}

/// From a text the person agreed to.
pub fn parse(text: &str) -> Result<Bounds, String> {
    let bounds: Bounds = serde_json::from_str(text).map_err(|e| format!("What you chose cannot be read: {e}"))?;
    bounds.sound()?;
    Ok(bounds)
}

/// The only way to write it: what the person clicked is changed in `agreed`, what they agreed to
/// last. Gives the new text, for them to have agreed to.
pub fn change<T>(dir: &Path, agreed: Option<&str>, f: impl FnOnce(&mut Bounds) -> T) -> Result<(T, String), String> {
    load(dir)?;
    let mut bounds = agreed.map_or(Ok(Bounds::default()), parse)?;
    let said = f(&mut bounds);
    bounds.sound()?;
    let text = serde_json::to_string_pretty(&bounds).map_err(|e| e.to_string())?;
    write_private(&dir.join(FILE), text.as_bytes())?;
    Ok((said, text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machines::tests::temp_dir;

    #[test]
    fn no_account_is_taken_by_itself() {
        let dir = temp_dir("persona-bounds");
        let mut b = load(&dir).unwrap();
        assert_eq!((b.accounts.len(), b.name.clone(), b.projects_open.len()), (0, None, 0));
        assert_eq!(b.ready(), Err("Tick at least one account first.".into()));
        b.accounts = vec!["/x/.claude".into()];
        assert_eq!(b.ready(), Err("Give it a name first.".into()));
        b.name = Some("Varde".into());
        assert_eq!(b.ready(), Err("Tick at least one project first.".into()));
        b.projects_open = vec![ProjectId::new()];
        assert_eq!(b.ready(), Ok(()));
        // Looking writes nothing.
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn what_makes_no_sense_is_refused() {
        let dir = temp_dir("persona-sound");
        let forty = "æ".repeat(40);
        for name in ["", " Varde", "-p", "Var\nde", "Var\u{202e}de", &"a".repeat(41)] {
            assert!(change(&dir, None, |b| b.name = Some(name.into())).is_err(), "{name:?}");
        }
        for word in ["", "fable --add-dir", "-p", "Fable", &"a".repeat(41)] {
            assert!(change(&dir, None, |b| b.model = word.into()).is_err(), "{word:?}");
            assert!(change(&dir, None, |b| b.effort = word.into()).is_err(), "{word:?}");
        }
        assert!(!dir.join(FILE).exists());
        change(&dir, None, |b| (b.name, b.model) = (Some(forty.clone()), "claude-fable-5.2".into())).unwrap();
        assert_eq!(load(&dir).unwrap().name, Some(forty));
        // The same when somebody writes it into the file.
        std::fs::write(dir.join(FILE), r#"{"model":"fable; rm x"}"#).unwrap();
        assert!(load(&dir).is_err());
        std::fs::write(dir.join(FILE), r#"{"may_spend":true}"#).unwrap();
        assert!(load(&dir).unwrap_err().contains("may_spend"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_one_account_of_an_older_file_is_the_first_of_the_list() {
        for (text, is) in [(r#"{"account":"/a"}"#, vec!["/a"]), (r#"{"account":null}"#, vec![]), (r#"{"accounts":["/b","/a"]}"#, vec!["/b", "/a"]), ("{}", vec![])] {
            assert_eq!(parse(text).unwrap().accounts, is, "{text}");
        }
        assert!(parse(r#"{"accounts":5}"#).is_err());
        // It can be changed, and is then written as it is now.
        let dir = temp_dir("persona-older");
        let older = r#"{"account":"/a","name":"Ada"}"#;
        std::fs::write(dir.join(FILE), older).unwrap();
        let (_, text) = change(&dir, Some(older), |b| b.accounts.push("/b".into())).unwrap();
        assert!(text.contains(r#""accounts""#) && !text.contains(r#""account""#), "{text}");
        assert_eq!(load(&dir).unwrap().accounts, ["/a", "/b"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_kind_is_closed_and_opened_again() {
        let mut b = Bounds::default();
        for (on, all) in [(true, 1), (true, 1), (false, 0), (false, 0)] {
            b.set_quiet(STILL, on).unwrap();
            assert_eq!((b.is_quiet(STILL), b.quiet.len()), (on, all));
        }
        assert!(b.set_quiet("limits", true).is_err());
    }
}
