// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;
use std::io::Write;

#[test]
fn default_config_is_valid() {
    let config = GatewayConfig::default();
    assert_eq!(config.listen_addr.port(), 8443);
    assert_eq!(config.stoq_max_connections, 100);
    assert_eq!(config.log_level, "info");
}

#[test]
fn default_stoq_auth_mode_is_http_proxy() {
    // Backwards-compatible default preserves existing passthrough behavior.
    let config = GatewayConfig::default();
    assert_eq!(config.stoq_auth_mode, StoqAuthMode::HttpProxy);
    assert!(!config.stoq_auth_mode.requires_pos_handshake());
}

#[test]
fn stoq_auth_mode_parse_variants() {
    assert_eq!(
        StoqAuthMode::parse("http-proxy"),
        Some(StoqAuthMode::HttpProxy)
    );
    assert_eq!(
        StoqAuthMode::parse("HTTP_PROXY"),
        Some(StoqAuthMode::HttpProxy)
    );
    assert_eq!(
        StoqAuthMode::parse("passthrough"),
        Some(StoqAuthMode::HttpProxy)
    );
    assert_eq!(
        StoqAuthMode::parse("full-stoq-pos"),
        Some(StoqAuthMode::FullStoqPos),
    );
    assert_eq!(StoqAuthMode::parse("stoq"), Some(StoqAuthMode::FullStoqPos));
    assert_eq!(StoqAuthMode::parse("pos"), Some(StoqAuthMode::FullStoqPos));
    assert_eq!(StoqAuthMode::parse("garbage"), None);
}

#[test]
fn stoq_auth_mode_as_str_round_trip() {
    for m in [StoqAuthMode::HttpProxy, StoqAuthMode::FullStoqPos] {
        assert_eq!(StoqAuthMode::parse(m.as_str()), Some(m));
    }
    assert!(StoqAuthMode::FullStoqPos.requires_pos_handshake());
    assert!(!StoqAuthMode::HttpProxy.requires_pos_handshake());
}

#[test]
fn stoq_auth_mode_serde_round_trip() {
    let mode = StoqAuthMode::FullStoqPos;
    let json = serde_json::to_string(&mode).expect("test: serialize");
    assert_eq!(json, "\"full-stoq-pos\"");
    let back: StoqAuthMode = serde_json::from_str(&json).expect("test: deserialize");
    assert_eq!(back, mode);
}

#[test]
fn from_file_without_stoq_auth_mode_defaults_to_http_proxy() {
    // Older config files omit stoq_auth_mode; #[serde(default)] must
    // keep them parseable and default to HttpProxy.
    let dir = tempfile::tempdir().expect("test: create temp dir");
    let file_path = dir.path().join("legacy-gateway.toml");
    let toml_content = r#"
listen_addr = "[::]:8443"
trustchain_addr = "[::1]:8444"
blockmatrix_addr = "[::1]:9292"
caesar_addr = "[::1]:9294"
catalog_addr = "[::1]:9295"
ngauge_addr = "[::1]:9296"
trustchain_server_name = "tc"
blockmatrix_server_name = "bm"
caesar_server_name = "cs"
catalog_server_name = "cat"
ngauge_server_name = "eng"
cert_path = "certs/server.crt"
key_path = "certs/server.key"
log_level = "info"
stoq_max_connections = 100

[pool]
idle_timeout = { secs = 300, nanos = 0 }
connect_timeout = { secs = 10, nanos = 0 }
keep_alive_interval = { secs = 30, nanos = 0 }

[retry]
max_attempts = 3
base_delay = { secs = 0, nanos = 100000000 }
max_delay = { secs = 5, nanos = 0 }
multiplier = 2.0

[cors]
allowed_origins = ["http://localhost:5173"]
allowed_methods = ["GET"]
allowed_headers = ["Content-Type"]
allow_credentials = true
max_age = 3600
"#;
    std::fs::write(&file_path, toml_content).expect("test: write config");
    let config = GatewayConfig::from_file(&file_path).expect("test: parse legacy config");
    assert_eq!(config.stoq_auth_mode, StoqAuthMode::HttpProxy);
}

#[test]
fn from_file_parses_full_stoq_pos_mode() {
    let dir = tempfile::tempdir().expect("test: create temp dir");
    let file_path = dir.path().join("secure-gateway.toml");
    let toml_content = r#"
listen_addr = "[::]:8443"
trustchain_addr = "[::1]:8444"
blockmatrix_addr = "[::1]:9292"
caesar_addr = "[::1]:9294"
catalog_addr = "[::1]:9295"
ngauge_addr = "[::1]:9296"
trustchain_server_name = "tc"
blockmatrix_server_name = "bm"
caesar_server_name = "cs"
catalog_server_name = "cat"
ngauge_server_name = "eng"
cert_path = "certs/server.crt"
key_path = "certs/server.key"
log_level = "info"
stoq_max_connections = 100
stoq_auth_mode = "full-stoq-pos"

[pool]
idle_timeout = { secs = 300, nanos = 0 }
connect_timeout = { secs = 10, nanos = 0 }
keep_alive_interval = { secs = 30, nanos = 0 }

[retry]
max_attempts = 3
base_delay = { secs = 0, nanos = 100000000 }
max_delay = { secs = 5, nanos = 0 }
multiplier = 2.0

[cors]
allowed_origins = ["http://localhost:5173"]
allowed_methods = ["GET"]
allowed_headers = ["Content-Type"]
allow_credentials = true
max_age = 3600
"#;
    std::fs::write(&file_path, toml_content).expect("test: write config");
    let config = GatewayConfig::from_file(&file_path).expect("test: parse secure config");
    assert_eq!(config.stoq_auth_mode, StoqAuthMode::FullStoqPos);
    assert!(config.stoq_auth_mode.requires_pos_handshake());
}

#[test]
fn default_path_contains_gateway_toml() {
    let path = GatewayConfig::default_path();
    assert!(path.ends_with("gateway.toml"));
    assert!(path.to_string_lossy().contains(".hypermesh"));
}

#[test]
fn from_file_parses_toml() {
    let dir = tempfile::tempdir().expect("test: create temp dir");
    let file_path = dir.path().join("gateway.toml");

    let toml_content = r#"
listen_addr = "[::]:9999"
trustchain_addr = "[::1]:8444"
blockmatrix_addr = "[::1]:9292"
caesar_addr = "[::1]:9294"
catalog_addr = "[::1]:9295"
ngauge_addr = "[::1]:9296"
trustchain_server_name = "tc"
blockmatrix_server_name = "bm"
caesar_server_name = "cs"
catalog_server_name = "cat"
ngauge_server_name = "eng"
cert_path = "/tmp/cert.pem"
key_path = "/tmp/key.pem"
log_level = "debug"
stoq_max_connections = 50

[pool]
idle_timeout = { secs = 60, nanos = 0 }
connect_timeout = { secs = 5, nanos = 0 }
keep_alive_interval = { secs = 15, nanos = 0 }

[retry]
max_attempts = 2
base_delay = { secs = 0, nanos = 200000000 }
max_delay = { secs = 3, nanos = 0 }
multiplier = 1.5

[cors]
allowed_origins = ["http://localhost:3000"]
allowed_methods = ["GET", "POST"]
allowed_headers = ["Content-Type"]
allow_credentials = false
max_age = 1800
"#;
    let mut f = std::fs::File::create(&file_path).expect("test: create file");
    f.write_all(toml_content.as_bytes())
        .expect("test: write toml");

    let config = GatewayConfig::from_file(&file_path).expect("test: parse config");
    assert_eq!(config.listen_addr.port(), 9999);
    assert_eq!(config.log_level, "debug");
    assert_eq!(config.stoq_max_connections, 50);
    assert_eq!(config.pool.idle_timeout, Duration::from_secs(60));
    assert_eq!(config.retry.max_attempts, 2);
    assert!(!config.cors.allow_credentials);
}

#[test]
fn from_file_missing_returns_error() {
    let result = GatewayConfig::from_file(Path::new("/tmp/nonexistent-gateway.toml"));
    assert!(result.is_err());
}

#[test]
fn load_returns_defaults_when_no_config_exists() {
    // Clear env vars that might interfere
    std::env::remove_var("GATEWAY_CONFIG");
    // load() will try ~/.hypermesh/gateway.toml which likely doesn't exist
    // in test env — should fall through to defaults
    let config = GatewayConfig::load().expect("test: load should succeed with defaults");
    assert_eq!(config.listen_addr.port(), 8443);
}

#[test]
fn load_uses_gateway_config_env() {
    let dir = tempfile::tempdir().expect("test: create temp dir");
    let file_path = dir.path().join("custom-gateway.toml");

    // Write a minimal valid config
    let toml_content = r#"
listen_addr = "[::]:7777"
trustchain_addr = "[::1]:8444"
blockmatrix_addr = "[::1]:9292"
caesar_addr = "[::1]:9294"
catalog_addr = "[::1]:9295"
ngauge_addr = "[::1]:9296"
trustchain_server_name = "tc"
blockmatrix_server_name = "bm"
caesar_server_name = "cs"
catalog_server_name = "cat"
ngauge_server_name = "eng"
cert_path = "certs/server.crt"
key_path = "certs/server.key"
log_level = "warn"
stoq_max_connections = 25

[pool]
idle_timeout = { secs = 300, nanos = 0 }
connect_timeout = { secs = 10, nanos = 0 }
keep_alive_interval = { secs = 30, nanos = 0 }

[retry]
max_attempts = 3
base_delay = { secs = 0, nanos = 100000000 }
max_delay = { secs = 5, nanos = 0 }
multiplier = 2.0

[cors]
allowed_origins = ["http://localhost:5173"]
allowed_methods = ["GET", "POST", "PUT", "DELETE", "OPTIONS"]
allowed_headers = ["Content-Type", "Authorization", "X-Request-ID"]
allow_credentials = true
max_age = 3600
"#;
    std::fs::write(&file_path, toml_content).expect("test: write config");

    std::env::set_var("GATEWAY_CONFIG", file_path.to_str().expect("test: path"));
    let config = GatewayConfig::load().expect("test: load from GATEWAY_CONFIG");
    std::env::remove_var("GATEWAY_CONFIG");

    assert_eq!(config.listen_addr.port(), 7777);
    assert_eq!(config.log_level, "warn");
    assert_eq!(config.stoq_max_connections, 25);
}
