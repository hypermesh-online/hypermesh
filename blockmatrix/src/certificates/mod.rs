// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Certificates and names for this node's assets, and the certificates it holds for those of
//! others.
//!
//! Every node is the authority of its own assets ([`trustchain::ca::asset`]). The
//! [desk](CertificateDesk) answers the nodes that ask it; an [enquiry] is what this node asks of
//! itself or of another. Who may have a certificate is what its [records] say: the owner, and
//! whoever the asset is shared with. They may also ask for its names, and for those of a public
//! asset everybody.

pub mod enquiry;
mod held;
mod records;

use std::net::IpAddr;
use std::path::Path;
use std::sync::Arc;

use anyhow::Result;
use hypermesh_lib::{private_dir, NetworkId};
use serde::{Deserialize, Serialize};
use tracing::info;
use trustchain::ca::asset::{Asker, AssetAuthority, AssetCertificate, CertificateOrder};
use trustchain::ct::log::{LogPage, Revocation};

use crate::blockchain::node_chain::NodeBlockchain;
use crate::identity::FalconIdentity;
use crate::network::receipt::for_others;
pub use held::{HeldCertificate, HeldCertificates};
use records::ChainRecords;

/// What a node asks an asset's owner.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Question {
    /// For a challenge, which the next order has to answer.
    Challenge,
    Order(CertificateOrder),
    /// For a certificate the owner issued, and whether it still stands. `seen` is the size of the
    /// owner's log when the asker last saw it.
    Find {
        serial: String,
        seen: u64,
    },
    /// For the owner's log, from this entry on.
    Log(u64),
    /// For the asset that has this name.
    Name(String),
}

/// What the owner answers.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Answer {
    Challenge([u8; 32]),
    Issued(Box<AssetCertificate>),
    Found(Box<AssetCertificate>, Option<Revocation>),
    Log(LogPage),
    /// `None` if the owner has no such name, or the asker may not know of its asset.
    Named(Option<Named>),
    Refused(String),
}

/// What a name stands for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Named {
    pub asset: String,
    pub address: String,
}

pub struct CertificateDesk {
    pub(crate) identity: Arc<FalconIdentity>,
    pub(crate) network: NetworkId,
    records: Arc<ChainRecords>,
    pub authority: AssetAuthority,
    pub held: HeldCertificates,
}

impl CertificateDesk {
    /// Open this node's authority, and the certificates it holds.
    pub async fn open(
        data_dir: &Path,
        network_id: &str,
        chain: Arc<NodeBlockchain>,
        identity: Arc<FalconIdentity>,
    ) -> Result<Self> {
        let network = NetworkId::from_wire_str(network_id);
        let records = Arc::new(ChainRecords::new(chain, data_dir, &identity.node_id));
        let folder = data_dir.join("trustchain");
        let held = data_dir.join("certificates");
        private_dir(&held)?;
        Ok(Self {
            authority: AssetAuthority::open(&folder, identity.clone(), network, records.clone())
                .await?,
            records,
            held: HeldCertificates::in_folder(held),
            identity,
            network,
        })
    }

    /// Answer the node that proved to hold `public_key`, connected from `address`.
    pub async fn answer(
        &self,
        question: &Question,
        node: &str,
        public_key: &[u8],
        address: Option<IpAddr>,
    ) -> Answer {
        let asker = Asker {
            public_key,
            address: address.map(|address| address.to_canonical()),
        };
        self.judge(question, node, asker).await.unwrap_or_else(|e| {
            info!("Refused {node} a certificate: {e:#}");
            Answer::Refused(for_others(&e, format!("{e:#}")))
        })
    }

    async fn judge(&self, question: &Question, node: &str, asker: Asker<'_>) -> Result<Answer> {
        Ok(match question {
            Question::Challenge => Answer::Challenge(self.authority.challenge(node)),
            Question::Order(order) => {
                let issued = self.authority.issue(order, asker).await?;
                info!("Issued {node} a certificate for asset {}", order.asset);
                Answer::Issued(Box::new(issued))
            }
            Question::Find { serial, seen } => match self.authority.find(serial, *seen)? {
                Some((found, revoked)) => Answer::Found(Box::new(found), revoked),
                None => Answer::Refused(format!("this node issued no certificate {serial}")),
            },
            Question::Log(from) => Answer::Log(self.authority.log_page(*from)),
            Question::Name(name) => Answer::Named(self.records.named(name, node).await?),
        })
    }
}
