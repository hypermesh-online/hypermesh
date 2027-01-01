// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;

#[test]
fn test_state_proof_validation() {
    // Test Proof of State Four-Proof validation system integration
    let stake_proof = StakeProof::new("test-holder".to_string(), "test-holder-id".to_string());

    let space_proof = SpaceProof::new("test-node".to_string(), "/test/path".to_string(), 1024);

    // CANONICAL MODEL: PoWork carries the HASH of work done (WHAT).
    let work_proof = WorkProof::new(
        "test-worker".to_string(),
        "test-workload".to_string(),
        *blake3::hash(b"test-work").as_bytes(),
    );

    let time_proof = TimeProof::new(Duration::from_secs(10));

    // StateProof::new expects: (stake, time, space, work)
    let state_proof = StateProof::new(stake_proof, time_proof, space_proof, work_proof);

    // Test basic validation (synchronous)
    assert!(state_proof.validate());
}

#[tokio::test]
async fn test_asset_manager_creation() {
    let manager = AssetManager::new();
    let stats = manager.get_asset_statistics().await;
    assert_eq!(stats.total_assets, 0);
}
