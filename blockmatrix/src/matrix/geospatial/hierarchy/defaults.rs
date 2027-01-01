// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! The continents, countries and cities a hierarchy starts with.

use super::{GeographicBounds, GeographicHierarchy, GeographicLevel, GeographicZone};

impl GeographicHierarchy {
    /// Populate with default geographic data
    pub(super) fn populate_defaults(&mut self) {
        // Add global zone - these bounds are always valid
        let global_bounds = match GeographicBounds::new(-90.0, 90.0, -180.0, 180.0) {
            Ok(bounds) => bounds,
            Err(_) => return, // Should never happen with valid coordinates
        };
        let global = GeographicZone::new(
            "global".to_string(),
            "Global".to_string(),
            GeographicLevel::Global,
            global_bounds,
        );
        if self.add_zone(global).is_err() {
            return; // If global fails, can't continue
        }

        // Add continents
        self.add_continent("north_america", "North America", 15.0, 72.0, -168.0, -52.0);
        self.add_continent("south_america", "South America", -56.0, 13.0, -82.0, -34.0);
        self.add_continent("europe", "Europe", 36.0, 71.0, -10.0, 40.0);
        self.add_continent("africa", "Africa", -35.0, 37.0, -17.0, 51.0);
        self.add_continent("asia", "Asia", 1.0, 77.0, 26.0, 180.0);
        self.add_continent("oceania", "Oceania", -47.0, -10.0, 112.0, 180.0);

        // Add major countries
        self.add_country(
            "usa",
            "United States",
            "north_america",
            24.5,
            49.4,
            -125.0,
            -66.9,
        );
        self.add_country(
            "canada",
            "Canada",
            "north_america",
            41.7,
            83.1,
            -141.0,
            -52.6,
        );
        self.add_country(
            "mexico",
            "Mexico",
            "north_america",
            14.5,
            32.7,
            -118.4,
            -86.7,
        );
        self.add_country(
            "brazil",
            "Brazil",
            "south_america",
            -33.8,
            5.3,
            -73.9,
            -34.8,
        );
        self.add_country("uk", "United Kingdom", "europe", 49.9, 60.8, -8.6, 1.8);
        self.add_country("germany", "Germany", "europe", 47.3, 55.0, 5.9, 15.0);
        self.add_country("france", "France", "europe", 41.3, 51.1, -5.1, 9.6);
        self.add_country("china", "China", "asia", 18.2, 53.6, 73.6, 134.8);
        self.add_country("japan", "Japan", "asia", 24.0, 46.0, 123.0, 146.0);
        self.add_country("india", "India", "asia", 8.1, 35.5, 68.2, 97.4);
        self.add_country(
            "australia",
            "Australia",
            "oceania",
            -43.6,
            -10.7,
            113.3,
            153.6,
        );

        // Add some major cities
        self.add_city(
            "nyc",
            "New York City",
            "usa",
            40.4774,
            40.9176,
            -74.2591,
            -73.7002,
        );
        self.add_city(
            "la",
            "Los Angeles",
            "usa",
            33.7037,
            34.3373,
            -118.6682,
            -117.9886,
        );
        self.add_city("london", "London", "uk", 51.2868, 51.6919, -0.5103, 0.3340);
        self.add_city("paris", "Paris", "france", 48.8156, 48.9022, 2.2241, 2.4699);
        self.add_city(
            "berlin", "Berlin", "germany", 52.3382, 52.6755, 13.0883, 13.7612,
        );
        self.add_city(
            "tokyo", "Tokyo", "japan", 35.5329, 35.8174, 139.5651, 139.9213,
        );
        self.add_city(
            "sydney",
            "Sydney",
            "australia",
            -34.0183,
            -33.5781,
            150.7108,
            151.3430,
        );
    }

    /// Helper to add continent
    pub(super) fn add_continent(
        &mut self,
        id: &str,
        name: &str,
        min_lat: f64,
        max_lat: f64,
        min_lon: f64,
        max_lon: f64,
    ) {
        let bounds = match GeographicBounds::new(min_lat, max_lat, min_lon, max_lon) {
            Ok(b) => b,
            Err(_) => return, // Skip invalid bounds
        };
        let mut zone = GeographicZone::new(
            id.to_string(),
            name.to_string(),
            GeographicLevel::Continent,
            bounds,
        );
        zone.set_parent("global".to_string());
        let _ = self.add_zone(zone); // Ignore errors in default population
    }

    /// Helper to add country
    pub(super) fn add_country(
        &mut self,
        id: &str,
        name: &str,
        continent: &str,
        min_lat: f64,
        max_lat: f64,
        min_lon: f64,
        max_lon: f64,
    ) {
        let bounds = match GeographicBounds::new(min_lat, max_lat, min_lon, max_lon) {
            Ok(b) => b,
            Err(_) => return, // Skip invalid bounds
        };
        let mut zone = GeographicZone::new(
            id.to_string(),
            name.to_string(),
            GeographicLevel::Country,
            bounds,
        );
        zone.set_parent(continent.to_string());
        let _ = self.add_zone(zone); // Ignore errors in default population
    }

    /// Helper to add city
    pub(super) fn add_city(
        &mut self,
        id: &str,
        name: &str,
        country: &str,
        min_lat: f64,
        max_lat: f64,
        min_lon: f64,
        max_lon: f64,
    ) {
        let bounds = match GeographicBounds::new(min_lat, max_lat, min_lon, max_lon) {
            Ok(b) => b,
            Err(_) => return, // Skip invalid bounds
        };
        let mut zone = GeographicZone::new(
            id.to_string(),
            name.to_string(),
            GeographicLevel::City,
            bounds,
        );
        zone.set_parent(country.to_string());
        let _ = self.add_zone(zone); // Ignore errors in default population
    }
}
