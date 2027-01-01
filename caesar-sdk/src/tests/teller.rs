use super::*;
use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

#[tokio::test]
async fn it_runs_one_program_and_answers_everybody_in_their_turn() {
    let _turn = crate::program::tests::TURN.lock().await;
    let folder = tempfile::tempdir().expect("test: folder");
    let path = folder.path().join("bank");
    let script =
        "#!/bin/sh\ncase $1 in\npay) sleep 1; cat;;\npaid) exit 3;;\n*) echo \"$1\";;\nesac\n";
    std::fs::write(&path, script).expect("test: write");
    let runnable = std::fs::Permissions::from_mode(0o700);
    std::fs::set_permissions(&path, runnable).expect("test: permissions");
    let (here, there) = Pair::pair().expect("test: pair");
    let serving = tokio::spawn(serve(there, path));
    let teller = Teller::at(here).expect("test: a runtime");

    let slow = teller.ask("pay", b"{\"x\":1}");
    let quick = async {
        let said = teller.ask("describe", b"").await;
        assert_eq!(said.expect("test: said"), b"describe\n");
        std::time::Instant::now()
    };
    let (slow, quick) = tokio::join!(slow, quick);
    assert_eq!(slow.expect("test: said"), b"{\"x\":1}");
    assert!(quick.elapsed() > Duration::from_millis(500), "it waited");
    let failed = teller.ask("paid", b"").await.expect_err("test: it fails");
    assert!(failed.contains("ended with"), "{failed}");
    let other = teller.ask("sh", b"").await.expect_err("test: no question");
    assert!(other.contains("nobody asks"), "{other}");

    serving.abort();
    let _ = serving.await;
    let gone = teller.ask("pay", b"").await.expect_err("test: it is gone");
    assert!(gone.contains("restart the node"), "{gone}");
}
