// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Domain IPC handlers: register, list, and why there is no joining.

use std::sync::Arc;

use super::put::{internal, invalid};
use crate::bootstrap::PrivacyMode;
use crate::dns::domain::{OwnDomains, NO_JOINING};
use crate::ipc::handler::RequestHandler;
use crate::ipc::protocol::RpcError;
use crate::ipc::state::DaemonState;
use serde_json::{json, Value};

/// Register domain-related IPC methods.
pub fn register(handler: &mut RequestHandler, state: &Arc<DaemonState>) {
    let s = state.clone();
    handler.register(
        "domain.register",
        Arc::new(move |params| {
            let s = s.clone();
            Box::pin(async move { register_domain(&params, &s).await })
        }),
    );
    let s = state.clone();
    handler.register(
        "domain.list",
        Arc::new(move |_params| {
            let s = s.clone();
            Box::pin(async move { list(&s) })
        }),
    );
    handler.register(
        "domain.join",
        Arc::new(|_params| Box::pin(async { Err(invalid(NO_JOINING)) })),
    );
}

async fn register_domain(params: &Value, state: &DaemonState) -> Result<Value, RpcError> {
    let name = params["name"].as_str();
    let name = name.ok_or_else(|| invalid("missing 'name' parameter"))?;
    let privacy = params["privacy"].as_str().unwrap_or("Private");
    let mode = match privacy {
        "Public" => PrivacyMode::PUBLIC,
        "Anonymous" => PrivacyMode::ANONYMOUS,
        _ => PrivacyMode::PRIVATE,
    };
    let domains = OwnDomains::new(&state.data_dir, &state.node_id);
    let registered = domains.register(&state.blockchain, name, mode).await;
    let (domain, block) = registered.map_err(internal)?;
    Ok(json!({
        "domain": name,
        "network_id": domain.network_id,
        "parent_network_id": domain.parent_network_id,
        "privacy": privacy,
        "owner": state.node_id,
        "block": block.index,
        "status": "registered",
    }))
}

fn list(state: &DaemonState) -> Result<Value, RpcError> {
    let domains = OwnDomains::new(&state.data_dir, &state.node_id).all();
    let domains: Vec<_> = domains
        .map_err(internal)?
        .iter()
        .map(|d| {
            json!({
                "domain": d.domain_name,
                "network_id": d.network_id,
                "owner": d.owner_node_id,
                "privacy": d.privacy_mode.to_string(),
            })
        })
        .collect();
    Ok(json!({ "count": domains.len(), "domains": domains }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blockchain::node_chain::NodeBlockchain;
    use crate::bootstrap::DnsResolver;
    use crate::ipc::protocol::RpcRequest;
    use crate::matrix::coordinate::MatrixCoordinate;
    use crate::persistence::{PersistenceConfig, PersistenceManager};

    async fn test_state() -> (Arc<DaemonState>, tempfile::TempDir) {
        let tmp = tempfile::tempdir().expect("test: create tempdir");
        let data_dir = tmp.path().to_path_buf();
        let coordinate = MatrixCoordinate::new(0, 0, 0).expect("test: coord");
        let config = PersistenceConfig {
            storage_dir: data_dir.clone(),
            ..PersistenceConfig::default()
        };
        let persistence = PersistenceManager::new(config, "domain-test".into()).await;
        let state = Arc::new(DaemonState::local(crate::ipc::state::LocalParts {
            blockchain: Arc::new(NodeBlockchain::new(coordinate)),
            persistence: Arc::new(persistence.expect("test: persistence")),
            shard_store: Arc::new(crate::network::shard_store::ShardStore::new()),
            coordinate,
            node_id: "domain-test".into(),
            network_id: "trustnet-test".into(),
            data_dir,
            dns_resolver: DnsResolver::default(),
        }));
        (state, tmp)
    }

    #[tokio::test]
    async fn test_domain_register() {
        let (state, _tmp) = test_state().await;
        let mut handler = RequestHandler::new();
        register(&mut handler, &state);

        let req = RpcRequest::new(
            "domain.register",
            serde_json::json!({"name": "test.hypermesh", "privacy": "Private"}),
        );
        let resp = handler.dispatch(req).await;
        assert!(resp.error.is_none());
        let result = resp.result.expect("test: result");
        assert_eq!(result["domain"], "test.hypermesh");
        assert_eq!(result["status"], "registered");
    }

    #[tokio::test]
    async fn test_domain_list_empty() {
        let (state, _tmp) = test_state().await;
        let mut handler = RequestHandler::new();
        register(&mut handler, &state);

        let req = RpcRequest::new("domain.list", serde_json::json!({}));
        let resp = handler.dispatch(req).await;
        assert!(resp.error.is_none());
        let result = resp.result.expect("test: result");
        assert_eq!(result["count"], 0);
    }

    #[tokio::test]
    async fn a_domain_is_registered_once_and_listed() {
        let (state, _tmp) = test_state().await;
        let ask = |params| register_domain(params, &state);
        let below = json!({"name": "home.test", "privacy": "Public"});
        assert!(ask(&below).await.expect("test: taken")["parent_network_id"].is_string());
        assert!(ask(&below).await.is_err());
        assert!(ask(&json!({"name": " "})).await.is_err());
        let known = list(&state).expect("test: list");
        assert_eq!(known["domains"][0]["domain"], "home.test");
        assert_eq!(known["count"], 1);
    }

    #[tokio::test]
    async fn joining_is_refused_with_what_to_do_instead() {
        let (state, _tmp) = test_state().await;
        let mut handler = RequestHandler::new();
        register(&mut handler, &state);
        let request = RpcRequest::new("domain.join", json!({"domain": "my.domain"}));
        let refused = handler
            .dispatch(request)
            .await
            .error
            .expect("test: refused");
        assert!(refused.message.contains("--gateway"));
    }
}
