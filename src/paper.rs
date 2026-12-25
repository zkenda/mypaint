//! The paper under the painting: a colour and a surface texture.
//!
//! The paper is not a layer. It shows through wherever the painting is clear, its grain lies over
//! the paint, and it can be left out of an export to keep the transparency.

use std::sync::OnceLock;

use egui::{Color32, ColorImage};
use photocraft_doc::{Document, Layer, LayerContent};
use photocraft_geom::Rect;
use photocraft_raster::Surface;
use serde::{Deserialize, Serialize};

use crate::tips::{fractal, noise};

/// The side of a texture tile, which repeats without a seam.
pub const SIDE: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Texture {
    Smooth,
    Drawing,
    ColdPress,
    Rough,
    Canvas,
    Laid,
}

impl Texture {
    pub const ALL: [(Texture, &'static str); 6] = [
        (Self::Smooth, "Smooth"),
        (Self::Drawing, "Drawing paper"),
        (Self::ColdPress, "Watercolor paper"),
        (Self::Rough, "Rough paper"),
        (Self::Canvas, "Canvas"),
        (Self::Laid, "Laid paper"),
    ];

    /// Light on the surface, -1 (shade) to 1 (lit), row by row.
    fn relief(self) -> Option<&'static [f32]> {
        static MADE: [OnceLock<Vec<f32>>; 6] = [const { OnceLock::new() }; 6];
        if self == Self::Smooth {
            return None;
        }
        let i = Self::ALL.iter().position(|(t, _)| *t == self)?;
        Some(MADE[i].get_or_init(|| relief(self)))
    }

    /// The grain as a picture to lay over the painting: shade in black, light in white.
    pub fn overlay(self) -> Option<ColorImage> {
        let r = self.relief()?;
        let px = r
            .iter()
            .map(|v| {
                let a = (v.abs() * 255.0) as u8;
                if *v < 0.0 { Color32::from_black_alpha(a) } else { Color32::from_white_alpha(a) }
            })
            .collect();
        Some(ColorImage::new([SIDE; 2], px))
    }
}

fn relief(t: Texture) -> Vec<f32> {
    use rayon::prelude::*;
    let n = SIDE as f32;
    // Noise that wraps around the tile: blend it with itself shifted by one tile.
    let wrap = |x: f32, y: f32, f: &dyn Fn(f32, f32) -> f32| {
        let (u, v) = (x / n, y / n);
        f(x, y) * (1.0 - u) * (1.0 - v) + f(x - n, y) * u * (1.0 - v) + f(x, y - n) * (1.0 - u) * v + f(x - n, y - n) * u * v
    };
    let height = |x: f32, y: f32| -> f32 {
        match t {
            Texture::Smooth => 0.0,
            Texture::Drawing => wrap(x, y, &|x, y| fractal(x / 3.2 + 900.0, y / 3.2 + 900.0, 3, 41)),
            Texture::ColdPress => wrap(x, y, &|x, y| fractal(x / 11.0 + 900.0, y / 11.0 + 900.0, 3, 42)) * 2.6,
            Texture::Rough => wrap(x, y, &|x, y| fractal(x / 22.0 + 900.0, y / 22.0 + 900.0, 4, 43)) * 5.0,
            Texture::Canvas => {
                let p = std::f32::consts::TAU / 8.0;
                let over = ((x / 8.0).floor() as i32 + (y / 8.0).floor() as i32) % 2 == 0;
                let thread = if over { (y * p / 2.0).sin().abs() } else { (x * p / 2.0).sin().abs() };
                thread * 1.6 + wrap(x, y, &|x, y| noise(x / 5.0 + 900.0, y / 5.0 + 900.0, 44)) * 0.7
            }
            Texture::Laid => (y * std::f32::consts::TAU / 8.0).sin() * 0.45 + wrap(x, y, &|x, y| fractal(x / 5.0 + 900.0, y / 2.5 + 900.0, 3, 45)) * 1.2,
        }
    };
    let h: Vec<f32> = (0..SIDE * SIDE).into_par_iter().map(|i| height((i % SIDE) as f32, (i / SIDE) as f32)).collect();
    let at = |x: usize, y: usize| h[(y % SIDE) * SIDE + x % SIDE];
    (0..SIDE * SIDE)
        .into_par_iter()
        .map(|i| {
            let (x, y) = (i % SIDE, i / SIDE);
            // Lit from the top left.
            let slope = at(x + 1, y) + at(x, y + 1) - 2.0 * at(x, y);
            (slope * 1.3).clamp(-1.0, 1.0)
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Paper {
    pub color: [u8; 3],
    pub texture: Texture,
    /// How strongly the grain shows, 0..1.
    pub grain: f32,
}

impl Default for Paper {
    fn default() -> Self {
        Self { color: [255, 255, 255], texture: Texture::Drawing, grain: 0.12 }
    }
}

/// Paper colours to pick from.
pub const COLORS: [(&str, [u8; 3]); 8] = [
    ("White", [255, 255, 255]),
    ("Ivory", [250, 245, 232]),
    ("Cream", [241, 230, 206]),
    ("Kraft", [196, 164, 124]),
    ("Grey", [160, 160, 160]),
    ("Blue grey", [128, 142, 156]),
    ("Slate", [58, 62, 68]),
    ("Black", [18, 18, 20]),
];

impl Paper {
    pub fn color32(&self) -> Color32 {
        Color32::from_rgb(self.color[0], self.color[1], self.color[2])
    }

    /// `doc` with this paper as real layers: the colour below everything and the grain on top.
    pub fn under(&self, doc: &Document) -> Document {
        let mut d = doc.clone();
        let mut s = Surface::new(d.pixel_format());
        let [r, g, b] = self.color.map(|c| f32::from(c) / 255.0);
        s.fill_rect(d.bounds(), &[r, g, b, 1.0]);
        d.layers.insert(0, Layer::new("Paper", LayerContent::Raster(s)));
        if let Some(relief) = self.texture.relief().filter(|_| self.grain > 0.0) {
            let mut s = Surface::new(d.pixel_format());
            let all = d.bounds();
            let mut y = 0;
            while y < all.y1 {
                let band = Rect::new(0, y, all.x1, (y + 64).min(all.y1));
                let mut px = Vec::with_capacity(band.width() as usize * band.height() as usize * 4);
                for y in band.y0..band.y1 {
                    for x in 0..band.x1 {
                        let v = relief[(y as usize % SIDE) * SIDE + x as usize % SIDE];
                        let c = if v < 0.0 { 0.0 } else { 1.0 };
                        px.extend([c, c, c, v.abs() * self.grain]);
                    }
                }
                s.write_region_par(band, &px);
                y = band.y1;
            }
            d.layers.push(Layer::new("Paper grain", LayerContent::Raster(s)));
        }
        d
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn textures_repeat_without_a_seam() {
        for (t, name) in Texture::ALL.into_iter().filter(|(t, _)| *t != Texture::Smooth) {
            let r = t.relief().unwrap();
            let row = |y: usize| &r[y * SIDE..(y + 1) * SIDE];
            let step = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| (a - b).abs()).sum::<f32>() / SIDE as f32;
            // Canvas and laid paper have real lines, so the seam is compared to the worst inner step.
            let inner = (0..SIDE - 1).map(|y| step(row(y), row(y + 1))).fold(0.0, f32::max);
            assert!(step(row(SIDE - 1), row(0)) <= inner * 1.5 + 0.02, "{name} has a seam");
            assert!(r.iter().any(|v| *v > 0.05) && r.iter().any(|v| *v < -0.05), "{name} is flat");
        }
    }

    #[test]
    fn paper_fills_an_empty_painting() {
        let d = Paper { color: [200, 100, 50], grain: 0.0, ..Default::default() }.under(&crate::engine::blank(16, 16));
        let c = photocraft_compose::render(&d, d.bounds()).get(8, 8);
        assert!((c[0] - 200.0 / 255.0).abs() < 0.01 && c[3] > 0.99, "{c:?}");
    }
}
