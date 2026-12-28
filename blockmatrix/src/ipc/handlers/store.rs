// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! `store`: put a file into the node.

use std::sync::Arc;

use super::put::{internal, invalid, put, Controls, NewAsset};
use crate::assets::core::{AssetCategory, BaseSystemType};
use crate::ipc::handler::RequestHandler;
use crate::ipc::protocol::RpcError;
use crate::ipc::state::DaemonState;

/// Register the `store` IPC method.
pub fn register(handler: &mut RequestHandler, state: &Arc<DaemonState>) {
    let s = state.clone();
    handler.register(
        "store",
        Arc::new(move |params| {
            let s = s.clone();
            Box::pin(async move { handle_store(params, &s).await })
        }),
    );
}

/// Params:
///   - `path` (string, required): the file
///   - `privacy` (string, optional): `private` or `public`; default: the node's
///   - `scope` (string, optional): `network` (default) or `device`
async fn handle_store(
    params: serde_json::Value,
    state: &DaemonState,
) -> Result<serde_json::Value, RpcError> {
    let path = params["path"].as_str();
    let path = std::path::Path::new(path.ok_or_else(|| invalid("missing 'path' parameter"))?);
    let controls = Controls::from_params(&params, state)?;
    let data = std::fs::read(path)
        .map_err(|e| invalid(format!("failed to read {}: {e}", path.display())))?;
    let name = path.file_name().unwrap_or_default();
    let asset = NewAsset {
        name: name.to_string_lossy().into_owned(),
        content_type: "application/octet-stream",
        data,
        category: AssetCategory::BaseSystem(BaseSystemType::Storage),
        controls,
    };
    serde_json::to_value(put(state, asset).await?).map_err(internal)
}
