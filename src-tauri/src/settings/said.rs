//! What another device says, on its way to the person's terminal or window. An escape code in a name could steer the
//! terminal, so nothing of it is ever shown as it came: these two types are the only way in, and none leads back.

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize};

use crate::unseen::visible;

/// Longer than any sentence of Tether.
const LONG: usize = 300;

fn clean(raw: &str) -> String {
    let line: String = raw.chars().take(LONG + 1).map(|c| if matches!(c, '\n' | '\r' | '\t') { ' ' } else { c }).collect();
    let mut out: String = visible(&line).chars().take(LONG).collect();
    if raw.chars().nth(LONG).is_some() {
        out.push('…');
    }
    out
}

/// Something to read, clean from the start.
#[derive(Clone, Default, PartialEq, Eq, Serialize)]
pub struct Text(String);

impl Text {
    pub fn new(raw: &str) -> Text {
        Text(clean(raw))
    }
}

impl std::ops::Deref for Text {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}

impl<'de> Deserialize<'de> for Text {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Text, D::Error> {
        String::deserialize(d).map(|s| Text::new(&s))
    }
}

impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.pad(&self.0)
    }
}

/// The name of a setting or of a value. It is compared and sent back as it came, and only shown clean.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Word(String);

impl Word {
    pub fn new(raw: &str) -> Word {
        Word(raw.into())
    }

    pub fn is(&self, other: &str) -> bool {
        self.0 == other
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Display for Word {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.pad(&clean(&self.0))
    }
}

macro_rules! debug_as_shown {
    ($($t:ty),*) => {$(impl fmt::Debug for $t {
        fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
            write!(f, "\"{self}\"")
        }
    })*};
}
debug_as_shown!(Text, Word);
