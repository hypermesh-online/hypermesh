// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Folders that hold secret keys.

use std::io;
use std::path::Path;

/// Creates `dir` if it is missing and closes it, and with it everything below, to every other
/// user of the machine. A folder that an earlier version left open is closed too.
///
/// Off Unix the folder keeps the permissions it inherits.
pub fn private_dir(dir: &Path) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // By the open folder, not by its name: a running node gives up the other way.
        std::fs::File::open(dir)?.set_permissions(std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

#[cfg(all(test, unix))]
#[path = "tests/private_dir.rs"]
mod tests;
