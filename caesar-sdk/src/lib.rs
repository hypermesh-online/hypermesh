// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Caesar SDK: connect a payment provider to a node.
//!
//! Caesar is a payment portal that holds nothing. One node's owner sends, another's receives, each
//! through a provider of their own, and what was sent and received is recorded as a price of what
//! changed hands. [`PaymentProvider`] is what a node asks of a provider. There are two:
//!
//! - [`Program`]: a program of yours, in any language, that speaks JSON. This is how to connect a
//!   bank, a card processor or a wallet.
//! - [`Sandbox`]: moves nothing, and everything recorded with it says so.
//!
//! [`IngressAdapter`], [`EgressAdapter`] and [`MeshCreditAdapter`] belong to the earlier design, in
//! which value is locked at one end and released at the other. No node uses them.

pub mod amount;
pub mod egress;
pub mod ingress;
pub mod mesh_credit;
pub mod program;
pub mod provider;
pub mod sandbox;
pub mod types;

pub use amount::{Amount, NotAnAmount, Quantity};
pub use egress::EgressAdapter;
pub use ingress::IngressAdapter;
pub use mesh_credit::MeshCreditAdapter;
pub use program::Program;
pub use provider::{Movement, Payment, PaymentProvider, ProviderError};
pub use sandbox::Sandbox;
pub use types::*;
