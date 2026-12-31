// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Rust SDK for HyperMesh: write assets, send them to the network and control
//! who sees them, through the node running on this machine.
//!
//! ```no_run
//! use hypermesh_sdk::api::asset::Controls;
//! use hypermesh_sdk::api::catalog::TypeDraft;
//! use serde_json::json;
//!
//! # async fn example() -> Result<(), hypermesh_sdk::SdkError> {
//! let node = hypermesh_sdk::HyperMeshClient::connect_local().await?;
//! let schema = json!({ "type": "object", "required": ["vin"] });
//! node.catalog().publish(&TypeDraft::new("Vehicle", "1.0.0", schema)).await?;
//!
//! let car = json!({ "vin": "WVWZZZ1JZXW000001" });
//! let stored = node.asset().write("Vehicle", &car, Controls::private()).await?;
//! for shard in &stored.placements {
//!     println!("shard {} is at {}", shard.shard, shard.coordinate);
//! }
//! # Ok(())
//! # }
//! ```
//!
//! `examples/vehicle.rs` goes on from here with a second node;
//! `docs/guides/SDK.md` explains it.

pub mod api;
pub mod client;
pub mod error;
mod installed;

pub use client::{ConnectionMode, HyperMeshClient};
pub use error::SdkError;
pub use hypermesh_lib::Why;
