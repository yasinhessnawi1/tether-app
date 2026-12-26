//! In place of the memory in a Tether that is built without it, such as the one for servers: no
//! persona starts there.

use std::path::Path;

use super::{Bad, Found, Said, Search};

/// There is none.
pub enum Memory {}

pub fn damaged(_: &Path, _: &str) -> Vec<String> {
    Vec::new()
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

    pub fn save(&mut self, _: Vec<Said>) -> Result<(), Bad> {
        match *self {}
    }

    pub fn turns(&self) -> Result<(usize, u64), Bad> {
        match *self {}
    }

    pub fn find(&self, _: &Search) -> Result<Found, Bad> {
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
