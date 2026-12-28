use blockmatrix::assets::bundle::BundledFile;

use super::*;

/// Put together here, so that no scanner takes this file for one that holds them.
#[test]
fn keys_are_found_with_file_and_line() {
    let long = "A1b2C3d4E5".repeat(6);
    let secrets = [
        (
            "a private key",
            format!("-----BEGIN {}PRIVATE KEY-----", "RSA "),
        ),
        (
            "an AWS access key",
            format!("id={}{}", "AKIA", "Z".repeat(16)),
        ),
        ("a GitHub token", format!("{}_{}", "ghp", &long[..36])),
        ("a Slack token", format!("{}-{}", "xoxb", &long[..30])),
        ("a Google API key", format!("{}{}", "AIza", &long[..35])),
        ("a Stripe key", format!("{}_live_{}", "sk", &long[..24])),
        (
            "a password in an address",
            format!("postgres://me:{}@db", "hunter22"),
        ),
    ];
    for (kind, secret) in secrets {
        let mut files = Bundle::default();
        let content = [b"\xff\n\n", secret.as_bytes()].concat();
        let file = BundledFile {
            content,
            executable: false,
        };
        files.add("etc/conf".into(), file).expect("test: a file");
        assert_eq!(find(&files), [format!("etc/conf:3 has {kind}")]);
    }
}

#[test]
fn what_only_looks_alike_is_let_through() {
    let mut files = Bundle::default();
    let harmless = "https://a.example/x@y postgres://${USER}:${PASS}@db BEGIN PUBLIC KEY sk_test_1";
    for (path, content) in [("readme", harmless), ("keys/id_rsa", ""), ("a.p12", "")] {
        let file = BundledFile {
            content: content.into(),
            executable: false,
        };
        files.add(path.into(), file).expect("test: a file");
    }
    let of_keys = ["a.p12 is a file for keys", "keys/id_rsa is a file for keys"];
    assert_eq!(find(&files), of_keys);
}
