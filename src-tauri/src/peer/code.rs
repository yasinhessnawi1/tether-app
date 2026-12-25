//! The one-time code that pairs two machines.
//!
//! Twelve symbols are 60 random bits. Both sides stretch them into the same two secrets: the
//! key of a short-lived endpoint, so that the code alone is enough to find the machine that
//! shows it, and a proof that the caller knows the code. The endpoint's public key can be
//! seen by the lookup service; the stretching makes guessing the code from it hopeless.

use argon2::{Algorithm, Argon2, Params, Version};
use iroh::SecretKey;

/// Crockford's base 32: no I, L, O or U.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const SYMBOLS: usize = 12;
const SALT: &[u8] = b"tether pairing code v1";

#[derive(Clone, PartialEq)]
pub struct Code(String);

pub struct Secrets {
    /// Key of the endpoint that waits for the other machine.
    pub key: SecretKey,
    pub proof: [u8; 32],
}

impl Code {
    pub fn generate() -> Code {
        // A fresh key is 32 bytes from the system's random source; 5 bits of each are used.
        let random = SecretKey::generate().to_bytes();
        Code(random[..SYMBOLS].iter().map(|b| ALPHABET[(b & 31) as usize] as char).collect())
    }

    /// As typed or pasted by a person: any case, O for 0, I or L for 1. Whatever is neither a
    /// letter nor a digit is left out: dashes of every kind, spaces, line breaks, and the
    /// characters without a width that come along when text is copied.
    pub fn parse(text: &str) -> Result<Code, String> {
        let mut out = String::new();
        for c in text.chars().filter(|c| c.is_alphanumeric()) {
            let c = match c.to_ascii_uppercase() {
                'O' => '0',
                'I' | 'L' => '1',
                c => c,
            };
            if !c.is_ascii() || !ALPHABET.contains(&(c as u8)) {
                return Err(format!("A pairing code has no \"{c}\" in it."));
            }
            out.push(c);
        }
        if out.len() != SYMBOLS {
            return Err(format!("A pairing code has {SYMBOLS} letters and digits; this one has {}.", out.len()));
        }
        Ok(Code(out))
    }

    /// Takes about a tenth of a second and 64 MiB, on purpose.
    pub fn secrets(&self) -> Result<Secrets, String> {
        let params = Params::new(64 * 1024, 3, 1, Some(64)).map_err(|e| e.to_string())?;
        let mut out = [0u8; 64];
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password_into(self.0.as_bytes(), SALT, &mut out)
            .map_err(|e| e.to_string())?;
        let (mut key, mut proof) = ([0u8; 32], [0u8; 32]);
        key.copy_from_slice(&out[..32]);
        proof.copy_from_slice(&out[32..]);
        Ok(Secrets { key: SecretKey::from_bytes(&key), proof })
    }
}

impl std::fmt::Display for Code {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}-{}-{}", &self.0[..4], &self.0[4..8], &self.0[8..])
    }
}

/// Without an early exit, so that the time taken says nothing about where they differ.
pub fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_survives_how_people_type_it() {
        let code = Code::parse("0123-abcd-1x0z").unwrap();
        assert_eq!(code.to_string(), "0123-ABCD-1X0Z");
        assert!(Code::parse(" o123 ABCDlxoz ").unwrap() == code);
        for _ in 0..50 {
            let c = Code::generate();
            assert!(Code::parse(&c.to_string().to_lowercase()).unwrap() == c);
        }
        assert!(Code::generate() != Code::generate());
        assert!(Code::parse("0123-ABCD").err().unwrap().contains("this one has 8"));
        for pasted in ["0123\u{2013}ABCD\u{2014}1X0Z", "\u{feff}0123 ABCD\r\n1X0Z\n", "0123\u{a0}AB\u{200b}CD\u{2011}1X0Z", "\"0123-ABCD-1X0Z\"."] {
            assert!(Code::parse(pasted).unwrap() == code, "{pasted:?}");
        }
        assert!(Code::parse("0123-ABCD-1X0!").is_err());
        assert!(Code::parse("0123-ABCD-1X0U").is_err());
        assert!(Code::parse("0123-ABCD-1XØZ").is_err());
    }

    #[test]
    fn both_sides_derive_the_same_secrets_from_a_code() {
        let a = Code::parse("0123-ABCD-1X0Z").unwrap().secrets().unwrap();
        let b = Code::parse("o123abcdlxoz").unwrap().secrets().unwrap();
        let c = Code::parse("0123-ABCD-1X0Y").unwrap().secrets().unwrap();
        assert_eq!(a.key.public(), b.key.public());
        assert!(same(&a.proof, &b.proof));
        assert_ne!(a.key.public(), c.key.public());
        assert!(!same(&a.proof, &c.proof));
        assert!(!same(&a.proof, &a.key.to_bytes()));
        assert!(!same(&a.proof, &a.proof[..31]));
    }
}
