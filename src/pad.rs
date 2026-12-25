//! The mixing palette: a little board where paint is dabbed, stirred and picked up again.
//!
//! It is a small painting of its own with the same strokes as the canvas, so a colour mixed here
//! is the colour the wet brushes make there.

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
/// The board's own colour: a neutral grey, so mixes are judged fairly.
pub const BOARD: Color32 = Color32::from_rgb(214, 212, 208);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Put down the current colour.
    Dab,
    /// Stir what is there.
    Mix,
    /// Take a colour.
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

    pub fn pick(&self, p: [f64; 2]) -> Option<[f32; 3]> {
        self.engine.pick(p)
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
