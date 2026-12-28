// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Asset, peer, config, dashboard, gateway, sharing, and message CLI actions.

use clap::{Args, Subcommand, ValueEnum};
use serde::Serialize;

/// The two choices made for every asset, independent of each other.
#[derive(Args, Debug, Serialize)]
pub struct AssetControls {
    /// Who can read it [default: as the node runs]
    #[arg(long, value_enum)]
    pub privacy: Option<AssetPrivacy>,
    /// Who learns of it [default: network]
    #[arg(long, value_enum)]
    pub scope: Option<AssetScope>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AssetPrivacy {
    /// Encrypted; others need the key, which `share send` gives them
    Private,
    /// In the clear; whoever learns of it can read it
    Public,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AssetScope {
    /// Connected peers learn of it and hold its shards
    Network,
    /// It stays on this device
    Device,
}

#[derive(Subcommand, Debug)]
pub enum AssetAction {
    /// Write an asset: a value of a type from the catalog
    Write {
        /// The type: its name, or name@<node id> for one of another node
        #[arg(value_name = "TYPE")]
        type_name: String,
        /// JSON file with the value, or - for standard input
        payload: std::path::PathBuf,
        #[command(flatten)]
        controls: AssetControls,
    },
    /// Read an asset's value and hold it to its type
    Read {
        /// Asset ID
        asset_id: String,
    },
    /// List the assets this node has or has learned of
    List,
    /// Show what the chain records about an asset
    Info {
        /// Asset ID, or part of it
        asset_id: String,
    },
}

#[derive(Subcommand, Debug)]
pub enum PeerAction {
    /// List the connected peers, and those kept disconnected
    List,
    /// Connect the running node to a peer and keep the link
    Connect {
        /// Address and port, such as [fd00::1]:9292
        address: String,
        /// Accept only this node there
        #[arg(long)]
        node_id: Option<String>,
    },
    /// Disconnect from a peer and stay disconnected, also after a restart,
    /// until `peer connect`
    Disconnect {
        /// Node ID of the peer
        node_id: String,
    },
}

#[derive(Subcommand, Debug)]
pub enum ConfigCommand {
    /// Show current configuration
    Show,
    /// Get a config value by dotted key path
    Get {
        /// Dotted key path (e.g. "network.stoq_port")
        key: String,
    },
    /// Set a config value
    Set {
        /// Dotted key path (e.g. "network.stoq_port")
        key: String,
        /// Value to set (parsed as JSON if possible, otherwise string)
        value: String,
    },
    /// Initialize default config file
    Init,
}

#[derive(Subcommand, Debug)]
pub enum DashboardAction {
    /// Deploy a dashboard from a directory containing dashboard.toml
    Deploy {
        /// Path to directory containing dashboard.toml
        path: std::path::PathBuf,
    },
    /// List registered dashboards
    List,
    /// Show dashboard info
    Info {
        /// Dashboard name
        name: String,
    },
    /// Initialize a new dashboard project (scaffold)
    Init {
        /// Project name (default: my-dashboard)
        name: Option<String>,
    },
}

#[derive(Subcommand, Debug)]
pub enum GatewayAction {
    /// Transfer an asset between blockchain scopes (Device <-> Network)
    Transfer {
        /// Asset ID to transfer
        asset_id: String,
        /// Source scope (device or network)
        #[arg(long, default_value = "device")]
        from: String,
        /// Target scope (device or network)
        #[arg(long, default_value = "network")]
        to: String,
    },
    /// Get the status of a transfer by ID
    Status {
        /// Transfer ID (e.g., "gw-tx-1")
        transfer_id: String,
    },
    /// List all transfers
    List,
}

#[derive(Subcommand, Debug)]
pub enum ShareAction {
    /// Send a share invite for an asset to a peer
    Send {
        /// Asset ID to share
        asset_id: String,
        /// Recipient node ID
        #[arg(long)]
        with: String,
        /// How long the recipient may use the key before it must ask again:
        /// a number and s, m, h or d. Assets stored in the clear have no key.
        #[arg(long, default_value = "24h", value_parser = seconds)]
        valid_for: u64,
    },
    /// Stop giving a peer the key to an asset. The key it holds now works
    /// until it expires.
    Revoke {
        /// Asset ID that was shared
        asset_id: String,
        /// Node ID it was shared with
        #[arg(long)]
        with: String,
    },
    /// List received share invites
    Inbox {
        /// Maximum number of invites to show
        #[arg(long, default_value = "50")]
        limit: u64,
    },
    /// Accept a received share invite
    Accept {
        /// Invite ID to accept
        invite_id: String,
    },
    /// Reject a received share invite
    Reject {
        /// Invite ID to reject
        invite_id: String,
    },
    /// Show this node's public keys (FALCON + Kyber)
    Pubkey,
    /// Look up a peer's public key by node ID
    PeerPubkey {
        /// Peer node ID
        node_id: String,
    },
}

#[derive(Subcommand, Debug)]
pub enum MessageAction {
    /// Send a message to a peer
    Send {
        /// Recipient name or node ID
        #[arg(long)]
        to: String,
        /// Message body
        body: String,
        /// Content type
        #[arg(long, default_value = "text/plain")]
        content_type: String,
        /// Reply to message ID
        #[arg(long)]
        reply_to: Option<String>,
    },
    /// List received messages
    Inbox {
        /// Maximum number of messages to show
        #[arg(long, default_value = "20")]
        limit: usize,
    },
    /// Message history with a peer
    History {
        /// Peer name or node ID
        peer: String,
        /// Maximum number of messages to show
        #[arg(long, default_value = "50")]
        limit: usize,
    },
    /// Read a specific message
    Read {
        /// Message ID
        message_id: String,
    },
}

/// Read a duration such as `90s`, `30m`, `24h` or `7d` as seconds.
fn seconds(text: &str) -> Result<u64, String> {
    let units = [("s", 1), ("m", 60), ("h", 3_600), ("d", 86_400)];
    units
        .iter()
        .find_map(|(unit, factor)| {
            let count: u64 = text.strip_suffix(unit)?.parse().ok()?;
            count.checked_mul(*factor).filter(|total| *total > 0)
        })
        .ok_or_else(|| "expected a number above 0 followed by s, m, h or d".to_string())
}
