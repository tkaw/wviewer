//! 自分だけの設定・状態ファイル（`config.toml`、`positions.tsv`）の読み書き。
//!
//! - 読む大きさに上限を付ける（とても大きなファイルで固まらない）。
//! - 設定ファイルは、ほかの利用者が書き換えられるなら使わない（OpenSSH と同じ考え方。wfiler の `trust.rs`）。
//!   ファイルとその上のフォルダが、自分か root の持ち物で、ほかの人が書けないこと。
//!   スティッキービットのあるフォルダ（/tmp など）は、ほかの人が中のものを差し替えられないのでよい。
//! - 書く時は、自分だけが読み書きできるようにする（Unix はファイル 0600、新しく作るフォルダ 0700）。
//!   読んだ文書の場所が、ほかの利用者に見えないように。

use std::io::{self, Read};
use std::path::Path;

/// 設定・状態ファイルを読む大きさの上限。
pub const MAX_SIZE: u64 = 1 << 20;

/// `path` を `MAX_SIZE` まで読む。大きすぎればエラー。
pub fn read(path: &Path) -> io::Result<String> {
    let file = std::fs::File::open(path)?;
    let mut buf = Vec::new();
    file.take(MAX_SIZE + 1).read_to_end(&mut buf)?;
    if buf.len() as u64 > MAX_SIZE {
        return Err(io::Error::other(format!(
            "大きすぎるので読みません（上限は {} MiB）",
            MAX_SIZE >> 20
        )));
    }
    String::from_utf8(buf).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

/// `path` に `text` を書く。書きかけのファイルを残さないよう別名で書いてから置き換え、
/// 自分だけが読み書きできるようにする。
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

/// `path`（とその上のフォルダ）をほかの利用者が書き換えられるなら、その説明を返す。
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
    // リンクでたどった先だけでなく、たどる前のフォルダも見る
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

/// Windows ではまだ確かめない（docs/DESIGN.md の「意図した限界」）。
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
        return Some(format!(
            "の持ち主が別の利用者（uid {uid}）です（sudo chown $USER で直せます）"
        ));
    }
    // スティッキービットのあるフォルダ（/tmp）は、ほかの人が中のものを消したり差し替えたりできない
    if is_dir && mode & 0o1000 != 0 {
        return None;
    }
    if mode & 0o002 != 0 {
        return Some("はほかの利用者も書き換えられます（chmod o-w で直せます）".into());
    }
    // 自分だけのグループ（ユーザー名と同じグループ）なら、グループに書けてもよい
    let private_group = gid == me.gid && gid == me.uid;
    if mode & 0o020 != 0 && !private_group {
        return Some(format!(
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
        // 自分だけのグループならグループに書けてもよい
        assert!(judge(1000, 1000, 0o100664, false, me).is_none());
        assert!(judge(1000, 100, 0o100664, false, me).is_some());
        assert!(judge(1000, 1000, 0o100666, false, me).is_some());
        assert!(judge(1001, 1001, 0o100644, false, me).is_some());
        // /tmp（スティッキー）はよい
        assert!(judge(0, 0, 0o041777, true, me).is_none());
        assert!(judge(0, 0, 0o040777, true, me).is_some());
    }
}
