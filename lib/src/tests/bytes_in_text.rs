use crate::proof::WireSignedProof;

fn proof() -> WireSignedProof {
    WireSignedProof {
        proof_bytes: b"{}".to_vec(),
        signature: vec![0x3a; 1280],
        signer_pubkey: (0..=255).collect(),
        nonce: [7; 32],
    }
}

#[test]
fn json_carries_base64_and_reads_the_lists_of_before() {
    let json = serde_json::to_value(proof()).expect("test: write");
    assert_eq!(json["proof_bytes"], "e30=");
    let read = serde_json::from_value::<WireSignedProof>(json.clone());
    assert_eq!(read.expect("test: read"), proof());

    let mut before = json.clone();
    before["proof_bytes"] = serde_json::json!([123, 125]);
    let read = serde_json::from_value::<WireSignedProof>(before);
    assert_eq!(read.expect("test: read a list"), proof());

    for broken in [
        serde_json::json!("e30"),
        serde_json::json!([256]),
        serde_json::json!(5),
    ] {
        let mut json = json.clone();
        json["proof_bytes"] = broken;
        assert!(serde_json::from_value::<WireSignedProof>(json).is_err());
    }
}

/// What a chain is written in, and hashed over.
#[test]
fn formats_of_bytes_stay_as_they_were() {
    let proof = proof();
    let as_ever = (
        &proof.proof_bytes,
        &proof.signature,
        &proof.signer_pubkey,
        proof.nonce,
    );
    let written = bincode::serialize(&proof).expect("test: write");
    assert_eq!(
        written,
        bincode::serialize(&as_ever).expect("test: as ever")
    );
    let read = bincode::deserialize::<WireSignedProof>(&written);
    assert_eq!(read.expect("test: read"), proof);
}
