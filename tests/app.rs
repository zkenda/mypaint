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
    /// What the last frame drew.
    drawn: Vec<egui::epaint::ClippedShape>,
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
        let mut d = Self { ctx, app, feed, time: 1.0, mods: Modifiers::NONE, data, drawn: Vec::new() };
        for _ in 0..3 {
            d.frame(Vec::new());
        }
        d
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.frame_with(events, |_| {});
    }

    /// A frame in which `also` reaches the app after its input was read.
    fn frame_with(&mut self, mut events: Vec<Event>, also: impl FnOnce(&mut App)) {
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
        also(&mut self.app);
        let app = &mut self.app;
        let mut out = self.ctx.run_ui(raw, |ui| app.frame(ui));
        // Nothing is drawn here, so nobody takes the textures.
        out.textures_delta.clear();
        self.drawn = out.shapes;
    }

    /// The middle of `text` on the screen.
    fn text(&self, text: &str) -> Pos2 {
        let found = self.drawn.iter().find_map(|c| match &c.shape {
            egui::Shape::Text(t) if t.galley.text() == text => Some(t.visual_bounding_rect().center()),
            _ => None,
        });
        found.unwrap_or_else(|| panic!("{text:?} is not on the screen"))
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
fn a_pen_that_stays_low_is_fitted_with_one_hard_press() {
    let mut d = Driver::new("fit");
    d.app.pick_brush("digital/round");
    d.app.brush_mut().settings.size = 40.0;
    // However hard this pen is pressed, it reports a twelfth of what it could.
    let low = |t: f32| pressing(0.08 * t);
    d.stroke([100.0, 300.0], [700.0, 300.0], low);
    assert!(d.thickness(680) < 10, "{} pixels before", d.thickness(680));
    d.key(Key::Z, Modifiers::COMMAND);

    // Press the pen at `at` with each of these readings, one a frame, and lift.
    let press = |d: &mut Driver, at: Pos2, readings: &[f32]| {
        d.feed.set(pressing(0.0));
        d.frame(vec![Event::PointerMoved(at)]);
        for (i, p) in readings.iter().enumerate() {
            d.feed.set(pressing(*p));
            d.frame(if i == 0 { vec![d.button(at, PointerButton::Primary, true)] } else { vec![Event::PointerMoved(at)] });
        }
        d.feed.set(pressing(0.0));
        d.frame(vec![d.button(at, PointerButton::Primary, false)]);
        for _ in 0..3 {
            d.frame(Vec::new());
        }
    };
    d.app.ui.settings = true;
    for _ in 0..5 {
        d.frame(Vec::new());
    }
    let button = d.text("Fit to my pen");
    press(&mut d, button, &[0.01, 0.01]);
    assert_eq!((d.app.ui.fitting, d.app.set.pen.full), (Some(0.0), 1.0), "the click on the button is not the press");
    let area = d.text("Press here as hard as for your darkest line, then lift");
    press(&mut d, area, &[0.02, 0.08, 0.05]);
    assert_eq!(d.app.ui.fitting, None);
    assert!((d.app.set.pen.full - 0.072).abs() < 1e-4, "{}", d.app.set.pen.full);

    d.app.ui.settings = false;
    d.feed.set(None);
    d.frame(Vec::new());
    d.stroke([100.0, 300.0], [700.0, 300.0], low);
    let (thin, thick) = (d.thickness(150), d.thickness(680));
    assert!(thin < 14 && thick > 32, "from {thin} to {thick} pixels after");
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
fn the_barrel_button_windows_reports_apart_acts_as_the_right_button() {
    let mut d = Driver::new("barrel");
    let p = d.at([400.0, 300.0]);
    d.frame(vec![Event::PointerMoved(p)]);
    d.frame_with(vec![Event::PointerMoved(p)], |a| a.barrel(true, false, None, 0.0));
    assert!(d.app.radial.is_some());
    d.frame(vec![Event::PointerMoved(p + vec2(0.0, 70.0))]);
    d.frame_with(vec![Event::PointerMoved(p + vec2(0.0, 70.0))], |a| a.barrel(false, false, None, 0.0));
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

#[test]
fn everything_behind_a_menu_or_button_works() {
    use mypaint::keymap::Action as A;
    use mypaint::settings::Mirror;
    use serde_json::json;
    let mut d = Driver::new("menus");
    d.app.pick_brush("digital/opaque");
    d.stroke([100.0, 300.0], [700.0, 300.0], |_| pressing(1.0));
    let ctx = d.ctx.clone();
    let first = d.app.engine.active().unwrap();
    d.app.act(&ctx, A::NewLayer);
    let second = d.app.engine.active().unwrap();
    d.stroke([400.0, 100.0], [400.0, 500.0], |_| pressing(1.0));
    let mut run = |id: &str, p: serde_json::Value| {
        assert!(d.app.engine.run(id, p).is_some(), "{id}: {:?}", d.app.engine.notices);
        d.app.engine.doc().clone()
    };
    // The layer list: dragging, soloing, masks, groups, merging.
    let doc = run("layer.moveTo", json!({ "layer": first.0, "target": second.0, "position": "above" }));
    assert_eq!(doc.top_layer(), Some(first));
    run("layer.showOnly", json!({ "layer": first.0 }));
    run("layer.showOnly", json!({ "layer": first.0 }));
    run("layer.layerMask.revealAll", json!({}));
    assert!(!run("layer.layerMask.enabled", json!({ "enabled": false })).layers.iter().filter_map(|l| l.mask.as_ref()).any(|m| m.enabled));
    run("layer.layerMask.enabled", json!({ "enabled": true }));
    run("layer.layerMask.apply", json!({}));
    run("select.rect", json!({ "x": 10, "y": 10, "width": 300, "height": 300 }));
    run("layer.layerMask.revealSelection", json!({}));
    run("layer.layerMask.delete", json!({}));
    run("layer.new.groupFromLayers", json!({}));
    let group = d.app.engine.active_layer().unwrap().clone();
    assert!(group.is_group());
    let mut run = |id: &str, p: serde_json::Value| {
        assert!(d.app.engine.run(id, p).is_some(), "{id}: {:?}", d.app.engine.notices);
        d.app.engine.doc().clone()
    };
    let inside = run("layer.moveTo", json!({ "layer": second.0, "target": group.id.0, "position": "into" }));
    assert_eq!(inside.layers.len(), 1, "both layers are in the group now");
    run("layer.select", json!({ "layer": group.id.0 }));
    run("layer.ungroupLayers", json!({}));
    run("layer.stampVisible", json!({}));
    run("layer.selectBelow", json!({}));
    run("layer.selectAbove", json!({}));
    run("layer.mergeVisible", json!({}));
    let flat = run("layer.flattenImage", json!({}));
    assert_eq!(flat.layers.len(), 1);
    for turn in ["90ccw", "90cw", "flipCanvasHorizontal", "flipCanvasVertical"] {
        run(&format!("image.imageRotation.{turn}"), json!({}));
    }
    while d.undo_steps() > 2 {
        d.key(Key::Z, Modifiers::COMMAND);
    }

    // Every action by itself, over a painting with something on it. Those that open a file dialog wait for a person.
    for a in mypaint::keymap::all().filter(|a| !a.is_held() && !matches!(a, A::Open | A::SaveAs)) {
        d.app.act(&ctx, a);
        d.frame(Vec::new());
        d.app.transform = None;
        d.frame(Vec::new());
    }
    let complaints: Vec<_> = d.app.ui.toasts.iter().map(|t| t.0.clone()).filter(|t| t.contains("annot") || t.contains("nvalid") || t.contains("nknown")).collect();
    assert!(complaints.is_empty(), "{complaints:?}");

    for (m, name, _) in Mirror::ALL {
        d.app.set.mirror = m;
        d.app.mirror_on = true;
        d.app.engine.notices.clear();
        d.app.apply_symmetry();
        assert!(d.app.engine.notices.is_empty() && d.app.engine.st().symmetry.is_some(), "{name}: {:?}", d.app.engine.notices);
    }
}

#[test]
fn fill_wand_lasso_and_clipboard() {
    let mut d = Driver::new("fill");
    let ctx = d.ctx.clone();
    d.app.pick_brush("digital/opaque");
    // A closed frame to fill.
    d.app.set.shape_filled = false;
    d.app.set_tool(Tool::Shape);
    d.stroke([200.0, 200.0], [500.0, 400.0], |_| None);
    d.app.set.foreground = [0.1, 0.7, 0.2];
    d.app.set_tool(Tool::Fill);
    let p = d.at([350.0, 300.0]);
    d.frame(vec![Event::PointerMoved(p), d.button(p, PointerButton::Primary, true)]);
    d.frame(vec![d.button(p, PointerButton::Primary, false)]);
    assert!(d.color(350, 300)[1] > 0.65 && d.color(100, 100)[3] < 0.01, "{:?}", d.app.ui.toasts);
    d.app.set_tool(Tool::Wand);
    d.frame(vec![Event::PointerMoved(p), d.button(p, PointerButton::Primary, true)]);
    d.frame(vec![d.button(p, PointerButton::Primary, false)]);
    assert!(d.app.engine.has_selection());
    d.app.act(&ctx, mypaint::keymap::Action::Cut);
    assert!(d.color(350, 300)[3] < 0.05);
    d.app.act(&ctx, mypaint::keymap::Action::Deselect);
    d.app.act(&ctx, mypaint::keymap::Action::Paste);
    assert!(d.color(350, 300)[1] > 0.65 && d.app.engine.doc().layers.len() == 2);
    // A round lasso, then a stroke across it stays inside.
    d.app.act(&ctx, mypaint::keymap::Action::NewLayer);
    d.app.set_tool(Tool::Lasso);
    for i in 0..=24 {
        let a = f64::from(i) / 24.0 * std::f64::consts::TAU;
        let p = d.at([600.0 + 80.0 * a.cos(), 500.0 + 60.0 * a.sin()]);
        let mut e = vec![Event::PointerMoved(p)];
        if i == 0 {
            e.push(d.button(p, PointerButton::Primary, true));
        } else if i == 24 {
            e.push(d.button(p, PointerButton::Primary, false));
        }
        d.frame(e);
    }
    d.app.pick_brush("digital/opaque");
    d.stroke([450.0, 500.0], [750.0, 500.0], |_| None);
    assert!(d.color(600, 500)[3] > 0.9 && d.color(480, 500)[3] < 0.01 && d.color(720, 500)[3] < 0.01);
    assert!(d.app.engine.notices.is_empty() && d.app.ui.toasts.is_empty(), "{:?}", d.app.ui.toasts);
}

#[test]
fn versions_and_pages() {
    let mut d = Driver::new("versions");
    let ctx = d.ctx.clone();
    d.app.pick_brush("digital/opaque");
    d.stroke([100.0, 300.0], [700.0, 300.0], |_| pressing(1.0));
    d.app.act(&ctx, mypaint::keymap::Action::Save);
    d.app.saver.wait();
    let dir = d.app.book.dir_of(&d.app.page_id);
    let v = mypaint::storage::versions(&dir);
    assert_eq!(v.len(), 1);
    d.app.act(&ctx, mypaint::keymap::Action::Clear);
    d.app.act(&ctx, mypaint::keymap::Action::SelectAll);
    d.app.act(&ctx, mypaint::keymap::Action::Clear);
    assert!(d.color(400, 300)[3] < 0.01);
    d.app.restore_version(&v[0].path);
    assert!(d.color(400, 300)[3] > 0.9);
    d.check_canvas();

    let first = d.app.page_id.clone();
    d.app.new_page(&ctx, [500, 500]);
    d.stroke([100.0, 100.0], [300.0, 100.0], |_| pressing(1.0));
    d.key(Key::PageUp, Modifiers::NONE);
    assert_eq!((d.app.page_id.clone(), d.app.engine.size()), (first, [800, 600]));
    assert!(d.color(400, 300)[3] > 0.9);
    d.key(Key::PageDown, Modifiers::NONE);
    assert_eq!(d.app.engine.size(), [500, 500]);
    assert!(d.color(200, 100)[3] > 0.9, "the second page was saved on the way out");
}

#[test]
fn photoshop_brushes_can_be_imported() {
    use serde_json::json;
    let mut d = Driver::new("abr");
    let file = d.data.join("set.abr");
    let mut s = photocraft_engine::Session::new();
    let names: Vec<String> = s.tools.presets.iter().map(|p| p.name.clone()).collect();
    s.execute("brush.presets.exportAbr", json!({ "path": file.to_string_lossy(), "presets": names })).unwrap();
    d.app.import_brushes(&file);
    let own: Vec<_> = d.app.lib.in_category(mypaint::brushes::Category::Custom).cloned().collect();
    assert!(own.len() > 5, "{:?}", d.app.ui.toasts);
    assert!(own.iter().any(|b| b.settings.tip.bitmap().is_some()), "no sampled tip came along");
    d.stroke([100.0, 300.0], [700.0, 300.0], |_| pressing(1.0));
    assert_eq!(d.undo_steps(), 1);
}

#[test]
fn every_brush_paints_erases_and_blends_on_the_canvas() {
    let mut d = Driver::new("brushes");
    let ids: Vec<String> = d.app.lib.all().map(|b| b.id.clone()).collect();
    for (i, id) in ids.iter().enumerate() {
        d.app.hold_brush(id, i % 3);
        let y = 50.0 + (i % 10) as f64 * 50.0;
        d.stroke([100.0, y], [400.0, y + 20.0], |t| Some(Pen { pressure: 0.2 + 0.8 * t, tilt: [30.0, 10.0], ..Pen::default() }));
    }
    assert!(d.app.engine.notices.is_empty() && d.app.ui.toasts.is_empty(), "{:?}", d.app.ui.toasts);
    d.check_canvas();
}

#[test]
fn enter_and_escape_work_in_windows() {
    let mut d = Driver::new("windows");
    d.key(Key::N, Modifiers::COMMAND);
    d.app.ui.new_page = Some([640, 480]);
    d.key(Key::Enter, Modifiers::NONE);
    assert_eq!((d.app.engine.size(), d.app.ui.new_page), ([640, 480], None));
    d.key(Key::Comma, Modifiers::COMMAND);
    assert!(d.app.ui.settings);
    d.key(Key::Escape, Modifiers::NONE);
    assert!(!d.app.ui.settings);
}

#[test]
fn looking_around_does_not_write_the_painting_again() {
    let mut d = Driver::new("idle");
    d.app.pick_brush("digital/opaque");
    d.stroke([100.0, 300.0], [700.0, 300.0], |_| pressing(1.0));
    d.app.save_now(true);
    d.app.saver.wait();
    let dir = d.app.book.dir_of(&d.app.page_id);
    let written = |f: &str| std::fs::metadata(dir.join(f)).unwrap().modified().unwrap();
    let (painting, undo) = (written("painting.pcraft"), written("undo.pcraft"));
    std::thread::sleep(std::time::Duration::from_millis(20));
    d.app.view.center = [10.0, 20.0];
    d.app.save_now(true);
    d.app.saver.wait();
    assert_eq!((written("painting.pcraft"), written("undo.pcraft")), (painting, undo));
    let data = d.data.clone();
    let again = Driver::open(data);
    assert_eq!(again.app.view.center, [10.0, 20.0]);
    assert_eq!(again.undo_steps(), 1);
}

/// A stroke by a shaky hand: it drifts `off` pixels to both sides of the way from `from` to `to`.
fn shaky(d: &mut Driver, from: [f64; 2], to: [f64; 2], off: f64) {
    let (x, y) = (to[0] - from[0], to[1] - from[1]);
    let n = x.hypot(y);
    for i in 0..=40 {
        let t = f64::from(i) / 40.0;
        let o = (t * 11.0).sin() * off * t;
        let p = d.at([from[0] + x * t - y / n * o, from[1] + y * t + x / n * o]);
        d.feed.set(pressing(0.8));
        let mut e = vec![Event::PointerMoved(p)];
        if i == 0 {
            e.push(d.button(p, PointerButton::Primary, true));
        } else if i == 40 {
            e.push(d.button(p, PointerButton::Primary, false));
        }
        d.frame(e);
    }
    d.feed.set(None);
    d.frame(Vec::new());
}

/// The painted pixel furthest from the line through `a` and `b`, and how many there are.
fn furthest(d: &Driver, a: [f64; 2], b: [f64; 2]) -> (f64, usize) {
    let r = photocraft_compose::render(d.app.engine.doc(), Px::new(0, 0, 800, 600));
    let n = (b[0] - a[0]).hypot(b[1] - a[1]);
    let (mut far, mut count) = (0.0f64, 0);
    for (i, _) in r.px.iter().enumerate().filter(|(_, p)| p[3] > 0.3) {
        let (x, y) = ((i % 800) as f64 + 0.5, (i / 800) as f64 + 0.5);
        far = far.max(((x - a[0]) * (b[1] - a[1]) - (y - a[1]) * (b[0] - a[0])).abs() / n);
        count += 1;
    }
    (far, count)
}

#[test]
fn strokes_follow_the_perspective_ruler() {
    use mypaint::perspective::Perspective;
    let mut d = Driver::new("ruler");
    let p = Perspective { ruler: true, ..Perspective::new(2, [800, 600]) };
    let goal = p.point(1).unwrap();
    d.app.page.perspective = Some(p);
    let from = [200.0, 500.0];
    let to = [from[0] + (goal[0] - from[0]) * 0.4, from[1] + (goal[1] - from[1]) * 0.4];
    // A dry brush and a wet one.
    for (id, wide) in [("ink/g-pen", 6.0), ("oil/bristle-flat", 12.0)] {
        d.app.pick_brush(id);
        d.app.brush_mut().settings.size = wide;
        shaky(&mut d, from, to, 14.0);
        let (far, painted) = furthest(&d, from, goal);
        assert!(far < f64::from(wide) && painted > 500, "{id}: {far} pixels off the line, {painted} painted");
        assert_eq!(d.undo_steps(), 1);
        d.check_canvas();
        d.key(Key::Z, Modifiers::COMMAND);
    }
    // V turns it off, and the same hand draws freely.
    d.key(Key::V, Modifiers::NONE);
    d.app.pick_brush("ink/g-pen");
    d.app.brush_mut().settings.size = 6.0;
    shaky(&mut d, from, to, 14.0);
    assert!(furthest(&d, from, goal).0 > 10.0);
    d.key(Key::Z, Modifiers::COMMAND);
    d.key(Key::V, Modifiers::NONE);
    // The line tool as well, and the eraser takes the line away again.
    d.app.set_tool(Tool::Line);
    d.stroke(from, [to[0], to[1] + 25.0], |_| None);
    let (far, painted) = furthest(&d, from, goal);
    assert!(far < 6.0 && painted > 500, "line: {far} pixels off, {painted} painted");
    d.app.pick_brush("erasers/hard-eraser");
    d.app.brush_mut().settings.size = 16.0;
    shaky(&mut d, from, to, 14.0);
    let left = furthest(&d, from, goal).1;
    assert!(left * 10 < painted, "{left} of {painted} pixels are left");
}

#[test]
fn a_tap_with_the_ruler_on_is_still_a_dot() {
    let mut d = Driver::new("dot");
    d.app.page.perspective = Some(mypaint::perspective::Perspective { ruler: true, ..Default::default() });
    d.app.pick_brush("digital/opaque");
    d.app.brush_mut().settings.size = 20.0;
    d.stroke([400.0, 300.0], [400.3, 300.2], |_| pressing(1.0));
    assert!(d.color(400, 300)[3] > 0.9 && d.color(430, 300)[3] < 0.01);
    assert_eq!(d.undo_steps(), 1);
}

#[test]
fn the_perspective_is_set_up_kept_and_taken_back() {
    let mut d = Driver::new("setup");
    // The first time there is something to set up, and Escape leaves nothing behind.
    d.key(Key::V, Modifiers::SHIFT);
    assert_eq!(d.app.tool, Tool::Perspective);
    assert!(d.app.page.perspective.is_some_and(|p| p.grid && !p.ruler));
    d.key(Key::Escape, Modifiers::NONE);
    assert_eq!((d.app.tool, d.app.page.perspective), (Tool::Brush, None));

    d.key(Key::V, Modifiers::ALT);
    let before = d.app.page.perspective.unwrap();
    let end = before.guides[0][0][0];
    d.stroke(end, [end[0] + 10.0, end[1] + 60.0], |_| pressing(0.5));
    let after = d.app.page.perspective.unwrap();
    assert!((after.guides[0][0][0][1] - end[1] - 60.0).abs() < 0.5, "the line's end follows the pen");
    assert_ne!(after.point(0), before.point(0));
    assert_eq!((after.point(1), d.undo_steps()), (before.point(1), 0));
    d.key(Key::Enter, Modifiers::NONE);
    assert_eq!((d.app.tool, d.app.page.perspective), (Tool::Brush, Some(after)));

    // Escape takes back only what this visit changed.
    d.key(Key::V, Modifiers::ALT);
    d.stroke(after.origin, [100.0, 500.0], |_| None);
    assert_ne!(d.app.page.perspective, Some(after));
    d.key(Key::Escape, Modifiers::NONE);
    assert_eq!(d.app.page.perspective, Some(after));

    // The grid and the ruler have a switch each.
    let on = |d: &Driver| d.app.page.perspective.map(|p| (p.grid, p.ruler)).unwrap();
    assert_eq!(on(&d), (true, true));
    d.key(Key::V, Modifiers::SHIFT);
    assert_eq!((on(&d), d.app.tool), ((false, true), Tool::Brush));
    d.key(Key::V, Modifiers::NONE);
    assert_eq!(on(&d), (false, false));
    d.key(Key::V, Modifiers::SHIFT);
    assert_eq!(on(&d), (true, false));

    // It belongs to the page: a new one has none, and it is there again after a restart.
    let ctx = d.ctx.clone();
    let kept = d.app.page.perspective;
    d.app.new_page(&ctx, [500, 500]);
    assert_eq!(d.app.page.perspective, None);
    d.key(Key::PageUp, Modifiers::NONE);
    assert_eq!(d.app.page.perspective, kept);
    d.app.save_now(true);
    d.app.saver.wait();
    let again = Driver::open(d.data.clone());
    assert_eq!(again.app.page.perspective, kept);
}

#[test]
fn the_perspective_stays_on_the_drawing_when_the_page_changes() {
    use serde_json::json;
    let mut d = Driver::new("reshape");
    let p = mypaint::perspective::Perspective::new(2, [800, 600]);
    d.app.page.perspective = Some(p);
    let near = |d: &Driver, want: [f64; 2]| {
        let is = d.app.page.perspective.unwrap().point(0).unwrap();
        assert!((is[0] - want[0]).hypot(is[1] - want[1]) < 0.01, "{is:?} instead of {want:?}");
    };
    let [x, y] = p.point(0).unwrap();
    assert!(d.app.reshape("image.crop", json!({ "x": 100, "y": -50, "width": 600, "height": 500 })));
    near(&d, [x - 100.0, y + 50.0]);
    d.app.pick_brush("digital/opaque");
    d.stroke([100.0, 100.0], [300.0, 100.0], |_| pressing(1.0));
    assert!(d.app.reshape("image.imageRotation.90cw", json!({})));
    near(&d, [500.0 - (y + 50.0), x - 100.0]);
    assert!(d.app.reshape("image.imageSize", json!({ "width": 250, "height": 300 })));
    near(&d, [(450.0 - y) / 2.0, (x - 100.0) / 2.0]);
    // Back through all of it and forth again.
    for _ in 0..3 {
        d.key(Key::Z, Modifiers::COMMAND);
    }
    near(&d, [x - 100.0, y + 50.0]);
    d.key(Key::Z, Modifiers::COMMAND);
    near(&d, [x, y]);
    assert_eq!(d.app.engine.size(), [800, 600]);
    for _ in 0..4 {
        d.key(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT);
    }
    near(&d, [(450.0 - y) / 2.0, (x - 100.0) / 2.0]);
    // In the middle of setting it up, too: Escape goes back to lines that still fit.
    d.key(Key::V, Modifiers::ALT);
    assert!(d.app.reshape("image.imageRotation.flipCanvasHorizontal", json!({})));
    d.key(Key::Escape, Modifiers::NONE);
    near(&d, [250.0 - (450.0 - y) / 2.0, (x - 100.0) / 2.0]);
}
