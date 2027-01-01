// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;

#[test]
fn a_thousand_connections_together_stay_below_the_limit() {
    let all: u64 = (0..1000).map(|others| u64::from(beside(others))).sum();
    assert!(all < 270 * 1024 * 1024, "{all} bytes");
    assert_eq!(beside(0), MOST);
    assert_eq!(beside(100_000), LEAST);
}

#[tokio::test]
async fn half_of_what_the_peer_allows_may_wait_there() {
    let waiting = Waiting::default();
    waiting.limit(LEAST);
    waiting.limit(MOST); // It gets no more than it was told first.
    let first = waiting.turn(10_000_000).await.expect("test: a turn");
    let _second = waiting.turn(10_000_000).await.expect("test: a turn");
    assert_eq!(first.num_permits(), LEAST as usize / 4);
    assert_eq!(waiting.room.available_permits(), 0);
    drop(first);
    assert_eq!(waiting.room.available_permits(), LEAST as usize / 4);
}
