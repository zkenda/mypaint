//! Draws every built-in brush on one picture: `cargo run --example brush_sheet -- sheet.png`

use egui::Color32;
use mypaint::brushes::preview;
use rayon::prelude::*;

fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| "brushes.png".into());
    let (w, h, cols) = (300u32, 84u32, 5u32);
    let brushes = mypaint::brush_set::builtin();
    let pictures: Vec<_> = brushes.par_iter().map(|b| preview(b, w, h - 12)).collect();
    let rows = (brushes.len() as u32).div_ceil(cols);
    let mut sheet = image::RgbImage::from_pixel(cols * (w + 8), rows * h, image::Rgb([28, 29, 31]));
    for (i, p) in pictures.iter().enumerate() {
        let (x0, y0) = (i as u32 % cols * (w + 8), i as u32 / cols * h);
        for (k, c) in p.pixels.iter().enumerate() {
            let c = Color32::from_rgb(40, 41, 44).blend(*c);
            sheet.put_pixel(x0 + k as u32 % w, y0 + k as u32 / w, image::Rgb([c.r(), c.g(), c.b()]));
        }
    }
    sheet.save(&out).expect("the picture can be written");
    for (i, b) in brushes.iter().enumerate() {
        print!("{:<24}{}", b.name, if i as u32 % cols == cols - 1 { "\n" } else { "" });
    }
    println!("\n{} brushes", brushes.len());
}
