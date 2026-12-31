// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! S3.4 — the bounded received-chain store: byte accounting, the capacity bounds,
//! and extension-only adoption of already-verified received asset-chains.

use std::collections::HashMap;

use crate::blockchain::block::BlockAssetEntry;
use crate::blockchain::present::author;
use crate::fair_share::Shares;

use super::presented::AcceptReject;

/// Total bytes of received asset-chain material this container will hold aside from its own block
/// chain. One author gets an eighth of it ([`crate::fair_share`]).
///
/// # Why a byte budget and not a count
///
/// A count cannot bound memory: a real FALCON-signed entry measures about 5.6 KB
/// (`s3_4_the_store_bound_is_a_byte_budget_that_fits_r13` prints it), because it carries its
/// `StateProof` TWICE — once parsed, once as the `proof_bytes` the envelope signs — plus a
/// 1793-byte public key and a ~1280-byte signature, and a chain has up to
/// [`MAX_RECEIVED_CHAIN_ENTRIES`] of them. A budget bounds the count as well, since no signed entry
/// is charged less than its key and signature.
///
/// # The number, against R13
///
/// R13's floor is 4 GB RAM. 64 MiB is **1.6 %** of it — twice the mirror-attestation pool's budget
/// ([`MAX_ATTESTATION_POOL_BYTES`](crate::blockchain::attestations::MAX_ATTESTATION_POOL_BYTES)).
/// It holds the chains of about 12,000 assets with one entry each, 1,500 of one author. That is a
/// working set, not an archive; an operator reclaims space explicitly with
/// [`forget_received_asset_chain`](crate::blockchain::chain::NodeBlockchain::forget_received_asset_chain).
pub const MAX_RECEIVED_STORE_BYTES: usize = 64 * 1024 * 1024;

/// Maximum number of entries in one received asset-chain.
///
/// A guard of the CPU: verification cost is O(entries) FALCON-1024
/// verifications, so an unbounded chain is a compute-exhaustion primitive as
/// much as a memory one. The cap is applied BEFORE any signature work.
pub const MAX_RECEIVED_CHAIN_ENTRIES: usize = 512;

/// Bytes charged for an entry whose footprint cannot be measured.
///
/// Only reachable for an entry with no `signed_proof` envelope, which the
/// accept path refuses before adoption ([`AcceptReject::Unsigned`]), or
/// for one whose pointer/registration will not serialize. Charging a large
/// constant fails in the safe direction: an unmeasurable entry consumes budget
/// as if it were the largest thing the wire could carry.
const UNMEASURED_ENTRY_BYTES: usize = 64 * 1024;

/// Per-entry allocator and container bookkeeping: the `Vec` slot, the
/// `HashMap` bucket of a chain with this entry alone, and allocator size-class
/// rounding on each of the entry's several small allocations.
const ENTRY_BOOKKEEPING_BYTES: usize = 512;

/// Bytes an entry is charged against [`MAX_RECEIVED_STORE_BYTES`].
///
/// Computed STRUCTURALLY, not by serializing the entry: every variable-length
/// part is reachable directly, so the measurement costs no round-trip on a
/// path that already runs a FALCON-1024 verification per entry.
///
/// The accounting, and why each term is an upper bound on real memory:
///
/// * `size_of::<BlockAssetEntry>()` — the inline struct.
/// * the envelope's three `Vec<u8>` — `proof_bytes`, `signature`,
///   `signer_pubkey` — charged at their exact lengths.
/// * `state_proof` — the entry holds the proof TWICE: parsed here, and as the
///   `proof_bytes` the signature covers. A parsed JSON document's heap is
///   bounded by the text it was parsed from (numbers shrink to fixed-width
///   fields; escapes only shrink; every string is at most its source run), so
///   `proof_bytes.len()` is a sound upper bound for the parsed copy.
/// * `storage_pointer` + `registration` — not covered by `proof_bytes`, so
///   measured directly. These are the only two terms that serialize, and they
///   are the two smallest.
///
/// It bounds the entry, not all that a node keeps because of it. Measured on the static release build
/// (2026-12-30, 1,300 assets of one other node): 13 KB of memory each, against about 7 KB charged. A
/// full store therefore means about 130 MB.
pub fn entry_footprint_bytes(entry: &BlockAssetEntry) -> usize {
    let Some(envelope) = entry.signed_proof.as_ref() else {
        return UNMEASURED_ENTRY_BYTES;
    };

    let tail = serde_json::to_vec(&(&entry.storage_pointer, &entry.registration))
        .map_or(UNMEASURED_ENTRY_BYTES, |bytes| bytes.len());

    std::mem::size_of::<BlockAssetEntry>()
        .saturating_add(envelope.proof_bytes.len())
        .saturating_add(envelope.signature.len())
        .saturating_add(envelope.signer_pubkey.len())
        // the parsed second copy of the same proof
        .saturating_add(envelope.proof_bytes.len())
        .saturating_add(tail)
        .saturating_add(ENTRY_BOOKKEEPING_BYTES)
}

/// Bytes a whole presented chain would be charged.
pub fn chain_footprint_bytes(entries: &[BlockAssetEntry]) -> usize {
    entries
        .iter()
        .map(entry_footprint_bytes)
        .fold(0usize, usize::saturating_add)
}

/// Who is charged how much for `entries`: each author for what they signed, so that nobody can use
/// up the share of another by adding to their chain.
fn charges<'a>(entries: impl IntoIterator<Item = &'a BlockAssetEntry>) -> Shares {
    let charged = |entry| (author(entry), entry_footprint_bytes(entry) as u64);
    entries.into_iter().map(charged).collect()
}

/// Storage for verified received asset-chains, held aside from the node's own block chain.
///
/// # Bound: a byte budget, and an eighth of it for each author
///
/// The store is fed from outside this container, so it is bounded: by
/// [`MAX_RECEIVED_STORE_BYTES`] (64 MiB), measured per entry by [`entry_footprint_bytes`] and
/// maintained incrementally in `held`. Without the share, whoever publishes most would fill it, and
/// a node that everybody meets at would pass on nobody else's assets.
///
/// # Why eviction is refused
///
/// The alternative — evict-oldest, as the orphan buffer does — is
/// attacker-steerable here in a way it is not there. An orphan is unverified
/// and provisional; an adopted received chain is verified history that a caller
/// may already have acted on. Making admission of attacker-supplied chains able
/// to *displace* it would hand an attacker a deletion primitive. Refusing new
/// admissions loses nothing that was already established, and an operator can
/// always release space explicitly with
/// [`forget_received_asset_chain`](crate::blockchain::chain::NodeBlockchain::forget_received_asset_chain).
#[derive(Clone, Debug, Default)]
pub struct ReceivedAssetStore {
    chains: HashMap<[u8; 32], Vec<BlockAssetEntry>>,
    /// Charged bytes across every held chain by author, maintained incrementally so the
    /// budget is O(1) to test rather than a walk of every entry.
    ///
    /// INVARIANT: it is what [`charges`] makes of every chain. Every mutation of `chains` goes
    /// through [`Self::adopt`] or [`Self::forget`], and both re-establish it;
    /// `debug_assert_accounting` checks it after each.
    held: Shares,
}

impl ReceivedAssetStore {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of distinct received asset-chains held.
    pub fn len(&self) -> usize {
        self.chains.len()
    }

    /// Charged bytes across every held chain.
    pub fn bytes_held(&self) -> usize {
        usize::try_from(self.held.all()).unwrap_or(usize::MAX)
    }

    /// A6 — tie the incrementally-maintained counter to its definition.
    ///
    /// Compiled out of release builds (the walk is O(entries)), but any test or
    /// debug run of a future prune/expiry path that mutates `chains` without
    /// adjusting `held` aborts here rather than quietly widening the
    /// bound. The equivalent guard for the attestation pool's `total` lives in
    /// [`MirrorAttestationPool`](crate::blockchain::attestations::MirrorAttestationPool).
    #[inline]
    fn debug_assert_accounting(&self) {
        debug_assert_eq!(
            self.held,
            charges(self.chains.values().flatten()),
            "ReceivedAssetStore.held desynced from the entries held — a mutation \
             bypassed adopt()/forget()"
        );
    }

    /// Whether nothing has been adopted.
    pub fn is_empty(&self) -> bool {
        self.chains.is_empty()
    }

    /// The entries held for `asset_hash`, in chain order.
    pub fn entries(&self, asset_hash: &[u8; 32]) -> &[BlockAssetEntry] {
        self.chains
            .get(asset_hash)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Whether a chain is held for `asset_hash`.
    pub fn contains(&self, asset_hash: &[u8; 32]) -> bool {
        self.chains.contains_key(asset_hash)
    }

    /// Every adopted asset hash (unordered).
    pub fn asset_hashes(&self) -> impl Iterator<Item = &[u8; 32]> {
        self.chains.keys()
    }

    /// Drop the chain held for `asset_hash`; returns how many entries went.
    pub fn forget(&mut self, asset_hash: &[u8; 32]) -> usize {
        let dropped = self.chains.remove(asset_hash);
        self.charge(dropped.as_deref().unwrap_or(&[]), Shares::remove);
        self.debug_assert_accounting();
        dropped.map_or(0, |c| c.len())
    }

    /// A3 — the ONE capacity rule, asked in one place.
    ///
    /// Called twice per accept, deliberately:
    ///
    /// 1. as an EARLY probe, under a read lock, before any FALCON-1024 work —
    ///    so a refusal at steady-state capacity costs O(1) instead of up to
    ///    [`MAX_RECEIVED_CHAIN_ENTRIES`] signature verifications;
    /// 2. as the AUTHORITATIVE check inside [`Self::adopt`], under the write
    ///    lock that actually admits the entries.
    ///
    /// Both are required. The lock is not held between them, so the early probe
    /// is only an optimization and can never be the sole gate. Because they
    /// call THIS function — not two transcriptions of the same rule — they
    /// cannot disagree about whether the store is full or for whom, which is
    /// the divergence class that failed S3.3's gate.
    ///
    /// `incoming` is what the admission would ADD: of an extension only its tail, of a new chain
    /// all of it.
    pub fn admission_check(&self, incoming: &[BlockAssetEntry]) -> Result<(), AcceptReject> {
        let room = MAX_RECEIVED_STORE_BYTES as u64;
        let admitted = self.held.admit(&charges(incoming), room);
        admitted.map_err(AcceptReject::StoreFull)
    }

    /// Put `entries` on their authors' accounts, or take them off.
    fn charge(&mut self, entries: &[BlockAssetEntry], change: fn(&mut Shares, &str, u64)) {
        for entry in entries {
            let bytes = entry_footprint_bytes(entry) as u64;
            change(&mut self.held, author(entry), bytes);
        }
    }

    /// Adopt `entries` for `asset_hash`, which the caller has ALREADY verified.
    ///
    /// Enforces the extension rule (a held chain may only grow, and only along
    /// the same history) and the capacity bound.
    ///
    /// # What "the same history" is compared by
    ///
    /// By each entry's `lineage_id` (= `hex(proof_hash)`) and `asset_seq` — the
    /// AUTHENTICATED identity of the entry, the value `Block::calculate_hash`
    /// commits to and the value a successor names in `prev_asset_entry`.
    ///
    /// NOT by whole-entry equality. The `signed_proof` envelope carries a random
    /// nonce, so an honest re-presentation of the same history by the same
    /// author legitimately carries different signature bytes; whole-entry
    /// equality would read that as a conflicting history. The envelope has
    /// already been FALCON-verified and author-bound for every presented entry,
    /// so identity is the right — and the only authenticated — thing to compare.
    ///
    /// On a matching prefix the HELD entries are kept verbatim and only the tail
    /// is appended, so a re-presentation cannot overwrite the copy we adopted
    /// with fields (`registration`, `storage_pointer`) that `proof_hash` does
    /// not cover.
    pub(super) fn adopt(
        &mut self,
        asset_hash: [u8; 32],
        entries: Vec<BlockAssetEntry>,
    ) -> Result<usize, AcceptReject> {
        // Read-only judgement first, so a refusal leaves the store untouched
        // and its accounting trivially intact.
        let (is_new_chain, split_at) = match self.chains.get(&asset_hash) {
            Some(held) => {
                if entries.len() < held.len() {
                    return Err(AcceptReject::NotAnExtension {
                        held: held.len(),
                        presented: entries.len(),
                    });
                }
                for (position, held_entry) in held.iter().enumerate() {
                    let same = entries.get(position).is_some_and(|presented| {
                        presented.lineage_id() == held_entry.lineage_id()
                            && presented.asset_seq() == held_entry.asset_seq()
                    });
                    if !same {
                        return Err(AcceptReject::Conflict { position });
                    }
                }
                (false, held.len())
            }
            None => (true, 0),
        };

        let tail: &[BlockAssetEntry] = entries.get(split_at..).unwrap_or(&[]);

        // A3 — the authoritative capacity gate, under the write lock, charging
        // exactly the bytes this admission adds. Same function as the early
        // probe, so the same inputs give the same verdict.
        self.admission_check(tail)?;
        self.charge(tail, Shares::add);

        let added = tail.len();
        let mut entries = entries;
        if is_new_chain {
            self.chains.insert(asset_hash, entries);
        } else {
            let tail = entries.split_off(split_at);
            match self.chains.get_mut(&asset_hash) {
                Some(held) => held.extend(tail),
                // Unreachable: `is_new_chain` is false only because the lookup
                // above found a chain, and `&mut self` has held the store since.
                None => {
                    self.chains.insert(asset_hash, tail);
                }
            }
        }
        self.debug_assert_accounting();
        Ok(added)
    }
}
