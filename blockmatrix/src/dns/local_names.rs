// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Names this node registers itself: resolvable at once, kept across restarts,
//! and recorded on its chain as a DNS asset.

use anyhow::{anyhow, bail, Context, Result};
use std::collections::BTreeMap;
use std::net::IpAddr;
use std::path::{Path, PathBuf};

use super::{DnsBlockEntry, DnsRecordData, DnsRecordType};
use crate::assets::core::{
    AssetCategory, AssetData, AssetRegistration, BaseSystemType, NetworkScope,
};
use crate::blockchain::block::Block;
use crate::blockchain::node_chain::NodeBlockchain;
use crate::bootstrap::DnsResolver;
use crate::persistence::replace_file;
use crate::StateProof;
use serde::{Deserialize, Serialize};

const TTL_SECS: u32 = 300;

/// The names one node has registered.
pub struct LocalNames<'a> {
    resolver: &'a DnsResolver,
    node_id: &'a str,
    file: NameFile,
}

/// Where the names are kept: written only after the chain took the block.
pub struct NameFile(PathBuf);

/// What a name stands for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Written")]
pub struct NameRecord {
    pub address: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asset: Option<String>,
}

/// A record on disk. Before names could stand for an asset it was the address.
#[derive(Deserialize)]
#[serde(untagged)]
enum Written {
    Address(String),
    Record {
        address: String,
        asset: Option<String>,
    },
}

impl From<Written> for NameRecord {
    fn from(written: Written) -> Self {
        let (address, asset) = match written {
            Written::Address(address) => (address, None),
            Written::Record { address, asset } => (address, asset),
        };
        Self { address, asset }
    }
}

impl<'a> LocalNames<'a> {
    pub fn new(resolver: &'a DnsResolver, data_dir: &Path, node_id: &'a str) -> Self {
        Self {
            resolver,
            node_id,
            file: NameFile::of_node(data_dir, node_id),
        }
    }

    /// Register `name`, and the asset it stands for, if any. The chain comes
    /// first: if it refuses the block, the name neither resolves nor persists.
    pub async fn register(
        &self,
        chain: &NodeBlockchain,
        state_proof: &StateProof,
        name: &str,
        addr: IpAddr,
        asset: Option<&str>,
    ) -> Result<Block> {
        if name.trim().is_empty() {
            bail!("a name cannot be empty");
        }
        let mut hash = [0u8; 32];
        if let Some(asset) = asset {
            hex::decode_to_slice(asset, &mut hash)
                .with_context(|| format!("`{asset}` is not the id of an asset"))?;
            if super::is_reserved(name) {
                bail!("{name} is reserved for the foundation to give");
            }
        }
        let record = DnsBlockEntry {
            domain_name: name.to_string(),
            record_type: DnsRecordType::AAAA,
            record_data: DnsRecordData::AAAA(match addr {
                IpAddr::V6(v6) => v6,
                IpAddr::V4(v4) => v4.to_ipv6_mapped(),
            }),
            ttl: TTL_SECS,
            owner: self.node_id.to_string(),
            asset: asset.map(str::to_string),
            grant_signature: None,
        };
        let bytes = serde_json::to_vec(&record).context("encode DNS record")?;
        let data = AssetData {
            config: name.as_bytes().to_vec(),
            definition: bytes.clone(),
            metadata: Vec::new(),
        };
        let registration = AssetRegistration::from_asset_data(
            &data,
            NetworkScope::Global,
            AssetCategory::BaseSystem(BaseSystemType::Dns),
        );
        let block = chain
            .register_dns_asset(registration, state_proof, bytes)
            .await
            .map_err(|e| anyhow!("blockchain write failed: {e}"))?;

        self.resolver.register(name.to_string(), addr).await;
        let mut records = self.file.read()?;
        let record = NameRecord {
            address: addr.to_string(),
            asset: asset.map(str::to_string),
        };
        records.insert(name.to_string(), record);
        replace_file(&self.file.0, &serde_json::to_vec_pretty(&records)?)?;
        Ok(block)
    }

    /// Make the names registered in earlier runs resolve again.
    pub async fn restore(&self) -> Result<usize> {
        let records = self.file.read()?;
        let mut restored = 0;
        for (name, record) in records {
            let addr = record
                .address
                .parse()
                .with_context(|| format!("address of {name} in {}", self.file.0.display()))?;
            self.resolver.register(name, addr).await;
            restored += 1;
        }
        Ok(restored)
    }
}

impl NameFile {
    pub fn of_node(data_dir: &Path, node_id: &str) -> Self {
        Self(data_dir.join(node_id).join("dns_records.json"))
    }

    pub fn read(&self) -> Result<BTreeMap<String, NameRecord>> {
        let file = &self.0;
        if !file.exists() {
            return Ok(BTreeMap::new());
        }
        let json = std::fs::read(file).with_context(|| format!("read {}", file.display()))?;
        serde_json::from_slice(&json).with_context(|| format!("parse {}", file.display()))
    }

    /// The names that stand for `asset`.
    pub fn of_asset(&self, asset: &str) -> Result<Vec<String>> {
        let records = self.read()?.into_iter();
        let its = records.filter(|(_, record)| record.asset.as_deref() == Some(asset));
        Ok(its.map(|(name, _)| name).collect())
    }
}

#[cfg(test)]
#[path = "tests/local_names.rs"]
mod tests;
