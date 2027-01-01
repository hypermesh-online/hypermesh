// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! How busy this machine is, from `/proc/stat` and `/proc/net/dev`.
//!
//! The kernel counts since the machine started, so a share or a rate is the difference between two
//! readings. A [`Meter`] keeps the last one; its first answer is that nothing is known yet.

use std::fs;
use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

/// What happened between two readings. `None` is not measured.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(super) struct Usage {
    /// 0 to 100, over all processors.
    pub(super) cpu_percent: Option<f64>,
    pub(super) received_per_sec: Option<u64>,
    pub(super) sent_per_sec: Option<u64>,
}

#[derive(Debug, Default)]
pub(super) struct Meter {
    last: Mutex<Option<Reading>>,
}

impl Meter {
    /// Take a reading and compare it with the one before.
    pub(super) fn read(&self) -> Usage {
        let now = Reading {
            at: Instant::now(),
            cpu: fs::read_to_string("/proc/stat")
                .ok()
                .and_then(|text| CpuTimes::parse(&text)),
            network: fs::read_to_string("/proc/net/dev")
                .ok()
                .map(|text| Traffic::parse(&text, is_hardware)),
        };
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        let usage = last.as_ref().map(|before| now.since(before));
        *last = Some(now);
        usage.unwrap_or_default()
    }
}

/// Whether a device stands behind a network interface. What passes a bridge or a tunnel passes a
/// device too, and must not count twice.
fn is_hardware(interface: &str) -> bool {
    Path::new("/sys/class/net")
        .join(interface)
        .join("device")
        .exists()
}

#[derive(Debug)]
struct Reading {
    at: Instant,
    cpu: Option<CpuTimes>,
    network: Option<Traffic>,
}

impl Reading {
    fn since(&self, before: &Self) -> Usage {
        let secs = self.at.duration_since(before.at).as_secs_f64();
        let rate = |now: u64, then: u64| {
            let more = now.checked_sub(then)? as f64;
            (secs > 0.0).then_some((more / secs) as u64)
        };
        let cpu = self.cpu.zip(before.cpu);
        let network = self.network.zip(before.network);
        Usage {
            cpu_percent: cpu.and_then(|(now, then)| now.busy_percent_since(then)),
            received_per_sec: network.and_then(|(now, then)| rate(now.received, then.received)),
            sent_per_sec: network.and_then(|(now, then)| rate(now.sent, then.sent)),
        }
    }
}

/// Clock ticks of all processors together.
#[derive(Debug, Clone, Copy, PartialEq)]
struct CpuTimes {
    busy: u64,
    idle: u64,
}

impl CpuTimes {
    fn parse(stat: &str) -> Option<Self> {
        let line = stat.lines().find_map(|line| line.strip_prefix("cpu "))?;
        let ticks: Vec<u64> = line
            .split_whitespace()
            .map_while(|field| field.parse().ok())
            .collect();
        // What guests used, the fields after the eighth, is part of `user` and `nice` already.
        let &[user, nice, system, idle, ref rest @ ..] = ticks.as_slice() else {
            return None;
        };
        let field = |n: usize| rest.get(n).copied().unwrap_or(0);
        let (waiting, irq, softirq, stolen) = (field(0), field(1), field(2), field(3));
        Some(Self {
            busy: user + nice + system + irq + softirq + stolen,
            // Waiting for a disk leaves the processor free.
            idle: idle + waiting,
        })
    }

    fn busy_percent_since(self, before: Self) -> Option<f64> {
        let busy = self.busy.checked_sub(before.busy)? as f64;
        // The kernel's count of waiting may go back a little.
        let idle = self.idle.saturating_sub(before.idle) as f64;
        (busy + idle > 0.0).then_some(busy / (busy + idle) * 100.0)
    }
}

/// Bytes through the machine's network interfaces.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Traffic {
    received: u64,
    sent: u64,
}

impl Traffic {
    /// The interfaces that are hardware, or in a container, where none is, all but the loopback.
    fn parse(net_dev: &str, is_hardware: impl Fn(&str) -> bool) -> Self {
        let mut all: Vec<(&str, Self)> = net_dev.lines().filter_map(Self::of_line).collect();
        if all.iter().any(|(name, _)| is_hardware(name)) {
            all.retain(|(name, _)| is_hardware(name));
        }
        all.iter().fold(Self::default(), |sum, (_, one)| Self {
            received: sum.received + one.received,
            sent: sum.sent + one.sent,
        })
    }

    /// `eth0: received packets errs drop fifo frame compressed multicast sent ...`
    fn of_line(line: &str) -> Option<(&str, Self)> {
        let (name, counts) = line.split_once(':')?;
        let name = name.trim();
        let count = |n: usize| counts.split_whitespace().nth(n)?.parse().ok();
        let (received, sent) = (count(0)?, count(8)?);
        (name != "lo").then_some((name, Self { received, sent }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const STAT: &str = "\
cpu  10000 500 3000 50000 200 100 50 10 4000 0
cpu0 2500 125 750 12500 50 25 12 0 0 0
intr 1234567
";
    const NET_DEV: &str = "\
Inter-|   Receive                                                |  Transmit
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed
    lo: 1234567   12345    0    0    0     0          0         0  1234567   12345    0    0    0     0       0          0
  eth0: 9876543   98765   10    5    0     0          0       100  5432100   54321    3    1    0     0       0          0
docker0:1111111   11111    1    0    0     0          0         0   222222    2222    0    0    0     0       0          0
 short: 5
";

    fn reading(after: u64, cpu: CpuTimes, received: u64, sent: u64, start: Instant) -> Reading {
        Reading {
            at: start + Duration::from_secs(after),
            cpu: Some(cpu),
            network: Some(Traffic { received, sent }),
        }
    }

    #[test]
    fn what_guests_used_counts_once_and_waiting_is_idle() {
        let times = CpuTimes::parse(STAT).expect("test: a cpu line");
        assert_eq!(times.busy, 10000 + 500 + 3000 + 100 + 50 + 10);
        assert_eq!(times.idle, 50000 + 200);
        let old_kernel = CpuTimes::parse("cpu  1 2 3 4\n").expect("test: four fields");
        assert_eq!((old_kernel.busy, old_kernel.idle), (6, 4));
        for nothing in ["", "cpu0 1 2 3 4 5", "cpu  1 2 3", "cpu  a b c d"] {
            assert_eq!(CpuTimes::parse(nothing), None, "{nothing:?}");
        }
    }

    #[test]
    fn traffic_counts_once_and_not_what_stays_inside() {
        let of_hardware = Traffic::parse(NET_DEV, |name| name == "eth0");
        assert_eq!((of_hardware.received, of_hardware.sent), (9876543, 5432100));
        let in_a_container = Traffic::parse(NET_DEV, |_| false);
        assert_eq!(in_a_container.received, 9876543 + 1111111);
        assert_eq!(in_a_container.sent, 5432100 + 222222);
        assert_eq!(Traffic::parse("", |_| true), Traffic::default());
    }

    #[test]
    fn a_share_is_what_happened_between_two_readings() {
        let start = Instant::now();
        let first = reading(
            0,
            CpuTimes {
                busy: 100,
                idle: 900,
            },
            1000,
            50,
            start,
        );
        let then = reading(
            4,
            CpuTimes {
                busy: 130,
                idle: 970,
            },
            9000,
            50,
            start,
        );
        let usage = then.since(&first);
        assert_eq!(usage.cpu_percent, Some(30.0));
        assert_eq!(usage.received_per_sec, Some(2000));
        assert_eq!(usage.sent_per_sec, Some(0));
        // At once again: nothing can be said. An interface that is gone takes its count along.
        let at_once = reading(
            4,
            CpuTimes {
                busy: 130,
                idle: 970,
            },
            100,
            50,
            start,
        );
        let usage = at_once.since(&then);
        assert_eq!(usage, Usage::default());
    }

    #[test]
    fn a_meter_measures_this_machine_from_its_second_reading_on() {
        let meter = Meter::default();
        assert_eq!(meter.read(), Usage::default());
        std::thread::sleep(Duration::from_millis(120));
        let usage = meter.read();
        let cpu = usage.cpu_percent.expect("test: measured");
        assert!((0.0..=100.0).contains(&cpu), "{cpu}");
        assert!(usage.received_per_sec.is_some());
    }
}
