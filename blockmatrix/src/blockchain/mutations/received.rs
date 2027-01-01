// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Blocks that come from another node.

use tracing::{info, warn};

use super::signer_binds_to_author;
use crate::blockchain::block::Block;
use crate::blockchain::chain::NodeBlockchain;

impl NodeBlockchain {
    /// Accept a mirror: insert a block received from a peer, zero-trust.
    ///
    /// Mirror invariant (P1) + accept-a-mirror refactor (F7) + sync-fetch
    /// symmetry (task #22.1): a received block enters this chain ONLY with
    /// authenticated, verified linkage AND full per-entry proof integrity.
    /// This is now the SINGLE symmetric gate — both the block-announce path
    /// (`parse_and_verify_block`) and the reflector sync-fetch path
    /// (`fetch_blocks` → here) run the identical per-entry checks, so a
    /// block cannot enter via one path with weaker verification than the
    /// other. Nothing is ever spliced in on a non-matching/missing
    /// predecessor:
    ///
    /// 1. Block hash must recompute (`verify_hash`).
    /// 2. Every entry's `proof_hash` must equal `BLAKE3(serialize(proof))`
    ///    (integrity — task #22.1, previously only the announce path did this).
    /// 3. Every entry's proof must be bound to its `asset_hash`
    ///    (signed-to-content: `content_binding_ok`).
    /// 4. Every entry's `state_proof.validate()` must pass (task #22.1,
    ///    previously only the announce path did this).
    /// 5. Linkage (for non-genesis):
    ///    - Predecessor present + hash matches → insert, then drain any orphan
    ///      that was waiting on THIS block.
    ///    - Predecessor present + hash does NOT match → **hard reject** (this
    ///      includes the former cross-genesis block-1 warn-insert graft hole).
    ///    - Predecessor absent → **buffer as orphan** (do not insert) until a
    ///      verified predecessor with the matching hash arrives.
    pub async fn insert_received_block(&self, block: Block) -> Result<(), String> {
        if !block.verify_hash() {
            return Err(format!(
                "Block {} hash mismatch: expected {}, got {}",
                block.index,
                block.calculate_hash(),
                block.hash,
            ));
        }

        // Per-entry proof integrity + binding + validity. Task #22.1: these
        // checks previously lived ONLY in the announce path
        // (`parse_and_verify_block`); the reflector sync-fetch path
        // (`fetch_blocks`) verified only the block hash. Centralizing them
        // here makes BOTH paths symmetric — a fetched block is now held to
        // the exact same standard as an announced one.
        for (i, entry) in block.entries.iter().enumerate() {
            // (a) proof_hash integrity: hπ == BLAKE3(serialize(state_proof)).
            let proof_bytes = entry.state_proof.to_bytes().map_err(|e| {
                format!(
                    "Block {} entry {i} proof serialization failed — mirror rejected: {e}",
                    block.index,
                )
            })?;
            let computed_hash: [u8; 32] = *blake3::hash(&proof_bytes).as_bytes();
            if computed_hash != entry.proof_hash {
                return Err(format!(
                    "Block {} entry {i} proof_hash mismatch \
                     (integrity violation) — mirror rejected",
                    block.index,
                ));
            }

            // (b) Signed-to-content: reject any mirror whose proof is not
            // bound to the content it claims. A valid proof for asset A must
            // not be replayable inside an entry claiming asset B.
            if !entry.content_binding_ok() {
                return Err(format!(
                    "Block {} entry {i} proof not bound to its asset_hash \
                     (signed-to-content violation) — mirror rejected",
                    block.index,
                ));
            }

            // (c) State proof validity: the four-proof StateProof must pass
            // its own structural validation. D4: routed through the
            // ValidationService so the received path shares the SAME
            // scope→rules seam as the local `add_block` path (unifying the
            // former intrinsic `entry.state_proof.validate()` bypass onto the
            // service). The effective bar is UNCHANGED — `validate_received`
            // applies exactly `proof.validate()` (structural only), NOT the
            // freshness gate, so a historical block replayed from a sync pool
            // with a stale WHEN offset is not newly rejected.
            match self
                .state_proof_validator
                .validate_received(&entry.state_proof, &entry.registration.network_scope)
            {
                Ok(true) => {}
                _ => {
                    return Err(format!(
                        "Block {} entry {i} state proof validation failed — mirror rejected",
                        block.index,
                    ));
                }
            }

            // (d) H3 — FALCON-in-block PoS verification (the untrusted-remote
            // path). Previously block-accept was STRUCTURAL only because the
            // entry carried no signature. Now every received entry MUST carry a
            // `signed_proof` envelope that:
            //   1. wraps THIS entry's state_proof (no bait-and-switch),
            //   2. verifies under FALCON-1024 against its embedded pubkey,
            //   3. is signed by the SAME identity the proof claims as author
            //      (BLAKE3(signer_pubkey) == stake_holder_id).
            if entry.signed_proof.is_none() {
                return Err(format!(
                    "Block {} entry {i} has no FALCON signed_proof envelope — mirror rejected",
                    block.index,
                ));
            }
            let signer_pubkey = entry.verify_signed_proof().map_err(|e| {
                format!(
                    "Block {} entry {i} signed_proof invalid — mirror rejected: {e}",
                    block.index,
                )
            })?;
            if !signer_binds_to_author(&signer_pubkey, entry) {
                return Err(format!(
                    "Block {} entry {i} signed_proof signer does not match claimed author                      (BLAKE3(pubkey) != stake_holder_id) — mirror rejected",
                    block.index,
                ));
            }

            // S3.4: an entry carrying a `state_proof.mirror_seal` is accepted
            // here WITHOUT checking WHO sealed it. Locally,
            // `check_seal_authority` requires `sealed_by` to be an OWNER of the
            // asset AND to be this node's own signing identity; a RECEIVED entry
            // gets neither check, so a peer may hand us a block whose
            // `MirrorSeal.sealed_by` is neither the entry's claimed author
            // (`stake_proof.stake_holder_id`, already FALCON-bound above) nor an
            // owner in the asset's `AuthorizationSet`. The seal then becomes
            // on-chain, hash-committed mirror history attributed to an identity
            // that never authorised it.
            //
            // The gate belongs here, next to the H3 signer binding it depends
            // on: require `mirror_seal.sealed_by == stake_holder_id` and that
            // the identity holds the distribution right on the asset's head
            // entry. Deferred to S3.4 with the rest of the received-entry
            // authority checks, and NOT implemented in S3.3 — see the S3.5 note
            // on `check_seal_authority`: assets are ownerless at creation today,
            // so an owner check on the receive path would reject every seal.
        }

        // Genesis has no predecessor to verify — insert directly (after S3.2
        // asset-lineage verification, which applies to every entry regardless
        // of the block's position in the container spine).
        if block.index == 0 {
            self.verify_block_lineage(&block).await?;
            return self.insert_block(block).await;
        }

        // Non-genesis: require verified linkage to a known predecessor.
        let has_matching_predecessor = {
            let blocks = self.blocks.read().await;
            match blocks.get(&(block.index - 1)) {
                Some(prev) => {
                    if block.previous_hash != prev.hash {
                        // Hard reject — no warn-insert graft, including the
                        // former cross-genesis block-1 hole (F7 = hard reject).
                        return Err(format!(
                            "Block {} previous_hash {} does not match block {}'s hash {} \
                             — rejecting foreign/forked block (no chain graft)",
                            block.index,
                            hypermesh_lib::shorten(&block.previous_hash, 16),
                            block.index - 1,
                            hypermesh_lib::shorten(&prev.hash, 16),
                        ));
                    }
                    true
                }
                None => false,
            }
        };

        if !has_matching_predecessor {
            // Predecessor unknown → buffer as an orphan keyed by its
            // previous_hash. It is NOT in the chain until a verified
            // predecessor arrives (zero-trust: nothing enters without linkage).
            //
            // P6 (task #22.2): bound the buffer so an authenticated peer
            // cannot flood distinct-prev-hash orphans and exhaust memory.
            let mut orphans = self.orphans.write().await;
            let now = std::time::Instant::now();

            // 1. TTL sweep: drop orphans whose predecessor never showed up.
            orphans.retain(|_, (_, arrived)| {
                now.duration_since(*arrived) < crate::blockchain::chain::ORPHAN_TTL
            });

            // 2. Capacity cap: if still full and this is a NEW key, evict the
            //    oldest buffered orphan to make room. (Re-buffering an existing
            //    key just refreshes it below and needs no eviction.)
            if orphans.len() >= crate::blockchain::chain::MAX_ORPHANS
                && !orphans.contains_key(&block.previous_hash)
            {
                if let Some(oldest_key) = orphans
                    .iter()
                    .min_by_key(|(_, (_, arrived))| *arrived)
                    .map(|(k, _)| k.clone())
                {
                    warn!(
                        "Orphan buffer at capacity ({}) — evicting oldest orphan (prev={})",
                        crate::blockchain::chain::MAX_ORPHANS,
                        hypermesh_lib::shorten(&oldest_key, 16),
                    );
                    orphans.remove(&oldest_key);
                }
            }

            warn!(
                "Block {} predecessor unknown — buffering as orphan (prev={})",
                block.index,
                hypermesh_lib::shorten(&block.previous_hash, 16),
            );
            orphans.insert(block.previous_hash.clone(), (block, now));
            return Ok(());
        }

        // Container linkage verified. S3.2: the ASSET lineage of every entry
        // must also be verified before the block enters — checked here, at the
        // point of actual insertion, so an orphan that arrived early is judged
        // against the head it will really extend.
        self.verify_block_lineage(&block).await?;

        // Insert, then attempt to drain any orphan chain that was waiting on
        // this newly-inserted block.
        let inserted_hash = block.hash.clone();
        self.insert_block(block).await?;
        self.drain_orphans_from(inserted_hash).await;
        Ok(())
    }

    /// Drain buffered orphans that chain from a just-inserted block.
    ///
    /// Follows the orphan buffer forward: if an orphan's `previous_hash`
    /// matches `parent_hash`, it is now linkable — insert it and continue from
    /// its hash. Each drained orphan is re-checked for content-binding before
    /// insertion (defense in depth). Stops when no orphan links to the frontier.
    pub(super) async fn drain_orphans_from(&self, mut parent_hash: String) {
        loop {
            let next = {
                let mut orphans = self.orphans.write().await;
                // P6: unwrap the (Block, Instant) tuple — the arrival
                // timestamp is buffer bookkeeping only and is discarded on
                // link. The buffer-then-link behavior is unchanged.
                orphans.remove(&parent_hash).map(|(block, _arrived)| block)
            };
            let Some(orphan) = next else { break };

            // Re-verify content binding on the orphan before it enters.
            let binding_ok = orphan.entries.iter().all(|e| e.content_binding_ok());
            if !binding_ok || !orphan.verify_hash() {
                warn!(
                    "Dropping orphan block {} on drain (failed re-verification)",
                    orphan.index,
                );
                break;
            }

            // S3.2: the orphan's asset lineage is verified HERE, not when it
            // was buffered — its asset predecessor may have arrived in the
            // block that just linked it.
            if let Err(e) = self.verify_block_lineage(&orphan).await {
                warn!("Dropping orphan block {} on drain: {e}", orphan.index);
                break;
            }

            let orphan_hash = orphan.hash.clone();
            match self.insert_block(orphan).await {
                Ok(()) => {
                    info!(
                        "Linked buffered orphan into chain (prev={})",
                        hypermesh_lib::shorten(&parent_hash, 16)
                    );
                    parent_hash = orphan_hash;
                }
                Err(e) => {
                    warn!("Orphan drain insert failed: {e}");
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "tests/received.rs"]
mod tests;
