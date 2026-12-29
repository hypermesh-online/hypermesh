// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use std::time::Duration;

use super::*;
use crate::identity::FalconIdentity;

const LIST: &[u8] = b"0a1b  hypermesh.tar.gz\n";

async fn signed_by(dir: &Path) -> (FalconIdentity, FileSignature) {
    let us = FalconIdentity::load_or_create(&dir.join("identity")).expect("test: identity");
    let signed = sign_file(&dir.join("trustchain"), &us, LIST).await;
    (us, signed.expect("test: sign"))
}

#[tokio::test]
async fn a_signature_is_the_signers_and_the_files_and_outlives_requests() {
    let (dir, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (us, signed) = signed_by(dir.path()).await;
    let (them, theirs) = signed_by(other.path()).await;
    let signer = check_file(LIST, &signed.proof, &us.node_id).expect("ours");

    assert!(check_file(b"0a1c  hypermesh.tar.gz\n", &signed.proof, &us.node_id).is_err());
    assert!(check_file(LIST, &signed.proof, &them.node_id).is_err());
    let read = |proof| bincode::deserialize::<FileProof>(proof).unwrap();
    let mixed = |change: fn(&mut FileProof, FileProof)| {
        let mut proof = read(&signed.proof);
        change(&mut proof, read(&theirs.proof));
        check_file(LIST, &bincode::serialize(&proof).unwrap(), &us.node_id)
    };
    assert!(mixed(|_, _| ()).is_ok());
    assert!(mixed(|ours, theirs| ours.root = theirs.root).is_err());
    assert!(mixed(|ours, theirs| ours.file_proof = theirs.file_proof).is_err());
    // A proof about the root says nothing about a file.
    assert!(mixed(|ours, _| ours.file_proof = ours.root_proof.clone()).is_err());

    // The root is the one the node began with, and what it signs is what openssl reads.
    begin_again(dir.path(), &us, &signer).await;
    let key = pem::parse(&signer.root_key).unwrap();
    let (_, key) = x509_parser::x509::SubjectPublicKeyInfo::from_der(key.contents()).unwrap();
    ring::signature::UnparsedPublicKey::new(
        &ring::signature::ECDSA_P256_SHA256_ASN1,
        &key.subject_public_key.data,
    )
    .verify(LIST, &signed.signature)
    .expect("test: the plain signature");
}

async fn begin_again(dir: &Path, us: &FalconIdentity, before: &FileSigner) {
    let again = sign_file(&dir.join("trustchain"), us, LIST).await.unwrap();
    let again = check_file(LIST, &again.proof, &us.node_id).unwrap();
    assert_eq!(again.root_key, before.root_key);
}

#[tokio::test]
async fn a_file_that_could_be_a_certificate_is_not_signed() {
    let dir = tempfile::tempdir().unwrap();
    let (us, _) = signed_by(dir.path()).await;
    let folder = dir.path().join("trustchain");
    let root = std::fs::read(folder.join("root.der")).unwrap();
    for file in [&root[..], &root[4..], b"text\0"] {
        assert!(sign_file(&folder, &us, file).await.is_err());
    }
}

/// A release is installed long after it was signed.
#[tokio::test]
async fn a_year_old_signature_holds() {
    let dir = tempfile::tempdir().unwrap();
    let (us, signed) = signed_by(dir.path()).await;
    let mut proof: FileProof = bincode::deserialize(&signed.proof).unwrap();
    let mut state: hypermesh_lib::StateProof =
        serde_json::from_slice(&proof.file_proof.proof_bytes).unwrap();
    let then = SystemTime::now() - Duration::from_secs(365 * 24 * 3600);
    state.time_proof = hypermesh_lib::TimeProof::new_at(Duration::ZERO, then, 1);
    let bytes = serde_json::to_vec(&state).unwrap();
    proof.file_proof = crate::proof_of_state::contextual_verifier::sealed(bytes, &us).unwrap();
    let signer = check_file(LIST, &bincode::serialize(&proof).unwrap(), &us.node_id);
    assert_eq!(signer.unwrap().signed, then);
}
