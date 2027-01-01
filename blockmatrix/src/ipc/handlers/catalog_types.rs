// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! `catalog.publish` and `catalog.get`: writing a type and reading one.

use hypermesh_lib::Why;
use std::sync::Arc;

use trustchain::proof_of_state::{StateProof, StateProofOps};

use crate::catalog::{CatalogProvider, CatalogProviderError, CatalogTypeDraft};
use crate::ipc::handler::RequestHandler;
use crate::ipc::protocol::{RpcError, INTERNAL_ERROR, INVALID_PARAMS};
use crate::ipc::state::DaemonState;

/// Register the methods that write and read types.
pub fn register(handler: &mut RequestHandler, state: &Arc<DaemonState>) {
    let s = state.clone();
    handler.register(
        "catalog.publish",
        Arc::new(move |params| {
            let s = s.clone();
            Box::pin(async move { publish(&s, params).await })
        }),
    );
    let s = state.clone();
    handler.register(
        "catalog.get",
        Arc::new(move |params| {
            let s = s.clone();
            Box::pin(async move { get(&s, params).await })
        }),
    );
}

/// Publish a type as this node. Parameters: those of [`CatalogTypeDraft`].
async fn publish(
    state: &DaemonState,
    params: serde_json::Value,
) -> Result<serde_json::Value, RpcError> {
    let draft: CatalogTypeDraft = serde_json::from_value(params)
        .map_err(|e| rpc_err(INVALID_PARAMS, format!("not a type definition: {e}")))?;
    let catalog = catalog_of(state)?;
    let proof = StateProof::generate_from_network(&state.node_id).await;
    let proof = proof.map_err(|e| rpc_err(INTERNAL_ERROR, format!("no state proof: {e}")))?;
    let published = catalog.publish(draft, &proof).await.map_err(catalog_err)?;
    to_json(&published)
}

/// The type that `type` stands for: a name, `name@<node id>`, or a schema hash.
async fn get(
    state: &DaemonState,
    params: serde_json::Value,
) -> Result<serde_json::Value, RpcError> {
    let reference = params.get("type").and_then(|v| v.as_str());
    let reference = reference.ok_or_else(|| {
        rpc_err(
            INVALID_PARAMS,
            "missing 'type': a type's name or hash".into(),
        )
    })?;
    let found = catalog_of(state)?.describe(reference).await;
    let found = found.map_err(catalog_err)?.ok_or_else(|| {
        let unknown = format!("no type '{reference}' is known to this node");
        RpcError::from(Why::NotFound.says(unknown))
    })?;
    to_json(&found)
}

/// The daemon's catalog, or an error if it runs without one.
pub(super) fn catalog_of(state: &DaemonState) -> Result<&Arc<dyn CatalogProvider>, RpcError> {
    let catalog = state.catalog_registry.as_ref();
    catalog.ok_or_else(|| rpc_err(INTERNAL_ERROR, "this daemon runs without a catalog".into()))
}

/// What a caller is told when the catalog did not do as asked.
pub(super) fn catalog_err(error: CatalogProviderError) -> RpcError {
    let code = match &error {
        CatalogProviderError::Refused(_) => INVALID_PARAMS,
        CatalogProviderError::Registry(_) => INTERNAL_ERROR,
    };
    rpc_err(code, error.to_string())
}

fn to_json(value: &impl serde::Serialize) -> Result<serde_json::Value, RpcError> {
    serde_json::to_value(value).map_err(|e| rpc_err(INTERNAL_ERROR, e.to_string()))
}

fn rpc_err(code: i64, message: String) -> RpcError {
    RpcError {
        code,
        message,
        data: None,
    }
}
