use super::*;

const HEAD: &str = "[package]\nname = \"app\"\nversion = \"1.0.0\"\nlicense = \"MIT\"\n";

fn read_with(text: &str) -> Result<PackageDraft, String> {
    let folder = tempfile::tempdir().expect("test: folder");
    std::fs::write(folder.path().join(MANIFEST), text).expect("test: manifest");
    std::fs::write(folder.path().join(".env"), "x").expect("test: hidden");
    read(folder.path(), &"a".repeat(64), false).map_err(|e| e.to_string())
}

#[test]
fn a_package_is_its_manifest_and_files() {
    let other = format!("lib@{}", "b".repeat(64));
    let needs = format!("{HEAD}[dependencies]\ntool = \"^1.0\"\n\"{other}\" = \">=2, <4\"\n");
    let draft = read_with(&needs).expect("test: a good package");
    assert_eq!(draft.left_out, [".env"]);
    assert_eq!(draft.package.dependencies[&other], ">=2, <4");
    assert_eq!(draft.package.size, draft.bundle.len() as u64);
    let hash = blake3::hash(&draft.bundle).to_hex();
    assert_eq!(draft.package.content_id, hash.as_str());
    let files = Bundle::from_bytes(&draft.bundle).expect("test: a bundle");
    assert_eq!(files.files()[MANIFEST].content, needs.as_bytes());
}

#[test]
fn what_is_wrong_is_said() {
    let with = |old: &str, new: &str| HEAD.replace(old, new);
    let needs = |line: &str| format!("{HEAD}[dependencies]\n{line}\n");
    for (text, expected) in [
        (with("app", "../app"), "cannot be a package's name"),
        (with("app", ""), "cannot be a package's name"),
        (with("1.0.0", "1"), "must look like 1.0.0"),
        (with("MIT", " "), "the license is empty"),
        (with("license = \"MIT\"\n", ""), "license"),
        (format!("{HEAD}licence = \"MIT\"\n"), "licence"),
        (needs("tool = \"new\""), "no version range"),
        (needs("\"tool@bob\" = \"1\""), "names no package"),
        (needs("\"a/b\" = \"1\""), "names no package"),
    ] {
        let said = read_with(&text).expect_err("test: a bad package");
        assert!(said.contains(expected), "{expected}: {said}");
    }
    let nowhere = read(Path::new("/nowhere"), "", false).map(drop);
    assert!(nowhere.is_err());
}
