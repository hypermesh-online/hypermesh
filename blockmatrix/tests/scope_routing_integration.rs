// Copyright (c) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Cross-scope routes go through a gateway; routes within a scope do not.

use blockmatrix::assets::proxy::scope_routing::{ScopeAwareRouter, ScopeRoutingConfig};
use blockmatrix::matrix::coordinate::MatrixCoordinate;
use hypermesh_lib::BlockchainScope;

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn coord(x: i64, y: i64, z: i64) -> MatrixCoordinate {
    MatrixCoordinate::new(x, y, z).expect("test: valid coordinate")
}

/// Build a ScopeAwareRouter pre-loaded with a Device<->Network gateway.
fn scope_router_with_gateway(gw_id: &str, gw_pos: MatrixCoordinate) -> ScopeAwareRouter {
    let mut router = ScopeAwareRouter::new(ScopeRoutingConfig::default());
    router.register_gateway_node(
        gw_id,
        gw_pos,
        vec![BlockchainScope::Device, BlockchainScope::Network],
    );
    router
}

// ===========================================================================
// 1. Proxy same/cross-scope resolution (2 tests)
// ===========================================================================

/// Cross-scope route via ScopeAwareRouter uses a registered gateway node.
#[test]
fn proxy_cross_scope_route_uses_gateway() {
    let gw_pos = coord(50, 50, 0);
    let source = coord(0, 0, 0);

    let mut scope_router = scope_router_with_gateway("gw-1", gw_pos);
    let scope_route = scope_router
        .resolve_route(
            "asset-x",
            BlockchainScope::Device,
            BlockchainScope::Network,
            &source,
        )
        .expect("test: proxy cross-scope route");

    assert_eq!(scope_route.gateway_node.as_deref(), Some("gw-1"));
    assert!(scope_route.requires_encryption);
    assert_eq!(scope_route.path.len(), 2); // source + gateway
    assert_eq!(
        scope_route.path.last().copied(),
        Some(gw_pos),
        "test: proxy path ends at the gateway position"
    );
}

/// Same-scope routing needs no gateway and no encryption.
#[test]
fn proxy_same_scope_direct_path() {
    let source = coord(10, 10, 0);

    let mut scope_router = ScopeAwareRouter::new(ScopeRoutingConfig::default());
    let proxy_route = scope_router
        .resolve_route(
            "local-asset",
            BlockchainScope::Device,
            BlockchainScope::Device,
            &source,
        )
        .expect("test: proxy same-scope");

    assert!(proxy_route.gateway_node.is_none());
    assert!(!proxy_route.requires_encryption);
}
