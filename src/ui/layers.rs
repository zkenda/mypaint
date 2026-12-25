//! The layer list.

use egui::{Align2, Color32, ColorImage, Context, FontId, Pos2, Rect, ScrollArea, Sense, Stroke, TextureOptions, Ui, Vec2, pos2, vec2};
use photocraft_color::BlendMode;
use photocraft_doc::{Layer, LayerContent, LayerId};
use photocraft_geom::Rect as Px;
use serde_json::json;

use super::theme;
use super::widgets::{Scale, bar, icon_button, paint_icon, percent};
use crate::app::App;
use crate::engine::BLENDS;
use crate::keymap::Action;

pub fn header(app: &mut App, ui: &mut Ui) {
    ui.spacing_mut().item_spacing.x = 1.0;
    let ctx = ui.ctx().clone();
    let more = icon_button(ui, "ellipsis", 24.0, false, "More for this layer");
    egui::Popup::menu(&more).show(|ui| menu(app, ui));
    if icon_button(ui, "trash-2", 24.0, false, "Delete layer").clicked() {
        app.engine.on_mask = false;
        app.engine.run("layer.delete", json!({}));
    }
    if icon_button(ui, "copy", 24.0, false, "Duplicate layer  (Ctrl+J)").clicked() {
        app.act(&ctx, Action::DuplicateLayer);
    }
    if icon_button(ui, "folder-plus", 24.0, false, "Group this layer  (Ctrl+G)").clicked() {
        app.act(&ctx, Action::GroupLayer);
    }
    if icon_button(ui, "plus", 24.0, false, "New layer  (Ctrl+Shift+N)").clicked() {
        app.act(&ctx, Action::NewLayer);
    }
}

fn menu(app: &mut App, ui: &mut Ui) {
    ui.set_min_width(190.0);
    let ctx = ui.ctx().clone();
    let Some(l) = app.engine.active_layer() else { return };
    let (id, masked, on, clipped, group, name) = (l.id, l.mask.is_some(), l.mask.as_ref().is_some_and(|m| m.enabled), l.clipped, l.is_group(), l.name.clone());
    let go = |app: &mut App, ui: &mut Ui, label: &str, cmd: &str| {
        if ui.button(label).clicked() {
            app.engine.run(cmd, json!({}));
        }
    };
    if ui.button("Rename").clicked() {
        app.ui.renaming = Some((id, name));
    }
    if ui.button(if clipped { "Release clipping" } else { "Clip to the layer below" }).clicked() {
        app.engine.props(id, json!({ "clipped": !clipped }), None);
    }
    ui.separator();
    if masked {
        if ui.button(if on { "Turn the mask off" } else { "Turn the mask on" }).clicked() {
            app.engine.run("layer.layerMask.enabled", json!({ "enabled": !on }));
        }
        go(app, ui, "Apply the mask", "layer.layerMask.apply");
        go(app, ui, "Delete the mask", "layer.layerMask.delete");
    } else {
        if ui.button("Add a mask").clicked() && app.engine.run("layer.layerMask.revealAll", json!({})).is_some() {
            app.engine.on_mask = true;
        }
        if app.engine.has_selection() {
            go(app, ui, "Mask from the selection", "layer.layerMask.revealSelection");
        }
    }
    ui.separator();
    if ui.button(if group { "Merge group" } else { "Merge down  (Ctrl+E)" }).clicked() {
        app.act(&ctx, Action::MergeDown);
    }
    if group {
        go(app, ui, "Ungroup", "layer.ungroupLayers");
    }
    go(app, ui, "Merge visible", "layer.mergeVisible");
    go(app, ui, "Flatten", "layer.flattenImage");
    go(app, ui, "New layer from what is visible", "layer.stampVisible");
    app.engine.on_mask &= app.engine.active_layer().is_some_and(|l| l.mask.is_some());
}

/// One line of the list.
struct Row {
    id: LayerId,
    name: String,
    depth: usize,
    visible: bool,
    locked: bool,
    alpha: bool,
    clipped: bool,
    group: bool,
    mask: Option<bool>,
    parent: Option<LayerId>,
}

fn rows(app: &App) -> Vec<Row> {
    fn walk(layers: &[Layer], depth: usize, parent: Option<LayerId>, app: &App, out: &mut Vec<Row>) {
        // The topmost layer comes first.
        for l in layers.iter().rev() {
            out.push(Row {
                id: l.id,
                name: l.name.clone(),
                depth,
                visible: l.visible,
                locked: l.locks.all || l.locks.pixels,
                alpha: l.locks.transparency,
                clipped: l.clipped,
                group: l.is_group(),
                mask: l.mask.as_ref().map(|m| m.enabled),
                parent,
            });
            if let Some(c) = l.children().filter(|_| !app.ui.folded.contains(&l.id)) {
                walk(c, depth + 1, Some(l.id), app, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(&app.engine.doc().layers, 0, None, app, &mut out);
    out
}

pub fn panel(app: &mut App, ui: &mut Ui) {
    if let Some(l) = app.engine.active_layer() {
        let (id, mode, locks) = (l.id, l.blend, l.locks);
        let mut opacity = l.opacity;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            egui::ComboBox::from_id_salt("blend").selected_text(mode.label()).width(92.0).truncate().height(420.0).show_ui(ui, |ui| {
                for (i, g) in BLENDS.iter().enumerate() {
                    if i > 0 {
                        ui.separator();
                    }
                    let through = [BlendMode::PassThrough];
                    let first: &[BlendMode] = if i == 0 && matches!(l_content(app, id), Some(true)) { &through } else { &[] };
                    for m in first.iter().chain(g.iter()) {
                        if ui.selectable_label(mode == *m, m.label()).clicked() {
                            app.engine.props(id, json!({ "blend": m.key() }), None);
                        }
                    }
                }
            });
            let w = ui.available_width() - 56.0;
            if bar(ui, w, "Opacity", &mut opacity, 0.0..=1.0, Scale::Even, percent).changed() {
                app.engine.props(id, json!({ "opacity": opacity }), Some("opacity"));
            }
            if icon_button(ui, "contrast", 25.0, locks.transparency, "Alpha lock: paint only where there is paint  (Ctrl+/)").clicked() {
                app.engine.props(id, json!({ "locks": { "transparency": !locks.transparency } }), None);
            }
            let locked = locks.all;
            if icon_button(ui, if locked { "lock" } else { "lock-open" }, 25.0, locked, "Lock layer").clicked() {
                app.engine.props(id, json!({ "locks": { "all": !locked } }), None);
            }
        });
    }
    let rows = rows(app);
    let mut drop_at: Option<(LayerId, LayerId, &'static str)> = None;
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        for r in &rows {
            row(app, ui, r, &mut drop_at);
        }
    });
    if let Some((from, to, place)) = drop_at {
        app.engine.run("layer.moveTo", json!({ "layer": from.0, "target": to.0, "position": place }));
    }
}

/// Whether the layer is a group; `None` if it is gone.
fn l_content(app: &App, id: LayerId) -> Option<bool> {
    app.engine.doc().layer(id).map(|l| matches!(l.content, LayerContent::Group(_)))
}

fn row(app: &mut App, ui: &mut Ui, r: &Row, drop_at: &mut Option<(LayerId, LayerId, &'static str)>) {
    const H: f32 = 40.0;
    let on = app.engine.active() == Some(r.id);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), H), Sense::click_and_drag());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, &r.name));
    let fill = if on { theme::ACCENT.gamma_multiply(0.34) } else if resp.hovered() { theme::RAISED } else { theme::SUNK };
    ui.painter().rect_filled(rect, 6.0, fill);
    let mut x = rect.left() + 3.0;
    let mid = rect.center().y;
    let small = |ui: &Ui, x: f32, name: &str, tint: Color32, size: f32| paint_icon(ui, name, Rect::from_center_size(pos2(x, mid), Vec2::splat(size)), tint);

    let eye = Rect::from_center_size(pos2(x + 11.0, mid), vec2(22.0, H));
    let e = ui.interact(eye, resp.id.with("eye"), Sense::click());
    small(ui, x + 11.0, if r.visible { "eye" } else { "eye-off" }, if r.visible { theme::TEXT.gamma_multiply(0.8) } else { theme::DIM.gamma_multiply(0.5) }, 14.0);
    if e.on_hover_text("Show or hide. Alt-click shows it alone").clicked() {
        if ui.input(|i| i.modifiers.alt) {
            app.engine.run("layer.showOnly", json!({ "layer": r.id.0 }));
        } else {
            app.engine.props(r.id, json!({ "visible": !r.visible }), None);
        }
    }
    x += 24.0 + r.depth as f32 * 12.0;
    if r.clipped {
        small(ui, x + 5.0, "corner-down-right", theme::DIM, 11.0);
        x += 13.0;
    }
    if r.group {
        let f = Rect::from_center_size(pos2(x + 7.0, mid), vec2(16.0, H));
        let folded = app.ui.folded.contains(&r.id);
        if ui.interact(f, resp.id.with("fold"), Sense::click()).clicked() && !app.ui.folded.remove(&r.id) {
            app.ui.folded.insert(r.id);
        }
        small(ui, x + 7.0, if folded { "chevron-right" } else { "chevron-down" }, theme::DIM, 12.0);
        x += 16.0;
        small(ui, x + 9.0, "folder", theme::TEXT, 17.0);
        x += 22.0;
    } else {
        let t = Rect::from_min_size(pos2(x, rect.top() + 4.0), vec2(42.0, H - 8.0));
        thumb(app, ui, r.id, t, false);
        if on && !app.engine.on_mask && r.mask.is_some() {
            ui.painter().rect_stroke(t, 3.0, Stroke::new(1.5, Color32::WHITE), egui::StrokeKind::Outside);
        }
        if r.mask.is_some() && ui.interact(t, resp.id.with("paint"), Sense::click()).clicked() {
            app.engine.select(r.id);
        }
        x += 46.0;
    }
    if let Some(enabled) = r.mask {
        let t = Rect::from_min_size(pos2(x, rect.top() + 4.0), vec2(32.0, H - 8.0));
        thumb(app, ui, r.id, t, true);
        if on && app.engine.on_mask {
            ui.painter().rect_stroke(t, 3.0, Stroke::new(1.5, Color32::WHITE), egui::StrokeKind::Outside);
        }
        if !enabled {
            ui.painter().line_segment([t.left_bottom(), t.right_top()], Stroke::new(1.5, Color32::from_rgb(220, 90, 80)));
        }
        if ui.interact(t, resp.id.with("mask"), Sense::click()).on_hover_text("Paint on the mask: black hides, white shows").clicked() {
            app.engine.select(r.id);
            app.engine.on_mask = true;
        }
        x += 36.0;
    }
    let mut end = rect.right() - 6.0;
    for (yes, icon) in [(r.locked, "lock"), (r.alpha, "contrast")] {
        if yes {
            small(ui, end - 6.0, icon, theme::DIM, 11.0);
            end -= 15.0;
        }
    }
    let text = Rect::from_min_max(pos2(x + 2.0, rect.top()), pos2(end, rect.bottom()));
    if app.ui.renaming.as_ref().is_some_and(|(id, _)| *id == r.id) {
        let mut name = app.ui.renaming.take().map(|(_, n)| n).unwrap_or_default();
        let e = ui.put(text.shrink2(vec2(0.0, 8.0)), egui::TextEdit::singleline(&mut name));
        if e.lost_focus() {
            if !name.trim().is_empty() && name != r.name {
                app.engine.props(r.id, json!({ "name": name.trim() }), None);
            }
        } else {
            e.request_focus();
            app.ui.renaming = Some((r.id, name));
        }
    } else {
        let p = ui.painter().with_clip_rect(text.intersect(ui.clip_rect()));
        let c = if r.visible { theme::TEXT } else { theme::DIM };
        p.text(pos2(text.left(), mid), Align2::LEFT_CENTER, &r.name, FontId::proportional(12.0), c);
    }

    if resp.clicked() {
        app.engine.select(r.id);
    }
    if resp.double_clicked() {
        app.ui.renaming = Some((r.id, r.name.clone()));
    }
    if resp.secondary_clicked() {
        app.engine.select(r.id);
    }
    egui::Popup::context_menu(&resp).show(|ui| menu(app, ui));

    resp.dnd_set_drag_payload(r.id);
    if resp.dragged()
        && let Some(p) = ui.ctx().pointer_interact_pos()
    {
        let layer = egui::LayerId::new(egui::Order::Tooltip, resp.id.with("drag"));
        let g = ui.painter().layout_no_wrap(r.name.clone(), FontId::proportional(12.0), Color32::WHITE);
        let b = Rect::from_min_size(p + vec2(12.0, 4.0), g.size() + vec2(14.0, 8.0));
        let painter = ui.ctx().layer_painter(layer);
        painter.rect_filled(b, 6.0, theme::HOVER);
        painter.galley(b.min + vec2(7.0, 4.0), g, Color32::WHITE);
    }
    if let (Some(from), Some(p)) = (resp.dnd_hover_payload::<LayerId>(), ui.ctx().pointer_interact_pos())
        && *from != r.id
        && r.parent != Some(*from)
    {
        let t = (p.y - rect.top()) / rect.height();
        let place = if r.group && (0.3..0.7).contains(&t) { "inside" } else if t < 0.5 { "above" } else { "below" };
        let line = Stroke::new(2.0, theme::ACCENT);
        match place {
            "inside" => drop(ui.painter().rect_stroke(rect, 6.0, line, egui::StrokeKind::Inside)),
            "above" => drop(ui.painter().hline(rect.x_range(), rect.top() - 1.0, line)),
            _ => drop(ui.painter().hline(rect.x_range(), rect.bottom() + 1.0, line)),
        }
        if resp.dnd_release_payload::<LayerId>().is_some() {
            *drop_at = Some((*from, r.id, place));
        }
    }
}

/// The layer's (or its mask's) picture in `at`, drawn again when its pixels change.
fn thumb(app: &mut App, ui: &Ui, id: LayerId, at: Rect, mask: bool) {
    let [w, h] = app.engine.size().map(|v| v as f32);
    let k = (at.width() / w).min(at.height() / h);
    let r = Rect::from_center_size(at.center(), vec2(w * k, h * k));
    let painter = ui.painter();
    painter.rect_filled(r, 2.0, if mask { Color32::BLACK } else { app.page.paper.color32() });
    let Some(l) = app.engine.doc().layer(id) else { return };
    let s = if mask { l.mask.as_ref().map(|m| &m.surface) } else { l.surface() };
    let Some(s) = s else { return };
    let key = s.generation();
    let stale = {
        let map = if mask { &app.ui.mask_thumbs } else { &app.ui.layer_thumbs };
        map.get(&id).is_none_or(|(g, _)| *g != key)
    };
    if stale {
        let size = vec2(r.width() * 2.0, r.height() * 2.0).max(Vec2::splat(4.0));
        let img = sample(s, [w as u32, h as u32], [size.x as usize, size.y as usize], mask);
        let ctx: &Context = ui.ctx();
        let tex = ctx.load_texture("layer", img, TextureOptions::LINEAR);
        let map = if mask { &mut app.ui.mask_thumbs } else { &mut app.ui.layer_thumbs };
        map.insert(id, (key, tex));
    }
    let map = if mask { &app.ui.mask_thumbs } else { &app.ui.layer_thumbs };
    if let Some((_, t)) = map.get(&id) {
        painter.image(t.id(), r, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
    }
    painter.rect_stroke(r, 2.0, Stroke::new(1.0, Color32::from_black_alpha(90)), egui::StrokeKind::Outside);
}

/// `s` at a small size: a few samples per output pixel are plenty for a thumbnail, and reading
/// every pixel of every layer after each stroke would not be cheap.
fn sample(s: &photocraft_raster::Surface, from: [u32; 2], to: [usize; 2], mask: bool) -> ColorImage {
    const N: usize = 3;
    let (w, h) = (to[0].max(1), to[1].max(1));
    let mut sum = vec![[0.0f32; 4]; w * h];
    let has = s.content_bounds();
    let ch = s.channels();
    let mut row = vec![0.0f32; from[0] as usize * ch];
    for i in 0..h * N {
        let y = ((i as f32 + 0.5) / (h * N) as f32 * from[1] as f32) as i32;
        if !mask && (y < has.y0 || y >= has.y1) {
            continue;
        }
        s.read_samples_into(Px::new(0, y, from[0] as i32, y + 1), &mut row);
        for j in 0..w * N {
            let x = ((j as f32 + 0.5) / (w * N) as f32 * from[0] as f32) as usize;
            let p = &row[x * ch..(x + 1) * ch];
            let o = &mut sum[i / N * w + j / N];
            let (c, a) = match ch {
                1 | 2 => ([p[0]; 3], if ch == 2 { p[1] } else { 1.0 }),
                _ => ([p[0], p[1], p[2]], if ch > 3 { p[3] } else { 1.0 }),
            };
            for k in 0..3 {
                o[k] += c[k] * a;
            }
            o[3] += a;
        }
    }
    let n = (N * N) as f32;
    let px = sum.iter().map(|p| Color32::from_rgba_premultiplied((p[0] / n * 255.0) as u8, (p[1] / n * 255.0) as u8, (p[2] / n * 255.0) as u8, (p[3] / n * 255.0) as u8)).collect();
    ColorImage::new([w, h], px)
}
