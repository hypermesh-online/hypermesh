// Copyright (c) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! P2P file sharing.
//!
//! A sender signs a [`ShareInvite`](invite::ShareInvite) holding the shard map
//! and sends it over STOQ; the recipient's [`InboxStore`](inbox::InboxStore)
//! keeps it until the user accepts or dismisses it. The invite carries no key.
//! The recipient asks for one when it needs it ([`key_exchange`]), the owner
//! hands it to the nodes it shared with ([`key_desk`], [`grants`]), and the
//! recipient keeps it only while it is valid ([`lent_keys`]).

pub mod grants;
pub mod inbox;
pub mod invite;
pub mod key_custody;
pub mod key_desk;
pub mod key_exchange;
pub mod key_wrap;
pub mod lent_keys;
pub mod retrieve;
pub mod shard_files;
pub mod shard_holders;
pub mod shard_map;
pub mod waiting;
