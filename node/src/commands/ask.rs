// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Asking the node: the daemon if one runs, or else the node in its folder.

use std::sync::Arc;

use anyhow::Result;
use serde_json::Value;

use blockmatrix::ipc::{self, IpcClient, RequestHandler, RpcRequest};

use super::print_json;
use crate::cli::Cli;
use crate::local_node::{daemon_answers, LocalNode};

/// Ask the daemon, and print what it answers.
pub(crate) async fn service_ipc_call(method: &str, params: Value, json: bool) -> Result<()> {
    let client = IpcClient::new();
    if !client.is_daemon_running().await {
        no_daemon(method, json);
    }
    answer(method, client.call_ok(method, params).await, json)
}

/// Ask the daemon, or the node itself when no daemon runs. Only for what a node can do alone.
pub(crate) async fn ask_node(method: &str, params: Value, cli: &Cli) -> Result<()> {
    if daemon_answers(cli).await? {
        return service_ipc_call(method, params, cli.json).await;
    }
    let node = LocalNode::open(cli).await?;
    let mut handler = RequestHandler::new();
    ipc::register_all(&mut handler, Arc::new(node.state(cli)?));
    let response = handler.dispatch(RpcRequest::new(method, params)).await;
    let answered = match response.error {
        Some(e) => Err(anyhow::anyhow!("{}", e.message)),
        None => Ok(response.result.unwrap_or_default()),
    };
    answer(method, answered, cli.json)
}

fn answer(method: &str, answered: Result<Value>, json: bool) -> Result<()> {
    let e = match answered {
        Ok(answer) => return print_json(&answer),
        Err(e) => e,
    };
    if json {
        print_json(&serde_json::json!({
            "error": "service_error",
            "method": method,
            "message": format!("{e}"),
        }))?;
    } else {
        eprintln!("Error calling {method}: {e}");
    }
    std::process::exit(1);
}

fn no_daemon(method: &str, json: bool) -> ! {
    let client = IpcClient::new();
    let socket = client.socket_path().display();
    if json {
        let error = serde_json::json!({
            "error": "daemon_offline",
            "message": format!("'{method}' requires a running daemon, and none answers at {socket}"),
            "hint": "Start with: hypermesh connect public",
        });
        println!("{error:#}");
    } else {
        eprintln!(
            "'{method}' requires a running daemon, and none answers at {socket}.\n\
             Start one with `hypermesh connect public`, or set HYPERMESH_SOCK to the socket of \
             the one that runs."
        );
    }
    std::process::exit(1);
}
