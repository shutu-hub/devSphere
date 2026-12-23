use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use serde::Serialize;

const BYTES_PER_SECOND: u64 = 250_000;
const BASE_DELAY_MS: u64 = 75;
const JITTER_MS: u64 = 30;
const LOSS_PERCENT: u64 = 3;
const MAX_DATAGRAMS: usize = 512;
const MAX_QUEUE_WAIT: Duration = Duration::from_millis(200);

struct ScheduledDatagram {
    bytes: Box<[u8]>,
    address: SocketAddr,
    offered_at: Instant,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Counters {
    offered: u64,
    released: u64,
    random_drops: u64,
    queue_drops: u64,
    released_payload_bytes: u64,
    min_delay_ms: Option<u64>,
    max_delay_ms: u64,
    peak_queued: usize,
    min_release_delay_us: Option<u64>,
    max_release_delay_us: u64,
}

pub struct Link {
    next_transmission: Instant,
    loss_random: u64,
    delay_random: u64,
    queue: BTreeMap<(Instant, u64), ScheduledDatagram>,
    counters: Counters,
}

fn sample(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e3779b97f4a7c15);
    let mut value = *state;
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d049bb133111eb);
    value ^ (value >> 31)
}

impl Link {
    fn new(now: Instant, seed: u64) -> Self {
        Self {
            next_transmission: now,
            loss_random: seed,
            delay_random: seed ^ 0x81ce9deaa73cb6db,
            queue: BTreeMap::new(),
            counters: Counters::default(),
        }
    }

    pub fn offer(&mut self, bytes: &[u8], address: SocketAddr, now: Instant) {
        self.counters.offered += 1;
        let transmission = now.max(self.next_transmission);
        if self.queue.len() >= MAX_DATAGRAMS || transmission - now > MAX_QUEUE_WAIT {
            self.counters.queue_drops += 1;
            return;
        }
        let wire_bytes = bytes.len() as u64 + 28; // IPv4 and UDP headers.
        let nanos = (wire_bytes * 1_000_000_000).div_ceil(BYTES_PER_SECOND);
        self.next_transmission = transmission + Duration::from_nanos(nanos);
        if sample(&mut self.loss_random) % 100 < LOSS_PERCENT {
            self.counters.random_drops += 1;
            return;
        }
        let delay =
            BASE_DELAY_MS - JITTER_MS + sample(&mut self.delay_random) % (2 * JITTER_MS + 1);
        self.counters.min_delay_ms = Some(
            self.counters
                .min_delay_ms
                .map_or(delay, |min| min.min(delay)),
        );
        self.counters.max_delay_ms = self.counters.max_delay_ms.max(delay);
        let due = self.next_transmission + Duration::from_millis(delay);
        self.queue.insert(
            (due, self.counters.offered),
            ScheduledDatagram {
                bytes: bytes.into(),
                address,
                offered_at: now,
            },
        );
        self.counters.peak_queued = self.counters.peak_queued.max(self.queue.len());
    }

    pub fn pop_due(&mut self, now: Instant) -> Option<(Box<[u8]>, SocketAddr)> {
        let ((due, _), _) = self.queue.first_key_value()?;
        if *due > now {
            return None;
        }
        let (_, datagram) = self.queue.pop_first().unwrap();
        self.counters.released += 1;
        self.counters.released_payload_bytes += datagram.bytes.len() as u64;
        let delay = (now - datagram.offered_at).as_micros() as u64;
        self.counters.min_release_delay_us = Some(
            self.counters
                .min_release_delay_us
                .map_or(delay, |min| min.min(delay)),
        );
        self.counters.max_release_delay_us = self.counters.max_release_delay_us.max(delay);
        Some((datagram.bytes, datagram.address))
    }

    fn snapshot(&self) -> serde_json::Value {
        serde_json::json!({"counters": self.counters, "queued": self.queue.len()})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn burst_is_serialized_and_backlog_is_bounded() {
        let now = Instant::now();
        let address = SocketAddr::from(([127, 0, 0, 1], 1));
        let mut link = Link::new(now, 24);
        for _ in 0..100 {
            link.offer(&[0; 972], address, now);
        }
        // 1,000 on-wire bytes at 250,000 bytes/s use 4 ms per datagram.
        assert_eq!(link.next_transmission - now, Duration::from_millis(204));
        assert_eq!(link.counters.queue_drops, 49);
        assert!(link.pop_due(now + Duration::from_millis(48)).is_none());
        let end = now + Duration::from_secs(1);
        while link.pop_due(end).is_some() {}
        assert_eq!(
            link.counters.offered,
            link.counters.released + link.counters.queue_drops + link.counters.random_drops
        );
    }
}

pub struct WeakNetwork {
    pub active: bool,
    pub inbound: Link,
    pub outbound: Link,
}

impl WeakNetwork {
    pub fn new(now: Instant, seed: u64) -> Self {
        Self {
            active: true,
            inbound: Link::new(now, seed),
            outbound: Link::new(now, seed ^ 0xc5ee33d372cc11b7),
        }
    }

    pub fn snapshot(&self) -> serde_json::Value {
        serde_json::json!({
            "active": self.active,
            "baseDelayMs": BASE_DELAY_MS,
            "jitterMs": JITTER_MS,
            "rateBpsPerDirection": BYTES_PER_SECOND * 8,
            "lossPercent": LOSS_PERCENT,
            "inbound": self.inbound.snapshot(),
            "outbound": self.outbound.snapshot(),
        })
    }
}
