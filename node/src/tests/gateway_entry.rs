// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;
use clap::Parser;

#[tokio::test]
async fn a_name_that_is_not_found_does_not_keep_a_node_that_joined_before() {
    let folder = tempfile::tempdir().expect("test: folder");
    // RFC 6761: nobody has this name.
    let gateway = "gateway.invalid:8443";
    let cli = || Cli::try_parse_from(["hypermesh", "--gateway", gateway]).expect("test: options");
    let joined = |cli: &Cli| cli.bootstrap.clone();

    let mut first = cli();
    assert!(enter(&mut first, folder.path()).await.is_err());

    let entry = GatewayEntry {
        network_id: "mesh".into(),
        node_id: "ab".repeat(32),
        stoq_endpoint: "node.invalid:9292".into(),
    };
    let address = "[2001:db8::7]:9292".parse().expect("test: address");
    let way = Way::of(&first, gateway.into(), folder.path().join(FILE));
    let way = way.expect("test: way");
    way.remember(&entry, address).expect("test: remembers");

    let mut again = cli();
    let entered = enter(&mut again, folder.path()).await;
    entered.expect("test: goes by what it knows");
    assert_eq!(joined(&again), [format!("{}@{address}", entry.node_id)]);
    assert_eq!(again.network_id, "mesh");
}
