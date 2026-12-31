// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Block addition and asset registration methods for `NodeBlockchain`.
//!
//! All mutation methods that create new blocks or insert received blocks
//! live here.  Core chain state and queries are in [`super::chain`].

use tracing::info;

use super::block::{Block, BlockAssetEntry};
use super::chain::NodeBlockchain;
use crate::proof_of_state::validation_service::StateProofValidationService;

mod received;
mod records;

/// H3 accept-path binding: the FALCON key that signed the envelope must be the
/// SAME identity the entry claims as author. The collapsed-identity model sets
/// `stake_proof.stake_holder_id = BLAKE3(falcon_pubkey)` hex (== node_id), so
/// we bind `hex(BLAKE3(signer_pubkey))` to that claimed WHO. A valid signature
/// from key K over a proof claiming a DIFFERENT author is rejected — otherwise
/// any node could sign a proof asserting someone else's stake.
///
/// `pub(crate)` because the received asset-chain accept
/// ([`super::accept`]) asks the identical question of every entry in a
/// presented history. Sharing the function — rather than restating the rule —
/// is what keeps "who may author an entry" a single definition in this crate.
pub(crate) fn signer_binds_to_author(signer_pubkey: &[u8], entry: &BlockAssetEntry) -> bool {
    let derived = hypermesh_lib::NodeId::from_public_key(signer_pubkey).to_hex();
    entry.state_proof.stake_proof.stake_holder_id == derived
}

/// S3.2 accept-side check for ONE entry against the lineage state we already
/// have for its asset (`expected` = `(lineage_id, asset_seq)` of the last entry
/// we recorded, or `None` if the asset is unknown here).
///
/// Kept out of [`NodeBlockchain::verify_block_lineage`] so the walk stays short
/// and the rejection rules read as one flat decision table.
fn check_entry_lineage(
    entry: &BlockAssetEntry,
    expected: Option<(String, u64)>,
    block_index: u64,
    entry_ix: usize,
) -> Result<(), String> {
    let Some((head_id, head_seq)) = expected else {
        // Asset unknown here: only a proper asset-genesis may enter via a
        // block. Anything else is an asset history this container has not
        // verified — it belongs on the asset-chain accept path
        // (`accept_asset_chain`), which verifies its lineage and every signer
        // before adopting it. A block may not graft it in.
        if entry.is_asset_genesis() {
            return Ok(());
        }
        return Err(format!(
            "Block {block_index} entry {entry_ix} carries an asset history to route to the \
             asset-chain accept path (accept_asset_chain): it claims predecessor {:?} at seq \
             {} for an asset whose history this container has never seen. A block may not graft \
             an unverified asset history — present it to accept_asset_chain, which verifies its \
             lineage and every signer before adopting it",
            entry.prev_asset_entry(),
            entry.asset_seq(),
        ));
    };

    match entry.prev_asset_entry() {
        Some(claimed) if claimed == head_id => {}
        Some(claimed) => {
            return Err(format!(
                "Block {block_index} entry {entry_ix} asset lineage broken: claims predecessor \
                 {} but our recorded head for this asset is {} — mirror rejected",
                hypermesh_lib::shorten(claimed, 16),
                hypermesh_lib::shorten(&head_id, 16),
            ));
        }
        None => {
            // F1: `head_seq` here may come from the asset's surviving
            // high-water TOMBSTONE rather than a held entry — an asset whose
            // entries we pruned is still an asset we have seen, so re-rooting
            // it is refused exactly as if we still held the bodies.
            return Err(format!(
                "Block {block_index} entry {entry_ix} asset lineage broken: claims to be an \
                 asset-genesis for an asset this container has already seen (head seq \
                 {head_seq}) — mirror rejected",
            ));
        }
    }

    // F5: fail closed on overflow. A head at `u64::MAX` has NO valid successor;
    // `head_seq + 1` would wrap to 0 and let a re-rooted entry read as a
    // continuation.
    let Some(expected_seq) = head_seq.checked_add(1) else {
        return Err(format!(
            "Block {block_index} entry {entry_ix} asset lineage broken: our head seq is \
             u64::MAX — no successor sequence exists, mirror rejected",
        ));
    };
    if entry.asset_seq() != expected_seq {
        return Err(format!(
            "Block {block_index} entry {entry_ix} asset lineage broken: asset_seq {} is not \
             our head seq {head_seq} + 1 — mirror rejected",
            entry.asset_seq(),
        ));
    }

    Ok(())
}

impl NodeBlockchain {
    /// Add a new block containing the given entries.
    ///
    /// Each `BlockAssetEntry` carries its own `StateProof` which is
    /// validated independently.  The block is built, structurally
    /// validated, and inserted.
    ///
    /// CONCURRENCY (S3.0 QA follow-up, FIX 2): the sequence
    /// read-head → derive index → sign → validate → insert runs under the
    /// chain's `append_lock` head reservation. Without it every concurrent
    /// caller reads the same head, derives the same index, and all but one
    /// fails the duplicate-index check inside `insert_block` — silently
    /// discarding an already-built, already-FALCON-signed block. S3.0's
    /// durable write-through widened that window by the fsync duration
    /// (2 of 8 concurrent writers survived; now 8 of 8).
    ///
    /// Serialising is the right shape rather than retry-on-collision: appends
    /// to a single linear chain are inherently serial (index N+1 is not
    /// derivable until N exists), a retry loop would have to re-sign on every
    /// attempt (FALCON-1024 is the expensive step) and offers no liveness
    /// guarantee under sustained contention, and — critically — with the
    /// reservation the H3 signature is produced exactly once, on the index the
    /// block is actually inserted at.
    ///
    /// The reservation does NOT cover `insert_received_block`: a received
    /// block arrives with its index already fixed by its producer, so it
    /// cannot be re-indexed. A local append that collides with a concurrently
    /// received block still returns a real error to its caller — never a
    /// silent drop.
    pub async fn add_block(&self, mut entries: Vec<BlockAssetEntry>) -> Result<Block, String> {
        if entries.is_empty() {
            return Err("Cannot add block with zero entries".to_string());
        }

        // 1. Validate every entry's state proof (binary: pass or fail) and its
        //    signed-to-content binding (mirror invariant, P1): the proof MUST
        //    reference the entry's asset_hash via SpaceProof.file_hash.
        for (i, entry) in entries.iter().enumerate() {
            if !entry.content_binding_ok() {
                return Err(format!(
                    "Entry {i} proof not bound to its asset_hash (signed-to-content violation)"
                ));
            }
            // D4: validate against the rules of the NETWORK that owns the asset
            // (selected by scope), not one global bar. With no published network
            // rulesets today the scope resolves to the anchor requirements, so
            // this is byte-identical to the pre-D4 single-bar call.
            self.state_proof_validator
                .validate(&entry.state_proof, &entry.registration.network_scope)
                .map_err(|e| format!("State proof validation failed for entry {i}: {e}"))?;
        }

        // FIX 2 — head reservation. Everything from here to the insert must be
        // serialised: the derived index, the H3 signature produced for it, and
        // the insert that claims it. Held across `insert_block`, which takes
        // the chain write locks itself — we hold NONE of them here, so the
        // documented order (append_lock → blocks → headers → hash_index → head
        // → stats) is respected and no cycle exists. Entry proof validation
        // above deliberately stays OUTSIDE the reservation: it is pure,
        // index-independent CPU work.
        let _append_reservation = self.append_lock.lock().await;

        // 1a. S3.2 — ASSET LINEAGE stamping. This is the single write
        //     chokepoint for locally-produced entries: every production
        //     producer (`add_block_with_data`, `register_asset_record(s)`,
        //     `register_dns_asset`, `add_key_rotation_block`, the IPC store /
        //     shard / auth / dashboard handlers, the gateway bridges) reaches
        //     the chain through `add_block`. Stamping here — under the head
        //     reservation, so the asset head we read cannot move — and BEFORE
        //     H3 signing means the FALCON envelope covers the lineage.
        self.stamp_asset_lineage(&mut entries).await?;

        // 1b. H3 — single local-write signing chokepoint. When this chain has a
        //     node signer (live daemon), attach a FALCON-1024 `signed_proof`
        //     envelope to EVERY entry over its (already content-bound)
        //     `state_proof`. Produced blocks then carry an identity-bound,
        //     verifiable envelope to peers; `insert_received_block` on the
        //     remote node FALCON-verifies it. Chains without a signer
        //     (dev/test/library) leave `signed_proof = None`.
        if let Some(signer) = self.signer.as_ref() {
            for (i, entry) in entries.iter_mut().enumerate() {
                entry
                    .sign_proof(signer.as_ref())
                    .map_err(|e| format!("Failed to FALCON-sign proof for entry {i}: {e}"))?;
            }
        }

        let head = self.head.read().await;
        let previous = head
            .as_ref()
            .ok_or_else(|| "No head block found".to_string())?;

        let new_index = previous.index + 1;
        let new_block = Block::new(new_index, entries, previous.hash.clone());

        let previous_clone = previous.clone();
        drop(head); // Release read lock

        // 2. Validate block structure (hash linkage, size)
        if !self
            .validator
            .validate_block(&new_block, Some(&previous_clone))
        {
            return Err("Block structural validation failed".to_string());
        }

        // 3. Insert validated block
        self.insert_block(new_block.clone()).await?;

        info!(
            "Added block #{} to node ({},{},{}) chain",
            new_index, self.node_coordinate.x, self.node_coordinate.y, self.node_coordinate.z,
        );

        Ok(new_block)
    }

    /// S3.2 — stamp asset lineage onto every entry of a block being appended.
    ///
    /// For each entry: read the asset's current head from the S3.1
    /// [`AssetChainIndex`](super::asset_index::AssetChainIndex) (O(1)), and set
    /// `prev_asset_entry = head.lineage_id()`, `asset_seq = head.asset_seq + 1`.
    /// An asset this container has never seen becomes an ASSET GENESIS
    /// (`prev = None, seq = 0`).
    ///
    /// A single block may carry several entries for the SAME asset
    /// (`register_asset_records` batches), so the in-block continuation is
    /// tracked locally: the second entry for an asset succeeds the first
    /// entry of the same block, not the on-chain head.
    ///
    /// Called under the head reservation (`append_lock`), so the head this
    /// reads cannot move before the block is inserted.
    async fn stamp_asset_lineage(&self, entries: &mut [BlockAssetEntry]) -> Result<(), String> {
        use std::collections::HashMap;

        // asset_hash -> (lineage_id, asset_seq) of the last entry stamped for
        // that asset within THIS block.
        let mut in_block: HashMap<[u8; 32], (String, u64)> = HashMap::new();

        for entry in entries.iter_mut() {
            let predecessor = match in_block.get(&entry.asset_hash) {
                Some(previous) => Some(previous.clone()),
                None => self
                    .asset_lineage_head(&entry.asset_hash)
                    .await
                    .map_err(|locator| {
                        format!(
                            "asset head at block {} entry {} is no longer held in full \
                             — refusing to append without its lineage",
                            locator.block_index, locator.entry_ix,
                        )
                    })?,
            };

            match predecessor {
                Some((prev_id, prev_seq)) => {
                    // F5: fail closed rather than wrapping to 0 — an asset
                    // chain is never re-rooted by overflowing its counter.
                    let next_seq = prev_seq.checked_add(1).ok_or_else(|| {
                        "asset_seq is u64::MAX — no successor sequence exists, \
                         refusing to append"
                            .to_string()
                    })?;
                    entry.set_asset_lineage(Some(prev_id), next_seq);
                }
                None => entry.set_asset_lineage(None, 0),
            }

            in_block.insert(entry.asset_hash, (entry.lineage_id(), entry.asset_seq()));
        }

        Ok(())
    }

    /// S3.2 — accept-side asset-lineage verification for a RECEIVED block.
    ///
    /// Runs immediately before the block is inserted (never on the
    /// orphan-buffering path: an orphan's asset predecessor may well live in
    /// the predecessor block that has not arrived yet — it is re-checked when
    /// the orphan is drained and actually linked).
    ///
    /// Two cases, both fail-closed:
    ///
    /// - **Asset known locally** — the entry must be a proper successor of OUR
    ///   recorded head for that asset: `prev_asset_entry == head.lineage_id()`
    ///   AND `asset_seq == head.asset_seq + 1`. A forged prev-pointer, a
    ///   re-rooted "asset genesis" for an asset we already hold, or a skipped /
    ///   replayed sequence number is REJECTED.
    /// - **Asset unknown locally** — only a proper asset genesis
    ///   (`prev = None, seq = 0`) is accepted onto the block spine. An entry
    ///   mid-history for an asset we have never seen is a received asset-chain:
    ///   it does not graft onto the spine, it is routed to `accept_asset_chain`,
    ///   which verifies its internal lineage + every signer off-spine. Accepting
    ///   it here would admit unverifiable provenance, so the block path rejects
    ///   it explicitly.
    ///
    /// In-block continuation is handled exactly as on the write side: a second
    /// entry for the same asset within one block succeeds the first.
    async fn verify_block_lineage(&self, block: &Block) -> Result<(), String> {
        use std::collections::HashMap;

        // asset_hash -> (lineage_id, asset_seq) of the last entry SEEN for that
        // asset: from earlier in this same block if present, otherwise our
        // recorded on-chain head.
        let mut seen: HashMap<[u8; 32], (String, u64)> = HashMap::new();

        for (i, entry) in block.entries.iter().enumerate() {
            let expected = match seen.get(&entry.asset_hash) {
                Some(previous) => Some(previous.clone()),
                None => {
                    self.recorded_asset_head(&entry.asset_hash, block.index, i)
                        .await?
                }
            };

            check_entry_lineage(entry, expected, block.index, i)?;

            seen.insert(entry.asset_hash, (entry.lineage_id(), entry.asset_seq()));
        }

        Ok(())
    }

    /// The `(lineage_id, asset_seq)` of our recorded head for `asset_hash`, or
    /// `None` when this container has never seen the asset.
    ///
    /// F1: "never seen" means never — [`asset_lineage_head`] falls back to the
    /// asset's surviving high-water tombstone when pruning removed the entry
    /// bodies, so a pruned asset is still recognised and a fresh `(None, 0)`
    /// genesis for it is still rejected.
    ///
    /// Errors only when the head is indexed but its block is no longer held in
    /// full — we then cannot judge lineage at all, and fail closed.
    ///
    /// [`asset_lineage_head`]: NodeBlockchain::asset_lineage_head
    async fn recorded_asset_head(
        &self,
        asset_hash: &[u8; 32],
        block_index: u64,
        entry_ix: usize,
    ) -> Result<Option<(String, u64)>, String> {
        self.asset_lineage_head(asset_hash)
            .await
            .map_err(|locator| {
                format!(
                    "Block {block_index} entry {entry_ix}: our head for this asset (block {}) \
                 is no longer held in full — cannot verify lineage, mirror rejected",
                    locator.block_index,
                )
            })
    }
}

#[cfg(test)]
#[path = "tests/mutations.rs"]
mod tests;
