//! The state of the wallet and its background tasks.
//!
//! The window never waits for the network or for the password hash (Argon2id with 64 MiB takes about a second):
//! such work runs on a thread of its own and reports back with an `Event`. A password typed into the window is wiped
//! from memory once its task has it, and so is egui's own copy of the text field.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

use eframe::egui;
use zeroize::{Zeroize, Zeroizing};

use crate::config::{Dirs, Network, PUBLIC_NODE, Settings, WalletEntry};
use crate::explorer::{self, HistoryTx, Kind};
use crate::i18n::L;
use crate::journal::{self, Journal, Sent, Shared, State, now};
use crate::keyfile::{self, FileLock, KeyFileError, KeyInfo, Secrets, hex};
use crate::net::{self, Http};
use crate::node::{Coins, Node};
use crate::theme::{self, Palette};
use crate::tx::{self, Preview, Signed};

/// Seconds between two reads of the chain while the wallet is open.
const REFRESH_SECS: f64 = 20.0;
/// Addresses whose history is read from the explorer.
const HISTORY_KEYS: usize = 8;

/// Where the wallet reads the chain and the history.
#[derive(Clone)]
pub struct Conn {
    pub node: Node,
    pub node_label: String,
    pub network: Network,
    pub explorer: Option<(Http, String)>,
}

pub fn build_conn(settings: &Settings) -> Result<Conn, String> {
    let proxy = net::parse_proxy(&settings.proxy)?;
    let remote = Http::new(proxy.as_deref(), false)?;
    let explorer = if settings.explorer_enabled {
        let e = net::parse_endpoint(&settings.explorer_url, false)?;
        if !e.https {
            return Err("the explorer must be reached over https://".into());
        }
        Some((remote.clone(), e.base()))
    } else {
        None
    };
    // Development builds only: a node of the test network on this computer.
    #[cfg(feature = "devtest")]
    if let Ok(url) = std::env::var("NEBGW_TEST_NODE") {
        let e = net::parse_endpoint(&url, false)?;
        return Ok(Conn {
            node: Node::new(Http::new(None, e.reach == net::Reach::Loopback)?, e.base()),
            node_label: format!("TEST NETWORK {}", e.base()),
            network: Network::Testnet,
            explorer: None,
        });
    }
    let e = net::parse_endpoint(PUBLIC_NODE, false)?;
    Ok(Conn { node: Node::new(remote, e.base()), node_label: e.host.clone(), network: Network::Mainnet, explorer })
}

/// What one read of the chain and the explorer found.
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub coins: Coins,
    pub explorer_tip: Option<u32>,
    pub explorer_balance: Option<u64>,
    pub explorer_error: Option<String>,
    pub explorer_txids: BTreeSet<String>,
    /// Txids of the wallet's open payments with an output to a recipient on the chain (from the node).
    pub node_seen: BTreeSet<String>,
    pub history: Vec<HistoryTx>,
    pub history_pages: u32,
    /// The explorer was asked about every address of the wallet (its balance can be compared).
    pub all_addresses: bool,
    /// Blocks read for the sky since the last refresh, oldest first.
    pub stars: Vec<crate::sky::Star>,
}

impl Snapshot {
    /// A warning when the node and the explorer disagree (one of them is behind, or wrong).
    pub fn disagreement(&self) -> Option<(bool, u32, u32)> {
        let et = self.explorer_tip?;
        let nt = self.coins.tip;
        if !self.all_addresses {
            return None;
        }
        if et == nt {
            match self.explorer_balance {
                Some(b) if b != self.coins.total() => Some((true, nt, et)),
                _ => None,
            }
        } else if et.abs_diff(nt) > 3 {
            Some((false, nt, et))
        } else {
            None
        }
    }
}

pub enum Event {
    Opened(PathBuf, Result<(Vec<KeyInfo>, bool), KeyFileError>),
    Created(Result<Created, String>),
    Refreshed(PathBuf, Result<([u8; 32], Snapshot), String>),
    Sent(PathBuf, Result<Signed, SendFailure>),
    Resent(PathBuf, Vec<String>),
    Revealed(PathBuf, Result<Vec<(String, Zeroizing<String>)>, String>),
    KeysChanged(PathBuf, Result<Vec<KeyInfo>, String>),
    PasswordChanged(PathBuf, Result<bool, String>),
    History(PathBuf, u32, Result<(Vec<HistoryTx>, u32), String>),
    /// The height of the chain, for the live bar of the start screen.
    StartTip(Result<u32, String>),
}

pub struct Created {
    pub path: PathBuf,
    pub name: String,
    pub keys: Vec<KeyInfo>,
    /// The secret of the new key for the backup screen; `None` for a restored key (the user has it).
    pub backup_secret: Option<Zeroizing<String>>,
}

pub enum SendFailure {
    /// The payment was not signed (wrong password, a check failed): nothing left the wallet.
    NotSigned(String),
    /// The node refused the signed payment.
    Refused(String),
    /// The payment was signed and handed to the network, but the answer was lost: it may be in the mempool.
    Uncertain(Signed, String),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Overview,
    Send,
    Receive,
    History,
    Contacts,
    Settings,
}

#[derive(Default)]
pub struct SendRow {
    pub address: String,
    pub amount: String,
}

#[derive(Default)]
pub struct SendForm {
    pub rows: Vec<SendRow>,
    pub review: Option<Preview>,
    pub error: Option<String>,
    pub result: Option<Result<Signed, SendFailure>>,
    pub busy: bool,
}

pub struct Session {
    pub path: PathBuf,
    pub name: String,
    pub encrypted: bool,
    pub keys: Vec<KeyInfo>,
    _lock: FileLock,
    pub journal: Shared,
    /// The file holds other keys than when this wallet was last open.
    pub keys_changed: bool,
    pub permission_warning: Option<String>,
    pub notice: Option<String>,
    pub tab: Tab,
    pub chain_id: Option<[u8; 32]>,
    pub snap: Option<Snapshot>,
    pub refreshing: bool,
    pub last_refresh: f64,
    pub error: Option<String>,
    pub send: SendForm,
    pub receive_index: usize,
    pub history: Vec<HistoryTx>,
    pub history_page: u32,
    pub history_pages: u32,
    pub history_loading: bool,
    pub contact_name: String,
    pub contact_address: String,
    pub contact_error: Option<String>,
    pub proxy_edit: String,
    pub explorer_edit: String,
    pub settings_error: Option<String>,
    pub sky: crate::sky::Sky,
}

impl Session {
    /// Spendable coins that no pending payment holds.
    pub fn journal(&self) -> std::sync::MutexGuard<'_, Journal> {
        journal::lock(&self.journal)
    }

    pub fn pool(&self) -> Vec<neb_wallet::OwnedUtxo> {
        let Some(s) = &self.snap else { return Vec::new() };
        let reserved = self.journal().reserved();
        s.coins.utxos.iter().filter(|u| s.coins.spendable(u) && !reserved.contains(&u.outpoint)).cloned().collect()
    }

    pub fn pending_out(&self) -> u64 {
        self.journal().pending().fold(0u64, |a, s| a.saturating_add(s.debit()))
    }
}

pub enum Purpose {
    Send,
    Reveal,
    AddKey,
    ImportKey(Zeroizing<String>),
    ChangePassword,
    Encrypt,
}

pub struct Prompt {
    pub purpose: Purpose,
    pub pw: Zeroizing<String>,
    pub new1: Zeroizing<String>,
    pub new2: Zeroizing<String>,
    pub error: Option<String>,
    pub busy: bool,
}

impl Prompt {
    pub fn new(purpose: Purpose) -> Prompt {
        Prompt { purpose, pw: Zeroizing::default(), new1: Zeroizing::default(), new2: Zeroizing::default(), error: None, busy: false }
    }
}

pub struct SecretsView {
    pub items: Vec<(String, Zeroizing<String>)>,
    /// Wall-clock second at which the view closes.
    pub until: f64,
    pub revealed: bool,
}

/// Seconds since 1970 by the wall clock, which also runs while the computer sleeps.
pub fn wall() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

/// Every text field that can hold a password or a key; their egui state is wiped when the wallet locks.
pub const SECRET_FIELDS: [&str; 8] =
    ["prompt-pw", "prompt-new1", "prompt-new2", "prompt-key", "unlock-pw", "create-pw1", "create-pw2", "create-secret"];

pub fn field_id(name: &str) -> egui::Id {
    egui::Id::unique(name)
}

pub struct CreateForm {
    pub restore: bool,
    pub name: String,
    pub folder: PathBuf,
    pub secret: Zeroizing<String>,
    pub pw1: Zeroizing<String>,
    pub pw2: Zeroizing<String>,
    pub understood: bool,
    pub error: Option<String>,
    pub busy: bool,
}

pub struct UnlockForm {
    pub path: PathBuf,
    pub pw: Zeroizing<String>,
    pub error: Option<String>,
    pub busy: bool,
}

pub struct BackupForm {
    pub secret: Zeroizing<String>,
    pub address: String,
    pub revealed: bool,
}

pub enum Screen {
    /// Placeholder while a screen is being drawn.
    Taken,
    Start,
    Create(CreateForm),
    Unlock(UnlockForm),
    Backup(BackupForm),
    Main,
}

pub struct App {
    pub dirs: Dirs,
    pub settings: Settings,
    pub l: L,
    pub p: Palette,
    pub logo: Option<egui::TextureHandle>,
    tx: Sender<Event>,
    rx: Receiver<Event>,
    pub ctx: egui::Context,
    pub screen: Screen,
    pub session: Option<Session>,
    pub conn: Result<Conn, String>,
    pub prompt: Option<Prompt>,
    pub secrets_view: Option<SecretsView>,
    /// The licence window, when open: the document shown (see `licences`).
    pub licences: Option<usize>,
    pub start_error: Option<String>,
    /// The live bar of the start screen: the last height read, when it was asked for, and whether a read runs.
    pub start_tip: Option<u32>,
    start_tip_at: f64,
    start_tip_busy: bool,
    pub last_input: f64,
    pub theme_applied: Option<crate::config::Theme>,
    /// A secret key the user copied: the clipboard is cleared again (see `clip`).
    pub secret_clip: Option<crate::clip::SecretClip>,
    #[cfg(feature = "demo")]
    pub demo: Option<crate::demo::Demo>,
}

/// Wipes egui's copy of a password field (its text and undo history).
pub fn forget_field(ctx: &egui::Context, id: egui::Id) {
    ctx.data_mut(|d| d.remove::<egui::text_edit::TextEditState>(id));
}

pub fn file_name_for(name: &str) -> String {
    let base: String =
        name.trim().chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).take(40).collect();
    let base = base.trim_matches('-');
    if base.is_empty() { "wallet".into() } else { base.to_lowercase() }
}

fn spawn(ctx: &egui::Context, tx: &Sender<Event>, job: impl FnOnce() -> Event + Send + 'static) {
    let (ctx, tx) = (ctx.clone(), tx.clone());
    std::thread::spawn(move || {
        let ev = job();
        let _ = tx.send(ev);
        ctx.request_repaint();
    });
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> App {
        let dirs = Dirs::detect();
        let settings = Settings::load(&dirs);
        theme::install_fonts(&cc.egui_ctx);
        let p = theme::palette(settings.theme);
        let (tx, rx) = channel();
        let conn = build_conn(&settings);
        let app = App {
            l: L::new(settings.lang),
            p,
            logo: Some(crate::widgets::logo(&cc.egui_ctx)),
            dirs,
            tx,
            rx,
            ctx: cc.egui_ctx.clone(),
            screen: Screen::Start,
            session: None,
            conn,
            prompt: None,
            secrets_view: None,
            licences: None,
            start_error: None,
            start_tip: None,
            start_tip_at: f64::NEG_INFINITY,
            start_tip_busy: false,
            last_input: wall(),
            theme_applied: None,
            secret_clip: None,
            #[cfg(feature = "demo")]
            demo: crate::demo::Demo::from_env(),
            settings,
        };
        // the program always starts with the list of wallets
        app
    }

    pub fn save_settings(&mut self) {
        if let Err(e) = self.settings.save(&self.dirs) {
            self.start_error = Some(format!("settings: {e}"));
        }
    }

    pub fn set_theme(&mut self, theme: crate::config::Theme) {
        self.settings.theme = theme;
        self.p = theme::palette(theme);
        self.save_settings();
    }

    pub fn set_lang(&mut self, lang: crate::config::Lang) {
        self.settings.lang = lang;
        self.l = L::new(lang);
        self.save_settings();
    }

    /// Opens a wallet file: a plain file at once, an encrypted one after its password.
    pub fn open_path(&mut self, path: PathBuf) {
        match keyfile::is_encrypted(&path) {
            Ok(true) => self.screen = Screen::Unlock(UnlockForm { path, pw: Zeroizing::default(), error: None, busy: false }),
            Ok(false) => {
                let tx = self.tx.clone();
                spawn(&self.ctx, &tx, move || {
                    let r = keyfile::read(&path, None).map(|(s, enc)| (s.infos(), enc));
                    Event::Opened(path, r)
                });
            }
            Err(e) => self.start_error = Some(format!("{}: {e}", path.display())),
        }
    }

    pub fn unlock(&mut self, path: PathBuf, mut password: Zeroizing<String>, field: egui::Id) {
        forget_field(&self.ctx, field);
        let pw = std::mem::take(&mut *password);
        let pw = Zeroizing::new(pw);
        spawn(&self.ctx, &self.tx, move || {
            let r = keyfile::read_encrypted(&path, &pw).map(|s| (s.infos(), true));
            Event::Opened(path, r)
        });
    }

    fn start_session(&mut self, path: PathBuf, keys: Vec<KeyInfo>, encrypted: bool) -> Result<(), String> {
        let lock = FileLock::acquire(&path, &self.dirs.locks())?;
        let network = self.conn.as_ref().map(|c| c.network).unwrap_or_default();
        let journal = std::sync::Arc::new(std::sync::Mutex::new(Journal::open(self.dirs.journal(), &keys[0].lock, network)));
        let path_s = path.display().to_string();
        let keys_changed = self.settings.wallet_entry(&path_s).is_some_and(|w| !w.first_address.is_empty() && w.first_address != keys[0].address);
        let permission_warning = keyfile::permission_warning(&path);
        let name = self
            .settings
            .wallet_entry(&path_s)
            .map(|w| w.name.clone())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default());
        let backup_confirmed = self.settings.wallet_entry(&path_s).is_some_and(|w| w.backup_confirmed && w.first_address == keys[0].address);
        self.settings.remember_wallet(WalletEntry {
            path: path_s,
            name: name.clone(),
            first_address: keys[0].address.clone(),
            backup_confirmed,
        });
        self.save_settings();
        self.session = Some(Session {
            path,
            name,
            encrypted,
            keys,
            _lock: lock,
            journal,
            keys_changed,
            permission_warning,
            notice: None,
            tab: Tab::Overview,
            chain_id: None,
            snap: None,
            refreshing: false,
            last_refresh: -1e9,
            error: None,
            send: SendForm { rows: vec![SendRow::default()], ..Default::default() },
            receive_index: 0,
            history: Vec::new(),
            history_page: 1,
            history_pages: 1,
            history_loading: false,
            contact_name: String::new(),
            contact_address: String::new(),
            contact_error: None,
            proxy_edit: self.settings.proxy.clone(),
            explorer_edit: self.settings.explorer_url.clone(),
            settings_error: None,
            sky: crate::sky::Sky::default(),
        });
        self.last_input = wall();
        Ok(())
    }

    pub fn backup_confirmed(&self) -> bool {
        self.session.as_ref().is_some_and(|s| {
            self.settings.wallet_entry(&s.path.display().to_string()).is_some_and(|w| w.backup_confirmed)
        })
    }

    pub fn set_backup_confirmed(&mut self, yes: bool) {
        if let Some(s) = &self.session {
            let path = s.path.clone();
            self.set_backup_confirmed_for(&path, yes);
        }
    }

    pub fn set_backup_confirmed_for(&mut self, path: &Path, yes: bool) {
        let key = path.display().to_string();
        if let Some(w) = self.settings.wallet_entry_mut(&key) {
            w.backup_confirmed = yes;
        }
        self.save_settings();
    }

    /// Locks the wallet: everything but the file name is dropped, the password is needed again.
    /// Copies a secret key to the clipboard on the user's request; it is removed again after 60 s.
    pub fn copy_secret(&mut self, secret: &str) {
        if let Some(old) = self.secret_clip.take() {
            old.clear();
        }
        self.secret_clip = Some(crate::clip::SecretClip::copy(&self.ctx, secret, wall()));
    }

    /// Shows the folder of the open wallet file in the file manager (Windows: with the file selected).
    pub fn show_wallet_folder(&mut self) {
        let Some(s) = &self.session else { return };
        let path = s.path.clone();
        #[cfg(windows)]
        let r = std::process::Command::new("explorer").arg(format!("/select,{}", path.display())).spawn();
        #[cfg(not(windows))]
        let r = std::process::Command::new("xdg-open").arg(path.parent().unwrap_or(std::path::Path::new("."))).spawn();
        if let Err(e) = r
            && let Some(s) = &mut self.session
        {
            s.notice = Some(format!("{}: {e}", path.display()));
        }
    }

    pub fn lock(&mut self) {
        if let Some(c) = self.secret_clip.take() {
            c.clear();
        }
        self.prompt = None;
        self.secrets_view = None;
        for name in SECRET_FIELDS {
            forget_field(&self.ctx, field_id(name));
        }
        if let Some(s) = self.session.take() {
            let _ = s.journal().save();
            if s.encrypted {
                self.screen = Screen::Unlock(UnlockForm { path: s.path, pw: Zeroizing::new(String::with_capacity(256)), error: None, busy: false });
            } else {
                // a plain file needs no password, so locking it means closing it
                self.start_error = Some(self.l.t(
                    "The wallet was closed. Its file is not encrypted and opens without a password: encrypt it in the settings.",
                    "Die Wallet wurde geschlossen. Ihre Datei ist nicht verschlüsselt und öffnet sich ohne Passwort: In den Einstellungen verschlüsseln.",
                ).into());
                self.screen = Screen::Start;
            }
        } else if matches!(self.screen, Screen::Backup(_)) {
            self.screen = Screen::Start;
        }
    }

    /// Closes the wallet and returns to the start screen.
    pub fn close_wallet(&mut self) {
        self.lock();
        self.screen = Screen::Start;
    }

    pub fn create_wallet(&mut self, form: &mut CreateForm, field_ids: &[egui::Id]) {
        for id in field_ids {
            forget_field(&self.ctx, *id);
        }
        let restore = form.restore;
        let secret = if restore {
            match keyfile::parse_secret(&form.secret) {
                Some(s) => Some(s),
                None => {
                    form.error = Some(self.l.t("The secret key is 64 hexadecimal characters (0-9, a-f).", "Der geheime Schlüssel hat 64 Hex-Zeichen (0-9, a-f).").into());
                    return;
                }
            }
        } else {
            None
        };
        form.secret.zeroize();
        let folder = form.folder.clone();
        if let Err(e) = crate::config::create_private_dir(&folder) {
            form.error = Some(format!("{}: {e}", folder.display()));
            return;
        }
        let base = file_name_for(&form.name);
        let mut path = folder.join(format!("{base}.wallet"));
        let mut n = 2;
        while path.exists() {
            path = folder.join(format!("{base}-{n}.wallet"));
            n += 1;
        }
        let name = form.name.trim().to_string();
        let pw = Zeroizing::new(std::mem::take(&mut *form.pw1));
        form.pw2.zeroize();
        form.busy = true;
        spawn(&self.ctx, &self.tx, move || {
            let secrets = match secret {
                Some(s) => Secrets::from_secret(s),
                None => Secrets::generate(),
            };
            let r = keyfile::create(&path, &secrets, Some(&pw)).map_err(|e| e.to_string()).map(|_| Created {
                path,
                name,
                keys: secrets.infos(),
                backup_secret: if restore { None } else { secrets.secret_hex(0) },
            });
            Event::Created(r)
        });
    }

    pub fn refresh(&mut self, force: bool) {
        let t = self.ctx.input(|i| i.time);
        let Ok(conn) = self.conn.clone() else { return };
        let Some(s) = &mut self.session else { return };
        if s.refreshing || (!force && t - s.last_refresh < REFRESH_SECS) {
            return;
        }
        s.refreshing = true;
        s.last_refresh = t;
        let keys = s.keys.clone();
        let path = s.path.clone();
        let open = s.journal().open_txids(now());
        // for the sky: the blocks it has not read yet, and what of them is this wallet's
        let have = s.sky.newest();
        let locks: BTreeSet<[u8; 32]> = keys.iter().flat_map(|k| [k.lock, k.multisig_lock]).collect();
        let mut own: BTreeSet<[u8; 32]> = s.journal().txids().filter_map(crate::node::hex32).collect();
        own.extend(s.history.iter().filter(|t| t.kind == explorer::Kind::Out).filter_map(|t| crate::node::hex32(&t.txid)));
        spawn(&self.ctx, &self.tx, move || {
            let r = (|| {
                let chain = conn.node.check_network(conn.network.genesis())?;
                let coins = conn.node.coins(&keys)?;
                let first = coins.tip.saturating_sub(crate::sky::KEEP - 1);
                let mut stars = Vec::new();
                for h in have.map_or(first, |h| (h + 1).max(first))..=coins.tip {
                    // a block that cannot be read is tried again at the next refresh
                    let Ok(block) = conn.node.block(h) else { break };
                    stars.push(crate::sky::Star::from_block(h, &block, &locks, &own));
                }
                // evidence for open payments: an output of each to its first recipient on the chain
                let mut node_seen = BTreeSet::new();
                for sent in &open {
                    let (Some(txid), Some((addr, _))) = (crate::node::hex32(&sent.txid), sent.recipients.first()) else { continue };
                    if let Ok(lock) = neb_wallet::wallet::recipient_lock(addr)
                        && conn.node.has_output_of(lock, &txid)?
                    {
                        node_seen.insert(sent.txid.clone());
                    }
                }
                let mut snap = Snapshot {
                    coins,
                    explorer_tip: None,
                    explorer_balance: None,
                    explorer_error: None,
                    explorer_txids: BTreeSet::new(),
                    node_seen,
                    history: Vec::new(),
                    history_pages: 1,
                    all_addresses: keys.len() <= HISTORY_KEYS,
                    stars,
                };
                if let Some((http, base)) = &conn.explorer {
                    match history_page(http, base, &keys, 1) {
                        Ok((txs, pages, balance)) => {
                            snap.explorer_txids = txs.iter().map(|t| t.txid.clone()).collect();
                            snap.history = txs;
                            snap.history_pages = pages;
                            snap.explorer_balance = Some(balance);
                            snap.explorer_tip = explorer::tip(http, base).ok();
                        }
                        Err(e) => snap.explorer_error = Some(e),
                    }
                }
                Ok((chain, snap))
            })();
            Event::Refreshed(path, r)
        });
    }

    /// Reads the height of the chain every 30 s while the start screen shows (one small request).
    pub fn poll_start_tip(&mut self) {
        let t = self.ctx.input(|i| i.time);
        self.ctx.request_repaint_after(std::time::Duration::from_secs(30));
        let Ok(conn) = self.conn.clone() else { return };
        if self.start_tip_busy || t - self.start_tip_at < 30.0 {
            return;
        }
        self.start_tip_busy = true;
        self.start_tip_at = t;
        spawn(&self.ctx, &self.tx, move || Event::StartTip(conn.node.tip()));
    }

    pub fn load_history(&mut self, page: u32) {
        let Ok(conn) = self.conn.clone() else { return };
        let Some((http, base)) = conn.explorer else { return };
        let Some(s) = &mut self.session else { return };
        if s.history_loading {
            return;
        }
        s.history_loading = true;
        let keys = s.keys.clone();
        let path = s.path.clone();
        spawn(&self.ctx, &self.tx, move || {
            let r = history_page(&http, &base, &keys, page).map(|(t, p, _)| (t, p));
            Event::History(path, page, r)
        });
    }

    /// Signs the reviewed payment with the password and hands it to the node.
    pub fn sign_and_send(&mut self, password: Zeroizing<String>) {
        let Ok(conn) = self.conn.clone() else { return };
        let Some(s) = &mut self.session else { return };
        let (Some(preview), Some(chain)) = (s.send.review.clone(), s.chain_id) else { return };
        s.send.busy = true;
        let (path, keys, encrypted, journal) = (s.path.clone(), s.keys.clone(), s.encrypted, s.journal.clone());
        spawn(&self.ctx, &self.tx, move || {
            let pw = password;
            let secrets = if encrypted { keyfile::read_encrypted(&path, &pw) } else { keyfile::read(&path, None).map(|(s, _)| s) };
            let signed = secrets.map_err(|e| e.to_string()).and_then(|secrets| tx::sign(&preview, &secrets, &path, &chain, &keys));
            drop(pw);
            let signed = match signed {
                Err(e) => return Event::Sent(path, Err(SendFailure::NotSigned(e))),
                Ok(s) => s,
            };
            // written down before it leaves: whatever happens next, its coins stay reserved and it is sent again
            let txid_hex = hex(&signed.txid);
            {
                let mut j = journal::lock(&journal);
                j.add(sent_entry(&signed));
                if let Err(e) = j.save() {
                    j.remove(&txid_hex);
                    return Event::Sent(path, Err(SendFailure::NotSigned(e)));
                }
            }
            let r = match conn.node.send(&signed.hex) {
                Ok(txid) if txid == signed.txid => Ok(signed),
                Ok(other) => Err(SendFailure::Uncertain(
                    signed,
                    format!("the node reported another txid ({}…): check the payment on the explorer", &hex(&other)[..16]),
                )),
                // a JSON-RPC error is a refusal by the node; anything else may have reached it
                Err(e) if e.contains("(code ") => {
                    let mut j = journal::lock(&journal);
                    j.remove(&txid_hex);
                    let _ = j.save();
                    Err(SendFailure::Refused(e))
                }
                Err(e) => Err(SendFailure::Uncertain(signed, e)),
            };
            Event::Sent(path, r)
        });
    }

    fn resend_due(&mut self) {
        let Ok(conn) = self.conn.clone() else { return };
        let Some(s) = &self.session else { return };
        let due = s.journal().due_for_resend(now());
        if due.is_empty() {
            return;
        }
        let path = s.path.clone();
        spawn(&self.ctx, &self.tx, move || {
            let mut done = Vec::new();
            for (txid, hex) in due {
                // "already in the mempool" and "already spent" both mean the network has it or has decided
                let _ = conn.node.send(&hex);
                done.push(txid);
            }
            Event::Resent(path, done)
        });
    }

    /// A task that needs the password of the open wallet.
    pub fn run_with_password(&mut self, field_ids: &[egui::Id]) {
        for id in field_ids {
            forget_field(&self.ctx, *id);
        }
        let Some(prompt) = &mut self.prompt else { return };
        let Some(s) = &self.session else { return };
        let path = s.path.clone();
        let encrypted = s.encrypted;
        let pw = Zeroizing::new(std::mem::take(&mut *prompt.pw));
        prompt.busy = true;
        prompt.error = None;
        match &mut prompt.purpose {
            Purpose::Send => {
                self.prompt = None;
                self.sign_and_send(pw);
            }
            Purpose::Reveal => spawn(&self.ctx, &self.tx, move || {
                let secrets = if encrypted { keyfile::read_encrypted(&path, &pw) } else { keyfile::read(&path, None).map(|(s, _)| s) };
                let r = secrets.map_err(|e| e.to_string()).map(|s| {
                    s.infos().into_iter().enumerate().filter_map(|(i, k)| s.secret_hex(i).map(|h| (k.address, h))).collect()
                });
                Event::Revealed(path, r)
            }),
            Purpose::AddKey | Purpose::ImportKey(_) => {
                let import = match &mut prompt.purpose {
                    Purpose::ImportKey(text) => {
                        let parsed = keyfile::parse_secret(text);
                        text.zeroize();
                        match parsed {
                            Some(k) => Some(k),
                            None => {
                                prompt.busy = false;
                                prompt.error = Some(self.l.t("The key is 64 hexadecimal characters.", "Der Schlüssel hat 64 Hex-Zeichen.").into());
                                return;
                            }
                        }
                    }
                    _ => None,
                };
                if !encrypted {
                    prompt.busy = false;
                    prompt.error = Some(self.l.t("Encrypt the wallet file first.", "Erst die Wallet-Datei verschlüsseln.").into());
                    return;
                }
                spawn(&self.ctx, &self.tx, move || {
                    let r = (|| {
                        let mut secrets = keyfile::read_encrypted(&path, &pw).map_err(|e| e.to_string())?;
                        match import {
                            Some(k) => {
                                secrets.push(k)?;
                            }
                            None => {
                                if secrets.len() >= keyfile::MAX_KEYS {
                                    return Err(format!("a wallet holds at most {} keys", keyfile::MAX_KEYS));
                                }
                                secrets.push_generated();
                            }
                        }
                        keyfile::replace(&path, &secrets, Some(&pw), true).map_err(|e| e.to_string())?;
                        Ok(secrets.infos())
                    })();
                    Event::KeysChanged(path, r)
                });
            }
            Purpose::ChangePassword | Purpose::Encrypt => {
                let new = Zeroizing::new(std::mem::take(&mut *prompt.new1));
                prompt.new2.zeroize();
                spawn(&self.ctx, &self.tx, move || {
                    let r = (|| {
                        let secrets = if encrypted {
                            keyfile::read_encrypted(&path, &pw).map_err(|e| e.to_string())?
                        } else {
                            match keyfile::read(&path, None).map_err(|e| e.to_string())? {
                                (s, false) => s,
                                (_, true) => return Err("the file is encrypted already: open it again".to_string()),
                            }
                        };
                        keyfile::replace(&path, &secrets, Some(&new), false).map_err(|e| e.to_string())?;
                        // a backup sealed with the old password would keep the old password working
                        let bak = keyfile::backup_path(&path);
                        if bak.exists() {
                            std::fs::remove_file(&bak).map_err(|e| format!("{}: {e}", bak.display()))?;
                        }
                        Ok(true)
                    })();
                    Event::PasswordChanged(path, r)
                });
            }
        }
    }

    fn session_for(&mut self, path: &Path) -> Option<&mut Session> {
        self.session.as_mut().filter(|s| s.path == path)
    }

    /// Handles the results of background tasks.
    pub fn poll_events(&mut self) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                Event::Opened(path, r) => match r {
                    Ok((keys, encrypted)) => {
                        if keys.is_empty() {
                            continue;
                        }
                        match self.start_session(path.clone(), keys, encrypted) {
                            Ok(()) => {
                                self.screen = Screen::Main;
                                self.refresh(true);
                            }
                            Err(e) => {
                                if let Screen::Unlock(f) = &mut self.screen {
                                    f.busy = false;
                                    f.error = Some(e);
                                } else {
                                    self.start_error = Some(e);
                                }
                            }
                        }
                    }
                    Err(e) => {
                        if let Screen::Unlock(f) = &mut self.screen
                            && f.path == path
                        {
                            f.busy = false;
                            f.error = Some(match e {
                                KeyFileError::WrongPassword => self.l.t("Wrong password, or the file was modified.", "Falsches Passwort, oder die Datei wurde verändert.").into(),
                                other => other.to_string(),
                            });
                        } else {
                            self.start_error = Some(format!("{}: {e}", path.display()));
                        }
                    }
                },
                Event::Created(r) => match r {
                    Ok(c) => {
                        let restored = c.backup_secret.is_none();
                        let first_address = c.keys[0].address.clone();
                        let path_s = c.path.display().to_string();
                        self.settings.remember_wallet(WalletEntry {
                            path: path_s,
                            name: c.name.clone(),
                            first_address: c.keys[0].address.clone(),
                            backup_confirmed: restored,
                        });
                        self.save_settings();
                        match self.start_session(c.path, c.keys, true) {
                            Ok(()) => {
                                self.refresh(true);
                                self.screen = match c.backup_secret {
                                    Some(secret) => Screen::Backup(BackupForm {
                                        secret,
                                        address: first_address,
                                        revealed: false,
                                    }),
                                    None => Screen::Main,
                                };
                            }
                            Err(e) => {
                                self.start_error = Some(e);
                                self.screen = Screen::Start;
                            }
                        }
                    }
                    Err(e) => {
                        if let Screen::Create(f) = &mut self.screen {
                            f.busy = false;
                            f.error = Some(e);
                        }
                    }
                },
                Event::Refreshed(path, r) => {
                    let t = self.ctx.input(|i| i.time);
                    let Some(s) = self.session_for(&path) else { continue };
                    s.refreshing = false;
                    match r {
                        Ok((chain, mut snap)) => {
                            s.sky.add(std::mem::take(&mut snap.stars), snap.coins.tip, t);
                            s.chain_id = Some(chain);
                            s.error = None;
                            if s.history_page <= 1 {
                                s.history = snap.history.clone();
                                s.history_pages = snap.history_pages;
                            }
                            let saved = {
                                let mut j = s.journal();
                                if j.update(&snap.coins, &snap.node_seen, &snap.explorer_txids) { j.save() } else { Ok(()) }
                            };
                            if let Err(e) = saved {
                                s.notice = Some(e);
                            }
                            s.snap = Some(snap);
                            self.resend_due();
                        }
                        Err(e) => s.error = Some(e),
                    }
                }
                Event::StartTip(r) => {
                    self.start_tip_busy = false;
                    if let Ok(tip) = r {
                        self.start_tip = Some(tip);
                    }
                }
                Event::History(path, page, r) => {
                    let Some(s) = self.session_for(&path) else { continue };
                    s.history_loading = false;
                    match r {
                        Ok((txs, pages)) => {
                            let known: BTreeSet<String> = s.history.iter().map(|t| t.txid.clone()).collect();
                            s.history.extend(txs.into_iter().filter(|t| !known.contains(&t.txid)));
                            s.history_page = page;
                            s.history_pages = pages;
                        }
                        Err(e) => s.error = Some(e),
                    }
                }
                Event::Sent(path, r) => {
                    let Some(s) = self.session_for(&path) else { continue };
                    s.send.busy = false;
                    // the journal already holds the payment (written before it was sent)
                    if matches!(r, Ok(_) | Err(SendFailure::Uncertain(..))) {
                        s.send.review = None;
                        s.send.rows = vec![SendRow::default()];
                    }
                    s.send.result = Some(r);
                    self.refresh(true);
                }
                Event::Resent(path, txids) => {
                    let Some(s) = self.session_for(&path) else { continue };
                    let t = now();
                    let mut j = s.journal();
                    for id in txids {
                        j.mark_sent(&id, t);
                    }
                    let _ = j.save();
                }
                Event::Revealed(path, r) => match r {
                    Ok(items) if self.session.as_ref().is_some_and(|s| s.path == path) => {
                        self.prompt = None;
                        self.secrets_view = Some(SecretsView {
                            items,
                            until: wall() + 90.0,
                            revealed: false,
                        });
                    }
                    Ok(_) => {}
                    Err(e) => {
                        if let Some(p) = &mut self.prompt {
                            p.busy = false;
                            p.error = Some(e);
                        }
                    }
                },
                Event::KeysChanged(path, r) => match r {
                    Ok(keys) => {
                        // a new key is not in any earlier backup
                        self.set_backup_confirmed_for(&path, false);
                        let first = keys[0].address.clone();
                        if let Some(w) = self.settings.wallet_entry_mut(&path.display().to_string()) {
                            w.first_address = first;
                        }
                        if let Some(s) = self.session_for(&path) {
                            s.keys = keys;
                            s.receive_index = s.keys.len() - 1;
                            s.tab = Tab::Receive;
                            self.prompt = None;
                        }
                        self.refresh(true);
                    }
                    Err(e) => {
                        if let Some(p) = &mut self.prompt {
                            p.busy = false;
                            p.error = Some(e);
                        }
                    }
                },
                Event::PasswordChanged(path, r) => match r {
                    Ok(_) => {
                        let l = self.l;
                        if let Some(s) = self.session_for(&path) {
                            if !s.encrypted {
                                s.notice = Some(l.t(
                                    "The file is encrypted now. Copies made before, and traces of the old plain file on the disk, still hold the keys in clear: for full safety move the coins to a new address of this wallet.",
                                    "Die Datei ist jetzt verschlüsselt. Frühere Kopien und Reste der alten Klartextdatei auf der Platte enthalten die Schlüssel noch offen: Für volle Sicherheit die Coins an eine neue Adresse dieser Wallet senden.",
                                ).into());
                            }
                            s.encrypted = true;
                            s.settings_error = None;
                            self.prompt = None;
                        }
                    }
                    Err(e) => {
                        if let Some(p) = &mut self.prompt {
                            p.busy = false;
                            p.error = Some(e);
                        }
                    }
                },
            }
        }
    }

    /// Locks the wallet after the chosen minutes without input, and keeps the chain fresh.
    pub fn tick(&mut self) {
        // the wall clock runs while the window is hidden and while the computer sleeps; the idle time is checked
        // before this frame's input counts, so that coming back after a long time locks first
        let t = wall();
        let open = self.session.is_some() || matches!(self.screen, Screen::Backup(_));
        let minutes = self.settings.auto_lock_minutes;
        if open && minutes > 0 && t - self.last_input > f64::from(minutes) * 60.0 {
            self.lock();
        }
        let active = self.ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Key { .. } | egui::Event::Text(_) | egui::Event::PointerButton { .. } | egui::Event::MouseWheel { .. })) || i.pointer.is_moving());
        if active {
            self.last_input = t;
        }
        if let Some(v) = &self.secrets_view
            && t > v.until
        {
            self.secrets_view = None;
        }
        if self.secret_clip.as_ref().is_some_and(|c| t > c.until)
            && let Some(c) = self.secret_clip.take()
        {
            c.clear();
        }
        if self.session.is_some() {
            self.refresh(false);
        }
        self.ctx.request_repaint_after(std::time::Duration::from_secs(1));
    }

    pub fn apply_connection_settings(&mut self) {
        self.conn = build_conn(&self.settings);
        if let Some(s) = &mut self.session {
            s.snap = None;
            s.chain_id = None;
            s.history.clear();
            s.history_page = 1;
        }
        self.refresh(true);
    }
}

/// Page `page` of the history of the first `HISTORY_KEYS` addresses, merged by txid, newest first. Returns the
/// transactions, the largest page count and the explorer's balance of those addresses.
fn history_page(http: &Http, base: &str, keys: &[KeyInfo], page: u32) -> Result<(Vec<HistoryTx>, u32, u64), String> {
    let mut merged: Vec<HistoryTx> = Vec::new();
    let mut pages = 1;
    let mut balance = 0u64;
    for k in keys.iter().take(HISTORY_KEYS) {
        let h = explorer::address_page(http, base, &k.address, page)?;
        pages = pages.max(h.pages);
        balance = balance.saturating_add(h.balance);
        for t in h.txs {
            match merged.iter_mut().find(|m| m.txid == t.txid) {
                Some(m) => {
                    m.delta += t.delta;
                    if t.kind == Kind::Out || m.kind == Kind::Out {
                        m.kind = if m.delta < 0 { Kind::Out } else { Kind::SelfPay };
                    }
                }
                None => merged.push(t),
            }
        }
    }
    merged.sort_by(|a, b| b.height.cmp(&a.height).then(b.time.cmp(&a.time)));
    Ok((merged, pages, balance))
}

/// The journal entry of a signed payment, written before it is sent.
fn sent_entry(signed: &Signed) -> Sent {
    let p = &signed.preview;
    let t = now();
    Sent {
        txid: hex(&signed.txid),
        hex: signed.hex.clone(),
        time: t,
        inputs: p.inputs.iter().map(|u| (hex(&u.outpoint.txid), u.outpoint.index)).collect(),
        recipients: p.recipients.iter().map(|r| (r.address.clone(), r.amount)).collect(),
        fee: p.fee,
        change: p.change,
        change_index: (p.change > 0).then_some(p.recipients.len() as u32),
        state: State::Pending,
        last_send: t,
        confirmed_tip: None,
        gone_reads: 0,
    }
}
