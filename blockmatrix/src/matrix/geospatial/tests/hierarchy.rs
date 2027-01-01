// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;

#[test]
fn test_geographic_level_hierarchy() {
    assert_eq!(
        GeographicLevel::Country.parent_level(),
        Some(GeographicLevel::Continent)
    );
    assert_eq!(
        GeographicLevel::Country.child_level(),
        Some(GeographicLevel::Region)
    );
    assert_eq!(GeographicLevel::Global.parent_level(), None);
    assert_eq!(GeographicLevel::Local.child_level(), None);
}

#[test]
fn test_geographic_bounds() {
    let bounds = GeographicBounds::new(40.0, 50.0, -80.0, -70.0).expect("test: creation");

    // Point inside bounds
    let inside = GpsCoordinate::at_sea_level(45.0, -75.0).expect("test: expected success");
    assert!(bounds.contains(&inside));

    // Point outside bounds (latitude)
    let outside_lat = GpsCoordinate::at_sea_level(55.0, -75.0).expect("test: expected success");
    assert!(!bounds.contains(&outside_lat));

    // Point outside bounds (longitude)
    let outside_lon = GpsCoordinate::at_sea_level(45.0, -60.0).expect("test: expected success");
    assert!(!bounds.contains(&outside_lon));
}

#[test]
fn test_date_line_crossing() {
    // Bounds crossing the date line
    let bounds = GeographicBounds::new(-10.0, 10.0, 170.0, -170.0).expect("test: creation");

    // Point on west side of date line
    let west = GpsCoordinate::at_sea_level(0.0, 175.0).expect("test: expected success");
    assert!(bounds.contains(&west));

    // Point on east side of date line
    let east = GpsCoordinate::at_sea_level(0.0, -175.0).expect("test: expected success");
    assert!(bounds.contains(&east));

    // Point not in bounds
    let outside = GpsCoordinate::at_sea_level(0.0, 0.0).expect("test: expected success");
    assert!(!bounds.contains(&outside));
}

#[test]
fn test_bounds_center() {
    let bounds = GeographicBounds::new(40.0, 50.0, -80.0, -70.0).expect("test: creation");
    let center = bounds.center().expect("test: expected success");
    assert_eq!(center.latitude, 45.0);
    assert_eq!(center.longitude, -75.0);

    // Date line crossing
    let bounds2 = GeographicBounds::new(-10.0, 10.0, 170.0, -170.0).expect("test: creation");
    let center2 = bounds2.center().expect("test: expected success");
    assert_eq!(center2.latitude, 0.0);
    assert_eq!(center2.longitude, 180.0);
}

#[test]
fn test_zone_creation() {
    let bounds = GeographicBounds::new(40.0, 50.0, -80.0, -70.0).expect("test: creation");
    let mut zone = GeographicZone::new(
        "test_zone".to_string(),
        "Test Zone".to_string(),
        GeographicLevel::Region,
        bounds,
    );

    assert_eq!(zone.id, "test_zone");
    assert_eq!(zone.name, "Test Zone");
    assert_eq!(zone.level, GeographicLevel::Region);
    assert!(zone.parent_id.is_none());
    assert!(zone.child_ids.is_empty());

    // Test parent/child relationships
    zone.set_parent("parent".to_string());
    assert_eq!(zone.parent_id, Some("parent".to_string()));

    zone.add_child("child1".to_string());
    zone.add_child("child2".to_string());
    assert_eq!(zone.child_ids.len(), 2);
    assert!(zone.child_ids.contains("child1"));

    assert!(zone.remove_child("child1"));
    assert_eq!(zone.child_ids.len(), 1);
}

#[test]
fn test_hierarchy_management() {
    let mut hierarchy = GeographicHierarchy::new();

    // Add global zone
    let global = GeographicZone::new(
        "global".to_string(),
        "Global".to_string(),
        GeographicLevel::Global,
        GeographicBounds::new(-90.0, 90.0, -180.0, 180.0).expect("test: creation"),
    );
    hierarchy.add_zone(global).expect("test: insertion");

    // Add continent with parent
    let mut continent = GeographicZone::new(
        "continent1".to_string(),
        "Continent 1".to_string(),
        GeographicLevel::Continent,
        GeographicBounds::new(0.0, 50.0, -100.0, -50.0).expect("test: creation"),
    );
    continent.set_parent("global".to_string());
    hierarchy.add_zone(continent).expect("test: insertion");

    // Verify parent-child relationship
    let global_zone = hierarchy
        .get_zone("global")
        .expect("test: expected success");
    assert!(global_zone.child_ids.contains("continent1"));

    let continent_zone = hierarchy
        .get_zone("continent1")
        .expect("test: expected success");
    assert_eq!(continent_zone.parent_id, Some("global".to_string()));

    // Test zone removal
    let removed = hierarchy.remove_zone("continent1").expect("test: cleanup");
    assert_eq!(removed.id, "continent1");
    assert!(hierarchy.get_zone("continent1").is_none());
}

#[test]
fn test_find_zones_containing() {
    let hierarchy = GeographicHierarchy::with_defaults();

    // New York coordinates
    let nyc = GpsCoordinate::at_sea_level(40.7128, -74.0060).expect("test: expected success");
    let zones = hierarchy.find_zones_containing(&nyc);

    // Should be in global, north america, usa, and nyc
    assert!(zones.len() >= 4);

    let zone_names: Vec<&str> = zones.iter().map(|z| z.id.as_str()).collect();
    assert!(zone_names.contains(&"global"));
    assert!(zone_names.contains(&"north_america"));
    assert!(zone_names.contains(&"usa"));
    assert!(zone_names.contains(&"nyc"));
}

#[test]
fn test_find_zones_at_level() {
    let hierarchy = GeographicHierarchy::with_defaults();

    // Tokyo coordinates
    let tokyo = GpsCoordinate::at_sea_level(35.6762, 139.6503).expect("test: expected success");

    // Find country containing Tokyo
    let countries = hierarchy.find_zones_at_level(&tokyo, GeographicLevel::Country);
    assert_eq!(countries.len(), 1);
    assert_eq!(countries[0].id, "japan");

    // Find city
    let cities = hierarchy.find_zones_at_level(&tokyo, GeographicLevel::City);
    assert_eq!(cities.len(), 1);
    assert_eq!(cities[0].id, "tokyo");
}

#[test]
fn test_hierarchy_path() {
    let hierarchy = GeographicHierarchy::with_defaults();

    // London coordinates
    let london = GpsCoordinate::at_sea_level(51.5074, -0.1278).expect("test: expected success");
    let path = hierarchy.get_hierarchy_path(&london);

    assert!(path.len() >= 4); // global, europe, uk, london
    assert_eq!(path[0].level, GeographicLevel::Global);
    assert_eq!(path[1].level, GeographicLevel::Continent);
    assert_eq!(path[2].level, GeographicLevel::Country);
    assert_eq!(path[3].level, GeographicLevel::City);
}

#[test]
fn test_default_hierarchy_statistics() {
    let hierarchy = GeographicHierarchy::with_defaults();
    let stats = hierarchy.get_statistics();

    assert_eq!(stats[&GeographicLevel::Global], 1);
    assert!(stats[&GeographicLevel::Continent] >= 6);
    assert!(stats[&GeographicLevel::Country] >= 11);
    assert!(stats[&GeographicLevel::City] >= 7);

    // Total zones
    assert!(hierarchy.zone_count() >= 25);
}
