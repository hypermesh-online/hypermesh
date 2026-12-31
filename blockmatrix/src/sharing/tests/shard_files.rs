// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;
use crate::assets::pipeline::{Asset, AssetPipeline, PipelineInputMetadata};

async fn processed(data: &[u8]) -> ProcessedAsset {
    let asset = Asset {
        id: blake3::hash(data).to_hex().to_string(),
        data: data.to_vec(),
        metadata: PipelineInputMetadata {
            name: "test".into(),
            content_type: "application/octet-stream".into(),
            size: data.len(),
            created_at: 0,
            custom: Default::default(),
        },
    };
    let pipeline = AssetPipeline::default().expect("test: pipeline");
    pipeline.process_asset(asset).await.expect("test: process")
}

#[tokio::test]
async fn a_saved_asset_is_read_back_and_a_damaged_shard_is_not() {
    let dir = tempfile::tempdir().expect("test: tempdir");
    let files = ShardFiles::in_data_dir(dir.path());
    let asset = processed(b"shard files").await;
    let saved = files.save(&asset, None, "letter.txt").expect("test: save");

    let map = files.load_map(&saved.asset_id).expect("test: load");
    assert_eq!(map.shard_hashes, saved.shard_hashes);
    assert_eq!(map.name.as_deref(), Some("letter.txt"));
    let hash = &map.shard_hashes[0];
    assert_eq!(
        files.read_shard(&map.asset_id, hash).as_ref(),
        Some(&asset.shards[0].data)
    );

    let path = files.shard_path(&map.asset_id, hash).expect("test: path");
    std::fs::write(path, b"damaged").expect("test: damage");
    assert_eq!(files.read_shard(&map.asset_id, hash), None);
}

#[test]
fn an_id_cannot_leave_the_directory() {
    let dir = tempfile::tempdir().expect("test: tempdir");
    let files = ShardFiles::in_data_dir(dir.path());
    for id in ["../identity", "a/b", "", "..", "a\\b"] {
        assert!(files.map_path(id).is_err(), "{id:?}");
        assert!(files.shard_path("asset", id).is_err(), "{id:?}");
    }
}
