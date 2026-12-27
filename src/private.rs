//! Reading and writing private config and state files (`config.toml`, `positions.tsv`, `recent.txt`).
//!
//! - Reads are size-limited (no hang on huge files).
//! - A config file that other users can modify is not used (same idea as OpenSSH; wfiler's `trust.rs`).
//!   The file and the folders above it must belong to us or root, and not be writable by others.
//!   Folders with the sticky bit (/tmp and so on) are fine, as others cannot replace what is inside.
//! - Files are written readable and writable by the owner only (on Unix, files 0600, new folders 0700),
//!   so other users cannot see where the documents read are.

use std::io::{self, Read};
use std::path::{Path, PathBuf};

/// Maximum size read for config and state files.
pub const MAX_SIZE: u64 = 1 << 20;

/// Where the state file `name` is kept: `$XDG_STATE_HOME/wviewer/` on Linux and macOS (default `~/.local/state/wviewer/`),
/// `%LOCALAPPDATA%\wviewer\` on Windows. The environment variable `var` can name the file directly.
pub fn state_path(var: &str, name: &str) -> Option<PathBuf> {
    if let Some(p) = std::env::var_os(var).filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(p));
    }
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_STATE_HOME")
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
    }?;
    Some(base.join("wviewer").join(name))
}

/// Read `path` up to `MAX_SIZE`. Error if it is too large.
pub fn read(path: &Path) -> io::Result<String> {
    let file = std::fs::File::open(path)?;
    let mut buf = Vec::new();
    file.take(MAX_SIZE + 1).read_to_end(&mut buf)?;
    if buf.len() as u64 > MAX_SIZE {
        return Err(io::Error::other(tr!(
            "Too large, not read (the limit is {} MiB)",
            "大きすぎるので読みません（上限は {} MiB）",
            MAX_SIZE >> 20
        )));
    }
    String::from_utf8(buf).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

/// Write `text` to `path`. Written under another name and then swapped in, so no half-written file is left,
/// and made readable and writable by the owner only.
pub fn write(path: &Path, text: &str) -> io::Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        let mut b = std::fs::DirBuilder::new();
        b.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
        b.create(dir)?;
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    let result = o
        .open(&tmp)
        .and_then(|mut f| f.write_all(text.as_bytes()))
        .and_then(|()| std::fs::rename(&tmp, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// If other users can modify `path` (or the folders above it), return an explanation.
#[cfg(unix)]
pub fn untrusted(path: &Path) -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    let me = Me {
        uid: unsafe { libc::geteuid() },
        gid: unsafe { libc::getegid() },
    };
    let real = std::fs::canonicalize(path).ok()?;
    let mut dirs = std::collections::BTreeSet::new();
    dirs.extend(real.ancestors().skip(1).map(Path::to_path_buf));
    // Check the folders before following links, not only where links lead
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty())
        && let Ok(parent) = std::fs::canonicalize(parent)
    {
        dirs.extend(parent.ancestors().map(Path::to_path_buf));
    }
    let checks = std::iter::once((real.clone(), false)).chain(dirs.into_iter().map(|d| (d, true)));
    for (p, is_dir) in checks {
        let m = std::fs::metadata(&p).ok()?;
        if let Some(why) = judge(m.uid(), m.gid(), m.mode(), is_dir, me) {
            return Some(format!("{} {why}", p.display()));
        }
    }
    None
}

/// Not checked on Windows yet ("Deliberate limits" in docs/DESIGN.md).
#[cfg(not(unix))]
pub fn untrusted(_path: &Path) -> Option<String> {
    None
}

#[cfg(unix)]
#[derive(Clone, Copy)]
struct Me {
    uid: u32,
    gid: u32,
}

#[cfg(unix)]
fn judge(uid: u32, gid: u32, mode: u32, is_dir: bool, me: Me) -> Option<String> {
    if uid != me.uid && uid != 0 {
        return Some(tr!(
            "is owned by another user (uid {uid}) (fix with sudo chown $USER)",
            "の持ち主が別の利用者（uid {uid}）です（sudo chown $USER で直せます）"
        ));
    }
    // In folders with the sticky bit (/tmp) others cannot remove or replace what is inside
    if is_dir && mode & 0o1000 != 0 {
        return None;
    }
    if mode & 0o002 != 0 {
        return Some(tr!(
            "can be modified by other users (fix with chmod o-w)",
            "はほかの利用者も書き換えられます（chmod o-w で直せます）"
        ));
    }
    // A private group (the group named after the user) may have write access
    let private_group = gid == me.gid && gid == me.uid;
    if mode & 0o020 != 0 && !private_group {
        return Some(tr!(
            "can be modified by other users in the group (gid {gid}) (fix with chmod g-w)",
            "はグループ（gid {gid}）のほかの利用者も書き換えられます（chmod g-w で直せます）"
        ));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_are_capped() {
        let dir = crate::tempdir::create("wviewer-test").unwrap();
        let small = dir.join("small.toml");
        std::fs::write(&small, "a = 1\n").unwrap();
        assert_eq!(read(&small).unwrap(), "a = 1\n");
        let big = dir.join("big.toml");
        std::fs::write(&big, vec![b'#'; MAX_SIZE as usize + 1]).unwrap();
        assert!(read(&big).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn writes_are_private() {
        let dir = crate::tempdir::create("wviewer-test").unwrap();
        let file = dir.join("state").join("positions.tsv");
        write(&file, "x\n").unwrap();
        write(&file, "y\n").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "y\n");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&file), 0o600);
            assert_eq!(mode(&dir.join("state")), 0o700);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn others_must_not_be_able_to_change_settings() {
        let me = Me {
            uid: 1000,
            gid: 1000,
        };
        assert!(judge(1000, 1000, 0o100644, false, me).is_none());
        assert!(judge(0, 0, 0o040755, true, me).is_none());
        // A private group may have write access
        assert!(judge(1000, 1000, 0o100664, false, me).is_none());
        assert!(judge(1000, 100, 0o100664, false, me).is_some());
        assert!(judge(1000, 1000, 0o100666, false, me).is_some());
        assert!(judge(1001, 1001, 0o100644, false, me).is_some());
        // /tmp (sticky) is fine
        assert!(judge(0, 0, 0o041777, true, me).is_none());
        assert!(judge(0, 0, 0o040777, true, me).is_some());
    }
}
