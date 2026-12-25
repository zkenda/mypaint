//! Writing the painting for other programs.

use std::path::Path;

use photocraft_doc::Document;
use photocraft_io::ExportOptions;
use serde_json::json;

use crate::paper::Paper;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Png,
    Jpeg,
    Tiff,
    WebP,
    Psd,
}

impl Format {
    pub const ALL: [(Format, &'static str); 5] = [(Self::Png, "PNG"), (Self::Jpeg, "JPEG"), (Self::Tiff, "TIFF"), (Self::WebP, "WebP"), (Self::Psd, "PSD")];

    pub fn label(self) -> &'static str {
        Self::ALL.iter().find(|f| f.0 == self).map_or("PNG", |f| f.1)
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Tiff => "tif",
            Self::WebP => "webp",
            Self::Psd => "psd",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    Srgb,
    DisplayP3,
    AdobeRgb,
}

impl Profile {
    pub const ALL: [(Profile, &'static str); 3] = [(Self::Srgb, "sRGB"), (Self::DisplayP3, "Display P3"), (Self::AdobeRgb, "Adobe RGB")];

    fn key(self) -> &'static str {
        match self {
            Self::Srgb => "srgb",
            Self::DisplayP3 => "display-p3",
            Self::AdobeRgb => "adobe-rgb-compat",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub open: bool,
    pub format: Format,
    /// Include the paper. Without it, clear areas stay transparent.
    pub paper: bool,
    pub quality: u8,
    pub lossless: bool,
    pub scale: f32,
    pub profile: Profile,
}

impl Default for Options {
    fn default() -> Self {
        Self { open: false, format: Format::Png, paper: true, quality: 92, lossless: true, scale: 1.0, profile: Profile::Srgb }
    }
}

/// Write `doc` to `path` in the format its extension names.
pub fn export(doc: &Document, paper: &Paper, path: &Path, o: &Options) -> Result<String, String> {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let mut doc = doc.clone();
    doc.selection = None;
    // JPEG has no transparency, so there is always something behind the paint.
    if o.paper || matches!(ext.as_str(), "jpg" | "jpeg") {
        doc = paper.under(&doc);
    }
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut s = photocraft_engine::Session::new();
    s.add_document(doc, None);
    let mut run = |id: &str, p: serde_json::Value| s.execute(id, p).map(drop).map_err(|e| e.to_string());
    if ext != "pcraft" {
        run("edit.assignProfile", json!({ "profile": "srgb" }))?;
        if o.profile != Profile::Srgb {
            run("edit.convertToProfile", json!({ "profile": o.profile.key() }))?;
        }
    }
    if (o.scale - 1.0).abs() > 1e-3 {
        run("image.imageSize", json!({ "percent": f64::from(o.scale) * 100.0 }))?;
    }
    let doc = s.active().map(|st| st.doc().clone()).ok_or("nothing to export")?;
    let mut opts = ExportOptions::default();
    opts.encode.jpeg_quality = o.quality;
    opts.encode.webp_quality = o.quality;
    opts.encode.webp_lossless = o.lossless;
    let r = photocraft_io::export(&doc, &ext, &opts).map_err(|e| e.to_string())?;
    photocraft_format::atomic_write(path, &r.bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    for w in &r.warnings {
        log::warn!("export: {w}");
    }
    Ok(format!("Saved {name} ({})", size(r.bytes.len())))
}

fn size(n: usize) -> String {
    if n > 1 << 20 { format!("{:.1} MB", n as f64 / f64::from(1 << 20)) } else { format!("{} KB", n.div_ceil(1024)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{Engine, blank};
    use photocraft_geom::Rect;
    use std::sync::Arc;

    /// Two layers: red below, half-clear blue above on "Multiply", with a hole left of x = 20.
    fn painting() -> Document {
        let mut e = Engine::new(blank(120, 80));
        for (c, mode) in [([1.0, 0.0, 0.0, 1.0], "normal"), ([0.0, 0.0, 1.0, 1.0], "multiply")] {
            let id = e.active().unwrap();
            let mut d = (**e.doc()).clone();
            d.layer_mut(id).unwrap().surface_mut().unwrap().fill_rect(Rect::new(20, 0, 120, 80), &c);
            e.commit("Fill", &Arc::new(d), Rect::new(0, 0, 120, 80));
            e.props(id, json!({ "blend": mode, "name": mode }), None);
            if mode == "normal" {
                e.new_layer();
            }
        }
        let top = e.active().unwrap();
        e.props(top, json!({ "opacity": 0.5 }), None);
        assert!(e.notices.is_empty(), "{:?}", e.notices);
        (**e.doc()).clone()
    }

    #[test]
    fn every_format_can_be_read_back() {
        let dir = std::env::temp_dir().join(format!("mypaint-test-export-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let d = painting();
        let want = photocraft_compose::render(&d, d.bounds());
        for (f, name) in Format::ALL {
            let file = dir.join(format!("out.{}", f.extension()));
            export(&d, &Paper::default(), &file, &Options { paper: false, ..Default::default() }).unwrap();
            let (got, _) = crate::app::import(&file).unwrap();
            assert_eq!((got.size.width, got.size.height), (120, 80), "{name}");
            let px = photocraft_compose::render(&got, got.bounds());
            let (a, b) = (px.get(70, 40), want.get(70, 40));
            assert!((0..3).all(|i| (a[i] - b[i]).abs() < 0.03), "{name}: {a:?} for {b:?}");
            if f != Format::Jpeg {
                assert!(px.get(5, 40)[3] < 0.01, "{name} lost the transparency");
            }
            if f == Format::Psd {
                let l: Vec<_> = got.layers.iter().map(|l| (l.name.clone(), l.blend, (l.opacity * 100.0).round())).collect();
                assert_eq!(l[1], ("multiply".to_owned(), photocraft_color::BlendMode::Multiply, 50.0));
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn paper_scale_and_profile_apply() {
        let dir = std::env::temp_dir().join(format!("mypaint-test-export2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("out.png");
        let paper = Paper { color: [0, 255, 0], grain: 0.0, ..Default::default() };
        export(&painting(), &paper, &file, &Options { scale: 0.5, profile: Profile::DisplayP3, ..Default::default() }).unwrap();
        let raw = image::open(&file).unwrap().to_rgb8();
        assert_eq!(raw.dimensions(), (60, 40));
        // sRGB green is a duller green in Display P3's wider space.
        assert!(raw.get_pixel(4, 20).0[0] > 80, "{:?}", raw.get_pixel(4, 20));
        // Read back with its profile it is the same green again.
        let (got, _) = crate::app::import(&file).unwrap();
        let c = photocraft_compose::render(&got, got.bounds()).get(4, 20);
        assert!(c[1] > 0.97 && c[0] < 0.08 && c[2] < 0.08, "{c:?}");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
