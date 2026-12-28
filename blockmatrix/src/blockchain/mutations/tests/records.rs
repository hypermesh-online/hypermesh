// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::super::tests::test_proof;
use super::*;
use crate::assets::core::AssetRegistration;
use crate::matrix::coordinate::MatrixCoordinate;

#[tokio::test]
async fn test_register_asset_record() {
    let coord = MatrixCoordinate::new(8, 8, 8).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);
    let proof = test_proof();

    let asset = AssetRegistration::genesis(coord);
    let block = chain
        .register_asset_record(asset.clone(), &proof)
        .await
        .expect("test: registration");

    assert_eq!(block.index, 1);
    assert_eq!(block.entries.len(), 1);
    assert_eq!(block.entries[0].registration, asset);
    assert!(chain.validate_chain().await);
}

#[tokio::test]
async fn test_register_multiple_asset_records() {
    let coord = MatrixCoordinate::new(9, 9, 9).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);
    let proof = test_proof();

    let assets = vec![
        AssetRegistration::genesis(coord),
        AssetRegistration::genesis(MatrixCoordinate::new(1, 1, 1).expect("test: valid coordinate")),
    ];
    let block = chain
        .register_asset_records(assets, &proof)
        .await
        .expect("test: batch registration");

    assert_eq!(block.index, 1);
    assert_eq!(block.entries.len(), 2);
    assert!(chain.validate_chain().await);
}

#[tokio::test]
async fn test_register_empty_assets_fails() {
    let coord = MatrixCoordinate::new(10, 10, 10).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);
    let proof = test_proof();

    let result = chain.register_asset_records(vec![], &proof).await;
    assert!(result.is_err());
}
