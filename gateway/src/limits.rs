// Copyright (c) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! What one caller, and all callers together, may ask of this gateway.

use std::net::{IpAddr, Ipv6Addr};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use dashmap::DashMap;
use serde::{Deserialize, Serialize};

/// `[limits]` in the gateway's file. A misspelt one is refused, not ignored.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LimitsConfig {
    /// Requests a caller may make every second, for as long as it likes.
    pub requests_per_second: u32,
    /// Requests a caller may make at once.
    pub burst: u32,
    /// Requests of all callers together, every second.
    pub requests_per_second_total: u32,
    /// Connections a caller may hold.
    pub connections: u32,
    /// Connections of all callers together.
    pub connections_total: u32,
    /// Streams of measurements a caller may watch.
    pub streams: u32,
    /// Streams of all callers together.
    pub streams_total: u32,
    /// Size of a request's body.
    pub body_bytes: usize,
    /// Time to finish a handshake, to send a request, and to take the answer.
    pub deadline_secs: u64,
    /// Time after which a connection that asks nothing is closed.
    pub idle_secs: u64,
}

impl Default for LimitsConfig {
    fn default() -> Self {
        Self {
            requests_per_second: 20,
            burst: 100,
            requests_per_second_total: 2_000,
            connections: 32,
            connections_total: 2_000,
            streams: 4,
            streams_total: 200,
            body_bytes: 16 * 1024,
            deadline_secs: 10,
            idle_secs: 60,
        }
    }
}

/// Requests that may still be made now; refills with time.
#[derive(Debug)]
struct Allowance {
    left: f64,
    most: f64,
    per_second: f64,
    counted: Instant,
}

impl Allowance {
    fn full(most: u32, per_second: u32) -> Self {
        Self {
            left: most.into(),
            most: most.into(),
            per_second: per_second.into(),
            counted: Instant::now(),
        }
    }

    fn refill(&mut self) {
        let now = Instant::now();
        let earned = now.duration_since(self.counted).as_secs_f64() * self.per_second;
        self.left = (self.left + earned).min(self.most);
        self.counted = now;
    }

    fn take(&mut self) -> bool {
        self.refill();
        let some = self.left >= 1.0;
        if some {
            self.left -= 1.0;
        }
        some
    }
}

/// What is counted for as long as it lasts.
#[derive(Debug, Clone, Copy)]
enum Lasting {
    Connection,
    Stream,
}

#[derive(Debug)]
struct Caller {
    requests: Allowance,
    /// Of each [`Lasting`].
    holds: [u32; 2],
}

impl Caller {
    /// Nothing is lost by forgetting this caller.
    fn is_like_new(&mut self) -> bool {
        self.requests.refill();
        self.holds == [0, 0] && self.requests.left >= self.requests.most
    }
}

/// Who a request counts against: an IPv4 address, or the /64 of an IPv6 address, because one home
/// has a whole /64 to itself.
fn caller(address: IpAddr) -> IpAddr {
    match address.to_canonical() {
        IpAddr::V6(v6) => {
            let [a, b, c, d, ..] = v6.segments();
            Ipv6Addr::new(a, b, c, d, 0, 0, 0, 0).into()
        }
        v4 => v4,
    }
}

/// Counts what callers ask for.
#[derive(Debug)]
pub struct Limits {
    config: LimitsConfig,
    callers: DashMap<IpAddr, Caller>,
    requests: Mutex<Allowance>,
    /// Of each [`Lasting`], by all callers.
    held: [AtomicUsize; 2],
    refused: AtomicU64,
}

impl Limits {
    pub fn new(config: LimitsConfig) -> Arc<Self> {
        let total = config.requests_per_second_total;
        Arc::new(Self {
            callers: DashMap::new(),
            requests: Mutex::new(Allowance::full(total, total)),
            held: Default::default(),
            refused: AtomicU64::new(0),
            config,
        })
    }

    pub fn body_bytes(&self) -> usize {
        self.config.body_bytes
    }

    pub fn deadline(&self) -> Duration {
        Duration::from_secs(self.config.deadline_secs)
    }

    pub fn idle(&self) -> Duration {
        Duration::from_secs(self.config.idle_secs)
    }

    fn caller(&self, address: IpAddr) -> dashmap::mapref::one::RefMut<'_, IpAddr, Caller> {
        let LimitsConfig {
            burst,
            requests_per_second,
            ..
        } = self.config;
        self.callers
            .entry(caller(address))
            .or_insert_with(|| Caller {
                requests: Allowance::full(burst, requests_per_second),
                holds: [0, 0],
            })
    }

    /// May this address ask one more thing? A caller that has used up its own share takes nothing
    /// from the share of all.
    pub fn request(&self, address: IpAddr) -> bool {
        let allowed = self.caller(address).requests.take() && {
            let all = self.requests.lock();
            all.unwrap_or_else(PoisonError::into_inner).take()
        };
        if !allowed {
            self.refused.fetch_add(1, Relaxed);
        }
        allowed
    }

    /// Half of the connections are taken, this address's or all. From here on an address has to
    /// show that it is its own before it counts, or others could fill it up in its name.
    pub fn crowded(&self, address: IpAddr) -> bool {
        let kind = Lasting::Connection as usize;
        let all = self.held[kind].load(Relaxed);
        let own = self.callers.get(&caller(address));
        all >= self.config.connections_total as usize / 2
            || own.is_some_and(|c| c.holds[kind] >= self.config.connections / 2)
    }

    /// Count a connection for as long as the answer is kept; `None` is one too many.
    pub fn connection(self: &Arc<Self>, address: IpAddr) -> Option<Held> {
        let (own, all) = (self.config.connections, self.config.connections_total);
        self.hold(Lasting::Connection, address, own, all)
    }

    /// The same for a stream of measurements.
    pub fn stream(self: &Arc<Self>, address: IpAddr) -> Option<Held> {
        let (own, all) = (self.config.streams, self.config.streams_total);
        self.hold(Lasting::Stream, address, own, all)
    }

    fn hold(self: &Arc<Self>, kind: Lasting, address: IpAddr, own: u32, all: u32) -> Option<Held> {
        let held = Held {
            limits: self.clone(),
            kind: kind as usize,
            address,
        };
        let of_all = self.held[held.kind].fetch_add(1, Relaxed) + 1;
        let of_own = {
            let mut caller = self.caller(address);
            caller.holds[held.kind] += 1;
            caller.holds[held.kind]
        };
        if of_own > own || of_all > all as usize {
            self.refused.fetch_add(1, Relaxed);
            return None; // `held` gives both back.
        }
        Some(held)
    }

    /// Forget callers that are gone. Returns how much was refused since the last time.
    pub fn tidy(&self) -> u64 {
        self.callers.retain(|_, caller| !caller.is_like_new());
        self.refused.swap(0, Relaxed)
    }
}

/// One counted connection or stream.
#[derive(Debug)]
pub struct Held {
    limits: Arc<Limits>,
    kind: usize,
    address: IpAddr,
}

impl Drop for Held {
    fn drop(&mut self) {
        self.limits.held[self.kind].fetch_sub(1, Relaxed);
        self.limits.caller(self.address).holds[self.kind] -= 1;
        let key = caller(self.address);
        let callers = &self.limits.callers;
        callers.remove_if_mut(&key, |_, caller| caller.is_like_new());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits(change: impl FnOnce(&mut LimitsConfig)) -> Arc<Limits> {
        let mut config = LimitsConfig {
            requests_per_second: 0,
            ..LimitsConfig::default()
        };
        change(&mut config);
        Limits::new(config)
    }

    fn ip(text: &str) -> IpAddr {
        text.parse().expect("test: address")
    }

    #[test]
    fn callers_are_told_apart() {
        assert_eq!(caller(ip("2001:db8:1:2:3::4")), ip("2001:db8:1:2::"));
        assert_ne!(caller(ip("2001:db8:1:2::1")), caller(ip("2001:db8:1:3::1")));
        // How an IPv4 caller looks to a gateway that listens on [::]
        assert_eq!(caller(ip("::ffff:192.0.2.7")), ip("192.0.2.7"));
        assert_ne!(caller(ip("::ffff:192.0.2.7")), caller(ip("192.0.2.8")));
    }

    #[test]
    fn a_greedy_caller_takes_nothing_from_the_others() {
        let limits = limits(|c| {
            c.burst = 3;
            c.requests_per_second_total = 5;
        });
        let asked = (0..100).filter(|_| limits.request(ip("192.0.2.1")));
        assert_eq!(asked.count(), 3);
        assert!(limits.request(ip("192.0.2.2")));
        assert_eq!(limits.tidy(), 97);
    }

    #[test]
    fn requests_come_back_with_time() {
        let limits = limits(|c| {
            c.burst = 1;
            c.requests_per_second = 50;
        });
        assert!(limits.request(ip("::1")) && !limits.request(ip("::1")));
        std::thread::sleep(Duration::from_millis(30));
        assert!(limits.request(ip("::1")));
    }

    #[test]
    fn connections_are_given_back() {
        let limits = limits(|c| {
            c.connections = 2;
            c.connections_total = 3;
        });
        let first = limits.connection(ip("192.0.2.1"));
        let second = limits.connection(ip("192.0.2.1"));
        assert!(first.is_some() && second.is_some());
        assert!(limits.connection(ip("192.0.2.1")).is_none());
        let other = limits.connection(ip("192.0.2.2"));
        assert!(other.is_some() && limits.connection(ip("192.0.2.3")).is_none());
        drop((first, second, other));
        assert_eq!(limits.held[0].load(Relaxed), 0);
        assert!(
            limits.callers.is_empty(),
            "callers that are gone cost nothing"
        );
    }

    #[test]
    fn streams_are_counted_apart_from_connections() {
        let limits = limits(|c| {
            c.streams = 1;
            c.connections = 1;
        });
        let home = ip("2001:db8::1");
        let (connection, stream) = (limits.connection(home), limits.stream(home));
        assert!(connection.is_some() && stream.is_some());
        assert!(limits.stream(ip("2001:db8::2")).is_none());
        drop(stream);
        assert!(limits.stream(home).is_some() && limits.connection(home).is_none());
    }

    #[test]
    fn a_misspelt_limit_is_refused() {
        assert!(toml::from_str::<LimitsConfig>("burst = 5").is_ok_and(|c| c.burst == 5));
        assert!(toml::from_str::<LimitsConfig>("bursts = 5").is_err());
    }
}
