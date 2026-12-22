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
    /// Accents: a dull gold and a dusty blue, always used faintly, often as a blend.
    pub gold: Color32,
    pub blue: Color32,
    /// Accent tint on hover for a few buttons.
    pub hover_accent: bool,
    /// Background glow on.
    pub glow: bool,
    /// Corner roundness multiplier.
    pub round: f32,
}

/// Apply the person's look settings on top of the base palette.
pub fn customize(p: &mut Pal, s: &crate::engine::Settings) {
    let k = s.accent_strength.clamp(0.0, 1.0);
    let tone = |c: [u8; 3]| {
        let c = Color32::from_rgb(c[0], c[1], c[2]);
        // Light mode needs the same hue a little deeper to read on a pale background.
        if p.dark { c } else { mix(c, Color32::BLACK, 0.2) }
    };
    // Your own black-and-white, if set: everything else is derived from those two colours.
    let (cbg, cink) = if p.dark { (s.dark_bg, s.dark_ink) } else { (s.light_bg, s.light_ink) };
    if cbg.is_some() || cink.is_some() {
        let bg = cbg.map(|c| Color32::from_rgb(c[0], c[1], c[2])).unwrap_or(p.bg.to_opaque());
        let ink = cink.map(|c| Color32::from_rgb(c[0], c[1], c[2])).unwrap_or(p.text);
        let at = |c: Color32, a: u8| Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a);
        let m = |t: f32| mix(bg, ink, t);
        p.bg = at(bg, p.bg.a());
        p.panel = at(m(0.03), p.panel.a());
        p.card = at(m(0.07), p.card.a());
        p.card_hi = at(m(0.11), p.card_hi.a());
        p.line = m(0.2);
        p.text = ink;
        p.dim = m(0.64);
        p.faint = m(0.46);
        p.fill = ink;
        p.track = m(0.13);
    }
    p.gold = mix(p.dim, tone(s.accent_a), k);
    p.blue = mix(p.dim, tone(s.accent_b), k);
    p.hover_accent = s.hover_accents && k > 0.0;
    p.glow = s.backdrop && k > 0.0;
    p.round = s.roundness.clamp(0.0, 2.5);
}

/// A ready-made look: mode, base colours and accents.
pub struct Preset {
    pub name: &'static str,
    pub about: &'static str,
    pub dark: bool,
    pub bg: Option<[u8; 3]>,
    pub ink: Option<[u8; 3]>,
    pub a: [u8; 3],
    pub b: [u8; 3],
    pub strength: f32,
}

pub const PRESETS: &[Preset] = &[
    Preset { name: "osmium", about: "The original: near-black glass, dull gold and dusty blue.", dark: true, bg: None, ink: None, a: [196, 176, 118], b: [116, 142, 176], strength: 1.0 },
    Preset { name: "midnight", about: "Deep navy with cool blue and silver.", dark: true, bg: Some([12, 16, 28]), ink: Some([214, 222, 236]), a: [150, 170, 210], b: [92, 128, 196], strength: 1.0 },
    Preset { name: "terminal", about: "Green on black, like an old monitor.", dark: true, bg: Some([8, 12, 9]), ink: Some([170, 226, 170]), a: [120, 200, 120], b: [80, 150, 110], strength: 0.9 },
    Preset { name: "ember", about: "Warm charcoal with amber and rust.", dark: true, bg: Some([22, 17, 15]), ink: Some([236, 222, 208]), a: [214, 160, 90], b: [176, 96, 70], strength: 1.0 },
    Preset { name: "mono", about: "Pure black and white, no accents.", dark: true, bg: None, ink: None, a: [196, 176, 118], b: [116, 142, 176], strength: 0.0 },
    Preset { name: "paper", about: "Off-white paper with ink and a hint of blue.", dark: false, bg: Some([244, 241, 233]), ink: Some([30, 30, 34]), a: [176, 140, 70], b: [70, 100, 150], strength: 1.0 },
    Preset { name: "sepia", about: "Old-book brown and cream.", dark: false, bg: Some([238, 226, 204]), ink: Some([62, 46, 34]), a: [168, 116, 60], b: [120, 96, 70], strength: 1.0 },
];

/// Put a preset into settings (only the look; nothing else changes).
pub fn apply_preset(s: &mut crate::engine::Settings, pr: &Preset) {
    s.theme = if pr.dark { crate::engine::Theme::Dark } else { crate::engine::Theme::Light };
    if pr.dark { s.dark_bg = pr.bg; s.dark_ink = pr.ink; } else { s.light_bg = pr.bg; s.light_ink = pr.ink; }
    s.accent_a = pr.a;
    s.accent_b = pr.b;
    s.accent_strength = pr.strength;
}

/// Mix two colours (t = 0 → a, 1 → b).
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

/// A rectangle filled with a left-to-right blend.
pub fn hgrad(pt: &egui::Painter, r: Rect, a: Color32, b: Color32) {
    let mut m = egui::Mesh::default();
    m.colored_vertex(r.left_top(), a);
    m.colored_vertex(r.right_top(), b);
    m.colored_vertex(r.right_bottom(), b);
    m.colored_vertex(r.left_bottom(), a);
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    pt.add(Shape::mesh(m));
}

/// Text where each letter shades from one colour to the other.
pub fn grad_text(text: &str, size: f32, a: Color32, b: Color32) -> egui::text::LayoutJob {
    let mut j = egui::text::LayoutJob::default();
    let n = text.chars().count().max(2) - 1;
    for (i, ch) in text.chars().enumerate() {
        j.append(&ch.to_string(), 0.0, egui::TextFormat::simple(FontId::monospace(size), mix(a, b, i as f32 / n as f32)));
    }
    j
}

/// The faint gold-to-blue wash behind the whole window.
pub fn backdrop(ctx: &egui::Context, p: &Pal) {
    if !p.glow { return; }
    let r = ctx.screen_rect();
    let pt = ctx.layer_painter(egui::LayerId::background());
    let k = if p.dark { 0.15 } else { 0.2 };
    let g = p.gold.gamma_multiply(k);
    let b = p.blue.gamma_multiply(k);
    let mut m = egui::Mesh::default();
    m.colored_vertex(r.left_top(), b);
    m.colored_vertex(r.right_top(), Color32::TRANSPARENT);
    m.colored_vertex(r.right_bottom(), g);
    m.colored_vertex(r.left_bottom(), Color32::TRANSPARENT);
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    pt.add(Shape::mesh(m));
}

fn a(c: (u8, u8, u8), alpha: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c.0, c.1, c.2, (alpha.clamp(0.0, 1.0) * 255.0) as u8)
}

pub fn pal(theme: Theme, opacity: f32) -> Pal {
    let o = opacity.clamp(0.35, 1.0);
    match theme {
        Theme::Dark => Pal {
            dark: true,
            bg: a((13, 14, 16), o * 0.93),
            panel: a((17, 18, 21), (o * 0.93).max(0.55)),
            card: a((24, 25, 29), (o * 0.95 + 0.04).min(1.0)),
            card_hi: a((32, 33, 38), (o * 0.95 + 0.08).min(1.0)),
            line: Color32::from_rgb(48, 50, 56),
            text: Color32::from_rgb(222, 222, 217),
            dim: Color32::from_rgb(142, 144, 148),
            faint: Color32::from_rgb(88, 90, 96),
            fill: Color32::from_rgb(230, 229, 224),
            track: Color32::from_rgb(38, 39, 44),
            red: Color32::from_rgb(222, 98, 98),
            green: Color32::from_rgb(118, 196, 138),
            gold: Color32::from_rgb(196, 176, 118),
            blue: Color32::from_rgb(116, 142, 176),
            hover_accent: true,
            glow: true,
            round: 1.0,
        },
        Theme::Light => Pal {
            dark: false,
            // Light colours look solid at the same alpha as dark ones, so light mode is lighter-handed.
            bg: a((238, 237, 233), o * 0.62),
            panel: a((232, 231, 227), (o * 0.62).max(0.4)),
            card: a((250, 249, 246), (o * 0.7 + 0.04).min(1.0)),
            card_hi: a((255, 255, 252), (o * 0.75 + 0.08).min(1.0)),
            line: Color32::from_rgb(188, 186, 181),
            text: Color32::from_rgb(22, 23, 26),
            dim: Color32::from_rgb(74, 75, 80),
            faint: Color32::from_rgb(112, 112, 116),
            fill: Color32::from_rgb(30, 31, 34),
            track: Color32::from_rgb(220, 218, 213),
            red: Color32::from_rgb(190, 58, 58),
            green: Color32::from_rgb(40, 132, 74),
            gold: Color32::from_rgb(160, 132, 62),
            blue: Color32::from_rgb(72, 100, 140),
            hover_accent: true,
            glow: true,
            round: 1.0,
        },
    }
}

/// Everything in one monospace face: Consolas on Windows, Hack (built in) elsewhere.
/// Fonts offered in settings: (name, file in the Windows font folder).
pub const FONTS: &[(&str, &str)] = &[
    ("Consolas", "consola.ttf"),
    ("Cascadia Mono", "CascadiaMono.ttf"),
    ("Cascadia Code", "CascadiaCode.ttf"),
    ("Lucida Console", "lucon.ttf"),
    ("Courier New", "cour.ttf"),
    ("Segoe UI", "segoeui.ttf"),
    ("Built-in (Hack)", ""),
];

/// Where a font choice lives on disk, if it's there.
pub fn font_file(choice: &str) -> Option<std::path::PathBuf> {
    let lower = choice.to_ascii_lowercase();
    if lower.ends_with(".ttf") || lower.ends_with(".otf") || lower.ends_with(".ttc") {
        let p = std::path::PathBuf::from(choice);
        return p.exists().then_some(p);
    }
    let file = FONTS.iter().find(|(n, _)| n.eq_ignore_ascii_case(choice)).map(|f| f.1).unwrap_or("consola.ttf");
    if file.is_empty() { return None; }
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    let mut dirs = vec![std::path::PathBuf::from(windir).join("Fonts")];
    // Fonts installed just for this user.
    if let Some(l) = dirs::data_local_dir() { dirs.push(l.join("Microsoft").join("Windows").join("Fonts")); }
    dirs.into_iter().map(|d| d.join(file)).find(|p| p.exists())
}

pub fn install_fonts(ctx: &egui::Context, choice: &str) {
    let mut fonts = egui::FontDefinitions::default();
    let mut primary = "Hack".to_string();
    let path = font_file(choice).or_else(|| font_file("Consolas"))
        .or_else(|| ["/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf"].iter().map(std::path::PathBuf::from).find(|p| p.exists()));
    if let Some(bytes) = path.and_then(|p| std::fs::read(p).ok()) {
        fonts.font_data.insert("mono".into(), egui::FontData::from_owned(bytes));
        primary = "mono".into();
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
    v.window_rounding = Rounding::same(8.0 * p.round);
    v.window_shadow = egui::epaint::Shadow { offset: Vec2::new(0.0, 8.0), blur: 28.0, spread: 0.0, color: Color32::from_black_alpha(if p.dark { 140 } else { 50 }) };
    v.popup_shadow = v.window_shadow;
    v.extreme_bg_color = if p.dark { mix(p.bg.to_opaque(), Color32::BLACK, 0.3) } else { mix(p.bg.to_opaque(), Color32::WHITE, 0.75) };
    v.faint_bg_color = p.card;
    v.override_text_color = Some(p.text);
    v.hyperlink_color = p.text;
    v.selection.bg_fill = p.fill.gamma_multiply(0.25);
    v.selection.stroke = Stroke::new(1.0_f32, p.fill);
    let w = &mut v.widgets;
    // Every control reacts: dim at rest, bright and slightly larger under the pointer, pressed when clicked.
    for (st, bg, stroke, fg, grow) in [
        (&mut w.noninteractive, Color32::TRANSPARENT, p.line, p.text, 0.0),
        (&mut w.inactive, Color32::TRANSPARENT, p.line, p.dim, 0.0),
        (&mut w.hovered, p.card_hi, p.text.gamma_multiply(0.7), p.text, 1.0),
        (&mut w.active, p.track, p.text, p.text, 0.5),
        (&mut w.open, p.card_hi, p.dim, p.text, 0.0),
    ] {
        st.bg_fill = bg;
        st.weak_bg_fill = bg;
        st.bg_stroke = Stroke::new(1.0_f32, stroke);
        st.rounding = Rounding::same(5.0 * p.round);
        st.fg_stroke = Stroke::new(if grow > 0.0 { 1.4_f32 } else { 1.0_f32 }, fg);
        st.expansion = grow;
    }
    v.interact_cursor = Some(egui::CursorIcon::PointingHand);
    w.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text);
    // Checkbox boxes and slider rails: visible on both light and dark backgrounds.
    v.widgets.inactive.bg_fill = p.track;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.line);
    ctx.set_visuals(v);
    let mut s = (*ctx.style()).clone();
    s.spacing.item_spacing = Vec2::new(8.0, 6.0);
    s.spacing.button_padding = Vec2::new(11.0, 5.0);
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
        pt.text(r.center_bottom() - Vec2::new(0.0, 3.0 * scale), egui::Align2::CENTER_BOTTOM, "hxypa", FontId::monospace(7.5 * scale), p.gold);
        ui.add_space(8.0 * scale);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(3.0 * scale);
            ui.label(egui::RichText::new("osmium").family(FontFamily::Monospace).size(21.0 * scale).color(color));
            if subtitle {
                ui.add_space(2.0);
                ui.label(egui::RichText::new("download · torrent · media · scan").family(FontFamily::Monospace).size(9.5 * scale.min(1.2)).color(p.faint));
                ui.label(grad_text("by hxypa", 9.5 * scale.min(1.2), p.gold, p.blue))
                    .on_hover_text("Osmium is made by hxypa");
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
        if color == p.fill {
            // In progress: dusty blue easing into dull gold, over the main colour.
            pt.rect_filled(fr, Rounding::same(h / 2.0), p.fill.gamma_multiply(0.55));
            hgrad(pt, fr.shrink2(Vec2::new(h / 2.0, 0.0)), mix(p.fill, p.blue, 0.7), mix(p.fill, p.gold, 0.7));
        } else {
            pt.rect_filled(fr, Rounding::same(h / 2.0), color);
        }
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
            let seg = Rect::from_min_max(Pos2::new(x0, r.top()), Pos2::new(x1, r.bottom()));
            if color == p.fill {
                let k = if live { 1.0 } else { 0.85 };
                hgrad(pt, seg, mix(p.fill, p.blue, 0.62 + 0.1 * s).gamma_multiply(k), mix(p.fill, p.gold, 0.62 + 0.1 * pos).gamma_multiply(k));
            } else {
                pt.rect_filled(seg, Rounding::ZERO, color.gamma_multiply(if live { 1.0 } else { 0.85 }));
            }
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
pub fn spectrum(ui: &mut egui::Ui, p: &Pal, data: &[f32], w: f32, h: f32, t: f64) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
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
        let t = i as f32 / n as f32;
        let col = mix(mix(p.fill, p.blue, 0.6), mix(p.fill, p.gold, 0.6), t).gamma_multiply(0.25 + 0.75 * t);
        let rc = Rect::from_min_max(Pos2::new(x, r.center().y - hh), Pos2::new(x + bw * 0.64, r.center().y + hh));
        pt.rect_filled(rc, Rounding::same(1.0), col);
    }
    resp
}

/// Outlined box with a small label sitting in its top border, like terminal dashboards.
pub fn boxed<R>(ui: &mut egui::Ui, p: &Pal, label: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    // Room for the title tab that sits on the top edge.
    if !label.is_empty() { ui.add_space(11.0); }
    let out = egui::Frame::none()
        .fill(p.card)
        .stroke(Stroke::new(1.0_f32, p.line))
        .rounding(Rounding::same(6.0 * p.round))
        .inner_margin(egui::Margin { left: 12.0, right: 12.0, top: 18.0, bottom: 10.0 })
        .show(ui, add);
    if !label.is_empty() {
        let label = &crate::ui::cased(label);
        let r = out.response.rect;
        let font = FontId::new(11.5, FontFamily::Monospace);
        let galley = ui.painter().layout_no_wrap(label.to_string(), font, p.text);
        // A small tab sitting on the box's top edge: a little padding so the words never touch it.
        let pad = Vec2::new(8.0, 3.0);
        let size = galley.size() + pad * 2.0;
        let tab = Rect::from_min_size(Pos2::new(r.left() + 10.0, r.top() - size.y / 2.0), size);
        ui.painter().rect(tab, Rounding::same(4.0 * p.round), p.card_hi.to_opaque(), Stroke::new(1.0_f32, p.line));
        ui.painter().galley(tab.min + pad, galley, p.text);
    }
    out.inner
}

/// Sun (light) / moon (dark) toggle, painted so it looks the same everywhere.
pub fn theme_toggle(ui: &mut egui::Ui, p: &Pal, dark: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(54.0, 24.0), Sense::click());
    let pt = ui.painter();
    let hov = resp.hovered();
    pt.rect(r, Rounding::same(12.0 * p.round.min(1.0)), p.track, Stroke::new(1.0_f32, if hov { p.dim } else { p.line }));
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
        pt.rect_filled(r, Rounding::same(4.0 * p.round), if matches!(kind, WinBtn::Close) { p.red.gamma_multiply(0.85) } else { p.track });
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
static NARROW: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static SCREEN_W: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Phone-sized screen (or a very narrow window): bigger touch targets and a single-column layout.
pub fn narrow() -> bool { NARROW.load(std::sync::atomic::Ordering::Relaxed) }
pub fn screen_width() -> f32 { f32::from_bits(SCREEN_W.load(std::sync::atomic::Ordering::Relaxed)) }
pub fn set_screen(width: f32) {
    NARROW.store(width < 640.0, std::sync::atomic::Ordering::Relaxed);
    SCREEN_W.store(width.to_bits(), std::sync::atomic::Ordering::Relaxed);
}

#[derive(Clone, Copy)]
pub enum Icon { Pause, Play, Retry, Folder, Close, Shield, Gear, Help }
pub fn icon_button(ui: &mut egui::Ui, p: &Pal, icon: Icon, tip: &str) -> bool {
    // Fingers need more room than a mouse pointer.
    let size = if narrow() { Vec2::new(36.0, 32.0) } else { Vec2::new(24.0, 22.0) };
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    let pt = ui.painter();
    if resp.hovered() {
        let edge = if p.hover_accent { mix(p.line, p.blue, 0.75) } else { p.line };
        pt.rect(r, Rounding::same(4.0 * p.round), p.track, Stroke::new(1.0_f32, edge));
    }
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
            // hook: an arc over the top, then a short stem; dot below
            let hc = c + Vec2::new(0.0, -1.6);
            let mut hook: Vec<Pos2> = (0..=10).map(|i| {
                let a = std::f32::consts::PI * (1.0 + i as f32 * 0.13);
                hc + Vec2::angled(a) * 2.4
            }).collect();
            hook.push(c + Vec2::new(0.0, 1.4));
            pt.add(Shape::line(hook, Stroke::new(1.3_f32, col)));
            pt.circle_filled(c + Vec2::new(0.0, 3.6), 0.9, col);
        }
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip).clicked()
}

/// Just the element tile (Os, 76, 190.23), any size.
pub fn logo_tile(ui: &mut egui::Ui, p: &Pal, s: f32) {
    let k = s / 46.0;
    let (r, _) = ui.allocate_exact_size(Vec2::splat(s), Sense::hover());
    let pt = ui.painter();
    pt.rect_stroke(r.shrink(1.0), Rounding::same(2.0 * k), Stroke::new((1.6 * k).max(1.0), p.text));
    pt.rect_stroke(r.shrink(1.0), Rounding::same(2.0 * k), Stroke::new((1.6 * k).max(1.0), p.gold.gamma_multiply(0.5)));
    pt.text(r.center(), egui::Align2::CENTER_CENTER, "Os", FontId::monospace(19.0 * k), p.text);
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
