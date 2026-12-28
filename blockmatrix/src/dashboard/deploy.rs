// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Dashboard deployment: bundle files, hash, register on blockchain, persist.

use std::collections::BTreeMap;
use std::path::Path;

use crate::assets::bundle::Bundle;

/// All dashboard files from the folders that the manifest names, each under its scope
/// (`public/index.html`).
pub fn collect_dashboard_files(
    base_dir: &Path,
    access: &super::DashboardAccess,
) -> anyhow::Result<Bundle> {
    let mut all = Bundle::default();
    for (scope, folder) in [("public", &access.public), ("private", &access.private)] {
        let folder = folder.as_ref().map(|folder| base_dir.join(folder));
        if let Some(folder) = folder.filter(|folder| folder.exists()) {
            add_folder(&mut all, scope, &folder)?;
        }
    }
    Ok(all)
}

/// Add every file in `folder` to the files of `scope`.
pub fn add_folder(files: &mut Bundle, scope: &str, folder: &Path) -> anyhow::Result<()> {
    let (found, _) = Bundle::read_folder(folder, |_| false)?;
    for (path, file) in found.files() {
        files.add(format!("{scope}/{path}"), file.clone())?;
    }
    Ok(())
}

/// Compute the BLAKE3 hash of a byte slice, returning a 32-byte array.
pub fn blake3_hash(data: &[u8]) -> [u8; 32] {
    *blake3::hash(data).as_bytes()
}

/// Store a dashboard bundle blob in the asset store, keyed by its BLAKE3 content hash.
///
/// Path: `<data_dir>/assets/dashboards/<hex_hash>.bundle`
///
/// The bundle contains both the manifest and all file data so that a single
/// content-hash lookup is sufficient to serve any dashboard.
pub fn store_dashboard_bundle(
    data_dir: &Path,
    content_hash: &[u8; 32],
    manifest_toml: &str,
    bundle: &[u8],
) -> std::io::Result<()> {
    let store_dir = data_dir.join("assets").join("dashboards");
    std::fs::create_dir_all(&store_dir)?;

    // Write the bundle ([`Bundle::to_bytes`])
    let hash_hex = hex::encode(content_hash);
    std::fs::write(store_dir.join(format!("{hash_hex}.bundle")), bundle)?;

    // Write manifest alongside it for quick metadata access
    std::fs::write(store_dir.join(format!("{hash_hex}.toml")), manifest_toml)?;

    Ok(())
}

/// Load a dashboard bundle blob from the asset store by content hash.
///
/// Returns `(manifest_toml, bundle_bytes)` or `None` if not found.
pub fn load_dashboard_bundle(
    data_dir: &Path,
    content_hash: &[u8; 32],
) -> Option<(String, Vec<u8>)> {
    let store_dir = data_dir.join("assets").join("dashboards");
    let hash_hex = hex::encode(content_hash);

    let bundle = std::fs::read(store_dir.join(format!("{hash_hex}.bundle"))).ok()?;
    let manifest = std::fs::read_to_string(store_dir.join(format!("{hash_hex}.toml"))).ok()?;

    Some((manifest, bundle))
}

/// Scan the blockchain for all Dashboard-type asset registrations.
///
/// Returns `Vec<(content_hash, block_index)>` ordered by block index
/// (most recent last).
pub fn find_dashboard_assets(blocks: &[crate::blockchain::block::Block]) -> Vec<([u8; 32], u64)> {
    use crate::assets::core::{AssetCategory, BaseSystemType};

    let mut results = Vec::new();
    for block in blocks {
        for asset in block.get_assets() {
            if asset.category == AssetCategory::BaseSystem(BaseSystemType::Dashboard) {
                results.push((asset.content_hash, block.index));
            }
        }
    }
    results
}

/// Find the most recently registered dashboard asset (by block index).
///
/// Returns `(content_hash, block_index)` or `None`.
pub fn find_active_dashboard(
    blocks: &[crate::blockchain::block::Block],
) -> Option<([u8; 32], u64)> {
    find_dashboard_assets(blocks)
        .last()
        .map(|(hash, idx)| (*hash, *idx))
}

// --- Legacy filesystem helpers (retained for migration) ---

/// Save dashboard files to `<data_dir>/dashboards/<name>/`.
///
/// **Deprecated**: prefer `store_dashboard_bundle` (asset-store based).
pub fn persist_dashboard(
    data_dir: &Path,
    name: &str,
    manifest_toml: &str,
    files: &BTreeMap<String, Vec<u8>>,
) -> std::io::Result<()> {
    let dash_dir = data_dir.join("dashboards").join(name);
    std::fs::create_dir_all(&dash_dir)?;

    // Save manifest
    std::fs::write(dash_dir.join("dashboard.toml"), manifest_toml)?;

    // Save each file
    for (rel_path, content) in files {
        let target = dash_dir.join(rel_path);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&target, content)?;
    }
    Ok(())
}

/// List dashboards stored under `<data_dir>/dashboards/`.
///
/// **Deprecated**: prefer scanning the blockchain via `find_dashboard_assets`.
pub fn list_dashboards(data_dir: &Path) -> Vec<String> {
    let dir = data_dir.join("dashboards");
    let mut names = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            if entry.path().join("dashboard.toml").exists() {
                if let Some(name) = entry.file_name().to_str() {
                    names.push(name.to_string());
                }
            }
        }
    }
    names.sort();
    names
}

/// Load a dashboard manifest from `<data_dir>/dashboards/<name>/dashboard.toml`.
///
/// **Deprecated**: prefer `load_dashboard_bundle`.
pub fn load_dashboard_manifest(data_dir: &Path, name: &str) -> Option<super::DashboardManifest> {
    let path = data_dir
        .join("dashboards")
        .join(name)
        .join("dashboard.toml");
    let content = std::fs::read_to_string(&path).ok()?;
    super::parse_manifest(&content).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn files_are_collected_under_their_scope() {
        let tmp = TempDir::new().expect("test: tmpdir");
        std::fs::create_dir_all(tmp.path().join("dist/js")).expect("test: mkdir");
        std::fs::write(tmp.path().join("dist/js/app.js"), "hello").expect("test: write");
        let access = crate::dashboard::DashboardAccess {
            public: Some("dist".into()),
            private: Some("not there".into()),
        };
        let files = collect_dashboard_files(tmp.path(), &access).expect("test: collect");
        let paths: Vec<&String> = files.files().keys().collect();
        assert_eq!(paths, ["public/js/app.js"]);
    }

    #[test]
    fn test_blake3_hash_deterministic() {
        let a = blake3_hash(b"hello");
        let b = blake3_hash(b"hello");
        assert_eq!(a, b);
        let c = blake3_hash(b"world");
        assert_ne!(a, c);
    }

    #[test]
    fn test_persist_and_list() {
        let tmp = TempDir::new().expect("test: tmpdir");
        let mut files = BTreeMap::new();
        files.insert("public/index.html".into(), b"<h1>hi</h1>".to_vec());

        let toml = r#"[dashboard]
name = "test"
version = "0.1.0"
description = "Test"
domain = "test.hypermesh"

[access]
public = "dist/public/"
"#;

        persist_dashboard(tmp.path(), "test", toml, &files).expect("test: persist");

        let names = list_dashboards(tmp.path());
        assert_eq!(names, vec!["test"]);

        let manifest = load_dashboard_manifest(tmp.path(), "test");
        assert!(manifest.is_some());
        assert_eq!(manifest.expect("test: manifest").dashboard.name, "test");
    }

    #[test]
    fn test_load_dashboard_manifest_missing() {
        let tmp = TempDir::new().expect("test: tmpdir");
        assert!(load_dashboard_manifest(tmp.path(), "nope").is_none());
    }

    #[test]
    fn test_store_and_load_dashboard_bundle() {
        let tmp = TempDir::new().expect("test: tmpdir");
        let bundle = b"files".to_vec();
        let hash = blake3_hash(&bundle);
        let manifest = "[dashboard]\nname = \"test\"\nversion = \"1.0.0\"\n";

        store_dashboard_bundle(tmp.path(), &hash, manifest, &bundle).expect("test: store bundle");

        let (loaded_manifest, loaded_bundle) =
            load_dashboard_bundle(tmp.path(), &hash).expect("test: load bundle");
        assert_eq!(loaded_manifest, manifest);
        assert_eq!(loaded_bundle, bundle);
    }

    #[test]
    fn test_load_dashboard_bundle_missing() {
        let tmp = TempDir::new().expect("test: tmpdir");
        let hash = [0u8; 32];
        assert!(load_dashboard_bundle(tmp.path(), &hash).is_none());
    }
}
