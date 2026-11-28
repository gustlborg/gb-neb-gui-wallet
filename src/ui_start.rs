//! The screens before a wallet is open: start, new wallet, restore, unlock, and the backup of a new key.

use std::path::PathBuf;

use eframe::egui::{self, Align, FontId, Layout, RichText, Ui, vec2};
use zeroize::{Zeroize, Zeroizing};

use crate::app::{App, BackupForm, CreateForm, Screen, UnlockForm, field_id};
use crate::widgets::{self as w, card};

/// The strength of a new password is shown as advice only: the user chooses.
/// A rough strength of a password from 0 to 4, shown as advice: the bits of a random password of the same length and
/// kinds of characters, less what repeats, runs like `abc` or `321`, and words of `inputs` (the wallet's name) give
/// away. It needs no word lists, so it can only underrate a password made of random words, never a short one.
pub fn password_score(pw: &str, inputs: &[&str]) -> u8 {
    let chars: Vec<char> = pw.chars().collect();
    if chars.is_empty() {
        return 0;
    }
    let mut pool = 0u32;
    if chars.iter().any(|c| c.is_ascii_lowercase()) {
        pool += 26;
    }
    if chars.iter().any(|c| c.is_ascii_uppercase()) {
        pool += 26;
    }
    if chars.iter().any(|c| c.is_ascii_digit()) {
        pool += 10;
    }
    if chars.iter().any(|c| c.is_ascii_punctuation() || *c == ' ') {
        pool += 33;
    }
    if chars.iter().any(|c| !c.is_ascii()) {
        pool += 64;
    }
    // characters that repeat or continue a run (aaa, abc, 321) add little
    let mut effective = 1.0f64;
    for w in chars.windows(2) {
        let (a, b) = (w[0] as i64, w[1] as i64);
        effective += if a == b || (a - b).abs() == 1 { 0.25 } else { 1.0 };
    }
    let lower = pw.to_lowercase();
    for word in inputs.iter().map(|w| w.trim().to_lowercase()).filter(|w| w.len() >= 3) {
        if lower.contains(&word) {
            effective -= word.chars().count() as f64 * 0.75;
        }
    }
    let bits = effective.max(1.0) * f64::from(pool.max(10)).log2();
    match bits {
        b if b < 28.0 => 1,
        b if b < 40.0 => 2,
        b if b < 60.0 => 3,
        _ => 4,
    }
}

/// Why a new password is not accepted yet, or `None` when it is. Any non-empty password is accepted (an empty one would
/// leave the file unencrypted).
pub fn password_problem(l: crate::i18n::L, pw: &str, repeat: &str) -> Option<&'static str> {
    if pw.is_empty() {
        Some(l.t("Choose a password.", "Wähle ein Passwort."))
    } else if repeat.is_empty() {
        Some(l.t("Repeat the password.", "Wiederhole das Passwort."))
    } else if pw != repeat {
        Some(l.t("The two passwords differ.", "Die beiden Passwörter sind verschieden."))
    } else {
        None
    }
}

/// The strength in words, as advice.
/// The secret key, laid out the same whether it is hidden or shown: the whole key in one line with a copy button,
/// then the sixteen groups of four for writing it down. Hidden, every character is a dot and the copy button is grey.
/// Returns true when "copy" was clicked.
pub fn secret_key_block(ui: &mut Ui, p: &crate::theme::Palette, l: crate::i18n::L, salt: &str, key: &str, revealed: bool) -> bool {
    let mut copy = false;
    ui.label(w::key_label(p, l.t("Secret key", "Geheimer Schlüssel")));
    ui.horizontal_wrapped(|ui| {
        let line = if revealed { key.to_owned() } else { "•".repeat(key.chars().count().max(64)) };
        ui.add(egui::Label::new(w::mono_bold_text(&line, 13.5, if revealed { p.ink } else { p.mut2 })).selectable(false));
        copy = w::small_enabled(ui, p, l.t("Copy", "Kopieren"), revealed).clicked();
    });
    ui.add_space(8.0);
    ui.label(w::key_label(p, l.t("To write down, in groups of four", "Zum Abschreiben, in Viererblöcken")));
    let groups: Vec<String> = key.as_bytes().chunks(4).map(|c| String::from_utf8_lossy(c).into_owned()).collect();
    egui::Grid::new(("secret-grid", salt)).num_columns(4).spacing([22.0, 8.0]).show(ui, |ui| {
        for (i, g) in groups.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.add(egui::Label::new(w::mono(&format!("{:>2}", i + 1), 11.0, p.mut2)).selectable(false));
                let text = if revealed { g.as_str() } else { "••••" };
                ui.add(egui::Label::new(w::mono_bold_text(text, 18.0, if revealed { p.ink } else { p.mut2 })).selectable(false));
            });
            if i % 4 == 3 {
                ui.end_row();
            }
        }
    });
    copy
}

pub fn strength_label(l: crate::i18n::L, score: u8) -> &'static str {
    match score {
        0 | 1 => l.t("very weak: easy to guess", "sehr schwach: leicht zu erraten"),
        2 => l.t("weak", "schwach"),
        3 => l.t("strong", "stark"),
        _ => l.t("very strong", "sehr stark"),
    }
}

/// Lays out a centred column of `width` on the night sky.
fn centered(ui: &mut Ui, p: crate::theme::Palette, width: f32, add: impl FnOnce(&mut Ui)) {
    let rect = ui.max_rect();
    w::sky(ui.painter(), rect, &p, 7);
    egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
        let avail = ui.available_width();
        let width = width.min(avail - 32.0);
        ui.add_space(36.0);
        ui.horizontal(|ui| {
            ui.add_space(((avail - width) / 2.0).max(0.0));
            ui.vertical(|ui| {
                ui.set_width(width);
                add(ui);
            });
        });
        ui.add_space(30.0);
    });
}

fn brand(ui: &mut Ui, app: &App) {
    let p = app.p;
    ui.vertical_centered(|ui| {
        if let Some(t) = &app.logo {
            ui.add(egui::Image::new(egui::load::SizedTexture::new(t.id(), vec2(78.0, 78.0))));
        }
        ui.add_space(6.0);
        ui.label(w::big(&p, "NEB WALLET", 40.0));
        ui.label(
            RichText::new(app.l.t("YOUR KEYS · YOUR COINS", "DEINE SCHLÜSSEL · DEINE COINS"))
                .font(FontId::new(10.5, crate::theme::mono_medium()))
                .color(p.acc)
                .extra_letter_spacing(3.4),
        );
    });
    ui.add_space(22.0);
}

fn footer(ui: &mut Ui, app: &mut App) {
    let (p, l) = (app.p, app.l);
    ui.add_space(14.0);
    ui.horizontal(|ui| {
        ui.label(w::mono(&format!("v{} · {} ·", env!("CARGO_PKG_VERSION"), l.t("no telemetry", "keine Telemetrie")), 11.5, p.mut2));
        // a link: the colour follows the pointer of the last frame
        let id = egui::Id::unique("licences-link");
        let color = w::mix(p.mut2, p.acc, w::hover_memory(ui, id));
        let link = ui.add(egui::Label::new(w::mono(l.t("Licences", "Lizenzen"), 11.5, color).underline()).selectable(false).sense(egui::Sense::click()));
        w::remember_hover(ui, id, link.hovered());
        if link.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if link.clicked() {
            app.licences = Some(0);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if let Some(light) = w::seg(ui, &p, "Dark", "Light", app.settings.theme == crate::config::Theme::Light) {
                app.set_theme(if light { crate::config::Theme::Light } else { crate::config::Theme::Dark });
            }
            ui.add_space(8.0);
            if let Some(de) = w::seg(ui, &p, "EN", "DE", l.de) {
                app.set_lang(if de { crate::config::Lang::De } else { crate::config::Lang::En });
            }
        });
    });
}

impl App {
    pub fn start_ui(&mut self, ui: &mut Ui) -> Option<Screen> {
        self.poll_start_tip();
        let (p, l) = (self.p, self.l);
        let tip = self.start_tip;
        let (node, testnet) = self.conn.as_ref().map_or((String::new(), false), |c| (c.node_label.clone(), c.network == crate::config::Network::Testnet));
        egui::Panel::bottom("start-live")
            .exact_size(36.0)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(p.bg2).inner_margin(egui::Margin::symmetric(28, 0)).stroke(egui::Stroke::new(1.0, p.line)))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 22.0;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 7.0;
                        let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), egui::Sense::hover());
                        let dot = if tip.is_some() { p.good } else { p.warn };
                        ui.painter().circle_filled(r.center(), 3.5, dot);
                        let name = if testnet { "NEB TESTNET" } else { "NEB MAINNET" };
                        ui.label(RichText::new(name).font(FontId::new(11.5, crate::theme::mono_bold())).color(dot).extra_letter_spacing(0.9));
                    });
                    if let Some(tp) = tip {
                        ui.label(w::mono(&format!("{} {}", l.t("Height", "Höhe"), l.int(u64::from(tp))), 12.0, p.ink2));
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            ui.label(w::mono(l.t("Next star", "Nächster Stern"), 12.0, p.mut1));
                            let kepler = (tp + 1) % 2 == 0;
                            ui.label(RichText::new(if kepler { "Kepler" } else { "TESS" }).font(FontId::new(12.0, crate::theme::mono_bold())).color(if kepler { p.acc_hi } else { p.tess }));
                        });
                    } else {
                        ui.label(w::mono(l.t("reading the chain …", "lese die Kette …"), 12.0, p.mut1));
                    }
                    ui.label(w::mono(&format!("Node {node}"), 12.0, p.mut1));
                });
            });
        egui::CentralPanel::default().frame(egui::Frame::new()).show(ui, |ui| self.start_body(ui)).inner
    }

    fn start_body(&mut self, ui: &mut Ui) -> Option<Screen> {
        let mut next = None;
        let mut open: Option<PathBuf> = None;
        let mut forget: Option<String> = None;
        centered(ui, self.p, 520.0, |ui| {
            let (p, l) = (self.p, self.l);
            brand(ui, self);
            if let Some(e) = &self.start_error {
                w::note(ui, &p, p.bad, |ui| ui.label(RichText::new(e).color(p.bad)));
                ui.add_space(10.0);
            }
            if !self.settings.wallets.is_empty() {
                card(ui, &p, |ui| {
                    w::section(ui, &p, "01", l.t("Your wallets", "Deine Wallets"), "");
                    for entry in &self.settings.wallets {
                        let exists = std::path::Path::new(&entry.path).is_file();
                        // the row's own click area comes first, so that the "Remove" button drawn on top of it gets
                        // its clicks; a click anywhere else on the row opens the wallet
                        let height = if exists { 60.0 } else { 76.0 };
                        let (rect, row) = ui.allocate_exact_size(vec2(ui.available_width(), height), egui::Sense::click());
                        let row_id = egui::Id::unique(("wallet-row", &entry.path));
                        let h = ui.ctx().animate_bool_with_time(row_id, exists && row.hovered(), 0.12);
                        ui.painter().rect_filled(rect, 2, w::mix(p.card2, p.hover, h));
                        ui.painter().rect_stroke(rect, 2, egui::Stroke::new(1.0, w::mix(p.line, p.acc, h)), egui::StrokeKind::Inside);
                        ui.scope_builder(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(14.0, 10.0))), |ui| {
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.add(egui::Label::new(w::strong(if entry.name.is_empty() { "wallet" } else { &entry.name }, p.ink)).selectable(false));
                                    ui.add(egui::Label::new(w::mono(&w::short(&entry.first_address, 12, 8), 12.5, p.mut1)).selectable(false));
                                    if !exists {
                                        ui.add(egui::Label::new(w::mono(l.t("file not found", "Datei nicht gefunden"), 11.5, p.bad)).selectable(false));
                                    }
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if exists {
                                        ui.label(w::mono("→", 16.0, w::mix(p.mut1, p.acc, h.max(0.6))));
                                        ui.add_space(6.0);
                                    }
                                    if w::ghost(ui, &p, l.t("Remove", "Entfernen"))
                                        .on_hover_text(l.t(
                                            "Removes the wallet from this list. The file stays where it is.",
                                            "Nimmt die Wallet aus dieser Liste. Die Datei bleibt, wo sie ist.",
                                        ))
                                        .clicked()
                                    {
                                        forget = Some(entry.path.clone());
                                    }
                                });
                            });
                        });
                        if exists && row.clicked() && forget.is_none() {
                            open = Some(PathBuf::from(&entry.path));
                        }
                        if exists && row.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        row.on_hover_text(&entry.path);
                        ui.add_space(8.0);
                    }
                });
                ui.add_space(12.0);
            }
            card(ui, &p, |ui| {
                w::section(ui, &p, if self.settings.wallets.is_empty() { "01" } else { "02" }, l.t("Start", "Start"), "");
                ui.add_space(4.0);
                ui.vertical_centered_justified(|ui| {
                    if w::primary(ui, &p, l.t("Create a new wallet", "Neue Wallet erstellen"), true).clicked() {
                        next = Some(Screen::Create(new_form(self, false)));
                    }
                    ui.add_space(4.0);
                    if w::ghost(ui, &p, l.t("Open a wallet file …", "Wallet-Datei öffnen …")).clicked()
                        && let Some(path) = rfd::FileDialog::new().set_directory(self.dirs.wallets()).pick_file()
                    {
                        open = Some(path);
                    }
                    if w::ghost(ui, &p, l.t("Restore from a secret key …", "Mit geheimem Schlüssel wiederherstellen …")).clicked() {
                        next = Some(Screen::Create(new_form(self, true)));
                    }
                });
                ui.add_space(6.0);
                ui.label(w::mono(
                    l.t(
                        "Wallet files of the official neb-wallet open here, and the other way round.",
                        "Wallet-Dateien der offiziellen neb-wallet lassen sich hier öffnen und umgekehrt.",
                    ),
                    11.5,
                    p.mut1,
                ));
            });
            footer(ui, self);
        });
        if let Some(path) = forget {
            self.settings.wallets.retain(|e| e.path != path);
            if self.settings.last_wallet == path {
                self.settings.last_wallet.clear();
            }
            self.save_settings();
        }
        if let Some(path) = open {
            self.start_error = None;
            self.open_path(path);
        }
        next
    }

    pub fn create_ui(&mut self, ui: &mut Ui, f: &mut CreateForm) -> Option<Screen> {
        let mut next = None;
        let ids = [field_id("create-pw1"), field_id("create-pw2"), field_id("create-secret")];
        let mut submit = false;
        centered(ui, self.p, 560.0, |ui| {
            let (p, l) = (self.p, self.l);
            brand(ui, self);
            card(ui, &p, |ui| {
                w::section(
                    ui,
                    &p,
                    "01",
                    if f.restore { l.t("Restore a wallet", "Wallet wiederherstellen") } else { l.t("New wallet", "Neue Wallet") },
                    "",
                );
                ui.add_space(6.0);
                let width = ui.available_width();
                ui.label(w::key_label(&p, l.t("Name", "Name")));
                ui.add(egui::TextEdit::singleline(&mut f.name).desired_width(width).margin(egui::Margin::symmetric(10, 8)));
                ui.add_space(6.0);
                ui.label(w::key_label(&p, l.t("Folder", "Ordner")));
                ui.horizontal(|ui| {
                    let folder = f.folder.display().to_string();
                    ui.allocate_ui_with_layout(vec2(width - 110.0, 22.0), Layout::left_to_right(Align::Center), |ui| {
                        ui.add(egui::Label::new(w::mono(&folder, 12.5, p.ink2)).truncate()).on_hover_text(&folder);
                    });
                    if w::ghost(ui, &p, l.t("Change …", "Ändern …")).clicked()
                        && let Some(d) = rfd::FileDialog::new().set_directory(&f.folder).pick_folder()
                    {
                        f.folder = d;
                    }
                });
                if f.restore {
                    ui.add_space(6.0);
                    ui.label(w::key_label(&p, l.t("Secret key (64 hex characters)", "Geheimer Schlüssel (64 Hex-Zeichen)")));
                    ui.add(
                        egui::TextEdit::singleline(&mut *f.secret)
                            .id(ids[2])
                            .password(true)
                            .font(FontId::new(13.0, egui::FontFamily::Monospace))
                            .desired_width(width)
                            .margin(egui::Margin::symmetric(10, 8)),
                    );
                    let cleaned: Zeroizing<String> = Zeroizing::new(f.secret.chars().filter(|c| !c.is_whitespace()).collect());
                    match crate::keyfile::parse_secret(&cleaned) {
                        Some(k) => {
                            let addr = crate::keyfile::Secrets::from_secret(k).infos()[0].address.clone();
                            ui.label(w::mono(l.t("This key belongs to the address:", "Dieser Schlüssel gehört zur Adresse:"), 12.0, p.mut1));
                            ui.label(w::mono_bold_text(&w::grouped(&addr), 13.0, p.good));
                            ui.label(w::mono(l.t("Compare it with the address you expect before you restore.", "Vergleiche sie mit der Adresse, die du erwartest, bevor du wiederherstellst."), 11.5, p.mut1));
                        }
                        None if !cleaned.is_empty() => {
                            ui.label(w::mono(&format!("{} / 64", cleaned.len()), 12.0, if cleaned.len() > 64 { p.bad } else { p.mut1 }));
                        }
                        None => {}
                    }
                }
                ui.add_space(6.0);
                ui.label(w::key_label(&p, l.t("Password", "Passwort")));
                ui.add(egui::TextEdit::singleline(&mut *f.pw1).id(ids[0]).password(true).desired_width(width).margin(egui::Margin::symmetric(10, 8)));
                let score = password_score(&f.pw1, &[&f.name, "neb", "wallet"]);
                if !f.pw1.is_empty() {
                    w::strength_bar(ui, &p, score.max(1), strength_label(l, score));
                }
                ui.add_space(4.0);
                ui.label(w::key_label(&p, l.t("Repeat password", "Passwort wiederholen")));
                let r = ui.add(egui::TextEdit::singleline(&mut *f.pw2).id(ids[1]).password(true).desired_width(width).margin(egui::Margin::symmetric(10, 8)));
                let mismatch = !f.pw2.is_empty() && *f.pw1 != *f.pw2;
                if mismatch {
                    ui.label(w::mono(l.t("the passwords differ", "die Passwörter sind verschieden"), 12.0, p.bad));
                }
                ui.add_space(8.0);
                ui.checkbox(
                    &mut f.understood,
                    l.t(
                        "I understand: the password encrypts the key file. Nobody can reset or recover it.",
                        "Ich habe verstanden: Das Passwort verschlüsselt die Schlüsseldatei. Niemand kann es zurücksetzen oder wiederherstellen.",
                    ),
                );
                let pw_problem = password_problem(l, &f.pw1, &f.pw2);
                let ok_secret = !f.restore || crate::keyfile::parse_secret(&f.secret.chars().filter(|c| !c.is_whitespace()).collect::<String>()).is_some();
                // the first thing that keeps the button grey, said in words
                let why: Option<&str> = if f.name.trim().is_empty() {
                    Some(l.t("Give the wallet a name.", "Gib der Wallet einen Namen."))
                } else if !ok_secret {
                    Some(l.t("Enter the secret key: 64 hexadecimal characters.", "Gib den geheimen Schlüssel ein: 64 Hex-Zeichen."))
                } else if pw_problem.is_some() {
                    pw_problem
                } else if !f.understood {
                    Some(l.t("Tick the box above to confirm.", "Bestätige oben mit dem Häkchen."))
                } else {
                    None
                };
                let ready = why.is_none() && !f.busy;
                if let Some(e) = &f.error {
                    ui.add_space(6.0);
                    w::note(ui, &p, p.bad, |ui| ui.label(RichText::new(e).color(p.bad)));
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let label = if f.busy {
                        l.t("Working …", "Arbeite …")
                    } else if f.restore {
                        l.t("Restore wallet", "Wallet wiederherstellen")
                    } else {
                        l.t("Create wallet", "Wallet erstellen")
                    };
                    if w::primary(ui, &p, label, ready).clicked() || (ready && r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))) {
                        submit = true;
                    }
                    if !f.busy && w::ghost(ui, &p, l.t("Back", "Zurück")).clicked() {
                        next = Some(Screen::Start);
                    }
                });
                if let Some(why) = why {
                    ui.add_space(4.0);
                    ui.label(w::mono(why, 12.0, p.warn));
                }
            });
            footer(ui, self);
        });
        if submit {
            f.error = None;
            self.create_wallet(f, &ids);
        }
        if next.is_some() {
            for id in ids {
                crate::app::forget_field(&self.ctx, id);
            }
            f.pw1.zeroize();
            f.pw2.zeroize();
            f.secret.zeroize();
        }
        next
    }

    pub fn unlock_ui(&mut self, ui: &mut Ui, f: &mut UnlockForm) -> Option<Screen> {
        let mut next = None;
        let id = field_id("unlock-pw");
        let mut submit = false;
        centered(ui, self.p, 480.0, |ui| {
            let (p, l) = (self.p, self.l);
            brand(ui, self);
            card(ui, &p, |ui| {
                let key = f.path.display().to_string();
                let name = self.settings.wallet_entry(&key).map(|e| e.name.clone()).unwrap_or_default();
                w::section(ui, &p, "01", l.t("Unlock", "Entsperren"), &name);
                ui.label(w::mono(&key, 11.5, p.mut1));
                ui.add_space(8.0);
                ui.label(w::key_label(&p, l.t("Password", "Passwort")));
                let r = ui.add(
                    egui::TextEdit::singleline(&mut *f.pw)
                        .id(id)
                        .password(true)
                        .desired_width(ui.available_width())
                        .margin(egui::Margin::symmetric(10, 8)),
                );
                if !f.busy && !r.has_focus() && f.pw.is_empty() {
                    r.request_focus();
                }
                if let Some(e) = &f.error {
                    ui.label(w::mono(e, 12.0, p.bad));
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let ready = !f.pw.is_empty() && !f.busy;
                    let label = if f.busy { l.t("Checking …", "Prüfe …") } else { l.t("Unlock", "Entsperren") };
                    if w::primary(ui, &p, label, ready).clicked() || (ready && r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))) {
                        submit = true;
                    }
                    if !f.busy && w::ghost(ui, &p, l.t("Other wallet", "Andere Wallet")).clicked() {
                        next = Some(Screen::Start);
                    }
                });
            });
            footer(ui, self);
        });
        if submit {
            f.busy = true;
            f.error = None;
            let pw = Zeroizing::new(std::mem::take(&mut *f.pw));
            self.unlock(f.path.clone(), pw, id);
        }
        if next.is_some() {
            crate::app::forget_field(&self.ctx, id);
            f.pw.zeroize();
        }
        next
    }

    pub fn backup_ui(&mut self, ui: &mut Ui, f: &mut BackupForm) -> Option<Screen> {
        let mut next = None;
        let mut confirmed = false;
        let mut save_copy = false;
        let mut show_folder = false;
        let mut copy = false;
        centered(ui, self.p, 640.0, |ui| {
            let (p, l) = (self.p, self.l);
            card(ui, &p, |ui| {
                w::section(ui, &p, "01", l.t("Back up your key", "Schlüssel sichern"), l.t("before the first coin arrives", "bevor die erste Münze kommt"));
                ui.label(l.t(
                    "This key is the only way to your coins. Write it on paper or copy it into a password manager, and keep it in a safe place. Together with the wallet file and its password it is your backup.",
                    "Dieser Schlüssel ist der einzige Weg zu deinen Coins. Schreib ihn auf Papier oder kopiere ihn in einen Passwort-Manager und bewahre ihn sicher auf. Zusammen mit Wallet-Datei und Passwort ist er dein Backup.",
                ));
                ui.add_space(4.0);
                w::note(ui, &p, p.warn, |ui| {
                    ui.label(RichText::new(l.t(
                        "Never photograph it, never type it into a website, chat or cloud document. Anyone who has it can take the coins.",
                        "Nie fotografieren, nie in Webseiten, Chats oder Cloud-Dokumente tippen. Wer ihn hat, kann die Coins nehmen.",
                    )).color(p.ink2));
                });
                ui.add_space(10.0);
                copy = secret_key_block(ui, &p, l, "backup", &f.secret, f.revealed);
                ui.label(w::mono(
                    l.t(
                        "A copied key belongs in a password manager or an encrypted file, never in a chat or a cloud note. The clipboard is cleared after 60 s.",
                        "Ein kopierter Schlüssel gehört in einen Passwort-Manager oder eine verschlüsselte Datei, nie in einen Chat oder eine Cloud-Notiz. Die Zwischenablage wird nach 60 s geleert.",
                    ),
                    11.5,
                    p.mut1,
                ));
                ui.add_space(8.0);
                ui.label(w::mono(l.t("Write the address next to it: a restore must lead to this address.", "Schreib die Adresse dazu: Eine Wiederherstellung muss zu dieser Adresse führen."), 12.0, p.mut1));
                ui.label(w::mono_bold_text(&w::grouped(&f.address), 13.0, p.ink2));
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if !f.revealed {
                        if w::primary(ui, &p, l.t("Reveal", "Aufdecken"), true).clicked() {
                            f.revealed = true;
                        }
                    } else {
                        if w::primary(ui, &p, l.t("I made the backup", "Backup erstellt"), true).clicked() {
                            confirmed = true;
                        }
                        if w::ghost(ui, &p, l.t("Hide", "Verbergen")).clicked() {
                            f.revealed = false;
                        }
                    }
                });
                if !f.revealed {
                    ui.label(w::mono(l.t("Make sure nobody can see your screen.", "Achte darauf, dass niemand deinen Bildschirm sieht."), 12.0, p.mut1));
                }
                ui.add_space(14.0);
                ui.separator();
                ui.label(w::key_label(&p, l.t("Wallet file", "Wallet-Datei")));
                ui.label(w::mono(
                    l.t(
                        "The file holds the key, encrypted with your password. A copy of it plus the password is a second backup.",
                        "Die Datei enthält den Schlüssel, verschlüsselt mit deinem Passwort. Eine Kopie davon plus Passwort ist ein zweites Backup.",
                    ),
                    11.5,
                    p.mut1,
                ));
                ui.horizontal_wrapped(|ui| {
                    show_folder = w::ghost(ui, &p, l.t("Show folder", "Ordner anzeigen")).clicked();
                    save_copy |= w::ghost(ui, &p, l.t("Export wallet file …", "Wallet-Datei exportieren …")).clicked();
                });
                ui.add_space(10.0);
                if w::ghost(ui, &p, l.t("Later (the wallet reminds you)", "Später (die Wallet erinnert dich)")).clicked() {
                    next = Some(Screen::Main);
                }
            });
        });
        if save_copy {
            self.save_wallet_copy();
        }
        if show_folder {
            self.show_wallet_folder();
        }
        if copy {
            let secret = f.secret.clone();
            self.copy_secret(&secret);
        }
        if confirmed {
            self.set_backup_confirmed(true);
            next = Some(Screen::Main);
        }
        if next.is_some() {
            f.secret.zeroize();
        }
        next
    }

    /// Copies the (encrypted) wallet file to a place the user chooses, e.g. a USB stick.
    pub fn save_wallet_copy(&mut self) {
        let Some(s) = &self.session else { return };
        if !s.encrypted {
            let msg = self.l.t("Encrypt the wallet file first: a copy of a plain file puts the keys in clear on the copy.", "Erst die Wallet-Datei verschlüsseln: Eine Kopie der Klartextdatei legt die Schlüssel offen auf die Kopie.").to_string();
            if let Some(s) = &mut self.session {
                s.settings_error = Some(msg);
            }
            return;
        }
        let name = s.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "wallet.wallet".into());
        let ext = s.path.extension().map(|e| e.to_string_lossy().into_owned()).filter(|e| !e.is_empty()).unwrap_or_else(|| "wallet".into());
        let Some(target) = rfd::FileDialog::new()
            .set_file_name(format!("backup-{name}"))
            .add_filter("NEB wallet", &[ext.as_str()])
            .add_filter("All files", &["*"])
            .save_file()
        else {
            return;
        };
        let target = with_extension(target, &ext);
        let r = std::fs::read(&s.path)
            .map_err(|e| e.to_string())
            .and_then(|bytes| crate::keyfile::write_private_atomic(&target, &bytes).map_err(|e| e.to_string()));
        self.start_error = match r {
            Ok(()) => None,
            Err(e) => Some(format!("{}: {e}", target.display())),
        };
        if let Some(s) = &mut self.session {
            s.settings_error = self.start_error.clone();
        }
    }
}

pub fn new_form(app: &App, restore: bool) -> CreateForm {
    CreateForm {
        restore,
        name: app.l.t("My wallet", "Meine Wallet").into(),
        folder: app.dirs.wallets(),
        secret: Zeroizing::new(String::with_capacity(256)),
        pw1: Zeroizing::new(String::with_capacity(256)),
        pw2: Zeroizing::new(String::with_capacity(256)),
        understood: false,
        error: None,
        busy: false,
    }
}

/// The file dialogs of some desktops drop the extension of the suggested name when the user types a new one: a name
/// without any extension gets `ext` back; a name with an extension of the user's choice keeps it.
fn with_extension(path: PathBuf, ext: &str) -> PathBuf {
    if path.extension().is_some_and(|e| !e.is_empty()) { path } else { path.with_extension(ext) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_strength_is_a_fair_hint() {
        assert_eq!(password_score("", &[]), 0);
        assert!(password_score("1", &[]) <= 1);
        assert!(password_score("aaaaaaaaaaaa", &[]) <= 1);
        assert!(password_score("123456789", &[]) <= 1);
        assert!(password_score("Wallet2026", &[]) <= 3);
        assert!(password_score("my-wallet-pw", &["my-wallet"]) < password_score("q7#Lp2vX9!kR", &["my-wallet"]));
        assert_eq!(password_score("violet harbor seven lantern", &[]), 4);
        assert_eq!(password_score("q7#Lp2vX9!kRw4Z", &[]), 4);
    }

    #[test]
    fn an_export_keeps_or_gets_an_extension() {
        assert_eq!(with_extension(PathBuf::from("/a/backup-w"), "wallet"), PathBuf::from("/a/backup-w.wallet"));
        assert_eq!(with_extension(PathBuf::from("/a/backup-w.wallet"), "wallet"), PathBuf::from("/a/backup-w.wallet"));
        assert_eq!(with_extension(PathBuf::from("/a/wallet.txt"), "wallet"), PathBuf::from("/a/wallet.txt"));
    }
}
