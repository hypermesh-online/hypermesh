// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Which versions of packages go together.

use std::collections::BTreeMap;

use blockmatrix::catalog::{CatalogPackage, PackageWish};
use semver::{Version, VersionReq};

use super::record::{PackageId, Packages};

/// One installation has no more packages.
const MOST_PACKAGES: usize = 256;
/// What a search may cost, counted in wishes looked at. Somebody else's packages can be made to
/// never fit.
const PATIENCE: usize = 500_000;

/// Whose packages may be chosen: of the first, if any are named, and none of the second.
#[derive(Debug, Clone, Default)]
pub(crate) struct Publishers {
    pub(crate) allowed: Vec<String>,
    pub(crate) blocked: Vec<String>,
}

impl Publishers {
    fn admit(&self, node: &String) -> bool {
        let named = self.allowed.is_empty() || self.allowed.contains(node);
        named && !self.blocked.contains(node)
    }
}

#[derive(Debug, Clone)]
struct Wish {
    package: PackageId,
    range: VersionReq,
    /// Who has it, for a message: "you want".
    by: String,
}

impl Wish {
    fn read(reference: &str, publisher: &str, range: &str, by: &str) -> Result<Self, String> {
        let package = PackageId::parse(reference, publisher);
        Ok(Self {
            package: package.ok_or_else(|| {
                format!("'{reference}' names no package: write name@<node id of its publisher>")
            })?,
            range: VersionReq::parse(range)
                .map_err(|e| format!("'{range}' is no version range: {e}"))?,
            by: by.to_string(),
        })
    }
}

type Chosen<'a> = BTreeMap<PackageId, (&'a Version, &'a CatalogPackage)>;

/// Packages of `known` that satisfy all `wishes` and each other, one version of each: one whose
/// files are in `kept` where it will do, else the highest. Otherwise what stood in the way first.
pub(crate) fn resolve(
    known: &Packages,
    publishers: &Publishers,
    wishes: &[PackageWish],
    kept: &[String],
) -> Result<Vec<CatalogPackage>, String> {
    let mut open = Vec::new();
    for wish in wishes.iter().rev() {
        open.push(Wish::read(&wish.reference, "", &wish.range, "you want")?);
    }
    let mut search = Search {
        known,
        publishers,
        kept,
        looked_at: 0,
        problem: None,
    };
    let mut chosen = Chosen::new();
    if search.complete(&mut chosen, open) {
        let chosen = chosen.into_values();
        return Ok(chosen.map(|(_, package)| package.clone()).collect());
    }
    Err(search.problem.unwrap_or_default())
}

/// Whether what `package` needs is there, before anybody has it.
pub(crate) fn check_needs(known: &Packages, package: &CatalogPackage) -> Result<(), String> {
    let version = Version::parse(&package.version).map_err(|e| e.to_string())?;
    let anybody = Publishers::default();
    let mut search = Search {
        known,
        publishers: &anybody,
        kept: &[],
        looked_at: 0,
        problem: None,
    };
    let mut chosen = Chosen::from([(PackageId::of(package), (&version, package))]);
    if search.complete(&mut chosen, needs(package)?) {
        return Ok(());
    }
    Err(search.problem.unwrap_or_default())
}

struct Search<'a> {
    known: &'a Packages,
    publishers: &'a Publishers,
    kept: &'a [String],
    looked_at: usize,
    problem: Option<String>,
}

impl<'a> Search<'a> {
    /// Add packages to `chosen` until nothing in `open` is left to satisfy. False, with `chosen`
    /// as it was, if that cannot be.
    fn complete(&mut self, chosen: &mut Chosen<'a>, mut open: Vec<Wish>) -> bool {
        self.looked_at += open.len() + 1;
        let wish = loop {
            let Some(wish) = open.pop() else {
                return true;
            };
            match chosen.get(&wish.package) {
                None => break wish,
                Some((version, _)) if wish.range.matches(version) => {}
                Some((version, _)) => {
                    let Wish { package, range, by } = &wish;
                    return self.fail(format!(
                        "{by} {package} {range}, which does not go with version {version} that is \
                         needed besides"
                    ));
                }
            }
        };
        if chosen.len() == MOST_PACKAGES {
            return self.fail(format!("this needs more than {MOST_PACKAGES} packages"));
        }
        let candidates = match self.candidates(&wish) {
            Ok(candidates) => candidates,
            Err(why) => return self.fail(why),
        };
        for (version, package) in candidates {
            if self.looked_at > PATIENCE {
                return self.fail("no versions that go together were found in reasonable time");
            }
            let mut wider = open.clone();
            match needs(package) {
                Ok(needs) => wider.extend(needs),
                Err(why) => {
                    self.fail(why);
                    continue;
                }
            }
            chosen.insert(wish.package.clone(), (version, package));
            if self.complete(chosen, wider) {
                return true;
            }
            chosen.remove(&wish.package);
        }
        false
    }

    /// Note why this way does not work; what went wrong first is told in the end.
    fn fail(&mut self, why: impl Into<String>) -> bool {
        self.problem.get_or_insert_with(|| why.into());
        false
    }

    /// The versions that `wish` allows, in the order they are tried.
    fn candidates(&self, wish: &Wish) -> Result<Vec<(&'a Version, &'a CatalogPackage)>, String> {
        let Wish { package, range, by } = wish;
        if !self.publishers.admit(&package.publisher) {
            return Err(format!(
                "{by} {package}, and this node's settings ([packages]) admit nothing from {}",
                package.publisher
            ));
        }
        let known = self.known.versions(package).ok_or_else(|| {
            format!(
                "{by} {}@{}, which this node does not know: connect to that node, or to one \
                 that has it",
                package.name, package.publisher
            )
        })?;
        let fitting = known
            .iter()
            .rev()
            .filter(|(version, _)| range.matches(version));
        let mut fitting: Vec<_> = fitting.collect();
        if fitting.is_empty() {
            let known: Vec<String> = known
                .keys()
                .rev()
                .take(10)
                .map(Version::to_string)
                .collect();
            return Err(format!(
                "{by} {package} {range}, and there is only {}",
                known.join(", ")
            ));
        }
        fitting.sort_by_key(|(_, found)| !self.kept.contains(&found.content_id));
        Ok(fitting)
    }
}

/// What `package` needs. A record from another node may say anything.
fn needs(package: &CatalogPackage) -> Result<Vec<Wish>, String> {
    let by = format!("{} {} needs", package.name, package.version);
    let needs = package.dependencies.iter().rev();
    let needs = needs.map(|(reference, range)| {
        Wish::read(reference, &package.publisher, range, &by)
            .map_err(|why| format!("{by} what cannot be: {why}"))
    });
    needs.collect()
}

#[cfg(test)]
#[path = "tests/resolve.rs"]
mod tests;
