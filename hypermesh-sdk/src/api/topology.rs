// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! The matrix: where nodes are, and what lies between them.

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::client::HyperMeshClient;
use crate::error::SdkError;

/// A cell of the matrix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Coordinate {
    pub x: i64,
    pub y: i64,
    pub z: i64,
}

impl fmt::Display for Coordinate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "({},{},{})", self.x, self.y, self.z)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Vector {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

/// The way from one cell to another.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Route {
    pub vector: Vector,
    /// Higher is better.
    pub route_quality: f64,
}

/// See [`HyperMeshClient::topology`].
#[derive(Debug, Clone, Copy)]
pub struct TopologyApi<'a> {
    pub(crate) client: &'a HyperMeshClient,
}

impl TopologyApi<'_> {
    /// This node's cell.
    pub async fn position(self) -> Result<Coordinate, SdkError> {
        #[derive(Deserialize)]
        struct Info {
            coordinate: Coordinate,
        }
        let info: Info = self.client.call("topology.info", json!({})).await?;
        Ok(info.coordinate)
    }

    /// The cells of the connected peers within `radius` of this node.
    pub async fn neighbors(self, radius: f64) -> Result<Vec<Coordinate>, SdkError> {
        let params = json!({ "radius": radius });
        let method = "topology.neighbors";
        self.client.call_list(method, params, "neighbors").await
    }

    pub async fn route(self, from: Coordinate, to: Coordinate) -> Result<Route, SdkError> {
        let params = between(from, to);
        self.client.call("topology.routing_cost", params).await
    }

    /// The cells passed on the way.
    pub async fn path(self, from: Coordinate, to: Coordinate) -> Result<Vec<Coordinate>, SdkError> {
        let params = between(from, to);
        self.client.call_list("topology.path", params, "path").await
    }
}

fn between(from: Coordinate, to: Coordinate) -> serde_json::Value {
    json!({
        "from_x": from.x, "from_y": from.y, "from_z": from.z,
        "to_x": to.x, "to_y": to.y, "to_z": to.z,
    })
}
