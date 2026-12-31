use super::*;
use crate::identity::FalconIdentity;
use rcgen::{CertificateParams, DnType, KeyPair, SanType, SerialNumber};

/// A certificate with this number, for a public asset unless the number is odd.
fn certificate(nth: u8) -> LoggedCertificate {
    let mut params = CertificateParams::default();
    params.serial_number = Some(SerialNumber::from_slice(&[nth + 1]));
    params.distinguished_name.push(DnType::CommonName, "node");
    let uri = "hypermesh://owner/asset".try_into().expect("test: uri");
    params.subject_alt_names = vec![SanType::URI(uri)];
    let key = KeyPair::generate().expect("test: key");
    let made = params.self_signed(&key).expect("test: certificate");
    LoggedCertificate::new(made.der(), nth.is_multiple_of(2))
}

fn der(log: &CertificateLog, serial: &str) -> Vec<u8> {
    let found = log.receipt(serial, 0).expect("test: receipt");
    let (issued, _) = found.expect("test: in the log");
    issued.der().expect("test: der")
}

struct Folder(tempfile::TempDir, Arc<FalconIdentity>);

impl Folder {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("test: folder");
        let identity = FalconIdentity::load_or_create(&dir.path().join("identity"));
        Self(dir, Arc::new(identity.expect("test: identity")))
    }

    fn open(&self) -> Result<CertificateLog> {
        CertificateLog::open(self.0.path(), self.1.clone())
    }

    fn with(&self, count: u8) -> (CertificateLog, Vec<Receipt>) {
        let mut log = self.open().expect("test: open");
        let receipts = (0..count).map(|nth| log.append(certificate(nth), nth.into()));
        let receipts = receipts.collect::<Result<_>>().expect("test: append");
        (log, receipts)
    }

    fn edit(&self, edit: impl FnOnce(String) -> String) {
        let path = self.0.path().join("log.jsonl");
        let text = std::fs::read_to_string(&path).expect("test: read");
        std::fs::write(&path, edit(text)).expect("test: write");
    }
}

#[test]
fn a_receipt_convinces_without_the_log() {
    let folder = Folder::new();
    let (mut log, receipts) = folder.with(5);
    let key = folder.1.public_key_bytes();
    let mut seen = None;
    for (nth, receipt) in receipts.iter().enumerate() {
        let its = der(&log, &format!("{:02x}", nth + 1));
        receipt
            .check(&its, key, seen)
            .expect("test: a good receipt");
        assert!(receipt.check(&[99; 40], key, seen).is_err());
        seen = Some(&receipt.head);
    }
    let last = &receipts[4];
    let mut later = last.clone();
    later.logged_at += 1;
    let its = der(&log, "05");
    assert!(last.check(&its, key, None).is_ok() && later.check(&its, key, None).is_err());
    let stranger = Folder::new();
    assert!(last
        .check(&its, stranger.1.public_key_bytes(), None)
        .is_err());

    // Another log of the same node, for somebody who has seen this one.
    let other = Folder(tempfile::tempdir().expect("test: folder"), folder.1.clone());
    let (mut other, _) = other.with(1);
    let forged = other.append(certificate(7), 5).expect("test: append");
    let its = der(&other, "08");
    assert!(forged.check(&its, key, None).is_ok());
    assert!(forged.check(&its, key, seen).is_err());
    // From a size the log never had there is no proof.
    let early = log.append(certificate(8), 50).expect("test: append");
    assert!(early.growth.is_empty());
}

#[test]
fn it_is_the_same_after_a_restart() {
    let folder = Folder::new();
    let (mut log, _) = folder.with(3);
    log.revoke("01", "lost").expect("test: revoke");
    assert!(log.revoke("01", "again").is_err() && log.revoke("77", "unknown").is_err());
    let before = log.page(0);
    drop(log);

    let mut log = folder.open().expect("test: reopen");
    assert_eq!(log.page(0), before);
    let reason = |serial| Some(log.get(serial)?.revoked.as_ref()?.reason.as_str());
    assert_eq!((reason("01"), reason("02")), (Some("lost"), None));
    let next = log.append(certificate(3), 0).expect("test: append");
    next.check(&der(&log, "04"), folder.1.public_key_bytes(), None)
        .expect("test: receipt");
    assert_eq!(next.head.size, 5);
}

#[test]
fn an_entry_cut_short_by_a_crash_is_dropped_and_any_other_change_is_noticed() {
    let folder = Folder::new();
    drop(folder.with(3));
    folder.edit(|text| text + "{\"issued\":{\"serial\":\"03\"");
    let mut log = folder.open().expect("test: unfinished entry");
    log.append(certificate(3), 0).expect("test: append");
    log.revoke("04", "lost").expect("test: revoke");
    drop(log);
    assert_eq!(folder.open().expect("test: reopen").issued().count(), 4);

    // Without the last line the certificate would be good again.
    let whole = std::fs::read_to_string(folder.0.path().join("log.jsonl")).expect("test: read");
    let without_first = whole.split_once('\n').expect("test: lines").1.to_string();
    let without_last = whole
        .trim_end()
        .rsplit_once('\n')
        .expect("test: lines")
        .0
        .to_string()
        + "\n";
    let other_revoked = whole.replace("\"serial\":\"04\"", "\"serial\":\"03\"");
    let garbage = whole.replace("\"certificate\":", "certificate");
    for damaged in [without_first, without_last, other_revoked, garbage] {
        folder.edit(|_| damaged);
        assert!(folder.open().is_err());
    }
    folder.edit(|_| whole);
    assert!(folder.open().is_ok());
    assert!(
        CertificateLog::open(folder.0.path(), Folder::new().1).is_err(),
        "another node's"
    );
}

#[test]
fn others_see_the_log_whole_but_not_what_is_private() {
    let folder = Folder::new();
    let (mut log, receipts) = folder.with(2);
    for serial in ["01", "02"] {
        log.revoke(serial, "lost").expect("test: revoke");
    }
    let page = log.page(0);
    let hidden = |line: &LogLine| matches!(line, LogLine::Hidden(_));
    let hidden: Vec<_> = page.lines.iter().map(hidden).collect();
    assert_eq!(hidden, [false, true, false, true]);

    let key = folder.1.public_key_bytes();
    let head = page.head.expect("test: head");
    check_log(&page.lines, &head, key).expect("test: a good log");
    check_log(&page.lines[..2], &receipts[1].head, key).expect("test: as it was before");
    assert!(check_log(&page.lines[..3], &head, key).is_err());
    let mut changed = page.lines.clone();
    let LogLine::Public(Entry::Revoked(revoked)) = &mut changed[2] else {
        panic!("test: not a revocation");
    };
    revoked.reason = "nothing".into();
    assert!(check_log(&changed, &head, key).is_err());
    assert!(log.page(4).lines.is_empty());
}
