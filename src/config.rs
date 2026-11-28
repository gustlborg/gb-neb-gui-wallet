//! Settings, the list of known wallets, the address book and the folders of the program. None of this is secret: it
//! holds file paths, public addresses and choices. It is written like the key files (private file, atomic rename).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::keyfile::write_private_atomic;

pub const PUBLIC_NODE: &str = "https://rpc.neuralenginebyte.org";
pub const PUBLIC_EXPLORER: &str = "https://neb.explorer.army";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Network {
    #[default]
    Mainnet,
    Testnet,
}

impl Network {
    pub fn genesis(self) -> &'static str {
        match self {
            Network::Mainnet => crate::node::MAINNET_GENESIS,
            Network::Testnet => crate::node::TESTNET_GENESIS,
        }
    }
    pub fn tag(self) -> &'static str {
        match self {
            Network::Mainnet => "mainnet",
            Network::Testnet => "testnet",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Lang {
    /// Older settings files: read as English.
    Auto,
    #[default]
    En,
    De,
}

/// The choices of the auto-lock in minutes; 0 = off.
pub const AUTO_LOCK_CHOICES: [u32; 7] = [5, 10, 30, 60, 240, 480, 0];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Theme {
    #[default]
    Dark,
    Light,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct WalletEntry {
    pub path: String,
    pub name: String,
    pub first_address: String,
    /// The user confirmed a backup of every key of the file.
    pub backup_confirmed: bool,
}

/// How much the sky of the overview moves (see `sky`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Motion {
    #[default]
    Full,
    Calm,
    Off,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Contact {
    pub name: String,
    pub address: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub lang: Lang,
    pub theme: Theme,
    pub explorer_enabled: bool,
    pub explorer_url: String,
    /// SOCKS5 proxy for remote connections, e.g. 127.0.0.1:9050 for Tor; empty = none.
    pub proxy: String,
    /// Minutes without input before the wallet locks; 0 = never.
    pub auto_lock_minutes: u32,
    pub wallets: Vec<WalletEntry>,
    pub last_wallet: String,
    pub contacts: Vec<Contact>,
    pub motion: Motion,
    /// The sky of the overview is folded away (not drawn).
    pub sky_hidden: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            lang: Lang::En,
            theme: Theme::Dark,
            explorer_enabled: true,
            explorer_url: PUBLIC_EXPLORER.into(),
            proxy: String::new(),
            auto_lock_minutes: 5,
            wallets: Vec::new(),
            last_wallet: String::new(),
            contacts: Vec::new(),
            motion: Motion::Full,
            sky_hidden: false,
        }
    }
}

/// The one folder of the program, with everything below it:
///
/// ```text
/// <root>/settings.json
/// <root>/wallets/          new wallet files
/// <root>/wallets/locks/    lock files of open wallets
/// <root>/journal/          payments sent
/// ```
///
/// Linux: `$XDG_CONFIG_HOME/neb-gui-wallet` (normally `~/.config/neb-gui-wallet`). Windows: `%APPDATA%\NEB Wallet`.
/// With a file `portable.txt` next to the program, the root is a folder `data` beside it (for a USB stick).
#[derive(Debug, Clone)]
pub struct Dirs {
    pub root: PathBuf,
}

impl Dirs {
    fn exe_dir() -> PathBuf {
        std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_else(|| PathBuf::from("."))
    }

    /// True when a file `portable.txt` lies next to the program: everything stays beside it.
    pub fn portable() -> bool {
        Self::exe_dir().join("portable.txt").exists()
    }

    pub fn detect() -> Dirs {
        let exe_dir = Self::exe_dir();
        if exe_dir.join("portable.txt").exists() {
            return Dirs { root: exe_dir.join("data") };
        }
        let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from).unwrap_or_default();
        #[cfg(windows)]
        let root = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or(home).join("NEB Wallet");
        #[cfg(not(windows))]
        let root = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| home.join(".config"))
            .join("neb-gui-wallet");
        let dirs = Dirs { root };
        dirs.move_old_data();
        dirs
    }

    /// Early test builds kept the journal and the lock files in a second folder (Linux
    /// `~/.local/share/neb-gui-wallet`, Windows `%LOCALAPPDATA%\NEB Wallet`): the journal moves here once, the rest goes.
    fn move_old_data(&self) {
        #[cfg(windows)]
        let old = std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("NEB Wallet"));
        #[cfg(not(windows))]
        let old = {
            let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
            Some(
                std::env::var_os("XDG_DATA_HOME")
                    .map(PathBuf::from)
                    .filter(|p| p.is_absolute())
                    .unwrap_or_else(|| home.join(".local/share"))
                    .join("neb-gui-wallet"),
            )
        };
        if let Some(old) = old.filter(|o| *o != self.root && o.is_dir()) {
            self.move_old_data_from(&old);
        }
    }

    fn move_old_data_from(&self, old: &Path) {
        let old_journal = old.join("journal");
        if old_journal.is_dir() && create_private_dir(&self.journal()).is_ok() {
            for entry in std::fs::read_dir(&old_journal).into_iter().flatten().flatten() {
                let target = self.journal().join(entry.file_name());
                if !target.exists() {
                    let _ = std::fs::rename(entry.path(), &target)
                        .or_else(|_| std::fs::copy(entry.path(), &target).map(|_| ()));
                }
            }
        }
        // only what this program put there: the journal (moved) and empty lock files
        for sub in ["journal", "locks"] {
            let d = old.join(sub);
            let only_ours = std::fs::read_dir(&d).into_iter().flatten().flatten().all(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                (sub == "locks" && name.ends_with(".lock")) || (sub == "journal" && self.journal().join(&name).exists())
            });
            if only_ours {
                let _ = std::fs::remove_dir_all(&d);
            }
        }
        let _ = std::fs::remove_dir(old);
    }

    /// Default folder for new wallet files. On Windows it is in the roaming profile, which a backup of the user's
    /// profile includes.
    pub fn wallets(&self) -> PathBuf {
        self.root.join("wallets")
    }

    /// Lock files of open wallets (never next to the wallet files themselves).
    pub fn locks(&self) -> PathBuf {
        self.wallets().join("locks")
    }

    pub fn journal(&self) -> PathBuf {
        self.root.join("journal")
    }

    fn settings_file(&self) -> PathBuf {
        self.root.join("settings.json")
    }
}

/// Creates a folder readable by the user only (Unix mode 0700; on Windows the profile folders are private already).
pub fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)
    }
    #[cfg(not(unix))]
    std::fs::create_dir_all(dir)
}

impl Settings {
    /// The saved settings, or the defaults. A damaged file is kept aside as `settings.json.broken`.
    pub fn load(dirs: &Dirs) -> Settings {
        let path = dirs.settings_file();
        match std::fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<Settings>(&bytes) {
                Ok(s) => s.sanitized(),
                Err(_) => {
                    let _ = std::fs::rename(&path, path.with_extension("json.broken"));
                    Settings::default()
                }
            },
            Err(_) => Settings::default(),
        }
    }

    fn sanitized(mut self) -> Settings {
        // a value that is not one of the choices becomes the next longer choice (or 8 h)
        if !AUTO_LOCK_CHOICES.contains(&self.auto_lock_minutes) {
            self.auto_lock_minutes = AUTO_LOCK_CHOICES.iter().copied().filter(|&c| c >= self.auto_lock_minutes && c > 0).min().unwrap_or(480);
        }
        if self.lang == Lang::Auto {
            self.lang = Lang::En;
        }
        self.wallets.retain(|w| !w.path.is_empty());
        self.wallets.truncate(50);
        self.contacts.truncate(1000);
        if self.explorer_url.trim().is_empty() {
            self.explorer_url = PUBLIC_EXPLORER.into();
        }
        self
    }

    pub fn save(&self, dirs: &Dirs) -> Result<(), String> {
        create_private_dir(&dirs.root).map_err(|e| e.to_string())?;
        let text = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        write_private_atomic(&dirs.settings_file(), &text).map_err(|e| e.to_string())
    }

    pub fn wallet_entry(&self, path: &str) -> Option<&WalletEntry> {
        self.wallets.iter().find(|w| w.path == path)
    }

    pub fn wallet_entry_mut(&mut self, path: &str) -> Option<&mut WalletEntry> {
        self.wallets.iter_mut().find(|w| w.path == path)
    }

    /// Puts the wallet at the top of the list (adding it when new).
    pub fn remember_wallet(&mut self, entry: WalletEntry) {
        let old = self.wallets.iter().position(|w| w.path == entry.path).map(|i| self.wallets.remove(i));
        let merged = match old {
            Some(o) => WalletEntry {
                name: if entry.name.is_empty() { o.name } else { entry.name },
                backup_confirmed: entry.backup_confirmed || (o.backup_confirmed && o.first_address == entry.first_address),
                ..entry
            },
            None => entry,
        };
        self.last_wallet = merged.path.clone();
        self.wallets.insert(0, merged);
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_a_roundtrip_and_bad_values_are_fixed() {
        let d = std::env::temp_dir().join(format!("nebgw-cfg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let dirs = Dirs { root: d.clone() };
        let mut s = Settings { auto_lock_minutes: 7, lang: Lang::Auto, ..Settings::default() };
        s.remember_wallet(WalletEntry { path: "/a".into(), name: "A".into(), first_address: "neb1a".into(), backup_confirmed: true });
        s.remember_wallet(WalletEntry { path: "/b".into(), name: "B".into(), first_address: "neb1b".into(), backup_confirmed: false });
        s.remember_wallet(WalletEntry { path: "/a".into(), name: String::new(), first_address: "neb1a".into(), backup_confirmed: false });
        assert_eq!(s.wallets[0].name, "A");
        assert!(s.wallets[0].backup_confirmed);
        s.save(&dirs).unwrap();
        let back = Settings::load(&dirs);
        assert_eq!(back.auto_lock_minutes, 10);
        assert_eq!(back.lang, Lang::En);
        assert_eq!(back.wallets.len(), 2);
        std::fs::write(d.join("settings.json"), b"{broken").unwrap();
        assert_eq!(Settings::load(&dirs), Settings::default());
        assert!(d.join("settings.json.broken").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn old_data_moves_into_the_one_folder() {
        let base = std::env::temp_dir().join(format!("nebgw-move-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (old, root) = (base.join("old"), base.join("root"));
        std::fs::create_dir_all(old.join("journal")).unwrap();
        std::fs::create_dir_all(old.join("locks")).unwrap();
        std::fs::write(old.join("journal/abc-mainnet.json"), b"{}").unwrap();
        std::fs::write(old.join("locks/123.lock"), b"").unwrap();
        let dirs = Dirs { root: root.clone() };
        dirs.move_old_data_from(&old);
        assert!(root.join("journal/abc-mainnet.json").exists());
        assert!(!old.exists(), "the old folder is gone");
        // a file the program did not put there stays, and so does its folder
        std::fs::create_dir_all(old.join("locks")).unwrap();
        std::fs::write(old.join("locks/notes.txt"), b"mine").unwrap();
        dirs.move_old_data_from(&old);
        assert!(old.join("locks/notes.txt").exists());
        let _ = std::fs::remove_dir_all(&base);
    }
}
