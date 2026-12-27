//! Which persona something is about. There is one now, above all projects. Every file and every call
//! names its persona, so that one for a single project can join later.

use std::fmt;

use serde::{Deserialize, Serialize};

/// "p-" and 8 digits. The folders and the name of a project may change; this stays.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ProjectId(String);

impl ProjectId {
    pub fn new() -> ProjectId {
        ProjectId(format!("p-{}", random_hex(4)))
    }

    pub fn parse(s: &str) -> Option<ProjectId> {
        let digits = s.strip_prefix("p-")?;
        let right = digits.len() == 8 && digits.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        right.then(|| ProjectId(s.to_string()))
    }
}

impl Default for ProjectId {
    fn default() -> Self {
        ProjectId::new()
    }
}

#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Id {
    /// The one above all projects, whatever name the person gave it.
    Varde,
    /// The one of a single project. None can be started yet.
    Keeper(ProjectId),
}

impl Id {
    pub fn parse(s: &str) -> Option<Id> {
        if s == "varde" { Some(Id::Varde) } else { ProjectId::parse(s).map(Id::Keeper) }
    }

    /// Its name in the names of its files. Never a path: `parse` lets nothing else through.
    pub fn file(&self) -> String {
        self.to_string()
    }
}

impl fmt::Display for ProjectId {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Id::Varde => f.write_str("varde"),
            Id::Keeper(p) => p.fmt(f),
        }
    }
}

impl From<ProjectId> for String {
    fn from(p: ProjectId) -> String {
        p.0
    }
}

impl From<Id> for String {
    fn from(id: Id) -> String {
        id.to_string()
    }
}

impl TryFrom<String> for ProjectId {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        ProjectId::parse(&s).ok_or_else(|| format!("no project has the id {s:?}"))
    }
}

impl TryFrom<String> for Id {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        Id::parse(&s).ok_or_else(|| format!("no persona has the id {s:?}"))
    }
}

/// The names in a folder. One that is not there has none; one that cannot be read is an error.
pub fn files_in(folder: &std::path::Path) -> std::io::Result<Vec<String>> {
    match std::fs::read_dir(folder) {
        Ok(all) => all.map(|e| Ok(e?.file_name().to_string_lossy().into_owned())).collect(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

fn random(bytes: usize) -> Vec<u8> {
    std::iter::repeat_with(|| iroh::SecretKey::generate().to_bytes()).flatten().take(bytes).collect()
}

pub fn random_hex(bytes: usize) -> String {
    random(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// A new id for a conversation, in the form Claude Code takes.
pub fn uuid() -> String {
    let mut b = random(16);
    // Version 4: these six bits say so, the rest is chance.
    b[6] = b[6] & 0x0f | 0x40;
    b[8] = b[8] & 0x3f | 0x80;
    let hex: String = b.iter().map(|b| format!("{b:02x}")).collect();
    [&hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..]].join("-")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_is_read_and_written() {
        let shop = ProjectId::parse("p-7f3a91c2").unwrap();
        for (id, text) in [(Id::Varde, "varde"), (Id::Keeper(shop.clone()), "p-7f3a91c2")] {
            assert_eq!(Id::parse(text), Some(id.clone()));
            assert_eq!(id.file(), text);
            let json = serde_json::to_string(&id).unwrap();
            assert_eq!(json, format!("\"{text}\""));
            assert_eq!(serde_json::from_str::<Id>(&json).unwrap(), id);
        }
        for bad in ["", "Varde", "varde ", "p-", "p-7f3a91c", "p-7f3a91c22", "p-7F3A91C2", "p-../../a", "q-7f3a91c2", "p-7f3a91cé"] {
            assert_eq!(Id::parse(bad), None, "{bad:?}");
            assert!(serde_json::from_str::<Id>(&serde_json::to_string(bad).unwrap()).is_err(), "{bad:?}");
        }
        // Projects are kept under their ids.
        let all = std::collections::BTreeMap::from([(shop, "Shop")]);
        assert_eq!(serde_json::to_string(&all).unwrap(), r#"{"p-7f3a91c2":"Shop"}"#);
        let (a, b) = (ProjectId::new(), ProjectId::new());
        assert_ne!(a, b);
        assert_eq!(ProjectId::parse(&a.to_string()), Some(a));
    }

    #[test]
    fn a_uuid_is_one() {
        for _ in 0..50 {
            let id = uuid();
            assert!(crate::sessions::is_uuid(&id), "{id}");
            assert_eq!(&id[14..15], "4", "{id}");
            assert!(matches!(&id[19..20], "8" | "9" | "a" | "b"), "{id}");
        }
        assert_ne!(uuid(), uuid());
        assert_eq!([0, 4, 40].map(|n| random_hex(n).len()), [0, 8, 80]);
    }
}
