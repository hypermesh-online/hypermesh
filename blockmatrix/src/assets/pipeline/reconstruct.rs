// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! The pipeline in reverse: shards → blob → decrypt → decompress.

use super::{
    AssetPipeline, DecryptionKey, EncryptedData, KyberEncryptionResult, PipelineError,
    PipelineResult, ProcessedAsset, Shard, ShardMetadata, Sharder, ShardingConfig,
};

impl AssetPipeline {
    /// Rebuild an asset from any `k` of its shards.
    ///
    /// `layout` is the metadata of every shard the asset was split into, so the
    /// Reed-Solomon parameters and the exact blob length are known even when
    /// the shards that carried them are missing. `key` is `None` for an asset
    /// stored in the clear. An asset of more than `at_most` bytes is an error.
    ///
    /// A layout read from the chain does not record the blob length (it is 0).
    /// The blob then keeps the zeros it was padded with, which do no harm in
    /// the clear: compressed data says where it ends.
    pub fn reconstruct_from_layout(
        &self,
        shards: &[Shard],
        layout: &[ShardMetadata],
        key: Option<&DecryptionKey>,
        at_most: usize,
    ) -> PipelineResult<Vec<u8>> {
        let data: Vec<_> = layout.iter().filter(|m| !m.is_parity).collect();
        let blob_len = data
            .iter()
            .max_by_key(|m| m.index)
            .map(|m| m.original_size)
            .ok_or_else(|| {
                PipelineError::InvalidData("the shard map lists no data shard".into())
            })?;
        let sharder = self.sharder_for(data.len(), layout.len() - data.len())?;
        let blob_len = match (blob_len, shards.first()) {
            (0, Some(shard)) => shard.data.len() * data.len(),
            (recorded, _) => recorded,
        };
        let blob = sharder.reconstruct_sized(shards, blob_len)?;
        let compressed = match key {
            Some(key) => self.decrypt_blob(blob, key)?,
            None => blob,
        };
        self.compressor.decompress_up_to(&compressed, at_most)
    }

    /// Reconstruct an asset that still carries its pipeline output.
    pub async fn reconstruct_asset(&self, processed: &ProcessedAsset) -> PipelineResult<Vec<u8>> {
        let stages = &self.config.stages_enabled;
        let blob = if stages.sharding {
            self.join_shards(&processed.shards)?
        } else {
            processed
                .shards
                .first()
                .map(|s| s.data.clone())
                .unwrap_or_default()
        };
        let compressed = if stages.encryption {
            self.decrypt_blob(blob, &processed.decryption_key)?
        } else {
            blob
        };
        if stages.compression {
            self.compressor.decompress(&compressed)
        } else {
            Ok(compressed)
        }
    }

    /// Join shards whose full layout is unknown.
    ///
    /// A set that includes parity shows its own parameters (they adapt to the
    /// asset size, R14); otherwise the configured ones apply.
    fn join_shards(&self, shards: &[Shard]) -> PipelineResult<Vec<u8>> {
        let data = shards.iter().filter(|s| !s.metadata.is_parity).count();
        let parity = shards.len() - data;
        let configured = &self.config.sharding;
        let differs = data != configured.data_shards || parity != configured.parity_shards;
        if parity > 0 && differs {
            return Ok(self.sharder_for(data, parity)?.reconstruct(shards)?);
        }
        Ok(self.sharder.reconstruct(shards)?)
    }

    fn sharder_for(&self, data_shards: usize, parity_shards: usize) -> PipelineResult<Sharder> {
        Ok(Sharder::new(ShardingConfig {
            data_shards,
            parity_shards,
            target_shard_size: self.config.sharding.target_shard_size,
        })?)
    }

    fn decrypt_blob(&self, blob: Vec<u8>, key: &DecryptionKey) -> PipelineResult<Vec<u8>> {
        match key {
            DecryptionKey::Kyber {
                ciphertext_kem,
                nonce,
                original_size,
                secret_key,
            } => {
                let sealed = KyberEncryptionResult {
                    ciphertext_kem: ciphertext_kem.clone(),
                    encrypted_data: blob,
                    nonce: nonce.clone(),
                    original_size: *original_size,
                };
                let mut opened = self.encryptor.decrypt(&sealed, secret_key)?;
                opened.truncate(*original_size); // The rest is padding.
                Ok(opened)
            }
            DecryptionKey::Aes(key) => self.encryptor.decrypt_aes(
                &EncryptedData {
                    ciphertext: blob,
                    nonce: key.nonce.clone(),
                    original_size: 0,
                },
                key,
            ),
            DecryptionKey::KyberSegmented { .. } => Err(PipelineError::InvalidData(
                "KyberSegmented assets must use StreamingAssetPipeline for reconstruction".into(),
            )),
        }
    }
}
