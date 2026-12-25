//! The canvas: what the pen does on it and how the painting and its overlays are drawn.

use std::sync::Arc;

use egui::{Color32, Context, CursorIcon, PointerButton, Pos2, Rect as ScreenRect, Sense, Shape, Stroke as Line, TextureHandle, TextureOptions, Ui, pos2, vec2};
use photocraft_doc::{Document, LayerId};
use photocraft_geom::Rect;
use photocraft_paint::StrokePoint;
use serde_json::json;

use crate::app::{App, Ev, Tool, What};
use crate::display::{composite, premultiply, quad};
use crate::flat::Flat;
use crate::paper;
use crate::perspective::{Part, Perspective, Rail};
use crate::settings::{Mirror, ShapeKind, bytes};
use crate::stroke::Stroke;
use crate::tablet::{Pen, Touch};
use crate::ui::theme;
use crate::view::Projection;

/// What the pointer is in the middle of.
pub enum Drag {
    None,
    Stroke(Box<Stroke>),
    Pan,
    Turn,
    Zoom { from: Pos2, zoom: f32 },
    Pick { before: [f32; 3] },
    Lasso(Vec<[f64; 2]>),
    Select { from: [f64; 2], to: [f64; 2] },
    Line { from: [f64; 2], to: [f64; 2] },
    Shape { from: [f64; 2], to: [f64; 2] },
    Transform { grip: Grip, from: [f64; 2], start: Placement },
    Crop { grip: Grip, from: [f64; 2], start: [f64; 4] },
    Perspective { part: Part, from: [f64; 2], start: Box<Perspective> },
}

/// Which part of a box is held: a side or corner (-1, 0 or 1 each way), the inside, or outside.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    Edge(i8, i8),
    Inside,
    Outside,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub center: [f64; 2],
    pub scale: [f64; 2],
    pub angle: f64,
}

/// A layer (or the selected part of it) being moved, scaled and turned.
pub struct Transform {
    /// Document pixels whose picture changes when the transform starts or stops.
    pub area: Rect,
    /// The painting without the moving pixels.
    pub base: Arc<Document>,
    layer: LayerId,
    src: Rect,
    picture: TextureHandle,
    opacity: f32,
    pub now: Placement,
}

impl Transform {
    fn corners_at(src: Rect, p: Placement) -> [[f64; 2]; 4] {
        let (w, h) = (f64::from(src.width()) / 2.0, f64::from(src.height()) / 2.0);
        let (sin, cos) = p.angle.sin_cos();
        [[-w, -h], [w, -h], [w, h], [-w, h]].map(|[x, y]| {
            let (x, y) = (x * p.scale[0], y * p.scale[1]);
            [p.center[0] + x * cos - y * sin, p.center[1] + x * sin + y * cos]
        })
    }

    fn corners(&self) -> [[f64; 2]; 4] {
        Self::corners_at(self.src, self.now)
    }

    /// Move the held part of the box to follow the pointer from `from` to `to`.
    fn drag(src: Rect, start: Placement, grip: Grip, from: [f64; 2], to: [f64; 2], shift: bool) -> Placement {
        let mut p = start;
        let d = [to[0] - from[0], to[1] - from[1]];
        match grip {
            Grip::Inside => {
                let d = if shift { if d[0].abs() > d[1].abs() { [d[0], 0.0] } else { [0.0, d[1]] } } else { d };
                p.center = [start.center[0] + d[0], start.center[1] + d[1]];
            }
            Grip::Outside => {
                let a = |q: [f64; 2]| (q[1] - start.center[1]).atan2(q[0] - start.center[0]);
                p.angle = start.angle + a(to) - a(from);
                if shift {
                    let step = std::f64::consts::PI / 12.0;
                    p.angle = (p.angle / step).round() * step;
                }
            }
            Grip::Edge(ix, iy) => {
                let (sin, cos) = start.angle.sin_cos();
                let local = [d[0] * cos + d[1] * sin, -d[0] * sin + d[1] * cos];
                let size = [f64::from(src.width()), f64::from(src.height())];
                let old = [size[0] * start.scale[0], size[1] * start.scale[1]];
                let mut new = [old[0] + local[0] * f64::from(ix), old[1] + local[1] * f64::from(iy)];
                if ix != 0 && iy != 0 && !shift {
                    // Corners keep the proportions; Shift frees them.
                    let k = [new[0] / old[0], new[1] / old[1]];
                    let k = if k[0].abs() > k[1].abs() { k[0] } else { k[1] };
                    new = [old[0] * k, old[1] * k];
                }
                for n in &mut new {
                    if n.abs() < 1.0 {
                        *n = 1.0f64.copysign(*n);
                    }
                }
                p.scale = [new[0] / size[0], new[1] / size[1]];
                // The opposite side stays where it is.
                let shift = [(new[0] - old[0]) / 2.0 * f64::from(ix), (new[1] - old[1]) / 2.0 * f64::from(iy)];
                p.center = [start.center[0] + shift[0] * cos - shift[1] * sin, start.center[1] + shift[0] * sin + shift[1] * cos];
            }
        }
        p
    }

    fn moved(&self) -> bool {
        let c = [f64::from(self.src.x0 + self.src.x1) / 2.0, f64::from(self.src.y0 + self.src.y1) / 2.0];
        self.now != Placement { center: c, scale: [1.0, 1.0], angle: 0.0 }
    }

    pub fn flip(&mut self, axis: usize) {
        self.now.scale[axis] *= -1.0;
    }
}

/// The new edges of the canvas while the crop tool is up. They may lie outside the old ones.
#[derive(Clone, Copy, Debug)]
pub struct Crop {
    pub rect: [f64; 4],
}

impl Crop {
    pub fn new(rect: [f64; 4]) -> Self {
        Self { rect }
    }

    fn drag(start: [f64; 4], grip: Grip, d: [f64; 2]) -> [f64; 4] {
        let mut r = start;
        match grip {
            Grip::Inside => r = [r[0] + d[0], r[1] + d[1], r[2] + d[0], r[3] + d[1]],
            Grip::Edge(ix, iy) => {
                match ix {
                    -1 => r[0] = (r[0] + d[0]).min(r[2] - 1.0),
                    1 => r[2] = (r[2] + d[0]).max(r[0] + 1.0),
                    _ => {}
                }
                match iy {
                    -1 => r[1] = (r[1] + d[1]).min(r[3] - 1.0),
                    1 => r[3] = (r[3] + d[1]).max(r[1] + 1.0),
                    _ => {}
                }
            }
            Grip::Outside => {}
        }
        r
    }
}

/// The handles of a box given its corners in document pixels, and the part of it at `at`.
fn grip_at(proj: &Projection, corners: [[f64; 2]; 4], at: Pos2) -> Grip {
    const REACH: f32 = 11.0;
    for (p, ix, iy) in handles(corners) {
        if proj.to_screen(p).distance(at) < REACH {
            return Grip::Edge(ix, iy);
        }
    }
    let c = corners.map(|c| proj.to_screen(c));
    let side = |a: Pos2, b: Pos2| (b.x - a.x) * (at.y - a.y) - (b.y - a.y) * (at.x - a.x);
    let s = [side(c[0], c[1]), side(c[1], c[2]), side(c[2], c[3]), side(c[3], c[0])];
    if s.iter().all(|v| *v >= 0.0) || s.iter().all(|v| *v <= 0.0) { Grip::Inside } else { Grip::Outside }
}

fn handles(c: [[f64; 2]; 4]) -> [([f64; 2], i8, i8); 8] {
    let mid = |a: [f64; 2], b: [f64; 2]| [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
    [
        (c[0], -1, -1),
        (c[1], 1, -1),
        (c[2], 1, 1),
        (c[3], -1, 1),
        (mid(c[0], c[1]), 0, -1),
        (mid(c[1], c[2]), 1, 0),
        (mid(c[2], c[3]), 0, 1),
        (mid(c[3], c[0]), -1, 0),
    ]
}

/// The outline of a selection as line segments in document pixels.
pub struct Outline {
    key: u64,
    lines: Vec<[[f32; 2]; 2]>,
}

impl Outline {
    fn of(s: &photocraft_raster::Surface, size: [u32; 2]) -> Self {
        // Large documents are outlined on a coarser grid; the selection itself stays exact.
        let k = size[0].max(size[1]).div_ceil(1600).max(1) as i32;
        let (w, h) = (size[0].div_ceil(k as u32) as usize, size[1].div_ceil(k as u32) as usize);
        let blank = vec![false; w + 2];
        let row = |y: usize| {
            let mut v = vec![0.0; w];
            s.sample_row_strided((y as i32 * k + k / 2).min(size[1] as i32 - 1), k / 2, k, 0, &mut v);
            let mut r = blank.clone();
            for (o, v) in r[1..=w].iter_mut().zip(&v) {
                *o = *v >= 0.5;
            }
            r
        };
        let mut lines = Vec::new();
        let at = |v: usize| (v as i32 * k) as f32;
        let mut above = blank.clone();
        // Upright edges still growing downwards, by column.
        let mut upright: Vec<Option<usize>> = vec![None; w + 1];
        for y in 0..=h {
            let here = if y < h { row(y) } else { blank.clone() };
            let mut start = None;
            for x in 0..=w + 1 {
                let edge = x <= w + 1 && x > 0 && x <= w && here[x] != above[x];
                match (edge, start) {
                    (true, None) => start = Some(x),
                    (false, Some(s)) => {
                        lines.push([[at(s - 1), at(y)], [at(x - 1), at(y)]]);
                        start = None;
                    }
                    _ => {}
                }
            }
            for x in 0..=w {
                let edge = here[x] != here[x + 1];
                match (edge, upright[x]) {
                    (true, None) => upright[x] = Some(y),
                    (false, Some(s)) => {
                        lines.push([[at(x), at(s)], [at(x), at(y)]]);
                        upright[x] = None;
                    }
                    _ => {}
                }
            }
            above = here;
        }
        Self { key: s.generation(), lines }
    }
}

/// The straight stroke from `a` to `b`, dense enough for every brush.
fn along(a: [f64; 2], b: [f64; 2], time: f64) -> Vec<StrokePoint> {
    let n = ((b[0] - a[0]).hypot(b[1] - a[1]) / 6.0).ceil().clamp(1.0, 4000.0) as usize;
    (0..=n)
        .map(|i| {
            let t = i as f64 / n as f64;
            StrokePoint { time: time + t * 200.0, ..StrokePoint::new(a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, 1.0) }
        })
        .collect()
}

/// The corners of a shape drawn from `a` to `b`, closed.
fn shape_points(kind: ShapeKind, a: [f64; 2], b: [f64; 2]) -> Vec<[f64; 2]> {
    let c = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
    let r = [(b[0] - a[0]).abs() / 2.0, (b[1] - a[1]).abs() / 2.0];
    let on = |t: f64, k: f64| [c[0] + r[0] * k * t.cos(), c[1] + r[1] * k * t.sin()];
    let up = -std::f64::consts::FRAC_PI_2;
    let mut p: Vec<[f64; 2]> = match kind {
        ShapeKind::Rectangle => vec![a, [b[0], a[1]], b, [a[0], b[1]]],
        ShapeKind::Ellipse => (0..96).map(|i| on(f64::from(i) / 96.0 * std::f64::consts::TAU, 1.0)).collect(),
        ShapeKind::Triangle => vec![[c[0], a[1].min(b[1])], [a[0].max(b[0]), a[1].max(b[1])], [a[0].min(b[0]), a[1].max(b[1])]],
        ShapeKind::Star => (0..10).map(|i| on(up + f64::from(i) * std::f64::consts::PI / 5.0, if i % 2 == 0 { 1.0 } else { 0.42 })).collect(),
    };
    p.push(p[0]);
    p
}

/// `to` moved so that the line from `from` runs at a multiple of 15°.
fn snapped(from: [f64; 2], to: [f64; 2]) -> [f64; 2] {
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    let step = std::f64::consts::PI / 12.0;
    let a = (dy.atan2(dx) / step).round() * step;
    let l = dx.hypot(dy);
    [from[0] + l * a.cos(), from[1] + l * a.sin()]
}

fn squared(from: [f64; 2], to: [f64; 2]) -> [f64; 2] {
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    let s = dx.abs().max(dy.abs());
    [from[0] + s.copysign(dx), from[1] + s.copysign(dy)]
}

fn join(a: Rect, b: Rect) -> Rect {
    if a.is_empty() { b } else if b.is_empty() { a } else { a.union(&b) }
}

impl App {
    /// A pointer event as a point of a stroke on whatever `proj` shows.
    pub fn stroke_point(&mut self, proj: &Projection, ev: &Ev) -> StrokePoint {
        let d = proj.to_doc(ev.pos);
        let time = ev.time * 1000.0;
        match ev.pen {
            Some(p) => {
                // Tilt and rotation are the pen's on the tablet; on a turned canvas they turn too.
                let (sin, cos) = proj.view.angle.sin_cos();
                let x = if proj.view.flip { -p.tilt[0] } else { p.tilt[0] };
                let y = p.tilt[1];
                let turn = proj.view.angle.to_degrees();
                let rotation = if proj.view.flip { -p.rotation - turn } else { p.rotation - turn };
                StrokePoint {
                    x: d[0],
                    y: d[1],
                    pressure: p.pressure,
                    pressure_present: true,
                    tilt_x: x * cos + y * sin,
                    tilt_y: -x * sin + y * cos,
                    rotation: rotation.rem_euclid(360.0),
                    rotation_present: Some(p.has_rotation),
                    wheel: p.wheel.unwrap_or(1.0),
                    time,
                }
            }
            None if self.set.pen.mouse_pressure => {
                let (at, then, was) = self.ui.mouse.unwrap_or((ev.pos, ev.time, 0.35));
                let speed = ev.pos.distance(at) / ((ev.time - then).max(1e-3) as f32);
                let goal = (1.05 - speed / 2600.0).clamp(0.15, 1.0);
                let p = was + (goal - was) * 0.18;
                self.ui.mouse = Some((ev.pos, ev.time, p));
                StrokePoint { time, ..StrokePoint::new(d[0], d[1], p) }
            }
            None => StrokePoint { time, ..StrokePoint::without_pressure(d[0], d[1]) },
        }
    }

    fn begin_stroke(&mut self, tool: Tool, first: StrokePoint) -> Rect {
        self.rail = None;
        let how = self.how(tool, self.view.zoom);
        let brush = self.brushes[tool.brush_slot()].clone();
        match Stroke::begin(&mut self.engine, &brush, how, first) {
            Ok((s, r)) => {
                self.flat = self.engine.active().and_then(|l| Flat::new(self.engine.doc(), l));
                self.lib.used(&brush.id);
                self.drag = Drag::Stroke(Box::new(s));
                r
            }
            Err(e) => {
                self.say(e);
                Rect::EMPTY
            }
        }
    }

    fn end_stroke(&mut self) -> Rect {
        let Drag::Stroke(s) = std::mem::replace(&mut self.drag, Drag::None) else { return Rect::EMPTY };
        self.flat = None;
        let last = s.last();
        self.last_end = Some([last.x, last.y]);
        let rest = s.commit(&mut self.engine);
        // The strokes on screen are the ones committed; nothing needs drawing again.
        self.display_is_current();
        self.painted();
        rest
    }

    /// Draw a whole stroke at once (lines and shape outlines).
    fn whole_stroke(&mut self, pts: &[StrokePoint]) {
        let Some(first) = pts.first() else { return };
        let mut r = self.begin_stroke(Tool::Brush, *first);
        if let Drag::Stroke(s) = &mut self.drag {
            for some in pts[1..].chunks(64) {
                r = join(r, s.push(some));
            }
            r = join(r, self.end_stroke());
            self.display.invalidate(Some(r));
        }
    }

    fn selection_mode(ctx: &Context) -> &'static str {
        ctx.input(|i| if i.modifiers.shift { "add" } else if i.modifiers.command { "subtract" } else { "replace" })
    }

    /// The pointer went down on the canvas with `tool`.
    fn start_drag(&mut self, ctx: &Context, proj: &Projection, tool: Tool, ev: &Ev) -> Rect {
        let d = proj.to_doc(ev.pos);
        self.mark_used();
        match tool {
            Tool::Brush | Tool::Eraser | Tool::Smudge => {
                self.ui.mouse = None;
                let p = self.stroke_point(proj, ev);
                let rail = self.ruler().and_then(|r| Rail::new(r, d, proj.scale()));
                if ctx.input(|i| i.modifiers.shift) && let Some(from) = self.last_end {
                    let line: Vec<_> = along(from, d, p.time).into_iter().map(|q| StrokePoint { pressure: p.pressure, pressure_present: p.pressure_present, ..q }).collect();
                    let mut r = self.begin_stroke(tool, line[0]);
                    if let Drag::Stroke(s) = &mut self.drag {
                        r = join(r, s.push(&line[1..]));
                    }
                    self.rail = rail;
                    return r;
                }
                let r = self.begin_stroke(tool, p);
                self.rail = rail;
                return r;
            }
            Tool::Pan => self.drag = Drag::Pan,
            Tool::Turn => self.drag = Drag::Turn,
            Tool::Zoom => self.drag = Drag::Zoom { from: ev.pos, zoom: self.view.zoom },
            Tool::Pick => {
                self.drag = Drag::Pick { before: self.set.foreground };
                self.pick_at(d);
            }
            Tool::Fill => {
                let [r, g, b] = bytes(self.set.foreground);
                let done = self.engine.paintable().map(|_| {
                    self.engine.run(
                        "paint.bucket",
                        json!({
                            "x": d[0].floor(), "y": d[1].floor(), "color": format!("#{r:02x}{g:02x}{b:02x}"),
                            "tolerance": self.set.fill_tolerance.round(), "contiguous": self.set.fill_touching,
                            "sampleAllLayers": self.set.fill_all_layers,
                            "target": if self.engine.on_mask { "mask" } else { "pixels" },
                        }),
                    )
                });
                match done {
                    Ok(Some(_)) => self.painted(),
                    Ok(None) => {}
                    Err(e) => self.say(e),
                }
            }
            Tool::Wand => {
                let p = json!({
                    "x": d[0].floor(), "y": d[1].floor(), "tolerance": self.set.fill_tolerance.round(), "contiguous": self.set.fill_touching,
                    "sampleAllLayers": self.set.fill_all_layers, "mode": Self::selection_mode(ctx),
                });
                self.engine.run("select.magicWand", p);
            }
            Tool::Lasso => self.drag = Drag::Lasso(vec![d]),
            Tool::SelectRect => self.drag = Drag::Select { from: d, to: d },
            Tool::Line => self.drag = Drag::Line { from: d, to: d },
            Tool::Shape => self.drag = Drag::Shape { from: d, to: d },
            Tool::Transform => {
                if let Some(t) = &self.transform {
                    self.drag = Drag::Transform { grip: grip_at(proj, t.corners(), ev.pos), from: d, start: t.now };
                }
            }
            Tool::Crop => {
                if let Some(c) = &self.crop {
                    let [x0, y0, x1, y1] = c.rect;
                    let grip = grip_at(proj, [[x0, y0], [x1, y0], [x1, y1], [x0, y1]], ev.pos);
                    self.drag = Drag::Crop { grip, from: d, start: c.rect };
                }
            }
            Tool::Perspective => {
                if let Some(p) = self.page.perspective
                    && let Some(part) = p.part_at(proj, ev.pos)
                {
                    self.drag = Drag::Perspective { part, from: d, start: Box::new(p) };
                }
            }
        }
        Rect::EMPTY
    }

    fn move_drag(&mut self, ctx: &Context, proj: &Projection, before: Pos2, ev: &Ev) {
        let d = proj.to_doc(ev.pos);
        let shift = ctx.input(|i| i.modifiers.shift);
        match &mut self.drag {
            // Strokes take a whole frame's moves at once, in `drive`.
            Drag::None | Drag::Stroke(_) => {}
            Drag::Pan => self.view = proj.panned(ev.pos - before),
            Drag::Turn => {
                let c = self.canvas_area.center();
                let a = |p: Pos2| (p.y - c.y).atan2(p.x - c.x);
                let by = a(ev.pos) - a(before);
                let by = if proj.view.flip { -by } else { by };
                self.view = proj.turned_at(c, self.view.angle + by);
            }
            Drag::Zoom { from, zoom } => {
                let (from, zoom) = (*from, *zoom);
                self.view = proj.zoomed_at(from, zoom * ((ev.pos.x - from.x) / 160.0).exp());
            }
            Drag::Pick { .. } => self.pick_at(d),
            Drag::Lasso(p) => {
                if p.last().is_none_or(|l| (l[0] - d[0]).hypot(l[1] - d[1]) * f64::from(proj.scale()) > 1.5) {
                    p.push(d);
                }
            }
            Drag::Select { from, to } | Drag::Shape { from, to } => *to = if shift { squared(*from, d) } else { d },
            Drag::Line { from, to } => {
                *to = match self.page.perspective.filter(|p| p.ruler) {
                    _ if shift => snapped(*from, d),
                    Some(p) => p.snapped(*from, d),
                    None => d,
                }
            }
            Drag::Perspective { part, from, start } => self.page.perspective = Some(start.dragged(*part, *from, d)),
            Drag::Transform { grip, from, start } => {
                if let Some(t) = &mut self.transform {
                    t.now = Transform::drag(t.src, *start, *grip, *from, d, shift);
                }
            }
            Drag::Crop { grip, from, start } => {
                if let Some(c) = &mut self.crop {
                    c.rect = Crop::drag(*start, *grip, [d[0] - from[0], d[1] - from[1]]);
                }
            }
        }
    }

    fn end_drag(&mut self, ctx: &Context) -> Rect {
        if matches!(self.drag, Drag::Stroke(_)) {
            return self.end_stroke();
        }
        let mode = Self::selection_mode(ctx);
        let time = self.now() * 1000.0;
        match std::mem::replace(&mut self.drag, Drag::None) {
            Drag::Lasso(p) => {
                if p.len() > 2 {
                    self.engine.run("select.lasso", json!({ "points": p, "mode": mode }));
                } else if mode == "replace" && self.engine.has_selection() {
                    self.engine.run("select.deselect", json!({}));
                }
            }
            Drag::Select { from, to } => {
                let (x0, y0) = (from[0].min(to[0]).round(), from[1].min(to[1]).round());
                let (x1, y1) = (from[0].max(to[0]).round(), from[1].max(to[1]).round());
                if x1 - x0 >= 1.0 && y1 - y0 >= 1.0 {
                    self.engine.run("select.rect", json!({ "x": x0, "y": y0, "width": x1 - x0, "height": y1 - y0, "mode": mode }));
                } else if mode == "replace" && self.engine.has_selection() {
                    self.engine.run("select.deselect", json!({}));
                }
            }
            Drag::Line { from, to } => self.whole_stroke(&along(from, to, time)),
            Drag::Shape { from, to } => {
                let p = shape_points(self.set.shape, from, to);
                if self.set.shape_filled {
                    self.fill_polygon(&p);
                } else {
                    let mut pts: Vec<StrokePoint> = Vec::new();
                    for w in p.windows(2) {
                        pts.extend(along(w[0], w[1], time + pts.len() as f64 * 4.0));
                    }
                    self.whole_stroke(&pts);
                }
            }
            _ => {}
        }
        Rect::EMPTY
    }

    fn fill_polygon(&mut self, p: &[[f64; 2]]) {
        let layer = match self.engine.paintable() {
            Ok(l) => l,
            Err(e) => return self.say(e),
        };
        let xs = p.iter().map(|p| p[0]);
        let ys = p.iter().map(|p| p[1]);
        let area = Rect::new(
            xs.clone().fold(f64::MAX, f64::min).floor() as i32,
            ys.clone().fold(f64::MAX, f64::min).floor() as i32,
            xs.fold(f64::MIN, f64::max).ceil() as i32,
            ys.fold(f64::MIN, f64::max).ceil() as i32,
        )
        .intersect(&self.engine.doc().bounds());
        if area.is_empty() {
            return;
        }
        let mut doc = (**self.engine.doc()).clone();
        let sel = doc.selection.as_ref().map(|s| s.read_region(area));
        let on_mask = self.engine.on_mask;
        let c = self.set.foreground;
        let opacity = self.brushes[0].settings.opacity;
        let Some(l) = doc.layer_mut(layer) else { return };
        let lock = l.locks.transparency;
        let Some(s) = (if on_mask { l.mask.as_mut().map(|m| &mut m.surface) } else { l.surface_mut() }) else { return };
        let (fmt, n) = (s.format(), s.channels());
        let alpha = photocraft_paint::retouch::alpha_index(&fmt);
        let mut px = s.read_region(area);
        let w = area.width() as usize;
        let own: Vec<f32> = if n < 3 { vec![0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2], 1.0] } else { vec![c[0], c[1], c[2], 1.0] };
        for (i, k) in coverage(p, area).into_iter().enumerate() {
            let k = k * opacity * sel.as_ref().map_or(1.0, |s| s[i]);
            if k > 0.0 {
                photocraft_paint::retouch::over_native(&fmt, &mut px[i * n..(i + 1) * n], &own[..n.min(own.len())], k, lock && alpha.is_some());
            }
        }
        debug_assert_eq!(px.len(), w * area.height() as usize * n);
        s.write_region_par(area, &px);
        self.engine.commit("Shape", &Arc::new(doc), area);
        self.painted();
    }

    fn pick_at(&mut self, d: [f64; 2]) {
        let c = self.engine.pick(d).or_else(|| {
            let b = self.engine.doc().bounds();
            // Where the painting is clear, the paper is what one sees.
            b.contains(d[0].floor() as i32, d[1].floor() as i32).then(|| crate::settings::floats(self.page.paper.color))
        });
        if let Some(c) = c {
            self.set_foreground(c);
        }
    }

    pub fn start_transform(&mut self) -> bool {
        let Some(ctx) = self.ui.ctx.clone() else { return false };
        let doc = self.engine.doc().clone();
        let Some(layer) = self.engine.active_layer().cloned() else { return false };
        if layer.locks.all || layer.locks.position {
            self.say(format!("“{}” is locked", layer.name));
            return false;
        }
        let mut src = match layer.surface() {
            Some(s) => s.content_bounds(),
            None => doc.bounds(),
        };
        if let Some(s) = &doc.selection {
            src = src.intersect(&s.content_bounds());
        }
        if src.is_empty() {
            self.say("There is nothing to transform here");
            return false;
        }
        // The moving pixels, without the layer's own opacity (drawn by the tint below).
        let mut alone = layer.clone();
        (alone.opacity, alone.visible, alone.clipped) = (1.0, true, false);
        let k = src.width().max(src.height()).div_ceil(4096).max(1);
        let buf = photocraft_compose::render_layer_in(&doc, &alone, src);
        let sel = doc.selection.as_ref().map(|s| s.read_region(src));
        let (w, h) = (src.width() as usize, src.height() as usize);
        let k = k as usize;
        let mut px = Vec::with_capacity((w / k + 1) * (h / k + 1));
        for y in (0..h).step_by(k) {
            for x in (0..w).step_by(k) {
                let mut p = buf.px[y * w + x];
                p[3] *= sel.as_ref().map_or(1.0, |s| s[y * w + x]);
                px.push(p);
            }
        }
        let img = egui::ColorImage::new([w.div_ceil(k), h.div_ceil(k)], premultiply(&px));
        let mut base = (*doc).clone();
        if let Some(l) = base.layer_mut(layer.id) {
            match (sel, l.surface_mut()) {
                (Some(sel), Some(s)) => {
                    let n = s.channels();
                    if let Some(a) = photocraft_paint::retouch::alpha_index(&s.format()) {
                        let mut px = s.read_region(src);
                        for (p, k) in px.chunks_exact_mut(n).zip(&sel) {
                            p[a] *= 1.0 - k;
                        }
                        s.write_region_par(src, &px);
                    }
                }
                _ => l.visible = false,
            }
        }
        self.display.invalidate(Some(src));
        self.transform = Some(Transform {
            area: src,
            base: Arc::new(base),
            layer: layer.id,
            src,
            picture: ctx.load_texture("transform", img, TextureOptions::LINEAR),
            opacity: layer.opacity,
            now: Placement { center: [f64::from(src.x0 + src.x1) / 2.0, f64::from(src.y0 + src.y1) / 2.0], scale: [1.0, 1.0], angle: 0.0 },
        });
        true
    }

    pub fn apply_transform(&mut self) {
        let Some(t) = self.transform.take() else { return };
        self.display.invalidate(Some(t.area));
        if t.moved() {
            let r = t.src;
            self.engine.run("edit.transform", json!({ "layer": t.layer.0, "rect": [r.x0, r.y0, r.x1, r.y1], "quad": t.corners() }));
            self.painted();
        }
    }

    /// Feed this frame's pointer events to the canvas. Returns what the brush changed.
    fn drive(&mut self, ctx: &Context, ui: &Ui, rect: ScreenRect) -> Rect {
        let events = self.events.clone();
        self.ui.pad_events = Some(events.clone());
        let mut changed = Rect::EMPTY;
        let layer = ui.layer_id();
        let over = |p: Pos2| rect.contains(p) && ctx.layer_id_at(p).is_none_or(|l| l == layer);
        let touch = self.is_touch(ctx);
        if touch {
            match self.set.pen.touch {
                Touch::Ignore => return changed,
                Touch::Navigate if self.palm() => return changed,
                _ => {}
            }
            if let Some(m) = ctx.input(|i| i.multi_touch()) {
                // A second finger turns a stroke that has just begun into a gesture.
                if let Drag::Stroke(s) = std::mem::replace(&mut self.drag, Drag::None) {
                    self.display.invalidate(Some(s.bounds()));
                }
                let p = self.projection(ctx);
                self.view = p.panned(m.translation_delta);
                let p = self.projection(ctx);
                self.view = p.zoomed_at(m.center_pos, self.view.zoom * m.zoom_delta);
                let p = self.projection(ctx);
                let by = if self.view.flip { -m.rotation_delta } else { m.rotation_delta };
                self.view = p.turned_at(m.center_pos, self.view.angle + by);
                self.ui.last_pos = None;
                return changed;
            }
        }
        // All moves of a stroke go in together: one composite for a frame, however fast the pen.
        let mut batch: Vec<StrokePoint> = Vec::new();
        for ev in &events {
            let proj = self.projection(ctx);
            match ev.what {
                What::Move => {
                    if matches!(self.drag, Drag::Stroke(_)) {
                        batch.push(self.stroke_point(&proj, ev));
                    } else {
                        let before = self.ui.last_pos.unwrap_or(ev.pos);
                        self.move_drag(ctx, &proj, before, ev);
                    }
                }
                What::Down(b) => {
                    if !over(ev.pos) || self.radial.is_some() || self.ui.sketchbook {
                        self.ui.last_pos = Some(ev.pos);
                        continue;
                    }
                    ctx.memory_mut(|m| {
                        if let Some(id) = m.focused() {
                            m.surrender_focus(id);
                        }
                    });
                    if !matches!(self.drag, Drag::None) {
                        continue;
                    }
                    if b == PointerButton::Primary {
                        let tool = if touch && self.set.pen.touch == Touch::Navigate { Tool::Pan } else { self.effective_tool(ev.pen) };
                        changed = join(changed, self.start_drag(ctx, &proj, tool, ev));
                        self.ui.drag_button = Some(b);
                    } else {
                        self.button(ctx, b, true);
                        if let Some(t) = self.button_tool() {
                            changed = join(changed, self.start_drag(ctx, &proj, t, ev));
                            self.ui.drag_button = Some(b);
                        }
                    }
                }
                What::Up(b) => {
                    if b != PointerButton::Primary {
                        self.button(ctx, b, false);
                    }
                    if Some(b) == self.ui.drag_button && !matches!(self.drag, Drag::None) {
                        if let Drag::Stroke(s) = &mut self.drag {
                            let mut rest = std::mem::take(&mut batch);
                            if let Some(r) = &mut self.rail {
                                rest = r.follow(rest);
                                rest.extend(r.finish());
                            }
                            if !rest.is_empty() {
                                changed = join(changed, s.push(&rest));
                            }
                        }
                        changed = join(changed, self.end_drag(ctx));
                    }
                }
            }
            self.ui.last_pos = Some(ev.pos);
        }
        let now = self.now() * 1000.0;
        if let Drag::Stroke(s) = &mut self.drag {
            if let Some(r) = &mut self.rail {
                batch = r.follow(batch);
                if batch.is_empty() {
                    r.wait(now);
                }
            }
            let r = if batch.is_empty() { s.wait(now) } else { s.push(&batch) };
            changed = join(changed, r);
            if s.wants_time() {
                ctx.request_repaint();
            }
        }
        changed
    }

    fn wheel(&mut self, ctx: &Context, over: bool) {
        if !over || !matches!(self.drag, Drag::None | Drag::Pan) {
            return;
        }
        let Some(at) = self.pointer else { return };
        let events = ctx.input(|i| i.events.clone());
        for e in &events {
            match e {
                egui::Event::MouseWheel { unit, delta, modifiers, .. } => {
                    if *unit == egui::MouseWheelUnit::Point && !modifiers.command {
                        // A touchpad: two fingers move the canvas, a pinch zooms it.
                        self.view = self.projection(ctx).panned(*delta);
                    } else if modifiers.shift {
                        self.resize_brush(delta.y + delta.x > 0.0);
                    } else {
                        let steps = if *unit == egui::MouseWheelUnit::Point { delta.y / 50.0 } else { delta.y };
                        let from = self.zoom_goal.map_or(self.view.zoom, |g| g.0);
                        let zoom = (from * 1.18f32.powf(steps)).clamp(crate::view::MIN_ZOOM, crate::view::MAX_ZOOM);
                        self.zoom_goal = Some((zoom, at));
                        ctx.request_repaint();
                    }
                }
                egui::Event::Zoom(f) => self.view = self.projection(ctx).zoomed_at(at, self.view.zoom * f),
                egui::Event::Rotate(a) => {
                    let a = if self.view.flip { -a } else { *a };
                    self.view = self.projection(ctx).turned_at(at, self.view.angle + a);
                }
                _ => {}
            }
        }
    }

    /// The canvas, filling `ui`.
    pub fn canvas(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let rect = ui.max_rect();
        self.canvas_area = rect;
        if self.ui.fit_pending && rect.width() > 50.0 {
            self.ui.fit_pending = false;
            self.fit(&ctx);
        }
        ui.allocate_rect(rect, Sense::click_and_drag());
        let over = self.pointer.is_some_and(|p| rect.contains(p) && ctx.layer_id_at(p).is_none_or(|l| l == ui.layer_id()));
        self.wheel(&ctx, over);
        let changed = self.drive(&ctx, ui, rect);
        if !changed.is_empty() {
            self.display.invalidate(Some(changed));
        }

        let proj = self.projection(&ctx);
        let painter = ui.painter_at(rect);
        let [r, g, b] = self.set.workspace;
        painter.rect_filled(rect, 0.0, Color32::from_rgb(r, g, b));
        let size = self.engine.size();
        let corners = [[0.0, 0.0], [f64::from(size[0]), 0.0], [f64::from(size[0]), f64::from(size[1])], [0.0, f64::from(size[1])]];
        let sheet = corners.map(|c| proj.to_screen(c));
        for (grow, a) in [(5.0, 14), (3.0, 22), (1.0, 40)] {
            painter.add(Shape::closed_line(sheet.to_vec(), Line::new(grow * 2.0, Color32::from_black_alpha(a))));
        }
        painter.add(Shape::convex_polygon(sheet.to_vec(), self.page.paper.color32(), Line::NONE));

        let doc = match (&self.drag, &self.transform) {
            (Drag::Stroke(s), _) => s.doc(),
            (_, Some(t)) => &t.base,
            _ => self.engine.doc(),
        }
        .clone();
        let began = std::time::Instant::now();
        if matches!(self.drag, Drag::Stroke(_)) && !changed.is_empty() {
            let flat = &mut self.flat;
            self.display.urgent(&proj, rect, changed, |r| match flat {
                Some(f) => f.render(&doc, r),
                None => composite(&doc, r),
            });
        }
        // Nothing is waiting on this frame unless a pen is down, so take the time to finish more of it.
        let budget = if matches!(self.drag, Drag::None) { 32.0 } else { 10.0 };
        let late = self.display.paint(&painter, &doc, &proj, budget);
        self.display.last_ms = began.elapsed().as_secs_f32() * 1000.0;
        // The stroke edits its document in place, which it can only do while nobody else holds it.
        drop(doc);
        if late {
            ctx.request_repaint();
        }
        if let Some(t) = &self.transform {
            let uv = [pos2(0.0, 0.0), pos2(1.0, 0.0), pos2(1.0, 1.0), pos2(0.0, 1.0)];
            let c = t.corners().map(|c| proj.to_screen(c));
            let tint = Color32::WHITE.gamma_multiply(t.opacity);
            painter.add(quad(t.picture.id(), [(c[0], uv[0]), (c[1], uv[1]), (c[2], uv[2]), (c[3], uv[3])], tint));
        }
        self.grain(&ctx, &painter, sheet, size);
        self.perspective(&painter, &proj, over);
        self.overlays(&ctx, &painter, &proj);
        self.cursor(&ctx, &painter, &proj, over);
    }

    /// The paper's grain over the paint. Far zoomed out it would only shimmer, so it fades.
    fn grain(&mut self, ctx: &Context, painter: &egui::Painter, sheet: [Pos2; 4], size: [u32; 2]) {
        let p = self.page.paper;
        let strength = p.grain * ((self.view.zoom - 0.3) / 0.5).clamp(0.0, 1.0);
        if p.texture == paper::Texture::Smooth || strength <= 0.004 {
            return;
        }
        if self.ui.grain.as_ref().is_none_or(|(t, _)| *t != p.texture) {
            let options = TextureOptions { wrap_mode: egui::TextureWrapMode::Repeat, ..TextureOptions::LINEAR };
            self.ui.grain = p.texture.overlay().map(|i| (p.texture, ctx.load_texture("paper", i, options)));
        }
        if let Some((_, tex)) = &self.ui.grain {
            let (u, v) = (size[0] as f32 / paper::SIDE as f32, size[1] as f32 / paper::SIDE as f32);
            let uv = [pos2(0.0, 0.0), pos2(u, 0.0), pos2(u, v), pos2(0.0, v)];
            let s = (strength * 255.0) as u8;
            painter.add(quad(tex.id(), [(sheet[0], uv[0]), (sheet[1], uv[1]), (sheet[2], uv[2]), (sheet[3], uv[3])], Color32::from_rgba_premultiplied(s, s, s, s)));
        }
    }

    fn perspective(&self, painter: &egui::Painter, proj: &Projection, over: bool) {
        let Some(p) = &self.page.perspective else { return };
        let size = self.engine.size();
        if p.grid {
            p.draw_grid(painter, proj, size);
        }
        if self.tool == Tool::Perspective {
            let held = match &self.drag {
                Drag::Perspective { part, .. } => Some(*part),
                _ => self.pointer.filter(|_| over).and_then(|at| p.part_at(proj, at)),
            };
            return p.draw_setup(painter, proj, size, held);
        }
        if !p.ruler {
            return;
        }
        match (&self.drag, &self.rail) {
            (Drag::Stroke(_), Some(r)) => p.draw_rail(painter, proj, r),
            (Drag::None, _) => {
                let tool = self.effective_tool(self.feed.now());
                if let Some(at) = self.pointer.filter(|_| over && self.radial.is_none() && tool.paints() && tool != Tool::Shape) {
                    p.draw_choices(painter, proj, at, self.brushes[tool.brush_slot()].settings.size / 2.0 * proj.scale());
                }
            }
            _ => {}
        }
    }

    fn overlays(&mut self, ctx: &Context, painter: &egui::Painter, proj: &Projection) {
        let line = |pts: Vec<Pos2>, closed: bool| {
            let make = |w: f32, c: Color32| if closed { Shape::closed_line(pts.clone(), Line::new(w, c)) } else { Shape::line(pts.clone(), Line::new(w, c)) };
            painter.add(make(2.6, Color32::from_black_alpha(110)));
            painter.add(make(1.2, Color32::from_white_alpha(230)));
        };
        if self.mirror_on {
            self.axes(painter, proj);
        }
        self.ants(ctx, painter, proj);
        match &self.drag {
            Drag::Lasso(p) => line(p.iter().map(|p| proj.to_screen(*p)).collect(), true),
            Drag::Select { from, to } => line(shape_points(ShapeKind::Rectangle, *from, *to).into_iter().map(|p| proj.to_screen(p)).collect(), true),
            Drag::Shape { from, to } => line(shape_points(self.set.shape, *from, *to).into_iter().map(|p| proj.to_screen(p)).collect(), true),
            Drag::Line { from, to } => line(vec![proj.to_screen(*from), proj.to_screen(*to)], false),
            Drag::Stroke(s) => {
                if let Some((a, b)) = s.string() {
                    let (a, b) = (proj.to_screen(a), proj.to_screen(b));
                    if a.distance(b) > 6.0 {
                        painter.line_segment([a, b], Line::new(1.0, theme::ACCENT.gamma_multiply(0.8)));
                    }
                }
            }
            _ => {}
        }
        let grips = |c: [[f64; 2]; 4]| {
            line(c.iter().map(|c| proj.to_screen(*c)).collect(), true);
            for (p, _, _) in handles(c) {
                let p = proj.to_screen(p);
                painter.circle(p, 4.5, Color32::WHITE, Line::new(1.2, Color32::from_black_alpha(160)));
            }
        };
        if let Some(t) = &self.transform {
            grips(t.corners());
        }
        if let Some(c) = &self.crop {
            let [x0, y0, x1, y1] = c.rect;
            let corners = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
            // Everything outside the new canvas is dimmed: four long quads around it.
            let far = f64::from(self.engine.size()[0].max(self.engine.size()[1])) * 4.0 + 10_000.0;
            let out = [[x0 - far, y0 - far], [x1 + far, y0 - far], [x1 + far, y1 + far], [x0 - far, y1 + far]];
            for i in 0..4 {
                let j = (i + 1) % 4;
                let q = [out[i], out[j], corners[j], corners[i]].map(|p| proj.to_screen(p)).to_vec();
                painter.add(Shape::convex_polygon(q, Color32::from_black_alpha(130), Line::NONE));
            }
            for i in 1..3 {
                let t = f64::from(i) / 3.0;
                let (x, y) = (x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
                let thin = Line::new(1.0, Color32::from_white_alpha(70));
                painter.line_segment([proj.to_screen([x, y0]), proj.to_screen([x, y1])], thin);
                painter.line_segment([proj.to_screen([x0, y]), proj.to_screen([x1, y])], thin);
            }
            grips(corners);
        }
    }

    fn axes(&self, painter: &egui::Painter, proj: &Projection) {
        let [w, h] = self.engine.size().map(f64::from);
        let (cx, cy) = (w / 2.0, h / 2.0);
        let s = Line::new(1.0, theme::ACCENT.gamma_multiply(0.7));
        let seg = |a: [f64; 2], b: [f64; 2]| {
            painter.line_segment([proj.to_screen(a), proj.to_screen(b)], s);
        };
        let m = self.set.mirror;
        if matches!(m, Mirror::Vertical | Mirror::Dual) {
            seg([cx, 0.0], [cx, h]);
        }
        if matches!(m, Mirror::Horizontal | Mirror::Dual) {
            seg([0.0, cy], [w, cy]);
        }
        if m.has_axes() {
            let n = self.set.mirror_axes.clamp(3, if m == Mirror::Mandala { 10 } else { 12 });
            for i in 0..n {
                let a = f64::from(i) / f64::from(n) * std::f64::consts::TAU - std::f64::consts::FRAC_PI_2;
                let r = cx.min(cy);
                seg([cx, cy], [cx + r * a.cos(), cy + r * a.sin()]);
            }
        }
    }

    /// The marching outline of the selection.
    fn ants(&mut self, ctx: &Context, painter: &egui::Painter, proj: &Projection) {
        let size = self.engine.size();
        let Some(sel) = &self.engine.doc().selection else {
            self.ui.outline = None;
            return;
        };
        if self.ui.outline.as_ref().is_none_or(|o| o.key != sel.generation()) {
            self.ui.outline = Some(Outline::of(sel, size));
        }
        let Some(o) = &self.ui.outline else { return };
        let phase = (self.now() * 12.0) as f32 % 8.0;
        let clip = painter.clip_rect().expand(8.0);
        let dashes = o.lines.len() < 6000;
        for l in &o.lines {
            let [a, b] = l.map(|p| proj.to_screen([f64::from(p[0]), f64::from(p[1])]));
            if !clip.intersects(ScreenRect::from_two_pos(a, b)) {
                continue;
            }
            painter.line_segment([a, b], Line::new(1.2, Color32::from_white_alpha(220)));
            if !dashes {
                continue;
            }
            let len = a.distance(b);
            let dir = if len > 0.0 { (b - a) / len } else { continue };
            // Dashes follow the screen, so the pieces of a curve join up.
            let start = (a.x + a.y + phase).rem_euclid(8.0);
            let along = dir.x + dir.y;
            if along.abs() < 0.2 {
                painter.line_segment([a, b], Line::new(1.2, Color32::from_black_alpha(120)));
                continue;
            }
            let mut t = -start / along.abs();
            let end = len.min(6000.0);
            while t < end {
                let (s, e) = (t.max(0.0), (t + 4.0 / along.abs()).min(end));
                if e > s {
                    painter.line_segment([a + dir * s, a + dir * e], Line::new(1.2, Color32::from_black_alpha(230)));
                }
                t += 8.0 / along.abs();
            }
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(110));
    }

    fn cursor(&mut self, ctx: &Context, painter: &egui::Painter, proj: &Projection, over: bool) {
        let busy = !matches!(self.drag, Drag::None);
        let Some(at) = self.pointer.filter(|_| over || busy) else { return };
        if self.radial.is_some() {
            return;
        }
        let tool = match &self.drag {
            Drag::Pan => Tool::Pan,
            Drag::Turn => Tool::Turn,
            Drag::Zoom { .. } => Tool::Zoom,
            Drag::Pick { .. } => Tool::Pick,
            _ => self.effective_tool(self.feed.now()),
        };
        let ring = |r: f32| {
            painter.circle_stroke(at, r + 0.8, Line::new(1.0, Color32::from_black_alpha(120)));
            painter.circle_stroke(at, r, Line::new(1.0, Color32::from_white_alpha(200)));
        };
        match tool {
            Tool::Brush | Tool::Eraser | Tool::Smudge | Tool::Line | Tool::Shape => {
                ctx.set_cursor_icon(CursorIcon::None);
                let s = &self.brushes[tool.brush_slot()].settings;
                let r = s.size / 2.0 * proj.scale();
                if s.roundness < 0.95 && r > 4.0 {
                    let a = proj.view.angle - s.angle.to_radians();
                    let pts: Vec<Pos2> = (0..40)
                        .map(|i| {
                            let t = i as f32 / 40.0 * std::f32::consts::TAU;
                            let v = vec2(t.cos() * r, t.sin() * r * s.roundness);
                            let v = egui::emath::Rot2::from_angle(a) * v;
                            at + if proj.view.flip { vec2(-v.x, v.y) } else { v }
                        })
                        .collect();
                    painter.add(Shape::closed_line(pts.clone(), Line::new(2.4, Color32::from_black_alpha(80))));
                    painter.add(Shape::closed_line(pts, Line::new(1.0, Color32::from_white_alpha(200))));
                } else {
                    ring(r.max(1.5));
                }
                if !(5.0..=260.0).contains(&r) {
                    // Too small to find or too large to aim with: mark the middle.
                    for (d, c) in [(1.0, Color32::from_black_alpha(140)), (0.0, Color32::from_white_alpha(230))] {
                        let o = vec2(d, d) * 0.7;
                        painter.line_segment([at + vec2(-9.0, 0.0) + o, at + vec2(-5.0, 0.0) + o], Line::new(1.0, c));
                        painter.line_segment([at + vec2(5.0, 0.0) + o, at + vec2(9.0, 0.0) + o], Line::new(1.0, c));
                        painter.line_segment([at + vec2(0.0, -9.0) + o, at + vec2(0.0, -5.0) + o], Line::new(1.0, c));
                        painter.line_segment([at + vec2(0.0, 5.0) + o, at + vec2(0.0, 9.0) + o], Line::new(1.0, c));
                    }
                }
            }
            Tool::Pick => {
                ctx.set_cursor_icon(CursorIcon::Crosshair);
                if let Drag::Pick { before } = &self.drag {
                    // The new color over the old one, around the point it came from.
                    for (c, from) in [(self.set.foreground, std::f32::consts::PI), (*before, 0.0)] {
                        let [r, g, b] = bytes(c);
                        let arc: Vec<Pos2> = (0..=24).map(|i| at + egui::Vec2::angled(from + i as f32 / 24.0 * std::f32::consts::PI) * 34.0).collect();
                        painter.add(Shape::line(arc, Line::new(13.0, Color32::from_rgb(r, g, b))));
                    }
                    painter.circle_stroke(at, 41.0, Line::new(1.5, Color32::from_black_alpha(150)));
                    painter.circle_stroke(at, 27.0, Line::new(1.5, Color32::from_black_alpha(150)));
                }
            }
            Tool::Pan => ctx.set_cursor_icon(if busy { CursorIcon::Grabbing } else { CursorIcon::Grab }),
            Tool::Turn => ctx.set_cursor_icon(CursorIcon::Alias),
            Tool::Zoom => ctx.set_cursor_icon(CursorIcon::ZoomIn),
            Tool::Transform | Tool::Crop => {
                let corners = match (&self.transform, &self.crop) {
                    (Some(t), _) => t.corners(),
                    (_, Some(c)) => [[c.rect[0], c.rect[1]], [c.rect[2], c.rect[1]], [c.rect[2], c.rect[3]], [c.rect[0], c.rect[3]]],
                    _ => return,
                };
                ctx.set_cursor_icon(match grip_at(proj, corners, at) {
                    Grip::Inside => CursorIcon::Move,
                    Grip::Edge(..) => CursorIcon::Crosshair,
                    Grip::Outside if self.transform.is_some() => CursorIcon::Alias,
                    Grip::Outside => CursorIcon::Default,
                });
            }
            Tool::Perspective => {
                let held = self.page.perspective.is_some_and(|p| p.part_at(proj, at).is_some());
                ctx.set_cursor_icon(if busy { CursorIcon::Grabbing } else if held { CursorIcon::Grab } else { CursorIcon::Default });
            }
            Tool::Fill | Tool::Wand | Tool::Lasso | Tool::SelectRect => ctx.set_cursor_icon(CursorIcon::Crosshair),
        }
    }
}

/// How much of each pixel of `area` lies inside the closed polygon `p`, row by row.
fn coverage(p: &[[f64; 2]], area: Rect) -> Vec<f32> {
    const ROWS: usize = 4;
    let (w, h) = (area.width() as usize, area.height() as usize);
    let mut out = vec![0.0f32; w * h];
    for (y, row) in out.chunks_exact_mut(w).enumerate() {
        for s in 0..ROWS {
            let at = f64::from(area.y0) + y as f64 + (s as f64 + 0.5) / ROWS as f64;
            let mut xs: Vec<f64> = p
                .windows(2)
                .filter(|e| (e[0][1] <= at) != (e[1][1] <= at))
                .map(|e| e[0][0] + (at - e[0][1]) / (e[1][1] - e[0][1]) * (e[1][0] - e[0][0]) - f64::from(area.x0))
                .collect();
            xs.sort_by(f64::total_cmp);
            for span in xs.chunks_exact(2) {
                let (a, b) = (span[0].clamp(0.0, w as f64), span[1].clamp(0.0, w as f64));
                let first = a as usize;
                for (x, v) in row.iter_mut().enumerate().take((b.ceil() as usize).min(w)).skip(first) {
                    let part = (b.min(x as f64 + 1.0) - a.max(x as f64)).max(0.0);
                    *v += part as f32 / ROWS as f32;
                }
            }
        }
    }
    out
}

/// The pen's readings at the pointer, for drawing with pressure outside the canvas.
pub fn pressure_of(p: Option<Pen>) -> f32 {
    p.map_or(1.0, |p| p.pressure)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: Rect = Rect::new(100, 100, 300, 200);
    const START: Placement = Placement { center: [200.0, 150.0], scale: [1.0, 1.0], angle: 0.0 };

    #[test]
    fn scaling_a_corner_keeps_the_opposite_one_in_place() {
        for angle in [0.0, 0.6] {
            let start = Placement { angle, ..START };
            let before = Transform::corners_at(SRC, start);
            let to = [before[2][0] + 50.0, before[2][1] + 40.0];
            for free in [false, true] {
                let p = Transform::drag(SRC, start, Grip::Edge(1, 1), before[2], to, free);
                let after = Transform::corners_at(SRC, p);
                assert!((after[0][0] - before[0][0]).abs() < 1e-6 && (after[0][1] - before[0][1]).abs() < 1e-6);
                if free {
                    assert!((after[2][0] - to[0]).abs() < 1e-6 && (after[2][1] - to[1]).abs() < 1e-6);
                } else {
                    assert!((p.scale[0] - p.scale[1]).abs() < 1e-9);
                }
            }
        }
    }

    #[test]
    fn polygon_coverage_adds_up_to_its_area() {
        let r = shape_points(ShapeKind::Rectangle, [10.5, 10.25], [20.0, 30.0]);
        let sum: f32 = coverage(&r, Rect::new(0, 0, 40, 40)).iter().sum();
        assert!((sum - 9.5 * 19.75).abs() < 1.0, "{sum}");
        let c = shape_points(ShapeKind::Ellipse, [0.0, 0.0], [100.0, 100.0]);
        let sum: f32 = coverage(&c, Rect::new(0, 0, 100, 100)).iter().sum();
        assert!((sum - std::f32::consts::PI * 2500.0).abs() < 30.0, "{sum}");
    }

    #[test]
    fn a_selection_is_outlined_along_its_edges() {
        let mut s = photocraft_raster::Surface::new(photocraft_color::PixelFormat::GRAY8);
        s.fill_rect(Rect::new(10, 20, 30, 50), &[1.0]);
        let mut l = Outline::of(&s, [100, 80]).lines;
        l.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert_eq!(l, [[[10.0, 20.0], [10.0, 50.0]], [[10.0, 20.0], [30.0, 20.0]], [[10.0, 50.0], [30.0, 50.0]], [[30.0, 20.0], [30.0, 50.0]]]);
        // Up to the very edge of the canvas.
        s.fill_rect(Rect::new(0, 0, 100, 80), &[1.0]);
        assert_eq!(Outline::of(&s, [100, 80]).lines.len(), 4);
    }

    #[test]
    fn lines_snap_to_even_angles() {
        let p = snapped([0.0, 0.0], [100.0, 4.0]);
        assert!(p[1].abs() < 1e-9 && p[0] > 99.0);
    }
}
