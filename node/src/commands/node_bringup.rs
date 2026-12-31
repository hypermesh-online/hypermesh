// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Node network bring-up: initialize STOQ transport + identity, wire the
//! block-sync / gossip / shard infrastructure and the peer message loops,
//! then hand the intelligence-driven replication/placement loops off to
//! [`crate::network::replication_service`]. Extracted verbatim from the
//! `connect` command (P8) so the connect handler stays thin wiring.

use anyhow::Result;
use tracing::{info, warn};

use blockmatrix::blockchain::present::Presents;
use blockmatrix::bootstrap::{NodeBootstrap, PrivacyMode};
use blockmatrix::matrix::coordinate::MatrixCoordinate;
use blockmatrix::network::asset_presenter::AssetPresenter;
use blockmatrix::network::in_hand::InHand;
use blockmatrix::network::keeping::ShardKeeper;
use blockmatrix::network::load::LoadReporter;
use blockmatrix::network::passing_on::PassingOn;
use blockmatrix::network::received_files::ReceivedChainFiles;
use blockmatrix::network::shard_store::ShardStore;
use blockmatrix::network::shard_transport::StoqShardTransport;
use blockmatrix::network::NetworkManager;
use blockmatrix::sharing::waiting::WaitingInvites;

use super::node_transport::{
    bootstrap_nodes, create_network, create_transport, initialize_block_sync,
    node_kernel_acceleration_allowed, Acceleration, BlockSyncSetup, PeerCore, ShardBase,
    ShardServices,
};
#[cfg(test)]
use super::node_transport::{stoq_listener_config, uses_physical_interface};
use crate::cli::Cli;

use super::background::spawn_ca_discovery_loop;
use super::background::{spawn_gossip_loop, spawn_peer_report_loop, spawn_peer_upkeep, PeerUpkeep};

/// Result bundle returned from `start_network`.
pub(crate) struct NetworkStartResult {
    pub(crate) network: std::sync::Arc<NetworkManager>,
    pub(crate) shard_transport: std::sync::Arc<StoqShardTransport>,
    /// Shared shard location index — same instance used by PeerContext and
    /// the IPC daemon, so TAG_SHARD_ANNOUNCE updates and local provider
    /// registrations converge.
    pub(crate) shard_location_index:
        std::sync::Arc<blockmatrix::network::swarm_provider::ShardLocationIndex>,
    /// Consumer-becomes-provider manager (R12) wired to the shared
    /// `shard_location_index`. Used by IPC fetch handlers to register the
    /// local node as a provider after a network fetch and to broadcast
    /// TAG_SHARD_ANNOUNCE to peers.
    pub(crate) consumer_provider_manager:
        std::sync::Arc<blockmatrix::network::consumer_provider::ConsumerProviderManager>,
    pub(crate) swarm_demand_tracker: std::sync::Arc<blockmatrix::network::SwarmDemandTracker>,
    pub(crate) ngauge_analytics: std::sync::Arc<std::sync::Mutex<ngauge::SwarmAnalytics>>,
}

/// What the network is started with.
pub(crate) struct NetworkStartInput<'a> {
    pub(crate) cli: &'a Cli,
    pub(crate) coord: MatrixCoordinate,
    pub(crate) nid: &'a str,
    pub(crate) data_dir: &'a std::path::Path,
    pub(crate) bootstrap: &'a NodeBootstrap,
    pub(crate) privacy_mode: PrivacyMode,
    pub(crate) has_bootstrap_peers: bool,
    pub(crate) shard_store: std::sync::Arc<ShardStore>,
    pub(crate) share_inbox_store: std::sync::Arc<blockmatrix::sharing::inbox::InboxStore>,
    pub(crate) message_store: std::sync::Arc<blockmatrix::messaging::store::MessageStore>,
    pub(crate) certificates: Option<std::sync::Arc<blockmatrix::certificates::CertificateDesk>>,
    pub(crate) payments: Option<std::sync::Arc<blockmatrix::payments::PaymentDesk>>,
    /// `None` until a node can opt into a federation: certificates are signed by the node alone.
    pub(crate) federation_manager: Option<std::sync::Arc<trustchain::ca::FederationManager>>,
}

struct BaseNetwork {
    shard_base: ShardBase,
    manager: NetworkManager,
    blocks: BlockSyncSetup,
}

async fn prepare_base(input: &NetworkStartInput<'_>) -> Result<BaseNetwork> {
    let transport = create_transport(input.cli, input.privacy_mode).await?;
    let bootstrap_nodes = bootstrap_nodes(input.cli);
    let manager = create_network(
        input.cli,
        input.coord,
        input.data_dir,
        input.privacy_mode,
        transport.clone(),
        bootstrap_nodes,
    )
    .await?;
    let peers = manager.connected_nodes();
    let shard_base = ShardBase::new(input.shard_store.clone(), &transport, peers.clone()).await;
    let blocks = initialize_block_sync(
        input.coord,
        input.bootstrap,
        &input.cli.network_id,
        input.privacy_mode,
        input.has_bootstrap_peers || input.cli.reflector,
        peers,
    )
    .await;
    Ok(BaseNetwork {
        shard_base,
        manager,
        blocks,
    })
}

/// Initialize STOQ transport, network manager, and all background loops.
pub(crate) async fn start_network(input: NetworkStartInput<'_>) -> Result<NetworkStartResult> {
    let BaseNetwork {
        shard_base,
        manager,
        blocks,
    } = prepare_base(&input).await?;
    let core = PeerCore::new(
        input.cli,
        input.coord,
        input.nid,
        input.privacy_mode,
        manager.connected_routes(),
    );
    let shards = shard_base.with_provider(input.nid, &input.cli.network_id);
    let acceleration = Acceleration::new(node_kernel_acceleration_allowed(input.cli));
    let network = std::sync::Arc::new(manager);
    let ctx = make_peer_context(&input, &network, &blocks, &shards, &core, &acceleration).await;
    start_services(
        &input,
        &network,
        &ctx,
        &blocks,
        &shards,
        &core,
        &acceleration,
    )
    .await?;
    Ok(network_result(network, shards, core, acceleration))
}

async fn make_peer_context(
    input: &NetworkStartInput<'_>,
    manager: &std::sync::Arc<NetworkManager>,
    blocks: &BlockSyncSetup,
    shards: &ShardServices,
    core: &PeerCore,
    acceleration: &Acceleration,
) -> std::sync::Arc<blockmatrix::network::PeerContext> {
    // Loaded before any peer is let in, which may present the same chains.
    let received = input.data_dir.join(input.nid).join("received");
    let received_files = ReceivedChainFiles::new(received);
    received_files.load(&input.bootstrap.blockchain()).await;
    PeerContextBuild {
        cli: input.cli,
        coord: input.coord,
        nid: input.nid,
        data_dir: input.data_dir,
        bootstrap: input.bootstrap,
        has_bootstrap_peers: input.has_bootstrap_peers,
        inbox: input.share_inbox_store.clone(),
        messages: input.message_store.clone(),
        certificates: input.certificates.clone(),
        payments: input.payments.clone(),
        received_files,
        manager,
        blocks,
        shards,
        core,
        acceleration,
    }
    .build()
}

async fn start_services(
    input: &NetworkStartInput<'_>,
    network: &std::sync::Arc<NetworkManager>,
    ctx: &std::sync::Arc<blockmatrix::network::PeerContext>,
    blocks: &BlockSyncSetup,
    shards: &ShardServices,
    core: &PeerCore,
    acceleration: &Acceleration,
) -> Result<()> {
    activate_peer_links(input.cli, network, ctx).await?;
    crate::gateway_entry::stay_in_touch(input.cli, input.data_dir, network.clone())?;
    spawn_base_loops(input.cli, network, blocks, shards, core, ctx).await;
    spawn_asset_presenter(input, network, ctx);
    spawn_shard_keeper(input, network, shards, ctx)?;
    tokio::spawn(WaitingInvites::in_data_dir(input.data_dir).run(network.clone()));
    if let Some(desk) = &input.payments {
        tokio::spawn(desk.clone().run_errands(network.clone()));
    }
    if let Some(ref fed) = input.federation_manager {
        spawn_ca_discovery_loop(network.clone(), fed.clone());
    }
    spawn_replication(
        input.privacy_mode,
        network,
        blocks,
        shards,
        core,
        acceleration,
        ctx,
    );
    Ok(())
}

fn network_result(
    network: std::sync::Arc<NetworkManager>,
    shards: ShardServices,
    core: PeerCore,
    acceleration: Acceleration,
) -> NetworkStartResult {
    NetworkStartResult {
        network,
        shard_transport: shards.transport,
        shard_location_index: shards.location_index,
        consumer_provider_manager: shards.consumer_provider,
        swarm_demand_tracker: core.demand_tracker,
        ngauge_analytics: acceleration.analytics,
    }
}

struct PeerContextBuild<'a> {
    cli: &'a Cli,
    coord: MatrixCoordinate,
    nid: &'a str,
    data_dir: &'a std::path::Path,
    bootstrap: &'a NodeBootstrap,
    has_bootstrap_peers: bool,
    inbox: std::sync::Arc<blockmatrix::sharing::inbox::InboxStore>,
    messages: std::sync::Arc<blockmatrix::messaging::store::MessageStore>,
    certificates: Option<std::sync::Arc<blockmatrix::certificates::CertificateDesk>>,
    payments: Option<std::sync::Arc<blockmatrix::payments::PaymentDesk>>,
    received_files: ReceivedChainFiles,
    manager: &'a std::sync::Arc<NetworkManager>,
    blocks: &'a BlockSyncSetup,
    shards: &'a ShardServices,
    core: &'a PeerCore,
    acceleration: &'a Acceleration,
}

impl PeerContextBuild<'_> {
    fn build(self) -> std::sync::Arc<blockmatrix::network::PeerContext> {
        std::sync::Arc::new(blockmatrix::network::PeerContext {
            blockchain: self.bootstrap.blockchain().clone(),
            received_files: self.received_files,
            shard_store: self.shards.store.clone(),
            outgoing: InHand::for_largest(12),
            incoming: [InHand::of(48, 1024 * 1024), InHand::for_largest(8)],
            passing_on: self
                .cli
                .reflector
                .then(|| PassingOn::new(self.manager.clone(), self.bootstrap.blockchain().clone())),
            sync_manager: self.blocks.sync_manager.clone(),
            reflector_pool: self.blocks.reflector_pool.clone(),
            block_propagator: self.blocks.block_propagator.clone(),
            our_coordinate: self.coord,
            node_id: self.nid.to_string(),
            network_id: self.cli.network_id.clone(),
            blockchain_scope: if self.has_bootstrap_peers || self.cli.reflector {
                hypermesh_lib::BlockchainScope::Network
            } else {
                hypermesh_lib::BlockchainScope::Device
            },
            spatial_bucket_assigner: None,
            connected_routes: self.core.connected_coords.clone(),
            connected_nodes: self.manager.connected_nodes(),
            authenticated_peers: self.manager.authenticated_peers(),
            gossip_protocol: Some(self.core.gossip.clone()),
            swarm_demand_tracker: self.core.demand_tracker.clone(),
            shard_location_index: Some(self.shards.location_index.clone()),
            inbox_store: Some(self.inbox),
            key_desk: std::sync::Arc::new(blockmatrix::sharing::key_desk::KeyDesk::new(
                self.data_dir,
                self.nid,
            )),
            message_store: Some(self.messages),
            certificates: self.certificates,
            payments: self.payments,
            transfer_coordinator: None,
            ebpf: self.acceleration.ebpf.clone(),
        })
    }
}

/// Accept peers, then dial the configured ones in the background, so that two
/// nodes that list each other can start together and an unreachable peer
/// never holds up the node.
async fn activate_peer_links(
    cli: &Cli,
    network: &std::sync::Arc<NetworkManager>,
    ctx: &std::sync::Arc<blockmatrix::network::PeerContext>,
) -> Result<()> {
    let network_accept = network.clone();
    let ctx_accept = ctx.clone();
    tokio::spawn(async move {
        if let Err(e) = network_accept.accept_connections(Some(ctx_accept)).await {
            warn!("Connection acceptor error: {}", e);
        }
    });
    network.maintain_bootstrap_links(Some(ctx.clone())).await;
    network.start_discovery().await?;
    if cli.reflector {
        info!("Reflector mode: broadcasting matrix position");
        network.broadcast_matrix_position().await?;
    }
    info!(
        "Network initialized, accepting connections on port {}",
        cli.stoq_port
    );
    Ok(())
}

async fn spawn_base_loops(
    cli: &Cli,
    network: &std::sync::Arc<NetworkManager>,
    blocks: &BlockSyncSetup,
    shards: &ShardServices,
    core: &PeerCore,
    ctx: &std::sync::Arc<blockmatrix::network::PeerContext>,
) {
    spawn_peer_report_loop(network.clone());
    spawn_peer_upkeep(PeerUpkeep {
        reflector_pool: blocks.reflector_pool.clone(),
        blockchain: ctx.blockchain.clone(),
        load: LoadReporter::new(network.clone(), shards.store.clone()).await,
        network: network.clone(),
        peer_coords: core.connected_coords.clone(),
        network_id: ctx.network_id.clone(),
        is_reflector: cli.reflector,
    });
    spawn_gossip_loop(core.gossip.clone(), network.clone(), ctx.our_coordinate).await;
}

/// Sync assets with peers. A reflector also passes on what it receives.
fn spawn_asset_presenter(
    input: &NetworkStartInput<'_>,
    network: &std::sync::Arc<NetworkManager>,
    ctx: &std::sync::Arc<blockmatrix::network::PeerContext>,
) {
    let presents = if input.cli.reflector {
        Presents::OwnAndReceived
    } else {
        Presents::Own
    };
    let presenter = AssetPresenter::new(ctx.blockchain.clone(), network.clone(), presents);
    tokio::spawn(presenter.run());
}

/// See to it that peers keep the shards of this node's assets.
fn spawn_shard_keeper(
    input: &NetworkStartInput<'_>,
    network: &std::sync::Arc<NetworkManager>,
    shards: &ShardServices,
    ctx: &std::sync::Arc<blockmatrix::network::PeerContext>,
) -> Result<()> {
    let gone_after = crate::config::load_config(input.cli)?.network.gone_after;
    let keeper = ShardKeeper::new(
        network.clone(),
        shards.transport.clone(),
        shards.store.clone(),
        ctx.blockchain.clone(),
        input.data_dir,
        gone_after.into(),
    );
    tokio::spawn(keeper.run());
    Ok(())
}

fn spawn_replication(
    privacy_mode: PrivacyMode,
    network: &std::sync::Arc<NetworkManager>,
    blocks: &BlockSyncSetup,
    shards: &ShardServices,
    core: &PeerCore,
    acceleration: &Acceleration,
    ctx: &std::sync::Arc<blockmatrix::network::PeerContext>,
) {
    blockmatrix::network::replication_service::ReplicationService {
        coord: ctx.our_coordinate,
        node_id: ctx.node_id.clone(),
        privacy_mode,
        swarm_demand_tracker: core.demand_tracker.clone(),
        ngauge_analytics: acceleration.analytics.clone(),
        network: network.clone(),
        sync_manager: blocks.sync_manager.clone(),
        shard_location_index: shards.location_index.clone(),
        shard_transport: shards.transport.clone(),
        blockchain: ctx.blockchain.clone(),
        shard_store: shards.store.clone(),
        consumer_provider: shards.consumer_provider.clone(),
    }
    .spawn();
}

#[cfg(test)]
#[path = "../tests/transport_config.rs"]
mod listener_config_tests;
