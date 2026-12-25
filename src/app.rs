//! The app: what is open, what each action does, and keeping it all saved.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::Instant;

use egui::{Context, Event, Key, Modifiers, PointerButton, Pos2, Rect as ScreenRect, Vec2, pos2, vec2};
use photocraft_doc::{Document, LayerId};
use photocraft_geom::Rect;
use serde_json::json;

use crate::brushes::{Brush, Category, Library};
use crate::canvas::{Crop, Drag, Transform};
use crate::display::Display;
use crate::engine::{Engine, blank};
use crate::glass::{Glass, Reach};
use crate::keymap::{Action, PenButton};
use crate::perspective::{Affine, Perspective, Rail};
use crate::settings::{Settings, Slot, bytes, floats};
use crate::storage::{self, Done, Job, Opened, Page, Saver, Sketchbook};
use crate::stroke::{How, Use};
use crate::tablet::{self, Feed, Pen};
use crate::ui::UiState;
use crate::view::{Projection, View, wrap};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Brush,
    Eraser,
    Smudge,
    Fill,
    Lasso,
    SelectRect,
    Wand,
    Line,
    Shape,
    Transform,
    Crop,
    Perspective,
    Pick,
    Pan,
    Turn,
    Zoom,
}

impl Tool {
    pub fn of(a: Action) -> Option<Self> {
        Some(match a {
            Action::Brush => Self::Brush,
            Action::Eraser => Self::Eraser,
            Action::Smudge => Self::Smudge,
            Action::Fill => Self::Fill,
            Action::Select => Self::Lasso,
            Action::SelectRect => Self::SelectRect,
            Action::SelectWand => Self::Wand,
            Action::Line => Self::Line,
            Action::Shape => Self::Shape,
            Action::Transform => Self::Transform,
            Action::Crop => Self::Crop,
            Action::PerspectiveSetup => Self::Perspective,
            Action::Pick => Self::Pick,
            Action::Pan => Self::Pan,
            Action::Rotate => Self::Turn,
            Action::ZoomDrag => Self::Zoom,
            _ => return None,
        })
    }

    /// The tool whose brush this one uses.
    pub fn brush_slot(self) -> usize {
        match self {
            Self::Eraser => 1,
            Self::Smudge => 2,
            _ => 0,
        }
    }

    pub fn paints(self) -> bool {
        matches!(self, Self::Brush | Self::Eraser | Self::Smudge | Self::Line | Self::Shape)
    }
}

/// One pointer event of this frame with the pen as it was then.
#[derive(Clone, Copy, Debug)]
pub struct Ev {
    pub what: What,
    pub pos: Pos2,
    pub pen: Option<Pen>,
    /// Seconds.
    pub time: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Move,
    Down(PointerButton),
    Up(PointerButton),
}

/// A held key or button and what to go back to when it is released.
#[derive(Clone, Copy, Debug)]
struct Held {
    by: By,
    since: f64,
    action: Action,
    /// The tool to return to, for a tool key held down.
    back: Option<Tool>,
    /// Something was done with it, so releasing it goes back.
    used: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum By {
    Key(Key),
    Modifiers,
    Button(PointerButton),
}

/// The radial menu while it is up.
#[derive(Clone, Copy, Debug)]
pub struct Radial {
    pub center: Pos2,
    pub since: f64,
    /// Tapped open: it stays until a choice is made.
    pub sticky: bool,
}

/// A crop, scaling or turn of the whole page, to be followed by its perspective when it is undone.
struct Reshaped {
    before: Weak<Document>,
    after: Weak<Document>,
    by: Affine,
    back: Affine,
}

pub struct App {
    pub engine: Engine,
    pub lib: Library,
    pub set: Settings,
    pub book: Sketchbook,
    pub page_id: String,
    pub page: Page,
    pub saver: Saver,
    pub data: PathBuf,
    pub feed: Feed,
    tablet: Option<craft_tablet::egui::Tablet>,
    pub glass: Glass,

    pub view: View,
    pub zoom_goal: Option<(f32, Pos2)>,
    pub display: Display,
    shown: (u64, u64),
    /// Where the canvas can be seen between the panels.
    pub canvas_area: ScreenRect,

    pub tool: Tool,
    held: Vec<Held>,
    /// Actions asked for while a stroke was being drawn.
    waiting: Vec<Action>,
    pub radial: Option<Radial>,
    /// The brushes of the brush, eraser and smudge tools, as set now.
    pub brushes: [Brush; 3],
    previous_brush: Option<String>,
    pub drag: Drag,
    /// The layers around the one being painted, flattened for the length of a stroke.
    pub flat: Option<crate::flat::Flat>,
    pub transform: Option<Transform>,
    pub crop: Option<Crop>,
    pub mirror_on: bool,
    /// The perspective line the stroke being drawn is held to.
    pub rail: Option<Rail>,
    /// The perspective before it was set up anew, for Escape.
    perspective_before: Option<Option<Perspective>>,
    reshaped: Vec<Reshaped>,
    /// Where the last stroke ended, for joining the next one to it with Shift.
    pub last_end: Option<[f64; 2]>,

    pub events: Vec<Ev>,
    last_pen: Option<Pen>,
    pub pen_seen_at: f64,
    barrel_held: bool,
    keys: Vec<(Key, Option<Key>, bool, bool, Modifiers)>,
    clipboard: Vec<Event>,
    pub pointer: Option<Pos2>,
    now: f64,

    pub ui: UiState,
    saved: Option<(u64, u64)>,
    saved_page: Option<Page>,
    saved_set: Settings,
    saved_history: bool,
    /// When the painting last changed and was last saved.
    changed_at: Instant,
    saved_at: Instant,
    frame_at: Instant,
    pub saving: bool,
    pub quit: bool,
}

/// What can be read before there is a window, so that the window opens on the painting.
pub struct Start {
    data: PathBuf,
    set: Settings,
    lib: Library,
    book: Sketchbook,
    engine: Engine,
    page_id: String,
    page: Page,
    notice: Option<String>,
}

impl Start {
    pub fn load(data: PathBuf, open: Option<PathBuf>) -> Self {
        let _ = std::fs::create_dir_all(&data);
        // The brushes need their tips, which take a moment: make them alongside the painting.
        let lib = std::thread::spawn({
            let file = data.join("brushes.json");
            move || Library::load(&file)
        });
        let set: Settings = storage::read_json(&data.join("settings.json")).unwrap_or_default();
        let mut book = Sketchbook::open(&data);
        let mut notice = None;
        let current = book.current().map(str::to_owned).or_else(|| book.pages().last().cloned());
        let opened = match open {
            Some(f) => import(&f).map(|(doc, note)| {
                notice = note;
                let name = f.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                (None, Opened { doc, page: Page { name, ..Page::default() }, history: Vec::new(), warning: None })
            }),
            None => match current {
                Some(id) => storage::load_page(&book.dir_of(&id)).map(|o| (Some(id), o)),
                None => Err(String::new()),
            },
        };
        let (id, opened) = opened.unwrap_or_else(|e| {
            notice = (!e.is_empty()).then_some(e);
            let [w, h] = set.new_size;
            (None, Opened { doc: blank(w, h), page: Page { name: "Page 1".into(), ..Page::default() }, history: Vec::new(), warning: None })
        });
        let page_id = id.unwrap_or_else(|| book.add());
        book.set_current(&page_id);
        let engine = engine_with(&opened);
        let lib = lib.join().unwrap_or_else(|_| Library::load(Path::new("")));
        Self { data, set, lib, book, engine, page_id, notice: opened.warning.or(notice), page: opened.page }
    }
}

fn engine_with(o: &Opened) -> Engine {
    let mut e = Engine::new(o.doc.clone());
    restore(&mut e, o);
    e
}

fn restore(e: &mut Engine, o: &Opened) {
    let active = o.page.active_layer.map(LayerId).filter(|id| e.doc().layer(*id).is_some());
    if let Some(a) = active {
        e.select(a);
    }
    let active = e.active();
    if let Some(st) = e.session.active_mut() {
        storage::restore(&mut st.history, o.history.clone(), active);
    }
}

/// A picture or layered file as a painting, and what was lost on the way.
pub fn import(path: &Path) -> Result<(Document, Option<String>), String> {
    let bytes = photocraft_format::read_file(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let r = photocraft_io::import(&name, &bytes).map_err(|e| e.to_string())?;
    let note = (!r.warnings.is_empty()).then(|| r.warnings.join("; "));
    // Colors are mixed and shown as sRGB; a picture in another space is converted, not misread.
    let tagged = r.document.icc_profile.is_some();
    let mut s = photocraft_engine::Session::new();
    s.add_document(r.document, None);
    if tagged && let Err(e) = s.execute("edit.convertToProfile", json!({ "profile": "srgb" })) {
        log::warn!("color profile: {e}");
    }
    let doc = s.active().map(|st| (**st.doc()).clone()).ok_or("nothing was opened")?;
    Ok((doc, note))
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, start: Start) -> Self {
        crate::ui::theme::apply(&cc.egui_ctx);
        egui_extras::install_image_loaders(&cc.egui_ctx);
        let feed = Feed::default();
        let tablet = tablet::start(cc, &feed, start.set.pen.wintab);
        let mut app = Self::with(&cc.egui_ctx, start, feed);
        app.tablet = Some(tablet);
        app.glass = Glass::new(cc.winit_window().cloned());
        app
    }

    pub fn with(ctx: &Context, s: Start, feed: Feed) -> Self {
        let brush = |i: usize| {
            let id = &s.set.brushes[i];
            s.lib.get(id).or_else(|| s.lib.get(&Settings::default().brushes[i])).cloned().expect("the default brushes are built in")
        };
        let brushes = [brush(0), brush(1), brush(2)];
        let wake = ctx.clone();
        ctx.set_zoom_factor(s.set.ui_scale);
        let size = s.engine.size();
        let mut app = Self {
            view: s.page.view.unwrap_or_default(),
            display: Display::new(size),
            shown: (s.engine.doc().id.0, s.engine.st().revision),
            saved_page: Some(s.page.clone()),
            saved_set: s.set.clone(),
            engine: s.engine,
            lib: s.lib,
            set: s.set,
            book: s.book,
            page_id: s.page_id,
            page: s.page,
            saver: Saver::start(move || wake.request_repaint()),
            data: s.data,
            feed,
            tablet: None,
            glass: Glass::default(),
            zoom_goal: None,
            canvas_area: ScreenRect::NOTHING,
            tool: Tool::Brush,
            held: Vec::new(),
            waiting: Vec::new(),
            radial: None,
            brushes,
            previous_brush: None,
            drag: Drag::None,
            flat: None,
            transform: None,
            crop: None,
            mirror_on: false,
            rail: None,
            perspective_before: None,
            reshaped: Vec::new(),
            last_end: None,
            events: Vec::new(),
            last_pen: None,
            pen_seen_at: f64::NEG_INFINITY,
            barrel_held: false,
            keys: Vec::new(),
            clipboard: Vec::new(),
            pointer: None,
            now: 0.0,
            ui: UiState::default(),
            saved: None,
            saved_history: true,
            changed_at: Instant::now(),
            saved_at: Instant::now(),
            frame_at: Instant::now(),
            saving: false,
            quit: false,
        };
        // A page already on disk needs no save until it changes.
        if app.book.dir_of(&app.page_id).join("painting.pcraft").exists() {
            app.saved = Some(app.shown);
        }
        app.ui.fit_pending = app.page.view.is_none();
        app.ui.pad = Some(crate::pad::Pad::load(&app.data.join("palette.png")));
        app.load_references();
        if let Some(n) = s.notice {
            app.say(n);
        }
        app
    }

    pub fn projection(&self, ctx: &Context) -> Projection {
        Projection { view: self.view, middle: ctx.content_rect().center(), ppp: ctx.pixels_per_point() }
    }

    /// Tell the user something, briefly.
    pub fn say(&mut self, s: impl Into<String>) {
        let s = s.into();
        self.ui.toasts.retain(|(t, _)| *t != s);
        self.ui.toasts.push((s, self.now));
        if self.ui.toasts.len() > 4 {
            self.ui.toasts.remove(0);
        }
    }

    pub fn now(&self) -> f64 {
        self.now
    }

    // ----- input -------------------------------------------------------------------------------

    /// Take the shortcuts and the pointer out of the frame's raw input. Shortcuts are read here
    /// and not from widgets: Tab, Space and the arrows would otherwise drive egui's focus.
    pub fn take_input(&mut self, ctx: &Context, raw: &mut egui::RawInput) {
        if let Some(t) = &mut self.tablet {
            t.raw_input_hook(ctx, raw);
        }
        if raw.viewport_id != egui::ViewportId::ROOT {
            return;
        }
        let typing = ctx.text_edit_focused() || self.ui.typing;
        if !typing {
            raw.events.retain(|e| match e {
                Event::Key { key, physical_key, pressed, repeat, modifiers } => {
                    self.keys.push((*key, *physical_key, *pressed, *repeat, *modifiers));
                    false
                }
                Event::Copy | Event::Cut | Event::Paste(_) | Event::PasteImage(_) => {
                    self.clipboard.push(e.clone());
                    false
                }
                _ => true,
            });
        } else {
            // A key pressed before the text field took over must still be released.
            for e in &raw.events {
                if let Event::Key { key, physical_key, pressed: false, modifiers, .. } = e {
                    self.keys.push((*key, *physical_key, false, false, *modifiers));
                }
            }
        }

        let time = raw.time.unwrap_or(self.now + f64::from(raw.predicted_dt));
        let start = self.now.max(time - 0.1);
        let readings = self.feed.take();
        if !readings.is_empty() {
            self.pen_seen_at = time;
        }
        let moves = raw.events.iter().filter(|e| matches!(e, Event::PointerMoved(_))).count();
        let pen_now = self.feed.now();
        let pens = if pen_now.is_some() || !readings.is_empty() { tablet::spread(&readings, self.last_pen, moves) } else { vec![None; moves] };
        self.last_pen = pen_now.or(readings.last().copied());
        let curve = self.set.pen.response();
        let shape = |p: Option<Pen>| p.map(|p| Pen { pressure: curve.eval(p.pressure), ..p });
        // Without a pen reader the system may still report a force with its touches.
        let force = craft_tablet::egui::pen_force(ctx);

        self.events.clear();
        let total = raw.events.len().max(1) as f64;
        let mut n = 0;
        for (i, e) in raw.events.iter().enumerate() {
            let at = start + (time - start) * (i + 1) as f64 / total;
            let pen_at = |n: usize| pens.get(n).copied().flatten().or(if moves == 0 { pen_now } else { None });
            match e {
                Event::PointerMoved(p) => {
                    self.events.push(Ev { what: What::Move, pos: *p, pen: shape(pen_at(n)), time: at });
                    n += 1;
                }
                Event::PointerButton { pos, button, pressed, .. } => {
                    let pen = pens.get(n.saturating_sub(1)).copied().flatten().or(pen_now).or(force.map(|f| Pen { pressure: f, ..Pen::default() }));
                    let what = if *pressed { What::Down(*button) } else { What::Up(*button) };
                    self.events.push(Ev { what, pos: *pos, pen: shape(pen), time: at });
                }
                _ => {}
            }
        }
        if let Some(e) = self.events.last() {
            self.pointer = Some(e.pos);
        }
        if cfg!(windows) {
            let b = craft_tablet::windows_ink::take_barrel();
            self.barrel(b.held || b.at_contact, b.clicked, pen_now, time);
        }
        if raw.events.iter().any(|e| matches!(e, Event::PointerGone)) {
            self.pointer = None;
        }
        self.now = time;
    }

    /// Windows reports the button on the pen apart from the pointer. Make it the right button it is
    /// on every other system; `clicked` is a press too short to be seen as held.
    pub fn barrel(&mut self, held: bool, clicked: bool, pen: Option<Pen>, time: f64) {
        let pos = self.pointer.or(self.ui.last_pos);
        let mut ends = Vec::new();
        if held != self.barrel_held {
            ends.push(held);
        } else if clicked && !held {
            ends.extend([true, false]);
        }
        self.barrel_held = held;
        for down in ends {
            let what = if down { What::Down(PointerButton::Secondary) } else { What::Up(PointerButton::Secondary) };
            if let Some(pos) = pos {
                self.events.push(Ev { what, pos, pen, time });
            }
        }
    }

    /// Fingers are on the screen, and the pen is not.
    pub fn is_touch(&self, ctx: &Context) -> bool {
        ctx.input(|i| i.any_touches()) && self.now - self.pen_seen_at > 0.05
    }

    pub fn palm(&self) -> bool {
        self.now - self.pen_seen_at < 1.0
    }

    fn handle_keys(&mut self, ctx: &Context) {
        let mods = ctx.input(|i| i.modifiers);
        for (key, physical, pressed, repeat, m) in std::mem::take(&mut self.keys) {
            if !pressed {
                self.release(ctx, By::Key(key));
                if let Some(p) = physical {
                    self.release(ctx, By::Key(p));
                }
                continue;
            }
            if self.ui.capture.is_some() {
                self.ui.captured = Some(crate::keymap::Binding::new(Some(key), m));
                continue;
            }
            if self.ui.sketchbook && key == Key::Escape {
                self.ui.sketchbook = false;
                continue;
            }
            match key {
                Key::Escape => self.cancel(),
                Key::Enter if self.ui.new_page.is_some() => {
                    if let Some(size) = self.ui.new_page.take() {
                        self.set.new_size = size;
                        self.new_page(ctx, size);
                    }
                }
                Key::Enter => self.confirm(),
                _ => {
                    let a = self.set.keys.pressed(key, m).or_else(|| physical.and_then(|p| self.set.keys.pressed(p, m)));
                    let Some(a) = a else {
                        // The number keys hold the favourites.
                        if m.is_none() && let Some(i) = digit(key) {
                            self.favorite(i);
                        }
                        continue;
                    };
                    if repeat && !a.repeats() {
                        continue;
                    }
                    self.press(ctx, a, By::Key(key));
                }
            }
        }
        // Held modifiers (Alt for the color picker) have no key event of their own.
        let wanted = if self.ui.typing || ctx.text_edit_focused() || self.ui.capture.is_some() { None } else { self.set.keys.modifiers_only(mods) };
        let current = self.held.iter().find(|h| h.by == By::Modifiers).map(|h| h.action);
        if wanted != current && !matches!(self.drag, Drag::Stroke(_)) {
            self.release(ctx, By::Modifiers);
            if let Some(a) = wanted {
                self.press(ctx, a, By::Modifiers);
            }
        }
        for e in std::mem::take(&mut self.clipboard) {
            match e {
                Event::Copy => self.act(ctx, Action::Copy),
                Event::Cut => self.act(ctx, Action::Cut),
                Event::PasteImage(img) => self.paste_image(&img),
                Event::Paste(_) => self.act(ctx, Action::Paste),
                _ => {}
            }
        }
        // Keys released while another window had the focus never say so.
        if !ctx.input(|i| i.focused) {
            self.held.clear();
        }
    }

    fn press(&mut self, ctx: &Context, a: Action, by: By) {
        if self.held.iter().any(|h| h.by == by) {
            if a.repeats() {
                self.act(ctx, a);
            }
            return;
        }
        let back = if a.is_held() { None } else { Tool::of(a).map(|_| self.tool) };
        self.held.push(Held { by, since: self.now, action: a, back, used: false });
        if a == Action::Radial {
            let center = self.pointer.unwrap_or(self.canvas_area.center());
            self.radial = Some(Radial { center, since: self.now, sticky: false });
        } else if !a.is_held() {
            self.act(ctx, a);
        }
    }

    fn release(&mut self, ctx: &Context, by: By) {
        let Some(i) = self.held.iter().position(|h| h.by == by) else { return };
        let h = self.held.remove(i);
        if h.action == Action::Radial {
            self.close_radial(ctx, h.since);
        }
        // A tool key held while working was a loan; a tap switches for good.
        if let Some(back) = h.back
            && (h.used || self.now - h.since > 0.35)
            && back != self.tool
            && !matches!(back, Tool::Transform | Tool::Crop)
        {
            self.set_tool(back);
        }
    }

    fn close_radial(&mut self, ctx: &Context, since: f64) {
        let Some(r) = self.radial else { return };
        let at = self.pointer.unwrap_or(r.center);
        let choice = crate::ui::radial::slot_at(r.center, at, self.set.radial.len());
        if choice.is_none() && self.now - since < 0.25 {
            if let Some(r) = &mut self.radial {
                r.sticky = true;
            }
            return;
        }
        self.radial = None;
        if let Some(i) = choice {
            self.choose(ctx, i);
        }
    }

    /// Do what slot `i` of the radial menu holds.
    pub fn choose(&mut self, ctx: &Context, i: usize) {
        match self.set.radial.get(i).cloned() {
            Some(Slot::Do(a)) if a.is_held() => {
                if let Some(t) = Tool::of(a) {
                    self.set_tool(t);
                }
            }
            Some(Slot::Do(a)) => self.act(ctx, a),
            Some(Slot::Brush(id)) => self.pick_brush(&id),
            Some(Slot::Color(c)) => self.set.foreground = floats(c),
            None => {}
        }
    }

    /// A pen or mouse button other than the tip.
    pub fn button(&mut self, ctx: &Context, b: PointerButton, down: bool) {
        let which = match b {
            PointerButton::Secondary => PenButton::Lower,
            PointerButton::Middle => PenButton::Upper,
            _ => PenButton::Third,
        };
        if down {
            if let Some(a) = self.set.keys.button(which) {
                self.press(ctx, a, By::Button(b));
            }
        } else {
            self.release(ctx, By::Button(b));
        }
    }

    /// The held button that moves, turns or zooms the canvas without touching the tip.
    pub fn button_tool(&self) -> Option<Tool> {
        self.held.iter().find(|h| matches!(h.by, By::Button(_))).and_then(|h| Tool::of(h.action)).filter(|t| !t.paints())
    }

    /// The tool that works right now: a held key goes before the chosen tool, and the pen's
    /// eraser end before both.
    pub fn effective_tool(&self, pen: Option<Pen>) -> Tool {
        if let Some(t) = self.held.iter().rev().filter(|h| h.action.is_held()).find_map(|h| Tool::of(h.action)) {
            return t;
        }
        if self.set.pen.eraser_tip && pen.is_some_and(|p| p.eraser) && self.tool.paints() {
            return Tool::Eraser;
        }
        self.tool
    }

    pub fn mark_used(&mut self) {
        for h in &mut self.held {
            h.used = true;
        }
    }

    // ----- tools and brushes -------------------------------------------------------------------

    pub fn set_tool(&mut self, t: Tool) {
        if t == self.tool {
            return;
        }
        if self.tool == Tool::Transform {
            self.apply_transform();
        }
        if self.tool == Tool::Crop {
            self.crop = None;
        }
        if self.tool == Tool::Perspective {
            self.perspective_before = None;
            self.save_now(false);
        }
        self.tool = t;
        match t {
            Tool::Transform => {
                if !self.start_transform() {
                    self.tool = Tool::Brush;
                }
            }
            Tool::Crop => {
                let [w, h] = self.engine.size();
                self.crop = Some(Crop::new([0.0, 0.0, f64::from(w), f64::from(h)]));
            }
            Tool::Perspective => {
                self.perspective_before = Some(self.page.perspective);
                let size = self.engine.size();
                self.page.perspective.get_or_insert_with(|| Perspective { grid: true, ruler: true, ..Perspective::new(2, size) });
            }
            _ => {}
        }
    }

    pub fn brush(&self) -> &Brush {
        &self.brushes[self.tool.brush_slot()]
    }

    pub fn brush_mut(&mut self) -> &mut Brush {
        &mut self.brushes[self.tool.brush_slot()]
    }

    /// Take a brush from the library with the tool it is made for.
    pub fn pick_brush(&mut self, id: &str) {
        let Some(b) = self.lib.get(id) else { return };
        let slot = match b.category {
            Category::Erasers => 1,
            Category::Mixing => 2,
            _ => 0,
        };
        self.hold_brush(id, slot);
    }

    /// Paint (0), erase (1) or blend (2) with any brush.
    pub fn hold_brush(&mut self, id: &str, slot: usize) {
        let Some(b) = self.lib.get(id).cloned() else { return };
        self.keep_brush();
        if self.brushes[slot].id != b.id && slot == 0 {
            self.previous_brush = Some(self.brushes[0].id.clone());
        }
        self.brushes[slot] = b;
        self.set.brushes[slot] = id.to_owned();
        self.lib.used(id);
        let paints_with_brush = matches!(self.tool, Tool::Line | Tool::Shape) && slot == 0;
        if !paints_with_brush {
            self.set_tool([Tool::Brush, Tool::Eraser, Tool::Smudge][slot]);
        }
    }

    /// Remember the brushes as they are set now.
    pub fn keep_brush(&mut self) {
        for b in &self.brushes {
            self.lib.remember(b);
        }
    }

    pub fn reset_brush(&mut self) {
        let id = self.brush().id.clone();
        self.lib.reset(&id);
        if let Some(b) = self.lib.original(&id).cloned() {
            self.say(format!("{} is as it was made", b.name));
            *self.brush_mut() = b;
        }
    }

    fn favorite(&mut self, i: usize) {
        if let Some(id) = self.lib.favorites.get(i).cloned() {
            self.pick_brush(&id);
        }
    }

    pub fn resize_brush(&mut self, up: bool) {
        let s = &mut self.brush_mut().settings;
        let step = (s.size * 0.1).max(0.5);
        let size = (if up { s.size + step } else { s.size - step }).clamp(0.5, 2000.0);
        s.resize_with_dual_brush(size);
        self.ui.show_size_until = self.now + 0.8;
    }

    pub fn how(&self, tool: Tool, zoom: f32) -> How {
        How {
            using: match tool {
                Tool::Eraser => Use::Erase,
                Tool::Smudge => Use::Blend,
                _ => Use::Paint,
            },
            color: self.set.foreground,
            background: self.set.background,
            stabilizer: self.set.stabilizer,
            string: self.set.string,
            pigment: self.set.pigment,
            physical: self.set.physical,
            zoom,
        }
    }

    // ----- actions -----------------------------------------------------------------------------

    /// Do `a` once.
    pub fn act(&mut self, ctx: &Context, a: Action) {
        // An action in the middle of a stroke would pull the painting from under it. It waits for
        // the pen to lift instead of being lost: a quick hand reaches for the next key early.
        if matches!(self.drag, Drag::Stroke(_)) && !matches!(a, Action::SwapColors | Action::DefaultColors | Action::HideUi) {
            if self.waiting.len() < 8 {
                self.waiting.push(a);
            }
            return;
        }
        if let Some(t) = Tool::of(a) {
            self.set_tool(t);
            return;
        }
        // Everything that edits the painting first settles a transform in progress.
        let settles = !matches!(
            a,
            Action::Fit | Action::ActualSize | Action::ZoomIn | Action::ZoomOut | Action::Flip | Action::ResetRotation | Action::HideUi | Action::Focus | Action::SeeThrough | Action::Behind | Action::Reference | Action::PerspectiveGrid | Action::PerspectiveRuler | Action::Undo
        );
        if self.transform.is_some() && a == Action::Undo {
            self.cancel();
            return;
        }
        if settles && self.transform.is_some() {
            self.set_tool(Tool::Brush);
        }
        let e = &mut self.engine;
        match a {
            Action::SizeDown => self.resize_brush(false),
            Action::SizeUp => self.resize_brush(true),
            Action::OpacityDown | Action::OpacityUp => {
                let by = if a == Action::OpacityUp { 0.05 } else { -0.05 };
                let s = &mut self.brush_mut().settings;
                s.opacity = (s.opacity + by).clamp(0.05, 1.0);
            }
            Action::ResetBrush => self.reset_brush(),
            Action::PreviousBrush => {
                if let Some(id) = self.previous_brush.clone() {
                    self.pick_brush(&id);
                }
            }
            Action::Physical => {
                self.set.physical = !self.set.physical;
                self.say(if self.set.physical { "Physical paint: every brush carries wet paint" } else { "Physical paint off" });
            }
            Action::SwapColors => std::mem::swap(&mut self.set.foreground, &mut self.set.background),
            Action::DefaultColors => (self.set.foreground, self.set.background) = ([0.0; 3], [1.0; 3]),
            Action::Palette => self.ui.show_pad = !self.ui.show_pad,
            Action::Fit => self.fit(ctx),
            Action::ActualSize => self.zoom_to(ctx, 1.0),
            Action::ZoomIn => self.zoom_to(ctx, self.zoom_goal.map_or(self.view.zoom, |g| g.0) * 1.25),
            Action::ZoomOut => self.zoom_to(ctx, self.zoom_goal.map_or(self.view.zoom, |g| g.0) / 1.25),
            Action::Flip => self.view = self.projection(ctx).flipped(),
            Action::ResetRotation => {
                let at = self.canvas_area.center();
                self.view = self.projection(ctx).turned_at(at, 0.0);
            }
            Action::HideUi => self.ui.hidden = !self.ui.hidden,
            Action::Focus => {
                self.ui.focus = !self.ui.focus;
                self.ui.hidden = self.ui.focus;
                self.fill_screen(ctx);
            }
            Action::SeeThrough => self.see_through(ctx, if self.glass.reach().is_none() { Some(Reach::Painting) } else { None }),
            Action::Behind => self.see_through(ctx, Some(if self.glass.reach() == Some(Reach::Behind) { Reach::Painting } else { Reach::Behind })),
            Action::Reference => self.ui.show_board = !self.ui.show_board,
            Action::Symmetry => {
                self.mirror_on = !self.mirror_on;
                self.apply_symmetry();
            }
            Action::PerspectiveGrid => self.switch_perspective(false),
            Action::PerspectiveRuler => self.switch_perspective(true),
            Action::Undo => {
                let was = Arc::as_ptr(e.doc());
                if e.undo().is_none() {
                    self.say("Nothing left to undo");
                }
                self.after_history(was);
            }
            Action::Redo => {
                let was = Arc::as_ptr(e.doc());
                if e.redo().is_none() {
                    self.say("Nothing to redo");
                }
                self.after_history(was);
            }
            Action::Copy => drop(e.run("edit.copy", json!({}))),
            Action::Cut => drop(e.run("edit.cut", json!({}))),
            Action::Paste => drop(e.run("edit.paste", json!({}))),
            Action::Clear => drop(e.run("edit.clear", json!({}))),
            Action::SelectAll => drop(e.run("select.all", json!({}))),
            Action::Deselect => {
                if e.has_selection() {
                    e.run("select.deselect", json!({}));
                }
            }
            Action::InvertSelection => drop(e.run("select.inverse", json!({}))),
            Action::NewLayer => e.new_layer(),
            Action::DuplicateLayer => drop(e.run("layer.duplicate", json!({}))),
            Action::GroupLayer => drop(e.run("layer.new.groupFromLayers", json!({}))),
            Action::MergeDown => {
                let group = e.active_layer().is_some_and(|l| l.is_group());
                e.run(if group { "layer.mergeGroup" } else { "layer.mergeDown" }, json!({}));
            }
            Action::AlphaLock => {
                if let Some(l) = e.active_layer() {
                    let (id, on) = (l.id, !l.locks.transparency);
                    e.props(id, json!({ "locks": { "transparency": on } }), None);
                    self.say(if on { "Alpha lock on: paint stays inside the painted area" } else { "Alpha lock off" });
                }
            }
            Action::LayerAbove | Action::LayerBelow => {
                e.on_mask = false;
                e.run(if a == Action::LayerAbove { "layer.selectAbove" } else { "layer.selectBelow" }, json!({}));
            }
            Action::NewPage => self.ui.new_page = Some(self.set.new_size),
            Action::NextPage | Action::PreviousPage => {
                match self.book.neighbour(if a == Action::NextPage { 1 } else { -1 }) {
                    Some(id) => self.open_page(ctx, &id),
                    None if a == Action::NextPage => self.new_page(ctx, self.engine.size()),
                    None => self.say("This is the first page"),
                }
            }
            Action::Sketchbook => {
                self.save_now(true);
                self.ui.sketchbook = !self.ui.sketchbook;
                self.ui.thumbs.clear();
            }
            Action::Open => self.open_dialog(ctx),
            Action::Save => {
                self.save_now(true);
                self.saver.send(Job::Version { dir: self.book.dir_of(&self.page_id), doc: self.engine.doc().clone(), note: String::new() });
            }
            Action::SaveAs => self.save_as_dialog(),
            Action::Export => self.ui.export.open = true,
            Action::Settings => self.ui.settings = !self.ui.settings,
            _ => {}
        }
    }

    /// Fullscreen, unless the window is see-through: a Mac gives a fullscreen window a desktop of its
    /// own, with nothing behind it. Only the canvas is shown all the same.
    fn fill_screen(&self, ctx: &Context) {
        let on = self.ui.focus && self.glass.reach().is_none();
        ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Fullscreen(on));
    }

    /// Fade the window over the other programs with the pointer on the painting or on the program
    /// behind, or (`None`) make it a normal window again.
    pub fn see_through(&mut self, ctx: &Context, to: Option<Reach>) {
        let was = self.glass.reach();
        if let Err(e) = self.glass.set(to) {
            self.say(e);
            return;
        }
        if self.ui.focus && was.is_some() != to.is_some() {
            self.fill_screen(ctx);
        }
        if to == Some(Reach::Behind) {
            self.pointer = None;
        } else if was == Some(Reach::Behind) {
            // The bar or the other program had the keyboard.
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
        }
        ctx.request_repaint_of(egui::ViewportId::ROOT);
    }

    /// A file dialog, not hidden under a window that stays on top.
    pub fn dialog(&mut self) -> rfd::FileDialog {
        self.glass.step_down();
        rfd::FileDialog::new()
    }

    /// After a step through the history from the painting `was`.
    fn after_history(&mut self, was: *const Document) {
        let now = Arc::as_ptr(self.engine.doc());
        let by = self.reshaped.iter().find_map(|r| match (r.before.as_ptr(), r.after.as_ptr()) {
            ends if ends == (now, was) => Some(r.back),
            ends if ends == (was, now) => Some(r.by),
            _ => None,
        });
        if let Some(by) = by {
            self.map_perspective(by);
        }
        // The layer whose mask was being painted may be gone.
        self.engine.on_mask &= self.engine.active_layer().is_some_and(|l| l.mask.is_some());
        self.last_end = None;
    }

    fn cancel(&mut self) {
        if self.radial.take().is_some() {
            return;
        }
        match std::mem::replace(&mut self.drag, Drag::None) {
            Drag::None => {}
            Drag::Stroke(s) => {
                self.display.invalidate(Some(s.bounds()));
                return;
            }
            Drag::Perspective { start, .. } => {
                self.page.perspective = Some(*start);
                return;
            }
            _ => return,
        }
        if let Some(t) = self.transform.take() {
            self.display.invalidate(Some(t.area));
            self.tool = Tool::Brush;
        } else if self.crop.take().is_some() {
            self.tool = Tool::Brush;
        } else if let Some(p) = self.perspective_before.take() {
            self.page.perspective = p;
            self.tool = Tool::Brush;
        } else if self.ui.close_a_window() {
        } else if self.ui.focus {
            let ctx = self.ui.ctx.clone();
            if let Some(ctx) = ctx {
                self.act(&ctx, Action::Focus);
            }
        } else if self.engine.has_selection() {
            self.engine.run("select.deselect", json!({}));
        }
    }

    fn confirm(&mut self) {
        if self.transform.is_some() || self.tool == Tool::Perspective {
            self.set_tool(Tool::Brush);
        } else if self.crop.is_some() {
            self.apply_crop();
        }
    }

    pub fn apply_crop(&mut self) {
        if let Some(c) = self.crop.take() {
            let [x0, y0, x1, y1] = c.rect.map(|v| v.round() as i64);
            let [w, h] = self.engine.size();
            if [x0, y0, x1, y1] != [0, 0, i64::from(w), i64::from(h)] {
                self.reshape("image.crop", json!({ "x": x0, "y": y0, "width": (x1 - x0).max(1), "height": (y1 - y0).max(1) }));
                self.view.center = [self.view.center[0] - x0 as f64, self.view.center[1] - y0 as f64];
                self.apply_symmetry();
            }
        }
        self.tool = Tool::Brush;
    }

    /// Crop, scale or turn the whole painting. Its perspective goes along.
    pub fn reshape(&mut self, id: &str, p: serde_json::Value) -> bool {
        let [w, h] = self.engine.size().map(f64::from);
        let n = |k: &str| p[k].as_f64().unwrap_or(0.0);
        let (by, back): (Affine, Affine) = match id {
            "image.crop" => ([1.0, 0.0, 0.0, 1.0, -n("x"), -n("y")], [1.0, 0.0, 0.0, 1.0, n("x"), n("y")]),
            "image.imageSize" => ([n("width") / w, 0.0, 0.0, n("height") / h, 0.0, 0.0], [w / n("width"), 0.0, 0.0, h / n("height"), 0.0, 0.0]),
            "image.imageRotation.90cw" => ([0.0, 1.0, -1.0, 0.0, h, 0.0], [0.0, -1.0, 1.0, 0.0, 0.0, h]),
            "image.imageRotation.90ccw" => ([0.0, -1.0, 1.0, 0.0, 0.0, w], [0.0, 1.0, -1.0, 0.0, w, 0.0]),
            "image.imageRotation.flipCanvasHorizontal" => [[-1.0, 0.0, 0.0, 1.0, w, 0.0]; 2].into(),
            "image.imageRotation.flipCanvasVertical" => [[1.0, 0.0, 0.0, -1.0, 0.0, h]; 2].into(),
            _ => [[1.0, 0.0, 0.0, 1.0, 0.0, 0.0]; 2].into(),
        };
        let before = Arc::downgrade(self.engine.doc());
        if self.engine.run(id, p).is_none() {
            return false;
        }
        self.map_perspective(by);
        self.reshaped.retain(|r| r.before.strong_count() > 0 && r.after.strong_count() > 0);
        self.reshaped.push(Reshaped { before, after: Arc::downgrade(self.engine.doc()), by, back });
        true
    }

    /// Move the perspective with the page, and the one Escape goes back to.
    fn map_perspective(&mut self, by: Affine) {
        for p in [Some(&mut self.page.perspective), self.perspective_before.as_mut()].into_iter().flatten().flatten() {
            *p = p.mapped(by);
        }
    }

    /// Turn the perspective's ruler or grid on or off. The first time there is one to set up.
    fn switch_perspective(&mut self, ruler: bool) {
        let first = self.page.perspective.is_none();
        if first {
            self.set_tool(Tool::Perspective);
        }
        let Some(p) = &mut self.page.perspective else { return };
        if first {
            (p.ruler, p.grid) = (ruler, !ruler);
        } else if ruler {
            p.ruler = !p.ruler;
            let on = p.ruler;
            self.say(if on { "Perspective ruler on: strokes run to the vanishing points" } else { "Perspective ruler off" });
        } else {
            p.grid = !p.grid;
        }
    }

    /// The perspective whose lines strokes follow now.
    pub fn ruler(&self) -> Option<&Perspective> {
        self.page.perspective.as_ref().filter(|p| p.ruler)
    }

    pub fn apply_symmetry(&mut self) {
        let m = self.set.mirror;
        if self.mirror_on {
            let mut p = json!({ "mode": m.key() });
            if m.has_axes() {
                let most = if m == crate::settings::Mirror::Mandala { 10 } else { 12 };
                p["axes"] = json!(self.set.mirror_axes.clamp(3, most));
            }
            self.engine.run("paint.setSymmetry", p);
        } else if self.engine.st().symmetry.is_some() {
            self.engine.run("paint.symmetryDisable", json!({}));
        }
    }

    pub fn fit(&mut self, ctx: &Context) {
        self.zoom_goal = None;
        self.view = self.projection(ctx).fitted(self.engine.size(), self.canvas_area);
    }

    pub fn zoom_to(&mut self, ctx: &Context, zoom: f32) {
        let _ = ctx;
        self.zoom_goal = Some((zoom.clamp(crate::view::MIN_ZOOM, crate::view::MAX_ZOOM), self.canvas_area.center()));
    }

    fn ease_zoom(&mut self, ctx: &Context) {
        let Some((goal, at)) = self.zoom_goal else { return };
        let dt = ctx.input(|i| i.stable_dt).min(0.05);
        let left = (goal / self.view.zoom).ln();
        let done = left.abs() < 0.004;
        let zoom = if done { goal } else { self.view.zoom * (left * (1.0 - (-dt * 22.0).exp())).exp() };
        self.view = self.projection(ctx).zoomed_at(at, zoom);
        if done {
            self.zoom_goal = None;
        } else {
            ctx.request_repaint();
        }
    }

    pub fn turn_by(&mut self, ctx: &Context, by: f32) {
        self.view = self.projection(ctx).turned_at(self.canvas_area.center(), wrap(self.view.angle + by));
    }

    // ----- pages and files ---------------------------------------------------------------------

    fn show(&mut self, o: Opened) {
        self.transform = None;
        self.crop = None;
        self.drag = Drag::None;
        self.perspective_before = None;
        self.reshaped.clear();
        self.tool = if matches!(self.tool, Tool::Transform | Tool::Crop | Tool::Perspective) { Tool::Brush } else { self.tool };
        self.engine.open(o.doc.clone());
        restore(&mut self.engine, &o);
        self.display = Display::new(self.engine.size());
        self.shown = (self.engine.doc().id.0, self.engine.st().revision);
        self.ui.fit_pending = o.page.view.is_none();
        self.view = o.page.view.unwrap_or_default();
        self.page = o.page;
        self.saved_page = Some(self.page.clone());
        self.saved_history = true;
        self.last_end = None;
        self.ui.layer_thumbs.clear();
        self.ui.outline = None;
        self.load_references();
        if let Some(w) = o.warning {
            self.say(w);
        }
        self.apply_symmetry();
    }

    pub fn open_page(&mut self, ctx: &Context, id: &str) {
        if id == self.page_id {
            return;
        }
        self.save_now(true);
        // The page may still be on its way to disk.
        self.saver.wait();
        match storage::load_page(&self.book.dir_of(id)) {
            Ok(o) => {
                self.page_id = id.to_owned();
                self.book.set_current(id);
                self.show(o);
                self.saved = Some(self.shown);
            }
            Err(e) => self.say(e),
        }
        ctx.request_repaint();
    }

    pub fn new_page(&mut self, ctx: &Context, size: [u32; 2]) {
        self.save_now(true);
        let paper = self.page.paper;
        let n = self.book.pages().len() + 1;
        let page = Page { name: format!("Page {n}"), paper, ..Page::default() };
        self.add_page(ctx, blank(size[0], size[1]), page);
    }

    pub fn add_page(&mut self, ctx: &Context, doc: Document, page: Page) {
        self.page_id = self.book.add();
        self.show(Opened { doc, page, history: Vec::new(), warning: None });
        self.saved = None;
        self.changed_at = Instant::now();
        ctx.request_repaint();
    }

    pub fn open_file(&mut self, ctx: &Context, path: &Path) {
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if ext == crate::brushes::EXTENSION || ext == "abr" {
            self.import_brushes(path);
            return;
        }
        self.save_now(true);
        match import(path) {
            Ok((doc, note)) => {
                let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                self.add_page(ctx, doc, Page { name, ..Page::default() });
                if let Some(n) = note {
                    self.say(n);
                }
            }
            Err(e) => self.say(format!("Could not open it: {e}")),
        }
    }

    pub fn import_brushes(&mut self, path: &Path) {
        match self.lib.import(path) {
            Ok(ids) => {
                self.say(format!("Added {} brush{} to My brushes", ids.len(), if ids.len() == 1 { "" } else { "es" }));
                self.ui.category = Some(Category::Custom);
                if let Some(id) = ids.first() {
                    self.pick_brush(id);
                }
            }
            Err(e) => self.say(format!("Could not read the brushes: {e}")),
        }
    }

    fn open_dialog(&mut self, ctx: &Context) {
        let f = self.dialog()
            .add_filter("Paintings and pictures", &["pcraft", "psd", "psb", "kra", "ora", "xcf", "png", "jpg", "jpeg", "tif", "tiff", "webp", "bmp"])
            .add_filter("Brushes", &[crate::brushes::EXTENSION, "abr"])
            .pick_file();
        if let Some(f) = f {
            self.open_file(ctx, &f);
        }
    }

    fn save_as_dialog(&mut self) {
        let f = self.dialog()
            .add_filter("PhotoCraft painting (all layers)", &["pcraft"])
            .add_filter("Photoshop", &["psd"])
            .add_filter("OpenRaster", &["ora"])
            .set_file_name(format!("{}.pcraft", self.page.name))
            .save_file();
        if let Some(f) = f {
            let mut o = self.ui.export.clone();
            o.paper = false;
            self.export_to(&f, o);
        }
    }

    pub fn export_dialog(&mut self) {
        let o = self.ui.export.clone();
        let ext = o.format.extension();
        let f = self.dialog().add_filter(o.format.label(), &[ext]).set_file_name(format!("{}.{ext}", self.page.name)).save_file();
        if let Some(mut f) = f {
            if f.extension().is_none() {
                f.set_extension(ext);
            }
            self.export_to(&f, o);
        }
    }

    pub fn export_to(&mut self, path: &Path, o: crate::export::Options) {
        let (doc, paper, path) = (self.engine.doc().clone(), self.page.paper, path.to_owned());
        self.say("Exporting…");
        self.saver.send(Job::Run(Box::new(move || crate::export::export(&doc, &paper, &path, &o))));
    }

    pub fn export_timelapse(&mut self, seconds: u32) {
        let f = self.dialog().add_filter("Video", &["avi"]).set_file_name(format!("{} timelapse.avi", self.page.name)).save_file();
        if let Some(f) = f {
            let src = self.book.dir_of(&self.page_id).join(storage::REPLAY);
            self.say("Making the timelapse…");
            self.saver.send(Job::Run(Box::new(move || crate::replay::export(&src, &f, seconds))));
        }
    }

    /// Open a version in place of the painting, as one undo step.
    pub fn restore_version(&mut self, path: &Path) {
        match photocraft_format::load_path(path) {
            Ok(mut d) => {
                d.id = self.engine.doc().id;
                let all = d.bounds().union(&self.engine.doc().bounds());
                self.engine.commit("Restore version", &Arc::new(d), all);
                if let Some(top) = self.engine.doc().top_layer().filter(|_| self.engine.active_layer().is_none()) {
                    self.engine.select(top);
                }
                self.say("Version restored. Undo brings the painting back");
            }
            Err(e) => self.say(format!("Could not read this version: {e}")),
        }
    }

    fn paste_image(&mut self, img: &egui::ColorImage) {
        let [w, h] = img.size;
        let px: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_srgba_unmultiplied()).collect();
        self.place(w as u32, h as u32, &px, "Pasted");
    }

    /// Put a picture on a new layer in the middle of what is visible.
    pub fn place(&mut self, w: u32, h: u32, rgba: &[u8], name: &str) {
        use photocraft_color::PixelFormat;
        use photocraft_doc::{Layer, LayerContent};
        let c = self.view.center;
        let r = Rect::from_xywh(c[0] as i32 - w as i32 / 2, c[1] as i32 - h as i32 / 2, w, h);
        let s = photocraft_raster::Surface::from_interleaved(PixelFormat::RGBA8, r, rgba).convert(self.engine.doc().pixel_format());
        let layer = Layer::new(name, LayerContent::Raster(s));
        let (id, above) = (layer.id, self.engine.active());
        let done = self.engine.session.edit("Paste", |d, active| {
            d.insert_above(above, layer);
            *active = Some(id);
            Ok(())
        });
        if let Err(e) = done {
            self.say(e.to_string());
        }
    }

    // ----- saving ------------------------------------------------------------------------------

    fn state(&self) -> (u64, u64) {
        (self.engine.doc().id.0, self.engine.st().revision)
    }

    /// Send the page to the saving thread if anything changed.
    pub fn save_now(&mut self, history: bool) {
        self.page.active_layer = self.engine.active().map(|a| a.0);
        self.page.view = Some(self.view);
        let changed = self.saved != Some(self.state());
        if changed || self.saved_page.as_ref() != Some(&self.page) || (history && !self.saved_history) {
            // The paper is in the page's thumbnail, so a new one is worth a full save.
            let painting = changed || self.saved_page.as_ref().is_none_or(|p| p.paper != self.page.paper);
            let history = history && (changed || !self.saved_history);
            let steps = history.then(|| storage::steps_of(&self.engine.st().history));
            self.saver.send(Job::Save { dir: self.book.dir_of(&self.page_id), doc: self.engine.doc().clone(), painting, page: Box::new(self.page.clone()), history: steps });
            self.saving = true;
            self.saved_history = history || (!changed && self.saved_history);
            self.saved = Some(self.state());
            self.saved_page = Some(self.page.clone());
        }
        self.saved_at = Instant::now();
        if self.set != self.saved_set {
            match storage::write_json(&self.data.join("settings.json"), &self.set) {
                Ok(()) => self.saved_set = self.set.clone(),
                Err(e) => log::error!("settings: {e}"),
            }
        }
        self.keep_brush();
        if self.lib.dirty
            && let Err(e) = self.lib.save(&self.data.join("brushes.json"))
        {
            log::error!("brushes: {e}");
        }
    }

    /// After a stroke: remember its color and take a picture for the timelapse.
    pub fn painted(&mut self) {
        self.changed_at = Instant::now();
        if self.tool != Tool::Eraser && self.tool != Tool::Smudge {
            self.set.used_color(self.set.foreground);
        }
        if self.set.record && self.frame_at.elapsed().as_secs_f32() > 1.2 {
            self.page.worked += f64::from(self.frame_at.elapsed().as_secs_f32().min(30.0));
            self.frame_at = Instant::now();
            self.saver.send(Job::Frame { dir: self.book.dir_of(&self.page_id), doc: self.engine.doc().clone(), paper: self.page.paper });
        }
    }

    fn housekeeping(&mut self, ctx: &Context) {
        for d in self.saver.finished() {
            match d {
                Done::Saved(Ok(())) => self.saving = false,
                Done::Saved(Err(e)) => {
                    self.saving = false;
                    // Try again with the next change or in a while.
                    self.saved = None;
                    self.say(format!("Could not save: {e}"));
                }
                Done::Note(Ok(n) | Err(n)) => self.say(n),
            }
        }
        for n in std::mem::take(&mut self.engine.notices) {
            self.say(n);
        }
        let idle = matches!(self.drag, Drag::None) && self.transform.is_none();
        if self.saved != Some(self.state()) {
            let (still, long) = (self.changed_at.elapsed().as_secs_f32(), self.saved_at.elapsed().as_secs_f32());
            if idle && (still > 1.5 || long > 15.0) {
                self.save_now(false);
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(600));
        } else if !self.saved_history && idle {
            if self.changed_at.elapsed().as_secs_f32() > 6.0 {
                self.save_now(true);
            } else {
                ctx.request_repaint_after(std::time::Duration::from_secs(2));
            }
        } else if idle && self.saved_at.elapsed().as_secs_f32() > 30.0 {
            self.save_now(true);
        }
    }

    /// Bring the display up to the painting's current revision.
    fn sync_display(&mut self) {
        let state = self.state();
        if state == self.shown {
            return;
        }
        if self.display.size() != self.engine.size() || state.0 != self.shown.0 {
            self.display = Display::new(self.engine.size());
        } else {
            let damage = self.engine.st().damage_since(self.shown.1);
            if damage.is_none_or(|r| !r.is_empty()) {
                self.display.invalidate(damage);
            }
        }
        self.shown = state;
        self.changed_at = Instant::now();
    }

    /// The display already shows the painting as it is now.
    pub fn display_is_current(&mut self) {
        self.shown = self.state();
    }

    // ----- references --------------------------------------------------------------------------

    fn load_references(&mut self) {
        self.ui.board.clear();
        let dir = self.book.dir_of(&self.page_id);
        for r in &self.page.references {
            match image::open(dir.join(&r.file)) {
                Ok(i) => self.ui.board.push(crate::ui::board::Picture::new(r.clone(), i.to_rgba8())),
                Err(e) => log::warn!("reference {}: {e}", r.file),
            }
        }
    }

    pub fn add_reference(&mut self, bytes: &[u8]) {
        let img = match image::load_from_memory(bytes) {
            Ok(i) => i,
            Err(e) => return self.say(format!("Not a picture: {e}")),
        };
        // A board shows pictures small: keep them at a size that costs little.
        let img = if img.width().max(img.height()) > 2048 { img.thumbnail(2048, 2048) } else { img };
        let file = format!("reference-{}-{}.png", storage::stamp(std::time::SystemTime::now()), self.page.references.len());
        let path = self.book.dir_of(&self.page_id).join(&file);
        if let Err(e) = img.save(&path) {
            return self.say(format!("Could not keep the picture: {e}"));
        }
        let n = self.page.references.len() as f32;
        let r = storage::Reference { file, pos: [12.0 + 26.0 * n, 12.0 + 26.0 * n], width: 240.0 };
        self.page.references.push(r.clone());
        self.ui.board.push(crate::ui::board::Picture::new(r, img.to_rgba8()));
        self.ui.show_board = true;
    }

    fn take_dropped(&mut self, ctx: &Context) {
        for f in ctx.input(|i| i.raw.dropped_files.clone()) {
            let path = f.path().to_owned();
            let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            if !["png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff"].contains(&ext.as_str()) {
                self.open_file(ctx, &path);
                continue;
            }
            match std::fs::read(&path) {
                Ok(b) => self.add_reference(&b),
                Err(e) => self.say(e.to_string()),
            }
        }
    }

    // ----- frame -------------------------------------------------------------------------------

    pub fn frame(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.ui.ctx = Some(ctx.clone());
        self.handle_keys(&ctx);
        self.take_dropped(&ctx);
        self.ease_zoom(&ctx);
        self.sync_display();
        crate::ui::show(self, ui);
        if !matches!(self.drag, Drag::Stroke(_)) && !self.waiting.is_empty() {
            for a in std::mem::take(&mut self.waiting) {
                self.act(&ctx, a);
            }
            ctx.request_repaint();
        }
        self.glass.hold(self.set.see_through);
        self.housekeeping(&ctx);
    }

    pub fn finish(&mut self) {
        if self.transform.is_some() {
            self.apply_transform();
        }
        self.save_now(true);
        if let Some(pad) = &self.ui.pad {
            pad.save(&self.data.join("palette.png"));
        }
        self.saver.wait();
    }

    pub fn set_foreground(&mut self, c: [f32; 3]) {
        self.set.foreground = floats(bytes(c));
    }
}

fn digit(k: Key) -> Option<usize> {
    [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9].iter().position(|d| *d == k)
}

/// A screen rect around a point.
pub fn around(p: Pos2, r: f32) -> ScreenRect {
    ScreenRect::from_center_size(pos2(p.x, p.y), Vec2::splat(r * 2.0))
}

/// Where a floating window starts out: beside the canvas's top corner.
pub fn beside(area: ScreenRect, left_handed: bool, size: Vec2) -> Pos2 {
    if left_handed { area.left_top() + vec2(14.0, 14.0) } else { pos2(area.right() - size.x - 14.0, area.top() + 14.0) }
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, ctx: &Context, raw: &mut egui::RawInput) {
        self.take_input(ctx, raw);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.frame(ui);
    }

    fn on_exit(&mut self) {
        self.finish();
    }
}
