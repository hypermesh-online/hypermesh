// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;

const PACKET: u64 = 1200;

/// A connection of which `arrived` packets arrived lately.
fn after(arrived: u64) -> Sparing {
    Sparing {
        cubic: Cubic::new(Arc::default(), Instant::now(), 1200),
        mtu: PACKET,
        arrived: arrived * PACKET,
        lost: 0,
        shortest: Shortest::new(Instant::now()),
        queue: false,
    }
}

/// Whether it sends less once `packets` are lost.
fn slows_down(mut line: Sparing, packets: u64, persistent: bool) -> bool {
    let (before, now) = (line.window(), Instant::now());
    line.on_congestion_event(now, now, persistent, packets * PACKET);
    line.window() < before
}

#[test]
fn a_few_losses_do_not_slow_it_down() {
    assert!(!slows_down(after(0), 2, false));
    assert!(!slows_down(after(400), 8, false));
}

#[test]
fn many_do_and_so_does_a_queue() {
    assert!(slows_down(after(0), 11, false));
    assert!(slows_down(after(400), 12, false));
    let mut waiting = after(400);
    waiting.queue = true;
    assert!(slows_down(waiting, 1, false));
}

#[test]
fn a_bundle_counts_as_two_packets() {
    let mut line = after(100);
    let (before, now) = (line.window(), Instant::now());
    line.on_congestion_event(now, now, false, 10 * PACKET);
    line.on_congestion_event(now, now, false, 10 * PACKET);
    assert_eq!(line.window(), before);
    line.on_congestion_event(now, now, false, 10 * PACKET);
    assert!(line.window() < before);
}

#[test]
fn a_line_that_gets_longer_is_not_taken_for_a_queue_for_ever() {
    let (start, near, far) = (
        Instant::now(),
        Duration::from_millis(1),
        Duration::from_millis(100),
    );
    let mut shortest = Shortest::new(start);
    assert!(!shortest.is_exceeded_by(start, near));
    let after = |spans: u32| start + spans * (REMEMBERED + Duration::from_secs(1));
    assert!(shortest.is_exceeded_by(start, far));
    assert!(shortest.is_exceeded_by(after(1), far));
    assert!(!shortest.is_exceeded_by(after(2), far));
    assert!(shortest.is_exceeded_by(after(2), far + far / 4));
}

#[test]
fn a_mark_of_the_line_does_and_so_does_a_line_that_is_gone() {
    assert!(slows_down(after(400), 0, false));
    assert!(slows_down(after(400), 1, true));
}

#[test]
fn few_losses_at_a_time_add_up() {
    let mut line = after(100);
    let (before, now) = (line.window(), Instant::now());
    for _ in 0..5 {
        line.on_congestion_event(now, now, false, PACKET);
    }
    assert!(line.window() < before);
    assert_eq!((line.arrived, line.lost), (0, 0), "it counts anew");
}
