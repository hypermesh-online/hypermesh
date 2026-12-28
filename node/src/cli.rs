// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! CLI argument structs for the BlockMatrix node binary.

use clap::{Parser, Subcommand};

use blockmatrix::bootstrap::PrivacyMode;
use blockmatrix::light_client::LightMode;

#[path = "cli_actions.rs"]
mod cli_actions;
pub use cli_actions::{
    AssetAction, AssetControls, AssetPrivacy, AssetScope, ConfigCommand, DashboardAction,
    GatewayAction, MessageAction, PeerAction, ShareAction,
};

#[cfg(test)]
#[path = "tests/cli_bind.rs"]
mod cli_bind_tests;

/// The network a node belongs to unless told otherwise.
pub const DEFAULT_NETWORK_ID: &str = "trustnet-test";

#[derive(Parser, Debug)]
#[clap(name = "blockmatrix-node")]
#[clap(about = "BlockMatrix node with unified TrustChain bootstrap")]
#[clap(version)]
pub struct Cli {
    /// Enable debug logging
    #[clap(short, long)]
    pub debug: bool,

    /// Matrix X coordinate OVERRIDE (joined-network placement).
    ///
    /// Device-auth invariant: a node's cell is DERIVED from its device
    /// identity by default (`MatrixCoordinate::derive_cell`). These flags are
    /// a validated override for joining a specific network position — NOT a
    /// free self-declaration. Leave at 0 (the default) to use the derived
    /// cell; set all three non-default to override.
    #[clap(short = 'x', long, default_value = "0")]
    pub coord_x: i64,

    /// Matrix Y coordinate OVERRIDE (see `--coord-x`).
    #[clap(short = 'y', long, default_value = "0")]
    pub coord_y: i64,

    /// Matrix Z coordinate OVERRIDE (see `--coord-x`).
    #[clap(short = 'z', long, default_value = "0")]
    pub coord_z: i64,

    /// Require validated hardware authentication (device-auth invariant).
    ///
    /// When set: (1) the composed device fingerprint must draw on at least
    /// two independent hardware sources or startup fails closed, and (2) the
    /// continuity gate hard-fails startup if the live device fingerprint does
    /// not match the one recorded in the genesis block — this is what rejects
    /// a copied identity directory run on a different machine.
    ///
    /// The device fingerprint is ALWAYS captured and recorded at genesis
    /// regardless of this flag; only enforcement is gated.
    #[clap(long)]
    pub require_hardware_auth: bool,

    /// Initial privacy mode
    #[clap(short, long, default_value = "private")]
    pub privacy: PrivacyModeArg,

    /// Peers to keep a link to: [ipv6]:port, or <node id>@[ipv6]:port to accept
    /// only that node there
    #[clap(short = 'b', long)]
    pub bootstrap: Vec<String>,

    /// Join a network through its gateway, such as trust.hypermesh.online:8443
    #[clap(long, value_name = "HOST:PORT")]
    pub gateway: Option<String>,

    /// Trust this certificate (PEM), the gateway's own or its issuer's, instead
    /// of the public certificate authorities
    #[clap(long, value_name = "FILE", requires = "gateway")]
    pub gateway_cert: Option<std::path::PathBuf>,

    /// STOQ port
    #[clap(short = 's', long, default_value = "9292")]
    pub stoq_port: u16,

    /// Local IPv6 address for the STOQ listener (not an advertised peer address).
    #[clap(long, default_value = "::")]
    pub stoq_bind_address: std::net::Ipv6Addr,

    /// EXPERIMENTAL: load the kernel packet filter. It drops other nodes' connections for now.
    #[clap(long)]
    pub kernel_filter: bool,

    /// Run as a reflector (public peer that accepts and relays)
    #[clap(long)]
    pub reflector: bool,

    /// Network ID for multi-node sync (nodes with the same ID sync blocks)
    #[arg(long, default_value = DEFAULT_NETWORK_ID)]
    pub network_id: String,

    /// Data directory for blockchain persistence
    #[clap(long, default_value = "~/.blockmatrix")]
    pub data_dir: String,

    /// DNS name to register for this node at boot (e.g., "trust", "persist")
    #[clap(long, env = "HYPERMESH_NAME")]
    pub name: Option<String>,

    /// Phase K.1 — runtime mode selector.
    ///
    /// - `full` (default): full block hosting + shard storage + asset pipeline
    /// - `light`: header-only sync, no shard or pipeline state (~256MB RAM)
    /// - `thin`: reserved for K.2 — no local chain, remote daemon via SDK
    ///
    /// K.1 ships the flag and the `HeaderSyncManager` scaffolding. Full
    /// startup-path minimization (skipping `ShardStore`, `PipelineEngine`,
    /// Caesar, ngauge, etc.) is staged as K.1.5.
    #[clap(long, default_value = "full")]
    pub mode: LightModeArg,

    /// Output in JSON format
    #[clap(long, global = true)]
    pub json: bool,

    /// Path to config file
    #[clap(long, global = true)]
    pub config: Option<std::path::PathBuf>,

    #[clap(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Debug, Clone, Copy, clap::ValueEnum)]
pub enum PrivacyModeArg {
    Private,
    Anonymous,
    P2P,
    Public,
}

/// Phase K.1 — light-mode CLI selector.
#[derive(Debug, Clone, Copy, clap::ValueEnum)]
pub enum LightModeArg {
    /// Full block hosting + shard storage + asset pipeline (default).
    Full,
    /// Header-only sync, no shard hosting, no asset pipeline writes.
    Light,
    /// No local chain — connect to a remote daemon over capability-token SDK.
    /// Reserved for K.2.
    Thin,
}

impl From<LightModeArg> for LightMode {
    fn from(arg: LightModeArg) -> Self {
        match arg {
            LightModeArg::Full => LightMode::Full,
            LightModeArg::Light => LightMode::Light,
            LightModeArg::Thin => LightMode::ThinClient,
        }
    }
}

impl From<PrivacyModeArg> for PrivacyMode {
    fn from(arg: PrivacyModeArg) -> Self {
        match arg {
            PrivacyModeArg::Private => PrivacyMode::PRIVATE,
            PrivacyModeArg::Anonymous => PrivacyMode::ANONYMOUS,
            PrivacyModeArg::P2P => PrivacyMode::PRIVATE,
            PrivacyModeArg::Public => PrivacyMode::PUBLIC,
        }
    }
}

#[derive(Subcommand, Debug)]
pub enum Commands {
    /// Connect to the mesh (starts daemon if not running)
    Connect {
        /// Privacy mode for network participation
        #[clap(value_enum, default_value = "public")]
        privacy: PrivacyModeArg,
        /// Run in foreground (don't background)
        #[clap(long)]
        foreground: bool,
    },

    /// Disconnect from the mesh (stop daemon)
    Disconnect,

    /// Ping a remote HyperMesh node (STOQ handshake + RTT)
    Ping {
        /// Target address (IPv4, IPv6, or hostname with optional :port, default port 9292)
        target: String,
        /// Number of pings
        #[clap(short = 'c', long, default_value = "1")]
        count: u32,
    },

    /// [DEPRECATED] Use 'connect' instead
    #[clap(hide = true)]
    Start,

    /// Show node status
    Status,

    /// Transition to different privacy mode
    SetPrivacy {
        #[clap(value_enum)]
        mode: PrivacyModeArg,
    },

    /// Store a file as a distributed asset
    Store {
        /// Path to the file to store
        path: std::path::PathBuf,
        #[command(flatten)]
        controls: AssetControls,
    },

    /// Fetch a distributed asset
    Fetch {
        /// Asset ID to fetch
        asset_id: String,
        /// Output path (default: stdout)
        #[clap(short, long)]
        output: Option<std::path::PathBuf>,
    },

    /// Write, read and list assets
    Asset {
        #[clap(subcommand)]
        action: AssetAction,
    },

    /// Connect to peers and disconnect from them while the node runs
    Peer {
        #[clap(subcommand)]
        action: PeerAction,
    },

    /// DNS operations -- register, resolve, or list names
    Dns {
        #[clap(subcommand)]
        action: DnsAction,
    },

    /// Domain operations -- register, create sub-domains, invite peers
    Domain {
        #[clap(subcommand)]
        action: DomainAction,
    },

    /// Join a domain's network
    Join {
        /// Domain name (e.g., "home.persist.hypermesh")
        network: String,
        /// Invitation token (required for private domains)
        #[clap(long)]
        invite: Option<String>,
    },

    /// Manage configuration
    Config {
        #[clap(subcommand)]
        action: ConfigCommand,
    },

    /// Dashboard operations
    Dashboard {
        #[clap(subcommand)]
        action: DashboardAction,
    },

    /// Caesar EVP operations
    Caesar {
        #[clap(subcommand)]
        action: CaesarAction,
    },

    /// TrustChain CA operations
    Trustchain {
        #[clap(subcommand)]
        action: TrustchainAction,
    },

    /// Measurements of this node and its peers
    NGauge {
        #[clap(subcommand)]
        action: NGaugeAction,
    },

    /// Catalog registry operations
    Catalog {
        #[clap(subcommand)]
        action: CatalogAction,
    },

    /// Publish folders of files, and install those of other nodes
    Package {
        #[clap(subcommand)]
        action: crate::commands::packages::PackageAction,
    },

    /// Cross-scope asset transfer operations (Device <-> Network)
    Gateway {
        #[clap(subcommand)]
        action: GatewayAction,
    },

    /// Share an asset with a peer
    Share {
        #[clap(subcommand)]
        action: ShareAction,
    },

    /// Private messaging
    Message {
        #[clap(subcommand)]
        action: MessageAction,
    },

    /// Destroy all node data (blockchain, identity, shards, config)
    Destroy {
        /// Skip confirmation prompt
        #[clap(long)]
        chaotic: bool,
    },

    /// Phase J.1 — apply a foundation-published update.
    ///
    /// Validates that a release-feed entry exists for the requested
    /// version + channel and returns the upgrade plan (binary hash to
    /// expect, release-notes URL). Actual binary swap is gated behind
    /// foundation-pubkey opt-in and is deferred to a follow-up.
    Update {
        /// Release channel (stable, beta, nightly).
        #[clap(long, default_value = "stable")]
        channel: String,
        /// Specific version to apply. If omitted, uses the latest
        /// available entry on the channel.
        #[clap(long)]
        version: Option<String>,
    },
}

#[derive(Subcommand, Debug)]
pub enum DomainAction {
    /// Register a new top-level domain in this node's BlockMatrix index
    Register {
        /// Domain name (e.g., "hypermesh")
        name: String,
        /// Privacy mode for the domain network
        #[clap(long, value_enum, default_value = "private")]
        privacy: PrivacyModeArg,
    },
    /// Create a sub-domain under an existing domain
    Create {
        /// Sub-domain name (e.g., "home.hypermesh")
        name: String,
        /// Privacy mode for the sub-domain network
        #[clap(long, value_enum, default_value = "private")]
        privacy: PrivacyModeArg,
    },
    /// List all registered domains
    List,
    /// Show nodes in a domain's network
    Nodes {
        /// Domain name to query
        domain: String,
    },
    /// Create an invitation token for a domain
    Invite {
        /// Domain name to invite to
        domain: String,
        /// Target peer node ID (or "open" for any node)
        #[clap(long)]
        peer: String,
        /// Invitation validity in seconds
        #[clap(long, default_value = "3600")]
        ttl: u64,
    },
}

#[derive(Subcommand, Debug)]
pub enum DnsAction {
    /// Register a DNS name for this node (writes to local blockchain)
    Register {
        /// Domain name to register (e.g., "persist")
        name: String,
        /// IPv6 address to point to (default: this node's address)
        #[clap(short, long)]
        addr: Option<String>,
        /// The asset the name stands for: a certificate for it may carry the name
        #[clap(long)]
        asset: Option<String>,
    },
    /// Resolve a name: this node's, or one a connected node has for an asset
    Resolve {
        name: String,
        /// The only node whose word counts, if several have the name
        #[clap(long)]
        owner: Option<String>,
    },
    /// List all registered DNS names
    List,
}

#[derive(Subcommand, Debug)]
pub enum CaesarAction {
    /// Show wallet info
    Wallet,
    /// Show balance
    Balance,
    /// List recent transactions
    Transactions {
        /// Maximum number of transactions
        #[clap(long, default_value = "10")]
        limit: u32,
    },
    /// Show reward earnings
    Rewards,
    /// Route a payment packet
    Route {
        /// Destination node
        destination: String,
        /// Amount in gold grams
        amount: f64,
    },
    /// Show governor parameters
    Governor,
}

#[derive(Subcommand, Debug)]
pub enum TrustchainAction {
    /// List the certificates this node issued, and those it holds
    Certs,
    /// Get a certificate for an asset from its owner
    Issue {
        /// The asset's id
        asset: String,
        /// Node ID of the owner, if this node does not know it
        #[clap(long)]
        from: Option<String>,
        /// A name registered for the asset (repeatable)
        #[clap(long = "name")]
        names: Vec<String>,
        /// An address of this node (repeatable)
        #[clap(long = "address")]
        addresses: Vec<String>,
    },
    /// Ask the issuer of a certificate whether it stands, and check the answer
    Validate {
        /// Path to the certificate, in PEM form
        file: std::path::PathBuf,
    },
    /// Revoke a certificate this node issued
    Revoke {
        /// The certificate's serial number
        serial: String,
        /// Why, for whoever asks
        #[clap(long)]
        reason: Option<String>,
    },
    /// Read and check a node's certificate log
    Log {
        /// Node ID (default: this node)
        node: Option<String>,
    },
    /// List the names registered on this node
    Zones,
}

#[derive(Subcommand, Debug)]
pub enum NGaugeAction {
    /// How busy this node and its peers are, and what they keep for others
    Capacity,
    /// What passes this machine's network and the links to its peers
    Traffic,
}

#[derive(Subcommand, Debug)]
pub enum CatalogAction {
    /// List every type this node knows
    Browse,
    /// Find types by name
    Search {
        /// Part of a type's name
        query: String,
    },
    /// Show a type and its schema
    Info {
        /// Its name, name@<node id> for a peer's, or its hash
        name: String,
    },
    /// Publish a type, or a new version of one, under this node's name
    Publish {
        /// The type's name
        name: String,
        /// File with the JSON Schema that values of the type must fit
        #[clap(long, value_name = "FILE")]
        schema: std::path::PathBuf,
        /// Semantic version, higher than the last one published
        #[clap(long, default_value = "1.0.0")]
        version: String,
        /// What the type is for
        #[clap(long)]
        description: Option<String>,
        /// Hash of a type this one builds on (repeatable)
        #[clap(long = "depends-on", value_name = "HASH")]
        dependencies: Vec<String>,
    },
}
