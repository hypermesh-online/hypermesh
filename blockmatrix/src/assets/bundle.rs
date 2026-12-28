// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Many files as one asset: how a package and a dashboard are stored.
//!
//! The same files give the same bytes, and so the same asset, on every node. A bundle from another
//! node is not to be trusted: reading one refuses every path that leads out of the folder it is
//! unpacked to.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

use anyhow::{bail, ensure, Context, Result};
use walkdir::WalkDir;

/// The whole is held in memory while it is stored and fetched.
pub const LARGEST_BUNDLE: u64 = 256 * 1024 * 1024;
const MOST_FILES: usize = 20_000;
const LONGEST_PATH: usize = 1024;
const MARK: &[u8; 4] = b"HMB1";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BundledFile {
    pub content: Vec<u8>,
    pub executable: bool,
}

/// Files by their path, with `/` between its parts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Bundle {
    files: BTreeMap<String, BundledFile>,
    size: u64,
}

impl Bundle {
    /// Every file in `folder`, except files and folders whose name `leave_out` picks. Returns the
    /// paths of those too.
    pub fn read_folder(
        folder: &Path,
        leave_out: impl Fn(&str) -> bool,
    ) -> Result<(Self, Vec<String>)> {
        let (mut bundle, mut left_out) = (Self::default(), Vec::new());
        let mut entries = WalkDir::new(folder)
            .min_depth(1)
            .sort_by_file_name()
            .into_iter();
        while let Some(entry) = entries.next() {
            let entry = entry.with_context(|| format!("read {}", folder.display()))?;
            let path = relative(entry.path(), folder)?;
            if leave_out(&entry.file_name().to_string_lossy()) {
                left_out.push(path);
                if entry.file_type().is_dir() {
                    entries.skip_current_dir();
                }
            } else if entry.file_type().is_file() {
                let more = entry.metadata().context("read a file's size")?.len();
                ensure!(bundle.size + more <= LARGEST_BUNDLE, too_large());
                bundle.add(path, read_file(entry.path())?)?;
            } else if !entry.file_type().is_dir() {
                bail!("{path} is a link or no regular file: only files can be bundled");
            }
        }
        Ok((bundle, left_out))
    }

    /// Add one file; refuses a path that is unsafe or taken.
    pub fn add(&mut self, path: String, file: BundledFile) -> Result<()> {
        check_path(&path)?;
        ensure!(
            self.files.len() < MOST_FILES,
            "more than {MOST_FILES} files"
        );
        self.size += file.content.len() as u64;
        ensure!(self.size <= LARGEST_BUNDLE, too_large());
        ensure!(!self.files.contains_key(&path), "{path} is there twice");
        self.files.insert(path, file);
        Ok(())
    }

    pub fn files(&self) -> &BTreeMap<String, BundledFile> {
        &self.files
    }

    /// Per file: length of the path, path, 1 if executable or 0, length of the content, content.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = MARK.to_vec();
        for (path, file) in &self.files {
            bytes.extend((path.len() as u32).to_le_bytes());
            bytes.extend(path.as_bytes());
            bytes.push(u8::from(file.executable));
            bytes.extend((file.content.len() as u32).to_le_bytes());
            bytes.extend(&file.content);
        }
        bytes
    }

    /// Read what [`Self::to_bytes`] wrote, and nothing else.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let mut rest = bytes.strip_prefix(MARK).context("this is no bundle")?;
        let mut bundle = Self::default();
        while !rest.is_empty() {
            let path = std::str::from_utf8(take_counted(&mut rest)?);
            let path = path.context("a path is no text")?.to_string();
            let last = bundle.files.last_key_value();
            ensure!(last.is_none_or(|(last, _)| *last < path), "not in order");
            let executable = match take(&mut rest, 1)? {
                [0] => false,
                [1] => true,
                _ => bail!("{path} is of an unknown kind"),
            };
            let content = take_counted(&mut rest)?.to_vec();
            let file = BundledFile {
                content,
                executable,
            };
            bundle.add(path, file)?;
        }
        Ok(bundle)
    }

    /// Write the files into `folder`, which must not exist.
    pub fn write_to(&self, folder: &Path) -> Result<()> {
        std::fs::create_dir(folder).with_context(|| format!("create {}", folder.display()))?;
        for (path, file) in &self.files {
            let target = folder.join(path);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)
                    .with_context(|| format!("create {}", parent.display()))?;
            }
            write_file(&target, file).with_context(|| format!("write {}", target.display()))?;
        }
        Ok(())
    }
}

fn too_large() -> String {
    let megabytes = LARGEST_BUNDLE / (1024 * 1024);
    format!("the files take more than {megabytes} MB together")
}

fn take<'a>(rest: &mut &'a [u8], count: usize) -> Result<&'a [u8]> {
    let (taken, after) = rest.split_at_checked(count).context("it ends too soon")?;
    *rest = after;
    Ok(taken)
}

fn take_counted<'a>(rest: &mut &'a [u8]) -> Result<&'a [u8]> {
    let count = take(rest, 4)?.try_into()?;
    take(rest, u32::from_le_bytes(count) as usize)
}

fn relative(path: &Path, folder: &Path) -> Result<String> {
    let parts = path.strip_prefix(folder)?.iter().map(|part| part.to_str());
    let parts: Option<Vec<&str>> = parts.collect();
    let parts = parts.with_context(|| format!("the name {} is no text", path.display()))?;
    Ok(parts.join("/"))
}

/// Whether `path` stays inside the folder it is unpacked to, on any system.
fn check_path(path: &str) -> Result<()> {
    let is_plain = |part: &str| !matches!(part, "" | "." | "..");
    let odd = |c: char| c.is_control() || matches!(c, '\\' | ':');
    ensure!(
        path.len() <= LONGEST_PATH && !path.contains(odd) && path.split('/').all(is_plain),
        "{path:?} cannot be a path in a bundle"
    );
    Ok(())
}

fn read_file(path: &Path) -> Result<BundledFile> {
    let content = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
    #[cfg(unix)]
    let executable = {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path)?.permissions().mode() & 0o100 != 0
    };
    #[cfg(not(unix))]
    let executable = false;
    Ok(BundledFile {
        content,
        executable,
    })
}

fn write_file(path: &Path, file: &BundledFile) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if file.executable {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o777); // less what the user's umask takes away
    }
    options.open(path)?.write_all(&file.content)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(content: &str, executable: bool) -> BundledFile {
        BundledFile {
            content: content.into(),
            executable,
        }
    }

    fn bundle(files: &[(&str, BundledFile)]) -> Result<Bundle> {
        let mut bundle = Bundle::default();
        for (path, file) in files {
            bundle.add(path.to_string(), file.clone())?;
        }
        Ok(bundle)
    }

    #[test]
    fn a_folder_comes_back_as_it_was() {
        let work = tempfile::tempdir().expect("test: folder");
        let (first, second) = (work.path().join("first"), work.path().join("second"));
        let mut files = bundle(&[
            ("bin/run", file("#!/bin/sh\n", true)),
            ("a", file("", false)),
            ("docs/deep/é.txt", file("text", false)),
        ])
        .expect("test: bundle");
        files.write_to(&first).expect("test: write");
        std::fs::create_dir(first.join(".git")).expect("test: folder");
        std::fs::write(first.join(".git/config"), "x").expect("test: file");

        let hidden = |name: &str| name.starts_with('.');
        let (read, left_out) = Bundle::read_folder(&first, hidden).expect("test: read");
        assert_eq!((&read, left_out), (&files, vec![".git".to_string()]));
        let received = Bundle::from_bytes(&read.to_bytes()).expect("test: parse");
        received.write_to(&second).expect("test: write");
        let (again, _) = Bundle::read_folder(&second, hidden).expect("test: read");
        assert_eq!(again, files);
        assert!(files.write_to(&second).is_err(), "it is there already");
        assert!(files.add("a".into(), file("other", false)).is_err());
    }

    #[test]
    fn a_link_is_not_followed() {
        let work = tempfile::tempdir().expect("test: folder");
        std::os::unix::fs::symlink("/etc/passwd", work.path().join("notes")).expect("test: link");
        let said = Bundle::read_folder(work.path(), |_| false).expect_err("test: a link");
        assert!(said.to_string().starts_with("notes is a link"), "{said}");
    }

    #[test]
    fn no_path_leads_out() {
        let long = "x".repeat(LONGEST_PATH + 1);
        for path in [
            "",
            "/etc/x",
            "../x",
            "a/../../x",
            "a//b",
            "a/",
            "./a",
            "a\\b",
            "C:x",
            "a\nb",
            &long,
        ] {
            assert!(bundle(&[(path, file("", false))]).is_err(), "{path:?}");
        }
        assert!(bundle(&[("..a/b..", file("", false))]).is_ok());
    }

    #[test]
    fn damaged_bytes_are_refused() {
        let good = bundle(&[("a", file("1", false)), ("b", file("2", true))]);
        let good = good.expect("test: bundle").to_bytes();
        for end in 0..good.len() {
            // It may also end after the first file.
            let read = Bundle::from_bytes(&good[..end]);
            assert_eq!(read.is_ok(), end == 4 || end == 15, "{end}");
        }
        let first = [MARK.as_slice(), &good[15..], &good[4..15]].concat();
        assert!(Bundle::from_bytes(&first).is_err(), "in another order");
        let twice = [&good[..15], &good[4..15]].concat();
        assert!(Bundle::from_bytes(&twice).is_err(), "a file twice");
        let mut climbing = good.clone();
        climbing.splice(4..9, [2, 0, 0, 0, b'.', b'.']);
        assert!(Bundle::from_bytes(&climbing).is_err(), "out of the folder");
    }
}
