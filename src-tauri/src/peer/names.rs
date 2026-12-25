//! The two servers through which machines find each other, as seen from this one, and what to
//! say when a network does not let Tether through to them.
//!
//! The name service holds, for each key, the relay its machine can be reached through, signed
//! by that key. Nothing here goes around a filter: it says that there is one.

use std::time::Duration;

use iroh::address_lookup::{EndpointInfo, PkarrError, PkarrRelayClient};
use iroh::{Endpoint, EndpointId, SecretKey};

const WAIT: Duration = Duration::from_secs(8);
const INTERNET_WAIT: Duration = Duration::from_secs(5);

/// Why a server could not be used. The library's own words stay here: they can hold keys and
/// addresses.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Trouble {
    /// No answer, or one that makes no sense. Why is not known: a filter, a firewall on this
    /// computer, or the server is down.
    Silent,
    /// Something else answers in its place, and says no.
    Blocked,
    /// Somebody else's certificate.
    Opened,
    Clock,
    /// The server answers that it cannot.
    Busy,
}

/// What a machine told the name service about itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Listed {
    /// Seconds since 1970, by its own clock.
    pub at: u64,
    pub relay: bool,
}

impl Listed {
    /// It is renewed every five minutes.
    const RENEWED: u64 = 10 * 60;

    pub fn fresh(&self) -> bool {
        self.relay && now().abs_diff(self.at) < Self::RENEWED
    }
}

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

pub struct Names(PkarrRelayClient);

impl Names {
    pub fn at(url: &str, endpoint: &Endpoint) -> Option<Names> {
        let dns = endpoint.dns_resolver().ok()?.clone();
        Some(Names(PkarrRelayClient::new(url.parse().ok()?, endpoint.tls_config().clone(), dns)))
    }

    /// None: the service has no such machine. A filter that answers with an error of its own
    /// looks the same; `try_out` tells the two apart.
    pub async fn look(&self, id: EndpointId) -> Result<Option<Listed>, Trouble> {
        /// iroh's words for any answer that is not a yes; it does not pass the number on.
        const REFUSED: &str = "Error resolving http request";
        match tokio::time::timeout(WAIT, self.0.resolve(id)).await {
            Err(_) => Err(Trouble::Silent),
            Ok(Ok(packet)) => {
                let info = EndpointInfo::from_pkarr_signed_packet(&packet).map_err(|_| Trouble::Silent)?;
                let relay = info.relay_urls().next().is_some();
                Ok(Some(Listed { at: packet.timestamp().as_micros() / 1_000_000, relay }))
            }
            Ok(Err(e)) => match format!("{e:#}") {
                e if e.contains(REFUSED) => Ok(None),
                e => Err(trouble(&e)),
            },
        }
    }

    /// Puts a record under a throwaway key and reads it back. A filter's own page can pass for
    /// the first, not for the second.
    pub async fn try_out(&self) -> Result<(), Trouble> {
        let key = SecretKey::generate();
        let relay = "https://relay.invalid".parse().map_err(|_| Trouble::Silent)?;
        let packet = EndpointInfo::new(key.public()).with_relay_url(relay).to_pkarr_signed_packet(&key, 30).map_err(|_| Trouble::Silent)?;
        match tokio::time::timeout(WAIT, self.0.publish(&packet)).await {
            Err(_) => return Err(Trouble::Silent),
            Ok(Err(PkarrError::HttpRequest { status, .. })) => {
                let busy = status.as_u16() == 429 || status.is_server_error();
                return Err(if busy { Trouble::Busy } else { Trouble::Blocked });
            }
            Ok(Err(e)) => return Err(trouble(&format!("{e:#}"))),
            Ok(Ok(())) => {}
        }
        match self.look(key.public()).await? {
            Some(_) => Ok(()),
            None => Err(Trouble::Silent),
        }
    }
}

/// From the words of a failed connection.
pub fn trouble(text: &str) -> Trouble {
    let text = text.to_lowercase();
    let says = |words: &[&str]| words.iter().any(|w| text.contains(w));
    if says(&["not valid yet", "notvalidyet", "certificate expired", "expired"]) {
        Trouble::Clock
    } else if says(&["certificate"]) {
        Trouble::Opened
    } else {
        Trouble::Silent
    }
}

/// Whether anything outside is reached at all. Asked of the server that Tether's updates come
/// from. On a thread of its own: a name that is looked up cannot be given up, and nobody is to
/// wait for it.
pub async fn internet() -> bool {
    use std::net::{TcpStream, ToSocketAddrs};
    let (tell, told) = tokio::sync::oneshot::channel();
    let started = std::thread::Builder::new().name("internet".into()).spawn(move || {
        let mut all = ("github.com", 443).to_socket_addrs().into_iter().flatten().take(4);
        let _ = tell.send(all.any(|a| TcpStream::connect_timeout(&a, INTERNET_WAIT / 2).is_ok()));
    });
    started.is_ok() && tokio::time::timeout(INTERNET_WAIT, told).await.is_ok_and(|r| r == Ok(true))
}

// ---------------------------------------------------------------- what is said about it

/// What is the case, and what the person can do about it.
pub type Said = (&'static str, &'static str);

pub const NO_INTERNET: Said = (
    "This machine does not reach the internet directly.",
    "Check the connection. If this network only allows a proxy, Tether cannot use it.",
);
const ASK_IT: &str = "Tether does not go around that. Ask IT to allow HTTPS (port 443) to dns.iroh.link and \
                      *.relay.n0.iroh.link, or use another network.";
const NO_ANSWER: &str = "The network may block it, a firewall on this computer may hold Tether back, or it is down just \
                         now. Try another network. Tether does not go around a company's filter: there, ask IT to allow \
                         HTTPS (port 443) to dns.iroh.link and *.relay.n0.iroh.link.";
const OPENED: Said = (
    "Something opens encrypted connections to look inside, and Tether does not accept that.",
    "It is a company network or a virus scanner. IT has to leave dns.iroh.link and *.relay.n0.iroh.link out of it.",
);
const CLOCK: Said = (
    "Encrypted connections fail because of a date. The clock of this machine is probably wrong.",
    "Set date and time to automatic, then try again.",
);

pub fn about_names(t: Trouble) -> Said {
    match t {
        Trouble::Silent => ("The name service (dns.iroh.link) does not answer from here.", NO_ANSWER),
        Trouble::Blocked => ("This network blocks the name service (dns.iroh.link).", ASK_IT),
        Trouble::Opened => OPENED,
        Trouble::Clock => CLOCK,
        Trouble::Busy => ("The name service (dns.iroh.link) has a problem now.", "Try again in a few minutes."),
    }
}

pub fn about_relays(t: Trouble) -> Said {
    match t {
        Trouble::Silent => ("No relay (*.relay.n0.iroh.link) answers from here.", NO_ANSWER),
        Trouble::Blocked => ("This network blocks the relays (*.relay.n0.iroh.link).", ASK_IT),
        Trouble::Opened => OPENED,
        Trouble::Clock => CLOCK,
        Trouble::Busy => ("The relays have a problem now.", "Try again in a few minutes."),
    }
}

/// As one text, each sentence once.
pub fn join(all: &[Said]) -> String {
    let mut out: Vec<&str> = Vec::new();
    for s in all.iter().map(|s| s.0).chain(all.iter().map(|s| s.1)) {
        if !out.contains(&s) {
            out.push(s);
        }
    }
    out.join(" ")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    /// How the stand-in for the name service behaves.
    #[derive(Clone, Copy, PartialEq)]
    pub(crate) enum Kind {
        Good,
        /// Takes everything and has nothing.
        Forgets,
        /// Says the same to everything.
        Always(u16),
    }

    /// A small name service on this machine. It serves until the tests end.
    pub(crate) fn service(kind: Kind) -> String {
        let door = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/pkarr", door.local_addr().unwrap());
        std::thread::spawn(move || {
            let mut held: HashMap<String, Vec<u8>> = HashMap::new();
            for line in door.incoming().flatten() {
                let _ = line.set_read_timeout(Some(Duration::from_secs(5)));
                let mut r = BufReader::new(line);
                let (mut first, mut len) = (String::new(), 0usize);
                if r.read_line(&mut first).is_err() {
                    continue;
                }
                loop {
                    let mut h = String::new();
                    if r.read_line(&mut h).is_err() || h.trim().is_empty() {
                        break;
                    }
                    if let Some(n) = h.to_lowercase().strip_prefix("content-length:") {
                        len = n.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; len];
                if r.read_exact(&mut body).is_err() {
                    continue;
                }
                let words: Vec<&str> = first.split(' ').collect();
                let (put, path) = (words[0] == "PUT", words.get(1).copied().unwrap_or_default().to_string());
                let (status, answer) = match kind {
                    Kind::Always(s) => (s, b"<html>This page is not allowed here</html>".to_vec()),
                    Kind::Forgets => (if put { 204 } else { 404 }, Vec::new()),
                    Kind::Good if put => {
                        held.insert(path, body);
                        (204, Vec::new())
                    }
                    Kind::Good => held.get(&path).map_or((404, Vec::new()), |b| (200, b.clone())),
                };
                let head = format!("HTTP/1.1 {status} x\r\nconnection: close\r\ncontent-length: {}\r\n\r\n", answer.len());
                let mut line = r.into_inner();
                let _ = line.write_all(head.as_bytes()).and_then(|()| line.write_all(&answer));
            }
        });
        url
    }

    async fn endpoint() -> Endpoint {
        Endpoint::builder(iroh::endpoint::presets::Minimal).relay_mode(iroh::RelayMode::Disabled).bind().await.unwrap()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_filter_is_told_from_the_service() {
        let end = endpoint().await;
        let at = |kind| Names::at(&service(kind), &end).unwrap();
        let nobody = SecretKey::generate().public();

        assert_eq!(at(Kind::Good).try_out().await, Ok(()));
        assert_eq!(at(Kind::Good).look(nobody).await, Ok(None));
        assert_eq!(at(Kind::Forgets).try_out().await, Err(Trouble::Silent));
        assert_eq!(at(Kind::Always(403)).try_out().await, Err(Trouble::Blocked));
        assert_eq!(at(Kind::Always(503)).try_out().await, Err(Trouble::Busy));
        assert_eq!(at(Kind::Always(429)).try_out().await, Err(Trouble::Busy));
        // A page of its own, with a yes.
        assert_eq!(at(Kind::Always(200)).try_out().await, Err(Trouble::Silent));
        assert_eq!(at(Kind::Always(200)).look(nobody).await, Err(Trouble::Silent));
        let closed = Names::at("http://127.0.0.1:1/pkarr", &end).unwrap();
        assert_eq!((closed.try_out().await, closed.look(nobody).await), (Err(Trouble::Silent), Err(Trouble::Silent)));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_record_says_when_and_whether_there_is_a_relay() {
        let end = endpoint().await;
        let names = Names::at(&service(Kind::Good), &end).unwrap();
        let key = SecretKey::generate();
        let put = async |info: EndpointInfo| names.0.publish(&info.to_pkarr_signed_packet(&key, 30).unwrap()).await.unwrap();
        put(EndpointInfo::new(key.public()).with_relay_url("https://r.test".parse().unwrap())).await;
        let l = names.look(key.public()).await.unwrap().unwrap();
        assert!(l.fresh() && l.at.abs_diff(now()) < 60, "{l:?}");
        assert!(!Listed { at: l.at - 3600, ..l }.fresh() && !Listed { at: l.at + 3600, ..l }.fresh());
        assert!(!Listed { relay: false, ..l }.fresh());
    }

    #[test]
    fn a_failed_connection_says_why() {
        // As rustls and reqwest word them.
        for (text, is) in [
            ("client error (Connect): invalid peer certificate: UnknownIssuer", Trouble::Opened),
            ("invalid peer certificate: certificate not valid for name \"dns.iroh.link\"", Trouble::Opened),
            ("invalid peer certificate: certificate expired: verification time 1 (UNIX), but certificate is not valid after 0", Trouble::Clock),
            ("invalid peer certificate: certificate not valid yet: verification time 1 (UNIX)", Trouble::Clock),
            ("invalid peer certificate: NotValidYet", Trouble::Clock),
            ("tcp connect error: Connection refused (os error 61)", Trouble::Silent),
            ("", Trouble::Silent),
        ] {
            assert_eq!(trouble(text), is, "{text}");
        }
    }

    #[test]
    fn each_sentence_is_said_once_and_every_console_can_show_it() {
        for t in [Trouble::Silent, Trouble::Blocked] {
            let both = join(&[about_names(t), about_relays(t)]);
            assert_eq!(both.to_lowercase().matches("ask it").count(), 1);
            assert!(both.contains("(dns.iroh.link)") && both.contains("(*.relay.n0.iroh.link)"));
            // No answer proves no filter.
            assert_eq!(both.contains("This network blocks"), t == Trouble::Blocked);
        }
        for t in [Trouble::Silent, Trouble::Blocked, Trouble::Opened, Trouble::Clock, Trouble::Busy] {
            assert!(join(&[about_names(t), about_relays(t), NO_INTERNET]).is_ascii());
        }
    }
}
