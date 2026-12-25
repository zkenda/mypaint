//! Everything a key, a pen button or the radial menu can do, and which key does it.

use std::collections::BTreeMap;

use egui::{Key, Modifiers};
use serde::{Deserialize, Serialize};

macro_rules! actions {
    ($($group:literal { $($name:ident $label:literal $($key:literal)?;)+ })+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        pub enum Action { $($($name,)+)+ }

        impl Action {
            pub const GROUPS: &'static [(&'static str, &'static [Action])] = &[$(($group, &[$(Action::$name,)+]),)+];

            pub fn label(self) -> &'static str {
                match self { $($(Action::$name => $label,)+)+ }
            }

            fn default_key(self) -> Option<&'static str> {
                match self { $($(Action::$name => { let k: &[&'static str] = &[$($key)?]; k.first().copied() })+)+ }
            }
        }
    };
}

actions! {
    "Tools" {
        Brush "Brush" "B";
        Eraser "Eraser" "E";
        Smudge "Smudge / blend" "S";
        Fill "Fill" "G";
        Select "Lasso selection" "L";
        SelectRect "Rectangle selection" "M";
        SelectWand "Select by color" "W";
        Line "Straight line" "U";
        Shape "Shape" "Shift+U";
        Transform "Transform" "Ctrl+T";
        Crop "Crop / resize canvas" "C";
    }
    "While held" {
        Pick "Pick a color" "Alt";
        Pan "Move the canvas" "Space";
        Rotate "Turn the canvas" "R";
        ZoomDrag "Zoom by dragging" "Z";
        Radial "Radial menu" "Q";
    }
    "Brush" {
        SizeDown "Smaller brush" "[";
        SizeUp "Larger brush" "]";
        OpacityDown "Less opacity" "Shift+[";
        OpacityUp "More opacity" "Shift+]";
        ResetBrush "Restore this brush" "Shift+B";
        PreviousBrush "Previous brush" "/";
        Physical "Physical paint on / off" "P";
    }
    "Color" {
        SwapColors "Swap colors" "X";
        DefaultColors "Black and white" "D";
        Palette "Mixing palette" "K";
    }
    "View" {
        Fit "Fit on screen" "Ctrl+0";
        ActualSize "Actual size" "Ctrl+1";
        ZoomIn "Zoom in" "Ctrl+=";
        ZoomOut "Zoom out" "Ctrl+-";
        Flip "Mirror the view" "H";
        ResetRotation "Straighten the view" "Shift+R";
        HideUi "Hide the interface" "Tab";
        Focus "Fullscreen, only the canvas" "F";
        SeeThrough "See-through, over other programs" "O";
        Behind "Reach the program behind" "Shift+O";
        Reference "Reference board" "Shift+F";
        Symmetry "Symmetry on / off" "Y";
    }
    "Perspective" {
        PerspectiveRuler "Perspective ruler" "V";
        PerspectiveGrid "Perspective grid" "Shift+V";
        PerspectiveSetup "Set up the perspective" "Alt+V";
    }
    "Edit" {
        Undo "Undo" "Ctrl+Z";
        Redo "Redo" "Ctrl+Shift+Z";
        Cut "Cut" "Ctrl+X";
        Copy "Copy" "Ctrl+C";
        Paste "Paste" "Ctrl+V";
        Clear "Clear" "Delete";
        SelectAll "Select all" "Ctrl+A";
        Deselect "Deselect" "Ctrl+D";
        InvertSelection "Invert the selection" "Ctrl+Shift+I";
    }
    "Layers" {
        NewLayer "New layer" "Ctrl+Shift+N";
        DuplicateLayer "Duplicate layer" "Ctrl+J";
        GroupLayer "Group layer" "Ctrl+G";
        MergeDown "Merge down" "Ctrl+E";
        AlphaLock "Alpha lock" "Ctrl+/";
        LayerAbove "Layer above" "Alt+]";
        LayerBelow "Layer below" "Alt+[";
    }
    "Pages and files" {
        NewPage "New page" "Ctrl+N";
        NextPage "Next page" "PageDown";
        PreviousPage "Previous page" "PageUp";
        Sketchbook "Sketchbook" "Ctrl+P";
        Open "Open" "Ctrl+O";
        Save "Save a version" "Ctrl+S";
        SaveAs "Save a copy as" "Ctrl+Shift+S";
        Export "Export picture" "Ctrl+Shift+E";
        Settings "Settings" "Ctrl+,";
    }
}

impl Action {
    /// Does its work while the key is down and ends when it is released.
    pub fn is_held(self) -> bool {
        matches!(self, Self::Pick | Self::Pan | Self::Rotate | Self::ZoomDrag | Self::Radial)
    }

    /// Repeats while its key is held down.
    pub fn repeats(self) -> bool {
        matches!(self, Self::SizeDown | Self::SizeUp | Self::OpacityDown | Self::OpacityUp | Self::Undo | Self::Redo | Self::ZoomIn | Self::ZoomOut)
    }

    pub fn icon(self) -> Option<&'static str> {
        Some(match self {
            Self::Brush => "brush",
            Self::Eraser => "eraser",
            Self::Smudge => "fingerprint",
            Self::Fill => "paint-bucket",
            Self::Select => "lasso-select",
            Self::SelectRect => "square-dashed",
            Self::SelectWand => "wand-sparkles",
            Self::Line => "slash",
            Self::Shape => "shapes",
            Self::Transform => "scaling",
            Self::Crop => "crop",
            Self::Pick => "pipette",
            Self::Pan => "hand",
            Self::Rotate => "rotate-cw",
            Self::Undo => "undo-2",
            Self::Redo => "redo-2",
            Self::Flip => "flip-horizontal-2",
            Self::SwapColors => "arrow-left-right",
            Self::Palette => "palette",
            Self::Reference => "image",
            Self::Physical => "droplets",
            Self::NewLayer => "plus",
            Self::HideUi => "eye-off",
            Self::Focus => "maximize",
            Self::SeeThrough => "blend",
            Self::Fit => "minimize",
            Self::Symmetry => "between-vertical-end",
            Self::PerspectiveGrid => "perspective-grid",
            Self::PerspectiveRuler | Self::PerspectiveSetup => "perspective-ruler",
            Self::NewPage | Self::Sketchbook => "notebook",
            _ => return None,
        })
    }
}

/// A key with modifiers, or modifiers alone. `Ctrl` means Command on a Mac.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Binding {
    pub key: Option<Key>,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

impl Binding {
    pub fn new(key: Option<Key>, m: Modifiers) -> Self {
        Self { key, ctrl: m.command || m.ctrl, shift: m.shift, alt: m.alt }
    }

    fn weight(&self) -> u32 {
        u32::from(self.ctrl) + u32::from(self.shift) + u32::from(self.alt)
    }

    /// Whether this binding's modifiers are exactly `m`.
    fn fits(&self, m: Modifiers) -> bool {
        *self == Self { key: self.key, ..Self::new(None, m) }
    }
}

impl std::fmt::Display for Binding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut parts: Vec<&str> = Vec::new();
        if self.ctrl {
            parts.push("Ctrl");
        }
        if self.alt {
            parts.push("Alt");
        }
        if self.shift {
            parts.push("Shift");
        }
        if let Some(k) = self.key {
            parts.push(match k {
                Key::OpenBracket => "[",
                Key::CloseBracket => "]",
                Key::Slash => "/",
                Key::Comma => ",",
                Key::Equals => "=",
                Key::Minus => "-",
                k => k.name(),
            });
        }
        f.write_str(&parts.join("+"))
    }
}

impl From<Binding> for String {
    fn from(b: Binding) -> Self {
        b.to_string()
    }
}

impl TryFrom<String> for Binding {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        let mut b = Self { key: None, ctrl: false, shift: false, alt: false };
        for part in s.split('+').filter(|p| !p.is_empty()) {
            match part {
                "Ctrl" => b.ctrl = true,
                "Shift" => b.shift = true,
                "Alt" => b.alt = true,
                k => b.key = Some(Key::from_name(k).ok_or_else(|| format!("unknown key {k}"))?),
            }
        }
        if b.key.is_none() && b.weight() == 0 { Err("empty shortcut".into()) } else { Ok(b) }
    }
}

/// What a button on the pen does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PenButton {
    Lower,
    Upper,
    Third,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Keymap {
    /// Only what differs from the defaults, so new defaults reach existing users.
    changed: BTreeMap<Action, Option<Binding>>,
    pub lower: Option<Action>,
    pub upper: Option<Action>,
    pub third: Option<Action>,
}

impl Default for Keymap {
    fn default() -> Self {
        Self { changed: BTreeMap::new(), lower: Some(Action::Radial), upper: Some(Action::Pan), third: Some(Action::Undo) }
    }
}

impl Keymap {
    pub fn get(&self, a: Action) -> Option<Binding> {
        match self.changed.get(&a) {
            Some(b) => *b,
            // The user may have given the key away before this action or its default existed.
            None => a.default_key().and_then(|k| Binding::try_from(k.to_owned()).ok()).filter(|b| !self.changed.values().any(|c| c.as_ref() == Some(b))),
        }
    }

    /// Bind `a`; whatever had the same key loses it. Returns the actions that did.
    pub fn set(&mut self, a: Action, b: Option<Binding>) -> Vec<Action> {
        let taken: Vec<Action> = all().filter(|&o| o != a && b.is_some() && self.get(o) == b).collect();
        for t in &taken {
            self.changed.insert(*t, None);
        }
        self.changed.insert(a, b);
        taken
    }

    pub fn reset(&mut self) {
        self.changed.clear();
    }

    pub fn is_default(&self) -> bool {
        self.changed.is_empty()
    }

    /// The action for a key press.
    pub fn pressed(&self, key: Key, m: Modifiers) -> Option<Action> {
        all().find(|&a| self.get(a).is_some_and(|b| b.key == Some(key) && b.fits(m)))
    }

    /// The held action bound to exactly these modifiers and no key.
    pub fn modifiers_only(&self, m: Modifiers) -> Option<Action> {
        all().find(|&a| a.is_held() && self.get(a).is_some_and(|b| b.key.is_none() && b.fits(m)))
    }

    pub fn button(&self, b: PenButton) -> Option<Action> {
        match b {
            PenButton::Lower => self.lower,
            PenButton::Upper => self.upper,
            PenButton::Third => self.third,
        }
    }
}

pub fn all() -> impl Iterator<Item = Action> {
    Action::GROUPS.iter().flat_map(|(_, a)| a.iter().copied())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_shortcuts_are_valid_and_distinct() {
        let k = Keymap::default();
        let mut seen = std::collections::HashMap::new();
        for a in all() {
            assert!(a.default_key().is_none() || k.get(a).is_some(), "{a:?} has a shortcut that does not parse");
            if let Some(b) = k.get(a)
                && let Some(other) = seen.insert(b.to_string(), a)
            {
                panic!("{a:?} and {other:?} share {b}");
            }
        }
    }

    #[test]
    fn rebinding_takes_the_key_over_and_survives_saving() {
        let mut k = Keymap::default();
        let b = Binding::try_from("Ctrl+Shift+Z".to_owned()).unwrap();
        assert_eq!(k.set(Action::Brush, Some(b)), [Action::Redo]);
        let k: Keymap = serde_json::from_str(&serde_json::to_string(&k).unwrap()).unwrap();
        assert_eq!(k.pressed(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT), Some(Action::Brush));
        assert_eq!((k.get(Action::Redo), k.pressed(Key::B, Modifiers::NONE)), (None, None));
        assert_eq!(k.pressed(Key::Z, Modifiers::COMMAND), Some(Action::Undo));
    }

    #[test]
    fn a_new_default_does_not_take_a_key_the_user_gave_away() {
        let k: Keymap = serde_json::from_str(r#"{"changed": {"NewLayer": "O"}}"#).unwrap();
        assert_eq!((k.pressed(Key::O, Modifiers::NONE), k.get(Action::SeeThrough)), (Some(Action::NewLayer), None));
    }

    #[test]
    fn alt_alone_picks_colors() {
        let k = Keymap::default();
        assert_eq!(k.modifiers_only(Modifiers::ALT), Some(Action::Pick));
        assert_eq!(k.modifiers_only(Modifiers::ALT | Modifiers::SHIFT), None);
        assert_eq!(k.modifiers_only(Modifiers::NONE), None);
    }
}
