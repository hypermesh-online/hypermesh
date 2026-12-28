use super::*;
use crate::assets::core::BaseSystemType;
use crate::ipc::handlers::tests::test_state_in;

async fn store(state: &DaemonState, data: &[u8], controls: &str) -> Result<Stored, String> {
    let [privacy, scope] = controls.split(' ').collect::<Vec<_>>()[..] else {
        panic!("test: two controls");
    };
    let params = serde_json::json!({ "privacy": privacy, "scope": scope });
    let asset = NewAsset {
        name: "test".into(),
        content_type: "application/octet-stream",
        data: data.to_vec(),
        category: AssetCategory::BaseSystem(BaseSystemType::Storage),
        controls: Controls::from_params(&params, state).expect("test: controls"),
    };
    put(state, asset).await.map_err(|e| e.message)
}

/// Whether this node would hand the asset's shards to a peer.
async fn serves(state: &DaemonState, stored: &Stored) -> bool {
    let mut served = Vec::new();
    for shard in &stored.shard_hashes {
        let mut hash = [0u8; 32];
        hex::decode_to_slice(shard, &mut hash).expect("test: shard hash");
        served.push(state.blockchain.authorizes_shard(&hash).await);
    }
    assert!(!served.is_empty() && served.iter().all(|s| *s == served[0]));
    served[0]
}

#[tokio::test]
async fn only_an_asset_with_network_scope_is_served_and_shown() {
    let dir = tempfile::tempdir().expect("test: tempdir");
    let state = test_state_in(dir.path().into()).await;
    for (controls, on_network) in [
        ("private network", true),
        ("public network", true),
        ("private device", false),
        ("public device", false),
    ] {
        // Hashes: texts that begin alike would have shards in common.
        let content = blake3::hash(controls.as_bytes());
        let stored = store(&state, content.as_bytes(), controls).await;
        let stored = stored.expect("test: store");
        assert_eq!(serves(&state, &stored).await, on_network, "{controls}");
        let map = state.shard_files().load_map(&stored.asset_id);
        let encrypted = !map.expect("test: map").is_cleartext();
        assert_eq!(encrypted, controls.starts_with("private"), "{controls}");
    }
}

#[tokio::test]
async fn the_same_content_is_stored_once_and_keeps_its_controls() {
    let dir = tempfile::tempdir().expect("test: tempdir");
    let state = test_state_in(dir.path().into()).await;
    let first = store(&state, b"content", "private device").await;
    let first = first.expect("test: store");
    let again = store(&state, b"content", "private device").await;
    let again = again.expect("test: store again");
    assert!(again.already_stored && !first.already_stored);
    assert_eq!(again.shard_hashes, first.shard_hashes);
    assert_eq!(again.registered_block, first.registered_block);

    for other in ["private network", "public device"] {
        let refused = store(&state, b"content", other).await;
        let refused = refused.expect_err("test: other controls");
        assert!(refused.contains("already stored as private with scope device"));
    }
}

#[tokio::test]
async fn a_control_that_does_not_exist_is_refused() {
    let state = crate::ipc::handlers::tests::test_state().await;
    let params = serde_json::json!({ "privacy": "secret" });
    let refused = Controls::from_params(&params, &state).expect_err("test: refused");
    assert_eq!(refused.message, "'privacy' must be 'private' or 'public'");
}
