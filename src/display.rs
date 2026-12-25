//! The painting on screen: the document's composite as a pyramid of small textures.
//!
//! Level 0 holds document pixels and each further level is half the size, so a zoomed-out canvas
//! draws from few texels and never shimmers. A change marks the area it touched; only visible,
//! changed tiles are composited again and only their changed pixels are uploaded. That keeps the
//! cost of a brush stroke proportional to the brush and not to the canvas.

use std::sync::Arc;
use std::time::Instant;

use egui::epaint::{Mesh, Vertex};
use egui::{Color32, ColorImage, Painter, Shape, TextureFilter, TextureHandle, TextureOptions, pos2};
use photocraft_doc::Document;
use photocraft_geom::Rect;
use rayon::prelude::*;

use crate::view::Projection;

const TILE: i32 = 256;
/// Texture side: a tile and one pixel of its neighbours on each side, so filtering has no seams.
const SIDE: i32 = TILE + 2;
/// From this zoom on, pixels show as crisp squares.
const PIXEL_ZOOM: f32 = 3.0;

struct Cell {
    /// Premultiplied pixels, empty until the tile is first needed.
    px: Vec<Color32>,
    /// Level pixels that must be composited again.
    stale: Rect,
    /// Level pixels (with the apron) the texture does not have yet.
    upload: Rect,
    tex: Option<TextureHandle>,
}

/// A picture in tiles.
pub(crate) struct Level {
    w: i32,
    h: i32,
    cols: i32,
    cells: Vec<Cell>,
}

impl Level {
    pub(crate) fn new(w: i32, h: i32) -> Self {
        let (cols, rows) = ((w + TILE - 1) / TILE, (h + TILE - 1) / TILE);
        let bounds = Rect::new(0, 0, w, h);
        let cells = (0..cols * rows)
            .map(|i| Cell { px: Vec::new(), stale: tile_rect(i % cols, i / cols).intersect(&bounds), upload: Rect::EMPTY, tex: None })
            .collect();
        Self { w, h, cols, cells }
    }

    fn bounds(&self) -> Rect {
        Rect::new(0, 0, self.w, self.h)
    }

    /// The indices of the tiles that `r` touches.
    fn touching(&self, r: Rect) -> Vec<usize> {
        let r = r.intersect(&self.bounds());
        if r.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for ty in r.y0 / TILE..=(r.y1 - 1) / TILE {
            for tx in r.x0 / TILE..=(r.x1 - 1) / TILE {
                out.push((ty * self.cols + tx) as usize);
            }
        }
        out
    }

    fn rect_of(&self, i: usize) -> Rect {
        tile_rect(i as i32 % self.cols, i as i32 / self.cols).intersect(&self.bounds())
    }

    /// Store `px`, the new pixels of `r`, and note what the textures now lack.
    pub(crate) fn write(&mut self, r: Rect, px: &[Color32]) {
        let w = r.width() as usize;
        for i in self.touching(r) {
            let tile = self.rect_of(i);
            let part = tile.intersect(&r);
            let cell = &mut self.cells[i];
            if cell.px.is_empty() {
                cell.px = vec![Color32::TRANSPARENT; (TILE * TILE) as usize];
            }
            for y in part.y0..part.y1 {
                let from = (y - r.y0) as usize * w + (part.x0 - r.x0) as usize;
                let to = ((y - tile.y0) * TILE + part.x0 - tile.x0) as usize;
                let n = part.width() as usize;
                cell.px[to..to + n].copy_from_slice(&px[from..from + n]);
            }
        }
        for i in self.touching(r.inflate(1)) {
            let part = self.rect_of(i).inflate(1).intersect(&r);
            let cell = &mut self.cells[i];
            cell.upload = join(cell.upload, part);
        }
    }

    /// Pixels of row `y` from `x0` on, as many as `out` holds, transparent where nothing is stored.
    pub(crate) fn read_row(&self, x0: i32, y: i32, out: &mut [Color32]) {
        out.fill(Color32::TRANSPARENT);
        let r = Rect::new(x0, y, x0 + out.len() as i32, y + 1).intersect(&self.bounds());
        let mut x = r.x0;
        while x < r.x1 {
            let (tx, ty) = (x / TILE, y / TILE);
            let end = ((tx + 1) * TILE).min(r.x1);
            let cell = &self.cells[(ty * self.cols + tx) as usize];
            if !cell.px.is_empty() {
                let from = ((y - ty * TILE) * TILE + x - tx * TILE) as usize;
                let n = (end - x) as usize;
                out[(x - x0) as usize..][..n].copy_from_slice(&cell.px[from..from + n]);
            }
            x = end;
        }
    }

    /// The pixels of `r`, transparent where nothing is stored.
    pub(crate) fn read(&self, r: Rect) -> Vec<Color32> {
        let w = r.width() as usize;
        let mut out = vec![Color32::TRANSPARENT; w * r.height() as usize];
        for i in self.touching(r) {
            let tile = self.rect_of(i);
            let part = tile.intersect(&r);
            let cell = &self.cells[i];
            if cell.px.is_empty() {
                continue;
            }
            for y in part.y0..part.y1 {
                let from = ((y - tile.y0) * TILE + part.x0 - tile.x0) as usize;
                let to = (y - r.y0) as usize * w + (part.x0 - r.x0) as usize;
                let n = part.width() as usize;
                out[to..to + n].copy_from_slice(&cell.px[from..from + n]);
            }
        }
        out
    }
}

fn tile_rect(tx: i32, ty: i32) -> Rect {
    Rect::new(tx * TILE, ty * TILE, (tx + 1) * TILE, (ty + 1) * TILE)
}

fn join(a: Rect, b: Rect) -> Rect {
    match (a.is_empty(), b.is_empty()) {
        (true, _) => b,
        (_, true) => a,
        _ => a.union(&b),
    }
}

pub struct Display {
    levels: Vec<Level>,
    crisp: bool,
    /// Milliseconds the last frame spent compositing, for the diagnostics.
    pub last_ms: f32,
}

impl Display {
    pub fn new(size: [u32; 2]) -> Self {
        let (mut w, mut h) = (size[0].max(1) as i32, size[1].max(1) as i32);
        let mut levels = vec![Level::new(w, h)];
        while (w > TILE || h > TILE) && levels.len() < 8 {
            (w, h) = ((w + 1) / 2, (h + 1) / 2);
            levels.push(Level::new(w, h));
        }
        Self { levels, crisp: false, last_ms: 0.0 }
    }

    pub fn size(&self) -> [u32; 2] {
        [self.levels[0].w as u32, self.levels[0].h as u32]
    }

    /// `area` of the document changed (everything, if `None`).
    pub fn invalidate(&mut self, area: Option<Rect>) {
        for (l, level) in self.levels.iter_mut().enumerate() {
            let k = 1 << l;
            let r = match area {
                Some(r) => Rect::new(r.x0.div_euclid(k), r.y0.div_euclid(k), (r.x1 + k - 1).div_euclid(k), (r.y1 + k - 1).div_euclid(k)),
                None => level.bounds(),
            };
            for i in level.touching(r) {
                let part = level.rect_of(i).intersect(&r);
                let cell = &mut level.cells[i];
                cell.stale = join(cell.stale, part);
            }
        }
    }

    fn level_for(&self, zoom: f32) -> usize {
        ((1.0 / zoom.max(1e-6)).log2().floor().max(0.0) as usize).min(self.levels.len() - 1)
    }

    /// Bring level `l` up to date over `r`, with `render` giving the painting's pixels.
    fn refresh(&mut self, render: &mut dyn FnMut(Rect) -> Vec<Color32>, l: usize, r: Rect) {
        let todo: Vec<(usize, Rect)> =
            self.levels[l].touching(r).into_iter().map(|i| (i, self.levels[l].cells[i].stale)).filter(|(_, s)| !s.is_empty()).collect();
        if todo.is_empty() {
            return;
        }
        // One render over a stroke that crosses tiles is cheaper than one per tile, unless the
        // stale parts are far apart.
        let whole = todo.iter().fold(Rect::EMPTY, |a, (_, s)| join(a, *s));
        let area = |r: &Rect| u64::from(r.width()) * u64::from(r.height());
        let sum: u64 = todo.iter().map(|(_, s)| area(s)).sum();
        let parts = if area(&whole) <= sum + sum / 2 { vec![whole] } else { todo.iter().map(|(_, s)| *s).collect() };
        for part in parts {
            let px = if l == 0 {
                render(part)
            } else {
                let k = Rect::new(part.x0 * 2, part.y0 * 2, part.x1 * 2, part.y1 * 2).intersect(&self.levels[l - 1].bounds());
                self.refresh(render, l - 1, k);
                halve(&self.levels[l - 1].read(k), k, part)
            };
            self.levels[l].write(part, &px);
        }
        for (i, _) in todo {
            self.levels[l].cells[i].stale = Rect::EMPTY;
        }
    }

    /// Bring what `proj` shows of `area` up to date at once: the pixels under a brush must not lag.
    pub fn urgent(&mut self, proj: &Projection, clip: egui::Rect, area: Rect, mut render: impl FnMut(Rect) -> Vec<Color32>) {
        let l = self.level_for(proj.view.zoom);
        let s = 1 << l;
        let r = Rect::new(area.x0.div_euclid(s), area.y0.div_euclid(s), (area.x1 + s - 1).div_euclid(s), (area.y1 + s - 1).div_euclid(s));
        self.refresh(&mut render, l, r.intersect(&self.seen(proj, clip, l)));
    }

    /// The pixels of level `l` that `clip` shows.
    fn seen(&self, proj: &Projection, clip: egui::Rect, l: usize) -> Rect {
        let k = f64::from(1 << l);
        let v = proj.visible(clip);
        let c = |x: f64| x.clamp(-1e8, 1e8) as i32;
        Rect::new(c((v[0] / k).floor()), c((v[1] / k).floor()), c((v[2] / k).ceil()), c((v[3] / k).ceil()))
    }

    /// Tiles (level and pixels) that claim to be up to date but do not show `doc`: always none, or a
    /// change was missed.
    pub fn wrong(&self, doc: &Document) -> Vec<(usize, Rect)> {
        let mut fresh = Self::new(self.size());
        let close = |a: &Color32, b: &Color32| a.to_array().iter().zip(b.to_array()).all(|(a, b)| a.abs_diff(b) <= 4);
        let mut out = Vec::new();
        for (l, level) in self.levels.iter().enumerate() {
            for (i, c) in level.cells.iter().enumerate() {
                let r = level.rect_of(i);
                if !c.px.is_empty() && c.stale.is_empty() {
                    fresh.refresh(&mut |r| composite(doc, r), l, r);
                    if !level.read(r).iter().zip(&fresh.levels[l].read(r)).all(|(a, b)| close(a, b)) {
                        out.push((l, r));
                    }
                }
            }
        }
        out
    }

    /// Draw the visible part of `doc`. Tiles are brought up to date from the middle out; past
    /// `budget_ms` the rest waits (they keep showing what they had) and this returns `true` to ask
    /// for another frame.
    pub fn paint(&mut self, painter: &Painter, doc: &Document, proj: &Projection, budget_ms: f32) -> bool {
        let start = Instant::now();
        let l = self.level_for(proj.view.zoom);
        let crisp = proj.view.zoom >= PIXEL_ZOOM;
        if crisp != self.crisp {
            self.crisp = crisp;
            for c in &mut self.levels[0].cells {
                c.tex = None;
            }
        }
        let seen = self.seen(proj, painter.clip_rect(), l);
        let mut order = self.levels[l].touching(seen);
        let mid = [(seen.x0 + seen.x1) / 2, (seen.y0 + seen.y1) / 2];
        order.sort_by_key(|&i| {
            let r = self.levels[l].rect_of(i);
            let (dx, dy) = (i64::from((r.x0 + r.x1) / 2 - mid[0]), i64::from((r.y0 + r.y1) / 2 - mid[1]));
            dx * dx + dy * dy
        });
        let mut late = false;
        for &i in &order {
            if !self.levels[l].cells[i].stale.is_empty() {
                if start.elapsed().as_secs_f32() * 1000.0 > budget_ms {
                    late = true;
                    continue;
                }
                let r = self.levels[l].rect_of(i);
                self.refresh(&mut |r| composite(doc, r), l, r);
            }
        }
        for &i in &order {
            self.draw(painter, proj, l, i);
        }
        self.last_ms = start.elapsed().as_secs_f32() * 1000.0;
        late
    }

    fn draw(&mut self, painter: &Painter, proj: &Projection, l: usize, i: usize) {
        let full = self.levels[0].bounds();
        let level = &mut self.levels[l];
        let tile = level.rect_of(i);
        if level.cells[i].px.is_empty() {
            return;
        }
        let options = TextureOptions {
            magnification: if l == 0 && self.crisp { TextureFilter::Nearest } else { TextureFilter::Linear },
            minification: TextureFilter::Linear,
            ..TextureOptions::LINEAR
        };
        let apron = Rect::new(tile.x0 - 1, tile.y0 - 1, tile.x0 - 1 + SIDE, tile.y0 - 1 + SIDE);
        if level.cells[i].tex.is_none() {
            let img = ColorImage::new([SIDE as usize; 2], level.read(apron));
            level.cells[i].tex = Some(painter.ctx().load_texture("canvas", img, options));
        } else if !level.cells[i].upload.is_empty() {
            let part = level.cells[i].upload.intersect(&apron);
            let img = ColorImage::new([part.width() as usize, part.height() as usize], level.read(part));
            if let Some(tex) = &mut level.cells[i].tex {
                tex.set_partial([(part.x0 - apron.x0) as usize, (part.y0 - apron.y0) as usize], img, options);
            }
        }
        level.cells[i].upload = Rect::EMPTY;
        let Some(tex) = &level.cells[i].tex else { return };
        let k = f64::from(1 << l);
        let corners = [[tile.x0, tile.y0], [tile.x1, tile.y0], [tile.x1, tile.y1], [tile.x0, tile.y1]].map(|[x, y]| {
            let p = proj.to_screen([(f64::from(x) * k).min(f64::from(full.x1)), (f64::from(y) * k).min(f64::from(full.y1))]);
            let uv = pos2((x - apron.x0) as f32 / SIDE as f32, (y - apron.y0) as f32 / SIDE as f32);
            (p, uv)
        });
        painter.add(quad(tex.id(), corners, Color32::WHITE));
    }
}

/// A textured quad from its corners, in order around it.
pub fn quad(tex: egui::TextureId, corners: [(egui::Pos2, egui::Pos2); 4], tint: Color32) -> Shape {
    let mut mesh = Mesh::with_texture(tex);
    mesh.vertices = corners.iter().map(|&(pos, uv)| Vertex { pos, uv, color: tint }).collect();
    mesh.indices = vec![0, 1, 2, 0, 2, 3];
    Shape::Mesh(Arc::new(mesh))
}

/// The pixels of `doc` in `r`.
pub fn composite(doc: &Document, r: Rect) -> Vec<Color32> {
    premultiply(&photocraft_compose::render(doc, r).px)
}

/// Straight float RGBA as premultiplied bytes.
pub fn premultiply(px: &[[f32; 4]]) -> Vec<Color32> {
    let one = |p: &[f32; 4]| {
        let a = p[3].clamp(0.0, 1.0);
        let c = |v: f32| (v.clamp(0.0, 1.0) * a * 255.0 + 0.5) as u8;
        Color32::from_rgba_premultiplied(c(p[0]), c(p[1]), c(p[2]), (a * 255.0 + 0.5) as u8)
    };
    if px.len() > 1 << 15 { px.par_iter().with_min_len(1 << 13).map(one).collect() } else { px.iter().map(one).collect() }
}

/// `to` (a rect one level up) as the average of `src`, the pixels of `from`.
fn halve(src: &[Color32], from: Rect, to: Rect) -> Vec<Color32> {
    let w = from.width() as usize;
    let mut out = Vec::with_capacity(to.width() as usize * to.height() as usize);
    for y in to.y0..to.y1 {
        let y0 = (y * 2 - from.y0) as usize;
        let y1 = (y0 + 1).min(from.height() as usize - 1);
        for x in to.x0..to.x1 {
            let x0 = (x * 2 - from.x0) as usize;
            let x1 = (x0 + 1).min(w - 1);
            let p = [src[y0 * w + x0], src[y0 * w + x1], src[y1 * w + x0], src[y1 * w + x1]].map(|c| c.to_array());
            let c = |i: usize| ((u32::from(p[0][i]) + u32::from(p[1][i]) + u32::from(p[2][i]) + u32::from(p[3][i]) + 2) / 4) as u8;
            out.push(Color32::from_rgba_premultiplied(c(0), c(1), c(2), c(3)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use photocraft_color::{ColorMode, SampleType};
    use photocraft_doc::{Layer, LayerContent, Size};
    use photocraft_raster::Surface;

    fn doc(w: u32, h: u32) -> Document {
        let mut d = Document::new("t", Size::new(w, h), ColorMode::Rgb, SampleType::U8);
        let mut s = Surface::new(d.pixel_format());
        s.fill_rect(Rect::new(0, 0, w as i32, h as i32), &[1.0, 0.0, 0.0, 1.0]);
        d.layers.push(Layer::new("a", LayerContent::Raster(s)));
        d
    }

    fn paint_blue(d: &mut Document, r: Rect) {
        for l in d.layers.iter_mut() {
            l.surface_mut().unwrap().fill_rect(r, &[0.0, 0.0, 1.0, 1.0]);
        }
    }

    #[test]
    fn a_change_reaches_every_level_and_nothing_else() {
        let mut d = doc(700, 530);
        let mut v = Display::new([700, 530]);
        for l in 0..v.levels.len() {
            let all = v.levels[l].bounds();
            v.refresh(&mut |r| composite(&d, r), l, all);
        }
        let hit = Rect::new(250, 250, 262, 262);
        paint_blue(&mut d, hit);
        v.invalidate(Some(hit));
        for l in (0..v.levels.len()).rev() {
            let all = v.levels[l].bounds();
            v.refresh(&mut |r| composite(&d, r), l, all);
            assert!(v.levels[l].cells.iter().all(|c| c.stale.is_empty()));
            let k = 1 << l;
            let at = |x: i32, y: i32| v.levels[l].read(Rect::new(x, y, x + 1, y + 1))[0];
            assert_eq!(at(20 / k, 20 / k), Color32::RED);
            assert_ne!(at(255 / k, 255 / k), Color32::RED, "level {l} missed the change");
        }
    }

    #[test]
    fn neighbours_get_the_shared_edge() {
        let d = doc(600, 300);
        let mut v = Display::new([600, 300]);
        v.refresh(&mut |r| composite(&d, r), 0, Rect::new(0, 0, 600, 300));
        for c in &mut v.levels[0].cells {
            c.upload = Rect::EMPTY;
        }
        v.levels[0].write(Rect::new(250, 10, 256, 20), &[Color32::BLUE; 60]);
        assert_eq!(v.levels[0].cells[1].upload, Rect::new(255, 10, 256, 20));
    }
}
