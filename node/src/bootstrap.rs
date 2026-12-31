// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Node bootstrap and resume logic -- genesis block creation and state recovery.

use anyhow::{Context, Result};
use tracing::{info, warn};

use blockmatrix::blockchain::block::{Block, BlockAssetEntry, StoragePointer};
use blockmatrix::blockchain::node_chain::NodeBlockchain;
use blockmatrix::bootstrap::{LocalhostCertificate, NodeBootstrap};
use blockmatrix::create_os_abstraction;
use blockmatrix::identity::FalconIdentity;
use blockmatrix::matrix::coordinate::MatrixCoordinate;
use blockmatrix::persistence::{BlockQuery, PersistenceConfig, PersistenceManager};
use blockmatrix::proof_of_state::genesis_proof::{
    evaluate_continuity, recorded_fingerprint_hex, ContinuityDecision,
};
use blockmatrix::{AssetRegistration, StateProof};
use catalog::CatalogRegistry;
use trustchain::identity::KeyRotationEntry;

use crate::hardware::{
    assess_hardware_assets, build_hardware_state_proof, build_identity_asset_registration,
};

/// Minimum independent hardware sources required under `--require-hardware-auth`.
const MIN_HARDWARE_SOURCES: usize = 2;

/// Verify the live device matches the device recorded in the genesis block.
///
/// Device-auth invariant: a copied identity directory carried to a different
/// physical machine will produce a DIFFERENT live fingerprint than the one
/// recorded at genesis on the original machine. Under `--require-hardware-auth`
/// this hard-fails startup, rejecting the copy.
///
/// The device fingerprint is always captured; enforcement is gated by
/// `require_hardware_auth` so a normal dev run keeps working.
fn verify_device_continuity(genesis_block: &Block, require_hardware_auth: bool) -> Result<()> {
    let os = match create_os_abstraction() {
        Ok(os) => os,
        Err(e) => {
            if require_hardware_auth {
                anyhow::bail!(
                    "--require-hardware-auth: OS abstraction unavailable, cannot verify device continuity: {e}"
                );
            }
            warn!("Device continuity check skipped (no OS abstraction): {e}");
            return Ok(());
        }
    };

    let live = os.device_fingerprint();
    let live_hex = live.hex();

    let recorded = genesis_block
        .entries
        .first()
        .and_then(|e| recorded_fingerprint_hex(&e.state_proof));

    // Pure decision (unit-tested in genesis_proof) — the reject-a-copy
    // behaviour lives there; this only reports + enforces.
    let decision = evaluate_continuity(recorded.as_deref(), &live_hex);
    let short = |s: &str| hypermesh_lib::shorten(s, 16).to_string();

    if decision.permits_startup(require_hardware_auth) {
        match &decision {
            ContinuityDecision::Match => info!(
                "Device continuity OK: live fingerprint {}... matches genesis ({} sources)",
                short(&live_hex),
                live.source_count
            ),
            ContinuityDecision::Mismatch { recorded, .. } => warn!(
                "Device continuity FAILED: live fingerprint {}... != genesis {}... \
                 (copied identity on a different machine?) — allowed \
                 (run with --require-hardware-auth to enforce)",
                short(&live_hex),
                short(recorded)
            ),
            ContinuityDecision::NoRecordedFingerprint => warn!(
                "Genesis predates the device-auth binding (no recorded fingerprint) \
                 — continuity not enforced"
            ),
        }
        return Ok(());
    }

    // Enforcement on + not a Match → reject startup.
    match decision {
        ContinuityDecision::Mismatch { recorded, .. } => anyhow::bail!(
            "Device continuity FAILED: live fingerprint {}... != genesis {}... \
             (copied identity on a different machine?)",
            short(&live_hex),
            short(&recorded)
        ),
        ContinuityDecision::NoRecordedFingerprint => anyhow::bail!(
            "--require-hardware-auth: genesis predates the device-auth binding \
             (no recorded fingerprint); re-genesis required to enforce continuity"
        ),
        ContinuityDecision::Match => unreachable!("Match always permits startup"),
    }
}

/// Enforce the minimum-independent-sources policy under `--require-hardware-auth`.
fn enforce_min_sources(require_hardware_auth: bool) -> Result<()> {
    if !require_hardware_auth {
        return Ok(());
    }
    let os = create_os_abstraction()
        .context("--require-hardware-auth: OS abstraction required for hardware sources")?;
    let fp = os.device_fingerprint();
    if !fp.has_min_sources(MIN_HARDWARE_SOURCES) {
        anyhow::bail!(
            "--require-hardware-auth: only {} independent hardware source(s) available \
             (need >= {}). DMI is often root-only; run as root or drop the flag.",
            fp.source_count,
            MIN_HARDWARE_SOURCES
        );
    }
    info!(
        "Hardware auth: {} independent source(s) satisfy minimum {}",
        fp.source_count, MIN_HARDWARE_SOURCES
    );
    Ok(())
}

pub(crate) async fn resume_node(
    data_dir: &std::path::Path,
    nid: &str,
    identity_dir: &std::path::Path,
    coord: MatrixCoordinate,
    require_hardware_auth: bool,
) -> Result<(NodeBootstrap, std::sync::Arc<PersistenceManager>)> {
    info!(
        "Found persisted state at {}, resuming node",
        data_dir.display()
    );

    enforce_min_sources(require_hardware_auth)?;

    let persistence_config = PersistenceConfig {
        storage_dir: data_dir.to_path_buf(),
        enable_background: true,
        ..PersistenceConfig::default()
    };
    let persistence = std::sync::Arc::new(
        PersistenceManager::new(persistence_config, nid.to_string())
            .await
            .context("failed to initialize persistence manager")?,
    );

    let report = persistence.recover().await.context("recovery failed")?;
    info!(
        "Recovery complete: status={:?}, blocks_recovered={}, wal_replayed={}",
        report.status, report.stats.blocks_recovered, report.stats.wal_entries_replayed,
    );

    let genesis_block = persistence
        .load_block(BlockQuery::ByIndex(0))
        .await
        .context("failed to load genesis block")?
        .ok_or_else(|| anyhow::anyhow!("persisted state exists but genesis block missing"))?;

    // Device-auth continuity gate: reject a copied identity dir on a machine
    // whose live fingerprint does not match the genesis-recorded fingerprint.
    verify_device_continuity(&genesis_block, require_hardware_auth)?;

    let stats = persistence.get_stats().await;
    let chain_height = stats.block_count.saturating_sub(1);

    let blocks = if chain_height > 0 {
        let mut all_blocks = vec![genesis_block.clone()];
        for idx in 1..=chain_height {
            if let Some(block) = persistence
                .load_block(BlockQuery::ByIndex(idx))
                .await
                .context("failed to load block")?
            {
                all_blocks.push(block);
            }
        }
        all_blocks
    } else {
        vec![genesis_block.clone()]
    };

    info!("Loaded {} blocks from disk", blocks.len());

    // H3: load this node's FALCON identity so the reconstructed chain can sign
    // locally-produced blocks' proof envelopes (single local-write chokepoint).
    // D5: identity lives at the coordinate-independent `identity_dir`, not under
    // the data-dir key.
    let identity = std::sync::Arc::new(
        FalconIdentity::load_or_create(identity_dir)
            .context("failed to load FALCON identity for block signing")?,
    );

    // H3: attach the signer so `add_block` FALCON-signs produced proofs.
    // Block-accept validation uses `default()` StateRequirements — PoStake is
    // AUTHORIZATION (to whom an asset belongs), not a numeric magnitude, so the
    // hardening is the FALCON signature + signer↔owner binding, not a raised
    // stake floor.
    // S3.0/B1: attach the durable block sink so EVERY runtime block
    // (`add_block` / `insert_received_block` / orphan drain) is written
    // through to the WAL + block storage. Before S3.0 only genesis and the
    // hardware block were ever persisted, so everything a running node
    // recorded was lost on the next restart.
    let blockchain = std::sync::Arc::new(
        NodeBlockchain::from_blocks(coord, blocks)
            .map_err(|e| anyhow::anyhow!("failed to reconstruct blockchain: {}", e))?
            .with_signer(identity.clone())
            .with_persistence(persistence.clone()),
    );
    record_key_changes(&blockchain, &identity, identity_dir, coord).await?;

    let cert_path = data_dir.join(nid).join("certificate.json");
    let localhost_cert = if cert_path.exists() {
        let cert_json = std::fs::read_to_string(&cert_path)
            .with_context(|| format!("failed to read {}", cert_path.display()))?;
        serde_json::from_str::<LocalhostCertificate>(&cert_json)
            .context("failed to deserialize certificate")?
    } else {
        warn!("Certificate not found on disk, generating fresh one");
        NodeBootstrap::generate_fresh_certificate()?
    };

    let bootstrap = NodeBootstrap::resume(coord, blockchain, genesis_block, localhost_cert).await?;
    Ok((bootstrap, persistence))
}

pub(crate) async fn fresh_boot(
    data_dir: &std::path::Path,
    nid: &str,
    identity_dir: &std::path::Path,
    coord: MatrixCoordinate,
    device_node_id: &str,
    require_hardware_auth: bool,
) -> Result<(NodeBootstrap, std::sync::Arc<PersistenceManager>)> {
    info!(
        "No persisted state found, initializing fresh node at ({}, {}, {})",
        coord.x, coord.y, coord.z
    );

    // Fail closed on insufficient hardware sources when enforcement is on.
    enforce_min_sources(require_hardware_auth)?;

    // H3: load this node's FALCON identity up front so the fresh chain can
    // FALCON-sign locally-produced block proof envelopes (single local-write
    // signing chokepoint). `FalconIdentity` is not `Clone`, so the downstream
    // hardware-asset registration re-loads it (idempotent `load_or_create`
    // reads the same persisted keys). D5: identity lives at the
    // coordinate-independent `identity_dir`, not under the data-dir key.
    let signer: std::sync::Arc<dyn hypermesh_lib::NodeSigner + Send + Sync> =
        std::sync::Arc::new(FalconIdentity::load_or_create(identity_dir)?);

    // S3.0/B1: the persistence manager is created BEFORE the chain so it can be
    // attached as the chain's durable block sink. Every runtime block then
    // write-throughs to the WAL + block storage instead of living only in
    // memory until the process exits.
    let persistence_config = PersistenceConfig {
        storage_dir: data_dir.to_path_buf(),
        enable_background: true,
        ..PersistenceConfig::default()
    };
    let persistence = std::sync::Arc::new(
        PersistenceManager::new(persistence_config, nid.to_string())
            .await
            .context("failed to initialize persistence manager")?,
    );

    // Genesis bound to the canonical device identity (collapses the three
    // historical node IDs into `device_node_id`). The device fingerprint is
    // captured inside the genesis proofs unconditionally. H3: attach the signer
    // so `add_block` signs produced proofs. B1: attach the block sink so every
    // subsequent block is durable.
    let bootstrap = NodeBootstrap::initialize_with_identity_and_signer(
        coord,
        device_node_id,
        signer,
        Some(persistence.clone()),
    )
    .await?;

    if let Some(fp) = recorded_fp_of(bootstrap.genesis_block()) {
        info!(
            "Genesis device fingerprint recorded: {}... (node_id {}...)",
            hypermesh_lib::shorten(&fp, 16),
            hypermesh_lib::shorten(device_node_id, 16)
        );
    }

    // Genesis is seeded directly into the chain by `from_genesis` and never
    // passes through `insert_block`, so it is still persisted explicitly here.
    persistence
        .save_block(bootstrap.genesis_block())
        .await
        .context("failed to persist genesis block")?;

    let cert_path = data_dir.join(nid).join("certificate.json");
    let cert_json = serde_json::to_string_pretty(bootstrap.localhost_certificate())
        .context("failed to serialize certificate")?;
    std::fs::write(&cert_path, &cert_json)
        .with_context(|| format!("failed to write {}", cert_path.display()))?;

    info!(
        "Persisted genesis block and certificate to {}",
        data_dir.display()
    );

    // === R1/R10: Load identity and assess hardware for genesis asset registration ===
    // D5: identity lives at the coordinate-independent `identity_dir`.
    let falcon_identity = FalconIdentity::load_or_create(identity_dir)?;
    info!(
        "Genesis identity: {}... (FALCON-1024 + Kyber-1024)",
        &falcon_identity.node_id[..16]
    );

    // Collapsed node ID: these proofs use the canonical device node ID, not the
    // coord-derived data-dir alias.
    let proof = build_hardware_state_proof(&falcon_identity.node_id, coord);
    let types = crate::types::open(bootstrap.blockchain(), &proof, Default::default()).await?;
    let recovery = recovery_commitment(identity_dir, &falcon_identity.node_id)?;
    let identity_asset = build_identity_asset_registration(&falcon_identity, recovery);
    register_this_machine(
        data_dir,
        &bootstrap.blockchain(),
        &types,
        identity_asset,
        &proof,
    )
    .await?;

    Ok((bootstrap, persistence))
}

/// Add the changes of the node's key that its chain does not have yet to the history of its identity.
async fn record_key_changes(
    chain: &NodeBlockchain,
    identity: &FalconIdentity,
    identity_dir: &std::path::Path,
    coord: MatrixCoordinate,
) -> Result<()> {
    let changes = hypermesh_lib::sign::changes(&identity.public_key);
    if changes.is_empty() {
        return Ok(());
    }
    let recovery = recovery_commitment(identity_dir, &identity.node_id)?;
    let asset = build_identity_asset_registration(identity, recovery);
    let history = chain.asset_lineage(&asset.content_hash).await;
    let recorded = history.len().saturating_sub(1);
    for change in changes.iter().skip(recorded) {
        let block = chain.get_height().await + 1;
        let entry = KeyRotationEntry::of(change, &identity.kyber_public_key, block);
        let proof = build_hardware_state_proof(&identity.node_id, coord);
        let scope = asset.network_scope.clone();
        chain
            .add_key_rotation_block(&entry, &proof, asset.content_hash, scope)
            .await
            .map_err(|e| anyhow::anyhow!("record the change of the node's key: {e}"))?;
        info!("The change of this node's key is block {block} of its chain");
    }
    Ok(())
}

/// The commitment to this node's own recovery secret, which is made here on the first start.
fn recovery_commitment(identity_dir: &std::path::Path, node_id: &str) -> Result<[u8; 32]> {
    let (secret, new) = trustchain::recovery::recovery_secret(identity_dir)?;
    if new {
        info!(
            "Recovery secret written to {}; keep a copy away from this machine",
            identity_dir
                .join(trustchain::recovery::RECOVERY_SECRET_FILE)
                .display()
        );
    }
    trustchain::recovery::compute_recovery_commitment(&secret, node_id)
}

/// Register the node's identity and hardware as its first assets (R1, R10), each
/// piece of hardware as a value of its system type.
async fn register_this_machine(
    data_dir: &std::path::Path,
    chain: &NodeBlockchain,
    types: &CatalogRegistry,
    registration: AssetRegistration,
    proof: &StateProof,
) -> Result<()> {
    let identity_hash = registration.content_hash;
    let pointer = StoragePointer::Genesis;
    let identity_entry = BlockAssetEntry::new_bound(identity_hash, proof, pointer, registration);
    let mut entries = vec![identity_entry];
    for asset in assess_hardware_assets(data_dir)? {
        match types.check(asset.type_name(), asset.payload()).await {
            Ok(_) => entries.push(asset.entry(proof)),
            Err(e) => warn!("Hardware not registered: {e}"),
        }
    }
    let count = entries.len() - 1;
    let block = chain.add_block(entries).await;
    let block = block.map_err(|e| anyhow::anyhow!("hardware and identity not registered: {e}"))?;
    info!(
        "Registered the node's identity and {count} hardware asset(s) in block #{}",
        block.index
    );
    Ok(())
}

/// Read the device fingerprint hex recorded in a genesis block (for logging).
fn recorded_fp_of(genesis_block: &Block) -> Option<String> {
    genesis_block
        .entries
        .first()
        .and_then(|e| recorded_fingerprint_hex(&e.state_proof))
}
