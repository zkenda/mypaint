//! The open painting: PhotoCraft's session (document, history, commands) with the few things the
//! app asks of it, in the app's words.

use std::sync::Arc;

use photocraft_color::{BlendMode, ColorMode, SampleType};
use photocraft_doc::{Document, Layer, LayerContent, LayerId, Size};
use photocraft_engine::{DocState, Session};
use photocraft_geom::Rect;
use photocraft_raster::Surface;
use serde_json::{Value, json};

/// Undo steps kept.
pub const UNDO_STEPS: usize = 250;

pub struct Engine {
    pub session: Session,
    /// Messages for the user, oldest first.
    pub notices: Vec<String>,
    /// Brush strokes go to the active layer's mask.
    pub on_mask: bool,
}

/// An empty painting: one transparent layer, over whatever paper the page shows.
pub fn blank(w: u32, h: u32) -> Document {
    let mut d = Document::new("Untitled", Size::new(w.max(1), h.max(1)), ColorMode::Rgb, SampleType::U8);
    d.resolution_dpi = 300.0;
    d.layers.push(Layer::new("Layer 1", LayerContent::Raster(Surface::new(d.pixel_format()))));
    d
}

impl Engine {
    pub fn new(doc: Document) -> Self {
        let mut e = Self { session: Session::new(), notices: Vec::new(), on_mask: false };
        e.open(doc);
        e
    }

    /// Show `doc` instead of the open painting.
    pub fn open(&mut self, doc: Document) {
        while !self.session.documents().is_empty() {
            self.session.close(0);
        }
        let top = doc.top_layer();
        self.session.add_document(doc, None);
        if let Some(st) = self.session.active_mut() {
            st.history.max_states = UNDO_STEPS;
        }
        self.on_mask = false;
        if self.st().active_layer().is_none()
            && let Some(top) = top
        {
            self.select(top);
        }
        // Brushes, blending and the palette work in RGB.
        let mode = self.doc().mode;
        if mode != ColorMode::Rgb {
            self.run("image.mode.rgb", json!({}));
            self.notices.push(format!("Converted from {mode:?} to RGB for painting"));
        }
    }

    pub fn st(&self) -> &DocState {
        self.session.active().expect("the engine always holds one open painting")
    }

    pub fn doc(&self) -> &Arc<Document> {
        self.st().doc()
    }

    pub fn size(&self) -> [u32; 2] {
        let s = self.doc().size;
        [s.width, s.height]
    }

    /// Run an engine command; a refusal becomes a notice.
    pub fn run(&mut self, id: &str, params: Value) -> Option<Value> {
        match self.session.execute(id, params) {
            Ok(v) => Some(v),
            Err(e) => {
                log::warn!("{id}: {e}");
                self.notices.push(sentence(&e.to_string()));
                None
            }
        }
    }

    /// Replace the document by `next` as one undo step; only `area` changed.
    pub fn commit(&mut self, label: &str, next: &Arc<Document>, area: Rect) {
        let r = self.session.edit(label, |d, _| {
            *d = (**next).clone();
            Ok(())
        });
        match r {
            Ok(()) => self.session.hint_damage(area),
            Err(e) => self.notices.push(sentence(&e.to_string())),
        }
    }

    pub fn active(&self) -> Option<LayerId> {
        self.st().active_layer()
    }

    pub fn active_layer(&self) -> Option<&Layer> {
        self.active().and_then(|id| self.doc().layer(id))
    }

    pub fn select(&mut self, id: LayerId) {
        self.on_mask = false;
        if let Err(e) = self.session.select_layer(id) {
            self.notices.push(sentence(&e.to_string()));
        }
    }

    /// Set layer properties (`visible`, `opacity`, `blend`, `clipped`, `name`, locks). Changes that
    /// share a `key` (one slider drag) are one undo step.
    pub fn props(&mut self, id: LayerId, mut p: Value, key: Option<&str>) {
        p["layer"] = json!(id.0);
        if let Some(k) = key {
            p["coalesce"] = json!(format!("{k}-{}", id.0));
        }
        self.run("layer.setProps", p);
    }

    pub fn new_layer(&mut self) {
        self.on_mask = false;
        self.run("layer.new.layer", json!({}));
    }

    /// Where a stroke would go, or why it cannot.
    pub fn paintable(&self) -> Result<LayerId, String> {
        let l = self.active_layer().ok_or("Add a layer to paint on")?;
        if !self.shown(l.id) {
            return Err(format!("“{}” is hidden", l.name));
        }
        if l.locks.all || (l.locks.pixels && !self.on_mask) {
            return Err(format!("“{}” is locked", l.name));
        }
        if self.on_mask {
            return if l.mask.is_some() { Ok(l.id) } else { Err("This layer has no mask".into()) };
        }
        match &l.content {
            LayerContent::Raster(_) => Ok(l.id),
            LayerContent::Group(_) => Err("Pick a layer inside the group to paint on".into()),
            _ => Err(format!("“{}” is not a paint layer", l.name)),
        }
    }

    /// Whether the layer and every group around it are visible.
    fn shown(&self, id: LayerId) -> bool {
        fn find(layers: &[Layer], id: LayerId) -> Option<bool> {
            layers.iter().find_map(|l| if l.id == id { Some(l.visible) } else { find(l.children()?, id).map(|v| v && l.visible) })
        }
        find(&self.doc().layers, id).unwrap_or(false)
    }

    /// The colour the painting shows at a document point; `None` outside it or where it is clear.
    pub fn pick(&self, p: [f64; 2]) -> Option<[f32; 3]> {
        let (x, y) = (p[0].floor() as i32, p[1].floor() as i32);
        if !self.doc().bounds().contains(x, y) {
            return None;
        }
        let c = photocraft_compose::render(self.doc(), Rect::new(x, y, x + 1, y + 1)).get(x, y);
        (c[3] > 0.01).then_some([c[0], c[1], c[2]])
    }

    pub fn undo(&mut self) -> Option<String> {
        let label = self.st().history.undo_label().map(str::to_owned);
        if self.session.undo() { label } else { None }
    }

    pub fn redo(&mut self) -> Option<String> {
        let label = self.st().history.redo_label().map(str::to_owned);
        if self.session.redo() { label } else { None }
    }

    pub fn has_selection(&self) -> bool {
        self.doc().selection.is_some()
    }
}

/// The blend modes offered, grouped as painters know them.
pub const BLENDS: &[&[BlendMode]] = &[
    &[BlendMode::Normal, BlendMode::Dissolve],
    &[BlendMode::Darken, BlendMode::Multiply, BlendMode::ColorBurn, BlendMode::LinearBurn],
    &[BlendMode::Lighten, BlendMode::Screen, BlendMode::ColorDodge, BlendMode::LinearDodge],
    &[BlendMode::Overlay, BlendMode::SoftLight, BlendMode::HardLight, BlendMode::VividLight],
    &[BlendMode::Difference, BlendMode::Exclusion, BlendMode::Subtract, BlendMode::Divide],
    &[BlendMode::Hue, BlendMode::Saturation, BlendMode::Color, BlendMode::Luminosity],
];

/// An engine message as a sentence for the user.
fn sentence(s: &str) -> String {
    let mut c = s.trim().chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_commands_the_app_relies_on_work() {
        let mut e = Engine::new(blank(64, 48));
        let first = e.active().unwrap();
        e.new_layer();
        let second = e.active().unwrap();
        assert_ne!(first, second);
        e.props(second, json!({"opacity": 0.5, "blend": "multiply", "name": "Shade"}), Some("o"));
        e.props(second, json!({"opacity": 0.4}), Some("o"));
        let l = e.doc().layer(second).unwrap().clone();
        assert_eq!((l.name.as_str(), l.blend), ("Shade", BlendMode::Multiply));
        assert!((l.opacity - 0.4).abs() < 1e-3, "{}", l.opacity);
        e.props(second, json!({"clipped": true, "locks": {"transparency": true}}), None);
        for (id, p) in [
            ("layer.layerMask.revealAll", json!({})),
            ("layer.layerMask.delete", json!({})),
            ("layer.duplicate", json!({})),
            ("layer.mergeDown", json!({})),
            ("layer.new.group", json!({})),
            ("select.rect", json!({"x": 4, "y": 4, "width": 20, "height": 20})),
            ("select.inverse", json!({})),
            ("select.deselect", json!({})),
            ("image.crop", json!({"x": -8, "y": 0, "width": 80, "height": 40})),
            ("image.imageSize", json!({"width": 160, "height": 80})),
        ] {
            assert!(e.run(id, p).is_some(), "{id}: {:?}", e.notices);
        }
        assert_eq!(e.size(), [160, 80]);
        while e.undo().is_some() {}
        assert_eq!((e.size(), e.doc().layers.len()), ([64, 48], 1));
        assert!(e.notices.is_empty(), "{:?}", e.notices);
    }

    #[test]
    fn painting_is_refused_with_a_reason() {
        let mut e = Engine::new(blank(32, 32));
        let id = e.active().unwrap();
        assert_eq!(e.paintable(), Ok(id));
        e.props(id, json!({"visible": false}), None);
        assert!(e.paintable().unwrap_err().contains("hidden"));
    }
}
