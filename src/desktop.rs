//! Register the icon and the app with the Linux desktop (GNOME, KDE and others) (`wviewer --install-desktop`).
//!
//! On Wayland an app has no way to give its window an icon; the desktop looks the icon up in the `.desktop` file
//! that matches the app_id (WM_CLASS on X11).
//! GNOME (GLib) also ignores a `.desktop` whose `Exec=` program is not found on PATH,
//! so the full path of the running executable is written.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const ICON_PNG: &[u8] = include_bytes!("../assets/icon-256.png");

/// `~/.local/share` (or `XDG_DATA_HOME` if set)
fn data_home() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("XDG_DATA_HOME").filter(|d| Path::new(d).is_absolute()) {
        return Some(PathBuf::from(d));
    }
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(|h| PathBuf::from(h).join(".local/share"))
}

/// One argument for Exec= in a `.desktop`. As the spec says: wrap in double quotes, escape `"` `` ` `` `$` `\`
/// with a backslash, double the `\` again as a string value, and turn `%` into `%%`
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
    println!("{}", tr!("Wrote {}", "書き込みました: {}", path.display()));
    Ok(())
}

pub fn install() -> io::Result<()> {
    let data = data_home().ok_or_else(|| {
        io::Error::other(tr!(
            "Cannot register: HOME is unknown",
            "HOME が分からないので登録できません"
        ))
    })?;
    let exe = std::env::current_exe()?;
    let exe = exe.canonicalize().unwrap_or(exe);
    let exe = exe
        .to_str()
        .filter(|s| !s.contains(['\n', '\r']))
        .ok_or_else(|| {
            io::Error::other(tr!(
                "The executable path has characters that cannot be used",
                "実行ファイルのパスに使えない文字があります"
            ))
        })?;
    write(
        &data.join("icons/hicolor/256x256/apps/wviewer.png"),
        ICON_PNG,
    )?;
    write(
        &data.join("applications/wviewer.desktop"),
        desktop_entry(exe).as_bytes(),
    )?;
    println!(
        "{}",
        crate::lang::pick(
            "If the icon does not change, log out once.",
            "アイコンが変わらなければ、一度ログアウトしてください。"
        )
    );
    println!(
        "{}",
        crate::lang::pick(
            "If you move the executable, run wviewer --install-desktop again.",
            "実行ファイルを別の場所に移したら、もう一度 wviewer --install-desktop を実行してください。"
        )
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
