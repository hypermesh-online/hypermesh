// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;
use crate::matrix::coordinate::MatrixCoordinate;

const PEER: &str = "peer";

fn load(lendable_bytes: u64) -> LoadSnapshot {
    LoadSnapshot {
        cpu: Some(0.5),
        memory: None,
        kept_bytes: 10,
        lendable_bytes,
        uptime_secs: 60,
    }
}

fn report_of(node: &str, load: LoadSnapshot) -> Vec<u8> {
    let frame = MetricsFrame {
        source_node: peer_shard_id(node),
        timestamp_us: 0,
        privacy_mode: PrivacyMode::PRIVATE,
        payload: MetricsPayload::Load(load),
        sequence: 0,
    };
    frame.encode().expect("test: encode")
}

fn peers() -> NetworkNodes {
    let peer = NetworkNode {
        coordinate: MatrixCoordinate::new(1, 1, 1).expect("test: coordinate"),
        address: "[::1]:9292".parse().expect("test: address"),
        node_id: PEER.into(),
        privacy_mode: PrivacyMode::PRIVATE,
        connection: None,
        load: None,
    };
    NetworkNodes::new(
        [(PEER.to_string(), peer)]
            .into_iter()
            .collect::<std::collections::HashMap<_, _>>()
            .into(),
    )
}

#[tokio::test]
async fn a_peer_speaks_for_itself_only() {
    let nodes = peers();
    let heard = || async {
        nodes.read().await[PEER]
            .load
            .clone()
            .map(|heard| heard.load)
    };

    hear(&report_of("somebody else", load(7)), PEER, &nodes).await;
    assert_eq!(heard().await, None);
    hear(b"nonsense", PEER, &nodes).await;
    hear(&vec![b' '; LARGEST_REPORT + 1], PEER, &nodes).await;
    assert_eq!(heard().await, None);

    hear(&report_of(PEER, load(7)), PEER, &nodes).await;
    assert_eq!(heard().await, Some(load(7)));
    let boast = LoadSnapshot {
        cpu: Some(1e300),
        ..load(8)
    };
    hear(&report_of(PEER, boast), PEER, &nodes).await;
    let got = heard().await.expect("test: heard");
    assert_eq!((got.cpu, got.lendable_bytes), (Some(1.0), 8));

    // One that has gone meanwhile is not brought back.
    hear(&report_of("gone", load(7)), "gone", &nodes).await;
    assert_eq!(nodes.read().await.len(), 1);
}

#[tokio::test]
async fn what_was_said_long_ago_counts_no_more() {
    let mut peer = peers().read().await[PEER].clone();
    assert!(!peer.says_it_is_full(100), "it has said nothing");
    let at = Instant::now();
    peer.load = Some(HeardLoad { load: load(99), at });
    assert!(peer.says_it_is_full(100) && !peer.says_it_is_full(99));
    let Some(at) = at.checked_sub(OUTDATED) else {
        return; // This machine has not been up for long enough.
    };
    peer.load = Some(HeardLoad { load: load(99), at });
    assert!(peer.current_load().is_none() && !peer.says_it_is_full(100));
}
