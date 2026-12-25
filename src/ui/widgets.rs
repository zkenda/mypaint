//! The few controls the whole interface is made of.

use egui::{Align2, Color32, CornerRadius, CursorIcon, FontId, ImageSource, Rect, Response, Sense, Stroke, TextStyle, Ui, Vec2, WidgetInfo, Role, pos2, vec2};

use super::theme;

macro_rules! icons {
    ($($name:literal)+) => {
        /// An icon of `assets/icons` by name.
        pub fn icon(name: &str) -> ImageSource<'static> {
            match name {
                $($name => egui::include_image!(concat!("../../assets/icons/", $name, ".svg")),)+
                _ => egui::include_image!("../../assets/icons/circle.svg"),
            }
        }
    };
}

icons! {
    "brush" "eraser" "droplet" "droplets" "pipette" "hand" "rotate-cw" "lasso-select" "square-dashed" "wand-sparkles" "paint-bucket" "slash"
    "square" "circle" "crop" "scaling" "undo-2" "redo-2" "layers" "folder" "folder-plus" "plus" "trash-2" "copy" "eye" "eye-off" "lock" "lock-open"
    "star" "settings" "sliders-horizontal" "image" "palette" "flip-horizontal-2" "maximize" "minimize" "x" "chevron-down" "chevron-right"
    "arrow-left-right" "menu" "save" "download" "upload" "history" "film" "blend" "notebook" "merge" "ellipsis" "search" "check" "fingerprint"
    "corner-down-right" "refresh-cw" "tablet" "keyboard" "circle-dashed" "shapes" "axis-3d" "contrast" "between-vertical-end" "panels-top-left"
    "perspective-grid" "perspective-ruler"
}

pub fn paint_icon(ui: &Ui, name: &str, rect: Rect, tint: Color32) {
    egui::Image::new(icon(name)).tint(tint).paint_at(ui, rect);
}

/// A square button with an icon. `on` marks the chosen tool or an active switch.
pub fn icon_button(ui: &mut Ui, name: &str, size: f32, on: bool, tip: &str) -> Response {
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::Button, ui.is_enabled(), on, tip));
    if ui.is_rect_visible(rect) {
        let fill = if on { theme::ACCENT.gamma_multiply(0.42) } else if r.hovered() { theme::HOVER } else { Color32::TRANSPARENT };
        ui.painter().rect_filled(rect, CornerRadius::same(7), fill);
        let tint = if !ui.is_enabled() { theme::DIM.gamma_multiply(0.45) } else if on || r.hovered() { Color32::WHITE } else { theme::TEXT.gamma_multiply(0.85) };
        paint_icon(ui, name, Rect::from_center_size(rect.center(), Vec2::splat((size * 0.56).round())), tint);
        if r.has_focus() {
            ui.painter().rect_stroke(rect, CornerRadius::same(7), Stroke::new(1.0, theme::ACCENT), egui::StrokeKind::Inside);
        }
    }
    if tip.is_empty() { r } else { r.on_hover_text(tip) }
}

/// How a [`bar`] maps its length to its value.
#[derive(Clone, Copy, PartialEq)]
pub enum Scale {
    Even,
    /// Finer at the low end, for sizes.
    Fine,
}

/// A slider that is its own label: drag to change, scroll to nudge, double-click to type.
#[allow(clippy::too_many_arguments)]
pub fn bar(ui: &mut Ui, width: f32, label: &str, v: &mut f32, range: std::ops::RangeInclusive<f32>, scale: Scale, show: impl Fn(f32) -> String) -> Response {
    let (lo, hi) = (*range.start(), *range.end());
    let to = |v: f32| {
        let t = ((v - lo) / (hi - lo)).clamp(0.0, 1.0);
        if scale == Scale::Fine { t.powf(1.0 / 3.0) } else { t }
    };
    let from = |t: f32| {
        let t = t.clamp(0.0, 1.0);
        lo + (hi - lo) * if scale == Scale::Fine { t.powi(3) } else { t }
    };
    let (rect, mut r) = ui.allocate_exact_size(vec2(width, 24.0), Sense::click_and_drag());
    let typing = r.id.with("typing");
    if let Some(mut text) = ui.data(|d| d.get_temp::<String>(typing)) {
        let edit = ui.put(rect, egui::TextEdit::singleline(&mut text).id(typing.with("edit")).desired_width(width).align(egui::Align2::CENTER_CENTER));
        let done = edit.lost_focus() || ui.input(|i| i.key_pressed(egui::Key::Enter));
        if done {
            if let Ok(n) = text.trim().trim_end_matches(['%', 'p', 'x', '°']).trim().parse::<f32>() {
                // Percentages are shown times a hundred.
                let n = if show(hi).ends_with('%') { n / 100.0 } else { n };
                *v = n.clamp(lo, hi);
                r.mark_changed();
            }
            ui.data_mut(|d| d.remove_temp::<String>(typing));
        } else {
            edit.request_focus();
            ui.data_mut(|d| d.insert_temp(typing, text));
        }
        return r;
    }
    if r.double_clicked() {
        let t = show(*v).trim_end_matches(['%', 'p', 'x', '°', ' ']).to_owned();
        ui.data_mut(|d| d.insert_temp(typing, t));
    } else if let Some(p) = r.interact_pointer_pos().filter(|_| r.dragged() || (r.is_pointer_button_down_on() && !r.double_clicked())) {
        let next = if ui.input(|i| i.modifiers.shift) {
            // Shift drags finely from where the value is.
            from(to(*v) + r.drag_delta().x / rect.width() * 0.2)
        } else {
            from((p.x - rect.left()) / rect.width())
        };
        if next != *v {
            *v = next;
            r.mark_changed();
        }
    } else if r.hovered() {
        let s = ui.input(|i| i.smooth_scroll_delta().y);
        if s != 0.0 {
            *v = from(to(*v) + s / 900.0);
            r.mark_changed();
        }
    }
    r.widget_info(|| WidgetInfo::slider(ui.is_enabled(), f64::from(*v), label));
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let round = CornerRadius::same(6);
        p.rect_filled(rect, round, theme::SUNK);
        let fill = rect.with_max_x(rect.left() + rect.width() * to(*v));
        let c = if r.hovered() || r.dragged() { theme::ACCENT.gamma_multiply(0.55) } else { theme::ACCENT.gamma_multiply(0.36) };
        p.with_clip_rect(fill.intersect(ui.clip_rect())).rect_filled(rect, round, c);
        let font = TextStyle::Small.resolve(ui.style());
        let value = p.text(pos2(rect.right() - 8.0, rect.center().y), Align2::RIGHT_CENTER, show(*v), FontId::new(11.5, font.family.clone()), Color32::WHITE);
        // A bar too narrow for both keeps the value.
        let label = p.layout_no_wrap(label.to_owned(), FontId::new(11.5, font.family), theme::TEXT.gamma_multiply(0.85));
        if rect.left() + 8.0 + label.size().x + 4.0 < value.left() {
            p.galley(pos2(rect.left() + 8.0, rect.center().y - label.size().y / 2.0), label, theme::TEXT);
        }
    }
    r.on_hover_cursor(CursorIcon::ResizeHorizontal)
}

pub fn percent(v: f32) -> String {
    format!("{:.0}%", v * 100.0)
}

pub fn pixels(v: f32) -> String {
    if v < 10.0 { format!("{v:.1} px") } else { format!("{v:.0} px") }
}

pub fn percent_bar(ui: &mut Ui, width: f32, label: &str, v: &mut f32) -> Response {
    bar(ui, width, label, v, 0.0..=1.0, Scale::Even, percent)
}

/// A row that switches something on or off.
pub fn switch(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    let font = TextStyle::Body.resolve(ui.style());
    let text = ui.painter().layout_no_wrap(label.to_owned(), font, theme::TEXT);
    let (rect, mut r) = ui.allocate_exact_size(vec2(40.0 + text.size().x, 22.0), Sense::click());
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    r.widget_info(|| WidgetInfo::selected(Role::CheckBox, ui.is_enabled(), *on, label));
    let t = ui.ctx().animate_bool(r.id, *on);
    let track = Rect::from_min_size(pos2(rect.left(), rect.center().y - 8.0), vec2(30.0, 16.0));
    let mix = |a: Color32, b: Color32| a.lerp_to_gamma(b, t);
    ui.painter().rect_filled(track, CornerRadius::same(8), mix(theme::HOVER, theme::ACCENT));
    ui.painter().circle_filled(pos2(track.left() + 8.0 + 14.0 * t, track.center().y), 6.0, Color32::WHITE);
    ui.painter().galley(pos2(rect.left() + 38.0, rect.center().y - text.size().y / 2.0), text, theme::TEXT);
    r
}

/// A color to click on.
pub fn swatch(ui: &mut Ui, c: [u8; 3], size: Vec2, chosen: bool) -> Response {
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    let [red, green, blue] = c;
    r.widget_info(|| WidgetInfo::labeled(Role::ColorWell, ui.is_enabled(), format!("#{red:02x}{green:02x}{blue:02x}")));
    ui.painter().rect_filled(rect, CornerRadius::same(4), Color32::from_rgb(red, green, blue));
    let edge = if chosen { Stroke::new(2.0, Color32::WHITE) } else if r.hovered() { Stroke::new(1.5, Color32::from_white_alpha(190)) } else { Stroke::new(1.0, Color32::from_black_alpha(90)) };
    ui.painter().rect_stroke(rect, CornerRadius::same(4), edge, egui::StrokeKind::Inside);
    r
}

/// A section title that folds what is under it.
pub fn section(ui: &mut Ui, open: &mut bool, title: &str, extra: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        let (rect, r) = ui.allocate_exact_size(vec2(92.0, 24.0), Sense::click());
        if r.clicked() {
            *open = !*open;
        }
        r.widget_info(|| WidgetInfo::selected(Role::DisclosureTriangle, true, *open, title));
        let tint = if r.hovered() { Color32::WHITE } else { theme::DIM };
        paint_icon(ui, if *open { "chevron-down" } else { "chevron-right" }, Rect::from_center_size(pos2(rect.left() + 8.0, rect.center().y), Vec2::splat(12.0)), tint);
        ui.painter().text(pos2(rect.left() + 20.0, rect.center().y), Align2::LEFT_CENTER, title, FontId::proportional(12.0), tint);
        if *open {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), extra);
        }
    });
}

/// Choices side by side, one of them chosen.
pub fn choices<T: PartialEq + Copy>(ui: &mut Ui, v: &mut T, all: &[(T, &str)]) -> bool {
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(3.0, 3.0);
        for (x, name) in all {
            if ui.selectable_label(*v == *x, *name).clicked() && *v != *x {
                *v = *x;
                changed = true;
            }
        }
    });
    changed
}

pub fn hint(ui: &mut Ui, text: &str) {
    ui.label(egui::RichText::new(text).small().color(theme::DIM));
}
