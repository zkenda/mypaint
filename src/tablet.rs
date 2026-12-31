//! The pen: samples from PhotoCraft's tablet readers, shaped by the user's pressure curve, and
//! what the diagnostics show about them.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use craft_tablet::{Reading, Sample};
use photocraft_paint::ResponseCurve;
use serde::{Deserialize, Serialize};

/// One pen reading, in degrees and 0..1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pen {
    pub pressure: f32,
    pub tilt: [f32; 2],
    pub rotation: f32,
    pub has_rotation: bool,
    pub eraser: bool,
    pub wheel: Option<f32>,
}

impl From<Reading> for Pen {
    fn from(r: Reading) -> Self {
        let s: Sample = r.sample;
        let ok = |v: f32, d: f32| if v.is_finite() { v } else { d };
        Self {
            pressure: ok(s.pressure, 1.0).clamp(0.0, 1.0),
            tilt: s.tilt.map(|t| ok(t.to_degrees(), 0.0).clamp(-90.0, 90.0)),
            rotation: ok(s.rotation.to_degrees(), 0.0).rem_euclid(360.0),
            has_rotation: s.rotation.is_finite() && r.rotation_available != Some(false),
            eraser: s.eraser,
            wheel: s.wheel,
        }
    }
}

#[derive(Default)]
struct Shared {
    now: Option<Pen>,
    /// Readings since the last frame.
    fresh: Vec<Pen>,
    times: VecDeque<Instant>,
    seen: Seen,
}

/// What the tablet has shown it can do.
#[derive(Clone, Copy, Debug, Default)]
pub struct Seen {
    pub pen: bool,
    pub tilt: bool,
    pub rotation: bool,
    pub eraser: bool,
    pub wheel: bool,
    pub lightest: Option<f32>,
    pub hardest: f32,
}

/// The pen as its reader thread last reported it.
#[derive(Clone, Default)]
pub struct Feed(Arc<Mutex<Shared>>);

impl Feed {
    fn lock(&self) -> std::sync::MutexGuard<'_, Shared> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn set(&self, pen: Option<Pen>) {
        let mut s = self.lock();
        s.now = pen;
        let Some(p) = pen else { return };
        if s.fresh.len() < 4096 {
            s.fresh.push(p);
        }
        let now = Instant::now();
        s.times.push_back(now);
        while s.times.front().is_some_and(|t| now.duration_since(*t).as_secs_f32() > 1.0) {
            s.times.pop_front();
        }
        let seen = &mut s.seen;
        seen.pen = true;
        seen.tilt |= p.tilt.iter().any(|t| t.abs() > 0.5);
        seen.rotation |= p.has_rotation && p.rotation != 0.0;
        seen.eraser |= p.eraser;
        seen.wheel |= p.wheel.is_some();
        if p.pressure > 0.0 {
            seen.lightest = Some(seen.lightest.map_or(p.pressure, |l| l.min(p.pressure)));
            seen.hardest = seen.hardest.max(p.pressure);
        }
    }

    pub fn now(&self) -> Option<Pen> {
        self.lock().now
    }

    /// The readings since the last call, oldest first.
    pub fn take(&self) -> Vec<Pen> {
        std::mem::take(&mut self.lock().fresh)
    }

    pub fn seen(&self) -> Seen {
        self.lock().seen
    }

    /// Readings a second, over the last second.
    pub fn rate(&self) -> usize {
        let s = self.lock();
        s.times.iter().filter(|t| t.elapsed().as_secs_f32() <= 1.0).count()
    }
}

/// Start reading the pen of the app's window into `feed`.
pub fn start(cc: &eframe::CreationContext<'_>, feed: &Feed, wintab: bool) -> craft_tablet::egui::Tablet {
    let feed = feed.clone();
    let options = craft_tablet::egui::Options::new("mypaint").wintab(wintab).reading_sink(move |r| feed.set(r.map(Pen::from)));
    craft_tablet::egui::Tablet::start(&cc.egui_ctx, cc.winit_window().cloned(), options)
}

/// How the app reads the pen, from the user's settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PenSettings {
    /// Points of the pressure curve, from no pressure to full.
    pub curve: Vec<[f32; 2]>,
    /// The reading that counts as full pressure: a pen may never get near the most it promises.
    pub full: f32,
    pub touch: Touch,
    /// Windows: read the tablet through WinTab instead of Windows Ink.
    pub wintab: bool,
    /// Flipping the pen to its eraser end erases.
    pub eraser_tip: bool,
    /// Vary a mouse stroke's pressure with its speed.
    pub mouse_pressure: bool,
}

/// What fingers do on the canvas.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Touch {
    /// Fingers never paint: they move, zoom and turn the canvas. A resting palm does nothing
    /// while the pen is near.
    Navigate,
    /// One finger paints, two move the canvas.
    Paint,
    Ignore,
}

impl Default for PenSettings {
    fn default() -> Self {
        Self { curve: CURVES[1].1.to_vec(), full: 1.0, touch: Touch::Navigate, wintab: false, eraser_tip: true, mouse_pressure: false }
    }
}

/// Ready-made pressure curves.
pub const CURVES: [(&str, &[[f32; 2]]); 4] = [
    ("Soft", &[[0.0, 0.0], [0.3, 0.55], [0.7, 0.9], [1.0, 1.0]]),
    ("Linear", &[[0.0, 0.0], [0.33, 0.33], [0.67, 0.67], [1.0, 1.0]]),
    ("Firm", &[[0.0, 0.0], [0.35, 0.18], [0.7, 0.5], [1.0, 1.0]]),
    ("S-curve", &[[0.0, 0.0], [0.3, 0.12], [0.7, 0.88], [1.0, 1.0]]),
];

/// Below this a pen has too few steps left to tell a light press from a hard one.
const LEAST_FULL: f32 = 0.01;

impl PenSettings {
    pub fn response(&self) -> ResponseCurve {
        ResponseCurve::new(&self.curve)
    }

    /// A pen's reading as a share of full pressure, before the curve.
    pub fn share(&self, reading: f32) -> f32 {
        (reading / self.full.clamp(LEAST_FULL, 1.0)).clamp(0.0, 1.0)
    }

    /// Make the hand's hardest press full pressure, a little early so that it takes no straining.
    pub fn fit(&mut self, hardest: f32) {
        self.full = (hardest * 0.9).clamp(LEAST_FULL, 1.0);
    }
}

/// The readings for `n` pointer moves of one frame. The pen reports pressure on its own schedule
/// (often faster than positions arrive), so readings are spread evenly over the moves instead of
/// giving a whole frame the newest one, which would show as steps in the stroke.
pub fn spread(readings: &[Pen], last: Option<Pen>, n: usize) -> Vec<Option<Pen>> {
    if readings.is_empty() {
        return vec![last; n];
    }
    (0..n)
        .map(|i| {
            let at = (i + 1) as f32 / n as f32 * readings.len() as f32 - 1.0;
            let lo = at.floor();
            let get = |k: f32| if k < 0.0 { last.unwrap_or(readings[0]) } else { readings[(k as usize).min(readings.len() - 1)] };
            let (a, b, t) = (get(lo), get(lo + 1.0), at - lo);
            let mix = |x: f32, y: f32| x + (y - x) * t;
            Some(Pen { pressure: mix(a.pressure, b.pressure), tilt: [mix(a.tilt[0], b.tilt[0]), mix(a.tilt[1], b.tilt[1])], ..b })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pen(pressure: f32) -> Pen {
        Pen { pressure, ..Default::default() }
    }

    #[test]
    fn pressure_ramps_through_a_frame() {
        let got: Vec<f32> = spread(&[pen(0.4), pen(0.6), pen(0.8)], Some(pen(0.2)), 6).iter().map(|p| p.unwrap().pressure).collect();
        assert!(got.windows(2).all(|w| w[1] > w[0]), "{got:?}");
        assert!((got[5] - 0.8).abs() < 1e-6, "the last move takes the newest reading");
        let few: Vec<f32> = spread(&[pen(0.4), pen(0.6), pen(0.8), pen(1.0)], None, 2).iter().map(|p| p.unwrap().pressure).collect();
        assert_eq!(few, [0.6, 1.0]);
        assert_eq!(spread(&[], None, 2), [None, None], "a mouse has no pressure");
    }

    #[test]
    fn the_feed_notices_what_the_pen_can_do() {
        let f = Feed::default();
        f.set(Some(Pen { pressure: 0.3, tilt: [20.0, 0.0], eraser: true, ..Default::default() }));
        f.set(None);
        let s = f.seen();
        assert!(s.pen && s.tilt && s.eraser && !s.rotation);
        assert_eq!((f.take().len(), f.take().len(), f.now()), (1, 0, None));
    }

    #[test]
    fn a_pen_that_stays_low_is_stretched_to_its_hardest_press() {
        let mut s = PenSettings::default();
        assert_eq!([0.0, 0.3, 1.0].map(|p| s.share(p)), [0.0, 0.3, 1.0], "nothing changes until it is asked for");
        s.fit(0.08);
        assert_eq!((s.share(0.0), s.share(0.08)), (0.0, 1.0));
        assert!((s.share(0.036) - 0.5).abs() < 1e-3);
        s.fit(1.0);
        assert_eq!(s.share(1.0), 1.0);
        for odd in [0.0, -1.0, 5.0] {
            s.full = odd;
            assert!((0.0..=1.0).contains(&s.share(0.5)), "{odd} in the settings file");
        }
    }

    #[test]
    fn preset_curves_start_at_nothing_and_end_at_full() {
        for (name, c) in CURVES {
            let r = ResponseCurve::new(c);
            assert!(r.eval(0.0) < 0.01 && r.eval(1.0) > 0.99, "{name}");
            assert!((0..20).all(|i| r.eval(i as f32 / 20.0) <= r.eval((i + 1) as f32 / 20.0) + 1e-4), "{name} dips");
        }
    }
}
