// Copyright (c) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Errors and peer names shared by the network code. The transport itself is the `stoq` crate.

pub mod error;
pub mod types;

pub use error::TransportError;
pub use types::PeerIdentity;
