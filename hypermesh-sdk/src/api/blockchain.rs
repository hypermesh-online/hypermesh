// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! The node's own chain.

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::client::HyperMeshClient;
use crate::error::SdkError;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Block {
    pub index: u64,
    pub hash: String,
    pub previous_hash: String,
    pub asset_count: usize,
}

/// See [`HyperMeshClient::blockchain`].
#[derive(Debug, Clone, Copy)]
pub struct BlockchainApi<'a> {
    pub(crate) client: &'a HyperMeshClient,
}

impl BlockchainApi<'_> {
    /// The number of the newest block. Block 0 is the first.
    pub async fn height(self) -> Result<u64, SdkError> {
        #[derive(Deserialize)]
        struct Height {
            height: u64,
        }
        let chain: Height = self.client.call("blockchain.height", json!({})).await?;
        Ok(chain.height)
    }

    /// `None` if the chain has no such block.
    pub async fn block(self, index: u64) -> Result<Option<Block>, SdkError> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Reply {
            Found(Block),
            Missing {},
        }
        let params = json!({ "index": index });
        let reply = self.client.call("blockchain.block", params).await?;
        Ok(match reply {
            Reply::Found(block) => Some(block),
            Reply::Missing {} => None,
        })
    }

    /// Check every block against the one before it.
    pub async fn validate(self) -> Result<bool, SdkError> {
        #[derive(Deserialize)]
        struct Validated {
            valid: bool,
        }
        let chain: Validated = self.client.call("blockchain.validate", json!({})).await?;
        Ok(chain.valid)
    }
}
