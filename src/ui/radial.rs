//! The radial menu: brushes, colors and tools around the pen.

use egui::epaint::Mesh;
use egui::{Align2, Area, Color32, Context, FontId, Id, Order, Pos2, Rect, Shape, Stroke, Vec2, vec2};

use super::theme;
use super::widgets::paint_icon;
use crate::app::{App, What};
use crate::settings::Slot;

const INNER: f32 = 34.0;
const OUTER: f32 = 112.0;

/// The slot in the direction of `at`, if it is far enough from the middle to mean one.
pub fn slot_at(center: Pos2, at: Pos2, slots: usize) -> Option<usize> {
    let d = at - center;
    if slots == 0 || d.length() < INNER * 0.8 {
        return None;
    }
    // The first slot points up; the others follow clockwise.
    let turn = (d.angle() + std::f32::consts::FRAC_PI_2) / std::f32::consts::TAU;
    Some(((turn * slots as f32).round() as i64).rem_euclid(slots as i64) as usize)
}

pub fn show(app: &mut App, ctx: &Context) {
    let Some(r) = app.radial else { return };
    let n = app.set.radial.len();
    let at = app.pointer.unwrap_or(r.center);
    let hot = slot_at(r.center, at, n);
    // Near an edge of the window the menu moves inwards; directions still count from the pen.
    let area = ctx.content_rect().shrink(OUTER + 10.0);
    let c = if area.is_positive() { r.center.clamp(area.min, area.max) } else { r.center };
    let brushes: Vec<String> = app.set.radial.iter().filter_map(|s| if let Slot::Brush(id) = s { Some(id.clone()) } else { None }).collect();
    for id in brushes {
        super::brush_panel::texture(app, ctx, &id);
    }
    let labels: Vec<String> = app.set.radial.iter().map(|s| label(app, s)).collect();
    Area::new(Id::unique("radial")).order(Order::Tooltip).fixed_pos(c - Vec2::splat(OUTER)).interactable(false).show(ctx, |ui| {
        ui.allocate_space(Vec2::splat(OUTER * 2.0));
        let p = ui.painter().clone().with_clip_rect(ctx.content_rect());
        p.circle_filled(c, OUTER + 3.0, Color32::from_black_alpha(70));
        for (i, s) in app.set.radial.iter().enumerate() {
            let step = std::f32::consts::TAU / n as f32;
            let mid = i as f32 * step - std::f32::consts::FRAC_PI_2;
            let gap = 0.02;
            let (a0, a1) = (mid - step / 2.0 + gap, mid + step / 2.0 - gap);
            let on = hot == Some(i);
            let fill = match s {
                Slot::Color([r, g, b]) => Color32::from_rgb(*r, *g, *b),
                _ if on => theme::ACCENT.gamma_multiply(0.95),
                _ => theme::PANEL.gamma_multiply(0.96),
            };
            // A wedge is not convex: fill it as a strip and smooth its edge with an outline.
            let out = if on { OUTER + 5.0 } else { OUTER };
            let mut mesh = Mesh::default();
            let (mut inside, mut outside) = (Vec::new(), Vec::new());
            const N: u32 = 14;
            for k in 0..=N {
                let dir = Vec2::angled(a0 + (a1 - a0) * k as f32 / N as f32);
                inside.push(c + dir * INNER);
                outside.push(c + dir * out);
                mesh.colored_vertex(c + dir * INNER, fill);
                mesh.colored_vertex(c + dir * out, fill);
                if k < N {
                    mesh.add_triangle(k * 2, k * 2 + 1, k * 2 + 2);
                    mesh.add_triangle(k * 2 + 1, k * 2 + 3, k * 2 + 2);
                }
            }
            p.add(Shape::mesh(mesh));
            inside.reverse();
            outside.extend(inside);
            p.add(Shape::closed_line(outside, Stroke::new(1.0, fill)));
            let at = c + Vec2::angled(mid) * ((INNER + OUTER) / 2.0 + 2.0);
            let tint = if on { Color32::WHITE } else { theme::TEXT };
            match s {
                Slot::Do(a) => match a.icon() {
                    Some(i) => paint_icon(ui, i, Rect::from_center_size(at, Vec2::splat(22.0)), tint),
                    None => drop(p.text(at, Align2::CENTER_CENTER, short(a.label()), FontId::proportional(11.0), tint)),
                },
                Slot::Brush(id) => {
                    let box_ = Rect::from_center_size(at, vec2(58.0, 22.0));
                    if let Some(t) = app.ui.previews.get(id) {
                        p.image(t.id(), box_, Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0)), Color32::WHITE);
                    } else {
                        paint_icon(ui, "brush", Rect::from_center_size(at, Vec2::splat(20.0)), tint);
                    }
                }
                Slot::Color(_) => {}
            }
        }
        p.circle_filled(c, INNER - 3.0, theme::SUNK);
        let [fr, fg, fb] = crate::settings::bytes(app.set.foreground);
        p.circle(c, INNER - 9.0, Color32::from_rgb(fr, fg, fb), Stroke::new(1.0, Color32::from_white_alpha(40)));
        if let Some(l) = hot.and_then(|h| labels.get(h)) {
            let g = p.layout_no_wrap(l.clone(), FontId::proportional(13.0), Color32::WHITE);
            let r = Rect::from_center_size(c + vec2(0.0, OUTER + 22.0), g.size() + vec2(18.0, 8.0));
            p.rect_filled(r, 6.0, theme::SUNK);
            p.galley(r.min + vec2(9.0, 4.0), g, Color32::WHITE);
        }
    });
    // Tapped open: the next press chooses.
    if r.sticky && let Some(e) = app.events.iter().find(|e| matches!(e.what, What::Down(_))) {
        let pick = slot_at(r.center, e.pos, n);
        app.radial = None;
        if let Some(i) = pick {
            app.choose(ctx, i);
        }
    }
    ctx.request_repaint();
}

/// The name of what a slot holds.
pub fn label(app: &App, s: &Slot) -> String {
    match s {
        Slot::Do(a) => a.label().to_owned(),
        Slot::Brush(id) => app.lib.get(id).map_or_else(|| "Missing brush".into(), |b| b.name.clone()),
        Slot::Color([r, g, b]) => format!("#{r:02x}{g:02x}{b:02x}"),
    }
}

fn short(s: &str) -> String {
    s.split_whitespace().take(2).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    #[test]
    fn directions_find_their_slot() {
        let c = pos2(100.0, 100.0);
        assert_eq!(slot_at(c, pos2(100.0, 20.0), 8), Some(0), "up is the first");
        assert_eq!(slot_at(c, pos2(180.0, 100.0), 8), Some(2), "right");
        assert_eq!(slot_at(c, pos2(20.0, 100.0), 8), Some(6), "left");
        assert_eq!(slot_at(c, pos2(95.0, 20.0), 8), Some(0), "just left of up");
        assert_eq!(slot_at(c, pos2(105.0, 100.0), 8), None, "the middle is no choice");
        assert_eq!(slot_at(c, pos2(100.0, 20.0), 0), None);
    }
}
