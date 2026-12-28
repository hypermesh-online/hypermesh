// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;

#[test]
fn test_defaults() {
    let config = HypermeshConfig::default();
    assert_eq!(config.node.coord_x, 0);
    assert_eq!(config.node.data_dir, "~/.blockmatrix");
    assert_eq!(config.network.stoq_port, 9292);
    assert_eq!(config.network.privacy, "public");
    assert!(!config.network.reflector);
    assert_eq!(config.logging.level, "info");
    assert_eq!(config.services.mode, "auto");
    assert_eq!(config.services.gateway_url, "stoq://trust.hypermesh.online");
    assert_eq!(config.services.connection_mode(), ConnectionMode::Auto);
}

#[test]
fn test_load_missing_file_returns_defaults() {
    let config = HypermeshConfig::load_from(Path::new("/tmp/nonexistent_hypermesh_config.toml"))
        .expect("test: a missing file is no error");
    assert_eq!(config.network.stoq_port, 9292);
    assert_eq!(config.node.data_dir, "~/.blockmatrix");
}

#[test]
fn test_save_reload_roundtrip() {
    let dir = std::env::temp_dir().join("hypermesh_config_test");
    let path = dir.join("config.toml");

    let mut config = HypermeshConfig::default();
    config.node.coord_x = 42;
    config.network.stoq_port = 9999;
    config.network.bootstrap_nodes = vec!["[::1]:9292".to_string()];
    config.save_to(&path).expect("test: save config");

    let loaded = HypermeshConfig::load_from(&path).expect("test: load config");
    assert_eq!(loaded.node.coord_x, 42);
    assert_eq!(loaded.network.stoq_port, 9999);
    assert_eq!(loaded.network.bootstrap_nodes, vec!["[::1]:9292"]);
    // Unset fields get defaults
    assert_eq!(loaded.logging.level, "info");

    // Cleanup
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_faulty_file_or_an_unknown_setting_is_an_error() {
    let dir = tempfile::tempdir().expect("test: folder");
    let path = dir.path().join("config.toml");
    for faulty in [
        "[network\nstoq_port = 1",
        "[network]\nstoq_prot = 9999",
        "[netwrok]\n",
    ] {
        std::fs::write(&path, faulty).expect("test: write");
        let said = HypermeshConfig::load_from(&path).expect_err("test: must be refused");
        assert!(said.contains("config.toml"), "{said}");
    }
    let config = HypermeshConfig::default();
    assert!(config
        .with("network.stoq_prot", serde_json::json!(1))
        .is_err());
    assert!(config
        .with("network.stoq_port", serde_json::json!("x"))
        .is_err());
    let changed = config.with("network.stoq_port", serde_json::json!(9999));
    assert_eq!(
        changed.expect("test: a real setting").network.stoq_port,
        9999
    );
}

#[test]
fn test_parse_partial_toml() {
    let toml_str = r#"
[node]
coord_x = 10

[network]
reflector = true
"#;
    let config: HypermeshConfig = toml::from_str(toml_str).expect("test: parse partial toml");
    assert_eq!(config.node.coord_x, 10);
    assert_eq!(config.node.coord_y, 0); // default
    assert_eq!(config.node.data_dir, "~/.blockmatrix"); // default
    assert!(config.network.reflector);
    assert_eq!(config.network.stoq_port, 9292); // default
}

#[test]
fn test_dotpath_navigation() {
    let config = HypermeshConfig::default();
    let value = serde_json::to_value(&config).expect("test: serialize");

    assert_eq!(
        get_dotpath(&value, "network.stoq_port"),
        Some(&serde_json::json!(9292)),
    );
    assert_eq!(
        get_dotpath(&value, "node.data_dir"),
        Some(&serde_json::json!("~/.blockmatrix")),
    );
    assert!(get_dotpath(&value, "nonexistent.key").is_none());
}

#[test]
fn test_set_dotpath() {
    let mut value = serde_json::json!({"node": {"coord_x": 0}});
    set_dotpath(&mut value, "node.coord_x", serde_json::json!(99)).expect("test: set dotpath");
    assert_eq!(value["node"]["coord_x"], 99);
}

#[test]
fn test_connection_mode_parsing() {
    assert_eq!(ConnectionMode::from_str("ffi"), ConnectionMode::Ffi);
    assert_eq!(ConnectionMode::from_str("FFI"), ConnectionMode::Ffi);
    assert_eq!(ConnectionMode::from_str("ipc"), ConnectionMode::Ipc);
    assert_eq!(ConnectionMode::from_str("IPC"), ConnectionMode::Ipc);
    assert_eq!(ConnectionMode::from_str("stoq"), ConnectionMode::Stoq);
    assert_eq!(ConnectionMode::from_str("STOQ"), ConnectionMode::Stoq);
    // Legacy: "http" maps to Stoq
    assert_eq!(ConnectionMode::from_str("http"), ConnectionMode::Stoq);
    assert_eq!(ConnectionMode::from_str("auto"), ConnectionMode::Auto);
    assert_eq!(ConnectionMode::from_str("unknown"), ConnectionMode::Auto);
    assert_eq!(ConnectionMode::from_str(""), ConnectionMode::Auto);
}

#[test]
fn test_services_config_connection_mode() {
    let mut svc = ServicesConfig::default();
    assert_eq!(svc.connection_mode(), ConnectionMode::Auto);

    svc.mode = "ffi".to_string();
    assert_eq!(svc.connection_mode(), ConnectionMode::Ffi);

    svc.mode = "ipc".to_string();
    assert_eq!(svc.connection_mode(), ConnectionMode::Ipc);

    svc.mode = "stoq".to_string();
    assert_eq!(svc.connection_mode(), ConnectionMode::Stoq);
}

#[test]
fn test_parse_services_toml() {
    let toml_str = r#"
[services]
mode = "stoq"
gateway_url = "stoq://my-gateway.local"
"#;
    let config: HypermeshConfig = toml::from_str(toml_str).expect("test: parse services toml");
    assert_eq!(config.services.mode, "stoq");
    assert_eq!(config.services.gateway_url, "stoq://my-gateway.local");
    assert_eq!(config.services.connection_mode(), ConnectionMode::Stoq);
}

#[test]
fn test_dotpath_services() {
    let config = HypermeshConfig::default();
    let value = serde_json::to_value(&config).expect("test: serialize");

    assert_eq!(
        get_dotpath(&value, "services.mode"),
        Some(&serde_json::json!("auto")),
    );
    assert_eq!(
        get_dotpath(&value, "services.gateway_url"),
        Some(&serde_json::json!("stoq://trust.hypermesh.online")),
    );
}

#[test]
fn test_set_dotpath_services() {
    let config = HypermeshConfig::default();
    let mut value = serde_json::to_value(&config).expect("test: serialize");

    set_dotpath(&mut value, "services.mode", serde_json::json!("ipc"))
        .expect("test: set services.mode");
    assert_eq!(value["services"]["mode"], "ipc");

    set_dotpath(
        &mut value,
        "services.gateway_url",
        serde_json::json!("stoq://remote:9292"),
    )
    .expect("test: set services.gateway_url");
    assert_eq!(value["services"]["gateway_url"], "stoq://remote:9292");
}

#[test]
fn test_services_roundtrip() {
    let dir = std::env::temp_dir().join("hypermesh_config_svc_test");
    let path = dir.join("config.toml");

    let mut config = HypermeshConfig::default();
    config.services.mode = "ipc".to_string();
    config.services.gateway_url = "stoq://my-gateway.local".to_string();
    config.save_to(&path).expect("test: save config");

    let loaded = HypermeshConfig::load_from(&path).expect("test: load config");
    assert_eq!(loaded.services.mode, "ipc");
    assert_eq!(loaded.services.gateway_url, "stoq://my-gateway.local");
    assert_eq!(loaded.services.connection_mode(), ConnectionMode::Ipc);

    let _ = std::fs::remove_dir_all(&dir);
}
