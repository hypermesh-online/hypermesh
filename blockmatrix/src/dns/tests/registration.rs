// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;
use crate::dns::{DnsRecordData, DnsRecordType};
use crate::proof_of_state::proof_of_state_integration::{
    SpaceProof, StakeProof, TimeProof, WorkProof,
};
use std::net::Ipv6Addr;
use std::time::Duration;

fn create_test_record(domain: &str) -> DnsRecord {
    DnsRecord::new(
        domain.to_string(),
        DnsRecordType::AAAA,
        DnsRecordData::AAAA(Ipv6Addr::LOCALHOST),
        300,
        "node-1".to_string(),
    )
}

fn create_test_proof() -> StateProof {
    let stake = StakeProof::new("holder".to_string(), "holder-id".to_string());
    let time = TimeProof::new(Duration::from_secs(10));
    let space = SpaceProof::new("node".to_string(), "/storage".to_string(), 1024 * 1024);
    let work = WorkProof::new(
        "owner".to_string(),
        "workload".to_string(),
        *blake3::hash(format!("{}:{}", "owner", "workload").as_bytes()).as_bytes(),
    );

    StateProof::new(stake, time, space, work)
}

#[tokio::test]
async fn test_public_registration() {
    let pool_manager = Arc::new(DnsPoolManager::new());
    let validator = Arc::new(DnsValidator::new(false));
    let registrar = DnsRegistrar::new(pool_manager, validator);

    let domain = Domain::parse("nike").expect("test: expected success");
    let record = create_test_record("nike");
    let proof = create_test_proof();

    let registration = registrar
        .register_public(domain, record, proof)
        .await
        .expect("test: expected success");

    assert_eq!(registration.status, RegistrationStatus::Active);
    assert!(registration.tx_hash.is_some());
}

#[tokio::test]
async fn test_federated_registration() {
    let pool_manager = Arc::new(DnsPoolManager::new());
    let validator = Arc::new(DnsValidator::new(false));
    let registrar = DnsRegistrar::new(pool_manager, validator);

    let domain = Domain::parse("admin.nike").expect("test: expected success");
    let record = create_test_record("admin.nike");
    let proof = create_test_proof();

    let registration = registrar
        .register_federated(domain, "nike-internal".to_string(), record, proof)
        .await
        .expect("test: expected success");

    assert_eq!(registration.status, RegistrationStatus::Active);
    assert!(registration.tx_hash.is_some());
}

#[tokio::test]
async fn test_get_registration() {
    let pool_manager = Arc::new(DnsPoolManager::new());
    let validator = Arc::new(DnsValidator::new(false));
    let registrar = DnsRegistrar::new(pool_manager, validator);

    let domain = Domain::parse("nike").expect("test: expected success");
    let record = create_test_record("nike");
    let proof = create_test_proof();

    registrar
        .register_public(domain, record, proof)
        .await
        .expect("test: expected success");

    let registration = registrar
        .get_registration("nike")
        .await
        .expect("test: async operation");
    assert!(registration.is_some());
    assert_eq!(
        registration.expect("test: assertion value").domain.full,
        "nike"
    );
}
