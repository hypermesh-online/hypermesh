// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! What can go wrong with an asset.

use hypermesh_lib::PrivacyMode;

use crate::assets::core::proxy::ProxyAddress;

/// Result type for asset operations
pub type AssetResult<T> = Result<T, AssetError>;

/// Asset management errors
#[derive(Debug, thiserror::Error)]
pub enum AssetError {
    /// Asset not found
    #[error("Asset not found: {asset_id}")]
    AssetNotFound { asset_id: String },

    /// State proof validation failed
    #[error("State proof validation failed: {reason}")]
    StateProofValidationFailed { reason: String },

    /// Invalid privacy level configuration
    #[error("Invalid privacy level: {level:?}")]
    InvalidPrivacyLevel { level: PrivacyMode },

    /// Resource allocation failed
    #[error("Resource allocation failed: {reason}")]
    AllocationFailed { reason: String },

    /// Proxy address resolution failed
    #[error("Proxy address resolution failed: {address:?}")]
    ProxyResolutionFailed { address: ProxyAddress },

    /// Certificate validation failed
    #[error("Certificate validation failed: {fingerprint}")]
    CertificateValidationFailed { fingerprint: String },

    /// Adapter operation failed
    #[error("Adapter operation failed: {message}")]
    AdapterError { message: String },

    /// Validation error
    #[error("Validation error: {message}")]
    ValidationError { message: String },

    /// Network error
    #[error("Network error: {message}")]
    NetworkError { message: String },

    /// Resource unavailable
    #[error("Resource unavailable: {0}")]
    ResourceUnavailable(String),

    /// Memory mapping failed
    #[error("Memory mapping failed at {address}: {reason}")]
    MemoryMappingFailed { address: String, reason: String },

    /// Memory not mapped
    #[error("Memory not mapped: {address}")]
    MemoryNotMapped { address: String },

    /// Permission denied
    #[error("Permission denied for {operation} on {resource}: {reason}")]
    PermissionDenied {
        operation: String,
        resource: String,
        reason: String,
    },

    /// Memory access failed
    #[error("Memory access failed: {reason}")]
    MemoryAccessFailed { reason: String },

    /// Operation timeout
    #[error("Operation timeout: {operation}")]
    OperationTimeout { operation: String },

    /// Resource not found
    #[error("Resource not found: {resource}")]
    NotFound { resource: String },

    /// Serialization error
    #[error("Serialization error: {message}")]
    SerializationError { message: String },

    /// Deserialization error
    #[error("Deserialization error: {message}")]
    DeserializationError { message: String },

    /// Internal error
    #[error("Internal error: {0}")]
    Internal(#[from] anyhow::Error),
}
