// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! `store`, `fetch` and `asset`: assets through the running daemon, or on its
//! files when none runs.

use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{ensure, Context, Result};
use hypermesh_sdk::api::asset::{Controls, Privacy, Scope};

use super::ask::{running_node, service_ipc_call};
use super::print_json;
use super::store::{run_fetch, run_store};
use crate::cli::{AssetAction, AssetControls, AssetPrivacy, AssetScope, Cli};
use crate::local_node::LocalNode;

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

pub(crate) async fn store(path: PathBuf, controls: &AssetControls, cli: &Cli) -> Result<()> {
    if let Some(node) = LocalNode::for_command(cli).await? {
        ensure!(
            controls.scope == Some(AssetScope::Device),
            "the node is not running, so nobody else would ever get this. Start it with \
             `hypermesh connect`, or keep the file on this device only with `--scope device`"
        );
        let privacy = match controls.privacy {
            Some(AssetPrivacy::Private) => hypermesh_lib::PrivacyMode::PRIVATE,
            Some(AssetPrivacy::Public) => hypermesh_lib::PrivacyMode::PUBLIC,
            None => node.boot.privacy_mode().await,
        };
        return run_store(path, &node.data_dir, &node.id, privacy).await;
    }
    let controls = Controls {
        privacy: controls.privacy.map(|privacy| match privacy {
            AssetPrivacy::Private => Privacy::Private,
            AssetPrivacy::Public => Privacy::Public,
        }),
        scope: controls.scope.map(|scope| match scope {
            AssetScope::Network => Scope::Network,
            AssetScope::Device => Scope::Device,
        }),
    };
    // An error is final: storing here instead would leave an asset that the
    // running node does not know about.
    let stored = running_node().await?.asset().store(&path, controls).await?;
    print_json(&serde_json::to_value(stored)?)
}

/// Write the asset to `output`, or its bytes to standard output.
pub(crate) async fn fetch(asset_id: String, output: Option<PathBuf>, cli: &Cli) -> Result<()> {
    if let Some(node) = LocalNode::for_command(cli).await? {
        return run_fetch(&asset_id, output.as_deref(), &node.data_dir, &node.id).await;
    }
    let node = running_node().await?;
    let Some(output) = output else {
        node.asset()
            .fetch_into(&asset_id, || Ok(tokio::io::stdout()))
            .await?;
        return Ok(());
    };
    let create = || std::fs::File::create(&output).map(tokio::fs::File::from_std);
    let fetched = node.asset().fetch_into(&asset_id, create).await;
    let fetched = fetched.with_context(|| format!("fetch into {}", output.display()))?;
    let mut said = serde_json::to_value(fetched)?;
    said["output"] = serde_json::to_value(std::path::absolute(&output)?)?;
    print_json(&said)
}
