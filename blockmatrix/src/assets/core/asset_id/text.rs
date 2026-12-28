// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! An asset's id as text.

use std::time::SystemTime;

use super::kinds::{ApplicationDomain, AssetCategory};
use super::{
    AssetIdError, AssetRegistration, FederationId, NetworkScope, NodeFingerprint, RegistryId,
};

impl AssetRegistration {
    /// Get asset ID as hex string
    pub fn to_hex_string(&self) -> String {
        // New format: scope:category:hash
        let scope_str = match &self.network_scope {
            NetworkScope::Global => "global".to_string(),
            NetworkScope::Registry(id) => format!("reg:{}", hex::encode(&id.0[..4])),
            NetworkScope::Federated(id) => format!("fed:{}", hex::encode(&id.0[..4])),
            NetworkScope::Private(id) => format!("priv:{}", hex::encode(&id.0[..4])),
        };

        let category_str = match &self.category {
            AssetCategory::BaseSystem(sys) => format!("sys:{sys:?}").to_lowercase(),
            AssetCategory::Application(app) => format!("app:{}", app.domain_name),
        };

        format!(
            "{}:{}:{}",
            scope_str,
            category_str,
            hex::encode(self.content_hash)
        )
    }

    /// Parse asset ID from hex string format
    pub fn from_hex_string(hex_str: &str) -> Result<Self, AssetIdError> {
        // Parse new format: scope:category:hash
        let parts: Vec<&str> = hex_str.split(':').collect();
        if parts.len() < 3 {
            return Err(AssetIdError::InvalidFormat {
                input: hex_str.to_string(),
            });
        }

        // Parse network scope
        let network_scope = match parts[0] {
            "global" => NetworkScope::Global,
            scope if scope.starts_with("reg") => {
                let hash = hex::decode(parts[1]).map_err(|_| AssetIdError::InvalidFormat {
                    input: hex_str.to_string(),
                })?;
                let mut id = [0u8; 32];
                id[..hash.len().min(32)].copy_from_slice(&hash[..hash.len().min(32)]);
                NetworkScope::Registry(RegistryId(id))
            }
            scope if scope.starts_with("fed") => {
                let hash = hex::decode(parts[1]).map_err(|_| AssetIdError::InvalidFormat {
                    input: hex_str.to_string(),
                })?;
                let mut id = [0u8; 32];
                id[..hash.len().min(32)].copy_from_slice(&hash[..hash.len().min(32)]);
                NetworkScope::Federated(FederationId(id))
            }
            scope if scope.starts_with("priv") => {
                let hash = hex::decode(parts[1]).map_err(|_| AssetIdError::InvalidFormat {
                    input: hex_str.to_string(),
                })?;
                let mut id = [0u8; 32];
                id[..hash.len().min(32)].copy_from_slice(&hash[..hash.len().min(32)]);
                NetworkScope::Private(NodeFingerprint(id))
            }
            _ => NetworkScope::Global, // Default to global
        };

        // Parse content hash (last part)
        let hash_bytes =
            hex::decode(parts[parts.len() - 1]).map_err(|_| AssetIdError::InvalidHash {
                hash_str: parts[parts.len() - 1].to_string(),
            })?;

        if hash_bytes.len() != 32 {
            return Err(AssetIdError::InvalidHashLength {
                expected: 32,
                actual: hash_bytes.len(),
            });
        }

        let mut content_hash = [0u8; 32];
        content_hash.copy_from_slice(&hash_bytes);

        // Simple category detection for now
        let category = AssetCategory::Application(ApplicationDomain {
            domain_name: "imported".to_string(),
            domain_hash: [0u8; 32],
        });

        Ok(Self {
            content_hash,
            network_scope,
            category,
            creation_timestamp: SystemTime::now(),
            authorization: crate::assets::core::authz::AuthorizationSet::default(),
        })
    }

    /// Get short identifier
    pub fn short_id(&self) -> String {
        let scope_prefix = match &self.network_scope {
            NetworkScope::Global => "G",
            NetworkScope::Registry(_) => "R",
            NetworkScope::Federated(_) => "F",
            NetworkScope::Private(_) => "P",
        };

        format!("{}:{}", scope_prefix, hex::encode(&self.content_hash[..8]))
    }
}
