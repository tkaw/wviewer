//! Temporary folder used only by us.
//!
//! Temporary folders (/tmp and so on) are writable by other users, so with a fixed folder name someone could
//! put a folder or link of that name there first, making us write elsewhere or swapping the contents.
//! The name is random every time, and made again if it exists. On Unix it is readable and writable by the owner only (0700).

use std::io;
use std::path::PathBuf;

/// Create a new empty folder named `prefix-<random>` in the temporary folder.
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub fn create(prefix: &str) -> io::Result<PathBuf> {
    let base = std::env::temp_dir();
    let mut last = None;
    for _ in 0..16 {
        let dir = base.join(format!("{prefix}-{:016x}", random()));
        #[cfg(unix)]
        let b = {
            let mut b = std::fs::DirBuilder::new();
            std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
            b
        };
        #[cfg(not(unix))]
        let b = std::fs::DirBuilder::new();
        // create rather than create_dir_all, so nothing already there (links included) is used
        match b.create(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => last = Some(e),
            Err(e) => return Err(e),
        }
    }
    Err(last.unwrap_or_else(|| {
        io::Error::other(tr!(
            "Cannot create a temporary folder",
            "一時フォルダを作れません"
        ))
    }))
}

/// A hard-to-guess number (the standard library's hash seed is random per run).
fn random() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos()),
    );
    h.write_u32(std::process::id());
    h.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dirs_are_new_and_private() {
        let a = create("wviewer-test").unwrap();
        let b = create("wviewer-test").unwrap();
        assert_ne!(a, b);
        assert!(std::fs::read_dir(&a).unwrap().next().is_none());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&a).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700);
        }
        std::fs::remove_dir(a).unwrap();
        std::fs::remove_dir(b).unwrap();
    }
}
