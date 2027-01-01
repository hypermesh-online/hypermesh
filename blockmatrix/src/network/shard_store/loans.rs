// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! What is lent to whom, and what a peer may say about the shards that are kept for it: that it
//! still wants them, or that it does not. One that says nothing for longer than `lend.keep` is taken
//! to want none.

use std::time::Duration;

use hypermesh_lib::ContentHash;
use tracing::warn;

use super::{Bytes, ShardEntry, ShardStore, Shelf};
use crate::network::shard_folder::now;

impl Shelf {
    /// Count a shard as lent to whom it is.
    pub(super) fn book(&mut self, id: &ContentHash) {
        let Some(entry) = self.entries.get(id) else {
            return;
        };
        let bytes = entry.lent_bytes();
        self.lent = self.lent.saturating_add(bytes);
        for peer in entry.lent_to.keys() {
            self.accounts.add(peer, bytes);
        }
    }

    /// Before it changes, or goes: count it no longer.
    pub(super) fn unbook(&mut self, id: &ContentHash) {
        let Some(entry) = self.entries.get(id) else {
            return;
        };
        let bytes = entry.lent_bytes();
        self.lent = self.lent.saturating_sub(bytes);
        for peer in entry.lent_to.keys() {
            self.accounts.remove(peer, bytes);
        }
    }
}

impl ShardStore {
    /// `peer` still wants these shards. Returns which of them are here for it.
    pub(crate) fn renew_loans(&self, peer: &str, shards: &[ContentHash]) -> Vec<bool> {
        let mut shelf = self.shelf.write();
        let renew = |id| self.renew(&mut shelf, peer, id);
        shards.iter().map(renew).collect()
    }

    fn renew(&self, shelf: &mut Shelf, peer: &str, id: &ContentHash) -> bool {
        if !self.is_there(shelf, id) {
            self.forget(shelf, id);
            return false;
        }
        let entry = &shelf.entries[id];
        let Some(asked) = entry.lent_to.get(peer) else {
            return !entry.has_room_for(peer);
        };
        // The time is written to disk, so not on every question.
        if now().saturating_sub(*asked) > self.lending.keep.as_secs() / 10 {
            let renewed = |entry: &mut ShardEntry| entry.lent_to.insert(peer.to_string(), now());
            if let Some((_, Err(e))) = self.change(shelf, id, None, renewed) {
                warn!("Could not note that {peer} wants a shard kept: {e}");
            }
        }
        true
    }

    /// `peer` wants these shards kept for it no longer.
    pub(crate) fn end_loans_of(&self, peer: &str, shards: &[ContentHash]) {
        let mut shelf = self.shelf.write();
        for id in shards {
            let _ = self.change(&mut shelf, id, None, |entry| entry.lent_to.remove(peer));
        }
    }

    /// How long a shard is kept for a peer that no longer asks for it.
    pub(crate) fn keeps_for(&self) -> Duration {
        self.lending.keep
    }

    /// Give up what no peer has asked to be kept for longer than `lend.keep`. Returns how many
    /// shards that were.
    pub(crate) fn end_forgotten_loans(&self) -> usize {
        let since = now().saturating_sub(self.lending.keep.as_secs());
        let mut shelf = self.shelf.write();
        let overdue = |entry: &ShardEntry| entry.lent_to.values().any(|asked| *asked < since);
        let forgotten: Vec<ContentHash> = shelf
            .entries
            .iter()
            .filter(|(_, entry)| overdue(entry))
            .map(|(id, _)| *id)
            .collect();
        for id in &forgotten {
            let _ = self.change(&mut shelf, id, None, |entry| {
                entry.lent_to.retain(|_, asked| *asked >= since);
            });
        }
        forgotten.len()
    }

    /// Whether a shard is kept for a peer.
    pub(crate) fn is_lent(&self, id: &ContentHash) -> bool {
        let shelf = self.shelf.read();
        let entry = shelf.entries.get(id);
        entry.is_some_and(|entry| !entry.lent_to.is_empty())
    }

    /// Whether a shard is here, for whomever, and its file too.
    pub(crate) fn holds(&self, id: &ContentHash) -> bool {
        self.is_there(&self.shelf.read(), id)
    }

    fn is_there(&self, shelf: &Shelf, id: &ContentHash) -> bool {
        match (
            shelf.entries.get(id).map(|entry| &entry.bytes),
            &self.folder,
        ) {
            (Some(Bytes::Memory(_)), _) => true,
            (Some(Bytes::Disk(length)), Some(folder)) => folder.length(id) == Some(*length),
            _ => false,
        }
    }

    /// Drop the entry of a shard whose file is lost, so that it can be stored again.
    fn forget(&self, shelf: &mut Shelf, id: &ContentHash) {
        shelf.unbook(id);
        if shelf.entries.remove(id).is_some() {
            warn!("Shard {} is no longer on disk", hex::encode(id.0));
            if let Some(folder) = &self.folder {
                folder.remove(id);
            }
        }
    }
}

#[cfg(test)]
#[path = "../tests/loans.rs"]
mod tests;
