// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! What peers can make this node hold in memory has an end: shards on their way to them, and large
//! messages on their way in.
//!
//! A peer that stops in the middle keeps its room until this node gives up on it, so one home gets no
//! more than a quarter of all. The others wait for their turn.

use std::collections::HashMap;
use std::future::Future;
use std::net::SocketAddr;
use std::sync::{Arc, Weak};
use std::time::Duration;

use anyhow::Result;
use parking_lot::Mutex;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::timeout;

use super::MAX_PEER_MESSAGE_BYTES;

/// How long a peer may take nothing of what it asked for, or stop in the middle of a message.
pub(crate) const PATIENCE: Duration = Duration::from_secs(10);
/// How long an answer waits for room. Then the peer hears that there is none.
const WAITS: Duration = Duration::from_secs(60);
const HOMES: usize = 4;
const KIB: usize = 1024;

/// Room for messages up to some size, for all peers together.
pub struct InHand {
    /// The largest of them, in KiB.
    largest: u32,
    kib: usize,
    all: Arc<Semaphore>,
    /// The share of each home that has something here. A home has a whole /64 of addresses.
    homes: Mutex<HashMap<u64, Weak<Semaphore>>>,
}

/// Room for one message, until it is dropped.
pub struct Turn {
    of_home: OwnedSemaphorePermit,
    of_all: OwnedSemaphorePermit,
}

impl InHand {
    /// Room for so many of the largest messages at once.
    pub fn for_largest(messages: usize) -> Self {
        Self::of(messages, MAX_PEER_MESSAGE_BYTES)
    }

    /// Room for `messages` at once that have no more than `largest` bytes.
    pub fn of(messages: usize, largest: usize) -> Self {
        let largest = largest / KIB;
        let kib = messages.max(HOMES) * largest;
        Self {
            largest: u32::try_from(largest).unwrap_or(u32::MAX),
            kib,
            all: Arc::new(Semaphore::new(kib)),
            homes: Mutex::default(),
        }
    }

    /// Bytes of the largest message that there is room for here.
    pub fn largest(&self) -> usize {
        self.largest as usize * KIB
    }

    /// Wait for room for a message to or from `peer`. It may be of the largest size: nobody knows
    /// before it is here. [`Turn::is_of`] gives back what it does not need.
    pub async fn turn(&self, peer: SocketAddr) -> Result<Turn> {
        let largest = self.largest;
        let of_home = self.share_of(peer).acquire_many_owned(largest).await?;
        let of_all = self.all.clone().acquire_many_owned(largest).await?;
        Ok(Turn { of_home, of_all })
    }

    /// Send what `answer` gets into memory, once there is room for it. Nothing at all says that this
    /// node does not have it.
    pub(crate) async fn answer(
        &self,
        stream: &mut stoq::Stream,
        answer: impl Future<Output = Vec<u8>>,
    ) -> Result<()> {
        let turn = timeout(WAITS, self.turn(stream.peer_address())).await;
        let Ok(mut turn) = turn.unwrap_or_else(|late| Err(late.into())) else {
            return stream.send(&[]).await;
        };
        let answer = answer.await;
        turn.is_of(answer.len());
        stream.send_steadily(answer.into(), PATIENCE).await
    }

    fn share_of(&self, peer: SocketAddr) -> Arc<Semaphore> {
        let home = match peer {
            SocketAddr::V6(peer) => (u128::from(*peer.ip()) >> 64) as u64,
            SocketAddr::V4(_) => 0,
        };
        let mut homes = self.homes.lock();
        if let Some(share) = homes.get(&home).and_then(Weak::upgrade) {
            return share;
        }
        homes.retain(|_, share| share.strong_count() > 0);
        let share = Arc::new(Semaphore::new(self.kib / HOMES));
        homes.insert(home, Arc::downgrade(&share));
        share
    }
}

impl Turn {
    /// The message turned out to have so many `bytes`.
    pub fn is_of(&mut self, bytes: usize) {
        let needed = bytes.div_ceil(KIB);
        for room in [&mut self.of_home, &mut self.of_all] {
            drop(room.split(room.num_permits().saturating_sub(needed)));
        }
    }
}

#[cfg(test)]
#[path = "tests/in_hand.rs"]
mod tests;
