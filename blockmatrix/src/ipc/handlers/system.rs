// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Phase J.1 — System update IPC handlers.
//!
//! Surfaces foundation-published release feed entries via two methods:
//!
//! - `system.check_update` — reads from
//!   [`ReleaseFeedSubscriber::latest_for_channel`] and compares against
//!   the running daemon's `CARGO_PKG_VERSION`. Returns `up_to_date` if
//!   no entry or the cached version equals the running version, or
//!   `available_version` with release-notes URL otherwise.
//! - `system.apply_update` — orchestrates a binary swap workflow.
//!   Alpha-default: returns `not configured` unless the subscriber is
//!   wired AND a candidate entry actually exists for the requested
//!   version. When an entry exists the handler:
//!     1. Re-verifies the release's FALCON-1024 signature against the
//!        subscriber's configured foundation public key.
//!     2. Checks protocol-version compatibility (major must match the
//!        running daemon — reuses P6's
//!        [`crate::ipc::protocol::protocol_versions_compatible`]).
//!     3. Gates on `requires_min_version` (refuses a jump that skips a
//!        required compatibility step).
//!     4. Stages the binary to a temp path, verifies its SHA-256 against
//!        the signed `binary_hashes`, and atomically renames it over the
//!        target, preserving all DURABLE state.
//!     5. Schedules a restart (the daemon handles SIGTERM gracefully).
//!
//!   On signature failure or version-incompatibility it returns an error
//!   and `applied` never becomes `true`.
//!
//! See `papers/HYPERMESH.md` Phase J for the upgrade-substrate
//! commitment.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::ipc::handler::RequestHandler;
use crate::ipc::protocol::{
    protocol_versions_compatible, RpcError, INTERNAL_ERROR, INVALID_PARAMS, IPC_PROTOCOL_VERSION,
    PROTOCOL_VERSION_MISMATCH,
};
use crate::ipc::state::DaemonState;
use crate::release_feed::{
    compare_versions, ReleaseChannel, ReleaseFeedEntry, ReleaseFeedSubscriber,
};

const DEFAULT_TARGET_TRIPLE: &str = "x86_64-unknown-linux-musl";

/// Outcome of staging + swapping a verified release binary.
///
/// Separated from the RPC handler so the verify+stage+swap logic is unit-testable
/// without a live IPC round-trip. `restart_scheduled` is `false` in tests (no
/// candidate binary), `true` in production once the atomic rename succeeds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SwapOutcome {
    /// Absolute path the new binary was installed to.
    pub installed_to: PathBuf,
    /// Whether a restart was scheduled after a successful swap.
    pub restart_scheduled: bool,
}

/// Errors from the verify → version-gate → stage → swap pipeline.
#[derive(Debug)]
pub(crate) enum ApplyUpdateError {
    /// The release's FALCON signature did not verify against the foundation key.
    SignatureInvalid,
    /// The daemon has no foundation public key configured (cannot verify).
    NoFoundationKey,
    /// The release's major protocol version is incompatible with the daemon.
    VersionIncompatible { release: String, daemon: String },
    /// `requires_min_version` is newer than the running daemon — the jump would
    /// skip a required compatibility step.
    MinVersionUnmet { requires: String, running: String },
    /// The staged binary's SHA-256 did not match the signed hash.
    HashMismatch { expected: String, actual: String },
    /// A filesystem operation (download/stage/rename) failed.
    Io(String),
}

/// Verify a release entry against the foundation key, then gate it on protocol
/// compatibility and `requires_min_version`. Pure and testable: performs NO
/// filesystem I/O.
pub(crate) fn verify_and_gate(
    entry: &ReleaseFeedEntry,
    foundation_pubkey: Option<&[u8]>,
    running_version: &str,
) -> Result<(), ApplyUpdateError> {
    // 1. Signature must verify against the configured foundation key.
    let pubkey = foundation_pubkey.ok_or(ApplyUpdateError::NoFoundationKey)?;
    entry
        .verify(pubkey)
        .map_err(|_| ApplyUpdateError::SignatureInvalid)?;

    // 2. Major protocol version must match the running daemon (P6 rule).
    if !protocol_versions_compatible(&entry.version, running_version) {
        return Err(ApplyUpdateError::VersionIncompatible {
            release: entry.version.clone(),
            daemon: running_version.to_string(),
        });
    }

    // 3. requires_min_version must not be newer than the running daemon — a jump
    //    that skips a required compatibility step is refused.
    if let Some(ref min) = entry.requires_min_version {
        if compare_versions(running_version, min) == std::cmp::Ordering::Less {
            return Err(ApplyUpdateError::MinVersionUnmet {
                requires: min.clone(),
                running: running_version.to_string(),
            });
        }
    }

    Ok(())
}

/// Stage a candidate binary and atomically swap it over `target`, verifying its
/// SHA-256 against `expected_hash` first. The caller must have already run
/// [`verify_and_gate`].
///
/// Safety: the new binary is written to a sibling temp path, fsync'd, hash-checked,
/// then `rename`d over the target (atomic on the same filesystem). Durable state
/// (blockchain, identity DER, matrix snapshots, WAL) lives elsewhere and is never
/// touched. `schedule_restart` is invoked only after a successful rename.
pub(crate) fn stage_and_swap(
    candidate_bytes: &[u8],
    expected_hash: &str,
    target: &Path,
    schedule_restart: impl FnOnce(),
) -> Result<SwapOutcome, ApplyUpdateError> {
    // Hash the candidate before it touches the target path.
    let actual_hash = sha256_hex(candidate_bytes);
    if !actual_hash.eq_ignore_ascii_case(expected_hash) {
        return Err(ApplyUpdateError::HashMismatch {
            expected: expected_hash.to_string(),
            actual: actual_hash,
        });
    }

    let dir = target.parent().unwrap_or_else(|| Path::new("."));
    let staging = dir.join(format!(".hypermesh-upgrade-staging-{}", std::process::id()));

    // Write → fsync → set executable → atomic rename over the target.
    write_and_sync(&staging, candidate_bytes)
        .map_err(|e| ApplyUpdateError::Io(format!("stage write failed: {e}")))?;
    make_executable(&staging)
        .map_err(|e| ApplyUpdateError::Io(format!("chmod +x staging failed: {e}")))?;
    std::fs::rename(&staging, target).map_err(|e| {
        // Best-effort cleanup of the staging file on rename failure.
        let _ = std::fs::remove_file(&staging);
        ApplyUpdateError::Io(format!(
            "atomic rename over {} failed: {e}",
            target.display()
        ))
    })?;

    schedule_restart();
    Ok(SwapOutcome {
        installed_to: target.to_path_buf(),
        restart_scheduled: true,
    })
}

/// SHA-256 hex digest (matches the `binary_hashes` encoding in the release feed).
fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// Write `bytes` to `path`, flushing and fsync'ing before returning.
fn write_and_sync(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut f = std::fs::File::create(path)?;
    f.write_all(bytes)?;
    f.flush()?;
    f.sync_all()?;
    Ok(())
}

/// Mark `path` executable (owner rwx, group/other rx) on Unix; no-op elsewhere.
fn make_executable(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(path)?.permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(path, perms)?;
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}

/// Parse the optional `channel` parameter; defaults to `stable`.
fn parse_channel(params: &serde_json::Value) -> Result<ReleaseChannel, RpcError> {
    match params.get("channel").and_then(|v| v.as_str()) {
        None => Ok(ReleaseChannel::Stable),
        Some(s) => ReleaseChannel::parse(s).ok_or_else(|| RpcError {
            code: INVALID_PARAMS,
            message: format!("invalid channel '{}': expected stable|beta|nightly", s),
            data: None,
        }),
    }
}

/// Register `system.check_update` and `system.apply_update`.
pub fn register(handler: &mut RequestHandler, state: &Arc<DaemonState>) {
    register_check_update(handler, state);
    register_apply_update(handler, state);
}

fn register_check_update(handler: &mut RequestHandler, state: &Arc<DaemonState>) {
    let s = state.clone();
    handler.register(
        "system.check_update",
        Arc::new(move |params| {
            let s = s.clone();
            Box::pin(async move {
                let channel = parse_channel(&params)?;
                let current_version = IPC_PROTOCOL_VERSION.to_string();

                let subscriber: Arc<ReleaseFeedSubscriber> = match s.release_feed_subscriber.clone()
                {
                    Some(sub) => sub,
                    None => {
                        return Ok(serde_json::json!({
                            "up_to_date": true,
                            "current_version": current_version,
                            "channel": channel.as_str(),
                            "note": "release feed not configured (alpha-default inert)",
                        }));
                    }
                };

                let latest = subscriber.latest_for_channel(channel).await;
                match latest {
                    None => Ok(serde_json::json!({
                        "up_to_date": true,
                        "current_version": current_version,
                        "channel": channel.as_str(),
                    })),
                    Some(entry) if entry.version == current_version => Ok(serde_json::json!({
                        "up_to_date": true,
                        "current_version": current_version,
                        "channel": channel.as_str(),
                    })),
                    Some(entry) => Ok(serde_json::json!({
                        "up_to_date": false,
                        "available_version": entry.version,
                        "current_version": current_version,
                        "channel": channel.as_str(),
                        "release_notes_url": entry.release_notes_url,
                        "breaking_changes": entry.breaking_changes,
                        "requires_min_version": entry.requires_min_version,
                    })),
                }
            })
        }),
    );
}

fn register_apply_update(handler: &mut RequestHandler, state: &Arc<DaemonState>) {
    let s = state.clone();
    handler.register(
        "system.apply_update",
        Arc::new(move |params| {
            let s = s.clone();
            Box::pin(async move { apply_update_impl(&s, params).await })
        }),
    );
}

/// Map an [`ApplyUpdateError`] to a JSON-RPC error. Signature failure and
/// version-incompatibility are `INVALID_PARAMS`/`PROTOCOL_VERSION_MISMATCH` so a
/// caller can distinguish "you asked for the wrong thing" from an internal fault.
fn apply_error_to_rpc(e: ApplyUpdateError) -> RpcError {
    match e {
        ApplyUpdateError::SignatureInvalid => RpcError {
            code: INVALID_PARAMS,
            message: "release signature failed FALCON-1024 verification; refusing to apply".into(),
            data: None,
        },
        ApplyUpdateError::NoFoundationKey => RpcError {
            code: INTERNAL_ERROR,
            message: "no foundation public key configured; cannot verify release".into(),
            data: None,
        },
        ApplyUpdateError::VersionIncompatible { release, daemon } => RpcError {
            code: PROTOCOL_VERSION_MISMATCH,
            message: format!(
                "release {release} is protocol-incompatible with daemon {daemon} \
                 (major version differs); refusing to apply"
            ),
            data: None,
        },
        ApplyUpdateError::MinVersionUnmet { requires, running } => RpcError {
            code: INVALID_PARAMS,
            message: format!(
                "release requires_min_version {requires} is newer than running {running}; \
                 upgrade to the required compatibility step first"
            ),
            data: None,
        },
        ApplyUpdateError::HashMismatch { expected, actual } => RpcError {
            code: INVALID_PARAMS,
            message: format!(
                "staged binary hash {actual} does not match signed hash {expected}; \
                 refusing to swap"
            ),
            data: None,
        },
        ApplyUpdateError::Io(msg) => RpcError {
            code: INTERNAL_ERROR,
            message: format!("binary swap failed: {msg}"),
            data: None,
        },
    }
}

/// Core of `system.apply_update`. Split out so both the handler closure and the
/// tests can call it directly.
async fn apply_update_impl(
    s: &Arc<DaemonState>,
    params: serde_json::Value,
) -> Result<serde_json::Value, RpcError> {
    let target_version = params
        .get("version")
        .and_then(|v| v.as_str())
        .ok_or_else(|| RpcError {
            code: INVALID_PARAMS,
            message: "missing 'version' parameter".into(),
            data: None,
        })?
        .to_string();
    let channel = parse_channel(&params)?;

    let subscriber = s.release_feed_subscriber.clone().ok_or_else(|| RpcError {
        code: INTERNAL_ERROR,
        message: "release feed not configured (alpha-default inert); set \
                  release_feed_subscriber on daemon startup to opt-in"
            .into(),
        data: None,
    })?;

    // Find an entry matching channel+version.
    let entries = subscriber.all_versions().await;
    let entry = entries
        .into_iter()
        .find(|e| e.channel == channel && e.version == target_version)
        .ok_or_else(|| RpcError {
            code: INVALID_PARAMS,
            message: format!(
                "no cached release entry for version '{}' on channel '{}'",
                target_version,
                channel.as_str()
            ),
            data: None,
        })?;

    // 1-3. Re-verify signature + gate on protocol compatibility and
    // requires_min_version. On any failure, `applied` never becomes true.
    let foundation_pubkey = subscriber.foundation_pubkey().await;
    verify_and_gate(&entry, foundation_pubkey.as_deref(), IPC_PROTOCOL_VERSION)
        .map_err(apply_error_to_rpc)?;

    // Resolve the target triple's signed binary hash.
    let target_triple = params
        .get("target")
        .and_then(|v| v.as_str())
        .unwrap_or(DEFAULT_TARGET_TRIPLE)
        .to_string();
    let expected_hash = entry
        .binary_hashes
        .get(&target_triple)
        .cloned()
        .ok_or_else(|| RpcError {
            code: INVALID_PARAMS,
            message: format!(
                "release entry for {} has no binary hash for target '{}'",
                target_version, target_triple
            ),
            data: None,
        })?;

    // 4-5. Stage + atomic-swap + schedule restart. The candidate binary bytes
    // arrive via the optional base64 `binary` param (a fetched-and-staged blob).
    // Absent that, the verification + gating succeeded but there is nothing to
    // swap yet: report `staged=false` while still confirming the update is
    // authorized. When present, we verify the hash, atomically replace the
    // target, and schedule a graceful restart — `applied` becomes true.
    let target_path: PathBuf = params
        .get("install_path")
        .and_then(|v| v.as_str())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/usr/local/bin/hypermesh"));

    let candidate_b64 = params.get("binary").and_then(|v| v.as_str());

    match candidate_b64 {
        Some(b64) => {
            use base64::Engine;
            let candidate = base64::engine::general_purpose::STANDARD
                .decode(b64)
                .map_err(|e| RpcError {
                    code: INVALID_PARAMS,
                    message: format!("'binary' is not valid base64: {e}"),
                    data: None,
                })?;

            let shutdown_tx = s.shutdown_tx.clone();
            let outcome = stage_and_swap(&candidate, &expected_hash, &target_path, move || {
                // Signal graceful shutdown; the process supervisor re-execs
                // the freshly-swapped binary. Durable state is untouched.
                let _ = shutdown_tx.send(true);
            })
            .map_err(apply_error_to_rpc)?;

            Ok(serde_json::json!({
                "status": "applied",
                "applied": true,
                "version": entry.version,
                "channel": channel.as_str(),
                "target": target_triple,
                "installed_to": outcome.installed_to.display().to_string(),
                "restart_scheduled": outcome.restart_scheduled,
                "release_notes_url": entry.release_notes_url,
                "expected_binary_hash": expected_hash,
                "breaking_changes": entry.breaking_changes,
            }))
        }
        None => Ok(serde_json::json!({
            "status": "authorized",
            "applied": false,
            "staged": false,
            "version": entry.version,
            "channel": channel.as_str(),
            "target": target_triple,
            "install_path": target_path.display().to_string(),
            "release_notes_url": entry.release_notes_url,
            "expected_binary_hash": expected_hash,
            "breaking_changes": entry.breaking_changes,
            "note": "signature + version compatibility verified; supply base64 'binary' \
                     to stage and atomically swap",
        })),
    }
}

#[cfg(test)]
#[path = "tests/system.rs"]
mod tests;
