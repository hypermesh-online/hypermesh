// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! The answer to a shard request, on the wire.

use hypermesh_lib::ContentHash;

use crate::blockchain::block::BlockAssetEntry;
use crate::blockchain::node_chain::NodeBlockchain;

/// Frame an enveloped SHARD_FETCH response (A6.6): a self-describing envelope
/// carrying the shard bytes plus (optionally) the ONE asset registration that
/// authorizes the shard, so the fetcher can re-anchor it on its own chain.
///
/// Wire format: `shard_len(4, u32 BE) + shard_data + registration_json(rest)`.
/// The trailing registration bytes are empty when no on-chain registration
/// covers this shard. An OLD server sends bare shard bytes (no length prefix);
/// the client disambiguates by content-addressing (BLAKE3 of the framed shard
/// must equal the requested id), so no version flag is needed on the wire.
pub(super) fn frame_shard_response(shard_data: &[u8], registration_json: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + shard_data.len() + registration_json.len());
    out.extend_from_slice(&(shard_data.len() as u32).to_be_bytes());
    out.extend_from_slice(shard_data);
    out.extend_from_slice(registration_json);
    out
}

/// Build the enveloped serve response for a stored shard: look up the shard's
/// on-chain registration (when a blockchain handle is present) and attach it.
///
/// The registration is the content-bound `BlockAssetEntry` returned by
/// [`NodeBlockchain::registration_for_shard`]. When absent (no handle, or no
/// on-chain asset lists this shard), the shard is still served — the trailing
/// registration segment is simply empty (the fetcher caches it but does not
/// become an authoritative mirror, matching the pre-A6.6 behavior).
pub(in crate::network) async fn build_enveloped_response(
    shard_id: &ContentHash,
    shard_data: &[u8],
    blockchain: Option<&NodeBlockchain>,
) -> Vec<u8> {
    let registration_json = match blockchain {
        Some(chain) => match chain.registration_for_shard(&shard_id.0).await {
            Some(entry) => serde_json::to_vec(&entry).unwrap_or_default(),
            None => Vec::new(),
        },
        None => Vec::new(),
    };
    frame_shard_response(shard_data, &registration_json)
}

/// Parse an enveloped (or legacy bare) SHARD_FETCH response.
///
/// Disambiguation is content-addressed and needs no wire version flag: try the
/// enveloped shape first (`len(4) + shard + registration_json`), accept it ONLY
/// when the framed shard BLAKE3-hashes to the requested `shard_id`; otherwise
/// treat the WHOLE response as bare shard bytes (old server). Either way the
/// caller re-verifies the returned shard against `shard_id` — this parse never
/// weakens that gate, it only recovers the optional trailing registration.
///
/// Returns `(shard_bytes, Some(entry))` when an enveloped registration parsed,
/// `(shard_bytes, None)` for enveloped-without-registration or the bare
/// fallback. An empty `response` (shard not found) yields `(vec![], None)`.
pub fn parse_shard_response(
    response: &[u8],
    shard_id: &ContentHash,
) -> (Vec<u8>, Option<BlockAssetEntry>) {
    if response.is_empty() {
        return (Vec::new(), None);
    }

    // Attempt the enveloped shape: 4-byte BE length prefix, then that many
    // shard bytes, then the (possibly empty) registration JSON.
    if response.len() >= 4 {
        let len = u32::from_be_bytes([response[0], response[1], response[2], response[3]]) as usize;
        if 4 + len <= response.len() {
            let shard = &response[4..4 + len];
            // Content-address gate: only trust the enveloped framing when the
            // extracted shard actually hashes to the id we asked for.
            if blake3::hash(shard).as_bytes() == &shard_id.0 {
                let reg_bytes = &response[4 + len..];
                let registration = if reg_bytes.is_empty() {
                    None
                } else {
                    serde_json::from_slice::<BlockAssetEntry>(reg_bytes).ok()
                };
                return (shard.to_vec(), registration);
            }
        }
    }

    // Legacy bare response: the whole payload is the shard (old server). The
    // caller's BLAKE3 gate validates it; we carry no registration.
    (response.to_vec(), None)
}

#[cfg(test)]
#[path = "tests/answer.rs"]
mod tests;
