// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use std::time::Duration;

use tokio::time::timeout;

use super::*;

const SOON: Duration = Duration::from_millis(50);

fn at(home: u16, host: u16) -> SocketAddr {
    let ip = std::net::Ipv6Addr::new(0x2001, 0xdb8, 0, home, 0, 0, 0, host);
    SocketAddr::from((ip, 9292))
}

#[tokio::test]
async fn one_home_cannot_take_the_room_of_all() {
    let room = InHand::for_largest(8);
    let mut held = Vec::new();
    for host in 0..2 {
        let turn = timeout(SOON, room.turn(at(1, host))).await;
        held.push(turn.expect("test: room").expect("test: a turn"));
    }
    let third = timeout(SOON, room.turn(at(1, 3))).await;
    assert!(third.is_err(), "a home has a quarter of eight");
    let other = timeout(SOON, room.turn(at(2, 1))).await;
    assert!(other.is_ok(), "another home still has its own");
    held.pop();
    let third = timeout(SOON, room.turn(at(1, 3))).await;
    assert!(third.is_ok(), "what is given back is there for the next");
}

#[tokio::test]
async fn a_small_message_takes_little_room() {
    let room = InHand::for_largest(8);
    let mut held = Vec::new();
    for host in 0..100 {
        let turn = timeout(SOON, room.turn(at(1, host))).await;
        let mut turn = turn.expect("test: room").expect("test: a turn");
        turn.is_of(1_500);
        held.push(turn);
    }
    assert_eq!(held.len(), 100);
}
