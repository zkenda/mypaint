//! The interface: a bar above, tools on one side, color, brushes and layers on the other, the
//! brush's settings below, and the canvas in the middle.

use std::collections::HashMap;

use egui::{Align, Align2, Area, CentralPanel, Color32, Context, FontId, Frame, Id, Layout, Margin, Order, Panel, RichText, Sense, Stroke, TextureHandle, Ui, Vec2, pos2, vec2};
use photocraft_doc::LayerId;
use serde_json::json;

use crate::app::{App, Tool, beside};
use crate::brushes::Category;
use crate::canvas::Outline;
use crate::export;
use crate::keymap::{Action, Binding};
use crate::paper;
use crate::perspective::Perspective;
use crate::settings::{Mirror, ShapeKind, bytes};

pub mod board;
mod brush_panel;
mod color;
mod layers;
pub mod radial;
mod see_through;
pub mod theme;
pub mod widgets;
mod windows;

use widgets::{Scale, bar, icon_button, percent, percent_bar, pixels};

/// What the interface shows, none of it kept between runs.
#[derive(Default)]
pub struct UiState {
    pub ctx: Option<Context>,
    /// Everything but the canvas is hidden.
    pub hidden: bool,
    /// Fullscreen with only the canvas.
    pub focus: bool,
    pub fit_pending: bool,
    pub toasts: Vec<(String, f64)>,
    /// A text field of ours has the keyboard.
    pub typing: bool,
    pub last_pos: Option<egui::Pos2>,
    pub drag_button: Option<egui::PointerButton>,
    /// Last position, time and made-up pressure of a mouse stroke.
    pub mouse: Option<(egui::Pos2, f64, f32)>,
    pub outline: Option<Outline>,
    pub grain: Option<(paper::Texture, TextureHandle)>,
    pub show_size_until: f64,
    /// Where the bar of see-through mode opened as a window of its own.
    pub glass_bar: Option<egui::Pos2>,

    // Color
    pub hue: f32,
    pub hue_of: Option<[f32; 3]>,
    pub hex: Option<String>,
    pub show_pad: bool,
    pub pad: Option<crate::pad::Pad>,
    /// This frame's pointer events, for the palette (the canvas takes its own).
    pub pad_events: Option<Vec<crate::app::Ev>>,

    // Brushes
    pub category: Option<Category>,
    pub favorites_only: bool,
    pub search: String,
    pub previews: HashMap<String, TextureHandle>,
    pub preview_of: HashMap<String, u64>,
    pub previewer: Option<brush_panel::Previewer>,
    pub editor: bool,
    pub new_name: String,

    // Layers
    pub layer_thumbs: HashMap<LayerId, (u64, TextureHandle)>,
    pub mask_thumbs: HashMap<LayerId, (u64, TextureHandle)>,
    pub renaming: Option<(LayerId, String)>,
    pub folded: std::collections::HashSet<LayerId>,

    // Windows
    pub settings: bool,
    pub settings_tab: windows::Tab,
    pub capture: Option<Action>,
    pub captured: Option<Binding>,
    pub radial_edit: Option<usize>,
    pub canvas_settings: bool,
    pub canvas_size: [u32; 2],
    pub export: export::Options,
    pub timelapse: u32,
    pub sketchbook: bool,
    pub versions: bool,
    pub thumbs: HashMap<String, Option<TextureHandle>>,
    pub new_page: Option<[u32; 2]>,
    pub test_strokes: Vec<Vec<(egui::Pos2, f32)>>,

    // Reference board
    pub show_board: bool,
    pub board: Vec<board::Picture>,
    pub board_view: board::BoardView,
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    app.ui.typing = false;
    let bare = Frame::new().fill(theme::PANEL);
    if !app.ui.hidden {
        let edge = Stroke::new(1.0, theme::EDGE);
        Panel::top("top").exact_size(42.0).resizable(false).show_separator_line(false).frame(bare.inner_margin(Margin::symmetric(8, 0)).stroke(edge)).show(ui, |ui| top(app, ui));
        Panel::bottom("bottom").exact_size(40.0).resizable(false).show_separator_line(false).frame(bare.inner_margin(Margin::symmetric(10, 0)).stroke(edge)).show(ui, |ui| bottom(app, ui));
        let tools = |left: bool| if left { Panel::left("tools") } else { Panel::right("tools") };
        tools(!app.set.left_handed)
            .exact_size(48.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(bare.inner_margin(Margin::symmetric(5, 8)).stroke(edge))
            .show(ui, |ui| strip(app, ui));
        let side = if app.set.left_handed { Panel::left("side") } else { Panel::right("side") };
        side.default_size(268.0)
            .size_range(228.0..=420.0)
            .resizable(true)
            .show_separator_line(false)
            .frame(bare.inner_margin(Margin::symmetric(10, 8)).stroke(edge))
            .show(ui, |ui| right(app, ui));
    }
    CentralPanel::default().frame(Frame::NONE).show(ui, |ui| app.canvas(ui));

    if !app.ui.hidden {
        options(app, &ctx);
        windows::show(app, &ctx);
        brush_panel::editor(app, &ctx);
        if app.ui.show_pad {
            color::pad_window(app, &ctx);
        }
    }
    // The board stays with the canvas when everything else is hidden.
    if app.ui.show_board {
        board::show(app, &ctx);
    }
    see_through::show(app, &ctx);
    windows::sketchbook(app, &ctx);
    radial::show(app, &ctx);
    brush_size_ring(app, &ctx);
    toasts(app, &ctx);
    app.ui.typing |= ctx.text_edit_focused();
}

fn tip(app: &App, a: Action) -> String {
    match app.set.keys.get(a) {
        Some(b) if a.is_held() => format!("{}  (hold {b})", a.label()),
        Some(b) => format!("{}  ({b})", a.label()),
        None => a.label().to_owned(),
    }
}

/// A button for an action, with its icon and shortcut.
fn act(app: &mut App, ui: &mut Ui, a: Action, on: bool) {
    let t = tip(app, a);
    if icon_button(ui, a.icon().unwrap_or("circle"), 32.0, on, &t).clicked() {
        let ctx = ui.ctx().clone();
        app.act(&ctx, a);
    }
}

fn entry(app: &mut App, ui: &mut Ui, a: Action) {
    let key = app.set.keys.get(a).map(|b| b.to_string()).unwrap_or_default();
    if ui.add(egui::Button::new(a.label()).shortcut_text(key).fill(Color32::TRANSPARENT)).clicked() {
        ui.close();
        let ctx = ui.ctx().clone();
        app.act(&ctx, a);
    }
}

fn top(app: &mut App, ui: &mut Ui) {
    ui.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        let menu = icon_button(ui, "menu", 32.0, false, "File and edit");
        egui::Popup::menu(&menu).show(|ui| {
            ui.set_min_width(230.0);
            for a in [Action::NewPage, Action::Sketchbook, Action::Open] {
                entry(app, ui, a);
            }
            ui.separator();
            for a in [Action::Save, Action::SaveAs, Action::Export] {
                entry(app, ui, a);
            }
            if ui.add(egui::Button::new("Versions").fill(Color32::TRANSPARENT)).clicked() {
                app.ui.versions = true;
            }
            if ui.add(egui::Button::new("Timelapse").fill(Color32::TRANSPARENT)).clicked() {
                app.ui.timelapse = 30;
            }
            ui.separator();
            ui.menu_button("Edit", |ui| {
                ui.set_min_width(210.0);
                for a in [Action::Cut, Action::Copy, Action::Paste, Action::Clear, Action::SelectAll, Action::Deselect, Action::InvertSelection] {
                    entry(app, ui, a);
                }
            });
            ui.menu_button("View", |ui| {
                ui.set_min_width(230.0);
                for a in [Action::Fit, Action::ActualSize, Action::Flip, Action::ResetRotation, Action::HideUi, Action::Focus, Action::Reference, Action::Palette, Action::PerspectiveGrid, Action::PerspectiveRuler, Action::PerspectiveSetup] {
                    entry(app, ui, a);
                }
                ui.separator();
                for a in [Action::SeeThrough, Action::Behind] {
                    entry(app, ui, a);
                }
            });
            ui.separator();
            entry(app, ui, Action::Settings);
        });
        ui.add_space(4.0);
        let undo = app.engine.st().history.can_undo();
        let redo = app.engine.st().history.can_redo();
        ui.add_enabled_ui(undo, |ui| act(app, ui, Action::Undo, false));
        ui.add_enabled_ui(redo, |ui| act(app, ui, Action::Redo, false));
        ui.add_space(8.0);
        let name = egui::TextEdit::singleline(&mut app.page.name).frame(Frame::NONE).text_color(theme::TEXT).align(Align2::LEFT_CENTER);
        ui.add_sized(vec2(140.0, 24.0), name).on_hover_text("Page name");
        let saved = if app.saving { "Saving…" } else { "Saved" };
        ui.label(RichText::new(saved).small().color(theme::DIM));

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            if icon_button(ui, "settings", 32.0, app.ui.settings, &tip(app, Action::Settings)).clicked() {
                app.ui.settings = !app.ui.settings;
            }
            act(app, ui, Action::Focus, false);
            act(app, ui, Action::SeeThrough, app.glass.reach().is_some());
            if icon_button(ui, "sliders-horizontal", 32.0, app.ui.canvas_settings, "Canvas and paper").clicked() {
                app.ui.canvas_settings = !app.ui.canvas_settings;
                app.ui.canvas_size = app.engine.size();
            }
            if icon_button(ui, "notebook", 32.0, false, &tip(app, Action::Sketchbook)).clicked() {
                let ctx = ui.ctx().clone();
                app.act(&ctx, Action::Sketchbook);
            }
            ui.add_space(6.0);
            act(app, ui, Action::Reference, app.ui.show_board);
            act(app, ui, Action::Palette, app.ui.show_pad);
            let on = app.mirror_on;
            let r = icon_button(ui, "between-vertical-end", 32.0, on, &format!("{}. Right-click for kinds", tip(app, Action::Symmetry)));
            if r.clicked() {
                let ctx = ui.ctx().clone();
                app.act(&ctx, Action::Symmetry);
            }
            egui::Popup::context_menu(&r).show(|ui| mirror_menu(app, ui));
            let on = |f: fn(&Perspective) -> bool| app.page.perspective.as_ref().is_some_and(f);
            for (a, on) in [(Action::PerspectiveGrid, on(|p| p.grid)), (Action::PerspectiveRuler, on(|p| p.ruler))] {
                let r = icon_button(ui, a.icon().unwrap_or("circle"), 32.0, on, &format!("{}. Right-click to set it up", tip(app, a)));
                let ctx = ui.ctx().clone();
                if r.clicked() {
                    app.act(&ctx, a);
                } else if r.secondary_clicked() {
                    app.act(&ctx, Action::PerspectiveSetup);
                }
            }
            act(app, ui, Action::Physical, app.set.physical);
            act(app, ui, Action::Flip, app.view.flip);
        });
    });
}

fn mirror_menu(app: &mut App, ui: &mut Ui) {
    for (m, name, _) in Mirror::ALL {
        if ui.selectable_label(app.set.mirror == m, name).clicked() {
            app.set.mirror = m;
            app.mirror_on = true;
            app.apply_symmetry();
        }
    }
    let mut n = app.set.mirror_axes;
    if ui.add_enabled(app.set.mirror.has_axes(), egui::Slider::new(&mut n, 3..=12).text("axes")).changed() {
        app.set.mirror_axes = n;
        app.apply_symmetry();
    }
}

fn strip(app: &mut App, ui: &mut Ui) {
    ui.vertical_centered(|ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        let tool = |app: &mut App, ui: &mut Ui, a: Action| {
            let on = Tool::of(a) == Some(app.tool);
            let t = tip(app, a);
            if icon_button(ui, a.icon().unwrap_or("circle"), 36.0, on, &t).clicked()
                && let Some(t) = Tool::of(a)
            {
                app.set_tool(t);
            }
        };
        for a in [Action::Brush, Action::Eraser, Action::Smudge] {
            tool(app, ui, a);
        }
        gap(ui);
        for a in [Action::Pick, Action::Fill, Action::Line, Action::Shape] {
            tool(app, ui, a);
        }
        gap(ui);
        for a in [Action::Select, Action::SelectRect, Action::SelectWand, Action::Transform, Action::Crop] {
            tool(app, ui, a);
        }
        ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
            ui.add_space(2.0);
            colors(app, ui);
        });
    });
}

fn gap(ui: &mut Ui) {
    ui.add_space(4.0);
    let (r, _) = ui.allocate_exact_size(vec2(22.0, 1.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0, theme::HOVER);
    ui.add_space(4.0);
}

/// The foreground color over the background color; a click swaps them.
fn colors(app: &mut App, ui: &mut Ui) {
    let (r, resp) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
    let c = |c: [f32; 3]| {
        let [r, g, b] = bytes(c);
        Color32::from_rgb(r, g, b)
    };
    let edge = Stroke::new(1.5, theme::PANEL);
    let (back, front) = (egui::Rect::from_min_size(r.min + vec2(13.0, 13.0), Vec2::splat(22.0)), egui::Rect::from_min_size(r.min, Vec2::splat(25.0)));
    ui.painter().rect(back, 5.0, c(app.set.background), edge, egui::StrokeKind::Outside);
    ui.painter().rect(front, 5.0, c(app.set.foreground), edge, egui::StrokeKind::Outside);
    if resp.on_hover_text(tip(app, Action::SwapColors)).clicked() {
        std::mem::swap(&mut app.set.foreground, &mut app.set.background);
    }
}

fn right(app: &mut App, ui: &mut Ui) {
    let mut open = (app.set.show_color, app.set.show_brushes, app.set.show_layers);
    let full = ui.available_height();
    widgets::section(ui, &mut open.0, "COLOR", |ui| color::header(app, ui));
    if open.0 {
        color::panel(app, ui);
    }
    // Brushes and layers share what is left; either takes all of it when the other is folded.
    let left = ui.available_height();
    let layers = if open.2 { (left * 0.45).clamp(150.0, (full * 0.42).max(150.0)) } else { 30.0 };
    let brushes = if open.1 { (left - layers - 6.0).max(120.0) } else { 26.0 };
    ui.allocate_ui(vec2(ui.available_width(), brushes), |ui| {
        ui.set_min_height(brushes);
        widgets::section(ui, &mut open.1, "BRUSHES", |ui| brush_panel::header(app, ui));
        if open.1 {
            brush_panel::panel(app, ui);
        }
    });
    widgets::section(ui, &mut open.2, "LAYERS", |ui| layers::header(app, ui));
    if open.2 {
        layers::panel(app, ui);
    }
    (app.set.show_color, app.set.show_brushes, app.set.show_layers) = open;
}

fn bottom(app: &mut App, ui: &mut Ui) {
    ui.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let id = app.brush().id.clone();
        let (r, resp) = ui.allocate_exact_size(vec2(186.0, 30.0), Sense::click());
        ui.painter().rect_filled(r, 6.0, if app.ui.editor { theme::HOVER } else if resp.hovered() { theme::RAISED } else { Color32::TRANSPARENT });
        if let Some(t) = brush_panel::texture(app, ui.ctx(), &id) {
            let at = egui::Rect::from_min_size(r.min + vec2(4.0, 4.0), vec2(56.0, 22.0));
            ui.painter().image(t, at, egui::Rect::from_min_max(egui::Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
        }
        let changed = app.lib.original(&id).is_some_and(|o| o != app.brush());
        let name = format!("{}{}", app.brush().name, if changed { " •" } else { "" });
        let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
        p.text(pos2(r.left() + 64.0, r.center().y), Align2::LEFT_CENTER, name, FontId::proportional(12.0), theme::TEXT);
        if resp.on_hover_text("Edit this brush").clicked() {
            app.ui.editor = !app.ui.editor;
        }
        let w = ((ui.available_width() - 280.0) / 4.0 - 8.0).clamp(70.0, 200.0);
        let s = &mut app.brush_mut().settings;
        let mut size = s.size;
        let mut resized = false;
        if bar(ui, w, "Size", &mut size, 0.5..=1000.0, Scale::Fine, pixels).changed() {
            s.resize_with_dual_brush(size);
            resized = true;
        }
        percent_bar(ui, w, "Opacity", &mut s.opacity);
        percent_bar(ui, w, "Flow", &mut s.flow);
        // Tips drawn from a picture have their own edge.
        let soft = matches!(&*s.tip, photocraft_paint::TipShape::Round);
        ui.add_enabled_ui(soft, |ui| percent_bar(ui, w, "Hardness", &mut s.hardness).on_disabled_hover_text("This brush's tip has its own edge"));
        if resized {
            app.ui.show_size_until = app.now() + 0.6;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let ctx = ui.ctx().clone();
            act(app, ui, Action::Fit, false);
            let mut zoom = app.zoom_goal.map_or(app.view.zoom, |g| g.0);
            if bar(ui, 104.0, "Zoom", &mut zoom, 0.02..=32.0, Scale::Fine, |v| format!("{:.0}%", v * 100.0)).changed() {
                app.view = app.projection(&ctx).zoomed_at(app.canvas_area.center(), zoom);
                app.zoom_goal = None;
            }
            let deg = app.view.angle.to_degrees();
            if deg.abs() > 0.5 {
                let t = format!("{deg:.0}°");
                if ui.add(egui::Button::new(RichText::new(t).small()).fill(theme::SUNK)).on_hover_text(tip(app, Action::ResetRotation)).clicked() {
                    app.act(&ctx, Action::ResetRotation);
                }
            }
            bar(ui, 104.0, "Steady", &mut app.set.stabilizer, 0.0..=1.0, Scale::Even, percent).on_hover_text("Smooths the hand: the brush follows the pen more calmly");
        });
    });
}

/// What the current tool can be told, in a small bar at the top of the canvas.
fn options(app: &mut App, ctx: &Context) {
    let has = matches!(app.tool, Tool::Fill | Tool::Wand | Tool::Shape | Tool::Transform | Tool::Crop | Tool::Perspective) || app.engine.has_selection();
    if !has {
        return;
    }
    let below = if app.glass.reach().is_some() { see_through::ROOM } else { 0.0 };
    let at = pos2(app.canvas_area.center().x, app.canvas_area.top() + 10.0 + below);
    Area::new(Id::unique("tool options")).order(Order::Middle).fixed_pos(at).pivot(Align2::CENTER_TOP).show(ctx, |ui| {
        Frame::new().fill(theme::PANEL).corner_radius(9).inner_margin(Margin::symmetric(10, 6)).shadow(ui.visuals().popup_shadow).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                match app.tool {
                    Tool::Fill | Tool::Wand => {
                        bar(ui, 130.0, "Tolerance", &mut app.set.fill_tolerance, 0.0..=255.0, Scale::Even, |v| format!("{v:.0}"));
                        widgets::switch(ui, &mut app.set.fill_touching, "Touching only");
                        widgets::switch(ui, &mut app.set.fill_all_layers, "All layers");
                    }
                    Tool::Shape => {
                        widgets::choices(ui, &mut app.set.shape, &ShapeKind::ALL);
                        widgets::switch(ui, &mut app.set.shape_filled, "Filled");
                    }
                    Tool::Transform => {
                        if let Some(t) = &mut app.transform {
                            if ui.button("Flip across").clicked() {
                                t.flip(0);
                            }
                            if ui.button("Flip down").clicked() {
                                t.flip(1);
                            }
                            for (name, a) in [("−90°", -0.5), ("+90°", 0.5)] {
                                if ui.button(name).clicked() {
                                    t.now.angle += a * std::f64::consts::PI;
                                }
                            }
                        }
                        if ui.button(RichText::new("Apply").color(Color32::WHITE)).clicked() {
                            app.set_tool(Tool::Brush);
                        }
                        widgets::hint(ui, "Enter applies, Esc cancels");
                    }
                    Tool::Crop => {
                        if let Some(c) = &app.crop {
                            let [x0, y0, x1, y1] = c.rect;
                            ui.label(format!("{:.0} × {:.0}", x1 - x0, y1 - y0));
                        }
                        if ui.button(RichText::new("Apply").color(Color32::WHITE)).clicked() {
                            app.apply_crop();
                        }
                        widgets::hint(ui, "Drag the edges in or out. Enter applies, Esc cancels");
                    }
                    Tool::Perspective => perspective(app, ui),
                    _ => {}
                }
                if app.engine.has_selection() && !matches!(app.tool, Tool::Transform | Tool::Crop | Tool::Perspective) {
                    for (a, name) in [(Action::Deselect, "Deselect"), (Action::InvertSelection, "Invert"), (Action::Clear, "Clear"), (Action::Transform, "Transform")] {
                        if ui.button(name).on_hover_text(tip(app, a)).clicked() {
                            app.act(ctx, a);
                        }
                    }
                    if ui.button("To mask").on_hover_text("Show this layer only inside the selection").clicked() {
                        app.engine.run("layer.layerMask.revealSelection", json!({}));
                    }
                }
            });
        });
    });
}

/// Setting up the perspective: how many vanishing points, and what to show of them.
fn perspective(app: &mut App, ui: &mut Ui) {
    let size = app.engine.size();
    ui.vertical(|ui| {
        ui.set_max_width((app.canvas_area.width() - 44.0).clamp(220.0, 960.0));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if let Some(p) = &mut app.page.perspective {
                let mut points = p.points;
                for (n, name) in [(1, "1 point"), (2, "2 points"), (3, "3 points")] {
                    ui.selectable_value(&mut points, n, name);
                }
                if points != p.points {
                    *p = p.with_points(points, size);
                }
                ui.separator();
                widgets::switch(ui, &mut p.grid, "Grid");
                ui.add_enabled_ui(p.grid, |ui| {
                    for (on, name) in p.surfaces.iter_mut().zip(["Floor", "Wall 1", "Wall 2"]) {
                        ui.toggle_value(on, name);
                    }
                    let most = size[0].max(size[1]) as f32 / 2.0;
                    bar(ui, 110.0, "Tiles", &mut p.tile, 8.0..=most.max(16.0), Scale::Fine, pixels);
                });
                ui.separator();
                widgets::switch(ui, &mut p.ruler, "Ruler");
                ui.separator();
                if ui.button("Start over").clicked() {
                    *p = Perspective { grid: p.grid, ruler: p.ruler, ..Perspective::new(p.points, size) };
                }
            }
            if ui.button(RichText::new("Done").color(Color32::WHITE)).clicked() {
                app.set_tool(Tool::Brush);
            }
        });
        widgets::hint(ui, "Lay both lines of a color over edges that run the same way. Enter keeps it, Esc goes back");
    });
}

/// The brush's size over the middle of the canvas while a slider or key changes it.
fn brush_size_ring(app: &App, ctx: &Context) {
    if app.now() > app.ui.show_size_until {
        return;
    }
    let p = ctx.layer_painter(egui::LayerId::new(Order::Foreground, Id::unique("brush size")));
    let over = app.pointer.filter(|p| app.canvas_area.contains(*p));
    if over.is_none() {
        let c = app.canvas_area.center();
        let r = app.brush().settings.size / 2.0 * app.projection(ctx).scale();
        p.circle_stroke(c, r + 0.8, Stroke::new(1.0, Color32::from_black_alpha(150)));
        p.circle_stroke(c, r, Stroke::new(1.2, Color32::WHITE));
    }
    ctx.request_repaint_after(std::time::Duration::from_millis(200));
}

fn toasts(app: &mut App, ctx: &Context) {
    let now = app.now();
    app.ui.toasts.retain(|(s, t)| now - t < 3.0 + s.len() as f64 * 0.03);
    if app.ui.toasts.is_empty() {
        return;
    }
    let at = pos2(app.canvas_area.center().x, app.canvas_area.bottom() - 18.0);
    Area::new(Id::unique("toasts")).order(Order::Tooltip).fixed_pos(at).pivot(Align2::CENTER_BOTTOM).interactable(false).show(ctx, |ui| {
        ui.vertical_centered(|ui| {
            for (s, _) in &app.ui.toasts {
                Frame::new().fill(theme::SUNK.gamma_multiply(0.95)).corner_radius(8).inner_margin(Margin::symmetric(12, 7)).show(ui, |ui| {
                    ui.set_max_width(460.0);
                    ui.label(RichText::new(s).color(theme::TEXT));
                });
            }
        });
    });
    ctx.request_repaint_after(std::time::Duration::from_millis(300));
}

/// A floating window in the app's style, first placed beside the canvas's corner.
pub fn window(app: &App, title: &'static str, size: Vec2) -> egui::Window<'static> {
    egui::Window::new(title)
        .collapsible(false)
        .resizable(false)
        .default_size(size)
        .default_pos(beside(app.canvas_area, app.set.left_handed, size + vec2(26.0, 0.0)))
        .frame(Frame::new().fill(theme::PANEL).corner_radius(10).inner_margin(12).stroke(Stroke::new(1.0, theme::HOVER)).shadow(egui::Shadow { offset: [0, 6], blur: 22, spread: 0, color: Color32::from_black_alpha(110) }))
}
