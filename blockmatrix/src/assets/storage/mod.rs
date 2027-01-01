// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! How stored content is addressed, and which nodes may share one copy of it.

pub mod content_address;
pub mod privacy_dedup;

pub use content_address::{ContentAddress, ContentMetadata, RetrievalInstructions, ShardMap};

/// BLAKE3 hash.
pub type Hash = [u8; 32];
