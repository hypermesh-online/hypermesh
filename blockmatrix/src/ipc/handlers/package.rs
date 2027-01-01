// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! `package.publish`, `package.resolve`, `package.list` and `package.info`: folders of files that
//! nodes publish under a name and install from each other.
//!
//! What a package is and which versions go together is Catalog's matter. Here its files are stored
//! like any public asset. Who asks reads the folder, and fetches the files and puts them in their
//! place (`hypermesh-sdk`): the node sees nobody's folders.

use hypermesh_lib::Why;
use std::sync::Arc;

use serde_json::{json, Value};
use trustchain::proof_of_state::{StateProof, StateProofOps};

use super::catalog_types::{catalog_err, catalog_of};
use super::put::{internal, invalid, put, Controls, NewAsset};
use crate::assets::core::{AssetCategory, BaseSystemType};
use crate::catalog::{CatalogPackage, PackageWish};
use crate::ipc::handler::RequestHandler;
use crate::ipc::protocol::RpcError;
use crate::ipc::state::DaemonState;

macro_rules! register {
    ($handler:ident, $state:ident, $($method:literal => $function:ident),+ $(,)?) => {
        $(
            let s = $state.clone();
            $handler.register(
                $method,
                Arc::new(move |params| {
                    let s = s.clone();
                    Box::pin(async move { $function(params, &s).await })
                }),
            );
        )+
    };
}

/// Register the `package.*` IPC methods.
pub fn register(handler: &mut RequestHandler, state: &Arc<DaemonState>) {
    let s = state.clone();
    handler.register_carrier(
        "package.publish",
        Arc::new(move |params, files| {
            let s = s.clone();
            Box::pin(async move { Ok((publish(params, files, &s).await?, Vec::new())) })
        }),
    );
    register!(handler, state,
        "package.resolve" => resolve,
        "package.list" => list,
        "package.info" => info,
    );
}

/// Its files, a [`Bundle`](hypermesh_lib::bundle::Bundle) with a `package.toml` in it, come after
/// the request. Params:
///   - `allow_secrets` (bool): publish though a file seems to hold a key or password
async fn publish(params: Value, files: Vec<u8>, state: &DaemonState) -> Result<Value, RpcError> {
    let allow_secrets = params["allow_secrets"].as_bool().unwrap_or_default();
    let catalog = catalog_of(state)?;
    let draft = catalog.draft_package(files, &state.node_id, allow_secrets);
    let draft = draft.await.map_err(catalog_err)?;
    let package = draft.package;
    let files = NewAsset {
        name: format!("{} {}", package.name, package.version),
        content_type: "application/octet-stream",
        data: draft.bundle,
        category: AssetCategory::BaseSystem(BaseSystemType::Storage),
        controls: Controls::FOR_EVERYONE,
    };
    let stored = put(state, files).await?;
    let proof = StateProof::generate_from_network(&state.node_id).await;
    let proof = proof.map_err(internal)?;
    let published = catalog.publish_package(&package, &proof).await;
    let asset = published.map_err(catalog_err)?;
    let known_by = match &state.network {
        Some(network) => network.tell_of(&state.blockchain, &asset).await,
        None => 0,
    };
    let mut reply = serde_json::to_value(&package).map_err(internal)?;
    reply["known_by"] = known_by.into();
    reply["stored"] = serde_json::to_value(stored).map_err(internal)?;
    Ok(reply)
}

/// Which versions fit together. Params:
///   - `wishes` (list, required): `{"reference": "name@<node id>", "range": "^1.2"}` for each
///     package that somebody wants
///   - `kept` (list of strings): the assets with the files of those that are there; a version of
///     them is taken before a newer one
async fn resolve(params: Value, state: &DaemonState) -> Result<Value, RpcError> {
    let wishes: Vec<PackageWish> = given(&params, "wishes")?;
    let kept: Option<Vec<String>> = given(&params, "kept")?;
    let catalog = catalog_of(state)?;
    let kept = kept.unwrap_or_default();
    let chosen = catalog.resolve_packages(&wishes, &kept).await;
    Ok(json!({ "packages": chosen.map_err(catalog_err)? }))
}

fn given<T: serde::de::DeserializeOwned>(params: &Value, name: &str) -> Result<T, RpcError> {
    let given = serde_json::from_value(params[name].clone());
    given.map_err(|e| invalid(format!("'{name}': {e}")))
}

/// The newest version of every package this node knows. Params: none.
async fn list(_params: Value, state: &DaemonState) -> Result<Value, RpcError> {
    let mut packages = catalog_of(state)?.packages().await.map_err(catalog_err)?;
    // The newest version of each comes first.
    packages.dedup_by(|later, first| later.reference() == first.reference());
    Ok(json!({ "count": packages.len(), "packages": packages }))
}

/// Every version of one package, the newest first. Params:
///   - `package` (string, required): its name, or `name@<node id>` for another node's
async fn info(params: Value, state: &DaemonState) -> Result<Value, RpcError> {
    let reference = params["package"].as_str();
    let reference = reference.ok_or_else(|| invalid("missing 'package': its name"))?;
    let reference = whole(reference, state);
    let mut packages = catalog_of(state)?.packages().await.map_err(catalog_err)?;
    packages.retain(|package: &CatalogPackage| package.reference() == reference);
    if packages.is_empty() {
        let unknown = format!("no package '{reference}' is known to this node");
        return Err(Why::NotFound.says(unknown).into());
    }
    Ok(json!({ "package": reference, "versions": packages }))
}

/// A name alone is a package of this node.
fn whole(reference: &str, state: &DaemonState) -> String {
    match reference.contains('@') {
        true => reference.to_string(),
        false => format!("{reference}@{}", state.node_id),
    }
}
