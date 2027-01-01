// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Privacy Configuration Module System
//!
//! Provides a modular approach to privacy configuration management,
//! breaking down the complex configuration into focused, manageable modules.

pub mod consent;
pub mod data_management;

pub use consent::{ConsentManagementSettings, GranularConsentSettings};
pub use data_management::{DataMinimizationSettings, RetentionPreferences};
