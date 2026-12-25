//! The whole app, driven frame by frame with a simulated pen, mouse and keyboard.

use egui::{Context, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, vec2};
use mypaint::app::{App, Start, Tool};
use mypaint::tablet::{Feed, Pen};
use photocraft_geom::Rect as Px;

struct Driver {
    ctx: Context,
    app: App,
    feed: Feed,
    time: f64,
    mods: Modifiers,
    data: std::path::PathBuf,
}

impl Driver {
    fn new(name: &str) -> Self {
        let data = std::env::temp_dir().join(format!("mypaint-app-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("settings.json"), r#"{"new_size": [800, 600], "stabilizer": 0.0}"#).unwrap();
        Self::open(data)
    }

    fn open(data: std::path::PathBuf) -> Self {
        let ctx = Context::default();
        mypaint::ui::theme::apply(&ctx);
        egui_extras::install_image_loaders(&ctx);
        let feed = Feed::default();
        let app = App::with(&ctx, Start::load(data.clone(), None), feed.clone());
        let mut d = Self { ctx, app, feed, time: 1.0, mods: Modifiers::NONE, data };
        for _ in 0..3 {
            d.frame(Vec::new());
        }
        d
    }

    fn frame(&mut self, mut events: Vec<Event>) {
        self.time += 1.0 / 60.0;
        events.insert(0, Event::ModifiersChanged(self.mods));
        let mut raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1400.0, 900.0))),
            time: Some(self.time),
            focused: true,
            events,
            ..Default::default()
        };
        self.app.take_input(&self.ctx.clone(), &mut raw);
        let app = &mut self.app;
        let mut out = self.ctx.run_ui(raw, |ui| app.frame(ui));
        // Nothing is drawn here, so nobody takes the textures.
        out.textures_delta.clear();
    }

    fn at(&self, doc: [f64; 2]) -> Pos2 {
        self.app.projection(&self.ctx).to_screen(doc)
    }

    fn button(&self, pos: Pos2, button: PointerButton, pressed: bool) -> Event {
        Event::PointerButton { pos, button, pressed, modifiers: self.mods }
    }

    /// A stroke along document points; `pen` gives the reading at 0..=1 of the way.
    fn stroke(&mut self, from: [f64; 2], to: [f64; 2], pen: impl Fn(f32) -> Option<Pen>) {
        let n = 30;
        for i in 0..=n {
            let t = f64::from(i) / f64::from(n);
            let p = self.at([from[0] + (to[0] - from[0]) * t, from[1] + (to[1] - from[1]) * t]);
            self.feed.set(pen(t as f32));
            let mut e = vec![Event::PointerMoved(p)];
            if i == 0 {
                e.push(self.button(p, PointerButton::Primary, true));
            }
            self.frame(e);
        }
        let p = self.at(to);
        self.frame(vec![self.button(p, PointerButton::Primary, false)]);
        self.feed.set(None);
        self.frame(Vec::new());
    }

    fn key(&mut self, key: Key, mods: Modifiers) {
        self.down(key, mods);
        self.up(key);
    }

    fn down(&mut self, key: Key, mods: Modifiers) {
        self.mods = mods;
        self.frame(vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: mods }]);
    }

    fn up(&mut self, key: Key) {
        self.frame(vec![Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: self.mods }]);
        self.mods = Modifiers::NONE;
        self.frame(Vec::new());
    }

    fn color(&self, x: i32, y: i32) -> [f32; 4] {
        photocraft_compose::render(self.app.engine.doc(), Px::new(x, y, x + 1, y + 1)).get(x, y)
    }

    /// How many pixels of column `x` are painted.
    fn thickness(&self, x: i32) -> usize {
        let b = photocraft_compose::render(self.app.engine.doc(), Px::new(x, 0, x + 1, 600));
        b.px.iter().filter(|p| p[3] > 0.5).count()
    }

    /// Let the canvas catch up and make sure it shows the painting everywhere.
    fn check_canvas(&mut self) {
        for _ in 0..30 {
            self.frame(Vec::new());
        }
        let wrong = self.app.display.wrong(self.app.engine.doc());
        assert!(wrong.is_empty(), "the canvas still shows something old in {wrong:?}");
    }

    /// While transforming, the canvas shows everything but the moving part.
    fn check_transform_base(&mut self) {
        for _ in 0..30 {
            self.frame(Vec::new());
        }
        let base = self.app.transform.as_ref().expect("a transform").base.clone();
        let wrong = self.app.display.wrong(&base);
        assert!(wrong.is_empty(), "the moving part is still on the canvas in {wrong:?}");
    }

    fn undo_steps(&self) -> usize {
        self.app.engine.st().history.past_len()
    }
}

impl Drop for Driver {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.data);
    }
}

fn pressing(p: f32) -> Option<Pen> {
    Some(Pen { pressure: p, ..Pen::default() })
}

#[test]
fn pen_pressure_shapes_the_stroke_and_a_mouse_paints_evenly() {
    let mut d = Driver::new("pressure");
    d.app.pick_brush("digital/round");
    d.app.brush_mut().settings.size = 40.0;
    d.stroke([100.0, 150.0], [700.0, 150.0], |t| pressing(0.05 + 0.95 * t));
    let (thin, thick) = (d.thickness(150), d.thickness(650));
    assert!(thin < 14 && thick > 32, "from {thin} to {thick} pixels");
    let steps: Vec<_> = (2..13).map(|i| d.thickness(i * 50)).collect();
    assert!(steps.windows(2).all(|w| w[1] >= w[0]), "the stroke does not swell evenly: {steps:?}");
    assert_eq!(d.undo_steps(), 1);

    // A firm curve makes the same hand paint thinner.
    d.app.set.pen.curve = vec![[0.0, 0.0], [0.5, 0.1], [1.0, 1.0]];
    d.stroke([100.0, 400.0], [700.0, 400.0], |_| pressing(0.5));
    let both = d.thickness(400);
    d.key(Key::Z, Modifiers::COMMAND);
    let firm = both - d.thickness(400);
    d.key(Key::Z, Modifiers::COMMAND);
    assert_eq!((d.undo_steps(), d.thickness(400)), (0, 0));
    d.stroke([100.0, 400.0], [700.0, 400.0], |_| None);
    let mouse = d.thickness(400);
    assert!(firm < 20 && mouse >= 38, "firm {firm}, mouse {mouse}");
}

#[test]
fn the_eraser_end_erases_and_the_tip_paints_again() {
    let mut d = Driver::new("eraser");
    d.app.pick_brush("digital/opaque");
    d.stroke([100.0, 300.0], [700.0, 300.0], |_| pressing(1.0));
    assert!(d.color(400, 300)[3] > 0.9);
    d.stroke([400.0, 200.0], [400.0, 400.0], |_| Some(Pen { pressure: 1.0, eraser: true, ..Pen::default() }));
    assert!(d.color(400, 300)[3] < 0.05 && d.color(200, 300)[3] > 0.9);
    assert_eq!(d.app.tool, Tool::Brush);
}

#[test]
fn a_held_tool_key_is_a_loan_and_a_tap_is_a_switch() {
    let mut d = Driver::new("loan");
    d.app.pick_brush("digital/opaque");
    d.stroke([100.0, 300.0], [700.0, 300.0], |_| pressing(1.0));
    d.down(Key::E, Modifiers::NONE);
    d.stroke([400.0, 200.0], [400.0, 400.0], |_| pressing(1.0));
    d.up(Key::E);
    assert!(d.color(400, 300)[3] < 0.05, "E did not erase");
    assert_eq!(d.app.tool, Tool::Brush);
    d.key(Key::E, Modifiers::NONE);
    assert_eq!(d.app.tool, Tool::Eraser);
}

#[test]
fn keys_pressed_before_the_pen_lifts_are_not_lost() {
    let mut d = Driver::new("early");
    d.app.pick_brush("digital/opaque");
    let (a, b) = (d.at([200.0, 300.0]), d.at([600.0, 300.0]));
    d.frame(vec![Event::PointerMoved(a), d.button(a, PointerButton::Primary, true)]);
    d.frame(vec![Event::PointerMoved(b)]);
    let key = |key, pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
    d.frame(vec![d.button(b, PointerButton::Primary, false), key(Key::Y, true), key(Key::Y, false), key(Key::L, true), key(Key::L, false)]);
    d.frame(Vec::new());
    assert!(d.app.mirror_on, "Y was lost");
    assert_eq!((d.app.tool, d.undo_steps()), (Tool::Lasso, 1));
}

#[test]
fn alt_picks_a_color_and_space_moves_the_canvas() {
    let mut d = Driver::new("alt");
    d.app.pick_brush("digital/opaque");
    d.app.set.foreground = [0.8, 0.2, 0.1];
    d.stroke([100.0, 300.0], [700.0, 300.0], |_| pressing(1.0));
    d.app.set.foreground = [0.0; 3];
    d.mods = Modifiers::ALT;
    d.frame(Vec::new());
    d.stroke([400.0, 300.0], [402.0, 300.0], |_| pressing(1.0));
    d.mods = Modifiers::NONE;
    d.frame(Vec::new());
    assert!((d.app.set.foreground[0] - 0.8).abs() < 0.02, "{:?}", d.app.set.foreground);

    let before = d.app.view.center;
    d.down(Key::Space, Modifiers::NONE);
    let (a, b) = (d.at([400.0, 300.0]), d.at([400.0, 300.0]) + vec2(120.0, 0.0));
    d.frame(vec![Event::PointerMoved(a), d.button(a, PointerButton::Primary, true)]);
    d.frame(vec![Event::PointerMoved(b)]);
    d.frame(vec![d.button(b, PointerButton::Primary, false)]);
    d.up(Key::Space);
    assert!(d.app.view.center[0] < before[0] - 50.0);
    assert_eq!((d.undo_steps(), d.app.tool), (1, Tool::Brush), "neither is an edit");
}

#[test]
fn the_pen_button_opens_the_radial_menu_and_letting_go_chooses() {
    let mut d = Driver::new("radial");
    let p = d.at([400.0, 300.0]);
    d.feed.set(pressing(0.0));
    d.frame(vec![Event::PointerMoved(p), d.button(p, PointerButton::Secondary, true)]);
    assert!(d.app.radial.is_some());
    // The fifth of eight slots is straight down: a bristle brush.
    d.frame(vec![Event::PointerMoved(p + vec2(0.0, 70.0))]);
    d.frame(vec![d.button(p + vec2(0.0, 70.0), PointerButton::Secondary, false)]);
    assert!(d.app.radial.is_none());
    assert_eq!(d.app.brush().id, "oil/bristle-flat");
}

#[test]
fn a_resting_palm_does_nothing_but_fingers_move_the_canvas() {
    let mut d = Driver::new("palm");
    d.app.pick_brush("digital/opaque");
    let touch = |d: &mut Driver, p: Pos2, phase, extra: Vec<Event>| {
        let mut e = vec![Event::Touch { device_id: egui::TouchDeviceId(1), id: egui::TouchId::from(1u64), phase, pos: p, force: None }];
        e.extend(extra);
        d.frame(e);
    };
    let (a, b) = (d.at([300.0, 300.0]), d.at([300.0, 300.0]) + vec2(90.0, 0.0));
    for pen_near in [true, false] {
        if pen_near {
            d.stroke([100.0, 100.0], [700.0, 100.0], |_| pressing(1.0));
        } else {
            d.time += 5.0;
            d.frame(Vec::new());
        }
        // The system reports the pen for a moment after it lifts.
        d.time += 0.1;
        let (view, steps) = (d.app.view, d.undo_steps());
        let down = vec![Event::PointerMoved(a), d.button(a, PointerButton::Primary, true)];
        touch(&mut d, a, egui::TouchPhase::Start, down);
        touch(&mut d, b, egui::TouchPhase::Move, vec![Event::PointerMoved(b)]);
        let up = vec![d.button(b, PointerButton::Primary, false)];
        touch(&mut d, b, egui::TouchPhase::End, up);
        d.frame(Vec::new());
        assert_eq!(d.undo_steps(), steps, "a finger painted");
        assert_eq!(d.app.view != view, !pen_near, "pen near: {pen_near}");
    }
}

#[test]
fn transform_moves_the_paint_and_escape_leaves_it() {
    let mut d = Driver::new("transform");
    d.app.pick_brush("digital/opaque");
    d.app.brush_mut().settings.size = 60.0;
    d.stroke([200.0, 300.0], [260.0, 300.0], |_| pressing(1.0));
    let step = |d: &mut Driver, finish: Key| {
        d.key(Key::T, Modifiers::COMMAND);
        assert_eq!(d.app.tool, Tool::Transform);
        d.stroke([230.0, 300.0], [530.0, 300.0], |_| None);
        d.key(finish, Modifiers::NONE);
        assert!(d.app.transform.is_none());
    };
    step(&mut d, Key::Escape);
    d.check_canvas();
    assert!(d.color(230, 300)[3] > 0.9 && d.color(530, 300)[3] < 0.05);
    step(&mut d, Key::Enter);
    assert!(d.color(230, 300)[3] < 0.05 && d.color(530, 300)[3] > 0.9, "{:?}", d.app.ui.toasts);
    d.check_canvas();
}

#[test]
fn a_crash_loses_nothing_that_was_saved_in_the_background() {
    let mut d = Driver::new("crash");
    d.app.pick_brush("ink/g-pen");
    d.app.brush_mut().settings.size = 33.0;
    d.stroke([100.0, 300.0], [700.0, 300.0], |_| pressing(1.0));
    d.app.save_now(true);
    d.app.saver.wait();
    // Gone without a goodbye: only what is on disk remains.
    let data = d.data.clone();
    let mut again = Driver::open(data);
    assert!(again.color(400, 300)[3] > 0.9);
    assert_eq!((again.app.brush().id.as_str(), again.app.brush().settings.size), ("ink/g-pen", 33.0));
    again.key(Key::Z, Modifiers::COMMAND);
    assert!(again.color(400, 300)[3] < 0.05, "undo reaches back past the restart");
}

#[test]
fn the_interface_hides_without_moving_the_painting() {
    let mut d = Driver::new("hide");
    let before = d.at([400.0, 300.0]);
    d.key(Key::Tab, Modifiers::NONE);
    assert!(d.app.ui.hidden && d.app.canvas_area.width() > 1390.0);
    assert_eq!(d.at([400.0, 300.0]), before);
}

#[test]
fn the_canvas_always_shows_the_painting() {
    use serde_json::json;
    let mut d = Driver::new("canvas");
    let line = |d: &mut Driver, id: &str, a: [f64; 2], b: [f64; 2]| {
        d.app.pick_brush(id);
        d.stroke(a, b, |t| pressing(0.3 + 0.7 * t));
        d.check_canvas();
    };
    line(&mut d, "digital/soft-round", [60.0, 60.0], [740.0, 540.0]);
    d.app.act(&d.ctx.clone(), mypaint::keymap::Action::NewLayer);
    line(&mut d, "oil/bristle-flat", [60.0, 540.0], [740.0, 60.0]);
    d.app.act(&d.ctx.clone(), mypaint::keymap::Action::NewLayer);
    line(&mut d, "watercolor/wet-wash", [60.0, 300.0], [740.0, 300.0]);
    let id = d.app.engine.active().unwrap();
    d.app.engine.props(id, json!({ "blend": "multiply", "opacity": 0.6 }), None);
    d.check_canvas();
    // Painting on the middle layer, with one above and one below.
    d.app.engine.run("layer.selectBelow", json!({}));
    line(&mut d, "mixing/smudge", [200.0, 100.0], [600.0, 500.0]);
    line(&mut d, "erasers/soft-eraser", [100.0, 450.0], [700.0, 450.0]);
    for zoom in [0.3, 1.0, 5.0] {
        d.app.view.zoom = zoom;
        line(&mut d, "digital/round", [300.0, 200.0], [500.0, 420.0]);
    }
    d.app.view.zoom = 1.0;
    // A large move with a turn: the whole layer lands somewhere else.
    d.key(Key::T, Modifiers::COMMAND);
    if let Some(t) = &mut d.app.transform {
        t.now.center = [t.now.center[0] + 130.0, t.now.center[1] + 90.0];
        t.now.scale = [0.8, 0.7];
        t.now.angle = 0.4;
    }
    d.key(Key::Enter, Modifiers::NONE);
    d.check_canvas();
    for (cmd, p) in [
        ("select.rect", json!({ "x": 100, "y": 100, "width": 300, "height": 200 })),
        ("edit.clear", json!({})),
        ("select.deselect", json!({})),
        ("layer.layerMask.hideAll", json!({})),
        ("layer.layerMask.delete", json!({})),
        ("layer.mergeDown", json!({})),
        ("image.crop", json!({ "x": -40, "y": 30, "width": 900, "height": 500 })),
    ] {
        assert!(d.app.engine.run(cmd, p).is_some(), "{cmd}: {:?}", d.app.engine.notices);
        d.check_canvas();
    }
    while d.undo_steps() > 0 {
        d.key(Key::Z, Modifiers::COMMAND);
        d.check_canvas();
    }
    for _ in 0..12 {
        d.key(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT);
        d.check_canvas();
    }
}

#[test]
fn a_zoomed_out_canvas_follows_a_large_transform() {
    let mut d = Driver::new("large");
    d.app.new_page(&d.ctx.clone(), [2560, 1600]);
    d.check_canvas();
    d.app.pick_brush("digital/opaque");
    d.app.brush_mut().settings.size = 48.0;
    for y in [300.0, 500.0, 800.0] {
        d.stroke([200.0, y], [1400.0, y + 100.0], |_| pressing(1.0));
    }
    assert!(d.app.view.zoom < 0.5, "this is about a zoomed-out canvas");
    d.key(Key::T, Modifiers::COMMAND);
    d.check_transform_base();
    d.stroke([800.0, 550.0], [1960.0, 1300.0], |_| None);
    d.key(Key::Enter, Modifiers::NONE);
    d.check_canvas();
}
