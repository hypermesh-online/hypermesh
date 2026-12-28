// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;
use crate::matrix::geospatial::converter::ScaleResolution;

#[test]
fn test_topology_node() {
    let mut node = TopologyNode::new(
        "node1".to_string(),
        MatrixCoordinate::new(10, 20, 0).expect("test: valid coordinate"),
    );

    // Set GPS
    let gps = GpsCoordinate::at_sea_level(40.7, -74.0).expect("test: expected success");
    node.set_gps(gps);
    assert!(node.gps_coord.is_some());

    // Add peers
    node.add_peer("peer1".to_string());
    node.add_peer("peer2".to_string());
    assert_eq!(node.peer_count(), 2);

    // Remove peer
    assert!(node.remove_peer("peer1"));
    assert_eq!(node.peer_count(), 1);
}

#[test]
fn test_topology_management() {
    let converter = GpsConverter::new(ScaleResolution::Standard);
    let mut topology = NetworkTopology::new(converter);

    // Add nodes
    let node1 = TopologyNode::new(
        "node1".to_string(),
        MatrixCoordinate::new(0, 0, 0).expect("test: valid coordinate"),
    );
    let node2 = TopologyNode::new(
        "node2".to_string(),
        MatrixCoordinate::new(10, 0, 0).expect("test: valid coordinate"),
    );

    topology.add_node(node1).expect("test: insertion");
    topology.add_node(node2).expect("test: insertion");

    // Add edge
    let edge = TopologyEdge::new("node1".to_string(), "node2".to_string(), 1.0);
    topology.add_edge(edge).expect("test: insertion");

    // Verify connectivity
    let n1 = topology.get_node("node1").expect("test: expected success");
    assert!(n1.peers.contains("node2"));

    let n2 = topology.get_node("node2").expect("test: expected success");
    assert!(n2.peers.contains("node1"));
}

#[test]
fn test_duplicate_prevention() {
    let mut topology = NetworkTopology::default();

    let node1 = TopologyNode::new(
        "node1".to_string(),
        MatrixCoordinate::new(0, 0, 0).expect("test: valid coordinate"),
    );
    topology.add_node(node1).expect("test: insertion");

    // Duplicate ID
    let node2 = TopologyNode::new(
        "node1".to_string(),
        MatrixCoordinate::new(10, 0, 0).expect("test: valid coordinate"),
    );
    assert!(topology.add_node(node2).is_err());

    // Duplicate coordinate
    let node3 = TopologyNode::new(
        "node3".to_string(),
        MatrixCoordinate::new(0, 0, 0).expect("test: valid coordinate"),
    );
    assert!(topology.add_node(node3).is_err());
}

#[test]
fn test_zone_indexing() {
    let mut topology = NetworkTopology::default();

    // Add nodes to zones
    for i in 0..3 {
        let mut node = TopologyNode::new(
            format!("node{i}"),
            MatrixCoordinate::new(i * 10, 0, 0).expect("test: valid coordinate"),
        );
        node.zone_id = Some("zone_a".to_string());
        topology.add_node(node).expect("test: insertion");
    }

    let zone_nodes = topology.find_nodes_in_zone("zone_a");
    assert_eq!(zone_nodes.len(), 3);
}

#[test]
fn test_radius_search() {
    let mut topology = NetworkTopology::default();

    // Add nodes at various distances
    for i in 0..5 {
        let node = TopologyNode::new(
            format!("node{i}"),
            MatrixCoordinate::new(i * 10, 0, 0).expect("test: valid coordinate"),
        );
        topology.add_node(node).expect("test: insertion");
    }

    let center = MatrixCoordinate::origin();
    let nearby = topology.find_nodes_in_radius(&center, 25.0);

    // Should find nodes at 0, 10, 20 (within radius 25)
    assert_eq!(nearby.len(), 3);
}

#[test]
fn test_gps_nearest_search() {
    let converter = GpsConverter::new(ScaleResolution::Standard);
    let mut topology = NetworkTopology::new(converter.clone());

    // Add nodes with GPS coordinates
    let gps_coords = [
        GpsCoordinate::at_sea_level(40.7, -74.0).expect("test: expected success"), // NYC
        GpsCoordinate::at_sea_level(34.0, -118.2).expect("test: expected success"), // LA
        GpsCoordinate::at_sea_level(41.9, -87.6).expect("test: expected success"), // Chicago
    ];

    for (i, gps) in gps_coords.iter().enumerate() {
        let matrix = converter
            .gps_to_matrix(gps)
            .expect("test: expected success");
        let mut node = TopologyNode::new(format!("node{i}"), matrix);
        node.set_gps(*gps);
        topology.add_node(node).expect("test: insertion");
    }

    // Find nearest to Boston
    let boston = GpsCoordinate::at_sea_level(42.3, -71.0).expect("test: expected success");
    let nearest = topology.find_nearest_to_gps(&boston, 2);

    assert_eq!(nearest.len(), 2);
    // NYC should be closest
    assert_eq!(nearest[0].id, "node0");
}

#[test]
fn test_connected_components() {
    let mut topology = NetworkTopology::default();

    // Create two separate components
    // Component 1: nodes 0-2
    for i in 0..3 {
        let node = TopologyNode::new(
            format!("node{i}"),
            MatrixCoordinate::new(i * 10, 0, 0).expect("test: valid coordinate"),
        );
        topology.add_node(node).expect("test: insertion");
    }
    topology
        .add_edge(TopologyEdge::new(
            "node0".to_string(),
            "node1".to_string(),
            1.0,
        ))
        .expect("test: expected success");
    topology
        .add_edge(TopologyEdge::new(
            "node1".to_string(),
            "node2".to_string(),
            1.0,
        ))
        .expect("test: expected success");

    // Component 2: nodes 3-4
    for i in 3..5 {
        let node = TopologyNode::new(
            format!("node{i}"),
            MatrixCoordinate::new(i * 10, 0, 0).expect("test: valid coordinate"),
        );
        topology.add_node(node).expect("test: insertion");
    }
    topology
        .add_edge(TopologyEdge::new(
            "node3".to_string(),
            "node4".to_string(),
            1.0,
        ))
        .expect("test: expected success");

    let mut components = topology.find_connected_components();
    assert_eq!(components.len(), 2);
    // Sort by size descending since HashMap iteration order is non-deterministic
    components.sort_by_key(|a| std::cmp::Reverse(a.len()));
    assert_eq!(components[0].len(), 3);
    assert_eq!(components[1].len(), 2);
}

#[test]
fn test_network_diameter() {
    let mut topology = NetworkTopology::default();

    // Create a linear chain: 0-1-2-3
    for i in 0..4 {
        let node = TopologyNode::new(
            format!("node{i}"),
            MatrixCoordinate::new(i * 10, 0, 0).expect("test: valid coordinate"),
        );
        topology.add_node(node).expect("test: insertion");
    }

    for i in 0..3 {
        topology
            .add_edge(TopologyEdge::new(
                format!("node{i}"),
                format!("node{}", i + 1),
                1.0,
            ))
            .expect("test: expected success");
    }

    let diameter = topology.calculate_diameter();
    assert_eq!(diameter, Some(3)); // Maximum distance is 3 (from node0 to node3)
}

#[test]
fn test_node_removal() {
    let mut topology = NetworkTopology::default();

    // Add connected nodes
    for i in 0..3 {
        let node = TopologyNode::new(
            format!("node{i}"),
            MatrixCoordinate::new(i * 10, 0, 0).expect("test: valid coordinate"),
        );
        topology.add_node(node).expect("test: insertion");
    }

    topology
        .add_edge(TopologyEdge::new(
            "node0".to_string(),
            "node1".to_string(),
            1.0,
        ))
        .expect("test: expected success");
    topology
        .add_edge(TopologyEdge::new(
            "node1".to_string(),
            "node2".to_string(),
            1.0,
        ))
        .expect("test: expected success");

    // Remove middle node
    let removed = topology.remove_node("node1");
    assert!(removed.is_some());

    // Check that edges are removed
    assert_eq!(topology.edges.len(), 0);

    // Check that peer lists are updated
    let node0 = topology.get_node("node0").expect("test: expected success");
    assert!(!node0.peers.contains("node1"));
}

#[test]
fn test_statistics() {
    let mut topology = NetworkTopology::default();

    // Add some nodes and edges
    for i in 0..5 {
        let node = TopologyNode::new(
            format!("node{i}"),
            MatrixCoordinate::new(i * 10, 0, 0).expect("test: valid coordinate"),
        );
        topology.add_node(node).expect("test: insertion");
    }

    // Connect first 3 nodes
    topology
        .add_edge(TopologyEdge::new(
            "node0".to_string(),
            "node1".to_string(),
            1.0,
        ))
        .expect("test: expected success");
    topology
        .add_edge(TopologyEdge::new(
            "node1".to_string(),
            "node2".to_string(),
            1.0,
        ))
        .expect("test: expected success");

    let stats = topology.get_statistics();
    assert_eq!(stats[&"total_nodes"], 5);
    assert_eq!(stats[&"total_edges"], 2);
    assert_eq!(stats[&"connected_nodes"], 3);
    assert_eq!(stats[&"isolated_nodes"], 2);
}
