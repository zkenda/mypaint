//! Brush tips drawn by code: the shapes a computed round tip cannot give.
//!
//! PhotoCraft's own procedural tips cover chalk, spatter, sponge and the like; the ones here add
//! what a painter's box still misses (knife, dry brush, clouds, hair, foliage).

use std::f32::consts::{PI, TAU};
use std::sync::LazyLock;

use photocraft_paint::GrayTile;
use photocraft_paint::procedural as p;
use photocraft_paint::rng::hash2;

/// Every tip the built-in brushes use, made once and shared.
pub struct Tips {
    pub chalk: GrayTile,
    pub spatter: GrayTile,
    pub fine_spatter: GrayTile,
    pub blot: GrayTile,
    pub ragged: GrayTile,
    pub salt: GrayTile,
    pub bristle: GrayTile,
    pub charcoal: GrayTile,
    pub leaf: GrayTile,
    pub grass: GrayTile,
    pub sponge: GrayTile,
    pub star: GrayTile,
    pub rake: GrayTile,
    pub fine_rake: GrayTile,
    pub flat: GrayTile,
    pub dry_flat: GrayTile,
    pub filbert: GrayTile,
    pub fan: GrayTile,
    pub knife: GrayTile,
    pub square: GrayTile,
    pub cloud: GrayTile,
    pub smoke: GrayTile,
    pub foliage: GrayTile,
    pub rock: GrayTile,
    pub grit: GrayTile,
    pub worn: GrayTile,
    pub flake: GrayTile,
    pub hatch: GrayTile,
    /// Paper tooth, as a repeating texture: fine for pencils, rough for chalk and charcoal.
    pub tooth: GrayTile,
    pub rough_tooth: GrayTile,
}

pub static TIPS: LazyLock<Tips> = LazyLock::new(|| {
    use rayon::prelude::*;
    let make: Vec<fn() -> GrayTile> = vec![
        || p::chalk_tip(96, 1),
        || p::spatter_tip(160, 2, 46),
        || p::spatter_tip(160, 5, 150),
        || p::wet_blot_tip(160, 3, 0.14),
        || p::ragged_disc_tip(128, 4),
        || p::salt_tip(128, 5, 90),
        || bristles(128, 6),
        || p::charcoal_tip(96, 7),
        || p::leaf_tip(96),
        || rooted(&p::grass_tip(160, 8, 14)),
        || p::sponge_tip(160, 9),
        || p::star_tip(64),
        || p::rake_tip(128, 10, 9),
        || p::rake_tip(160, 11, 22),
        || flat(128, 12, 0.5),
        || flat(128, 13, 1.0),
        || filbert(128, 14),
        || fan(160, 15),
        || knife(160, 16),
        || square(64),
        || cloud(192, 17, 1.0),
        || cloud(192, 18, 1.9),
        || foliage(192, 19),
        || rock(128, 20),
        || grit(128, 21, 0.62),
        || grit(128, 22, 0.38),
        || flake(96, 23),
        || hatch(96),
        || tooth(2.1, 24),
        || tooth(4.6, 25),
    ];
    let mut t = make.par_iter().map(|f| f()).collect::<Vec<_>>().into_iter();
    let mut n = || t.next().expect("one tip per field");
    Tips {
        chalk: n(),
        spatter: n(),
        fine_spatter: n(),
        blot: n(),
        ragged: n(),
        salt: n(),
        bristle: n(),
        charcoal: n(),
        leaf: n(),
        grass: n(),
        sponge: n(),
        star: n(),
        rake: n(),
        fine_rake: n(),
        flat: n(),
        dry_flat: n(),
        filbert: n(),
        fan: n(),
        knife: n(),
        square: n(),
        cloud: n(),
        smoke: n(),
        foliage: n(),
        rock: n(),
        grit: n(),
        worn: n(),
        flake: n(),
        hatch: n(),
        tooth: n(),
        rough_tooth: n(),
    }
});

fn step(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Smooth value noise in 0..1.
pub fn noise(x: f32, y: f32, salt: u64) -> f32 {
    let (ix, iy) = (x.floor(), y.floor());
    let (fx, fy) = (step(0.0, 1.0, x - ix), step(0.0, 1.0, y - iy));
    let h = |dx: i32, dy: i32| hash2(ix as i32 + dx, iy as i32 + dy, salt);
    let top = h(0, 0) + (h(1, 0) - h(0, 0)) * fx;
    let low = h(0, 1) + (h(1, 1) - h(0, 1)) * fx;
    top + (low - top) * fy
}

/// Several octaves of [`noise`], still 0..1.
pub fn fractal(x: f32, y: f32, octaves: u32, salt: u64) -> f32 {
    let (mut sum, mut total, mut amp, mut f) = (0.0, 0.0, 1.0, 1.0);
    for o in 0..octaves {
        sum += amp * noise(x * f, y * f, salt + u64::from(o) * 31);
        total += amp;
        amp *= 0.5;
        f *= 2.0;
    }
    sum / total
}

/// Tile coordinates as -1..1 from the middle.
fn unit(n: u32, x: u32, y: u32) -> (f32, f32) {
    let c = n as f32 / 2.0;
    ((x as f32 + 0.5 - c) / c, (y as f32 + 0.5 - c) / c)
}

/// How opaque one dab must be for the ten or so that overlap along a stroke to add up to `tone`.
/// Without this every hair of a brush fills in solid and its streaks disappear.
fn per_dab(tone: f32) -> f32 {
    1.0 - (1.0 - tone.clamp(0.0, 0.995)).powf(0.1)
}

/// How much paint the hair at `v` across the brush carries; `dry` thins it out.
fn hair(v: f32, u: f32, dry: f32, salt: u64) -> f32 {
    let strand = 0.65 * noise(v * 34.0 + 70.0, u * 0.7 + 3.0, salt) + 0.35 * noise(v * 11.0 + 20.0, 4.0, salt + 1);
    1.0 - dry * step(0.4 + 0.12 * (1.0 - dry), 0.62, strand)
}

/// A flat brush seen end-on: a thin band of hairs across the stroke (the stroke runs along x).
fn flat(n: u32, salt: u64, dry: f32) -> GrayTile {
    GrayTile::from_fn(n, n, |x, y| {
        let (u, v) = unit(n, x, y);
        let body = step(1.0, 0.7, u.abs() / 0.34) * step(1.0, 0.95, v.abs());
        per_dab(hair(v, u, dry, salt)) * body
    })
}

/// A round brush of coarse hair.
fn bristles(n: u32, salt: u64) -> GrayTile {
    GrayTile::from_fn(n, n, |x, y| {
        let (u, v) = unit(n, x, y);
        let r = ((u / 0.6).powi(2) + v * v).sqrt();
        per_dab(hair(v, u, 0.8, salt) * step(1.0, 0.75, r))
    })
}

fn filbert(n: u32, salt: u64) -> GrayTile {
    GrayTile::from_fn(n, n, |x, y| {
        let (u, v) = unit(n, x, y);
        let r = ((u / 0.5).powi(2) + v * v).sqrt();
        per_dab(hair(v, u, 0.4, salt) * step(1.0, 0.82, r))
    })
}

/// `t` faded out at its foot, so a row of tufts does not end in a hard edge.
fn rooted(t: &GrayTile) -> GrayTile {
    GrayTile::from_fn(t.width, t.height, |x, y| {
        let foot = (y as f32 + 8.0 * noise(x as f32 / 5.0, 0.0, 77)) / t.height as f32;
        t.get(x, y) * step(0.99, 0.62, foot)
    })
}

/// Paper tooth that repeats without a seam: grains about `size` pixels across.
fn tooth(size: f32, salt: u64) -> GrayTile {
    const N: u32 = 256;
    let cells = (N as f32 / size).round();
    // Noise on a grid that wraps, in two sizes of grain.
    let wrap = |x: f32, y: f32, cells: f32, salt: u64| {
        let (x, y) = (x / N as f32 * cells, y / N as f32 * cells);
        let (ix, iy) = (x.floor(), y.floor());
        let (fx, fy) = (step(0.0, 1.0, x - ix), step(0.0, 1.0, y - iy));
        let h = |dx: f32, dy: f32| hash2((ix + dx).rem_euclid(cells) as i32, (iy + dy).rem_euclid(cells) as i32, salt);
        let top = h(0.0, 0.0) + (h(1.0, 0.0) - h(0.0, 0.0)) * fx;
        let low = h(0.0, 1.0) + (h(1.0, 1.0) - h(0.0, 1.0)) * fx;
        top + (low - top) * fy
    };
    GrayTile::from_fn(N, N, |x, y| {
        let (x, y) = (x as f32, y as f32);
        let v = 0.62 * wrap(x, y, cells, salt) + 0.38 * wrap(x, y, (cells * 2.0).min(N as f32), salt + 9);
        step(0.2, 0.8, v)
    })
}

fn fan(n: u32, salt: u64) -> GrayTile {
    GrayTile::from_fn(n, n, |x, y| {
        let (u, v) = unit(n, x, y);
        // An arc of separate tufts.
        let arc = (u + 0.55 - 0.5 * (1.0 - v * v).max(0.0).sqrt()).abs();
        let tuft = step(0.45, 0.62, noise(v * 13.0 + 3.0, 0.5, salt));
        step(0.16, 0.05, arc) * step(1.0, 0.92, v.abs()) * tuft
    })
}

/// A palette knife's edge: a long thin blade that carries paint unevenly.
fn knife(n: u32, salt: u64) -> GrayTile {
    GrayTile::from_fn(n, n, |x, y| {
        let (u, v) = unit(n, x, y);
        // Broad ridges with a few scratches where the blade touched the canvas.
        let ridge = 0.6 + 0.4 * noise(v * 5.0 + 11.0, u, salt);
        let scratch = step(0.1, 0.24, noise(v * 26.0 + 5.0, 2.0, salt + 3));
        let ragged = 0.13 + 0.05 * noise(v * 22.0, 1.0, salt + 5);
        step(ragged, ragged - 0.05, u.abs()) * step(1.0, 0.97, v.abs()) * per_dab(ridge * scratch)
    })
}

fn square(n: u32) -> GrayTile {
    GrayTile::from_fn(n, n, |x, y| {
        let (u, v) = unit(n, x, y);
        step(1.0, 0.94, u.abs().max(v.abs()))
    })
}

fn cloud(n: u32, salt: u64, stretch: f32) -> GrayTile {
    GrayTile::from_fn(n, n, |x, y| {
        let (u, v) = unit(n, x, y);
        let r = (u * u + v * v).sqrt();
        let f = fractal(u * 2.6 * stretch + 20.0, v * 2.6 + 20.0, 5, salt);
        (step(1.0, 0.0, r + (0.5 - f) * 0.9) * (0.35 + 0.65 * f)).powf(1.3)
    })
}

/// A cluster of leaves pointing every way.
fn foliage(n: u32, salt: u64) -> GrayTile {
    let leaves: Vec<[f32; 5]> = (0..26)
        .map(|i| {
            let h = |k: i32| hash2(i, k, salt);
            let (a, d) = (h(0) * TAU, h(1).sqrt() * 0.68);
            [a.cos() * d, a.sin() * d, h(2) * TAU, 0.14 + 0.16 * h(3), 0.45 + 0.55 * h(4)]
        })
        .collect();
    GrayTile::from_fn(n, n, |x, y| {
        let (u, v) = unit(n, x, y);
        leaves.iter().fold(0.0f32, |best, &[cx, cy, turn, len, tone]| {
            let (dx, dy) = (u - cx, v - cy);
            let (s, c) = turn.sin_cos();
            let (a, b) = ((dx * c + dy * s) / len, (dy * c - dx * s) / len);
            if a.abs() >= 1.0 {
                return best;
            }
            let half = 0.42 * (1.0 - a * a) * (1.0 - 0.3 * a);
            best.max(step(half, half - 0.12, b.abs()) * tone)
        })
    })
}

fn rock(n: u32, salt: u64) -> GrayTile {
    GrayTile::from_fn(n, n, |x, y| {
        let (u, v) = unit(n, x, y);
        let a = v.atan2(u);
        let facet = 0.72 + 0.24 * noise((a + PI) * 1.4, 2.0, salt);
        let r = (u * u + v * v).sqrt();
        let crack = (fractal(u * 4.0 + 8.0, v * 4.0 + 8.0, 4, salt) - 0.5).abs();
        step(facet, facet - 0.08, r) * step(0.0, 0.06, crack) * (0.55 + 0.45 * noise(u * 3.0 + 5.0, v * 3.0, salt + 2))
    })
}

/// A disc broken up by paper tooth; a lower `cover` leaves less of it.
fn grit(n: u32, salt: u64, cover: f32) -> GrayTile {
    GrayTile::from_fn(n, n, |x, y| {
        let (u, v) = unit(n, x, y);
        let r = (u * u + v * v).sqrt();
        let f = 0.55 * hash2(x as i32 / 2, y as i32 / 2, salt) + 0.45 * noise(x as f32 / 5.0, y as f32 / 5.0, salt + 1);
        step(1.0, 0.7, r) * step(1.0 - cover, 1.0 - cover + 0.22, f)
    })
}

fn flake(n: u32, salt: u64) -> GrayTile {
    GrayTile::from_fn(n, n, |x, y| {
        let (u, v) = unit(n, x, y);
        let r = (u * u + v * v).sqrt();
        let wobble = 0.55 + 0.3 * noise((v.atan2(u) + PI) * 1.8, 0.0, salt);
        step(wobble, wobble * 0.35, r)
    })
}

fn hatch(n: u32) -> GrayTile {
    GrayTile::from_fn(n, n, |x, y| {
        let (u, v) = unit(n, x, y);
        let line = ((v * 5.0).rem_euclid(1.0) - 0.5).abs();
        step(0.2, 0.08, line) * step(1.0, 0.8, (u * u + v * v).sqrt())
    })
}

/// A brush tip from a picture: dark is paint on a light or transparent ground.
pub fn from_image(img: &image::DynamicImage) -> GrayTile {
    let img = if img.width().max(img.height()) > 1024 { img.thumbnail(1024, 1024) } else { img.clone() };
    let px = img.to_rgba8();
    let clear = px.pixels().any(|p| p.0[3] < 250);
    GrayTile::from_fn(px.width(), px.height(), |x, y| {
        let [r, g, b, a] = px.get_pixel(x, y).0.map(|v| f32::from(v) / 255.0);
        let ink = 1.0 - (0.3 * r + 0.59 * g + 0.11 * b);
        // A cut-out keeps its shape even when it is white.
        if clear { a * (0.25 + 0.75 * ink) } else { ink }
    })
}
