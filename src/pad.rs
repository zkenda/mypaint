//! The mixing palette: a little board where paint is dabbed, stirred and picked up again.
//!
//! It is a small painting of its own with the same strokes as the canvas, so a color mixed here
//! is the color the wet brushes make there.

use std::path::Path;

use egui::{Color32, Painter, Rect as ScreenRect};
use photocraft_geom::Rect;
use photocraft_paint::StrokePoint;

use crate::brushes::{Brush, Category, Wet};
use crate::display::Display;
use crate::engine::{Engine, blank};
use crate::stroke::{How, Stroke, Use};
use crate::view::{Projection, View};

pub const SIZE: [u32; 2] = [480, 320];
/// The board's own color: a neutral grey, so mixes are judged fairly.
pub const BOARD: Color32 = Color32::from_rgb(214, 212, 208);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Put down the current color.
    Dab,
    /// Stir what is there.
    Mix,
    /// Take a color.
    Pick,
    /// Try the current brush.
    Try,
}

pub struct Pad {
    engine: Engine,
    display: Display,
    shown: u64,
    stroke: Option<Box<Stroke>>,
    pub mode: Mode,
    pub size: f32,
}

impl Pad {
    pub fn load(file: &Path) -> Self {
        let mut doc = blank(SIZE[0], SIZE[1]);
        if let Ok(img) = image::open(file) {
            let img = img.to_rgba8();
            if img.dimensions() == (SIZE[0], SIZE[1])
                && let Some(s) = doc.layers.first_mut().and_then(|l| l.surface_mut())
            {
                s.write_interleaved(Rect::new(0, 0, SIZE[0] as i32, SIZE[1] as i32), img.as_raw());
            }
        }
        Self { engine: Engine::new(doc), display: Display::new(SIZE), shown: 0, stroke: None, mode: Mode::Dab, size: 46.0 }
    }

    pub fn save(&self, file: &Path) {
        let Some(s) = self.engine.active_layer().and_then(|l| l.surface()) else { return };
        let mut px = vec![[0u8; 4]; (SIZE[0] * SIZE[1]) as usize];
        s.read_rgba8_into(Rect::new(0, 0, SIZE[0] as i32, SIZE[1] as i32), &mut px);
        if let Some(img) = image::RgbaImage::from_raw(SIZE[0], SIZE[1], px.concat())
            && let Err(e) = img.save(file)
        {
            log::warn!("mixing palette: {e}");
        }
    }

    pub fn clear(&mut self) {
        self.engine.run("select.all", serde_json::json!({}));
        self.engine.run("edit.clear", serde_json::json!({}));
        self.engine.run("select.deselect", serde_json::json!({}));
    }

    pub fn undo(&mut self) {
        self.engine.undo();
    }

    /// Where the board lies when drawn in `r`.
    pub fn projection(r: ScreenRect, ppp: f32) -> Projection {
        let zoom = r.width() / SIZE[0] as f32 * ppp;
        Projection { view: View { center: [f64::from(SIZE[0]) / 2.0, f64::from(SIZE[1]) / 2.0], zoom, ..View::default() }, middle: r.center(), ppp }
    }

    fn brush(&self) -> Brush {
        let mut settings = photocraft_paint::BrushSettings { size: self.size, hardness: 0.7, spacing: 0.06, ..Default::default() };
        settings.shape_dynamics.enabled = true;
        settings.shape_dynamics.size = photocraft_paint::Dynamic { minimum: 0.45, ..photocraft_paint::Dynamic::controlled(photocraft_paint::Control::PenPressure) };
        let wet = if self.mode == Mode::Mix { Wet { load: 0.0, pickup: 0.22, smear: false } } else { Wet { load: 0.85, pickup: 0.25, smear: false } };
        Brush { id: "palette".into(), name: "Palette".into(), category: Category::Mixing, settings, wet: Some(wet), custom: false }
    }

    pub fn start(&mut self, how: How, own: &Brush, p: StrokePoint) {
        let brush = if self.mode == Mode::Try { own.clone() } else { self.brush() };
        let how = How { using: if self.mode == Mode::Mix { Use::Blend } else { how.using }, stabilizer: 0.0, ..how };
        if let Ok((s, r)) = Stroke::begin(&mut self.engine, &brush, how, p) {
            self.display.invalidate(Some(r));
            self.stroke = Some(Box::new(s));
        }
    }

    pub fn push(&mut self, pts: &[StrokePoint]) {
        if let Some(s) = self.stroke.as_mut().filter(|_| !pts.is_empty()) {
            let r = s.push(pts);
            self.display.invalidate(Some(r));
        }
    }

    pub fn end(&mut self) {
        if let Some(s) = self.stroke.take() {
            s.commit(&mut self.engine);
        }
    }

    pub fn busy(&self) -> bool {
        self.stroke.is_some()
    }

    /// The color one sees at `p`: thin paint has the board shining through.
    pub fn pick(&self, p: [f64; 2]) -> Option<[f32; 3]> {
        let (x, y) = (p[0].floor() as i32, p[1].floor() as i32);
        let c = photocraft_compose::render(self.engine.doc(), Rect::new(x, y, x + 1, y + 1)).get(x, y);
        let board = [BOARD.r(), BOARD.g(), BOARD.b()].map(|v| f32::from(v) / 255.0);
        (c[3] > 0.02).then(|| [0, 1, 2].map(|i| c[i] * c[3] + board[i] * (1.0 - c[3])))
    }

    pub fn paint(&mut self, painter: &Painter, r: ScreenRect) {
        painter.rect_filled(r, 6.0, BOARD);
        let revision = self.engine.st().revision;
        if self.stroke.is_none() && revision != self.shown {
            self.shown = revision;
            self.display.invalidate(None);
        }
        let doc = self.stroke.as_ref().map_or_else(|| self.engine.doc(), |s| s.doc()).clone();
        self.display.paint(&painter.with_clip_rect(r), &doc, &Self::projection(r, painter.ctx().pixels_per_point()), 50.0);
        self.engine.notices.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stirred_paint_is_picked_up_as_it_looks() {
        let mut pad = Pad::load(Path::new("/nonexistent.png"));
        let how = |color| How { using: Use::Paint, color, background: [1.0; 3], stabilizer: 0.0, string: false, pigment: true, physical: false, zoom: 1.0 };
        let own = pad.brush();
        let line = |pad: &mut Pad, mode, color, x0: f64, x1: f64| {
            pad.mode = mode;
            let p = |i: usize| StrokePoint { time: i as f64 * 8.0, ..StrokePoint::new(x0 + (x1 - x0) * i as f64 / 20.0, 160.0, 1.0) };
            pad.start(how(color), &own, p(0));
            for i in 1..=20 {
                pad.push(&[p(i)]);
            }
            pad.end();
        };
        assert_eq!(pad.pick([240.0, 160.0]), None, "a clean board has nothing to pick up");
        line(&mut pad, Mode::Dab, [0.98, 0.85, 0.1], 100.0, 200.0);
        line(&mut pad, Mode::Dab, [0.1, 0.3, 0.75], 260.0, 360.0);
        for _ in 0..3 {
            line(&mut pad, Mode::Mix, [0.0; 3], 130.0, 330.0);
            line(&mut pad, Mode::Mix, [0.0; 3], 330.0, 130.0);
        }
        let c = pad.pick([230.0, 160.0]).unwrap();
        assert!(c[1] > c[0] + 0.05 && c[1] > c[2], "yellow and blue should stir to green: {c:?}");
    }
}
