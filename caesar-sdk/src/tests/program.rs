// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;
use std::os::unix::fs::PermissionsExt;

const DESCRIBE: &str = r#"describe) echo '{"name":"Test bank","money":true}';;"#;
const MOVED: &str = r#"{"amount":{"value":"901.5","currency":"EUR"},"reference":"r-1","at":"2026-12-28T10:00:00Z"}"#;

/// A script that is still open for writing cannot be started, and a test that starts one at that
/// moment hands the open file on to its child. So the tests here take turns.
pub(super) static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// A program that answers as `cases` of a shell's `case` say.
fn program(folder: &Path, cases: &str) -> PathBuf {
    let path = folder.join("bank");
    let script = format!("#!/bin/sh\ncase $1 in\n{cases}\nesac\n");
    std::fs::write(&path, script).expect("test: write");
    let runnable = std::fs::Permissions::from_mode(0o700);
    std::fs::set_permissions(&path, runnable).expect("test: permissions");
    path
}

fn payment() -> Payment {
    Payment {
        key: "k-1".into(),
        amount: "900 EUR".parse().expect("test: an amount"),
        account: "acc".into(),
        purpose: "gold".into(),
    }
}

#[tokio::test]
async fn a_program_pays_and_says_what_moved() {
    let _turn = TURN.lock().await;
    let folder = tempfile::tempdir().expect("test: folder");
    let seen = folder.path().join("seen");
    let cases = format!(
        "{DESCRIBE}\npay) cat > {}; echo '{{\"moved\":{MOVED}}}';;\n*) echo '{{\"moved\":null}}';;",
        seen.display()
    );
    let bank = Program::open(&program(folder.path(), &cases)).await;
    let bank = bank.expect("test: open");
    assert_eq!((bank.name(), bank.is_money()), ("Test bank", true));

    let sent = bank.pay(&payment()).await.expect("test: pay");
    assert_eq!(sent.amount.to_string(), "901.5 EUR");
    let asked = std::fs::read_to_string(seen).expect("test: what it was asked");
    let asked: serde_json::Value = serde_json::from_str(&asked).expect("test: json");
    assert_eq!(asked["payment"]["key"], "k-1");
    assert_eq!(bank.received(&payment(), &sent).await, Ok(None));
}

/// Only a refusal says that no money moved.
#[tokio::test]
async fn a_failure_is_not_a_refusal() {
    let _turn = TURN.lock().await;
    let folder = tempfile::tempdir().expect("test: folder");
    for (answer, refused) in [
        (r#"echo '{"refused":"no money"}'"#, true),
        ("exit 3", false),
        ("echo nonsense", false),
        (r#"echo '{"moved":null}'"#, false),
        ("sleep 5", false),
    ] {
        let cases = format!("{DESCRIBE}\npay) {answer};;");
        let path = program(folder.path(), &cases);
        let mut bank = Program::open(&path).await.expect("test: open");
        bank.answer_within = Duration::from_millis(500);
        let error = bank.pay(&payment()).await.expect_err("test: no payment");
        let is_refusal = matches!(error, ProviderError::Refused(_));
        assert_eq!(is_refusal, refused, "{answer}: {error}");
    }
}

#[tokio::test]
async fn a_program_that_is_not_one_is_not_opened() {
    let _turn = TURN.lock().await;
    let folder = tempfile::tempdir().expect("test: folder");
    assert!(Program::open(&folder.path().join("none")).await.is_err());
    let unnamed = program(folder.path(), r#"*) echo '{"name":"","money":true}';;"#);
    assert!(Program::open(&unnamed).await.is_err());
}
