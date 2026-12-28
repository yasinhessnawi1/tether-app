//! What goes over a stream: a length, then that many bytes.

use std::future::Future;

use iroh::endpoint::{RecvStream, SendStream};
use serde::{de::DeserializeOwned, Serialize};

/// So much of a message is read at once.
const PIECE: usize = 2 * 1024;

/// Longer than any reply. A length above this is a broken or hostile sender.
pub const MAX_FRAME: usize = 64 * 1024 * 1024;
pub const TOO_LARGE: &str = "the answer is too large to send";

/// Shorter is not worth it.
const PACK_FROM: usize = 1024;
/// Before what is packed. No JSON and no message of a terminal begins with it.
pub const PACKED: u8 = b'Z';

/// For one who said that it understands this.
pub fn pack(bytes: Vec<u8>) -> Vec<u8> {
    if bytes.len() < PACK_FROM {
        return bytes;
    }
    let packed = [&[PACKED], miniz_oxide::deflate::compress_to_vec(&bytes, 6).as_slice()].concat();
    if packed.len() < bytes.len() { packed } else { bytes }
}

pub fn unpack(bytes: Vec<u8>) -> Result<Vec<u8>, String> {
    match bytes.split_first() {
        Some((&PACKED, packed)) => {
            miniz_oxide::inflate::decompress_to_vec_with_limit(packed, MAX_FRAME).map_err(|_| "a packed message cannot be read".into())
        }
        _ => Ok(bytes),
    }
}

pub async fn send_bytes(to: &mut SendStream, bytes: &[u8]) -> Result<(), String> {
    if bytes.len() > MAX_FRAME {
        return Err(TOO_LARGE.into());
    }
    to.write_all(&(bytes.len() as u32).to_be_bytes()).await.map_err(|e| e.to_string())?;
    to.write_all(bytes).await.map_err(|e| e.to_string())
}

pub async fn recv_bytes(from: &mut RecvStream, max: usize) -> Result<Vec<u8>, String> {
    recv_paced(from, max, |_| std::future::ready(())).await
}

/// `pace` is asked before each piece of a message, with the most that it may have.
pub async fn recv_paced<F: Future<Output = ()>>(from: &mut RecvStream, max: usize, pace: impl Fn(usize) -> F) -> Result<Vec<u8>, String> {
    let mut len = [0u8; 4];
    from.read_exact(&mut len).await.map_err(|e| e.to_string())?;
    let len = u32::from_be_bytes(len) as usize;
    if len > max {
        return Err(format!("a message of {len} bytes is too long"));
    }
    // Grows with what arrives, not with what the sender claims.
    let mut out = Vec::new();
    while out.len() < len {
        let next = (len - out.len()).min(PIECE);
        pace(next).await;
        match from.read_chunk(next).await.map_err(|e| e.to_string())? {
            Some(chunk) => out.extend_from_slice(&chunk),
            None => return Err("the connection ended in the middle of a message".into()),
        }
    }
    Ok(out)
}

pub async fn send<T: Serialize>(to: &mut SendStream, value: &T) -> Result<(), String> {
    send_bytes(to, &serde_json::to_vec(value).map_err(|e| e.to_string())?).await
}

pub async fn recv<T: DeserializeOwned>(from: &mut RecvStream, max: usize) -> Result<T, String> {
    serde_json::from_slice(&recv_bytes(from, max).await?).map_err(|e| format!("unexpected message: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_packed_comes_out_as_it_was() {
        for text in [vec![], b"{\"Ok\":1}".to_vec(), b"the same again and again ".repeat(400), (0..5000u32).flat_map(|n| n.wrapping_mul(2654435761).to_be_bytes()).collect()] {
            assert_eq!(unpack(pack(text.clone())).unwrap(), text);
        }
        assert!(pack(b"again ".repeat(1000)).len() < 200);
        assert!(unpack(b"Zno".to_vec()).is_err());
        // Small on the way, and larger than anything may be.
        assert!(unpack(pack(vec![0; MAX_FRAME + 1])).is_err());
    }
}
