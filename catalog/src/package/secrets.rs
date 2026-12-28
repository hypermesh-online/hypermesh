// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Finds keys and passwords in files that are about to be published.
//!
//! It knows the kinds that say what they are. Finding nothing does not mean there is nothing.

use std::path::Path;
use std::sync::LazyLock;

use blockmatrix::assets::bundle::Bundle;
use regex::bytes::Regex;

/// What it is called, and what it looks like.
const KINDS: [(&str, &str); 7] = [
    (
        "a private key",
        r"-----BEGIN [A-Z ]*PRIVATE KEY( BLOCK)?-----",
    ),
    ("an AWS access key", r"\b(AKIA|ASIA)[0-9A-Z]{16}\b"),
    (
        "a GitHub token",
        r"\b(gh[pousr]_[A-Za-z0-9]{36}|github_pat_[A-Za-z0-9_]{50,})",
    ),
    ("a Slack token", r"\bxox[abprs]-[A-Za-z0-9-]{20,}"),
    ("a Google API key", r"\bAIza[0-9A-Za-z_-]{35}\b"),
    ("a Stripe key", r"\b[rs]k_live_[0-9A-Za-z]{20,}"),
    (
        "a password in an address",
        r"\b[a-z][a-z0-9+.-]*://[^\s/:@]+:[^\s/:@$<{]{4,}@[A-Za-z0-9]",
    ),
];
const KEY_FILES: [&str; 5] = [
    "id_rsa",
    "id_dsa",
    "id_ecdsa",
    "id_ed25519",
    "recovery_secret",
];
const KEY_ENDINGS: [&str; 5] = ["p12", "pfx", "jks", "keystore", "kdbx"];

static PATTERNS: LazyLock<Vec<(&str, Regex)>> = LazyLock::new(|| {
    let compiled = KINDS.iter().map(|(kind, pattern)| {
        let pattern = Regex::new(pattern).expect("the patterns above are regular expressions");
        (*kind, pattern)
    });
    compiled.collect()
});

/// Where something secret seems to be, without the secret itself.
pub(super) fn find(files: &Bundle) -> Vec<String> {
    let mut found = Vec::new();
    for (path, file) in files.files() {
        let as_path = Path::new(path);
        let name = as_path.file_name().and_then(|name| name.to_str());
        let ending = as_path.extension().and_then(|ending| ending.to_str());
        if name.is_some_and(|name| KEY_FILES.contains(&name))
            || ending.is_some_and(|ending| KEY_ENDINGS.contains(&ending))
        {
            found.push(format!("{path} is a file for keys"));
        }
        for (kind, pattern) in PATTERNS.iter() {
            if let Some(hit) = pattern.find(&file.content) {
                let before = &file.content[..hit.start()];
                let line = before.iter().filter(|byte| **byte == b'\n').count() + 1;
                found.push(format!("{path}:{line} has {kind}"));
            }
        }
    }
    found
}

#[cfg(test)]
#[path = "tests/secrets.rs"]
mod tests;
