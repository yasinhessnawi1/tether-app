//! What goes over a port of this computer, closed for everybody without the key.
//!
//! A port is nobody's: when Tether ends, any program of any user can have it next. So the key itself never
//! goes over it, every message is written so that only the other side can read it, and each side believes
//! only what the other one has signed. The two directions have keys of their own, so nothing that was heard
//! can be sent back as an answer, and an answer counts for one question alone.
//!
//! The mod has SHA-256 and random numbers, and no way to load a key (`bench/trials/16-runtime.mjs`). So this
//! is HMAC-SHA256, once to make the stream that hides the text, and once more over the result.

use sha2::{Digest, Sha256};

pub type Key = [u8; 32];

pub fn hmac(key: &[u8], parts: &[&[u8]]) -> Key {
    let mut block = [0u8; 64];
    if key.len() > 64 {
        block[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha256::new();
    inner.update(block.map(|b| b ^ 0x36));
    for p in parts {
        inner.update(p);
    }
    let mut outer = Sha256::new();
    outer.update(block.map(|b| b ^ 0x5c));
    outer.update(inner.finalize());
    outer.finalize().into()
}

/// One direction.
pub struct Way {
    hides: Key,
    signs: Key,
}

pub struct Keys {
    pub to_tether: Way,
    pub to_mod: Way,
}

impl Keys {
    pub fn new(key: &str) -> Keys {
        let way = |name: &str| Way { hides: hmac(key.as_bytes(), &[name.as_bytes(), b" hides"]), signs: hmac(key.as_bytes(), &[name.as_bytes(), b" signs"]) };
        Keys { to_tether: way("mod to tether"), to_mod: way("tether to mod") }
    }
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

fn bytes(hex: &str) -> Option<Vec<u8>> {
    let digit = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    let h = hex.as_bytes();
    (h.len() % 2 == 0).then(|| h.chunks(2).map(|p| Some(digit(p[0])? << 4 | digit(p[1])?)).collect()).flatten()
}

impl Way {
    fn hide(&self, nonce: &str, text: &mut [u8]) {
        for (n, part) in text.chunks_mut(32).enumerate() {
            let stream = hmac(&self.hides, &[nonce.as_bytes(), b" ", n.to_string().as_bytes()]);
            part.iter_mut().zip(stream).for_each(|(b, s)| *b ^= s);
        }
    }

    /// `about`: what it belongs to, which is signed too.
    pub fn close(&self, about: &str, text: &[u8]) -> String {
        let nonce = crate::ask::new_key()[..32].to_string();
        let mut body = text.to_vec();
        self.hide(&nonce, &mut body);
        let said = format!("{nonce}.{}", hex(&body));
        let sign = hmac(&self.signs, &[about.as_bytes(), b"\n", said.as_bytes()]);
        format!("{said}.{}", hex(&sign))
    }

    /// The text and its number, if the other side has written it, about this.
    pub fn open(&self, about: &str, closed: &str) -> Option<(Vec<u8>, String)> {
        let (said, sign) = closed.rsplit_once('.')?;
        let want = hex(&hmac(&self.signs, &[about.as_bytes(), b"\n", said.as_bytes()]));
        // Without an early end, which would tell how much of a guess is right.
        let differs = want.len() != sign.len() || want.bytes().zip(sign.bytes()).fold(0, |d, (a, b)| d | (a ^ b)) != 0;
        let (nonce, body) = said.split_once('.').filter(|_| !differs)?;
        let mut text = bytes(body)?;
        self.hide(nonce, &mut text);
        Some((text, nonce.into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 4231, cases 1, 2 and 6.
    #[test]
    fn it_is_hmac() {
        assert_eq!(hex(&hmac(&[0x0b; 20], &[b"Hi There"])), "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7");
        assert_eq!(hex(&hmac(b"Jefe", &[b"what do ya want ", b"for nothing?"])), "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
        assert_eq!(hex(&hmac(&[0xaa; 131], &[b"Test Using Larger Than Block-Size Key - Hash Key First"])), "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54");
    }

    #[test]
    fn only_the_other_side_reads_it_and_only_for_what_it_is() {
        let (k, other) = (Keys::new("k"), Keys::new("l"));
        let text = "ü".repeat(100);
        let closed = k.to_tether.close("/in", text.as_bytes());
        assert_eq!(k.to_tether.open("/in", &closed).unwrap().0, text.as_bytes());
        assert_ne!(closed, k.to_tether.close("/in", text.as_bytes()), "never the same twice");
        assert!(other.to_tether.open("/in", &closed).is_none());
        // not as something else, and not back as an answer
        assert!(k.to_tether.open("/orders", &closed).is_none() && k.to_mod.open("/in", &closed).is_none());
        for n in (0..closed.len()).step_by(7) {
            let mut c = closed.clone().into_bytes();
            c[n] = if c[n] == b'0' { b'1' } else { b'0' };
            assert!(k.to_tether.open("/in", std::str::from_utf8(&c).unwrap()).is_none(), "changed at {n}");
        }
        for bad in ["", ".", "..", "a.b.c", "é.é.é"] {
            assert!(k.to_tether.open("/in", bad).is_none());
        }
    }

    /// What the code of the mod has made. It reads ours in `src/talk/mod.test.ts`.
    #[test]
    fn the_mod_writes_the_same() {
        let made = "494226efda688d0b0a4aa677f409992f.f9ee3858f2a8636d9bc49dee7a82de0e417fb703e14d5e54771282e68496e1c8049e99a264a4892004b6.0031d4ced9386246be11234ff6a198a3050ad5a7a28420bea6389bb3c95d8e84";
        let (text, _) = Keys::new(&"0123456789abcdef".repeat(4)).to_tether.open("/in", made).unwrap();
        assert_eq!(text, r#"[{"what":"submit","text":"a word, wörd"}]"#.as_bytes());
    }
}
