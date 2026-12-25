//! The painting while a stroke changes one layer of it.
//!
//! Only the painted layer changes during a stroke, so everything below it is composited once, and
//! everything above it too when that is plain paint; both are filled in where the brush goes. A
//! stroke on a painting of forty layers then costs what it does on one. When the painted layer is
//! plain paint as well, which it nearly always is, its pixels are laid between the two pictures
//! directly.

use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;

use egui::Color32;
use photocraft_color::{BlendMode, PixelFormat};
use photocraft_doc::{Document, Effects, Layer, LayerContent, LayerId};
use photocraft_geom::Rect;
use photocraft_raster::Surface;
use rayon::prelude::*;

use crate::display::{Level, composite};

const TILE: i32 = 256;

pub struct Flat {
    /// How many root layers the painting had when the stroke began.
    count: usize,
    /// The root layers that hold the painted one, with whatever is clipped to it.
    own: Range<usize>,
    below: Part,
    /// `None` when the layers above are not plain paint.
    above: Option<Part>,
}

/// Some root layers as one picture, filled in as it is needed.
struct Part {
    only: Document,
    empty: bool,
    pixels: Level,
    have_pixels: HashSet<(i32, i32)>,
    picture: Surface,
    have_picture: HashSet<(i32, i32)>,
}

/// The tiles `area` touches that are not in `have` yet, which has them afterwards.
fn missing(have: &mut HashSet<(i32, i32)>, area: Rect, all: Rect) -> Vec<Rect> {
    let mut out = Vec::new();
    for ty in area.y0.div_euclid(TILE)..=(area.y1 - 1).div_euclid(TILE) {
        for tx in area.x0.div_euclid(TILE)..=(area.x1 - 1).div_euclid(TILE) {
            if have.insert((tx, ty)) {
                let r = Rect::new(tx * TILE, ty * TILE, (tx + 1) * TILE, (ty + 1) * TILE).intersect(&all);
                if !r.is_empty() {
                    out.push(r);
                }
            }
        }
    }
    out
}

impl Part {
    fn new(doc: &Document, layers: &[Layer]) -> Self {
        let mut only = doc.clone();
        only.selection = None;
        only.layers = layers.to_vec().into();
        Self {
            empty: layers.iter().all(|l| !l.visible),
            pixels: Level::new(doc.size.width as i32, doc.size.height as i32),
            have_pixels: HashSet::new(),
            picture: Surface::new(doc.pixel_format()),
            have_picture: HashSet::new(),
            only,
        }
    }

    /// The part's pixels, right in `area`; `None` if there are none anywhere.
    fn pixels(&mut self, area: Rect) -> Option<&Level> {
        if self.empty {
            return None;
        }
        for r in missing(&mut self.have_pixels, area, self.only.bounds()) {
            self.pixels.write(r, &composite(&self.only, r));
        }
        Some(&self.pixels)
    }

    /// The part as one layer that is right in `area`.
    fn layer(&mut self, area: Rect) -> Layer {
        for r in missing(&mut self.have_picture, area, self.only.bounds()) {
            let buf = photocraft_compose::render(&self.only, r);
            self.picture.write_region_par(r, buf.px.as_flattened());
        }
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
    !l.visible || (mode && !l.clipped && l.effects == Effects { enabled: l.effects.enabled, ..Effects::default() })
}

/// The pixels and opacity of a layer that nothing but its opacity acts on.
fn bare(l: &Layer) -> Option<(&Surface, f32)> {
    let s = if let LayerContent::Raster(s) = &l.content { s } else { return None };
    let simple = plain(l) && l.visible && l.mask.is_none() && l.vector_mask.is_none() && l.excluded_channels == 0 && l.blend_if == Default::default();
    (simple && s.format() == PixelFormat::RGBA8).then_some((s, l.opacity * l.fill_opacity))
}

fn holds(l: &Layer, id: LayerId) -> bool {
    l.id == id || l.children().is_some_and(|c| c.iter().any(|c| holds(c, id)))
}

impl Flat {
    /// Prepare for painting on `layer`.
    pub fn new(doc: &Arc<Document>, layer: LayerId) -> Option<Self> {
        let i = doc.layers.iter().position(|l| holds(l, layer))?;
        // A clipped layer and what it is clipped to are drawn together.
        let start = (0..=i).rev().find(|&k| !doc.layers[k].clipped)?;
        let end = (i + 1..doc.layers.len()).find(|&k| !doc.layers[k].clipped).unwrap_or(doc.layers.len());
        let above = &doc.layers[end..];
        Some(Self {
            count: doc.layers.len(),
            own: start..end,
            below: Part::new(doc, &doc.layers[..start]),
            above: above.iter().all(plain).then(|| Part::new(doc, above)),
        })
    }

    /// The pixels in `area` of `doc`, the painting with the stroke so far.
    pub fn render(&mut self, doc: &Document, area: Rect) -> Vec<Color32> {
        if doc.layers.len() != self.count || area.is_empty() {
            return composite(doc, area);
        }
        if let ([own], Some(above)) = (&doc.layers[self.own.clone()], &mut self.above)
            && let Some((s, opacity)) = bare(own)
        {
            return lay(s, opacity, self.below.pixels(area), above.pixels(area), area);
        }
        composite(&self.few(doc, area), area)
    }

    /// `doc` with the same look inside `area` but few layers.
    fn few(&mut self, doc: &Document, area: Rect) -> Document {
        let mut layers = Vec::new();
        if !self.below.empty {
            layers.push(self.below.layer(area));
        }
        layers.extend(doc.layers[self.own.clone()].iter().cloned());
        match &mut self.above {
            Some(a) if a.empty => {}
            Some(a) => layers.push(a.layer(area)),
            None => layers.extend(doc.layers[self.own.end..].iter().cloned()),
        }
        let mut d = doc.clone();
        d.layers = layers.into();
        d
    }
}

/// `v` / 255, rounded.
#[inline(always)]
fn div255(v: u32) -> u32 {
    let v = v.wrapping_add(128);
    v.wrapping_add(v >> 8) >> 8
}

/// `over`, straight RGBA at `opacity` of 255, laid on the premultiplied `row`. This loop and the
/// next are kept this plain so that the compiler can work on many pixels at once: a brush can
/// cover millions of them in a frame.
fn lay_straight(row: &mut [Color32], over: &[[u8; 4]], opacity: u32) {
    for (o, p) in row.iter_mut().zip(over) {
        let b = o.to_array();
        let a = div255(u32::from(p[3]).wrapping_mul(opacity));
        let rest = 255u32.wrapping_sub(a);
        let mix = |p: u8, b: u8| div255(u32::from(p).wrapping_mul(a).wrapping_add(u32::from(b).wrapping_mul(rest))) as u8;
        *o = Color32::from_rgba_premultiplied(mix(p[0], b[0]), mix(p[1], b[1]), mix(p[2], b[2]), mix(255, b[3]));
    }
}

/// `over`, premultiplied, laid on the premultiplied `row`.
fn lay_premultiplied(row: &mut [Color32], over: &[Color32]) {
    for (o, t) in row.iter_mut().zip(over) {
        let (b, t) = (o.to_array(), t.to_array());
        let rest = 255u32.wrapping_sub(u32::from(t[3]));
        let mix = |t: u8, b: u8| u32::from(t).wrapping_add(div255(u32::from(b).wrapping_mul(rest))).min(255) as u8;
        *o = Color32::from_rgba_premultiplied(mix(t[0], b[0]), mix(t[1], b[1]), mix(t[2], b[2]), mix(t[3], b[3]));
    }
}

/// The paint in `s` over `below` and under `above`, premultiplied. A few rows at a time, so that
/// the area of a very large brush needs no buffers of its own size.
fn lay(s: &Surface, opacity: f32, below: Option<&Level>, above: Option<&Level>, area: Rect) -> Vec<Color32> {
    const ROWS: usize = 16;
    let w = area.width() as usize;
    let mut out = vec![Color32::TRANSPARENT; w * area.height() as usize];
    let opacity = (opacity.clamp(0.0, 1.0) * 255.0).round() as u32;
    let strip = |(own, top): &mut (Vec<[u8; 4]>, Vec<Color32>), (i, rows): (usize, &mut [Color32])| {
        let y0 = area.y0 + (i * ROWS) as i32;
        let n = rows.len() / w;
        s.read_rgba8_into(Rect::new(area.x0, y0, area.x1, y0 + n as i32), &mut own[..rows.len()]);
        for (j, row) in rows.chunks_exact_mut(w).enumerate() {
            let y = y0 + j as i32;
            if let Some(b) = below {
                b.read_row(area.x0, y, row);
            }
            lay_straight(row, &own[j * w..(j + 1) * w], opacity);
            if let Some(t) = above {
                t.read_row(area.x0, y, top);
                lay_premultiplied(row, top);
            }
        }
    };
    let buffers = || (vec![[0u8; 4]; w * ROWS], vec![Color32::TRANSPARENT; w]);
    out.par_chunks_mut(w * ROWS).enumerate().for_each_init(buffers, strip);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{Engine, blank};
    use serde_json::json;

    /// Six half-clear layers; `odd` clips, multiplies and masks some of them.
    fn painting(odd: bool) -> Engine {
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
                1 if odd => json!({ "blend": "multiply", "opacity": 0.8 }),
                3 if odd => json!({ "clipped": true }),
                _ => json!({ "opacity": 0.9 }),
            };
            e.props(id, p, None);
            if odd && i == 4 {
                e.run("select.rect", json!({ "x": 100, "y": 0, "width": 90, "height": 150 }));
                e.run("layer.layerMask.revealSelection", json!({}));
            }
        }
        assert!(e.notices.is_empty(), "{:?}", e.notices);
        e
    }

    #[test]
    fn a_stroke_looks_the_same_as_the_finished_painting_on_every_layer() {
        for odd in [false, true] {
            let e = painting(odd);
            let all = e.doc().bounds();
            for l in e.doc().layers.iter() {
                assert_eq!(bare(l).is_some(), !odd || matches!(l.name.as_str(), "Layer 1" | "Layer 3" | "Layer 6"), "{} (odd: {odd})", l.name);
                let mut f = Flat::new(e.doc(), l.id).unwrap();
                let mut d = (**e.doc()).clone();
                d.layer_mut(l.id).unwrap().surface_mut().unwrap().fill_rect(Rect::new(40, 60, 260, 120), &[0.9, 0.1, 0.1, 0.6]);
                let (fast, full) = (f.render(&d, all), composite(&d, all));
                let worst = fast.iter().zip(&full).flat_map(|(a, b)| a.to_array().into_iter().zip(b.to_array())).map(|(a, b)| a.abs_diff(b)).max();
                assert!(worst < Some(4), "painting on {}: off by {worst:?} of 255", l.name);
            }
        }
    }
}
