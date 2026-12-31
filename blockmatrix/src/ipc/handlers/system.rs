// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! `system.check_update`: whether the release feed has a newer version than the running one.
//!
//! No node follows a feed yet, and then it answers that there is nothing newer. A node cannot
//! replace its own program: it gives up writing outside its folder at the start. `hypermesh update`
//! runs the installer, which checks who signed the release.

use std::sync::Arc;

use crate::ipc::handler::RequestHandler;
use crate::ipc::protocol::{RpcError, INVALID_PARAMS, IPC_PROTOCOL_VERSION};
use crate::ipc::state::DaemonState;
use crate::release_feed::{ReleaseChannel, ReleaseFeedSubscriber};

/// Parse the optional `channel` parameter; defaults to `stable`.
fn parse_channel(params: &serde_json::Value) -> Result<ReleaseChannel, RpcError> {
    match params.get("channel").and_then(|v| v.as_str()) {
        None => Ok(ReleaseChannel::Stable),
        Some(s) => ReleaseChannel::parse(s).ok_or_else(|| RpcError {
            code: INVALID_PARAMS,
            message: format!("invalid channel '{}': expected stable|beta|nightly", s),
            data: None,
        }),
    }
}

/// Register `system.check_update`.
pub fn register(handler: &mut RequestHandler, state: &Arc<DaemonState>) {
    let s = state.clone();
    handler.register(
        "system.check_update",
        Arc::new(move |params| {
            let s = s.clone();
            Box::pin(async move {
                let channel = parse_channel(&params)?;
                let current_version = IPC_PROTOCOL_VERSION.to_string();

                let subscriber: Arc<ReleaseFeedSubscriber> = match s.release_feed_subscriber.clone()
                {
                    Some(sub) => sub,
                    None => {
                        return Ok(serde_json::json!({
                            "up_to_date": true,
                            "current_version": current_version,
                            "channel": channel.as_str(),
                            "note": "release feed not configured",
                        }));
                    }
                };

                let latest = subscriber.latest_for_channel(channel).await;
                match latest {
                    None => Ok(serde_json::json!({
                        "up_to_date": true,
                        "current_version": current_version,
                        "channel": channel.as_str(),
                    })),
                    Some(entry) if entry.version == current_version => Ok(serde_json::json!({
                        "up_to_date": true,
                        "current_version": current_version,
                        "channel": channel.as_str(),
                    })),
                    Some(entry) => Ok(serde_json::json!({
                        "up_to_date": false,
                        "available_version": entry.version,
                        "current_version": current_version,
                        "channel": channel.as_str(),
                        "release_notes_url": entry.release_notes_url,
                        "breaking_changes": entry.breaking_changes,
                        "requires_min_version": entry.requires_min_version,
                    })),
                }
            })
        }),
    );
}

#[cfg(test)]
#[path = "tests/system.rs"]
mod tests;
