//! The owner's side of an update: makes the key that signs releases, and signs with it.
//!   release_key new <key file>              makes the key, prints its public half
//!   release_key sign <key file> <file>      writes <file>.sig
use std::io::Write;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["new", path] => {
            let key = iroh::SecretKey::generate();
            // Never over an old one: without it no installed Tether takes an update again.
            let mut f = tether_lib::os::private(std::fs::OpenOptions::new().write(true).create_new(true)).open(path)?;
            f.write_all(&key.to_bytes())?;
            println!("{}", key.public());
        }
        ["sign", path, file] => {
            let bytes: [u8; 32] = std::fs::read(path)?.as_slice().try_into()?;
            let sig = iroh::SecretKey::from_bytes(&bytes).sign(&std::fs::read(file)?);
            std::fs::write(format!("{file}.sig"), sig.to_string())?;
        }
        _ => return Err("usage: release_key new <key file> | sign <key file> <file>".into()),
    }
    Ok(())
}
