// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;

#[test]
fn test_system_asset_kind_type_ids() {
    let all = [
        SystemAssetKind::Cpu,
        SystemAssetKind::Gpu,
        SystemAssetKind::Memory,
        SystemAssetKind::Storage,
        SystemAssetKind::Network,
        SystemAssetKind::Container,
        SystemAssetKind::Economic,
        SystemAssetKind::Blockchain,
        SystemAssetKind::Dns,
        SystemAssetKind::Transmission,
    ];

    // Verify expected IDs
    assert_eq!(all[0].type_id(), 0, "Cpu");
    assert_eq!(all[1].type_id(), 1, "Gpu");
    assert_eq!(all[2].type_id(), 2, "Memory");
    assert_eq!(all[3].type_id(), 3, "Storage");
    assert_eq!(all[4].type_id(), 4, "Network");
    assert_eq!(all[5].type_id(), 5, "Container");
    assert_eq!(all[6].type_id(), 6, "Economic");
    assert_eq!(all[7].type_id(), 7, "Blockchain");
    assert_eq!(all[8].type_id(), 8, "Dns");
    assert_eq!(all[9].type_id(), 9, "Transmission");

    // Verify uniqueness
    let mut ids: Vec<u8> = all.iter().map(|k| k.type_id()).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 10, "All 10 type IDs must be unique");
}

#[test]
fn test_asset_kind_serde_roundtrip() {
    // System variant
    let system = AssetKind::System(SystemAssetKind::Gpu);
    let json = serde_json::to_string(&system).expect("test: serialize System");
    let back: AssetKind = serde_json::from_str(&json).expect("test: deserialize System");
    assert_eq!(system, back);

    // UserDefined variant
    let user = AssetKind::UserDefined(UserAssetKind {
        type_name: "MyService".to_string(),
        type_hash: ContentHash::zeroed(),
    });
    let json = serde_json::to_string(&user).expect("test: serialize UserDefined");
    let back: AssetKind = serde_json::from_str(&json).expect("test: deserialize UserDefined");
    assert_eq!(user, back);
}

#[test]
fn test_base_state_methods() {
    let states = [
        BaseState::Available,
        BaseState::Allocated,
        BaseState::InUse,
        BaseState::Suspended,
        BaseState::Maintenance,
        BaseState::Failed,
    ];

    // is_operational: Available, Allocated, InUse
    assert!(states[0].is_operational());
    assert!(states[1].is_operational());
    assert!(states[2].is_operational());
    assert!(!states[3].is_operational());
    assert!(!states[4].is_operational());
    assert!(!states[5].is_operational());

    // is_active: only InUse
    assert!(!states[0].is_active());
    assert!(!states[1].is_active());
    assert!(states[2].is_active());
    assert!(!states[3].is_active());
    assert!(!states[4].is_active());
    assert!(!states[5].is_active());

    // is_available: only Available
    assert!(states[0].is_available());
    assert!(!states[1].is_available());
    assert!(!states[2].is_available());
    assert!(!states[3].is_available());
    assert!(!states[4].is_available());
    assert!(!states[5].is_available());

    // priority: Failed=0 < Maintenance=1 < Suspended=2 < Available=3 < Allocated=4 < InUse=5
    assert_eq!(states[0].priority(), 3); // Available
    assert_eq!(states[1].priority(), 4); // Allocated
    assert_eq!(states[2].priority(), 5); // InUse
    assert_eq!(states[3].priority(), 2); // Suspended
    assert_eq!(states[4].priority(), 1); // Maintenance
    assert_eq!(states[5].priority(), 0); // Failed
}

#[test]
fn test_asset_kind_display() {
    assert_eq!(
        AssetKind::System(SystemAssetKind::Cpu).to_string(),
        "System(Cpu)"
    );
    assert_eq!(
        AssetKind::System(SystemAssetKind::Dns).to_string(),
        "System(Dns)"
    );
    assert_eq!(
        AssetKind::UserDefined(UserAssetKind {
            type_name: "Widget".to_string(),
            type_hash: ContentHash::zeroed(),
        })
        .to_string(),
        "UserDefined(Widget)"
    );

    // SystemAssetKind Display
    assert_eq!(SystemAssetKind::Blockchain.to_string(), "Blockchain");
    assert_eq!(SystemAssetKind::Storage.to_string(), "Storage");
    assert_eq!(SystemAssetKind::Transmission.to_string(), "Transmission");

    // BaseState Display
    assert_eq!(BaseState::Available.to_string(), "Available");
    assert_eq!(BaseState::Suspended.to_string(), "Suspended");
    assert_eq!(BaseState::Failed.to_string(), "Failed");
}

#[test]
fn test_asset_metadata_serde() {
    let meta = AssetMetadata {
        name: "test-asset".to_string(),
        description: Some("A test asset".to_string()),
        version: "1.0.0".to_string(),
        content_hash: ContentHash::from_bytes([42u8; 32]),
        size_bytes: 1024,
        kind: AssetKind::System(SystemAssetKind::Storage),
        created_at: 1_700_000_000_000,
        updated_at: 1_700_000_001_000,
        tags: vec!["test".to_string(), "example".to_string()],
    };

    let json = serde_json::to_string(&meta).expect("test: serialize AssetMetadata");
    let back: AssetMetadata = serde_json::from_str(&json).expect("test: deserialize AssetMetadata");

    assert_eq!(back.name, "test-asset");
    assert_eq!(back.description.as_deref(), Some("A test asset"));
    assert_eq!(back.version, "1.0.0");
    assert_eq!(back.content_hash, ContentHash::from_bytes([42u8; 32]));
    assert_eq!(back.size_bytes, 1024);
    assert_eq!(back.kind, AssetKind::System(SystemAssetKind::Storage));
    assert_eq!(back.created_at, 1_700_000_000_000);
    assert_eq!(back.updated_at, 1_700_000_001_000);
    assert_eq!(back.tags, vec!["test", "example"]);
}

#[test]
fn test_adapter_capabilities_serde() {
    let caps = AdapterCapabilities {
        commands: vec![CommandDescriptor {
            name: "process".into(),
            description: "Process the asset".into(),
        }],
        queries: vec![QueryDescriptor {
            name: "status".into(),
            description: "Get current status".into(),
        }],
        supports_streaming: true,
        supports_composition: false,
        max_input_bytes: Some(1024 * 1024),
        resource_dependencies: vec![SystemAssetKind::Cpu, SystemAssetKind::Memory],
    };
    let json = serde_json::to_string(&caps).expect("test: serialize capabilities");
    let back: AdapterCapabilities =
        serde_json::from_str(&json).expect("test: deserialize capabilities");
    assert_eq!(back.commands.len(), 1);
    assert_eq!(back.queries.len(), 1);
    assert!(back.supports_streaming);
    assert_eq!(back.resource_dependencies.len(), 2);
}

#[test]
fn test_validation_outcome_serde() {
    let outcome = ValidationOutcome {
        valid: false,
        errors: vec!["missing field: vin".into()],
        warnings: vec!["deprecated field: model_year".into()],
    };
    let json = serde_json::to_string(&outcome).expect("test: serialize");
    let back: ValidationOutcome = serde_json::from_str(&json).expect("test: deserialize");
    assert!(!back.valid);
    assert_eq!(back.errors.len(), 1);
    assert_eq!(back.warnings.len(), 1);
}

#[test]
fn logical_id_stable_across_versions_and_bound_to_lineage_root() {
    const GOLDEN: &str = "5838af6c6d2d2eb0508573f2ee3faced92c3484702cdbc92d63b745d3bf5c042";
    let root = StateProof::golden_for_testing();
    let derive = |n, c, e| LogicalAssetId::derive(&[n; 32], &NodeId([c; 32]), e).ok();
    let id = derive(4, 5, &root).expect("test: genesis entry derives");
    let at = |v: u8| AssetRef {
        logical_id: id,
        version: ContentHash([v; 32]),
        location: AssetAddress::from_bytes([v; 16]),
    };
    let (a, b) = (at(1), at(2));
    assert!(a.logical_id == b.logical_id && a.version != b.version && a.location != b.location);
    let (mut next, mut other) = (root.clone(), root.clone());
    next.asset_seq = 1;
    other.work_proof.workload_id = "wl-2".into();
    assert_eq!(derive(4, 5, &next), None);
    for (net, creator, entry) in [(6, 5, &root), (4, 6, &root), (4, 5, &other)] {
        assert_ne!(derive(net, creator, entry), Some(id));
    }
    let json = serde_json::to_string(&a).expect("test: serialize");
    assert_eq!(serde_json::from_str::<AssetRef>(&json).ok(), Some(a));
    assert_eq!(hex::encode(id.0), GOLDEN);
}
