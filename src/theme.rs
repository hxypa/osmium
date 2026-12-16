//! Monochrome look: soft near-blacks and paper whites, red/green only for errors/success.

use crate::engine::Theme;
use eframe::egui::{self, Color32, FontFamily, FontId, Pos2, Rect, Rounding, Sense, Shape, Stroke, Vec2};

#[derive(Clone, Copy)]
#[allow(dead_code)]
pub struct Pal {
    pub dark: bool,
    pub bg: Color32,
    pub panel: Color32,
    pub card: Color32,
    pub card_hi: Color32,
    pub line: Color32,
    pub text: Color32,
    pub dim: Color32,
    pub faint: Color32,
    pub fill: Color32,
    pub track: Color32,
    pub red: Color32,
    pub green: Color32,
}

fn a(c: (u8, u8, u8), alpha: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c.0, c.1, c.2, (alpha.clamp(0.0, 1.0) * 255.0) as u8)
}

pub fn pal(theme: Theme, opacity: f32) -> Pal {
    let o = opacity.clamp(0.35, 1.0);
    match theme {
        Theme::Dark => Pal {
            dark: true,
            bg: a((13, 14, 16), o),
            panel: a((17, 18, 21), o.max(0.55)),
            card: a((24, 25, 29), (o + 0.05).min(1.0)),
            card_hi: a((32, 33, 38), (o + 0.08).min(1.0)),
            line: Color32::from_rgb(48, 50, 56),
            text: Color32::from_rgb(222, 222, 217),
            dim: Color32::from_rgb(142, 144, 148),
            faint: Color32::from_rgb(88, 90, 96),
            fill: Color32::from_rgb(230, 229, 224),
            track: Color32::from_rgb(38, 39, 44),
            red: Color32::from_rgb(222, 98, 98),
            green: Color32::from_rgb(118, 196, 138),
        },
        Theme::Light => Pal {
            dark: false,
            bg: a((238, 237, 233), o),
            panel: a((232, 231, 227), o.max(0.55)),
            card: a((248, 247, 244), (o + 0.05).min(1.0)),
            card_hi: a((255, 255, 252), (o + 0.08).min(1.0)),
            line: Color32::from_rgb(206, 204, 199),
            text: Color32::from_rgb(26, 27, 30),
            dim: Color32::from_rgb(98, 99, 104),
            faint: Color32::from_rgb(156, 156, 158),
            fill: Color32::from_rgb(30, 31, 34),
            track: Color32::from_rgb(220, 218, 213),
            red: Color32::from_rgb(190, 58, 58),
            green: Color32::from_rgb(40, 132, 74),
        },
    }
}

/// Everything in one monospace face: Consolas on Windows, Hack (built in) elsewhere.
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let candidates = [
        "C:\\Windows\\Fonts\\consola.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        "/System/Library/Fonts/SFNSMono.ttf",
    ];
    let mut primary = "Hack".to_string();
    for c in candidates {
        if let Ok(bytes) = std::fs::read(c) {
            if c.contains("consola") {
                fonts.font_data.insert("mono".into(), egui::FontData::from_owned(bytes));
                primary = "mono".into();
            }
            break;
        }
    }
    for fam in [FontFamily::Proportional, FontFamily::Monospace] {
        let list = fonts.families.entry(fam).or_default();
        list.retain(|f| f != &primary);
        list.insert(0, primary.clone());
        // Keep Hack after Consolas for block characters (ASCII logo) and emoji fonts as fallback.
        if primary != "Hack" && !list.contains(&"Hack".to_string()) { list.insert(1, "Hack".into()); }
    }
    ctx.set_fonts(fonts);
}

pub fn apply(ctx: &egui::Context, p: &Pal) {
    let mut v = if p.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.panel_fill = Color32::TRANSPARENT;
    v.window_fill = p.card_hi.gamma_multiply(1.0);
    v.window_stroke = Stroke::new(1.0_f32, p.line);
    v.window_rounding = Rounding::same(8.0);
    v.window_shadow = egui::epaint::Shadow { offset: Vec2::new(0.0, 8.0), blur: 28.0, spread: 0.0, color: Color32::from_black_alpha(if p.dark { 140 } else { 50 }) };
    v.popup_shadow = v.window_shadow;
    v.extreme_bg_color = if p.dark { Color32::from_rgb(10, 11, 13) } else { Color32::from_rgb(252, 251, 248) };
    v.faint_bg_color = p.card;
    v.override_text_color = Some(p.text);
    v.hyperlink_color = p.text;
    v.selection.bg_fill = p.fill.gamma_multiply(0.25);
    v.selection.stroke = Stroke::new(1.0_f32, p.fill);
    let w = &mut v.widgets;
    for (st, bg, stroke) in [
        (&mut w.noninteractive, Color32::TRANSPARENT, p.line),
        (&mut w.inactive, Color32::TRANSPARENT, p.line),
        (&mut w.hovered, p.card_hi, p.dim),
        (&mut w.active, p.track, p.text),
        (&mut w.open, p.card_hi, p.dim),
    ] {
        st.bg_fill = bg;
        st.weak_bg_fill = bg;
        st.bg_stroke = Stroke::new(1.0_f32, stroke);
        st.rounding = Rounding::same(5.0);
        st.fg_stroke = Stroke::new(1.0_f32, p.text);
        st.expansion = 0.0;
    }
    w.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text);
    v.widgets.inactive.bg_fill = if p.dark { Color32::from_rgb(20, 21, 24) } else { Color32::from_rgb(246, 245, 242) };
    ctx.set_visuals(v);
    let mut s = (*ctx.style()).clone();
    s.spacing.item_spacing = Vec2::new(8.0, 6.0);
    s.spacing.button_padding = Vec2::new(10.0, 4.0);
    s.spacing.interact_size.y = 24.0;
    use egui::TextStyle::*;
    s.text_styles = [
        (Heading, FontId::new(17.0, FontFamily::Proportional)),
        (Body, FontId::new(13.5, FontFamily::Proportional)),
        (Button, FontId::new(13.0, FontFamily::Proportional)),
        (Monospace, FontId::new(13.0, FontFamily::Monospace)),
        (Small, FontId::new(11.0, FontFamily::Proportional)),
    ].into();
    ctx.set_style(s);
}

/// Logo: a periodic-table tile for element 76 (osmium) next to the name.
pub fn logo(ui: &mut egui::Ui, p: &Pal, scale: f32, color: Color32, subtitle: bool) {
    ui.horizontal(|ui| {
        let s = 46.0 * scale;
        let (r, _) = ui.allocate_exact_size(Vec2::splat(s), Sense::hover());
        let pt = ui.painter();
        pt.rect_stroke(r.shrink(1.0), Rounding::same(2.0 * scale), Stroke::new(1.6 * scale, color));
        pt.text(r.left_top() + Vec2::new(5.0, 3.0) * scale, egui::Align2::LEFT_TOP, "76", FontId::monospace(9.5 * scale), p.dim);
        pt.text(r.center() + Vec2::new(0.0, 1.0 * scale), egui::Align2::CENTER_CENTER, "Os", FontId::monospace(19.0 * scale), color);
        pt.text(r.center_bottom() - Vec2::new(0.0, 3.0 * scale), egui::Align2::CENTER_BOTTOM, "190.23", FontId::monospace(7.5 * scale), p.dim);
        ui.add_space(8.0 * scale);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(3.0 * scale);
            ui.label(egui::RichText::new("osmium").family(FontFamily::Monospace).size(21.0 * scale).color(color));
            if subtitle {
                ui.add_space(2.0);
                ui.label(egui::RichText::new("download · torrent · media · scan").family(FontFamily::Monospace).size(9.5 * scale.min(1.2)).color(p.faint));
            }
        });
    });
}

// ------------------------------------------------------------------ painted widgets

/// Thin progress bar: soft track, solid fill.
pub fn bar(ui: &mut egui::Ui, p: &Pal, frac: f32, w: f32, h: f32, color: Color32) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
    let pt = ui.painter();
    pt.rect_filled(r, Rounding::same(h / 2.0), p.track);
    let f = frac.clamp(0.0, 1.0);
    if f > 0.0 {
        let fr = Rect::from_min_size(r.min, Vec2::new((r.width() * f).max(h), h));
        pt.rect_filled(fr, Rounding::same(h / 2.0), color);
    }
    resp
}

/// Connection map: each segment shows how far that connection got; live ones get a bright head.
pub fn segmap(ui: &mut egui::Ui, p: &Pal, segs: &[(f32, f32, f32, bool)], frac: f32, w: f32, h: f32, color: Color32) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
    let pt = ui.painter();
    pt.rect_filled(r, Rounding::same(2.0), p.track);
    if segs.is_empty() {
        let fr = Rect::from_min_size(r.min, Vec2::new(r.width() * frac.clamp(0.0, 1.0), h));
        pt.rect_filled(fr, Rounding::same(2.0), color);
        return;
    }
    for &(s, pos, e, live) in segs {
        let x0 = r.left() + r.width() * s;
        let x1 = r.left() + r.width() * pos.min(e);
        if x1 > x0 {
            pt.rect_filled(Rect::from_min_max(Pos2::new(x0, r.top()), Pos2::new(x1, r.bottom())), Rounding::ZERO, color.gamma_multiply(if live { 1.0 } else { 0.85 }));
        }
        let xe = r.left() + r.width() * e;
        pt.line_segment([Pos2::new(xe, r.top()), Pos2::new(xe, r.bottom())], Stroke::new(1.0_f32, p.bg.to_opaque()));
        if live && pos < e {
            pt.rect_filled(Rect::from_center_size(Pos2::new(x1, r.center().y), Vec2::new(2.0, h + 4.0)), Rounding::same(1.0), p.text);
        }
    }
}

pub fn sparkline(ui: &mut egui::Ui, p: &Pal, data: &[f32], w: f32, h: f32) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
    if data.len() < 2 { return; }
    let max = data.iter().cloned().fold(1.0f32, f32::max);
    let n = data.len();
    let pts: Vec<Pos2> = data.iter().enumerate().map(|(i, v)| {
        Pos2::new(r.left() + r.width() * i as f32 / (n - 1) as f32, r.bottom() - (v / max) * (r.height() - 1.0))
    }).collect();
    let mut poly = pts.clone();
    poly.push(Pos2::new(r.right(), r.bottom()));
    poly.push(Pos2::new(r.left(), r.bottom()));
    ui.painter().add(Shape::convex_polygon(poly, p.fill.gamma_multiply(0.08), Stroke::NONE));
    ui.painter().add(Shape::line(pts, Stroke::new(1.2_f32, p.dim)));
}

/// Header visualizer: mirrored bar spectrum of recent total throughput.
pub fn spectrum(ui: &mut egui::Ui, p: &Pal, data: &[f32], w: f32, h: f32, t: f64) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
    let pt = ui.painter();
    let n = 48usize;
    let take: Vec<f32> = data.iter().rev().take(n).rev().cloned().collect();
    let max = take.iter().cloned().fold(256.0 * 1024.0, f32::max);
    let bw = r.width() / n as f32;
    for i in 0..n {
        let v = take.get(i).cloned().unwrap_or(0.0) / max;
        // a slow idle "breathing" ripple so the panel never looks dead
        let idle = 0.04 + 0.03 * ((t * 1.6 + i as f64 * 0.45).sin() as f32 + 1.0);
        let hh = (v.max(idle) * (r.height() / 2.0 - 1.0)).max(1.0);
        let x = r.left() + i as f32 * bw + bw * 0.18;
        let col = p.fill.gamma_multiply(0.25 + 0.75 * (i as f32 / n as f32));
        let rc = Rect::from_min_max(Pos2::new(x, r.center().y - hh), Pos2::new(x + bw * 0.64, r.center().y + hh));
        pt.rect_filled(rc, Rounding::same(1.0), col);
    }
}

/// Outlined box with a small label sitting in its top border, like terminal dashboards.
pub fn boxed<R>(ui: &mut egui::Ui, p: &Pal, label: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let out = egui::Frame::none()
        .fill(p.card)
        .stroke(Stroke::new(1.0_f32, p.line))
        .rounding(Rounding::same(6.0))
        .inner_margin(egui::Margin { left: 10.0, right: 10.0, top: 12.0, bottom: 8.0 })
        .show(ui, add);
    if !label.is_empty() {
        let r = out.response.rect;
        let font = FontId::new(10.5, FontFamily::Monospace);
        let txt = format!(" {label} ");
        let galley = ui.painter().layout_no_wrap(txt, font, p.dim);
        let pos = Pos2::new(r.left() + 10.0, r.top() - galley.size().y / 2.0);
        ui.painter().rect_filled(Rect::from_min_size(pos, galley.size()), Rounding::ZERO, p.bg.to_opaque());
        ui.painter().galley(pos, galley, p.dim);
    }
    out.inner
}

/// Sun (light) / moon (dark) toggle, painted so it looks the same everywhere.
pub fn theme_toggle(ui: &mut egui::Ui, p: &Pal, dark: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(54.0, 24.0), Sense::click());
    let pt = ui.painter();
    let hov = resp.hovered();
    pt.rect(r, Rounding::same(12.0), p.track, Stroke::new(1.0_f32, if hov { p.dim } else { p.line }));
    let anim = ui.ctx().animate_bool(resp.id, dark);
    let knob_x = egui::lerp(r.left() + 12.0..=r.right() - 12.0, anim);
    let c = Pos2::new(knob_x, r.center().y);
    pt.circle_filled(c, 9.0, p.fill);
    let ink = p.bg.to_opaque();
    if dark {
        // moon: disc with a bite taken out
        pt.circle_filled(c, 5.0, ink);
        pt.circle_filled(c + Vec2::new(2.6, -2.2), 4.4, p.fill);
    } else {
        // sun: disc and rays
        pt.circle_filled(c, 3.2, ink);
        for i in 0..8 {
            let ang = i as f32 * std::f32::consts::TAU / 8.0;
            let d = Vec2::angled(ang);
            pt.line_segment([c + d * 4.8, c + d * 6.6], Stroke::new(1.3_f32, ink));
        }
    }
    // faint icons on the empty side
    let other = Pos2::new(if dark { r.left() + 12.0 } else { r.right() - 12.0 }, r.center().y);
    if dark {
        pt.circle_stroke(other, 3.0, Stroke::new(1.0_f32, p.faint));
    } else {
        pt.circle_filled(other, 4.0, p.faint);
        pt.circle_filled(other + Vec2::new(2.2, -1.8), 3.6, p.track);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(if dark { "Light mode" } else { "Dark mode" }).clicked()
}

/// Minimal window buttons for the custom title bar.
pub enum WinBtn { Min, Max, Restore, Close }
pub fn win_button(ui: &mut egui::Ui, p: &Pal, kind: WinBtn) -> bool {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(30.0, 24.0), Sense::click());
    let pt = ui.painter();
    if resp.hovered() {
        pt.rect_filled(r, Rounding::same(4.0), if matches!(kind, WinBtn::Close) { p.red.gamma_multiply(0.85) } else { p.track });
    }
    let c = r.center();
    let s = Stroke::new(1.2_f32, if resp.hovered() && matches!(kind, WinBtn::Close) { Color32::WHITE } else { p.dim });
    match kind {
        WinBtn::Min => { pt.line_segment([c + Vec2::new(-5.0, 0.0), c + Vec2::new(5.0, 0.0)], s); }
        WinBtn::Max => { pt.rect_stroke(Rect::from_center_size(c, Vec2::splat(9.0)), Rounding::same(1.5), s); }
        WinBtn::Restore => {
            // two overlapping squares: the back one peeks out top-right
            let front = Rect::from_center_size(c + Vec2::new(-1.5, 1.5), Vec2::splat(8.0));
            let back = front.translate(Vec2::new(3.0, -3.0));
            pt.line_segment([Pos2::new(back.left(), front.top()), back.left_top()], s);
            pt.line_segment([back.left_top(), back.right_top()], s);
            pt.line_segment([back.right_top(), back.right_bottom()], s);
            pt.line_segment([back.right_bottom(), Pos2::new(front.right(), back.bottom())], s);
            pt.rect_stroke(front, Rounding::same(1.5), s);
        }
        WinBtn::Close => {
            pt.line_segment([c + Vec2::new(-4.5, -4.5), c + Vec2::new(4.5, 4.5)], s);
            pt.line_segment([c + Vec2::new(-4.5, 4.5), c + Vec2::new(4.5, -4.5)], s);
        }
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Small painted icon buttons (pause/play/retry/folder/x/shield) so they match the theme.
#[derive(Clone, Copy)]
pub enum Icon { Pause, Play, Retry, Folder, Close, Shield, Gear, Help }
pub fn icon_button(ui: &mut egui::Ui, p: &Pal, icon: Icon, tip: &str) -> bool {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(24.0, 22.0), Sense::click());
    let pt = ui.painter();
    if resp.hovered() { pt.rect(r, Rounding::same(4.0), p.track, Stroke::new(1.0_f32, p.line)); }
    let col = if resp.hovered() { p.text } else { p.dim };
    let s = Stroke::new(1.3_f32, col);
    let c = r.center();
    match icon {
        Icon::Pause => {
            pt.rect_filled(Rect::from_center_size(c - Vec2::new(2.5, 0.0), Vec2::new(2.2, 9.0)), Rounding::same(0.5), col);
            pt.rect_filled(Rect::from_center_size(c + Vec2::new(2.5, 0.0), Vec2::new(2.2, 9.0)), Rounding::same(0.5), col);
        }
        Icon::Play => {
            pt.add(Shape::convex_polygon(vec![c + Vec2::new(-3.0, -5.0), c + Vec2::new(5.0, 0.0), c + Vec2::new(-3.0, 5.0)], col, Stroke::NONE));
        }
        Icon::Retry => {
            let pts: Vec<Pos2> = (0..=20).map(|i| {
                let a = 0.6 + i as f32 / 20.0 * 5.0;
                c + Vec2::angled(a) * 5.0
            }).collect();
            let end = *pts.last().unwrap();
            pt.add(Shape::line(pts, s));
            pt.add(Shape::convex_polygon(vec![end + Vec2::new(-1.0, -3.5), end + Vec2::new(3.5, 0.5), end + Vec2::new(-2.0, 2.0)], col, Stroke::NONE));
        }
        Icon::Folder => {
            let b = Rect::from_center_size(c + Vec2::new(0.0, 1.0), Vec2::new(12.0, 8.0));
            pt.rect_stroke(b, Rounding::same(1.5), s);
            pt.line_segment([b.left_top() + Vec2::new(0.0, -2.0), b.left_top() + Vec2::new(4.5, -2.0)], s);
        }
        Icon::Close => {
            pt.line_segment([c + Vec2::new(-4.0, -4.0), c + Vec2::new(4.0, 4.0)], s);
            pt.line_segment([c + Vec2::new(-4.0, 4.0), c + Vec2::new(4.0, -4.0)], s);
        }
        Icon::Shield => {
            let pts = vec![c + Vec2::new(0.0, -6.0), c + Vec2::new(5.0, -4.0), c + Vec2::new(4.0, 2.0), c + Vec2::new(0.0, 6.0), c + Vec2::new(-4.0, 2.0), c + Vec2::new(-5.0, -4.0), c + Vec2::new(0.0, -6.0)];
            pt.add(Shape::line(pts, s));
        }
        Icon::Gear => {
            pt.circle_stroke(c, 3.0, s);
            for i in 0..8 {
                let d = Vec2::angled(i as f32 * std::f32::consts::TAU / 8.0);
                pt.line_segment([c + d * 5.0, c + d * 7.0], Stroke::new(1.8_f32, col));
            }
        }
        Icon::Help => {
            pt.circle_stroke(c, 7.0, s);
            pt.text(c, egui::Align2::CENTER_CENTER, "?", FontId::new(11.0, FontFamily::Monospace), col);
        }
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip).clicked()
}

/// I · small tile + spaced lowercase (empty screen)
pub fn logo_spaced(ui: &mut egui::Ui, p: &Pal, scale: f32) {
    ui.horizontal(|ui| {
        let s = 34.0 * scale;
        let (r, _) = ui.allocate_exact_size(Vec2::splat(s), Sense::hover());
        ui.painter().rect_stroke(r.shrink(1.0), Rounding::same(2.0), Stroke::new(1.5 * scale, p.dim));
        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, "Os", FontId::monospace(15.0 * scale), p.dim);
        ui.add_space(10.0 * scale);
        ui.label(egui::RichText::new("o s m i u m").family(FontFamily::Monospace).size(22.0 * scale).color(p.dim));
    });
}

/// F · terminal prompt with a blinking block cursor (guide)
pub fn logo_prompt(ui: &mut egui::Ui, p: &Pal, tail: &str) {
    let t = ui.input(|i| i.time);
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("[os]").family(FontFamily::Monospace).size(17.0).color(p.text).strong());
        ui.label(egui::RichText::new(format!("osmium {tail}")).family(FontFamily::Monospace).size(17.0).color(p.text));
        let (r, _) = ui.allocate_exact_size(Vec2::new(9.0, 17.0), Sense::hover());
        if (t * 1.6) as i64 % 2 == 0 { ui.painter().rect_filled(r, Rounding::ZERO, p.text); }
    });
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(300));
}

/// G · ruled caps (settings header)
pub fn logo_ruled(ui: &mut egui::Ui, p: &Pal) {
    let w = ui.available_width();
    let (r, _) = ui.allocate_exact_size(Vec2::new(w, 24.0), Sense::hover());
    let pt = ui.painter();
    let g = pt.layout_no_wrap("O S M I U M".into(), FontId::monospace(15.0), p.text);
    let tw = g.size().x + 24.0;
    let y = r.center().y;
    pt.line_segment([Pos2::new(r.left(), y), Pos2::new(r.center().x - tw / 2.0, y)], Stroke::new(1.0_f32, p.line));
    pt.line_segment([Pos2::new(r.center().x + tw / 2.0, y), Pos2::new(r.right(), y)], Stroke::new(1.0_f32, p.line));
    pt.galley(Pos2::new(r.center().x - g.size().x / 2.0, y - g.size().y / 2.0), g, p.text);
}

/// J · bold name with a blinking underscore (busy states)
pub fn logo_cursor(ui: &mut egui::Ui, p: &Pal, size: f32) {
    let t = ui.input(|i| i.time);
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("osmium").family(FontFamily::Monospace).size(size).color(p.text).strong());
        let (r, _) = ui.allocate_exact_size(Vec2::new(size * 0.55, size), Sense::hover());
        if (t * 2.0) as i64 % 2 == 0 {
            ui.painter().rect_filled(Rect::from_min_size(Pos2::new(r.left(), r.bottom() - 3.0), Vec2::new(r.width(), 2.5)), Rounding::ZERO, p.text);
        }
    });
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
}
