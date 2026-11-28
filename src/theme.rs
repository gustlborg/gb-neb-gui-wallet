//! Colours and fonts: Anton for headings and large numbers, Archivo for text, IBM Plex Mono for addresses and figures;
//! violet for Kepler and the accent, turquoise for TESS, on a night sky.

use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Shadow, Stroke, TextStyle, Visuals,
};

use crate::config::Theme;

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub dark: bool,
    pub bg: Color32,
    pub bg2: Color32,
    pub card: Color32,
    pub card2: Color32,
    pub input: Color32,
    pub line: Color32,
    pub line2: Color32,
    pub hover: Color32,
    pub ink: Color32,
    pub ink2: Color32,
    pub mut1: Color32,
    pub mut2: Color32,
    /// Accent, the Kepler violet.
    pub acc: Color32,
    /// The accent under the mouse.
    pub acc_hi: Color32,
    pub acc_ink: Color32,
    /// TESS turquoise.
    pub tess: Color32,
    pub star: Color32,
    pub good: Color32,
    pub bad: Color32,
    pub warn: Color32,
    pub pending: Color32,
    /// This wallet's own payments (the token `--mine` of the explorer's style sheet).
    pub mine: Color32,
}

const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

pub const DARK: Palette = Palette {
    dark: true,
    bg: hex(0x05050b),
    bg2: hex(0x090a13),
    card: hex(0x0b0c16),
    card2: hex(0x0e1019),
    input: hex(0x0d0e18),
    line: hex(0x20222f),
    line2: hex(0x343749),
    hover: hex(0x11131f),
    ink: hex(0xeceefa),
    ink2: hex(0xc3c7db),
    mut1: hex(0x8f94ab),
    mut2: hex(0x5d6178),
    acc: hex(0x8a7dff),
    acc_hi: hex(0xa89fff),
    acc_ink: hex(0x0a0816),
    tess: hex(0x4fd1c5),
    star: hex(0xf4f2ff),
    good: hex(0x5fd08a),
    bad: hex(0xff6b7d),
    warn: hex(0xf2c14e),
    pending: hex(0xd7a8ff),
    mine: hex(0xffd27a),
};

pub const LIGHT: Palette = Palette {
    dark: false,
    bg: hex(0xf4f3fb),
    bg2: hex(0xecebf6),
    card: hex(0xffffff),
    card2: hex(0xf8f8fd),
    input: hex(0xffffff),
    line: hex(0xdcdbea),
    line2: hex(0xbcbad2),
    hover: hex(0xefeefa),
    ink: hex(0x17172a),
    ink2: hex(0x3c3d57),
    mut1: hex(0x6a6b86),
    mut2: hex(0x9a9bb4),
    acc: hex(0x5b4ee6),
    acc_hi: hex(0x4638cf),
    acc_ink: hex(0xffffff),
    tess: hex(0x0f8f83),
    star: hex(0x2a2468),
    good: hex(0x1d8f4e),
    bad: hex(0xd13a4e),
    warn: hex(0xb27a00),
    pending: hex(0x8d4bc4),
    mine: hex(0xa86b00),
};

pub fn palette(theme: Theme) -> Palette {
    match theme {
        Theme::Dark => DARK,
        Theme::Light => LIGHT,
    }
}

pub fn display() -> FontFamily {
    FontFamily::Name("display".into())
}
pub fn mono_medium() -> FontFamily {
    FontFamily::Name("mono-medium".into())
}
pub fn mono_bold() -> FontFamily {
    FontFamily::Name("mono-bold".into())
}
pub fn sans_bold() -> FontFamily {
    FontFamily::Name("sans-bold".into())
}

pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let mut add = |name: &str, bytes: &'static [u8]| {
        fonts.font_data.insert(name.to_owned(), Arc::new(FontData::from_static(bytes)));
    };
    add("anton", include_bytes!("../assets/fonts/Anton.ttf"));
    add("archivo", include_bytes!("../assets/fonts/Archivo-Regular.ttf"));
    add("archivo-semibold", include_bytes!("../assets/fonts/Archivo-SemiBold.ttf"));
    add("plex", include_bytes!("../assets/fonts/IBMPlexMono-Regular.ttf"));
    add("plex-medium", include_bytes!("../assets/fonts/IBMPlexMono-Medium.ttf"));
    add("plex-semibold", include_bytes!("../assets/fonts/IBMPlexMono-SemiBold.ttf"));
    // egui's own fonts stay behind ours for symbols the latin subsets do not have
    let fallback_prop = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let fallback_mono = fonts.families.get(&FontFamily::Monospace).cloned().unwrap_or_default();
    let chain = |first: &str, fallback: &[String]| {
        let mut v = vec![first.to_owned()];
        v.extend(fallback.iter().cloned());
        v
    };
    fonts.families.insert(FontFamily::Proportional, chain("archivo", &fallback_prop));
    fonts.families.insert(FontFamily::Monospace, chain("plex", &fallback_mono));
    fonts.families.insert(display(), chain("anton", &fallback_prop));
    fonts.families.insert(sans_bold(), chain("archivo-semibold", &fallback_prop));
    fonts.families.insert(mono_medium(), chain("plex-medium", &fallback_mono));
    fonts.families.insert(mono_bold(), chain("plex-semibold", &fallback_mono));
    ctx.set_fonts(fonts);
}

pub fn apply(ctx: &egui::Context, p: &Palette) {
    let mut style = (*ctx.global_style()).clone();
    ctx.options_mut(|o| o.theme_preference = if p.dark { egui::ThemePreference::Dark } else { egui::ThemePreference::Light });
    style.text_styles = [
        (TextStyle::Heading, FontId::new(26.0, display())),
        (TextStyle::Body, FontId::new(15.0, FontFamily::Proportional)),
        (TextStyle::Button, FontId::new(14.0, FontFamily::Proportional)),
        (TextStyle::Small, FontId::new(12.0, FontFamily::Proportional)),
        (TextStyle::Monospace, FontId::new(13.5, FontFamily::Monospace)),
    ]
    .into();
    style.spacing.item_spacing = egui::vec2(10.0, 8.0);
    style.spacing.button_padding = egui::vec2(14.0, 8.0);
    style.spacing.interact_size.y = 34.0;
    style.spacing.text_edit_width = 320.0;
    style.spacing.window_margin = Margin::same(20);

    let mut v = if p.dark { Visuals::dark() } else { Visuals::light() };
    v.panel_fill = p.bg;
    v.window_fill = p.card;
    v.window_stroke = Stroke::new(1.0, p.line2);
    v.window_corner_radius = CornerRadius::same(4);
    v.window_shadow = Shadow { offset: [0, 10], blur: 40, spread: 0, color: Color32::from_black_alpha(if p.dark { 115 } else { 26 }) };
    v.extreme_bg_color = p.input;
    v.text_edit_bg_color = Some(p.input);
    v.faint_bg_color = p.card2;
    v.code_bg_color = p.card2;
    v.hyperlink_color = p.acc;
    v.override_text_color = Some(p.ink);
    v.weak_text_color = Some(p.mut1);
    v.selection.bg_fill = p.acc.linear_multiply(0.35);
    v.selection.stroke = Stroke::new(1.0, p.acc);
    let r = CornerRadius::same(3);
    for (w, fill, stroke) in [
        (&mut v.widgets.noninteractive, p.card, p.line),
        (&mut v.widgets.inactive, p.card2, p.line2),
        (&mut v.widgets.hovered, p.hover, p.acc),
        (&mut v.widgets.active, p.hover, p.acc),
        (&mut v.widgets.open, p.hover, p.line2),
    ] {
        w.bg_fill = fill;
        w.weak_bg_fill = fill;
        w.bg_stroke = Stroke::new(1.0, stroke);
        w.corner_radius = r;
        w.expansion = 0.0;
    }
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.ink);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, p.ink2);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, p.ink);
    v.widgets.active.fg_stroke = Stroke::new(1.0, p.ink);
    style.visuals = v;
    ctx.all_styles_mut(|s| *s = style.clone());
}
