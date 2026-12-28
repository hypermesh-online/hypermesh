use std::sync::Arc;

use blockmatrix::blockchain::NodeBlockchain;
use blockmatrix::identity::FalconIdentity;
use blockmatrix::matrix::coordinate::MatrixCoordinate;
use trustchain::proof_of_state::StateProofOps;

use super::*;

fn package(name: &str, publisher: &str, version: &str) -> CatalogPackage {
    CatalogPackage {
        name: name.into(),
        publisher: publisher.into(),
        version: version.into(),
        content_id: "c".repeat(64),
        size: 7,
        license: "MIT".into(),
        description: "Counts".into(),
        tags: vec!["counter".into()],
        dependencies: BTreeMap::from([("tool".into(), "^1".into())]),
    }
}

/// Both versions are written to one chain, as the node that publishes them does.
#[tokio::test]
async fn versions_are_read_back_from_the_chain() {
    let identity = FalconIdentity::generate();
    let id = identity.node_id.clone();
    let coordinate = MatrixCoordinate::new(1, 2, 3).expect("test: coordinate");
    let chain = NodeBlockchain::new(coordinate).with_signer(Arc::new(identity));
    let proof = StateProof::generate_from_network(&id).await;
    let proof = proof.expect("test: proof");
    let versions = [package("app", &id, "1.0.0"), package("app", &id, "1.1.0")];
    let mut packages = Packages::default();
    let mut asset = None;
    for (i, package) in versions.iter().enumerate() {
        let entry = entry_for(package, i == 0, &proof).expect("test: entry");
        asset.get_or_insert(entry.asset_hash);
        assert_eq!(asset, Some(entry.asset_hash), "one asset");
        chain.add_block(vec![entry]).await.expect("test: written");
    }
    let written = chain.asset_lineage(&asset.expect("test: an asset")).await;
    for entry in &written.entries {
        let (version, package) = read(entry).expect("test: a version");
        packages.add(version, package);
    }
    let newest_first: Vec<_> = packages.all().cloned().collect();
    assert_eq!(newest_first, [versions[1].clone(), versions[0].clone()]);

    let mut other = versions[0].clone();
    other.content_id = "d".repeat(64);
    packages.add(Version::new(1, 0, 0), other);
    assert_eq!(
        packages.all().last(),
        Some(&versions[0]),
        "it cannot change"
    );
}

/// A peer writes what it likes into its own entries.
#[tokio::test]
async fn an_entry_that_is_not_what_it_says_is_not_read() {
    let (id, other) = ("a".repeat(64), "b".repeat(64));
    let proof = StateProof::generate_from_network(&id).await;
    let proof = proof.expect("test: proof");
    let entry = |package| entry_for(&package, true, &proof).expect("test: entry");
    assert!(read(&entry(package("app", &id, "1.0.0"))).is_some());
    assert!(
        read(&entry(package("app", &other, "1.0.0"))).is_none(),
        "another's name"
    );
    assert!(
        read(&entry(package("../app", &id, "1.0.0"))).is_none(),
        "no name"
    );
    assert!(
        read(&entry(package("app", &id, "one"))).is_none(),
        "no version"
    );
    let mut no_files = package("app", &id, "1.0.0");
    no_files.content_id = "../../etc".into();
    assert!(read(&entry(no_files)).is_none(), "no asset");
    let mut renamed = entry(package("app", &id, "1.0.0"));
    renamed.asset_hash = entry(package("bank", &id, "1.0.0")).asset_hash;
    assert!(read(&renamed).is_none(), "on the chain of another package");
    let mut endless = package("app", &id, "1.0.0");
    endless.description = "x".repeat(LARGEST_RECORD);
    assert!(entry_for(&endless, true, &proof).is_err());
}
