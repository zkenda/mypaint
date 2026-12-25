//! The brush library: built-in and custom brushes, what each one was last set to, favourites,
//! recently used ones, and brush files.

use std::collections::BTreeMap;
use std::path::Path;

use photocraft_engine::brush_cmds::{brush_patch, merge_brush};
use photocraft_paint::BrushSettings;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Category {
    Pencil,
    Ink,
    Charcoal,
    Oil,
    Watercolor,
    Acrylic,
    Pastel,
    Airbrush,
    Digital,
    Texture,
    Natural,
    Mixing,
    Erasers,
    Custom,
}

impl Category {
    pub const ALL: [Category; 14] = [
        Self::Pencil,
        Self::Ink,
        Self::Charcoal,
        Self::Oil,
        Self::Watercolor,
        Self::Acrylic,
        Self::Pastel,
        Self::Airbrush,
        Self::Digital,
        Self::Texture,
        Self::Natural,
        Self::Mixing,
        Self::Erasers,
        Self::Custom,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Pencil => "Pencil",
            Self::Ink => "Ink",
            Self::Charcoal => "Charcoal",
            Self::Oil => "Oil",
            Self::Watercolor => "Watercolor",
            Self::Acrylic => "Acrylic",
            Self::Pastel => "Pastel",
            Self::Airbrush => "Airbrush",
            Self::Digital => "Digital",
            Self::Texture => "Texture",
            Self::Natural => "Natural",
            Self::Mixing => "Mixing",
            Self::Erasers => "Erasers",
            Self::Custom => "My brushes",
        }
    }
}

/// How a brush handles wet paint.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Wet {
    /// How much of its own colour the brush keeps laying down (0 = only moves what is there).
    pub load: f32,
    /// How readily the brush takes up the paint it passes over.
    pub pickup: f32,
    /// Drag the pixels under the brush instead of mixing them to one colour.
    pub smear: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Brush {
    pub id: String,
    pub name: String,
    pub category: Category,
    pub settings: BrushSettings,
    pub wet: Option<Wet>,
    #[serde(default)]
    pub custom: bool,
}

/// What a brush was changed to, as a difference from the original.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Change {
    patch: Value,
    wet: Option<Wet>,
}

/// What the library keeps between runs.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Stored {
    custom: Vec<Brush>,
    changes: BTreeMap<String, Change>,
    favorites: Vec<String>,
    recent: Vec<String>,
}

pub struct Library {
    originals: Vec<Brush>,
    /// The brushes that differ from their original, as last used.
    changed: BTreeMap<String, Brush>,
    pub favorites: Vec<String>,
    pub recent: Vec<String>,
    /// Something needs saving.
    pub dirty: bool,
}

const RECENT: usize = 12;

/// A brush file: any number of brushes as readable JSON.
#[derive(Serialize, Deserialize)]
struct BrushFile {
    format: String,
    version: u32,
    brushes: Vec<Brush>,
}
const FORMAT: &str = "mypaint-brushes";
pub const EXTENSION: &str = "mpbrush";

impl Library {
    pub fn load(path: &Path) -> Self {
        let mut lib = Self { originals: crate::brush_set::builtin(), changed: BTreeMap::new(), favorites: Vec::new(), recent: Vec::new(), dirty: false };
        let stored: Stored = std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).map_err(|e| log::warn!("brush library {}: {e}", path.display())).ok())
            .unwrap_or_default();
        lib.originals.extend(stored.custom);
        for (id, change) in stored.changes {
            let Some(o) = lib.original(&id) else { continue };
            // A change this version cannot apply falls back to the original brush.
            if let Ok(settings) = merge_brush(&o.settings, &change.patch, "brush library") {
                let b = Brush { settings, wet: change.wet, ..o.clone() };
                lib.changed.insert(id, b);
            }
        }
        lib.favorites = stored.favorites.into_iter().filter(|id| lib.original(id).is_some()).collect();
        lib.recent = stored.recent.into_iter().filter(|id| lib.original(id).is_some()).collect();
        if lib.favorites.is_empty() {
            lib.favorites = ["pencil/sketch-pencil", "ink/brush-pen", "oil/bristle-flat", "watercolor/wet-wash", "airbrush/soft-airbrush", "digital/round"]
                .map(String::from)
                .to_vec();
        }
        lib
    }

    pub fn save(&mut self, path: &Path) -> std::io::Result<()> {
        let changes = self
            .changed
            .iter()
            .filter_map(|(id, b)| {
                let o = self.original(id)?;
                Some((id.clone(), Change { patch: brush_patch(&o.settings, &b.settings), wet: b.wet }))
            })
            .collect();
        let stored = Stored {
            custom: self.originals.iter().filter(|b| b.custom).cloned().collect(),
            changes,
            favorites: self.favorites.clone(),
            recent: self.recent.clone(),
        };
        photocraft_format::atomic_write(path, &serde_json::to_vec(&stored)?)?;
        self.dirty = false;
        Ok(())
    }

    /// The brush as it was made, before any adjustment.
    pub fn original(&self, id: &str) -> Option<&Brush> {
        self.originals.iter().find(|b| b.id == id)
    }

    /// The brush as last used.
    pub fn get(&self, id: &str) -> Option<&Brush> {
        self.changed.get(id).or_else(|| self.original(id))
    }

    pub fn is_changed(&self, id: &str) -> bool {
        self.changed.contains_key(id)
    }

    pub fn in_category(&self, c: Category) -> impl Iterator<Item = &Brush> {
        self.originals.iter().filter(move |b| b.category == c).filter_map(|b| self.get(&b.id))
    }

    pub fn all(&self) -> impl Iterator<Item = &Brush> {
        self.originals.iter().filter_map(|b| self.get(&b.id))
    }

    /// Remember `b` as the way its brush is set now.
    pub fn remember(&mut self, b: &Brush) {
        if self.get(&b.id) == Some(b) {
            return;
        }
        if self.original(&b.id) == Some(b) {
            self.changed.remove(&b.id);
        } else if self.original(&b.id).is_some() {
            self.changed.insert(b.id.clone(), b.clone());
        }
        self.dirty = true;
    }

    /// Back to the original settings.
    pub fn reset(&mut self, id: &str) {
        self.dirty |= self.changed.remove(id).is_some();
    }

    pub fn used(&mut self, id: &str) {
        if self.recent.first().is_some_and(|r| r == id) {
            return;
        }
        self.recent.retain(|r| r != id);
        self.recent.insert(0, id.to_owned());
        self.recent.truncate(RECENT);
        self.dirty = true;
    }

    pub fn toggle_favorite(&mut self, id: &str) {
        match self.favorites.iter().position(|f| f == id) {
            Some(i) => drop(self.favorites.remove(i)),
            None => self.favorites.push(id.to_owned()),
        }
        self.dirty = true;
    }

    /// Add `b` as a custom brush under a name and id of its own; returns the id.
    pub fn add_custom(&mut self, mut b: Brush, name: &str) -> String {
        let base = if name.trim().is_empty() { "My brush" } else { name.trim() };
        let mut name = base.to_owned();
        let mut n = 2;
        let id_of = |name: &str| format!("custom/{}", name.to_lowercase().replace(' ', "-"));
        while self.original(&id_of(&name)).is_some() {
            name = format!("{base} {n}");
            n += 1;
        }
        b.id = id_of(&name);
        b.name = name;
        b.category = Category::Custom;
        b.custom = true;
        // The stroke's colour comes from the palette, never from the brush.
        b.settings.color = [0.0, 0.0, 0.0, 1.0];
        let id = b.id.clone();
        self.originals.push(b);
        self.dirty = true;
        id
    }

    /// Delete a custom brush. Built-in ones stay.
    pub fn delete(&mut self, id: &str) {
        if self.original(id).is_some_and(|b| b.custom) {
            self.originals.retain(|b| b.id != id);
            self.changed.remove(id);
            self.favorites.retain(|f| f != id);
            self.recent.retain(|f| f != id);
            self.dirty = true;
        }
    }

    pub fn export(&self, ids: &[String], path: &Path) -> Result<(), String> {
        let brushes: Vec<Brush> = ids.iter().filter_map(|id| self.get(id)).cloned().collect();
        let file = BrushFile { format: FORMAT.into(), version: 1, brushes };
        let bytes = serde_json::to_vec_pretty(&file).map_err(|e| e.to_string())?;
        photocraft_format::atomic_write(path, &bytes).map_err(|e| e.to_string())
    }

    /// Add the brushes of a `.mpbrush` or Photoshop `.abr` file, or make a brush whose tip is a
    /// picture. Returns the new ids.
    pub fn import(&mut self, path: &Path) -> Result<Vec<String>, String> {
        let bytes = photocraft_format::read_file_limited(path, 512 << 20).map_err(|e| e.to_string())?;
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let found: Vec<Brush> = match ext.as_str() {
            EXTENSION | "json" => {
                let f: BrushFile = serde_json::from_slice(&bytes).map_err(|e| format!("not a brush file: {e}"))?;
                if f.format != FORMAT {
                    return Err("not a MyPaint brush file".into());
                }
                f.brushes
            }
            "abr" => import_abr(path)?,
            _ => {
                let img = image::load_from_memory(&bytes).map_err(|e| format!("not a brush or a picture: {e}"))?;
                let mut s = BrushSettings { size: 60.0, spacing: 0.15, ..Default::default() };
                *s.tip = photocraft_paint::TipShape::Sampled(crate::tips::from_image(&img));
                vec![Brush { id: String::new(), name: stem, category: Category::Custom, settings: s, wet: None, custom: true }]
            }
        };
        if found.is_empty() {
            return Err("the file holds no brushes".into());
        }
        Ok(found
            .into_iter()
            .map(|b| {
                let name = b.name.clone();
                self.add_custom(b, &name)
            })
            .collect())
    }
}

/// The brushes of a Photoshop `.abr` file, read by PhotoCraft's importer.
fn import_abr(path: &Path) -> Result<Vec<Brush>, String> {
    use photocraft_engine::preset_store::PresetStoreExt as _;
    let mut s = photocraft_engine::Session::new();
    let r = s.execute("brush.presets.importAbr", serde_json::json!({ "path": path.to_string_lossy() })).map_err(|e| e.to_string())?;
    let group = r.get("group").and_then(Value::as_str).unwrap_or_default().to_owned();
    let presets: Vec<_> = s.tools.presets.iter().filter(|p| p.group == group || p.group.starts_with(&format!("{group}/"))).cloned().collect();
    Ok(presets
        .into_iter()
        .filter_map(|p| {
            let mut settings = p.brush;
            s.load_brush_tips(&mut settings).ok()?;
            Some(Brush { id: String::new(), name: p.name, category: Category::Custom, settings, wet: None, custom: true })
        })
        .collect())
}

/// A sample stroke of `b` in light ink on nothing, for the library and the editor.
pub fn preview(b: &Brush, w: u32, h: u32) -> egui::ColorImage {
    use photocraft_color::PixelFormat;
    use photocraft_geom::Rect;
    use photocraft_paint::StrokePoint;
    use photocraft_raster::Surface;
    let mut s = Surface::new(PixelFormat::RGBA8);
    let mut brush = b.settings.clone();
    // Big brushes shrink to the picture; their grain and second tip shrink with them.
    let most = h as f32 * if brush.scattering.enabled { 0.36 } else { 0.62 };
    let size = brush.size.clamp(1.6, most);
    if brush.texture.enabled {
        brush.texture.scale = (brush.texture.scale * (size / brush.size).max(0.35)).max(0.1);
    }
    brush.resize_with_dual_brush(size);
    brush.mode = photocraft_color::BlendMode::Normal;
    brush.smoothing.enabled = false;
    brush.seed = 11;
    brush.color = [0.93, 0.93, 0.95, 1.0];
    brush.build_up = false;
    let (fw, fh) = (f64::from(w), f64::from(h));
    let points: Vec<StrokePoint> = (0..=48)
        .map(|i| {
            let t = f64::from(i) / 48.0;
            let mut p = StrokePoint::new(
                fw * (0.09 + 0.82 * t),
                fh * (0.5 - 0.21 * (t * std::f64::consts::TAU).sin()),
                ((t * std::f64::consts::PI).sin().powf(0.8) as f32).clamp(0.04, 1.0),
            );
            p.tilt_x = 25.0;
            p.time = t * 600.0;
            p
        })
        .collect();
    let area = Rect::new(0, 0, w as i32, h as i32);
    match b.wet {
        Some(wet) => {
            // Something to mix: two bands of colour the brush is dragged across.
            let band = |s: &mut Surface, x0: f64, x1: f64, c: [f32; 4]| {
                s.fill_rect(Rect::new((fw * x0) as i32, (fh * 0.14) as i32, (fw * x1) as i32, (fh * 0.86) as i32), &c);
            };
            band(&mut s, 0.24, 0.36, [0.93, 0.68, 0.2, 1.0]);
            band(&mut s, 0.56, 0.68, [0.25, 0.5, 0.86, 1.0]);
            crate::mix::render(&mut s, &brush, wet, &points, area);
        }
        None => {
            photocraft_paint::render_stroke_clipped(&mut s, &brush, &points, None, false, 1.0, Some(area));
        }
    }
    let mut px = vec![[0u8; 4]; (w * h) as usize];
    s.read_rgba8_into(area, &mut px);
    let px = px.iter().map(|p| egui::Color32::from_rgba_unmultiplied(p[0], p[1], p[2], p[3])).collect();
    egui::ColorImage::new([w as usize, h as usize], px)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library() -> Library {
        Library::load(Path::new("/nonexistent/brushes.json"))
    }

    #[test]
    fn the_set_is_large_and_every_brush_is_its_own() {
        let lib = library();
        let ids: std::collections::HashSet<_> = lib.all().map(|b| b.id.as_str()).collect();
        assert_eq!(ids.len(), lib.all().count(), "two brushes share an id");
        assert!((100..=160).contains(&ids.len()), "{} brushes", ids.len());
        for c in Category::ALL.into_iter().filter(|c| *c != Category::Custom) {
            assert!(lib.in_category(c).count() >= 4, "{c:?} is nearly empty");
        }
        assert!(lib.favorites.iter().all(|f| lib.get(f).is_some()), "a default favourite does not exist");
    }

    #[test]
    fn every_brush_leaves_a_mark() {
        use rayon::prelude::*;
        let blank: Vec<String> = library()
            .all()
            .collect::<Vec<_>>()
            .par_iter()
            .filter(|b| preview(b, 160, 44).pixels.iter().filter(|p| p.a() > 24).count() < 40)
            .map(|b| b.name.clone())
            .collect();
        assert!(blank.is_empty(), "these brushes paint (almost) nothing: {blank:?}");
    }

    #[test]
    fn a_changed_brush_is_remembered_and_can_be_restored() {
        let dir = tempdir("memory");
        let file = dir.join("brushes.json");
        let mut lib = Library::load(&file);
        let mut b = lib.get("ink/g-pen").unwrap().clone();
        b.settings.size = 77.0;
        b.settings.smoothing.amount = 0.4;
        lib.remember(&b);
        let id = lib.add_custom(b.clone(), "Mine");
        lib.save(&file).unwrap();

        let mut lib = Library::load(&file);
        assert_eq!(lib.get("ink/g-pen").unwrap().settings.size, 77.0);
        assert_eq!(lib.get("ink/g-pen").unwrap().settings.tip, b.settings.tip);
        assert_eq!(lib.get(&id).unwrap().name, "Mine");
        lib.reset("ink/g-pen");
        assert_eq!(lib.get("ink/g-pen").unwrap().settings.size, 14.0);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn brushes_survive_a_brush_file() {
        let dir = tempdir("export");
        let file = dir.join("set.mpbrush");
        let mut lib = library();
        lib.export(&["oil/filbert".into(), "watercolor/wet-wash".into()], &file).unwrap();
        let ids = lib.import(&file).unwrap();
        assert_eq!(ids.len(), 2);
        let (a, b) = (lib.get("oil/filbert").unwrap(), lib.get(&ids[0]).unwrap());
        assert_eq!((&a.settings, a.wet), (&b.settings, b.wet));
        assert!(lib.import(&dir.join("missing.mpbrush")).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    pub fn tempdir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("mypaint-test-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }
}
