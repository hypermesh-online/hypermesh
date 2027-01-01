// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Checking that a transfer receipt from another network is what its chain says.

pub mod receipt_validator;

pub use receipt_validator::{CrossChainError, CrossChainReceiptValidator};
