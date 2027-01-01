// Copyright (c) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! The gateway's certificate and key.

use std::path::Path;

use anyhow::{ensure, Context, Result};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};

/// Load a certificate chain and its private key.
///
/// `.pem`, `.crt` and `.key` files are read as PEM, everything else as raw DER.
pub fn load_from_files(
    cert_path: &Path,
    key_path: &Path,
) -> Result<(Vec<CertificateDer<'static>>, PrivateKeyDer<'static>)> {
    let certs = certificates(cert_path)
        .with_context(|| format!("certificate file {}", cert_path.display()))?;
    let key = private_key(key_path).with_context(|| format!("key file {}", key_path.display()))?;
    Ok((certs, key))
}

fn certificates(path: &Path) -> Result<Vec<CertificateDer<'static>>> {
    let data = std::fs::read(path)?;
    if !is_pem_extension(path) {
        return Ok(vec![CertificateDer::from(data)]);
    }
    let certs = rustls_pemfile::certs(&mut data.as_slice()).collect::<Result<Vec<_>, _>>()?;
    ensure!(!certs.is_empty(), "there is no certificate in it");
    Ok(certs)
}

fn private_key(path: &Path) -> Result<PrivateKeyDer<'static>> {
    let data = std::fs::read(path)?;
    if !is_pem_extension(path) {
        return Ok(PrivatePkcs8KeyDer::from(data).into());
    }
    rustls_pemfile::private_key(&mut data.as_slice())?.context("there is no private key in it")
}

/// Check whether a file path has a PEM-like extension.
fn is_pem_extension(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e == "pem" || e == "crt" || e == "key")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_without_a_certificate_is_named() {
        let dir = tempfile::tempdir().expect("test: folder");
        let (cert, key) = (dir.path().join("server.crt"), dir.path().join("server.key"));
        std::fs::write(&cert, "").expect("test: write");
        let said = |r: Result<_>| {
            r.map(|_: (Vec<_>, PrivateKeyDer)| ())
                .expect_err("test: refused")
        };
        let empty = format!("{:#}", said(load_from_files(&cert, &key)));
        assert!(
            empty.contains("server.crt") && empty.contains("no certificate"),
            "{empty}"
        );

        let own =
            rcgen::generate_simple_self_signed(vec!["gate".into()]).expect("test: certificate");
        std::fs::write(&cert, own.cert.pem()).expect("test: write");
        let missing = format!("{:#}", said(load_from_files(&cert, &key)));
        assert!(missing.contains("server.key"), "{missing}");
        std::fs::write(&key, own.cert.pem()).expect("test: write");
        let no_key = format!("{:#}", said(load_from_files(&cert, &key)));
        assert!(no_key.contains("no private key"), "{no_key}");
    }
}
