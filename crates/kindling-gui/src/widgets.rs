//! Look and custom widgets.

use eframe::egui::{self, Color32, Pos2, Response, Sense, Stroke, Ui, Vec2, pos2, vec2};
use kindling_core::params::Param;

pub const BG: Color32 = Color32::from_rgb(0x0F, 0x11, 0x13);
pub const PANEL: Color32 = Color32::from_rgb(0x13, 0x16, 0x19);
pub const RAISED: Color32 = Color32::from_rgb(0x1D, 0x21, 0x25);
pub const LINE: Color32 = Color32::from_rgb(0x2A, 0x2F, 0x35);
pub const TEXT: Color32 = Color32::from_rgb(0xEC, 0xEF, 0xF1);
pub const MUTED: Color32 = Color32::from_rgb(0x9A, 0xA3, 0xAB);
pub const AMBER: Color32 = Color32::from_rgb(0xF2, 0xA3, 0x3A);
pub const TEAL: Color32 = Color32::from_rgb(0x5E, 0xC2, 0xB7);
/// The amp itself on the stage view: a hotter red-orange than the PRE amber.
pub const FIRE: Color32 = Color32::from_rgb(0xEC, 0x5B, 0x3A);
pub const OFF: Color32 = Color32::from_rgb(0x3A, 0x40, 0x47);

pub fn theme(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = PANEL;
    v.window_fill = PANEL;
    v.extreme_bg_color = BG;
    v.faint_bg_color = RAISED;
    v.selection.bg_fill = Color32::from_rgb(0x5A, 0x3D, 0x14);
    v.selection.stroke = Stroke::new(1.0, AMBER);
    v.hyperlink_color = AMBER;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.inactive.bg_fill = RAISED;
    v.widgets.inactive.weak_bg_fill = RAISED;
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x26, 0x2B, 0x30);
    v.widgets.active.weak_bg_fill = Color32::from_rgb(0x2E, 0x33, 0x39);
    v.slider_trailing_fill = true;
    // Always dark, whatever the system's light/dark setting.
    ctx.set_theme(egui::Theme::Dark);
    ctx.set_visuals_of(egui::Theme::Dark, v);
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = vec2(8.0, 6.0);
        s.spacing.button_padding = vec2(10.0, 5.0);
        s.spacing.slider_width = 220.0;
    });
}

/// Rotary knob over `[min, max]`. Drag up/down, scroll, double-click for default.
/// `ghost`: a second value (the saved one) drawn faintly.
pub fn knob(ui: &mut Ui, p: &Param, v: &mut f32, ghost: Option<f32>) -> Response {
    knob_scaled(ui, p, v, ghost, 1.0, None)
}

/// [`knob`] at `k` times the normal size, with an optional caption under the name.
pub fn knob_scaled(
    ui: &mut Ui,
    p: &Param,
    v: &mut f32,
    ghost: Option<f32>,
    k: f32,
    caption: Option<&str>,
) -> Response {
    knob_colored(ui, p, v, ghost, k, caption, AMBER)
}

/// [`knob_scaled`] with the value arc drawn in `col`.
pub fn knob_colored(
    ui: &mut Ui,
    p: &Param,
    v: &mut f32,
    ghost: Option<f32>,
    k: f32,
    caption: Option<&str>,
    col: Color32,
) -> Response {
    let size = vec2(76.0, 104.0 + if caption.is_some() { 14.0 } else { 0.0 }) * k;
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let (min, max) = (p.min as f32, p.max as f32);
    let span = (max - min).max(1e-9);
    if resp.dragged() {
        let d = -resp.drag_delta().y / 180.0 * span;
        let fine = if ui.input(|i| i.modifiers.shift) {
            0.1
        } else {
            1.0
        };
        *v = (*v + d * fine).clamp(min, max);
        resp.mark_changed();
    }
    if resp.hovered() {
        let s = ui.input(|i| i.smooth_scroll_delta.y);
        if s != 0.0 {
            *v = (*v + s / 600.0 * span).clamp(min, max);
            resp.mark_changed();
        }
    }
    if resp.double_clicked() {
        *v = p.default as f32;
        resp.mark_changed();
    }
    let c = pos2(rect.center().x, rect.top() + 36.0 * k);
    let r = 30.0 * k;
    let ang = |t: f32| (135.0 + 270.0 * t).to_radians();
    let at = |t: f32, rr: f32| -> Pos2 { c + Vec2::angled(ang(t)) * rr };
    let arc = |ui: &Ui, t0: f32, t1: f32, col: Color32| {
        let n = 40;
        let pts: Vec<Pos2> = (0..=n)
            .map(|i| at(t0 + (t1 - t0) * i as f32 / n as f32, r))
            .collect();
        ui.painter()
            .add(egui::Shape::line(pts, Stroke::new(5.0 * k, col)));
    };
    let t = ((*v - min) / span).clamp(0.0, 1.0);
    arc(ui, 0.0, 1.0, LINE);
    if let Some(g) = ghost.filter(|g| (g - *v).abs() > 1e-6) {
        arc(
            ui,
            0.0,
            ((g - min) / span).clamp(0.0, 1.0),
            col.gamma_multiply(0.35),
        );
    }
    arc(ui, 0.0, t.max(0.001), col);
    ui.painter()
        .circle(c, 19.0 * k, RAISED, Stroke::new(1.0, LINE));
    ui.painter()
        .line_segment([c, at(t, 15.0 * k)], Stroke::new(3.0 * k, TEXT));
    ui.painter().text(
        pos2(c.x, rect.top() + 78.0 * k),
        egui::Align2::CENTER_CENTER,
        p.format(*v),
        egui::FontId::monospace(14.0 * k),
        TEXT,
    );
    ui.painter().text(
        pos2(c.x, rect.top() + 96.0 * k),
        egui::Align2::CENTER_CENTER,
        p.name.trim(),
        egui::FontId::proportional(12.0 * k),
        MUTED,
    );
    if let Some(cap) = caption {
        ui.painter().text(
            pos2(c.x, rect.top() + 110.0 * k),
            egui::Align2::CENTER_CENTER,
            cap,
            egui::FontId::proportional(10.0 * k),
            MUTED,
        );
    }
    resp.on_hover_text("Drag or scroll. Shift = fine. Double-click = default.")
}

/// A labelled control for any parameter: list → combo box, number → slider.
/// Returns true when the user changed the value.
pub fn param_row(ui: &mut Ui, p: &Param, v: &mut f32, changed_from_saved: bool) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        let label = egui::RichText::new(p.name.trim()).color(if changed_from_saved {
            AMBER
        } else {
            MUTED
        });
        ui.add_sized([120.0, 20.0], egui::Label::new(label).truncate());
        // The control fills the rest of the row (the row is one column of a card).
        let rest = (ui.available_width() - 8.0).max(140.0);
        if !p.labels.is_empty() {
            let mut idx = (*v as f64 - p.min).round().max(0.0) as usize;
            let before = idx;
            egui::ComboBox::from_id_salt(p.key)
                .width(rest)
                .selected_text(p.format(*v))
                .show_ui(ui, |ui| {
                    for (i, l) in p.labels.iter().enumerate() {
                        ui.selectable_value(&mut idx, i, l.trim());
                    }
                });
            if idx != before {
                *v = (p.min + idx as f64) as f32;
                changed = true;
            }
        } else {
            let fmt = |x: f64, _: std::ops::RangeInclusive<usize>| p.format(x as f32);
            let log = matches!(p.display_unit(), "Hz" | "kHz") && p.min > 0.0;
            let mut x = *v as f64;
            ui.spacing_mut().slider_width = (rest - 90.0).max(80.0);
            let r = ui.add(
                egui::Slider::new(&mut x, p.min..=p.max)
                    .logarithmic(log)
                    .custom_formatter(fmt)
                    .step_by(if p.kind == 0 { 1.0 } else { 0.0 }),
            );
            if r.changed() {
                *v = x as f32;
                changed = true;
            }
            if r.double_clicked() {
                *v = p.default as f32;
                changed = true;
            }
        }
    });
    changed
}

/// Small coloured dot.
pub fn led(ui: &mut Ui, on: bool, color: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
    ui.painter()
        .circle_filled(r.center(), 4.0, if on { color } else { OFF });
}

/// A titled panel that takes the full width it is given.
pub fn card<R>(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(Color32::from_rgb(0x16, 0x19, 0x1C))
        .stroke(Stroke::new(1.0, LINE))
        .corner_radius(10)
        .inner_margin(12)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            // Columns use a justified layout; cards want plain left-aligned text.
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                heading(ui, title);
                ui.add_space(4.0);
                add(ui)
            })
            .inner
        })
        .inner
}

/// How many columns of about `min_width` fit in the current width.
pub fn column_count(ui: &Ui, min_width: f32) -> usize {
    ((ui.available_width() + 12.0) / min_width)
        .floor()
        .clamp(1.0, 4.0) as usize
}

/// Lay out `items` as cards over as many columns as fit. Each card goes to the column with
/// the fewest rows so far (`rows(item)` estimates a card's height).
/// `draw(ui, item)` draws one card's contents and returns any changes, which are collected.
pub fn card_columns<T, R>(
    ui: &mut Ui,
    min_width: f32,
    items: &[T],
    title: impl Fn(&T) -> String,
    rows: impl Fn(&T) -> usize,
    mut draw: impl FnMut(&mut Ui, &T) -> Vec<R>,
) -> Vec<R> {
    let n = column_count(ui, min_width);
    let mut load = vec![0usize; n];
    let mut slot = Vec::with_capacity(items.len());
    for it in items {
        let c = (0..n).min_by_key(|&c| load[c]).unwrap_or(0);
        load[c] += rows(it) + 2;
        slot.push(c);
    }
    let mut out = Vec::new();
    ui.columns(n, |cols| {
        for (it, &c) in items.iter().zip(&slot) {
            out.extend(card(&mut cols[c], &title(it), |ui| draw(ui, it)));
            cols[c].add_space(10.0);
        }
    });
    out
}

pub fn heading(ui: &mut Ui, s: &str) {
    ui.label(
        egui::RichText::new(s.to_uppercase())
            .size(11.0)
            .color(MUTED)
            .strong(),
    );
}
