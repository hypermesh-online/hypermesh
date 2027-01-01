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
//! budget, an eighth of it for each author, and the
//! [`MAX_RECEIVED_CHAIN_ENTRIES`](crate::blockchain::MAX_RECEIVED_CHAIN_ENTRIES)
//! guard, all reject-not-evict — a full store refuses newcomers rather than
//! displacing verified history. `accept_asset_chain` judges every bound (and the
//! entry cap) BEFORE any signature work, and adopts under one write lock after
//! all judgement passes, so a refused chain leaves the store byte-for-byte where
//! it was.

use anyhow::{anyhow, Result};
use tracing::{debug, info, warn};

use crate::blockchain::present::is_public;
use crate::blockchain::{NodeBlockchain, PresentedAssetChain};

use super::super::asset_chain_wire::{decode_presented_asset_chain, encode_presented_asset_chain};
use super::super::receipt::{for_others, is_full, Receipt};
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
    let receipt = match adopt(data, peer_node_id, blockchain).await {
        Ok(asset) => {
            // The peer presents a chain until it is acknowledged and not again
            // after a restart of this node, so the chain has to be on disk first.
            match files.keep(blockchain, asset).await {
                Ok(()) => Receipt::Accepted,
                // It is asked again on the next connection. Until then more of them would only fill
                // the log, which may be on the same disk.
                Err(e) if is_full(&e) => Receipt::Refused(for_others(&e, String::new())),
                Err(e) => {
                    warn!(
                        "Could not keep a received asset chain, so it is not acknowledged: {e:#}"
                    );
                    return;
                }
            }
        }
        Err(refused) => Receipt::Refused(refused.to_string()),
    };
    receipt.send(stream, peer_node_id).await;
}

async fn adopt(data: &[u8], peer_node_id: &str, blockchain: &NodeBlockchain) -> Result<[u8; 32]> {
    let refuse = |why: String| {
        warn!("Refused an asset chain from peer {peer_node_id}: {why}");
        anyhow!(why)
    };
    let chain = decode_presented_asset_chain(data).map_err(|e| refuse(e.to_string()))?;
    // Of anything else this node should not have been told.
    if !chain.entries.iter().all(is_public) {
        return Err(refuse("the asset is not public".into()));
    }
    // The ONE gate: internal lineage, every signer's FALCON envelope, the
    // already-on-spine refusal and the bounded received store — all of it inside
    // `accept_asset_chain`, none of it restated here.
    let accepted = blockchain.accept_asset_chain(chain).await;
    let receipt = accepted.map_err(|refused| match refused.is_routine() {
        true => anyhow!("{refused}"),
        false => refuse(refused.to_string()),
    })?;
    let asset = hex::encode(receipt.asset_hash);
    let (entries, added) = (receipt.entries, receipt.added);
    // A peer shows everything again whenever it links.
    match added {
        0 => debug!(
            asset,
            entries, "Peer {peer_node_id} showed an asset chain again"
        ),
        _ => info!(
            asset,
            entries, added, "Received an asset chain from peer {peer_node_id}"
        ),
    }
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
