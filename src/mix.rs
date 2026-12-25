//! Wet strokes: smudging, blending and paint that picks up what it is dragged through.
//!
//! PhotoCraft's own strokes lay color over the canvas; these also read it. Every dab first takes
//! some of the paint under it into the brush and then puts down what the brush carries, mixed as
//! pigment ([`crate::pigment`]) or as light. The dabs come from the same generator as every other
//! stroke, so size, tilt, smoothing and texture behave alike.

use std::sync::Arc;

use photocraft_doc::{Document, LayerId};
use photocraft_engine::symmetry_cmds::PaintingSymmetry;
use photocraft_geom::Rect;
use photocraft_paint::dynamics::DabGenerator;
use photocraft_paint::retouch::{Footprint, Region, alpha_index};
use photocraft_paint::{BrushContext, BrushSettings, Dab, StrokePoint};
use photocraft_raster::Surface;
use rayon::prelude::*;

use crate::brushes::Wet;
use crate::pigment;

/// What one pass of the brush (the stroke or one mirror image of it) carries.
struct Pass {
    dabs: DabGenerator,
    /// Straight color and how much paint there is.
    paint: Option<([f32; 3], f32)>,
    /// Smearing: the premultiplied pixels held by the brush, around its centre.
    held: Option<Vec<[f32; 4]>>,
    count: usize,
}

struct Mixer {
    brush: BrushSettings,
    ctx: BrushContext,
    wet: Wet,
    pigment: bool,
    lock_alpha: bool,
    /// Half the side of the square a smear holds.
    half: i32,
    /// How much of the pickup and load settings one dab applies: a stroke mixes the same however
    /// close its dabs are.
    share: f32,
}

impl Mixer {
    fn new(brush: &BrushSettings, wet: Wet, pigment: bool, lock_alpha: bool, format: photocraft_color::PixelFormat) -> Self {
        let brush = brush.bounded_for_render();
        let ctx = BrushContext::new(&brush).for_format(Some(format));
        let share = (brush.spacing * 5.0).clamp(0.05, 1.0);
        Self { ctx, wet, pigment, lock_alpha, half: (brush.size * 0.75).ceil() as i32 + 2, share, brush }
    }

    fn pass(&self, zoom: f32) -> Pass {
        Pass { dabs: DabGenerator::new(&self.brush, zoom), paint: None, held: None, count: 0 }
    }

    /// Everything `d` may read or write.
    fn reach(&self, d: &Dab) -> Rect {
        let r = self.ctx.dab_rect(d, false);
        if self.wet.smear { self.square(d).union(&r) } else { r }
    }

    fn square(&self, d: &Dab) -> Rect {
        let (x, y) = (d.center.x.floor() as i32, d.center.y.floor() as i32);
        Rect::new(x - self.half, y - self.half, x + self.half, y + self.half)
    }

    /// Run `dabs` over `s`; returns what changed.
    fn run(&self, s: &mut Surface, pass: &mut Pass, dabs: &[Dab], sel: Option<&Surface>, clip: Rect) -> Rect {
        let area = dabs.iter().map(|d| self.reach(d)).filter(|r| !r.is_empty()).reduce(|a, b| a.union(&b)).unwrap_or(Rect::EMPTY).intersect(&clip);
        if area.is_empty() {
            pass.count += dabs.len();
            return Rect::EMPTY;
        }
        let mut work = Region::read(s, area);
        let alpha = alpha_index(&s.format());
        for d in dabs {
            let mut fp = self.ctx.footprint(d, pass.count);
            pass.count += 1;
            self.shape(&mut fp, sel);
            if self.wet.smear {
                self.smear(&mut work, &fp, pass, alpha);
            } else {
                self.dab(&mut work, &fp, pass, alpha);
            }
        }
        s.write_region_par(area, &work.data);
        area
    }

    /// Apply what limits the whole stroke (opacity, paper grain, the selection) to one dab.
    fn shape(&self, fp: &mut Footprint, sel: Option<&Surface>) {
        let grain = self.brush.texture.enabled && !self.brush.texture.each_tip;
        let sel = sel.map(|s| s.read_region(fp.rect));
        let opacity = self.brush.opacity * fp.dab.opacity;
        let w = fp.rect.width().max(1) as usize;
        for (i, c) in fp.cov.iter_mut().enumerate() {
            if *c <= 0.0 {
                continue;
            }
            if grain {
                *c = self.ctx.stroke_mask(*c, None, fp.rect.x0 + (i % w) as i32, fp.rect.y0 + (i / w) as i32);
            }
            *c *= opacity * sel.as_ref().map_or(1.0, |s| s[i]);
        }
    }

    fn dab(&self, work: &mut Region, fp: &Footprint, pass: &mut Pass, alpha: Option<usize>) {
        let r = fp.rect.intersect(&work.rect);
        if r.is_empty() {
            return;
        }
        let (mut sum, mut paint_there, mut weight) = ([0.0f32; 3], 0.0f32, 0.0f32);
        for y in r.y0..r.y1 {
            for x in r.x0..r.x1 {
                let k = fp.at(x, y);
                if k > 0.0 {
                    let px = work.px(x, y);
                    let a = alpha.map_or(1.0, |i| px[i]);
                    for c in 0..3 {
                        sum[c] += px[c] * k * a;
                    }
                    paint_there += k * a;
                    weight += k;
                }
            }
        }
        if weight <= 0.0 {
            return;
        }
        let there = (paint_there / weight).clamp(0.0, 1.0);
        let under = (paint_there > 1e-5).then(|| sum.map(|c| c / paint_there));
        let own = [self.brush.color[0], self.brush.color[1], self.brush.color[2]];
        let per_dab = |amount: f32| 1.0 - (1.0 - amount.clamp(0.0, 0.995)).powf(self.share);

        let start = if self.wet.load > 0.0 { (own, 1.0) } else { (under.unwrap_or(own), there) };
        let (mut color, mut amount) = pass.paint.unwrap_or(start);
        // Take up what is on the canvas ...
        let take = per_dab(self.wet.pickup);
        // A blender soaks up paint quickly but gives it off slowly: dragged out over bare canvas it
        // spreads what it holds instead of thinning it to nothing at once.
        let ease = if there < amount { 0.3 } else { 1.0 };
        let next = amount + (there - amount) * if self.wet.load > 0.0 { 0.0 } else { take * ease };
        if let Some(under) = under {
            let t = take * there / (take * there + (1.0 - take) * amount).max(1e-4);
            color = pigment::mix(color, under, t, self.pigment);
        }
        amount = next;
        // ... and keep feeding the brush's own color.
        if self.wet.load > 0.0 {
            color = pigment::mix(color, own, per_dab(self.wet.load * 0.8), self.pigment);
        }
        pass.paint = Some((color, amount));

        let stir = pigment::Stir::new(color, self.pigment);
        let lay = |px: &mut [f32], k: f32| {
            let a = alpha.map_or(1.0, |i| px[i]);
            let out = if self.lock_alpha { a } else { a + (amount - a) * k };
            let t = if self.lock_alpha { amount * k } else if out > 1e-5 { (amount * k / out).min(1.0) } else { 0.0 };
            let mixed = if a <= 1e-4 { color } else { stir.stirred([px[0], px[1], px[2]], t) };
            px[..3].copy_from_slice(&mixed);
            if let Some(i) = alpha {
                px[i] = out;
            }
        };
        each_row(work, r, |y, row| {
            for (px, x) in row.zip(r.x0..) {
                let k = fp.at(x, y);
                if k > 0.0 {
                    lay(px, k.min(1.0));
                }
            }
        });
    }

    fn smear(&self, work: &mut Region, fp: &Footprint, pass: &mut Pass, alpha: Option<usize>) {
        let sq = self.square(&fp.dab);
        let side = sq.width() as usize;
        let inside = sq.intersect(&work.rect);
        if inside.is_empty() {
            return;
        }
        let load = |px: &[f32]| {
            let a = alpha.map_or(1.0, |i| px[i]);
            [px[0] * a, px[1] * a, px[2] * a, a]
        };
        let at = |x: i32, y: i32| (y - sq.y0) as usize * side + (x - sq.x0) as usize;
        let first = pass.held.is_none();
        let held = pass.held.get_or_insert_with(|| vec![[0.0; 4]; side * side]);
        let keep = if first { 0.0 } else { (1.0 - self.wet.pickup.clamp(0.0, 1.0)).powf(self.share) };
        let (from, to) = ((inside.x0 - sq.x0) as usize, (inside.x1 - sq.x0) as usize);
        let (ch, width) = (work.ch, work.width() * work.ch);
        let (data, left, top) = (&work.data, (inside.x0 - work.rect.x0) as usize * ch, work.rect.y0);
        let row = |(i, h): (usize, &mut [[f32; 4]])| {
            let y = sq.y0 + i as i32;
            if y < inside.y0 || y >= inside.y1 {
                return;
            }
            let start = (y - top) as usize * width + left;
            for (h, px) in h[from..to].iter_mut().zip(data[start..].chunks_exact(ch)) {
                let c = load(px);
                for i in 0..4 {
                    h[i] = c[i] + (h[i] - c[i]) * keep;
                }
            }
        };
        if side > 128 {
            held.par_chunks_exact_mut(side).enumerate().for_each(row);
        } else {
            held.chunks_exact_mut(side).enumerate().for_each(row);
        }
        if first {
            return;
        }
        let r = fp.rect.intersect(&inside);
        let held = &*held;
        each_row(work, r, |y, row| {
            for (px, x) in row.zip(r.x0..) {
                let k = fp.at(x, y).min(1.0);
                if k <= 0.0 {
                    continue;
                }
                let (c, h) = (load(px), held[at(x, y)]);
                let mut out = [0.0; 4];
                for i in 0..4 {
                    out[i] = c[i] + (h[i] - c[i]) * k;
                }
                if out[3] > 1e-5 {
                    for i in 0..3 {
                        px[i] = (out[i] / out[3]).clamp(0.0, 1.0);
                    }
                }
                if let (Some(i), false) = (alpha, self.lock_alpha) {
                    px[i] = out[3];
                }
            }
        });
    }
}

/// Call `f` with each row of `r` in `work`, over several threads for a large dab.
fn each_row(work: &mut Region, r: Rect, f: impl Fn(i32, std::slice::ChunksExactMut<'_, f32>) + Sync) {
    if r.is_empty() {
        return;
    }
    let (ch, stride) = (work.ch, work.width() * work.ch);
    let (from, to) = ((r.x0 - work.rect.x0) as usize * ch, (r.x1 - work.rect.x0) as usize * ch);
    let top = (r.y0 - work.rect.y0) as usize;
    let rows = &mut work.data[top * stride..top * stride + r.height() as usize * stride];
    let row = |(i, row): (usize, &mut [f32])| f(r.y0 + i as i32, row[from..to].chunks_exact_mut(ch));
    if u64::from(r.width()) * u64::from(r.height()) > 1 << 13 {
        rows.par_chunks_exact_mut(stride).enumerate().for_each(row);
    } else {
        rows.chunks_exact_mut(stride).enumerate().for_each(row);
    }
}

/// A wet stroke being drawn on a copy of the document.
pub struct WetStroke {
    pub doc: Arc<Document>,
    pub bounds: Rect,
    layer: LayerId,
    mixer: Mixer,
    passes: Vec<Pass>,
    symmetry: Option<PaintingSymmetry>,
    selection: Option<Surface>,
    clip: Rect,
}

impl WetStroke {
    pub fn begin(
        doc: &Arc<Document>,
        layer: LayerId,
        symmetry: Option<PaintingSymmetry>,
        brush: &BrushSettings,
        wet: Wet,
        pigment: bool,
        zoom: f32,
    ) -> Result<Self, String> {
        let l = doc.layer(layer).ok_or("no layer to paint on")?;
        if l.locks.pixels || l.locks.all {
            return Err(format!("“{}” is locked", l.name));
        }
        let s = l.surface().ok_or("wet brushes need a paint layer")?;
        let clip = doc.bounds().union(&s.tile_bounds());
        let mixer = Mixer::new(brush, wet, pigment, l.locks.transparency, s.format());
        let mirrors = symmetry.as_ref().map_or(0, PaintingSymmetry::mirror_count);
        let passes = (0..=mirrors).map(|_| mixer.pass(zoom)).collect();
        Ok(Self { doc: doc.clone(), bounds: Rect::EMPTY, layer, mixer, passes, symmetry, selection: doc.selection.clone(), clip })
    }

    pub fn push(&mut self, pts: &[StrokePoint]) -> Rect {
        let mirrored = self.symmetry.as_ref().map(|s| s.reflected_passes(pts)).unwrap_or_default();
        let sets = std::iter::once(pts.to_vec()).chain(mirrored).collect::<Vec<_>>();
        self.step(|i, pass, out| {
            if let Some(pts) = sets.get(i) {
                pass.dabs.push(pts, out, &mut Vec::new());
            }
        })
    }

    /// The end of the stroke: whatever smoothing still held back.
    pub fn finish(&mut self) -> Rect {
        self.step(|_, pass, out| pass.dabs.finish(out, &mut Vec::new()))
    }

    pub fn wants_time(&self) -> bool {
        self.passes.first().is_some_and(|p| p.dabs.wants_time())
    }

    fn step(&mut self, mut dabs_of: impl FnMut(usize, &mut Pass, &mut Vec<Dab>)) -> Rect {
        let doc = Arc::make_mut(&mut self.doc);
        let Some(s) = doc.layer_mut(self.layer).and_then(|l| l.surface_mut()) else { return Rect::EMPTY };
        let mut changed = Rect::EMPTY;
        for (i, pass) in self.passes.iter_mut().enumerate() {
            let mut dabs = Vec::new();
            dabs_of(i, pass, &mut dabs);
            // Few dabs at a time, so a fast diagonal stroke does not read its whole bounding box.
            for some in dabs.chunks(8) {
                let r = self.mixer.run(s, pass, some, self.selection.as_ref(), self.clip);
                if !r.is_empty() {
                    changed = if changed.is_empty() { r } else { changed.union(&r) };
                }
            }
        }
        if !changed.is_empty() {
            self.bounds = if self.bounds.is_empty() { changed } else { self.bounds.union(&changed) };
        }
        changed
    }
}

/// Draw a whole wet stroke on `s` (the brush previews).
pub fn render(s: &mut Surface, brush: &BrushSettings, wet: Wet, pts: &[StrokePoint], clip: Rect) {
    let mixer = Mixer::new(brush, wet, true, false, s.format());
    let mut pass = mixer.pass(1.0);
    let mut dabs = Vec::new();
    pass.dabs.push(pts, &mut dabs, &mut Vec::new());
    pass.dabs.finish(&mut dabs, &mut Vec::new());
    for some in dabs.chunks(8) {
        mixer.run(s, &mut pass, some, None, clip);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use photocraft_color::PixelFormat;

    const YELLOW: [f32; 4] = [0.98, 0.85, 0.1, 1.0];
    const BLUE: [f32; 4] = [0.1, 0.3, 0.75, 1.0];
    const ALL: Rect = Rect::new(0, 0, 200, 60);

    /// Yellow on the left half, blue on the right.
    fn halves() -> Surface {
        let mut s = Surface::new(PixelFormat::RGBA8);
        s.fill_rect(Rect::new(0, 0, 100, 60), &YELLOW);
        s.fill_rect(Rect::new(100, 0, 200, 60), &BLUE);
        s
    }

    fn across() -> Vec<StrokePoint> {
        (0..=20).map(|i| StrokePoint::new(30.0 + 6.0 * f64::from(i), 30.0, 1.0)).collect()
    }

    fn brush() -> BrushSettings {
        BrushSettings { size: 24.0, spacing: 0.06, smoothing: photocraft_paint::Smoothing { enabled: false, ..Default::default() }, ..Default::default() }
    }

    #[test]
    fn blending_yellow_into_blue_goes_through_green() {
        for smear in [false, true] {
            let mut s = halves();
            render(&mut s, &brush(), Wet { load: 0.0, pickup: 0.2, smear }, &across(), ALL);
            let moved = (101..140).any(|x| {
                let c = s.rgba(x, 30);
                c[0] > BLUE[0] + 0.1 || (c[1] > c[0] + 0.1 && c[1] > c[2])
            });
            assert!(moved, "smear={smear}: no yellow was carried into the blue");
            assert!(s.rgba(180, 5)[2] > 0.7, "paint changed away from the stroke");
        }
    }

    #[test]
    fn a_loaded_brush_leaves_its_own_color_and_takes_some_of_the_canvas() {
        let mut s = halves();
        let mut b = brush();
        b.color = [0.85, 0.1, 0.1, 1.0];
        render(&mut s, &b, Wet { load: 0.5, pickup: 0.5, smear: false }, &across(), ALL);
        let c = s.rgba(130, 30);
        assert!(c[0] > 0.2 && c[0] < 0.84, "neither pure red nor pure blue: {c:?}");
    }

    #[test]
    fn a_blender_does_not_paint_on_an_empty_layer() {
        let mut s = Surface::new(PixelFormat::RGBA8);
        render(&mut s, &brush(), Wet { load: 0.0, pickup: 0.5, smear: false }, &across(), ALL);
        assert!(s.rgba(100, 30)[3] < 0.01);
    }
}
