// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! What this node's chain and shares say about who may have a certificate.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;
use async_trait::async_trait;
use trustchain::ca::asset::{AssetRecords, Standing};

use super::Named;
use crate::assets::core::NetworkScope;
use crate::blockchain::mutations::signer_binds_to_author;
use crate::blockchain::node_chain::NodeBlockchain;
use crate::blockchain::present::{author, is_shareable};
use crate::dns::local_names::{NameFile, NameRecord};
use crate::sharing::grants::Grants;

/// How long the owner's own certificates are valid. Those of others are valid
/// for as long as the asset is shared with them each time.
const OWN_VALID_SECS: u64 = 90 * 24 * 60 * 60;

pub(super) struct ChainRecords {
    chain: Arc<NodeBlockchain>,
    data_dir: PathBuf,
    node_id: String,
}

impl ChainRecords {
    pub(super) fn new(chain: Arc<NodeBlockchain>, data_dir: &Path, node_id: &str) -> Self {
        Self {
            chain,
            data_dir: data_dir.to_path_buf(),
            node_id: node_id.to_string(),
        }
    }

    /// Whether this node wrote the asset's first entry, and everybody may know
    /// of it. `None` if it is not this node's.
    async fn own(&self, asset: &str) -> Option<bool> {
        let mut hash = [0u8; 32];
        hex::decode_to_slice(asset, &mut hash).ok()?;
        let lineage = self.chain.verify_asset_lineage(&hash).await.ok()?;
        let (first, last) = (lineage.entries.first()?, lineage.entries.last()?);
        let signer = first.verify_signed_proof().ok()?;
        if author(first) != self.node_id || !signer_binds_to_author(&signer, first) {
            return None;
        }
        let global = last.registration.network_scope == NetworkScope::Global;
        Some(global && is_shareable(last))
    }

    /// The asset with this name, if `node` may know of it. A name that stands
    /// for no asset stays on this node.
    pub(super) async fn named(&self, name: &str, node: &str) -> Result<Option<Named>> {
        let mut names = self.names().read()?;
        let Some(NameRecord {
            address,
            asset: Some(asset),
        }) = names.remove(name)
        else {
            return Ok(None);
        };
        let public = self.own(&asset).await == Some(true);
        let known = public || self.standing(&asset, node).await.is_some();
        Ok(known.then_some(Named { asset, address }))
    }

    fn names(&self) -> NameFile {
        NameFile::of_node(&self.data_dir, &self.node_id)
    }
}

#[async_trait]
impl AssetRecords for ChainRecords {
    async fn standing(&self, asset: &str, node: &str) -> Option<Standing> {
        let public = self.own(asset).await?;
        let valid_secs = if node == self.node_id {
            OWN_VALID_SECS
        } else {
            Grants::in_data_dir(&self.data_dir).valid_secs(asset, node)?
        };
        Some(Standing {
            valid_secs,
            names: self.names().of_asset(asset).ok()?,
            public,
        })
    }
}
