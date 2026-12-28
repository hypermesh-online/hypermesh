// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Local shard storage for serving shard requests from peers.
//!
//! Supports content-addressed deduplication with reference counting (R4). What the node keeps for
//! others is held to what it lends ([`super::lending`]); its own shards are not.

use super::lending::{Lending, Refusal};
use super::shard_dedup::{DedupPolicy, ShardStoreResult};
use super::shard_folder::{bytes_on_disk, now, Loans, ShardFolder};
use hypermesh_lib::ContentHash;
use parking_lot::RwLock;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use tracing::{info, warn};

mod loans;

/// So many peers are written down for a shard, which fits the space counted for the list. More may
/// store the same shard, but it is not kept on their account.
const PEERS_PER_SHARD: usize = 60;

/// Where the bytes of a shard are.
enum Bytes {
    Memory(Vec<u8>),
    /// In the folder, with this length.
    Disk(u64),
}

/// A shard, and who holds it.
struct ShardEntry {
    bytes: Bytes,
    /// How often the node itself holds it.
    ref_count: u32,
    /// Claims of the replication service, which expire.
    mirror_refs: u32,
    /// The peers it is kept for.
    lent_to: Loans,
}

impl ShardEntry {
    fn new(data: Vec<u8>) -> Self {
        Self {
            bytes: Bytes::Memory(data),
            ref_count: 0,
            mirror_refs: 0,
            lent_to: Loans::new(),
        }
    }

    /// What it takes of the storage lent to others: nothing if the node holds it for itself too.
    fn lent_bytes(&self) -> u64 {
        let length = match &self.bytes {
            Bytes::Memory(data) => data.len() as u64,
            Bytes::Disk(length) => *length,
        };
        match self.ref_count {
            0 => bytes_on_disk(length),
            _ => 0,
        }
    }

    fn has_room_for(&self, peer: &str) -> bool {
        self.lent_to.len() < PEERS_PER_SHARD || self.lent_to.contains_key(peer)
    }

    fn holders(&self) -> u32 {
        let peers = u32::try_from(self.lent_to.len()).unwrap_or(u32::MAX);
        self.ref_count
            .saturating_add(self.mirror_refs)
            .saturating_add(peers)
    }
}

/// The shards, and how many bytes of them are lent.
#[derive(Default)]
struct Shelf {
    entries: HashMap<ContentHash, ShardEntry>,
    lent: u64,
}

impl Shelf {
    fn lent_bytes(&self, id: &ContentHash) -> u64 {
        self.entries.get(id).map_or(0, ShardEntry::lent_bytes)
    }
}

/// Local shard storage with optional disk persistence.
///
/// Holds shards that this node is responsible for serving to peers. With a folder they lie there
/// and are read when asked for; without one they are held in memory.
///
/// Supports privacy-scoped deduplication (R4): `DedupPolicy::Full`
/// increments refcounts for duplicate stores, `DedupPolicy::HashOnly`
/// detects dupes but skips refcount tracking, `DedupPolicy::None`
/// always overwrites with refcount 1.
pub struct ShardStore {
    shelf: RwLock<Shelf>,
    folder: Option<ShardFolder>,
    lending: Lending,
    /// Whether it was said that no more is lent, so that it is said once.
    said_full: AtomicBool,
}

impl ShardStore {
    /// Create an in-memory-only shard store. It has no disk to protect, and refuses nobody.
    pub fn new() -> Self {
        Self {
            shelf: RwLock::default(),
            folder: None,
            lending: Lending::up_to(u64::MAX),
            said_full: AtomicBool::new(false),
        }
    }

    /// Create a shard store backed by `dir` on disk, with the shards that are there. It lends
    /// nothing until told to.
    pub fn new_with_dir(dir: PathBuf) -> Self {
        let folder = ShardFolder::open(dir.clone());
        let mut shelf = Shelf::default();
        for found in folder.shards() {
            let entry = ShardEntry {
                bytes: Bytes::Disk(found.length),
                ref_count: found.ref_count,
                mirror_refs: 0,
                lent_to: found.lent_to,
            };
            shelf.lent += entry.lent_bytes();
            shelf.entries.insert(found.id, entry);
        }
        info!(
            "Loaded {} shards from {}",
            shelf.entries.len(),
            dir.display()
        );
        Self {
            shelf: RwLock::new(shelf),
            folder: Some(folder),
            lending: Lending::up_to(0),
            said_full: AtomicBool::new(false),
        }
    }

    /// The same store, lending this much.
    pub fn lending(self, lending: Lending) -> Self {
        Self { lending, ..self }
    }

    /// How many bytes are lent, and how many may be.
    pub fn lent(&self) -> (u64, u64) {
        (self.shelf.read().lent, self.lending.limit())
    }

    /// How many bytes more this node would keep for others.
    pub fn lendable(&self) -> u64 {
        let lent = self.shelf.read().lent;
        self.lending.room(lent)
    }

    /// Change the entry of a shard, if there is one or `fresh` bytes to make one from, and put its
    /// bytes where they then belong. An entry nobody holds any more is removed.
    fn change<R>(
        &self,
        shelf: &mut Shelf,
        id: &ContentHash,
        fresh: Option<Vec<u8>>,
        change: impl FnOnce(&mut ShardEntry) -> R,
    ) -> Option<(R, std::io::Result<()>)> {
        let before = shelf.lent_bytes(id);
        if let Some(data) = fresh {
            shelf
                .entries
                .entry(*id)
                .or_insert_with(|| ShardEntry::new(data));
        }
        let entry = shelf.entries.get_mut(id)?;
        let result = change(entry);
        let settled = self.settle(id, entry);
        if entry.holders() == 0 {
            shelf.entries.remove(id);
        }
        shelf.lent = shelf.lent.saturating_sub(before) + shelf.lent_bytes(id);
        Some((result, settled))
    }

    /// Bytes held for the node or a peer belong in the folder, those of a mirror in memory.
    fn settle(&self, id: &ContentHash, entry: &mut ShardEntry) -> std::io::Result<()> {
        let Some(folder) = &self.folder else {
            return Ok(());
        };
        if entry.ref_count == 0 && entry.lent_to.is_empty() {
            if let (Bytes::Disk(_), 1..) = (&entry.bytes, entry.mirror_refs) {
                entry.bytes = Bytes::Memory(folder.read(id)?);
            }
            folder.remove(id);
            return Ok(());
        }
        folder.record(id, entry.ref_count, &entry.lent_to)?;
        if let Bytes::Memory(data) = &entry.bytes {
            folder.write(id, data)?;
            entry.bytes = Bytes::Disk(data.len() as u64);
        }
        Ok(())
    }

    fn read(&self, id: &ContentHash, entry: &ShardEntry) -> Option<Vec<u8>> {
        match (&entry.bytes, &self.folder) {
            (Bytes::Memory(data), _) => Some(data.clone()),
            (Bytes::Disk(_), Some(folder)) => folder.read(id).ok(),
            (Bytes::Disk(_), None) => None,
        }
    }

    /// Store a shard of the node's own with default `Full` dedup policy.
    ///
    /// Backward-compatible: existing callers get dedup behavior (idempotent
    /// store with refcount increment).
    pub async fn store(&self, shard_id: ContentHash, data: Vec<u8>) {
        self.store_with_dedup(shard_id, data, DedupPolicy::Full)
            .await;
    }

    /// Store with the requested owner dedup policy. Mirror claims are separate.
    ///
    /// Bytes that cannot be written to the folder are held in memory.
    pub async fn store_with_dedup(
        &self,
        shard_id: ContentHash,
        data: Vec<u8>,
        policy: DedupPolicy,
    ) -> ShardStoreResult {
        let mut shelf = self.shelf.write();
        let known = shelf.entries.get(&shard_id);
        let owned = known.is_some_and(|entry| entry.ref_count > 0);
        let holders = known.map_or(0, ShardEntry::holders);
        let replaced = match (policy, known) {
            (DedupPolicy::HashOnly, _) if owned => {
                return ShardStoreResult::Deduplicated { ref_count: 1 };
            }
            // The bytes of a shard others hold are not replaced by different ones.
            (DedupPolicy::None, Some(entry)) => {
                let same = self.read(&shard_id, entry).as_ref() == Some(&data);
                if !same && holders > entry.ref_count {
                    return ShardStoreResult::Deduplicated { ref_count: holders };
                }
                (!same).then(|| data.clone())
            }
            _ => None,
        };
        let changed = self.change(&mut shelf, &shard_id, Some(data), |entry| {
            if let Some(data) = replaced {
                entry.bytes = Bytes::Memory(data);
            }
            entry.ref_count = match policy {
                DedupPolicy::Full => entry.ref_count.saturating_add(1),
                DedupPolicy::HashOnly | DedupPolicy::None => 1,
            };
            entry.holders()
        });
        let Some((ref_count, settled)) = changed else {
            return ShardStoreResult::Stored;
        };
        if let Err(e) = settled {
            warn!(
                "Shard {} is held in memory only: {e}",
                hex::encode(shard_id.0)
            );
        }
        match policy {
            DedupPolicy::Full if holders > 0 => ShardStoreResult::Deduplicated { ref_count },
            _ => ShardStoreResult::Stored,
        }
    }

    /// Keep a shard for `peer`, within what this node lends.
    pub fn store_for_peer(
        &self,
        shard_id: ContentHash,
        data: &[u8],
        peer: &str,
    ) -> Result<(), Refusal> {
        let mut shelf = self.shelf.write();
        // What is here may be spoilt; what the peer sent was checked.
        let known = shelf.entries.get(&shard_id);
        let spoilt =
            known.is_some_and(|known| self.read(&shard_id, known).as_deref() != Some(data));
        let more = match shelf.entries.contains_key(&shard_id) {
            true => 0,
            false => bytes_on_disk(data.len() as u64),
        };
        self.lending
            .grants(peer, shelf.lent, more)
            .inspect_err(|refusal| self.say_once(*refusal))?;
        self.said_full.store(false, Ordering::Relaxed);
        let lend = |entry: &mut ShardEntry| {
            if spoilt {
                entry.bytes = Bytes::Memory(data.to_vec());
            }
            entry.has_room_for(peer) && entry.lent_to.insert(peer.to_string(), now()).is_none()
        };
        let written = self.change(&mut shelf, &shard_id, Some(data.to_vec()), lend);
        let Some((added, Err(e))) = written else {
            return Ok(());
        };
        warn!("Shard {} not written: {e}", hex::encode(shard_id.0));
        if added {
            let _ = self.change(&mut shelf, &shard_id, None, |entry| {
                entry.lent_to.remove(peer)
            });
        }
        Err(Refusal::NotWritten)
    }

    fn say_once(&self, refusal: Refusal) {
        if refusal == Refusal::Full && !self.said_full.swap(true, Ordering::Relaxed) {
            info!(
                "No more is lent: {} MB are, or the disk is nearly full (lend.storage)",
                self.lending.limit() / 1_000_000
            );
        }
    }

    /// Claim verified mirror bytes under the store lock. Caller holds the index
    /// write lock first; neither lock crosses an await. Mirror-only bytes stay
    /// in RAM and are freed when the final provider claim is removed or expires.
    /// They take of what this node lends.
    pub(crate) fn claim_mirror(&self, shard_id: ContentHash, data: &[u8]) -> bool {
        let mut shelf = self.shelf.write();
        match shelf.entries.get(&shard_id) {
            Some(entry) => {
                if self.read(&shard_id, entry).as_deref() != Some(data) {
                    return false;
                }
            }
            None => {
                let more = bytes_on_disk(data.len() as u64);
                if !self.lending.has_room(shelf.lent, more) {
                    return false;
                }
            }
        }
        let claimed = self.change(&mut shelf, &shard_id, Some(data.to_vec()), |entry| {
            let next = entry.mirror_refs.checked_add(1);
            entry.mirror_refs = next.unwrap_or(entry.mirror_refs);
            next.is_some()
        });
        claimed.is_some_and(|(claimed, _)| claimed)
    }

    /// Confirm an existing provider claim still points to these serve bytes.
    pub(crate) fn mirror_bytes_match(&self, shard_id: &ContentHash, data: &[u8]) -> bool {
        let shelf = self.shelf.read();
        let entry = shelf.entries.get(shard_id);
        entry.is_some_and(|entry| self.read(shard_id, entry).as_deref() == Some(data))
    }

    /// Release one provider-owned mirror hold; remove mirror-only bytes at zero.
    pub(crate) fn release_mirror(&self, shard_id: &ContentHash) {
        let mut shelf = self.shelf.write();
        let _ = self.change(&mut shelf, shard_id, None, |entry| {
            entry.mirror_refs = entry.mirror_refs.saturating_sub(1);
        });
    }

    /// Increment an owner reference without changing any mirror claim.
    pub async fn acquire(&self, shard_id: &ContentHash) -> Option<u32> {
        let mut shelf = self.shelf.write();
        let changed = self.change(&mut shelf, shard_id, None, |entry| {
            entry.ref_count = entry.ref_count.saturating_add(1);
            entry.holders()
        });
        changed.map(|(holders, _)| holders)
    }

    /// Release one owner reference; active mirror claims keep bytes servable.
    pub async fn release(&self, shard_id: &ContentHash) -> Option<u32> {
        self.release_owner_now(shard_id)
    }

    pub(crate) fn release_owner_now(&self, shard_id: &ContentHash) -> Option<u32> {
        let mut shelf = self.shelf.write();
        let changed = self.change(&mut shelf, shard_id, None, |entry| {
            entry.ref_count = entry.ref_count.checked_sub(1)?;
            Some(entry.holders())
        });
        changed.and_then(|(holders, _)| holders)
    }

    /// Everybody who holds this shard: the node, active mirrors and peers.
    pub async fn ref_count(&self, shard_id: &ContentHash) -> Option<u32> {
        self.shelf
            .read()
            .entries
            .get(shard_id)
            .map(ShardEntry::holders)
    }

    /// Remove owner references; an active mirror claim or a peer keeps the bytes.
    pub async fn remove(&self, shard_id: &ContentHash) {
        self.remove_owner_now(shard_id);
    }

    pub(crate) fn remove_owner_now(&self, shard_id: &ContentHash) {
        let mut shelf = self.shelf.write();
        let _ = self.change(&mut shelf, shard_id, None, |entry| entry.ref_count = 0);
    }

    /// Retrieve bytes currently held, for whomever.
    pub async fn get(&self, shard_id: &ContentHash) -> Option<Vec<u8>> {
        // A shard in the folder is read without holding up the others.
        match (
            &self.shelf.read().entries.get(shard_id)?.bytes,
            &self.folder,
        ) {
            (Bytes::Memory(data), _) => return Some(data.clone()),
            (Bytes::Disk(_), None) => return None,
            (Bytes::Disk(_), Some(_)) => {}
        }
        let read = self.folder.as_ref()?.read(shard_id);
        read.inspect_err(|e| warn!("Shard {} not read: {e}", hex::encode(shard_id.0)))
            .ok()
    }

    /// Check if a shard is currently held.
    pub async fn has(&self, shard_id: &ContentHash) -> bool {
        self.shelf.read().entries.contains_key(shard_id)
    }

    /// Number of currently held shards.
    pub async fn count(&self) -> usize {
        self.shelf.read().entries.len()
    }
}

impl Default for ShardStore {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
#[path = "tests/mirror_store.rs"]
mod tests;
