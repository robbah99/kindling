//! Painted surfaces: a brushed dark-metal backdrop, recessed panels, LEDs,
//! screws and shaded knobs. Everything is drawn with egui shapes and meshes,
//! so it needs no image files.

use eframe::egui::{
    self, Color32, ColorImage, Mesh, Pos2, Rect, Shape, Stroke, TextureHandle, TextureOptions, Ui,
    Vec2, pos2, vec2,
};

/// Size of the tiled backdrop texture, in pixels.
const TEX: usize = 256;

/// Small deterministic pseudo-random generator (xorshift), so the texture is
/// the same on every start.
struct Rng(u32);
impl Rng {
    fn next(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x as f32) / (u32::MAX as f32)
    }
}

/// Brushed dark metal: fine grain plus faint horizontal streaks.
fn backdrop_image() -> ColorImage {
    let mut rng = Rng(0x9E37_79B9);
    // One brightness offset per row and a smoothed per-column streak pattern.
    let row: Vec<f32> = (0..TEX).map(|_| rng.next() - 0.5).collect();
    let mut streak: Vec<f32> = (0..TEX).map(|_| rng.next() - 0.5).collect();
    for _ in 0..3 {
        let s = streak.clone();
        for (i, v) in streak.iter_mut().enumerate() {
            *v = (s[(i + TEX - 1) % TEX] + s[i] + s[(i + 1) % TEX]) / 3.0;
        }
    }
    let mut px = Vec::with_capacity(TEX * TEX * 4);
    for y in 0..TEX {
        for x in 0..TEX {
            let g = rng.next() - 0.5;
            let v = 22.0 + g * 7.0 + row[y] * 5.0 + streak[(x + y * 7) % TEX] * 6.0;
            let v = v.clamp(0.0, 255.0) as u8;
            px.extend_from_slice(&[v, v.saturating_add(2), v.saturating_add(4), 255]);
        }
    }
    ColorImage::from_rgba_unmultiplied([TEX, TEX], &px)
}

fn backdrop_texture(ctx: &egui::Context) -> TextureHandle {
    let id = egui::Id::unique("kindling-backdrop");
    if let Some(t) = ctx.data(|d| d.get_temp::<TextureHandle>(id)) {
        return t;
    }
    let t = ctx.load_texture("backdrop", backdrop_image(), TextureOptions::LINEAR_REPEAT);
    ctx.data_mut(|d| d.insert_temp(id, t.clone()));
    t
}

/// Paint the metal backdrop and a vignette behind
/// everything in `rect` (call first, before any panel is drawn).
pub fn backdrop(ui: &Ui, rect: Rect) {
    let tex = backdrop_texture(ui.ctx());
    let p = ui.painter();
    let uv = Rect::from_min_max(
        pos2(0.0, 0.0),
        pos2(rect.width() / TEX as f32, rect.height() / TEX as f32),
    );
    p.image(tex.id(), rect, uv, Color32::WHITE);
    // Vignette: darken towards the edges with gradient quads.
    let edge = 90.0_f32.min(rect.width().min(rect.height()) / 4.0);
    let dark = Color32::from_black_alpha(110);
    let clear = Color32::TRANSPARENT;
    let quad = |a: Pos2, b: Pos2, c: Pos2, d: Pos2, ca: Color32, cb: Color32| {
        // a-b is the outer edge (colour ca), d-c the inner edge (colour cb).
        let mut m = Mesh::default();
        m.colored_vertex(a, ca);
        m.colored_vertex(b, ca);
        m.colored_vertex(c, cb);
        m.colored_vertex(d, cb);
        m.add_triangle(0, 1, 2);
        m.add_triangle(0, 2, 3);
        p.add(Shape::mesh(m));
    };
    let (l, r, t, b) = (rect.left(), rect.right(), rect.top(), rect.bottom());
    quad(
        pos2(l, t),
        pos2(r, t),
        pos2(r, t + edge),
        pos2(l, t + edge),
        dark,
        clear,
    );
    quad(
        pos2(l, b),
        pos2(r, b),
        pos2(r, b - edge),
        pos2(l, b - edge),
        dark,
        clear,
    );
    quad(
        pos2(l, t),
        pos2(l, b),
        pos2(l + edge, b),
        pos2(l + edge, t),
        dark,
        clear,
    );
    quad(
        pos2(r, t),
        pos2(r, b),
        pos2(r - edge, b),
        pos2(r - edge, t),
        dark,
        clear,
    );
}

/// A disc lit from the top left: `light` on that side, `dark` on the other.
fn radial_disc(p: &egui::Painter, c: Pos2, r: f32, light: Color32, dark: Color32) {
    let n = 48;
    let light_dir = vec2(-0.6, -0.8);
    let mut m = Mesh::default();
    m.colored_vertex(c, lerp(dark, light, 0.55));
    for i in 0..=n {
        let a = i as f32 / n as f32 * std::f32::consts::TAU;
        let dir = Vec2::angled(a);
        let t = (dir.dot(light_dir) * 0.5 + 0.5).clamp(0.0, 1.0);
        m.colored_vertex(c + dir * r, lerp(dark, light, t));
    }
    for i in 0..n as u32 {
        m.add_triangle(0, i + 1, i + 2);
    }
    p.add(Shape::mesh(m));
}

fn lerp(a: Color32, b: Color32, t: f32) -> Color32 {
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(
        f(a.r(), b.r()),
        f(a.g(), b.g()),
        f(a.b(), b.b()),
        f(a.a(), b.a()),
    )
}

/// A glowing (or dark) LED.
pub fn led(ui: &Ui, c: Pos2, r: f32, col: Color32, on: bool) {
    let p = ui.painter();
    if on {
        for (k, a) in [(3.2, 0.10), (2.3, 0.18), (1.6, 0.30)] {
            p.circle_filled(c, r * k, col.gamma_multiply(a));
        }
        p.circle_filled(c, r, col);
        p.circle_filled(
            c - vec2(r * 0.3, r * 0.3),
            r * 0.35,
            Color32::from_white_alpha(170),
        );
    } else {
        p.circle_filled(c, r, col.gamma_multiply(0.18));
        p.circle_stroke(c, r, Stroke::new(1.0, Color32::from_black_alpha(160)));
    }
}

/// A recessed panel frame: darker than the backdrop, with an engraved edge.
/// Paint the edge with [`engrave`] on the frame's response rect.
pub fn inset_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(Color32::from_black_alpha(85))
        .corner_radius(8)
        .inner_margin(egui::Margin {
            left: 14,
            right: 14,
            top: 12,
            bottom: 14,
        })
}

/// Engraved edge for a recessed panel: dark line on top, light line below,
/// and an optional coloured accent along the top.
pub fn engrave(ui: &Ui, rect: Rect, accent: Option<Color32>) {
    let p = ui.painter();
    let cr = egui::CornerRadius::same(8);
    p.rect_stroke(
        rect,
        cr,
        Stroke::new(1.0, Color32::from_black_alpha(200)),
        egui::StrokeKind::Inside,
    );
    p.rect_stroke(
        rect.translate(vec2(0.0, 1.0)).expand(0.5),
        cr,
        Stroke::new(1.0, Color32::from_white_alpha(14)),
        egui::StrokeKind::Outside,
    );
    if let Some(col) = accent {
        let y = rect.top() + 1.5;
        p.line_segment(
            [pos2(rect.left() + 10.0, y), pos2(rect.right() - 10.0, y)],
            Stroke::new(1.5, col.gamma_multiply(0.55)),
        );
    }
}

/// A recessed panel with an LED and a title in `col`; `lit` sets the LED.
pub fn section<R>(
    ui: &mut Ui,
    title: &str,
    col: Color32,
    lit: bool,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    section_sized(ui, title, col, lit, None, add)
}

/// [`section`] with a fixed inner width (`None` = all available width).
pub fn section_sized<R>(
    ui: &mut Ui,
    title: &str,
    col: Color32,
    lit: bool,
    width: Option<f32>,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    let out = inset_frame().show(ui, |ui| {
        ui.set_width(width.unwrap_or(ui.available_width()));
        // The parent may be a horizontal row; the panel itself stacks downwards.
        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
            let (r, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 18.0), egui::Sense::hover());
            led(ui, pos2(r.left() + 5.0, r.center().y), 4.0, col, lit);
            ui.painter().text(
                pos2(r.left() + 18.0, r.center().y),
                egui::Align2::LEFT_CENTER,
                title.to_uppercase(),
                egui::FontId::proportional(13.0),
                col,
            );
            ui.add_space(6.0);
            add(ui)
        })
        .inner
    });
    engrave(ui, out.response.rect, Some(col));
    out.inner
}

/// A shaded rubber knob with a scale and a glowing value ring.
/// `c` centre, `r` radius of the value ring, `t` and `ghost` in 0..=1.
pub fn knob(ui: &Ui, c: Pos2, r: f32, t: f32, ghost: Option<f32>, col: Color32, hot: bool) {
    let p = ui.painter();
    let ang = |t: f32| (135.0 + 270.0 * t).to_radians();
    let at = |t: f32, rr: f32| c + Vec2::angled(ang(t)) * rr;
    let arc = |t0: f32, t1: f32, rr: f32, w: f32, col: Color32| {
        let n = 48;
        let pts: Vec<Pos2> = (0..=n)
            .map(|i| at(t0 + (t1 - t0) * i as f32 / n as f32, rr))
            .collect();
        p.add(Shape::line(pts, Stroke::new(w, col)));
    };
    let k = r / 30.0;
    // Scale ticks just outside the ring.
    for i in 0..=10 {
        let tt = i as f32 / 10.0;
        let big = i % 5 == 0;
        p.line_segment(
            [
                at(tt, r + 4.0 * k),
                at(tt, r + if big { 9.0 } else { 7.0 } * k),
            ],
            Stroke::new(
                if big { 1.6 } else { 1.0 } * k,
                Color32::from_gray(if big { 120 } else { 80 }),
            ),
        );
    }
    // Ring track, saved value, and the value with a soft glow.
    arc(0.0, 1.0, r, 4.0 * k, Color32::from_black_alpha(190));
    if let Some(g) = ghost {
        arc(0.0, g.max(0.001), r, 4.0 * k, col.gamma_multiply(0.3));
    }
    let tv = t.max(0.001);
    arc(0.0, tv, r, 10.0 * k, col.gamma_multiply(0.12));
    arc(0.0, tv, r, 6.5 * k, col.gamma_multiply(0.25));
    arc(0.0, tv, r, 3.5 * k, col);
    // Knob body: shadow, skirt, cap.
    let body = r * 0.74;
    p.circle_filled(
        c + vec2(0.0, 3.0 * k),
        body + 1.5 * k,
        Color32::from_black_alpha(150),
    );
    radial_disc(
        p,
        c,
        body,
        Color32::from_rgb(0x5C, 0x62, 0x69),
        Color32::from_rgb(0x0C, 0x0D, 0x0F),
    );
    let lift = if hot { 10 } else { 0 };
    radial_disc(
        p,
        c,
        body * 0.82,
        Color32::from_rgb(0x2A + lift, 0x2E + lift, 0x33 + lift),
        Color32::from_rgb(0x3A + lift, 0x3F + lift, 0x45 + lift),
    );
    // Rim highlight on the lit side.
    let n = 24;
    let pts: Vec<Pos2> = (0..=n)
        .map(|i| {
            let a = (200.0 + 110.0 * i as f32 / n as f32).to_radians();
            c + Vec2::angled(a) * (body - 0.8 * k)
        })
        .collect();
    p.add(Shape::line(
        pts,
        Stroke::new(1.2 * k, Color32::from_white_alpha(40)),
    ));
    // Pointer.
    p.line_segment(
        [at(t, body * 0.25), at(t, body * 0.78)],
        Stroke::new(4.5 * k, Color32::from_black_alpha(120)),
    );
    p.line_segment(
        [at(t, body * 0.25), at(t, body * 0.78)],
        Stroke::new(2.4 * k, Color32::from_gray(235)),
    );
}

/// An on/off tile: recessed when off, lit with an LED and a tinted face when on.
pub fn tile(ui: &mut Ui, size: Vec2, code: &str, on: bool, col: Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let p = ui.painter();
    let cr = egui::CornerRadius::same(7);
    let hot = resp.hovered();
    let face = if on {
        col.gamma_multiply(if hot { 0.26 } else { 0.18 })
    } else {
        Color32::from_black_alpha(if hot { 70 } else { 110 })
    };
    p.rect_filled(rect, cr, face);
    if on {
        p.rect_stroke(
            rect,
            cr,
            Stroke::new(1.5, col.gamma_multiply(0.9)),
            egui::StrokeKind::Inside,
        );
    }
    engrave(ui, rect, None);
    led(
        ui,
        pos2(rect.left() + 12.0, rect.top() + 12.0),
        4.0,
        col,
        on,
    );
    p.text(
        rect.center() - vec2(0.0, 7.0),
        egui::Align2::CENTER_CENTER,
        code,
        egui::FontId::proportional(22.0),
        if on { col } else { Color32::from_gray(150) },
    );
    p.text(
        rect.center() + vec2(0.0, 17.0),
        egui::Align2::CENTER_CENTER,
        if on { "ON" } else { "off" },
        egui::FontId::proportional(12.0),
        if on {
            col.gamma_multiply(0.9)
        } else {
            Color32::from_gray(100)
        },
    );
    resp
}

/// One row of the preset list: an LCD-style number, the name, and an LED that
/// lights on the current preset. Empty presets are dimmed.
pub fn preset_row(ui: &mut Ui, num: usize, name: &str, sel: bool, empty: bool) -> egui::Response {
    const AMBER: Color32 = crate::widgets::AMBER;
    let h = 28.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), egui::Sense::click());
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let p = ui.painter();
    let cr = egui::CornerRadius::same(5);
    let hot = resp.hovered();
    let face = if sel {
        AMBER.gamma_multiply(0.16)
    } else if hot {
        Color32::from_white_alpha(10)
    } else if num.is_multiple_of(2) {
        Color32::from_black_alpha(35)
    } else {
        Color32::TRANSPARENT
    };
    p.rect_filled(rect, cr, face);
    if sel {
        p.rect_stroke(
            rect,
            cr,
            Stroke::new(1.0, AMBER.gamma_multiply(0.6)),
            egui::StrokeKind::Inside,
        );
    }
    // LED.
    let led_c = pos2(rect.left() + 10.0, rect.center().y);
    led(ui, led_c, 3.5, AMBER, sel);
    // Number in a small recessed display.
    let badge = Rect::from_min_size(
        pos2(rect.left() + 20.0, rect.top() + 4.0),
        vec2(38.0, h - 8.0),
    );
    p.rect_filled(
        badge,
        egui::CornerRadius::same(4),
        Color32::from_black_alpha(150),
    );
    p.rect_stroke(
        badge,
        egui::CornerRadius::same(4),
        Stroke::new(1.0, Color32::from_white_alpha(12)),
        egui::StrokeKind::Outside,
    );
    let num_col = if sel {
        AMBER
    } else if empty {
        Color32::from_rgb(0x3E, 0x5E, 0x5A)
    } else {
        crate::widgets::TEAL
    };
    p.text(
        badge.center(),
        egui::Align2::CENTER_CENTER,
        format!("{num:03}"),
        egui::FontId::monospace(13.0),
        num_col,
    );
    let name_col = if sel {
        Color32::from_rgb(0xFF, 0xD9, 0xA0)
    } else if empty {
        Color32::from_gray(95)
    } else if hot {
        Color32::WHITE
    } else {
        crate::widgets::TEXT
    };
    let text = if empty { "— empty —" } else { name };
    p.text(
        pos2(badge.right() + 10.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        text,
        egui::FontId::proportional(if empty { 13.0 } else { 15.0 }),
        name_col,
    );
    resp
}

/// A 1 × 64 vertical shading ramp (bright at the top), tinted per use.
fn ramp_texture(ctx: &egui::Context) -> TextureHandle {
    let id = egui::Id::unique("kindling-ramp");
    if let Some(t) = ctx.data(|d| d.get_temp::<TextureHandle>(id)) {
        return t;
    }
    let mut px = Vec::with_capacity(64 * 4);
    for y in 0..64 {
        let t = y as f32 / 63.0;
        // A bright lip at the top, then a smooth fall-off.
        let v = if t < 0.06 { 1.0 } else { 0.92 - 0.32 * t };
        let v = (v * 255.0) as u8;
        px.extend_from_slice(&[v, v, v, 255]);
    }
    let img = ColorImage::from_rgba_unmultiplied([1, 64], &px);
    let t = ctx.load_texture("ramp", img, TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, t.clone()));
    t
}

/// A rounded rectangle shaded from top to bottom in `col`.
pub fn shaded_rect(ui: &Ui, rect: Rect, radius: u8, col: Color32) {
    let tex = ramp_texture(ui.ctx());
    let shape = egui::epaint::RectShape::filled(rect, egui::CornerRadius::same(radius), col)
        .with_texture(tex.id(), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)));
    ui.painter().add(shape);
}

/// Face colour of a hardware button.
const FACE: Color32 = Color32::from_rgb(0x3A, 0x3F, 0x46);

/// Paint a hardware-style button face in `rect`: shaded, outlined, with a
/// highlight along the top. `lit` tints it with `accent`.
pub fn button_face(ui: &Ui, rect: Rect, resp: &egui::Response, accent: Color32, lit: bool) {
    let p = ui.painter();
    let down = resp.is_pointer_button_down_on();
    let hot = resp.hovered();
    // Drop shadow.
    p.rect_filled(
        rect.translate(vec2(0.0, 1.5)),
        egui::CornerRadius::same(6),
        Color32::from_black_alpha(150),
    );
    let base = if lit {
        lerp(FACE, accent, 0.85)
    } else if hot {
        Color32::from_rgb(0x46, 0x4C, 0x54)
    } else {
        FACE
    };
    let base = if down {
        lerp(base, Color32::BLACK, 0.3)
    } else {
        base
    };
    shaded_rect(ui, rect, 6, base);
    p.rect_stroke(
        rect,
        egui::CornerRadius::same(6),
        Stroke::new(1.0, Color32::from_black_alpha(220)),
        egui::StrokeKind::Outside,
    );
    if !down {
        p.line_segment(
            [
                pos2(rect.left() + 5.0, rect.top() + 1.0),
                pos2(rect.right() - 5.0, rect.top() + 1.0),
            ],
            Stroke::new(1.0, Color32::from_white_alpha(if lit { 70 } else { 34 })),
        );
    }
}

/// A hardware-style push button. `accent`: colour when `lit`; `led`: draw an
/// LED at the left that lights with `lit`.
pub fn hw_button(
    ui: &mut Ui,
    text: &str,
    min_size: Vec2,
    accent: Color32,
    lit: bool,
    led_on: Option<bool>,
) -> egui::Response {
    hw_button_font(ui, text, min_size, 14.0, accent, lit, led_on)
}

/// [`hw_button`] with a given font size.
pub fn hw_button_font(
    ui: &mut Ui,
    text: &str,
    min_size: Vec2,
    font_size: f32,
    accent: Color32,
    lit: bool,
    led_on: Option<bool>,
) -> egui::Response {
    let font = egui::FontId::proportional(font_size);
    let enabled = ui.is_enabled();
    let txt_col = if !enabled {
        Color32::from_gray(90)
    } else if lit {
        // Dark text on a light accent (amber), white on a dark one (red).
        let l = 0.3 * accent.r() as f32 + 0.59 * accent.g() as f32 + 0.11 * accent.b() as f32;
        if l > 140.0 {
            Color32::from_rgb(0x12, 0x10, 0x0C)
        } else {
            Color32::WHITE
        }
    } else {
        crate::widgets::TEXT
    };
    let gal = ui.painter().layout_no_wrap(text.to_string(), font, txt_col);
    let led_w = if led_on.is_some() { 16.0 } else { 0.0 };
    let size = vec2(
        (gal.size().x + 24.0 + led_w).max(min_size.x),
        min_size.y.max(28.0),
    );
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        button_face(ui, rect, &resp, accent, lit && enabled);
        if let Some(on) = led_on {
            led(
                ui,
                pos2(rect.left() + 13.0, rect.center().y),
                3.5,
                accent,
                on && enabled,
            );
        }
        let x = rect.center().x + led_w / 2.0 - gal.size().x / 2.0;
        let y = rect.center().y - gal.size().y / 2.0
            + if resp.is_pointer_button_down_on() {
                1.0
            } else {
                0.0
            };
        ui.painter().galley(pos2(x, y), gal, txt_col);
    }
    if enabled {
        resp
    } else {
        resp.on_hover_cursor(egui::CursorIcon::NotAllowed)
    }
}

/// A recessed display window (like an LCD): near black, with an inner shadow
/// and a faint glass sheen.
pub fn lcd(ui: &Ui, rect: Rect, glow: Color32) {
    let p = ui.painter();
    let cr = egui::CornerRadius::same(6);
    p.rect_filled(rect, cr, Color32::from_rgb(0x07, 0x09, 0x0A));
    p.rect_filled(rect, cr, glow.gamma_multiply(0.05));
    // Inner shadow along the top edge.
    for i in 0..4 {
        let y = rect.top() + 1.0 + i as f32;
        p.line_segment(
            [pos2(rect.left() + 3.0, y), pos2(rect.right() - 3.0, y)],
            Stroke::new(1.0, Color32::from_black_alpha(140 - i * 30)),
        );
    }
    p.rect_stroke(
        rect,
        cr,
        Stroke::new(1.0, Color32::from_black_alpha(230)),
        egui::StrokeKind::Inside,
    );
    p.rect_stroke(
        rect.translate(vec2(0.0, 1.0)),
        cr,
        Stroke::new(1.0, Color32::from_white_alpha(16)),
        egui::StrokeKind::Outside,
    );
}

/// Text with a soft glow, for LCD readouts.
pub fn glow_text(
    ui: &Ui,
    pos: Pos2,
    align: egui::Align2,
    text: &str,
    font: egui::FontId,
    col: Color32,
) {
    let p = ui.painter();
    for (d, a) in [(1.5, 0.10), (0.8, 0.16)] {
        for off in [vec2(-d, 0.0), vec2(d, 0.0), vec2(0.0, -d), vec2(0.0, d)] {
            p.text(pos + off, align, text, font.clone(), col.gamma_multiply(a));
        }
    }
    p.text(pos, align, text, font, col);
}

/// A block in the signal-chain strip: shaded face, LED, code and a second line.
#[allow(clippy::too_many_arguments)]
pub fn chain_chip(
    ui: &Ui,
    rect: Rect,
    resp: &egui::Response,
    code: &str,
    sub: &str,
    on: bool,
    selected: bool,
    col: Color32,
) {
    let p = ui.painter();
    let cr = egui::CornerRadius::same(6);
    let hot = resp.hovered();
    p.rect_filled(
        rect.translate(vec2(0.0, 1.5)),
        cr,
        Color32::from_black_alpha(150),
    );
    let base = if on {
        lerp(Color32::from_rgb(0x22, 0x25, 0x29), col, 0.22)
    } else {
        Color32::from_rgb(0x1C, 0x1F, 0x23)
    };
    let base = if hot {
        lerp(base, Color32::WHITE, 0.06)
    } else {
        base
    };
    shaded_rect(ui, rect, 6, base);
    p.rect_stroke(
        rect,
        cr,
        if selected {
            Stroke::new(2.0, col)
        } else {
            Stroke::new(1.0, Color32::from_black_alpha(230))
        },
        egui::StrokeKind::Outside,
    );
    if selected {
        // Soft halo around the block being edited.
        p.rect_stroke(
            rect.expand(2.5),
            egui::CornerRadius::same(8),
            Stroke::new(3.0, col.gamma_multiply(0.25)),
            egui::StrokeKind::Outside,
        );
    }
    p.line_segment(
        [
            pos2(rect.left() + 5.0, rect.top() + 1.0),
            pos2(rect.right() - 5.0, rect.top() + 1.0),
        ],
        Stroke::new(1.0, Color32::from_white_alpha(28)),
    );
    led(ui, pos2(rect.left() + 8.0, rect.top() + 8.0), 2.8, col, on);
    p.text(
        pos2(rect.center().x, rect.center().y - 7.0),
        egui::Align2::CENTER_CENTER,
        code,
        egui::FontId::proportional(13.0),
        if on {
            lerp(col, Color32::WHITE, 0.35)
        } else {
            Color32::from_gray(140)
        },
    );
    p.text(
        pos2(rect.center().x, rect.center().y + 9.0),
        egui::Align2::CENTER_CENTER,
        sub,
        egui::FontId::proportional(10.5),
        if on {
            Color32::from_gray(200)
        } else {
            Color32::from_gray(100)
        },
    );
}

/// A guitar-jack socket, for the IN and OUT ends of the chain.
pub fn jack(ui: &mut Ui, label: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(30.0, 52.0), egui::Sense::hover());
    let c = pos2(rect.center().x, rect.center().y - 6.0);
    let p = ui.painter();
    p.circle_filled(c + vec2(0.0, 1.5), 11.0, Color32::from_black_alpha(150));
    radial_disc(
        p,
        c,
        10.0,
        Color32::from_rgb(0x8A, 0x90, 0x97),
        Color32::from_rgb(0x2C, 0x30, 0x35),
    );
    p.circle_filled(c, 5.5, Color32::from_rgb(0x05, 0x06, 0x07));
    p.circle_stroke(c, 5.5, Stroke::new(1.0, Color32::from_white_alpha(25)));
    p.text(
        pos2(c.x, rect.bottom() - 6.0),
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::proportional(10.0),
        Color32::from_gray(150),
    );
}

/// A small flame mark for the app name.
pub fn flame(ui: &mut Ui, h: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(h * 0.75, h), egui::Sense::hover());
    let p = ui.painter();
    let c = rect.center();
    let outer: Vec<Pos2> = [
        (0.0, -0.5),
        (0.22, -0.18),
        (0.34, 0.12),
        (0.28, 0.34),
        (0.0, 0.5),
        (-0.28, 0.34),
        (-0.34, 0.12),
        (-0.16, -0.08),
        (-0.06, 0.06),
    ]
    .iter()
    .map(|&(x, y)| c + vec2(x * h, y * h))
    .collect();
    let inner: Vec<Pos2> = [
        (0.0, -0.06),
        (0.13, 0.16),
        (0.14, 0.3),
        (0.0, 0.42),
        (-0.14, 0.3),
        (-0.1, 0.14),
    ]
    .iter()
    .map(|&(x, y)| c + vec2(x * h, y * h))
    .collect();
    for (k, a) in [(1.25, 0.10), (1.1, 0.18)] {
        let g: Vec<Pos2> = outer.iter().map(|q| c + (*q - c) * k).collect();
        p.add(Shape::convex_polygon(
            g,
            crate::widgets::FIRE.gamma_multiply(a),
            Stroke::NONE,
        ));
    }
    // The outline is not convex; draw it as a fan of triangles from the base.
    let base = c + vec2(0.0, 0.3 * h);
    for w in outer.windows(2) {
        p.add(Shape::convex_polygon(
            vec![base, w[0], w[1]],
            crate::widgets::FIRE,
            Stroke::NONE,
        ));
    }
    p.add(Shape::convex_polygon(
        inner,
        crate::widgets::AMBER,
        Stroke::NONE,
    ));
}
