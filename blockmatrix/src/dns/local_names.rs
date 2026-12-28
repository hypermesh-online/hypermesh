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

const TTL_SECS: u32 = 300;

/// The names one node has registered.
pub struct LocalNames<'a> {
    resolver: &'a DnsResolver,
    node_id: &'a str,
    file: PathBuf,
}

impl<'a> LocalNames<'a> {
    pub fn new(resolver: &'a DnsResolver, data_dir: &Path, node_id: &'a str) -> Self {
        Self {
            resolver,
            node_id,
            file: data_dir.join(node_id).join("dns_records.json"),
        }
    }

    /// Register `name`. The chain comes first: if it refuses the block, the
    /// name neither resolves nor persists.
    pub async fn register(
        &self,
        chain: &NodeBlockchain,
        state_proof: &StateProof,
        name: &str,
        addr: IpAddr,
    ) -> Result<Block> {
        if name.trim().is_empty() {
            bail!("a name cannot be empty");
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
            grant_signature: None,
        };
        let bytes = serde_json::to_vec(&record).context("encode DNS record")?;
        let asset = AssetData {
            config: name.as_bytes().to_vec(),
            definition: bytes.clone(),
            metadata: Vec::new(),
        };
        let registration = AssetRegistration::from_asset_data(
            &asset,
            NetworkScope::Global,
            AssetCategory::BaseSystem(BaseSystemType::Dns),
        );
        let block = chain
            .register_dns_asset(registration, state_proof, bytes)
            .await
            .map_err(|e| anyhow!("blockchain write failed: {e}"))?;

        self.resolver.register(name.to_string(), addr).await;
        let mut records = self.read()?;
        records.insert(name.to_string(), addr.to_string());
        replace_file(&self.file, &serde_json::to_vec_pretty(&records)?)?;
        Ok(block)
    }

    /// Make the names registered in earlier runs resolve again.
    pub async fn restore(&self) -> Result<usize> {
        let records = self.read()?;
        let mut restored = 0;
        for (name, addr) in records {
            let addr = addr
                .parse()
                .with_context(|| format!("address of {name} in {}", self.file.display()))?;
            self.resolver.register(name, addr).await;
            restored += 1;
        }
        Ok(restored)
    }

    fn read(&self) -> Result<BTreeMap<String, String>> {
        if !self.file.exists() {
            return Ok(BTreeMap::new());
        }
        let json =
            std::fs::read(&self.file).with_context(|| format!("read {}", self.file.display()))?;
        serde_json::from_slice(&json).with_context(|| format!("parse {}", self.file.display()))
    }
}

#[cfg(test)]
#[path = "tests/local_names.rs"]
mod tests;
