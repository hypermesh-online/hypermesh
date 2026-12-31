// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! A folder that packages are installed in.
//!
//! Each is in `<first 16 characters of its publisher's id>/<name>`, on every machine, so that a
//! package finds what it needs of the same publisher at `../<name>`. `package.lock` says which
//! versions are there and which of them somebody asked for; whoever has the same lock file gets
//! the same bytes.
//!
//! Nothing that was changed by hand is replaced or removed, and nothing is changed before
//! everything needed is here.

use std::collections::BTreeSet;
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};

use anyhow::{bail, ensure, Context, Result};
use hypermesh_lib::bundle::{Bundle, LARGEST_BUNDLE};
use hypermesh_lib::ids::is_hash;
use hypermesh_lib::package::{is_package_name, Package, PackageWish};
use serde::{Deserialize, Serialize};
use tempfile::TempDir;

const LOCK_FILE: &str = "package.lock";
const LOCK_HEAD: &str =
    "# Written by `hypermesh package install`: the versions in this folder.\n\n";

/// One package of an installation, as the lock file has it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Locked {
    pub name: String,
    pub publisher: String,
    pub version: String,
    /// The asset that holds its files.
    pub content: String,
    /// The versions that somebody asked for. Without it, it is here because another needs it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wanted: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Lock {
    #[serde(default, rename = "package")]
    packages: Vec<Locked>,
}

impl Locked {
    fn reference(&self) -> String {
        format!("{}@{}", self.name, self.publisher)
    }

    /// Where it goes, below the folder of the installation.
    fn place(&self) -> PathBuf {
        Path::new(hypermesh_lib::shorten(&self.publisher, 16)).join(&self.name)
    }

    /// A lock file may come from somebody else, and what it says becomes a path.
    fn check(&self) -> Result<()> {
        let sound =
            is_package_name(&self.name) && is_hash(&self.publisher) && is_hash(&self.content);
        ensure!(sound, "{LOCK_FILE} has an entry that is no package");
        Ok(())
    }
}

/// What an installation did about one package.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Kept,
    Installed,
    Replaced,
}

#[derive(Debug)]
pub struct Installation {
    folder: PathBuf,
    packages: Vec<Locked>,
    hold: Option<File>,
}

/// Two installations in one folder would undo each other. `None` if there is no folder yet.
fn hold(folder: &Path) -> Result<Option<File>> {
    let Ok(file) = File::open(folder) else {
        return Ok(None);
    };
    match file.try_lock() {
        Err(TryLockError::WouldBlock) => {
            bail!("somebody else is installing into {}", folder.display())
        }
        // Not every file system can do this.
        _ => Ok(Some(file)),
    }
}

impl Installation {
    /// The installation in `folder`, which may not exist yet.
    pub fn open(folder: &Path) -> Result<Self> {
        let hold = hold(folder)?;
        let file = folder.join(LOCK_FILE);
        let lock: Lock = match std::fs::read_to_string(&file) {
            Ok(text) => {
                toml::from_str(&text).with_context(|| format!("read {}", file.display()))?
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Lock::default(),
            Err(e) => return Err(e).with_context(|| format!("read {}", file.display())),
        };
        lock.packages.iter().try_for_each(Locked::check)?;
        Ok(Self {
            folder: folder.to_path_buf(),
            packages: lock.packages,
            hold,
        })
    }

    /// Everything somebody asked for, and `new` as well, whose range counts if it is asked for
    /// again.
    pub fn wishes(&self, new: Option<&PackageWish>) -> Vec<PackageWish> {
        let earlier = self.packages.iter().filter_map(|package| {
            Some(PackageWish {
                reference: package.reference(),
                range: package.wanted.clone()?,
            })
        });
        let is_other = |wish: &PackageWish| new.is_none_or(|new| new.reference != wish.reference);
        let wishes = new.cloned().into_iter();
        wishes.chain(earlier.filter(is_other)).collect()
    }

    /// The range that `reference` was asked for with.
    pub fn wanted(&self, reference: &str) -> Option<String> {
        let mut packages = self.packages.iter();
        packages
            .find(|p| p.reference() == reference)?
            .wanted
            .clone()
    }

    /// The assets with the files of what is installed.
    pub fn contents(&self) -> Vec<String> {
        self.packages.iter().map(|p| p.content.clone()).collect()
    }

    /// See what has to be done for `chosen` to be here and nothing else. `wishes` are those they
    /// were chosen for.
    pub fn plan(self, chosen: &[Package], wishes: &[PackageWish]) -> Result<Plan> {
        let mut steps = Vec::new();
        let mut places = BTreeSet::new();
        for package in chosen {
            ensure!(
                package.size <= LARGEST_BUNDLE,
                "{} is too large to install",
                package.reference()
            );
            let wish = wishes.iter().find(|w| w.reference == package.reference());
            let package = Locked {
                name: package.name.clone(),
                publisher: package.publisher.clone(),
                version: package.version.clone(),
                content: package.content_id.clone(),
                wanted: wish.map(|wish| match wish.range.as_str() {
                    // The next version may be another thing altogether.
                    "*" => format!("^{}", package.version),
                    range => range.to_string(),
                }),
            };
            package.check()?;
            let place = package.place();
            ensure!(
                places.insert(place.clone()),
                "two packages would be in {}",
                place.display()
            );
            let action = self.action_for(&package)?;
            steps.push((package, action));
        }
        let stays = |old: &Locked| {
            steps
                .iter()
                .any(|(new, _)| new.reference() == old.reference())
        };
        let mut removed = self.packages.clone();
        removed.retain(|old| !stays(old));
        for package in &removed {
            self.action_for(package)?;
        }
        std::fs::create_dir_all(&self.folder)
            .with_context(|| format!("create {}", self.folder.display()))?;
        let hold = match self.hold {
            Some(hold) => Some(hold),
            None => hold(&self.folder)?,
        };
        let beside = tempfile::Builder::new()
            .prefix(".installing-")
            .tempdir_in(&self.folder);
        Ok(Plan {
            beside: beside.with_context(|| format!("write to {}", self.folder.display()))?,
            folder: self.folder,
            steps,
            removed,
            _hold: hold,
        })
    }

    /// What it takes to have `package` in its place, which nobody else may have touched.
    fn action_for(&self, package: &Locked) -> Result<Action> {
        let place = self.folder.join(package.place());
        if place.symlink_metadata().is_err() {
            return Ok(Action::Installed);
        }
        let found = Bundle::read_folder(&place, |_| false).ok();
        let found = found.map(|(files, _)| blake3::hash(&files.to_bytes()).to_hex());
        let has = |content: &str| {
            found
                .as_ref()
                .is_some_and(|found| found.as_str() == content)
        };
        if has(&package.content) {
            return Ok(Action::Kept);
        }
        let earlier = |old: &&Locked| old.reference() == package.reference();
        match self.packages.iter().find(earlier) {
            Some(old) if has(&old.content) => Ok(Action::Replaced),
            _ => bail!(
                "{} is not as a package was installed there: move it away and try again",
                place.display()
            ),
        }
    }
}

/// What has to be done, and the files that are here for it so far.
#[derive(Debug)]
pub struct Plan {
    folder: PathBuf,
    beside: TempDir,
    steps: Vec<(Locked, Action)>,
    removed: Vec<Locked>,
    _hold: Option<File>,
}

impl Plan {
    /// The assets that have to be fetched and unpacked.
    pub fn missing(&self) -> Vec<Locked> {
        let steps = self
            .steps
            .iter()
            .filter(|(_, action)| *action != Action::Kept);
        steps.map(|(package, _)| package.clone()).collect()
    }

    /// Unpack the files of `package`, not in its place yet.
    pub fn unpack(&self, package: &Locked, files: &[u8]) -> Result<()> {
        let of = package.reference();
        let content = blake3::hash(files).to_hex();
        ensure!(
            content.as_str() == package.content,
            "these are not the files of {of}"
        );
        let files = Bundle::from_bytes(files).with_context(|| format!("the files of {of}"))?;
        files.write_to(&self.beside.path().join(&package.content))
    }

    /// Put everything in its place and write the lock file. Cut off in between, it can be done
    /// again: what is in its place already is recognised.
    pub fn finish(self) -> Result<Vec<Installed>> {
        let mut done = Vec::new();
        for (package, action) in &self.steps {
            let place = self.folder.join(package.place());
            if *action != Action::Kept {
                self.clear(package)?;
                if let Some(parent) = place.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::rename(self.beside.path().join(&package.content), &place)
                    .with_context(|| format!("put {}", place.display()))?;
            }
            done.push(Installed {
                package: package.clone(),
                folder: place,
                action: *action,
            });
        }
        for package in &self.removed {
            self.clear(package)?;
            if let Some(parent) = self.folder.join(package.place()).parent() {
                let _ = std::fs::remove_dir(parent); // Fails if there is another package in it.
            }
        }
        let packages = self.steps.iter().map(|(package, _)| package.clone());
        let lock = Lock {
            packages: packages.collect(),
        };
        let text = format!("{LOCK_HEAD}{}", toml::to_string(&lock)?);
        let written = self.beside.path().join(LOCK_FILE);
        std::fs::write(&written, text).context("write the lock file")?;
        std::fs::rename(&written, self.folder.join(LOCK_FILE)).context("write the lock file")?;
        Ok(done)
    }

    /// Move what is in the place of `package` away, to be deleted at the end.
    fn clear(&self, package: &Locked) -> Result<()> {
        let place = self.folder.join(package.place());
        let old = format!("old-{}", package.place().display()).replace('/', "-");
        match std::fs::rename(&place, self.beside.path().join(old)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(e).with_context(|| format!("move {} away", place.display()))
            }
            _ => Ok(()),
        }
    }

    /// What is no longer needed.
    pub fn removed(&self) -> &[Locked] {
        &self.removed
    }
}

/// A package in its place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Installed {
    #[serde(flatten)]
    pub package: Locked,
    pub folder: PathBuf,
    pub action: Action,
}

#[cfg(test)]
#[path = "tests/installed.rs"]
mod tests;
