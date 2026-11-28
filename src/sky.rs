//! The sky of the overview, in the picture language of the NEB explorer: the mempool is a nebula, every recent block
//! a star (Kepler violet, TESS teal; its size the transactions, its glow and the dots around it the training shares,
//! its planets the payments). This wallet adds its own: a payment that waits is a gold light in the nebula, flies into
//! the star of the block that takes it and circles it there, with a ring that fills with the confirmations; a payment
//! to this wallet is a green planet. In the nebula a proto-star grows from the last block on; its ring is the time
//! against the target of 60 s and its colour the next slot.
//!
//! Cost: everything soft (background, nebula, glows) is drawn once into textures, a frame is a few textured quads and
//! small shapes. Frames are asked for only while the sky is on screen: at most 30 a second (Full) or 10 (Calm) while
//! the window is in front, 4 when it is behind, none when it is minimised; Off draws a still picture once a second.
//! The chain is read once per new block (`getblockhash` + `getblock`), in the regular refresh.

use std::collections::{BTreeSet, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{
    self, Align2, Color32, ColorImage, FontFamily, FontId, Galley, Mesh, Painter, Pos2, Rect, Sense, Shape, Stroke,
    TextureHandle, TextureOptions, Ui, Vec2, emath::Rot2, pos2, vec2,
};
use eframe::epaint::{CubicBezierShape, PathShape, PathStroke};

use crate::config::Motion;
use crate::i18n::L;
use crate::theme::{mono_bold, mono_medium};

/// Blocks read and kept (one more than shown, for the one that glides out).
pub const KEEP: u32 = 9;
const SHOWN: usize = 8;
const TRANSITION: f64 = 2.6;
const TARGET_SECS: f64 = 60.0;

const fn rgb(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}
// The sky is always night, also in the light theme: its colours are the dark ones of the explorer.
const K: Color32 = rgb(0x8a7dff);
const K2: Color32 = rgb(0xb4acff);
const T: Color32 = rgb(0x4fd1c5);
const T2: Color32 = rgb(0x8ee6dc);
const MINE: Color32 = rgb(0xffd27a);
const GOOD: Color32 = rgb(0x5fd08a);
const INK: Color32 = rgb(0xeceefa);
const INK2: Color32 = rgb(0xc3c7db);
const MUT: Color32 = rgb(0x8f94ab);
const LINE: Color32 = rgb(0x20222f);

/// One block, as far as the sky needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Star {
    pub height: u32,
    /// Block time (unix seconds).
    pub time: u64,
    /// Transactions besides the coinbase.
    pub txs: u16,
    pub shares: u16,
    /// Holds a payment of this wallet.
    pub sent: bool,
    /// Pays to an address of this wallet (other than its own payments' change and the coinbase).
    pub received: bool,
    /// Its coinbase pays to an address of this wallet.
    pub mined: bool,
}

impl Star {
    pub fn kepler(&self) -> bool {
        self.height % 2 == 0
    }

    pub fn from_block(height: u32, block: &neb_chain::Block, locks: &BTreeSet<[u8; 32]>, own: &BTreeSet<[u8; 32]>) -> Star {
        let mut s = Star {
            height,
            time: u64::from(block.header.time),
            txs: 0,
            shares: u16::try_from(block.shares.len()).unwrap_or(u16::MAX),
            sent: false,
            received: false,
            mined: false,
        };
        for tx in &block.txs {
            let ours = tx.outputs.iter().any(|o| locks.contains(&o.lock_data));
            if tx.is_coinbase() {
                s.mined |= ours;
                continue;
            }
            s.txs = s.txs.saturating_add(1);
            if own.contains(&tx.txid()) {
                s.sent = true;
            } else if ours {
                s.received = true;
            }
        }
        s
    }
}

struct Textures {
    glow: TextureHandle,
    nebula: TextureHandle,
    bg: TextureHandle,
    bg_px: [usize; 2],
}

/// The recent blocks and what is drawn of them.
#[derive(Default)]
pub struct Sky {
    /// Newest first.
    pub stars: VecDeque<Star>,
    /// When the newest star arrived alone (it glides in from the nebula).
    arrived: Option<f64>,
    tex: Option<Textures>,
}

/// What the wallet knows beside the blocks.
pub struct Mine {
    /// Payments of this wallet that wait for a block.
    pub waiting: usize,
    pub tip: u32,
}

fn hash(n: u32) -> u32 {
    let mut x = n.wrapping_mul(2_654_435_761);
    x ^= x >> 15;
    x = x.wrapping_mul(2_246_822_519);
    x ^ (x >> 13)
}

struct Rng(u32);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 = ((u64::from(self.0) * 16807) % 2_147_483_647) as u32;
        self.0 as f32 / 2_147_483_647.0
    }
}

fn ease(p: f64) -> f32 {
    (if p < 0.5 { 4.0 * p * p * p } else { 1.0 - (-2.0 * p + 2.0).powi(3) / 2.0 }) as f32
}

/// `c` added on top (premultiplied colour with zero alpha: the GPU adds it), scaled by `k`.
fn additive(c: Color32, k: f32) -> Color32 {
    let f = |v: u8| (f32::from(v) * k).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_premultiplied(f(c.r()), f(c.g()), f(c.b()), 0)
}

fn with_alpha(c: Color32, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (a.clamp(0.0, 1.0) * 255.0) as u8)
}

fn glow_image() -> ColorImage {
    let n = 64usize;
    let mut px = Vec::with_capacity(n * n);
    for y in 0..n {
        for x in 0..n {
            let dx = (x as f32 + 0.5) / n as f32 * 2.0 - 1.0;
            let dy = (y as f32 + 0.5) / n as f32 * 2.0 - 1.0;
            let d = (dx * dx + dy * dy).sqrt();
            let a = if d < 0.18 {
                0.8 - 0.4 * d / 0.18
            } else if d < 0.5 {
                0.4 - 0.31 * (d - 0.18) / 0.32
            } else {
                (0.09 * (1.0 - (d - 0.5) / 0.5)).max(0.0)
            };
            let v = (a * 255.0) as u8;
            px.push(Color32::from_rgba_premultiplied(v, v, v, v));
        }
    }
    ColorImage::new([n, n], px)
}

fn nebula_image() -> ColorImage {
    let n = 256usize;
    let r = n as f32 / 2.0;
    let mut rgb = vec![[0f32; 3]; n * n];
    let mut rng = Rng(7);
    let mut clouds = Vec::new();
    for i in 0..34 {
        let a = rng.next() * std::f32::consts::TAU;
        let d = rng.next().sqrt() * r * 0.7;
        let rad = r * (0.18 + rng.next() * 0.32);
        let col = match i % 3 {
            0 => [79.0, 209.0, 197.0],
            1 => [138.0, 125.0, 255.0],
            _ => [200.0, 196.0, 255.0],
        };
        clouds.push((r + a.cos() * d, r + a.sin() * d, rad, col, 0.10 + rng.next() * 0.10));
    }
    let mut px = Vec::with_capacity(n * n);
    for y in 0..n {
        for x in 0..n {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let dc = ((fx - r * 0.8).powi(2) + (fy - r * 0.8).powi(2)).sqrt() / r;
            let t = dc.min(1.0);
            let c = &mut rgb[y * n + x];
            *c = [42.0 + (11.0 - 42.0) * t, 36.0 + (10.0 - 36.0) * t, 96.0 + (28.0 - 96.0) * t];
            for (cx, cy, rad, col, k) in &clouds {
                let d = ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt() / rad;
                if d < 1.0 {
                    let w = k * (1.0 - d);
                    for j in 0..3 {
                        c[j] += col[j] * w;
                    }
                }
            }
            let edge = ((fx - r).powi(2) + (fy - r).powi(2)).sqrt();
            let a = (r - 1.0 - edge).clamp(0.0, 1.0);
            let to = |v: f32| (v.min(255.0) * a) as u8;
            px.push(Color32::from_rgba_premultiplied(to(c[0]), to(c[1]), to(c[2]), (a * 255.0) as u8));
        }
    }
    ColorImage::new([n, n], px)
}

fn background_image(w: usize, h: usize, ppp: f32) -> ColorImage {
    let mut px = vec![[0f32; 3]; w * h];
    let (wf, hf) = (w as f32, h as f32);
    for y in 0..h {
        let t = y as f32 / hf;
        for x in 0..w {
            let mut c = [8.0 + (5.0 - 8.0) * t, 8.0 + (5.0 - 8.0) * t, 26.0 + (11.0 - 26.0) * t];
            let (fx, fy) = (x as f32, y as f32);
            let dv = ((fx - wf * 0.08).powi(2) + (fy - hf * 0.45).powi(2)).sqrt() / (wf * 0.45);
            if dv < 1.0 {
                let k = 0.22 * (1.0 - dv);
                c = [c[0] + (70.0 - c[0]) * k, c[1] + (58.0 - c[1]) * k, c[2] + (170.0 - c[2]) * k];
            }
            let dt = ((fx - wf * 0.9).powi(2) + (fy - hf * 0.95).powi(2)).sqrt() / (wf * 0.35);
            if dt < 1.0 {
                let k = 0.12 * (1.0 - dt);
                c = [c[0] + (40.0 - c[0]) * k, c[1] + (150.0 - c[1]) * k, c[2] + (140.0 - c[2]) * k];
            }
            px[y * w + x] = c;
        }
    }
    let mut rng = Rng(11);
    for _ in 0..170 {
        let a = 0.12 + rng.next() * 0.5;
        let r = if rng.next() < 0.9 { 0.6 } else { 1.1 } * ppp;
        let (cx, cy) = (rng.next() * wf, rng.next() * hf);
        let reach = r.ceil() as i64 + 1;
        for yy in (cy as i64 - reach).max(0)..(cy as i64 + reach + 1).min(h as i64) {
            for xx in (cx as i64 - reach).max(0)..(cx as i64 + reach + 1).min(w as i64) {
                let d = ((xx as f32 + 0.5 - cx).powi(2) + (yy as f32 + 0.5 - cy).powi(2)).sqrt();
                let cover = (r + 0.5 - d).clamp(0.0, 1.0) * a;
                let c = &mut px[yy as usize * w + xx as usize];
                for (j, v) in [236.0, 238.0, 250.0].into_iter().enumerate() {
                    c[j] += (v - c[j]) * cover;
                }
            }
        }
    }
    ColorImage::new([w, h], px.into_iter().map(|c| Color32::from_rgb(c[0] as u8, c[1] as u8, c[2] as u8)).collect())
}

/// A text with letter spacing (the section heads of the explorer).
fn spaced(painter: &Painter, text: &str, font: FontId, color: Color32, spacing: f32) -> Arc<Galley> {
    let mut job = egui::text::LayoutJob::default();
    job.append(text, 0.0, egui::TextFormat { font_id: font, color, extra_letter_spacing: spacing, ..Default::default() });
    painter.layout_job(job)
}

fn age(l: L, secs: u64) -> String {
    let core = if secs < 60 { format!("{secs} s") } else { format!("{}m {}s", secs / 60, secs % 60) };
    if l.de { format!("vor {core}") } else { format!("{core} ago") }
}

fn arc(center: Pos2, r: f32, from: f32, frac: f32) -> Vec<Pos2> {
    let steps = ((48.0 * frac).ceil() as usize).max(2);
    (0..=steps).map(|i| {
        let a = from + std::f32::consts::TAU * frac * i as f32 / steps as f32;
        center + vec2(a.cos(), a.sin()) * r
    })
    .collect()
}

impl Sky {
    pub fn newest(&self) -> Option<u32> {
        self.stars.front().map(|s| s.height)
    }

    /// Adds the stars read from the chain. A single new block glides in; several at once (the wallet was away) just
    /// appear.
    pub fn add(&mut self, new: Vec<Star>, tip: u32, now: f64) {
        if new.is_empty() && self.stars.front().is_none_or(|s| s.height <= tip) {
            return;
        }
        self.stars.retain(|s| s.height <= tip && !new.iter().any(|n| n.height == s.height));
        let had = !self.stars.is_empty();
        let count = new.len();
        self.stars.extend(new);
        self.stars.make_contiguous().sort_by(|a, b| b.height.cmp(&a.height));
        self.stars.truncate(KEEP as usize + 1);
        if had && count == 1 {
            self.arrived = Some(now);
        }
    }

    fn textures(&mut self, ctx: &egui::Context, size: Vec2, ppp: f32) -> &Textures {
        let bg_px = [(size.x * ppp).round().max(1.0) as usize, (size.y * ppp).round().max(1.0) as usize];
        if self.tex.as_ref().is_none_or(|t| t.bg_px != bg_px) {
            let opt = TextureOptions::LINEAR;
            let (glow, nebula) = match self.tex.take() {
                Some(t) => (t.glow, t.nebula),
                None => (ctx.load_texture("sky-glow", glow_image(), opt), ctx.load_texture("sky-nebula", nebula_image(), opt)),
            };
            let bg = ctx.load_texture("sky-bg", background_image(bg_px[0], bg_px[1], ppp), opt);
            self.tex = Some(Textures { glow, nebula, bg, bg_px });
        }
        self.tex.as_ref().expect("just made")
    }

    /// Draws the sky into the full width of `ui`, `height` tall, of which the lower `visible` show (while it folds
    /// away). Returns the height of a star that was clicked, and the rectangle shown.
    pub fn show(&mut self, ui: &mut Ui, height: f32, visible: f32, l: L, mine: &Mine, motion: Motion) -> (Option<u32>, Rect) {
        let (vis, resp) = ui.allocate_exact_size(vec2(ui.available_width(), visible), Sense::click());
        if !ui.is_rect_visible(vis) {
            return (None, vis);
        }
        let rect = Rect::from_min_size(pos2(vis.left(), vis.bottom() - height), vec2(vis.width(), height));
        let ctx = ui.ctx().clone();
        let t = ui.input(|i| i.time);
        let now_unix = crate::journal::now();
        let ppp = ctx.pixels_per_point();
        let (glow, nebula, bg) = {
            let tx = self.textures(&ctx, rect.size(), ppp);
            (tx.glow.id(), tx.nebula.id(), tx.bg.id())
        };
        let painter = ui.painter_at(vis);
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        painter.image(bg, rect, uv, Color32::WHITE);

        let live = motion != Motion::Off;
        let full = motion == Motion::Full;
        let tt = if live { t } else { 0.0 } as f32;
        let mut glows = Mesh::with_texture(glow);
        let mut dots = Mesh::default();
        let sprite = |m: &mut Mesh, c: Pos2, size: f32, color: Color32| {
            m.add_rect_with_uv(Rect::from_center_size(c, Vec2::splat(size)), uv, color);
        };

        if full {
            let mut rng = Rng(23);
            for _ in 0..28 {
                let (x, y, ph, sp) = (rng.next(), rng.next(), rng.next() * 6.28, 0.6 + rng.next() * 1.4);
                let a = 0.25 + 0.55 * (0.5 + 0.5 * (tt * sp + ph).sin());
                let p = pos2(rect.left() + x * rect.width(), rect.top() + y * rect.height());
                dots.add_colored_rect(Rect::from_min_size(p, Vec2::splat(1.4)), with_alpha(rgb(0xf4f2ff), a));
            }
        }

        // the transition of a new block
        let mut p = 1.0f64;
        if let Some(at) = self.arrived {
            p = if live { ((t - at) / TRANSITION).clamp(0.0, 1.0) } else { 1.0 };
            if p >= 1.0 {
                self.arrived = None;
            }
        }
        let moving = self.arrived.is_some();
        let e = ease(p);
        let shift = if moving { e } else { 1.0 };

        let h = rect.height();
        let r_neb = (h * 0.24).min(74.0);
        let neb = pos2(rect.left() + 110.0, rect.top() + h * 0.46);
        let left = rect.left() + 230.0;
        let right = rect.right() - 70.0;
        let sp = (right - left) / (SHOWN as f32 - 1.0);
        let star_pos = |i: usize, s: &Star| {
            let y = (hash(s.height + 3) % 1000) as f32 / 1000.0;
            pos2(left + (i as f32 - 1.0 + shift) * sp, neb.y + (y - 0.5) * h * 0.26)
        };
        let radius = |s: &Star| 8.7 + f32::from(s.txs.min(6)) * 1.7;

        // the nebula and the push of a new block through it
        let pulse = if moving { (1.0 - p as f32 * 2.5).max(0.0) } else { 0.0 };
        let mut nm = Mesh::with_texture(nebula);
        nm.add_rect_with_uv(Rect::from_center_size(neb, Vec2::splat(r_neb * 2.0)), uv, Color32::WHITE);
        if full {
            nm.rotate(Rot2::from_angle(tt * 0.03), neb);
        }
        painter.add(Shape::mesh(nm));
        painter.circle_stroke(neb, r_neb, Stroke::new(1.4 + pulse * 2.0, with_alpha(K, 0.75 + pulse * 0.25)));
        // the glows go under the stars: their place in the picture is kept here, the mesh is filled below
        let glow_slot = painter.add(Shape::Noop);

        // the proto-star of the next block
        let next_kepler = (mine.tip + 1) % 2 == 0;
        let next_c = if next_kepler { K } else { T };
        let since = self.stars.front().map_or(0.0, |s| now_unix.saturating_sub(s.time) as f32);
        let f = (since / TARGET_SECS as f32).min(1.0);
        let pr = 2.0 + f * 7.0;
        sprite(&mut glows, neb, pr * 6.0, additive(next_c, 1.0));
        painter.circle_filled(neb, pr, if next_kepler { rgb(0xd9d4ff) } else { rgb(0xc8f5f0) });
        painter.circle_stroke(neb, 17.0, Stroke::new(2.0, with_alpha(MUT, 0.25)));
        if f > 0.0 {
            painter.add(PathShape::line(arc(neb, 17.0, -std::f32::consts::FRAC_PI_2, f), PathStroke::new(2.0, next_c)));
        }

        // the constellation
        let pts: Vec<(usize, &Star, Pos2)> =
            self.stars.iter().enumerate().map(|(i, s)| (i, s, star_pos(i, s))).filter(|(_, _, q)| q.x <= rect.right() + 40.0).collect();
        let line = Stroke::new(1.0, with_alpha(INK2, 0.28));
        let mut prev = pos2(neb.x + r_neb, neb.y);
        for (_, _, q) in &pts {
            if q.x < neb.x + r_neb {
                continue;
            }
            let mx = (prev.x + q.x) / 2.0;
            painter.add(CubicBezierShape::from_points_stroke([prev, pos2(mx, prev.y), pos2(mx, q.y), *q], false, Color32::TRANSPARENT, line));
            prev = *q;
        }
        if moving && p < 0.45
            && let Some((_, _, q)) = pts.first()
        {
            let a = 0.8 * (1.0 - p as f32 / 0.45);
            let d = (*q - neb).normalized();
            let n = vec2(-d.y, d.x) * 1.25;
            let mut m = Mesh::default();
            let c0 = Color32::TRANSPARENT;
            let c1 = with_alpha(rgb(0xf4f2ff), a);
            m.colored_vertex(neb + n, c0);
            m.colored_vertex(neb - n, c0);
            m.colored_vertex(*q - n, c1);
            m.colored_vertex(*q + n, c1);
            m.add_triangle(0, 1, 2);
            m.add_triangle(0, 2, 3);
            painter.add(Shape::mesh(m));
        }

        let hover_pos = resp.hover_pos();
        let mut hovered: Option<&Star> = None;
        let label_y = rect.bottom() - 66.0;
        let mut flight_target = None;
        for &(i, s, q) in &pts {
            if q.x < neb.x + r_neb * 0.6 {
                continue;
            }
            let grow = if i == 0 && moving { e } else { 1.0 };
            let r = radius(s) * grow;
            let (col, col2) = if s.kepler() { (K, K2) } else { (T, T2) };
            let hov = hover_pos.is_some_and(|hp| hp.distance(q) < radius(s) + 16.0);
            if hov {
                hovered = Some(s);
            }
            let shares = f32::from(s.shares.min(40));
            let gs = r * if hov { 1.3 } else { 1.0 } * (4.0 + shares / 40.0 * 3.5);
            sprite(&mut glows, q, gs, additive(if s.sent { MINE } else { col }, 0.9));
            // training shares
            let n = s.shares.min(40) as usize;
            let rot = if full { tt * 0.12 * if s.kepler() { -1.0 } else { 1.0 } } else { 0.0 };
            for k in 0..n {
                let a = rot + k as f32 * std::f32::consts::TAU / n as f32;
                let d = q + vec2(a.cos(), a.sin()) * (r + 7.0);
                dots.add_colored_rect(Rect::from_center_size(d, Vec2::splat(1.2)), with_alpha(col2, 0.6 * grow));
            }
            // the star
            painter.circle_filled(q, r, if s.sent { MINE } else { col });
            painter.circle_filled(q - vec2(r, r) * 0.12, r * 0.72, if s.sent { rgb(0xfff0c8) } else if s.kepler() { rgb(0xd9d4ff) } else { rgb(0xc8f5f0) });
            painter.circle_filled(q - vec2(r, r) * 0.22, r * 0.34, Color32::WHITE);
            // payments as planets: this wallet's first
            let planets = usize::from(s.txs.min(4));
            for k in 0..planets {
                let own = s.sent && k == 0;
                let inc = s.received && k == usize::from(s.sent);
                let rx = r + 15.0 + 6.0 * k as f32;
                let ry = rx * 0.36;
                let tilt = Rot2::from_angle(-0.25);
                let ang = if live { tt * 0.9 / (k as f32 + 1.0) } else { 0.0 } + k as f32 * 2.1 + s.height as f32;
                let at = |a: f32| q + tilt * vec2(a.cos() * rx, a.sin() * ry);
                if k < 2 {
                    let ring: Vec<Pos2> = (0..36).map(|j| at(j as f32 * std::f32::consts::TAU / 36.0)).collect();
                    painter.add(PathShape::closed_line(ring, PathStroke::new(1.0, if own { with_alpha(MINE, 0.25) } else { with_alpha(INK2, 0.10) })));
                }
                let pos = at(ang);
                if own && i == 0 && moving {
                    flight_target = Some(pos);
                    continue;
                }
                if own || inc {
                    sprite(&mut glows, pos, if own { 26.0 } else { 18.0 }, additive(if own { MINE } else { GOOD }, 1.0));
                }
                painter.circle_filled(pos, if own { 3.0 } else if inc { 2.6 } else { 1.7 }, if own { MINE } else if inc { GOOD } else { INK2 });
            }
            // the confirmations of this wallet's payments
            if (s.sent || s.received) && !(i == 0 && moving) {
                let confs = mine.tip.saturating_sub(s.height) + 1;
                let c = if s.sent { MINE } else { GOOD };
                let r2 = r + 30.0;
                painter.circle_stroke(q, r2, Stroke::new(2.0, with_alpha(c, 0.16)));
                painter.add(PathShape::line(arc(q, r2, -std::f32::consts::FRAC_PI_2, (confs as f32 / 60.0).min(1.0)), PathStroke::new(2.0, c)));
                let what = if s.sent { l.t("YOUR PAYMENT", "DEINE ZAHLUNG") } else { l.t("RECEIVED", "EMPFANGEN") };
                let g = spaced(&painter, &format!("{what} · {}/60", confs.min(60)), FontId::new(10.0, mono_bold()), c, 0.6);
                painter.galley(pos2(q.x - g.size().x / 2.0, q.y - r2 - 8.0 - g.size().y), g, c);
            }
            // labels
            let a = if i == 0 && moving { e } else { 1.0 };
            let mono = |size: f32| FontId::new(size, FontFamily::Monospace);
            painter.text(pos2(q.x, label_y), Align2::CENTER_TOP, format!("#{}", l.int(u64::from(s.height))), FontId::new(12.0, mono_bold()), with_alpha(INK, a));
            painter.text(pos2(q.x, label_y + 16.0), Align2::CENTER_TOP, age(l, now_unix.saturating_sub(s.time)), mono(10.5), with_alpha(MUT, a));
            let slot = if s.kepler() { "Kepler" } else { "TESS" };
            painter.text(pos2(q.x, label_y + 30.0), Align2::CENTER_TOP, format!("{slot} · {} shares", s.shares), mono(10.5), with_alpha(col2, a));
            painter.text(pos2(q.x, label_y + 44.0), Align2::CENTER_TOP, format!("{} tx", s.txs), mono(10.5), with_alpha(MUT, a));
        }

        // payments of this wallet that wait: gold lights in the nebula; the one in the new block flies to its star
        let waiting = mine.waiting.min(5);
        for j in 0..waiting {
            let a = if live { tt * 0.9 } else { 0.8 } + j as f32 * std::f32::consts::TAU / waiting as f32;
            let rr = r_neb * (0.45 - 0.08 * (j % 3) as f32);
            let d = neb + vec2(a.cos(), a.sin()) * rr;
            sprite(&mut glows, d, 32.0, additive(MINE, 1.0));
            painter.circle_filled(d, 3.2, MINE);
        }
        if let Some(target) = flight_target {
            let f = ease((p * 1.15).min(1.0));
            let a = if live { tt * 0.9 } else { 0.8 };
            let from = neb + vec2(a.cos(), a.sin()) * r_neb * 0.45;
            let d = from + (target - from) * f - vec2(0.0, (f * std::f32::consts::PI).sin() * 26.0);
            sprite(&mut glows, d, 32.0, additive(MINE, 1.0));
            painter.circle_filled(d, 3.2, MINE);
        }

        painter.add(Shape::mesh(dots));
        painter.set(glow_slot, Shape::mesh(glows));

        // the nebula's label
        let mono = |size: f32| FontId::new(size, FontFamily::Monospace);
        let ly = neb.y + r_neb + 14.0;
        painter.text(pos2(neb.x, ly), Align2::CENTER_TOP, "Mempool", FontId::new(12.0, mono_bold()), INK);
        if mine.waiting > 0 {
            let text = if l.de { format!("{} wartet · deine", mine.waiting) } else { format!("{} waiting · yours", mine.waiting) };
            painter.text(pos2(neb.x, ly + 16.0), Align2::CENTER_TOP, text, mono(10.5), MINE);
        }
        let next = if next_kepler { "Kepler" } else { "TESS" };
        let g1 = painter.layout_no_wrap(l.t("next star: ", "nächster Stern: ").into(), mono(10.5), MUT);
        let g2 = painter.layout_no_wrap(next.into(), mono(10.5), if next_kepler { K2 } else { T2 });
        let x0 = neb.x - (g1.size().x + g2.size().x) / 2.0;
        let y = ly + if mine.waiting > 0 { 30.0 } else { 16.0 };
        let w1 = g1.size().x;
        painter.galley(pos2(x0, y), g1, MUT);
        painter.galley(pos2(x0 + w1, y), g2, K2);

        // head and legend
        let head = spaced(&painter, l.t("01 // THE SKY", "01 // DER HIMMEL"), FontId::new(11.5, mono_medium()), K, 1.8);
        let hw = head.size().x;
        painter.galley(rect.left_top() + vec2(28.0, 14.0), head, K);
        let sub = format!("{}{next}", l.t("next star: ", "nächster Stern: "));
        painter.text(rect.left_top() + vec2(28.0 + hw + 12.0, 15.0), Align2::LEFT_TOP, sub, mono(11.5), MUT);
        let legend: [(Color32, &str); 4] =
            [(K, "Kepler"), (T, "TESS"), (MINE, l.t("your payment", "deine Zahlung")), (GOOD, l.t("received", "empfangen"))];
        // the legend ends left of the animation menu
        let mut x = rect.right() - 28.0 - 180.0;
        let tail = painter.layout_no_wrap(l.t("dots: training shares", "Punkte: Trainings-Shares").into(), mono(11.5), MUT);
        x -= tail.size().x;
        painter.galley(pos2(x, rect.top() + 15.0), tail, MUT);
        for (c, name) in legend.iter().rev() {
            let g = painter.layout_no_wrap((*name).into(), mono(11.5), MUT);
            x -= g.size().x + 16.0;
            painter.galley(pos2(x, rect.top() + 15.0), g, MUT);
            painter.circle_filled(pos2(x - 10.0, rect.top() + 22.0), 4.0, *c);
            x -= 14.0;
        }
        painter.line_segment([rect.left_bottom(), rect.right_bottom()], Stroke::new(1.0, LINE));

        // the block under the pointer
        let clicked = hovered.map(|s| s.height).filter(|_| resp.clicked());
        if let Some(s) = hovered.cloned() {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
            resp.on_hover_ui_at_pointer(|ui| {
                let slot = if s.kepler() { "Kepler" } else { "TESS" };
                ui.label(egui::RichText::new(format!("#{} · {slot}", l.int(u64::from(s.height)))).font(FontId::new(12.5, mono_bold())));
                ui.label(egui::RichText::new(format!("{} {} · {} tx", s.shares, l.t("training shares", "Trainings-Shares"), s.txs)).font(mono(11.5)));
                ui.label(egui::RichText::new(format!("{} {}", l.t("mined", "gemint"), age(l, now_unix.saturating_sub(s.time)))).font(mono(11.5)).color(MUT));
                let confs = mine.tip.saturating_sub(s.height) + 1;
                if s.sent {
                    ui.label(egui::RichText::new(format!("{} · {}/60", l.t("holds your payment", "enthält deine Zahlung"), confs.min(60))).font(mono(11.5)).color(MINE));
                }
                if s.received {
                    ui.label(egui::RichText::new(format!("{} · {}/60", l.t("pays to you", "zahlt an dich"), confs.min(60))).font(mono(11.5)).color(GOOD));
                }
                if s.mined {
                    ui.label(egui::RichText::new(l.t("mined by this wallet", "von dieser Wallet gemint")).font(mono(11.5)).color(K2));
                }
                ui.label(egui::RichText::new(l.t("click: open in the explorer", "Klick: im Explorer öffnen")).font(mono(11.5)).color(K));
            });
        }

        // the next frame: only as often as the motion asks, and not at all when the window is minimised
        let (focused, minimized) = ctx.input(|i| (i.viewport().focused.unwrap_or(true), i.viewport().minimized.unwrap_or(false)));
        // measuring only: the rate of a window in front, also when the test window did not get the focus
        #[cfg(feature = "demo")]
        let focused = focused || std::env::var("NEBGW_DEMO_FOCUSED").is_ok_and(|v| !v.is_empty());
        if !minimized {
            let dt = match motion {
                Motion::Off => 1.0,
                _ if !focused => 0.25,
                Motion::Full => 1.0 / 30.0,
                Motion::Calm => if moving { 1.0 / 30.0 } else { 0.1 },
            };
            ctx.request_repaint_after(Duration::from_secs_f64(dt));
        }
        (clicked, vis)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The processor time of one frame of the sky (layout and tessellation, as the window does it; without the GPU).
    /// `cargo test --release sky -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn cost_of_a_frame() {
        let ctx = egui::Context::default();
        let now = crate::journal::now();
        let mut sky = Sky::default();
        let stars = (100..=109)
            .map(|h| Star { height: h, time: now - u64::from(110 - h) * 60, txs: (h % 4) as u16, shares: 20 + (h % 30) as u16, sent: h == 107, received: h == 104, mined: false })
            .collect();
        sky.add(stars, 109, 0.0);
        let mine = Mine { waiting: 1, tip: 109 };
        let mut input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, 820.0))), ..Default::default() };
        let mut run = |n: usize, motion: Motion| {
            let t0 = std::time::Instant::now();
            for i in 0..n {
                input.time = Some(i as f64 / 30.0);
                let out = ctx.run_ui(input.clone(), |ui| {
                    sky.show(ui, 304.0, 304.0, L { de: false }, &mine, motion);
                });
                let _ = ctx.tessellate(out.shapes, out.pixels_per_point);
            }
            t0.elapsed() / n as u32
        };
        run(60, Motion::Full); // textures, fonts and caches once; the first runs are slow
        for motion in [Motion::Calm, Motion::Full, Motion::Calm, Motion::Full] {
            let per = run(300, motion);
            let fps = if motion == Motion::Full { 30.0 } else { 10.0 };
            println!("{motion:?}: {per:?} per frame -> {:.2} % of a core at {fps} frames a second", per.as_secs_f64() * fps * 100.0);
        }
    }

    fn star(h: u32) -> Star {
        Star { height: h, time: 0, txs: 1, shares: 10, sent: false, received: false, mined: false }
    }

    #[test]
    fn a_single_new_block_glides_in_and_the_sky_keeps_its_size() {
        let mut sky = Sky::default();
        sky.add((100..=108).map(star).collect(), 108, 1.0);
        assert_eq!(sky.newest(), Some(108));
        assert!(sky.arrived.is_none(), "the first stars just appear");
        sky.add(vec![star(109)], 109, 2.0);
        assert_eq!(sky.arrived, Some(2.0));
        assert_eq!(sky.stars.len(), KEEP as usize + 1);
        assert!(sky.stars.iter().zip(sky.stars.iter().skip(1)).all(|(a, b)| a.height > b.height));
        // a block read again (another chain) replaces the old one; heights above the tip go
        sky.add(vec![Star { txs: 3, ..star(109) }], 109, 3.0);
        assert_eq!(sky.stars.front().map(|s| s.txs), Some(3));
        sky.add(Vec::new(), 107, 4.0);
        assert_eq!(sky.newest(), Some(107));
    }
}
