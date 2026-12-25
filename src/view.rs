//! Where the canvas is on screen: pan, zoom, rotation and mirroring.

use egui::{Pos2, Rect, Vec2, pos2, vec2};

pub const MIN_ZOOM: f32 = 0.02;
pub const MAX_ZOOM: f32 = 64.0;

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct View {
    /// The document point in the middle of the window.
    pub center: [f64; 2],
    /// Physical pixels per document pixel.
    pub zoom: f32,
    /// Radians, clockwise on screen.
    pub angle: f32,
    /// Mirrored left to right, to check proportions. The painting itself is not changed.
    pub flip: bool,
}

impl Default for View {
    fn default() -> Self {
        Self { center: [0.0, 0.0], zoom: 1.0, angle: 0.0, flip: false }
    }
}

/// A [`View`] in a window: `middle` is the window's centre in points, `ppp` its pixels per point.
/// The middle is the window's and not the canvas area's, so hiding the panels never moves the
/// painting.
#[derive(Clone, Copy, Debug)]
pub struct Projection {
    pub view: View,
    pub middle: Pos2,
    pub ppp: f32,
}

impl Projection {
    /// Points per document pixel.
    pub fn scale(&self) -> f32 {
        self.view.zoom / self.ppp
    }

    pub fn to_screen(&self, p: [f64; 2]) -> Pos2 {
        let s = f64::from(self.scale());
        let (dx, dy) = ((p[0] - self.view.center[0]) * s, (p[1] - self.view.center[1]) * s);
        let (sin, cos) = f64::from(self.view.angle).sin_cos();
        let (mut x, y) = (dx * cos - dy * sin, dx * sin + dy * cos);
        if self.view.flip {
            x = -x;
        }
        pos2(self.middle.x + x as f32, self.middle.y + y as f32)
    }

    pub fn to_doc(&self, p: Pos2) -> [f64; 2] {
        let d = self.vec_to_doc(p - self.middle);
        [self.view.center[0] + d[0], self.view.center[1] + d[1]]
    }

    /// A screen offset as a document offset.
    pub fn vec_to_doc(&self, v: Vec2) -> [f64; 2] {
        let mut x = f64::from(v.x);
        let y = f64::from(v.y);
        if self.view.flip {
            x = -x;
        }
        let (sin, cos) = f64::from(self.view.angle).sin_cos();
        let s = f64::from(self.scale());
        [(x * cos + y * sin) / s, (-x * sin + y * cos) / s]
    }

    /// The document area a screen rectangle can show, as `[x0, y0, x1, y1]`.
    pub fn visible(&self, r: Rect) -> [f64; 4] {
        let c = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()].map(|p| self.to_doc(p));
        let min = |i: usize| c.iter().map(|p| p[i]).fold(f64::INFINITY, f64::min);
        let max = |i: usize| c.iter().map(|p| p[i]).fold(f64::NEG_INFINITY, f64::max);
        [min(0), min(1), max(0), max(1)]
    }

    /// The view zoomed to `zoom` with the document point under `at` staying there.
    pub fn zoomed_at(&self, at: Pos2, zoom: f32) -> View {
        let keep = self.to_doc(at);
        let mut next = *self;
        next.view.zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        next.keep(at, keep)
    }

    /// The view turned to `angle` with the document point under `at` staying there.
    pub fn turned_at(&self, at: Pos2, angle: f32) -> View {
        let keep = self.to_doc(at);
        let mut next = *self;
        next.view.angle = wrap(angle);
        next.keep(at, keep)
    }

    /// The view mirrored around the middle of the window.
    pub fn flipped(&self) -> View {
        let mut v = self.view;
        v.flip = !v.flip;
        v
    }

    pub fn panned(&self, by: Vec2) -> View {
        let d = self.vec_to_doc(by);
        let mut v = self.view;
        v.center = [v.center[0] - d[0], v.center[1] - d[1]];
        v
    }

    fn keep(&self, at: Pos2, doc: [f64; 2]) -> View {
        let now = self.to_doc(at);
        let mut v = self.view;
        v.center = [v.center[0] + doc[0] - now[0], v.center[1] + doc[1] - now[1]];
        v
    }

    /// The view that shows a whole `size` document inside `area`.
    pub fn fitted(&self, size: [u32; 2], area: Rect) -> View {
        let room = (area.size() - vec2(48.0, 48.0)).max(vec2(32.0, 32.0)) * self.ppp;
        let (sin, cos) = (self.view.angle.sin().abs(), self.view.angle.cos().abs());
        let (w, h) = (size[0].max(1) as f32, size[1].max(1) as f32);
        let need = vec2(w * cos + h * sin, w * sin + h * cos);
        let zoom = (room.x / need.x).min(room.y / need.y).clamp(MIN_ZOOM, 4.0);
        let mut next = *self;
        next.view.zoom = zoom;
        next.view.center = [f64::from(w) / 2.0, f64::from(h) / 2.0];
        next.panned(area.center() - self.middle)
    }
}

/// An angle in -π..=π.
pub fn wrap(a: f32) -> f32 {
    let t = std::f32::consts::TAU;
    let a = a.rem_euclid(t);
    if a > t / 2.0 { a - t } else { a }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn views() -> Vec<Projection> {
        let mut out = Vec::new();
        for flip in [false, true] {
            for angle in [0.0, 0.7, -2.0] {
                out.push(Projection { view: View { center: [120.0, -40.0], zoom: 1.7, angle, flip }, middle: pos2(400.0, 300.0), ppp: 1.5 });
            }
        }
        out
    }

    #[test]
    fn screen_and_document_round_trip() {
        for p in views() {
            let d = p.to_doc(pos2(31.0, 77.0));
            assert!((p.to_screen(d) - pos2(31.0, 77.0)).length() < 1e-2);
        }
    }

    #[test]
    fn zooming_and_turning_keep_the_point_under_the_pointer() {
        let at = pos2(120.0, 500.0);
        for p in views() {
            let before = p.to_doc(at);
            for view in [p.zoomed_at(at, 5.0), p.turned_at(at, 1.2)] {
                let after = Projection { view, ..p }.to_doc(at);
                assert!((before[0] - after[0]).abs() < 1e-2 && (before[1] - after[1]).abs() < 1e-2);
            }
        }
    }

    #[test]
    fn fitting_shows_the_whole_canvas() {
        let area = Rect::from_min_max(pos2(50.0, 40.0), pos2(600.0, 560.0));
        for p in views() {
            let fit = Projection { view: p.fitted([3000, 2000], area), ..p };
            for c in [[0.0, 0.0], [3000.0, 0.0], [3000.0, 2000.0], [0.0, 2000.0]] {
                assert!(area.contains(fit.to_screen(c)), "{c:?} is off the canvas area");
            }
        }
    }
}
