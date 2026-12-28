// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Service setup helpers -- dashboard registration.

use tracing::{info, warn};

use blockmatrix::assets::bundle::{Bundle, BundledFile};
use blockmatrix::assets::core::{
    AssetCategory, AssetData, AssetRegistration, BaseSystemType, NetworkScope,
};
use blockmatrix::bootstrap::NodeBootstrap;
use blockmatrix::matrix::coordinate::MatrixCoordinate;

use crate::hardware::build_hardware_state_proof;

/// Register default system dashboard as a blockchain asset if none exists.
pub(super) async fn register_default_dashboard(
    bootstrap: &NodeBootstrap,
    data_dir: &std::path::Path,
    nid: &str,
    coord: MatrixCoordinate,
) {
    use blockmatrix::dashboard::deploy;

    let chain = bootstrap.blockchain().get_chain().await;
    if deploy::find_active_dashboard(&chain).is_some() {
        return;
    }

    info!("Registering default system dashboard as blockchain asset...");

    let mut files = Bundle::default();

    let ui_dist_candidates = [
        std::path::PathBuf::from("ui/frontend/dist"),
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("../ui/frontend/dist")))
            .unwrap_or_default(),
        data_dir.join("ui/dist"),
    ];

    let mut loaded_ui = false;
    for ui_dist in &ui_dist_candidates {
        if ui_dist.join("index.html").exists() {
            match deploy::add_folder(&mut files, "private", ui_dist) {
                Ok(()) => {
                    info!("Loading UI from {}", ui_dist.display());
                    loaded_ui = true;
                    break;
                }
                Err(e) => {
                    warn!("UI in {} not used: {e:#}", ui_dist.display());
                    files = Bundle::default();
                }
            }
        }
    }

    use blockmatrix::dashboard::default::{DEFAULT_PRIVATE_HTML, DEFAULT_PUBLIC_HTML};
    let mut built_in = vec![("public/index.html", DEFAULT_PUBLIC_HTML)];
    if !loaded_ui {
        info!("Built UI not found, using embedded fallback dashboard");
        built_in.push(("private/index.html", DEFAULT_PRIVATE_HTML));
    }
    for (path, html) in built_in {
        let page = BundledFile {
            content: html.as_bytes().to_vec(),
            executable: false,
        };
        if let Err(e) = files.add(path.to_string(), page) {
            warn!("No default dashboard: {e:#}");
            return;
        }
    }

    let bundle = files.to_bytes();

    let manifest_toml = r#"[dashboard]
name = "default"
version = "1.0.0"
description = "Default HyperMesh node dashboard"
domain = "localhost.hypermesh"

[access]
public = "public"
private = "private"
"#;

    let asset_data = AssetData {
        config: b"DASHBOARD:DEPLOY:default".to_vec(),
        definition: bundle.clone(),
        metadata: manifest_toml.as_bytes().to_vec(),
    };
    let registration = AssetRegistration::from_asset_data(
        &asset_data,
        NetworkScope::Global,
        AssetCategory::BaseSystem(BaseSystemType::Dashboard),
    );
    let content_hash = registration.content_hash;
    let state_proof = build_hardware_state_proof(nid, coord);

    match bootstrap
        .blockchain()
        .register_asset_record(registration, &state_proof)
        .await
    {
        Ok(block) => {
            if let Err(e) =
                deploy::store_dashboard_bundle(data_dir, &content_hash, manifest_toml, &bundle)
            {
                warn!("Failed to store dashboard bundle: {}", e);
            }
            info!(
                "Default dashboard registered as asset (block #{}, hash {})",
                block.index,
                hex::encode(content_hash)
            );
        }
        Err(e) => warn!("Failed to register default dashboard: {}", e),
    }
}
