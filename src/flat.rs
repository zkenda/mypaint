//! The painting as it needs to be drawn while a stroke changes one layer.
//!
//! Only the painted layer changes during a stroke, so everything below it is composited once, and
//! everything above it too when it is plain paint. A stroke on a painting of forty layers then
//! costs what it does on three. The flattened parts are filled in where the brush goes.

use std::collections::HashSet;
use std::sync::Arc;

use photocraft_color::BlendMode;
use photocraft_doc::{Document, Layer, LayerContent, LayerId};
use photocraft_geom::Rect;
use photocraft_raster::Surface;

const TILE: i32 = 256;

pub struct Flat {
    /// The painting before the stroke.
    before: Arc<Document>,
    /// The root layers that hold the painted one, with whatever is clipped to it.
    own: std::ops::Range<usize>,
    below: Part,
    above: Option<Part>,
}

/// Some root layers as one picture, filled in as it is needed.
struct Part {
    only: Document,
    picture: Surface,
    have: HashSet<(i32, i32)>,
}

impl Part {
    fn new(doc: &Document, layers: &[Layer]) -> Self {
        let mut only = doc.clone();
        only.selection = None;
        only.layers = layers.to_vec().into();
        Self { picture: Surface::new(doc.pixel_format()), only, have: HashSet::new() }
    }

    fn need(&mut self, area: Rect) {
        for ty in area.y0.div_euclid(TILE)..=(area.y1 - 1).div_euclid(TILE) {
            for tx in area.x0.div_euclid(TILE)..=(area.x1 - 1).div_euclid(TILE) {
                if self.have.insert((tx, ty)) {
                    let r = Rect::new(tx * TILE, ty * TILE, (tx + 1) * TILE, (ty + 1) * TILE).intersect(&self.only.bounds());
                    if !r.is_empty() {
                        let buf = photocraft_compose::render(&self.only, r);
                        self.picture.write_region_par(r, buf.px.as_flattened());
                    }
                }
            }
        }
    }

    fn layer(&self) -> Layer {
        Layer::new("flat", LayerContent::Raster(self.picture.clone()))
    }
}

/// Plain paint over paint: flattening such layers together changes nothing.
fn plain(l: &Layer) -> bool {
    let mode = match &l.content {
        LayerContent::Raster(_) => l.blend == BlendMode::Normal,
        LayerContent::Group(g) => matches!(l.blend, BlendMode::Normal | BlendMode::PassThrough) && g.children.iter().all(plain),
        _ => false,
    };
    !l.visible || (mode && !l.clipped && l.effects == photocraft_doc::Effects::default())
}

fn holds(l: &Layer, id: LayerId) -> bool {
    l.id == id || l.children().is_some_and(|c| c.iter().any(|c| holds(c, id)))
}

impl Flat {
    /// Prepare for painting on `layer`; `None` if flattening would gain nothing or change the look.
    pub fn new(doc: &Arc<Document>, layer: LayerId) -> Option<Self> {
        if doc.layers.len() < 3 || doc.layers.first()?.surface().is_some_and(|s| s.channels() != 4) {
            return None;
        }
        let i = doc.layers.iter().position(|l| holds(l, layer))?;
        // A clipped layer and what it is clipped to are drawn together.
        let start = (0..=i).rev().find(|&k| !doc.layers[k].clipped)?;
        let end = (i + 1..doc.layers.len()).find(|&k| !doc.layers[k].clipped).unwrap_or(doc.layers.len());
        let above = &doc.layers[end..];
        let above = (above.len() > 1 && above.iter().all(plain)).then(|| Part::new(doc, above));
        if start < 2 && above.is_none() {
            return None;
        }
        Some(Self { below: Part::new(doc, &doc.layers[..start]), above, own: start..end, before: doc.clone() })
    }

    /// `doc`, the painting with the stroke so far, with the same look inside `area` but few layers.
    pub fn of(&mut self, doc: &Document, area: Rect) -> Option<Document> {
        if doc.layers.len() != self.before.layers.len() || area.is_empty() {
            return None;
        }
        self.below.need(area);
        let mut layers = vec![self.below.layer()];
        layers.extend(doc.layers[self.own.clone()].iter().cloned());
        match &mut self.above {
            Some(a) => {
                a.need(area);
                layers.push(a.layer());
            }
            None => layers.extend(doc.layers[self.own.end..].iter().cloned()),
        }
        let mut d = doc.clone();
        d.layers = layers.into();
        Some(d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{Engine, blank};
    use serde_json::json;

    /// Six half-clear layers, the middle ones clipped, multiplied and masked.
    fn painting() -> Engine {
        let mut e = Engine::new(blank(300, 200));
        for i in 0..6 {
            if i > 0 {
                e.new_layer();
            }
            let id = e.active().unwrap();
            let mut d = (**e.doc()).clone();
            let x = i * 35;
            d.layer_mut(id).unwrap().surface_mut().unwrap().fill_rect(Rect::new(x, 0, x + 120, 200), &[0.15 * i as f32, 0.9 - 0.1 * i as f32, 0.4, 0.7]);
            e.commit("Fill", &Arc::new(d), Rect::new(0, 0, 300, 200));
            let p = match i {
                1 => json!({ "blend": "multiply", "opacity": 0.8 }),
                3 => json!({ "clipped": true }),
                _ => json!({ "opacity": 0.9 }),
            };
            e.props(id, p, None);
        }
        assert!(e.notices.is_empty(), "{:?}", e.notices);
        e
    }

    #[test]
    fn the_flattened_painting_looks_the_same_on_every_layer() {
        let e = painting();
        let all = e.doc().bounds();
        let mut used = 0;
        for l in e.doc().layers.iter() {
            let Some(mut f) = Flat::new(e.doc(), l.id) else { continue };
            used += 1;
            // The stroke so far.
            let mut d = (**e.doc()).clone();
            d.layer_mut(l.id).unwrap().surface_mut().unwrap().fill_rect(Rect::new(40, 60, 260, 120), &[0.9, 0.1, 0.1, 0.6]);
            let few = f.of(&d, all).unwrap();
            assert!(few.layers.len() < d.layers.len());
            let (a, b) = (photocraft_compose::render(&d, all), photocraft_compose::render(&few, all));
            let worst = a.px.iter().zip(&b.px).flat_map(|(a, b)| (0..4).map(|i| (a[i] * a[3] - b[i] * b[3]).abs())).fold(0.0, f32::max);
            assert!(worst < 0.012, "painting on {}: off by {worst}", l.name);
        }
        assert!(used >= 4, "only {used} layers could be painted fast");
    }
}
