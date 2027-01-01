// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Command handlers for the BlockMatrix node CLI.

pub(crate) mod ask;
pub mod assets;
mod background;
pub mod connect;
mod node_bringup;
pub(crate) mod node_transport;
pub mod packages;
pub mod payments;
pub mod ping;
mod services;
pub mod store;
mod tell;
pub mod trustchain;

/// Print what a command answers.
pub(crate) fn print_json(answer: &serde_json::Value) -> anyhow::Result<()> {
    println!("{}", serde_json::to_string_pretty(answer)?);
    Ok(())
}
