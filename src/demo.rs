//! Screenshots of the screens for the layout check. Only with the feature `demo`, never in a release.
//!
//! `NEBGW_SHOT=file.png` saves the window after `NEBGW_SHOT_WAIT` seconds (default 5) and quits.
//! `NEBGW_DEMO_WALLET` + `NEBGW_DEMO_PASSWORD_FILE` open a wallet; `NEBGW_DEMO_TAB` picks what is shown: start,
//! create, unlock, backup, overview, send, review, prompt, receive, history, contacts, settings, secrets.
//! `NEBGW_DEMO_THEME=light` and `NEBGW_DEMO_LANG=de|en` change the look. `NEBGW_DEMO_TO` and `NEBGW_DEMO_AMOUNT` fill the
//! send form. `NEBGW_DEMO_SAMPLE=1` adds made-up history rows and marks two stars as this wallet's. `NEBGW_DEMO_LICENCES=0|1|2` opens the licence window on that document.

use std::path::PathBuf;

use eframe::egui;
use zeroize::Zeroizing;

use crate::app::{App, BackupForm, Prompt, Purpose, Screen, SendRow, Tab};

/// A made-up key for the screenshots of the backup screens (never used for coins).
const DEMO_SECRET: &str = "9f1c4be27a0d55e3c8b16f4290aa7d3e5b61c0f8e2d47a9b3c51e6f0d8a2b47c";

/// The address of a made-up key whose 32 bytes are all `byte`.
fn demo_address(byte: u8) -> String {
    crate::keyfile::Secrets::from_secret(Zeroizing::new([byte; 32])).infos()[0].address.clone()
}

pub struct Demo {
    /// `NEBGW_DEMO_CLICK=x,y`: a real left click at that point (logical pixels) after 2 s.
    click: Option<(f32, f32)>,
    click_step: u8,
    shot: Option<PathBuf>,
    wait: f64,
    what: String,
    opened: bool,
    staged: bool,
    asked: bool,
    /// `NEBGW_DEMO_FPS=1`: frames per second on stderr every 5 s (for measuring).
    frames: u32,
    frames_at: f64,
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|s| !s.is_empty())
}

impl Demo {
    pub fn from_env() -> Option<Demo> {
        let shot = env("NEBGW_SHOT").map(PathBuf::from);
        let what = env("NEBGW_DEMO_TAB").unwrap_or_else(|| "start".into());
        let click = env("NEBGW_DEMO_CLICK").and_then(|s| {
            let (x, y) = s.split_once(',')?;
            Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
        });
        (shot.is_some() || env("NEBGW_DEMO_TAB").is_some()).then(|| Demo {
            click,
            click_step: 0,
            shot,
            wait: env("NEBGW_SHOT_WAIT").and_then(|s| s.parse().ok()).unwrap_or(5.0),
            what,
            opened: false,
            staged: false,
            asked: false,
            frames: 0,
            frames_at: 0.0,
        })
    }
}

impl App {
    pub fn demo_frame(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.demo.take() else { return };
        let t = ctx.input(|i| i.time);
        if env("NEBGW_DEMO_FPS").is_some() {
            d.frames += 1;
            if t - d.frames_at >= 5.0 {
                let (focused, minimized, occluded) = ctx.input(|i| (i.viewport().focused, i.viewport().minimized, i.viewport().occluded));
                let tab = self.session.as_ref().map(|s| format!("{:?}", s.tab));
                eprintln!("fps {:.1} focused {focused:?} minimized {minimized:?} occluded {occluded:?} tab {tab:?} stars {}", f64::from(d.frames) / (t - d.frames_at), self.session.as_ref().map_or(0, |s| s.sky.stars.len()));
                d.frames = 0;
                d.frames_at = t;
            }
        }
        if !d.opened {
            d.opened = true;
            if let Some(theme) = env("NEBGW_DEMO_THEME") {
                self.set_theme(if theme == "light" { crate::config::Theme::Light } else { crate::config::Theme::Dark });
            }
            match env("NEBGW_DEMO_LANG").as_deref() {
                Some("de") => self.set_lang(crate::config::Lang::De),
                Some("en") => self.set_lang(crate::config::Lang::En),
                _ => {}
            }
            self.licences = env("NEBGW_DEMO_LICENCES").and_then(|s| s.parse().ok()).filter(|i| *i < 3);
            let wallet = env("NEBGW_DEMO_WALLET").map(PathBuf::from);
            match d.what.as_str() {
                "start" => self.screen = Screen::Start,
                "create" | "restore" => {
                    self.screen = Screen::Start;
                }
                "backup" => {
                    self.screen = Screen::Backup(BackupForm {
                        secret: Zeroizing::new(DEMO_SECRET.into()),
                        address: crate::keyfile::parse_secret(DEMO_SECRET)
                            .map(|k| crate::keyfile::Secrets::from_secret(k).infos()[0].address.clone())
                            .unwrap_or_default(),
                        revealed: true,
                    })
                }
                "unlock" => {
                    if let Some(w) = wallet {
                        self.open_path(w);
                    }
                }
                _ => {
                    if let (Some(w), Some(pwf)) = (wallet, env("NEBGW_DEMO_PASSWORD_FILE")) {
                        let pw = std::fs::read_to_string(pwf).unwrap_or_default().trim().to_string();
                        self.unlock(w, Zeroizing::new(pw), egui::Id::unique("demo"));
                    }
                }
            }
        }
        if !d.staged {
            match d.what.as_str() {
                "restore" => {
                    if let Screen::Start = self.screen {
                        let mut f = crate::ui_start::new_form(self, true);
                        f.secret = Zeroizing::new(DEMO_SECRET.into());
                        f.pw1 = Zeroizing::new("correct horse battery".into());
                        f.pw2 = Zeroizing::new("correct horse battery".into());
                        f.understood = true;
                        self.screen = Screen::Create(f);
                        d.staged = true;
                    }
                }
                "create" => {
                    if let Screen::Start = self.screen {
                        let mut f = crate::ui_start::new_form(self, false);
                        f.pw1 = Zeroizing::new("correct horse battery".into());
                        f.pw2 = Zeroizing::new("correct horse battery".into());
                        f.understood = true;
                        self.screen = Screen::Create(f);
                        d.staged = true;
                    }
                }
                "start" | "unlock" | "backup" => d.staged = true,
                what => {
                    if let Some(s) = &mut self.session
                        && s.snap.is_some()
                    {
                        s.tab = match what {
                            "send" | "review" | "prompt" | "sendnow" => Tab::Send,
                            "receive" => Tab::Receive,
                            "history" => Tab::History,
                            "contacts" => Tab::Contacts,
                            "settings" => Tab::Settings,
                            _ => Tab::Overview,
                        };
                        // NEBGW_DEMO_SAMPLE=1: made-up history rows and sky marks, to look at the layout with data
                        if env("NEBGW_DEMO_SAMPLE").is_some() {
                            use crate::explorer::{HistoryTx, Kind};
                            let tip = s.snap.as_ref().map_or(0, |sn| sn.coins.tip);
                            let day = 86_400;
                            let t = crate::journal::now();
                            let sample = [(Kind::In, 5, 1_900_000_000i64, 600), (Kind::Out, 56, -320_000_000, 3_000), (Kind::Mined, 73, 1_900_000_000, day), (Kind::In, 166, 2_000_000_000, day + 4_000), (Kind::Out, 228, -500_000_000, 2 * day), (Kind::In, 257, 25_000_000_000, 2 * day + 900)];
                            s.history = sample
                                .iter()
                                .enumerate()
                                .map(|(i, (kind, back, delta, ago))| HistoryTx { txid: format!("{:064x}", 0x5a5a_0000 + i), height: tip.saturating_sub(*back), time: t - ago, delta: *delta, kind: kind.clone() })
                                .collect();
                            if let Some(st) = s.sky.stars.get_mut(2) {
                                st.sent = true;
                                st.txs = st.txs.max(1);
                            }
                            if let Some(st) = s.sky.stars.get_mut(5) {
                                st.received = true;
                                st.txs = st.txs.max(2);
                            }
                        }
                        if matches!(what, "send" | "review" | "prompt" | "sendnow") {
                            s.send.rows = vec![SendRow {
                                address: env("NEBGW_DEMO_TO").unwrap_or_default(),
                                amount: env("NEBGW_DEMO_AMOUNT").unwrap_or_else(|| "1.25".into()),
                            }];
                            if what != "send" {
                                let pool = s.pool();
                                if let Ok(r) = crate::ui_main::recipients(&s.send.rows, self.l)
                                    && let Ok(p) = crate::tx::preview(&pool, r, &s.keys[0])
                                {
                                    s.send.review = Some(p);
                                }
                            }
                        }
                        if what == "contacts" && self.settings.contacts.is_empty() {
                            for (name, byte) in [("Mining rig", 0x11), ("Savings", 0x22)] {
                                self.settings.contacts.push(crate::config::Contact { name: name.into(), address: demo_address(byte) });
                            }
                        }
                        if what == "prompt" {
                            self.prompt = Some(Prompt::new(Purpose::Send));
                        }
                        // the real path of the window: review, password, sign, send
                        if what == "sendnow" && s.send.review.is_some() {
                            let pw = std::fs::read_to_string(env("NEBGW_DEMO_PASSWORD_FILE").unwrap_or_default()).unwrap_or_default();
                            self.sign_and_send(Zeroizing::new(pw.trim().to_string()));
                        }
                        if what == "secrets" {
                            self.prompt = Some(Prompt::new(Purpose::Reveal));
                        }
                        d.staged = true;
                    }
                }
            }
        }
        if let Some(path) = &d.shot {
            if d.staged && !d.asked && t > d.wait {
                let (path, c) = (path.clone(), ctx.clone());
                ctx.request_screenshot(move |img| {
                    let [w, h] = img.size;
                    let bytes: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
                    if let Some(buf) = image::RgbaImage::from_raw(w as u32, h as u32, bytes) {
                        let _ = buf.save(&path);
                    }
                    c.send_viewport_cmd(egui::ViewportCommand::Close);
                    c.request_repaint();
                });
                d.asked = true;
            }
            if t > d.wait + 30.0 {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
        self.demo = Some(d);
    }
}

impl App {
    /// Feeds the demo click into egui's input: move, press, release, one step per frame.
    pub fn demo_input(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        let Some(d) = &mut self.demo else { return };
        let Some((x, y)) = d.click else { return };
        if ctx.input(|i| i.time) < 2.0 || d.click_step > 3 {
            return;
        }
        let pos = egui::pos2(x, y);
        let ev = match d.click_step {
            0 => egui::Event::PointerMoved(pos),
            1 => egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() },
            2 => egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() },
            _ => egui::Event::PointerMoved(egui::pos2(x + 200.0, y + 200.0)),
        };
        raw.events.push(ev);
        d.click_step += 1;
        ctx.request_repaint();
    }
}
