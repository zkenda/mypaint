//! The built-in brushes: one line each, in the order the library shows them.

use photocraft_color::BlendMode;
use photocraft_paint::brush::Control;
use photocraft_paint::{Dynamic, GrayTile, MaskMode, Pattern, PatternStyle, ResponseCurve, TipShape};

use crate::brushes::{Brush, Category, Wet};
use crate::tips::TIPS;

struct B(Brush);

fn b(category: Category, name: &str, size: f32) -> B {
    let id = format!("{}/{}", category.label(), name).to_lowercase().replace(' ', "-");
    let mut brush = Brush { id, name: name.into(), category, settings: Default::default(), wet: None, custom: false };
    brush.settings.size = size;
    brush.settings.spacing = 0.08;
    B(brush)
}

fn pressure(minimum: f32, curve: &[[f32; 2]]) -> Dynamic {
    Dynamic { minimum, curve: ResponseCurve::new(curve), ..Dynamic::controlled(Control::PenPressure) }
}

const EVEN: &[[f32; 2]] = &[[0.0, 0.0], [1.0, 1.0]];
/// Stays thin until pressed: pointed brushes and nibs.
const POINTED: &[[f32; 2]] = &[[0.0, 0.0], [0.5, 0.25], [1.0, 1.0]];
/// Reaches most of its strength early: dry media.
const EAGER: &[[f32; 2]] = &[[0.0, 0.0], [0.35, 0.6], [1.0, 1.0]];

impl B {
    fn set(mut self, f: impl FnOnce(&mut photocraft_paint::BrushSettings)) -> Self {
        f(&mut self.0.settings);
        self
    }
    fn hard(self, v: f32) -> Self {
        self.set(|s| s.hardness = v)
    }
    fn space(self, v: f32) -> Self {
        self.set(|s| s.spacing = v)
    }
    fn op(self, v: f32) -> Self {
        self.set(|s| s.opacity = v)
    }
    fn flow(self, v: f32) -> Self {
        self.set(|s| s.flow = v)
    }
    fn oval(self, roundness: f32, angle: f32) -> Self {
        self.set(|s| (s.roundness, s.angle) = (roundness, angle))
    }
    fn tip(self, t: &GrayTile) -> Self {
        self.set(|s| *s.tip = TipShape::Sampled(t.clone()))
    }
    /// Pressure widens the stroke from `min` (a share of the size).
    fn size_p(self, min: f32) -> Self {
        self.size_curve(min, EVEN)
    }
    fn size_curve(self, min: f32, curve: &[[f32; 2]]) -> Self {
        self.set(|s| {
            s.shape_dynamics.enabled = true;
            s.shape_dynamics.size = pressure(min, curve);
        })
    }
    /// Pressure darkens the stroke from `min`.
    fn op_p(self, min: f32) -> Self {
        self.set(|s| {
            s.transfer.enabled = true;
            s.transfer.opacity = pressure(min, EVEN);
        })
    }
    fn flow_p(self, min: f32) -> Self {
        self.set(|s| {
            s.transfer.enabled = true;
            s.transfer.flow = pressure(min, EAGER);
        })
    }
    /// The tip turns with the stroke.
    fn follow(self) -> Self {
        self.turn(Control::Direction, 0.0)
    }
    fn turn(self, control: Control, jitter: f32) -> Self {
        self.set(|s| {
            s.shape_dynamics.enabled = true;
            s.shape_dynamics.angle = Dynamic { jitter, ..Dynamic::controlled(control) };
        })
    }
    /// Every dab turned at random, by up to `jitter` of a turn.
    fn spin(self, jitter: f32) -> Self {
        self.turn(Control::Off, jitter)
    }
    fn size_j(self, jitter: f32) -> Self {
        self.set(|s| {
            s.shape_dynamics.enabled = true;
            s.shape_dynamics.size.jitter = jitter;
        })
    }
    fn flow_j(self, jitter: f32) -> Self {
        self.set(|s| {
            s.transfer.enabled = true;
            s.transfer.flow.jitter = jitter;
        })
    }
    fn scatter(self, amount: f32, count: u32) -> Self {
        self.set(|s| {
            s.scattering.enabled = true;
            s.scattering.both_axes = true;
            s.scattering.scatter = Dynamic::jitter(amount);
            s.scattering.count = count;
            s.scattering.count_jitter = Dynamic::jitter(0.4);
        })
    }
    fn grain(self, style: PatternStyle, scale: f32, depth: f32, mode: MaskMode) -> Self {
        self.set(|s| {
            s.texture.enabled = true;
            s.texture.pattern = Pattern::Procedural { style, size: 256, seed: 7 };
            (s.texture.scale, s.texture.depth, s.texture.mode) = (scale, depth, mode);
        })
    }
    /// Paper tooth: light pressure only catches the high spots. Rough above a scale of one.
    fn tooth(self, scale: f32, depth: f32) -> Self {
        self.set(|s| {
            let tile = if scale > 1.0 { &TIPS.rough_tooth } else { &TIPS.tooth };
            s.texture.enabled = true;
            s.texture.pattern = Pattern::Tile(tile.clone());
            (s.texture.scale, s.texture.depth, s.texture.mode) = (scale.max(0.7), depth, MaskMode::Subtract);
        })
    }
    fn contrast(self, v: f32) -> Self {
        self.set(|s| s.texture.contrast = v)
    }
    fn angle(self, degrees: f32) -> Self {
        self.set(|s| s.angle = degrees)
    }
    fn dual(self, t: &GrayTile, size: f32, spacing: f32, scatter: f32) -> Self {
        self.set(|s| {
            let d = &mut s.dual_brush;
            (d.enabled, d.tip, d.size, d.spacing, d.scatter) = (true, TipShape::Sampled(t.clone()), size, spacing, scatter);
            (d.both_axes, d.count, d.flip) = (true, 1, true);
        })
    }
    fn wet_edges(self) -> Self {
        self.set(|s| s.wet_edges = true)
    }
    fn noisy(self) -> Self {
        self.set(|s| s.noise = true)
    }
    fn spray(self) -> Self {
        self.set(|s| (s.build_up, s.build_up_rate) = (true, 30.0))
    }
    fn tint(self, hue: f32, sat: f32, value: f32) -> Self {
        self.set(|s| {
            let c = &mut s.color_dynamics;
            (c.enabled, c.per_tip, c.hue_jitter, c.saturation_jitter, c.brightness_jitter) = (true, true, hue, sat, value);
        })
    }
    fn mode(self, m: BlendMode) -> Self {
        self.set(|s| s.mode = m)
    }
    /// Wet paint: `load` is how much of its own colour the brush keeps laying down, `pickup` how
    /// readily it takes up what is already on the canvas.
    fn wet(mut self, load: f32, pickup: f32) -> Self {
        self.0.wet = Some(Wet { load, pickup, smear: false });
        self
    }
    /// A finger: drags the pixels themselves. A lower `pickup` drags them further.
    fn smear(mut self, pickup: f32) -> Self {
        self.0.wet = Some(Wet { load: 0.0, pickup, smear: true });
        self
    }
}

/// All built-in brushes.
pub fn builtin() -> Vec<Brush> {
    use Category::*;
    use MaskMode::{Multiply, Subtract};
    use PatternStyle::{Canvas, Dots, Noise, Wash};
    let t = &*TIPS;
    let all = vec![
        // Pencil
        b(Pencil, "Graphite HB", 5.0).tip(&t.grit).space(0.1).op_p(0.0).tooth(0.6, 0.5).spin(1.0).size_p(0.55),
        b(Pencil, "Graphite 2B", 8.0).tip(&t.grit).space(0.1).op_p(0.05).tooth(0.6, 0.45).spin(1.0).size_p(0.6),
        b(Pencil, "Graphite 6B", 16.0).tip(&t.grit).space(0.1).op_p(0.1).tooth(0.7, 0.4).spin(1.0).size_p(0.6),
        b(Pencil, "Mechanical 0.3", 2.2).hard(0.9).op_p(0.15).tooth(0.5, 0.2).size_p(0.85),
        b(Pencil, "Mechanical 0.5", 3.2).hard(0.85).op_p(0.15).tooth(0.5, 0.25).size_p(0.85),
        b(Pencil, "Sketch Pencil", 6.0).hard(0.6).op(0.85).op_p(0.0).tooth(0.6, 0.35).size_p(0.4),
        b(Pencil, "Rough Pencil", 12.0).tip(&t.worn).space(0.12).op_p(0.1).tooth(0.8, 0.5).spin(1.0).size_p(0.5),
        b(Pencil, "Soft Pencil", 20.0).tip(&t.grit).space(0.1).flow(0.55).op_p(0.0).tooth(0.8, 0.45).spin(1.0),
        b(Pencil, "Shading Pencil", 44.0).tip(&t.grit).space(0.08).flow(0.35).op(0.8).op_p(0.0).tooth(0.8, 0.55).spin(1.0),
        b(Pencil, "Carpenter Pencil", 18.0).tip(&t.flat).space(0.06).op_p(0.1).tooth(0.7, 0.4).angle(30.0),
        b(Pencil, "Colored Pencil", 9.0).tip(&t.grit).space(0.1).op(0.9).op_p(0.0).tooth(0.8, 0.5).spin(1.0).size_p(0.7),
        b(Pencil, "Colored Pencil Soft", 16.0).tip(&t.worn).space(0.09).op(0.85).op_p(0.0).tooth(0.9, 0.35).spin(1.0),
        b(Pencil, "Wax Crayon", 22.0).tip(&t.worn).space(0.08).op_p(0.35).tooth(1.2, 0.6).spin(1.0),
        // Ink
        b(Ink, "Fineliner 0.3", 4.0).hard(0.95).space(0.06).size_p(0.9),
        b(Ink, "Fineliner 0.8", 9.0).hard(0.95).space(0.05).size_p(0.9),
        b(Ink, "Technical Pen", 6.0).hard(1.0).space(0.05),
        b(Ink, "Ballpoint", 3.5).hard(0.8).op(0.9).op_p(0.25).size_p(0.8).tooth(0.4, 0.15),
        b(Ink, "G-Pen", 14.0).hard(0.97).space(0.04).size_curve(0.0, POINTED),
        b(Ink, "Mapping Pen", 7.0).hard(0.97).space(0.05).size_curve(0.05, POINTED),
        b(Ink, "Fountain Pen", 11.0).hard(0.95).space(0.04).oval(0.35, 40.0).size_p(0.45),
        b(Ink, "Brush Pen", 34.0).hard(0.95).space(0.03).size_curve(0.0, POINTED),
        b(Ink, "Sumi Brush", 60.0).tip(&t.filbert).space(0.03).follow().size_curve(0.04, POINTED).flow_p(0.5),
        b(Ink, "Calligraphy Flat", 30.0).hard(0.97).space(0.02).oval(0.12, 45.0),
        b(Ink, "Calligraphy Rotate", 32.0).hard(0.97).space(0.02).oval(0.12, 45.0).turn(Control::Rotation, 0.0),
        b(Ink, "Dry Ink", 38.0).tip(&t.dry_flat).space(0.03).follow().size_p(0.35).flow_p(0.2).tooth(0.9, 0.35),
        b(Ink, "Ink Splatter", 90.0).tip(&t.spatter).space(0.5).spin(1.0).size_j(0.7).scatter(1.1, 1),
        b(Ink, "Marker", 26.0).tip(&t.square).space(0.04).op(0.55).oval(0.45, 60.0).mode(BlendMode::Multiply),
        // Charcoal
        b(Charcoal, "Charcoal Stick", 40.0).tip(&t.charcoal).space(0.07).op_p(0.05).tooth(1.0, 0.65).follow(),
        b(Charcoal, "Compressed", 24.0).tip(&t.chalk).space(0.07).op_p(0.2).tooth(0.8, 0.4).spin(1.0).size_p(0.7),
        b(Charcoal, "Vine", 18.0).tip(&t.worn).space(0.1).flow(0.6).op(0.75).op_p(0.0).tooth(0.9, 0.5).spin(1.0),
        b(Charcoal, "Dusty", 70.0).tip(&t.grit).space(0.12).flow(0.2).op_p(0.0).tooth(1.1, 0.6).spin(1.0).scatter(0.25, 2),
        b(Charcoal, "Willow", 9.0).tip(&t.chalk).space(0.1).op(0.85).op_p(0.0).tooth(0.7, 0.45).spin(1.0).size_p(0.5),
        b(Charcoal, "Charcoal Block", 120.0).tip(&t.dry_flat).space(0.04).flow(0.6).op_p(0.1).tooth(1.4, 0.75).follow(),
        b(Charcoal, "Charcoal Pencil", 8.0).tip(&t.grit).space(0.09).op_p(0.15).tooth(0.7, 0.3).spin(1.0).size_p(0.6),
        b(Charcoal, "Smoky Charcoal", 90.0).tip(&t.smoke).space(0.1).flow(0.25).op_p(0.0).tooth(1.2, 0.4).spin(1.0),
        // Oil
        b(Oil, "Bristle Round", 48.0).tip(&t.bristle).space(0.04).follow().size_p(0.5).wet(0.55, 0.35),
        b(Oil, "Bristle Flat", 60.0).tip(&t.flat).space(0.03).follow().flow_p(0.4).wet(0.55, 0.35),
        b(Oil, "Filbert", 54.0).tip(&t.filbert).space(0.03).follow().size_p(0.55).wet(0.5, 0.35),
        b(Oil, "Fan Brush", 90.0).tip(&t.fan).space(0.03).follow().flow_p(0.2).wet(0.4, 0.4),
        b(Oil, "Thick Paint", 58.0).tip(&t.flat).space(0.025).follow().tint(0.0, 0.03, 0.08).wet(0.8, 0.2),
        b(Oil, "Impasto", 70.0).tip(&t.bristle).space(0.03).follow().tint(0.0, 0.05, 0.16).size_p(0.7),
        b(Oil, "Palette Knife", 90.0).tip(&t.knife).space(0.02).follow().tint(0.0, 0.02, 0.06).wet(0.6, 0.35),
        b(Oil, "Knife Edge", 60.0).tip(&t.knife).space(0.03).angle(90.0).follow(),
        b(Oil, "Oil Glaze", 90.0).hard(0.4).space(0.06).op(0.3).flow(0.6).op_p(0.2).grain(Canvas, 0.6, 0.25, Multiply),
        b(Oil, "Dry Bristle", 66.0).tip(&t.dry_flat).space(0.03).follow().flow_p(0.05).grain(Canvas, 0.8, 0.55, Subtract),
        b(Oil, "Scumble", 80.0).tip(&t.worn).space(0.08).spin(1.0).flow(0.6).op_p(0.1).grain(Canvas, 0.9, 0.45, Subtract),
        b(Oil, "Alla Prima", 52.0).tip(&t.filbert).space(0.03).follow().size_p(0.6).wet(0.3, 0.6),
        b(Oil, "Rigger", 9.0).hard(0.9).space(0.04).size_curve(0.1, POINTED).flow_p(0.6),
        b(Oil, "Old Brush", 74.0).tip(&t.rake).angle(90.0).space(0.03).follow().flow_p(0.2).tint(0.01, 0.05, 0.1).wet(0.6, 0.25),
        // Watercolor
        b(Watercolor, "Wet Wash", 130.0).hard(0.6).space(0.06).op(0.45).wet_edges().dual(&t.ragged, 120.0, 0.1, 0.05).grain(Wash, 1.6, 0.35, Multiply).size_p(0.6),
        b(Watercolor, "Dry Wash", 110.0).tip(&t.dry_flat).space(0.04).follow().op(0.5).wet_edges().tooth(1.4, 0.65).flow_p(0.2),
        b(Watercolor, "Flat Wash", 100.0).tip(&t.square).space(0.04).follow().op(0.4).wet_edges().grain(Wash, 1.8, 0.3, Multiply),
        b(Watercolor, "Glazing", 90.0).hard(0.75).space(0.05).op(0.18).grain(Wash, 1.4, 0.2, Multiply).size_p(0.7).mode(BlendMode::Multiply),
        b(Watercolor, "Bleeding", 90.0).tip(&t.blot).space(0.16).spin(1.0).size_j(0.45).op(0.4).flow(0.5).scatter(0.3, 2).wet_edges(),
        b(Watercolor, "Wet in Wet", 110.0).tip(&t.cloud).space(0.1).spin(1.0).size_j(0.3).op(0.5).flow(0.25).op_p(0.0).wet(0.35, 0.3),
        b(Watercolor, "Round Watercolor", 34.0).hard(0.8).space(0.05).op(0.6).wet_edges().size_curve(0.05, POINTED).grain(Wash, 1.0, 0.25, Multiply),
        b(Watercolor, "Detail Round", 10.0).hard(0.85).space(0.05).op(0.75).wet_edges().size_curve(0.05, POINTED),
        b(Watercolor, "Pooled Edge", 70.0).hard(0.95).space(0.04).op(0.5).wet_edges().dual(&t.ragged, 66.0, 0.08, 0.03).size_p(0.6),
        b(Watercolor, "Granulating", 90.0).hard(0.5).space(0.06).op(0.55).wet_edges().tooth(1.0, 0.55).size_p(0.7),
        b(Watercolor, "Dry Brush", 48.0).tip(&t.fine_rake).angle(90.0).space(0.03).follow().op(0.6).tooth(1.1, 0.55).flow_p(0.1),
        b(Watercolor, "Bloom", 150.0).tip(&t.blot).space(0.6).spin(1.0).size_j(0.5).op(0.3).wet_edges(),
        b(Watercolor, "Salt", 110.0).tip(&t.salt).space(0.4).spin(1.0).size_j(0.5).scatter(0.6, 1).op(0.5),
        b(Watercolor, "Splash", 120.0).tip(&t.fine_spatter).space(0.6).spin(1.0).size_j(0.6).scatter(0.8, 1).op(0.6).wet_edges(),
        // Acrylic
        b(Acrylic, "Acrylic Flat", 56.0).tip(&t.flat).space(0.03).follow().flow_p(0.5),
        b(Acrylic, "Acrylic Round", 36.0).tip(&t.filbert).space(0.03).follow().size_p(0.3).flow_p(0.6),
        b(Acrylic, "Acrylic Textured", 60.0).tip(&t.bristle).space(0.04).follow().grain(Canvas, 0.9, 0.45, Subtract).flow_p(0.4),
        b(Acrylic, "Acrylic Dry", 64.0).tip(&t.dry_flat).space(0.03).follow().flow_p(0.05).tooth(1.2, 0.6),
        b(Acrylic, "Heavy Body", 62.0).tip(&t.flat).space(0.025).follow().tint(0.0, 0.03, 0.1).size_p(0.75),
        b(Acrylic, "Angle Shader", 44.0).tip(&t.flat).space(0.03).angle(35.0).op_p(0.15),
        b(Acrylic, "Acrylic Wash", 100.0).hard(0.7).space(0.05).op(0.4).flow(0.7).grain(Canvas, 0.8, 0.2, Multiply).size_p(0.7),
        b(Acrylic, "Stipple Acrylic", 58.0).tip(&t.spatter).space(0.42).spin(1.0).size_j(0.3).flow_p(0.4),
        b(Acrylic, "Detail Acrylic", 12.0).hard(0.92).space(0.05).size_p(0.15),
        // Pastel
        b(Pastel, "Soft Pastel", 50.0).tip(&t.chalk).space(0.07).flow(0.6).op_p(0.1).tooth(1.1, 0.45).spin(1.0),
        b(Pastel, "Hard Pastel", 24.0).tip(&t.chalk).space(0.07).op_p(0.25).tooth(0.9, 0.55).spin(1.0).size_p(0.7),
        b(Pastel, "Oil Pastel", 34.0).tip(&t.worn).space(0.06).op_p(0.4).tooth(1.3, 0.4).spin(1.0).tint(0.0, 0.03, 0.05).wet(0.75, 0.2),
        b(Pastel, "Chalk", 40.0).tip(&t.chalk).space(0.08).op_p(0.1).tooth(1.2, 0.7).spin(1.0),
        b(Pastel, "Pastel Side", 110.0).tip(&t.dry_flat).space(0.04).follow().flow(0.6).op_p(0.1).tooth(1.4, 0.65),
        b(Pastel, "Dusty Pastel", 80.0).tip(&t.grit).space(0.1).flow(0.25).op_p(0.0).tooth(1.0, 0.4).spin(1.0),
        b(Pastel, "Pan Pastel", 100.0).tip(&t.cloud).space(0.08).spin(1.0).flow(0.3).op_p(0.0).tooth(0.8, 0.3),
        b(Pastel, "Conte", 14.0).tip(&t.square).space(0.06).op_p(0.15).tooth(0.8, 0.5).size_p(0.7).angle(20.0),
        b(Pastel, "Blackboard", 30.0).tip(&t.worn).space(0.08).op(0.85).op_p(0.15).tooth(1.6, 0.75).spin(1.0),
        // Airbrush
        b(Airbrush, "Soft Airbrush", 160.0).hard(0.0).space(0.08).flow(0.12).flow_p(0.0).spray(),
        b(Airbrush, "Hard Airbrush", 70.0).hard(0.75).space(0.06).flow(0.35).flow_p(0.0).spray(),
        b(Airbrush, "Granular Airbrush", 140.0).hard(0.0).space(0.1).flow(0.3).flow_p(0.0).noisy().grain(Noise, 0.8, 0.8, Subtract).spray(),
        b(Airbrush, "Detail Airbrush", 18.0).hard(0.3).space(0.06).flow(0.3).size_p(0.3).flow_p(0.0),
        b(Airbrush, "Spray Can", 130.0).tip(&t.fine_spatter).space(0.12).spin(1.0).flow(0.5).scatter(0.35, 2).size_j(0.4).spray(),
        b(Airbrush, "Fog", 320.0).tip(&t.cloud).space(0.12).spin(1.0).flow(0.08).flow_p(0.0).spray(),
        b(Airbrush, "Glow", 120.0).hard(0.0).space(0.08).flow(0.12).flow_p(0.0).mode(BlendMode::LinearDodge),
        b(Airbrush, "Shade", 140.0).hard(0.0).space(0.08).flow(0.14).flow_p(0.0).mode(BlendMode::Multiply),
        // Digital
        b(Digital, "Round", 24.0).hard(0.9).space(0.05).size_p(0.1),
        b(Digital, "Round Opacity", 40.0).hard(0.85).space(0.05).op_p(0.0),
        b(Digital, "Soft Round", 70.0).hard(0.0).space(0.06).flow(0.6).op_p(0.0),
        b(Digital, "Opaque", 30.0).hard(1.0).space(0.04),
        b(Digital, "Tapered", 22.0).hard(0.95).space(0.03).size_curve(0.0, POINTED).op_p(0.5),
        b(Digital, "Square", 40.0).tip(&t.square).space(0.04).flow_p(0.4),
        b(Digital, "Square Turning", 44.0).tip(&t.square).space(0.04).follow().op_p(0.2),
        b(Digital, "Chisel", 46.0).hard(0.95).space(0.03).oval(0.22, 35.0).op_p(0.25),
        b(Digital, "Speedpaint", 90.0).tip(&t.flat).space(0.03).follow().op_p(0.1).tint(0.005, 0.03, 0.04),
        b(Digital, "Blocky", 60.0).tip(&t.rock).space(0.08).follow().op_p(0.2),
        b(Digital, "Cel Shade", 50.0).hard(1.0).space(0.03).size_p(0.2),
        b(Digital, "Color Mixer", 60.0).hard(0.6).space(0.05).op_p(0.1).wet(0.35, 0.5),
        b(Digital, "Pixel", 1.0).hard(1.0).space(1.0).set(|s| (s.aliased, s.square) = (true, true)),
        b(Digital, "Gradient Soft", 420.0).hard(0.0).space(0.05).flow(0.2).op_p(0.0),
        // Texture
        b(Texture, "Grain", 120.0).hard(0.2).space(0.08).flow(0.6).op_p(0.0).grain(Noise, 0.7, 0.85, Subtract),
        b(Texture, "Canvas Weave", 120.0).hard(0.4).space(0.08).op_p(0.05).grain(Canvas, 1.0, 0.95, Multiply).contrast(0.5),
        b(Texture, "Paper Tooth", 120.0).hard(0.4).space(0.08).op_p(0.05).tooth(1.6, 0.75),
        b(Texture, "Stipple", 70.0).tip(&t.fine_spatter).space(0.3).spin(1.0).scatter(0.5, 2).size_j(0.4),
        b(Texture, "Sponge", 110.0).tip(&t.sponge).space(0.3).spin(1.0).size_j(0.3).flow_p(0.3),
        b(Texture, "Concrete", 150.0).tip(&t.cloud).space(0.12).spin(1.0).flow(0.8).tooth(2.4, 0.5),
        b(Texture, "Rust", 100.0).tip(&t.sponge).space(0.25).spin(1.0).size_j(0.5).scatter(0.5, 2).tint(0.03, 0.1, 0.2),
        b(Texture, "Hatching", 60.0).tip(&t.hatch).space(0.5).op_p(0.1).angle(45.0),
        b(Texture, "Halftone", 120.0).hard(0.3).space(0.08).op_p(0.0).grain(Dots, 1.0, 1.0, Multiply).contrast(0.9),
        b(Texture, "Fabric", 130.0).tip(&t.square).space(0.08).op_p(0.1).grain(Canvas, 1.8, 0.7, Multiply),
        b(Texture, "Dust and Scratches", 150.0).tip(&t.fine_spatter).space(0.7).spin(1.0).size_j(0.7).scatter(1.5, 1).op(0.6),
        b(Texture, "Speckle", 100.0).tip(&t.spatter).space(0.5).spin(1.0).size_j(0.8).scatter(1.4, 2).flow_j(0.5),
        // Natural
        b(Natural, "Foliage", 110.0).tip(&t.foliage).space(0.28).spin(1.0).size_j(0.45).scatter(0.6, 2).tint(0.02, 0.1, 0.22),
        b(Natural, "Leaves", 46.0).tip(&t.leaf).space(0.5).spin(1.0).size_j(0.5).scatter(1.5, 2).tint(0.03, 0.12, 0.25),
        b(Natural, "Grass", 100.0).tip(&t.grass).space(0.16).size_p(0.4).size_j(0.5).turn(Control::Off, 0.06).tint(0.02, 0.1, 0.2),
        b(Natural, "Tall Grass", 200.0).tip(&t.grass).space(0.12).size_j(0.6).turn(Control::Off, 0.04).tint(0.02, 0.08, 0.25),
        b(Natural, "Clouds", 220.0).tip(&t.cloud).space(0.14).spin(1.0).size_j(0.5).scatter(0.35, 1).flow(0.25).op_p(0.0),
        b(Natural, "Smoke", 180.0).tip(&t.smoke).space(0.08).spin(1.0).size_j(0.3).flow(0.12).flow_p(0.0),
        b(Natural, "Hair", 34.0).tip(&t.fine_rake).angle(90.0).space(0.03).follow().size_curve(0.15, POINTED).flow_p(0.3).tint(0.0, 0.02, 0.05),
        b(Natural, "Fine Hair", 14.0).tip(&t.rake).angle(90.0).space(0.03).follow().size_curve(0.1, POINTED).flow_p(0.2),
        b(Natural, "Fur", 60.0).tip(&t.grass).space(0.1).follow().size_p(0.4).size_j(0.4).tint(0.0, 0.04, 0.14),
        b(Natural, "Bark", 90.0).tip(&t.charcoal).space(0.12).follow().size_j(0.4).scatter(0.2, 1).tint(0.01, 0.06, 0.18),
        b(Natural, "Rocks", 110.0).tip(&t.rock).space(0.45).spin(1.0).size_j(0.6).scatter(0.4, 1).tint(0.01, 0.04, 0.2),
        b(Natural, "Snow", 30.0).tip(&t.flake).space(1.2).spin(1.0).size_j(0.85).scatter(4.0, 2).flow_j(0.6),
        b(Natural, "Stars", 22.0).tip(&t.star).space(0.9).size_j(0.8).scatter(3.0, 2).flow_j(0.6),
        b(Natural, "Rain", 60.0).hard(0.4).oval(0.03, 75.0).space(0.9).size_j(0.6).scatter(3.0, 2).op(0.5),
        // Mixing
        b(Mixing, "Smudge", 50.0).hard(0.4).space(0.06).flow_p(0.2).smear(0.75),
        b(Mixing, "Finger", 36.0).hard(0.7).space(0.05).flow_p(0.4).smear(0.5),
        b(Mixing, "Soft Blend", 90.0).hard(0.0).space(0.08).flow(0.6).flow_p(0.1).wet(0.0, 0.5),
        b(Mixing, "Wet Blender", 70.0).hard(0.5).space(0.06).flow_p(0.2).wet(0.0, 0.25),
        b(Mixing, "Bristle Blender", 60.0).tip(&t.bristle).space(0.04).follow().flow_p(0.3).smear(0.6),
        b(Mixing, "Grainy Blender", 70.0).tip(&t.grit).space(0.08).spin(1.0).flow_p(0.2).wet(0.0, 0.45),
        b(Mixing, "Knife Smear", 80.0).tip(&t.knife).space(0.03).follow().smear(0.4),
        b(Mixing, "Water Brush", 110.0).tip(&t.cloud).space(0.08).spin(1.0).flow(0.5).flow_p(0.1).wet(0.0, 0.6),
        // Erasers
        b(Erasers, "Hard Eraser", 40.0).hard(1.0).space(0.05).size_p(0.3),
        b(Erasers, "Soft Eraser", 100.0).hard(0.0).space(0.07).flow(0.5).op_p(0.0),
        b(Erasers, "Precision Eraser", 8.0).hard(0.95).space(0.05).size_p(0.5),
        b(Erasers, "Kneaded Eraser", 60.0).tip(&t.cloud).space(0.12).spin(1.0).flow(0.25).op_p(0.0),
        b(Erasers, "Textured Eraser", 80.0).tip(&t.worn).space(0.08).spin(1.0).op_p(0.1).tooth(1.2, 0.5),
        b(Erasers, "Chalk Eraser", 70.0).tip(&t.chalk).space(0.08).spin(1.0).op_p(0.1).tooth(1.0, 0.4),
        b(Erasers, "Block Eraser", 70.0).tip(&t.square).space(0.05),
        b(Erasers, "Airbrush Eraser", 180.0).hard(0.0).space(0.08).flow(0.1).flow_p(0.0).spray(),
    ];
    all.into_iter().map(|b| b.0).collect()
}
