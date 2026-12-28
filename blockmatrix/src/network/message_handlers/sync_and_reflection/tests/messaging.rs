// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;
use crate::identity::FalconIdentity;
use crate::messaging::message::DirectMessage;
use crate::network::peer_auth::{self, AuthenticatedPeer};
use crate::sharing::invite::ShareInvite;

const US: &str = "us";

/// `sender` is connected and authenticated; so is an unrelated `other`.
struct Scene {
    sender: FalconIdentity,
    other: FalconIdentity,
    peers: AuthenticatedPeers,
}

impl Scene {
    async fn new() -> Self {
        let scene = Self {
            sender: FalconIdentity::generate(),
            other: FalconIdentity::generate(),
            peers: peer_auth::new_authenticated_peers(),
        };
        for identity in [&scene.sender, &scene.other] {
            let peer = AuthenticatedPeer {
                node_id: identity.node_id.clone(),
                connection_id: identity.node_id.clone(),
                pubkey: identity.public_key.clone(),
                coordinate: (1, 1, 1),
                network_id: NetworkId::from_wire_str("net"),
                authenticated_at: std::time::Instant::now(),
                proof_bytes: vec![1],
                kyber_pubkey: None,
            };
            assert!(peer_auth::register_authenticated_peer(&scene.peers, peer).await);
        }
        scene
    }

    fn us(&self) -> Us<'_> {
        Us {
            node_id: US,
            peers: &self.peers,
        }
    }

    fn message(&self, recipient: &str) -> DirectMessage {
        let sender = self.sender.node_id.clone();
        let mut msg = DirectMessage::new(sender, None, recipient.into(), "text/plain".into(), None);
        msg.sign(&self.sender).expect("test: sign");
        msg
    }

    fn invite(&self, id: &str, name: &str) -> ShareInvite {
        let sender = self.sender.node_id.clone();
        let mut invite = ShareInvite::new(
            id.into(),
            "asset".into(),
            sender,
            None,
            US.into(),
            name.into(),
            1,
            1,
            vec![],
            0,
        );
        invite.sign(&self.sender).expect("test: sign");
        invite
    }
}

fn json(value: &impl serde::Serialize) -> Vec<u8> {
    serde_json::to_vec(value).expect("test: encode")
}

#[tokio::test]
async fn only_an_untouched_message_from_its_own_sender_to_us_is_kept() {
    let scene = Scene::new().await;
    let (us, store) = (scene.us(), MessageStore::new(None));
    let sender = scene.sender.node_id.as_str();
    let good = scene.message(US);

    let mut altered = good.clone();
    altered.content_type = "text/html".into();
    let elsewhere = scene.message("someone-else");
    let refused = [
        (
            "delivered by another peer",
            &good,
            scene.other.node_id.as_str(),
        ),
        ("altered after signing", &altered, sender),
        ("addressed to another node", &elsewhere, sender),
        ("from a peer that is not connected", &good, "stranger"),
    ];
    for (why, msg, peer) in refused {
        let outcome = accept_direct_message(&json(msg), peer, &us, &store).await;
        assert!(outcome.is_err(), "{why}");
    }
    assert!(store.list_for_recipient(US).await.is_empty());

    let first = accept_direct_message(&json(&good), sender, &us, &store).await;
    first.expect("test: a good message");
    let resent = accept_direct_message(&json(&good), sender, &us, &store).await;
    resent.expect("test: a resend is acknowledged");
    assert_eq!(store.list_for_recipient(US).await.len(), 1);
}

#[tokio::test]
async fn a_taken_id_never_replaces_what_we_hold() {
    let scene = Scene::new().await;
    let (us, sender) = (scene.us(), scene.sender.node_id.as_str());

    let store = MessageStore::new(None);
    let held = scene.message(US);
    let mut second = scene.message(US);
    second.message_id = held.message_id.clone();
    second.content_type = "text/html".into();
    second.sign(&scene.sender).expect("test: sign");
    let first = accept_direct_message(&json(&held), sender, &us, &store).await;
    first.expect("test: first message");
    let outcome = accept_direct_message(&json(&second), sender, &us, &store).await;
    assert!(outcome.is_err());
    let kept = store.get(&held.message_id).await.expect("test: held");
    assert_eq!(kept.content_type, "text/plain");

    let inbox = InboxStore::new(None);
    let first = json(&scene.invite("inv", "report"));
    let second = json(&scene.invite("inv", "malware"));
    let outcome = accept_share_invite(&first, sender, &us, &inbox).await;
    outcome.expect("test: first invite");
    assert!(accept_share_invite(&second, sender, &us, &inbox)
        .await
        .is_err());
    let kept = inbox.get("inv").await.expect("test: held");
    assert_eq!(kept.asset_name, "report");
}

#[tokio::test]
async fn an_invite_is_judged_like_a_message() {
    let scene = Scene::new().await;
    let (us, inbox) = (scene.us(), InboxStore::new(None));
    let good = scene.invite("inv", "report");
    let mut altered = good.clone();
    altered.asset_name = "another".into();

    let (sender, other) = (&scene.sender.node_id, &scene.other.node_id);
    for (invite, peer) in [(&good, other), (&altered, sender)] {
        let outcome = accept_share_invite(&json(invite), peer, &us, &inbox).await;
        assert!(outcome.is_err());
    }
    assert!(inbox.get("inv").await.is_none());
}
