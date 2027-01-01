use super::*;

const A: &str = "a";
const B: &str = "b";

fn node(letter: &str) -> String {
    letter.repeat(64)
}

/// Packages written as (name, publisher, version, what it needs).
fn known(all: &[(&str, &str, &str, &[(&str, &str)])]) -> Packages {
    let mut known = Packages::default();
    for (name, publisher, version, needs) in all {
        let package = package(name, publisher, version, needs);
        known.add(version.parse().expect("test: version"), package);
    }
    known
}

fn package(name: &str, publisher: &str, version: &str, needs: &[(&str, &str)]) -> CatalogPackage {
    let needs = needs.iter().map(|(on, range)| {
        let on = on.replace("@b", &format!("@{}", node(B)));
        (on, range.to_string())
    });
    CatalogPackage {
        name: name.into(),
        publisher: node(publisher),
        version: version.into(),
        content_id: format!("{name}{version}"),
        size: 1,
        license: "MIT".into(),
        description: String::new(),
        tags: Vec::new(),
        dependencies: needs.collect(),
    }
}

fn want(name: &str, range: &str) -> PackageWish {
    PackageWish {
        reference: format!("{name}@{}", node(A)),
        range: range.into(),
    }
}

fn chosen(known: &Packages, wishes: &[PackageWish], kept: &[&str]) -> Result<Vec<String>, String> {
    let kept: Vec<String> = kept.iter().map(|k| k.to_string()).collect();
    let all = resolve(known, &Publishers::default(), wishes, &kept)?;
    Ok(all.into_iter().map(|p| p.content_id).collect())
}

#[test]
fn the_highest_that_go_together_are_chosen() {
    let known = known(&[
        ("app", A, "1.0.0", &[("tool", "^1"), ("lib@b", "*")]),
        ("tool", A, "1.0.0", &[]),
        ("tool", A, "1.2.0", &[]),
        ("tool", A, "2.0.0", &[]),
        ("lib", B, "3.0.0", &[]),
        ("lib", B, "4.0.0", &[("tool", "=1.0.0")]),
        ("tool", B, "1.0.0", &[]),
    ]);
    let app = [want("app", "*")];
    let newest = ["app1.0.0", "lib4.0.0", "tool1.2.0", "tool1.0.0"];
    assert_eq!(chosen(&known, &app, &[]).expect("test: it fits"), newest);
    // What is installed stays while it fits.
    let kept = chosen(&known, &app, &["tool1.0.0", "lib3.0.0"]).expect("test: it fits");
    assert_eq!(kept, ["app1.0.0", "lib3.0.0", "tool1.0.0"]);
}

#[test]
fn an_older_version_is_taken_if_the_newest_does_not_go_with_the_rest() {
    let known = known(&[
        ("app", A, "1.0.0", &[("x", "*"), ("y", "*")]),
        ("x", A, "1.0.0", &[("z", "1")]),
        ("x", A, "2.0.0", &[("z", "2")]),
        ("y", A, "1.0.0", &[("z", "1")]),
        ("z", A, "1.0.0", &[("app", "1")]), // In a circle.
        ("z", A, "2.0.0", &[]),
    ]);
    let all = chosen(&known, &[want("app", "*")], &[]).expect("test: it fits");
    assert_eq!(all, ["app1.0.0", "x1.0.0", "y1.0.0", "z1.0.0"]);

    let said = chosen(&known, &[want("app", "*"), want("x", "2")], &[]);
    let said = said.expect_err("test: a conflict");
    assert!(
        said.starts_with("y 1.0.0 needs z@aaaaaaaa ^1, which does not go with"),
        "{said}"
    );
}

#[test]
fn what_cannot_be_is_explained() {
    let known = known(&[
        ("app", A, "1.0.0", &[("tool", "^3")]),
        ("tool", A, "1.0.0", &[]),
        ("odd", A, "1.0.0", &[("../x", "1")]),
        ("far", A, "1.0.0", &[("lib@b", "1")]),
        ("lib", B, "1.0.0", &[]),
    ]);
    let refused = |name: &str, publishers: &Publishers| {
        resolve(&known, publishers, &[want(name, "*")], &[]).expect_err("test: not to be had")
    };
    let anybody = Publishers::default();
    assert!(refused("app", &anybody).contains("^3, and there is only 1.0.0"));
    assert!(refused("odd", &anybody).contains("'../x' names no package"));
    assert!(refused("none", &anybody).contains("does not know"));
    // The settings hold for what a package needs as well.
    let only_a = Publishers {
        allowed: vec![node(A)],
        ..Publishers::default()
    };
    assert!(refused("far", &only_a).contains("admit nothing from bbbb"));
    let not_b = Publishers {
        blocked: vec![node(B)],
        ..Publishers::default()
    };
    assert!(refused("far", &not_b).contains("admit nothing from bbbb"));
    assert!(resolve(&known, &not_b, &[want("tool", "*")], &[]).is_ok());
}

#[test]
fn packages_made_to_never_fit_do_not_hold_a_node_up() {
    let mut all = Packages::default();
    for name in 0..12 {
        for version in 0..12 {
            let version = format!("1.{version}.0");
            let next = format!("p{}", name + 1);
            let needs: &[(&str, &str)] = &[(&next, "*"), ("z", "2")];
            let package = package(&format!("p{name}"), A, &version, needs);
            all.add(version.parse().expect("test: version"), package);
        }
    }
    all.add(
        Version::new(1, 0, 0),
        package("p12", A, "1.0.0", &[("z", "1")]),
    );
    all.add(Version::new(1, 0, 0), package("z", A, "1.0.0", &[]));
    all.add(Version::new(2, 0, 0), package("z", A, "2.0.0", &[]));
    let begun = std::time::Instant::now();
    assert!(chosen(&all, &[want("p0", "*")], &[]).is_err());
    assert!(begun.elapsed().as_secs() < 10, "{:?}", begun.elapsed());
}

#[test]
fn a_new_package_is_held_to_itself_and_the_others() {
    let known = known(&[("tool", A, "1.0.0", &[("app", "2")])]);
    let check = |version, needs| check_needs(&known, &package("app", A, version, needs));
    assert!(check("2.1.0", &[("tool", "1")]).is_ok());
    assert!(check("3.0.0", &[("tool", "1")]).is_err());
    assert!(check("2.0.0", &[("ghost", "1")]).is_err());
}
