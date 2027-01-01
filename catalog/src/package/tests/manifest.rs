use super::*;
use hypermesh_lib::bundle::BundledFile;

const HEAD: &str = "[package]\nname = \"app\"\nversion = \"1.0.0\"\nlicense = \"MIT\"\n";

fn read_with(text: &str) -> Result<PackageDraft, String> {
    read_files(&[(MANIFEST, text)])
}

fn read_files(files: &[(&str, &str)]) -> Result<PackageDraft, String> {
    let mut bundle = Bundle::default();
    for (path, text) in files {
        let content = text.as_bytes().to_vec();
        let executable = false;
        let file = BundledFile {
            content,
            executable,
        };
        bundle.add(path.to_string(), file).expect("test: a file");
    }
    read(bundle.to_bytes(), &"a".repeat(64), false).map_err(|e| e.to_string())
}

#[test]
fn a_package_is_its_manifest_and_files() {
    let other = format!("lib@{}", "b".repeat(64));
    let needs = format!("{HEAD}[dependencies]\ntool = \"^1.0\"\n\"{other}\" = \">=2, <4\"\n");
    let draft = read_with(&needs).expect("test: a good package");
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
    for (files, expected) in [
        (vec![("a", "x")], "no package.toml"),
        (vec![(MANIFEST, HEAD), ("a/.env", "x")], "a/.env is hidden"),
    ] {
        let said = read_files(&files).expect_err("test: no package");
        assert!(said.contains(expected), "{expected}: {said}");
    }
    assert!(read(b"no bundle".to_vec(), "", false).is_err());
}
