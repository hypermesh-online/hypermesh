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
        network_id: "mesh".into(),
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

fn signed_entry(
    signer: &FalconIdentity,
    version: &str,
    channel: ReleaseChannel,
) -> ReleaseFeedEntry {
    let mut entry = ReleaseFeedEntry {
        version: version.to_string(),
        channel,
        binary_hashes: HashMap::from([("x86_64-unknown-linux-musl".into(), "00".repeat(32))]),
        release_notes_url: format!("https://release.hypermesh.online/{version}"),
        signed_by: signer.public_key.clone(),
        signature: Vec::new(),
        requires_min_version: None,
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
