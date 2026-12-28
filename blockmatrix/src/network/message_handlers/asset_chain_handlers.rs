// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! D3 — receive and send presented asset chains over STOQ.
//!
//! The receiver answers with a [`Receipt`], so a presentation that arrives
//! before the peer has admitted the connection is not mistaken for a kept one.
//!
//! # One gate, not two
//!
//! S3.3's blocking QA finding was a SECOND, parallel list of structural checks
//! that drifted from the audit gate. This handler holds the line that fix drew:
//! it performs NO verification of its own. It decodes the payload and calls
//! [`accept_asset_chain`](crate::blockchain::NodeBlockchain::accept_asset_chain),
//! which owns every check — internal prev-link lineage via `AssetLineage::verify`,
//! every signer's FALCON envelope, the `has_ever_seen_asset`/`AlreadyOnSpine`
//! refusal, the received-store byte budget and the extension-only rule. Adding a
//! check here — even a seemingly redundant one — would recreate exactly the
//! divergence S3.3 closed.
//!
//! # The type invariant survives the wire
//!
//! The handler deals in [`PresentedAssetChain`] — a `Vec<BlockAssetEntry>` with
//! no `Block`, no index and no `previous_hash`. It never reaches `add_block`,
//! `insert_block` or `insert_received_block`, and never write-locks the spine.
//! `accept_asset_chain` files entries in the off-spine received store; nothing
//! here can turn a wire-received asset chain into a spine block. That separation
//! is structural (there is no `Block` to insert), not merely careful.
//!
//! # Admission is bounded, and a refusal leaves no partial state
//!
//! The received store is now fed by the network, so its bounds are what protect
//! against a flood: the 64 MiB
//! [`MAX_RECEIVED_STORE_BYTES`](crate::blockchain::MAX_RECEIVED_STORE_BYTES)
//! budget and the
//! [`MAX_RECEIVED_CHAINS`](crate::blockchain::MAX_RECEIVED_CHAINS) /
//! [`MAX_RECEIVED_CHAIN_ENTRIES`](crate::blockchain::MAX_RECEIVED_CHAIN_ENTRIES)
//! guards, all reject-not-evict — a full store refuses newcomers rather than
//! displacing verified history. `accept_asset_chain` judges every bound (and the
//! entry cap) BEFORE any signature work, and adopts under one write lock after
//! all judgement passes, so a refused chain leaves the store byte-for-byte where
//! it was.

use anyhow::{anyhow, Result};
use tracing::{info, warn};

use crate::blockchain::{NodeBlockchain, PresentedAssetChain};

use super::super::asset_chain_wire::{decode_presented_asset_chain, encode_presented_asset_chain};
use super::super::receipt::Receipt;
use super::super::received_files::ReceivedChainFiles;

/// Handle a received `ASSET_CHAIN_TAG` message (tag 0x55) and answer it.
///
/// `data` is the WHOLE message including the tag byte, matching
/// `handle_mirror_attestation`.
pub(super) async fn handle_asset_chain(
    data: &[u8],
    stream: &mut stoq::Stream,
    peer_node_id: &str,
    blockchain: &NodeBlockchain,
    files: &ReceivedChainFiles,
) {
    let outcome = adopt(data, peer_node_id, blockchain).await;
    if let Ok(asset) = outcome {
        // The peer presents a chain until it is acknowledged and not again
        // after a restart of this node, so the chain has to be on disk first.
        if let Err(e) = files.keep(blockchain, asset).await {
            warn!("Could not keep a received asset chain, so it is not acknowledged: {e:#}");
            return;
        }
    }
    let short_id = &peer_node_id[..8.min(peer_node_id.len())];
    Receipt::reply(outcome.map(drop), stream, short_id).await;
}

async fn adopt(data: &[u8], peer_node_id: &str, blockchain: &NodeBlockchain) -> Result<[u8; 32]> {
    let chain = decode_presented_asset_chain(data)?;
    // The ONE gate: internal lineage, every signer's FALCON envelope, the
    // already-on-spine refusal and the bounded received store — all of it inside
    // `accept_asset_chain`, none of it restated here.
    let receipt = blockchain
        .accept_asset_chain(chain)
        .await
        .map_err(|refused| anyhow!("{refused}"))?;
    info!(
        asset = %hex::encode(receipt.asset_hash),
        entries = receipt.entries,
        added = receipt.added,
        "Received an asset chain from peer {peer_node_id}"
    );
    Ok(receipt.asset_hash)
}

/// Present one asset chain to a connected peer and wait for its answer.
///
/// An error means that nothing shows the peer has judged the chain.
pub(in crate::network) async fn present_asset_chain(
    connection: &stoq::Connection,
    chain: &PresentedAssetChain,
) -> Result<Receipt> {
    let mut stream = connection.open_stream().await?;
    stream.send(&encode_presented_asset_chain(chain)?).await?;
    Receipt::read(&mut stream).await
}
