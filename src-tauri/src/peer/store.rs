//! This machine's own key, and the machines it is paired with.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::SystemTime;

use iroh::{EndpointId, SecretKey};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Peer {
    pub id: EndpointId,
    pub name: String,
    /// A machine without a screen of its own, or one that belongs to somebody else.
    pub server: bool,
    /// It may list this machine's sessions, read its files and open terminals on it.
    pub controls_me: bool,
    /// This machine may do the same there. The other side has the last word.
    pub i_control: bool,
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    peers: Vec<Peer>,
}

/// The file is the truth: `tether pair` changes it while another Tether is running.
pub struct Store {
    path: PathBuf,
    cached: Mutex<Cached>,
}

#[derive(Default)]
struct Cached {
    /// What the file looked like when it was read; None for no file.
    stamp: Option<(SystemTime, u64)>,
    peers: Vec<Peer>,
}

/// Written whole or not at all, and readable by this user only. On a full disk the file stays as it was.
pub fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    write_whole(path, |f| std::io::Write::write_all(f, bytes))
}

fn write_whole(path: &Path, put: impl FnOnce(&mut std::fs::File) -> std::io::Result<()>) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("{}: {e}", path.display());
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(fail)?;
    }
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&tmp).map_err(fail)?;
    let written = put(&mut file).and_then(|()| file.sync_all());
    drop(file);
    written.and_then(|()| std::fs::rename(&tmp, path)).map_err(|e| {
        // It would take the little room that is left.
        let _ = std::fs::remove_file(&tmp);
        fail(e)
    })
}

/// A copy with the rights of `from`. What was in its place stays until all of it is there.
pub fn copy_whole(from: &Path, to: &Path) -> Result<(), String> {
    let mut name = to.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".tmp-{}", std::process::id()));
    let tmp = to.with_file_name(name);
    std::fs::copy(from, &tmp).and_then(|_| std::fs::rename(&tmp, to)).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("{}: {e}", to.display())
    })
}

/// The key that is this machine's identity; made on first use. One that cannot be read is
/// an error, never replaced: a new key would silently undo every pairing.
pub fn identity(dir: &Path) -> Result<SecretKey, String> {
    let path = dir.join("identity.key");
    match std::fs::read_to_string(&path) {
        Ok(text) => text.trim().parse().map_err(|_| format!("{} is damaged", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let key = SecretKey::generate();
            let hex: String = key.to_bytes().iter().map(|b| format!("{b:02x}")).collect();
            write_private(&path, hex.as_bytes())?;
            Ok(key)
        }
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

fn stamp_of(path: &Path) -> Option<(SystemTime, u64)> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.modified().ok()?, m.len()))
}

fn read(path: &Path) -> Result<Vec<Peer>, String> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice::<Saved>(&bytes).map(|s| s.peers).map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

impl Store {
    pub fn open(dir: &Path) -> Result<Store, String> {
        let path = dir.join("peers.json");
        let stamp = stamp_of(&path);
        let peers = read(&path)?;
        Ok(Store { path, cached: Mutex::new(Cached { stamp, peers }) })
    }

    /// Up to date with the file. One that cannot be read lets nobody in.
    fn lock(&self) -> MutexGuard<'_, Cached> {
        let mut c = self.cached.lock().unwrap_or_else(|e| e.into_inner());
        let stamp = stamp_of(&self.path);
        if stamp != c.stamp {
            c.peers = read(&self.path).unwrap_or_else(|e| {
                eprintln!("paired machines: {e}");
                Vec::new()
            });
            c.stamp = stamp;
        }
        c
    }

    pub fn all(&self) -> Vec<Peer> {
        self.lock().peers.clone()
    }

    pub fn get(&self, id: &EndpointId) -> Option<Peer> {
        self.lock().peers.iter().find(|p| p.id == *id).cloned()
    }

    pub fn may_control_me(&self, id: &EndpointId) -> bool {
        self.get(id).is_some_and(|p| p.controls_me)
    }

    /// Read, change and write as one step among all processes. A file that cannot be read is
    /// an error and stays as it is.
    fn change(&self, f: impl FnOnce(&mut Vec<Peer>)) -> Result<(), String> {
        let fail = |e: std::io::Error| format!("{}: {e}", self.path.display());
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(fail)?;
        }
        let turn = std::fs::File::create(self.path.with_extension("lock")).map_err(fail)?;
        turn.lock().map_err(fail)?;
        let mut cached = self.cached.lock().unwrap_or_else(|e| e.into_inner());
        let mut peers = read(&self.path)?;
        f(&mut peers);
        write_private(&self.path, &serde_json::to_vec_pretty(&Saved { peers: peers.clone() }).map_err(|e| e.to_string())?)?;
        *cached = Cached { stamp: stamp_of(&self.path), peers };
        Ok(())
    }

    /// Pairing again replaces what was agreed before.
    pub fn put(&self, peer: Peer) -> Result<(), String> {
        self.change(|all| {
            all.retain(|p| p.id != peer.id);
            all.push(peer);
        })
    }

    /// It stays paired and may do nothing here any more.
    pub fn shut_out(&self, id: &EndpointId) -> Result<(), String> {
        self.change(|all| all.iter_mut().filter(|p| p.id == *id).for_each(|p| p.controls_me = false))
    }

    pub fn remove(&self, id: &EndpointId) -> Result<(), String> {
        self.change(|all| all.retain(|p| p.id != *id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machines::tests::temp_dir;

    fn peer(name: &str) -> Peer {
        Peer { id: SecretKey::generate().public(), name: name.into(), server: false, controls_me: true, i_control: true }
    }

    #[test]
    fn two_processes_see_each_others_changes() {
        let dir = temp_dir("peer-store");
        let (a, b) = (Store::open(&dir).unwrap(), Store::open(&dir).unwrap());
        let (one, two) = (peer("one"), peer("two"));
        a.put(one.clone()).unwrap();
        b.put(two.clone()).unwrap();
        assert_eq!(a.all(), vec![one.clone(), two.clone()]);
        b.remove(&one.id).unwrap();
        assert!(!a.may_control_me(&one.id));
        assert!(a.may_control_me(&two.id));
    }

    #[test]
    fn a_full_disk_leaves_the_file_as_it_was() {
        use std::io::Write;
        let dir = temp_dir("full-disk");
        let path = dir.join("peers.json");
        let full = |f: &mut std::fs::File| f.write_all(b"{\"pee").and(Err(std::io::ErrorKind::StorageFull.into()));
        let all = || std::fs::read_dir(&dir).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect::<Vec<_>>();
        assert!(write_whole(&path, full).unwrap_err().contains("peers.json"));
        assert!(all().is_empty(), "half a file: {:?}", all());
        write_private(&path, b"{\"peers\":[]}").unwrap();
        assert!(write_whole(&path, full).is_err());
        assert_eq!((std::fs::read(&path).unwrap(), all()), (b"{\"peers\":[]}".to_vec(), vec!["peers.json".to_string()]));

        // a copy that fails takes nothing away either
        assert!(copy_whole(&dir.join("gone"), &path).is_err());
        assert_eq!((std::fs::read(&path).unwrap(), all().len()), (b"{\"peers\":[]}".to_vec(), 1));
        std::fs::write(dir.join("new"), "new").unwrap();
        copy_whole(&dir.join("new"), &path).unwrap();
        assert_eq!((std::fs::read(&path).unwrap(), all().len()), (b"new".to_vec(), 2));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_damaged_file_lets_nobody_in_and_is_not_overwritten() {
        let dir = temp_dir("peer-store-bad");
        let store = Store::open(&dir).unwrap();
        let one = peer("one");
        store.put(one.clone()).unwrap();
        std::fs::write(dir.join("peers.json"), "{oops").unwrap();
        assert!(!store.may_control_me(&one.id));
        assert!(store.put(peer("two")).is_err());
        assert_eq!(std::fs::read_to_string(dir.join("peers.json")).unwrap(), "{oops");
        assert!(Store::open(&dir).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn the_key_is_private_and_a_damaged_one_is_not_replaced() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("peer-key");
        let key = identity(&dir).unwrap().public();
        let path = dir.join("identity.key");
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(identity(&dir).unwrap().public(), key);
        std::fs::write(&path, "xx").unwrap();
        assert!(identity(&dir).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "xx");
    }
}
