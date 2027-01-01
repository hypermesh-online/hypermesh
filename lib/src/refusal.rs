// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Why the node did not do what it was asked, for programs. The words beside it are for people.

/// What a program can do about it differs with each. The numbers are the codes of the errors a
/// node answers with; the one for wrong questions is JSON-RPC's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// It was asked wrongly: ask otherwise.
    Invalid,
    /// This node does not know of it.
    NotFound,
    /// Somebody has to allow it first, or did not want it.
    Refused,
    /// Who is needed for it is not there: try again later.
    NotReachable,
}

#[derive(Debug, thiserror::Error)]
#[error("{words}")]
struct Refusal {
    why: Why,
    words: String,
}

impl Why {
    pub fn code(self) -> i64 {
        match self {
            Self::Invalid => -32602,
            Self::NotFound => -32001,
            Self::Refused => -32002,
            Self::NotReachable => -32003,
        }
    }

    pub fn from_code(code: i64) -> Option<Self> {
        let all = [
            Self::Invalid,
            Self::NotFound,
            Self::Refused,
            Self::NotReachable,
        ];
        all.into_iter().find(|why| why.code() == code)
    }

    pub fn says(self, words: impl Into<String>) -> anyhow::Error {
        let words = words.into();
        Refusal { why: self, words }.into()
    }

    /// The reason in `error`, if one was given.
    pub fn of(error: &anyhow::Error) -> Option<Self> {
        let mut causes = error.chain();
        causes.find_map(|cause| Some(cause.downcast_ref::<Refusal>()?.why))
    }
}

#[cfg(test)]
#[path = "tests/refusal.rs"]
mod tests;
