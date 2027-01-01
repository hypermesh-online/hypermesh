// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Geographic hierarchy and zone management
//!
//! Provides hierarchical geographic zones (country/region/city)
//! for organizing nodes by real-world locations.

use crate::matrix::geospatial::converter::{GpsCoordinate, GpsError};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

mod defaults;

/// Geographic hierarchy levels
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord)]
pub enum GeographicLevel {
    /// Global level (entire world)
    Global,
    /// Continental level (e.g., North America, Europe)
    Continent,
    /// Country level (e.g., United States, Germany)
    Country,
    /// Region/State level (e.g., California, Bavaria)
    Region,
    /// City level (e.g., San Francisco, Munich)
    City,
    /// Local level (neighborhood, district)
    Local,
}

impl GeographicLevel {
    /// Get the parent level (one level up in hierarchy)
    pub fn parent_level(&self) -> Option<GeographicLevel> {
        match self {
            GeographicLevel::Global => None,
            GeographicLevel::Continent => Some(GeographicLevel::Global),
            GeographicLevel::Country => Some(GeographicLevel::Continent),
            GeographicLevel::Region => Some(GeographicLevel::Country),
            GeographicLevel::City => Some(GeographicLevel::Region),
            GeographicLevel::Local => Some(GeographicLevel::City),
        }
    }

    /// Get the child level (one level down in hierarchy)
    pub fn child_level(&self) -> Option<GeographicLevel> {
        match self {
            GeographicLevel::Global => Some(GeographicLevel::Continent),
            GeographicLevel::Continent => Some(GeographicLevel::Country),
            GeographicLevel::Country => Some(GeographicLevel::Region),
            GeographicLevel::Region => Some(GeographicLevel::City),
            GeographicLevel::City => Some(GeographicLevel::Local),
            GeographicLevel::Local => None,
        }
    }
}

/// Geographic bounds as a GPS rectangle
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GeographicBounds {
    /// Minimum latitude (southern boundary)
    pub min_latitude: f64,
    /// Maximum latitude (northern boundary)
    pub max_latitude: f64,
    /// Minimum longitude (western boundary)
    pub min_longitude: f64,
    /// Maximum longitude (eastern boundary)
    pub max_longitude: f64,
}

impl GeographicBounds {
    /// Create new bounds
    pub fn new(min_lat: f64, max_lat: f64, min_lon: f64, max_lon: f64) -> Result<Self, GpsError> {
        if min_lat > max_lat {
            return Err(GpsError::InvalidLatitude(min_lat));
        }
        if min_lon > max_lon && !Self::crosses_date_line(min_lon, max_lon) {
            return Err(GpsError::InvalidLongitude(min_lon));
        }

        Ok(Self {
            min_latitude: min_lat,
            max_latitude: max_lat,
            min_longitude: min_lon,
            max_longitude: max_lon,
        })
    }

    /// Check if bounds cross the International Date Line
    fn crosses_date_line(min_lon: f64, max_lon: f64) -> bool {
        min_lon > max_lon // e.g., min=170, max=-170
    }

    /// Check if a GPS coordinate is within these bounds
    pub fn contains(&self, coord: &GpsCoordinate) -> bool {
        // Latitude check is straightforward
        if coord.latitude < self.min_latitude || coord.latitude > self.max_latitude {
            return false;
        }

        // Longitude check handles date line crossing
        if Self::crosses_date_line(self.min_longitude, self.max_longitude) {
            // Bounds cross date line: longitude must be >= min OR <= max
            coord.longitude >= self.min_longitude || coord.longitude <= self.max_longitude
        } else {
            // Normal bounds: longitude must be between min and max
            coord.longitude >= self.min_longitude && coord.longitude <= self.max_longitude
        }
    }

    /// Get the center point of these bounds
    ///
    /// # Errors
    ///
    /// Returns `GpsError` if calculated center coordinates are invalid.
    pub fn center(&self) -> Result<GpsCoordinate, GpsError> {
        let lat = (self.min_latitude + self.max_latitude) / 2.0;

        // Handle date line crossing for longitude
        let lon = if Self::crosses_date_line(self.min_longitude, self.max_longitude) {
            // Average across date line
            let adjusted_max = self.max_longitude + 360.0;
            let avg = (self.min_longitude + adjusted_max) / 2.0;
            if avg > 180.0 {
                avg - 360.0
            } else {
                avg
            }
        } else {
            (self.min_longitude + self.max_longitude) / 2.0
        };

        GpsCoordinate::at_sea_level(lat, lon)
    }
}

/// A geographic zone with hierarchy information
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeographicZone {
    /// Unique identifier for this zone
    pub id: String,
    /// Human-readable name
    pub name: String,
    /// Hierarchy level
    pub level: GeographicLevel,
    /// GPS bounds of this zone
    pub bounds: GeographicBounds,
    /// Parent zone ID (None for global)
    pub parent_id: Option<String>,
    /// Child zone IDs
    pub child_ids: HashSet<String>,
    /// Additional metadata (e.g., population, timezone)
    pub metadata: HashMap<String, String>,
}

impl GeographicZone {
    /// Create a new geographic zone
    pub fn new(id: String, name: String, level: GeographicLevel, bounds: GeographicBounds) -> Self {
        Self {
            id,
            name,
            level,
            bounds,
            parent_id: None,
            child_ids: HashSet::new(),
            metadata: HashMap::new(),
        }
    }

    /// Check if a GPS coordinate is within this zone
    pub fn contains(&self, coord: &GpsCoordinate) -> bool {
        self.bounds.contains(coord)
    }

    /// Add a child zone
    pub fn add_child(&mut self, child_id: String) {
        self.child_ids.insert(child_id);
    }

    /// Remove a child zone
    pub fn remove_child(&mut self, child_id: &str) -> bool {
        self.child_ids.remove(child_id)
    }

    /// Set parent zone
    pub fn set_parent(&mut self, parent_id: String) {
        self.parent_id = Some(parent_id);
    }
}

/// Geographic hierarchy manager
#[derive(Debug, Default)]
pub struct GeographicHierarchy {
    /// All zones indexed by ID
    zones: HashMap<String, GeographicZone>,
    /// Index zones by level for efficient queries
    zones_by_level: HashMap<GeographicLevel, HashSet<String>>,
}

impl GeographicHierarchy {
    /// Create a new empty hierarchy
    pub fn new() -> Self {
        Self::default()
    }

    /// Initialize with pre-populated data
    pub fn with_defaults() -> Self {
        let mut hierarchy = Self::new();
        hierarchy.populate_defaults();
        hierarchy
    }

    /// Add a zone to the hierarchy
    pub fn add_zone(&mut self, zone: GeographicZone) -> Result<(), String> {
        let zone_id = zone.id.clone();
        let level = zone.level;

        // Validate parent exists if specified
        if let Some(parent_id) = &zone.parent_id {
            if !self.zones.contains_key(parent_id) {
                return Err(format!("Parent zone '{parent_id}' not found"));
            }
        }

        // Add to main index
        self.zones.insert(zone_id.clone(), zone);

        // Add to level index
        self.zones_by_level
            .entry(level)
            .or_default()
            .insert(zone_id.clone());

        // Update parent's child list
        if let Some(parent_id) = self.zones[&zone_id].parent_id.clone() {
            if let Some(parent) = self.zones.get_mut(&parent_id) {
                parent.add_child(zone_id);
            }
        }

        Ok(())
    }

    /// Remove a zone from the hierarchy
    pub fn remove_zone(&mut self, zone_id: &str) -> Result<GeographicZone, String> {
        let zone = self
            .zones
            .remove(zone_id)
            .ok_or_else(|| format!("Zone '{zone_id}' not found"))?;

        // Remove from level index
        if let Some(level_zones) = self.zones_by_level.get_mut(&zone.level) {
            level_zones.remove(zone_id);
        }

        // Remove from parent's child list
        if let Some(parent_id) = &zone.parent_id {
            if let Some(parent) = self.zones.get_mut(parent_id) {
                parent.remove_child(zone_id);
            }
        }

        // Orphan all children (set their parent to None)
        for child_id in &zone.child_ids {
            if let Some(child) = self.zones.get_mut(child_id) {
                child.parent_id = None;
            }
        }

        Ok(zone)
    }

    /// Get a zone by ID
    pub fn get_zone(&self, zone_id: &str) -> Option<&GeographicZone> {
        self.zones.get(zone_id)
    }

    /// Get mutable zone by ID
    pub fn get_zone_mut(&mut self, zone_id: &str) -> Option<&mut GeographicZone> {
        self.zones.get_mut(zone_id)
    }

    /// Find all zones containing a GPS coordinate
    pub fn find_zones_containing(&self, coord: &GpsCoordinate) -> Vec<&GeographicZone> {
        self.zones
            .values()
            .filter(|zone| zone.contains(coord))
            .collect()
    }

    /// Find zones at a specific level containing a coordinate
    pub fn find_zones_at_level(
        &self,
        coord: &GpsCoordinate,
        level: GeographicLevel,
    ) -> Vec<&GeographicZone> {
        if let Some(level_zones) = self.zones_by_level.get(&level) {
            level_zones
                .iter()
                .filter_map(|id| self.zones.get(id))
                .filter(|zone| zone.contains(coord))
                .collect()
        } else {
            Vec::new()
        }
    }

    /// Get all zones at a specific level
    pub fn get_zones_at_level(&self, level: GeographicLevel) -> Vec<&GeographicZone> {
        if let Some(level_zones) = self.zones_by_level.get(&level) {
            level_zones
                .iter()
                .filter_map(|id| self.zones.get(id))
                .collect()
        } else {
            Vec::new()
        }
    }

    /// Get the full hierarchy path for a coordinate (from Global to Local)
    pub fn get_hierarchy_path(&self, coord: &GpsCoordinate) -> Vec<&GeographicZone> {
        let mut path: Vec<&GeographicZone> = Vec::new();
        let mut zones = self.find_zones_containing(coord);

        // Sort by level (Global first, Local last)
        zones.sort_by_key(|z| z.level);

        // Build path ensuring parent-child relationships
        for zone in zones {
            let should_add = if path.is_empty() {
                true
            } else if let Some(last_zone) = path.last() {
                last_zone.child_ids.contains(&zone.id)
            } else {
                false
            };

            if should_add {
                path.push(zone);
            }
        }

        path
    }

    /// Get total number of zones
    pub fn zone_count(&self) -> usize {
        self.zones.len()
    }

    /// Get statistics about the hierarchy
    pub fn get_statistics(&self) -> HashMap<GeographicLevel, usize> {
        let mut stats = HashMap::new();
        for (level, zones) in &self.zones_by_level {
            stats.insert(*level, zones.len());
        }
        stats
    }
}

#[cfg(test)]
#[path = "tests/hierarchy.rs"]
mod tests;
