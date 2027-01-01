// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;
use std::ffi::CStr;

#[test]
fn generate_free_roundtrip() {
    let h = hypermesh_identity_generate();
    assert!(!h.is_null());
    unsafe { hypermesh_identity_free(h) };
}

#[test]
fn node_id_written() {
    let h = hypermesh_identity_generate();
    let mut buf = [0i8; 128];
    let rc = unsafe { hypermesh_identity_node_id(h, buf.as_mut_ptr(), buf.len()) };
    assert_eq!(rc, HM_OK);
    let s = unsafe { CStr::from_ptr(buf.as_ptr()) }
        .to_str()
        .expect("test: utf8");
    assert_eq!(s.len(), 64, "BLAKE3 hex node id is 64 chars");
    unsafe { hypermesh_identity_free(h) };
}

#[test]
fn node_id_buffer_too_small() {
    let h = hypermesh_identity_generate();
    let mut buf = [0i8; 8];
    let rc = unsafe { hypermesh_identity_node_id(h, buf.as_mut_ptr(), buf.len()) };
    assert_eq!(rc, HM_ERR_BUFFER_TOO_SMALL);
    unsafe { hypermesh_identity_free(h) };
}

#[test]
fn sign_then_verify_roundtrip() {
    let h = hypermesh_identity_generate();

    // Fetch public key (two-call).
    let mut pk_len = 0usize;
    let rc = unsafe { hypermesh_identity_public_key(h, std::ptr::null_mut(), 0, &mut pk_len) };
    assert_eq!(rc, HM_ERR_BUFFER_TOO_SMALL);
    let mut pk = vec![0u8; pk_len];
    let rc = unsafe { hypermesh_identity_public_key(h, pk.as_mut_ptr(), pk.len(), &mut pk_len) };
    assert_eq!(rc, HM_OK);

    // Sign. FALCON-1024 signatures are VARIABLE length, so a size probed
    // from one signing may be shorter than the next signature. Loop-grow
    // the buffer until the real signing fits (the robust caller pattern).
    let msg = b"hypermesh ffi signing test";
    let mut sig_len = 0usize;
    let _ = unsafe {
        hypermesh_identity_sign(
            h,
            msg.as_ptr(),
            msg.len(),
            std::ptr::null_mut(),
            0,
            &mut sig_len,
        )
    };
    let mut sig;
    loop {
        sig = vec![0u8; sig_len];
        let rc = unsafe {
            hypermesh_identity_sign(
                h,
                msg.as_ptr(),
                msg.len(),
                sig.as_mut_ptr(),
                sig.len(),
                &mut sig_len,
            )
        };
        if rc == HM_ERR_BUFFER_TOO_SMALL {
            continue; // sig_len now holds the larger required size
        }
        assert_eq!(rc, HM_OK);
        break;
    }
    sig.truncate(sig_len);

    // Verify: valid.
    let rc = unsafe {
        hypermesh_verify_signature(
            pk.as_ptr(),
            pk.len(),
            msg.as_ptr(),
            msg.len(),
            sig.as_ptr(),
            sig.len(),
        )
    };
    assert_eq!(rc, HM_VERIFY_OK);

    // Verify: tampered message must fail.
    let bad = b"tampered message";
    let rc = unsafe {
        hypermesh_verify_signature(
            pk.as_ptr(),
            pk.len(),
            bad.as_ptr(),
            bad.len(),
            sig.as_ptr(),
            sig.len(),
        )
    };
    assert_eq!(rc, HM_VERIFY_FAIL);

    unsafe { hypermesh_identity_free(h) };
}

#[test]
fn null_handle_safe() {
    let mut buf = [0i8; 128];
    let rc = unsafe { hypermesh_identity_node_id(std::ptr::null(), buf.as_mut_ptr(), buf.len()) };
    assert_eq!(rc, HM_ERR_NULL);
    unsafe { hypermesh_identity_free(std::ptr::null_mut()) };
}

#[test]
fn signed_proof_verify_null_safe() {
    let rc = unsafe { hypermesh_signed_proof_verify(std::ptr::null(), 0) };
    assert_eq!(rc, HM_ERR_NULL);
}

#[test]
fn signed_proof_verify_garbage_is_invalid() {
    let junk = b"not a wire signed proof";
    let rc = unsafe { hypermesh_signed_proof_verify(junk.as_ptr(), junk.len()) };
    assert_eq!(rc, HM_ERR_INVALID);
}

#[test]
fn signed_proof_verify_authentic_and_tampered() {
    // Build a genuine WireSignedProof the same way the Rust path does.
    use trustchain::proof_of_state::{StateProof, WireSignedProof};

    let id = FalconIdentity::generate();
    let proof = StateProof::new_for_testing();
    let proof_bytes = serde_json::to_vec(&proof).expect("test: serialize proof");

    let nonce = [7u8; 32];
    let mut hasher = blake3::Hasher::new();
    hasher.update(&proof_bytes);
    hasher.update(&nonce);
    let digest = hasher.finalize();
    let signature = id.sign(digest.as_bytes()).expect("test: sign");

    let wire = WireSignedProof {
        proof_bytes,
        signature,
        signer_pubkey: id.public_key.clone(),
        nonce,
    };
    let wire_json = serde_json::to_vec(&wire).expect("test: serialize wire");

    // Authentic proof verifies.
    let rc = unsafe { hypermesh_signed_proof_verify(wire_json.as_ptr(), wire_json.len()) };
    assert_eq!(rc, HM_VERIFY_OK, "authentic proof must verify");

    // Tamper the signature — must fail (PoS gate).
    let mut tampered = wire.clone();
    if let Some(b) = tampered.signature.get_mut(600) {
        *b ^= 0xFF;
    }
    let tampered_json = serde_json::to_vec(&tampered).expect("test: serialize");
    let rc = unsafe { hypermesh_signed_proof_verify(tampered_json.as_ptr(), tampered_json.len()) };
    assert_eq!(rc, HM_VERIFY_FAIL, "tampered proof must NOT verify");

    // The first byte names the algorithm. One that is not known is an error of its own.
    let mut unknown = wire;
    unknown.signature[0] ^= 0xFF;
    let unknown = serde_json::to_vec(&unknown).expect("test: serialize");
    let rc = unsafe { hypermesh_signed_proof_verify(unknown.as_ptr(), unknown.len()) };
    assert_eq!(rc, HM_ERR_INVALID, "an unknown algorithm must NOT verify");
}
