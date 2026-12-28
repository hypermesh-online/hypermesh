// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;

// -- ThresholdConfig validation -----------------------------------------

#[test]
fn test_config_validation() {
    // threshold > total_shares must fail
    let result = ThresholdScheme::new(ThresholdConfig {
        threshold: 4,
        total_shares: 3,
    });
    assert!(result.is_err(), "threshold > total_shares should fail");

    // threshold == 0 must fail
    let result = ThresholdScheme::new(ThresholdConfig {
        threshold: 0,
        total_shares: 5,
    });
    assert!(result.is_err(), "threshold == 0 should fail");

    // total_shares == 0 must fail
    let result = ThresholdScheme::new(ThresholdConfig {
        threshold: 0,
        total_shares: 0,
    });
    assert!(result.is_err(), "total_shares == 0 should fail");

    // valid config succeeds
    let result = ThresholdScheme::new(ThresholdConfig {
        threshold: 3,
        total_shares: 5,
    });
    assert!(result.is_ok(), "valid 3-of-5 config should succeed");
}

// -- split + reconstruct: exact threshold -------------------------------

#[test]
fn test_split_and_reconstruct_exact_threshold() {
    let scheme = ThresholdScheme::new(ThresholdConfig {
        threshold: 3,
        total_shares: 5,
    })
    .expect("test: valid config");

    let secret = b"threshold cryptography secret data for testing";
    let shares = scheme.split_secret(secret).expect("test: split");
    assert_eq!(shares.len(), 5);

    // Use exactly 3 shares (first 3).
    let reconstructed = scheme
        .reconstruct_secret(&shares[..3])
        .expect("test: reconstruct");
    assert_eq!(reconstructed, secret);
}

// -- split + reconstruct: all shares ------------------------------------

#[test]
fn test_split_and_reconstruct_all_shares() {
    let scheme = ThresholdScheme::new(ThresholdConfig {
        threshold: 3,
        total_shares: 5,
    })
    .expect("test: valid config");

    let secret = b"all-shares reconstruction test";
    let shares = scheme.split_secret(secret).expect("test: split");

    let reconstructed = scheme
        .reconstruct_secret(&shares)
        .expect("test: reconstruct with all shares");
    assert_eq!(reconstructed, secret);
}

// -- insufficient shares must fail --------------------------------------

#[test]
fn test_insufficient_shares_fails() {
    let scheme = ThresholdScheme::new(ThresholdConfig {
        threshold: 3,
        total_shares: 5,
    })
    .expect("test: valid config");

    let secret = b"need at least 3 shares";
    let shares = scheme.split_secret(secret).expect("test: split");

    let result = scheme.reconstruct_secret(&shares[..2]);
    assert!(result.is_err(), "2 of 3-of-5 should fail");
}

// -- different share combinations all produce the same secret -----------

#[test]
fn test_different_share_combinations() {
    let scheme = ThresholdScheme::new(ThresholdConfig {
        threshold: 3,
        total_shares: 5,
    })
    .expect("test: valid config");

    let secret = b"any three of five should work";
    let shares = scheme.split_secret(secret).expect("test: split");

    // Try several distinct 3-element subsets.
    let combos: Vec<Vec<usize>> = vec![
        vec![0, 1, 2],
        vec![0, 1, 4],
        vec![0, 3, 4],
        vec![1, 2, 3],
        vec![2, 3, 4],
        vec![0, 2, 4],
    ];

    for combo in &combos {
        let subset: Vec<SecretShare> = combo.iter().map(|&i| shares[i].clone()).collect();
        let reconstructed = scheme
            .reconstruct_secret(&subset)
            .expect("test: reconstruct combo");
        assert_eq!(reconstructed, secret, "failed for combination {combo:?}");
    }
}

// -- empty secret must fail ---------------------------------------------

#[test]
fn test_empty_secret() {
    let scheme = ThresholdScheme::new(ThresholdConfig {
        threshold: 2,
        total_shares: 3,
    })
    .expect("test: valid config");

    let result = scheme.split_secret(b"");
    assert!(result.is_err(), "empty secret should fail");
}

// -- large secrets (FALCON-1024 key sized, 1281 bytes) ------------------

#[test]
fn test_large_secret() {
    let scheme = ThresholdScheme::new(ThresholdConfig {
        threshold: 3,
        total_shares: 5,
    })
    .expect("test: valid config");

    // Simulate a FALCON-1024 private key (1281 bytes) plus extra.
    let mut secret = vec![0u8; 2048];
    rand::thread_rng().fill_bytes(&mut secret);

    let shares = scheme.split_secret(&secret).expect("test: split large");
    assert_eq!(shares.len(), 5);
    for s in &shares {
        assert_eq!(s.data.len(), 2048);
    }

    let reconstructed = scheme
        .reconstruct_secret(&shares[1..4])
        .expect("test: reconstruct large");
    assert_eq!(reconstructed, secret);
}

// -- ThresholdSigner: split key, reconstruct, verify signature ----------

#[tokio::test]
async fn test_threshold_signer_split_and_sign() {
    use pqcrypto_traits::sign::PublicKey as PkTrait;

    // Generate a real FALCON-1024 keypair.
    let (pk_native, sk_native) = falcon1024::keypair();
    let pk_bytes = PkTrait::as_bytes(&pk_native).to_vec();
    let sk_bytes = SecretKey::as_bytes(&sk_native).to_vec();

    let fingerprint: [u8; 32] = {
        let mut h = Sha256::new();
        h.update(b"FALCON-1024-KEY:");
        h.update(&pk_bytes);
        h.finalize().into()
    };

    let signer = ThresholdSigner::new(ThresholdConfig {
        threshold: 3,
        total_shares: 5,
    })
    .expect("test: valid config");

    // Split.
    let key_shares = signer
        .split_signing_key(&sk_bytes, fingerprint)
        .expect("test: split key");
    assert_eq!(key_shares.len(), 5);
    for ks in &key_shares {
        assert_eq!(ks.key_fingerprint, fingerprint);
    }

    // Sign with 3 shares.
    let message = b"threshold signed message for TrustChain";
    let signature_bytes = signer
        .reconstruct_and_sign(&key_shares[0..3], message)
        .expect("test: threshold sign");

    // Verify with the original public key using pqcrypto directly.
    let message_hash = sha256_hash(message);
    let sig =
        falcon1024::DetachedSignature::from_bytes(&signature_bytes).expect("test: parse signature");
    let verify_result = falcon1024::verify_detached_signature(&sig, &message_hash, &pk_native);
    assert!(verify_result.is_ok(), "threshold signature should verify");
}

// -- GF(256) arithmetic smoke tests ------------------------------------

#[test]
fn test_gf256_basic_arithmetic() {
    // Addition is XOR.
    assert_eq!(gf_add(0x53, 0xCA), 0x53 ^ 0xCA);
    assert_eq!(gf_add(0xFF, 0xFF), 0);

    // Multiplication identity.
    assert_eq!(gf_mul(0x42, 1), 0x42);
    assert_eq!(gf_mul(1, 0x42), 0x42);

    // Multiplication by zero.
    assert_eq!(gf_mul(0x42, 0), 0);
    assert_eq!(gf_mul(0, 0x42), 0);

    // Division: a / a == 1 for all nonzero a.
    for a in 1..=255u8 {
        assert_eq!(gf_div(a, a), 1, "a/a should be 1 for a={a}");
    }

    // Inverse round-trip: inv(inv(a)) == a.
    for a in 1..=255u8 {
        assert_eq!(
            gf_inv(gf_inv(a)),
            a,
            "double inverse of {a} should be identity"
        );
    }

    // mul(a, inv(a)) == 1.
    for a in 1..=255u8 {
        assert_eq!(gf_mul(a, gf_inv(a)), 1, "a * inv(a) should be 1 for a={a}");
    }
}

// -- fingerprint mismatch in KeyShares ----------------------------------

#[test]
fn test_key_share_fingerprint_mismatch() {
    let signer = ThresholdSigner::new(ThresholdConfig {
        threshold: 2,
        total_shares: 3,
    })
    .expect("test: valid config");

    let mut secret = vec![0u8; 64];
    rand::thread_rng().fill_bytes(&mut secret);

    let mut shares = signer
        .split_signing_key(&secret, [0xAA; 32])
        .expect("test: split");

    // Tamper with the fingerprint on one share.
    shares[1].key_fingerprint = [0xBB; 32];

    let result = signer.reconstruct_and_sign(&shares[0..2], b"msg");
    assert!(result.is_err(), "mismatched fingerprints should fail");
}
