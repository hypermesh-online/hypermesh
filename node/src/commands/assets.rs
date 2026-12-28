// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! `store`, `fetch` and `asset`: assets through the running daemon, or on its
//! files when none runs.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{ensure, Context, Result};
use base64::Engine;

use blockmatrix::bootstrap::NodeBootstrap;
use blockmatrix::ipc::IpcClient;

use super::connect::service_ipc_call;
use super::store::{run_fetch, run_store};
use crate::cli::{AssetAction, AssetControls, AssetPrivacy, AssetScope};

pub(crate) async fn dispatch(action: AssetAction, json: bool) -> Result<()> {
    let (method, params) = match action {
        AssetAction::Write {
            type_name,
            payload,
            controls,
        } => {
            let mut params = serde_json::to_value(&controls)?;
            params["type"] = type_name.into();
            params["payload"] = read_json(&payload)?;
            ("asset.write", params)
        }
        AssetAction::Read { asset_id } => {
            ("asset.read", serde_json::json!({ "asset_id": asset_id }))
        }
        AssetAction::List => ("asset.list", serde_json::json!({})),
        AssetAction::Info { asset_id } => {
            ("asset.info", serde_json::json!({ "asset_id": asset_id }))
        }
    };
    service_ipc_call(method, params, json).await
}

fn read_json(path: &Path) -> Result<serde_json::Value> {
    let text = if path == Path::new("-") {
        let mut text = String::new();
        std::io::stdin().read_to_string(&mut text).map(|_| text)
    } else {
        std::fs::read_to_string(path)
    };
    let text = text.with_context(|| format!("read {}", path.display()))?;
    serde_json::from_str(&text).with_context(|| format!("{} is not JSON", path.display()))
}

pub(crate) async fn store(
    path: PathBuf,
    controls: &AssetControls,
    bootstrap: &NodeBootstrap,
    data_dir: &Path,
    nid: &str,
) -> Result<()> {
    let client = IpcClient::new();
    if !client.is_daemon_running().await {
        ensure!(
            controls.scope != Some(AssetScope::Network),
            "only a running node can store for the network; start one with `hypermesh connect`"
        );
        let privacy = match controls.privacy {
            Some(AssetPrivacy::Private) => hypermesh_lib::PrivacyMode::PRIVATE,
            Some(AssetPrivacy::Public) => hypermesh_lib::PrivacyMode::PUBLIC,
            None => bootstrap.privacy_mode().await,
        };
        return run_store(path, data_dir, nid, privacy).await;
    }
    let mut params = serde_json::to_value(controls)?;
    // The daemon has its own working directory.
    params["path"] = serde_json::to_value(std::path::absolute(path)?)?;
    // An error is final: storing here instead would leave an asset that the
    // running node does not know about.
    let stored = client.call_ok("store", params).await?;
    println!("{}", serde_json::to_string_pretty(&stored)?);
    Ok(())
}

/// Write the asset to `output`, or its bytes to standard output.
pub(crate) async fn fetch(
    asset_id: String,
    output: Option<PathBuf>,
    data_dir: &Path,
    nid: &str,
) -> Result<()> {
    let client = IpcClient::new();
    if !client.is_daemon_running().await {
        return run_fetch(&asset_id, output.as_deref(), data_dir, nid).await;
    }
    let output = output.map(std::path::absolute).transpose()?;
    let request = serde_json::json!({ "asset_id": asset_id, "output": output });
    match client.call_ok("fetch", request).await {
        Ok(fetched) => match fetched["data"].as_str() {
            Some(data) => {
                let bytes = base64::engine::general_purpose::STANDARD.decode(data)?;
                std::io::stdout().write_all(&bytes)?;
            }
            None => println!("{}", serde_json::to_string_pretty(&fetched)?),
        },
        Err(daemon_error) => {
            // Only this process looks in the directory older versions used.
            run_fetch(&asset_id, output.as_deref(), data_dir, nid)
                .await
                .map_err(|_| daemon_error)?;
        }
    }
    Ok(())
}
