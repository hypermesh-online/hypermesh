// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! A name as an entry of the chain.

use serde::{Deserialize, Serialize};
use tracing::warn;

use super::DnsRegistrar;
use crate::assets::core::asset_id::{AssetCategory, AssetData, BaseSystemType, NetworkScope};
use crate::assets::core::AssetRegistration;
use crate::dns::{DnsError, DnsRecord, DnsRecordData, DnsRecordType, DnsResult, Domain};
use crate::proof_of_state::StateProof;

/// DNS record data stored inside a blockchain block entry.
///
/// Serialized as JSON into the `AssetData::definition` field so that
/// peers receiving the block can reconstruct the DNS record without
/// access to the original registration request.
///
/// Phase I.1: `grant_signature` carries the foundation FALCON-1024
/// signature when this domain was registered via
/// [`DnsRegistrar::register_domain_with_grant`]. It is used by
/// [`crate::network::message_handlers::sync_and_reflection::build_dns_response_for_query`]
/// to set `foundation_grant_present = true` in distributed DNS responses
/// so cross-mesh resolution can prefer foundation-backed registrations.
///
/// The field is `Option<Vec<u8>>` and defaults to `None` for backward
/// compatibility — existing on-chain entries serialized without this
/// field continue to deserialize cleanly via `#[serde(default)]`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DnsBlockEntry {
    /// Fully-qualified domain name (e.g. "nike", "admin.nike")
    pub domain_name: String,
    /// DNS record type (AAAA, CNAME, TXT, etc.)
    pub record_type: DnsRecordType,
    /// DNS record payload
    pub record_data: DnsRecordData,
    /// Time-to-live in seconds
    pub ttl: u32,
    /// Owner node ID
    pub owner: String,
    /// The asset the name stands for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset: Option<String>,
    /// Phase I.1: foundation FALCON-1024 grant signature, present only
    /// when this entry was registered via a foundation grant. Absent for
    /// regular self-registrations and for entries written before the
    /// field was added (backward-compatible via `#[serde(default)]`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grant_signature: Option<Vec<u8>>,
}

impl DnsRegistrar {
    // Internal helper methods

    pub(super) async fn register_to_blockchain(
        &self,
        domain: &Domain,
        record: &DnsRecord,
        proof: &StateProof,
        grant_signature: Option<Vec<u8>>,
    ) -> DnsResult<String> {
        let blockchain_opt = self.blockchain.read().await;

        match blockchain_opt.as_ref() {
            Some(blockchain) => {
                let bc = blockchain.write().await;

                let dns_entry = DnsBlockEntry {
                    domain_name: domain.full.clone(),
                    record_type: record.record_type.clone(),
                    record_data: record.data.clone(),
                    ttl: record.ttl,
                    owner: record.owner.clone(),
                    asset: None,
                    grant_signature,
                };
                let dns_bytes = serde_json::to_vec(&dns_entry)
                    .map_err(|e| DnsError::BlockchainError(e.to_string()))?;

                let asset_data = AssetData {
                    config: domain.full.as_bytes().to_vec(),
                    definition: dns_bytes.clone(),
                    metadata: Vec::new(),
                };
                let registration = AssetRegistration::from_asset_data(
                    &asset_data,
                    NetworkScope::Global,
                    AssetCategory::BaseSystem(BaseSystemType::Dns),
                );

                let block = bc
                    .register_dns_asset(registration, proof, dns_bytes)
                    .await
                    .map_err(|e| DnsError::BlockchainError(e.to_string()))?;

                Ok(block.hash.clone())
            }
            None => {
                warn!("No blockchain instance available, using mock transaction");
                Ok(format!("mock-tx-{}", uuid::Uuid::new_v4()))
            }
        }
    }
}
