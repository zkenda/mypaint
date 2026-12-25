//! Colours and sizes. Neutral greys, so the interface never tints how a colour is seen.

use egui::{Color32, Context, CornerRadius, FontFamily, FontId, Stroke, TextStyle, Vec2, Visuals};

pub const PANEL: Color32 = Color32::from_rgb(37, 38, 41);
pub const RAISED: Color32 = Color32::from_rgb(50, 51, 55);
pub const HOVER: Color32 = Color32::from_rgb(62, 63, 68);
pub const SUNK: Color32 = Color32::from_rgb(28, 29, 31);
pub const EDGE: Color32 = Color32::from_rgb(24, 25, 27);
pub const TEXT: Color32 = Color32::from_rgb(222, 223, 226);
pub const DIM: Color32 = Color32::from_rgb(150, 152, 158);
pub const ACCENT: Color32 = Color32::from_rgb(98, 160, 214);

pub fn apply(ctx: &Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s| {
        let mut v = Visuals::dark();
        v.panel_fill = PANEL;
        v.window_fill = PANEL;
        v.window_stroke = Stroke::new(1.0, Color32::from_rgb(66, 67, 72));
        v.extreme_bg_color = SUNK;
        v.faint_bg_color = RAISED;
        v.window_corner_radius = CornerRadius::same(10);
        v.menu_corner_radius = CornerRadius::same(8);
        v.window_shadow = egui::Shadow { offset: [0, 6], blur: 22, spread: 0, color: Color32::from_black_alpha(110) };
        v.popup_shadow = egui::Shadow { offset: [0, 4], blur: 14, spread: 0, color: Color32::from_black_alpha(100) };
        v.selection.bg_fill = ACCENT.gamma_multiply(0.45);
        v.selection.stroke = Stroke::new(1.0, Color32::WHITE);
        v.hyperlink_color = ACCENT;
        v.override_text_color = None;
        let w = &mut v.widgets;
        for (x, fill, text) in [
            (&mut w.noninteractive, PANEL, TEXT),
            (&mut w.inactive, RAISED, TEXT),
            (&mut w.hovered, HOVER, Color32::WHITE),
            (&mut w.active, HOVER, Color32::WHITE),
            (&mut w.open, RAISED, TEXT),
        ] {
            x.bg_fill = fill;
            x.weak_bg_fill = fill;
            x.bg_stroke = Stroke::NONE;
            x.fg_stroke = Stroke::new(1.0, text);
            x.corner_radius = CornerRadius::same(6);
            x.expansion = 0.0;
        }
        w.noninteractive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(54, 55, 59));
        s.visuals = v;
        s.spacing.item_spacing = Vec2::new(6.0, 6.0);
        s.spacing.button_padding = Vec2::new(9.0, 4.0);
        s.spacing.interact_size.y = 24.0;
        s.spacing.scroll = egui::style::ScrollStyle::thin();
        s.interaction.tooltip_delay = 0.5;
        s.interaction.selectable_labels = false;
        s.text_styles = [
            (TextStyle::Small, FontId::new(10.5, FontFamily::Proportional)),
            (TextStyle::Body, FontId::new(13.0, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(13.0, FontFamily::Proportional)),
            (TextStyle::Heading, FontId::new(16.0, FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(12.0, FontFamily::Monospace)),
        ]
        .into();
    });
}
