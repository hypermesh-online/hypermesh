// Copyright (c) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Gateway onboarding pages for trust.hypermesh.online.
//!
//! Provides self-contained HTML dashboards at three privilege levels:
//! - **Public**: Landing page with network stats and getting-started guide.
//! - **Private**: Authenticated peer view with topology, blocks, DNS, and catalog.
//! - **Admin**: Operator view with service health, config, and rate-limiter stats.
//!
//! All pages use inline CSS/JS with no external dependencies. The JavaScript
//! polls the gateway's `/api/status` endpoint for live data.

/// Landing page shown to unauthenticated visitors at trust.hypermesh.online.
///
/// Displays live network stats (refreshed every 10 s via `/api/status`) and a
/// step-by-step onboarding guide for joining the mesh.
pub const GATEWAY_PUBLIC_HTML: &str = include_str!("onboarding/public.html");

/// Dashboard shown to authenticated peers (PoS-validated identities).
///
/// Includes network topology, connected nodes with coordinates, a block
/// explorer, DNS registry browser, and catalog browser. All sections poll
/// `/api/private/*` endpoints for live data.
pub const GATEWAY_PRIVATE_HTML: &str = include_str!("onboarding/private.html");

/// Admin dashboard shown only to the gateway operator.
///
/// Includes everything from the private dashboard plus service health
/// checks, gateway configuration, rate-limiter statistics, and connection
/// pool information. Polls `/api/admin/*` endpoints.
pub const GATEWAY_ADMIN_HTML: &str = include_str!("onboarding/admin.html");

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_html_is_valid_document() {
        assert!(GATEWAY_PUBLIC_HTML.starts_with("<!DOCTYPE html>"));
        assert!(GATEWAY_PUBLIC_HTML.contains("<title>HyperMesh Network</title>"));
        assert!(GATEWAY_PUBLIC_HTML.contains("/api/status"));
        assert!(GATEWAY_PUBLIC_HTML.contains("node-count"));
        assert!(GATEWAY_PUBLIC_HTML.contains("chain-height"));
        assert!(GATEWAY_PUBLIC_HTML.contains("uptime"));
        assert!(GATEWAY_PUBLIC_HTML.contains("Get Started"));
        assert!(GATEWAY_PUBLIC_HTML.contains("hypermesh/main/scripts/install.sh"));
    }

    #[test]
    fn private_html_has_all_sections() {
        assert!(GATEWAY_PRIVATE_HTML.starts_with("<!DOCTYPE html>"));
        assert!(GATEWAY_PRIVATE_HTML.contains("panel-topology"));
        assert!(GATEWAY_PRIVATE_HTML.contains("panel-blocks"));
        assert!(GATEWAY_PRIVATE_HTML.contains("panel-dns"));
        assert!(GATEWAY_PRIVATE_HTML.contains("panel-catalog"));
        assert!(GATEWAY_PRIVATE_HTML.contains("/api/private/topology"));
        assert!(GATEWAY_PRIVATE_HTML.contains("/api/private/blocks"));
        assert!(GATEWAY_PRIVATE_HTML.contains("/api/private/dns"));
        assert!(GATEWAY_PRIVATE_HTML.contains("/api/private/catalog"));
    }

    #[test]
    fn admin_html_has_operator_sections() {
        assert!(GATEWAY_ADMIN_HTML.starts_with("<!DOCTYPE html>"));
        // Admin-only panels
        assert!(GATEWAY_ADMIN_HTML.contains("panel-health"));
        assert!(GATEWAY_ADMIN_HTML.contains("panel-config"));
        assert!(GATEWAY_ADMIN_HTML.contains("panel-ratelimit"));
        assert!(GATEWAY_ADMIN_HTML.contains("panel-pool"));
        // Admin-only endpoints
        assert!(GATEWAY_ADMIN_HTML.contains("/api/admin/health"));
        assert!(GATEWAY_ADMIN_HTML.contains("/api/admin/config"));
        assert!(GATEWAY_ADMIN_HTML.contains("/api/admin/rate-limiter"));
        assert!(GATEWAY_ADMIN_HTML.contains("/api/admin/pool"));
        // Also includes private-level data
        assert!(GATEWAY_ADMIN_HTML.contains("panel-topology"));
        assert!(GATEWAY_ADMIN_HTML.contains("panel-blocks"));
        assert!(GATEWAY_ADMIN_HTML.contains("panel-dns"));
        assert!(GATEWAY_ADMIN_HTML.contains("panel-catalog"));
    }

    #[test]
    fn all_pages_use_dark_theme() {
        for html in [
            GATEWAY_PUBLIC_HTML,
            GATEWAY_PRIVATE_HTML,
            GATEWAY_ADMIN_HTML,
        ] {
            assert!(html.contains("#0a0a0a"), "background color missing");
            assert!(html.contains("#00ff88"), "accent color missing");
            assert!(html.contains("monospace"), "monospace font missing");
        }
    }

    #[test]
    fn no_external_dependencies() {
        for html in [
            GATEWAY_PUBLIC_HTML,
            GATEWAY_PRIVATE_HTML,
            GATEWAY_ADMIN_HTML,
        ] {
            // No CDN links, no external scripts/stylesheets
            assert!(!html.contains("cdn."), "must not reference CDN");
            assert!(
                !html.contains("googleapis.com"),
                "must not reference external APIs"
            );
            assert!(!html.contains("<link rel=\"stylesheet\" href=\"http"));
            assert!(!html.contains("<script src=\"http"));
        }
    }

    #[test]
    fn public_html_size_is_reasonable() {
        // Should be under 8 KB for a landing page
        assert!(
            GATEWAY_PUBLIC_HTML.len() < 8192,
            "public HTML is {} bytes, expected < 8192",
            GATEWAY_PUBLIC_HTML.len()
        );
    }
}
