use super::*;

#[test]
fn test_hash_calculation() {
    let _package = create_test_package();

    // Test BLAKE3 hash
    let data = b"test data";
    let blake3_hash = blake3::hash(data);
    assert_eq!(blake3_hash.as_bytes().len(), 32); // BLAKE3 produces 32 bytes

    // Verify consistent hashing
    let blake3_hash2 = blake3::hash(data);
    assert_eq!(blake3_hash, blake3_hash2);

    // Verify SHA-256 still works for cert fingerprints
    let mut sha_hasher = Sha256::new();
    sha_hasher.update(data);
    let sha256_hash = sha_hasher.finalize();
    assert_eq!(sha256_hash.len(), 32);
}

fn signature_with(certificate: Vec<u8>, signature: Vec<u8>, hash: &[u8]) -> PackageSignature {
    PackageSignature {
        algorithm: SignatureAlgorithm::Falcon1024,
        signature,
        certificate,
        certificate_chain: Vec::new(),
        package_hash: PackageHash {
            algorithm: HashAlgorithm::Blake3,
            hash: hash.to_vec(),
            content_type: ContentHashType::FullPackage,
        },
        signed_at: chrono::Utc::now(),
        metadata: SignatureMetadata {
            tool_version: String::new(),
            claims: std::collections::HashMap::new(),
            format_version: 1,
        },
    }
}

/// A node's key, for a certificate. The library that makes certificates has no name for it.
struct NodeKey<'a>(&'a [u8]);

impl rcgen::PublicKeyData for NodeKey<'_> {
    fn der_bytes(&self) -> &[u8] {
        self.0
    }
    fn algorithm(&self) -> &'static rcgen::SignatureAlgorithm {
        &rcgen::PKCS_ECDSA_P256_SHA256
    }
}

#[test]
fn only_the_certificates_key_signs_a_package() {
    let issuer = rcgen::KeyPair::generate().expect("test: issuer");
    let params = rcgen::CertificateParams::new(vec!["publisher".into()]).expect("test: params");
    let root = params.clone().self_signed(&issuer).expect("test: root");
    let (key, other) = (sign::SigningKey::generate(), sign::SigningKey::generate());
    let certificate = params
        .signed_by(&NodeKey(key.public_key()), &root, &issuer)
        .expect("test: certificate");
    let certificate = certificate.der().to_vec();
    let of = |key: &sign::SigningKey, what: &[u8]| key.sign(what).expect("test: sign");

    let check = |certificate: &[u8], signature: Vec<u8>| {
        let signed = signature_with(certificate.to_vec(), signature, b"hash");
        signed_by_certificate(&signed).is_ok()
    };
    assert!(check(&certificate, of(&key, b"hash")));
    assert!(!check(&certificate, of(&key, b"another hash")));
    assert!(!check(&certificate, of(&other, b"hash")));
    assert!(!check(&certificate, vec![0x3a; 1280]));
    assert!(!check(b"no certificate", of(&key, b"hash")));
    assert!(!check(root.der(), of(&key, b"hash")));
}
fn create_test_package() -> AssetPackage {
    use crate::assets::*;
    use chrono::Utc;
    use std::collections::HashMap;

    AssetPackage {
        spec: AssetSpec {
            api_version: "catalog.v1".to_string(),
            kind: "Asset".to_string(),
            metadata: PackageSpecMetadata {
                name: "test-package".to_string(),
                version: "1.0.0".to_string(),
                tags: vec!["test".to_string()],
                description: Some("Test package".to_string()),
                author: Some("Test Author".to_string()),
                license: Some("MIT".to_string()),
                homepage: None,
                repository: None,
                download_count: 0,
                featured: false,
                keywords: vec![],
                created: None,
                updated: None,
            },
            spec: AssetSpecification {
                asset_type: "lua-script".to_string(),
                content: AssetContent {
                    main: "main.lua".to_string(),
                    files: vec![],
                    inline: Some("print('test')".to_string()),
                    binary: vec![],
                    templates: vec![],
                },
                security: AssetSecurity {
                    state_proof_required: false,
                    certificate_pinning: false,
                    hash_validation: "blake3".to_string(),
                    sandbox_level: "standard".to_string(),
                    allowed_syscalls: vec![],
                    network_access: NetworkAccess {
                        enabled: false,
                        allowed_domains: vec![],
                        allowed_ports: vec![],
                        require_tls: true,
                    },
                    file_access: FileAccess {
                        level: "read_only".to_string(),
                        allowed_paths: vec![],
                        denied_paths: vec![],
                        allow_temp: false,
                    },
                    permissions: vec![],
                },
                resources: AssetResources {
                    cpu_limit: "1000m".to_string(),
                    memory_limit: "256Mi".to_string(),
                    execution_timeout: "30s".to_string(),
                    storage_required: None,
                    network_bandwidth: None,
                    gpu_required: false,
                    hardware_requirements: vec![],
                },
                execution: AssetExecution {
                    delegation_strategy: "nearest_node".to_string(),
                    minimum_state_proof: 1,
                    retry_policy: "none".to_string(),
                    max_concurrent: None,
                    priority: "normal".to_string(),
                    timeout_config: TimeoutConfig {
                        execution: "30s".to_string(),
                        network: "10s".to_string(),
                        io: "5s".to_string(),
                        compilation: None,
                    },
                    scheduling: SchedulingConfig {
                        timing: "immediate".to_string(),
                        allocation_strategy: "best_fit".to_string(),
                        node_affinity: vec![],
                        anti_affinity: vec![],
                    },
                },
                dependencies: vec![],
                environment: HashMap::new(),
                config_schema: None,
            },
        },
        content: AssetContentResolved {
            main_content: "print('test')".to_string(),
            file_contents: HashMap::new(),
            binary_contents: HashMap::new(),
            template_content: HashMap::new(),
            resolved_dependencies: vec![],
        },
        validation: AssetValidationStatus {
            is_valid: true,
            validated_at: Utc::now(),
            errors: vec![],
            warnings: vec![],
            security_results: SecurityScanResults {
                security_score: 100,
                vulnerabilities: vec![],
                recommendations: vec![],
                scanned_at: Utc::now(),
            },
            dependency_results: DependencyValidationResults {
                dependencies_valid: true,
                total_dependencies: 0,
                valid_dependencies: 0,
                invalid_dependencies: vec![],
                conflicts: vec![],
                validated_at: Utc::now(),
            },
        },
        package_hash: String::new(),
        created_at: Utc::now(),
        updated_at: Utc::now(),
        signature: None,
    }
}
