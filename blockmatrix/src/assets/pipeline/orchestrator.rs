// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Pipeline Orchestrator - Complete asset processing workflow
//!
//! Coordinates all pipeline stages: Compression → Encryption → Sharding → Distribution

use crate::assets::pipeline::{
    AesKey, Asset, CompressionConfig, CompressionStats, Compressor, DistributedAsset,
    DistributionConfig, DistributionStats, EncryptionConfig, EncryptionStats, Encryptor,
    PipelineResult, Shard, Sharder, ShardingConfig, ShardingStats,
};
use serde::{Deserialize, Serialize};

/// Complete pipeline configuration
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PipelineConfig {
    /// Compression configuration
    pub compression: CompressionConfig,
    /// Encryption configuration
    pub encryption: EncryptionConfig,
    /// Sharding configuration
    pub sharding: ShardingConfig,
    /// Distribution configuration
    pub distribution: DistributionConfig,
    /// Enable pipeline stages
    pub stages_enabled: PipelineStages,
}

/// Pipeline stages enable/disable flags
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PipelineStages {
    pub compression: bool,
    pub encryption: bool,
    pub sharding: bool,
    pub distribution: bool,
}

impl Default for PipelineStages {
    fn default() -> Self {
        Self {
            compression: true,
            encryption: true,
            sharding: true,
            distribution: true,
        }
    }
}

/// Decryption material stored alongside processed asset.
///
/// For Kyber-1024 (quantum-resistant): stores the KEM ciphertext, nonce,
/// original size, and the Kyber secret key needed for decapsulation.
///
/// For plain AES-256-GCM (fallback): stores the symmetric key and nonce.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum DecryptionKey {
    /// Kyber-1024 KEM + AES-256-GCM (quantum-resistant path)
    Kyber {
        /// Kyber KEM ciphertext (needed for decapsulation)
        #[serde(with = "crate::text_bytes")]
        ciphertext_kem: Vec<u8>,
        /// AES-GCM nonce used during encryption
        #[serde(with = "crate::text_bytes")]
        nonce: Vec<u8>,
        /// Pre-encryption size in bytes
        original_size: usize,
        /// Kyber-1024 secret key bytes (for decapsulation)
        #[serde(with = "crate::text_bytes")]
        secret_key: Vec<u8>,
    },
    /// Plain AES-256-GCM (non-quantum fallback)
    Aes(AesKey),
    /// Segment-oriented encryption with HKDF key derivation.
    /// One Kyber KEM per asset, BLAKE3-HKDF per segment.
    KyberSegmented {
        /// Kyber KEM ciphertext for decapsulation
        #[serde(with = "crate::text_bytes")]
        ciphertext_kem: Vec<u8>,
        /// Kyber secret key
        #[serde(with = "crate::text_bytes")]
        secret_key: Vec<u8>,
        /// Number of segments
        segment_count: u32,
        /// Original uncompressed asset size
        original_size: u64,
    },
}

/// Processed asset with all metadata
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessedAsset {
    /// Original asset ID
    pub asset_id: String,
    /// BLAKE3(Brotli(A)) — content hash of compressed asset, the blockchain address
    pub content_hash: [u8; 32],
    /// BLAKE3(P(A)) — content hash of the proof, the proof's blockchain address
    pub proof_hash: [u8; 32],
    /// Shards of the encrypted blob
    pub shards: Vec<Shard>,
    /// Decryption material for the whole compressed blob
    pub decryption_key: DecryptionKey,
    /// Distribution information
    pub distributed: DistributedAsset,
    /// Complete pipeline statistics
    pub stats: PipelineStats,
}

/// Complete pipeline statistics
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PipelineStats {
    /// Compression statistics
    pub compression: CompressionStats,
    /// Encryption statistics
    pub encryption: EncryptionStats,
    /// Sharding statistics
    pub sharding: ShardingStats,
    /// Distribution statistics
    pub distribution: DistributionStats,
    /// Total pipeline duration (ms)
    pub total_duration_ms: u64,
    /// Total throughput (MB/s)
    pub total_throughput_mbps: f64,
    /// Original asset size
    pub original_size: usize,
    /// Final total size (all shards)
    pub final_size: usize,
}

impl PipelineStats {
    /// Calculate total throughput
    fn calculate_throughput(original_size: usize, duration_ms: u64) -> f64 {
        if duration_ms > 0 {
            (original_size as f64 / (1024.0 * 1024.0)) / (duration_ms as f64 / 1000.0)
        } else if original_size > 0 {
            // If duration is too small to measure, use a minimum of 0.001ms (1 microsecond)
            (original_size as f64 / (1024.0 * 1024.0)) / 0.001
        } else {
            0.0
        }
    }
}

/// Asset processing pipeline
///
/// Produces content-addressed shards (Compress → Encrypt → Shard). It does
/// NOT decide placement: WHERE shards live requires the live PoS-eligible peer
/// set and their proximity coordinates, which the pipeline (a pure, offline
/// transform) does not have. Placement is the store path's concern — see
/// [`crate::network::placement`] and the single placement authority
/// [`crate::distribution::distribute_shards_pos_aware`]. `ProcessedAsset`
/// therefore carries an always-empty `DistributedAsset` (P4).
pub struct AssetPipeline {
    pub(super) config: PipelineConfig,
    pub(super) compressor: Compressor,
    pub(super) encryptor: Encryptor,
    pub(super) sharder: Sharder,
}

impl AssetPipeline {
    /// Create new pipeline with configuration
    pub fn new(config: PipelineConfig) -> PipelineResult<Self> {
        let compressor = Compressor::new(config.compression.clone());
        let encryptor = Encryptor::new(config.encryption.clone());
        let sharder = Sharder::new(config.sharding.clone())?;

        Ok(Self {
            config,
            compressor,
            encryptor,
            sharder,
        })
    }

    /// Create pipeline with default configuration
    #[allow(clippy::should_implement_trait)]
    pub fn default() -> PipelineResult<Self> {
        Self::new(PipelineConfig::default())
    }

    /// Process asset through complete pipeline
    ///
    /// Pipeline order per §3 R3:
    /// 1. Compress (Brotli)
    /// 2. Hash: H = BLAKE3(compressed) — content address
    /// 3. Proof: P = PoS(A) — four-proof state proof for asset
    /// 4. Proof hash: PH = BLAKE3(P) — proof content address
    /// 5. Encrypt (Kyber-1024 KEM + AES-256-GCM, whole blob)
    /// 6. Shard (Reed-Solomon)
    /// 7. Distribute (tensor-based placement)
    ///
    /// Ledger entry: L = { H, PH, shard_locations }
    ///
    /// Defaults to the encrypting (Private) path. For Public/Anonymous assets
    /// use [`process_asset_with_privacy`](Self::process_asset_with_privacy),
    /// which produces content-addressed *cleartext* shards (no key to custody).
    pub async fn process_asset(&self, asset: Asset) -> PipelineResult<ProcessedAsset> {
        self.process_asset_inner(asset, true).await
    }

    /// Process an asset honoring its `PrivacyMode` for the encryption stage.
    ///
    /// Encryption gating (R8/R9): Private assets are encrypted (Kyber-1024 KEM
    /// and AES-256-GCM whole-blob) so the key must be custodied and wrapped
    /// per-recipient. Public and Anonymous assets are torrent-style —
    /// content-addressed **cleartext** shards protected by BLAKE3 integrity
    /// and PoS-gated fetch, with NO decryption key. This removes the
    /// "the key must reach everyone" contradiction for open assets.
    pub async fn process_asset_with_privacy(
        &self,
        asset: Asset,
        privacy_mode: hypermesh_lib::PrivacyMode,
    ) -> PipelineResult<ProcessedAsset> {
        // Only Private (bounded, tracked) assets are encrypted. Public and
        // Anonymous (unbounded scope) assets are stored as cleartext shards.
        let encrypt = privacy_mode.scope == hypermesh_lib::AccessScope::Bounded;
        self.process_asset_inner(asset, encrypt).await
    }

    /// Core pipeline implementation shared by the public entry points.
    ///
    /// `encrypt` gates the whole-blob encryption stage independently of
    /// `stages_enabled.encryption`: when `false`, shards are cleartext and the
    /// returned `decryption_key` is an inert placeholder (never used because
    /// callers signal cleartext via an absent key envelope on disk).
    async fn process_asset_inner(
        &self,
        asset: Asset,
        encrypt: bool,
    ) -> PipelineResult<ProcessedAsset> {
        let start = std::time::Instant::now();
        let original_size = asset.data.len();

        tracing::info!(
            "Starting pipeline for asset {} ({} bytes, encrypt={})",
            asset.id,
            original_size,
            encrypt,
        );

        // Stage 1: Compress (Brotli)
        let (compressed_data, compression_stats) = if self.config.stages_enabled.compression {
            tracing::debug!("Stage 1: Compress");
            self.compressor.compress(&asset.data)?
        } else {
            (asset.data.clone(), CompressionStats::default())
        };

        tracing::info!(
            "Compressed: {} bytes -> {} bytes (ratio: {:.2})",
            compression_stats.original_size,
            compression_stats.compressed_size,
            compression_stats.ratio
        );

        // Stage 2: Hash — H = BLAKE3(Brotli(A))
        // Content address of the compressed asset. This is the blockchain identifier.
        let content_hash: [u8; 32] = *blake3::hash(&compressed_data).as_bytes();
        tracing::info!("Content hash: {}", hex::encode(&content_hash[..8]));

        // Stage 3: Proof — P = PoS(A)
        // Generate a state proof for this asset. The proof attests WHO/WHEN/WHERE/WHAT.
        // For now we hash the asset metadata as a placeholder — the full PoS integration
        // requires the caller to provide a StateProofProvider.
        let proof_data = {
            let mut hasher = blake3::Hasher::new();
            hasher.update(b"proof-of-state:");
            hasher.update(asset.id.as_bytes());
            hasher.update(&content_hash);
            hasher.finalize().as_bytes().to_vec()
        };

        // Stage 4: Proof hash — PH = BLAKE3(P(A))
        // Content address of the proof itself.
        let proof_hash: [u8; 32] = *blake3::hash(&proof_data).as_bytes();
        tracing::info!("Proof hash: {}", hex::encode(&proof_hash[..8]));

        // Stage 5: Encrypt (whole blob)
        // Encrypt the entire compressed blob, NOT per-shard.
        // Uses Kyber-1024 KEM + AES-256-GCM when quantum_resistant is true,
        // otherwise falls back to plain AES-256-GCM.
        let (encrypted_blob, decryption_key, encryption_stats) =
            if self.config.stages_enabled.encryption && encrypt {
                tracing::debug!("Stage 5: Encrypt (whole blob)");
                if self.config.encryption.quantum_resistant {
                    let keypair = self.encryptor.generate_keypair()?;
                    // Whoever keeps a shard sees its size.
                    let compressed_size = compressed_data.len();
                    let mut padded = compressed_data;
                    padded.resize(padded_size(compressed_size), 0);
                    let (result, stats) = self.encryptor.encrypt(&padded, &keypair.public_key)?;
                    let dk = DecryptionKey::Kyber {
                        ciphertext_kem: result.ciphertext_kem,
                        nonce: result.nonce,
                        original_size: compressed_size,
                        secret_key: keypair.secret_key,
                    };
                    (result.encrypted_data, dk, stats)
                } else {
                    let key = self.encryptor.generate_aes_key()?;
                    let (encrypted, stats) = self.encryptor.encrypt_aes(&compressed_data, &key)?;
                    (encrypted.ciphertext, DecryptionKey::Aes(key), stats)
                }
            } else {
                let key = self.encryptor.generate_aes_key()?;
                (
                    compressed_data,
                    DecryptionKey::Aes(key),
                    EncryptionStats::default(),
                )
            };

        tracing::info!(
            "Encrypted: {} bytes -> {} bytes",
            encryption_stats.original_size,
            encryption_stats.encrypted_size
        );

        // Stage 6: Shard (Reed-Solomon)
        // Shard the encrypted blob into erasure-coded pieces.
        // When the pipeline config uses the default RS(10,4) AND the asset
        // size warrants different parameters, we use adaptive RS (R14).
        let (shards, sharding_stats) = if self.config.stages_enabled.sharding {
            tracing::debug!("Stage 6: Shard");
            // The number of shards tells their keepers no more than their size does.
            let size = if encrypt {
                encrypted_blob.len()
            } else {
                original_size
            };
            let adaptive_config = ShardingConfig::adaptive_for_size(size as u64);
            let use_adaptive = self.config.sharding.data_shards
                == ShardingConfig::default().data_shards
                && self.config.sharding.parity_shards == ShardingConfig::default().parity_shards;

            if use_adaptive
                && (adaptive_config.data_shards != self.config.sharding.data_shards
                    || adaptive_config.parity_shards != self.config.sharding.parity_shards)
            {
                tracing::info!(
                    "Adaptive RS: RS({},{}) for {} bytes (R14)",
                    adaptive_config.data_shards,
                    adaptive_config.parity_shards,
                    original_size,
                );
                let adaptive_sharder = Sharder::new(adaptive_config)?;
                adaptive_sharder.shard(&encrypted_blob)?
            } else {
                self.sharder.shard(&encrypted_blob)?
            }
        } else {
            // No sharding - create single shard
            let metadata = crate::assets::pipeline::sharding::ShardMetadata {
                index: 0,
                is_parity: false,
                size: encrypted_blob.len(),
                original_size: encrypted_blob.len(),
                hash: hex::encode(&encrypted_blob),
            };
            let shard = Shard {
                data: encrypted_blob,
                metadata,
            };
            (vec![shard], ShardingStats::default())
        };

        tracing::info!(
            "Sharded: {} data shards + {} parity shards",
            sharding_stats.data_shards,
            sharding_stats.parity_shards
        );

        // Stage 7: Distribute — placement is NOT computed here.
        //
        // P4: the pipeline no longer fabricates matrix positions. Placement
        // (WHERE) requires the live PoS-eligible peer set + proximity
        // coordinates, which only the store path has. The carrier is filled
        // empty; the store path computes real placements via
        // `crate::network::placement::place_shards` →
        // `crate::distribution::distribute_shards_pos_aware`.
        let distributed = DistributedAsset {
            asset_id: asset.id.clone(),
            placements: vec![],
            metadata: crate::assets::pipeline::distribution::DistributionMetadata {
                total_shards: shards.len(),
                networks_used: 0,
                avg_shard_distance: 0.0,
                quality_score: 0.0,
                distributed_at: chrono::Utc::now().timestamp(),
            },
        };
        let distribution_stats = DistributionStats::default();

        // Calculate total statistics
        let total_duration_ms = start.elapsed().as_millis() as u64;
        let final_size: usize = shards.iter().map(|s| s.data.len()).sum();

        let stats = PipelineStats {
            compression: compression_stats,
            encryption: encryption_stats,
            sharding: sharding_stats,
            distribution: distribution_stats,
            total_duration_ms,
            total_throughput_mbps: PipelineStats::calculate_throughput(
                original_size,
                total_duration_ms,
            ),
            original_size,
            final_size,
        };

        tracing::info!(
            "Pipeline complete: {} bytes -> {} bytes in {} ms ({:.2} MB/s)",
            stats.original_size,
            stats.final_size,
            stats.total_duration_ms,
            stats.total_throughput_mbps
        );

        Ok(ProcessedAsset {
            asset_id: asset.id,
            content_hash,
            proof_hash,
            shards,
            decryption_key,
            distributed,
            stats,
        })
    }

    /// Get pipeline configuration
    pub fn config(&self) -> &PipelineConfig {
        &self.config
    }
}

/// What the cipher adds to what it encrypts.
const TAG: usize = 16;
/// Four shards of one block on disk each: nothing smaller takes less room there.
const SMALLEST: usize = 16 * 1024;

/// The size that `size` bytes are padded to before they are encrypted, so that all but a few
/// leading digits of it are hidden. It adds no more than an eighth (the scheme is Padmé).
fn padded_size(size: usize) -> usize {
    let sealed = (size + TAG).max(SMALLEST);
    let digits = sealed.ilog2();
    let hidden = digits - (digits.ilog2() + 1);
    sealed.next_multiple_of(1 << hidden) - TAG
}

#[cfg(test)]
#[path = "tests/orchestrator.rs"]
mod tests;
