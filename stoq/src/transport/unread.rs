// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! What peers may send before it is read.
//!
//! It waits in the memory of the node it was sent to, so a node with a thousand callers cannot give
//! each as much as one with ten. A new caller gets less, the more there are, and what all of them
//! have together stays below 270 MiB.
//!
//! The caller is told how much it got ([`Connection::may_leave_unread`]), because a node reads what a
//! peer has to say one after the other. If what waits used up all of it, nothing more would come of
//! the message that is being read, and both sides would wait for good. So a node leaves no more than
//! half of it waiting at a peer; the rest is for answers.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use anyhow::Result;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use super::Connection;

/// The most for one connection: enough for 160 Mbit/s over 100 ms.
pub(super) const MOST: u32 = 2 * 1024 * 1024;
const LEAST: u32 = 128 * 1024;
/// What a new connection gets a share of.
const SHARED: usize = 50 * 1024 * 1024;

/// For a new connection beside so many others.
pub(super) fn beside(others: usize) -> u32 {
    let share = u32::try_from(SHARED / (others + 1)).unwrap_or(MOST);
    share.clamp(LEAST, MOST)
}

/// How much of it may be on one stream.
pub(super) fn on_one_stream(unread: u32) -> u32 {
    unread / 4
}

/// What this side has waiting at a peer.
#[derive(Clone)]
pub(crate) struct Waiting {
    unread: Arc<AtomicU32>,
    room: Arc<Semaphore>,
}

impl Default for Waiting {
    fn default() -> Self {
        Self {
            unread: Arc::new(AtomicU32::new(MOST)),
            room: Arc::new(Semaphore::new(MOST as usize / 2)),
        }
    }
}

impl Waiting {
    fn limit(&self, unread: u32) {
        let unread = unread.clamp(LEAST, MOST);
        let before = self.unread.fetch_min(unread, Ordering::AcqRel);
        self.room
            .forget_permits(before.saturating_sub(unread) as usize / 2);
    }

    /// Wait until the peer has read enough of what it was sent before.
    pub(super) async fn turn(&self, length: usize) -> Result<OwnedSemaphorePermit> {
        let most = on_one_stream(self.unread.load(Ordering::Acquire));
        let length = u32::try_from(length).map_or(most, |length| length.min(most));
        Ok(self.room.clone().acquire_many_owned(length).await?)
    }
}

impl Connection {
    /// How many bytes this side lets the peer send before they are read.
    pub fn lets_unread(&self) -> u32 {
        self.lets_unread
    }

    /// The peer said how many bytes this side may send before they are read there.
    pub fn may_leave_unread(&self, bytes: u32) {
        self.waiting.limit(bytes);
    }
}

#[cfg(test)]
#[path = "tests/unread.rs"]
mod tests;
