// Copyright (c) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;

// -- helpers -----------------------------------------------------------

/// Build a minimal `DashboardCache` with the given scope->file mappings.
fn make_cache(
    owner: &str,
    entries: &[(&str, &str, &[u8])], // (scope_dir, path, content)
) -> DashboardCache {
    let mut scopes: HashMap<String, HashMap<String, CachedFile>> = HashMap::new();
    for &(scope_dir, path, content) in entries {
        let ct = detect_content_type(path).to_string();
        scopes.entry(scope_dir.to_string()).or_default().insert(
            path.to_string(),
            CachedFile {
                content: content.to_vec(),
                content_type: ct,
            },
        );
    }
    DashboardCache {
        scopes,
        owner_identity: owner.to_string(),
        loaded_at: Instant::now(),
    }
}

// ===== Scope determination (3 tests) ==================================

#[test]
fn scope_none_identity_is_public() {
    let scope = determine_scope(None, "owner");
    assert_eq!(scope, DashboardScope::Public);
}

#[test]
fn scope_non_owner_identity_is_private() {
    let scope = determine_scope(Some("alice"), "bob");
    assert_eq!(scope, DashboardScope::Private);
}

#[test]
fn scope_owner_identity_is_owner() {
    let scope = determine_scope(Some("owner-node"), "owner-node");
    assert_eq!(scope, DashboardScope::Owner);
}

// ===== Content-type detection (8 tests) ===============================

#[test]
fn content_type_html() {
    assert_eq!(
        detect_content_type("index.html"),
        "text/html; charset=utf-8"
    );
}

#[test]
fn content_type_js() {
    assert_eq!(detect_content_type("app.js"), "application/javascript");
    assert_eq!(detect_content_type("module.mjs"), "application/javascript");
}

#[test]
fn content_type_css() {
    assert_eq!(detect_content_type("style.css"), "text/css; charset=utf-8");
}

#[test]
fn content_type_json() {
    assert_eq!(detect_content_type("data.json"), "application/json");
}

#[test]
fn content_type_png() {
    assert_eq!(detect_content_type("logo.png"), "image/png");
}

#[test]
fn content_type_svg() {
    assert_eq!(detect_content_type("icon.svg"), "image/svg+xml");
}

#[test]
fn content_type_wasm() {
    assert_eq!(detect_content_type("module.wasm"), "application/wasm");
}

#[test]
fn content_type_unknown() {
    assert_eq!(
        detect_content_type("archive.tar"),
        "application/octet-stream"
    );
    assert_eq!(
        detect_content_type("no-extension"),
        "application/octet-stream"
    );
}

// ===== Serve behaviour (7 tests) ======================================

#[tokio::test]
async fn serve_returns_file_from_correct_scope() {
    let server = DashboardServer::new(Duration::from_secs(300));
    let cache = make_cache(
        "owner",
        &[
            ("public", "index.html", b"<h1>public</h1>"),
            ("private", "index.html", b"<h1>private</h1>"),
        ],
    );
    server.register_dashboard("example.com", cache).await;

    let result = server
        .serve("example.com", "/index.html", DashboardScope::Private)
        .await;
    let file = result.expect("test: should find file");
    assert_eq!(file.content, b"<h1>private</h1>");
}

#[tokio::test]
async fn serve_rejects_path_traversal() {
    let server = DashboardServer::new(Duration::from_secs(300));
    let cache = make_cache("owner", &[("public", "secret.html", b"secret")]);
    server.register_dashboard("example.com", cache).await;

    let result = server
        .serve("example.com", "/../secret.html", DashboardScope::Public)
        .await;
    assert!(result.is_none(), "path traversal must be rejected");
}

#[tokio::test]
async fn serve_owner_falls_back_to_private_then_public() {
    let server = DashboardServer::new(Duration::from_secs(300));
    // Only public scope has the file.
    let cache = make_cache("owner", &[("public", "shared.js", b"var x = 1;")]);
    server.register_dashboard("example.com", cache).await;

    let result = server
        .serve("example.com", "/shared.js", DashboardScope::Owner)
        .await;
    let file = result.expect("test: should fall back to public");
    assert_eq!(file.content, b"var x = 1;");
}

#[tokio::test]
async fn serve_spa_fallback_to_index_html() {
    let server = DashboardServer::new(Duration::from_secs(300));
    let cache = make_cache("owner", &[("public", "index.html", b"<h1>SPA</h1>")]);
    server.register_dashboard("example.com", cache).await;

    let result = server
        .serve("example.com", "/some/deep/route", DashboardScope::Public)
        .await;
    let file = result.expect("test: SPA should serve index.html");
    assert_eq!(file.content, b"<h1>SPA</h1>");
}

#[tokio::test]
async fn serve_unknown_domain_returns_none() {
    let server = DashboardServer::new(Duration::from_secs(300));
    let result = server
        .serve("unknown.com", "/index.html", DashboardScope::Public)
        .await;
    assert!(result.is_none());
}

#[tokio::test]
async fn serve_expired_cache_returns_none() {
    let server = DashboardServer::new(Duration::from_millis(1));
    let cache = make_cache("owner", &[("public", "index.html", b"old")]);
    server.register_dashboard("example.com", cache).await;

    // Let the TTL expire.
    tokio::time::sleep(Duration::from_millis(10)).await;

    let result = server
        .serve("example.com", "/index.html", DashboardScope::Public)
        .await;
    assert!(result.is_none(), "expired cache should return None");
}

#[tokio::test]
async fn serve_no_file_no_index_returns_none() {
    let server = DashboardServer::new(Duration::from_secs(300));
    // Register a scope with no index.html and no matching file.
    let cache = make_cache("owner", &[("public", "other.css", b"body{}")]);
    server.register_dashboard("example.com", cache).await;

    let result = server
        .serve("example.com", "/missing.js", DashboardScope::Public)
        .await;
    assert!(result.is_none());
}

// ===== Stats (2 tests) ================================================

#[tokio::test]
async fn stats_cache_hit_increments() {
    let server = DashboardServer::new(Duration::from_secs(300));
    let cache = make_cache("owner", &[("public", "index.html", b"hi")]);
    server.register_dashboard("d.com", cache).await;

    let _ = server
        .serve("d.com", "/index.html", DashboardScope::Public)
        .await;
    let snap = server.stats();
    assert_eq!(snap.cache_hits, 1);
    assert_eq!(snap.scope_public, 1);
}

#[tokio::test]
async fn stats_not_found_increments() {
    let server = DashboardServer::new(Duration::from_secs(300));
    // No dashboards registered → cache miss.
    let _ = server.serve("none.com", "/x", DashboardScope::Public).await;
    let snap = server.stats();
    assert_eq!(snap.cache_misses, 1);
}

// ===== load_defaults (3 tests) ========================================

#[tokio::test]
async fn load_defaults_populates_all_scopes() {
    let server = DashboardServer::new(Duration::from_secs(300));
    server
        .load_defaults(
            "d.com",
            "owner",
            "<h1>pub</h1>",
            "<h1>priv</h1>",
            "<h1>own</h1>",
        )
        .await;

    let pub_file = server
        .serve("d.com", "/index.html", DashboardScope::Public)
        .await
        .expect("test: public index");
    assert_eq!(pub_file.content, b"<h1>pub</h1>");

    let priv_file = server
        .serve("d.com", "/index.html", DashboardScope::Private)
        .await
        .expect("test: private index");
    assert_eq!(priv_file.content, b"<h1>priv</h1>");

    let own_file = server
        .serve("d.com", "/index.html", DashboardScope::Owner)
        .await
        .expect("test: owner index");
    assert_eq!(own_file.content, b"<h1>own</h1>");
}

#[tokio::test]
async fn load_defaults_skips_empty_scopes() {
    let server = DashboardServer::new(Duration::from_secs(300));
    server
        .load_defaults("d.com", "owner", "<h1>pub</h1>", "", "")
        .await;

    // Private scope has no index.html, so it falls back to public.
    let result = server
        .serve("d.com", "/index.html", DashboardScope::Private)
        .await
        .expect("test: should fall back to public");
    assert_eq!(result.content, b"<h1>pub</h1>");
}

#[tokio::test]
async fn load_defaults_content_type_is_html() {
    let server = DashboardServer::new(Duration::from_secs(300));
    server
        .load_defaults("d.com", "owner", "<h1>hi</h1>", "", "")
        .await;

    let file = server
        .serve("d.com", "/index.html", DashboardScope::Public)
        .await
        .expect("test: should find file");
    assert_eq!(file.content_type, "text/html; charset=utf-8");
}

// ===== load_from_directory (3 tests) ===================================

#[tokio::test]
async fn load_from_directory_reads_files() {
    let tmp = std::env::temp_dir().join("gw_test_load_dir");
    let _ = std::fs::remove_dir_all(&tmp);
    let pub_dir = tmp.join("public");
    std::fs::create_dir_all(&pub_dir).expect("test: create dir");
    std::fs::write(pub_dir.join("index.html"), b"<h1>hello</h1>").expect("test: write");
    std::fs::write(pub_dir.join("app.js"), b"console.log(1)").expect("test: write");

    let server = DashboardServer::new(Duration::from_secs(300));
    let count = server
        .load_from_directory("d.com", "owner", &tmp)
        .await
        .expect("test: load dir");
    assert_eq!(count, 2);

    let html = server
        .serve("d.com", "/index.html", DashboardScope::Public)
        .await
        .expect("test: should find index");
    assert_eq!(html.content, b"<h1>hello</h1>");

    let js = server
        .serve("d.com", "/app.js", DashboardScope::Public)
        .await
        .expect("test: should find js");
    assert_eq!(js.content, b"console.log(1)");
    assert_eq!(js.content_type, "application/javascript");

    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn load_from_directory_reads_nested_subdirs() {
    let tmp = std::env::temp_dir().join("gw_test_load_nested");
    let _ = std::fs::remove_dir_all(&tmp);
    let nested = tmp.join("public").join("assets").join("css");
    std::fs::create_dir_all(&nested).expect("test: create dir");
    std::fs::write(nested.join("style.css"), b"body{}").expect("test: write");

    let server = DashboardServer::new(Duration::from_secs(300));
    let count = server
        .load_from_directory("d.com", "owner", &tmp)
        .await
        .expect("test: load dir");
    assert_eq!(count, 1);

    let css = server
        .serve("d.com", "/assets/css/style.css", DashboardScope::Public)
        .await
        .expect("test: should find nested css");
    assert_eq!(css.content, b"body{}");
    assert_eq!(css.content_type, "text/css; charset=utf-8");

    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn load_from_directory_skips_missing_scope_dirs() {
    let tmp = std::env::temp_dir().join("gw_test_load_skip");
    let _ = std::fs::remove_dir_all(&tmp);
    // Only create owner dir — no public or private.
    let owner_dir = tmp.join("owner");
    std::fs::create_dir_all(&owner_dir).expect("test: create dir");
    std::fs::write(owner_dir.join("index.html"), b"<h1>owner</h1>").expect("test: write");

    let server = DashboardServer::new(Duration::from_secs(300));
    let count = server
        .load_from_directory("d.com", "owner", &tmp)
        .await
        .expect("test: load dir");
    assert_eq!(count, 1);

    // Public scope has nothing — should return None.
    let result = server
        .serve("d.com", "/index.html", DashboardScope::Public)
        .await;
    assert!(result.is_none());

    // Owner scope has the file.
    let own = server
        .serve("d.com", "/index.html", DashboardScope::Owner)
        .await
        .expect("test: owner index");
    assert_eq!(own.content, b"<h1>owner</h1>");

    let _ = std::fs::remove_dir_all(&tmp);
}

// ===== DashboardScope helpers (2 tests) ===============================

#[test]
fn scope_as_str_values() {
    assert_eq!(DashboardScope::Public.as_str(), "public");
    assert_eq!(DashboardScope::Private.as_str(), "private");
    assert_eq!(DashboardScope::Owner.as_str(), "owner");
}

#[test]
fn scope_fallback_chain_ordering() {
    assert_eq!(
        DashboardScope::Owner.fallback_chain(),
        &["owner", "private", "public"]
    );
    assert_eq!(
        DashboardScope::Private.fallback_chain(),
        &["private", "public"]
    );
    assert_eq!(DashboardScope::Public.fallback_chain(), &["public"]);
}
