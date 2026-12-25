//! Pigment-style color mixing: blue and yellow make green, red and white make pink.
//!
//! A color becomes a ten-band reflectance curve, the curves mix by Kubelka–Munk (absorption over
//! scattering adds up, as it does for real paint), and the mix comes back as RGB. The bands were
//! fitted so that common paint mixes land where a painter expects them; whatever a curve cannot
//! represent is carried along as a residual, so an unmixed color always comes back unchanged.

use std::sync::LazyLock;

const BANDS: usize = 10;
/// The least reflectance a band can have: real pigment is never perfectly black.
const FLOOR: f32 = 0.0436;

/// Reflectance of the red, green and blue primaries in each band.
const UP: [[f32; 3]; BANDS] = [
    [0.05164, 0.0127, 0.93566],
    [0.0291, 0.04461, 0.92629],
    [0.00363, 0.14538, 0.85099],
    [0.00024, 0.37725, 0.62251],
    [0.00006, 0.68247, 0.31747],
    [0.00716, 0.87774, 0.1151],
    [0.52814, 0.45504, 0.01682],
    [0.99428, 0.00566, 0.00006],
    [0.99996, 0.00004, 0.0],
    [1.0, 0.0, 0.0],
];

/// The inverse of [`UP`] (least squares): bands back to linear RGB.
const DOWN: [[f32; BANDS]; 3] = [
    [0.01849, 0.00987, -0.00337, -0.01692, -0.03344, -0.0418, 0.14053, 0.30751, 0.30955, 0.30957],
    [-0.15761, -0.13218, -0.04616, 0.15866, 0.42881, 0.60255, 0.29335, -0.04628, -0.05056, -0.05058],
    [0.35486, 0.34562, 0.29914, 0.17133, 0.00147, -0.10994, -0.07157, 0.00237, 0.00336, 0.00336],
];

/// `f` over 0..=1 as a table: every pixel of a wet stroke needs these curves several times.
struct Curve(Vec<f32>);

impl Curve {
    const N: usize = 2048;

    fn of(f: impl Fn(f32) -> f32) -> Self {
        Self((0..=Self::N + 1).map(|i| f((i as f32 / Self::N as f32).min(1.0))).collect())
    }

    #[inline]
    fn at(&self, x: f32) -> f32 {
        let x = x.clamp(0.0, 1.0) * Self::N as f32;
        let i = x as usize;
        let (a, b) = (self.0[i], self.0[i + 1]);
        a + (b - a) * (x - i as f32)
    }
}

static TO_LINEAR: LazyLock<Curve> = LazyLock::new(|| Curve::of(|c| c.powf(2.2)));
/// Of the square root, since the curve itself is too steep near black for a table.
static FROM_LINEAR_ROOT: LazyLock<Curve> = LazyLock::new(|| Curve::of(|c| c.powf(2.0 / 2.2)));

#[inline]
fn to_linear(c: f32) -> f32 {
    TO_LINEAR.at(c)
}

#[inline]
fn from_linear(c: f32) -> f32 {
    FROM_LINEAR_ROOT.at(c.clamp(0.0, 1.0).sqrt())
}

/// A color prepared for mixing.
#[derive(Clone, Copy, Debug)]
pub struct Paint {
    /// Absorption over scattering, per band.
    ks: [f32; BANDS],
    /// What the bands cannot represent, in linear RGB.
    rest: [f32; 3],
}

impl Paint {
    pub fn new(rgb: [f32; 3]) -> Self {
        let lin = rgb.map(to_linear);
        let mut ks = [0.0; BANDS];
        let mut refl = [0.0; BANDS];
        for i in 0..BANDS {
            let r = (UP[i][0] * lin[0] + UP[i][1] * lin[1] + UP[i][2] * lin[2]).clamp(0.0, 1.0);
            refl[i] = r;
            let r = FLOOR + (1.0 - FLOOR) * r;
            ks[i] = (1.0 - r) * (1.0 - r) / (2.0 * r);
        }
        let back = down(&refl);
        Self { ks, rest: [lin[0] - back[0], lin[1] - back[1], lin[2] - back[2]] }
    }

    /// This paint with `t` (0..1) of `other` stirred in.
    pub fn mix(&self, other: &Paint, t: f32) -> Paint {
        let mut out = *self;
        for (a, b) in out.ks.iter_mut().zip(&other.ks) {
            *a += (b - *a) * t;
        }
        for (a, b) in out.rest.iter_mut().zip(&other.rest) {
            *a += (b - *a) * t;
        }
        out
    }

    pub fn rgb(&self) -> [f32; 3] {
        let mut refl = [0.0; BANDS];
        for (r, k) in refl.iter_mut().zip(&self.ks) {
            let v = 1.0 + k - (k * k + 2.0 * k).sqrt();
            *r = (v - FLOOR) / (1.0 - FLOOR);
        }
        let c = down(&refl);
        [from_linear(c[0] + self.rest[0]), from_linear(c[1] + self.rest[1]), from_linear(c[2] + self.rest[2])]
    }
}

fn down(refl: &[f32; BANDS]) -> [f32; 3] {
    let mut out = [0.0; 3];
    for (o, row) in out.iter_mut().zip(&DOWN) {
        *o = row.iter().zip(refl).map(|(m, r)| m * r).sum();
    }
    out
}

/// One paint that many colors get stirred into, prepared once.
pub struct Stir {
    rgb: [f32; 3],
    paint: Option<Paint>,
}

impl Stir {
    pub fn new(rgb: [f32; 3], pigment: bool) -> Self {
        Self { rgb, paint: pigment.then(|| Paint::new(rgb)) }
    }

    /// `a` with `t` of this paint in it.
    #[inline]
    pub fn stirred(&self, a: [f32; 3], t: f32) -> [f32; 3] {
        let d = [self.rgb[0] - a[0], self.rgb[1] - a[1], self.rgb[2] - a[2]];
        match &self.paint {
            // Between nearly equal colors paint and light mix alike, and most pixels under a brush
            // already have its color.
            Some(p) if t < 0.98 && d.iter().any(|d| d.abs() > 0.02) => Paint::new(a).mix(p, t).rgb(),
            _ => [a[0] + d[0] * t, a[1] + d[1] * t, a[2] + d[2] * t],
        }
    }
}

/// Mix `t` of `b` into `a`: as paint when `pigment`, otherwise as light (plain RGB).
pub fn mix(a: [f32; 3], b: [f32; 3], t: f32, pigment: bool) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return a;
    }
    if t >= 1.0 {
        return b;
    }
    if pigment {
        Paint::new(a).mix(&Paint::new(b), t).rgb()
    } else {
        [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const YELLOW: [f32; 3] = [0.98, 0.85, 0.1];
    const BLUE: [f32; 3] = [0.1, 0.3, 0.75];
    const RED: [f32; 3] = [0.85, 0.12, 0.15];

    #[test]
    fn paints_mix_like_paint() {
        let green = mix(YELLOW, BLUE, 0.5, true);
        assert!(green[1] > green[0] + 0.1 && green[1] > green[2] + 0.05, "blue + yellow: {green:?}");
        let purple = mix(RED, [0.12, 0.15, 0.6], 0.5, true);
        assert!(purple[0] > purple[1] && purple[2] > purple[1], "red + blue: {purple:?}");
        let orange = mix(RED, YELLOW, 0.5, true);
        assert!(orange[0] > orange[1] && orange[1] > orange[2], "red + yellow: {orange:?}");
        // Plain RGB makes the same blue and yellow a grey, which is why this module exists.
        let grey = mix(YELLOW, BLUE, 0.5, false);
        assert!(grey[1] - grey[0] < 0.1);
    }

    #[test]
    fn an_unmixed_color_is_unchanged() {
        for c in [YELLOW, BLUE, RED, [0.0; 3], [1.0; 3], [0.5, 0.5, 0.5], [0.0, 1.0, 0.0]] {
            let back = Paint::new(c).rgb();
            for (a, b) in c.iter().zip(&back) {
                assert!((a - b).abs() < 0.01, "{c:?} came back as {back:?}");
            }
        }
    }
}
