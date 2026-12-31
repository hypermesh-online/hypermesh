// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! A node asks the owner of an asset for a certificate: real identities, proofs, keys and files.

use std::net::IpAddr;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use anyhow::Result;
use async_trait::async_trait;
use hypermesh_lib::proof::TimeProof;
use hypermesh_lib::{NetworkId, NodeSigner, StateProof, WireSignedProof};
use trustchain::ca::asset::{
    Asker, AssetAuthority, AssetCertificate, AssetRecords, CertificateOrder, PendingCertificate,
    Standing, Wanted,
};
use trustchain::ct::log::{check_log, SignedHead};
use trustchain::identity::FalconIdentity;

const NETWORK: NetworkId = NetworkId([7; 16]);
const ASSET: &str = "a55e7";

/// The owner's records: one asset, shared with one node.
struct SharedWith(String);

#[async_trait]
impl AssetRecords for SharedWith {
    async fn standing(&self, asset: &str, node: &str) -> Option<Standing> {
        (asset == ASSET && node == self.0).then(|| Standing {
            valid_secs: 3600,
            names: vec!["shop.home".into()],
            public: false,
        })
    }
}

struct Owner {
    dir: tempfile::TempDir,
    node: Arc<FalconIdentity>,
    holder: Arc<FalconIdentity>,
    authority: AssetAuthority,
}

fn identity(dir: &std::path::Path, name: &str) -> Result<Arc<FalconIdentity>> {
    Ok(Arc::new(FalconIdentity::load_or_create(&dir.join(name))?))
}

fn address() -> IpAddr {
    "fd00::2".parse().expect("test: address")
}

impl Owner {
    async fn new() -> Result<Self> {
        let dir = tempfile::tempdir()?;
        let node = identity(dir.path(), "owner")?;
        let holder = identity(dir.path(), "holder")?;
        let authority = Self::open(&dir, &node, &holder).await?;
        Ok(Self {
            dir,
            node,
            holder,
            authority,
        })
    }

    async fn open(
        dir: &tempfile::TempDir,
        node: &Arc<FalconIdentity>,
        holder: &FalconIdentity,
    ) -> Result<AssetAuthority> {
        let records = Arc::new(SharedWith(holder.node_id.clone()));
        AssetAuthority::open(&dir.path().join("ca"), node.clone(), NETWORK, records).await
    }

    /// An order of the holder for `asset`, on a fresh challenge.
    async fn order(&self, asset: &str, seen: Option<&SignedHead>) -> Result<PendingCertificate> {
        let wanted = Wanted {
            asset: asset.into(),
            names: vec!["Shop.home".into()],
            addresses: vec![address()],
        };
        let challenge = self.authority.challenge(&self.holder.node_id);
        let (us, owner) = (self.holder.as_ref(), &self.node.node_id);
        PendingCertificate::create(us, owner, NETWORK, &wanted, challenge, seen).await
    }

    async fn issue(&self, order: &CertificateOrder) -> Result<AssetCertificate> {
        let public_key = self.holder.public_key_bytes();
        let address = Some(address());
        let asker = Asker {
            public_key,
            address,
        };
        self.authority.issue(order, asker).await
    }

    async fn refusal(&self, order: &CertificateOrder) -> String {
        match self.issue(order).await {
            Ok(_) => "issued".into(),
            Err(e) => format!("{e:#}"),
        }
    }

    /// The order with its proof changed, and signed again by its node.
    fn with_proof(
        &self,
        order: &CertificateOrder,
        change: impl FnOnce(&mut StateProof),
    ) -> Result<CertificateOrder> {
        edit(order, |wire| {
            let mut proof: StateProof = serde_json::from_slice(&wire.proof_bytes)?;
            change(&mut proof);
            wire.proof_bytes = serde_json::to_vec(&proof)?;
            let signed = [&wire.proof_bytes[..], &wire.nonce].concat();
            wire.signature = self.holder.sign(blake3::hash(&signed).as_bytes())?;
            Ok(())
        })
    }
}

/// The order with its signed proof changed.
fn edit(
    order: &CertificateOrder,
    change: impl FnOnce(&mut WireSignedProof) -> Result<()>,
) -> Result<CertificateOrder> {
    let mut order = serde_json::to_value(order)?;
    let proof: Vec<u8> = serde_json::from_value(order["proof"].take())?;
    let mut wire: WireSignedProof = serde_json::from_slice(&proof)?;
    change(&mut wire)?;
    order["proof"] = serde_json::to_value(serde_json::to_vec(&wire)?)?;
    Ok(serde_json::from_value(order)?)
}

#[tokio::test]
async fn the_certificate_is_for_the_askers_key_and_checks_against_the_owner() -> Result<()> {
    let owner = Owner::new().await?;
    let pending = owner.order(ASSET, None).await?;
    let issued = owner.issue(pending.order()).await?;
    let (facts, key) = pending.accept(&issued, None)?;
    assert_eq!(
        (facts.asset.as_str(), &facts.node),
        (ASSET, &owner.holder.node_id)
    );
    assert_eq!(facts.names, ["shop.home"]);
    assert_eq!(facts.addresses, [address()]);
    assert!(facts.not_after - facts.not_before <= 3600 + 600);
    assert!(key.contains("PRIVATE KEY"));

    // Not another node's, and not another order's.
    assert!(issued.check(&owner.holder.node_id, None).is_err());
    let other = owner.order(ASSET, None).await?;
    assert!(other.accept(&issued, None).is_err());
    let mut forged = issued.clone();
    forged.root = Owner::new().await?.issue_one().await?.root;
    assert!(forged.check(&owner.node.node_id, None).is_err());
    let mut changed = issued;
    let last = changed.certificate.len() - 1;
    changed.certificate[last] ^= 1;
    assert!(changed.check(&owner.node.node_id, None).is_err());
    Ok(())
}

impl Owner {
    async fn issue_one(&self) -> Result<AssetCertificate> {
        let pending = self.order(ASSET, None).await?;
        self.issue(pending.order()).await
    }
}

#[tokio::test]
async fn each_of_the_four_proofs_is_needed() -> Result<()> {
    let owner = Owner::new().await?;
    let changes: [(&str, fn(&mut StateProof)); 8] = [
        ("space", |p| p.space_proof.node_id = "elsewhere".into()),
        ("SPACE", |p| p.space_proof.storage_path.clear()),
        ("stake", |p| p.stake_proof.stake_holder_id.clear()),
        ("work", |p| p.work_proof.owner_id = "somebody".into()),
        ("WORK", |p| p.work_proof.work_hash = [0; 32]),
        ("another request", |p| p.work_proof.work_hash = [1; 32]),
        ("TIME", |p| p.time_proof.proof_hash.clear()),
        ("too old", |p| {
            let then = SystemTime::now() - Duration::from_secs(90);
            p.time_proof = TimeProof::new_at(Duration::ZERO, then, 1);
        }),
    ];
    for (why, change) in changes {
        let pending = owner.order(ASSET, None).await?;
        let changed = owner.with_proof(pending.order(), change)?;
        let refusal = owner.refusal(&changed).await;
        assert!(refusal.contains(why), "{why}: {refusal}");
    }
    let pending = owner.order(ASSET, None).await?;
    let same = owner.with_proof(pending.order(), |_| ())?;
    assert_eq!(
        owner.refusal(&same).await,
        "issued",
        "signing again is no change"
    );
    Ok(())
}

#[tokio::test]
async fn an_unsigned_or_changed_order_is_refused() -> Result<()> {
    let owner = Owner::new().await?;
    let pending = owner.order(ASSET, None).await?;
    let unsigned = edit(pending.order(), |wire| {
        wire.signature.clear();
        Ok(())
    })?;
    assert!(owner
        .refusal(&unsigned)
        .await
        .contains("malformed signature"));

    let pending = owner.order(ASSET, None).await?;
    let changed = edit(pending.order(), |wire| {
        let mut proof: StateProof = serde_json::from_slice(&wire.proof_bytes)?;
        proof.space_proof.total_storage += 1;
        wire.proof_bytes = serde_json::to_vec(&proof)?;
        Ok(())
    })?;
    assert!(owner.refusal(&changed).await.contains("does not fit"));

    // A signing request whose key did not sign it.
    let pending = owner.order(ASSET, None).await?;
    let mut order = serde_json::to_value(pending.order())?;
    let mut csr: Vec<u8> = serde_json::from_value(order["csr"].take())?;
    let last = csr.len() - 1;
    csr[last] ^= 1;
    order["csr"] = serde_json::to_value(csr)?;
    let order = serde_json::from_value(order)?;
    assert!(owner.refusal(&order).await.contains("signing request"));
    Ok(())
}

#[tokio::test]
async fn only_whom_the_asset_is_shared_with_gets_one() -> Result<()> {
    let owner = Owner::new().await?;
    let stranger = identity(owner.dir.path(), "stranger")?;
    let wanted = Wanted {
        asset: ASSET.into(),
        names: vec![],
        addresses: vec![],
    };
    let ask = |asset: &str, who: Arc<FalconIdentity>, signer: Arc<FalconIdentity>| {
        let wanted = Wanted {
            asset: asset.into(),
            ..wanted.clone()
        };
        let owner = &owner;
        async move {
            let challenge = owner.authority.challenge(&who.node_id);
            let issuer = &owner.node.node_id;
            let signer = signer.as_ref();
            let pending =
                PendingCertificate::create(signer, issuer, NETWORK, &wanted, challenge, None);
            let asker = Asker {
                public_key: who.public_key_bytes(),
                address: Some(address()),
            };
            let issued = owner.authority.issue(pending.await?.order(), asker).await;
            anyhow::Ok(issued.map_or_else(|e| format!("{e:#}"), |_| "issued".into()))
        }
    };
    let holder = owner.holder.clone();
    assert_eq!(ask(ASSET, holder.clone(), holder.clone()).await?, "issued");
    let unshared = ask(ASSET, stranger.clone(), stranger.clone()).await?;
    let missing = ask("no such asset", stranger.clone(), stranger.clone()).await?;
    assert!(unshared.contains("not shared"), "{unshared}");
    assert_eq!(unshared, missing, "a refusal does not tell what there is");
    let borrowed = ask(ASSET, holder, stranger).await?;
    assert!(borrowed.contains("another node"), "{borrowed}");
    Ok(())
}

#[tokio::test]
async fn a_certificate_carries_only_names_and_addresses_that_belong() -> Result<()> {
    let owner = Owner::new().await?;
    let (holder, issuer) = (owner.holder.as_ref(), &owner.node.node_id);
    for (name, address, why) in [
        ("bank.example", address(), "not registered"),
        ("shop.home", "fd00::3".parse()?, "not from fd00::3"),
    ] {
        let wanted = Wanted {
            asset: ASSET.into(),
            names: vec![name.into()],
            addresses: vec![address],
        };
        let challenge = owner.authority.challenge(&holder.node_id);
        let pending =
            PendingCertificate::create(holder, issuer, NETWORK, &wanted, challenge, None).await?;
        let refusal = owner.refusal(pending.order()).await;
        assert!(refusal.contains(why), "{refusal}");
    }
    for name in ["*.home", "a..b", "-a", "a b", ""] {
        let wanted = Wanted {
            asset: ASSET.into(),
            names: vec![name.into()],
            addresses: vec![],
        };
        let made =
            PendingCertificate::create(holder, issuer, NETWORK, &wanted, [0; 32], None).await;
        assert!(made.is_err(), "`{name}`");
    }
    Ok(())
}

#[tokio::test]
async fn the_same_order_twenty_times_gives_one_certificate() -> Result<()> {
    let owner = Owner::new().await?;
    let pending = owner.order(ASSET, None).await?;
    let all = (0..20).map(|_| owner.refusal(pending.order()));
    let answers = futures::future::join_all(all).await;
    let issued = answers.iter().filter(|answer| *answer == "issued").count();
    assert_eq!((issued, owner.authority.issued().len()), (1, 1));
    Ok(())
}

#[tokio::test]
async fn a_node_holds_no_more_than_32_valid_ones_for_an_asset() -> Result<()> {
    let owner = Owner::new().await?;
    for _ in 0..32 {
        owner.issue(owner.order(ASSET, None).await?.order()).await?;
    }
    let next = owner.order(ASSET, None).await?;
    let refusal = owner.refusal(next.order()).await;
    assert!(refusal.contains("32 valid certificates"), "{refusal}");

    let given_up = owner.authority.issued()[0].facts.serial.clone();
    owner.authority.revoke(&given_up, "no longer used")?;
    let next = owner.order(ASSET, None).await?;
    assert_eq!(owner.refusal(next.order()).await, "issued");
    Ok(())
}

#[tokio::test]
async fn an_order_answers_its_own_challenge_and_asset_only() -> Result<()> {
    let owner = Owner::new().await?;
    let early = owner.order(ASSET, None).await?;
    let late = owner.order(ASSET, None).await?;
    let refusal = owner.refusal(early.order()).await;
    assert!(refusal.contains("another request"), "{refusal}");
    // That attempt used up the challenge of the later one.
    assert!(owner.refusal(late.order()).await.contains("no challenge"));

    let other = owner.order("other", None).await?;
    let mut order = serde_json::to_value(other.order())?;
    order["asset"] = ASSET.into();
    let refusal = owner.refusal(&serde_json::from_value(order)?).await;
    assert!(refusal.contains("another request"), "{refusal}");
    assert!(owner.authority.issued().is_empty());
    Ok(())
}

#[tokio::test]
async fn certificates_stay_good_and_logged_when_the_owner_restarts() -> Result<()> {
    let mut owner = Owner::new().await?;
    let issuer = owner.node.node_id.clone();
    let first = owner.issue_one().await?;
    let facts = first.check(&issuer, None)?;
    owner.authority = Owner::open(&owner.dir, &owner.node, &owner.holder).await?;

    let seen = &first.receipt.head;
    let (found, revoked) = owner
        .authority
        .find(&facts.serial, seen.size)?
        .expect("found");
    assert_eq!(found.check(&issuer, Some(seen))?, facts);
    assert!(revoked.is_none());
    let pending = owner.order(ASSET, Some(seen)).await?;
    let second = owner.issue(pending.order()).await?;
    pending.accept(&second, Some(seen))?;
    assert_eq!(second.root, first.root);

    let page = owner.authority.log_page(0);
    let head = page.head.expect("a head");
    check_log(&page.lines, &head, owner.node.public_key_bytes())?;
    assert!(check_log(&page.lines[1..], &head, owner.node.public_key_bytes()).is_err());

    assert_eq!(
        owner
            .authority
            .revoke_all(ASSET, &owner.holder.node_id, "over")?,
        2
    );
    owner.authority = Owner::open(&owner.dir, &owner.node, &owner.holder).await?;
    let (_, revoked) = owner.authority.find(&facts.serial, 0)?.expect("found");
    assert_eq!(revoked.map(|r| r.reason).as_deref(), Some("over"));

    // An owner that begins a new log is found out by whoever saw the old one.
    std::fs::remove_file(owner.dir.path().join("ca/log.jsonl"))?;
    std::fs::remove_file(owner.dir.path().join("ca/log.head"))?;
    owner.authority = Owner::open(&owner.dir, &owner.node, &owner.holder).await?;
    let pending = owner.order(ASSET, Some(&head)).await?;
    let third = owner.issue(pending.order()).await?;
    assert!(pending.accept(&third, Some(&head)).is_err());
    Ok(())
}
