// Copyright (c) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Scope-aware dashboard server for the gateway.
//!
//! Serves dashboard content with different directories based on authentication
//! level: anonymous visitors see `public/`, authenticated users see `private/`,
//! and the node owner sees `admin/`. Includes SPA fallback routing and
//! scope-based fallback (admin -> private -> public).

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::RwLock;
use tracing::{debug, warn};

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

/// Scope determined from the gateway's authentication result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DashboardScope {
    /// Unauthenticated / anonymous visitors.
    Public,
    /// Authenticated but non-owner users.
    Private,
    /// The asset / node owner.
    Owner,
}

impl DashboardScope {
    /// Directory name used as key in `DashboardCache.scopes`.
    #[allow(dead_code)]
    fn as_str(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Private => "private",
            Self::Owner => "owner",
        }
    }

    /// Ordered fallback chain for the given scope.
    fn fallback_chain(self) -> &'static [&'static str] {
        match self {
            Self::Owner => &["owner", "private", "public"],
            Self::Private => &["private", "public"],
            Self::Public => &["public"],
        }
    }
}

/// A single cached file.
#[derive(Debug, Clone)]
pub struct CachedFile {
    pub content: Vec<u8>,
    pub content_type: String,
}

/// Cache entry for a single domain's dashboard content.
#[derive(Debug, Clone)]
pub struct DashboardCache {
    /// Files per scope directory: `"public"` / `"private"` / `"owner"` -> path -> file.
    pub scopes: HashMap<String, HashMap<String, CachedFile>>,
    /// Identity string that maps to [`DashboardScope::Owner`].
    pub owner_identity: String,
    /// Timestamp when this cache entry was loaded.
    pub loaded_at: Instant,
}

/// Response returned by [`DashboardServer::serve`].
#[derive(Debug, Clone)]
pub struct ServedFile {
    pub content: Vec<u8>,
    pub content_type: String,
}

/// Point-in-time snapshot of dashboard serving statistics.
#[derive(Debug, Clone, Default)]
pub struct DashboardStatsSnapshot {
    pub cache_hits: u64,
    pub cache_misses: u64,
    pub scope_public: u64,
    pub scope_private: u64,
    pub scope_owner: u64,
    pub not_found: u64,
}

/// Atomic counters backing [`DashboardStatsSnapshot`].
#[derive(Debug, Default)]
pub struct DashboardServerStats {
    pub cache_hits: AtomicU64,
    pub cache_misses: AtomicU64,
    pub scope_public: AtomicU64,
    pub scope_private: AtomicU64,
    pub scope_owner: AtomicU64,
    pub not_found: AtomicU64,
}

// ---------------------------------------------------------------------------
// DashboardServer
// ---------------------------------------------------------------------------

/// Serves dashboard content with scope-aware routing.
///
/// Each registered domain maps to a [`DashboardCache`] containing files
/// organised by scope directory. The server resolves files using the
/// requesting user's [`DashboardScope`] and falls back through less-
/// privileged scopes when a file is not found.
pub struct DashboardServer {
    cache: Arc<RwLock<HashMap<String, DashboardCache>>>,
    cache_ttl: Duration,
    stats: Arc<DashboardServerStats>,
}

impl DashboardServer {
    /// Create a new dashboard server with the given cache TTL.
    pub fn new(cache_ttl: Duration) -> Self {
        Self {
            cache: Arc::new(RwLock::new(HashMap::new())),
            cache_ttl,
            stats: Arc::new(DashboardServerStats::default()),
        }
    }

    /// Register (or replace) a dashboard for `domain`.
    pub async fn register_dashboard(&self, domain: &str, entry: DashboardCache) {
        let mut cache = self.cache.write().await;
        cache.insert(domain.to_string(), entry);
    }

    /// Load default dashboard HTML for a domain.
    ///
    /// Accepts raw HTML strings for each scope and registers them as the
    /// `index.html` for the corresponding scope directory. This avoids a
    /// dependency on blockmatrix — the caller passes the HTML constants.
    pub async fn load_defaults(
        &self,
        domain: &str,
        owner_identity: &str,
        public_html: &str,
        private_html: &str,
        owner_html: &str,
    ) {
        let mut scopes: HashMap<String, HashMap<String, CachedFile>> = HashMap::new();

        for (scope_dir, html) in [
            ("public", public_html),
            ("private", private_html),
            ("owner", owner_html),
        ] {
            if html.is_empty() {
                continue;
            }
            let mut files = HashMap::new();
            files.insert(
                "index.html".to_string(),
                CachedFile {
                    content: html.as_bytes().to_vec(),
                    content_type: "text/html; charset=utf-8".to_string(),
                },
            );
            scopes.insert(scope_dir.to_string(), files);
        }

        let entry = DashboardCache {
            scopes,
            owner_identity: owner_identity.to_string(),
            loaded_at: Instant::now(),
        };
        self.register_dashboard(domain, entry).await;
        debug!(domain, "loaded default dashboard HTML");
    }

    /// Load dashboard files from a directory on disk.
    ///
    /// Expects the directory to contain `public/`, `private/`, and/or `owner/`
    /// subdirectories. All files within those subdirectories are read and
    /// cached with content-types detected from their extensions.
    ///
    /// Returns `Ok(count)` with the total number of files loaded, or an error
    /// if the base directory cannot be read.
    pub async fn load_from_directory(
        &self,
        domain: &str,
        owner_identity: &str,
        base_dir: &Path,
    ) -> Result<usize, std::io::Error> {
        let mut scopes: HashMap<String, HashMap<String, CachedFile>> = HashMap::new();
        let mut total = 0usize;

        for scope_dir in &["public", "private", "owner"] {
            let scope_path = base_dir.join(scope_dir);
            if !scope_path.is_dir() {
                continue;
            }

            let mut files = HashMap::new();
            Self::read_dir_recursive(&scope_path, &scope_path, &mut files)?;
            total += files.len();
            if !files.is_empty() {
                debug!(
                    domain,
                    scope = *scope_dir,
                    count = files.len(),
                    "loaded dashboard files from disk",
                );
                scopes.insert((*scope_dir).to_string(), files);
            }
        }

        let entry = DashboardCache {
            scopes,
            owner_identity: owner_identity.to_string(),
            loaded_at: Instant::now(),
        };
        self.register_dashboard(domain, entry).await;
        debug!(domain, total, "loaded dashboard from directory");
        Ok(total)
    }

    /// Serve a file for the given `domain`, `path`, and `scope`.
    ///
    /// Returns `None` on cache miss, expiry, path traversal attempt, or when
    /// no matching file exists in any fallback scope.
    pub async fn serve(
        &self,
        domain: &str,
        path: &str,
        scope: DashboardScope,
    ) -> Option<ServedFile> {
        // Path traversal prevention.
        if path.contains("..") {
            self.stats.not_found.fetch_add(1, Ordering::Relaxed);
            return None;
        }

        let cache = self.cache.read().await;
        let entry = match cache.get(domain) {
            Some(e) => e,
            None => {
                self.stats.cache_misses.fetch_add(1, Ordering::Relaxed);
                return None;
            }
        };

        // Check TTL.
        if entry.loaded_at.elapsed() > self.cache_ttl {
            self.stats.cache_misses.fetch_add(1, Ordering::Relaxed);
            return None;
        }

        self.stats.cache_hits.fetch_add(1, Ordering::Relaxed);
        self.increment_scope_stat(scope);

        // Normalise path: strip leading slash, default to empty string.
        let normalised = path.strip_prefix('/').unwrap_or(path);

        // Walk the fallback chain looking for the exact file, then index.html.
        for scope_dir in scope.fallback_chain() {
            if let Some(files) = entry.scopes.get(*scope_dir) {
                if let Some(file) = files.get(normalised) {
                    return Some(ServedFile {
                        content: file.content.clone(),
                        content_type: file.content_type.clone(),
                    });
                }
            }
        }

        // SPA fallback: try index.html in the fallback chain.
        for scope_dir in scope.fallback_chain() {
            if let Some(files) = entry.scopes.get(*scope_dir) {
                if let Some(file) = files.get("index.html") {
                    return Some(ServedFile {
                        content: file.content.clone(),
                        content_type: file.content_type.clone(),
                    });
                }
            }
        }

        self.stats.not_found.fetch_add(1, Ordering::Relaxed);
        None
    }

    /// Return the owner identity of a registered domain.
    pub async fn owner_identity(&self, domain: &str) -> Option<String> {
        let cache = self.cache.read().await;
        cache.get(domain).map(|e| e.owner_identity.clone())
    }

    /// Best-effort cache invalidation for `domain`.
    ///
    /// Spawns a background task so the caller is never blocked.
    pub fn invalidate(&self, domain: &str) {
        let cache = Arc::clone(&self.cache);
        let key = domain.to_string();
        tokio::spawn(async move {
            let mut map = cache.write().await;
            map.remove(&key);
        });
    }

    /// Return a point-in-time snapshot of serving statistics.
    pub fn stats(&self) -> DashboardStatsSnapshot {
        DashboardStatsSnapshot {
            cache_hits: self.stats.cache_hits.load(Ordering::Relaxed),
            cache_misses: self.stats.cache_misses.load(Ordering::Relaxed),
            scope_public: self.stats.scope_public.load(Ordering::Relaxed),
            scope_private: self.stats.scope_private.load(Ordering::Relaxed),
            scope_owner: self.stats.scope_owner.load(Ordering::Relaxed),
            not_found: self.stats.not_found.load(Ordering::Relaxed),
        }
    }

    // -- internal helpers --------------------------------------------------

    /// Recursively read all files under `dir`, storing them relative to
    /// `base` (the scope root). Skips unreadable files with a warning.
    fn read_dir_recursive(
        base: &Path,
        dir: &Path,
        out: &mut HashMap<String, CachedFile>,
    ) -> Result<(), std::io::Error> {
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();

            if path.is_dir() {
                Self::read_dir_recursive(base, &path, out)?;
                continue;
            }

            let rel = match path.strip_prefix(base) {
                Ok(r) => r,
                Err(_) => continue,
            };

            // Normalise to forward-slash relative path.
            let key = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");

            match std::fs::read(&path) {
                Ok(content) => {
                    let content_type = detect_content_type(&key).to_string();
                    out.insert(
                        key,
                        CachedFile {
                            content,
                            content_type,
                        },
                    );
                }
                Err(e) => {
                    warn!(
                        path = %path.display(),
                        error = %e,
                        "skipping unreadable dashboard file",
                    );
                }
            }
        }
        Ok(())
    }

    fn increment_scope_stat(&self, scope: DashboardScope) {
        match scope {
            DashboardScope::Public => self.stats.scope_public.fetch_add(1, Ordering::Relaxed),
            DashboardScope::Private => self.stats.scope_private.fetch_add(1, Ordering::Relaxed),
            DashboardScope::Owner => self.stats.scope_owner.fetch_add(1, Ordering::Relaxed),
        };
    }
}

// ---------------------------------------------------------------------------
// Scope determination
// ---------------------------------------------------------------------------

/// Determine the dashboard scope from an optional authenticated identity and
/// the node owner's identity string.
///
/// Phase 0 bootstrap pass-through: no authentication subsystem is wired into
/// the gateway request pipeline. Requests without an identity fall back to
/// the Public scope. When a PoS-validated identity is plumbed through,
/// pass `Some(identity)` to unlock Private/Owner.
pub fn determine_scope(identity: Option<&str>, owner_identity: &str) -> DashboardScope {
    match identity {
        None => DashboardScope::Public,
        Some(id) if id == owner_identity => DashboardScope::Owner,
        Some(_) => DashboardScope::Private,
    }
}

// ---------------------------------------------------------------------------
// Content-type detection
// ---------------------------------------------------------------------------

/// Detect a MIME content-type from the file extension in `path`.
pub fn detect_content_type(path: &str) -> &'static str {
    match path.rsplit('.').next() {
        Some("html") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "application/javascript",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("svg") => "image/svg+xml",
        Some("ico") => "image/x-icon",
        Some("woff2") => "font/woff2",
        Some("wasm") => "application/wasm",
        _ => "application/octet-stream",
    }
}

// ===========================================================================
// Tests
// ===========================================================================

#[cfg(test)]
#[path = "tests/dashboard_server.rs"]
mod tests;
