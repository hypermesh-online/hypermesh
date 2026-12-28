// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! TrustChain IPC handlers: CA status, certificates, identity, federation.
//!
//! These report. What issues, checks and revokes the certificates of assets is
//! in [`super::certificates`].
//!
//! Handlers parse real X.509 DER from disk and surface full cryptographic
//! metadata (validity window, fingerprints, key usage, SANs, extensions) for
//! dashboards. No cosmetic placeholders.

use std::sync::Arc;

use crate::ipc::handler::RequestHandler;
use crate::ipc::protocol::RpcError;
use crate::ipc::state::DaemonState;

/// Register TrustChain-related IPC methods.
pub fn register(handler: &mut RequestHandler, state: &Arc<DaemonState>) {
    // trustchain.status -- CA status
    {
        let s = state.clone();
        handler.register(
            "trustchain.status",
            Arc::new(move |_params| {
                let s = s.clone();
                Box::pin(async move { handle_status(&s) })
            }),
        );
    }

    // trustchain.certs -- issued certificates
    {
        let s = state.clone();
        handler.register(
            "trustchain.certs",
            Arc::new(move |_params| {
                let s = s.clone();
                Box::pin(async move { all_certs(&s) })
            }),
        );
    }

    // trustchain.identity -- FALCON + Kyber key summary
    {
        let s = state.clone();
        handler.register(
            "trustchain.identity",
            Arc::new(move |_params| {
                let s = s.clone();
                Box::pin(async move { handle_identity(&s) })
            }),
        );
    }

    // trustchain.federation -- federation peers
    {
        let s = state.clone();
        handler.register(
            "trustchain.federation",
            Arc::new(move |_params| {
                let s = s.clone();
                Box::pin(async move { handle_federation(&s).await })
            }),
        );
    }
}

/// CA status: bootstrap phase, cert type, key algorithm info.
fn handle_status(state: &DaemonState) -> Result<serde_json::Value, RpcError> {
    let identity_dir = crate::bootstrap::identity_dir(&state.data_dir);
    let has_falcon = identity_dir.join("falcon_pubkey.der").exists();
    let has_kyber = identity_dir.join("kyber_pubkey.der").exists();

    let phase = if has_falcon && has_kyber {
        "bootstrap_with_keys"
    } else {
        "bootstrap_self_signed"
    };

    Ok(serde_json::json!({
        "node_id": state.node_id,
        "ca_phase": phase,
        "cert_type": "self_signed",
        "signing_algorithm": "FALCON-1024",
        "encryption_algorithm": "Kyber-1024",
        "key_exchange": "X25519MLKEM768",
        "has_falcon_key": has_falcon,
        "has_kyber_key": has_kyber,
        "distributed_ca": false,
        "status": "alpha",
    }))
}

/// The node's own transport certificate, the ones it issued for its assets, and
/// the ones it holds.
fn all_certs(state: &DaemonState) -> Result<serde_json::Value, RpcError> {
    let mut certs = handle_certs(state)?;
    if let Some(desk) = &state.certificates {
        let issued = desk.authority.issued();
        certs["issued"] = issued.iter().map(super::certificates::describe).collect();
        certs["held"] = desk
            .held
            .list()
            .and_then(|held| Ok(serde_json::to_value(held)?))
            .map_err(|e| super::put::internal(format!("{e:#}")))?;
    }
    Ok(certs)
}

/// The node's transport certificate. Reads the node's own `node_cert.der` from disk
/// and returns fully parsed X.509 metadata. If the cert is missing, returns
/// an empty list (NO fake placeholder row). If present but unparseable,
/// surfaces an `error` field instead of crashing.
fn handle_certs(state: &DaemonState) -> Result<serde_json::Value, RpcError> {
    let identity_dir = crate::bootstrap::identity_dir(&state.data_dir);
    let cert_path = identity_dir.join("node_cert.der");
    let cert_path_str = cert_path.to_string_lossy().to_string();

    let bytes = match std::fs::read(&cert_path) {
        Ok(b) => b,
        Err(_) => {
            return Ok(serde_json::json!({
                "node_id": state.node_id,
                "certificates": [],
                "total": 0,
                "status": "alpha",
            }));
        }
    };

    match super::trustchain_x509::parse_cert_to_json(&bytes, &cert_path_str) {
        Ok(value) => Ok(serde_json::json!({
            "node_id": state.node_id,
            "certificates": [value],
            "total": 1,
            "status": "alpha",
        })),
        Err(msg) => Ok(serde_json::json!({
            "node_id": state.node_id,
            "certificates": [],
            "total": 0,
            "status": "alpha",
            "error": msg,
        })),
    }
}

/// Identity key summary: public key sizes, BLAKE3 fingerprints (HyperMesh
/// canonical), and `created_at` derived from the node cert's `not_before` if
/// available.
fn handle_identity(state: &DaemonState) -> Result<serde_json::Value, RpcError> {
    let identity_dir = crate::bootstrap::identity_dir(&state.data_dir);
    let falcon_pk_path = identity_dir.join("falcon_pubkey.der");
    let kyber_pk_path = identity_dir.join("kyber_pubkey.der");
    let cert_path = identity_dir.join("node_cert.der");

    let falcon_info = match std::fs::read(&falcon_pk_path) {
        Ok(pk) => serde_json::json!({
            "present": true,
            "bytes": pk.len(),
            "fingerprint": blake3::hash(&pk).to_hex().to_string(),
            "key_algorithm": "FALCON-1024",
        }),
        Err(_) => serde_json::json!({
            "present": false,
            "bytes": 0,
            "fingerprint": null,
            "key_algorithm": "FALCON-1024",
        }),
    };

    let kyber_info = match std::fs::read(&kyber_pk_path) {
        Ok(pk) => serde_json::json!({
            "present": true,
            "bytes": pk.len(),
            "fingerprint": blake3::hash(&pk).to_hex().to_string(),
            "key_algorithm": "Kyber-1024",
        }),
        Err(_) => serde_json::json!({
            "present": false,
            "bytes": 0,
            "fingerprint": null,
            "key_algorithm": "Kyber-1024",
        }),
    };

    // created_at: pull from cert not_before when the cert exists and parses.
    let created_at = std::fs::read(&cert_path).ok().and_then(|der| {
        x509_parser::parse_x509_certificate(&der)
            .ok()
            .map(|(_, cert)| cert.tbs_certificate.validity.not_before.timestamp())
    });

    Ok(serde_json::json!({
        "node_id": state.node_id,
        "falcon": falcon_info,
        "kyber": kyber_info,
        "created_at": created_at,
        "privacy_mode": state.privacy_mode,
        "status": "alpha",
    }))
}

/// Federation peers: connected CAs and trust levels.
///
/// Shape matches the UI `FederationInfo` contract: `peers[]`, `total_peers`,
/// `network_peers`, `trust_levels{}`. Each peer (when populated by Phase F
/// federation) carries `{node_id, trust_level, joined_at, fingerprint}`; the
/// array stays empty until distributed CA is active.
async fn handle_federation(state: &DaemonState) -> Result<serde_json::Value, RpcError> {
    let network_peers = match &state.network {
        Some(net) => net.get_connected_nodes().await.len(),
        None => 0,
    };

    Ok(serde_json::json!({
        "node_id": state.node_id,
        "peers": [],
        "total_peers": 0,
        "network_peers": network_peers,
        "trust_levels": {
            "full": 0,
            "conditional": 0,
            "untrusted": 0,
        },
        "status": "alpha",
        "note": "distributed CA not yet active",
    }))
}

#[cfg(test)]
#[path = "tests/trustchain.rs"]
mod tests;
