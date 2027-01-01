// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Asking the node: the daemon if one runs, or else the node in its folder.

use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use serde_json::Value;

use blockmatrix::ipc::{self, protocol::RpcError, IpcClient, RequestHandler, RpcRequest};
use hypermesh_sdk::{ConnectionMode, HyperMeshClient};

use super::print_json;
use crate::cli::Cli;
use crate::local_node::{nobody_answers, LocalNode};

/// How long a file may take to get into the node or out of it: as long as the network needs.
const TRANSFER: Duration = Duration::from_secs(60 * 60);

/// The running node, for a command that brings it a file or takes one from it: the node opens none
/// of its user's files itself.
pub(crate) async fn running_node() -> Result<HyperMeshClient> {
    let socket_path = Some(IpcClient::new().socket_path().to_path_buf());
    let node = HyperMeshClient::connect(ConnectionMode::Local { socket_path }).await?;
    Ok(node.with_timeout(TRANSFER))
}

/// Ask the daemon, and print what it answers.
pub(crate) async fn service_ipc_call(method: &str, params: Value, json: bool) -> Result<()> {
    need_daemon(method, json).await;
    let client = IpcClient::new();
    answer(method, client.call_ok(method, params).await, json)
}

/// Ask the daemon, or the node itself when no daemon runs. Only for what a node can do alone.
pub(crate) async fn ask_node(method: &str, params: Value, cli: &Cli) -> Result<()> {
    let Some(node) = LocalNode::for_command(cli).await? else {
        return service_ipc_call(method, params, cli.json).await;
    };
    let mut handler = RequestHandler::new();
    ipc::register_all(&mut handler, Arc::new(node.state(cli)?));
    let response = handler.dispatch(RpcRequest::new(method, params)).await;
    let answered = match response.error {
        Some(e) => Err(e.into()),
        None => Ok(response.result.unwrap_or_default()),
    };
    answer(method, answered, cli.json)
}

pub(crate) fn answer(method: &str, answered: Result<Value>, json: bool) -> Result<()> {
    let e = match answered {
        Ok(answer) => return print_json(&answer),
        Err(e) => e,
    };
    if json {
        print_json(&serde_json::json!({
            "error": "service_error",
            "method": method,
            "code": e.downcast_ref().map(|said: &RpcError| said.code),
            "message": format!("{e}"),
        }))?;
    } else {
        eprintln!("Error: {e}");
    }
    std::process::exit(1);
}

/// End the program if no daemon answers.
pub(crate) async fn need_daemon(method: &str, json: bool) {
    if IpcClient::new().is_daemon_running().await {
        return;
    }
    let said = format!(
        "'{method}' needs a running node, and {}",
        nobody_answers().await
    );
    if json {
        let error = serde_json::json!({ "error": "daemon_offline", "message": said });
        println!("{error:#}");
    } else {
        eprintln!("{said}");
    }
    std::process::exit(1);
}
