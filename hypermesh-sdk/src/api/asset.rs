// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Assets: writing them, sending them into the matrix, and reading them.

use std::path::Path;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::AsyncWrite;

use super::topology::Coordinate;
use crate::client::{parse, to_json, HyperMeshClient};
use crate::error::{if_known, SdkError};

/// Who can read an asset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Privacy {
    /// Encrypted. Others need its key, which [`super::share::ShareApi::send`]
    /// gives them.
    Private,
    /// In the clear: whoever learns of it can read it.
    Public,
}

/// Who learns of an asset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    /// Connected peers hold its shards. They learn that it exists if it is public.
    Network,
    /// It stays on this device.
    Device,
}

/// The two choices made for every asset, independent of each other.
///
/// `Controls::default()` leaves both to the node: as private as the node runs,
/// and on the network.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Controls {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub privacy: Option<Privacy>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<Scope>,
}

impl Controls {
    /// Encrypted, on the network.
    pub fn private() -> Self {
        Self {
            privacy: Some(Privacy::Private),
            scope: Some(Scope::Network),
        }
    }

    /// In the clear, on the network.
    pub fn public() -> Self {
        Self {
            privacy: Some(Privacy::Public),
            scope: Some(Scope::Network),
        }
    }

    /// The same, but the asset stays on this device.
    pub fn on_this_device(self) -> Self {
        Self {
            scope: Some(Scope::Device),
            ..self
        }
    }
}

/// What became of a written asset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stored {
    /// BLAKE3 (hex) of its content.
    pub asset_id: String,
    pub privacy: Privacy,
    pub scope: Scope,
    /// It was here already, with the same controls, and nothing was written.
    pub already_stored: bool,
    pub original_size: u64,
    pub shard_count: usize,
    pub shard_hashes: Vec<String>,
    /// The block of this node's chain that records it.
    pub registered_block: u64,
    /// Where in the matrix its shards went. This node keeps all of them too.
    pub placements: Vec<Placement>,
    pub distributed: Distributed,
    /// How many linked nodes know of it by now. Until one does, nobody else can find it. Nobody is
    /// told of a private asset.
    #[serde(default)]
    pub known_by: usize,
    /// That others may not find it, although it was stored: no other node knows of it yet, or
    /// their nodes no longer list all of yours.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}

/// An asset that was put together again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fetched {
    pub asset_id: String,
    pub size: u64,
    /// Shards that this node had, and those that peers gave it.
    pub local_shards: usize,
    pub fetched_shards: usize,
}

/// How many shards the peers they were for keep now.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Distributed {
    pub sent: usize,
    pub failed: usize,
    /// What the peers said that did not take a shard, such as that they lend no more storage.
    pub reasons: Vec<String>,
}

/// Where one shard went.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Placement {
    pub shard: usize,
    pub node_id: String,
    pub coordinate: Coordinate,
    /// Whether that node has it now.
    pub sent: bool,
}

/// A value together with its type.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Typed<T> {
    /// `name@<node id of its publisher>`.
    #[serde(rename = "type")]
    pub type_name: String,
    /// BLAKE3 (hex) of the type's schema.
    pub type_hash: String,
    pub payload: T,
    /// Whether the value fits the type; `None` if this node does not know it.
    pub fits_type: Option<bool>,
    /// Why it does not fit.
    pub problem: Option<String>,
}

/// An asset this node wrote, or learned of from a peer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KnownAsset {
    pub asset_id: String,
    /// What it was stored as, here or by who shared it with this node. The network does not
    /// learn names.
    pub name: Option<String>,
    pub content_hash: String,
    /// The node that recorded it.
    pub owner: String,
    /// A peer presented it.
    pub received: bool,
    /// The block of this node's chain that records it, unless received.
    pub block_index: Option<u64>,
    /// `Storage` for a file or a private value, `Application` for a public
    /// value or a type, `Cpu`, `Memory` and so on for hardware.
    pub category: String,
    /// The type of a public value.
    #[serde(rename = "type")]
    pub type_name: Option<String>,
    pub privacy: Privacy,
    pub scope: Scope,
    /// What was measured, for hardware.
    pub payload: Option<Value>,
}

/// See [`HyperMeshClient::asset`].
#[derive(Debug, Clone, Copy)]
pub struct AssetApi<'a> {
    pub(crate) client: &'a HyperMeshClient,
}

impl AssetApi<'_> {
    /// Write a value of a published type.
    ///
    /// `type_name` is the type's name, `name@<node id>` for one of a peer, or
    /// the hash of its schema. A value that does not fit is refused.
    pub async fn write(
        self,
        type_name: &str,
        payload: &impl Serialize,
        controls: Controls,
    ) -> Result<Stored, SdkError> {
        let mut params = to_json(&controls)?;
        params["type"] = type_name.into();
        params["payload"] = to_json(payload)?;
        self.client.call("asset.write", params).await
    }

    /// Read a value: one this node wrote, one shared with it, or a public one
    /// it learned of.
    pub async fn read<T: DeserializeOwned>(self, asset_id: &str) -> Result<Typed<T>, SdkError> {
        let params = json!({ "asset_id": asset_id });
        self.client.call("asset.read", params).await
    }

    /// Store a file. The node sees its bytes and its name, not where it is.
    pub async fn store(self, path: &Path, controls: Controls) -> Result<Stored, SdkError> {
        let failed = |e: std::io::Error| SdkError::File(format!("read {}: {e}", path.display()));
        let mut params = to_json(&controls)?;
        let name = path.file_name().unwrap_or_default();
        params["name"] = name.to_string_lossy().into();
        let file = tokio::fs::File::open(path).await.map_err(failed)?;
        let about = file.metadata().await.map_err(failed)?;
        if !about.is_file() {
            return Err(SdkError::File(format!("{} is no file", path.display())));
        }
        parse(
            self.client
                .raw_send("store", params, file, about.len())
                .await?,
        )
    }

    /// The bytes of an asset.
    pub async fn fetch(self, asset_id: &str) -> Result<Vec<u8>, SdkError> {
        let mut bytes = Vec::new();
        self.fetch_into(asset_id, || Ok(&mut bytes)).await?;
        Ok(bytes)
    }

    /// Write an asset to a file. Returns its size.
    pub async fn fetch_to(self, asset_id: &str, output: &Path) -> Result<u64, SdkError> {
        let create = || std::fs::File::create(output).map(tokio::fs::File::from_std);
        let fetched = self.fetch_into(asset_id, create).await?;
        Ok(fetched.size)
    }

    /// Fetch an asset. Once the node has it, `open` says where its bytes go.
    pub async fn fetch_into<W: AsyncWrite + Unpin>(
        self,
        asset_id: &str,
        open: impl FnOnce() -> std::io::Result<W>,
    ) -> Result<Fetched, SdkError> {
        let params = json!({ "asset_id": asset_id, "raw": true });
        parse(self.client.raw_receive("fetch", params, open).await?)
    }

    /// Every asset this node wrote or learned of.
    pub async fn list(self) -> Result<Vec<KnownAsset>, SdkError> {
        self.client
            .call_list("asset.list", json!({}), "assets")
            .await
    }

    /// The entries of the assets whose id, or part of it, is `asset_id`.
    pub async fn find(self, asset_id: &str) -> Result<Vec<KnownAsset>, SdkError> {
        #[derive(Deserialize)]
        struct Found {
            entries: Vec<KnownAsset>,
        }
        let params = json!({ "asset_id": asset_id });
        let found = if_known(self.client.call::<Found>("asset.info", params).await)?;
        Ok(found.map(|found| found.entries).unwrap_or_default())
    }
}
