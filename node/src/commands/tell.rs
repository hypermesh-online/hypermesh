// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! What a person at the terminal is told while the node runs there. The log has the rest.

use std::io::Write;
use std::sync::Arc;
use std::time::Duration;

use blockmatrix::ipc::DaemonState;
use blockmatrix::network::NetworkManager;

const LOOK: Duration = Duration::from_secs(1);
/// Two nodes that can reach each other are linked long before.
const PATIENCE: u32 = 20;

/// Say that the node runs, and from then on whether others are linked to it.
pub(super) fn tell(state: &Arc<DaemonState>) {
    say(&format!("Your node is running. Its id: {}", state.node_id));
    match &state.network {
        Some(network) => {
            tokio::spawn(watch(network.clone(), state.network_id.clone()));
        }
        None => {
            say("It is alone: a private node calls nobody unless you name a peer or a gateway.")
        }
    }
    say("Ctrl-C stops it. Use another window for the commands, such as `hypermesh status`.");
}

async fn watch(network: Arc<NetworkManager>, name: String) {
    let (mut linked, mut waited) = (false, 0);
    loop {
        tokio::time::sleep(LOOK).await;
        let peers = network.linked_peers().await.len();
        waited = if peers == 0 { waited + 1 } else { 0 };
        if !linked && peers > 0 {
            say(&format!(
                "Connected to the network `{name}`: {peers} peer(s)."
            ));
            linked = true;
        } else if waited == PATIENCE {
            say("No peer is linked. The node keeps trying; `hypermesh --debug connect` says why.");
            linked = false;
        }
    }
}

/// Nobody has to be there to read it.
fn say(what: &str) {
    let _ = writeln!(std::io::stdout(), "{what}");
}
