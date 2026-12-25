//! The reference board: pictures beside the painting, arranged freely.

use egui::{Color32, ColorImage, Context, Id, Pos2, Rect, Sense, Stroke, TextureHandle, TextureOptions, Vec2, pos2, vec2};

use super::{theme, widgets};
use crate::app::App;
use crate::storage::Reference;

pub struct Picture {
    pub place: Reference,
    image: image::RgbaImage,
    texture: Option<TextureHandle>,
}

impl Picture {
    pub fn new(place: Reference, image: image::RgbaImage) -> Self {
        Self { place, image, texture: None }
    }

    fn height(&self) -> f32 {
        self.place.width * self.image.height() as f32 / self.image.width().max(1) as f32
    }
}

/// How the board is moved and zoomed.
#[derive(Clone, Copy, Debug)]
pub struct BoardView {
    offset: Vec2,
    zoom: f32,
}

impl Default for BoardView {
    fn default() -> Self {
        Self { offset: Vec2::ZERO, zoom: 1.0 }
    }
}

pub fn show(app: &mut App, ctx: &Context) {
    let mut open = true;
    let size = vec2(330.0, 280.0);
    let mut add = false;
    super::window(app, "Reference", size)
        .resizable(true)
        .default_size(size)
        .min_size(vec2(160.0, 120.0))
        .default_pos(if app.set.left_handed { pos2(app.canvas_area.right() - size.x - 40.0, app.canvas_area.top() + 14.0) } else { app.canvas_area.left_top() + vec2(14.0, 14.0) })
        .open(&mut open)
        .show(ctx, |ui| {
            let (rect, back) = ui.allocate_exact_size(ui.available_size().max(vec2(120.0, 80.0)), Sense::click_and_drag());
            let p = ui.painter().with_clip_rect(rect);
            p.rect_filled(rect, 6.0, theme::SUNK);
            let mut v = app.ui.board_view;
            if back.dragged() {
                v.offset += back.drag_delta();
            }
            let at = ctx.pointer_hover_pos().filter(|p| rect.contains(*p) && ctx.layer_id_at(*p) == Some(ui.layer_id()));
            if let Some(at) = at {
                let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta().y, i.zoom_delta()));
                let k = (scroll / 300.0).exp() * pinch;
                if k != 1.0 {
                    let z = (v.zoom * k).clamp(0.1, 12.0);
                    let o = at - rect.min;
                    v.offset = o - (o - v.offset) * (z / v.zoom);
                    v.zoom = z;
                }
            }
            app.ui.board_view = v;
            let alt = ui.input(|i| i.modifiers.alt);
            let (mut remove, mut front) = (None, None);
            for (i, pic) in app.ui.board.iter_mut().enumerate() {
                let r = Rect::from_min_size(rect.min + v.offset + Vec2::from(pic.place.pos) * v.zoom, vec2(pic.place.width, pic.height()) * v.zoom);
                let tex = pic.texture.get_or_insert_with(|| {
                    let size = [pic.image.width() as usize, pic.image.height() as usize];
                    ctx.load_texture("reference", ColorImage::from_rgba_unmultiplied(size, pic.image.as_raw()), TextureOptions::LINEAR)
                });
                p.image(tex.id(), r, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
                let id = Id::unique(("reference", &pic.place.file));
                let resp = ui.interact(r.intersect(rect), id, Sense::click_and_drag());
                let grip = Rect::from_center_size(r.right_bottom(), Vec2::splat(18.0));
                let g = ui.interact(grip.intersect(rect), id.with("grip"), Sense::drag());
                if alt && (resp.clicked() || resp.dragged() || resp.is_pointer_button_down_on()) {
                    // Any colour of a reference can be painted with.
                    if let Some(at) = at.filter(|a| r.contains(*a)) {
                        let q = (at - r.min) / r.size();
                        let x = ((q.x * pic.image.width() as f32) as u32).min(pic.image.width() - 1);
                        let y = ((q.y * pic.image.height() as f32) as u32).min(pic.image.height() - 1);
                        let [red, green, blue, _] = pic.image.get_pixel(x, y).0;
                        app.set.foreground = crate::settings::floats([red, green, blue]);
                    }
                } else if g.dragged() {
                    pic.place.width = (pic.place.width + g.drag_delta().x / v.zoom).clamp(24.0, 4000.0);
                } else if resp.dragged() {
                    let d = resp.drag_delta() / v.zoom;
                    pic.place.pos = [pic.place.pos[0] + d.x, pic.place.pos[1] + d.y];
                }
                if resp.drag_started() {
                    front = Some(i);
                }
                if resp.hovered() || g.hovered() || g.dragged() {
                    p.rect_stroke(r, 0.0, Stroke::new(1.5, theme::ACCENT), egui::StrokeKind::Inside);
                    p.circle(r.right_bottom(), 5.0, Color32::WHITE, Stroke::new(1.0, theme::ACCENT));
                }
                egui::Popup::context_menu(&resp).show(|ui| {
                    if ui.button("Remove").clicked() {
                        remove = Some(i);
                    }
                });
            }
            if let Some(i) = front {
                let pic = app.ui.board.remove(i);
                app.ui.board.push(pic);
            }
            if let Some(i) = remove {
                app.ui.board.remove(i);
            }
            if app.ui.board.is_empty() {
                let mut c = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_center_size(rect.center(), vec2(200.0, 60.0))).layout(egui::Layout::top_down(egui::Align::Center)));
                add = c.button("Add pictures…").clicked();
                widgets::hint(&mut c, "or drop them on the window");
            } else {
                let b = Rect::from_min_size(rect.right_top() + vec2(-32.0, 4.0), Vec2::splat(28.0));
                let mut c = ui.new_child(egui::UiBuilder::new().max_rect(b));
                add = widgets::icon_button(&mut c, "plus", 28.0, false, "Add pictures. Hold Alt to take a colour from one").clicked();
            }
        });
    app.ui.show_board = open;
    // The page keeps the arrangement.
    let places: Vec<Reference> = app.ui.board.iter().map(|p| p.place.clone()).collect();
    if places != app.page.references {
        app.page.references = places;
    }
    if add && let Some(files) = rfd::FileDialog::new().add_filter("Pictures", &["png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff"]).pick_files() {
        for f in files {
            match std::fs::read(&f) {
                Ok(b) => app.add_reference(&b),
                Err(e) => app.say(e.to_string()),
            }
        }
    }
}
