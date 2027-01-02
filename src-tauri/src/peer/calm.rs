//! How much is on its way at once.
//!
//! A relay passes on only so much a second, and what comes faster it lets wait instead of losing
//! it. The usual rule slows down when something is lost, so it never does there: a large answer
//! goes on its way as a whole, and every key behind it waits for seconds. So here the time an
//! answer takes counts too: once it is much longer than the shortest one, less is sent at once.
//!
//! That holds the sender. One that is older than this rule is held by `NARROW`: no more than that
//! may be on its way to this machine over a relay.

use std::any::Any;
use std::sync::Arc;
use std::time::{Duration, Instant};

use iroh::endpoint::{Controller, ControllerFactory, ControllerMetrics, RttEstimator, VarInt};
use noq_proto::congestion::CubicConfig;

/// About what a relay passes on in the time one round over it takes, and a little more.
pub const NARROW: VarInt = VarInt::from_u32(16 * 1024);
/// A direct way has room.
pub const WIDE: VarInt = VarInt::from_u32(2 * 1024 * 1024);

/// So much longer than the shortest round may one take.
const MOST: Duration = Duration::from_millis(150);
/// The shortest round is that of the last one or two of these: the way may change.
const SPAN: Duration = Duration::from_secs(30);
/// Never fewer packets than this at once.
const FLOOR: u64 = 6;

/// The usual rule, and this one on top of it.
#[derive(Debug, Default)]
pub struct Calm;

impl ControllerFactory for Calm {
    fn build(self: Arc<Self>, now: Instant, mtu: u16) -> Box<dyn Controller> {
        Box::new(Line::new(Arc::new(CubicConfig::default()).build(now, mtu), now, mtu))
    }
}

#[derive(Debug)]
struct Line {
    usual: Box<dyn Controller>,
    mtu: u64,
    /// None: the usual rule alone.
    cap: Option<u64>,
    least: Option<Duration>,
    /// Of the span before this one.
    older: Option<Duration>,
    span: Instant,
    /// What was sent before this moment says nothing about the last step.
    step: Instant,
}

impl Line {
    fn new(usual: Box<dyn Controller>, now: Instant, mtu: u16) -> Line {
        Line { usual, mtu: mtu.into(), cap: None, least: None, older: None, span: now, step: now }
    }

    fn floor(&self) -> u64 {
        FLOOR * self.mtu
    }

    /// A packet that left at `sent` has arrived. True: the usual rule may send more for it.
    fn arrived(&mut self, now: Instant, sent: Instant, idle: bool) -> bool {
        let took = now.saturating_duration_since(sent);
        if now.saturating_duration_since(self.span) > SPAN {
            self.older = self.least.take();
            self.span = now;
            // The queue runs empty for a moment, so that the shortest round is seen again.
            self.cap = self.cap.map(|_| self.floor());
        }
        self.least = Some(self.least.map_or(took, |l| l.min(took)));
        let least = self.least.into_iter().chain(self.older).min().unwrap_or(took);
        if sent >= self.step {
            if took > least + MOST {
                let fits = self.window() as f64 * (least + MOST).as_secs_f64() / took.as_secs_f64();
                self.cap = Some((fits as u64).max(self.floor()));
                self.step = now;
            } else if let Some(cap) = self.cap.filter(|_| !idle && took < least + MOST / 2) {
                let more = cap + (cap / 8).max(self.mtu);
                self.cap = Some(more).filter(|c| *c < self.usual.window());
                self.step = now;
            }
        }
        self.cap.is_none()
    }
}

impl Controller for Line {
    fn on_sent(&mut self, now: Instant, bytes: u64, largest_pn: u64) {
        self.usual.on_sent(now, bytes, largest_pn);
    }

    fn on_packet_sent(&mut self, now: Instant, bytes: u16, pn: u64) {
        self.usual.on_packet_sent(now, bytes, pn);
    }

    fn on_cwnd_limited(&mut self) {
        self.usual.on_cwnd_limited();
    }

    fn on_ack(&mut self, now: Instant, sent: Instant, bytes: u64, pn: u64, app_limited: bool, rtt: &RttEstimator) {
        let more = self.arrived(now, sent, app_limited);
        self.usual.on_ack(now, sent, bytes, pn, app_limited || !more, rtt);
    }

    fn on_end_acks(&mut self, now: Instant, in_flight: u64, app_limited: bool, largest_packet_num_acked: Option<u64>) {
        self.usual.on_end_acks(now, in_flight, app_limited, largest_packet_num_acked);
    }

    fn on_congestion_event(&mut self, now: Instant, sent: Instant, is_persistent_congestion: bool, is_ecn: bool, lost_bytes: u64, largest_lost_pn: u64) {
        self.usual.on_congestion_event(now, sent, is_persistent_congestion, is_ecn, lost_bytes, largest_lost_pn);
    }

    fn on_packet_lost(&mut self, lost_bytes: u16, pn: u64, now: Instant) {
        self.usual.on_packet_lost(lost_bytes, pn, now);
    }

    fn on_spurious_congestion_event(&mut self) {
        self.usual.on_spurious_congestion_event();
    }

    fn on_mtu_update(&mut self, new_mtu: u16) {
        self.mtu = new_mtu.into();
        self.usual.on_mtu_update(new_mtu);
    }

    fn on_ack_frequency_update(&mut self, ack_eliciting_threshold: u64, requested_max_ack_delay: Duration) {
        self.usual.on_ack_frequency_update(ack_eliciting_threshold, requested_max_ack_delay);
    }

    fn window(&self) -> u64 {
        self.cap.unwrap_or(u64::MAX).min(self.usual.window())
    }

    fn metrics(&self) -> ControllerMetrics {
        let mut m = self.usual.metrics();
        m.congestion_window = self.window();
        m
    }

    fn clone_box(&self) -> Box<dyn Controller> {
        Box::new(Line { usual: self.usual.clone_box(), ..*self })
    }

    fn initial_window(&self) -> u64 {
        self.usual.initial_window()
    }

    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    const PACKET: u64 = 1200;

    /// As the usual rule where nothing is ever lost.
    #[derive(Debug, Clone)]
    struct Grows(Arc<AtomicU64>);

    impl Controller for Grows {
        fn on_congestion_event(&mut self, _: Instant, _: Instant, _: bool, _: bool, _: u64, _: u64) {}
        fn on_mtu_update(&mut self, _: u16) {}
        fn window(&self) -> u64 {
            self.0.load(Ordering::SeqCst)
        }
        fn clone_box(&self) -> Box<dyn Controller> {
            Box::new(self.clone())
        }
        fn initial_window(&self) -> u64 {
            10 * PACKET
        }
        fn into_any(self: Box<Self>) -> Box<dyn Any> {
            self
        }
    }

    /// Sends for so long as fast as it may. The longest wait in the queue after the first
    /// `settled`, and how much of what the way can carry it has carried.
    fn sends(calm: bool, bytes_a_second: f64, base: Duration, secs: u64, settled: u64) -> (Duration, f64) {
        let start = Instant::now();
        let window = Arc::new(AtomicU64::new(10 * PACKET));
        let mut line = Line::new(Box::new(Grows(Arc::clone(&window))), start, PACKET as u16);
        let (mut now, mut free, mut carried, mut worst) = (start, start, 0, Duration::ZERO);
        let mut under_way: VecDeque<(Instant, Instant)> = VecDeque::new();
        while now < start + Duration::from_secs(secs) {
            let may = if calm { line.window() } else { window.load(Ordering::SeqCst) };
            while (under_way.len() as u64 + 1) * PACKET <= may {
                free = free.max(now) + Duration::from_secs_f64(PACKET as f64 / bytes_a_second);
                under_way.push_back((now, free + base));
            }
            let (sent, at) = under_way.pop_front().unwrap();
            now = at;
            carried += PACKET;
            if line.arrived(now, sent, false) || !calm {
                window.fetch_add(PACKET, Ordering::SeqCst);
            }
            if now > start + Duration::from_secs(settled) {
                worst = worst.max(now - sent - base);
            }
        }
        (worst, carried as f64 / (bytes_a_second * secs as f64))
    }

    #[test]
    fn a_slow_way_that_loses_nothing_gets_no_long_queue() {
        let (relay, round) = (50_000.0, Duration::from_millis(200));
        let (before, _) = sends(false, relay, round, 20, 5);
        assert!(before > Duration::from_secs(3), "the usual rule: {before:?}");
        let (after, used) = sends(true, relay, round, 90, 3);
        assert!(after < Duration::from_millis(300), "{after:?}");
        assert!(used > 0.85, "{used}");
    }

    #[test]
    fn a_fast_way_is_used_as_before() {
        for (rate, round) in [(20e6, 15), (5e6, 60), (60e6, 1)] {
            let (_, used) = sends(true, rate, Duration::from_millis(round), 20, 3);
            assert!(used > 0.9, "{rate} bytes a second, a round of {round} ms: {used}");
        }
    }
}
