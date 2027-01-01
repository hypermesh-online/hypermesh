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
    let registered = names.register(&chain, &proof, "printer", addr, None).await;
    registered.expect("test: register");
    assert_eq!(chain.get_height().await, before + 1);
    assert_eq!(resolver.resolve("printer").await, Some(addr));
    let asset = "a5".repeat(32);
    for (name, asset) in [(" ", None), ("kiosk", Some("a5")), ("nike", Some(&asset))] {
        let refused = names.register(&chain, &proof, name, addr, asset).await;
        assert!(refused.is_err());
    }
    let registered = names.register(&chain, &proof, "kiosk", addr, Some(&asset));
    registered.await.expect("test: register for an asset");
    let file = NameFile::of_node(dir.path(), "node");
    assert_eq!(file.of_asset(&asset).expect("test: names"), ["kiosk"]);

    let restarted = DnsResolver::default();
    let names = LocalNames::new(&restarted, dir.path(), "node");
    assert_eq!(names.restore().await.expect("test: restore"), 2);
    assert_eq!(restarted.resolve("printer").await, Some(addr));

    // What earlier versions wrote.
    std::fs::write(&file.0, r#"{"old": "fd00::8"}"#).expect("test: write");
    assert_eq!(names.restore().await.expect("test: restore"), 1);
    let old = "fd00::8".parse().ok();
    assert_eq!(restarted.resolve("old").await, old);
}
