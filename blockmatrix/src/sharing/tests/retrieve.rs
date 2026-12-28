// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;
use crate::assets::pipeline::{Asset, PipelineInputMetadata, ProcessedAsset};
use hypermesh_lib::PrivacyMode;
use std::collections::HashMap;

/// Incompressible, and not a multiple of the shard count.
fn sample() -> Vec<u8> {
    let mut data = vec![0u8; 20_011];
    blake3::Hasher::new().finalize_xof().fill(&mut data);
    data
}

async fn store(files: &ShardFiles, mode: PrivacyMode) -> (ProcessedAsset, ShardMap) {
    let data = sample();
    let asset = Asset {
        id: blake3::hash(&data).to_hex().to_string(),
        metadata: PipelineInputMetadata {
            name: "test".into(),
            content_type: "application/octet-stream".into(),
            size: data.len(),
            created_at: 0,
            custom: Default::default(),
        },
        data,
    };
    let processed = AssetPipeline::default()
        .expect("test: pipeline")
        .process_asset_with_privacy(asset, mode)
        .await
        .expect("test: process");
    let map = ShardMap::describe(&processed, None);
    files.save_map(&map).expect("test: save map");
    (processed, map)
}

/// A peer that holds only the shards at `indexes`.
fn peer(asset: &ProcessedAsset, indexes: &[usize]) -> HashMap<[u8; 32], Vec<u8>> {
    let shard = |i: &usize| asset.shards[*i].data.clone();
    let entry = |data: Vec<u8>| (*blake3::hash(&data).as_bytes(), data);
    indexes.iter().map(shard).map(entry).collect()
}

#[tokio::test]
async fn any_k_shards_rebuild_the_asset() {
    let dir = tempfile::tempdir().expect("test: tempdir");
    let files = ShardFiles::in_data_dir(dir.path());
    for mode in [PrivacyMode::PRIVATE, PrivacyMode::PUBLIC] {
        let (asset, map) = store(&files, mode).await;
        let key = (mode == PrivacyMode::PRIVATE).then_some(&asset.decryption_key);
        // 4+2: without the last data shard, and with both parity shards.
        let held = peer(&asset, &[0, 1, 4, 5]);
        let got = retrieve(&files, &map, key, |hash| {
            let data = held.get(&hash.0).cloned();
            async move { data.ok_or_else(|| anyhow!("not held")) }
        })
        .await
        .expect("test: retrieve");
        assert_eq!(got.data, sample());
        assert_eq!((got.local_shards, got.fetched_shards), (0, 4));
    }
}

/// The chain records which shards an asset has, not how long it is.
#[tokio::test]
async fn an_asset_is_rebuilt_without_knowing_its_length() {
    let dir = tempfile::tempdir().expect("test: tempdir");
    let files = ShardFiles::in_data_dir(dir.path());
    let (asset, mut map) = store(&files, PrivacyMode::PUBLIC).await;
    for shard in &mut map.shard_metadata {
        (shard.size, shard.original_size) = (0, 0);
    }
    map.original_size = 0;
    for indexes in [[0, 1, 2, 3], [1, 2, 4, 5]] {
        let held = peer(&asset, &indexes);
        let got = retrieve(&files, &map, None, |hash| {
            let data = held.get(&hash.0).cloned();
            async move { data.ok_or_else(|| anyhow!("not held")) }
        })
        .await
        .expect("test: retrieve");
        assert_eq!(got.data, sample());
    }
}

/// A shared asset cannot unpack to more than its owner said it is.
#[tokio::test]
async fn an_asset_is_no_larger_than_was_said() {
    let dir = tempfile::tempdir().expect("test: tempdir");
    let files = ShardFiles::in_data_dir(dir.path());
    let (asset, mut map) = store(&files, PrivacyMode::PUBLIC).await;
    map.original_size -= 1;
    let held = peer(&asset, &[0, 1, 2, 3]);
    let refused = retrieve(&files, &map, None, |hash| {
        let data = held.get(&hash.0).cloned();
        async move { data.ok_or_else(|| anyhow!("not held")) }
    });
    let refused = refused.await.expect_err("test: too large");
    assert!(
        format!("{refused:#}").contains("more than 20010 bytes"),
        "{refused:#}"
    );
}

#[tokio::test]
async fn too_few_shards_is_an_error_that_says_so() {
    let dir = tempfile::tempdir().expect("test: tempdir");
    let files = ShardFiles::in_data_dir(dir.path());
    let (asset, map) = store(&files, PrivacyMode::PUBLIC).await;
    let held = peer(&asset, &[0, 1, 2]);
    let error = retrieve(&files, &map, None, |hash| {
        let data = held.get(&hash.0).cloned();
        async move { data.ok_or_else(|| anyhow!("not held")) }
    })
    .await
    .expect_err("test: three of four shards");
    assert!(
        error.to_string().contains("needs 4 shards and only 3"),
        "{error}"
    );
}

#[tokio::test]
async fn a_shard_that_is_not_what_was_asked_for_is_refused() {
    let dir = tempfile::tempdir().expect("test: tempdir");
    let files = ShardFiles::in_data_dir(dir.path());
    let (_, map) = store(&files, PrivacyMode::PUBLIC).await;
    let lying = |_| async { Ok(b"something else".to_vec()) };
    assert!(retrieve(&files, &map, None, lying).await.is_err());
}
