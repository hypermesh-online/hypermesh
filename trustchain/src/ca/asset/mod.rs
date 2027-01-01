// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Certificates for assets.
//!
//! A node is the certificate authority of its own assets and of nothing else. Another node that
//! may use one of them [asks](certificate) for a certificate with a key of its own; the
//! [authority] judges the request, logs the certificate and only then hands it over.
//!
//! ```text
//! holder -> owner   Challenge?
//! owner  -> holder  a random number, good for one request and one minute
//! holder -> owner   CertificateOrder    its signing request, and a state proof made for it
//! owner  -> holder  AssetCertificate    certificate, root, and the receipt of the log
//! ```
//!
//! The certificates are ordinary X.509, signed with ECDSA, so that any TLS program can use them.
//! What ties them to the network is signed with FALCON-1024: every head of the owner's log,
//! and the state proof with which the node makes its root its own when it begins.

pub mod authority;
pub mod certificate;
mod facts;
mod own_proof;
mod root;
mod signed_file;

pub use authority::{Asker, AssetAuthority, AssetRecords, Standing};
pub use certificate::{AssetCertificate, CertificateOrder, PendingCertificate, Wanted};
pub use facts::CertificateFacts;
pub use root::begin;
pub use signed_file::{check_file, sign_file, FileSignature, FileSigner};
