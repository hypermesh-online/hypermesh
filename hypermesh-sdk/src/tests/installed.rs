use super::*;
use hypermesh_lib::bundle::BundledFile;

const PUBLISHER: &str = "abababababababababababababababababababababababababababababababab";

/// A version of a package and its files.
fn package(name: &str, version: &str) -> (Package, Vec<u8>) {
    let mut files = Bundle::default();
    let file = BundledFile {
        content: format!("{name} {version}").into_bytes(),
        executable: true,
    };
    files.add("bin/run".into(), file).expect("test: a file");
    let files = files.to_bytes();
    let package = Package {
        name: name.into(),
        publisher: PUBLISHER.into(),
        version: version.into(),
        content_id: blake3::hash(&files).to_hex().to_string(),
        size: files.len() as u64,
        license: "MIT".into(),
        description: String::new(),
        tags: Vec::new(),
        dependencies: Default::default(),
    };
    (package, files)
}

fn wish(name: &str, range: &str) -> PackageWish {
    PackageWish {
        reference: format!("{name}@{PUBLISHER}"),
        range: range.into(),
    }
}

/// Install `versions` for `wishes`, and say what became of each and what was removed.
fn install(
    folder: &Path,
    versions: &[(&str, &str)],
    wishes: &[PackageWish],
) -> Result<(Vec<Action>, usize)> {
    let all: Vec<_> = versions.iter().map(|(n, v)| package(n, v)).collect();
    let chosen: Vec<_> = all.iter().map(|(package, _)| package.clone()).collect();
    let plan = Installation::open(folder)?.plan(&chosen, wishes)?;
    for missing in plan.missing() {
        let (_, files) = all
            .iter()
            .find(|(p, _)| p.content_id == missing.content)
            .expect("test");
        plan.unpack(&missing, files)?;
    }
    let removed = plan.removed().len();
    let done = plan.finish()?;
    Ok((done.iter().map(|d| d.action).collect(), removed))
}

fn said(folder: &Path, name: &str) -> Option<String> {
    let place = folder.join(&PUBLISHER[..16]).join(name).join("bin/run");
    std::fs::read_to_string(place).ok()
}

#[test]
fn versions_come_go_and_stay() {
    let work = tempfile::tempdir().expect("test: folder");
    let folder = work.path().join("new/packages");
    let app = [wish("app", "*")];
    let first = [("app", "1.0.0"), ("tool", "1.0.0")];
    let done = install(&folder, &first, &app).expect("test: install");
    assert_eq!(done, (vec![Action::Installed; 2], 0));
    let done = install(&folder, &first, &app).expect("test: again");
    assert_eq!(done, (vec![Action::Kept; 2], 0));

    let now = Installation::open(&folder).expect("test: open");
    assert_eq!(
        now.wishes(None),
        [wish("app", "^1.0.0")],
        "the tool was not asked for"
    );
    assert_eq!(now.contents().len(), 2);
    assert_eq!(now.wishes(Some(&wish("app", "2"))), [wish("app", "2")]);
    drop(now); // Only one at a time.

    let later = [("app", "1.1.0"), ("lib", "1.0.0")];
    let done = install(&folder, &later, &app).expect("test: update");
    assert_eq!(done, (vec![Action::Replaced, Action::Installed], 1));
    assert_eq!(said(&folder, "app").as_deref(), Some("app 1.1.0"));
    assert_eq!(said(&folder, "tool"), None);
    let entries = std::fs::read_dir(&folder).expect("test: list").count();
    assert_eq!(
        entries, 2,
        "the packages and the lock file, nothing left over"
    );
}

#[test]
fn what_somebody_changed_is_left_alone() {
    let work = tempfile::tempdir().expect("test: folder");
    let (folder, wishes) = (work.path(), [wish("app", "*")]);
    let both = [("app", "1.0.0"), ("tool", "1.0.0")];
    install(folder, &both, &wishes).expect("test: install");
    let mine = folder.join(&PUBLISHER[..16]).join("tool/mine");
    std::fs::write(&mine, "mine").expect("test: a change");
    for versions in [
        vec![("app", "1.1.0"), ("tool", "1.1.0")],
        vec![("app", "1.1.0")],
    ] {
        let refused = install(folder, &versions, &wishes).expect_err("test: changed");
        assert!(
            refused
                .to_string()
                .contains("is not as a package was installed"),
            "{refused}"
        );
        assert_eq!(
            said(folder, "app").as_deref(),
            Some("app 1.0.0"),
            "nothing was done"
        );
    }
    std::fs::remove_file(mine).expect("test: undo");

    // Cut off before the lock file was written: the new version is there, the old one in the file.
    let lock = std::fs::read(folder.join(LOCK_FILE)).expect("test: lock");
    let newer = [("app", "1.1.0"), ("tool", "1.1.0")];
    install(folder, &newer, &wishes).expect("test: update");
    std::fs::write(folder.join(LOCK_FILE), lock).expect("test: lock");
    let done = install(folder, &newer, &wishes).expect("test: go on");
    assert_eq!(done, (vec![Action::Kept; 2], 0));
}

#[test]
fn only_the_right_files_get_in() {
    let work = tempfile::tempdir().expect("test: folder");
    let (app, _) = package("app", "1.0.0");
    let plan = Installation::open(work.path()).expect("test: open");
    let plan = plan.plan(&[app], &[]).expect("test: plan");
    let (_, other) = package("app", "6.6.6");
    let missing = plan.missing();
    let refused = plan
        .unpack(&missing[0], &other)
        .expect_err("test: other files");
    assert!(
        refused.to_string().contains("are not the files of app@"),
        "{refused}"
    );
}

#[test]
fn a_lock_file_does_not_name_other_folders() {
    let work = tempfile::tempdir().expect("test: folder");
    let (hash, good) = ("a".repeat(64), PUBLISHER);
    for (name, publisher) in [("../x", good), ("x", "../../../../../../home"), ("", good)] {
        let text = format!(
            "[[package]]\nname = \"{name}\"\npublisher = \"{publisher}\"\nversion = \"1.0.0\"\n\
             content = \"{hash}\"\n"
        );
        std::fs::write(work.path().join(LOCK_FILE), text).expect("test: lock");
        assert!(
            Installation::open(work.path()).is_err(),
            "{name} {publisher}"
        );
    }
}

#[test]
fn one_installation_at_a_time() {
    let work = tempfile::tempdir().expect("test: folder");
    let first = Installation::open(work.path()).expect("test: open");
    let second = Installation::open(work.path()).expect_err("test: a second one");
    assert!(second.to_string().contains("somebody else"), "{second}");
    drop(first);
    assert!(Installation::open(work.path()).is_ok());
}
