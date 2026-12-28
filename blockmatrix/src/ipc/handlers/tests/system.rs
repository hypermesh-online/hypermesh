// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;
use crate::blockchain::node_chain::NodeBlockchain;
use crate::bootstrap::DnsResolver;
use crate::ipc::protocol::RpcRequest;
use crate::ipc::state::DaemonState;
use crate::matrix::coordinate::MatrixCoordinate;
use crate::network::shard_store::ShardStore;
use crate::persistence::{PersistenceConfig, PersistenceManager};
use crate::release_feed::{ReleaseChannel, ReleaseFeedEntry, ReleaseFeedSubscriber};
use hypermesh_lib::NodeSigner;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Instant, SystemTime};
use trustchain::FalconIdentity;

async fn make_state(subscriber: Option<Arc<ReleaseFeedSubscriber>>) -> Arc<DaemonState> {
    let coord = MatrixCoordinate::new(0, 0, 0).expect("test: coord");
    let bc = Arc::new(NodeBlockchain::new(coord));
    let config = PersistenceConfig {
        storage_dir: PathBuf::from("/tmp"),
        ..PersistenceConfig::default()
    };
    let persistence = Arc::new(
        PersistenceManager::new(config, "system-test".into())
            .await
            .expect("test: persistence"),
    );
    let (shutdown_tx, _rx) = tokio::sync::watch::channel(false);
    Arc::new(DaemonState {
        blockchain: bc,
        persistence,
        network: None,
        shard_store: Arc::new(ShardStore::new()),
        shard_transport: None,
        coordinate: coord,
        node_id: "system-test".into(),
        network_id: "trustnet-test".into(),
        data_dir: crate::ipc::handlers::tests::unused_data_dir(),
        privacy_mode: hypermesh_lib::PrivacyMode::PRIVATE,
        started_at: Instant::now(),
        shutdown_tx,
        dns_resolver: DnsResolver::default(),
        shard_location_index: None,
        consumer_provider_manager: None,
        payments: None,
        #[cfg(feature = "intelligence")]
        ngauge_bridge: None,
        #[cfg(feature = "intelligence")]
        federation_manager: None,
        #[cfg(feature = "intelligence")]
        threshold_coordinator: None,
        transfer_coordinator: None,
        foundation_signing_key: None,
        dns_registrar: None,
        release_feed_subscriber: subscriber,
        receipt_validator: Arc::new(crate::assets::cross_chain::CrossChainReceiptValidator::new()),
        capability_token_issuer: None,
        revocation_registry: Arc::new(crate::auth::RevocationRegistry::new()),
        light_sync_manager: None,
        catalog_registry: None,
        inbox_store: None,
        message_store: None,
        certificates: None,
    })
}

/// SHA-256 hex of the canonical test binary blob, so `binary_hashes` matches
/// what `stage_and_swap` computes over the same bytes.
fn test_binary_bytes() -> Vec<u8> {
    b"#!/bin/sh\n# hypermesh test binary\nexit 0\n".to_vec()
}

fn test_binary_sha256() -> String {
    super::sha256_hex(&test_binary_bytes())
}

fn signed_entry(
    signer: &FalconIdentity,
    version: &str,
    channel: ReleaseChannel,
) -> ReleaseFeedEntry {
    signed_entry_with(signer, version, channel, &test_binary_sha256(), None)
}

fn signed_entry_with(
    signer: &FalconIdentity,
    version: &str,
    channel: ReleaseChannel,
    binary_hash: &str,
    requires_min_version: Option<&str>,
) -> ReleaseFeedEntry {
    let mut hashes = HashMap::new();
    hashes.insert(
        "x86_64-unknown-linux-musl".to_string(),
        binary_hash.to_string(),
    );
    let mut entry = ReleaseFeedEntry {
        version: version.to_string(),
        channel,
        binary_hashes: hashes,
        release_notes_url: format!("https://release.hypermesh.online/{}", version),
        signed_by: signer.public_key.clone(),
        signature: Vec::new(),
        requires_min_version: requires_min_version.map(|s| s.to_string()),
        breaking_changes: false,
        issued_at: SystemTime::now(),
    };
    entry.signature = signer.sign(&entry.signing_payload()).expect("test: sign");
    entry
}

/// The daemon's running protocol version = its `CARGO_PKG_VERSION`. Tests use
/// a release version with the SAME major so version-compat passes; a distinct
/// minor keeps `check_update` "newer" logic meaningful.
fn compat_version() -> String {
    let major = IPC_PROTOCOL_VERSION.split('.').next().unwrap_or("1");
    format!("{major}.999.0")
}

#[tokio::test]
async fn check_update_returns_up_to_date_when_no_subscriber() {
    let state = make_state(None).await;
    let mut h = RequestHandler::new();
    register(&mut h, &state);
    let req = RpcRequest::new("system.check_update", serde_json::json!({}));
    let resp = h.dispatch(req).await;
    assert!(resp.error.is_none());
    let result = resp.result.expect("test: result");
    assert_eq!(result["up_to_date"], true);
}

#[tokio::test]
async fn check_update_returns_available_when_newer_entry() {
    let foundation = FalconIdentity::generate();
    let sub = Arc::new(ReleaseFeedSubscriber::with_foundation_pubkey(
        foundation.public_key.clone(),
    ));
    let newer = compat_version();
    let entry = signed_entry(&foundation, &newer, ReleaseChannel::Stable);
    sub.ingest(entry).await.expect("test: ingest");
    let state = make_state(Some(sub)).await;
    let mut h = RequestHandler::new();
    register(&mut h, &state);
    let req = RpcRequest::new("system.check_update", serde_json::json!({}));
    let resp = h.dispatch(req).await;
    assert!(resp.error.is_none());
    let result = resp.result.expect("test: result");
    assert_eq!(result["up_to_date"], false);
    assert_eq!(result["available_version"], newer);
}

#[tokio::test]
async fn apply_update_rejects_when_not_configured() {
    let state = make_state(None).await;
    let mut h = RequestHandler::new();
    register(&mut h, &state);
    let req = RpcRequest::new(
        "system.apply_update",
        serde_json::json!({"version": compat_version()}),
    );
    let resp = h.dispatch(req).await;
    let err = resp.error.expect("test: error");
    assert!(
        err.message.contains("not configured"),
        "expected 'not configured', got: {}",
        err.message
    );
}

#[tokio::test]
async fn apply_update_authorizes_when_entry_present_without_binary() {
    let foundation = FalconIdentity::generate();
    let sub = Arc::new(ReleaseFeedSubscriber::with_foundation_pubkey(
        foundation.public_key.clone(),
    ));
    let version = compat_version();
    let entry = signed_entry(&foundation, &version, ReleaseChannel::Stable);
    sub.ingest(entry).await.expect("test: ingest");
    let state = make_state(Some(sub)).await;
    let mut h = RequestHandler::new();
    register(&mut h, &state);
    let req = RpcRequest::new(
        "system.apply_update",
        serde_json::json!({"version": version}),
    );
    let resp = h.dispatch(req).await;
    assert!(resp.error.is_none());
    let result = resp.result.expect("test: result");
    // No binary supplied: verified + authorized but not yet applied.
    assert_eq!(result["status"], "authorized");
    assert_eq!(result["applied"], false);
    assert_eq!(result["version"], version);
}

#[tokio::test]
async fn apply_update_stages_and_applies_with_valid_binary() {
    let foundation = FalconIdentity::generate();
    let sub = Arc::new(ReleaseFeedSubscriber::with_foundation_pubkey(
        foundation.public_key.clone(),
    ));
    let version = compat_version();
    let entry = signed_entry(&foundation, &version, ReleaseChannel::Stable);
    sub.ingest(entry).await.expect("test: ingest");
    let state = make_state(Some(sub)).await;
    let mut h = RequestHandler::new();
    register(&mut h, &state);

    // Stage into a temp dir so the atomic rename has a real target.
    let dir = tempfile::tempdir().expect("test: tempdir");
    let target = dir.path().join("hypermesh");
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD.encode(test_binary_bytes());

    let req = RpcRequest::new(
        "system.apply_update",
        serde_json::json!({
            "version": version,
            "binary": b64,
            "install_path": target.display().to_string(),
        }),
    );
    let resp = h.dispatch(req).await;
    assert!(resp.error.is_none(), "unexpected error: {:?}", resp.error);
    let result = resp.result.expect("test: result");
    assert_eq!(result["status"], "applied");
    assert_eq!(result["applied"], true);
    assert_eq!(result["restart_scheduled"], true);
    // The swap actually placed the binary at the target path.
    assert!(target.exists(), "swapped binary should exist at target");
}

#[tokio::test]
async fn apply_update_rejects_binary_with_wrong_hash() {
    let foundation = FalconIdentity::generate();
    let sub = Arc::new(ReleaseFeedSubscriber::with_foundation_pubkey(
        foundation.public_key.clone(),
    ));
    let version = compat_version();
    let entry = signed_entry(&foundation, &version, ReleaseChannel::Stable);
    sub.ingest(entry).await.expect("test: ingest");
    let state = make_state(Some(sub)).await;
    let mut h = RequestHandler::new();
    register(&mut h, &state);

    let dir = tempfile::tempdir().expect("test: tempdir");
    let target = dir.path().join("hypermesh");
    use base64::Engine;
    // Wrong bytes → hash mismatch against the signed hash.
    let b64 = base64::engine::general_purpose::STANDARD.encode(b"tampered binary");
    let req = RpcRequest::new(
        "system.apply_update",
        serde_json::json!({
            "version": version,
            "binary": b64,
            "install_path": target.display().to_string(),
        }),
    );
    let resp = h.dispatch(req).await;
    let err = resp.error.expect("test: expected hash-mismatch error");
    assert!(
        err.message.contains("does not match"),
        "got: {}",
        err.message
    );
    assert!(
        !target.exists(),
        "target must not be swapped on hash mismatch"
    );
}

#[tokio::test]
async fn apply_update_rejects_version_incompatible_release() {
    let foundation = FalconIdentity::generate();
    let sub = Arc::new(ReleaseFeedSubscriber::with_foundation_pubkey(
        foundation.public_key.clone(),
    ));
    // Bump the major so it is protocol-incompatible with the daemon.
    let daemon_major: u64 = IPC_PROTOCOL_VERSION
        .split('.')
        .next()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1);
    let incompatible = format!("{}.0.0", daemon_major + 1);
    let entry = signed_entry(&foundation, &incompatible, ReleaseChannel::Stable);
    sub.ingest(entry).await.expect("test: ingest");
    let state = make_state(Some(sub)).await;
    let mut h = RequestHandler::new();
    register(&mut h, &state);
    let req = RpcRequest::new(
        "system.apply_update",
        serde_json::json!({"version": incompatible}),
    );
    let resp = h.dispatch(req).await;
    let err = resp.error.expect("test: expected version-mismatch error");
    assert_eq!(err.code, PROTOCOL_VERSION_MISMATCH);
}

#[test]
fn verify_and_gate_rejects_bad_signature() {
    let foundation = FalconIdentity::generate();
    let attacker = FalconIdentity::generate();
    let version = compat_version();
    let entry = signed_entry(&foundation, &version, ReleaseChannel::Stable);
    // Verified against the WRONG key → signature invalid.
    let r = verify_and_gate(&entry, Some(&attacker.public_key), &version);
    assert!(matches!(r, Err(ApplyUpdateError::SignatureInvalid)));
}

#[test]
fn verify_and_gate_rejects_unmet_min_version() {
    let foundation = FalconIdentity::generate();
    let daemon_major: u64 = IPC_PROTOCOL_VERSION
        .split('.')
        .next()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1);
    let running = format!("{daemon_major}.1.0");
    let release = format!("{daemon_major}.9.0");
    // requires_min_version newer than running → refused.
    let min_required = format!("{daemon_major}.5.0");
    let entry = signed_entry_with(
        &foundation,
        &release,
        ReleaseChannel::Stable,
        &test_binary_sha256(),
        Some(&min_required),
    );
    let r = verify_and_gate(&entry, Some(&foundation.public_key), &running);
    assert!(matches!(r, Err(ApplyUpdateError::MinVersionUnmet { .. })));
}

#[test]
fn stage_and_swap_places_binary_and_schedules_restart() {
    let dir = tempfile::tempdir().expect("test: tempdir");
    let target = dir.path().join("hypermesh");
    let bytes = test_binary_bytes();
    let mut restarted = false;
    let outcome = stage_and_swap(&bytes, &test_binary_sha256(), &target, || {
        restarted = true;
    })
    .expect("test: swap succeeds");
    assert!(outcome.restart_scheduled);
    assert!(restarted);
    assert!(target.exists());
    let installed = std::fs::read(&target).expect("test: read installed");
    assert_eq!(installed, bytes);
}
