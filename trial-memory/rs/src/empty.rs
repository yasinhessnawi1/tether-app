use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::BufRead;

fn main() {
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let q: Value = serde_json::from_str(&line).unwrap_or_default();
        println!("{}", serde_json::json!({ "ok": true, "sum": format!("{:x}", Sha256::digest(q.to_string())) }));
    }
}
