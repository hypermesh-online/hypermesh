// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Error types for the HyperMesh SDK.

use hypermesh_lib::Why;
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
        /// What [`SdkError::why`] is read from.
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

impl SdkError {
    /// Why the node did not do it, where a program can do something about it.
    pub fn why(&self) -> Option<Why> {
        match self {
            Self::Rpc { code, .. } => Why::from_code(*code),
            _ => None,
        }
    }
}

/// An answer, or `None` if the node does not know what was asked for.
pub(crate) fn if_known<T>(answer: Result<T, SdkError>) -> Result<Option<T>, SdkError> {
    match answer {
        Err(e) if e.why() == Some(Why::NotFound) => Ok(None),
        answer => answer.map(Some),
    }
}
