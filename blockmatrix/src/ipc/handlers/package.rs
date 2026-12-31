// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! `package.publish`, `package.install`, `package.list` and `package.info`: folders of files that
//! nodes publish under a name and install from each other.
//!
//! What a package is and which versions go together is Catalog's matter. Here its files are stored
//! and fetched like any public asset, and put in their place.

use std::path::Path;
use std::sync::Arc;

use serde_json::{json, Value};
use tokio::sync::Mutex;
use trustchain::proof_of_state::{StateProof, StateProofOps};

use super::catalog_types::{catalog_err, catalog_of};
use super::fetch::fetch_asset;
use super::put::{internal, invalid, put, Controls, NewAsset};
use crate::assets::core::{AssetCategory, BaseSystemType};
use crate::catalog::installed::Installation;
use crate::catalog::{CatalogPackage, PackageWish};
use crate::ipc::handler::RequestHandler;
use crate::ipc::protocol::RpcError;
use crate::ipc::state::DaemonState;

/// Two installations in one folder would undo each other.
static ONE_AT_A_TIME: Mutex<()> = Mutex::const_new(());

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
    register!(handler, state,
        "package.publish" => publish,
        "package.install" => install,
        "package.list" => list,
        "package.info" => info,
    );
}

/// Params:
///   - `folder` (string, required): absolute path of a folder with a `package.toml`
///   - `allow_secrets` (bool): publish though a file seems to hold a key or password
async fn publish(params: Value, state: &DaemonState) -> Result<Value, RpcError> {
    let folder = absolute_path(&params, "folder")?;
    let allow_secrets = params["allow_secrets"].as_bool().unwrap_or_default();
    let catalog = catalog_of(state)?;
    let draft = catalog.draft_package(folder, &state.node_id, allow_secrets);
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
    reply["left_out"] = draft.left_out.into();
    reply["stored"] = serde_json::to_value(stored).map_err(internal)?;
    Ok(reply)
}

/// Params:
///   - `into` (string, required): absolute path of the folder for packages
///   - `package` (string): its name, or `name@<node id>` for another node's. Without it, all that
///     the folder's lock file names
///   - `version` (string): the versions that will do, like `^1.2`. Without it the range asked for
///     before; the first time the newest version, and later ones compatible with it
///   - `update` (bool): take the newest versions that fit, not those installed
async fn install(params: Value, state: &DaemonState) -> Result<Value, RpcError> {
    let into = absolute_path(&params, "into")?;
    let _one_at_a_time = ONE_AT_A_TIME.lock().await;
    let installation = Installation::open(into).map_err(refused)?;
    let new = params["package"].as_str().map(|reference| {
        let reference = whole(reference, state);
        let range = params["version"].as_str().map(str::to_string);
        let range = range.or_else(|| installation.wanted(&reference));
        PackageWish {
            range: range.unwrap_or_else(|| "*".into()),
            reference,
        }
    });
    let wishes = installation.wishes(new.as_ref());
    if wishes.is_empty() {
        return Err(invalid("no 'package' is named, and the folder has none"));
    }
    let kept = match params["update"].as_bool() {
        Some(true) => Vec::new(),
        _ => installation.contents(),
    };
    let catalog = catalog_of(state)?;
    let chosen = catalog.resolve_packages(&wishes, &kept).await;
    let plan = installation.plan(&chosen.map_err(catalog_err)?, &wishes);
    let plan = plan.map_err(refused)?;
    for package in plan.missing() {
        let files = fetch_asset(state, &package.content).await;
        let files = files.map_err(|e| internal(format!("fetch {}: {e:#}", package.name)))?;
        plan.unpack(&package, &files.data).map_err(refused)?;
    }
    let removed = plan.removed().to_vec();
    let packages = plan.finish().map_err(refused)?;
    Ok(json!({ "into": into, "packages": packages, "removed": removed }))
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
        return Err(invalid(unknown));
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

/// The daemon's working directory is not the caller's.
fn absolute_path<'a>(params: &'a Value, name: &str) -> Result<&'a Path, RpcError> {
    let path = params[name].as_str().map(Path::new);
    let path = path.filter(|path| path.is_absolute());
    path.ok_or_else(|| invalid(format!("'{name}' must be the absolute path of a folder")))
}

fn refused(error: anyhow::Error) -> RpcError {
    invalid(format!("{error:#}"))
}
