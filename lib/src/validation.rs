// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Cross-crate validation helpers for shared types.
//!
//! Structural validation only — cryptographic verification lives in TrustChain.

use crate::error::HypermeshError;
use crate::proof::{SpaceProof, StakeProof, StateProof, TimeProof, Validatable, WorkProof};
use crate::types::{AssetId, ContentHash, MatrixPosition, NetworkId, NodeId, PrivacyMode};

// ---------------------------------------------------------------------------
// ValidationError — descriptive validation failure enum
// ---------------------------------------------------------------------------

/// Descriptive validation errors for shared types.
#[derive(Debug, Clone, thiserror::Error)]
pub enum ValidationError {
    /// A [`NodeId`] is all-zero (uninitialized).
    #[error("NodeId is all-zero (uninitialized)")]
    ZeroNodeId,
    /// A [`ContentHash`] is all-zero (uninitialized).
    #[error("ContentHash is all-zero (uninitialized)")]
    ZeroContentHash,
    /// A [`MatrixPosition`] contains non-finite coordinates.
    #[error("MatrixPosition has non-finite coordinate on axis '{axis}': {value}")]
    NonFiniteCoordinate {
        /// Which axis failed ("x", "y", or "z").
        axis: &'static str,
        /// The invalid value.
        value: f64,
    },
}

// ---------------------------------------------------------------------------
// Free-standing validation helpers
// ---------------------------------------------------------------------------

/// Validate a [`NodeId`]: must not be all-zero.
pub fn validate_node_id(id: &NodeId) -> Result<(), ValidationError> {
    if id.0 == [0u8; 32] {
        return Err(ValidationError::ZeroNodeId);
    }
    Ok(())
}

/// Validate a [`ContentHash`]: must not be all-zero.
pub fn validate_content_hash(hash: &ContentHash) -> Result<(), ValidationError> {
    if hash.0 == [0u8; 32] {
        return Err(ValidationError::ZeroContentHash);
    }
    Ok(())
}

/// Validate a [`MatrixPosition`]: all coordinates must be finite.
pub fn validate_matrix_position(pos: &MatrixPosition) -> Result<(), ValidationError> {
    if !pos.x.is_finite() {
        return Err(ValidationError::NonFiniteCoordinate {
            axis: "x",
            value: pos.x,
        });
    }
    if !pos.y.is_finite() {
        return Err(ValidationError::NonFiniteCoordinate {
            axis: "y",
            value: pos.y,
        });
    }
    if !pos.z.is_finite() {
        return Err(ValidationError::NonFiniteCoordinate {
            axis: "z",
            value: pos.z,
        });
    }
    Ok(())
}

/// Validate a [`PrivacyMode`]: all modes are structurally valid.
///
/// Always returns `true` because the two-axis model (scope + tracked) has no
/// invalid combinations. Provided for completeness in validation pipelines.
pub fn validate_privacy_mode(_mode: &PrivacyMode) -> bool {
    true
}

// ---------------------------------------------------------------------------
// NodeId validation
// ---------------------------------------------------------------------------

impl NodeId {
    /// Validate this node identifier.
    /// Rule: must not be all-zero (uninitialized).
    pub fn validate(&self) -> Result<(), HypermeshError> {
        if self.0 == [0u8; 32] {
            return Err(HypermeshError::Asset(
                "NodeId is all-zero (uninitialized)".into(),
            ));
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// AssetId validation
// ---------------------------------------------------------------------------

impl AssetId {
    /// Validate this asset identifier. Must be non-empty.
    pub fn validate(&self) -> Result<(), HypermeshError> {
        if self.0.is_empty() {
            return Err(HypermeshError::Asset("AssetId is empty".into()));
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// MatrixPosition validation
// ---------------------------------------------------------------------------

impl MatrixPosition {
    /// Check whether all coordinates are finite (not NaN or infinity).
    pub fn is_finite(&self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }

    /// Validate this matrix position. All coordinates must be finite.
    pub fn validate(&self) -> Result<(), HypermeshError> {
        if !self.is_finite() {
            return Err(HypermeshError::Asset(format!(
                "MatrixPosition has non-finite coordinates: ({}, {}, {})",
                self.x, self.y, self.z
            )));
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// NetworkId validation
// ---------------------------------------------------------------------------

impl NetworkId {
    /// Check whether this is the zero (uninitialized) network ID.
    pub fn is_zero(&self) -> bool {
        self.0 == [0u8; 16]
    }

    /// Validate this network identifier. Must not be all-zero.
    pub fn validate(&self) -> Result<(), HypermeshError> {
        if self.is_zero() {
            return Err(HypermeshError::Network(
                "NetworkId is all-zero (uninitialized)".into(),
            ));
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Validatable impls — structural validation only
// ---------------------------------------------------------------------------

impl Validatable for SpaceProof {
    fn validate(&self) -> Result<(), HypermeshError> {
        // WHERE: stored must not exceed advertised capacity; node bound.
        // total_storage is descriptive capacity, NOT gated against a minimum.
        if self.total_size > self.total_storage {
            return Err(HypermeshError::Validation(format!(
                "SpaceProof: total_size ({}) > total_storage ({})",
                self.total_size, self.total_storage
            )));
        }
        if self.node_id.is_empty() {
            return Err(HypermeshError::Validation(
                "SpaceProof: node_id is empty".into(),
            ));
        }
        Ok(())
    }
}

impl Validatable for StakeProof {
    fn validate(&self) -> Result<(), HypermeshError> {
        // WHO / AUTHORIZATION: identity binding, never a magnitude.
        if self.stake_holder_id.is_empty() {
            return Err(HypermeshError::Validation(
                "StakeProof: stake_holder_id (identity) is empty".into(),
            ));
        }
        Ok(())
    }
}

impl Validatable for WorkProof {
    fn validate(&self) -> Result<(), HypermeshError> {
        // WHAT: the hash of the work done (never a capacity number).
        if self.owner_id.is_empty() {
            return Err(HypermeshError::Validation(
                "WorkProof: owner_id is empty".into(),
            ));
        }
        if self.work_hash == [0u8; 32] {
            return Err(HypermeshError::Validation(
                "WorkProof: work_hash is zero (no work hashed)".into(),
            ));
        }
        Ok(())
    }
}

impl Validatable for TimeProof {
    fn validate(&self) -> Result<(), HypermeshError> {
        if self.proof_hash.is_empty() {
            return Err(HypermeshError::Validation(
                "TimeProof: proof_hash is empty".into(),
            ));
        }
        Ok(())
    }
}

impl Validatable for StateProof {
    fn validate(&self) -> Result<(), HypermeshError> {
        self.space_proof.validate().map_err(|e| {
            HypermeshError::Validation(format!("StateProof: space proof invalid: {}", e))
        })?;
        self.stake_proof.validate().map_err(|e| {
            HypermeshError::Validation(format!("StateProof: stake proof invalid: {}", e))
        })?;
        self.work_proof.validate().map_err(|e| {
            HypermeshError::Validation(format!("StateProof: work proof invalid: {}", e))
        })?;
        self.time_proof.validate().map_err(|e| {
            HypermeshError::Validation(format!("StateProof: time proof invalid: {}", e))
        })?;
        Ok(())
    }
}

// ===========================================================================
// Tests
// ===========================================================================

#[cfg(test)]
#[path = "tests/validation.rs"]
mod tests;
