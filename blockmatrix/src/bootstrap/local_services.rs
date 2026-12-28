// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! The names a node answers for before it knows any other.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Arc;
use tokio::sync::RwLock;
use tracing::info;

// ---------------------------------------------------------------------------
// Well-known local service endpoints
// ---------------------------------------------------------------------------

/// A local service DNS entry mapping a name to an IPv6 loopback port.
pub struct ServiceEntry {
    /// Service name (used as DNS key, e.g. "catalog")
    pub name: &'static str,
    /// Port the service binds on [::1]
    pub port: u16,
}

/// Default local service DNS entries. Every node registers these
/// in bootstrap DNS so that `dns.resolve("catalog")` returns `::1`.
pub const LOCAL_SERVICES: &[ServiceEntry] = &[
    ServiceEntry {
        name: "blockmatrix",
        port: 9292,
    },
    ServiceEntry {
        name: "caesar",
        port: 9294,
    },
    ServiceEntry {
        name: "catalog",
        port: 9295,
    },
    ServiceEntry {
        name: "trust",
        port: 8444,
    },
    ServiceEntry {
        name: "ngauge",
        port: 9296,
    },
];

/// DNS resolver for node
#[derive(Debug, Clone)]
pub struct DnsResolver {
    /// DNS records (name → IP)
    records: Arc<RwLock<HashMap<String, IpAddr>>>,
}

impl Default for DnsResolver {
    fn default() -> Self {
        Self::new()
    }
}

impl DnsResolver {
    /// Create new DNS resolver
    pub fn new() -> Self {
        Self {
            records: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Register DNS record
    pub async fn register(&self, name: String, addr: IpAddr) {
        info!("DNS registered: {} → {}", name, addr);
        self.records.write().await.insert(name, addr);
    }

    /// Resolve DNS name
    pub async fn resolve(&self, name: &str) -> Option<IpAddr> {
        self.records.read().await.get(name).copied()
    }

    /// Resolve service name to socket address (IP + port).
    /// Uses well-known port table for local services.
    pub async fn resolve_service(&self, name: &str) -> Option<std::net::SocketAddr> {
        let ip = self.resolve(name).await?;
        let port = LOCAL_SERVICES
            .iter()
            .find(|s| s.name == name)
            .map(|s| s.port)?;
        Some(std::net::SocketAddr::new(ip, port))
    }

    /// Get all records
    pub async fn all_records(&self) -> HashMap<String, IpAddr> {
        self.records.read().await.clone()
    }
}
