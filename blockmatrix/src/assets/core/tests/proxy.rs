// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;
use crate::test_utils::test_asset_id;
use crate::AssetType;

#[test]
fn test_proxy_address_creation() {
    let network_id = [1u8; 16];
    let node_id = [2u8; 8];
    let asset_port = 8080;

    let proxy_addr = ProxyAddress::new(network_id, node_id, asset_port);

    assert_eq!(proxy_addr.network_id, network_id);
    assert_eq!(proxy_addr.node_id, node_id);
    assert_eq!(proxy_addr.asset_port, asset_port);
    assert!(proxy_addr.verify_access_token());
}

#[test]
fn test_proxy_address_string_conversion() {
    let network_id = [0xaa; 16];
    let node_id = [0xbb; 8];
    let asset_port = 9000;

    let proxy_addr = ProxyAddress::new(network_id, node_id, asset_port);
    let addr_string = proxy_addr.to_string();

    assert!(addr_string.starts_with("hypermesh://"));
    assert!(addr_string.contains(&hex::encode(network_id)));
    assert!(addr_string.contains(&hex::encode(node_id)));
    assert!(addr_string.contains("9000"));
}

#[test]
fn test_proxy_address_parsing() {
    let original = ProxyAddress::new([0xcc; 16], [0xdd; 8], 8888);
    let addr_string = original.to_string();

    // Note: Parsing will create a new access token, so we only test structure
    let parsed = ProxyAddress::from_string(&addr_string).expect("test: expected success");

    assert_eq!(parsed.network_id, original.network_id);
    assert_eq!(parsed.node_id, original.node_id);
    assert_eq!(parsed.asset_port, original.asset_port);
}

#[tokio::test]
async fn test_proxy_resolver() {
    let resolver = ProxyAddressResolver::new();
    let asset_id = test_asset_id(AssetType::Cpu);
    let proxy_addr = ProxyAddress::new([0x01; 16], [0x02; 8], 8080);

    // Register mapping
    resolver
        .register_mapping(proxy_addr.clone(), asset_id.clone())
        .await;

    // Test resolution
    let resolved = resolver.resolve(&proxy_addr).await;
    assert_eq!(resolved, Some(asset_id.clone()));

    // Test reverse lookup
    let reverse_addr = resolver.get_proxy_address(&asset_id).await;
    assert_eq!(reverse_addr, Some(proxy_addr));
}

#[test]
fn test_proxy_address_relationships() {
    let addr1 = ProxyAddress::new([0x01; 16], [0x02; 8], 8080);
    let addr2 = ProxyAddress::new([0x01; 16], [0x02; 8], 8081); // Same node, different port
    let addr3 = ProxyAddress::new([0x01; 16], [0x03; 8], 8080); // Same network, different node

    assert!(addr1.same_network(&addr2));
    assert!(addr1.same_network(&addr3));
    assert!(addr1.same_node(&addr2));
    assert!(!addr1.same_node(&addr3));
}
