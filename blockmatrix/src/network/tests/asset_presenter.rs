// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! A presenter and a peer over a real loopback STOQ connection.

use super::*;
use crate::assets::core::AssetRegistration;
use crate::blockchain::block::{BlockAssetEntry, StoragePointer};
use crate::bootstrap::PrivacyMode;
use crate::identity::FalconIdentity;
use crate::matrix::coordinate::MatrixCoordinate;
use crate::network::asset_chain_wire::decode_presented_asset_chain;
use crate::network::peer_auth::{register_authenticated_peer, AuthenticatedPeer};
use crate::network::MAX_PEER_MESSAGE_BYTES;
use std::net::Ipv6Addr;
use trustchain::proof_of_state::StateProof;

const ASSET: [u8; 32] = [7; 32];

async fn loopback() -> Arc<stoq::StoqTransport> {
    let config = stoq::TransportConfig {
        port: 0,
        bind_address: Ipv6Addr::LOCALHOST,
        enable_kernel_acceleration: false,
        ..stoq::TransportConfig::default()
    };
    let network = stoq::transport::NetworkType::Anonymous;
    let transport = stoq::StoqTransport::new_for_network(config, network).await;
    Arc::new(transport.expect("test: loopback STOQ binds"))
}

fn coordinate() -> MatrixCoordinate {
    MatrixCoordinate::new(0, 0, 0).expect("test: coordinate")
}

/// Write `ASSET` on `chain`, or its next version.
async fn write(chain: &NodeBlockchain, node_id: &str) {
    let mut proof = StateProof::new_for_testing();
    proof.stake_proof.stake_holder_id = node_id.to_string();
    let storage = StoragePointer::Sharded {
        shard_hashes: vec![[9; 32]],
        placements: vec![],
    };
    let registration = AssetRegistration::genesis(coordinate());
    let entry = BlockAssetEntry::new_bound(ASSET, &proof, storage, registration);
    chain.add_block(vec![entry]).await.expect("test: add");
}

/// A presenter for a node that has stored one asset.
async fn presenter() -> AssetPresenter {
    let identity = Arc::new(FalconIdentity::generate());
    let chain = NodeBlockchain::new(coordinate()).with_signer(identity.clone());
    write(&chain, &identity.node_id).await;

    let signer: Arc<dyn hypermesh_lib::NodeSigner> = identity.clone();
    let proofs = Arc::new(crate::proof_of_state::BlockMatrixProofProvider::new(
        identity.node_id.clone(),
        signer.clone(),
    ));
    let network = NetworkManager::new(
        coordinate(),
        loopback().await,
        PrivacyMode::PRIVATE,
        vec![],
        signer,
        proofs,
        "net".to_string(),
    );
    let network = Arc::new(network.await.expect("test: manager"));
    AssetPresenter::new(Arc::new(chain), network, Presents::Own)
}

/// Link `presenter` to a peer called "peer" and return the peer's end.
async fn link(presenter: &AssetPresenter, network_id: &str) -> Arc<stoq::Connection> {
    let peer = loopback().await;
    let port = peer.local_addr().expect("test: address").port();
    let endpoint = stoq::Endpoint::new(Ipv6Addr::LOCALHOST, port);
    let dialled = presenter.network.transport.connect(&endpoint);
    let (ours, theirs) = tokio::join!(dialled, peer.accept());
    let ours = ours.expect("test: dial");
    let row = AuthenticatedPeer {
        node_id: "peer".into(),
        connection_id: ours.id(),
        pubkey: vec![1],
        coordinate: (0, 0, 0),
        network_id: hypermesh_lib::NetworkId::from_wire_str(network_id),
        authenticated_at: std::time::Instant::now(),
        proof_bytes: vec![1],
        kyber_pubkey: None,
    };
    assert!(register_authenticated_peer(&presenter.network.authenticated_peers, row).await);
    let node = NetworkNode {
        coordinate: coordinate(),
        address: endpoint.to_socket_addr(),
        node_id: "peer".into(),
        privacy_mode: PrivacyMode::PRIVATE,
        connection: Some(ours),
        load: None,
    };
    let mut nodes = presenter.network.nodes.write().await;
    nodes.insert("peer".into(), node);
    let theirs = theirs.expect("test: accept");
    // The transport must outlive its connection.
    tokio::spawn(async move {
        std::future::pending::<()>().await;
        drop(peer);
    });
    theirs
}

/// Take one presentation and file it in `chain`, or hang up without an answer.
async fn take(connection: &stoq::Connection, chain: Option<&NodeBlockchain>) -> [u8; 32] {
    let mut stream = connection.accept_stream().await.expect("test: stream");
    let received = stream.receive_limited(MAX_PEER_MESSAGE_BYTES).await;
    let presented = decode_presented_asset_chain(&received.expect("test: message"));
    let presented = presented.expect("test: decodes");
    let asset = presented.asset_hash;
    if let Some(chain) = chain {
        let outcome = chain.accept_asset_chain(presented).await;
        let outcome = outcome.map(drop).map_err(|e| anyhow::anyhow!("{e}"));
        Receipt::reply(outcome, &mut stream, "presenter").await;
    }
    asset
}

/// Whether nothing is presented on `connection` during a whole round.
async fn quiet(presenter: &mut AssetPresenter, connection: &stoq::Connection) -> bool {
    presenter.round().await;
    let next = connection.accept_stream();
    timeout(Duration::from_millis(200), next).await.is_err()
}

#[tokio::test]
async fn a_chain_is_presented_until_answered_and_again_after_a_reconnect() {
    let mut presenter = presenter().await;
    let theirs = NodeBlockchain::new(coordinate());

    let first = link(&presenter, "net").await;
    // No answer: the peer may never have judged it.
    let ((), asset) = tokio::join!(presenter.round(), take(&first, None));
    assert_eq!(asset, ASSET);
    let ((), asset) = tokio::join!(presenter.round(), take(&first, Some(&theirs)));
    assert_eq!(asset, ASSET);
    assert_eq!(theirs.received_asset_hashes().await, vec![ASSET]);
    assert!(quiet(&mut presenter, &first).await);

    let second = link(&presenter, "net").await;
    let ((), asset) = tokio::join!(presenter.round(), take(&second, Some(&theirs)));
    assert_eq!(asset, ASSET);
    assert!(quiet(&mut presenter, &second).await);
}

#[tokio::test]
async fn a_peer_of_another_network_is_shown_nothing() {
    let mut presenter = presenter().await;
    let connection = link(&presenter, "another").await;
    assert!(quiet(&mut presenter, &connection).await);
}

#[tokio::test]
async fn a_version_written_during_a_round_waits_for_the_next() {
    let mut presenter = presenter().await;
    let connection = link(&presenter, "net").await;
    let (peer, ours) = presenter.network.linked_peers().await.remove(0);
    let theirs = NodeBlockchain::new(coordinate());
    let heads = presenter.blockchain.asset_heads(Presents::Own).await;
    let us = presenter.network.get_node_id();
    write(&presenter.blockchain, &us).await;

    let mut shown = Shown::default();
    let sending = presenter.show(&peer, &ours, &heads, &mut shown);
    tokio::join!(sending, take(&connection, Some(&theirs)));
    assert_eq!(theirs.asset_lineage(&ASSET).await.entries.len(), 1);

    tokio::join!(presenter.round(), take(&connection, Some(&theirs)));
    assert_eq!(theirs.asset_lineage(&ASSET).await.entries.len(), 2);
}
