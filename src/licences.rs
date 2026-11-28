//! The licences of everything built into the program, shown by the program itself. The download is the program alone,
//! and the licences of the libraries and fonts inside it (MIT, BSD, ISC, Apache-2.0, SIL OFL …) ask that every copy
//! carries their texts: so the texts travel inside the program and open from the start screen and from Settings → About.
//! `THIRD-PARTY-LICENSES.txt` is generated from the dependency tree (`cargo metadata`) and the licence files the crates
//! ship; fonts that a crate builds in without a licence file are listed with the copyright the font itself states.

use std::sync::LazyLock;

use eframe::egui::{self, Frame, Margin, RichText, Stroke};

use crate::{app::App, widgets as w};

/// The documents: title (English, German) and text.
const DOCS: [(&str, &str, &str); 3] = [
    ("This program and NEB · Apache-2.0", "Dieses Programm und NEB · Apache-2.0", include_str!("../LICENSE")),
    ("Fonts · NOTICE", "Schriften · NOTICE", include_str!("../NOTICE")),
    ("Libraries of other authors", "Bibliotheken anderer Autoren", include_str!("../THIRD-PARTY-LICENSES.txt")),
];

/// Columns a line is wrapped at in the window (for display only: the texts themselves are unchanged).
const WIDTH: usize = 100;

static LINES: LazyLock<Vec<Vec<String>>> = LazyLock::new(|| DOCS.iter().map(|d| wrap(d.2, WIDTH)).collect());

/// Splits `text` into lines of at most `width` characters: long lines break at a space where possible, and their
/// continuation keeps the indentation of the line. Tabs become four spaces.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let mut line: Vec<char> = raw.replace('\t', "    ").trim_end().chars().collect();
        let indent = line.iter().take_while(|c| **c == ' ').count().min(width / 2);
        while line.len() > width {
            let cut = line[indent + 1..=width].iter().rposition(|c| *c == ' ').map_or(width, |i| i + indent + 1);
            out.push(line[..cut].iter().collect::<String>().trim_end().to_owned());
            let rest = line[cut..].iter().copied().skip_while(|c| *c == ' ');
            line = std::iter::repeat_n(' ', indent).chain(rest).collect();
        }
        out.push(line.into_iter().collect());
    }
    out
}

impl App {
    /// The licence window, over any screen; `self.licences` names the open document.
    pub fn licences_modal(&mut self, ctx: &egui::Context) {
        let (p, l) = (self.p, self.l);
        let Some(doc) = self.licences else { return };
        let mut pick = None;
        let mut close = false;
        let screen = ctx.content_rect();
        let modal = egui::Modal::new(egui::Id::unique("licences"))
            .frame(Frame::new().fill(p.card).stroke(Stroke::new(1.0, p.line2)).corner_radius(4).inner_margin(Margin::same(24)))
            .show(ctx, |ui| {
                ui.set_width((screen.width() - 120.0).clamp(560.0, 860.0));
                ui.label(w::big(&p, l.t("LICENCES", "LIZENZEN"), 24.0));
                ui.label(RichText::new(l.t(
                    "NEB Wallet is free software under the Apache License 2.0. It is built with libraries and fonts of other authors; their licences ask that every copy of the program carries the texts below.",
                    "NEB Wallet ist freie Software unter der Apache License 2.0. Es enthält Bibliotheken und Schriften anderer Autoren; deren Lizenzen verlangen, dass jede Kopie des Programms die folgenden Texte mitbringt.",
                )).color(p.ink2));
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    for (i, d) in DOCS.iter().enumerate() {
                        if w::nav_tab(ui, &p, l.t(d.0, d.1), i == doc).clicked() {
                            pick = Some(i);
                        }
                    }
                });
                ui.add_space(6.0);
                let font = egui::FontId::new(12.0, egui::FontFamily::Monospace);
                let row = ui.ctx().fonts_mut(|f| f.row_height(&font));
                let lines = &LINES[doc];
                Frame::new().fill(p.card2).stroke(Stroke::new(1.0, p.line)).corner_radius(2).inner_margin(Margin::same(12)).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    egui::ScrollArea::both()
                        .id_salt(("licence-text", doc))
                        .auto_shrink([false; 2])
                        .max_height((screen.height() - 320.0).max(200.0))
                        .show_rows(ui, row, lines.len(), |ui, range| {
                            for line in &lines[range] {
                                ui.add(egui::Label::new(RichText::new(line).font(font.clone()).color(p.ink2)).wrap_mode(egui::TextWrapMode::Extend));
                            }
                        });
                });
                ui.add_space(12.0);
                if w::ghost(ui, &p, l.t("Close", "Schließen")).clicked() {
                    close = true;
                }
            });
        if close || modal.should_close() {
            self.licences = None;
        } else if pick.is_some() {
            self.licences = pick;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapping_keeps_every_character_and_the_width() {
        for (_, _, text) in DOCS {
            let lines = wrap(text, WIDTH);
            assert!(lines.iter().all(|x| x.chars().count() <= WIDTH));
            let words = |s: &str| s.replace('\t', "    ").split_whitespace().collect::<String>();
            assert_eq!(words(&lines.join("\n")), words(text));
        }
        assert_eq!(wrap("  aaa bbb ccc", 9), ["  aaa bbb", "  ccc"]);
        assert_eq!(wrap("abcdefghij", 4), ["abcd", "efgh", "ij"]);
    }

    #[test]
    fn the_texts_name_what_is_built_in() {
        assert!(DOCS[0].2.contains("Apache License"));
        assert!(DOCS[1].2.contains("SIL OPEN FONT LICENSE") && DOCS[1].2.contains("IBM Plex Mono"));
        assert!(DOCS[2].2.contains("eframe") && DOCS[2].2.contains("neb-wallet"));
    }
}
