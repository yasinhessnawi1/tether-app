//! A line as through a relay that passes on little: 50 KB a second each way, a round of 200 ms,
//! and what comes faster waits instead of being lost.
//!
//! One side has only IPv4 and the other only IPv6, so nothing gets past the piece in between.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use iroh::address_lookup::memory::MemoryLookup;
use iroh::endpoint::{presets, Builder};
use iroh::{Endpoint, EndpointAddr, RelayMode};
use tokio::net::UdpSocket;
use tokio::sync::mpsc;
use tokio::time::Instant;

pub const A_SECOND: f64 = 50_000.0;
pub const ROUND: Duration = Duration::from_millis(200);

#[derive(Clone)]
pub struct Slow {
    lookup: MemoryLookup,
    /// The side that is asked, behind the slow line.
    far: bool,
    pub old: bool,
    pub passed: Arc<AtomicU64>,
}

impl Slow {
    /// This side, and the one it asks.
    pub fn two(old: bool, far_old: bool) -> (Slow, Slow) {
        let here = Slow { lookup: MemoryLookup::new(), far: false, old, passed: Arc::default() };
        (here.clone(), Slow { far: true, old: far_old, ..here })
    }

    pub fn builder(&self) -> Builder {
        let at: SocketAddr = if self.far { "[::1]:0" } else { "127.0.0.1:0" }.parse().unwrap();
        let builder = Endpoint::builder(presets::Minimal).relay_mode(RelayMode::Disabled).address_lookup(self.lookup.clone());
        builder.clear_ip_transports().bind_addr(at).unwrap()
    }

    /// Others find this endpoint only at the other end of the line.
    pub async fn lay(&self, endpoint: &Endpoint) {
        if !self.far {
            return;
        }
        let far = endpoint.bound_sockets().into_iter().find(|s| s.is_ipv6()).unwrap();
        let (near, beyond) = (Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap()), Arc::new(UdpSocket::bind("[::1]:0").await.unwrap()));
        self.lookup.add_endpoint_info(EndpointAddr::new(endpoint.id()).with_ip_addr(near.local_addr().unwrap()));
        let caller = Arc::new(Mutex::new(None));
        self.carry(Arc::clone(&near), Arc::clone(&beyond), Arc::new(Mutex::new(Some(far))), Some(Arc::clone(&caller)));
        self.carry(beyond, near, caller, None);
    }

    fn carry(&self, from: Arc<UdpSocket>, to: Arc<UdpSocket>, whom: Arc<Mutex<Option<SocketAddr>>>, heard: Option<Arc<Mutex<Option<SocketAddr>>>>) {
        let (queue, mut queued) = mpsc::unbounded_channel::<(Instant, Vec<u8>)>();
        let passed = Arc::clone(&self.passed);
        tokio::spawn(async move {
            let mut free = Instant::now();
            let mut buf = vec![0; 65536];
            loop {
                // On Windows a closed socket at the other end is said here, and means nothing.
                let Ok((n, by)) = from.recv_from(&mut buf).await else { continue };
                if let Some(heard) = &heard {
                    *heard.lock().unwrap() = Some(by);
                }
                free = free.max(Instant::now()) + Duration::from_secs_f64(n as f64 / A_SECOND);
                passed.fetch_add(n as u64, Ordering::SeqCst);
                if queue.send((free + ROUND / 2, buf[..n].to_vec())).is_err() {
                    return;
                }
            }
        });
        tokio::spawn(async move {
            while let Some((at, bytes)) = queued.recv().await {
                tokio::time::sleep_until(at).await;
                let whom = *whom.lock().unwrap();
                if let Some(whom) = whom {
                    let _ = to.send_to(&bytes, whom).await;
                }
            }
        });
    }
}
