//! Look and custom widgets.

use eframe::egui::{self, Color32, Response, Sense, Stroke, Ui, pos2, vec2};
use kindling_core::params::Param;

pub const RAISED: Color32 = Color32::from_rgb(0x1D, 0x21, 0x25);
pub const LINE: Color32 = Color32::from_rgb(0x2A, 0x2F, 0x35);
pub const TEXT: Color32 = Color32::from_rgb(0xEC, 0xEF, 0xF1);
pub const MUTED: Color32 = Color32::from_rgb(0x9A, 0xA3, 0xAB);
pub const AMBER: Color32 = Color32::from_rgb(0xF2, 0xA3, 0x3A);
pub const TEAL: Color32 = Color32::from_rgb(0x5E, 0xC2, 0xB7);
/// The amp itself on the stage view: a hotter red-orange than the PRE amber.
pub const FIRE: Color32 = Color32::from_rgb(0xEC, 0x5B, 0x3A);
/// Accent for general panels (globals, controls, backup).
pub const STEEL: Color32 = Color32::from_rgb(0x86, 0xB4, 0xD4);

pub fn theme(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    // Panels are see-through: the painted metal backdrop shows behind them.
    v.panel_fill = Color32::TRANSPARENT;
    v.window_fill = Color32::from_rgb(0x1A, 0x1D, 0x21);
    v.window_stroke = Stroke::new(1.0, Color32::from_black_alpha(230));
    v.window_corner_radius = egui::CornerRadius::same(10);
    v.menu_corner_radius = egui::CornerRadius::same(8);
    v.window_shadow = egui::epaint::Shadow {
        offset: [0, 8],
        blur: 28,
        spread: 0,
        color: Color32::from_black_alpha(170),
    };
    v.popup_shadow = egui::epaint::Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(160),
    };
    // Text fields and slider tracks are dark wells, like display windows.
    v.extreme_bg_color = Color32::from_rgb(0x08, 0x09, 0x0A);
    v.text_edit_bg_color = Some(Color32::from_rgb(0x08, 0x09, 0x0A));
    v.faint_bg_color = RAISED;
    v.selection.bg_fill = Color32::from_rgb(0x5A, 0x3D, 0x14);
    v.selection.stroke = Stroke::new(1.0, AMBER);
    v.hyperlink_color = AMBER;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    // Buttons, dropdowns and slider knobs: raised metal caps with a dark outline.
    let cap = Color32::from_rgb(0x34, 0x39, 0x40);
    let r6 = egui::CornerRadius::same(6);
    v.widgets.inactive.bg_fill = Color32::from_rgb(0x4A, 0x50, 0x58);
    v.widgets.inactive.weak_bg_fill = cap;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, Color32::from_black_alpha(220));
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.inactive.corner_radius = r6;
    v.widgets.hovered.bg_fill = Color32::from_rgb(0x5A, 0x60, 0x68);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x40, 0x46, 0x4E);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(0x6A, 0x70, 0x78));
    v.widgets.hovered.corner_radius = r6;
    v.widgets.active.bg_fill = AMBER;
    v.widgets.active.weak_bg_fill = Color32::from_rgb(0x26, 0x2A, 0x2F);
    v.widgets.active.bg_stroke = Stroke::new(1.0, AMBER);
    v.widgets.active.corner_radius = r6;
    v.widgets.open.weak_bg_fill = Color32::from_rgb(0x26, 0x2A, 0x2F);
    v.widgets.open.bg_stroke = Stroke::new(1.0, AMBER);
    v.widgets.open.corner_radius = r6;
    v.widgets.noninteractive.corner_radius = r6;
    v.handle_shape = egui::style::HandleShape::Rect { aspect_ratio: 0.55 };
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

/// Rotary knob over `[min, max]` at `k` times the normal size, value arc in `col`.
/// Drag up/down, scroll, double-click for default. `ghost`: the saved value, drawn faintly.
pub fn knob_colored(
    ui: &mut Ui,
    p: &Param,
    v: &mut f32,
    ghost: Option<f32>,
    k: f32,
    caption: Option<&str>,
    col: Color32,
) -> Response {
    let size = vec2(76.0, 106.0 + if caption.is_some() { 14.0 } else { 0.0 }) * k;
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
    let c = pos2(rect.center().x, rect.top() + 38.0 * k);
    let t = ((*v - min) / span).clamp(0.0, 1.0);
    let g = ghost
        .filter(|g| (g - *v).abs() > 1e-6)
        .map(|g| ((g - min) / span).clamp(0.0, 1.0));
    crate::skin::knob(ui, c, 28.0 * k, t, g, col, resp.hovered() || resp.dragged());
    ui.painter().text(
        pos2(c.x, rect.top() + 80.0 * k),
        egui::Align2::CENTER_CENTER,
        p.format(*v),
        egui::FontId::monospace(14.0 * k),
        TEXT,
    );
    ui.painter().text(
        pos2(c.x, rect.top() + 98.0 * k),
        egui::Align2::CENTER_CENTER,
        p.name.trim(),
        egui::FontId::proportional(12.0 * k),
        MUTED,
    );
    if let Some(cap) = caption {
        ui.painter().text(
            pos2(c.x, rect.top() + 112.0 * k),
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
/// A titled panel that takes the full width it is given.
pub fn card<R>(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    crate::skin::section(ui, title, STEEL, true, |ui| {
        // Columns use a justified layout; cards want plain left-aligned text.
        ui.with_layout(egui::Layout::top_down(egui::Align::Min), add)
            .inner
    })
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
