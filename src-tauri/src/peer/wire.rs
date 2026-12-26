//! What goes over a stream: a length, then that many bytes.

use iroh::endpoint::{RecvStream, SendStream};
use serde::{de::DeserializeOwned, Serialize};

/// Longer than any reply. A length above this is a broken or hostile sender.
pub const MAX_FRAME: usize = 64 * 1024 * 1024;
pub const TOO_LARGE: &str = "the answer is too large to send";

pub async fn send_bytes(to: &mut SendStream, bytes: &[u8]) -> Result<(), String> {
    if bytes.len() > MAX_FRAME {
        return Err(TOO_LARGE.into());
    }
    to.write_all(&(bytes.len() as u32).to_be_bytes()).await.map_err(|e| e.to_string())?;
    to.write_all(bytes).await.map_err(|e| e.to_string())
}

pub async fn recv_bytes(from: &mut RecvStream, max: usize) -> Result<Vec<u8>, String> {
    let mut len = [0u8; 4];
    from.read_exact(&mut len).await.map_err(|e| e.to_string())?;
    let len = u32::from_be_bytes(len) as usize;
    if len > max {
        return Err(format!("a message of {len} bytes is too long"));
    }
    // Grows with what arrives, not with what the sender claims.
    let mut out = Vec::new();
    while out.len() < len {
        match from.read_chunk(len - out.len()).await.map_err(|e| e.to_string())? {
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
