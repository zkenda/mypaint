//! One brush stroke, from the pen touching down to a step in the undo history.

use std::sync::Arc;

use photocraft_doc::Document;
use photocraft_engine::brush_cmds::LiveStroke;
use photocraft_geom::Rect;
use photocraft_paint::{BrushSettings, Smoothing, StrokePoint};
use serde_json::json;

use crate::brushes::{Brush, Wet};
use crate::engine::Engine;
use crate::mix::WetStroke;

/// What a stroke does with its brush: any brush can paint, erase or blend.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    Paint,
    Erase,
    Blend,
}

#[derive(Clone, Copy, Debug)]
pub struct How {
    pub using: Use,
    pub color: [f32; 3],
    pub background: [f32; 3],
    pub stabilizer: f32,
    pub string: bool,
    pub pigment: bool,
    /// Every brush carries wet paint.
    pub physical: bool,
    pub zoom: f32,
}

enum Kind {
    Dry(Box<LiveStroke>),
    Wet(Box<WetStroke>),
}

pub struct Stroke {
    kind: Kind,
    label: &'static str,
    last: StrokePoint,
}

impl Stroke {
    pub fn begin(e: &mut Engine, brush: &Brush, how: How, first: StrokePoint) -> Result<(Self, Rect), String> {
        let layer = e.paintable()?;
        let mut b: BrushSettings = brush.settings.clone();
        let rgba = |c: [f32; 3]| [c[0], c[1], c[2], 1.0];
        (b.color, b.background) = (rgba(how.color), rgba(how.background));
        b.smoothing = Smoothing {
            enabled: true,
            amount: how.stabilizer.clamp(0.0, 1.0),
            pulled_string: how.string && how.stabilizer > 0.0,
            catch_up: true,
            catch_up_on_end: true,
            adjust_for_zoom: true,
        };
        // Under a very large brush a small lag cannot be seen, but previewing the stretch it lags
        // behind costs as much as the stroke itself.
        if b.size > 220.0 && how.stabilizer < 0.4 {
            b.smoothing.enabled = false;
        }
        b.seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
        let wet = match how.using {
            Use::Erase => None,
            Use::Blend => Some(match brush.wet {
                Some(w) => Wet { load: 0.0, ..w },
                None => Wet { load: 0.0, pickup: 0.3, smear: false },
            }),
            Use::Paint => brush.wet.or(how.physical.then_some(Wet { load: 0.45, pickup: 0.4, smear: false })),
        };
        let label = match how.using {
            Use::Paint => "Brush",
            Use::Erase => "Eraser",
            Use::Blend => "Smudge",
        };
        // A mask has no colors to mix, so wet brushes paint it like any other.
        if let Some(wet) = wet.filter(|_| !e.on_mask) {
            let symmetry = e.st().symmetry.clone();
            let mut s = WetStroke::begin(e.doc(), layer, symmetry, &b, wet, how.pigment, how.zoom)?;
            let r = s.push(&[first]);
            return Ok((Self { kind: Kind::Wet(Box::new(s)), label, last: first }, r));
        }
        let mode = b.mode;
        let tools = &mut e.session.tools;
        (tools.foreground, tools.background) = (b.color, b.background);
        let seed = b.seed;
        *tools.brush = b;
        let mut p = json!({
            "points": [serde_json::to_value(first).map_err(|e| e.to_string())?],
            "layer": layer.0,
            "zoom": how.zoom,
            "seed": seed,
            "erase": how.using == Use::Erase,
            "target": if e.on_mask { "mask" } else { "pixels" },
        });
        if how.using != Use::Erase {
            p["mode"] = json!(mode.key());
        }
        let live = LiveStroke::begin(&e.session, &p).map_err(|e| e.to_string())?;
        let r = live.initial_damage();
        Ok((Self { kind: Kind::Dry(Box::new(live)), label, last: first }, r))
    }

    /// Paint on to `pts`; returns what changed.
    pub fn push(&mut self, pts: &[StrokePoint]) -> Rect {
        if let Some(l) = pts.last() {
            self.last = *l;
        }
        match &mut self.kind {
            Kind::Dry(s) => s.push(pts).unwrap_or_else(|e| {
                log::warn!("stroke: {e}");
                Rect::EMPTY
            }),
            Kind::Wet(s) => s.push(pts),
        }
    }

    /// Time passed with the pen held still: airbrushes keep spraying and a smoothed brush catches up.
    pub fn wait(&mut self, time: f64) -> Rect {
        let waits = match &self.kind {
            Kind::Dry(s) => s.wants_time(),
            Kind::Wet(s) => s.wants_time(),
        };
        if waits { self.push(&[StrokePoint { time, ..self.last }]) } else { Rect::EMPTY }
    }

    pub fn wants_time(&self) -> bool {
        match &self.kind {
            Kind::Dry(s) => s.wants_time(),
            Kind::Wet(s) => s.wants_time(),
        }
    }

    pub fn last(&self) -> StrokePoint {
        self.last
    }

    /// The painting with the stroke so far.
    pub fn doc(&self) -> &Arc<Document> {
        match &self.kind {
            Kind::Dry(s) => &s.doc,
            Kind::Wet(s) => &s.doc,
        }
    }

    pub fn bounds(&self) -> Rect {
        match &self.kind {
            Kind::Dry(s) => s.bounds(),
            Kind::Wet(s) => s.bounds,
        }
    }

    /// The line between a lagging brush and the pen, in document pixels.
    pub fn string(&self) -> Option<([f64; 2], [f64; 2])> {
        match &self.kind {
            Kind::Dry(s) => s.smoothing_string(),
            Kind::Wet(_) => None,
        }
    }

    /// Finish the stroke as one undo step. Returns what changed since the last push.
    pub fn commit(mut self, e: &mut Engine) -> Rect {
        let rest = match &mut self.kind {
            Kind::Dry(_) => Rect::EMPTY,
            Kind::Wet(s) => s.finish(),
        };
        let bounds = self.bounds();
        if !bounds.is_empty() {
            let doc = self.doc().clone();
            e.commit(self.label, &doc, bounds);
        }
        rest
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::blank;

    fn how(using: Use) -> How {
        How {
            using,
            color: [0.8, 0.1, 0.1],
            background: [1.0; 3],
            stabilizer: 0.0,
            string: false,
            pigment: true,
            physical: false,
            zoom: 1.0,
        }
    }

    fn brush(id: &str) -> Brush {
        crate::brush_set::builtin().into_iter().find(|b| b.id == id).unwrap()
    }

    fn line(e: &mut Engine, b: &Brush, h: How, y: f64) {
        let p = |i: usize| StrokePoint { time: i as f64 * 8.0, ..StrokePoint::new(20.0 + i as f64 * 8.0, y, 1.0) };
        let (mut s, _) = Stroke::begin(e, b, h, p(0)).unwrap();
        for i in 1..=20 {
            s.push(&[p(i)]);
        }
        s.commit(e);
    }

    fn at(e: &Engine, x: i32, y: i32) -> [f32; 4] {
        photocraft_compose::render(e.doc(), Rect::new(x, y, x + 1, y + 1)).get(x, y)
    }

    #[test]
    fn painting_erasing_and_blending_with_the_same_brush() {
        let mut e = Engine::new(blank(200, 100));
        let b = brush("digital/opaque");
        line(&mut e, &b, how(Use::Paint), 50.0);
        assert!(at(&e, 100, 50)[0] > 0.7 && at(&e, 100, 50)[3] > 0.99);
        assert_eq!(at(&e, 100, 90)[3], 0.0);
        line(&mut e, &b, how(Use::Blend), 62.0);
        assert!(at(&e, 100, 50)[3] > 0.1, "blending is not erasing");
        line(&mut e, &b, how(Use::Erase), 50.0);
        assert!(at(&e, 100, 50)[3] < 0.01);
        assert_eq!([e.undo(), e.undo(), e.undo()].map(|l| l.unwrap()), ["Eraser", "Smudge", "Brush"]);
        assert_eq!(at(&e, 100, 50)[3], 0.0);
    }

    #[test]
    fn strokes_keep_to_the_selection_and_the_alpha_lock() {
        for id in ["digital/opaque", "oil/bristle-flat"] {
            let b = brush(id);
            let mut e = Engine::new(blank(200, 100));
            e.run("select.rect", json!({"x": 0, "y": 0, "width": 100, "height": 100})).unwrap();
            line(&mut e, &b, how(Use::Paint), 50.0);
            assert!(at(&e, 60, 50)[3] > 0.05 && at(&e, 140, 50)[3] == 0.0, "{id} left the selection");
            e.run("select.deselect", json!({})).unwrap();
            let l = e.active().unwrap();
            e.props(l, json!({"locks": {"transparency": true}}), None);
            line(&mut e, &b, How { color: [0.0, 0.0, 1.0], ..how(Use::Paint) }, 50.0);
            assert_eq!(at(&e, 140, 50)[3], 0.0, "{id} ignored the alpha lock");
            assert!(e.notices.is_empty(), "{:?}", e.notices);
        }
    }

    #[test]
    fn symmetry_mirrors_dry_and_wet_strokes() {
        for id in ["digital/opaque", "oil/bristle-flat"] {
            let mut e = Engine::new(blank(200, 100));
            e.run("paint.setSymmetry", json!({"mode": "horizontal"})).unwrap();
            let mut b = brush(id);
            b.settings.size = 16.0;
            line(&mut e, &b, how(Use::Paint), 20.0);
            let hit = |y: i32| (60..140).any(|x| at(&e, x, y)[3] > 0.3);
            assert!(hit(20) && hit(80) && !hit(50), "{id}");
        }
    }

    #[test]
    fn a_mask_takes_strokes() {
        let mut e = Engine::new(blank(200, 100));
        let b = brush("digital/opaque");
        line(&mut e, &b, how(Use::Paint), 50.0);
        e.run("layer.layerMask.revealAll", json!({})).unwrap();
        e.on_mask = true;
        line(&mut e, &b, How { color: [0.0; 3], ..how(Use::Paint) }, 50.0);
        assert!(at(&e, 100, 50)[3] < 0.01, "black on the mask hides the paint: {:?}", at(&e, 100, 50));
        assert!(e.active_layer().unwrap().surface().unwrap().rgba(100, 50)[3] > 0.99, "the paint itself is still there");
    }
}
