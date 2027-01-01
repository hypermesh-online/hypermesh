// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! HyperMesh shared types and traits
//!
//! Canonical definitions for types shared across all HyperMesh crates.
//! Every crate should import shared types from here, not define their own.

pub mod asset;
pub mod attestation;
pub mod authz;
pub mod bundle;
pub mod bytes_in_text;
pub mod contextual_state;
pub mod economic;
pub mod encoding;
pub mod error;
pub mod gateway_entry;
pub mod http;
pub mod ids;
pub mod package;
pub mod period;
pub mod private_dir;
pub mod proof;
pub mod protocol;
pub mod refusal;
mod replace_file;
pub mod runtime;
pub mod sharding_types;
pub mod shorten;
pub mod sign;
pub mod types;
pub mod validation;

/// Test utilities available to other crates via `features = ["test-utils"]`.
#[cfg(any(test, feature = "test-utils"))]
pub mod test_utils;

// Re-export commonly used types at crate root
pub use asset::*;
pub use attestation::{
    MatrixIndex, MembershipProof, MerkleStep, MirrorAttestation, MirrorSeal, SealBreak,
};
pub use authz::{
    AuthDecision, AuthorizationSet, CapacityDimension, CapacityProfile, Grant, GrantScope,
    GrantSig, Owner,
};
pub use contextual_state::*;
pub use economic::*;
pub use encoding::{decode, encode, encode_bounded, EncodingError};
pub use error::HypermeshError;
pub use gateway_entry::GatewayEntry;
pub use period::Period;
pub use private_dir::private_dir;
pub use proof::{
    ProofValidationResult, SpaceProof, StakeProof, StateProof, StateRequirements, TimeProof,
    Validatable, WireSignedProof, WorkProof,
};
pub use protocol::*;
pub use refusal::Why;
pub use replace_file::replace_file;
pub use sharding_types::{Shard, ShardMetadata, ShardingError, ShardingStats};
pub use shorten::shorten;
pub use types::*;
