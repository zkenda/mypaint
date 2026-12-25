//! Perspective: vanishing points taken from lines laid over the drawing, the grid they give, and
//! the ruler that keeps strokes on them.
//!
//! Every perspective has three directions: two that lie flat, and one that stands up. Those that
//! have a vanishing point get it from two guide lines each, so a point far off the page is set by
//! what can be seen on it. The others run level and upright.
//!
//! Points are written `[x, y, w]`: the place `x / w, y / w`, or with `w = 0` the direction `x, y`.
//! Parallel lines then meet like all others, only infinitely far away.

use egui::{Color32, Painter, Pos2, Shape, Stroke as Line, Vec2, vec2};
use photocraft_paint::StrokePoint;
use serde::{Deserialize, Serialize};

use crate::view::Projection;

type Point = [f64; 3];
type Segment = [[f64; 2]; 2];
/// `x' = a x + c y + e, y' = b x + d y + f`
pub type Affine = [f64; 6];

pub const COLORS: [Color32; 3] = [Color32::from_rgb(226, 78, 62), Color32::from_rgb(46, 158, 92), Color32::from_rgb(64, 118, 232)];
/// The two directions that span each surface: the floor and two walls.
const SURFACES: [[usize; 2]; 3] = [[0, 1], [0, 2], [1, 2]];
/// Lines that meet further away than this many pixels are parallel to any eye.
const FAR: f64 = 1e8;
/// Grid lines to each side of the grid's middle. The horizon is reached long before.
const LINES: i32 = 400;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Perspective {
    /// How many of the directions have a vanishing point, 1 to 3.
    pub points: u8,
    /// Two lines that run to each vanishing point, in document pixels.
    pub guides: [[Segment; 2]; 3],
    /// Where the second and third direction run while they have no vanishing point.
    pub parallel: [[f64; 2]; 2],
    /// A corner of the grid.
    pub origin: [f64; 2],
    /// The longest side of the grid's tile at `origin`, in document pixels.
    pub tile: f32,
    /// Where there is a grid: floor, first wall, second wall.
    pub surfaces: [bool; 3],
    pub grid: bool,
    pub ruler: bool,
}

/// Something to hold while setting the perspective up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    End { axis: usize, guide: usize, end: usize },
    Guide { axis: usize, guide: usize },
    Vanishing(usize),
    Origin,
}

/// One line of the grid on the page.
#[derive(Clone, Copy, Debug)]
pub struct Ruled {
    /// The direction it runs in.
    pub axis: usize,
    pub ends: Segment,
    /// 0..=1, less where lines crowd together.
    pub strength: f32,
}

fn cross(a: Point, b: Point) -> Point {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn place(p: [f64; 2]) -> Point {
    [p[0], p[1], 1.0]
}

/// A line scaled so that [`off`] gives distances; `None` if it is nowhere near.
fn unit(l: Point) -> Option<Point> {
    let n = l[0].hypot(l[1]);
    (n > 0.0 && n * FAR * 10.0 > l[2].abs()).then(|| l.map(|v| v / n))
}

/// How far `p` is from the line `l`, with a sign for the side.
fn off(l: Point, p: [f64; 2]) -> f64 {
    l[0] * p[0] + l[1] * p[1] + l[2]
}

fn between(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
}

/// The point of the line from `from` along `d` that is nearest to `to`.
fn onto(from: [f64; 2], d: [f64; 2], to: [f64; 2]) -> [f64; 2] {
    let t = (to[0] - from[0]) * d[0] + (to[1] - from[1]) * d[1];
    [from[0] + d[0] * t, from[1] + d[1] * t]
}

/// A line around `middle` that runs to `goal`.
fn aimed(middle: [f64; 2], goal: [f64; 2], half: f64) -> Option<Segment> {
    let (x, y) = (goal[0] - middle[0], goal[1] - middle[1]);
    let n = x.hypot(y);
    let (x, y) = (x / n * half, y / n * half);
    (n > 1.0).then_some([[middle[0] - x, middle[1] - y], [middle[0] + x, middle[1] + y]])
}

/// The part of the line `l` on the page, and on the side of `edge` where [`off`] is positive.
fn clip(l: Point, size: [u32; 2], edge: Option<Point>) -> Option<Segment> {
    let [w, h] = size.map(f64::from);
    let p = [-l[0] * l[2], -l[1] * l[2]];
    let d = [-l[1], l[0]];
    let (mut lo, mut hi) = (f64::NEG_INFINITY, f64::INFINITY);
    let mut keep = |along: f64, at: f64| {
        if along.abs() < 1e-12 {
            if at < 0.0 {
                lo = f64::INFINITY;
            }
        } else if along > 0.0 {
            lo = lo.max(-at / along);
        } else {
            hi = hi.min(-at / along);
        }
    };
    keep(d[0], p[0]);
    keep(-d[0], w - p[0]);
    keep(d[1], p[1]);
    keep(-d[1], h - p[1]);
    if let Some(e) = edge {
        keep(e[0] * d[0] + e[1] * d[1], off(e, p));
    }
    (lo < hi).then(|| [lo, hi].map(|t| [p[0] + d[0] * t, p[1] + d[1] * t]))
}

impl Default for Perspective {
    fn default() -> Self {
        Self::new(2, [2560, 1600])
    }
}

impl Perspective {
    /// A plain view of a room, to be fitted to the drawing.
    pub fn new(points: u8, size: [u32; 2]) -> Self {
        let [w, h] = size.map(f64::from);
        let eye = 0.36;
        let (goals, first) = match points {
            1 => ([[0.5, eye], [1.4, eye], [0.5, 4.0]], [[0.2, 0.8], [0.8, 0.8]]),
            _ => ([[-0.45, eye], [1.4, eye], [0.5, 4.0]], [[0.3, 0.2], [0.3, 0.75]]),
        };
        let middles = [first, [[0.7, 0.2], [0.7, 0.75]], [[0.1, 0.5], [0.9, 0.5]]];
        let on = |p: [f64; 2]| [p[0] * w, p[1] * h];
        let guides = std::array::from_fn(|a| middles[a].map(|m| aimed(on(m), on(goals[a]), 0.13 * w).unwrap_or([on(m); 2])));
        Self {
            points,
            guides,
            parallel: [[1.0, 0.0], [0.0, 1.0]],
            // Right below the vanishing point a wall would be seen from its edge.
            origin: on([if points == 1 { 0.35 } else { 0.5 }, 0.72]),
            tile: (w.max(h) / 14.0).round() as f32,
            surfaces: [true, false, false],
            grid: false,
            ruler: false,
        }
    }

    /// The same with another number of vanishing points. Lines already fitted to a drawing stay.
    pub fn with_points(&self, points: u8, size: [u32; 2]) -> Self {
        let (was, fresh) = (Self::new(self.points, size), Self::new(points, size));
        if self.guides == was.guides { Self { points, guides: fresh.guides, origin: fresh.origin, ..*self } } else { Self { points, ..*self } }
    }

    fn count(&self) -> usize {
        usize::from(self.points.clamp(1, 3))
    }

    /// Where the lines of direction `axis` meet; `None` while its guides lie on one line.
    fn vanishing(&self, axis: usize) -> Option<Point> {
        if axis >= self.count() {
            let [x, y] = self.parallel[axis - 1];
            return Some([x, y, 0.0]);
        }
        let [a, b] = self.guides[axis].map(|[p, q]| unit(cross(place(p), place(q))));
        // `w` is the sine of the angle between the two; `x, y` is `w` times as far as they meet,
        // or for parallel lines how far they are apart.
        let [x, y, w] = cross(a?, b?);
        let n = x.hypot(y);
        if w.abs() > 1e-7 && w.abs() * FAR > n {
            Some([x / w, y / w, 1.0])
        } else {
            (n > 0.5).then(|| [x / n, y / n, 0.0])
        }
    }

    /// The vanishing point of `axis`, if it has one that is a place.
    pub fn point(&self, axis: usize) -> Option<[f64; 2]> {
        self.vanishing(axis).filter(|v| axis < self.count() && v[2] != 0.0).map(|[x, y, _]| [x, y])
    }

    /// Which way lines of `axis` run at `p`.
    pub fn direction(&self, axis: usize, p: [f64; 2]) -> Option<[f64; 2]> {
        let v = self.vanishing(axis)?;
        let d = [v[0] - v[2] * p[0], v[1] - v[2] * p[1]];
        let n = d[0].hypot(d[1]);
        (n > 1e-6).then(|| [d[0] / n, d[1] / n])
    }

    /// The direction at `from` closest to the way to `to`, and how far off (as a sine) it and the
    /// next best one are.
    fn closest(&self, from: [f64; 2], to: [f64; 2]) -> Option<(usize, [f64; 2], [f64; 2])> {
        let by = [to[0] - from[0], to[1] - from[1]];
        let n = by[0].hypot(by[1]);
        let mut all: Vec<_> = (0..3).filter_map(|a| self.direction(a, from).map(|d| (a, d, (by[0] * d[1] - by[1] * d[0]).abs() / n))).collect();
        all.sort_by(|a, b| a.2.total_cmp(&b.2));
        let (axis, d, best) = *all.first()?;
        (n > 0.0).then(|| (axis, d, [best, all.get(1).map_or(1.0, |o| o.2)]))
    }

    /// `to` moved so that the line from `from` runs in the closest direction.
    pub fn snapped(&self, from: [f64; 2], to: [f64; 2]) -> [f64; 2] {
        self.closest(from, to).map_or(to, |(_, d, _)| onto(from, d, to))
    }

    /// The horizon, where it crosses the page.
    pub fn horizon(&self, size: [u32; 2]) -> Option<Segment> {
        clip(unit(cross(self.vanishing(0)?, self.vanishing(1)?))?, size, None)
    }

    /// How far to go along each direction for one tile.
    fn steps(&self, v: &[Point; 3], size: [u32; 2]) -> Option<[f64; 3]> {
        let dot = |a: [f64; 2], b: [f64; 2]| a[0] * b[0] + a[1] * b[1];
        let sub = |a: [f64; 2], b: [f64; 2]| [a[0] - b[0], a[1] - b[1]];
        let places: Vec<[f64; 2]> = v.iter().filter(|v| v[2] != 0.0).map(|v| [v[0], v[1]]).collect();
        let middle = size.map(|s| f64::from(s) / 2.0);
        // Three directions at right angles tell where the eye is: opposite `eye` on the page, at a
        // distance of which `depth` is the square. That makes the tiles square.
        let (eye, depth) = match places[..] {
            [] => (middle, 1.0),
            [a] => (a, dot(size.map(f64::from), size.map(f64::from))),
            [a, b] => {
                let ab = sub(b, a);
                let n = ab[0].hypot(ab[1]).max(1e-9);
                let foot = onto(a, [ab[0] / n, ab[1] / n], middle);
                let depth = -dot(sub(a, foot), sub(b, foot));
                if depth > n * n * 0.02 { (foot, depth) } else { (between(a, b), n * n / 4.0) }
            }
            [a, b, c, ..] => {
                // Where the heights of the triangle meet.
                let (p, q) = (sub(b, c), sub(a, c));
                let (pa, qb) = (dot(p, sub(a, c)), dot(q, sub(b, c)));
                let det = p[0] * q[1] - p[1] * q[0];
                let eye = [c[0] + (pa * q[1] - qb * p[1]) / det, c[1] + (qb * p[0] - pa * q[0]) / det];
                (eye, -dot(sub(a, eye), sub(b, eye)))
            }
        };
        let speed = v.map(|v| (v[0] - v[2] * self.origin[0]).hypot(v[1] - v[2] * self.origin[1]));
        let mut step = v.map(|v| if v[2] == 0.0 { 1.0 } else { 1.0 / (dot(sub([v[0], v[1]], eye), sub([v[0], v[1]], eye)) + depth).sqrt() });
        if !(depth > 0.0 && step.iter().all(|s| s.is_finite())) {
            // No eye sees right angles like this: make the tile's sides equal where it is.
            step = speed.map(|s| 1.0 / s.max(1e-9));
        }
        let longest = (0..3).map(|a| step[a] * speed[a]).fold(0.0, f64::max);
        (longest > 0.0).then(|| step.map(|s| s * f64::from(self.tile.max(4.0)) / longest))
    }

    /// The grid on a page of `size`, seen at `scale` screen points per pixel.
    pub fn lines(&self, size: [u32; 2], scale: f32) -> Vec<Ruled> {
        let mut out = Vec::new();
        let [Some(a), Some(b), Some(c)] = [0, 1, 2].map(|a| self.vanishing(a)) else { return out };
        let v = [a, b, c];
        let Some(step) = self.steps(&v, size) else { return out };
        // Seen from far away, several tiles are drawn as one.
        let mut tiles = 1.0;
        while f64::from(self.tile.max(4.0) * scale) * tiles < 12.0 && tiles < 1e6 {
            tiles *= 2.0;
        }
        for (_, [i, j]) in self.surfaces.iter().zip(SURFACES).filter(|(on, _)| **on) {
            // A surface ends at its horizon. Beyond it is what lies behind the viewer.
            let edge = unit(cross(v[i], v[j])).map(|e| if off(e, self.origin) < 0.0 { e.map(|x| -x) } else { e });
            for [along, to] in [[i, j], [j, i]] {
                let line = |k: i32| {
                    let s = f64::from(k) * tiles * step[along];
                    unit(cross([0, 1, 2].map(|n| place(self.origin)[n] + s * v[along][n]), v[to]))
                };
                for k in -LINES..=LINES {
                    let Some(ends) = line(k).and_then(|l| clip(l, size, edge)) else { continue };
                    let next = line(if k < 0 { k - 1 } else { k + 1 });
                    let gap = next.map_or(f64::INFINITY, |n| off(n, between(ends[0], ends[1])).abs()) as f32 * scale;
                    let strength = ((gap - 3.0) / 12.0).clamp(0.0, 1.0);
                    if strength > 0.0 {
                        out.push(Ruled { axis: to, ends, strength });
                    }
                }
            }
        }
        out
    }

    // ----- setting it up -----------------------------------------------------------------------

    /// What is under the pointer at `at`.
    pub fn part_at(&self, proj: &Projection, at: Pos2) -> Option<Part> {
        const REACH: f32 = 12.0;
        let far = |p: [f64; 2]| proj.to_screen(p).distance(at);
        let guides = || (0..self.count()).flat_map(|axis| (0..2).map(move |guide| (axis, guide)));
        let ends = guides().flat_map(|(axis, guide)| (0..2).map(move |end| (Part::End { axis, guide, end }, self.guides[axis][guide][end])));
        let points = (0..self.count()).filter_map(|a| self.point(a).map(|p| (Part::Vanishing(a), p)));
        let origin = self.grid.then_some((Part::Origin, self.origin));
        let held = ends.chain(points).chain(origin).map(|(part, p)| (part, far(p))).filter(|h| h.1 < REACH).min_by(|a, b| a.1.total_cmp(&b.1));
        let body = |(axis, guide): (usize, usize)| {
            let [a, b] = self.guides[axis][guide].map(|p| proj.to_screen(p));
            let t = ((at - a).dot(b - a) / (b - a).length_sq().max(1e-6)).clamp(0.0, 1.0);
            (Part::Guide { axis, guide }, at.distance(a + (b - a) * t))
        };
        held.or_else(|| guides().map(body).filter(|h| h.1 < REACH * 0.7).min_by(|a, b| a.1.total_cmp(&b.1))).map(|h| h.0)
    }

    /// With `part` dragged from `from` to `to`.
    pub fn dragged(&self, part: Part, from: [f64; 2], to: [f64; 2]) -> Self {
        let mut p = *self;
        let by = |q: [f64; 2]| [q[0] + to[0] - from[0], q[1] + to[1] - from[1]];
        match part {
            Part::End { axis, guide, end } => p.guides[axis][guide][end] = by(p.guides[axis][guide][end]),
            Part::Guide { axis, guide } => p.guides[axis][guide] = p.guides[axis][guide].map(by),
            Part::Origin => p.origin = by(p.origin),
            Part::Vanishing(axis) => {
                let Some(goal) = self.point(axis).map(by) else { return p };
                for g in &mut p.guides[axis] {
                    let half = (g[1][0] - g[0][0]).hypot(g[1][1] - g[0][1]) / 2.0;
                    *g = aimed(between(g[0], g[1]), goal, half).unwrap_or(*g);
                }
            }
        }
        p
    }

    /// As it lies on a page that was cropped, scaled or turned.
    pub fn mapped(&self, m: Affine) -> Self {
        let turn = |p: [f64; 2]| [m[0] * p[0] + m[2] * p[1], m[1] * p[0] + m[3] * p[1]];
        let at = |p: [f64; 2]| [turn(p)[0] + m[4], turn(p)[1] + m[5]];
        Self {
            guides: self.guides.map(|a| a.map(|g| g.map(at))),
            parallel: self.parallel.map(|d| {
                let d = turn(d);
                let n = d[0].hypot(d[1]);
                [d[0] / n, d[1] / n]
            }),
            origin: at(self.origin),
            tile: self.tile * (m[0] * m[3] - m[1] * m[2]).abs().sqrt() as f32,
            ..*self
        }
    }

    // ----- drawing -----------------------------------------------------------------------------

    pub fn draw_grid(&self, painter: &Painter, proj: &Projection, size: [u32; 2]) {
        for l in self.lines(size, proj.scale()) {
            painter.line_segment(l.ends.map(|p| proj.to_screen(p)), Line::new(1.0, COLORS[l.axis].gamma_multiply(0.5 * l.strength)));
        }
        self.draw_horizon(painter, proj, size);
    }

    fn draw_horizon(&self, painter: &Painter, proj: &Projection, size: [u32; 2]) {
        if let Some(h) = self.horizon(size) {
            painter.line_segment(h.map(|p| proj.to_screen(p)), Line::new(1.6, Color32::from_rgb(150, 90, 200).gamma_multiply(0.75)));
        }
    }

    /// The directions a stroke from `at` can take, beside the brush.
    pub fn draw_choices(&self, painter: &Painter, proj: &Projection, at: Pos2, brush: f32) {
        let p = proj.to_doc(at);
        for (axis, color) in COLORS.iter().enumerate() {
            let Some(d) = self.direction(axis, p) else { continue };
            let d = screen_direction(proj, p, d);
            let start = brush.min(120.0) + 7.0;
            for way in [-1.0, 1.0] {
                for (from, to, a) in [(0.0, 34.0, 0.85), (34.0, 80.0, 0.35)] {
                    painter.line_segment([at + d * way * (start + from), at + d * way * (start + to)], Line::new(1.3, color.gamma_multiply(a)));
                }
            }
        }
    }

    /// The line a stroke is held to.
    pub fn draw_rail(&self, painter: &Painter, proj: &Projection, rail: &Rail) {
        let Some((axis, d)) = rail.line else { return };
        through(painter, proj, rail.from, d, Line::new(1.0, COLORS[axis].gamma_multiply(0.55)));
    }

    /// Guides, vanishing points and the grid's corner, to be dragged.
    pub fn draw_setup(&self, painter: &Painter, proj: &Projection, size: [u32; 2], held: Option<Part>) {
        self.draw_horizon(painter, proj, size);
        let knob = |p: Pos2, r: f32, c: Color32, on: bool| {
            painter.circle(p, if on { r + 1.5 } else { r }, if on { c } else { Color32::WHITE }, Line::new(2.0, c));
        };
        for axis in 0..self.count() {
            let c = COLORS[axis];
            for (guide, &[a, b]) in self.guides[axis].iter().enumerate() {
                let (x, y) = (b[0] - a[0], b[1] - a[1]);
                through(painter, proj, a, [x / x.hypot(y).max(1e-9), y / x.hypot(y).max(1e-9)], Line::new(1.0, c.gamma_multiply(0.45)));
                let ends = [a, b].map(|p| proj.to_screen(p));
                painter.line_segment(ends, Line::new(4.6, Color32::from_white_alpha(170)));
                painter.line_segment(ends, Line::new(if held == Some(Part::Guide { axis, guide }) { 3.6 } else { 2.4 }, c));
                for (end, p) in ends.into_iter().enumerate() {
                    knob(p, 5.0, c, held == Some(Part::End { axis, guide, end }));
                }
            }
            if let Some(p) = self.point(axis).map(|p| proj.to_screen(p)).filter(|p| painter.clip_rect().expand(20.0).contains(*p)) {
                painter.circle_stroke(p, 11.0, Line::new(1.4, c));
                knob(p, 5.0, c, held == Some(Part::Vanishing(axis)));
            }
        }
        if self.grid {
            let p = proj.to_screen(self.origin);
            let r = if held == Some(Part::Origin) { 8.5 } else { 7.0 };
            let corners = [vec2(0.0, -r), vec2(r, 0.0), vec2(0.0, r), vec2(-r, 0.0)].map(|v| p + v);
            painter.add(Shape::convex_polygon(corners.to_vec(), Color32::WHITE, Line::new(2.0, Color32::from_gray(60))));
        }
    }
}

/// The document direction `d` at `p` as it runs on screen.
fn screen_direction(proj: &Projection, p: [f64; 2], d: [f64; 2]) -> Vec2 {
    let far = 100.0 / f64::from(proj.scale());
    (proj.to_screen([p[0] + d[0] * far, p[1] + d[1] * far]) - proj.to_screen(p)).normalized()
}

/// The whole line through `p`, as far as a screen reaches.
fn through(painter: &Painter, proj: &Projection, p: [f64; 2], d: [f64; 2], line: Line) {
    let (at, d) = (proj.to_screen(p), screen_direction(proj, p, d));
    let reach = at.distance(painter.clip_rect().center()) + painter.clip_rect().size().length();
    painter.line_segment([at - d * reach, at + d * reach], line);
}

/// Holds one stroke to a line. Which one shows once the pen has moved a little; until then its
/// movements are kept back.
pub struct Rail {
    perspective: Perspective,
    from: [f64; 2],
    /// Screen points per document pixel.
    scale: f64,
    line: Option<(usize, [f64; 2])>,
    kept: Vec<StrokePoint>,
    /// Until when the brush has worked without moving, in milliseconds.
    waited: f64,
}

impl Rail {
    /// `None` where no line runs through `from`.
    pub fn new(p: &Perspective, from: [f64; 2], scale: f32) -> Option<Self> {
        (0..3).any(|a| p.direction(a, from).is_some()).then(|| Self { perspective: *p, from, scale: f64::from(scale), line: None, kept: Vec::new(), waited: f64::NEG_INFINITY })
    }

    /// The line for a pen now at `p`. Two that are hard to tell apart are given more time.
    fn choose(&self, p: &StrokePoint, last: bool) -> Option<(usize, [f64; 2])> {
        let to = [p.x, p.y];
        let moved = (to[0] - self.from[0]).hypot(to[1] - self.from[1]) * self.scale;
        let (axis, d, [best, next]) = self.perspective.closest(self.from, to)?;
        let clear = moved >= 14.0 || (moved >= 5.0 && best < next * 0.5);
        (clear || (last && moved >= 1.0)).then_some((axis, d))
    }

    fn release(&mut self, pts: Vec<StrokePoint>) -> Vec<StrokePoint> {
        let Some((_, d)) = self.line else { return Vec::new() };
        let on = |p: StrokePoint| {
            let [x, y] = onto(self.from, d, [p.x, p.y]);
            StrokePoint { x, y, time: p.time.max(self.waited), ..p }
        };
        pts.into_iter().map(on).collect()
    }

    /// The pen's movements as the brush should follow them.
    pub fn follow(&mut self, pts: Vec<StrokePoint>) -> Vec<StrokePoint> {
        if self.line.is_some() {
            return self.release(pts);
        }
        self.kept.extend(pts);
        self.line = self.kept.iter().find_map(|p| self.choose(p, false));
        if self.line.is_none() {
            return Vec::new();
        }
        let kept = std::mem::take(&mut self.kept);
        self.release(kept)
    }

    /// What is left when the pen lifts: a mark too short to be sure of still gets its line.
    pub fn finish(&mut self) -> Vec<StrokePoint> {
        let kept = std::mem::take(&mut self.kept);
        if self.line.is_none() {
            self.line = kept.last().and_then(|p| self.choose(p, true));
        }
        self.release(kept)
    }

    /// The brush goes on where it is until `time`.
    pub fn wait(&mut self, time: f64) {
        self.waited = self.waited.max(time);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: [u32; 2] = [1200, 900];

    /// Guides laid along lines that run to `goals`.
    fn seeing(goals: &[[f64; 2]]) -> Perspective {
        let mut p = Perspective::new(goals.len() as u8, PAGE);
        for (a, g) in goals.iter().enumerate() {
            p.guides[a] = [[300.0, 700.0], [850.0, 560.0]].map(|m| aimed(m, *g, 90.0).unwrap());
        }
        p.origin = [450.0, 700.0];
        p.grid = true;
        p
    }

    fn near(a: [f64; 2], b: [f64; 2], by: f64) -> bool {
        (a[0] - b[0]).hypot(a[1] - b[1]) < by
    }

    #[test]
    fn guides_find_points_far_off_the_page() {
        let goals = [[1210.0, 15.0], [-1600.0, -146.0], [560.0, 11_500.0]];
        let p = seeing(&goals);
        for (a, g) in goals.iter().enumerate() {
            assert!(near(p.point(a).unwrap(), *g, 0.01), "{:?}", p.point(a));
        }
        let d = p.direction(0, [10.0, 15.0]).unwrap();
        assert!(near(d, [1.0, 0.0], 1e-6));
    }

    #[test]
    fn parallel_guides_are_a_direction_and_one_line_is_none() {
        let mut p = seeing(&[[600.0, 300.0]]);
        p.guides[0] = [[[0.0, 0.0], [100.0, 100.0]], [[50.0, 0.0], [150.0, 100.0]]];
        assert_eq!(p.point(0), None);
        let d = p.direction(0, [777.0, 3.0]).unwrap();
        assert!((d[0].abs() - 0.5f64.sqrt()).abs() < 1e-9 && (d[0] - d[1]).abs() < 1e-9);
        assert!(!p.lines(PAGE, 1.0).is_empty());
        p.guides[0][1] = [[20.0, 20.0], [40.0, 40.0]];
        assert_eq!(p.direction(0, [777.0, 3.0]), None);
        p.guides[0][1] = [[20.0, 20.0]; 2];
        assert_eq!(p.direction(0, [777.0, 3.0]), None);
        assert!(p.lines(PAGE, 1.0).is_empty());
        // The other two directions still work.
        assert_eq!(p.snapped([100.0, 100.0], [180.0, 107.0]), [180.0, 100.0]);
    }

    #[test]
    fn every_grid_line_runs_to_its_point_below_the_horizon() {
        for goals in [&[[600.0, 300.0]][..], &[[-500.0, 300.0], [1700.0, 300.0]], &[[1210.0, 15.0], [-1600.0, -146.0], [560.0, 11_500.0]]] {
            for surfaces in [[true, false, false], [false, true, false], [false, false, true]] {
                let p = Perspective { surfaces, ..seeing(goals) };
                let lines = p.lines(PAGE, 1.0);
                assert!((10..500).contains(&lines.len()), "{} lines for {goals:?} {surfaces:?}", lines.len());
                for l in &lines {
                    let [a, b] = l.ends;
                    assert!([a, b].iter().all(|q| (-0.01..=1200.01).contains(&q[0]) && (-0.01..=900.01).contains(&q[1])), "{l:?} leaves the page");
                    let m = between(a, b);
                    let d = p.direction(l.axis, m).unwrap();
                    assert!(near(onto(m, d, a), a, 0.05), "{l:?} does not run to its vanishing point");
                }
                if surfaces[0] {
                    let h = unit(cross(p.vanishing(0).unwrap(), p.vanishing(1).unwrap())).unwrap();
                    let side = off(h, p.origin).signum();
                    assert!(lines.iter().flat_map(|l| l.ends).all(|q| off(h, q) * side > -0.01), "the floor rises above the horizon");
                }
            }
        }
    }

    #[test]
    fn every_surface_can_be_seen_from_the_start() {
        for points in 1..=3 {
            for i in 0..3 {
                let p = Perspective { surfaces: std::array::from_fn(|s| s == i), ..Perspective::new(points, PAGE) };
                assert!(p.lines(PAGE, 1.0).len() > 10, "surface {i} with {points} points");
            }
        }
    }

    #[test]
    fn floor_tiles_shrink_as_they_do_in_a_photo() {
        let p = seeing(&[[600.0, 300.0]]);
        let mut rows: Vec<f64> = p.lines(PAGE, 1.0).iter().filter(|l| l.axis == 1).map(|l| l.ends[0][1] - 300.0).collect();
        rows.sort_by(|a, b| b.total_cmp(a));
        assert!(rows.len() > 8);
        // Even steps into the distance: one over the height below the horizon grows evenly.
        let steps: Vec<f64> = rows.windows(2).map(|r| 1.0 / r[1] - 1.0 / r[0]).collect();
        assert!(steps.iter().all(|s| (s - steps[0]).abs() < 1e-9), "{steps:?}");
    }

    #[test]
    fn tiles_are_square_for_an_eye_that_sees_right_angles() {
        // A camera with a known lens, turned and tilted, looking at the corner of a cube.
        let (f, c) = (1100.0, [600.0, 450.0]);
        let (turn, tilt) = (0.6f64, 0.35f64);
        let see = |v: [f64; 3]| {
            let (x, z) = (v[0] * turn.cos() - v[2] * turn.sin(), v[0] * turn.sin() + v[2] * turn.cos());
            let (y, z) = (v[1] * tilt.cos() - z * tilt.sin(), v[1] * tilt.sin() + z * tilt.cos());
            [x, y, z]
        };
        let shown = |v: [f64; 3]| [c[0] + f * v[0] / v[2], c[1] + f * v[1] / v[2]];
        let sides = [see([1.0, 0.0, 0.0]), see([0.0, 0.0, 1.0]), see([0.0, 1.0, 0.0])];
        let p = seeing(&sides.map(shown));
        let v = [0, 1, 2].map(|a| p.vanishing(a).unwrap());
        let step = p.steps(&v, PAGE).unwrap();
        // One tile along each direction, back in space, is equally long.
        let ends = [0, 1, 2].map(|a| [0, 1, 2].map(|n| place(p.origin)[n] + step[a] * v[a][n]));
        let real = |q: Point| [(q[0] - c[0] * q[2]) / f, (q[1] - c[1] * q[2]) / f, q[2]];
        let o = real(place(p.origin));
        let long = ends.map(|e| real(e).iter().zip(o).map(|(a, b)| (a - b) * (a - b)).sum::<f64>().sqrt());
        assert!(long.iter().all(|l| (l / long[0] - 1.0).abs() < 1e-3), "{long:?}");
    }

    #[test]
    fn the_grid_thins_out_when_seen_from_far_away() {
        let p = seeing(&[[-500.0, 300.0], [1700.0, 300.0]]);
        let (near, far) = (p.lines(PAGE, 1.0).len(), p.lines(PAGE, 0.05).len());
        assert!(far > 2 && far < near, "{near} lines, {far} from far away");
    }

    #[test]
    fn dragging_moves_what_is_held() {
        let p = seeing(&[[-500.0, 300.0], [1700.0, 300.0]]);
        let q = p.dragged(Part::Vanishing(1), [0.0, 0.0], [40.0, -25.0]);
        assert!(near(q.point(1).unwrap(), [1740.0, 275.0], 0.01) && near(q.point(0).unwrap(), [-500.0, 300.0], 0.01));
        let q = p.dragged(Part::Guide { axis: 0, guide: 1 }, [0.0, 0.0], [0.0, 30.0]);
        assert_eq!(q.guides[0][1], p.guides[0][1].map(|e| [e[0], e[1] + 30.0]));
        let proj = Projection { view: crate::view::View { center: [600.0, 450.0], zoom: 0.5, angle: 0.3, flip: true }, middle: Pos2::new(500.0, 400.0), ppp: 1.0 };
        let at = |d: [f64; 2]| p.part_at(&proj, proj.to_screen(d));
        assert_eq!(at(p.guides[1][0][1]), Some(Part::End { axis: 1, guide: 0, end: 1 }));
        assert_eq!(at(between(p.guides[1][0][0], p.guides[1][0][1])), Some(Part::Guide { axis: 1, guide: 0 }));
        assert_eq!((at(p.origin), at([-500.0, 300.0]), at([5.0, 5.0])), (Some(Part::Origin), Some(Part::Vanishing(0)), None));
    }

    #[test]
    fn more_points_keep_lines_already_fitted() {
        let fresh = Perspective::new(2, PAGE);
        assert_eq!(fresh.with_points(1, PAGE).guides, Perspective::new(1, PAGE).guides);
        let fitted = seeing(&[[-500.0, 300.0], [1700.0, 300.0]]);
        assert_eq!(fitted.with_points(3, PAGE).guides, fitted.guides);
        assert!(fitted.with_points(3, PAGE).point(2).is_some());
    }

    #[test]
    fn a_turned_page_turns_the_perspective() {
        let p = seeing(&[[-500.0, 300.0], [1700.0, 300.0]]);
        // A quarter to the right: x' = height - y, y' = x.
        let q = p.mapped([0.0, 1.0, -1.0, 0.0, 900.0, 0.0]);
        assert!(near(q.point(0).unwrap(), [600.0, -500.0], 0.01));
        let up = q.direction(2, [10.0, 10.0]).unwrap();
        assert!(up[0].abs() > 0.999, "what stood upright lies on its side now: {up:?}");
        let half = p.mapped([0.5, 0.0, 0.0, 0.5, 0.0, 0.0]);
        assert_eq!(half.tile, p.tile / 2.0);
    }

    fn pen(x: f64, y: f64, time: f64) -> StrokePoint {
        StrokePoint { time, ..StrokePoint::new(x, y, 0.5) }
    }

    #[test]
    fn a_rail_waits_until_the_direction_is_clear() {
        let p = seeing(&[[-500.0, 300.0], [1700.0, 300.0]]);
        let from = [600.0, 700.0];
        let mut r = Rail::new(&p, from, 1.0).unwrap();
        assert!(r.follow(vec![pen(601.0, 700.5, 1.0), pen(602.0, 698.0, 2.0)]).is_empty());
        r.wait(5.0);
        // Up and to the right, not quite along the line.
        let out = r.follow(vec![pen(640.0, 684.0, 6.0), pen(900.0, 600.0, 7.0)]);
        assert_eq!(out.len(), 4, "nothing that was kept back is lost");
        let d = p.direction(1, from).unwrap();
        assert!(out.iter().all(|q| near(onto(from, d, [q.x, q.y]), [q.x, q.y], 1e-6)), "{out:?}");
        assert!(out.windows(2).all(|w| w[1].time >= w[0].time) && out[0].time >= 5.0);
        assert!(out.iter().all(|q| q.pressure == 0.5));
        // Once chosen, the line stays, wherever the hand goes.
        let back = r.follow(vec![pen(300.0, 100.0, 8.0)]);
        assert!(near(onto(from, d, [back[0].x, back[0].y]), [back[0].x, back[0].y], 1e-6));
    }

    #[test]
    fn a_short_mark_gets_its_line_and_a_tap_stays_a_dot() {
        let p = seeing(&[[-500.0, 300.0], [1700.0, 300.0]]);
        let mut r = Rail::new(&p, [600.0, 700.0], 1.0).unwrap();
        assert!(r.follow(vec![pen(600.3, 703.0, 1.0)]).is_empty());
        let out = r.finish();
        assert!(out.len() == 1 && out[0].x == 600.0 && out[0].y == 703.0, "{out:?}");
        let mut r = Rail::new(&p, [600.0, 700.0], 1.0).unwrap();
        assert!(r.follow(vec![pen(600.2, 700.3, 1.0)]).is_empty() && r.finish().is_empty());
    }
}
