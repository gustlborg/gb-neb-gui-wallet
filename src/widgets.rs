//! Building blocks of the window: cards, section labels, tiles, badges, buttons, the QR code, the logo and the night
//! sky behind the balance.

use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, Frame, Margin, Mesh, Pos2, Rect, Response, RichText, Sense, Stroke,
    StrokeKind, Ui, Vec2, pos2, vec2,
};

use crate::theme::{Palette, display, mono_bold, mono_medium, sans_bold};

pub fn card<R>(ui: &mut Ui, p: &Palette, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new()
        .fill(p.card)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(3)
        .inner_margin(Margin::same(20))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// A section heading: `01 // BALANCE  wallet name`.
pub fn section(ui: &mut Ui, p: &Palette, number: &str, title: &str, sub: &str) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!("{number} // {}", title.to_uppercase()))
                .font(FontId::new(11.5, mono_medium()))
                .color(p.acc)
                .extra_letter_spacing(1.8),
        );
        if !sub.is_empty() {
            ui.add_space(6.0);
            ui.label(RichText::new(sub).font(FontId::new(11.5, FontFamily::Monospace)).color(p.mut1));
        }
    });
    ui.add_space(4.0);
}

pub fn key_label(p: &Palette, text: &str) -> RichText {
    RichText::new(text.to_uppercase()).font(FontId::new(10.5, mono_medium())).color(p.mut1).extra_letter_spacing(1.4)
}

pub fn big(p: &Palette, text: &str, size: f32) -> RichText {
    RichText::new(text).font(FontId::new(size, display())).color(p.ink)
}

pub fn mono(text: &str, size: f32, color: Color32) -> RichText {
    RichText::new(text).font(FontId::new(size, FontFamily::Monospace)).color(color)
}

pub fn strong(text: &str, color: Color32) -> RichText {
    RichText::new(text).font(FontId::new(15.0, sans_bold())).color(color)
}

/// A dashboard tile: label, large value with unit, small line below.
pub fn tile(ui: &mut Ui, p: &Palette, width: f32, k: &str, v: &str, unit: &str, sub: &str, v_color: Option<Color32>) {
    Frame::new().fill(p.card2).stroke(Stroke::new(1.0, p.line)).corner_radius(3).inner_margin(Margin::symmetric(12, 10)).show(
        ui,
        |ui| {
            ui.set_width(width - 26.0);
            ui.vertical(|ui| {
            ui.label(key_label(p, k));
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(RichText::new(v).font(FontId::new(28.0, display())).color(v_color.unwrap_or(p.ink)));
                if !unit.is_empty() {
                    ui.label(RichText::new(unit).font(FontId::new(13.0, mono_medium())).color(p.mut1));
                }
            });
            ui.label(mono(if sub.is_empty() { " " } else { sub }, 11.5, p.mut1));
            });
        },
    );
}

/// A small outlined label, drawn at its own size in any layout.
pub fn badge(ui: &mut Ui, text: &str, color: Color32) -> Response {
    let galley = ui.painter().layout_no_wrap(text.to_uppercase(), FontId::new(11.0, mono_medium()), color);
    let size = galley.size() + vec2(14.0, 8.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_stroke(rect, 2, Stroke::new(1.0, color.linear_multiply(0.7)), StrokeKind::Inside);
    ui.painter().galley_with_override_text_color(rect.center() - galley.size() / 2.0, galley, color);
    resp
}

/// A note with a coloured bar on the left.
pub fn note<R>(ui: &mut Ui, p: &Palette, color: Color32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let r = Frame::new().fill(p.card2).inner_margin(Margin { left: 16, right: 14, top: 11, bottom: 11 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui)
    });
    let rect = r.response.rect;
    ui.painter().rect_filled(Rect::from_min_size(rect.min, vec2(3.0, rect.height())), 0, color);
    r.inner
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Primary,
    Ghost,
    Danger,
    Small,
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let l = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color32::from_rgba_premultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

/// A button drawn here, so that it answers the mouse: under the pointer it lights up and gets an accent frame (with a
/// short fade), while pressed it darkens and its label moves down a pixel; keyboard focus shows a ring.
fn button(ui: &mut Ui, p: &Palette, text: &str, kind: Kind, enabled: bool, text_color: Option<Color32>) -> Response {
    let (font, ink, fill, border, hover_fill, hover_border, press_fill, min_h, pad) = match kind {
        Kind::Primary => (FontId::new(15.0, display()), p.acc_ink, p.acc, Color32::TRANSPARENT, p.acc_hi, p.acc_hi, p.acc.gamma_multiply(0.82), 38.0, 18.0),
        Kind::Ghost => (FontId::new(12.5, mono_medium()), p.ink2, p.card, p.line2, p.hover, p.acc, p.card2, 32.0, 13.0),
        Kind::Danger => (FontId::new(12.5, mono_medium()), p.bad, p.card, p.bad.gamma_multiply(0.6), mix(p.card, p.bad, 0.12), p.bad, mix(p.card, p.bad, 0.22), 32.0, 13.0),
        Kind::Small => (FontId::new(12.0, mono_medium()), p.ink2, p.card2, p.line2, p.hover, p.acc, p.card, 28.0, 10.0),
    };
    let ink = text_color.unwrap_or(ink);
    let label = if kind == Kind::Primary { text.to_uppercase() } else { text.to_owned() };
    let galley = ui.painter().layout_no_wrap(label, font, ink);
    let mut size = vec2(galley.size().x + 2.0 * pad, f32::max(min_h, galley.size().y + 12.0));
    if ui.layout().horizontal_justify() {
        size.x = size.x.max(ui.available_width());
    }
    let (rect, resp) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    let hover = ui.ctx().animate_bool_with_time(resp.id.with("hover"), enabled && resp.hovered(), 0.12);
    let pressed = enabled && resp.is_pointer_button_down_on();
    let painter = ui.painter();
    let mut fill = mix(fill, hover_fill, hover);
    let mut border = mix(border, hover_border, hover);
    if pressed {
        fill = press_fill;
        border = hover_border;
    }
    if !enabled {
        fill = fill.gamma_multiply(0.45);
        border = border.gamma_multiply(0.5);
    }
    let r = if pressed { rect.shrink(1.0) } else { rect };
    if kind == Kind::Primary && hover > 0.0 && !pressed {
        // a soft halo in the accent colour
        painter.rect_filled(r.expand(3.0 * hover), 5, p.acc.gamma_multiply(0.22 * hover));
    }
    painter.rect_filled(r, 2, fill);
    if border.a() > 0 {
        painter.rect_stroke(r, 2, Stroke::new(1.0, border), StrokeKind::Inside);
    }
    if resp.has_focus() {
        painter.rect_stroke(rect.expand(2.0), 3, Stroke::new(1.5, p.acc), StrokeKind::Outside);
    }
    let shift = if pressed { vec2(0.0, 1.0) } else { Vec2::ZERO };
    let text_ink = if enabled { ink } else { ink.gamma_multiply(0.55) };
    painter.galley_with_override_text_color(r.center() - galley.size() / 2.0 + shift, galley, text_ink);
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, text));
    resp
}

pub fn primary(ui: &mut Ui, p: &Palette, text: &str, enabled: bool) -> Response {
    button(ui, p, text, Kind::Primary, enabled, None)
}

pub fn ghost(ui: &mut Ui, p: &Palette, text: &str) -> Response {
    button(ui, p, text, Kind::Ghost, true, None)
}

pub fn danger(ui: &mut Ui, p: &Palette, text: &str) -> Response {
    button(ui, p, text, Kind::Danger, true, None)
}

pub fn small(ui: &mut Ui, p: &Palette, text: &str) -> Response {
    button(ui, p, text, Kind::Small, true, None)
}

pub fn small_enabled(ui: &mut Ui, p: &Palette, text: &str, enabled: bool) -> Response {
    button(ui, p, text, Kind::Small, enabled, None)
}

/// A two-way switch such as DARK / LIGHT. Returns true when `right` was chosen.
pub fn seg(ui: &mut Ui, p: &Palette, left: &str, right: &str, right_on: bool) -> Option<bool> {
    let mut out = None;
    // in a right-to-left row the buttons are placed from the right: give them in reverse
    let rtl = ui.layout().main_dir() == egui::Direction::RightToLeft;
    let order: [(usize, &str); 2] = if rtl { [(1, right), (0, left)] } else { [(0, left), (1, right)] };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for (i, label) in order {
            let on = (i == 1) == right_on;
            let galley = ui.painter().layout_no_wrap(label.to_uppercase(), FontId::new(11.0, mono_medium()), p.ink);
            let size = vec2(galley.size().x + 24.0, 26.0);
            let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
            let hover = ui.ctx().animate_bool_with_time(resp.id.with("hover"), resp.hovered() && !on, 0.12);
            let fill = if on { p.ink } else { mix(Color32::TRANSPARENT, p.hover, hover) };
            let ink = if on { p.bg } else { mix(p.mut1, p.ink, hover) };
            ui.painter().rect_filled(rect, 0, fill);
            ui.painter().rect_stroke(rect, 0, Stroke::new(1.0, if hover > 0.0 { mix(p.line2, p.acc, hover) } else { p.line2 }), StrokeKind::Inside);
            ui.painter().galley_with_override_text_color(rect.center() - galley.size() / 2.0, galley, ink);
            if resp.hovered() && !on {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if resp.clicked() && !on {
                out = Some(i == 1);
            }
        }
    });
    out
}

/// Remembers whether a block was under the pointer, so that it can be drawn lit in the next frame (a frame is drawn
/// before its own hover is known).
pub fn hover_memory(ui: &Ui, id: egui::Id) -> f32 {
    let was = ui.ctx().data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    ui.ctx().animate_bool_with_time(id.with("anim"), was, 0.12)
}

pub fn remember_hover(ui: &Ui, id: egui::Id, hovered: bool) {
    ui.ctx().data_mut(|d| d.insert_temp(id, hovered));
}

/// A tab of the top navigation: underlined in the accent colour when selected.
pub fn nav_tab(ui: &mut Ui, p: &Palette, text: &str, selected: bool) -> Response {
    let font = FontId::new(14.5, FontFamily::Proportional);
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, if selected { p.ink } else { p.mut1 });
    let size = galley.size() + vec2(18.0, 16.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let color = if selected || resp.hovered() { p.ink } else { p.mut1 };
    ui.painter().galley_with_override_text_color(rect.center() - galley.size() / 2.0, galley, color);
    let hover = ui.ctx().animate_bool_with_time(resp.id.with("hover"), resp.hovered() && !selected, 0.15);
    let line = Rect::from_min_max(pos2(rect.left() + 9.0, rect.bottom() - 2.0), pos2(rect.right() - 9.0, rect.bottom()));
    if selected {
        ui.painter().rect_filled(line, 0, p.acc);
    } else if hover > 0.0 {
        // the underline grows from the middle under the pointer
        let half = line.width() / 2.0 * hover;
        let r = Rect::from_min_max(pos2(line.center().x - half, line.top()), pos2(line.center().x + half, line.bottom()));
        ui.painter().rect_filled(r, 0, p.acc.gamma_multiply(0.6));
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// The address in groups of four for reading it aloud and comparing it.
pub fn grouped(address: &str) -> String {
    let chars: Vec<char> = address.chars().collect();
    chars.chunks(4).map(|c| c.iter().collect::<String>()).collect::<Vec<_>>().join(" ")
}

/// Short form: the first `head` and the last `tail` characters, e.g. `neb1qqqq…qqqqqq`.
pub fn short(address: &str, head: usize, tail: usize) -> String {
    if address.len() <= head + tail + 1 {
        return address.to_owned();
    }
    format!("{}…{}", &address[..head], &address[address.len() - tail..])
}

/// A small copy button that shows "copied" for a moment.
pub fn copy_button(ui: &mut Ui, p: &Palette, text: &str, label: &str, done: &str) {
    let id = ui.scope_id().with(("copy", text));
    let now = ui.input(|i| i.time);
    let shown = ui.ctx().data(|d| d.get_temp::<f64>(id)).is_some_and(|t| now - t < 1.6);
    let r = button(ui, p, if shown { done } else { label }, Kind::Small, true, shown.then_some(p.good));
    if r.clicked() {
        ui.ctx().copy_text(text.to_owned());
        ui.ctx().data_mut(|d| d.insert_temp(id, now));
    }
    if shown {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(400));
    }
}

/// The QR code of `data`, dark modules on white with a quiet zone (scanners need the light background).
pub fn qr(ui: &mut Ui, data: &str, size: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let Ok(code) = qrcode::QrCode::with_error_correction_level(data.as_bytes(), qrcode::EcLevel::M) else {
        return resp;
    };
    let n = code.width();
    let quiet = 3;
    let cell = size / (n + 2 * quiet) as f32;
    let painter = ui.painter();
    painter.rect_filled(rect, 4, Color32::WHITE);
    let colors = code.to_colors();
    let dark = Color32::from_rgb(10, 8, 22);
    for y in 0..n {
        for x in 0..n {
            if colors[y * n + x] == qrcode::Color::Dark {
                let min = rect.min + vec2((x + quiet) as f32 * cell, (y + quiet) as f32 * cell);
                painter.rect_filled(Rect::from_min_size(min, Vec2::splat(cell + 0.35)), 0, dark);
            }
        }
    }
    resp
}

/// The logo (violet ring, an N of nodes), loaded once.
pub fn logo(ctx: &egui::Context) -> egui::TextureHandle {
    let img = image::load_from_memory_with_format(include_bytes!("../assets/logo.png"), image::ImageFormat::Png)
        .expect("logo")
        .to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let color = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
    ctx.load_texture("logo", color, egui::TextureOptions::LINEAR)
}

/// A night sky as shapes inside `rect`: a violet and a turquoise nebula (a colour grid, so nothing
/// spills over the edges) and a field of stars. Built after the content is laid out, so that the sky has its size.
pub fn sky_shapes(rect: Rect, p: &Palette, seed: u32) -> Vec<egui::Shape> {
    let base = if p.dark { p.bg2 } else { p.card2 };
    let (vs, ts) = if p.dark { (0.30, 0.16) } else { (0.12, 0.08) };
    let c1 = rect.left_top() + vec2(rect.width() * 0.18, rect.height() * 0.15);
    let r1 = rect.width() * 0.55;
    let c2 = rect.right_bottom() - vec2(rect.width() * 0.10, rect.height() * 0.05);
    let r2 = rect.width() * 0.45;
    let color_at = |pt: Pos2| {
        let f1 = (1.0 - pt.distance(c1) / r1).clamp(0.0, 1.0);
        let f2 = (1.0 - pt.distance(c2) / r2).clamp(0.0, 1.0);
        mix(mix(base, p.acc, vs * f1), p.tess, ts * f2)
    };
    let nx = 48u32;
    let ny = ((nx as f32 * rect.height() / rect.width().max(1.0)).ceil() as u32).clamp(6, 48);
    let mut mesh = Mesh::default();
    for j in 0..=ny {
        for i in 0..=nx {
            let pt = pos2(rect.left() + rect.width() * i as f32 / nx as f32, rect.top() + rect.height() * j as f32 / ny as f32);
            mesh.colored_vertex(pt, color_at(pt));
        }
    }
    let w = nx + 1;
    for j in 0..ny {
        for i in 0..nx {
            let k = j * w + i;
            mesh.add_triangle(k, k + 1, k + w);
            mesh.add_triangle(k + 1, k + w + 1, k + w);
        }
    }
    let mut shapes = vec![egui::Shape::mesh(mesh)];
    let mut s = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
    let mut next = || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        (s % 10_000) as f32 / 10_000.0
    };
    let stars = (rect.area() / 2600.0) as usize;
    for _ in 0..stars.min(400) {
        let r = 0.4 + next() * next() * 1.3;
        let pos = pos2(rect.left() + r + next() * (rect.width() - 2.0 * r), rect.top() + r + next() * (rect.height() - 2.0 * r));
        let a = 0.15 + next() * 0.55;
        shapes.push(egui::Shape::circle_filled(pos, r, p.star.gamma_multiply(if p.dark { a } else { a * 0.35 })));
    }
    shapes.push(egui::epaint::RectShape::stroke(rect, 3, Stroke::new(1.0, p.line), StrokeKind::Inside).into());
    shapes
}

pub fn sky(painter: &egui::Painter, rect: Rect, p: &Palette, seed: u32) {
    painter.extend(sky_shapes(rect, p, seed));
}

/// Strength of a password: 0 (guessed at once) to 4 (very hard to guess), with four bars.
pub fn strength_bar(ui: &mut Ui, p: &Palette, score: u8, label: &str) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(160.0, 6.0), Sense::hover());
        let w = (rect.width() - 9.0) / 4.0;
        let color = match score {
            0 | 1 => p.bad,
            2 => p.warn,
            3 => p.good,
            _ => p.tess,
        };
        for i in 0..4u8 {
            let r = Rect::from_min_size(rect.min + vec2(i as f32 * (w + 3.0), 0.0), vec2(w, 6.0));
            ui.painter().rect_filled(r, CornerRadius::same(1), if i < score { color } else { p.line2 });
        }
        ui.label(mono(label, 12.0, color));
    });
}

pub fn mono_bold_text(text: &str, size: f32, color: Color32) -> RichText {
    RichText::new(text).font(FontId::new(size, mono_bold())).color(color)
}

/// The slot of a block as a chip, in the style of the explorer: KEPLER (violet) or TESS (teal).
pub fn slot_chip(ui: &mut Ui, p: &Palette, kepler: bool) -> Response {
    let (border, ink, name) = if kepler { (p.acc, p.acc_hi, "KEPLER") } else { (p.tess, p.tess, "TESS") };
    let mut job = egui::text::LayoutJob::default();
    job.append(name, 0.0, egui::TextFormat { font_id: FontId::new(11.0, mono_bold()), color: ink, extra_letter_spacing: 1.3, ..Default::default() });
    let galley = ui.painter().layout_job(job);
    let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + 30.0, 22.0), Sense::hover());
    ui.painter().rect_stroke(rect, 3, Stroke::new(1.0, border), StrokeKind::Inside);
    ui.painter().circle_filled(egui::pos2(rect.left() + 12.0, rect.center().y), 4.0, border);
    ui.painter().galley(egui::pos2(rect.left() + 22.0, rect.center().y - galley.size().y / 2.0), galley, ink);
    resp
}

/// A small ring of confirmations: a gold dot while the payment waits, else filled to `frac` in `color`.
pub fn conf_ring(ui: &mut Ui, p: &Palette, frac: f32, color: Color32, waiting: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
    let (c, r) = (rect.center(), 8.0);
    ui.painter().circle_stroke(c, r, Stroke::new(2.0, p.mut1.gamma_multiply(0.3)));
    if waiting {
        ui.painter().circle_filled(c, 3.0, p.mine);
        return resp;
    }
    let frac = frac.clamp(0.0, 1.0);
    if frac <= 0.0 {
        return resp;
    }
    let steps = ((40.0 * frac).ceil() as usize).max(2);
    let pts: Vec<egui::Pos2> = (0..=steps)
        .map(|i| {
            let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * frac * i as f32 / steps as f32;
            c + vec2(a.cos(), a.sin()) * r
        })
        .collect();
    ui.painter().add(egui::Shape::line(pts, Stroke::new(2.0, color)));
    resp
}

/// A round mark with an arrow: up-right for money that leaves, down-left for money that comes in.
pub fn dir_icon(ui: &mut Ui, out: bool, color: Color32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
    let c = rect.center();
    ui.painter().circle_filled(c, 15.0, color.gamma_multiply(0.14));
    let s = Stroke::new(2.0, color);
    let (from, to, h1, h2) = if out {
        (c + vec2(-5.0, 5.0), c + vec2(5.0, -5.0), vec2(-6.0, 0.0), vec2(0.0, 6.0))
    } else {
        (c + vec2(5.0, -5.0), c + vec2(-5.0, 5.0), vec2(6.0, 0.0), vec2(0.0, -6.0))
    };
    ui.painter().line_segment([from, to], s);
    ui.painter().line_segment([to, to + h1], s);
    ui.painter().line_segment([to, to + h2], s);
    resp
}

/// The colour of a contact's star, from its address: a changed address looks different at once.
pub fn address_color(p: &Palette, address: &str) -> Color32 {
    let sky = if p.dark { Color32::from_rgb(0x7c, 0xc4, 0xff) } else { Color32::from_rgb(0x2f, 0x6f, 0xb0) };
    let set = [p.acc, p.tess, p.mine, p.good, p.pending, sky];
    set[blake3::hash(address.as_bytes()).as_bytes()[0] as usize % set.len()]
}

/// A contact's star: glow, four rays, a white heart.
pub fn star_glyph(ui: &mut Ui, color: Color32, size: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let (c, r) = (rect.center(), size / 2.0);
    for (k, a) in [(1.0, 0.10), (0.7, 0.14), (0.45, 0.2)] {
        ui.painter().circle_filled(c, r * k, color.gamma_multiply(a));
    }
    let ray = r * 0.62;
    let w = r * 0.13;
    for (d, n) in [(vec2(0.0, -1.0), vec2(1.0, 0.0)), (vec2(1.0, 0.0), vec2(0.0, 1.0)), (vec2(0.0, 1.0), vec2(-1.0, 0.0)), (vec2(-1.0, 0.0), vec2(0.0, -1.0))] {
        ui.painter().add(egui::Shape::convex_polygon(vec![c + n * w, c + d * ray, c - n * w], color, Stroke::NONE));
    }
    ui.painter().circle_filled(c, r * 0.15, Color32::WHITE);
    resp
}

/// A row of buttons of which one is chosen (like DARK / LIGHT, for more than two). Returns the one clicked.
pub fn choice(ui: &mut Ui, p: &Palette, options: &[&str], selected: usize) -> Option<usize> {
    let mut out = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for (i, name) in options.iter().enumerate() {
            let on = i == selected;
            let galley = ui.painter().layout_no_wrap(name.to_string(), FontId::new(12.0, FontFamily::Monospace), p.ink);
            let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + 26.0, 32.0), Sense::click());
            let hover = resp.hovered() && !on;
            ui.painter().rect_filled(rect, 0, if on { p.ink } else if hover { p.hover } else { Color32::TRANSPARENT });
            ui.painter().rect_stroke(rect, 0, Stroke::new(1.0, p.line2), StrokeKind::Inside);
            ui.painter().galley_with_override_text_color(rect.center() - galley.size() / 2.0, galley, if on { p.bg } else if hover { p.ink } else { p.mut1 });
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                out = Some(i);
            }
        }
    });
    out
}
