// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Shared daemon state accessible to IPC handlers.

use crate::blockchain::node_chain::NodeBlockchain;
use crate::bootstrap::DnsResolver;
use crate::matrix::coordinate::MatrixCoordinate;
use crate::network::consumer_provider::ConsumerProviderManager;
use crate::network::shard_store::ShardStore;
use crate::network::shard_transport::StoqShardTransport;
use crate::network::swarm_provider::ShardLocationIndex;
use crate::network::NetworkManager;
use crate::persistence::PersistenceManager;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

/// Shared state accessible to IPC handlers when the daemon is running.
pub struct DaemonState {
    /// The node's local BlockMatrix storage and index instance.
    pub blockchain: Arc<NodeBlockchain>,
    /// Persistence layer for block storage.
    pub persistence: Arc<PersistenceManager>,
    /// Network manager (None if running in Private mode with no STOQ).
    pub network: Option<Arc<NetworkManager>>,
    /// Local shard store for serving and caching shards.
    pub shard_store: Arc<ShardStore>,
    /// STOQ shard transport for distributing shards to peers (None without network).
    pub shard_transport: Option<Arc<StoqShardTransport>>,
    /// This node's matrix coordinate.
    pub coordinate: MatrixCoordinate,
    /// Unique node identifier derived from the coordinate.
    pub node_id: String,
    /// The node's network label (the CLI `--network-id`). Converted to a
    /// canonical [`hypermesh_lib::NetworkId`] via `from_wire_str` wherever the
    /// daemon keys a network-scoped index (e.g. the shard-fetch live-mirror
    /// lookup), so IPC reads hit the same network the shard-announce handler and
    /// replication loops write under.
    pub network_id: String,
    /// On-disk data directory for this node.
    pub data_dir: PathBuf,
    /// How this node connects, and the privacy of assets that name none.
    pub privacy_mode: hypermesh_lib::PrivacyMode,
    /// Timestamp when the daemon started.
    pub started_at: Instant,
    /// Channel to signal daemon shutdown from IPC.
    pub shutdown_tx: tokio::sync::watch::Sender<bool>,
    /// Bootstrap DNS resolver for name resolution.
    pub dns_resolver: DnsResolver,
    /// Shard location index — same instance shared with PeerContext so
    /// TAG_SHARD_ANNOUNCE updates from peers and provider registrations from
    /// local fetches converge on a single canonical view.
    pub shard_location_index: Option<Arc<ShardLocationIndex>>,
    /// Consumer-becomes-provider manager (R12). When `Some`, IPC fetch handlers
    /// route fetched shards through `process_fetched_shards` and broadcast
    /// the resulting TAG_SHARD_ANNOUNCE payload to connected peers.
    pub consumer_provider_manager: Option<Arc<ConsumerProviderManager>>,
    /// NGauge swarm analytics bridge (None if feature disabled or not wired).
    #[cfg(feature = "intelligence")]
    pub ngauge_bridge: Option<Arc<crate::intelligence::ngauge_bridge::NGaugeBridge>>,
    /// Phase F.1: federation manager (CA-side trust + key shares).
    #[cfg(feature = "intelligence")]
    pub federation_manager: Option<Arc<trustchain::ca::FederationManager>>,
    /// Phase F.1: threshold-sign coordinator (drives federated CAs).
    #[cfg(feature = "intelligence")]
    pub threshold_coordinator: Option<Arc<trustchain::crypto::ThresholdSignCoordinator>>,
    /// Phase G.1: cross-network transfer coordinator.
    ///
    /// Alpha-default inert: when `None`, `gateway.initiate_transfer` IPC
    /// returns [`GatewayError::CoordinatorNotConfigured`]. Wired by the
    /// daemon at startup once federation gating + STOQ wire transport
    /// are opted-in.
    pub transfer_coordinator: Option<Arc<crate::gateway::TransferCoordinator>>,

    /// Phase I.1: cross-chain receipt validator. Always-on (pure read
    /// structure, no security risk). Populated by the
    /// `TransferCoordinator` when receipts are written, and rebuilt
    /// from the chain at daemon startup so persisted receipts survive
    /// restart. Queried by `chain.lookup_cross_receipt` IPC handler.
    pub receipt_validator: Arc<crate::assets::cross_chain::CrossChainReceiptValidator>,

    /// Phase H.1: foundation FALCON-1024 signing identity for issuing
    /// DNS reservation grants.
    ///
    /// Alpha-default inert: when `None`, `dns.foundation_grant` IPC
    /// returns "foundation root key not configured". Operators who
    /// run a foundation node opt-in via daemon config by populating
    /// this field at startup with the foundation root identity.
    ///
    /// The corresponding public key is `key.public_key` and is what
    /// `DnsRegistrar::set_foundation_pubkey` is configured with so
    /// that grants can be verified at registration time.
    pub foundation_signing_key: Option<Arc<trustchain::FalconIdentity>>,

    /// Phase H.1: DNS registrar holding the reserved-domain enforcement
    /// + foundation grant verification logic.
    ///
    /// When `None`, the unified `dns.*` handlers fall back to the legacy
    /// flat-resolver behaviour (no reserved-domain checks beyond what is
    /// in `dns/reserved.rs`). Wired by the daemon at startup so that
    /// `dns.register` and `dns.register_with_grant` route through this
    /// registrar.
    pub dns_registrar: Option<Arc<crate::dns::DnsRegistrar>>,

    /// Phase J.1: foundation release-feed subscriber — caches signed
    /// release entries (`release.feed/v1` catalog asset) per channel
    /// and surfaces "update available" via `system.check_update`.
    ///
    /// Alpha-default inert: even when this field is `Some`, the
    /// subscriber starts with no foundation pubkey so all `ingest`
    /// calls reject with `NotConfigured` until the operator opts in.
    /// `system.check_update` returns "no foundation pubkey configured"
    /// when the subscriber is `None`.
    pub release_feed_subscriber: Option<Arc<crate::release_feed::ReleaseFeedSubscriber>>,

    /// Phase K.1: capability-token issuer (FALCON-1024 signing) for
    /// `auth.create_session`.
    ///
    /// Alpha-default inert: when `None`, `auth.create_session` returns
    /// "auth not configured". Operators opt in by populating the field
    /// at daemon startup with the daemon's FALCON identity.
    pub capability_token_issuer: Option<Arc<crate::auth::CapabilityTokenIssuer>>,

    /// Phase K.1: in-memory revocation registry consulted by capability
    /// token validation. Always-present (empty by default) so revocations
    /// from `auth.revoke_session` take effect immediately.
    pub revocation_registry: Arc<crate::auth::RevocationRegistry>,

    /// Phase K.1: optional light-mode header sync manager. When the
    /// daemon was started with `--mode light` this is `Some` and the
    /// startup path skips full block hosting and shard pipeline. K.1
    /// alpha ships the type/wiring; the production minimization
    /// (skipping `ShardStore`/`PipelineEngine`/Caesar/ngauge etc.)
    /// is staged as K.1.5.
    pub light_sync_manager: Option<Arc<crate::light_client::HeaderSyncManager>>,

    /// Phase M.4.5b: optional catalog registry provider for typedef
    /// dependency resolution.
    ///
    /// Alpha-default inert: when `None`, the `catalog.dependencies` IPC
    /// handler returns `{"status":"beta","note":"catalog registry not
    /// wired"}` with empty arrays — never a fabricated graph. Operators
    /// opt in by wiring an adapter that bridges
    /// `catalog::registry::CatalogRegistry` into this trait object at
    /// daemon startup (wiring is M.4.5c — the catalog crate already
    /// depends on blockmatrix, so the adapter must live downstream of
    /// blockmatrix to avoid a dependency cycle).
    pub catalog_registry: Option<Arc<dyn crate::catalog::CatalogProvider>>,

    /// P3 (F5): shared inbox for received share invitations.
    ///
    /// This is the SAME `Arc` handed to the network `PeerContext`, so invites
    /// delivered over `TAG_SHARE_INVITE` land in the store that `share.inbox`
    /// reads and `share.accept` consumes.
    ///
    /// Alpha-default inert: when `None`, `share.inbox` returns an empty list
    /// and `share.accept` returns a "sharing inbox not configured" error.
    pub inbox_store: Option<Arc<crate::sharing::inbox::InboxStore>>,

    /// Direct messages, sent and received. The same store the network's
    /// [`PeerContext`](crate::network::PeerContext) delivers into. `None` when
    /// the node runs without a network.
    pub message_store: Option<Arc<crate::messaging::store::MessageStore>>,

    /// This node's certificate authority, and the certificates it holds. The
    /// same one the network's [`PeerContext`](crate::network::PeerContext) asks.
    pub certificates: Option<Arc<crate::certificates::CertificateDesk>>,

    /// Asks for money, pays, and knows the prices.
    pub payments: Option<Arc<crate::payments::PaymentDesk>>,
}

/// What every node has, with or without a network.
pub struct LocalParts {
    pub blockchain: Arc<NodeBlockchain>,
    pub persistence: Arc<PersistenceManager>,
    pub shard_store: Arc<ShardStore>,
    pub coordinate: MatrixCoordinate,
    pub node_id: String,
    pub network_id: String,
    pub data_dir: PathBuf,
    pub dns_resolver: DnsResolver,
}

impl DaemonState {
    /// A node nobody can reach: private, without peers, and without whatever has to be switched on.
    pub fn local(parts: LocalParts) -> Self {
        Self {
            blockchain: parts.blockchain,
            persistence: parts.persistence,
            network: None,
            shard_store: parts.shard_store,
            shard_transport: None,
            coordinate: parts.coordinate,
            node_id: parts.node_id,
            network_id: parts.network_id,
            data_dir: parts.data_dir,
            privacy_mode: hypermesh_lib::PrivacyMode::PRIVATE,
            started_at: Instant::now(),
            shutdown_tx: tokio::sync::watch::channel(false).0,
            dns_resolver: parts.dns_resolver,
            shard_location_index: None,
            consumer_provider_manager: None,
            #[cfg(feature = "intelligence")]
            ngauge_bridge: None,
            #[cfg(feature = "intelligence")]
            federation_manager: None,
            #[cfg(feature = "intelligence")]
            threshold_coordinator: None,
            transfer_coordinator: None,
            receipt_validator: Arc::new(
                crate::assets::cross_chain::CrossChainReceiptValidator::new(),
            ),
            foundation_signing_key: None,
            dns_registrar: None,
            release_feed_subscriber: None,
            capability_token_issuer: None,
            revocation_registry: Arc::new(crate::auth::RevocationRegistry::new()),
            light_sync_manager: None,
            catalog_registry: None,
            inbox_store: None,
            message_store: None,
            certificates: None,
            payments: None,
        }
    }

    /// This node's keys, and the asset keys wrapped for them.
    pub fn keys(&self) -> crate::sharing::key_custody::KeyCustody {
        crate::sharing::key_custody::KeyCustody::new(&self.data_dir, &self.node_id)
    }

    /// Hands out and fetches the keys of shared assets.
    pub fn key_desk(&self) -> crate::sharing::key_desk::KeyDesk {
        crate::sharing::key_desk::KeyDesk::new(&self.data_dir, &self.node_id)
    }

    /// Ask the owner of a shared asset for its key.
    pub async fn ask_owner(
        &self,
        request: crate::sharing::key_exchange::KeyRequest,
    ) -> anyhow::Result<crate::sharing::key_desk::Answer> {
        match &self.network {
            Some(network) => network.request_asset_key(&request).await,
            None => anyhow::bail!("this node is running without a network"),
        }
    }

    /// File what the owner of a shared asset says about it. Without that the asset can be read, but
    /// is not listed.
    pub async fn file_record(
        &self,
        owner: &str,
        asset_id: &str,
        record: Option<crate::blockchain::PresentedAssetChain>,
    ) {
        let (Some(network), Some(record)) = (&self.network, record) else {
            return;
        };
        if let Err(e) = network.file_record(owner, asset_id, record).await {
            tracing::warn!("The record of asset {asset_id} is not filed: {e:#}");
        }
    }

    /// The shard maps and shards this node stored or accepted.
    pub fn shard_files(&self) -> crate::sharing::shard_files::ShardFiles {
        crate::sharing::shard_files::ShardFiles::in_data_dir(&self.data_dir)
    }

    /// Invites that could not be delivered yet.
    pub fn waiting_invites(&self) -> crate::sharing::waiting::WaitingInvites {
        crate::sharing::waiting::WaitingInvites::in_data_dir(&self.data_dir)
    }

    /// Which nodes keep the shards of this node's assets.
    pub fn shard_holders(&self) -> crate::sharing::shard_holders::ShardHolders {
        crate::sharing::shard_holders::ShardHolders::in_data_dir(&self.data_dir)
    }
}
