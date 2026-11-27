//! The key file of a wallet, in the format of the official `neb-wallet`: plain text with one 64-hex Ed25519 secret per
//! line, or that text sealed with a password (Argon2id + XChaCha20-Poly1305, `neb_wallet::encryption`). A file
//! written here opens with `neb-wallet` and the reverse.
//!
//! The secrets stay in memory only while a caller holds a `Secrets` value: it is built for one task (unlock, sign,
//! show a key, change the password) and wiped when dropped. Files are written to a private temporary file in the same
//! folder, flushed to disk and renamed over the old file, so a crash leaves either the old or the new file, never half
//! of one. New files are readable by the user only (mode 0600 on Unix, a protected DACL with the user and SYSTEM on
//! Windows).

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use neb_wallet::{Wallet, WalletKey, encryption};
use zeroize::{Zeroize, Zeroizing};

/// First line of a plain key file, as `neb-wallet` writes it.
const HEADER: &str = "# neb wallet: one 64-hex secret per line\n";
/// A key file is a few hundred bytes; anything this large is not one.
const MAX_FILE: u64 = 1 << 20;
/// Keys in one file. The official wallet has no limit; this one keeps the scan of a wallet short.
pub const MAX_KEYS: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyFileError {
    Io(String),
    /// The file is encrypted and no password was given.
    NeedPassword,
    /// Wrong password, or the file was modified: the cipher cannot tell the two apart.
    WrongPassword,
    /// The file was expected to be encrypted and is not (replaced, or changed by another program).
    NotEncrypted,
    Format(String),
    Exists,
}

impl std::fmt::Display for KeyFileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            KeyFileError::Io(e) => write!(f, "{e}"),
            KeyFileError::NeedPassword => write!(f, "the wallet file is encrypted: its password is needed"),
            KeyFileError::WrongPassword => write!(f, "wrong password, or the wallet file was modified"),
            KeyFileError::NotEncrypted => write!(f, "the wallet file is no longer encrypted: it was replaced or changed by another program"),
            KeyFileError::Format(e) => write!(f, "not a NEB wallet file: {e}"),
            KeyFileError::Exists => write!(f, "a file of that name already exists"),
        }
    }
}

impl From<std::io::Error> for KeyFileError {
    fn from(e: std::io::Error) -> Self {
        KeyFileError::Io(e.to_string())
    }
}

/// What the wallet knows about a key while it is unlocked: public data only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyInfo {
    pub address: String,
    /// Type 1 lock: BLAKE3 of the public key.
    pub lock: [u8; 32],
    /// Type 2 lock of the 1-of-1 multisig of the key (the form of the project share output).
    pub multisig_lock: [u8; 32],
}

/// The secrets of one key file, in file order. Wiped when dropped.
pub struct Secrets {
    keys: Vec<Zeroizing<[u8; 32]>>,
}

/// A `neb_wallet::Wallet` built from `Secrets` for one signature. Its key bytes are wiped when it is dropped (the
/// Ed25519 signing keys wipe themselves).
pub struct SignWallet(pub Wallet);

impl Drop for SignWallet {
    fn drop(&mut self) {
        for key in &mut self.0.keys {
            key.secret.zeroize();
        }
    }
}

fn info_of(secret: &[u8; 32]) -> KeyInfo {
    let key = WalletKey::from_secret(*secret);
    let info = KeyInfo { address: key.address.clone(), lock: key.lock_data, multisig_lock: key.multisig_lock_data };
    let mut key = key;
    key.secret.zeroize();
    info
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Decodes 64 hex characters (either case) into 32 bytes.
pub fn parse_secret(text: &str) -> Option<Zeroizing<[u8; 32]>> {
    let text = text.trim();
    if text.len() != 64 || !text.is_ascii() {
        return None;
    }
    let mut out = Zeroizing::new([0u8; 32]);
    for i in 0..32 {
        out[i] = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

impl Secrets {
    /// A new wallet with one key from the operating system's random number generator.
    pub fn generate() -> Secrets {
        let mut s = Secrets { keys: Vec::with_capacity(MAX_KEYS) };
        s.push_generated();
        s
    }

    pub fn from_secret(secret: Zeroizing<[u8; 32]>) -> Secrets {
        let mut keys = Vec::with_capacity(MAX_KEYS);
        keys.push(secret);
        Secrets { keys }
    }

    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn infos(&self) -> Vec<KeyInfo> {
        self.keys.iter().map(|k| info_of(k)).collect()
    }

    /// Adds a fresh random key at the end (the first key keeps receiving the change).
    pub fn push_generated(&mut self) -> KeyInfo {
        let mut key = WalletKey::generate();
        let secret = Zeroizing::new(key.secret);
        key.secret.zeroize();
        drop(key);
        let info = info_of(&secret);
        self.keys.push(secret);
        info
    }

    /// Adds an imported key at the end. A key that is already in the file is refused.
    pub fn push(&mut self, secret: Zeroizing<[u8; 32]>) -> Result<KeyInfo, String> {
        let info = info_of(&secret);
        if self.keys.iter().any(|k| info_of(k).lock == info.lock) {
            return Err("this key is already in the wallet".into());
        }
        if self.keys.len() >= MAX_KEYS {
            return Err(format!("a wallet holds at most {MAX_KEYS} keys"));
        }
        self.keys.push(secret);
        Ok(info)
    }

    /// The secret of key `index` as 64 lowercase hex characters, for the backup screen.
    pub fn secret_hex(&self, index: usize) -> Option<Zeroizing<String>> {
        self.keys.get(index).map(|k| Zeroizing::new(hex(&k[..])))
    }

    /// The wallet of the official library, to sign with.
    pub fn sign_wallet(&self, path: &Path) -> SignWallet {
        let mut wallet = Wallet::empty(path.display().to_string());
        wallet.keys = self.keys.iter().map(|k| WalletKey::from_secret(**k)).collect();
        SignWallet(wallet)
    }

    fn plain_text(&self) -> Zeroizing<String> {
        let mut text = Zeroizing::new(String::with_capacity(HEADER.len() + 65 * self.keys.len()));
        text.push_str(HEADER);
        for k in &self.keys {
            text.push_str(&hex(&k[..]));
            text.push('\n');
        }
        text
    }

    /// The bytes of the key file: sealed with `password`, or plain when it is `None`.
    fn file_text(&self, password: Option<&str>) -> Zeroizing<String> {
        let plain = self.plain_text();
        match password {
            Some(p) => Zeroizing::new(encryption::encrypt(&plain, p)),
            None => plain,
        }
    }
}

/// Reads at most `MAX_FILE` bytes of `path` into memory that is wiped when dropped.
fn read_text(path: &Path) -> Result<Zeroizing<String>, KeyFileError> {
    let mut file = File::open(path)?;
    if file.metadata()?.len() > MAX_FILE {
        return Err(KeyFileError::Format("the file is too large".into()));
    }
    let mut bytes = Zeroizing::new(Vec::new());
    Read::take(&mut file, MAX_FILE + 1).read_to_end(&mut bytes)?;
    match std::str::from_utf8(&bytes) {
        Ok(s) => Ok(Zeroizing::new(s.to_string())),
        Err(_) => Err(KeyFileError::Format("the file is not text".into())),
    }
}

/// True when the key file at `path` is encrypted.
pub fn is_encrypted(path: &Path) -> Result<bool, KeyFileError> {
    Ok(encryption::is_encrypted(&read_text(path)?))
}

/// Parses a plain key file. Errors name the line, never its content.
fn parse(text: &str) -> Result<Secrets, KeyFileError> {
    let mut secrets = Secrets { keys: Vec::with_capacity(MAX_KEYS) };
    let mut locks = std::collections::HashSet::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let secret = parse_secret(line).ok_or_else(|| KeyFileError::Format(format!("line {} is not a key", n + 1)))?;
        // a repeated key is read once, as the official wallet does
        if locks.insert(info_of(&secret).lock) {
            if secrets.keys.len() == MAX_KEYS {
                return Err(KeyFileError::Format(format!("more than {MAX_KEYS} keys")));
            }
            secrets.keys.push(secret);
        }
    }
    if secrets.keys.is_empty() {
        return Err(KeyFileError::Format("the file holds no key".into()));
    }
    Ok(secrets)
}

/// Reads the key file at `path`. An encrypted file needs `password`; a plain file ignores it. Returns the keys and
/// whether the file on disk was encrypted.
pub fn read(path: &Path, password: Option<&str>) -> Result<(Secrets, bool), KeyFileError> {
    let text = read_text(path)?;
    if encryption::is_encrypted(&text) {
        let password = password.ok_or(KeyFileError::NeedPassword)?;
        let plain = Zeroizing::new(encryption::decrypt(&text, password).map_err(|e| match e {
            encryption::EncryptionError::Password => KeyFileError::WrongPassword,
            encryption::EncryptionError::Format(f) => KeyFileError::Format(f),
        })?);
        Ok((parse(&plain)?, true))
    } else {
        Ok((parse(&text)?, false))
    }
}

/// Reads a file that must be encrypted: a plain file at that path was put there by someone else, or changed.
pub fn read_encrypted(path: &Path, password: &str) -> Result<Secrets, KeyFileError> {
    match read(path, Some(password))? {
        (s, true) => Ok(s),
        (_, false) => Err(KeyFileError::NotEncrypted),
    }
}

/// A warning when others than the user can read or change the file (Unix permission bits; on Windows the access list
/// is set when this program writes the file).
pub fn permission_warning(path: &Path) -> Option<String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(path).ok()?.permissions().mode() & 0o777;
        if mode & 0o077 != 0 {
            return Some(format!("the wallet file can be read or changed by other users (mode {mode:03o})"));
        }
    }
    #[cfg(not(unix))]
    let _ = path;
    None
}

/// Makes the file readable and writable by its owner only (Unix).
pub fn make_private(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// Creates `path` for writing, failing when it exists: readable and writable by the user only.
#[cfg(unix)]
pub fn create_new_private(path: &Path) -> std::io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(path)
}

/// Windows: an explicit, protected DACL (the current user and SYSTEM only, nothing inherited from the folder).
#[cfg(windows)]
pub fn create_new_private(path: &Path) -> std::io::Result<File> {
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::FromRawHandle;
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE, LocalFree};
    use windows_sys::Win32::Security::Authorization::{
        ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows_sys::Win32::Security::{
        GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
    };
    use windows_sys::Win32::Storage::FileSystem::{CREATE_NEW, CreateFileW, FILE_ATTRIBUTE_NORMAL};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    let last = std::io::Error::last_os_error;
    // SAFETY: every pointer handed to the Win32 calls below points to memory owned by this function that outlives the
    // call; buffers are sized as the API reports, and each allocation by the API is released with LocalFree.
    unsafe {
        let mut token: HANDLE = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(last());
        }
        let mut len = 0u32;
        GetTokenInformation(token, TokenUser, null_mut(), 0, &mut len);
        let mut buf = vec![0u64; (len as usize).div_ceil(8).max(1)];
        let ok = GetTokenInformation(token, TokenUser, buf.as_mut_ptr() as _, len, &mut len);
        CloseHandle(token);
        if ok == 0 {
            return Err(last());
        }
        let user = &*(buf.as_ptr() as *const TOKEN_USER);
        let mut sid_w: *mut u16 = null_mut();
        if ConvertSidToStringSidW(user.User.Sid, &mut sid_w) == 0 {
            return Err(last());
        }
        let mut n = 0;
        while *sid_w.add(n) != 0 {
            n += 1;
        }
        let sid = String::from_utf16_lossy(std::slice::from_raw_parts(sid_w, n));
        LocalFree(sid_w as _);

        let sddl: Vec<u16> = format!("D:P(A;;FA;;;{sid})(A;;FA;;;SY)").encode_utf16().chain(Some(0)).collect();
        let mut sd: PSECURITY_DESCRIPTOR = null_mut();
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut sd, null_mut()) == 0
        {
            return Err(last());
        }
        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd,
            bInheritHandle: 0,
        };
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let handle = CreateFileW(wide.as_ptr(), GENERIC_WRITE, 0, &sa, CREATE_NEW, FILE_ATTRIBUTE_NORMAL, null_mut());
        let err = last();
        LocalFree(sd as _);
        if handle == INVALID_HANDLE_VALUE {
            return Err(err);
        }
        Ok(File::from_raw_handle(handle as _))
    }
}

/// Flushes the folder entry of a rename to disk (Unix; Windows has no handle for a folder that can be flushed).
fn sync_dir(dir: &Path) {
    #[cfg(unix)]
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }
    #[cfg(not(unix))]
    let _ = dir;
}

fn temp_path(path: &Path, what: &str) -> PathBuf {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "wallet".into());
    let nonce: u32 = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
    path.with_file_name(format!(".{name}.{what}-{}-{nonce:08x}", std::process::id()))
}

/// Writes `bytes` to a new private file next to `path`, flushes it and renames it over `path`.
pub fn write_private_atomic(path: &Path, bytes: &[u8]) -> Result<(), KeyFileError> {
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let tmp = temp_path(path, "tmp");
    let result = (|| -> std::io::Result<()> {
        let mut f = create_new_private(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)?;
        sync_dir(dir);
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result.map_err(KeyFileError::from)
}

/// Reads the file back and checks that it holds exactly `expected`.
fn verify(path: &Path, password: Option<&str>, expected: &[KeyInfo]) -> Result<(), KeyFileError> {
    let (back, encrypted) = read(path, password)?;
    if encrypted != password.is_some() || back.infos() != expected {
        return Err(KeyFileError::Io("the file read back does not hold the keys that were written".into()));
    }
    Ok(())
}

/// Writes a new key file. Refuses to replace any existing file. The file is read back and checked.
pub fn create(path: &Path, secrets: &Secrets, password: Option<&str>) -> Result<(), KeyFileError> {
    if path.exists() {
        return Err(KeyFileError::Exists);
    }
    let text = secrets.file_text(password);
    let mut f = create_new_private(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::AlreadyExists { KeyFileError::Exists } else { KeyFileError::Io(e.to_string()) }
    })?;
    let written = f.write_all(text.as_bytes()).and_then(|_| f.sync_all());
    drop(f);
    if let Err(e) = written {
        let _ = fs::remove_file(path);
        return Err(e.into());
    }
    sync_dir(path.parent().unwrap_or(Path::new(".")));
    verify(path, password, &secrets.infos())
}

/// The backup that `replace` keeps of the previous file.
pub fn backup_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(".bak");
    path.with_file_name(name)
}

/// Replaces the key file at `path` with `secrets`, sealed with `password`. With `keep_backup`, the previous file is
/// first copied to `<file>.bak` when it is encrypted (a plain file is never copied). The new file is read back and
/// checked.
pub fn replace(path: &Path, secrets: &Secrets, password: Option<&str>, keep_backup: bool) -> Result<(), KeyFileError> {
    if keep_backup && path.exists() {
        let old = read_text(path)?;
        if encryption::is_encrypted(&old) {
            write_private_atomic(&backup_path(path), old.as_bytes())?;
        }
    }
    let text = secrets.file_text(password);
    write_private_atomic(path, text.as_bytes())?;
    verify(path, password, &secrets.infos())
}

/// A lock that keeps a second copy of this program from writing the same wallet file at the same time. The lock file
/// lives in the program's own folder (`locks_dir`), named after a hash of the wallet's full path, so that nothing is
/// left next to the user's wallet files.
pub struct FileLock {
    _file: File,
}

impl FileLock {
    pub fn acquire(wallet: &Path, locks_dir: &Path) -> Result<FileLock, String> {
        crate::config::create_private_dir(locks_dir).map_err(|e| format!("{}: {e}", locks_dir.display()))?;
        let full = fs::canonicalize(wallet).unwrap_or_else(|_| wallet.to_path_buf());
        let tag = blake3::hash(full.to_string_lossy().as_bytes()).to_hex();
        let path = locks_dir.join(format!("{}.lock", &tag[..32]));
        remove_old_lock_file(wallet);
        let mut options = OpenOptions::new();
        options.create(true).truncate(false).write(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let file = options
            .open(&path)
            .map_err(|e| format!("lock file {}: {e}", path.display()))?;
        match file.try_lock() {
            Ok(()) => Ok(FileLock { _file: file }),
            Err(std::fs::TryLockError::WouldBlock) => Err("the wallet is already open in another window".into()),
            Err(std::fs::TryLockError::Error(e)) => Err(format!("lock file {}: {e}", path.display())),
        }
    }
}

/// Early test builds put `<wallet>.lock` next to the wallet file: such a file is removed when it is empty
/// and no other window holds it.
fn remove_old_lock_file(wallet: &Path) {
    let mut name = wallet.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(".lock");
    let old = wallet.with_file_name(name);
    let Ok(meta) = fs::symlink_metadata(&old) else { return };
    if !meta.is_file() || meta.len() != 0 {
        return;
    }
    if let Ok(f) = OpenOptions::new().write(true).open(&old)
        && f.try_lock().is_ok()
    {
        drop(f);
        let _ = fs::remove_file(&old);
    }
}



#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nebgw-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn create_read_and_replace_keep_the_keys() {
        let d = dir("roundtrip");
        let path = d.join("w.wallet");
        let mut s = Secrets::generate();
        create(&path, &s, Some("correct horse battery staple")).unwrap();
        assert!(is_encrypted(&path).unwrap());
        assert_eq!(read(&path, None).err(), Some(KeyFileError::NeedPassword));
        assert_eq!(read(&path, Some("wrong")).err(), Some(KeyFileError::WrongPassword));
        let (back, encrypted) = read(&path, Some("correct horse battery staple")).unwrap();
        assert!(encrypted);
        assert_eq!(back.infos(), s.infos());
        // a second create never replaces the file
        assert_eq!(create(&path, &s, Some("x")).err(), Some(KeyFileError::Exists));
        s.push_generated();
        replace(&path, &s, Some("correct horse battery staple"), true).unwrap();
        assert_eq!(read(&path, Some("correct horse battery staple")).unwrap().0.infos(), s.infos());
        assert_eq!(read(&backup_path(&path), Some("correct horse battery staple")).unwrap().0.len(), 1);
        // a plain file is never copied to a backup, and an expected encrypted file that is plain is refused
        let plain = d.join("plain.wallet");
        create(&plain, &s, None).unwrap();
        assert_eq!(read_encrypted(&plain, "anything").err(), Some(KeyFileError::NotEncrypted));
        replace(&plain, &s, Some("a new strong password"), true).unwrap();
        assert!(!backup_path(&plain).exists());
        assert!(read_encrypted(&plain, "a new strong password").is_ok());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
            assert_eq!(fs::metadata(backup_path(&path)).unwrap().permissions().mode() & 0o777, 0o600);
        }
        // Windows: the DACL holds the user and SYSTEM only, nothing inherited
        #[cfg(windows)]
        for p in [&path, &backup_path(&path)] {
            let out = std::process::Command::new("icacls").arg(p).output().unwrap();
            let text = String::from_utf8_lossy(&out.stdout).to_string();
            let user = std::env::var("USERNAME").unwrap();
            let aces: Vec<&str> = text.lines().filter(|l| l.contains(":(")).collect();
            assert_eq!(aces.len(), 2, "{text}");
            assert!(aces.iter().any(|a| a.contains(&user)), "{text}");
            assert!(aces.iter().any(|a| a.contains("SYSTEM")), "{text}");
            assert!(!text.contains("(I)"), "inherited entries: {text}");
        }
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn the_official_library_reads_our_files() {
        let d = dir("official");
        let path = d.join("w.wallet");
        let s = Secrets::generate();
        create(&path, &s, Some("pw for the test")).unwrap();
        let official = Wallet::load_with_password(&path, "pw for the test").unwrap();
        assert_eq!(official.keys[0].address, s.infos()[0].address);
        let plain = d.join("p.wallet");
        create(&plain, &s, None).unwrap();
        assert_eq!(Wallet::load(&plain).unwrap().keys[0].lock_data, s.infos()[0].lock);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn duplicate_keys_and_bad_lines_are_handled() {
        let k = "11".repeat(32);
        let s = parse(&format!("# c\n{k}\n\n{}\n", k.to_uppercase())).unwrap();
        assert_eq!(s.len(), 1);
        let e = parse("# c\nnot a key\n").err().unwrap();
        assert_eq!(e, KeyFileError::Format("line 2 is not a key".into()));
        assert!(parse("# only a comment\n").is_err());
        let mut s = Secrets::from_secret(parse_secret(&k).unwrap());
        assert!(s.push(parse_secret(&k).unwrap()).is_err());
    }

    #[test]
    fn a_second_lock_on_the_same_wallet_is_refused() {
        let d = dir("lock");
        let path = d.join("w.wallet");
        let locks = d.join("locks");
        fs::write(&path, b"x").unwrap();
        // an empty lock file of the old kind next to the wallet is cleaned up
        fs::write(d.join("w.wallet.lock"), b"").unwrap();
        let first = FileLock::acquire(&path, &locks).unwrap();
        assert!(!d.join("w.wallet.lock").exists());
        assert!(FileLock::acquire(&path, &locks).is_err());
        // the same file reached by another spelling of its path is the same lock
        assert!(FileLock::acquire(&d.join(".").join("w.wallet"), &locks).is_err());
        drop(first);
        assert!(FileLock::acquire(&path, &locks).is_ok());
        assert_eq!(fs::read_dir(&d).unwrap().count(), 2, "only the wallet and the locks folder");
        let _ = fs::remove_dir_all(&d);
    }
}
