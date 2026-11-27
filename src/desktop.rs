//! Linux desktops show a program in the dock and the app grid by its desktop entry, not by the icon of its window:
//! without one, the wallet appears with a generic icon. At start the wallet writes its entry and its icon to the
//! user's standard folders (XDG): `~/.local/share/applications/neb-gui-wallet.desktop` and
//! `~/.local/share/icons/hicolor/256x256/apps/neb-gui-wallet.png`, and updates them when the program has moved.
//! Nothing is written in portable mode. Wallet data never goes there.

use std::path::{Path, PathBuf};

/// Must match the app id of the window (`with_app_id`), which is the Wayland app id and the X11 window class.
pub const APP_ID: &str = "neb-gui-wallet";

fn data_home() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
}

/// A path as one argument of the Exec key of a desktop entry (quoted, with the characters the spec reserves escaped).
fn exec_arg(path: &Path) -> String {
    let mut out = String::from("\"");
    for c in path.to_string_lossy().chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            out.push('\\');
        }
        if c == '%' {
            out.push('%');
        }
        out.push(c);
    }
    out.push('"');
    out
}

fn entry(exe: &Path, icon: &Path) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=NEB Wallet\nComment=Desktop wallet for NEB (Neural Engine Byte)\n\
         Exec={}\nIcon={}\nTerminal=false\nCategories=Office;Finance;\nStartupWMClass={APP_ID}\nStartupNotify=true\n",
        exec_arg(exe),
        icon.display()
    )
}

/// Writes `bytes` to `path` when the file is missing or different (through a temporary file, so it is never half written).
fn write_if_changed(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if std::fs::read(path).ok().as_deref() == Some(bytes) {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

/// Puts the desktop entry and the icon in place (errors are ignored: the wallet works without them).
pub fn register(portable: bool) {
    if portable {
        return;
    }
    let (Some(data), Ok(exe)) = (data_home(), std::env::current_exe()) else { return };
    let icon = data.join("icons/hicolor/256x256/apps").join(format!("{APP_ID}.png"));
    let _ = write_if_changed(&icon, include_bytes!("../assets/logo.png"));
    let desktop = data.join("applications").join(format!("{APP_ID}.desktop"));
    let _ = write_if_changed(&desktop, entry(&exe, &icon).as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_entry_quotes_the_program_path() {
        let e = entry(Path::new("/opt/my wallet/neb-gui-wallet"), Path::new("/h/.local/share/icons/x.png"));
        assert!(e.contains("Exec=\"/opt/my wallet/neb-gui-wallet\"\n"));
        assert!(e.contains("StartupWMClass=neb-gui-wallet\n"));
        assert_eq!(exec_arg(Path::new("/a/$b%c")), "\"/a/\\$b%%c\"");
    }
}
