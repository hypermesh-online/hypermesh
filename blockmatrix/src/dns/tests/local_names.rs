// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;
use crate::matrix::coordinate::MatrixCoordinate;
use trustchain::proof_of_state::StateProofOps;

#[tokio::test]
async fn a_registered_name_resolves_now_and_after_a_restart() {
    let dir = tempfile::tempdir().expect("test: tempdir");
    let chain = NodeBlockchain::new(MatrixCoordinate::new(0, 0, 0).expect("test: coordinate"));
    let proof = StateProof::generate_from_network("node")
        .await
        .expect("test: proof");
    let addr: IpAddr = "fd00::7".parse().expect("test: address");

    let resolver = DnsResolver::default();
    let names = LocalNames::new(&resolver, dir.path(), "node");
    let before = chain.get_height().await;
    let registered = names.register(&chain, &proof, "printer", addr).await;
    registered.expect("test: register");
    assert_eq!(chain.get_height().await, before + 1);
    assert_eq!(resolver.resolve("printer").await, Some(addr));
    assert!(names.register(&chain, &proof, " ", addr).await.is_err());

    let restarted = DnsResolver::default();
    let names = LocalNames::new(&restarted, dir.path(), "node");
    assert_eq!(names.restore().await.expect("test: restore"), 1);
    assert_eq!(restarted.resolve("printer").await, Some(addr));
}
