// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Error types for the HyperMesh SDK.

use std::time::Duration;

/// Errors returned by SDK operations.
#[derive(Debug, thiserror::Error)]
pub enum SdkError {
    /// No node answers at the socket.
    #[error("no node at {0}")]
    Connection(String),

    /// The connection to the node broke.
    #[error("connection to the node lost: {0}")]
    Ipc(String),

    /// The node did not do what was asked; the message says why.
    #[error("{message} (code {code})")]
    Rpc {
        /// JSON-RPC error code.
        code: i64,
        /// The node's reason.
        message: String,
    },

    /// A value could not be written as JSON, or a reply was not the expected one.
    #[error("not the expected JSON: {0}")]
    Serialization(String),

    /// A file on this machine could not be read, or not be put in its place.
    #[error("{0}")]
    File(String),

    /// The node did not reply in time. It may still do what was asked.
    #[error("no reply after {0:?}")]
    Timeout(Duration),
}
