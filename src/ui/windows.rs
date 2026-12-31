//! Settings, the canvas and paper, export, versions and the sketchbook.

use egui::{Align2, Color32, ColorImage, Context, FontId, Pos2, Rect, RichText, ScrollArea, Sense, Shape, Stroke, TextureOptions, Ui, Vec2, pos2, vec2};
use serde_json::json;

use super::widgets::{self, Scale, bar, icon_button, percent, percent_bar};
use super::{radial, theme, window};
use crate::app::App;
use crate::export::{Format, Profile};
use crate::keymap::{Action, PenButton, all};
use crate::paper::{COLORS, Texture};
use crate::settings::{Slot, bytes};
use crate::storage;
use crate::tablet::{CURVES, Touch};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Tablet,
    Shortcuts,
    Radial,
    General,
}

pub fn show(app: &mut App, ctx: &Context) {
    if app.ui.settings {
        settings(app, ctx);
    }
    if app.ui.canvas_settings {
        canvas(app, ctx);
    }
    if app.ui.export.open {
        export(app, ctx);
    }
    if app.ui.timelapse > 0 {
        timelapse(app, ctx);
    }
    if app.ui.versions {
        versions(app, ctx);
    }
    if app.ui.new_page.is_some() {
        new_page(app, ctx);
    }
}

impl super::UiState {
    /// Close the window a person would expect Escape to close; `false` if none is open.
    pub fn close_a_window(&mut self) -> bool {
        if self.new_page.take().is_some() || std::mem::take(&mut self.export.open) || std::mem::take(&mut self.versions) {
            return true;
        }
        if std::mem::take(&mut self.timelapse) > 0 {
            return true;
        }
        std::mem::take(&mut self.settings) || std::mem::take(&mut self.canvas_settings) || std::mem::take(&mut self.editor)
    }
}

fn centered(app: &App, title: &'static str, size: Vec2) -> egui::Window<'static> {
    window(app, title, size).default_pos(app.canvas_area.center() - size / 2.0)
}

fn settings(app: &mut App, ctx: &Context) {
    let mut open = true;
    let size = vec2(520.0, 500.0);
    centered(app, "Settings", size).open(&mut open).show(ctx, |ui| {
        ui.set_width(size.x);
        widgets::choices(ui, &mut app.ui.settings_tab, &[(Tab::Tablet, "Tablet"), (Tab::Shortcuts, "Shortcuts"), (Tab::Radial, "Radial menu"), (Tab::General, "General")]);
        ui.separator();
        let tall = (ctx.content_rect().height() - 180.0).clamp(220.0, 520.0);
        ScrollArea::vertical().max_height(tall).min_scrolled_height(tall).auto_shrink([false, true]).show(ui, |ui| match app.ui.settings_tab {
            Tab::Tablet => tablet(app, ui),
            Tab::Shortcuts => shortcuts(app, ui),
            Tab::Radial => radial_menu(app, ui),
            Tab::General => general(app, ui),
        });
    });
    app.ui.settings = open;
    if !open {
        app.ui.capture = None;
    }
}

fn general(app: &mut App, ui: &mut Ui) {
    widgets::switch(ui, &mut app.set.left_handed, "Left-handed: mirror the whole interface");
    widgets::switch(ui, &mut app.set.pigment, "Mix colors as paint, not as light");
    widgets::switch(ui, &mut app.set.physical, "Physical paint: every brush carries wet paint");
    widgets::switch(ui, &mut app.set.string, "Steady strokes pull the brush on a string");
    widgets::switch(ui, &mut app.set.record, "Record the painting for a timelapse");
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label("Interface size");
        // Applied on release: the slider would move under the pointer otherwise.
        let r = bar(ui, 160.0, "", &mut app.set.ui_scale, 0.7..=2.0, Scale::Even, percent);
        if r.drag_stopped() || (r.changed() && !r.dragged()) {
            ui.ctx().set_zoom_factor(app.set.ui_scale);
        }
    });
    ui.horizontal(|ui| {
        ui.label("Around the canvas");
        ui.color_edit_button_srgb(&mut app.set.workspace);
        for c in [[30, 30, 32], [58, 59, 62], [110, 111, 114], [160, 160, 162]] {
            if widgets::swatch(ui, c, vec2(22.0, 18.0), app.set.workspace == c).clicked() {
                app.set.workspace = c;
            }
        }
    });
    ui.add_space(6.0);
    ui.label(RichText::new(format!("Everything is kept in {}", app.data.display())).small().color(theme::DIM));
    widgets::hint(ui, "MyPaint works offline and sends nothing anywhere. Its engine is PhotoCraft (MIT or Apache-2.0).");
}

fn tablet(app: &mut App, ui: &mut Ui) {
    let pen = app.feed.now();
    let seen = app.feed.seen();
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.label("Pressure curve");
            curve(app, ui, pen.map(|p| app.set.pen.share(p.pressure)));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                for (name, c) in CURVES {
                    if ui.selectable_label(app.set.pen.curve == c, name).clicked() {
                        app.set.pen.curve = c.to_vec();
                    }
                }
            });
        });
        ui.vertical(|ui| {
            ui.label("Try it here");
            test_area(app, ui);
            ui.horizontal(|ui| {
                if ui.button("Clear").clicked() {
                    app.ui.test_strokes.clear();
                }
                let label = if app.ui.fitting.is_some() { "Cancel" } else { "Fit to my pen" };
                if ui.button(label).on_hover_text("For a pen that stays faint however hard you press").clicked() {
                    app.ui.test_strokes.clear();
                    app.ui.fitting = if app.ui.fitting.is_some() { None } else { Some(0.0) };
                }
                if app.set.pen.full < 1.0 && ui.button("Undo the fit").clicked() {
                    app.set.pen.full = 1.0;
                }
            });
        });
    });
    ui.separator();
    ui.label("What the pen reports");
    let (status, color) = if pen.is_some() {
        ("The pen is here", Color32::from_rgb(120, 200, 130))
    } else if seen.pen {
        ("A pen was used; it is away now", theme::TEXT)
    } else {
        ("No pen yet: touch the tablet with it", theme::DIM)
    };
    ui.colored_label(color, status);
    egui::Grid::new("pen").num_columns(4).spacing(vec2(18.0, 4.0)).show(ui, |ui| {
        let p = pen.unwrap_or_default();
        let mut cell = |name: &str, value: String, works: bool| {
            ui.label(RichText::new(name).small().color(theme::DIM));
            ui.label(RichText::new(value).monospace().color(if works { theme::TEXT } else { theme::DIM }));
        };
        cell("Pressure", format!("{:>5.1}%", p.pressure * 100.0), seen.pen);
        cell("Readings", format!("{:>4} /s", app.feed.rate()), seen.pen);
        ui.end_row();
        let mut cell = |name: &str, value: String, works: bool| {
            ui.label(RichText::new(name).small().color(theme::DIM));
            ui.label(RichText::new(value).monospace().color(if works { theme::TEXT } else { theme::DIM }));
        };
        cell("Tilt", if seen.tilt { format!("{:>3.0}° {:>3.0}°", p.tilt[0], p.tilt[1]) } else { "not seen".into() }, seen.tilt);
        cell("Rotation", if seen.rotation { format!("{:>3.0}°", p.rotation) } else { "not seen".into() }, seen.rotation);
        ui.end_row();
        let mut cell = |name: &str, value: String, works: bool| {
            ui.label(RichText::new(name).small().color(theme::DIM));
            ui.label(RichText::new(value).monospace().color(if works { theme::TEXT } else { theme::DIM }));
        };
        cell("Eraser end", if p.eraser { "in use".into() } else if seen.eraser { "yes".into() } else { "not seen".into() }, seen.eraser);
        cell("Lightest / hardest", seen.lightest.map_or("not seen".into(), |l| format!("{:.1}% / {:.0}%", l * 100.0, seen.hardest * 100.0)), seen.lightest.is_some());
        ui.end_row();
        let frame = ui.ctx().input(|i| i.stable_dt) * 1000.0;
        ui.label(RichText::new("Canvas").small().color(theme::DIM));
        ui.label(RichText::new(format!("{:.1} ms", app.display.last_ms)).monospace());
        ui.label(RichText::new("Frame").small().color(theme::DIM));
        ui.label(RichText::new(format!("{frame:.1} ms")).monospace());
        ui.end_row();
    });
    if seen.lightest.is_some() && app.set.pen.share(seen.hardest) < 0.7 {
        widgets::hint(ui, "Your hardest press stays light. \"Fit to my pen\" makes it full strength.");
    }
    ui.separator();
    ui.label("Pen buttons");
    for (b, name) in [(PenButton::Lower, "Lower button or right click"), (PenButton::Upper, "Upper button or middle click"), (PenButton::Third, "Third button")] {
        ui.horizontal(|ui| {
            ui.add_sized(vec2(190.0, 20.0), egui::Label::new(name));
            let slot = match b {
                PenButton::Lower => &mut app.set.keys.lower,
                PenButton::Upper => &mut app.set.keys.upper,
                PenButton::Third => &mut app.set.keys.third,
            };
            egui::ComboBox::from_id_salt(name).selected_text(slot.map_or("Nothing", Action::label)).width(190.0).height(360.0).show_ui(ui, |ui| {
                ui.selectable_value(slot, None, "Nothing");
                for a in all() {
                    ui.selectable_value(slot, Some(a), a.label());
                }
            });
        });
    }
    widgets::hint(ui, "Buttons on the tablet itself send keys: set them in its driver and match them under Shortcuts.");
    ui.add_space(4.0);
    widgets::switch(ui, &mut app.set.pen.eraser_tip, "The pen's eraser end erases");
    widgets::switch(ui, &mut app.set.pen.mouse_pressure, "Mouse strokes thin out with speed");
    ui.horizontal(|ui| {
        ui.label("Fingers");
        widgets::choices(ui, &mut app.set.pen.touch, &[(Touch::Navigate, "Move the canvas"), (Touch::Paint, "Paint"), (Touch::Ignore, "Do nothing")]);
    });
    widgets::hint(ui, "A palm on the screen is ignored while the pen is near, unless fingers paint.");
    if cfg!(windows) {
        let r = widgets::switch(ui, &mut app.set.pen.wintab, "Read the tablet through WinTab instead of Windows Ink");
        r.on_hover_text("For tablets without pressure under Windows Ink. Takes effect when MyPaint starts again");
    }
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
}

/// The pressure curve with points to drag and the pen's pressure on it.
fn curve(app: &mut App, ui: &mut Ui, pressure: Option<f32>) {
    let (r, resp) = ui.allocate_exact_size(vec2(200.0, 160.0), Sense::click_and_drag());
    let inner = r.shrink(8.0);
    let at = |p: [f32; 2]| pos2(inner.left() + p[0] * inner.width(), inner.bottom() - p[1] * inner.height());
    let held = resp.id.with("held");
    if let Some(p) = resp.interact_pointer_pos() {
        let near = |c: &[[f32; 2]]| c.iter().enumerate().min_by(|a, b| at(*a.1).distance(p).total_cmp(&at(*b.1).distance(p))).map(|(i, _)| i);
        let i = ui.data(|d| d.get_temp::<usize>(held)).or_else(|| near(&app.set.pen.curve));
        if let Some(i) = i.filter(|i| *i < app.set.pen.curve.len()) {
            ui.data_mut(|d| d.insert_temp(held, i));
            let c = &mut app.set.pen.curve;
            let v = [((p.x - inner.left()) / inner.width()).clamp(0.0, 1.0), ((inner.bottom() - p.y) / inner.height()).clamp(0.0, 1.0)];
            // The ends stay at the sides and no point passes its neighbours.
            let x = if i == 0 { v[0].min(0.6) } else if i + 1 == c.len() { v[0].max(0.4) } else { v[0] };
            let lo = if i == 0 { 0.0 } else { c[i - 1][0] + 0.02 };
            let hi = if i + 1 == c.len() { 1.0 } else { c[i + 1][0] - 0.02 };
            c[i] = [x.clamp(lo, hi.max(lo)), v[1]];
        }
    } else {
        ui.data_mut(|d| d.remove_temp::<usize>(held));
    }
    let p = ui.painter();
    p.rect_filled(r, 7.0, theme::SUNK);
    for i in 1..4 {
        let t = i as f32 / 4.0;
        let thin = Stroke::new(1.0, theme::RAISED);
        p.vline(inner.left() + t * inner.width(), inner.y_range(), thin);
        p.hline(inner.x_range(), inner.top() + t * inner.height(), thin);
    }
    let f = app.set.pen.response();
    let line: Vec<Pos2> = (0..=60).map(|i| i as f32 / 60.0).map(|x| at([x, f.eval(x)])).collect();
    p.add(Shape::line(line, Stroke::new(2.0, theme::ACCENT)));
    for c in &app.set.pen.curve {
        p.circle(at(*c), 5.0, theme::PANEL, Stroke::new(2.0, Color32::WHITE));
    }
    if let Some(x) = pressure.filter(|x| *x > 0.0) {
        p.vline(at([x, 0.0]).x, inner.y_range(), Stroke::new(1.0, Color32::from_white_alpha(70)));
        p.circle_filled(at([x, f.eval(x)]), 5.0, Color32::from_rgb(240, 180, 80));
    }
}

/// A place to draw lines whose width is the pressure after the curve.
fn test_area(app: &mut App, ui: &mut Ui) {
    let (r, resp) = ui.allocate_exact_size(vec2(296.0, 160.0), Sense::click_and_drag());
    if resp.is_pointer_button_down_on() {
        if resp.drag_started() || ui.input(|i| i.pointer.primary_pressed()) {
            app.ui.test_strokes.push(Vec::new());
        }
        let new: Vec<_> = app.events.iter().filter(|e| r.contains(e.pos)).map(|e| (e.pos - r.min.to_vec2(), crate::canvas::pressure_of(e.pen))).collect();
        if let Some(s) = app.ui.test_strokes.last_mut() {
            s.extend(new);
        }
    }
    if let Some(h) = app.ui.fitting {
        if resp.is_pointer_button_down_on() {
            app.ui.fitting = Some(h.max(app.hardest));
        } else if h > 0.0 {
            app.set.pen.fit(h);
            app.ui.fitting = None;
            app.ui.test_strokes.clear();
            app.say("Fitted to your pen: try light and hard strokes");
        }
    }
    let p = ui.painter().with_clip_rect(r);
    p.rect_filled(r, 7.0, Color32::from_rgb(238, 237, 233));
    let ink = Color32::from_rgb(30, 32, 38);
    for s in &app.ui.test_strokes {
        for w in s.windows(2) {
            let (a, b) = (w[0].0 + r.min.to_vec2(), w[1].0 + r.min.to_vec2());
            let width = |p: f32| 0.6 + 17.0 * p;
            p.line_segment([a, b], Stroke::new((width(w[0].1) + width(w[1].1)) / 2.0, ink));
            p.circle_filled(b, width(w[1].1) / 2.0, ink);
        }
    }
    if app.ui.test_strokes.is_empty() {
        let say = if app.ui.fitting.is_some() { "Press here as hard as for your darkest line, then lift" } else { "Draw light and hard strokes" };
        p.text(r.center(), Align2::CENTER_CENTER, say, FontId::proportional(12.0), Color32::from_gray(140));
    }
}

fn shortcuts(app: &mut App, ui: &mut Ui) {
    if let (Some(a), Some(b)) = (app.ui.capture, app.ui.captured.take()) {
        if b.key != Some(egui::Key::Escape) {
            let taken = app.set.keys.set(a, Some(b));
            if let Some(t) = taken.first() {
                app.say(format!("{} has no shortcut now", t.label()));
            }
        }
        app.ui.capture = None;
    }
    // Alt, Ctrl or Shift alone can only hold something.
    if let Some(a) = app.ui.capture.filter(|a| a.is_held()) {
        let m = ui.input(|i| i.modifiers);
        let id = egui::Id::unique("captured modifiers");
        let before: egui::Modifiers = ui.data(|d| d.get_temp(id)).unwrap_or_default();
        if m.is_none() && !before.is_none() {
            app.set.keys.set(a, Some(crate::keymap::Binding::new(None, before)));
            app.ui.capture = None;
        }
        ui.data_mut(|d| d.insert_temp(id, m));
    }
    ui.horizontal(|ui| {
        widgets::hint(ui, "Click a shortcut and press the new keys.");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.add_enabled(!app.set.keys.is_default(), egui::Button::new("Restore all")).clicked() {
                app.set.keys.reset();
            }
        });
    });
    for (group, actions) in Action::GROUPS {
        ui.add_space(4.0);
        ui.label(RichText::new(*group).small().color(theme::DIM));
        egui::Grid::new(group).num_columns(4).striped(false).spacing(vec2(10.0, 3.0)).show(ui, |ui| {
            for (i, a) in actions.iter().enumerate() {
                ui.add_sized(vec2(130.0, 20.0), egui::Label::new(a.label()).truncate());
                let waiting = app.ui.capture == Some(*a);
                let text = if waiting { "Press keys…".into() } else { app.set.keys.get(*a).map_or("None".into(), |b| b.to_string()) };
                let b = ui.add_sized(vec2(100.0, 20.0), egui::Button::new(RichText::new(text).small()).selected(waiting));
                if b.clicked() {
                    app.ui.capture = if waiting { None } else { Some(*a) };
                    app.ui.captured = None;
                }
                if b.secondary_clicked() {
                    app.set.keys.set(*a, None);
                }
                if i % 2 == 1 {
                    ui.end_row();
                }
            }
        });
    }
    widgets::hint(ui, "Right-click a shortcut to remove it. Keys 1 to 9 pick the first nine favorites. Tool keys held down are a loan: let go and the last tool is back.");
}

fn radial_menu(app: &mut App, ui: &mut Ui) {
    widgets::hint(ui, "Hold the pen's button (or Q) and slide to a slot; let go to choose. Tap it to keep the menu open.");
    ui.add_space(4.0);
    let mut remove = None;
    let mut swap = None;
    for i in 0..app.set.radial.len() {
        let name = radial::label(app, &app.set.radial[i]);
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{}", i + 1)).monospace().color(theme::DIM));
            let mut slot = app.set.radial[i].clone();
            egui::ComboBox::from_id_salt(("slot", i)).selected_text(name).width(220.0).height(380.0).show_ui(ui, |ui| {
                ui.label(RichText::new("Brushes").small().color(theme::DIM));
                for b in app.lib.favorites.iter().chain(&app.lib.recent) {
                    if let Some(b) = app.lib.get(b) {
                        ui.selectable_value(&mut slot, Slot::Brush(b.id.clone()), &b.name);
                    }
                }
                ui.label(RichText::new("Colors").small().color(theme::DIM));
                ui.selectable_value(&mut slot, Slot::Color(bytes(app.set.foreground)), "The current color");
                ui.label(RichText::new("Actions").small().color(theme::DIM));
                for a in all().filter(|a| *a != Action::Radial) {
                    ui.selectable_value(&mut slot, Slot::Do(a), a.label());
                }
            });
            app.set.radial[i] = slot;
            if i > 0 && ui.small_button("Up").clicked() {
                swap = Some(i);
            }
            if app.set.radial.len() > 2 && icon_button(ui, "x", 20.0, false, "Remove").clicked() {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        app.set.radial.remove(i);
    }
    if let Some(i) = swap {
        app.set.radial.swap(i, i - 1);
    }
    ui.horizontal(|ui| {
        if ui.add_enabled(app.set.radial.len() < 12, egui::Button::new("Add a slot")).clicked() {
            let id = app.brush().id.clone();
            app.set.radial.push(Slot::Brush(id));
        }
        if ui.button("Restore").clicked() {
            app.set.radial = crate::settings::Settings::default().radial;
        }
    });
}

fn canvas(app: &mut App, ctx: &Context) {
    let mut open = true;
    let size = vec2(310.0, 420.0);
    window(app, "Canvas and paper", size).open(&mut open).show(ctx, |ui| {
        ui.set_width(size.x);
        ui.label("Paper");
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            for (name, c) in COLORS {
                if widgets::swatch(ui, c, vec2(26.0, 20.0), app.page.paper.color == c).on_hover_text(name).clicked() {
                    app.page.paper.color = c;
                }
            }
            ui.color_edit_button_srgb(&mut app.page.paper.color);
        });
        widgets::choices(ui, &mut app.page.paper.texture, &Texture::ALL);
        ui.add_enabled_ui(app.page.paper.texture != Texture::Smooth, |ui| percent_bar(ui, size.x, "Grain", &mut app.page.paper.grain));
        ui.separator();
        ui.label("Size");
        let [w, h] = app.engine.size();
        ui.horizontal(|ui| {
            let n = &mut app.ui.canvas_size;
            let a = ui.add(egui::DragValue::new(&mut n[0]).range(1..=30_000).suffix(" px"));
            ui.label("×");
            let b = ui.add(egui::DragValue::new(&mut n[1]).range(1..=30_000).suffix(" px"));
            if a.changed() {
                n[1] = (n[0] as f32 * h as f32 / w as f32).round().max(1.0) as u32;
            }
            if b.changed() && !ui.input(|i| i.modifiers.shift) {
                n[0] = (n[1] as f32 * w as f32 / h as f32).round().max(1.0) as u32;
            }
        });
        let n = app.ui.canvas_size;
        ui.horizontal(|ui| {
            let changed = n != [w, h];
            if ui.add_enabled(changed, egui::Button::new("Scale the painting")).clicked() {
                app.reshape("image.imageSize", json!({ "width": n[0], "height": n[1] }));
                app.ui.fit_pending = true;
            }
            if ui.button("Crop or extend…").on_hover_text("Drag the canvas's edges in or out").clicked() {
                app.set_tool(crate::app::Tool::Crop);
            }
        });
        ui.horizontal(|ui| {
            ui.label("More room");
            for (name, x, y) in [("Left", 1, 0), ("Right", 2, 0), ("Top", 0, 1), ("Bottom", 0, 2)] {
                if ui.small_button(name).clicked() {
                    let (dx, dy) = (w / 4 * u32::from(x > 0), h / 4 * u32::from(y > 0));
                    let at = [if x == 1 { -(dx as i64) } else { 0 }, if y == 1 { -(dy as i64) } else { 0 }];
                    if app.reshape("image.crop", json!({ "x": at[0], "y": at[1], "width": w + dx, "height": h + dy })) {
                        app.view.center = [app.view.center[0] - at[0] as f64, app.view.center[1] - at[1] as f64];
                        app.ui.canvas_size = app.engine.size();
                    }
                }
            }
        });
        ui.separator();
        ui.horizontal(|ui| {
            for (name, cmd) in [
                ("Turn left", "image.imageRotation.90ccw"),
                ("Turn right", "image.imageRotation.90cw"),
                ("Mirror", "image.imageRotation.flipCanvasHorizontal"),
                ("Flip", "image.imageRotation.flipCanvasVertical"),
            ] {
                if ui.button(name).clicked() {
                    app.reshape(cmd, json!({}));
                    app.ui.fit_pending = true;
                    app.ui.canvas_size = app.engine.size();
                }
            }
        });
    });
    app.ui.canvas_settings = open;
}

fn export(app: &mut App, ctx: &Context) {
    let mut open = true;
    let mut go = false;
    let size = vec2(300.0, 260.0);
    centered(app, "Export", size).open(&mut open).show(ctx, |ui| {
        ui.set_width(size.x);
        let o = &mut app.ui.export;
        widgets::choices(ui, &mut o.format, &Format::ALL);
        if o.format == Format::Jpeg {
            widgets::hint(ui, "JPEG has no transparency, so the paper is always included.");
        } else {
            widgets::switch(ui, &mut o.paper, "Include the paper");
            if !o.paper {
                widgets::hint(ui, "Clear areas stay transparent.");
            }
        }
        if o.format == Format::WebP {
            widgets::switch(ui, &mut o.lossless, "Lossless");
        }
        if o.format == Format::Jpeg || (o.format == Format::WebP && !o.lossless) {
            let mut q = f32::from(o.quality);
            if bar(ui, size.x, "Quality", &mut q, 30.0..=100.0, Scale::Even, |v| format!("{v:.0}")).changed() {
                o.quality = q.round() as u8;
            }
        }
        if o.format != Format::Psd {
            bar(ui, size.x, "Size", &mut o.scale, 0.1..=2.0, Scale::Even, percent);
            let [w, h] = app.engine.size();
            widgets::hint(ui, &format!("{:.0} × {:.0} pixels", w as f32 * o.scale, h as f32 * o.scale));
        } else {
            o.scale = 1.0;
            widgets::hint(ui, "Layers, groups, masks, clipping and blend modes are kept.");
        }
        ui.horizontal(|ui| {
            ui.label("Colors");
            widgets::choices(ui, &mut o.profile, &Profile::ALL);
        });
        ui.add_space(4.0);
        go = ui.add_sized(vec2(size.x, 28.0), egui::Button::new(RichText::new("Export…").color(Color32::WHITE)).fill(theme::ACCENT.gamma_multiply(0.6))).clicked();
    });
    app.ui.export.open = open;
    if go {
        app.ui.export.open = false;
        app.export_dialog();
    }
}

fn timelapse(app: &mut App, ctx: &Context) {
    let mut open = true;
    centered(app, "Timelapse", vec2(300.0, 150.0)).open(&mut open).show(ctx, |ui| {
        ui.set_width(300.0);
        let n = crate::replay::frames(&app.book.dir_of(&app.page_id).join(storage::REPLAY));
        ui.label(if n == 0 { "Nothing has been recorded for this page yet.".into() } else { format!("{n} moments of this painting were recorded.") });
        widgets::switch(ui, &mut app.set.record, "Keep recording while I paint");
        let mut s = app.ui.timelapse as f32;
        if bar(ui, 300.0, "Length", &mut s, 5.0..=120.0, Scale::Even, |v| format!("{v:.0} s")).changed() {
            app.ui.timelapse = s.round() as u32;
        }
        if ui.add_enabled(n > 0, egui::Button::new("Export video…")).clicked() {
            let s = app.ui.timelapse;
            app.export_timelapse(s);
        }
        widgets::hint(ui, "An AVI file that video players and editors open.");
    });
    if !open {
        app.ui.timelapse = 0;
    }
}

fn versions(app: &mut App, ctx: &Context) {
    let mut open = true;
    let dir = app.book.dir_of(&app.page_id);
    let all = storage::versions(&dir);
    let (mut restore, mut save) = (None, false);
    centered(app, "Versions", vec2(320.0, 300.0)).open(&mut open).show(ctx, |ui| {
        ui.set_width(320.0);
        ui.horizontal(|ui| {
            let e = ui.add(egui::TextEdit::singleline(&mut app.ui.new_name).hint_text("A note, if you like").desired_width(190.0));
            save = ui.button("Save a version").clicked() || (e.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
        });
        if all.is_empty() {
            widgets::hint(ui, "A version keeps the painting as it is now. Ctrl+S saves one.");
        }
        ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
            for v in &all {
                ui.horizontal(|ui| {
                    if let Some(t) = version_thumb(app, ctx, &v.path) {
                        let s = t.size_vec2();
                        let k = (64.0 / s.x).min(44.0 / s.y);
                        ui.add(egui::Image::new((t.id(), s * k)));
                    }
                    ui.vertical(|ui| {
                        ui.label(storage::readable(&v.stamp));
                        if !v.note.is_empty() {
                            widgets::hint(ui, &v.note);
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Open").on_hover_text("Bring this version back. Undo returns to the painting").clicked() {
                            restore = Some(v.path.clone());
                        }
                    });
                });
            }
        });
    });
    app.ui.versions = open;
    if save {
        let note = std::mem::take(&mut app.ui.new_name);
        app.saver.send(storage::Job::Version { dir, doc: app.engine.doc().clone(), note });
    }
    if let Some(p) = restore {
        app.restore_version(&p);
    }
}

fn version_thumb(app: &mut App, ctx: &Context, path: &std::path::Path) -> Option<egui::TextureHandle> {
    let key = path.to_string_lossy().into_owned();
    if !app.ui.thumbs.contains_key(&key) {
        let img = std::fs::File::open(path)
            .ok()
            .and_then(|f| photocraft_format::read_thumbnail_seekable(f, 4 << 30).ok().flatten())
            .and_then(|b| image::load_from_memory(&b).ok())
            .map(|i| texture(ctx, &i.to_rgba8()));
        app.ui.thumbs.insert(key.clone(), img);
    }
    app.ui.thumbs.get(&key).cloned().flatten()
}

fn texture(ctx: &Context, i: &image::RgbaImage) -> egui::TextureHandle {
    ctx.load_texture("picture", ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], i.as_raw()), TextureOptions::LINEAR)
}

const SIZES: [(&str, [u32; 2]); 7] = [
    ("Screen", [2560, 1600]),
    ("Square", [2400, 2400]),
    ("Full HD", [1920, 1080]),
    ("4K", [3840, 2160]),
    ("A4, 300 dpi", [2480, 3508]),
    ("A3, 300 dpi", [3508, 4961]),
    ("Sketch", [1600, 1200]),
];

fn new_page(app: &mut App, ctx: &Context) {
    let Some(mut size) = app.ui.new_page else { return };
    let (mut open, mut go) = (true, false);
    centered(app, "New page", vec2(300.0, 170.0)).open(&mut open).show(ctx, |ui| {
        ui.set_width(300.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            for (name, s) in SIZES {
                if ui.selectable_label(size == s, name).clicked() {
                    size = s;
                }
            }
        });
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut size[0]).range(1..=30_000).suffix(" px"));
            if icon_button(ui, "arrow-left-right", 22.0, false, "Turn the page").clicked() {
                size.swap(0, 1);
            }
            ui.add(egui::DragValue::new(&mut size[1]).range(1..=30_000).suffix(" px"));
        });
        go = ui.add_sized(vec2(300.0, 28.0), egui::Button::new(RichText::new("Start painting").color(Color32::WHITE)).fill(theme::ACCENT.gamma_multiply(0.6))).clicked();
    });
    app.ui.new_page = open.then_some(size);
    if go {
        app.set.new_size = size;
        app.ui.new_page = None;
        app.new_page(ctx, size);
    }
}

/// All pages at once.
pub fn sketchbook(app: &mut App, ctx: &Context) {
    if !app.ui.sketchbook {
        return;
    }
    let screen = ctx.content_rect();
    let mut open_page = None;
    let mut remove = None;
    let mut new = false;
    egui::Area::new(egui::Id::unique("sketchbook")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
        ui.painter().rect_filled(screen, 0.0, theme::EDGE.gamma_multiply(0.97));
        let inner = screen.shrink2(vec2((screen.width() * 0.06).max(16.0), 28.0));
        ui.allocate_rect(screen, Sense::click());
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(inner));
        ui.horizontal(|ui| {
            ui.heading("Sketchbook");
            widgets::hint(ui, "Page Up and Page Down turn the pages");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icon_button(ui, "x", 32.0, false, "Close").clicked() {
                    app.ui.sketchbook = false;
                }
            });
        });
        ui.add_space(10.0);
        ScrollArea::vertical().auto_shrink(false).show(&mut ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(16.0, 16.0);
                let card = vec2(210.0, 178.0);
                let (r, resp) = ui.allocate_exact_size(card, Sense::click());
                let c = if resp.hovered() { theme::HOVER } else { theme::RAISED };
                ui.painter().rect_stroke(r, 8.0, Stroke::new(1.5, c), egui::StrokeKind::Inside);
                widgets::paint_icon(ui, "plus", Rect::from_center_size(r.center() - vec2(0.0, 10.0), Vec2::splat(28.0)), theme::DIM);
                ui.painter().text(r.center() + vec2(0.0, 20.0), Align2::CENTER_CENTER, "New page", FontId::proportional(13.0), theme::DIM);
                new = resp.clicked();
                for id in app.book.pages().to_vec().into_iter().rev() {
                    if !app.ui.thumbs.contains_key(&id) {
                        let t = app.book.thumbnail(&id).map(|i| texture(ctx, &i));
                        app.ui.thumbs.insert(id.clone(), t);
                    }
                    let (r, resp) = ui.allocate_exact_size(card, Sense::click());
                    let here = id == app.page_id;
                    ui.painter().rect_filled(r, 8.0, if resp.hovered() { theme::RAISED } else { theme::PANEL });
                    if here {
                        ui.painter().rect_stroke(r, 8.0, Stroke::new(2.0, theme::ACCENT), egui::StrokeKind::Inside);
                    }
                    let pic = Rect::from_min_max(r.min + vec2(8.0, 8.0), r.max - vec2(8.0, 34.0));
                    if let Some(Some(t)) = app.ui.thumbs.get(&id) {
                        let s = t.size_vec2();
                        let k = (pic.width() / s.x).min(pic.height() / s.y);
                        ui.painter().image(t.id(), Rect::from_center_size(pic.center(), s * k), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
                    }
                    let name = if here { app.page.name.clone() } else { ui.data_mut(|d| d.get_temp_mut_or_insert_with(egui::Id::unique(("page name", &id)), || app.book.info(&id).name).clone()) };
                    let at = pos2(r.left() + 10.0, r.bottom() - 17.0);
                    ui.painter().with_clip_rect(r.shrink(6.0)).text(at, Align2::LEFT_CENTER, name, FontId::proportional(12.5), theme::TEXT);
                    if resp.clicked() {
                        open_page = Some(id.clone());
                    }
                    egui::Popup::context_menu(&resp).show(|ui| {
                        if ui.add_enabled(!here, egui::Button::new("Remove from the sketchbook")).on_disabled_hover_text("Open another page first").clicked() {
                            remove = Some(id.clone());
                        }
                    });
                }
            });
        });
    });
    if let Some(id) = open_page {
        app.ui.sketchbook = false;
        app.open_page(ctx, &id);
    }
    if let Some(id) = remove {
        match app.book.remove(&id) {
            Ok(()) => app.say("Removed. The page is kept in the “removed” folder"),
            Err(e) => app.say(format!("Could not remove it: {e}")),
        }
    }
    if new {
        app.ui.sketchbook = false;
        app.ui.new_page = Some(app.set.new_size);
    }
}
