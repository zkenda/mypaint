//! The colour wheel, recent colours, palettes and the mixing palette's window.

use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{Color32, Context, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2};

use super::widgets::{self, icon_button, swatch};
use super::{theme, window};
use crate::app::{App, What};
use crate::pad::{self, Mode, Pad};
use crate::settings::{Swatches, bytes, floats};

pub fn hsv(c: [f32; 3]) -> [f32; 3] {
    let [r, g, b] = c;
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    let h = if d <= 1e-6 {
        0.0
    } else if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    } / 6.0;
    [h, if max > 1e-6 { d / max } else { 0.0 }, max]
}

pub fn rgb([h, s, v]: [f32; 3]) -> [f32; 3] {
    [5.0f32, 3.0, 1.0].map(|n| {
        let k = (n + h.rem_euclid(1.0) * 6.0).rem_euclid(6.0);
        v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)
    })
}

fn c32(c: [f32; 3]) -> Color32 {
    let [r, g, b] = bytes(c);
    Color32::from_rgb(r, g, b)
}

pub fn header(app: &mut App, ui: &mut Ui) {
    let [r, g, b] = bytes(app.set.foreground);
    let mut hex = app.ui.hex.clone().unwrap_or_else(|| format!("{r:02X}{g:02X}{b:02X}"));
    let e = ui.add_sized(vec2(66.0, 22.0), egui::TextEdit::singleline(&mut hex).char_limit(7).font(egui::TextStyle::Monospace).align(egui::Align2::CENTER_CENTER));
    if e.has_focus() {
        app.ui.hex = Some(hex.clone());
    }
    if e.lost_focus() {
        if let Some(c) = parse_hex(&hex) {
            app.set.foreground = floats(c);
        }
        app.ui.hex = None;
    }
    if icon_button(ui, "arrow-left-right", 22.0, false, "Swap foreground and background  (X)").clicked() {
        std::mem::swap(&mut app.set.foreground, &mut app.set.background);
    }
}

fn parse_hex(s: &str) -> Option<[u8; 3]> {
    let s = s.trim().trim_start_matches('#');
    let v = u32::from_str_radix(s, 16).ok()?;
    match s.len() {
        6 => Some([(v >> 16) as u8, (v >> 8) as u8, v as u8]),
        3 => Some([(v >> 8 & 15) as u8 * 17, (v >> 4 & 15) as u8 * 17, (v & 15) as u8 * 17]),
        _ => None,
    }
}

pub fn panel(app: &mut App, ui: &mut Ui) {
    let side = ui.available_width().min(ui.ctx().content_rect().height() * 0.225).max(130.0);
    ui.vertical_centered(|ui| wheel(app, ui, side));
    ui.add_space(2.0);
    recent(app, ui);
    palettes(app, ui);
}

fn wheel(app: &mut App, ui: &mut Ui, side: f32) {
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(side), Sense::click_and_drag());
    let c = rect.center();
    let outer = side / 2.0 - 2.0;
    let inner = outer * 0.83;
    let half = inner * 0.68;
    let square = Rect::from_center_size(c, Vec2::splat(half * 2.0));

    let now = hsv(app.set.foreground);
    // Grey has no hue and black no saturation; the wheel stays where it was put.
    if app.ui.hue_of != Some(app.set.foreground) && now[1] > 0.004 && now[2] > 0.004 {
        app.ui.hue = now[0];
    }
    app.ui.hue_of = Some(app.set.foreground);
    let held = ui.scope_id().with("wheel part");
    if let Some(p) = r.interact_pointer_pos().filter(|_| r.is_pointer_button_down_on()) {
        let mut on_ring: Option<bool> = ui.data(|d| d.get_temp(held));
        if on_ring.is_none() || r.drag_started() && !r.dragged() {
            on_ring = Some(p.distance(c) > (inner + half) / 2.0 + 4.0 && !square.contains(p));
            ui.data_mut(|d| d.insert_temp(held, on_ring.unwrap_or(false)));
        }
        let hue = if on_ring == Some(true) { ((p - c).angle() / std::f32::consts::TAU + 0.25).rem_euclid(1.0) } else { app.ui.hue };
        let (s, v) = if on_ring == Some(true) {
            // Turning the hue of a grey would show nothing.
            (now[1], now[2])
        } else {
            (((p.x - square.left()) / square.width()).clamp(0.0, 1.0), 1.0 - ((p.y - square.top()) / square.height()).clamp(0.0, 1.0))
        };
        app.ui.hue = hue;
        app.set.foreground = rgb([hue, s, v]);
        app.ui.hue_of = Some(app.set.foreground);
    } else {
        ui.data_mut(|d| d.remove_temp::<bool>(held));
    }

    let p = ui.painter();
    let mut ring = Mesh::default();
    const N: u32 = 96;
    for i in 0..=N {
        let t = i as f32 / N as f32;
        let dir = Vec2::angled((t - 0.25) * std::f32::consts::TAU);
        let color = c32(rgb([t, 1.0, 1.0]));
        ring.vertices.push(Vertex { pos: c + dir * inner, uv: WHITE_UV, color });
        ring.vertices.push(Vertex { pos: c + dir * outer, uv: WHITE_UV, color });
        if i < N {
            let k = i * 2;
            ring.indices.extend([k, k + 1, k + 2, k + 1, k + 3, k + 2]);
        }
    }
    p.add(Shape::mesh(ring));
    for r in [inner, outer] {
        p.circle_stroke(c, r, Stroke::new(1.5, theme::PANEL));
    }
    // A fine grid, as two triangles would bend the shades.
    let mut sv = Mesh::default();
    const G: u32 = 20;
    for y in 0..=G {
        for x in 0..=G {
            let (s, v) = (x as f32 / G as f32, 1.0 - y as f32 / G as f32);
            let pos = pos2(square.left() + s * square.width(), square.top() + (1.0 - v) * square.height());
            sv.vertices.push(Vertex { pos, uv: WHITE_UV, color: c32(rgb([app.ui.hue, s, v])) });
            if x < G && y < G {
                let k = y * (G + 1) + x;
                sv.indices.extend([k, k + 1, k + G + 1, k + 1, k + G + 2, k + G + 1]);
            }
        }
    }
    p.add(Shape::mesh(sv));
    p.rect_stroke(square, 2.0, Stroke::new(1.5, theme::PANEL), egui::StrokeKind::Outside);

    let mark = |at: Pos2, fill: Color32| {
        p.circle(at, 6.5, fill, Stroke::new(2.0, Color32::WHITE));
        p.circle_stroke(at, 8.0, Stroke::new(1.0, Color32::from_black_alpha(140)));
    };
    let dir = Vec2::angled((app.ui.hue - 0.25) * std::f32::consts::TAU);
    mark(c + dir * (inner + outer) / 2.0, c32(rgb([app.ui.hue, 1.0, 1.0])));
    let now = hsv(app.set.foreground);
    mark(pos2(square.left() + now[1] * square.width(), square.bottom() - now[2] * square.height()), c32(app.set.foreground));
}

fn recent(app: &mut App, ui: &mut Ui) {
    let n = 12;
    let w = (ui.available_width() - 3.0 * (n - 1) as f32) / n as f32;
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), w.min(20.0)), Sense::hover());
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(row).layout(egui::Layout::left_to_right(egui::Align::Center)));
    ui.spacing_mut().item_spacing.x = 3.0;
    if app.set.recent.is_empty() {
        widgets::hint(&mut ui, "Colours you paint with appear here");
        return;
    }
    let mut pick = None;
    for c in app.set.recent.iter().take(n) {
        if swatch(&mut ui, *c, vec2(w, row.height()), false).clicked() {
            pick = Some(*c);
        }
    }
    if let Some(c) = pick {
        app.set.foreground = floats(c);
    }
}

fn palettes(app: &mut App, ui: &mut Ui) {
    let current = app.set.palette.min(app.set.palettes.len().saturating_sub(1));
    app.set.palette = current;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        let name = app.set.palettes.get(current).map_or("No palette", |p| p.name.as_str()).to_owned();
        egui::ComboBox::from_id_salt("palette").selected_text(name).width(ui.available_width() - 82.0).show_ui(ui, |ui| {
            for (i, p) in app.set.palettes.iter().enumerate() {
                ui.selectable_value(&mut app.set.palette, i, &p.name);
            }
        });
        if icon_button(ui, "plus", 24.0, false, "Add the current colour to this palette").clicked() {
            let c = bytes(app.set.foreground);
            if app.set.palettes.is_empty() {
                app.set.palettes.push(Swatches { name: "My palette".into(), colors: Vec::new() });
            }
            let p = &mut app.set.palettes[current];
            if !p.colors.contains(&c) {
                p.colors.push(c);
            }
        }
        let more = icon_button(ui, "ellipsis", 24.0, false, "Palettes");
        egui::Popup::menu(&more).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            if let Some(p) = app.set.palettes.get_mut(current) {
                ui.add(egui::TextEdit::singleline(&mut p.name).desired_width(150.0));
            }
            if ui.button("New palette").clicked() {
                app.set.palettes.push(Swatches { name: format!("Palette {}", app.set.palettes.len() + 1), colors: Vec::new() });
                app.set.palette = app.set.palettes.len() - 1;
                ui.close();
            }
            if ui.button("New from recent colours").clicked() {
                app.set.palettes.push(Swatches { name: format!("Palette {}", app.set.palettes.len() + 1), colors: app.set.recent.clone() });
                app.set.palette = app.set.palettes.len() - 1;
                ui.close();
            }
            if ui.add_enabled(app.set.palettes.len() > 1, egui::Button::new("Delete this palette")).clicked() {
                app.set.palettes.remove(current);
                app.set.palette = 0;
                ui.close();
            }
        });
    });
    let mut take = None;
    if let Some(p) = app.set.palettes.get_mut(app.set.palette) {
        let n = 11;
        let w = ((ui.available_width() - 3.0 * (n - 1) as f32) / n as f32).floor();
        let mut remove = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(3.0, 3.0);
            for (i, c) in p.colors.iter().enumerate() {
                let r = swatch(ui, *c, vec2(w, 17.0), bytes(app.set.foreground) == *c);
                if r.clicked() {
                    take = Some(*c);
                }
                egui::Popup::context_menu(&r).show(|ui| {
                    if ui.button("Remove").clicked() {
                        remove = Some(i);
                    }
                });
            }
        });
        if let Some(i) = remove {
            p.colors.remove(i);
        }
    }
    if let Some(c) = take {
        app.set.foreground = floats(c);
    }
}

/// The board for dabbing colours together and picking up the mix.
pub fn pad_window(app: &mut App, ctx: &Context) {
    let mut open = true;
    let size = vec2(336.0, 300.0);
    window(app, "Mixing palette", size).open(&mut open).show(ctx, |ui| {
        let Some(mut pad) = app.ui.pad.take() else { return };
        ui.horizontal(|ui| {
            widgets::choices(ui, &mut pad.mode, &[(Mode::Dab, "Dab"), (Mode::Mix, "Stir"), (Mode::Pick, "Pick up"), (Mode::Try, "My brush")]);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                if icon_button(ui, "trash-2", 26.0, false, "Wipe the palette clean").clicked() {
                    pad.clear();
                }
                if icon_button(ui, "undo-2", 26.0, false, "Undo on the palette").clicked() {
                    pad.undo();
                }
            });
        });
        let w = size.x - 24.0;
        let (rect, r) = ui.allocate_exact_size(vec2(w, w * pad::SIZE[1] as f32 / pad::SIZE[0] as f32), Sense::click_and_drag());
        drive_pad(app, ctx, &mut pad, rect, ui.layer_id());
        pad.paint(ui.painter(), rect);
        if r.hovered() || pad.busy() {
            if let Some(at) = app.pointer {
                let scale = rect.width() / pad::SIZE[0] as f32;
                let radius = match pad.mode {
                    Mode::Pick => 6.0,
                    Mode::Try => app.brushes[0].settings.size / 2.0 * scale,
                    _ => pad.size / 2.0 * scale,
                };
                ctx.set_cursor_icon(egui::CursorIcon::None);
                let p = ui.painter().with_clip_rect(rect);
                p.circle_stroke(at, radius + 0.8, Stroke::new(1.0, Color32::from_black_alpha(130)));
                p.circle_stroke(at, radius, Stroke::new(1.0, Color32::WHITE));
            }
        }
        ui.horizontal(|ui| {
            widgets::bar(ui, 120.0, "Knife", &mut pad.size, 8.0..=160.0, widgets::Scale::Even, widgets::pixels);
            widgets::switch(ui, &mut app.set.pigment, "Mix as paint").on_hover_text("Blue and yellow make green, as pigments do. Off, colours mix as light. This also sets how wet brushes mix on the canvas");
        });
        widgets::hint(ui, "Hold Alt to pick up a mixed colour.");
        app.ui.pad = Some(pad);
    });
    app.ui.show_pad &= open;
}

fn drive_pad(app: &mut App, ctx: &Context, pad: &mut Pad, rect: Rect, layer: egui::LayerId) {
    let proj = Pad::projection(rect, ctx.pixels_per_point());
    let alt = ctx.input(|i| i.modifiers.alt);
    let events = app.ui.pad_events.take().unwrap_or_default();
    let mut batch = Vec::new();
    for ev in &events {
        match ev.what {
            What::Down(egui::PointerButton::Primary) if rect.contains(ev.pos) && ctx.layer_id_at(ev.pos) == Some(layer) => {
                if alt || pad.mode == Mode::Pick {
                    if let Some(c) = pad.pick(proj.to_doc(ev.pos)) {
                        app.set_foreground(c);
                    }
                } else {
                    let p = app.stroke_point(&proj, ev);
                    let how = app.how(crate::app::Tool::Brush, proj.view.zoom);
                    let own = app.brushes[0].clone();
                    pad.start(how, &own, p);
                }
            }
            What::Move if pad.busy() => batch.push(app.stroke_point(&proj, ev)),
            What::Move if (alt || pad.mode == Mode::Pick) && rect.contains(ev.pos) && ctx.input(|i| i.pointer.primary_down()) => {
                if let Some(c) = pad.pick(proj.to_doc(ev.pos)) {
                    app.set_foreground(c);
                }
            }
            What::Up(egui::PointerButton::Primary) if pad.busy() => {
                pad.push(&std::mem::take(&mut batch));
                pad.end();
            }
            _ => {}
        }
    }
    pad.push(&batch);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsv_and_rgb_are_inverses() {
        for c in [[0.2, 0.7, 0.4], [1.0, 0.0, 0.0], [0.1, 0.1, 0.9], [0.5, 0.5, 0.5], [0.9, 0.2, 0.8]] {
            let back = rgb(hsv(c));
            assert!(c.iter().zip(&back).all(|(a, b)| (a - b).abs() < 1e-4), "{c:?} -> {back:?}");
        }
    }

    #[test]
    fn hex_colours() {
        assert_eq!(parse_hex("#ff8000"), Some([255, 128, 0]));
        assert_eq!(parse_hex("f80"), Some([255, 136, 0]));
        assert_eq!((parse_hex("ff80"), parse_hex("nothex")), (None, None));
    }
}
