// Written by Richard Christopher, Copyright 2026 HyperMesh Foundation

//! Sharding engine — Reed-Solomon erasure coding (R5, R14).
//!
//! NGauge (ngauge) is the sharding authority: this is the production
//! erasure-coding engine that blockmatrix (and any other consumer) calls to
//! turn an encrypted blob into `k`-of-`n` recoverable shards and back.
//!
//! Uses the `reed-solomon-erasure` crate for production-quality erasure coding
//! with recovery. The shared data structures it produces
//! ([`hypermesh_lib::Shard`], [`hypermesh_lib::ShardMetadata`],
//! [`hypermesh_lib::ShardingStats`]) live in `hypermesh-lib` so consumers do
//! not have to depend on ngauge for the types (which would create a cycle).
//!
//! Behavior is byte-identical to the previous blockmatrix implementation: the
//! last data shard stores the total original length so reconstruction can trim
//! padding exactly, and each shard carries a BLAKE3 integrity hash.

use hypermesh_lib::{Shard, ShardMetadata, ShardingError, ShardingStats};
use reed_solomon_erasure::galois_8::ReedSolomon;
use serde::{Deserialize, Serialize};

/// Sharding configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShardingConfig {
    /// Number of data shards
    pub data_shards: usize,
    /// Number of parity shards
    pub parity_shards: usize,
    /// Target shard size in bytes (before padding)
    pub target_shard_size: usize,
}

impl Default for ShardingConfig {
    fn default() -> Self {
        Self {
            data_shards: 10,
            parity_shards: 4,
            target_shard_size: 1024 * 1024, // 1MB per shard
        }
    }
}

impl ShardingConfig {
    /// Create a [`ShardingConfig`] with adaptive RS parameters (R14).
    ///
    /// Delegates to [`hypermesh_lib::protocol::ErasureCodingParams::for_asset_size`]
    /// which selects RS(k, n-k) based on the asset size.
    pub fn adaptive_for_size(asset_bytes: u64) -> Self {
        let params = hypermesh_lib::protocol::ErasureCodingParams::for_asset_size(asset_bytes);
        Self {
            data_shards: params.data_shards as usize,
            parity_shards: params.parity_shards as usize,
            target_shard_size: 1024 * 1024,
        }
    }

    /// Total number of shards (data + parity)
    pub fn total_shards(&self) -> usize {
        self.data_shards + self.parity_shards
    }

    /// Minimum shards needed for reconstruction
    pub fn min_shards_for_reconstruction(&self) -> usize {
        self.data_shards
    }

    /// Validate configuration
    pub fn validate(&self) -> Result<(), ShardingError> {
        if self.data_shards == 0 {
            return Err(ShardingError::InvalidConfig(
                "data_shards must be > 0".to_string(),
            ));
        }
        if self.parity_shards == 0 {
            return Err(ShardingError::InvalidConfig(
                "parity_shards must be > 0".to_string(),
            ));
        }
        if self.target_shard_size == 0 {
            return Err(ShardingError::InvalidConfig(
                "target_shard_size must be > 0".to_string(),
            ));
        }
        Ok(())
    }
}

/// Sharder for creating erasure-coded shards.
pub struct Sharder {
    config: ShardingConfig,
    reed_solomon: ReedSolomon,
}

impl Sharder {
    /// Create new sharder with configuration.
    pub fn new(config: ShardingConfig) -> Result<Self, ShardingError> {
        config.validate()?;

        let reed_solomon =
            ReedSolomon::new(config.data_shards, config.parity_shards).map_err(|e| {
                ShardingError::ShardingFailed(format!("Failed to create Reed-Solomon codec: {e}"))
            })?;

        Ok(Self {
            config,
            reed_solomon,
        })
    }

    /// Create sharder with default configuration.
    #[allow(clippy::should_implement_trait)]
    pub fn default() -> Result<Self, ShardingError> {
        Self::new(ShardingConfig::default())
    }

    /// Shard data into data + parity shards.
    pub fn shard(&self, data: &[u8]) -> Result<(Vec<Shard>, ShardingStats), ShardingError> {
        let start = std::time::Instant::now();

        // Calculate shard size (round up)
        let shard_size = data.len().div_ceil(self.config.data_shards);
        let padded_size = shard_size * self.config.data_shards;

        // Pad data to align with shard boundaries
        let mut padded_data = data.to_vec();
        let original_len = data.len();
        padded_data.resize(padded_size, 0);

        // Create Reed-Solomon shard buffers
        let mut rs_shards: Vec<Vec<u8>> = (0..self.config.data_shards)
            .map(|i| {
                let start_idx = i * shard_size;
                let end_idx = start_idx + shard_size;
                padded_data[start_idx..end_idx].to_vec()
            })
            .collect();

        // Add empty parity shard buffers
        for _ in 0..self.config.parity_shards {
            rs_shards.push(vec![0u8; shard_size]);
        }

        // Encode using Reed-Solomon to generate parity shards
        self.reed_solomon.encode(&mut rs_shards).map_err(|e| {
            ShardingError::ShardingFailed(format!("Reed-Solomon encoding failed: {e}"))
        })?;

        // Convert to Shard structs with metadata
        let mut shards = Vec::with_capacity(self.config.total_shards());

        for (i, shard_data) in rs_shards.into_iter().enumerate() {
            let is_parity = i >= self.config.data_shards;

            let metadata = ShardMetadata {
                index: i,
                is_parity,
                size: shard_data.len(),
                original_size: if !is_parity && i == self.config.data_shards - 1 {
                    // Last data shard stores the TOTAL original data length
                    // so reconstruct() can truncate padding exactly.
                    original_len
                } else {
                    shard_data.len()
                },
                hash: Shard::calculate_hash(&shard_data),
            };

            shards.push(Shard {
                data: shard_data,
                metadata,
            });
        }

        let total_size: usize = shards.iter().map(|s| s.data.len()).sum();
        let duration_ms = start.elapsed().as_millis() as u64;

        let stats = ShardingStats::calculate(
            original_len,
            total_size,
            self.config.data_shards,
            self.config.parity_shards,
            duration_ms,
        );

        Ok((shards, stats))
    }

    /// Reconstruct data from shards (requires at least data_shards available).
    ///
    /// Only the last data shard records the original length, so it must be
    /// among `shards`. Without it, use [`Self::reconstruct_sized`].
    pub fn reconstruct(&self, shards: &[Shard]) -> Result<Vec<u8>, ShardingError> {
        let last_data_shard = self.config.data_shards - 1;
        let original_size = shards
            .iter()
            .find(|s| !s.metadata.is_parity && s.metadata.index == last_data_shard)
            .map(|s| s.metadata.original_size)
            .ok_or_else(|| {
                ShardingError::ShardingFailed(format!(
                    "shard {last_data_shard} is missing, and only it records the original length"
                ))
            })?;
        self.reconstruct_sized(shards, original_size)
    }

    /// Reconstruct `original_size` bytes from any `data_shards` of the shards.
    pub fn reconstruct_sized(
        &self,
        shards: &[Shard],
        original_size: usize,
    ) -> Result<Vec<u8>, ShardingError> {
        // Verify we have enough shards
        if shards.len() < self.config.data_shards {
            return Err(ShardingError::ShardingFailed(format!(
                "Not enough shards for reconstruction: have {}, need {}",
                shards.len(),
                self.config.data_shards
            )));
        }

        // Verify shard integrity
        for shard in shards {
            if !shard.verify() {
                return Err(ShardingError::ShardingFailed(format!(
                    "Shard {} failed integrity check",
                    shard.metadata.index
                )));
            }
        }

        // Create shard array with Options for missing shards
        let mut rs_shards: Vec<Option<Vec<u8>>> = vec![None; self.config.total_shards()];

        // Fill in available shards. The index may come from a peer.
        for shard in shards {
            let index = shard.metadata.index;
            let slot = rs_shards.get_mut(index).ok_or_else(|| {
                ShardingError::ShardingFailed(format!("shard index {index} is out of range"))
            })?;
            *slot = Some(shard.data.clone());
        }

        // Reconstruct missing shards using Reed-Solomon
        self.reed_solomon.reconstruct(&mut rs_shards).map_err(|e| {
            ShardingError::ShardingFailed(format!("Reed-Solomon reconstruction failed: {e}"))
        })?;

        // Combine data shards back into original data
        let mut reconstructed = Vec::new();

        for (i, rs_shard) in rs_shards.iter().enumerate().take(self.config.data_shards) {
            if let Some(shard_data) = rs_shard {
                reconstructed.extend_from_slice(shard_data);
            } else {
                return Err(ShardingError::ShardingFailed(format!(
                    "Failed to reconstruct data shard {i}"
                )));
            }
        }

        if original_size > reconstructed.len() {
            return Err(ShardingError::ShardingFailed(format!(
                "shards hold {} bytes, fewer than the recorded {original_size}",
                reconstructed.len()
            )));
        }

        // Trim to original size (remove padding)
        reconstructed.truncate(original_size);

        Ok(reconstructed)
    }

    /// Get sharding configuration.
    pub fn config(&self) -> &ShardingConfig {
        &self.config
    }
}

#[cfg(test)]
#[path = "tests/sharding.rs"]
mod tests;
