// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;

#[test]
fn test_falcon_keypair_generation() {
    let engine = FalconEngine::new(FalconVariant::Falcon1024);
    let result = engine.generate_keypair();
    assert!(result.is_ok());

    let (private_key, public_key) = result.expect("test: expected result");
    assert_eq!(private_key.variant, FalconVariant::Falcon1024);
    assert_eq!(public_key.variant, FalconVariant::Falcon1024);
    assert_eq!(public_key.key_data.len(), sign::PUBLIC);
    assert_eq!(private_key.key_data().len(), sign::SECRET);
}

#[test]
fn test_falcon_sign_verify() -> Result<(), Box<dyn std::error::Error>> {
    let engine = FalconEngine::new(FalconVariant::Falcon1024);
    let (private_key, public_key) = engine.generate_keypair()?;

    let message = b"Test message for FALCON signature";
    let signature = engine.sign(&private_key, message)?;

    assert_eq!(signature.variant, FalconVariant::Falcon1024);
    assert!(signature.signature_data.len() <= sign::SIGNATURE);

    let verification = engine.verify(&public_key, &signature, message)?;
    assert!(verification, "Signature verification should succeed");

    // Test with wrong message
    let wrong_message = b"Different message";
    let verification = engine.verify(&public_key, &signature, wrong_message)?;
    assert!(
        !verification,
        "Signature verification should fail for wrong message"
    );
    Ok(())
}

#[test]
fn test_falcon_transport_handshake() -> Result<(), Box<dyn std::error::Error>> {
    let mut transport = FalconTransport::new(FalconVariant::Falcon1024);
    transport.generate_local_keypair()?;

    let handshake_data = b"QUIC handshake data";
    let signature = transport.sign_handshake_data(handshake_data)?;

    // Add local public key as trusted for testing
    let public_key = transport
        .get_local_public_key()
        .ok_or("No local public key")?
        .clone();
    transport.add_trusted_key("test_key".to_string(), public_key);

    let verification =
        transport.verify_handshake_signature("test_key", &signature, handshake_data)?;
    assert!(
        verification,
        "Handshake signature verification should succeed"
    );
    Ok(())
}

#[test]
fn test_signature_wire_format() -> Result<(), Box<dyn std::error::Error>> {
    let engine = FalconEngine::new(FalconVariant::Falcon1024);
    let (private_key, _) = engine.generate_keypair()?;

    let message = b"Wire format test";
    let signature = engine.sign(&private_key, message)?;

    let transport = FalconTransport::new(FalconVariant::Falcon1024);
    let exported = transport.export_signature(&signature);
    let imported = transport.import_signature(&exported)?;

    assert_eq!(signature.variant, imported.variant);
    assert_eq!(signature.signature_data, imported.signature_data);
    assert_eq!(signature.message_hash, imported.message_hash);
    assert_eq!(signature.signed_at, imported.signed_at);

    let falcon_512 = [&[0], &exported[1..]].concat();
    assert!(transport.import_signature(&falcon_512).is_err());
    Ok(())
}

#[test]
fn test_sign_certificate_data() -> Result<(), Box<dyn std::error::Error>> {
    let engine = FalconEngine::new(FalconVariant::Falcon1024);
    let (private_key, public_key) = engine.generate_keypair()?;

    let cert_data = b"fake DER certificate bytes for testing";
    let sig = sign_certificate_data(cert_data, &private_key)?;
    assert_eq!(sig.variant, FalconVariant::Falcon1024);

    let valid = verify_certificate_signature(cert_data, &sig, &public_key)?;
    assert!(valid, "FALCON cert signature should verify");

    let tampered = b"tampered certificate bytes";
    let invalid = verify_certificate_signature(tampered, &sig, &public_key)?;
    assert!(!invalid, "Tampered data should fail verification");

    Ok(())
}
