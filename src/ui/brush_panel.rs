//! The brush library and the brush editor.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, Sender, channel};

use egui::{Align2, Color32, ColorImage, Context, FontId, Pos2, Rect, RichText, ScrollArea, Sense, TextureId, TextureOptions, Ui, Vec2, pos2, vec2};
use photocraft_paint::brush::Control;
use photocraft_paint::{Dynamic, MaskMode, Pattern, PatternStyle, TipShape};

use super::widgets::{self, Scale, bar, icon_button, paint_icon, percent, percent_bar, pixels};
use super::{theme, window};
use crate::app::App;
use crate::brushes::{Brush, Category, EXTENSION, Wet, preview};
use crate::tips::TIPS;

const PREVIEW: [u32; 2] = [300, 72];

/// Draws brush previews on threads of its own.
pub struct Previewer {
    ask: Sender<Brush>,
    done: Receiver<(String, ColorImage)>,
    /// What each preview shows, or will show once it is drawn.
    of: HashMap<String, Brush>,
    busy: HashSet<String>,
}

impl Previewer {
    fn start(ctx: &Context) -> Self {
        let (ask, inbox) = channel::<Brush>();
        let (tell, done) = channel();
        let ctx = ctx.clone();
        let _ = std::thread::Builder::new().name("mypaint-preview".into()).spawn(move || {
            while let Ok(first) = inbox.recv() {
                // Take what has piled up and draw it side by side, but leave a core for painting.
                let some: Vec<Brush> = std::iter::once(first).chain(inbox.try_iter().take(7)).collect();
                std::thread::scope(|s| {
                    for part in some.chunks(some.len().div_ceil(2)) {
                        let tell = tell.clone();
                        s.spawn(move || {
                            for b in part {
                                let _ = tell.send((b.id.clone(), preview(b, PREVIEW[0], PREVIEW[1])));
                            }
                        });
                    }
                });
                ctx.request_repaint();
            }
        });
        Self { ask, done, of: HashMap::new(), busy: HashSet::new() }
    }
}

/// The preview of brush `id` as it is set now, if it has been drawn.
pub fn texture(app: &mut App, ctx: &Context, id: &str) -> Option<TextureId> {
    let mut p = app.ui.previewer.take().unwrap_or_else(|| Previewer::start(ctx));
    for (id, img) in p.done.try_iter() {
        p.busy.remove(&id);
        app.ui.previews.insert(id.clone(), ctx.load_texture(format!("brush {id}"), img, TextureOptions::LINEAR));
    }
    let b = app.brushes.iter().find(|b| b.id == id).or_else(|| app.lib.get(id));
    if let Some(b) = b
        && !p.busy.contains(id)
        && p.of.get(id) != Some(b)
    {
        p.of.insert(id.to_owned(), b.clone());
        p.busy.insert(id.to_owned());
        let _ = p.ask.send(b.clone());
    }
    app.ui.previewer = Some(p);
    app.ui.previews.get(id).map(|t| t.id())
}

pub fn header(app: &mut App, ui: &mut Ui) {
    ui.spacing_mut().item_spacing.x = 2.0;
    let more = icon_button(ui, "ellipsis", 22.0, false, "New, import and export");
    egui::Popup::menu(&more).show(|ui| {
        if ui.button("New brush from this one").clicked() {
            let b = app.brush().clone();
            let id = app.lib.add_custom(b.clone(), &format!("{} copy", b.name));
            app.hold_brush(&id, app.tool.brush_slot());
            app.ui.category = Some(Category::Custom);
            app.ui.editor = true;
        }
        if ui.button("Import brushes…").on_hover_text("MyPaint .mpbrush, Photoshop .abr, or a picture to use as a tip").clicked()
            && let Some(f) = rfd::FileDialog::new().add_filter("Brushes and pictures", &[EXTENSION, "abr", "png", "jpg", "jpeg", "webp"]).pick_file()
        {
            app.import_brushes(&f);
        }
        if ui.button("Export this brush…").clicked() {
            let b = app.brush().clone();
            app.keep_brush();
            export(app, &b.name, std::slice::from_ref(&b.id));
        }
        if ui.button("Export my brushes…").clicked() {
            let ids: Vec<String> = app.lib.in_category(Category::Custom).map(|b| b.id.clone()).collect();
            if ids.is_empty() {
                app.say("You have no brushes of your own yet");
            } else {
                export(app, "My brushes", &ids);
            }
        }
    });
    if icon_button(ui, "sliders-horizontal", 22.0, app.ui.editor, "Edit this brush").clicked() {
        app.ui.editor = !app.ui.editor;
    }
    let e = ui.add_sized(vec2(84.0, 22.0), egui::TextEdit::singleline(&mut app.ui.search).hint_text("Find").align(egui::Align2::LEFT_CENTER));
    if e.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        app.ui.search.clear();
    }
}

fn export(app: &mut App, name: &str, ids: &[String]) {
    if let Some(f) = rfd::FileDialog::new().add_filter("Brushes", &[EXTENSION]).set_file_name(format!("{name}.{EXTENSION}")).save_file() {
        match app.lib.export(ids, &f) {
            Ok(()) => app.say("Brushes exported"),
            Err(e) => app.say(e),
        }
    }
}

/// What the list shows.
#[derive(Clone, Copy, PartialEq)]
enum Shelf {
    Favorites,
    Recent,
    In(Category),
}

pub fn panel(app: &mut App, ui: &mut Ui) {
    let area = ui.available_rect_before_wrap();
    let names = 82.0;
    let left = Rect::from_min_size(area.min, vec2(names, area.height()));
    let right = Rect::from_min_max(pos2(area.left() + names + 6.0, area.top()), area.max);
    ui.allocate_rect(area, Sense::hover());

    let mut shelf = match (app.ui.category, app.ui.favorites_only) {
        (Some(c), _) => Shelf::In(c),
        (None, true) => Shelf::Favorites,
        (None, false) => Shelf::Recent,
    };
    // Before anything was painted there is nothing recent to show.
    if shelf == Shelf::Recent && app.lib.recent.is_empty() {
        shelf = Shelf::In(app.brush().category);
    }
    let mut chosen = None;
    let mut l = ui.new_child(egui::UiBuilder::new().max_rect(left).id_salt("shelves"));
    ScrollArea::vertical().auto_shrink(false).show(&mut l, |ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        let mut row = |ui: &mut Ui, s: Shelf, name: &str| {
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 21.0), Sense::click());
            let on = s == shelf && app.ui.search.is_empty();
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, name));
            ui.painter().rect_filled(r, 5.0, if on { theme::HOVER } else if resp.hovered() { theme::RAISED } else { Color32::TRANSPARENT });
            let c = if on { Color32::WHITE } else { theme::DIM };
            ui.painter().text(pos2(r.left() + 6.0, r.center().y), Align2::LEFT_CENTER, name, FontId::proportional(11.5), c);
            if resp.clicked() {
                chosen = Some(s);
            }
        };
        row(ui, Shelf::Favorites, "Favorites");
        row(ui, Shelf::Recent, "Recent");
        for c in Category::ALL {
            row(ui, Shelf::In(c), c.label());
        }
    });
    if let Some(s) = chosen {
        shelf = s;
        app.ui.search.clear();
        app.ui.category = if let Shelf::In(c) = s { Some(c) } else { None };
        app.ui.favorites_only = s == Shelf::Favorites;
    }

    let find = app.ui.search.to_lowercase();
    let ids: Vec<String> = if !find.is_empty() {
        app.lib.all().filter(|b| b.name.to_lowercase().contains(&find) || b.category.label().to_lowercase().starts_with(&find)).map(|b| b.id.clone()).collect()
    } else {
        match shelf {
            Shelf::Favorites => app.lib.favorites.clone(),
            Shelf::Recent => app.lib.recent.clone(),
            Shelf::In(c) => app.lib.in_category(c).map(|b| b.id.clone()).collect(),
        }
    };
    let mut r = ui.new_child(egui::UiBuilder::new().max_rect(right).id_salt("brushes"));
    if ids.is_empty() {
        r.add_space(10.0);
        widgets::hint(&mut r, match shelf {
            _ if !find.is_empty() => "No brush has that name.",
            Shelf::Favorites => "Star a brush to keep it here. Keys 1 to 9 pick them.",
            _ => "Brushes you make or import appear here.",
        });
        return;
    }
    const ROW: f32 = 46.0;
    ScrollArea::vertical().id_salt(("list", ids.first())).auto_shrink(false).show_rows(&mut r, ROW, ids.len(), |ui, rows| {
        for id in &ids[rows] {
            row(app, ui, id, ROW);
        }
    });
}

fn row(app: &mut App, ui: &mut Ui, id: &str, height: f32) {
    let Some(b) = app.lib.get(id) else { return };
    let (name, custom) = (b.name.clone(), b.custom);
    let on = app.brush().id == id;
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, &name));
    ui.painter().rect_filled(rect, 6.0, if on { theme::ACCENT.gamma_multiply(0.34) } else if r.hovered() { theme::RAISED } else { theme::SUNK });
    let picture = Rect::from_min_max(rect.min + vec2(4.0, 12.0), rect.max - vec2(4.0, 1.0));
    if let Some(t) = texture(app, ui.ctx(), id) {
        // Centred, at its own proportions.
        let w = (picture.height() * PREVIEW[0] as f32 / PREVIEW[1] as f32).min(picture.width());
        let at = Rect::from_center_size(picture.center(), vec2(w, w * PREVIEW[1] as f32 / PREVIEW[0] as f32));
        ui.painter().image(t, at, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
    }
    let favorite = app.lib.favorites.iter().any(|f| f == id);
    ui.painter().text(rect.min + vec2(7.0, 4.0), Align2::LEFT_TOP, &name, FontId::proportional(11.0), if on { Color32::WHITE } else { theme::TEXT.gamma_multiply(0.8) });
    let star = Rect::from_center_size(pos2(rect.right() - 11.0, rect.top() + 11.0), Vec2::splat(18.0));
    if favorite || r.hovered() {
        let s = ui.interact(star, r.id.with("star"), Sense::click());
        let tint = if favorite { Color32::from_rgb(236, 190, 92) } else { theme::DIM };
        paint_icon(ui, "star", Rect::from_center_size(star.center(), Vec2::splat(12.0)), tint);
        if s.on_hover_text("Favorite").clicked() {
            app.lib.toggle_favorite(id);
            return;
        }
    }
    if r.clicked() {
        app.pick_brush(id);
    }
    if r.double_clicked() {
        app.ui.editor = true;
    }
    egui::Popup::context_menu(&r).show(|ui| {
        for (slot, what) in ["Paint with it", "Erase with it", "Blend with it"].iter().enumerate() {
            if ui.button(*what).clicked() {
                app.hold_brush(id, slot);
            }
        }
        ui.separator();
        if ui.button(if favorite { "Remove from favorites" } else { "Add to favorites" }).clicked() {
            app.lib.toggle_favorite(id);
        }
        if ui.button("Put on the radial menu").clicked() {
            let slot = crate::settings::Slot::Brush(id.to_owned());
            if !app.set.radial.contains(&slot) && app.set.radial.len() < 12 {
                app.set.radial.push(slot);
            }
        }
        if ui.button("Make a copy").clicked()
            && let Some(b) = app.lib.get(id).cloned()
        {
            let copy = app.lib.add_custom(b, &format!("{name} copy"));
            app.pick_brush(&copy);
            app.ui.category = Some(Category::Custom);
        }
        if ui.button("Export…").clicked() {
            export(app, &name, &[id.to_owned()]);
        }
        if app.lib.is_changed(id) && ui.button("Restore the original").clicked() {
            app.lib.reset(id);
            if let Some(b) = app.lib.get(id).cloned() {
                for own in app.brushes.iter_mut().filter(|o| o.id == id) {
                    *own = b.clone();
                }
            }
        }
        if custom && ui.button(RichText::new("Delete").color(Color32::from_rgb(230, 120, 110))).clicked() {
            app.lib.delete(id);
            let first = crate::settings::Settings::default().brushes;
            for (i, first) in first.iter().enumerate() {
                if app.brushes[i].id == id
                    && let Some(b) = app.lib.get(first).cloned()
                {
                    app.set.brushes[i] = b.id.clone();
                    app.brushes[i] = b;
                }
            }
        }
    });
}

const CONTROLS: [(Control, &str); 6] = [
    (Control::Off, "Nothing"),
    (Control::PenPressure, "Pressure"),
    (Control::PenTilt, "Tilt"),
    (Control::Rotation, "Pen rotation"),
    (Control::StylusWheel, "Pen wheel"),
    (Control::Fade, "Stroke length"),
];

/// What drives one property of the brush, how far down, and how unevenly.
fn dynamic(ui: &mut Ui, name: &str, d: &mut Dynamic) {
    ui.horizontal(|ui| {
        ui.add_sized(vec2(62.0, 20.0), egui::Label::new(RichText::new(name).small()));
        let now = CONTROLS.iter().find(|c| c.0 == d.control).map_or("Other", |c| c.1);
        egui::ComboBox::from_id_salt(name).selected_text(now).width(98.0).show_ui(ui, |ui| {
            for (c, n) in CONTROLS {
                ui.selectable_value(&mut d.control, c, n);
            }
        });
        let w = (ui.available_width() - 6.0) / 2.0;
        ui.add_enabled_ui(d.control != Control::Off, |ui| percent_bar(ui, w, "Least", &mut d.minimum));
        percent_bar(ui, w, "Vary", &mut d.jitter);
    });
}

pub fn editor(app: &mut App, ctx: &Context) {
    if !app.ui.editor {
        return;
    }
    let mut open = true;
    let slot = app.tool.brush_slot();
    let mut b = app.brushes[slot].clone();
    let original = app.lib.original(&b.id).cloned();
    let picture = texture(app, ctx, &b.id);
    let (mut save_as, mut restore, mut delete) = (false, false, false);
    window(app, "Brush editor", vec2(350.0, 560.0)).open(&mut open).show(ctx, |ui| {
        ui.set_width(350.0);
        let (r, _) = ui.allocate_exact_size(vec2(350.0, 84.0), Sense::hover());
        ui.painter().rect_filled(r, 7.0, theme::SUNK);
        if let Some(t) = picture {
            ui.painter().image(t, r, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
        }
        ui.horizontal(|ui| {
            if b.custom {
                ui.add(egui::TextEdit::singleline(&mut b.name).desired_width(130.0));
            } else {
                ui.label(RichText::new(&b.name).strong());
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                save_as = ui.button("Save as new").on_hover_text("Keep these settings as a brush of your own").clicked();
                restore = ui.add_enabled(original.as_ref().is_some_and(|o| *o != b), egui::Button::new("Restore")).on_hover_text("Back to how the brush was made").clicked();
                if b.custom {
                    delete = icon_button(ui, "trash-2", 24.0, false, "Delete this brush").clicked();
                }
            });
        });
        let tall = (ctx.content_rect().height() - 330.0).clamp(160.0, 420.0);
        ScrollArea::vertical().max_height(tall).min_scrolled_height(tall).show(ui, |ui| settings(app, ui, &mut b));
    });
    app.ui.editor &= open;
    if restore && let Some(o) = original {
        app.lib.reset(&o.id);
        app.brushes[slot] = o;
        return;
    }
    if save_as {
        let id = app.lib.add_custom(b.clone(), &format!("{} copy", b.name));
        app.hold_brush(&id, slot);
        app.ui.category = Some(Category::Custom);
        app.say("Saved in My brushes");
        return;
    }
    if delete {
        app.lib.delete(&b.id);
        app.set.brushes[slot] = crate::settings::Settings::default().brushes[slot].clone();
        if let Some(o) = app.lib.get(&app.set.brushes[slot]).cloned() {
            app.brushes[slot] = o;
        }
        app.ui.editor = false;
        return;
    }
    app.brushes[slot] = b;
}

fn group(ui: &mut Ui, title: &str, open: bool, f: impl FnOnce(&mut Ui)) {
    egui::CollapsingHeader::new(RichText::new(title).size(12.5)).default_open(open).show_unindented(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 5.0;
        f(ui);
        ui.add_space(4.0);
    });
}

fn settings(app: &mut App, ui: &mut Ui, b: &mut Brush) {
    let full = ui.available_width() - 8.0;
    let half = (full - 6.0) / 2.0;
    let s = &mut b.settings;
    group(ui, "Tip", true, |ui| {
        tips(app, ui, &mut s.tip);
        ui.horizontal(|ui| {
            bar(ui, half, "Spacing", &mut s.spacing, 0.01..=2.0, Scale::Fine, percent);
            bar(ui, half, "Angle", &mut s.angle, 0.0..=360.0, Scale::Even, |v| format!("{v:.0}°"));
        });
        ui.horizontal(|ui| {
            bar(ui, half, "Roundness", &mut s.roundness, 0.02..=1.0, Scale::Even, percent);
            let mut follow = s.shape_dynamics.angle.control == Control::Direction;
            if widgets::switch(ui, &mut follow, "Turns with the stroke").changed() {
                s.shape_dynamics.enabled = true;
                s.shape_dynamics.angle.control = if follow { Control::Direction } else { Control::Off };
            }
        });
    });
    group(ui, "Pressure, tilt and variation", true, |ui| {
        s.shape_dynamics.enabled = true;
        s.transfer.enabled = true;
        dynamic(ui, "Size", &mut s.shape_dynamics.size);
        dynamic(ui, "Opacity", &mut s.transfer.opacity);
        dynamic(ui, "Flow", &mut s.transfer.flow);
        dynamic(ui, "Roundness", &mut s.shape_dynamics.roundness);
        ui.horizontal(|ui| {
            percent_bar(ui, half, "Turn at random", &mut s.shape_dynamics.angle.jitter);
            widgets::switch(ui, &mut s.shape_dynamics.brush_projection, "Tilt flattens the tip");
        });
        widgets::hint(ui, "The pressure curve for every brush is in Settings, Tablet.");
    });
    group(ui, "Wet paint", b.wet.is_some(), |ui| {
        let mut wet = b.wet.is_some();
        if widgets::switch(ui, &mut wet, "Picks up and mixes the paint on the canvas").changed() {
            b.wet = wet.then_some(Wet { load: 0.5, pickup: 0.35, smear: false });
        }
        if let Some(w) = &mut b.wet {
            ui.horizontal(|ui| {
                percent_bar(ui, half, "Own color", &mut w.load).on_hover_text("How much of its own color the brush keeps laying down. At nothing it only blends");
                percent_bar(ui, half, "Wetness", &mut w.pickup).on_hover_text("How readily the brush takes up the paint it passes over");
            });
            widgets::switch(ui, &mut w.smear, "Drag the pixels, like a finger");
        }
        widgets::switch(ui, &mut s.wet_edges, "Watercolor edges").on_hover_text("The stroke dries darker at its rim. For brushes without wet paint");
    });
    group(ui, "Scatter", s.scattering.enabled, |ui| {
        widgets::switch(ui, &mut s.scattering.enabled, "Scatter the dabs");
        ui.add_enabled_ui(s.scattering.enabled, |ui| {
            ui.horizontal(|ui| {
                bar(ui, half, "Distance", &mut s.scattering.scatter.jitter, 0.0..=10.0, Scale::Fine, percent);
                let mut n = s.scattering.count as f32;
                if bar(ui, half, "Dabs", &mut n, 1.0..=16.0, Scale::Even, |v| format!("{v:.0}")).changed() {
                    s.scattering.count = n.round() as u32;
                }
            });
            widgets::switch(ui, &mut s.scattering.both_axes, "Along the stroke too");
        });
    });
    group(ui, "Paper and texture", s.texture.enabled, |ui| {
        widgets::switch(ui, &mut s.texture.enabled, "Texture the stroke");
        ui.add_enabled_ui(s.texture.enabled, |ui| {
            let mut style = if let Pattern::Procedural { style, .. } = s.texture.pattern { Some(style) } else { None };
            let all = [(PatternStyle::Paper, "Paper"), (PatternStyle::Canvas, "Canvas"), (PatternStyle::Noise, "Grain"), (PatternStyle::Wash, "Wash"), (PatternStyle::Dots, "Dots")];
            if widgets::choices(ui, &mut style, &all.map(|(p, n)| (Some(p), n)))
                && let Some(style) = style
            {
                s.texture.pattern = Pattern::Procedural { style, size: 256, seed: 7 };
            }
            ui.horizontal(|ui| {
                percent_bar(ui, half, "Depth", &mut s.texture.depth);
                bar(ui, half, "Scale", &mut s.texture.scale, 0.1..=5.0, Scale::Fine, percent);
            });
            widgets::choices(
                ui,
                &mut s.texture.mode,
                &[(MaskMode::Subtract, "Tooth"), (MaskMode::Multiply, "Soft"), (MaskMode::Height, "Relief"), (MaskMode::LinearHeight, "Deep relief"), (MaskMode::HardMix, "Hard")],
            );
            widgets::switch(ui, &mut s.texture.invert, "Invert");
        });
    });
    group(ui, "Color variation", s.color_dynamics.enabled, |ui| {
        let c = &mut s.color_dynamics;
        widgets::switch(ui, &mut c.enabled, "Vary the color");
        ui.add_enabled_ui(c.enabled, |ui| {
            ui.horizontal(|ui| {
                let third = (full - 12.0) / 3.0;
                percent_bar(ui, third, "Hue", &mut c.hue_jitter);
                percent_bar(ui, third, "Saturation", &mut c.saturation_jitter);
                percent_bar(ui, third, "Light", &mut c.brightness_jitter);
            });
            widgets::switch(ui, &mut c.per_tip, "With every dab");
        });
    });
    group(ui, "Second tip", s.dual_brush.enabled, |ui| {
        let d = &mut s.dual_brush;
        widgets::switch(ui, &mut d.enabled, "Break the stroke up with a second tip");
        ui.add_enabled_ui(d.enabled, |ui| {
            tips(app, ui, &mut d.tip);
            ui.horizontal(|ui| {
                bar(ui, half, "Size", &mut d.size, 1.0..=500.0, Scale::Fine, pixels);
                bar(ui, half, "Spacing", &mut d.spacing, 0.01..=2.0, Scale::Fine, percent);
            });
        });
    });
    group(ui, "More", false, |ui| {
        ui.horizontal_wrapped(|ui| {
            widgets::switch(ui, &mut s.build_up, "Airbrush: sprays while held still");
            widgets::switch(ui, &mut s.noise, "Noisy edge");
            widgets::switch(ui, &mut s.aliased, "Hard pixels");
        });
        egui::ComboBox::from_label("Blend mode").selected_text(s.mode.label()).show_ui(ui, |ui| {
            for m in crate::engine::BLENDS.iter().flat_map(|g| g.iter()) {
                ui.selectable_value(&mut s.mode, *m, m.label());
            }
        });
    });
}

/// A row of tips to choose from.
fn tips(app: &mut App, ui: &mut Ui, tip: &mut TipShape) {
    let t = &*TIPS;
    let all = [
        ("Round", None),
        ("Bristles", Some(&t.bristle)),
        ("Flat", Some(&t.flat)),
        ("Dry flat", Some(&t.dry_flat)),
        ("Filbert", Some(&t.filbert)),
        ("Fan", Some(&t.fan)),
        ("Rake", Some(&t.rake)),
        ("Fine rake", Some(&t.fine_rake)),
        ("Knife", Some(&t.knife)),
        ("Square", Some(&t.square)),
        ("Chalk", Some(&t.chalk)),
        ("Charcoal", Some(&t.charcoal)),
        ("Grit", Some(&t.grit)),
        ("Worn", Some(&t.worn)),
        ("Blot", Some(&t.blot)),
        ("Ragged", Some(&t.ragged)),
        ("Cloud", Some(&t.cloud)),
        ("Smoke", Some(&t.smoke)),
        ("Sponge", Some(&t.sponge)),
        ("Salt", Some(&t.salt)),
        ("Splatter", Some(&t.spatter)),
        ("Fine splatter", Some(&t.fine_spatter)),
        ("Foliage", Some(&t.foliage)),
        ("Leaf", Some(&t.leaf)),
        ("Grass", Some(&t.grass)),
        ("Rock", Some(&t.rock)),
        ("Flake", Some(&t.flake)),
        ("Hatching", Some(&t.hatch)),
        ("Star", Some(&t.star)),
    ];
    let same = |g: Option<&photocraft_paint::GrayTile>| match (g, tip.bitmap()) {
        (None, None) => true,
        (Some(a), Some(b)) => std::sync::Arc::ptr_eq(&a.data, &b.data) || a == b,
        _ => false,
    };
    let now = all.iter().find(|(_, g)| same(*g)).map_or("Own picture", |(n, _)| n);
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
        ui.painter().rect_filled(r, 6.0, theme::SUNK);
        match tip.bitmap() {
            None => drop(ui.painter().circle_filled(r.center(), 14.0, theme::TEXT)),
            Some(g) => {
                let key = std::sync::Arc::as_ptr(&g.data) as *const u16 as usize as u64;
                let id = egui::Id::unique(("tip", key));
                let tex = ui.ctx().load_texture_cached("tip", id, tip_image(g), TextureOptions::LINEAR);
                ui.painter().image(tex.id(), r.shrink(3.0), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
            }
        }
        let mut picked = None;
        egui::ComboBox::from_id_salt(ui.next_auto_id()).selected_text(now).width(120.0).show_ui(ui, |ui| {
            for (i, (n, _)) in all.iter().enumerate() {
                if ui.selectable_label(*n == now, *n).clicked() {
                    picked = Some(i);
                }
            }
        });
        if let Some((_, g)) = picked.and_then(|i| all.get(i)) {
            *tip = g.map_or(TipShape::Round, |g| TipShape::Sampled(g.clone()));
        }
        if ui.button("From a picture…").on_hover_text("Dark parts of the picture become the tip").clicked()
            && let Some(f) = rfd::FileDialog::new().add_filter("Pictures", &["png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff"]).pick_file()
        {
            match image::open(&f) {
                Ok(i) => *tip = TipShape::Sampled(crate::tips::from_image(&i)),
                Err(e) => app.say(format!("Could not read the picture: {e}")),
            }
        }
        if app.engine.has_selection() && ui.button("From the selection").clicked() {
            match from_selection(app) {
                Some(g) => *tip = TipShape::Sampled(g),
                None => app.say("The selected area is empty or too large for a tip"),
            }
        }
    });
}

fn tip_image(g: &photocraft_paint::GrayTile) -> ColorImage {
    let g = g.preview(80);
    ColorImage::new([g.width as usize, g.height as usize], g.data.iter().map(|v| Color32::from_white_alpha((v / 257) as u8)).collect())
}

/// The painting inside the selection as a tip.
fn from_selection(app: &App) -> Option<photocraft_paint::GrayTile> {
    let doc = app.engine.doc();
    let sel = doc.selection.as_ref()?;
    let r = sel.content_bounds().intersect(&doc.bounds());
    if r.is_empty() || r.width().max(r.height()) > 1500 {
        return None;
    }
    let (px, k) = (photocraft_compose::render(doc, r), sel.read_region(r));
    let v: Vec<f32> = px.px.iter().zip(&k).map(|(p, k)| p[3] * k * (1.0 - (0.3 * p[0] + 0.59 * p[1] + 0.11 * p[2])).max(0.0)).collect();
    v.iter().any(|v| *v > 0.05).then(|| photocraft_paint::GrayTile::from_f32(r.width(), r.height(), &v))
}
