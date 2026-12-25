//! The painting's making, as small pictures taken while it grows, and a timelapse made of them.
//!
//! Frames are JPEGs in one append-only file, each behind its length. A timelapse is a Motion-JPEG
//! AVI: the frames go in as they are, every common player and editor opens it, and no video
//! encoder is needed.

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

use photocraft_doc::Document;

use crate::paper::Paper;

const LONGEST: u32 = 1280;
const FPS: u32 = 30;
const MAX_FRAMES: usize = 20_000;

/// Append the painting as it is now to `file`.
pub fn record(file: &Path, doc: &Document, paper: &Paper) -> Result<(), String> {
    let s = doc.size;
    let k = (f64::from(LONGEST) / f64::from(s.width.max(s.height))).min(1.0);
    let side = |v: u32| ((f64::from(v) * k).round() as u32).max(1);
    let (w, h) = (side(s.width), side(s.height));
    let buf = photocraft_compose::render_reduced(doc, w, h);
    let paper = paper.color.map(|c| f32::from(c) / 255.0);
    let rgb: Vec<u8> =
        buf.px.iter().flat_map(|p| [0, 1, 2].map(|i| ((p[i] * p[3] + paper[i] * (1.0 - p[3])).clamp(0.0, 1.0) * 255.0 + 0.5) as u8)).collect();
    let jpeg = encode(&rgb, w, h)?;
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(file).map_err(|e| e.to_string())?;
    let mut out = (jpeg.len() as u32).to_le_bytes().to_vec();
    out.extend(jpeg);
    f.write_all(&out).map_err(|e| e.to_string())
}

fn encode(rgb: &[u8], w: u32, h: u32) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 88).encode(rgb, w, h, image::ExtendedColorType::Rgb8).map_err(|e| e.to_string())?;
    Ok(out)
}

/// Where each frame of `file` starts and how long it is. A frame cut short by a crash is left out.
fn index(file: &mut std::fs::File) -> std::io::Result<Vec<(u64, u32)>> {
    let end = file.seek(SeekFrom::End(0))?;
    let (mut at, mut out) = (0u64, Vec::new());
    while at + 4 <= end && out.len() < MAX_FRAMES {
        file.seek(SeekFrom::Start(at))?;
        let mut len = [0; 4];
        file.read_exact(&mut len)?;
        let len = u32::from_le_bytes(len);
        if at + 4 + u64::from(len) > end {
            break;
        }
        out.push((at + 4, len));
        at += 4 + u64::from(len);
    }
    Ok(out)
}

pub fn frames(file: &Path) -> usize {
    std::fs::File::open(file).and_then(|mut f| index(&mut f)).map_or(0, |i| i.len())
}

/// Write the frames of `file` as a video of about `seconds` that rests on the finished painting.
pub fn export(file: &Path, to: &Path, seconds: u32) -> Result<String, String> {
    let e = |e: std::io::Error| e.to_string();
    let mut src = std::fs::File::open(file).map_err(|_| "Nothing has been recorded for this page yet")?;
    let all = index(&mut src).map_err(e)?;
    let last = *all.last().ok_or("Nothing has been recorded for this page yet")?;
    let mut read = |(at, len): (u64, u32)| -> Result<Vec<u8>, String> {
        let mut b = vec![0; len as usize];
        src.seek(SeekFrom::Start(at)).and_then(|_| src.read_exact(&mut b)).map_err(e)?;
        Ok(b)
    };
    let final_frame = read(last)?;
    let img = image::load_from_memory(&final_frame).map_err(|e| e.to_string())?;
    // Video sides must be even.
    let size = (img.width().max(2) & !1, img.height().max(2) & !1);
    let want = (seconds.max(1) * FPS) as usize;
    let count = all.len().min(want);
    let mut jpegs = Vec::with_capacity(count + 2 * FPS as usize);
    for i in 0..count {
        let k = if count == 1 { all.len() - 1 } else { i * (all.len() - 1) / (count - 1) };
        jpegs.push(fit(read(all[k])?, size)?);
    }
    // A short recording plays slower instead of flashing past.
    let fps = if all.len() < want { (all.len() as u32 / seconds.max(1)).clamp(6, FPS) } else { FPS };
    let rest = jpegs.last().cloned().unwrap_or_default();
    jpegs.extend(std::iter::repeat_n(rest, 2 * fps as usize));
    let bytes = avi(&jpegs, size, fps);
    photocraft_format::atomic_write(to, &bytes).map_err(e)?;
    Ok(format!("Timelapse saved: {} s", jpegs.len() as u32 / fps))
}

/// `jpeg` at `size`: as it is if it has that size, else centred on white (the canvas was resized).
fn fit(jpeg: Vec<u8>, (w, h): (u32, u32)) -> Result<Vec<u8>, String> {
    let r = image::ImageReader::with_format(std::io::Cursor::new(&jpeg), image::ImageFormat::Jpeg);
    if r.into_dimensions().is_ok_and(|d| d == (w, h)) {
        return Ok(jpeg);
    }
    let img = image::load_from_memory(&jpeg).map_err(|e| e.to_string())?.resize(w, h, image::imageops::FilterType::Triangle).to_rgb8();
    let mut out = image::RgbImage::from_pixel(w, h, image::Rgb([255; 3]));
    image::imageops::overlay(&mut out, &img, i64::from(w - img.width()) / 2, i64::from(h - img.height()) / 2);
    encode(&out, w, h)
}

/// A RIFF chunk: its name, its length and its bytes, padded to an even length.
fn chunk(name: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = name.to_vec();
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(data);
    if data.len() % 2 == 1 {
        out.push(0);
    }
    out
}

fn words(v: &[u32]) -> Vec<u8> {
    v.iter().flat_map(|w| w.to_le_bytes()).collect()
}

fn avi(frames: &[Vec<u8>], (w, h): (u32, u32), fps: u32) -> Vec<u8> {
    let n = frames.len() as u32;
    let biggest = frames.iter().map(Vec::len).max().unwrap_or(0) as u32;
    let main = chunk(b"avih", &words(&[1_000_000 / fps, biggest * fps, 0, 0x10, n, 0, 1, biggest, w, h, 0, 0, 0, 0]));
    let mut head = b"vidsMJPG".to_vec();
    head.extend(words(&[0, 0, 0, 1, fps, 0, n, biggest, u32::MAX, 0, 0, w | h << 16]));
    let mut format = words(&[40, w, h, 1 | 24 << 16]);
    format.extend(b"MJPG");
    format.extend(words(&[w * h * 3, 0, 0, 0, 0]));
    let mut stream = b"strl".to_vec();
    stream.extend(chunk(b"strh", &head));
    stream.extend(chunk(b"strf", &format));
    let mut headers = b"hdrl".to_vec();
    headers.extend(main);
    headers.extend(chunk(b"LIST", &stream));

    let (mut movie, mut table) = (b"movi".to_vec(), Vec::new());
    for f in frames {
        table.extend(b"00dc");
        table.extend(words(&[0x10, movie.len() as u32, f.len() as u32]));
        movie.extend(chunk(b"00dc", f));
    }
    let mut body = b"AVI ".to_vec();
    body.extend(chunk(b"LIST", &headers));
    body.extend(chunk(b"LIST", &movie));
    body.extend(chunk(b"idx1", &table));
    chunk(b"RIFF", &body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recording_becomes_a_video() {
        let dir = std::env::temp_dir().join(format!("mypaint-test-replay-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (src, out) = (dir.join("f"), dir.join("out.avi"));
        assert!(export(&src, &out, 5).is_err());
        for w in [64, 64, 81] {
            record(&src, &crate::engine::blank(w, 48), &Paper::default()).unwrap();
        }
        // A frame a crash cut off.
        std::fs::OpenOptions::new().append(true).open(&src).unwrap().write_all(&[200, 0, 0, 0, 1, 2]).unwrap();
        assert_eq!(frames(&src), 3);
        export(&src, &out, 5).unwrap();
        let b = std::fs::read(&out).unwrap();
        assert_eq!((&b[..4], &b[8..12]), (&b"RIFF"[..], &b"AVI "[..]));
        assert_eq!(u32::from_le_bytes(b[4..8].try_into().unwrap()) as usize, b.len() - 8);
        assert!(b.windows(4).filter(|w| w == b"00dc").count() >= 2 * (3 + 12));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
