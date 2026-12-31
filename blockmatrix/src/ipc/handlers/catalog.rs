// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Catalog IPC handlers — typedef dependency resolution.
//!
//! The daemon holds the registry as `Arc<dyn CatalogProvider>`; the `node`
//! binary puts it there. Without one, the answers say so.

use hypermesh_lib::Why;
use std::sync::Arc;

use crate::catalog::{CatalogDependencyNode, CatalogPeerClient, CatalogProvider, CatalogTypeInfo};
use crate::ipc::handler::RequestHandler;
use crate::ipc::protocol::{RpcError, INTERNAL_ERROR, INVALID_PARAMS};
use crate::ipc::state::DaemonState;
use hypermesh_lib::ContentHash;

fn invalid_params(msg: impl Into<String>) -> RpcError {
    RpcError {
        code: INVALID_PARAMS,
        message: msg.into(),
        data: None,
    }
}

fn internal_error(msg: impl Into<String>) -> RpcError {
    RpcError {
        code: INTERNAL_ERROR,
        message: msg.into(),
        data: None,
    }
}

/// Register catalog-related IPC methods.
pub fn register(handler: &mut RequestHandler, state: &Arc<DaemonState>) {
    {
        let s = state.clone();
        handler.register(
            "catalog.dependencies",
            Arc::new(move |params| {
                let s = s.clone();
                Box::pin(async move { handle_dependencies(&s, params).await })
            }),
        );
    }
    {
        let s = state.clone();
        handler.register(
            "catalog.search",
            Arc::new(move |params| {
                let s = s.clone();
                Box::pin(async move { handle_search(&s, params).await })
            }),
        );
    }
}

/// Empty alpha-inert response shape. Kept as a helper so both the
/// "registry not wired" branch and the "type_name not found" branch
/// return a consistent envelope.
fn empty_response(status: &str, note: Option<String>) -> serde_json::Value {
    let mut body = serde_json::json!({
        "status": status,
        "direct_deps": [],
        "transitive_deps": [],
        "missing": [],
        "total": 0,
    });
    if let Some(n) = note {
        body["note"] = serde_json::Value::String(n);
    }
    body
}

/// `catalog.dependencies` IPC handler.
///
/// Accepts either:
/// - `{ "type_hash": "<hex BLAKE3>" }` — canonical, resolves directly,
/// - `{ "type_name": "<name>" }`       — convenience, resolves the
///   name to a hash first via [`CatalogProvider::lookup_by_name`].
///
/// Response shape (success):
/// ```json
/// {
///   "status": "ok",
///   "type_hash": "<hex>",
///   "direct_deps":     [ { "type_hash", "name", "version", "depth" }, ... ],
///   "transitive_deps": [ ... ],
///   "missing":         [ "<hex>", ... ],
///   "total": <usize>
/// }
/// ```
///
/// When the registry is not wired (the default without a Catalog), returns:
/// ```json
/// {
///   "status": "beta",
///   "note": "catalog registry not wired",
///   "direct_deps": [], "transitive_deps": [], "missing": [], "total": 0
/// }
/// ```
async fn handle_dependencies(
    state: &DaemonState,
    params: serde_json::Value,
) -> Result<serde_json::Value, RpcError> {
    let registry = match state.catalog_registry.as_ref() {
        Some(r) => r.clone(),
        None => {
            return Ok(empty_response(
                "beta",
                Some("catalog registry not wired".to_string()),
            ));
        }
    };

    // Resolve type_hash from params (either directly, or via type_name lookup).
    let type_hash = match resolve_type_hash(&params, registry.as_ref()).await? {
        ResolvedHash::Hash(h) => h,
        ResolvedHash::NameNotFound(name) => {
            let unknown = format!("no type '{name}' is known to this node");
            return Err(Why::NotFound.says(unknown).into());
        }
    };

    let graph = registry
        .resolve_dependencies(&type_hash)
        .await
        .map_err(|e| internal_error(format!("resolve failed: {e}")))?;

    let direct: Vec<serde_json::Value> = graph.direct.iter().map(node_to_json).collect();
    let transitive: Vec<serde_json::Value> = graph.transitive.iter().map(node_to_json).collect();
    let missing: Vec<String> = graph
        .missing
        .iter()
        .map(|h| hex::encode(h.as_bytes()))
        .collect();

    Ok(serde_json::json!({
        "status": "ok",
        "type_hash": hex::encode(type_hash.as_bytes()),
        "direct_deps": direct,
        "transitive_deps": transitive,
        "missing": missing,
        "total": graph.direct.len() + graph.transitive.len(),
    }))
}

enum ResolvedHash {
    Hash(ContentHash),
    NameNotFound(String),
}

/// Parse `{type_hash}` (preferred) or `{type_name}` (convenience) from
/// the request and return the canonical hash. Errors with
/// `INVALID_PARAMS` only when neither is provided or the hex is
/// malformed; an unknown name returns [`ResolvedHash::NameNotFound`]
/// so the caller can render an honest empty response with a note.
async fn resolve_type_hash(
    params: &serde_json::Value,
    registry: &dyn CatalogProvider,
) -> Result<ResolvedHash, RpcError> {
    if let Some(hex) = params.get("type_hash").and_then(|v| v.as_str()) {
        return parse_content_hash_hex(hex).map(ResolvedHash::Hash);
    }
    if let Some(name) = params.get("type_name").and_then(|v| v.as_str()) {
        let info = registry
            .lookup_by_name(name)
            .await
            .map_err(|e| internal_error(format!("lookup failed: {e}")))?;
        return match info {
            Some(i) => Ok(ResolvedHash::Hash(i.type_hash)),
            None => Ok(ResolvedHash::NameNotFound(name.to_string())),
        };
    }
    Err(invalid_params(
        "either 'type_hash' (hex) or 'type_name' (string) required",
    ))
}

/// Parse a 64-char hex string into a [`ContentHash`]. Rejects any
/// other length with `INVALID_PARAMS` to keep the wire contract strict.
fn parse_content_hash_hex(hex_str: &str) -> Result<ContentHash, RpcError> {
    if hex_str.len() != 64 {
        return Err(invalid_params(format!(
            "type_hash must be 64 hex chars (BLAKE3-256), got {}",
            hex_str.len()
        )));
    }
    let bytes = hex::decode(hex_str)
        .map_err(|e| invalid_params(format!("invalid hex in type_hash: {e}")))?;
    let mut arr = [0u8; 32];
    arr.copy_from_slice(&bytes);
    Ok(ContentHash::from_bytes(arr))
}

fn node_to_json(n: &CatalogDependencyNode) -> serde_json::Value {
    serde_json::json!({
        "type_hash": hex::encode(n.type_hash.as_bytes()),
        "name": n.name,
        "version": n.version,
        "depth": n.depth,
    })
}

/// Render a [`CatalogTypeInfo`] as the wire match shape used by
/// `catalog.search`. The `source` field is supplied by the caller —
/// `"local"` for local-registry hits, `"neighbor:<node_id>"` for hits
/// pulled from a peer's `catalog/search` STOQ endpoint.
fn type_info_to_match(info: &CatalogTypeInfo, source: &str) -> serde_json::Value {
    serde_json::json!({
        "type_hash": hex::encode(info.type_hash.as_bytes()),
        "name": info.type_name,
        "version": info.version,
        "source": source,
    })
}

/// `catalog.search` IPC handler.
///
/// Parameters:
/// - `query` (required, string): substring/exact match against typedef
///   names.
/// - `recursive` (optional, bool, default `false`): when true, fan out
///   the same query to up to `max_neighbors` connected peers via
///   [`CatalogPeerClient`].
/// - `max_neighbors` (optional, u64, default `8`): cap on peer fan-out.
/// - `timeout_ms` (optional, u64, default `2000`): per-peer timeout
///   for recursive fan-out.
/// - `limit` (optional, u64, default `50`): max local matches before
///   considering peers.
///
/// Response shape (success):
/// ```json
/// {
///   "status": "ok",
///   "query": "<echoed>",
///   "matches": [
///     { "type_hash": "<hex>", "name": "...", "version": "...",
///       "source": "local" | "neighbor:<node_id>" },
///     ...
///   ],
///   "total": <usize>,
///   "neighbors_queried": <usize>,
///   "neighbor_errors": [{ "node_id": "...", "error": "..." }]
/// }
/// ```
///
/// When the catalog registry is not wired, returns
/// `{ "status": "beta", "note": "catalog registry not wired", ... }`
/// — never a fabricated result list.
async fn handle_search(
    state: &DaemonState,
    params: serde_json::Value,
) -> Result<serde_json::Value, RpcError> {
    let query = params
        .get("query")
        .and_then(|v| v.as_str())
        .ok_or_else(|| invalid_params("'query' (string) required"))?
        .to_string();

    let recursive = params
        .get("recursive")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let max_neighbors = params
        .get("max_neighbors")
        .and_then(|v| v.as_u64())
        .unwrap_or(8) as usize;
    let timeout_ms = params
        .get("timeout_ms")
        .and_then(|v| v.as_u64())
        .unwrap_or(2000);
    let limit = params.get("limit").and_then(|v| v.as_u64()).unwrap_or(50) as usize;

    // --- Branch 1: registry not wired -> alpha-honest empty response.
    let registry = match state.catalog_registry.as_ref() {
        Some(r) => r.clone(),
        None => {
            return Ok(serde_json::json!({
                "status": "beta",
                "note": "catalog registry not wired",
                "query": query,
                "matches": [],
                "total": 0,
                "neighbors_queried": 0,
                "neighbor_errors": [],
            }));
        }
    };

    // --- Step 1: local search.
    let local_results = registry
        .search_local(&query, limit)
        .await
        .map_err(|e| internal_error(format!("local search failed: {e}")))?;

    let mut matches: Vec<serde_json::Value> = local_results
        .iter()
        .map(|info| type_info_to_match(info, "local"))
        .collect();
    let mut seen_hashes: std::collections::HashSet<String> = matches
        .iter()
        .filter_map(|m| m["type_hash"].as_str().map(str::to_owned))
        .collect();

    // --- Step 2: optional recursive fan-out.
    let mut neighbors_queried: usize = 0;
    let mut neighbor_errors: Vec<serde_json::Value> = Vec::new();
    if recursive {
        match state.network.as_ref() {
            Some(network) => {
                let client = CatalogPeerClient::new(network.clone());
                let peer_results = client
                    .search_neighbors(&query, max_neighbors, timeout_ms)
                    .await;
                neighbors_queried = peer_results.len();
                for (node_id, result) in peer_results {
                    match result {
                        Ok(rows) => {
                            for row in rows {
                                if row.type_hash.is_empty() {
                                    // Skip rows that lack a canonical
                                    // hash — we never fabricate one.
                                    continue;
                                }
                                if !seen_hashes.insert(row.type_hash.clone()) {
                                    continue;
                                }
                                matches.push(serde_json::json!({
                                    "type_hash": row.type_hash,
                                    "name": row.name,
                                    "version": row.version,
                                    "source": format!("neighbor:{node_id}"),
                                }));
                            }
                        }
                        Err(e) => {
                            neighbor_errors.push(serde_json::json!({
                                "node_id": node_id,
                                "error": e.to_string(),
                            }));
                        }
                    }
                }
            }
            None => {
                // recursive=true but no network manager wired. Surface
                // honestly so the caller can distinguish "asked for
                // recursive but got local-only" from "asked for local
                // only".
                return Ok(serde_json::json!({
                    "status": "ok",
                    "note": "recursive requested but no network manager wired; returning local-only",
                    "query": query,
                    "matches": matches,
                    "total": matches.len(),
                    "neighbors_queried": 0,
                    "neighbor_errors": [],
                }));
            }
        }
    }

    let total = matches.len();
    Ok(serde_json::json!({
        "status": "ok",
        "query": query,
        "matches": matches,
        "total": total,
        "neighbors_queried": neighbors_queried,
        "neighbor_errors": neighbor_errors,
    }))
}

#[cfg(test)]
#[path = "tests/catalog.rs"]
mod tests;
