//! What the user chose, kept between runs.

use serde::{Deserialize, Serialize};

use crate::keymap::{Action, Keymap};
use crate::tablet::PenSettings;

/// One place on the radial menu.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Slot {
    Do(Action),
    Brush(String),
    Color([u8; 3]),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Swatches {
    pub name: String,
    pub colors: Vec<[u8; 3]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mirror {
    Vertical,
    Horizontal,
    Dual,
    Radial,
    Mandala,
}

impl Mirror {
    pub const ALL: [(Mirror, &'static str, &'static str); 5] = [
        (Self::Vertical, "Left and right", "vertical"),
        (Self::Horizontal, "Top and bottom", "horizontal"),
        (Self::Dual, "Four quarters", "dual"),
        (Self::Radial, "Radial", "radial"),
        (Self::Mandala, "Mandala", "mandala"),
    ];

    pub fn key(self) -> &'static str {
        Self::ALL.iter().find(|m| m.0 == self).map_or("vertical", |m| m.2)
    }

    pub fn has_axes(self) -> bool {
        matches!(self, Self::Radial | Self::Mandala)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShapeKind {
    Rectangle,
    Ellipse,
    Triangle,
    Star,
}

impl ShapeKind {
    pub const ALL: [(ShapeKind, &'static str); 4] =
        [(Self::Rectangle, "Rectangle"), (Self::Ellipse, "Ellipse"), (Self::Triangle, "Triangle"), (Self::Star, "Star")];
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub pen: PenSettings,
    pub keys: Keymap,
    pub radial: Vec<Slot>,
    pub left_handed: bool,
    /// 0..1: how far the brush lags behind the hand to smooth it.
    pub stabilizer: f32,
    /// Pull the brush on a string instead of letting it catch up.
    pub string: bool,
    /// Mix colors as paint does.
    pub pigment: bool,
    /// Every brush carries wet paint.
    pub physical: bool,
    /// Record the painting for a timelapse.
    pub record: bool,
    pub foreground: [f32; 3],
    pub background: [f32; 3],
    pub recent: Vec<[u8; 3]>,
    pub palettes: Vec<Swatches>,
    pub palette: usize,
    /// The brush each of the brush, eraser and smudge tools holds.
    pub brushes: [String; 3],
    pub show_color: bool,
    pub show_brushes: bool,
    pub show_layers: bool,
    /// What surrounds the canvas.
    pub workspace: [u8; 3],
    pub new_size: [u32; 2],
    pub mirror: Mirror,
    pub mirror_axes: u32,
    pub fill_tolerance: f32,
    pub fill_all_layers: bool,
    pub fill_touching: bool,
    pub shape: ShapeKind,
    pub shape_filled: bool,
    pub ui_scale: f32,
    /// 0..1: how solid the window is in see-through mode.
    pub see_through: f32,
}

impl Default for Settings {
    fn default() -> Self {
        let rgb = |v: &[u32]| v.iter().map(|c| [(c >> 16) as u8, (c >> 8) as u8, *c as u8]).collect::<Vec<_>>();
        Self {
            pen: PenSettings::default(),
            keys: Keymap::default(),
            radial: vec![
                Slot::Do(Action::Undo),
                Slot::Brush("pencil/sketch-pencil".into()),
                Slot::Brush("ink/brush-pen".into()),
                Slot::Do(Action::Pick),
                Slot::Brush("oil/bristle-flat".into()),
                Slot::Brush("airbrush/soft-airbrush".into()),
                Slot::Do(Action::Smudge),
                Slot::Do(Action::Eraser),
            ],
            left_handed: false,
            stabilizer: 0.12,
            string: false,
            pigment: true,
            physical: false,
            record: true,
            foreground: [0.12, 0.12, 0.14],
            background: [1.0, 1.0, 1.0],
            recent: Vec::new(),
            palettes: vec![
                Swatches {
                    name: "Painter's box".into(),
                    colors: rgb(&[
                        0xF7F3E8, 0xF6D743, 0xE9A820, 0xC98A2B, 0xE2582B, 0xC4272E, 0x8E1B3A, 0xD66A8E, 0x6B3A7D, 0x2C3E8C, 0x2F6DB5, 0x5FB0CF, 0x1F7A74,
                        0x3E7D3A, 0x8FA63C, 0x6E7241, 0xA5693D, 0x7A4326, 0x4A2B20, 0x8A8782, 0x4E5358, 0x17181B,
                    ]),
                },
                Swatches { name: "Skin".into(), colors: rgb(&[0xFBE3D0, 0xF3C9AB, 0xE5A982, 0xD08A62, 0xB06B47, 0x8A4E33, 0x643726, 0x42241B, 0xD9776B, 0x7C4A5A]) },
                Swatches { name: "Dusk".into(), colors: rgb(&[0x0F1430, 0x26285A, 0x553B7B, 0x974A83, 0xD96C75, 0xF5A066, 0xFBD38B, 0x6D8FB3]) },
            ],
            palette: 0,
            brushes: ["pencil/sketch-pencil".into(), "erasers/hard-eraser".into(), "mixing/smudge".into()],
            show_color: true,
            show_brushes: true,
            show_layers: true,
            workspace: [58, 59, 62],
            new_size: [2560, 1600],
            mirror: Mirror::Vertical,
            mirror_axes: 6,
            fill_tolerance: 32.0,
            fill_all_layers: true,
            fill_touching: true,
            shape: ShapeKind::Rectangle,
            shape_filled: false,
            ui_scale: 1.0,
            see_through: 0.4,
        }
    }
}

pub fn bytes(c: [f32; 3]) -> [u8; 3] {
    c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
}

pub fn floats(c: [u8; 3]) -> [f32; 3] {
    c.map(|v| f32::from(v) / 255.0)
}

impl Settings {
    /// Remember a color that was painted with.
    pub fn used_color(&mut self, c: [f32; 3]) {
        let c = bytes(c);
        if self.recent.first() == Some(&c) {
            return;
        }
        self.recent.retain(|r| *r != c);
        self.recent.insert(0, c);
        self.recent.truncate(16);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_from_an_older_version_keep_what_they_have() {
        let s: Settings = serde_json::from_str(r#"{"left_handed": true, "gone_setting": 3}"#).unwrap();
        assert!(s.left_handed && s.radial == Settings::default().radial);
        let again: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(s, again);
    }

    #[test]
    fn default_brushes_exist() {
        let set = crate::brush_set::builtin();
        let s = Settings::default();
        let slots = s.radial.iter().filter_map(|r| if let Slot::Brush(b) = r { Some(b) } else { None });
        for id in s.brushes.iter().chain(slots) {
            assert!(set.iter().any(|b| b.id == *id), "{id} is not a built-in brush");
        }
    }
}
