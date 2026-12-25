//! `tether join`: finding the machine that shows a code, and the person's yes to it.
//!
//! Only the process that is online may use this machine's key. Where that is the service, it does
//! the joining and stays online: `tether join` may be typed in one of its own terminals.

use std::path::Path;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::code::Code;
use super::net::{Joining, Net};
use super::online;
use crate::{cli, lent, machines};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Found {
    pub name: String,
    /// It controls this machine already. Pairing again is no way to lose what was agreed before.
    pub keeps: bool,
}

/// The machine that was found and waits for the person's yes.
#[derive(Default)]
pub struct Joined(Mutex<Option<(Joining, Found)>>);

impl Joined {
    fn put(&self, one: Option<(Joining, Found)>) -> Option<(Joining, Found)> {
        std::mem::replace(&mut *self.0.lock().unwrap_or_else(|e| e.into_inner()), one)
    }

    pub async fn find(&self, net: &Net, code: &Code) -> Result<Found, String> {
        // One that nobody answered would keep the other machine waiting, also for this one.
        drop(self.put(None));
        let joining = net.join(code).await?;
        let found = Found { name: joining.hello.name.clone(), keeps: net.store().may_control_me(&joining.hello.id) };
        self.put(Some((joining, found.clone())));
        Ok(found)
    }

    pub async fn agree(&self, net: &Net) -> Result<Found, String> {
        let (joining, found) = self.put(None).ok_or("The code has to be typed again.")?;
        net.finish(joining, found.keeps).await?;
        Ok(found)
    }
}

/// Asks the service. With a code: who shows it. Without: the person said yes to that one.
pub fn through_service(dir: &Path, code: Option<&Code>) -> Result<Found, String> {
    let what = json!({ "op": "join", "code": code.map(Code::to_string) });
    let said = crate::room::carry(&dir.join(lent::PLACE), None, what);
    // One that does not know the question answers something else.
    let said = said.and_then(|(text, _)| serde_json::from_str::<Result<Found, String>>(&text).ok());
    said.unwrap_or_else(|| Err("The Tether that is online on this machine does not answer. It may be an older one: tether update".into()))
}

/// The other end of `through_service`. None when it is something else that is asked. A window
/// says no: there the person types the code into it.
pub fn take(what: &Value) -> Option<(String, bool)> {
    static JOINED: Joined = Joined(Mutex::new(None));
    if what["op"] != "join" {
        return None;
    }
    let done = || {
        if !cli::is_service(&machines::config_dir()) {
            return Err("Type the code in Tether's window: Devices, Add a machine.".to_string());
        }
        let on = online()?;
        match what["code"].as_str() {
            Some(code) => on.rt.block_on(JOINED.find(&on.net, &Code::parse(code)?)),
            None => on.rt.block_on(JOINED.agree(&on.net)),
        }
    };
    Some((serde_json::to_string(&done()).unwrap_or_default(), false))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use iroh::address_lookup::memory::MemoryLookup;

    use super::super::net::{Me, Reach, Service};
    use super::super::store::{identity, Store};
    use super::*;
    use crate::machines::tests::temp_dir;

    struct Nothing;

    impl Service for Nothing {
        fn call(&self, _: &iroh::EndpointId, _: &str, _: Value) -> Result<Value, String> {
            Err("nothing".into())
        }
    }

    async fn machine(lookup: &MemoryLookup, name: &str) -> Arc<Net> {
        let dir = temp_dir(&format!("join-{name}"));
        let me = Me { name: name.into(), server: false };
        Net::start(identity(&dir).unwrap(), Reach::Loopback(lookup.clone()), me, Arc::new(Store::open(&dir).unwrap()), Arc::new(Nothing)).await.unwrap()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_question_that_was_left_open_is_in_nobodys_way() {
        let lookup = MemoryLookup::new();
        let (here, there) = (machine(&lookup, "here").await, machine(&lookup, "there").await);
        let code = Code::generate();
        let (ready, is) = tokio::sync::oneshot::channel();
        let offer = tokio::spawn({
            let (net, code) = (Arc::clone(&there), code.clone());
            async move { net.offer(&code, Duration::from_secs(30), || _ = ready.send(())).await }
        });
        is.await.unwrap();
        let joined = Joined::default();
        assert!(joined.agree(&here).await.unwrap_err().contains("typed again"));
        // The terminal was closed at the question, and the same code is typed again.
        let found = Found { name: "there".into(), keeps: false };
        assert_eq!(joined.find(&here, &code).await.unwrap(), found);
        assert_eq!(joined.find(&here, &code).await.unwrap(), found);
        assert!(here.store().all().is_empty(), "nothing before the yes");
        assert_eq!(joined.agree(&here).await.unwrap(), found);
        assert_eq!(offer.await.unwrap().unwrap().name, "here");
        assert!(here.store().all()[0].i_control);
        assert!(joined.agree(&here).await.is_err(), "one yes is for one machine");
    }

    #[test]
    fn only_the_service_joins_and_an_older_one_is_named() {
        assert!(take(&json!({ "op": "check" })).is_none());
        let dir = temp_dir("join-service");
        let e = through_service(&dir, None).unwrap_err();
        assert!(e.contains("tether update"), "{e}");
        let service = crate::ask::Asks::default();
        let code = Code::generate();
        let text = code.to_string();
        service.on_room(move |_, what| match what["code"].as_str() {
            Some(c) if c == text => (r#"{"Ok":{"name":"pc","keeps":true}}"#.into(), false),
            Some(_) => (r#"{"Err":"Checking the code failed."}"#.into(), false),
            None => ("You are not in the room.".into(), true),
        });
        service.listen(&dir.join(lent::PLACE), "k".into()).unwrap();
        assert_eq!(through_service(&dir, Some(&code)), Ok(Found { name: "pc".into(), keeps: true }));
        assert_eq!(through_service(&dir, Some(&Code::generate())).unwrap_err(), "Checking the code failed.");
        assert!(through_service(&dir, None).unwrap_err().contains("older one"));
    }
}
