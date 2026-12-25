//! How long a pen movement takes to reach the canvas: stroke, composite and texture pixels.
//! `cargo run --release --example latency`

use std::sync::Arc;
use std::time::Instant;

use mypaint::engine::{Engine, blank};
use mypaint::stroke::{How, Stroke, Use};
use photocraft_geom::Rect;
use photocraft_paint::StrokePoint;

fn main() {
    let brushes = mypaint::brush_set::builtin();
    let only = std::env::args().nth(1);
    println!("4000 x 3000 canvas, 5 layers, 60 frames of 4 pen readings each");
    println!("{:<22}{:>8}{:>12}{:>12}{:>12}{:>14}", "brush", "size", "median ms", "95% ms", "worst ms", "stroke alone");
    for (id, size) in [
        ("pencil/sketch-pencil", 6.0),
        ("ink/brush-pen", 34.0),
        ("digital/round", 24.0),
        ("digital/round", 500.0),
        ("airbrush/soft-airbrush", 160.0),
        ("airbrush/soft-airbrush", 800.0),
        ("watercolor/wet-wash", 130.0),
        ("oil/bristle-flat", 60.0),
        ("oil/bristle-flat", 300.0),
        ("mixing/smudge", 50.0),
        ("mixing/smudge", 300.0),
        ("mixing/wet-blender", 300.0),
    ] {
        if only.as_ref().is_some_and(|o| !id.contains(o.as_str())) {
            continue;
        }
        let mut b = brushes.iter().find(|b| b.id == id).expect("a built-in brush").clone();
        b.settings.resize_with_dual_brush(size);
        let mut e = Engine::new(blank(4000, 3000));
        for i in 0..5 {
            if i > 0 {
                e.new_layer();
            }
            let mut d = (**e.doc()).clone();
            let (id, x) = (e.active().expect("a layer"), 500 * i);
            if let Some(s) = d.layer_mut(id).and_then(|l| l.surface_mut()) {
                s.fill_rect(Rect::new(x, 0, x + 2000, 3000), &[0.2 * i as f32, 0.5, 0.9 - 0.15 * i as f32, 0.6]);
            }
            e.commit("Fill", &Arc::new(d), Rect::new(0, 0, 4000, 3000));
        }
        let mut times = Vec::new();
        paint(&mut e, &b, 1500.0, [0.8, 0.3, 0.1], &mut times);
        let at = |k: usize, q: f64| {
            let mut v: Vec<f64> = times.iter().map(|t| t[k]).collect();
            v.sort_by(f64::total_cmp);
            v[((v.len() - 1) as f64 * q) as usize]
        };
        println!("{:<22}{:>8}{:>12.1}{:>12.1}{:>12.1}{:>14.1}", b.name, size, at(0, 0.5), at(0, 0.95), at(0, 1.0), at(1, 0.5));
    }
}

fn paint(e: &mut Engine, b: &mypaint::brushes::Brush, y: f64, color: [f32; 3], times: &mut Vec<[f64; 2]>) {
    let how = How { using: Use::Paint, color, background: [1.0; 3], stabilizer: 0.12, string: false, pigment: true, physical: false, zoom: 1.0 };
    let how = if b.id.starts_with("mixing") { How { using: Use::Blend, ..how } } else { how };
    let p = |i: usize| {
        let t = i as f64 / 240.0;
        StrokePoint { time: i as f64 * 4.0, ..StrokePoint::new(400.0 + 3200.0 * t, y + 200.0 * (t * 9.0).sin(), 0.3 + 0.7 * (t * std::f64::consts::PI).sin() as f32) }
    };
    let mut flat = mypaint::flat::Flat::new(e.doc(), e.active().expect("a layer")).expect("the layer is in the painting");
    let (mut s, _) = Stroke::begin(e, b, how, p(0)).expect("the layer can be painted");
    for f in 0..60 {
        let pts: Vec<_> = (1..=4).map(|i| p(f * 4 + i)).collect();
        let t = Instant::now();
        let r = s.push(&pts).intersect(&e.doc().bounds());
        let drawn = t.elapsed().as_secs_f64() * 1000.0;
        std::hint::black_box(flat.render(s.doc(), r));
        times.push([t.elapsed().as_secs_f64() * 1000.0, drawn]);
    }
    s.commit(e);
}
