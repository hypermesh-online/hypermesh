// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! `store`: put a file into the node. The caller reads it, the node gets its bytes.

use std::sync::Arc;

use super::put::{internal, invalid, put, Controls, NewAsset};
use crate::assets::core::{AssetCategory, BaseSystemType};
use crate::ipc::handler::RequestHandler;
use crate::ipc::protocol::RpcError;
use crate::ipc::state::DaemonState;

/// Register the `store` IPC method.
pub fn register(handler: &mut RequestHandler, state: &Arc<DaemonState>) {
    let s = state.clone();
    handler.register_carrier(
        "store",
        Arc::new(move |params, file| {
            let s = s.clone();
            Box::pin(async move { Ok((handle_store(params, file, &s).await?, Vec::new())) })
        }),
    );
}

/// The file's bytes come after the request. Params:
///   - `name` (string, required): what the file is called
///   - `privacy` (string, optional): `private` or `public`; default: the node's
///   - `scope` (string, optional): `network` (default) or `device`
async fn handle_store(
    params: serde_json::Value,
    file: Vec<u8>,
    state: &DaemonState,
) -> Result<serde_json::Value, RpcError> {
    let name = params["name"].as_str();
    let name = name.ok_or_else(|| invalid("missing 'name' parameter: what the file is called"))?;
    let asset = NewAsset {
        name: name.to_string(),
        content_type: "application/octet-stream",
        data: file,
        category: AssetCategory::BaseSystem(BaseSystemType::Storage),
        controls: Controls::from_params(&params, state)?,
    };
    serde_json::to_value(put(state, asset).await?).map_err(internal)
}
