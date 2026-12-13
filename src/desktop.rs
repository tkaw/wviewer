//! Linux のデスクトップ（GNOME・KDE など）にアイコンとアプリを登録する（`wviewer --install-desktop`）。
//!
//! Wayland ではアプリからウィンドウにアイコンを渡す仕組みがなく、デスクトップは
//! app_id（X11 では WM_CLASS）に合う `.desktop` ファイルからアイコンを探す。
//! また GNOME（GLib）は `Exec=` のプログラムが PATH に見つからない `.desktop` を無視するので、
//! 実行中のファイルのフルパスを書き込む。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const ICON_PNG: &[u8] = include_bytes!("../assets/icon-256.png");

/// `~/.local/share`（`XDG_DATA_HOME` があればそちら）
fn data_home() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("XDG_DATA_HOME").filter(|d| Path::new(d).is_absolute()) {
        return Some(PathBuf::from(d));
    }
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(|h| PathBuf::from(h).join(".local/share"))
}

/// `.desktop` の Exec= に書く 1 つの引数。仕様どおり二重引用符で囲み、`"` `` ` `` `$` `\` を
/// バックスラッシュでエスケープし、文字列値としてさらに `\` を重ね、`%` は `%%` にする
fn exec_arg(s: &str) -> String {
    let mut quoted = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '`' | '$' | '\\' => {
                quoted.push('\\');
                quoted.push(c);
            }
            '%' => quoted.push_str("%%"),
            _ => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted.replace('\\', "\\\\")
}

fn desktop_entry(exe: &str) -> String {
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=wviewer\n\
         Comment=Read-only document viewer (PDF, Word, Excel, PowerPoint, EPUB, CSV, Markdown)\n\
         Comment[ja]=PDF・Word・Excel・PowerPoint・EPUB・CSV・Markdown を閲覧する文書ビューア\n\
         Exec={} --gui %f\n\
         Icon=wviewer\n\
         Terminal=false\n\
         Categories=Office;Viewer;\n\
         StartupWMClass=wviewer\n",
        exec_arg(exe)
    )
}

fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(path, bytes)?;
    println!("書き込みました: {}", path.display());
    Ok(())
}

pub fn install() -> io::Result<()> {
    let data =
        data_home().ok_or_else(|| io::Error::other("HOME が分からないので登録できません"))?;
    let exe = std::env::current_exe()?;
    let exe = exe.canonicalize().unwrap_or(exe);
    let exe = exe
        .to_str()
        .filter(|s| !s.contains(['\n', '\r']))
        .ok_or_else(|| io::Error::other("実行ファイルのパスに使えない文字があります"))?;
    write(
        &data.join("icons/hicolor/256x256/apps/wviewer.png"),
        ICON_PNG,
    )?;
    write(
        &data.join("applications/wviewer.desktop"),
        desktop_entry(exe).as_bytes(),
    )?;
    println!("アイコンが変わらなければ、一度ログアウトしてください。");
    println!(
        "実行ファイルを別の場所に移したら、もう一度 wviewer --install-desktop を実行してください。"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exec_arg_quotes_and_escapes() {
        assert_eq!(exec_arg("/usr/bin/wviewer"), "\"/usr/bin/wviewer\"");
        assert_eq!(exec_arg("/a b/w"), "\"/a b/w\"");
        assert_eq!(exec_arg("/x$y`\"%"), "\"/x\\\\$y\\\\`\\\\\"%%\"");
        assert_eq!(exec_arg("/a\\b"), "\"/a\\\\\\\\b\"");
    }

    #[test]
    fn desktop_entry_has_icon_and_class() {
        let e = desktop_entry("/opt/wviewer");
        assert!(e.contains("Exec=\"/opt/wviewer\" --gui %f\n"));
        assert!(e.contains("Icon=wviewer\n"));
        assert!(e.contains("StartupWMClass=wviewer\n"));
    }
}
