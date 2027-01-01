// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;
use crate::assets::pipeline::orchestrator::DecryptionKey;
use crate::assets::pipeline::ShardMetadata;
use crate::blockchain::node_chain::NodeBlockchain;
use crate::bootstrap::DnsResolver;
use crate::ipc::handler::RequestHandler;
use crate::ipc::protocol::RpcRequest;
use crate::matrix::coordinate::MatrixCoordinate;
use crate::network::shard_store::ShardStore;
use crate::persistence::{PersistenceConfig, PersistenceManager};
use crate::sharing::inbox::InboxStore;
use crate::sharing::key_wrap::KeyEnvelope;
use std::path::PathBuf;
use std::time::Instant;
use trustchain::FalconIdentity;

use crate::ipc::handlers::tests::TEST_NODE_ID;

/// Create the node's identity where the daemon keeps it.
///
/// Returns the loaded identity so the test can use its public Kyber key to
/// wrap owner maps / recipient envelopes. The raw secret stays on disk and
/// is never held in `DaemonState`.
fn disk_identity(data_dir: &std::path::Path) -> FalconIdentity {
    let identity_dir = crate::bootstrap::identity_dir(data_dir);
    FalconIdentity::load_or_create(&identity_dir).expect("test: disk identity")
}

/// Build a DaemonState with an optional inbox, rooted at `data_dir`.
async fn test_state_at(data_dir: PathBuf, inbox: Option<Arc<InboxStore>>) -> Arc<DaemonState> {
    let coord = MatrixCoordinate::new(0, 0, 0).expect("test: coord");
    let bc = Arc::new(NodeBlockchain::new(coord));
    let config = PersistenceConfig {
        storage_dir: PathBuf::from("/tmp"),
        ..PersistenceConfig::default()
    };
    let persistence = Arc::new(
        PersistenceManager::new(config, "share-test".into())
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
        node_id: TEST_NODE_ID.into(),
        network_id: "mesh".into(),
        data_dir,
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
        release_feed_subscriber: None,
        receipt_validator: Arc::new(crate::assets::cross_chain::CrossChainReceiptValidator::new()),
        capability_token_issuer: None,
        revocation_registry: Arc::new(crate::auth::RevocationRegistry::new()),
        light_sync_manager: None,
        catalog_registry: None,
        inbox_store: inbox,
        message_store: None,
        certificates: None,
    })
}

fn load_map(data_dir: &std::path::Path, asset_id: &str) -> anyhow::Result<ShardMap> {
    crate::sharing::shard_files::ShardFiles::in_data_dir(data_dir).load_map(asset_id)
}

async fn bare_state() -> Arc<DaemonState> {
    test_state_at(crate::ipc::handlers::tests::unused_data_dir(), None).await
}

fn write_owner_map(
    data_dir: &std::path::Path,
    asset_id: &str,
    owner: &FalconIdentity,
    encrypted: bool,
) {
    let key_envelope = if encrypted {
        let dk = DecryptionKey::Kyber {
            ciphertext_kem: vec![0x01; 128],
            nonce: vec![0x02; 12],
            original_size: 100,
            secret_key: vec![0xEE; 3168],
        };
        Some(KeyEnvelope::wrap_for(&dk, &owner.kyber_public_key).expect("test: wrap for owner"))
    } else {
        None
    };
    let map = ShardMap {
        asset_id: asset_id.into(),
        name: None,
        shard_hashes: vec!["0".repeat(64), "1".repeat(64)],
        key_envelope,
        key_owner: None,
        kept_by: Vec::new(),
        shard_count: 2,
        original_size: 100,
        shard_metadata: vec![
            ShardMetadata {
                index: 0,
                is_parity: false,
                size: 50,
                original_size: 50,
                hash: "0".repeat(64),
            },
            ShardMetadata {
                index: 1,
                is_parity: false,
                size: 50,
                original_size: 50,
                hash: "1".repeat(64),
            },
        ],
    };
    let maps_dir = data_dir.join("shard_maps");
    std::fs::create_dir_all(&maps_dir).expect("test: mkdir maps");
    std::fs::write(
        maps_dir.join(format!("{asset_id}.json")),
        serde_json::to_string_pretty(&map).expect("test: ser map"),
    )
    .expect("test: write map");
}

#[tokio::test]
async fn test_share_send_missing_asset_id() {
    let state = bare_state().await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    let req = RpcRequest::new("share.send", serde_json::json!({"recipient": TEST_NODE_ID}));
    let resp = handler.dispatch(req).await;
    let err = resp.error.expect("test: error");
    assert_eq!(err.code, INVALID_PARAMS);
    assert!(err.message.contains("asset_id"));
}

#[tokio::test]
async fn test_share_send_missing_recipient() {
    let state = bare_state().await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    let req = RpcRequest::new("share.send", serde_json::json!({"asset_id": "a"}));
    let resp = handler.dispatch(req).await;
    let err = resp.error.expect("test: error");
    assert_eq!(err.code, INVALID_PARAMS);
    assert!(err.message.contains("recipient"));
}

/// A node with its own data folder, identity and inbox, and no network.
struct Node {
    state: Arc<DaemonState>,
    handler: RequestHandler,
    inbox: Arc<InboxStore>,
    identity: FalconIdentity,
    dir: tempfile::TempDir,
}

async fn node() -> Node {
    let dir = tempfile::tempdir().expect("test: tempdir");
    let identity = disk_identity(dir.path());
    let inbox = Arc::new(InboxStore::new(Some(dir.path().join("inbox"))));
    let mut state = test_state_at(dir.path().to_path_buf(), Some(inbox.clone())).await;
    let own = Arc::get_mut(&mut state).expect("test: not shared yet");
    own.node_id = identity.node_id.clone();
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);
    crate::ipc::handlers::store::register(&mut handler, &state);
    Node {
        state,
        handler,
        inbox,
        identity,
        dir,
    }
}

impl Node {
    async fn call(
        &self,
        method: &str,
        params: serde_json::Value,
    ) -> Result<serde_json::Value, String> {
        let reply = self.handler.dispatch(RpcRequest::new(method, params)).await;
        match reply.error {
            Some(error) => Err(error.message),
            None => Ok(reply.result.expect("test: result")),
        }
    }

    /// Store `content` with these controls. Returns the asset's id.
    async fn stored(&self, content: &str, privacy: &str, scope: &str) -> String {
        let params = serde_json::json!({ "name": "file", "privacy": privacy, "scope": scope });
        let request = RpcRequest::new("store", params);
        let (stored, _) = self.handler.carry(request, content.into()).await;
        let stored = stored.result.expect("test: store");
        stored["asset_id"].as_str().expect("test: id").to_string()
    }

    /// Put an invite from `sender` for its asset into this node's inbox.
    async fn invited_by(&self, sender: &Node, asset_id: &str) -> serde_json::Value {
        let map = load_map(sender.dir.path(), asset_id).expect("test: sender's map");
        let to = &self.identity.node_id;
        let invite = signed_invite(&sender.state, &map, to, "photo.jpg").expect("test: invite");
        let id = serde_json::json!({ "invite_id": invite.invite_id });
        self.inbox.add(invite).await.expect("test: add");
        id
    }
}

#[tokio::test]
async fn sending_an_asset_lets_the_recipient_ask_for_its_key_and_a_certificate() {
    let (sender, recipient) = (node().await, TEST_NODE_ID);
    let secret = &sender.stored("secret", "private", "network").await;
    let open = &sender.stored("open", "public", "network").await;
    let grants = crate::sharing::grants::Grants::in_data_dir(sender.dir.path());
    let params = |asset: &str| serde_json::json!({ "asset_id": asset, "recipient": recipient });

    let sent = sender.call("share.send", params(secret)).await;
    let sent = sent.expect("test: send");
    assert_eq!(sent["encrypted"], true);
    assert_eq!(sent["key_valid_secs"], DEFAULT_VALID_SECS);
    assert_eq!(sent["delivered"], false);
    let granted = grants.valid_secs(secret, recipient);
    assert_eq!(granted, Some(DEFAULT_VALID_SECS));

    let sent = sender.call("share.send", params(open)).await;
    assert_eq!(sent.expect("test: send")["encrypted"], false);
    let granted = grants.valid_secs(open, recipient);
    assert_eq!(granted, Some(DEFAULT_VALID_SECS));

    let mut never = params(secret);
    never["valid_secs"] = 0.into();
    assert!(sender.call("share.send", never).await.is_err());

    let revoked = sender.call("share.revoke", params(secret)).await;
    assert_eq!(revoked.expect("test: revoke")["revoked"], true);
    assert_eq!(grants.valid_secs(secret, recipient), None);
}

#[tokio::test]
async fn an_asset_that_peers_cannot_get_is_not_shared() {
    let sender = node().await;
    let secret = sender.stored("kept", "private", "device").await;
    let open = sender.stored("begins alike: 1", "public", "device").await;
    let sent = sender.stored("begins alike: 2", "public", "network").await;
    let first_shard = |asset: &str| {
        let map = load_map(sender.dir.path(), asset).expect("test: map");
        map.shard_hashes[0].clone()
    };
    assert_eq!(
        first_shard(&open),
        first_shard(&sent),
        "a shard peers do get"
    );

    for kept in [&secret, &open] {
        let params = serde_json::json!({ "asset_id": kept, "recipient": TEST_NODE_ID });
        let refused = sender.call("share.send", params).await;
        let refused = refused.expect_err("test: device only");
        assert!(refused.contains("not on the network"), "{refused}");
    }
    let grants = crate::sharing::grants::Grants::in_data_dir(sender.dir.path());
    assert_eq!(grants.valid_secs(&secret, TEST_NODE_ID), None);
}

#[tokio::test]
async fn an_invite_carries_no_key_and_waits_until_its_sender_can_be_asked() {
    let (sender, us) = (node().await, node().await);
    write_owner_map(sender.dir.path(), "secret", &sender.identity, true);
    let id = us.invited_by(&sender, "secret").await;

    let invite = us.inbox.list().await.remove(0);
    let map = shared_map(&invite).expect("test: map");
    assert!(map.key_envelope.is_none());
    assert_eq!(map.key_owner.as_ref(), Some(&sender.identity.node_id));
    let listed = us
        .call("share.inbox", serde_json::json!({}))
        .await
        .expect("test: inbox");
    assert_eq!(listed["invites"][0]["encrypted"], true);

    let refused = us
        .call("share.accept", id)
        .await
        .expect_err("test: no network");
    assert!(refused.contains("without a network"), "{refused}");
    assert_eq!(us.inbox.count().await, 1);
    assert!(load_map(us.dir.path(), "secret").is_err());
}

#[tokio::test]
async fn accepting_never_replaces_an_asset_we_hold_ourselves() {
    let (sender, us) = (node().await, node().await);
    write_owner_map(sender.dir.path(), "open", &sender.identity, false);
    let id = us.invited_by(&sender, "open").await;
    let accepted = us.call("share.accept", id).await.expect("test: accept");
    assert_eq!(accepted["encrypted"], false);
    assert!(load_map(us.dir.path(), "open").is_ok());
    assert_eq!(us.inbox.count().await, 0);

    for dir in [sender.dir.path(), us.dir.path()] {
        let whose = if dir == us.dir.path() { &us } else { &sender };
        write_owner_map(dir, "both", &whose.identity, true);
    }
    let id = us.invited_by(&sender, "both").await;
    us.call("share.accept", id)
        .await
        .expect("test: ours already");
    let ours = load_map(us.dir.path(), "both").expect("test: map");
    assert!(us
        .state
        .keys()
        .open(&ours.key_envelope.expect("test: key"))
        .is_ok());
}

#[tokio::test]
async fn only_the_owner_of_an_asset_can_share_its_key() {
    let (owner, us, them) = (node().await, node().await, node().await);
    write_owner_map(owner.dir.path(), "secret", &owner.identity, true);
    us.invited_by(&owner, "secret").await;
    let borrowed = shared_map(&us.inbox.list().await[0]).expect("test: map");
    us.state
        .shard_files()
        .save_map(&borrowed)
        .expect("test: save");

    let params = serde_json::json!({ "asset_id": "secret", "recipient": TEST_NODE_ID });
    let refused = us
        .call("share.send", params)
        .await
        .expect_err("test: borrowed");
    assert!(refused.contains("only its owner"), "{refused}");

    // An invite that names a third node as the owner is not believed either.
    let to = &them.identity.node_id;
    let mut invite = signed_invite(&us.state, &borrowed, to, "x").expect("test: invite");
    invite.shard_map_json = serde_json::to_vec(&borrowed).expect("test: map");
    assert!(shared_map(&invite).is_err());
}

#[tokio::test]
async fn test_share_inbox_empty_without_store() {
    let state = bare_state().await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    let resp = handler
        .dispatch(RpcRequest::new("share.inbox", serde_json::json!({})))
        .await;
    assert!(resp.error.is_none());
    let result = resp.result.expect("test: result");
    assert_eq!(result["count"], 0);
    assert!(result["invites"].is_array());
}

#[tokio::test]
async fn test_share_accept_missing_invite_id() {
    let state = bare_state().await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    let resp = handler
        .dispatch(RpcRequest::new("share.accept", serde_json::json!({})))
        .await;
    let err = resp.error.expect("test: error");
    assert_eq!(err.code, INVALID_PARAMS);
    assert!(err.message.contains("invite_id"));
}

#[tokio::test]
async fn test_share_reject_removes_invite() {
    let dir = tempfile::tempdir().expect("test: tempdir");
    let inbox = Arc::new(InboxStore::new(Some(dir.path().join("inbox"))));
    // Seed an invite (reject needs no key custody or identity).
    let invite = ShareInvite::new(
        "inv-reject".into(),
        "asset".into(),
        "sender".into(),
        None,
        TEST_NODE_ID.into(),
        "f.bin".into(),
        1,
        1,
        b"{}".to_vec(),
        0,
    );
    inbox.add(invite).await.expect("test: add");
    let state = test_state_at(dir.path().to_path_buf(), Some(inbox.clone())).await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    let resp = handler
        .dispatch(RpcRequest::new(
            "share.reject",
            serde_json::json!({"invite_id": "inv-reject"}),
        ))
        .await;
    let result = resp.result.expect("test: result");
    assert_eq!(result["status"], "rejected");
    assert_eq!(result["removed"], true);
    assert_eq!(inbox.count().await, 0);
}

#[tokio::test]
async fn test_share_reject_missing_invite_id() {
    let state = bare_state().await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    let resp = handler
        .dispatch(RpcRequest::new("share.reject", serde_json::json!({})))
        .await;
    let err = resp.error.expect("test: error");
    assert_eq!(err.code, INVALID_PARAMS);
    assert!(err.message.contains("invite_id"));
}
