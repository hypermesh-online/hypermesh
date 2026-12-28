// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Sync/reflector and shard dispatch/announce handlers.

use anyhow::{anyhow, Result};
use tracing::{debug, info, warn};

use crate::matrix::coordinate::MatrixCoordinate;
use crate::network::shard_transport;
use crate::network::stoq_integration::MatrixMessage;
use crate::network::sync_dispatch;
use hypermesh_lib::{ContentHash, NetworkId};

use super::super::PeerContext;
use super::message_utils::send_sync_reply;

mod shard;
pub(super) use shard::{handle_shard_announce, handle_shard_dispatch, handle_shard_locate};
mod sync;
pub(super) use sync::{handle_sync_message, register_peer_as_reflector};
mod messaging;
pub(super) use messaging::{
    handle_direct_message, handle_key_rotation, handle_share_invite, handle_transfer_message,
};
