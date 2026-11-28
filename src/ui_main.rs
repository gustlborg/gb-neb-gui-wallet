//! The open wallet: header, status line, the six tabs and the dialogs that ask for the password.

use eframe::egui::{self, Align, Color32, FontId, Frame, Layout, Margin, RichText, Sense, Stroke, Ui, vec2};
use zeroize::Zeroize;

use crate::app::{App, Prompt, Purpose, SendFailure, SendRow, Session, Tab, field_id, wall};
use crate::config::{Contact, Lang, Theme};
use crate::explorer::{self, Kind};
use crate::i18n::{L, parse_amount};
use crate::journal::{State, now};
use crate::theme::{Palette, display, mono_medium};
use crate::tx::{self, MAX_RECIPIENTS, MIN_OUTPUT, Recipient};
use crate::ui_start::{password_problem, password_score, strength_label};
use crate::widgets::{self as w, card};

/// Things a tab asks for that need the whole `App`; done after the frame is laid out.
enum Act {
    Refresh,
    Lock,
    Close,
    Prompt(Purpose),
    LoadHistory(u32),
    SaveSettings,
    ApplyConnection,
    Theme(Theme),
    Lang(Lang),
    SaveCopy,
    OpenUrl(String),
    BackupDone,
    FixPermissions,
    DismissNotice,
    ShowFolder,
    DismissBackup,
}

/// The explorer the connection uses (none when it is switched off, or on the test network).
fn explorer_base(conn: &Result<crate::app::Conn, String>) -> Option<String> {
    conn.as_ref().ok().and_then(|c| c.explorer.as_ref()).map(|(_, base)| base.clone())
}

/// Checks the rows of the send form and turns them into recipients.
pub fn recipients(rows: &[SendRow], l: L) -> Result<Vec<Recipient>, String> {
    let mut out = Vec::new();
    for (i, r) in rows.iter().enumerate() {
        let n = i + 1;
        let address = r.address.trim().to_string();
        let lock = neb_wallet::wallet::recipient_lock(&address)
            .map_err(|_| format!("{} {n}: {}", l.t("Recipient", "Empfänger"), l.t("not a valid NEB address (neb1…)", "keine gültige NEB-Adresse (neb1…)")))?;
        let amount = parse_amount(&r.amount).map_err(|e| format!("{} {n}: {e}", l.t("Amount", "Betrag")))?;
        if amount < MIN_OUTPUT {
            return Err(format!("{} {n}: {}", l.t("Amount", "Betrag"), l.t("at least 0.00000522 NEB", "mindestens 0,00000522 NEB")));
        }
        out.push(Recipient { address, lock, amount });
    }
    Ok(out)
}

fn kind_badge(ui: &mut Ui, p: &Palette, l: L, kind: &Kind) {
    let (t, c) = match kind {
        Kind::Mined => (l.t("mined", "gemint"), p.acc),
        Kind::In => (l.t("in", "ein"), p.good),
        Kind::Out => (l.t("out", "aus"), p.bad),
        Kind::SelfPay => (l.t("self", "selbst"), p.mut1),
        Kind::Carryover => (l.t("carry-over", "übertrag"), p.tess),
        Kind::Other => ("tx", p.mut1),
    };
    w::badge(ui, t, c);
}

impl App {
    pub fn main_ui(&mut self, ui: &mut Ui) {
        let p = self.p;
        let mut acts = Vec::new();
        egui::Panel::top("top")
            .exact_size(68.0)
            .show_separator_line(false)
            .frame(Frame::new().fill(p.bg).inner_margin(Margin::symmetric(26, 0)).stroke(Stroke::new(1.0, p.line)))
            .show(ui, |ui| self.top_bar(ui, &mut acts));
        egui::Panel::top("ticker")
            .exact_size(32.0)
            .show_separator_line(false)
            .frame(Frame::new().fill(p.bg2).inner_margin(Margin::symmetric(26, 0)).stroke(Stroke::new(1.0, p.line)))
            .show(ui, |ui| self.ticker(ui));
        egui::CentralPanel::default().frame(Frame::new().fill(p.bg)).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
                let avail = ui.available_width();
                let width = (avail - 52.0).min(1140.0);
                ui.add_space(22.0);
                ui.horizontal(|ui| {
                    ui.add_space(((avail - width) / 2.0).max(0.0));
                    ui.vertical(|ui| {
                        ui.set_width(width);
                        let tab = self.session.as_ref().map(|s| s.tab).unwrap_or(Tab::Overview);
                        match tab {
                            Tab::Overview => self.overview(ui, width, &mut acts),
                            Tab::Send => self.send_tab(ui, &mut acts),
                            Tab::Receive => self.receive_tab(ui, &mut acts),
                            Tab::History => self.history_tab(ui, &mut acts),
                            Tab::Contacts => self.contacts_tab(ui),
                            Tab::Settings => self.settings_tab(ui, &mut acts),
                        }
                    });
                });
                ui.add_space(30.0);
            });
        });
        self.prompt_modal(&ui.ctx().clone());
        self.secrets_modal(&ui.ctx().clone(), &mut acts);
        for a in acts {
            match a {
                Act::Refresh => self.refresh(true),
                Act::Lock => self.lock(),
                Act::Close => self.close_wallet(),
                Act::Prompt(purpose) => self.prompt = Some(Prompt::new(purpose)),
                Act::LoadHistory(page) => self.load_history(page),
                Act::SaveSettings => self.save_settings(),
                Act::ApplyConnection => {
                    self.save_settings();
                    self.apply_connection_settings();
                }
                Act::Theme(t) => self.set_theme(t),
                Act::Lang(lang) => self.set_lang(lang),
                Act::SaveCopy => self.save_wallet_copy(),
                Act::OpenUrl(u) => self.ctx.open_url(egui::OpenUrl::new_tab(u)),
                Act::BackupDone => {
                    self.set_backup_confirmed(true);
                    self.secrets_view = None;
                }
                Act::FixPermissions => {
                    if let Some(s) = &mut self.session {
                        match crate::keyfile::make_private(&s.path) {
                            Ok(()) => s.permission_warning = crate::keyfile::permission_warning(&s.path),
                            Err(e) => s.notice = Some(e),
                        }
                    }
                }
                Act::ShowFolder => self.show_wallet_folder(),
                Act::DismissBackup => self.set_backup_confirmed(true),
                Act::DismissNotice => {
                    if let Some(s) = &mut self.session {
                        s.notice = None;
                    }
                }
            }
        }
    }

    fn top_bar(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let (p, l) = (self.p, self.l);
        ui.horizontal_centered(|ui| {
            if let Some(t) = &self.logo {
                ui.add(egui::Image::new(egui::load::SizedTexture::new(t.id(), vec2(38.0, 38.0))));
            }
            // name and motto as one block, centred in the bar like the logo next to it
            let title = ui.painter().layout_no_wrap("NEB WALLET".into(), FontId::new(21.0, display()), p.ink);
            let mut job = egui::text::LayoutJob::default();
            job.append(
                l.t("YOUR KEYS · YOUR COINS", "DEINE SCHLÜSSEL · DEINE COINS"),
                0.0,
                egui::TextFormat { font_id: FontId::new(9.5, mono_medium()), color: p.acc, extra_letter_spacing: 2.6, ..Default::default() },
            );
            let motto = ui.painter().layout_job(job);
            let gap = 3.0;
            let size = vec2(title.size().x.max(motto.size().x), title.size().y + gap + motto.size().y);
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            let motto_h = motto.size().y;
            ui.painter().galley(rect.left_top(), title, p.ink);
            ui.painter().galley(rect.left_bottom() - vec2(0.0, motto_h), motto, p.acc);
            ui.add_space(26.0);
            if let Some(s) = &mut self.session {
                for (tab, en, de) in [
                    (Tab::Overview, "Overview", "Übersicht"),
                    (Tab::Send, "Send", "Senden"),
                    (Tab::Receive, "Receive", "Empfangen"),
                    (Tab::History, "History", "Verlauf"),
                    (Tab::Contacts, "Contacts", "Kontakte"),
                    (Tab::Settings, "Settings", "Einstellungen"),
                ] {
                    if w::nav_tab(ui, &p, l.t(en, de), s.tab == tab).clicked() {
                        s.tab = tab;
                        if tab == Tab::History {
                            acts.push(Act::Refresh);
                        }
                    }
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let sending = self.session.as_ref().is_some_and(|s| s.send.busy);
                if !sending && w::ghost(ui, &p, l.t("🔒 Lock", "🔒 Sperren")).on_hover_text(l.t("Lock the wallet now", "Wallet jetzt sperren")).clicked() {
                    acts.push(Act::Lock);
                }
                if cfg!(any(feature = "demo", feature = "devtest")) {
                    ui.add_space(8.0);
                    w::badge(ui, "DEV BUILD", p.bad);
                }
                ui.add_space(10.0);
                if let Ok(c) = &self.conn
                    && c.network == crate::config::Network::Testnet
                {
                    w::badge(ui, "TESTNET", p.warn);
                }
            });
        });
    }

    fn ticker(&mut self, ui: &mut Ui) {
        let (p, l) = (self.p, self.l);
        let t = wall();
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 22.0;
            let Some(s) = &self.session else { return };
            let (dot, text) = match (&self.conn, &s.snap, &s.error) {
                (Err(_), _, _) => (p.bad, l.t("SETTINGS ERROR", "FEHLER IN EINSTELLUNGEN")),
                (_, _, Some(_)) => (p.bad, l.t("OFFLINE", "OFFLINE")),
                (_, Some(_), None) => (p.good, l.t("CONNECTED", "VERBUNDEN")),
                (_, None, None) => (p.warn, l.t("CONNECTING", "VERBINDE")),
            };
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 3.5, dot);
                ui.label(RichText::new(text).font(FontId::new(11.5, crate::theme::mono_bold())).color(p.ink).extra_letter_spacing(1.0));
            });
            let kv = |ui: &mut Ui, k: &str, v: &str| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(w::mono(k, 12.5, p.mut1));
                    ui.label(w::mono(v, 12.5, p.ink));
                });
            };
            if let Ok(c) = &self.conn {
                kv(ui, l.t("Node", "Node"), &c.node_label);
            }
            let has_explorer = self.conn.as_ref().is_ok_and(|c| c.explorer.is_some());
            if let Some(snap) = &s.snap {
                kv(ui, l.t("Height", "Höhe"), &l.int(u64::from(snap.coins.tip)));
                let ex = match (snap.explorer_tip, &snap.explorer_error) {
                    (Some(_), None) => l.t("ok", "ok"),
                    (_, Some(_)) => l.t("unreachable", "nicht erreichbar"),
                    _ => "—",
                };
                if has_explorer {
                    kv(ui, "Explorer", ex);
                }
            }
            let pending = s.journal().pending().count();
            if pending > 0 {
                kv(ui, l.t("Pending", "Offen"), &pending.to_string());
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let minutes = self.settings.auto_lock_minutes;
                let text = if minutes == 0 {
                    l.t("auto-lock off", "Auto-Sperre aus").to_string()
                } else {
                    let left = (f64::from(minutes) * 60.0 - (t - self.last_input)).max(0.0) as u64;
                    if left >= 3600 {
                        format!("{} {}:{:02}:{:02}", l.t("auto-lock in", "Sperre in"), left / 3600, left % 3600 / 60, left % 60)
                    } else {
                        format!("{} {}:{:02}", l.t("auto-lock in", "Sperre in"), left / 60, left % 60)
                    }
                };
                ui.label(w::mono(&text, 12.0, if minutes == 0 { p.warn } else { p.mut2 }));
            });
        });
    }

    fn warnings(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let (p, l) = (self.p, self.l);
        let backup_ok = self.backup_confirmed();
        let Some(s) = &self.session else { return };
        if let Err(e) = &self.conn {
            w::note(ui, &p, p.bad, |ui| ui.label(RichText::new(format!("{}: {e}", l.t("Connection settings", "Verbindungseinstellungen"))).color(p.bad)));
            ui.add_space(10.0);
        }
        if let Some(e) = &s.error {
            w::note(ui, &p, p.bad, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(format!("{}: {e}", l.t("The node cannot be read", "Die Node ist nicht lesbar"))).color(p.bad));
                    if w::ghost(ui, &p, l.t("Try again", "Nochmal")).clicked() {
                        acts.push(Act::Refresh);
                    }
                });
            });
            ui.add_space(10.0);
        }
        if !s.encrypted {
            w::note(ui, &p, p.bad, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(l.t(
                        "This wallet file is not encrypted: anyone who can read the file can take the coins.",
                        "Diese Wallet-Datei ist nicht verschlüsselt: Wer die Datei lesen kann, kann die Coins nehmen.",
                    )).color(p.ink));
                    if w::primary(ui, &p, l.t("Encrypt now", "Jetzt verschlüsseln"), true).clicked() {
                        acts.push(Act::Prompt(Purpose::Encrypt));
                    }
                });
            });
            ui.add_space(10.0);
        }
        if !backup_ok {
            w::note(ui, &p, p.warn, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(l.t(
                        "No confirmed backup of the keys of this wallet yet.",
                        "Für die Schlüssel dieser Wallet gibt es noch kein bestätigtes Backup.",
                    )).color(p.ink));
                    if w::ghost(ui, &p, l.t("Back up now", "Jetzt sichern")).clicked() {
                        acts.push(Act::Prompt(Purpose::Reveal));
                    }
                    if w::ghost(ui, &p, l.t("Dismiss", "Ausblenden"))
                        .on_hover_text(l.t(
                            "I already have a backup of this wallet. The note comes back only when its keys change.",
                            "Ich habe schon ein Backup dieser Wallet. Der Hinweis kommt erst wieder, wenn sich ihre Schlüssel ändern.",
                        ))
                        .clicked()
                    {
                        acts.push(Act::DismissBackup);
                    }
                });
            });
            ui.add_space(10.0);
        }
        if s.keys_changed {
            w::note(ui, &p, p.bad, |ui| {
                ui.label(RichText::new(l.t(
                    "This file holds other keys than the last time this wallet was open. If you did not change it, do not receive or send with it: someone may have replaced the file.",
                    "Diese Datei enthält andere Schlüssel als beim letzten Öffnen. Wenn du sie nicht geändert hast: weder empfangen noch senden, jemand könnte die Datei ersetzt haben.",
                )).color(p.ink));
            });
            ui.add_space(10.0);
        }
        if let Some(warn) = &s.permission_warning {
            w::note(ui, &p, p.warn, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(warn).color(p.ink));
                    if w::ghost(ui, &p, l.t("Make it private", "Nur für mich")).clicked() {
                        acts.push(Act::FixPermissions);
                    }
                });
            });
            ui.add_space(10.0);
        }
        if let Some(n) = &s.notice {
            w::note(ui, &p, p.acc, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(n).color(p.ink));
                    if w::ghost(ui, &p, "OK").clicked() {
                        acts.push(Act::DismissNotice);
                    }
                });
            });
            ui.add_space(10.0);
        }
        if let Some(snap) = &s.snap
            && let Some((balance, node_tip, ex_tip)) = snap.disagreement()
        {
            let text = if balance {
                l.t(
                    "The node and the explorer report different balances at the same height. Trust neither blindly: compare on another device before you send.",
                    "Node und Explorer melden bei gleicher Höhe verschiedene Guthaben. Vertraue keinem blind: Vor dem Senden auf einem anderen Gerät vergleichen.",
                )
                .to_string()
            } else {
                format!("{} ({node_tip} / {ex_tip})", l.t("The node and the explorer are at different heights", "Node und Explorer stehen auf verschiedenen Höhen"))
            };
            w::note(ui, &p, p.warn, |ui| ui.label(RichText::new(text).color(p.ink)));
            ui.add_space(10.0);
        }
    }

    fn overview(&mut self, ui: &mut Ui, width: f32, acts: &mut Vec<Act>) {
        let (p, l) = (self.p, self.l);
        self.warnings(ui, acts);
        let explorer = explorer_base(&self.conn);
        let Some(s) = &mut self.session else { return };
        // the balance on the night sky
        // the sky is drawn behind the balance once its size is known, so the box always fits its content
        let first = s.keys[0].clone();
        let (total, spendable, maturing) = s.snap.as_ref().map_or((None, 0, 0), |sn| {
            (Some(sn.coins.total()), sn.coins.mature_total(), sn.coins.immature_total())
        });
        let bg = ui.painter().add(egui::Shape::Noop);
        let hero = Frame::new()
            .inner_margin(Margin { left: 30, right: 30, top: 24, bottom: 26 })
            .show(ui, |ui| {
                ui.set_width(width - 60.0);
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(width - 60.0 - 190.0);
                        w::section(ui, &p, "01", l.t("Balance", "Guthaben"), &s.name);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(w::mono(&first.address, 12.5, p.ink2));
                            w::copy_button(ui, &p, &first.address, l.t("copy", "kopieren"), l.t("copied", "kopiert"));
                        });
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            let v = total.map_or("—".to_string(), |t| l.amount(t));
                            ui.label(RichText::new(v).font(FontId::new(60.0, display())).color(p.ink));
                            ui.label(RichText::new("NEB").font(FontId::new(20.0, mono_medium())).color(p.acc));
                        });
                        if total.is_some() {
                            ui.label(w::mono(
                                &format!(
                                    "{} {} NEB  ·  {} {} NEB",
                                    l.t("spendable", "verfügbar"),
                                    l.amount(spendable),
                                    l.t("maturing", "reifend"),
                                    l.amount(maturing)
                                ),
                                13.0,
                                p.ink2,
                            ));
                        } else {
                            ui.label(w::mono(l.t("reading the chain …", "lese die Kette …"), 13.0, p.mut1));
                        }
                        ui.add_space(12.0);
                        ui.horizontal(|ui| {
                            if w::primary(ui, &p, l.t("Send", "Senden"), true).clicked() {
                                s.tab = Tab::Send;
                            }
                            if w::ghost(ui, &p, l.t("Receive", "Empfangen")).clicked() {
                                s.tab = Tab::Receive;
                            }
                        });
                    });
                    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                        w::qr(ui, &first.address, 150.0);
                    });
                });
            })
            .response
            .rect;
        ui.painter().set(bg, egui::Shape::Vec(w::sky_shapes(hero, &p, 3)));
        ui.add_space(14.0);
        // tiles
        let gap = 12.0;
        let tw = (width - 3.0 * gap) / 4.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            let snap = s.snap.as_ref();
            w::tile(ui, &p, tw, l.t("Spendable", "Verfügbar"), &snap.map_or("—".into(), |_| l.amount(spendable)), "NEB", l.t("can be sent now", "jetzt sendbar"), None);
            w::tile(
                ui,
                &p,
                tw,
                l.t("Maturing", "Reifend"),
                &snap.map_or("—".into(), |_| l.amount(maturing)),
                "NEB",
                l.t("mined coins wait 100 blocks", "geminte Coins warten 100 Blöcke"),
                None,
            );
            let pend = s.pending_out();
            w::tile(
                ui,
                &p,
                tw,
                l.t("Outgoing", "Ausgehend"),
                &l.amount(pend),
                "NEB",
                l.t("waiting for a block", "wartet auf einen Block"),
                (pend > 0).then_some(p.pending),
            );
            w::tile(
                ui,
                &p,
                tw,
                l.t("Block height", "Blockhöhe"),
                &snap.map_or("—".into(), |sn| l.int(u64::from(sn.coins.tip))),
                "",
                &snap.map_or(String::new(), |sn| l.ago(sn.at, now())),
                Some(p.acc),
            );
        });
        ui.add_space(14.0);
        card(ui, &p, |ui| {
            w::section(ui, &p, "02", l.t("Recent activity", "Letzte Bewegungen"), if explorer.is_some() { l.t("history from the explorer", "Verlauf vom Explorer") } else { "" });
            activity_rows(ui, &p, l, s, explorer.as_deref(), 6, acts);
            ui.add_space(4.0);
            if w::ghost(ui, &p, l.t("All history →", "Ganzer Verlauf →")).clicked() {
                s.tab = Tab::History;
            }
        });
        if s.keys.len() > 1 {
            ui.add_space(14.0);
            card(ui, &p, |ui| {
                w::section(ui, &p, "03", l.t("Addresses", "Adressen"), &format!("{}", s.keys.len()));
                address_list(ui, &p, l, s);
            });
        }
    }

    fn send_tab(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let (p, l) = (self.p, self.l);
        let explorer = explorer_base(&self.conn);
        let contacts = self.settings.contacts.clone();
        let Some(s) = &mut self.session else { return };
        // result of the last payment
        if let Some(result) = &s.send.result {
            let mut again = false;
            card(ui, &p, |ui| match result {
                Ok(signed) => {
                    w::section(ui, &p, "03", l.t("Sent", "Gesendet"), "");
                    ui.label(w::big(&p, &format!("{} NEB", l.amount(signed.preview.total_to_recipients())), 40.0));
                    ui.label(l.t(
                        "The network has the payment. It is confirmed with the next block, usually within a minute or two.",
                        "Das Netz hat die Zahlung. Sie wird mit dem nächsten Block bestätigt, meist in ein bis zwei Minuten.",
                    ));
                    ui.add_space(6.0);
                    txid_line(ui, &p, l, &crate::keyfile::hex(&signed.txid), explorer.as_deref(), acts);
                    ui.add_space(10.0);
                    again = w::primary(ui, &p, l.t("New payment", "Neue Zahlung"), true).clicked();
                }
                Err(SendFailure::Uncertain(signed, e)) => {
                    w::section(ui, &p, "03", l.t("Sent, answer lost", "Gesendet, Antwort verloren"), "");
                    w::note(ui, &p, p.warn, |ui| {
                        ui.label(RichText::new(format!(
                            "{} ({e})",
                            l.t(
                                "The payment was signed and handed to the network, but the answer did not arrive. The wallet keeps its coins reserved and sends it again until a block holds it. Do not pay a second time.",
                                "Die Zahlung wurde signiert und ans Netz gegeben, aber die Antwort kam nicht an. Die Wallet hält ihre Coins zurück und sendet sie erneut, bis ein Block sie enthält. Nicht ein zweites Mal zahlen."
                            )
                        )).color(p.ink));
                    });
                    txid_line(ui, &p, l, &crate::keyfile::hex(&signed.txid), explorer.as_deref(), acts);
                    again = w::ghost(ui, &p, l.t("Back", "Zurück")).clicked();
                }
                Err(SendFailure::Refused(e)) => {
                    w::section(ui, &p, "03", l.t("Refused by the node", "Von der Node abgelehnt"), "");
                    w::note(ui, &p, p.bad, |ui| ui.label(RichText::new(e).color(p.bad)));
                    ui.label(l.t(
                        "The node did not take the payment. Check the balance before you try again.",
                        "Die Node hat die Zahlung nicht angenommen. Vor einem neuen Versuch das Guthaben prüfen.",
                    ));
                    again = w::ghost(ui, &p, l.t("Back", "Zurück")).clicked();
                }
                Err(SendFailure::NotSigned(e)) => {
                    w::section(ui, &p, "03", l.t("Not sent", "Nicht gesendet"), "");
                    w::note(ui, &p, p.bad, |ui| ui.label(RichText::new(e).color(p.bad)));
                    ui.label(l.t("The payment was not signed: nothing left the wallet.", "Die Zahlung wurde nicht signiert: Nichts hat die Wallet verlassen."));
                    again = w::ghost(ui, &p, l.t("Back", "Zurück")).clicked();
                }
            });
            if again {
                s.send.result = None;
            }
            return;
        }
        if let Some(review) = s.send.review.clone() {
            card(ui, &p, |ui| {
                w::section(ui, &p, "02", l.t("Review", "Prüfen"), l.t("check every line before you sign", "jede Zeile prüfen, bevor du signierst"));
                egui::Grid::new("review").num_columns(2).spacing([28.0, 12.0]).show(ui, |ui| {
                    for (i, r) in review.recipients.iter().enumerate() {
                        ui.label(w::key_label(&p, &format!("{} {}", l.t("To", "An"), i + 1)));
                        ui.vertical(|ui| {
                            ui.label(w::mono_bold_text(&w::grouped(&r.address), 15.0, p.ink));
                            if let Some(name) = contacts.iter().find(|c| c.address == r.address).map(|c| c.name.clone()) {
                                w::badge(ui, &name, p.tess);
                            }
                            if s.keys.iter().any(|k| k.address == r.address) {
                                ui.label(w::mono(l.t("this is an address of this wallet", "das ist eine Adresse dieser Wallet"), 12.0, p.warn));
                            }
                        });
                        ui.end_row();
                        ui.label(w::key_label(&p, l.t("Amount", "Betrag")));
                        ui.label(w::big(&p, &format!("{} NEB", l.amount(r.amount)), 26.0));
                        ui.end_row();
                    }
                    ui.label(w::key_label(&p, l.t("Network fee", "Netzgebühr")));
                    ui.label(w::mono(&format!("{} NEB", l.amount(review.fee)), 14.0, p.ink));
                    ui.end_row();
                    ui.label(w::key_label(&p, l.t("Total", "Gesamt")));
                    ui.label(w::big(&p, &format!("{} NEB", l.amount(review.total_to_recipients() + review.fee)), 22.0));
                    ui.end_row();
                    ui.label(w::key_label(&p, l.t("Change", "Wechselgeld")));
                    ui.label(w::mono(
                        &if review.change > 0 {
                            format!("{} NEB → {} ({})", l.amount(review.change), w::short(&review.change_address, 12, 6), l.t("this wallet", "diese Wallet"))
                        } else {
                            "—".into()
                        },
                        13.0,
                        p.ink2,
                    ));
                    ui.end_row();
                    ui.label(w::key_label(&p, l.t("Coins used", "Genutzte Coins")));
                    ui.label(w::mono(&format!("{} · {} bytes", review.inputs.len(), review.size), 13.0, p.ink2));
                    ui.end_row();
                });
                ui.add_space(10.0);
                w::note(ui, &p, p.acc, |ui| {
                    ui.label(RichText::new(l.t(
                        "Compare the address with the one the recipient shows you, group by group. A payment cannot be taken back.",
                        "Vergleiche die Adresse Gruppe für Gruppe mit der, die dir der Empfänger zeigt. Eine Zahlung lässt sich nicht zurückholen.",
                    )).color(p.ink2));
                });
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    let busy = s.send.busy;
                    let label = if busy { l.t("Signing and sending …", "Signiere und sende …") } else { l.t("Sign and send", "Signieren und senden") };
                    if w::primary(ui, &p, label, !busy).clicked() {
                        acts.push(Act::Prompt(Purpose::Send));
                    }
                    if !busy && w::ghost(ui, &p, l.t("Change", "Ändern")).clicked() {
                        s.send.review = None;
                    }
                });
            });
            return;
        }
        // the form
        let pool = s.pool();
        let available: u64 = pool.iter().map(|u| u.amount).sum();
        let ready = s.snap.is_some() && s.chain_id.is_some() && s.error.is_none();
        card(ui, &p, |ui| {
            w::section(
                ui,
                &p,
                "01",
                l.t("Send NEB", "NEB senden"),
                &format!("{} {} NEB", l.t("spendable", "verfügbar"), l.amount(available)),
            );
            let width = ui.available_width();
            let single = s.send.rows.len() == 1;
            let mut remove = None;
            let keys = s.keys.clone();
            for (i, row) in s.send.rows.iter_mut().enumerate() {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(w::key_label(&p, &format!("{} {}", l.t("Recipient", "Empfänger"), i + 1)));
                    if !single && w::small(ui, &p, "✕").clicked() {
                        remove = Some(i);
                    }
                });
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut row.address)
                            .hint_text("neb1…")
                            .font(FontId::new(13.5, egui::FontFamily::Monospace))
                            .desired_width(width - 180.0)
                            .margin(Margin::symmetric(10, 8)),
                    );
                    if !contacts.is_empty() {
                        egui::ComboBox::from_id_salt(("contact", i)).selected_text(l.t("Contacts", "Kontakte")).width(150.0).show_ui(ui, |ui| {
                            for c in &contacts {
                                if ui.selectable_label(false, &c.name).clicked() {
                                    row.address = c.address.clone();
                                }
                            }
                        });
                    }
                });
                let a = row.address.trim();
                if !a.is_empty() {
                    match neb_wallet::wallet::recipient_lock(a) {
                        Ok(_) if keys.iter().any(|k| k.address == a) => {
                            ui.label(w::mono(l.t("✓ valid · an address of this wallet", "✓ gültig · eine Adresse dieser Wallet"), 12.0, p.warn));
                        }
                        Ok(_) => {
                            let who = contacts.iter().find(|c| c.address == a).map(|c| format!(" · {}", c.name)).unwrap_or_default();
                            ui.label(w::mono(&format!("✓ {}{who}", l.t("valid NEB address", "gültige NEB-Adresse")), 12.0, p.good));
                        }
                        Err(_) => {
                            ui.label(w::mono(l.t("✗ not a valid NEB address (checksum)", "✗ keine gültige NEB-Adresse (Prüfsumme)"), 12.0, p.bad));
                        }
                    }
                }
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut row.amount)
                            .hint_text("0.0")
                            .font(FontId::new(20.0, display()))
                            .desired_width(220.0)
                            .margin(Margin::symmetric(10, 6)),
                    );
                    ui.label(w::mono("NEB", 14.0, p.acc));
                    if single && w::ghost(ui, &p, "MAX").on_hover_text(l.t("everything spendable minus the fee", "alles Verfügbare abzüglich Gebühr")).clicked() {
                        if let Some(max) = tx::max_amount(&pool) {
                            row.amount = neb_wallet::format_amount(max);
                        }
                    }
                });
            }
            if let Some(i) = remove {
                s.send.rows.remove(i);
            }
            ui.add_space(6.0);
            if s.send.rows.len() < MAX_RECIPIENTS && w::ghost(ui, &p, l.t("+ Recipient", "+ Empfänger")).clicked() {
                s.send.rows.push(SendRow::default());
            }
            if let Some(e) = &s.send.error {
                ui.add_space(6.0);
                w::note(ui, &p, p.bad, |ui| ui.label(RichText::new(e).color(p.bad)));
            }
            ui.add_space(12.0);
            if !ready {
                ui.label(w::mono(l.t("waiting for the node …", "warte auf die Node …"), 12.0, p.mut1));
            }
            if w::primary(ui, &p, l.t("Review payment", "Zahlung prüfen"), ready).clicked() {
                s.send.error = None;
                match recipients(&s.send.rows, l).and_then(|r| tx::preview(&pool, r, &s.keys[0])) {
                    Ok(preview) => s.send.review = Some(preview),
                    Err(e) => s.send.error = Some(e),
                }
            }
        });
    }

    fn receive_tab(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let (p, l) = (self.p, self.l);
        let explorer = explorer_base(&self.conn);
        let encrypted = self.session.as_ref().is_some_and(|s| s.encrypted);
        let Some(s) = &mut self.session else { return };
        s.receive_index = s.receive_index.min(s.keys.len() - 1);
        let key = s.keys[s.receive_index].clone();
        card(ui, &p, |ui| {
            w::section(ui, &p, "01", l.t("Receive NEB", "NEB empfangen"), "");
            if s.keys.len() > 1 {
                egui::ComboBox::from_id_salt("recv-key")
                    .selected_text(format!("{} {}", l.t("Address", "Adresse"), s.receive_index + 1))
                    .show_ui(ui, |ui| {
                        for (i, k) in s.keys.iter().enumerate() {
                            ui.selectable_value(&mut s.receive_index, i, format!("{} {}  {}", l.t("Address", "Adresse"), i + 1, w::short(&k.address, 10, 6)));
                        }
                    });
                ui.add_space(6.0);
            }
            ui.horizontal(|ui| {
                w::qr(ui, &key.address, 230.0);
                ui.add_space(16.0);
                ui.vertical(|ui| {
                    ui.label(w::key_label(&p, l.t("Your address", "Deine Adresse")));
                    ui.add_space(2.0);
                    let g = w::grouped(&key.address);
                    let words: Vec<&str> = g.split(' ').collect();
                    for line in words.chunks(6) {
                        ui.label(w::mono_bold_text(&line.join(" "), 17.0, p.ink));
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        w::copy_button(ui, &p, &key.address, l.t("copy address", "Adresse kopieren"), l.t("copied", "kopiert"));
                        if let Some(base) = &explorer
                            && w::ghost(ui, &p, l.t("on the explorer ↗", "im Explorer ↗")).clicked()
                        {
                            acts.push(Act::OpenUrl(explorer::address_url(base, &key.address)));
                        }
                    });
                    ui.add_space(10.0);
                    ui.label(w::mono(
                        l.t("Send only NEB to this address. Mining pools pay to it as well.", "Nur NEB an diese Adresse senden. Mining-Pools zahlen ebenfalls dorthin."),
                        12.0,
                        p.mut1,
                    ));
                    ui.add_space(8.0);
                    egui::CollapsingHeader::new(w::key_label(&p, l.t("Advanced: lock for solo mining", "Erweitert: Lock für Solo-Mining")))
                        .id_salt(("lock", s.receive_index))
                        .default_open(false)
                        .show(ui, |ui| {
                            ui.label(w::mono(
                                l.t(
                                    "The lock is the same address in raw form: 64 hex characters (the BLAKE3 hash of the public key). It is public like the address. It is only needed for solo mining with the official node: neb-node --miner-lock <lock> pays found blocks straight to this wallet. Mining pools and normal payments use the neb1… address above, so most users never need this.",
                                    "Der Lock ist dieselbe Adresse in Rohform: 64 Hex-Zeichen (der BLAKE3-Hash des öffentlichen Schlüssels). Er ist öffentlich wie die Adresse. Gebraucht wird er nur fürs Solo-Mining mit der offiziellen Node: neb-node --miner-lock <lock> zahlt gefundene Blöcke direkt an diese Wallet. Mining-Pools und normale Zahlungen nutzen die neb1…-Adresse oben, die meisten brauchen das also nie.",
                                ),
                                11.5,
                                p.mut1,
                            ));
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                let lock = crate::keyfile::hex(&key.lock);
                                ui.label(w::mono(&lock, 12.0, p.ink2));
                                w::copy_button(ui, &p, &lock, l.t("copy", "kopieren"), l.t("copied", "kopiert"));
                            });
                        });
                });
            });
        });
        ui.add_space(14.0);
        card(ui, &p, |ui| {
            w::section(ui, &p, "02", l.t("Addresses of this wallet", "Adressen dieser Wallet"), &s.keys.len().to_string());
            address_list(ui, &p, l, s);
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if w::ghost(ui, &p, l.t("+ New address", "+ Neue Adresse")).clicked() {
                    acts.push(if encrypted { Act::Prompt(Purpose::AddKey) } else { Act::Prompt(Purpose::Encrypt) });
                }
                if w::ghost(ui, &p, l.t("Import a key …", "Schlüssel importieren …")).clicked() {
                    acts.push(if encrypted { Act::Prompt(Purpose::ImportKey(Default::default())) } else { Act::Prompt(Purpose::Encrypt) });
                }
            });
            ui.label(w::mono(
                l.t(
                    "Every new key needs a new backup. Payments use the coins of all addresses together; change goes to address 1.",
                    "Jeder neue Schlüssel braucht ein neues Backup. Zahlungen nutzen die Coins aller Adressen gemeinsam; Wechselgeld geht an Adresse 1.",
                ),
                11.5,
                p.mut1,
            ));
        });
    }

    fn history_tab(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let (p, l) = (self.p, self.l);
        let explorer = explorer_base(&self.conn);
        let Some(s) = &mut self.session else { return };
        let pending: Vec<_> = s.journal().sent.iter().filter(|x| matches!(x.state, State::Pending | State::Unclear)).cloned().collect();
        if !pending.is_empty() {
            card(ui, &p, |ui| {
                w::section(ui, &p, "01", l.t("Waiting for a block", "Wartet auf einen Block"), &pending.len().to_string());
                for sent in &pending {
                    ui.horizontal(|ui| {
                        if sent.state == State::Unclear {
                            w::badge(ui, l.t("check", "prüfen"), p.warn).on_hover_text(l.t(
                                "Its coins were spent on the chain, but the node shows no output of this payment: maybe another payment with the same coins, or the recipient spent it at once. Check the txid on the explorer.",
                                "Ihre Coins wurden auf der Kette ausgegeben, aber die Node zeigt keine Ausgabe dieser Zahlung: vielleicht eine andere Zahlung mit denselben Coins, oder der Empfänger hat sofort weitergegeben. Die txid im Explorer prüfen.",
                            ));
                        } else {
                            w::badge(ui, l.t("pending", "offen"), p.pending);
                        }
                        ui.label(w::mono(&l.delta(-(sent.debit().min(i64::MAX as u64) as i64)), 14.0, p.bad));
                        ui.label(w::mono(&l.ago(sent.time, now()), 12.0, p.mut1));
                        ui.label(w::mono(&w::short(&sent.txid, 10, 6), 12.0, p.ink2));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if sent.state == State::Pending
                                && now().saturating_sub(sent.time) > 1800
                                && w::danger(ui, &p, l.t("Release coins", "Coins freigeben"))
                                    .on_hover_text(l.t(
                                        "Only if the payment is surely lost: its coins can then be chosen again. If it still reaches a block, the next payment with those coins is refused.",
                                        "Nur wenn die Zahlung sicher verloren ist: Ihre Coins können dann wieder gewählt werden. Kommt sie doch in einen Block, wird die nächste Zahlung mit diesen Coins abgelehnt.",
                                    ))
                                    .clicked()
                            {
                                let mut j = s.journal();
                                j.abandon(&sent.txid);
                                let _ = j.save();
                            }
                        });
                    });
                }
            });
            ui.add_space(14.0);
        }
        card(ui, &p, |ui| {
            w::section(ui, &p, if pending.is_empty() { "01" } else { "02" }, l.t("History", "Verlauf"), "");
            if explorer.is_none() {
                ui.label(w::mono(l.t("The explorer is switched off: only payments of this wallet are listed.", "Der Explorer ist aus: nur Zahlungen dieser Wallet werden gezeigt."), 12.0, p.mut1));
                let done: Vec<_> = s.journal().sent.iter().filter(|x| x.state == State::Confirmed).take(200).cloned().collect();
                for sent in &done {
                    ui.horizontal(|ui| {
                        w::badge(ui, l.t("out", "aus"), p.bad);
                        ui.label(w::mono(&l.delta(-(sent.debit().min(i64::MAX as u64) as i64)), 14.0, p.bad));
                        ui.label(w::mono(&crate::i18n::utc_date(sent.time), 12.0, p.mut1));
                        ui.label(w::mono(&w::short(&sent.txid, 10, 6), 12.0, p.ink2));
                    });
                }
                return;
            }
            activity_rows(ui, &p, l, s, explorer.as_deref(), usize::MAX, acts);
            if s.history_page < s.history_pages {
                ui.add_space(6.0);
                let label = if s.history_loading { l.t("loading …", "lade …") } else { l.t("Load more", "Mehr laden") };
                if w::ghost(ui, &p, label).clicked() && !s.history_loading {
                    acts.push(Act::LoadHistory(s.history_page + 1));
                }
            }
        });
    }

    fn contacts_tab(&mut self, ui: &mut Ui) {
        let (p, l) = (self.p, self.l);
        let App { session, settings, dirs, .. } = self;
        let Some(s) = session else { return };
        let mut changed = false;
        card(ui, &p, |ui| {
            w::section(ui, &p, "01", l.t("New contact", "Neuer Kontakt"), "");
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut s.contact_name).hint_text(l.t("Name", "Name")).desired_width(200.0).margin(Margin::symmetric(10, 8)));
                ui.add(
                    egui::TextEdit::singleline(&mut s.contact_address)
                        .hint_text("neb1…")
                        .font(FontId::new(13.0, egui::FontFamily::Monospace))
                        .desired_width(ui.available_width() - 110.0)
                        .margin(Margin::symmetric(10, 8)),
                );
                if w::primary(ui, &p, l.t("Add", "Hinzufügen"), !s.contact_name.trim().is_empty()).clicked() {
                    let a = s.contact_address.trim().to_string();
                    if neb_wallet::wallet::recipient_lock(&a).is_err() {
                        s.contact_error = Some(l.t("not a valid NEB address", "keine gültige NEB-Adresse").into());
                    } else if settings.contacts.iter().any(|c| c.address == a) {
                        s.contact_error = Some(l.t("this address is already a contact", "diese Adresse ist schon ein Kontakt").into());
                    } else {
                        settings.contacts.push(Contact { name: s.contact_name.trim().chars().take(60).collect(), address: a });
                        settings.contacts.sort_by_key(|c| c.name.to_lowercase());
                        s.contact_name.clear();
                        s.contact_address.clear();
                        s.contact_error = None;
                        changed = true;
                    }
                }
            });
            if let Some(e) = &s.contact_error {
                ui.label(w::mono(e, 12.0, p.bad));
            }
        });
        ui.add_space(14.0);
        card(ui, &p, |ui| {
            w::section(ui, &p, "02", l.t("Contacts", "Kontakte"), &settings.contacts.len().to_string());
            if settings.contacts.is_empty() {
                ui.label(w::mono(l.t("No contacts yet.", "Noch keine Kontakte."), 12.5, p.mut1));
            }
            let mut delete = None;
            for (i, c) in settings.contacts.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.add_sized([180.0, 24.0], egui::Label::new(w::strong(&c.name, p.ink)).truncate());
                    ui.label(w::mono(&w::short(&c.address, 14, 8), 13.0, p.ink2)).on_hover_text(&c.address);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if w::danger(ui, &p, l.t("Delete", "Löschen")).clicked() {
                            delete = Some(i);
                        }
                        w::copy_button(ui, &p, &c.address, l.t("copy", "kopieren"), l.t("copied", "kopiert"));
                        if w::ghost(ui, &p, l.t("Pay", "Zahlen")).clicked() {
                            s.send.review = None;
                            s.send.result = None;
                            s.send.rows = vec![SendRow { address: c.address.clone(), amount: String::new() }];
                            s.tab = Tab::Send;
                        }
                    });
                });
                ui.separator();
            }
            if let Some(i) = delete {
                settings.contacts.remove(i);
                changed = true;
            }
        });
        if changed {
            let _ = settings.save(dirs);
        }
    }

    fn settings_tab(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let (p, l) = (self.p, self.l);
        let node_label = self.conn.as_ref().map(|c| c.node_label.clone()).unwrap_or_default();
        let App { session, settings, .. } = self;
        let Some(s) = session else { return };
        card(ui, &p, |ui| {
            w::section(ui, &p, "01", l.t("Connection", "Verbindung"), "");
            egui::Grid::new("conn").num_columns(2).spacing([24.0, 10.0]).show(ui, |ui| {
                ui.label(w::key_label(&p, "Node"));
                ui.vertical(|ui| {
                    ui.label(w::mono(&node_label, 13.5, p.ink));
                    ui.label(w::mono(
                        l.t(
                            "Public node of the NEB project over HTTPS. It sees your IP address and which addresses you ask about; it never sees a key.",
                            "Öffentliche Node des NEB-Projekts über HTTPS. Sie sieht deine IP-Adresse und welche Adressen du abfragst, nie einen Schlüssel.",
                        ),
                        11.5,
                        p.mut1,
                    ));
                });
                ui.end_row();
                ui.label(w::key_label(&p, l.t("Proxy", "Proxy")));
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut s.proxy_edit).hint_text(l.t("none", "keiner")).desired_width(220.0).margin(Margin::symmetric(10, 7)));
                        if w::ghost(ui, &p, l.t("Apply", "Übernehmen")).clicked() {
                            match crate::net::parse_proxy(&s.proxy_edit) {
                                Ok(_) => {
                                    settings.proxy = s.proxy_edit.trim().to_string();
                                    s.settings_error = None;
                                    acts.push(Act::ApplyConnection);
                                }
                                Err(e) => s.settings_error = Some(e),
                            }
                        }
                    });
                    ui.label(w::mono(l.t("SOCKS5, e.g. Tor (127.0.0.1:9050). Names are resolved by the proxy. Empty = direct.", "SOCKS5, z. B. Tor (127.0.0.1:9050). Namen löst der Proxy auf. Leer = direkt."), 11.5, p.mut1));
                });
                ui.end_row();
                ui.label(w::key_label(&p, "Explorer"));
                ui.vertical(|ui| {
                    let mut on = settings.explorer_enabled;
                    if ui.checkbox(&mut on, l.t("Read the history from the explorer", "Verlauf vom Explorer lesen")).changed() {
                        settings.explorer_enabled = on;
                        acts.push(Act::ApplyConnection);
                    }
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut s.explorer_edit).desired_width(260.0).margin(Margin::symmetric(10, 7)));
                        if w::ghost(ui, &p, l.t("Apply", "Übernehmen")).clicked() {
                            match crate::net::parse_endpoint(&s.explorer_edit, false) {
                                Ok(e) if e.https => {
                                    settings.explorer_url = e.base();
                                    s.explorer_edit = e.base();
                                    s.settings_error = None;
                                    acts.push(Act::ApplyConnection);
                                }
                                Ok(_) => s.settings_error = Some(l.t("the explorer must use https://", "der Explorer muss https:// nutzen").into()),
                                Err(e) => s.settings_error = Some(e),
                            }
                        }
                    });
                    ui.label(w::mono(l.t("Only for the list of past payments and as a second opinion on the balance.", "Nur für die Liste früherer Zahlungen und als zweite Meinung zum Guthaben."), 11.5, p.mut1));
                });
                ui.end_row();
            });
            if let Some(e) = &s.settings_error {
                ui.label(w::mono(e, 12.0, p.bad));
            }
        });
        ui.add_space(14.0);
        card(ui, &p, |ui| {
            w::section(ui, &p, "02", l.t("Security", "Sicherheit"), "");
            ui.horizontal(|ui| {
                ui.label(w::key_label(&p, l.t("Lock after", "Sperren nach")));
                let mut m = settings.auto_lock_minutes;
                let name = |v: u32| match v {
                    0 => l.t("off", "aus").to_string(),
                    v if v >= 60 => format!("{} h", v / 60),
                    v => format!("{v} min"),
                };
                egui::ComboBox::from_id_salt("autolock").selected_text(name(m)).width(110.0).show_ui(ui, |ui| {
                    for v in crate::config::AUTO_LOCK_CHOICES {
                        ui.selectable_value(&mut m, v, name(v));
                    }
                });
                if m == 0 {
                    ui.label(w::mono(l.t("the wallet stays open until you lock it", "die Wallet bleibt offen, bis du sie sperrst"), 12.0, p.warn));
                }
                if m != settings.auto_lock_minutes {
                    settings.auto_lock_minutes = m;
                    acts.push(Act::SaveSettings);
                }
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if s.encrypted {
                    if w::ghost(ui, &p, l.t("Change password", "Passwort ändern")).clicked() {
                        acts.push(Act::Prompt(Purpose::ChangePassword));
                    }
                } else if w::primary(ui, &p, l.t("Encrypt the wallet file", "Wallet-Datei verschlüsseln"), true).clicked() {
                    acts.push(Act::Prompt(Purpose::Encrypt));
                }
                if w::ghost(ui, &p, l.t("Show secret keys", "Geheime Schlüssel zeigen")).clicked() {
                    acts.push(Act::Prompt(Purpose::Reveal));
                }
                if w::ghost(ui, &p, l.t("Export wallet file …", "Wallet-Datei exportieren …")).clicked() {
                    acts.push(Act::SaveCopy);
                }
            });
            ui.label(w::mono(
                l.t(
                    "The keys are decrypted only to sign or to show them, and wiped right after. Every payment asks for the password.",
                    "Die Schlüssel werden nur zum Signieren oder Anzeigen entschlüsselt und gleich danach gelöscht. Jede Zahlung fragt nach dem Passwort.",
                ),
                11.5,
                p.mut1,
            ));
        });
        ui.add_space(14.0);
        card(ui, &p, |ui| {
            w::section(ui, &p, "03", l.t("Appearance", "Darstellung"), "");
            ui.horizontal(|ui| {
                if let Some(light) = w::seg(ui, &p, "Dark", "Light", settings.theme == Theme::Light) {
                    acts.push(Act::Theme(if light { Theme::Light } else { Theme::Dark }));
                }
                ui.add_space(16.0);
                let mut lang = settings.lang;
                egui::ComboBox::from_id_salt("lang")
                    .selected_text(match lang {
                        Lang::De => "Deutsch",
                        _ => "English",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut lang, Lang::En, "English");
                        ui.selectable_value(&mut lang, Lang::De, "Deutsch");
                    });
                if lang != settings.lang {
                    acts.push(Act::Lang(lang));
                }
            });
        });
        ui.add_space(14.0);
        card(ui, &p, |ui| {
            w::section(ui, &p, "04", l.t("Wallet file", "Wallet-Datei"), &s.name);
            ui.label(w::mono(&s.path.display().to_string(), 12.5, p.ink2));
            ui.label(w::mono(
                if s.encrypted { l.t("encrypted (Argon2id + XChaCha20-Poly1305), readable by your user only", "verschlüsselt (Argon2id + XChaCha20-Poly1305), nur für deinen Benutzer lesbar") } else { l.t("NOT encrypted", "NICHT verschlüsselt") },
                11.5,
                if s.encrypted { p.good } else { p.bad },
            ));
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if w::ghost(ui, &p, l.t("Show folder", "Ordner anzeigen")).clicked() {
                    acts.push(Act::ShowFolder);
                }
                if w::ghost(ui, &p, l.t("Export wallet file …", "Wallet-Datei exportieren …")).clicked() {
                    acts.push(Act::SaveCopy);
                }
                if w::ghost(ui, &p, l.t("Close wallet", "Wallet schließen")).clicked() {
                    acts.push(Act::Close);
                }
            });
        });
        ui.add_space(14.0);
        card(ui, &p, |ui| {
            w::section(ui, &p, "05", l.t("About", "Über"), "");
            ui.label(w::mono(&format!("NEB Wallet {} · neb-wallet library 1.0.11 · Apache-2.0", env!("CARGO_PKG_VERSION")), 12.5, p.ink2));
            ui.label(w::mono(
                l.t(
                    "Connects only to the node and, if switched on, the explorer above. No telemetry, no update checks. Fonts: Anton, Archivo, IBM Plex Mono (SIL OFL 1.1).",
                    "Verbindet sich nur mit der Node und, falls an, dem Explorer oben. Keine Telemetrie, keine Update-Abfragen. Schriften: Anton, Archivo, IBM Plex Mono (SIL OFL 1.1).",
                ),
                11.5,
                p.mut1,
            ));
            ui.add_space(8.0);
            if w::ghost(ui, &p, l.t("Licences", "Lizenzen")).on_hover_text(l.t(
                "The licences of this program and of the libraries and fonts built into it.",
                "Die Lizenzen dieses Programms und der eingebauten Bibliotheken und Schriften.",
            )).clicked() {
                self.licences = Some(0);
            }
        });
    }

    /// The dialog that asks for the password of the open wallet.
    fn prompt_modal(&mut self, ctx: &egui::Context) {
        let (p, l) = (self.p, self.l);
        let Some(prompt) = &mut self.prompt else { return };
        let ids = [field_id("prompt-pw"), field_id("prompt-new1"), field_id("prompt-new2"), field_id("prompt-key")];
        let encrypted = self.session.as_ref().is_some_and(|s| s.encrypted);
        let mut submit = false;
        let mut cancel = false;
        let summary = self.session.as_ref().and_then(|s| s.send.review.as_ref()).map(|r| {
            format!("{} NEB → {}", l.amount(r.total_to_recipients()), r.recipients.iter().map(|x| w::short(&x.address, 10, 6)).collect::<Vec<_>>().join(", "))
        });
        egui::Modal::new(egui::Id::unique("prompt")).frame(Frame::new().fill(p.card).stroke(Stroke::new(1.0, p.line2)).corner_radius(4).inner_margin(Margin::same(24))).show(ctx, |ui| {
            ui.set_width(440.0);
            let (title, text) = match &prompt.purpose {
                Purpose::Send => (l.t("Sign payment", "Zahlung signieren"), summary.clone().unwrap_or_default()),
                Purpose::Reveal => (l.t("Show secret keys", "Geheime Schlüssel zeigen"), l.t("Make sure nobody can see your screen.", "Achte darauf, dass niemand deinen Bildschirm sieht.").into()),
                Purpose::AddKey => (l.t("New address", "Neue Adresse"), l.t("A new key is added to the wallet file. Back it up afterwards.", "Ein neuer Schlüssel kommt in die Wallet-Datei. Danach sichern.").into()),
                Purpose::ImportKey(_) => (l.t("Import a key", "Schlüssel importieren"), l.t("The key (64 hex characters) is added to this wallet file.", "Der Schlüssel (64 Hex-Zeichen) kommt in diese Wallet-Datei.").into()),
                Purpose::ChangePassword => (l.t("Change password", "Passwort ändern"), l.t("The file is sealed again with the new password.", "Die Datei wird mit dem neuen Passwort neu versiegelt.").into()),
                Purpose::Encrypt => (l.t("Encrypt the wallet file", "Wallet-Datei verschlüsseln"), l.t("From now on the file opens only with this password.", "Ab jetzt öffnet sich die Datei nur mit diesem Passwort.").into()),
            };
            ui.label(w::big(&p, &title.to_uppercase(), 24.0));
            ui.label(RichText::new(text).color(p.ink2));
            ui.add_space(10.0);
            let field = |ui: &mut Ui, s: &mut String, id: egui::Id, password: bool| {
                ui.add(egui::TextEdit::singleline(s).id(id).password(password).desired_width(ui.available_width()).margin(Margin::symmetric(10, 8)))
            };
            let mut last = None;
            if let Purpose::ImportKey(key) = &mut prompt.purpose {
                ui.label(w::key_label(&p, l.t("Secret key", "Geheimer Schlüssel")));
                field(ui, &mut *key, ids[3], true);
            }
            let needs_current = !matches!(prompt.purpose, Purpose::Encrypt) && (encrypted || !matches!(prompt.purpose, Purpose::Reveal | Purpose::Send));
            if needs_current {
                ui.label(w::key_label(&p, if matches!(prompt.purpose, Purpose::ChangePassword) { l.t("Current password", "Aktuelles Passwort") } else { l.t("Password", "Passwort") }));
                let r = field(ui, &mut *prompt.pw, ids[0], true);
                if !prompt.busy && prompt.pw.is_empty() && !r.has_focus() && !matches!(prompt.purpose, Purpose::ImportKey(_)) {
                    r.request_focus();
                }
                last = Some(r);
            }
            let new_pw = matches!(prompt.purpose, Purpose::ChangePassword | Purpose::Encrypt);
            let mut ok_new = true;
            if new_pw {
                ui.label(w::key_label(&p, l.t("New password", "Neues Passwort")));
                field(ui, &mut *prompt.new1, ids[1], true);
                let score = password_score(&prompt.new1, &["neb", "wallet"]);
                if !prompt.new1.is_empty() {
                    w::strength_bar(ui, &p, score.max(1), strength_label(l, score));
                }
                ui.label(w::key_label(&p, l.t("Repeat", "Wiederholen")));
                last = Some(field(ui, &mut *prompt.new2, ids[2], true));
                let problem = password_problem(l, &prompt.new1, &prompt.new2);
                ok_new = problem.is_none();
                if let Some(why) = problem
                    && !prompt.new1.is_empty()
                {
                    ui.label(w::mono(why, 12.0, p.warn));
                }
            }
            if let Some(e) = &prompt.error {
                ui.label(w::mono(e, 12.0, p.bad));
            }
            ui.add_space(12.0);
            let ready = !prompt.busy && (!needs_current || !prompt.pw.is_empty()) && ok_new;
            ui.horizontal(|ui| {
                let label = if prompt.busy {
                    l.t("Working …", "Arbeite …")
                } else if matches!(prompt.purpose, Purpose::Send) {
                    l.t("Sign and send", "Signieren und senden")
                } else {
                    "OK"
                };
                let enter = last.is_some_and(|r| r.lost_focus()) && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if w::primary(ui, &p, label, ready).clicked() || (ready && enter) {
                    submit = true;
                }
                if !prompt.busy && w::ghost(ui, &p, l.t("Cancel", "Abbrechen")).clicked() {
                    cancel = true;
                }
            });
        });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) && !prompt.busy {
            cancel = true;
        }
        if cancel {
            for id in ids {
                crate::app::forget_field(ctx, id);
            }
            self.prompt = None;
            return;
        }
        if submit {
            self.run_with_password(&ids);
        }
    }

    /// Shows the secret keys for 90 seconds; copied only on request (see `clip`).
    fn secrets_modal(&mut self, ctx: &egui::Context, acts: &mut Vec<Act>) {
        let (p, l) = (self.p, self.l);
        let t = wall();
        let Some(v) = &mut self.secrets_view else { return };
        let mut close = false;
        let mut copy: Option<usize> = None;
        let mut folder = false;
        let mut export = false;
        egui::Modal::new(egui::Id::unique("secrets")).frame(Frame::new().fill(p.card).stroke(Stroke::new(1.0, p.warn)).corner_radius(4).inner_margin(Margin::same(24))).show(ctx, |ui| {
            ui.set_width(620.0);
            ui.label(w::big(&p, l.t("SECRET KEYS", "GEHEIME SCHLÜSSEL"), 24.0));
            w::note(ui, &p, p.warn, |ui| {
                ui.label(RichText::new(l.t(
                    "Anyone who has a key can take its coins. Keep it on paper or in a password manager; never in a photo, a chat or a cloud note.",
                    "Wer einen Schlüssel hat, kann seine Coins nehmen. Auf Papier oder im Passwort-Manager aufbewahren; nie als Foto, im Chat oder in einer Cloud-Notiz.",
                )).color(p.ink));
            });
            ui.add_space(8.0);
            for (i, (addr, key)) in v.items.iter().enumerate() {
                ui.label(w::key_label(&p, &format!("{} {} · {}", l.t("Address", "Adresse"), i + 1, w::short(addr, 12, 6))));
                if crate::ui_start::secret_key_block(ui, &p, l, &format!("key{i}"), key, v.revealed) {
                    copy = Some(i);
                }
                ui.add_space(6.0);
            }
            ui.label(w::mono(l.t("A copied key is removed from the clipboard after 60 s.", "Ein kopierter Schlüssel wird nach 60 s aus der Zwischenablage entfernt."), 11.5, p.mut1));
            ui.horizontal_wrapped(|ui| {
                folder = w::ghost(ui, &p, l.t("Show folder", "Ordner anzeigen")).clicked();
                export = w::ghost(ui, &p, l.t("Export wallet file …", "Wallet-Datei exportieren …")).clicked();
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if !v.revealed {
                    if w::primary(ui, &p, l.t("Reveal", "Aufdecken"), true).clicked() {
                        v.revealed = true;
                    }
                } else {
                    if w::primary(ui, &p, l.t("I made the backup", "Backup erstellt"), true).clicked() {
                        acts.push(Act::BackupDone);
                    }
                    if w::ghost(ui, &p, l.t("Hide", "Verbergen")).clicked() {
                        v.revealed = false;
                    }
                }
                if w::ghost(ui, &p, l.t("Close", "Schließen")).clicked() {
                    close = true;
                }
                ui.label(w::mono(&format!("{} {} s", l.t("closes in", "schließt in"), (v.until - t).max(0.0) as u64), 12.0, p.mut1));
            });
        });
        if let Some(i) = copy
            && let Some(key) = self.secrets_view.as_ref().and_then(|v| v.items.get(i)).map(|(_, k)| k.clone())
        {
            self.copy_secret(&key);
        }
        if folder {
            self.show_wallet_folder();
        }
        if export {
            self.save_wallet_copy();
        }
        if close || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            if let Some(mut v) = self.secrets_view.take() {
                for (_, k) in &mut v.items {
                    k.zeroize();
                }
            }
        }
    }
}

fn txid_line(ui: &mut Ui, p: &Palette, l: L, txid: &str, explorer: Option<&str>, acts: &mut Vec<Act>) {
    ui.horizontal(|ui| {
        ui.label(w::key_label(p, "txid"));
        ui.label(w::mono(&w::short(txid, 16, 10), 13.0, p.ink2)).on_hover_text(txid);
        w::copy_button(ui, p, txid, l.t("copy", "kopieren"), l.t("copied", "kopiert"));
        if let Some(base) = explorer
            && w::ghost(ui, p, l.t("on the explorer ↗", "im Explorer ↗")).clicked()
        {
            acts.push(Act::OpenUrl(explorer::tx_url(base, txid)));
        }
    });
}

fn address_list(ui: &mut Ui, p: &Palette, l: L, s: &Session) {
    let snap = s.snap.as_ref();
    for (i, k) in s.keys.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.label(w::mono(&format!("{:>2}", i + 1), 12.0, p.mut2));
            ui.label(w::mono(&w::short(&k.address, 16, 8), 13.0, p.ink)).on_hover_text(&k.address);
            if let Some(sn) = snap {
                let bal: u64 = sn.coins.utxos.iter().filter(|u| u.lock_data == k.lock || u.lock_data == k.multisig_lock).map(|u| u.amount).sum();
                ui.label(w::mono(&format!("{} NEB", l.amount(bal)), 13.0, p.ink2));
            }
            if i == 0 {
                w::badge(ui, l.t("change", "wechselgeld"), p.mut1);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                w::copy_button(ui, p, &k.address, l.t("copy", "kopieren"), l.t("copied", "kopiert"));
            });
        });
    }
}

/// Pending payments of the journal, then the explorer's history.
fn activity_rows(ui: &mut Ui, p: &Palette, l: L, s: &Session, explorer: Option<&str>, max: usize, acts: &mut Vec<Act>) {
    let mut n = 0;
    let t = now();
    let pending: Vec<_> = s.journal().pending().cloned().collect();
    for sent in &pending {
        if n >= max {
            return;
        }
        row(ui, p, |ui| {
            w::badge(ui, l.t("pending", "offen"), p.pending);
            ui.label(w::mono(&l.delta(-(sent.debit().min(i64::MAX as u64) as i64)), 14.0, p.pending));
            ui.label(w::mono(&l.ago(sent.time, t), 12.0, p.mut1));
            ui.label(w::mono(&w::short(&sent.txid, 10, 6), 12.0, p.ink2));
        });
        n += 1;
    }
    let tip = s.snap.as_ref().map(|sn| sn.coins.tip);
    for h in &s.history {
        if n >= max {
            return;
        }
        let r = row(ui, p, |ui| {
            kind_badge(ui, p, l, &h.kind);
            let color = if h.delta < 0 { p.bad } else if h.delta > 0 { p.good } else { p.mut1 };
            ui.add_sized([150.0, 20.0], egui::Label::new(w::mono(&l.delta(h.delta), 14.0, color)));
            ui.label(w::mono(&l.ago(h.time, t), 12.0, p.mut1));
            let conf = tip.map(|tp| tp.saturating_sub(h.height) + 1).unwrap_or(0);
            ui.label(w::mono(&format!("#{} · {} {}", l.int(u64::from(h.height)), l.int(u64::from(conf)), l.t("conf.", "Best.")), 12.0, p.mut1));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(w::mono(&w::short(&h.txid, 10, 6), 12.0, p.acc));
            });
        });
        if let Some(base) = explorer
            && r.interact(Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
        {
            acts.push(Act::OpenUrl(explorer::tx_url(base, &h.txid)));
        }
        n += 1;
    }
    if n == 0 {
        ui.label(w::mono(l.t("Nothing yet.", "Noch nichts."), 12.5, p.mut1));
    }
}

fn row(ui: &mut Ui, p: &Palette, add: impl FnOnce(&mut Ui)) -> egui::Response {
    let id = ui.next_auto_id().with("row");
    let h = w::hover_memory(ui, id);
    let r = Frame::new()
        .fill(w::mix(Color32::TRANSPARENT, p.hover, h))
        .inner_margin(Margin::symmetric(4, 7))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(add);
        })
        .response;
    w::remember_hover(ui, id, ui.rect_contains_pointer(r.rect));
    ui.painter().hline(r.rect.x_range(), r.rect.bottom(), Stroke::new(1.0, p.line));
    r
}
