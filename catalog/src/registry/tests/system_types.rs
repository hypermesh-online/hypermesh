// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;
use crate::registry::test_support::Node;
use serde_json::json;

const DEFINED: usize = 12;

#[tokio::test]
async fn a_new_chain_gets_every_defined_system_type_once() {
    let node = Node::new();
    let (registry, proof) = (node.registry().await, node.proof().await);
    let before = node.chain.get_height().await;
    let written = registry.install_system_types(&proof).await;
    assert_eq!(written.expect("test: install"), DEFINED);
    assert_eq!(node.chain.get_height().await, before + 1);
    let disk = json!({
        "total_bytes": 1, "storage_type": "Nvme", "read_speed_bps": 0, "write_speed_bps": 0
    });
    registry
        .check("Storage", &disk)
        .await
        .expect("test: a disk");
    assert!(registry.check("Cpu", &disk).await.is_err());

    // Neither another call nor a restart writes them again, and no peer sees them.
    for registry in [registry, node.registry().await] {
        let written = registry.install_system_types(&proof).await;
        assert_eq!(written.expect("test: install again"), 0);
    }
    let cpu = node.registry().await.find_type("Cpu").await;
    let cpu = cpu.expect("test: Cpu").content_hash;
    assert!(node.chain.presentable_chain(&cpu, &node.id).await.is_none());
}

#[tokio::test]
async fn a_changed_system_type_becomes_a_new_version() {
    let node = Node::new();
    let registry = node.registry().await;
    let older = node.draft("Cpu", "0.9.0", json!({"type": "object"})).await;
    let cpu = registry
        .register_type(older)
        .await
        .expect("test: older Cpu");
    let written = registry.install_system_types(&node.proof().await).await;
    assert_eq!(written.expect("test: install"), DEFINED);
    assert_eq!(registry.list_versions(&cpu.content_hash).await.len(), 2);
    let newest = registry.resolve("Cpu").await.expect("test: Cpu");
    assert_eq!(newest.version, SYSTEM_TYPES_VERSION);
}
