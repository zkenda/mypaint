//! The sketchbook on disk.
//!
//! Every page is a folder with the painting (`painting.pcraft`, PhotoCraft's layered format), the
//! copy before it, the undo history, dated versions and the replay. Saving happens on a thread of
//! its own a moment after each stroke, so there is no unsaved state for a crash to lose: starting
//! the app after one simply opens the page as it was.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use photocraft_doc::{Document, Layer, LayerContent, LayerId};
use photocraft_format::{LoadOptions, PcraftWriter, SaveOptions, atomic_write};
use photocraft_ops::{History, LayerTarget};
use serde::{Deserialize, Serialize};

use crate::paper::Paper;
use crate::perspective::Perspective;
use crate::view::View;

const PAINTING: &str = "painting.pcraft";
const BACKUP: &str = "painting.before.pcraft";
const UNDO: &str = "undo.pcraft";
const UNDO_INFO: &str = "undo.json";
const PAGE: &str = "page.json";
const THUMB: &str = "thumb.png";
const VERSIONS: &str = "versions";
pub const REPLAY: &str = "replay.frames";

/// Undo steps kept on disk between runs.
const SAVED_UNDO: usize = 40;
/// How old the backup may get before the next save renews it.
const BACKUP_EVERY: Duration = Duration::from_secs(300);

/// What a page remembers besides its pixels.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Page {
    pub name: String,
    pub paper: Paper,
    pub view: Option<View>,
    pub active_layer: Option<u64>,
    pub references: Vec<Reference>,
    /// Once it was set up.
    pub perspective: Option<Perspective>,
    /// Seconds spent painting.
    pub worked: f64,
}

impl Default for Page {
    fn default() -> Self {
        Self { name: "Untitled".into(), paper: Paper::default(), view: None, active_layer: None, references: Vec::new(), perspective: None, worked: 0.0 }
    }
}

/// A picture on the reference board, in board units.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reference {
    /// File name in the page's folder.
    pub file: String,
    pub pos: [f32; 2],
    pub width: f32,
}

/// A page as opened from disk.
pub struct Opened {
    pub doc: Document,
    pub page: Page,
    pub history: Vec<Step>,
    /// Something was wrong and an older copy was used.
    pub warning: Option<String>,
}

/// One undo step: the painting before it, and what the step was called.
#[derive(Clone)]
pub struct Step {
    pub label: String,
    pub before: Arc<Document>,
    pub active: Option<LayerId>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Book {
    pages: Vec<String>,
    current: Option<String>,
}

pub struct Sketchbook {
    dir: PathBuf,
    book: Book,
}

/// The folder with everything the app keeps. `MYPAINT_DATA` moves it.
pub fn data_dir() -> PathBuf {
    std::env::var_os("MYPAINT_DATA").map(PathBuf::from).or_else(|| dirs::data_dir().map(|d| d.join("mypaint"))).unwrap_or_else(|| "mypaint-data".into())
}

impl Sketchbook {
    pub fn open(data: &Path) -> Self {
        let dir = data.join("pages");
        let _ = std::fs::create_dir_all(&dir);
        let mut book: Book = read_json(&dir.join("book.json")).unwrap_or_default();
        // Trust the folders over the list, so a lost list never hides a painting.
        let mut found: Vec<String> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().join(PAINTING).exists() || e.path().join(BACKUP).exists())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        found.sort();
        book.pages.retain(|p| found.contains(p));
        for p in found {
            if !book.pages.contains(&p) {
                book.pages.push(p);
            }
        }
        Self { dir, book }
    }

    pub fn pages(&self) -> &[String] {
        &self.book.pages
    }

    pub fn current(&self) -> Option<&str> {
        self.book.current.as_deref().filter(|c| self.book.pages.iter().any(|p| p == c))
    }

    pub fn dir_of(&self, id: &str) -> PathBuf {
        self.dir.join(id)
    }

    pub fn info(&self, id: &str) -> Page {
        read_json(&self.dir_of(id).join(PAGE)).unwrap_or_default()
    }

    pub fn thumbnail(&self, id: &str) -> Option<image::RgbaImage> {
        image::open(self.dir_of(id).join(THUMB)).ok().map(|i| i.to_rgba8())
    }

    /// Add a page after the current one and make it current. Its painting is written by the first save.
    pub fn add(&mut self) -> String {
        let mut id = stamp(SystemTime::now());
        while self.dir_of(&id).exists() {
            id.push('b');
        }
        let _ = std::fs::create_dir_all(self.dir_of(&id));
        let at = self.current().and_then(|c| self.book.pages.iter().position(|p| p == c)).map_or(self.book.pages.len(), |i| i + 1);
        self.book.pages.insert(at, id.clone());
        self.set_current(&id);
        id
    }

    pub fn set_current(&mut self, id: &str) {
        self.book.current = Some(id.to_owned());
        self.save_book();
    }

    /// The page `by` places from the current one.
    pub fn neighbour(&self, by: isize) -> Option<String> {
        let i = self.book.pages.iter().position(|p| Some(p.as_str()) == self.current())?;
        self.book.pages.get(i.checked_add_signed(by)?).cloned()
    }

    /// Take a page out of the book. Its folder goes to `removed`, from where it can be brought back.
    pub fn remove(&mut self, id: &str) -> std::io::Result<()> {
        let bin = self.dir.parent().unwrap_or(&self.dir).join("removed");
        std::fs::create_dir_all(&bin)?;
        std::fs::rename(self.dir_of(id), bin.join(id))?;
        self.book.pages.retain(|p| p != id);
        self.save_book();
        Ok(())
    }

    fn save_book(&self) {
        if let Err(e) = write_json(&self.dir.join("book.json"), &self.book) {
            log::error!("sketchbook: {e}");
        }
    }
}

/// Read a page, falling back to its backup and then to its versions, newest first.
pub fn load_page(dir: &Path) -> Result<Opened, String> {
    let page: Page = read_json(&dir.join(PAGE)).unwrap_or_default();
    let mut tries = vec![dir.join(PAINTING), dir.join(BACKUP)];
    tries.extend(versions(dir).into_iter().map(|v| v.path));
    let mut warning = None;
    for path in tries.iter().filter(|p| p.exists()) {
        match photocraft_format::load_path(path) {
            Ok(doc) => {
                let history = if warning.is_none() { load_history(dir, &doc).unwrap_or_default() } else { Vec::new() };
                return Ok(Opened { doc, page, history, warning });
            }
            Err(e) => {
                log::error!("{}: {e}", path.display());
                warning = Some("The last save could not be read, so an earlier copy was opened".to_owned());
            }
        }
    }
    Err("this page has no readable painting".into())
}

/// A dated copy of a page.
#[derive(Clone, Debug, PartialEq)]
pub struct Version {
    pub path: PathBuf,
    pub stamp: String,
    pub note: String,
}

/// The versions of the page in `dir`, newest first.
pub fn versions(dir: &Path) -> Vec<Version> {
    let mut out: Vec<Version> = std::fs::read_dir(dir.join(VERSIONS))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            let name = path.file_name()?.to_str()?.strip_suffix(".pcraft")?.to_owned();
            let (stamp, note) = name.split_once(' ').unwrap_or((&name, ""));
            Some(Version { stamp: stamp.to_owned(), note: note.to_owned(), path })
        })
        .collect();
    out.sort_by(|a, b| b.stamp.cmp(&a.stamp));
    out
}

/// Work for the saving thread.
pub enum Job {
    /// `painting` is false when only what the page remembers besides its pixels changed.
    Save { dir: PathBuf, doc: Arc<Document>, painting: bool, page: Box<Page>, history: Option<Vec<Step>> },
    Version { dir: PathBuf, doc: Arc<Document>, note: String },
    Frame { dir: PathBuf, doc: Arc<Document>, paper: Paper },
    /// Run something slow (an export) without holding up the canvas; its result is shown.
    Run(Box<dyn FnOnce() -> Result<String, String> + Send>),
    /// Reply once everything before this is done.
    Sync(Sender<()>),
}

pub enum Done {
    Saved(Result<(), String>),
    Note(Result<String, String>),
}

/// The saving thread.
pub struct Saver {
    jobs: Sender<Job>,
    done: Receiver<Done>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Saver {
    pub fn start(wake: impl Fn() + Send + 'static) -> Self {
        let (jobs, inbox) = channel::<Job>();
        let (tell, done) = channel();
        let thread = std::thread::Builder::new()
            .name("mypaint-save".into())
            .spawn(move || {
                let mut writer = PcraftWriter::new();
                for job in inbox {
                    let note = match job {
                        Job::Save { dir, doc, painting, page, history } => {
                            let doc = &doc;
                            let r = if painting { save_painting(&mut writer, &dir, doc, &page) } else { Ok(()) };
                            Some(Done::Saved(r.and_then(|()| save_rest(&mut writer, &dir, doc, &page, history.as_deref()))))
                        }
                        Job::Version { dir, doc, note } => Some(Done::Note(save_version(&mut writer, &dir, &doc, &note))),
                        Job::Frame { dir, doc, paper } => {
                            if let Err(e) = crate::replay::record(&dir.join(REPLAY), &doc, &paper) {
                                log::warn!("replay: {e}");
                            }
                            None
                        }
                        Job::Run(f) => Some(Done::Note(f())),
                        Job::Sync(reply) => {
                            let _ = reply.send(());
                            None
                        }
                    };
                    if let Some(n) = note {
                        let _ = tell.send(n);
                        wake();
                    }
                }
            })
            .ok();
        Self { jobs, done, thread }
    }

    pub fn send(&self, job: Job) {
        if self.jobs.send(job).is_err() {
            log::error!("the saving thread has stopped");
        }
    }

    pub fn finished(&self) -> Vec<Done> {
        self.done.try_iter().collect()
    }

    /// Wait until everything sent so far is on disk.
    pub fn wait(&self) {
        let (tx, rx) = channel();
        self.send(Job::Sync(tx));
        let _ = rx.recv_timeout(Duration::from_secs(120));
    }
}

impl Drop for Saver {
    fn drop(&mut self) {
        self.wait();
        // Closing the channel ends the thread.
        self.jobs = channel().0;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn save_painting(w: &mut PcraftWriter, dir: &Path, doc: &Document, page: &Page) -> Result<(), String> {
    let e = |e: std::io::Error| e.to_string();
    std::fs::create_dir_all(dir).map_err(e)?;
    let (now, before) = (dir.join(PAINTING), dir.join(BACKUP));
    let fresh = |p: &Path| p.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|a| a < BACKUP_EVERY);
    if now.exists() && !fresh(&before) {
        // Copied and renamed, so the backup is whole at every moment.
        let part = dir.join("painting.before.part");
        std::fs::copy(&now, &part).and_then(|_| std::fs::rename(&part, &before)).map_err(e)?;
    }
    let thumb = photocraft_compose::thumbnail(&page.paper.under(doc), 320);
    w.save_path(doc, &now, &SaveOptions { thumbnail: Some(thumb.clone()), ..Default::default() }).map_err(|e| e.to_string())?;
    if let Some(img) = image::RgbaImage::from_raw(thumb.width, thumb.height, thumb.pixels.to_vec()) {
        let mut png = std::io::Cursor::new(Vec::new());
        if img.write_to(&mut png, image::ImageFormat::Png).is_ok() {
            atomic_write(&dir.join(THUMB), png.get_ref()).map_err(e)?;
        }
    }
    Ok(())
}

fn save_rest(w: &mut PcraftWriter, dir: &Path, doc: &Document, page: &Page, history: Option<&[Step]>) -> Result<(), String> {
    write_json(&dir.join(PAGE), page)?;
    if let Some(h) = history {
        save_history(w, dir, doc, h)?;
    }
    Ok(())
}

fn save_version(w: &mut PcraftWriter, dir: &Path, doc: &Document, note: &str) -> Result<String, String> {
    let all = dir.join(VERSIONS);
    std::fs::create_dir_all(&all).map_err(|e| e.to_string())?;
    let note: String = note.chars().map(|c| if c.is_alphanumeric() || " -_".contains(c) { c } else { '-' }).take(60).collect();
    let name = format!("{} {}", stamp(SystemTime::now()), note.trim());
    let thumb = photocraft_compose::thumbnail(doc, 240);
    let opts = SaveOptions { thumbnail: Some(thumb), ..Default::default() };
    w.save_path(doc, &all.join(format!("{}.pcraft", name.trim())), &opts).map_err(|e| e.to_string())?;
    Ok("Version saved".into())
}

/// What the undo file cannot hold in its layers.
#[derive(Serialize, Deserialize)]
struct UndoInfo {
    /// Which painting this history leads to.
    ends_at: String,
    steps: Vec<StepInfo>,
}

#[derive(Serialize, Deserialize)]
struct StepInfo {
    label: String,
    size: [u32; 2],
    active: Option<u64>,
    /// Layer ids in depth-first order.
    ids: Vec<u64>,
}

fn walk(layers: &[Layer], f: &mut impl FnMut(&Layer)) {
    for l in layers {
        f(l);
        walk(l.children().unwrap_or_default(), f);
    }
}

fn walk_mut(layers: &mut [Layer], f: &mut impl FnMut(&mut Layer)) {
    for l in layers {
        f(l);
        if let Some(c) = l.children_mut() {
            walk_mut(c, f);
        }
    }
}

/// A cheap fingerprint of a painting: which layers it has and where they hold pixels.
fn fingerprint(doc: &Document) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (doc.size.width, doc.size.height).hash(&mut h);
    walk(&doc.layers, &mut |l| {
        l.id.0.hash(&mut h);
        if let Some(s) = l.surface() {
            let mut sum = 0u64;
            for (c, t) in s.tiles() {
                let mut one = std::collections::hash_map::DefaultHasher::new();
                (c.tx, c.ty).hash(&mut one);
                t.bytes().hash(&mut one);
                sum = sum.wrapping_add(one.finish());
            }
            sum.hash(&mut h);
        }
    });
    format!("{:016x}", h.finish())
}

/// Every step of the history becomes a group in one file. Steps share almost all of their tiles,
/// and the format stores equal tiles once, so forty steps cost little more than one.
fn save_history(w: &mut PcraftWriter, dir: &Path, doc: &Document, steps: &[Step]) -> Result<(), String> {
    let steps = &steps[steps.len().saturating_sub(SAVED_UNDO)..];
    let mut all = doc.clone();
    all.selection = None;
    all.layers.clear();
    let mut info = UndoInfo { ends_at: fingerprint(doc), steps: Vec::new() };
    for s in steps {
        let mut ids = Vec::new();
        walk(&s.before.layers, &mut |l| ids.push(l.id.0));
        info.steps.push(StepInfo {
            label: s.label.clone(),
            size: [s.before.size.width, s.before.size.height],
            active: s.active.map(|a| a.0),
            ids,
        });
        let mut group = Layer::new("", LayerContent::Group(photocraft_doc::Group { children: Vec::new(), expanded: true, artboard: None, frame_stroke: None }));
        if let Some(c) = group.children_mut() {
            c.extend(s.before.layers.iter().cloned());
            // Ids must be unique in one file; the real ones are in the info.
            walk_mut(c, &mut |l| l.id = LayerId::fresh());
        }
        all.layers.push(group);
    }
    w.save_path(&all, &dir.join(UNDO), &SaveOptions::default()).map_err(|e| e.to_string())?;
    write_json(&dir.join(UNDO_INFO), &info)
}

fn load_history(dir: &Path, doc: &Document) -> Option<Vec<Step>> {
    let info: UndoInfo = read_json(&dir.join(UNDO_INFO))?;
    // Written by an older save than the painting: undoing into it would jump.
    if info.ends_at != fingerprint(doc) {
        return None;
    }
    let mut all = photocraft_format::load_path_with(&dir.join(UNDO), &LoadOptions { preserve_ids: false, ..Default::default() })
        .map_err(|e| log::warn!("undo history: {e}"))
        .ok()?;
    if all.layers.len() != info.steps.len() {
        return None;
    }
    let mut steps: Vec<Step> = Vec::new();
    let mut next = doc.clone();
    // Backwards from the painting, so each step can share the tiles it did not change.
    for (mut group, s) in all.layers.drain(..).zip(info.steps).collect::<Vec<_>>().into_iter().rev() {
        let mut layers = std::mem::take(group.children_mut()?);
        let mut ids = s.ids.iter();
        walk_mut(&mut layers, &mut |l| {
            if let Some(id) = ids.next() {
                l.id = LayerId(*id);
            }
            let twin = next.layer(l.id).and_then(Layer::surface);
            if let (Some(twin), Some(own)) = (twin, l.surface_mut()) {
                share(own, twin);
            }
        });
        let mut d = doc.clone();
        d.selection = None;
        d.size = photocraft_doc::Size::new(s.size[0], s.size[1]);
        d.layers = layers.into();
        next = d.clone();
        steps.push(Step { label: s.label, before: Arc::new(d), active: s.active.map(LayerId) });
    }
    steps.reverse();
    Some(steps)
}

/// Use `from`'s tiles for the ones in `s` with the same pixels.
fn share(s: &mut photocraft_raster::Surface, from: &photocraft_raster::Surface) {
    let same: Vec<_> = s
        .tiles()
        .filter_map(|(c, t)| {
            let o = from.tile(*c)?;
            (!Arc::ptr_eq(o, t) && *o.bytes() == *t.bytes()).then(|| (*c, o.clone()))
        })
        .collect();
    s.put_tiles(same);
}

/// The undo steps of `h`, oldest first.
pub fn steps_of(h: &History) -> Vec<Step> {
    let labels = h.entries();
    (0..h.past_len())
        .filter_map(|i| Some(Step { label: labels.get(i + 1).cloned().unwrap_or_default(), before: h.state(i)?, active: None }))
        .collect()
}

/// Put saved undo steps back under the open painting.
pub fn restore(h: &mut History, steps: Vec<Step>, active: Option<LayerId>) {
    for s in steps {
        let target = s.active.or(active);
        h.record(s.label, s.before, LayerTarget { active: target, selected: target.into_iter().collect() });
    }
}

pub fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).map_err(|e| log::warn!("{}: {e}", path.display())).ok()
}

pub fn write_json<T: Serialize>(path: &Path, v: &T) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(v).map_err(|e| e.to_string())?;
    atomic_write(path, &bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// `t` as a sortable UTC `20261225-143005`.
pub fn stamp(t: SystemTime) -> String {
    let s = t.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() as i64;
    let d = chrono::DateTime::from_timestamp(s, 0).unwrap_or_default();
    d.format("%Y%m%d-%H%M%S").to_string()
}

/// A [`stamp`] in local time, for people.
pub fn readable(stamp: &str) -> String {
    match chrono::NaiveDateTime::parse_from_str(&stamp[..stamp.len().min(15)], "%Y%m%d-%H%M%S") {
        Ok(t) => t.and_utc().with_timezone(&chrono::Local).format("%e %b %Y, %H:%M").to_string().trim().to_owned(),
        Err(_) => stamp.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{Engine, blank};
    use photocraft_geom::Rect;

    fn save_page(w: &mut PcraftWriter, dir: &Path, doc: &Document, page: &Page, history: Option<&[Step]>) -> Result<(), String> {
        save_painting(w, dir, doc, page)?;
        save_rest(w, dir, doc, page, history)
    }

    fn tempdir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mypaint-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Fill a square of the active layer as one undo step.
    fn dab(e: &mut Engine, x: i32, c: [f32; 4]) {
        let id = e.active().unwrap();
        let mut d = (**e.doc()).clone();
        let r = Rect::new(x, 0, x + 40, 40);
        d.layer_mut(id).unwrap().surface_mut().unwrap().fill_rect(r, &c);
        e.commit("Dab", &Arc::new(d), r);
    }

    fn color(d: &Document, x: i32) -> [f32; 4] {
        photocraft_compose::render(d, Rect::new(x, 5, x + 1, 6)).get(x, 5)
    }

    #[test]
    fn a_page_comes_back_with_its_undo_history() {
        let dir = tempdir("page");
        let mut e = Engine::new(blank(300, 200));
        dab(&mut e, 0, [1.0, 0.0, 0.0, 1.0]);
        e.new_layer();
        dab(&mut e, 100, [0.0, 0.0, 1.0, 1.0]);
        let active = e.active();
        let page = Page { name: "Test".into(), active_layer: active.map(|a| a.0), ..Default::default() };
        let mut w = PcraftWriter::new();
        save_page(&mut w, &dir, e.doc(), &page, Some(&steps_of(&e.st().history))).unwrap();

        let got = load_page(&dir).unwrap();
        assert_eq!((got.page, got.warning, got.history.len()), (page, None, 3));
        let mut e = Engine::new(got.doc);
        restore(&mut e.session.active_mut().unwrap().history, got.history, active);
        assert!(color(e.doc(), 5)[0] > 0.9 && color(e.doc(), 105)[2] > 0.9);
        assert_eq!(e.undo().as_deref(), Some("Dab"));
        assert_eq!((color(e.doc(), 105)[3], e.doc().layers.len()), (0.0, 2));
        assert!(e.undo().is_some() && e.undo().is_some() && e.undo().is_none());
        assert_eq!((color(e.doc(), 5)[3], e.doc().layers.len()), (0.0, 1));
        while e.redo().is_some() {}
        assert!(color(e.doc(), 105)[2] > 0.9);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_damaged_painting_falls_back_to_the_copy_before_it() {
        let dir = tempdir("damaged");
        let mut w = PcraftWriter::new();
        let mut e = Engine::new(blank(100, 100));
        dab(&mut e, 0, [1.0, 0.0, 0.0, 1.0]);
        save_page(&mut w, &dir, e.doc(), &Page::default(), None).unwrap();
        save_page(&mut w, &dir, e.doc(), &Page::default(), None).unwrap();
        std::fs::write(dir.join(PAINTING), b"half a file").unwrap();
        let got = load_page(&dir).unwrap();
        assert!(got.warning.is_some() && color(&got.doc, 5)[0] > 0.9);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn history_of_another_painting_is_ignored() {
        let dir = tempdir("stale");
        let mut w = PcraftWriter::new();
        let mut e = Engine::new(blank(100, 100));
        dab(&mut e, 0, [1.0, 0.0, 0.0, 1.0]);
        save_page(&mut w, &dir, e.doc(), &Page::default(), Some(&steps_of(&e.st().history))).unwrap();
        dab(&mut e, 50, [0.0, 1.0, 0.0, 1.0]);
        save_page(&mut w, &dir, e.doc(), &Page::default(), None).unwrap();
        assert!(load_page(&dir).unwrap().history.is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn pages_are_found_without_the_book_and_removed_ones_are_kept() {
        let data = tempdir("book");
        let mut b = Sketchbook::open(&data);
        let mut w = PcraftWriter::new();
        let ids = [b.add(), b.add()];
        for id in &ids {
            save_page(&mut w, &b.dir_of(id), &blank(10, 10), &Page::default(), None).unwrap();
        }
        assert_eq!(b.neighbour(-1).as_ref(), Some(&ids[0]));
        assert_eq!(b.neighbour(1), None);
        std::fs::remove_file(data.join("pages/book.json")).unwrap();
        let mut b = Sketchbook::open(&data);
        assert_eq!(b.pages().len(), 2);
        b.remove(&ids[0]).unwrap();
        assert!(b.pages().len() == 1 && data.join("removed").join(&ids[0]).join(PAINTING).exists());
        std::fs::remove_dir_all(data).unwrap();
    }
}
