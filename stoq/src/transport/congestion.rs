// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! How a connection reacts to lost packets.
//!
//! CUBIC takes every loss for a sign that the line is full and sends a third less. On a line that
//! loses packets for other reasons, a radio link for one, it ends at a small part of what the line
//! carries. [`Sparing`] is CUBIC that lets such losses pass: fewer than two in a hundred, while no
//! queue builds up. Two in a hundred is also what BBRv3 puts up with (draft-ietf-ccwg-bbr).

use std::any::Any;
use std::sync::Arc;
use std::time::{Duration, Instant};

use quinn::congestion::{Controller, ControllerFactory, ControllerMetrics, Cubic, CubicConfig};
use quinn_proto::RttEstimator;

/// Losses are counted over the last bytes sent, this many at most.
const COUNTED: u64 = 512 * 1024;
/// One lost byte in so many is let pass.
const ONE_IN: u64 = 50;
/// And so many packets more, or a short message could not lose one.
const AND_PACKETS: u64 = 2;
/// Packets leave in bundles of up to so many, and some lines lose a bundle whole.
const BUNDLE: u64 = 10;
/// Round trips longer than the shortest, by an eighth of it and by this, speak for a queue.
const QUEUE: Duration = Duration::from_millis(4);
/// The shortest round trip is that of the last one to two such spans: a line can get longer.
const REMEMBERED: Duration = Duration::from_secs(15);

#[derive(Debug, Default)]
pub(super) struct SparingConfig(Arc<CubicConfig>);

impl ControllerFactory for SparingConfig {
    fn build(self: Arc<Self>, now: Instant, mtu: u16) -> Box<dyn Controller> {
        Box::new(Sparing {
            cubic: Cubic::new(self.0.clone(), now, mtu),
            mtu: u64::from(mtu),
            arrived: 0,
            lost: 0,
            shortest: Shortest::new(now),
            queue: false,
        })
    }
}

#[derive(Debug, Clone)]
struct Sparing {
    cubic: Cubic,
    mtu: u64,
    /// Bytes of late, by what became of them.
    arrived: u64,
    lost: u64,
    shortest: Shortest,
    /// Whether packets wait somewhere on the line.
    queue: bool,
}

/// The shortest round trip of this span and of the one before.
#[derive(Debug, Clone)]
struct Shortest {
    since: Instant,
    now: Duration,
    before: Duration,
}

impl Shortest {
    fn new(since: Instant) -> Self {
        Self {
            since,
            now: Duration::MAX,
            before: Duration::MAX,
        }
    }

    /// Whether a round trip of `rtt` speaks for a queue.
    fn is_exceeded_by(&mut self, now: Instant, rtt: Duration) -> bool {
        if now.duration_since(self.since) > REMEMBERED {
            (self.since, self.before, self.now) = (now, self.now, rtt);
        }
        self.now = self.now.min(rtt);
        let shortest = self.now.min(self.before);
        rtt > shortest + (shortest / 8).max(QUEUE)
    }
}

impl Sparing {
    /// Whether what was lost of late speaks for a line that is full.
    fn is_congested(&self) -> bool {
        let spared = (self.arrived + self.lost) / ONE_IN + AND_PACKETS * self.mtu;
        self.queue || self.lost > spared
    }

    /// A bundle counts as the few packets that are let pass, not as ten signs of a full line.
    fn count(&mut self, lost: u64) {
        let is_one_bundle = lost <= BUNDLE * self.mtu;
        self.lost += if is_one_bundle {
            lost.min(AND_PACKETS * self.mtu)
        } else {
            lost
        };
    }

    fn forget_the_oldest(&mut self) {
        if self.arrived + self.lost > COUNTED {
            self.arrived /= 2;
            self.lost /= 2;
        }
    }
}

impl Controller for Sparing {
    fn on_ack(
        &mut self,
        now: Instant,
        sent: Instant,
        bytes: u64,
        app_limited: bool,
        rtt: &RttEstimator,
    ) {
        self.queue = self.shortest.is_exceeded_by(now, rtt.get());
        self.arrived += bytes;
        self.forget_the_oldest();
        self.cubic.on_ack(now, sent, bytes, app_limited, rtt);
    }

    fn on_congestion_event(&mut self, now: Instant, sent: Instant, persistent: bool, lost: u64) {
        self.count(lost);
        let told_by_the_line = lost == 0; // An ECN mark: nothing is lost yet.
        if persistent || told_by_the_line || self.is_congested() {
            self.cubic.on_congestion_event(now, sent, persistent, lost);
            (self.arrived, self.lost) = (0, 0);
        }
    }

    fn on_mtu_update(&mut self, new_mtu: u16) {
        self.mtu = u64::from(new_mtu);
        self.cubic.on_mtu_update(new_mtu);
    }

    fn window(&self) -> u64 {
        self.cubic.window()
    }

    fn metrics(&self) -> ControllerMetrics {
        self.cubic.metrics()
    }

    fn clone_box(&self) -> Box<dyn Controller> {
        Box::new(self.clone())
    }

    fn initial_window(&self) -> u64 {
        self.cubic.initial_window()
    }

    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }
}

#[cfg(test)]
#[path = "tests/congestion.rs"]
mod tests;
