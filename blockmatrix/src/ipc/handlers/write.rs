// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! `asset.write` and `asset.read`: assets that are values of a type.
//!
//! What is stored is the value together with its type, so whoever can read the
//! asset can hold it to that type, and nobody can pass it off as another one.

use hypermesh_lib::Why;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::catalog_types::{catalog_err, catalog_of};
use super::fetch::fetch_asset;
use super::put::{internal, invalid, put, Controls, NewAsset};
use crate::assets::core::asset_id::ApplicationDomain;
use crate::assets::core::{AssetCategory, BaseSystemType};
use crate::catalog::CatalogProviderError;
use crate::ipc::handler::RequestHandler;
use crate::ipc::protocol::RpcError;
use crate::ipc::state::DaemonState;

/// The content of a written asset.
#[derive(Debug, Serialize, Deserialize)]
struct WrittenAsset {
    /// The type, `name@<node id of its publisher>`.
    #[serde(rename = "type")]
    type_name: String,
    /// BLAKE3 (hex) of the schema the value was checked against.
    type_hash: String,
    payload: serde_json::Value,
}

/// Register the `asset.write` and `asset.read` IPC methods.
pub fn register(handler: &mut RequestHandler, state: &Arc<DaemonState>) {
    let s = state.clone();
    handler.register(
        "asset.write",
        Arc::new(move |params| {
            let s = s.clone();
            Box::pin(async move { write(params, &s).await })
        }),
    );
    let s = state.clone();
    handler.register(
        "asset.read",
        Arc::new(move |params| {
            let s = s.clone();
            Box::pin(async move { read(params, &s).await })
        }),
    );
}

/// Params:
///   - `type` (string, required): a published type: its name, `name@<node id>`
///     or the hash of its schema
///   - `payload` (required): a value that fits the type
///   - `privacy`, `scope` (optional): as for `store`
async fn write(
    params: serde_json::Value,
    state: &DaemonState,
) -> Result<serde_json::Value, RpcError> {
    let reference = params["type"].as_str();
    let reference = reference.ok_or_else(|| invalid("missing 'type': a type's name or hash"))?;
    let payload = params.get("payload");
    let payload = payload.ok_or_else(|| invalid("missing 'payload': the value to write"))?;
    let controls = Controls::from_params(&params, state)?;

    let catalog = catalog_of(state)?;
    let found = catalog.describe(reference).await.map_err(catalog_err)?;
    let unknown = || Why::NotFound.says(format!("no type '{reference}' is known to this node"));
    let found = found.ok_or_else(unknown)?;
    // The node records its own hardware, names and messages, as it finds them.
    let publisher = found.publisher.as_ref().ok_or_else(|| {
        let name = &found.name;
        invalid(format!(
            "{name} is a system type: only the node itself writes those"
        ))
    })?;
    let check = catalog.check(&found.type_hash, payload).await;
    check.map_err(catalog_err)?;

    let name = found.name.split('@').next().unwrap_or_default();
    let content = WrittenAsset {
        type_name: format!("{name}@{publisher}"),
        type_hash: found.type_hash,
        payload: payload.clone(),
    };
    let asset = NewAsset {
        name: content.type_name.clone(),
        content_type: "application/json",
        data: serde_json::to_vec(&content).map_err(internal)?,
        category: visible_category(&content, controls)?,
        controls,
    };
    let mut reply = serde_json::to_value(put(state, asset).await?).map_err(internal)?;
    reply["type"] = content.type_name.into();
    reply["type_hash"] = content.type_hash.into();
    Ok(reply)
}

/// Peers see what type a public asset has. The record of a private one, which
/// only those it is shared with get, says no more than that of a stored file.
fn visible_category(asset: &WrittenAsset, controls: Controls) -> Result<AssetCategory, RpcError> {
    if controls.is_private() {
        return Ok(AssetCategory::BaseSystem(BaseSystemType::Storage));
    }
    let mut domain_hash = [0u8; 32];
    hex::decode_to_slice(&asset.type_hash, &mut domain_hash).map_err(internal)?;
    Ok(AssetCategory::Application(ApplicationDomain {
        domain_name: asset.type_name.clone(),
        domain_hash,
    }))
}

/// Params:
///   - `asset_id` (string, required)
///
/// `fits_type` is `null` when this node does not know the type.
async fn read(
    params: serde_json::Value,
    state: &DaemonState,
) -> Result<serde_json::Value, RpcError> {
    let asset_id = params["asset_id"].as_str();
    let asset_id = asset_id.ok_or_else(|| invalid("missing 'asset_id' parameter"))?;
    let fetched = fetch_asset(state, asset_id).await?;
    let asset: WrittenAsset = serde_json::from_slice(&fetched.data).map_err(|_| {
        invalid(format!(
            "asset {asset_id} is not a typed value; use 'fetch' for its bytes"
        ))
    })?;

    let catalog = catalog_of(state)?;
    let known = catalog
        .describe(&asset.type_hash)
        .await
        .map_err(catalog_err)?;
    let (fits, problem) = match known {
        None => (None, None),
        Some(_) => match catalog.check(&asset.type_hash, &asset.payload).await {
            Ok(_) => (Some(true), None),
            Err(CatalogProviderError::Refused(why)) => (Some(false), Some(why)),
            Err(e) => return Err(catalog_err(e)),
        },
    };
    Ok(serde_json::json!({
        "asset_id": asset_id,
        "type": asset.type_name,
        "type_hash": asset.type_hash,
        "payload": asset.payload,
        "fits_type": fits,
        "problem": problem,
    }))
}
