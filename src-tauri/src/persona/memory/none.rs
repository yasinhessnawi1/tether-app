//! In place of the memory in a Tether that is built without it, such as the one for servers: no
//! persona starts there.

use std::collections::{BTreeSet, HashSet};
use std::path::Path;
use std::sync::Arc;

use super::{Bad, Best, Said, Search, Turn};
use crate::persona::forget::Forgotten;
use crate::persona::Id;

/// There is none.
pub enum Memory {}
pub enum Looked {}

pub fn best(_: &[Looked], _: &Search) -> Best {
    Best::default()
}

pub fn there(_: &Path) -> std::io::Result<BTreeSet<Id>> {
    Ok(BTreeSet::new())
}

pub fn names(_: &Path, _: &str) -> HashSet<String> {
    HashSet::new()
}

pub fn damaged(_: &Path, _: &str) -> std::io::Result<Vec<String>> {
    Ok(Vec::new())
}

pub fn drop_damaged(_: &Path, _: &str) -> std::io::Result<()> {
    Ok(())
}

impl Memory {
    pub fn open(_: &Path, _: &str, _: &str, _: &mut Vec<String>) -> Result<Memory, Bad> {
        Err(Bad::Other("this Tether was built without one".into()))
    }

    pub fn ready(&mut self, _: &str, _: &mut Vec<String>) -> Result<bool, Bad> {
        match *self {}
    }

    pub fn lacks(&self, _: &Said) -> bool {
        match *self {}
    }

    pub fn forget(&mut self, _: &Forgotten) -> Result<(), Bad> {
        match *self {}
    }

    pub fn save(&mut self, _: Vec<Said>, _: impl Fn() -> Result<Arc<Forgotten>, String>) -> Result<(), Bad> {
        match *self {}
    }

    pub fn turns(&self) -> Result<(usize, u64), Bad> {
        match *self {}
    }

    pub fn look(&self, _: &Search) -> Result<Looked, Bad> {
        match *self {}
    }

    pub fn turn(&self, _: &str, _: &Search) -> Result<Option<Turn>, Bad> {
        match *self {}
    }

    pub fn may_have(&self, _: &str) -> bool {
        match *self {}
    }

    pub fn moves(&mut self, _: Vec<String>) -> Result<(), Bad> {
        match *self {}
    }

    pub fn recalled(&mut self, _: &[String]) -> Result<(), Bad> {
        match *self {}
    }

    pub fn foreign(&self) -> Result<String, Bad> {
        match *self {}
    }

    pub fn decide(&mut self, _: bool, _: impl Fn(&str) -> bool) -> Result<bool, Bad> {
        match *self {}
    }
}
