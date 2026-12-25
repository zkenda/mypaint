//! The bar of see-through mode: who gets the pointer, how solid the window is, and the way out.
//!
//! While the pointer goes to the program behind, nothing in the app's own window can be clicked. The
//! bar is a small window of its own then, solid and always in reach.

use egui::{Align, Align2, Area, CentralPanel, Context, Event, Frame, Id, Layout, Margin, Order, Sense, Stroke, Ui, Vec2, ViewportBuilder, ViewportCommand, ViewportId, WindowLevel, pos2, vec2};

use super::widgets::{self, Scale, bar, icon_button, percent};
use super::{theme, tip};
use crate::app::App;
use crate::glass::{OPACITY, Reach};
use crate::keymap::Action;

const SIZE: Vec2 = vec2(372.0, 40.0);
/// From the top of the canvas.
const TOP: f32 = 10.0;
/// What other bars at the top of the canvas leave free for this one.
pub const ROOM: f32 = SIZE.y + 8.0;

pub fn show(app: &mut App, ctx: &Context) {
    let at = pos2(app.canvas_area.center().x, app.canvas_area.top() + TOP);
    let frame = Frame::new().fill(theme::PANEL).inner_margin(Margin::symmetric(10, 0));
    match app.glass.reach() {
        None => {}
        Some(Reach::Painting) => {
            Area::new(Id::unique("see-through")).order(Order::Foreground).fixed_pos(at).pivot(Align2::CENTER_TOP).show(ctx, |ui| {
                frame.corner_radius(9).shadow(ui.visuals().popup_shadow).show(ui, |ui| {
                    ui.allocate_ui_with_layout(SIZE - vec2(20.0, 0.0), Layout::left_to_right(Align::Center), |ui| controls(app, ui));
                });
            });
        }
        Some(Reach::Behind) => {
            // Where the bar was in the window. It stays there unless it is dragged away.
            let corner = ctx.input(|i| i.viewport().inner_rect).map(|r| r.min + at.to_vec2() - vec2(SIZE.x / 2.0, 0.0));
            let place = *app.ui.glass_bar.get_or_insert(corner.unwrap_or(at));
            let window = ViewportBuilder::default()
                .with_title("MyPaint: see-through")
                .with_decorations(false)
                .with_resizable(false)
                .with_taskbar(false)
                .with_always_on_top()
                .with_active(false)
                .with_owner(ViewportId::ROOT)
                .with_inner_size(SIZE)
                .with_position(place);
            ctx.show_viewport_immediate(ViewportId::from_hash_of("see-through"), window, |ui, _| {
                // Linux window managers miss this while a new window is still hidden, and the first
                // click on another program would bury the bar.
                if ui.ctx().cumulative_pass_nr() < 4 {
                    ui.ctx().send_viewport_cmd(ViewportCommand::WindowLevel(WindowLevel::AlwaysOnTop));
                }
                CentralPanel::default().frame(frame.stroke(Stroke::new(1.0, theme::HOVER))).show(ui, |ui| {
                    if ui.interact(ui.max_rect(), Id::unique("see-through drag"), Sense::drag()).drag_started() {
                        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
                    }
                    ui.horizontal_centered(|ui| controls(app, ui));
                });
                if ui.input(|i| i.viewport().close_requested()) {
                    app.see_through(ctx, Some(Reach::Painting));
                }
                keys(app, ui);
            });
        }
    }
    if app.glass.reach() != Some(Reach::Behind) {
        app.ui.glass_bar = None;
    }
}

/// The keys of the mode work while the bar's window has the keyboard, too.
fn keys(app: &mut App, ui: &Ui) {
    if ui.ctx().text_edit_focused() {
        return;
    }
    let pressed = ui.input(|i| {
        let key = |e: &Event| match e {
            Event::Key { key, pressed: true, repeat: false, modifiers, .. } => app.set.keys.pressed(*key, *modifiers),
            _ => None,
        };
        i.events.iter().filter_map(key).find(|a| matches!(a, Action::SeeThrough | Action::Behind))
    });
    if let Some(a) = pressed {
        app.act(ui.ctx(), a);
    }
}

fn controls(app: &mut App, ui: &mut Ui) {
    ui.spacing_mut().item_spacing.x = 8.0;
    let Some(mut reach) = app.glass.reach() else { return };
    let ctx = ui.ctx().clone();
    if widgets::choices(ui, &mut reach, &[(Reach::Painting, "Paint"), (Reach::Behind, "Program behind")]) {
        app.see_through(&ctx, Some(reach));
    }
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if icon_button(ui, "x", 28.0, false, &format!("Back to a normal window. {}", tip(app, Action::SeeThrough))).clicked() {
            app.see_through(&ctx, None);
        }
        bar(ui, 140.0, "Opacity", &mut app.set.see_through, OPACITY, Scale::Even, percent);
    });
}
