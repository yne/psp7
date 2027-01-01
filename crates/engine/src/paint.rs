//! Freehand brush strokes: painting, erasing, replacing colours and cloning.

use std::collections::HashMap;
use std::sync::Arc;

use crate::document::{Document, TILE, Tiles, tile_rect, tiles_in};
use crate::fill::MatchMode;
use crate::layer::settle;
use crate::material::Ink;
use crate::raster::{Image, Rect, Rgba, lerp, mul255, over};

pub const MAX_SIZE: u32 = 255;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tip {
    Round,
    Square,
    LeftSlash,
    RightSlash,
    Horizontal,
    Vertical,
}

impl Tip {
    pub const ALL: [Tip; 6] =
        [Tip::Square, Tip::Round, Tip::LeftSlash, Tip::RightSlash, Tip::Horizontal, Tip::Vertical];

    pub fn name(self) -> &'static str {
        match self {
            Tip::Round => "Round",
            Tip::Square => "Square",
            Tip::LeftSlash => "Left slash",
            Tip::RightSlash => "Right slash",
            Tip::Horizontal => "Horizontal",
            Tip::Vertical => "Vertical",
        }
    }
}

/// Percentages are 1..=100, except `hardness` which starts at 0.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Brush {
    pub tip: Tip,
    /// Diameter in pixels.
    pub size: u32,
    pub hardness: u32,
    pub opacity: u32,
    /// Distance between dabs, relative to the size.
    pub step: u32,
    /// Share of the pixels that receive paint.
    pub density: u32,
    /// Whether going over the same spot again adds more paint.
    pub build_up: bool,
}

impl Default for Brush {
    fn default() -> Self {
        Self {
            tip: Tip::Round,
            size: 12,
            hardness: 80,
            opacity: 100,
            step: 15,
            density: 100,
            build_up: false,
        }
    }
}

impl Brush {
    /// Paint amount at an offset from the centre of the tip.
    fn coverage(&self, dx: f32, dy: f32) -> f32 {
        let r = self.size as f32 / 2.0;
        // Bars are as long as the brush is wide, and a seventh as thick.
        let bar = |across: f32, along: f32| {
            let thin = (r / 7.0).max(0.5);
            (thin, across.abs().max(along.abs() - r + thin))
        };
        let slanted = std::f32::consts::FRAC_1_SQRT_2;
        let (r, d) = match self.tip {
            Tip::Round => (r, dx.hypot(dy)),
            Tip::Square => (r, dx.abs().max(dy.abs())),
            Tip::Horizontal => bar(dy, dx),
            Tip::Vertical => bar(dx, dy),
            Tip::RightSlash => bar((dx + dy) * slanted, (dx - dy) * slanted),
            Tip::LeftSlash => bar((dx - dy) * slanted, (dx + dy) * slanted),
        };
        let edge = (r - d + 0.5).clamp(0.0, 1.0);
        let soft = r * (1.0 - self.hardness as f32 / 100.0);
        if soft < 0.5 {
            return edge;
        }
        let t = ((r - d) / soft).clamp(0.0, 1.0);
        edge * t * t * (3.0 - 2.0 * t)
    }

    /// Small and straight-edged tips look best aligned to the pixel grid.
    fn snap(&self, p: [f32; 2]) -> [f32; 2] {
        if self.size > 3 && matches!(self.tip, Tip::Round | Tip::LeftSlash | Tip::RightSlash) {
            return p;
        }
        if self.size % 2 == 1 { p.map(|v| v.floor() + 0.5) } else { p.map(f32::round) }
    }
}

/// What a stroke leaves behind.
#[derive(Clone)]
pub enum Paint {
    Color(Ink),
    /// Only recolours pixels that resemble `old`, and keeps their alpha.
    Replace {
        old: [u8; 3],
        new: Ink,
        tolerance: u32,
    },
    /// Copies the pixel at a distance of `offset`, from `image` or else from
    /// the painted image as it was before the stroke.
    Clone {
        image: Option<Arc<Image>>,
        offset: [i32; 2],
    },
    /// Makes pixels transparent, or shows the background colour on layers
    /// without transparency.
    Erase,
    /// Brings erased pixels back.
    Restore,
}

impl Paint {
    fn label(&self) -> &'static str {
        match self {
            Paint::Color(_) => "Paint Brush",
            Paint::Replace { .. } => "Color Replacer",
            Paint::Clone { .. } => "Clone Brush",
            Paint::Erase | Paint::Restore => "Eraser",
        }
    }
}

/// Puts some new colour in place of an old one, if the pixel resembles that.
fn replaced(px: Rgba, old: [u8; 3], new: Rgba, tolerance: u32, amount: u8) -> Rgba {
    let opaque = |[r, g, b]: [u8; 3]| [r, g, b, 255];
    let near = MatchMode::RgbValue.difference(opaque([px[0], px[1], px[2]]), opaque(old));
    if px[3] == 0 || near > tolerance {
        return px;
    }
    lerp(px, [new[0], new[1], new[2], px[3]], mul255(new[3], amount))
}

/// Replaces a colour everywhere, or inside of the selection.
pub fn replace_color(doc: &mut Document, old: [u8; 3], new: &Ink, tolerance: u32) {
    let area = doc.selection().map_or(doc.image().bounds(), |s| s.bounds());
    let mut pixels = Vec::with_capacity(area.width() as usize * area.height() as usize);
    let mut changed = false;
    for y in area.y0..area.y1 {
        for (px, x) in doc.image().span(y, area.x0, area.x1).iter().zip(area.x0..) {
            let selected = doc.selection().map_or(255, |s| s.get(x, y));
            let to = replaced(*px, old, new.at(x, y), tolerance, selected);
            changed |= to != *px;
            pixels.push(to);
        }
    }
    if changed {
        doc.replace("Color Replacer", area, &pixels);
    }
}

/// A stroke in progress. Paint is collected separately from the image, so that
/// overlapping dabs do not exceed the brush opacity.
pub struct Stroke {
    brush: Brush,
    paint: Paint,
    last: [f32; 2],
    /// Distance travelled since the last dab.
    travelled: f32,
    coverage: HashMap<(i32, i32), Vec<u8>>,
    tiles: Tiles,
    random: u32,
    changed: bool,
    label: &'static str,
}

impl Stroke {
    pub fn begin(doc: &mut Document, brush: Brush, paint: Paint, at: [f32; 2]) -> Stroke {
        let mut stroke = Stroke {
            brush,
            label: paint.label(),
            paint,
            last: at,
            travelled: 0.0,
            coverage: HashMap::new(),
            tiles: Tiles::default(),
            random: 0x9E37_79B9,
            changed: false,
        };
        stroke.dab(doc, at);
        stroke
    }

    /// Appears in the history.
    pub fn labelled(self, label: &'static str) -> Stroke {
        Stroke { label, ..self }
    }

    /// Adds more paint without moving.
    pub fn spray(&mut self, doc: &mut Document) {
        self.dab(doc, self.last);
    }

    pub fn line_to(&mut self, doc: &mut Document, to: [f32; 2]) {
        let from = self.last;
        let length = (to[0] - from[0]).hypot(to[1] - from[1]);
        let spacing = (self.brush.size as f32 * self.brush.step as f32 / 100.0).max(1.0);
        let mut at = spacing - self.travelled;
        while at <= length {
            let t = at / length;
            self.dab(doc, [from[0] + (to[0] - from[0]) * t, from[1] + (to[1] - from[1]) * t]);
            at += spacing;
        }
        self.travelled = length - (at - spacing);
        self.last = to;
    }

    pub fn finish(self, doc: &mut Document) {
        if self.changed {
            doc.push_tiles(self.label, self.tiles);
        }
    }

    /// The pixels to clone into `area`, as they were before the stroke.
    fn source(&self, doc: &Document, image: Option<&Image>, area: Rect) -> Vec<Rgba> {
        let from = image.unwrap_or(doc.image());
        let bounds = from.bounds();
        let mut pixels = vec![[0; 4]; area.width() as usize * area.height() as usize];
        let visible = area.intersect(bounds);
        if visible.is_empty() {
            return pixels;
        }
        let place = |x: i32, y: i32| ((y - area.y0) * area.width() + x - area.x0) as usize;
        for y in visible.y0..visible.y1 {
            let start = place(visible.x0, y);
            pixels[start..start + visible.width() as usize]
                .copy_from_slice(from.span(y, visible.x0, visible.x1));
        }
        if image.is_none() {
            for key in tiles_in(visible) {
                let Some(before) = self.tiles.get(key) else {
                    continue;
                };
                let tile = tile_rect(key, bounds);
                let part = tile.intersect(visible);
                for y in part.y0..part.y1 {
                    let start = ((y - tile.y0) * tile.width() + part.x0 - tile.x0) as usize;
                    let width = part.width() as usize;
                    pixels[place(part.x0, y)..][..width]
                        .copy_from_slice(&before[start..start + width]);
                }
            }
        }
        pixels
    }

    fn dab(&mut self, doc: &mut Document, at: [f32; 2]) {
        let bounds = doc.image().bounds();
        let [cx, cy] = self.brush.snap(at);
        let r = self.brush.size as f32 / 2.0 + 1.0;
        let area = Rect::new(
            (cx - r).floor() as i32,
            (cy - r).floor() as i32,
            (cx + r).ceil() as i32,
            (cy + r).ceil() as i32,
        );
        let selection = doc.selection().cloned();
        let area = area.intersect(selection.as_ref().map_or(bounds, |s| s.bounds()));
        if area.is_empty() {
            return;
        }
        let opacity = (self.brush.opacity * 255 / 100) as u8;
        let source = match &self.paint {
            Paint::Clone { image, offset: [dx, dy] } => {
                let from = Rect::new(area.x0 + dx, area.y0 + dy, area.x1 + dx, area.y1 + dy);
                self.source(doc, image.as_deref(), from)
            }
            _ => Vec::new(),
        };
        let (kind, locked, paper) = (doc.layer().kind.clone(), doc.layer().locked, doc.paper);
        let hole = doc.hole();
        for key in tiles_in(area) {
            let tile = tile_rect(key, bounds);
            let before = self.tiles.keep(doc.image(), key);
            let paint = self.coverage.entry(key).or_insert_with(|| vec![0; (TILE * TILE) as usize]);
            let part = tile.intersect(area);
            let image = doc.image_mut(part);
            for y in part.y0..part.y1 {
                for x in part.x0..part.x1 {
                    let amount = self.brush.coverage(x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                    let amount = (amount * 255.0 + 0.5) as u8;
                    if amount == 0 {
                        continue;
                    }
                    if self.brush.density < 100 {
                        self.random ^= self.random << 13;
                        self.random ^= self.random >> 17;
                        self.random ^= self.random << 5;
                        if self.random % 100 >= self.brush.density {
                            continue;
                        }
                    }
                    let i = (y - tile.y0) * tile.width() + (x - tile.x0);
                    let paint = &mut paint[i as usize];
                    if !self.brush.build_up && amount <= *paint {
                        // An earlier dab did all of it.
                        continue;
                    }
                    let total = if self.brush.build_up {
                        let add = mul255(amount, opacity) as u32;
                        *paint += ((255 - *paint as u32) * add).div_ceil(255) as u8;
                        *paint
                    } else {
                        *paint = amount;
                        mul255(*paint, opacity)
                    };
                    let selected = selection.as_ref().map_or(255, |s| s.get(x, y));
                    let amount = mul255(total, selected);
                    let old = before[i as usize];
                    let new = match &self.paint {
                        Paint::Color(ink) => over(old, ink.at(x, y), amount),
                        Paint::Replace { old: from, new, tolerance } => {
                            replaced(old, *from, new.at(x, y), *tolerance, amount)
                        }
                        Paint::Clone { .. } => {
                            let i = (y - area.y0) * area.width() + x - area.x0;
                            over(old, source[i as usize], amount)
                        }
                        Paint::Erase if hole[3] > 0 => over(old, hole, amount),
                        Paint::Erase => [old[0], old[1], old[2], mul255(old[3], 255 - amount)],
                        Paint::Restore => {
                            let alpha = old[3] + mul255(255 - old[3], amount);
                            [old[0], old[1], old[2], alpha]
                        }
                    };
                    let new = settle(&kind, locked, paper, old, new);
                    self.changed |= new != old;
                    image.set(x, y, new);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Image;
    use crate::selection::{Mask, Shape};

    const RED: Rgba = [255, 0, 0, 255];

    fn doc() -> Document {
        Document::new(Image::new(400, 300, [255; 4]))
    }

    fn stroke(doc: &mut Document, brush: Brush, points: &[[f32; 2]]) {
        stroke_with(doc, brush, Paint::Color(RED.into()), points);
    }

    fn stroke_with(doc: &mut Document, brush: Brush, paint: Paint, points: &[[f32; 2]]) {
        let mut s = Stroke::begin(doc, brush, paint, points[0]);
        for p in &points[1..] {
            s.line_to(doc, *p);
        }
        s.finish(doc);
    }

    fn changed(doc: &Document) -> usize {
        doc.image().pixels().iter().filter(|p| **p != [255; 4]).count()
    }

    #[test]
    fn one_pixel_brush_paints_one_pixel() {
        let mut d = doc();
        let brush = Brush { size: 1, hardness: 100, ..Default::default() };
        stroke(&mut d, brush, &[[10.9, 20.1]]);
        assert_eq!(d.image().get(10, 20), Some(RED));
        assert_eq!(changed(&d), 1);
        stroke(&mut d, brush, &[[50.0, 50.5], [60.0, 50.5]]);
        assert_eq!(changed(&d), 12);
    }

    #[test]
    fn square_tip_has_exact_size() {
        for size in [2, 5, 8] {
            let mut d = doc();
            let brush = Brush { tip: Tip::Square, size, hardness: 100, ..Default::default() };
            stroke(&mut d, brush, &[[100.3, 100.7]]);
            assert_eq!(changed(&d), (size * size) as usize);
        }
    }

    #[test]
    fn strokes_cross_tiles_and_undo_in_one_step() {
        let mut d = doc();
        stroke(
            &mut d,
            Brush::default(),
            &[[5.0, 5.0], [395.0, 295.0], [395.0, 5.0], [900.0, -50.0]],
        );
        assert_eq!(d.image().get(200, 150), Some(RED));
        assert_eq!(d.image().get(395, 150), Some(RED));
        d.undo();
        assert_eq!(changed(&d), 0);
        assert!(!d.is_modified());
    }

    #[test]
    fn overlap_only_adds_paint_when_building_up() {
        let points = [[50.0, 50.0], [90.0, 50.0], [50.0, 50.0]];
        let green = |build_up| {
            let mut d = doc();
            stroke(&mut d, Brush { opacity: 20, build_up, ..Default::default() }, &points);
            d.image().get(70, 50).unwrap()[1]
        };
        assert_eq!(green(false), 204);
        assert!(green(true) < 100);
    }

    #[test]
    fn paint_stays_inside_the_selection() {
        let mut d = doc();
        let m = Mask::shape(400, 300, Shape::Rectangle, [40.0, 40.0, 60.0, 60.0], false, 0.0);
        d.set_selection("Select", m);
        stroke(&mut d, Brush { size: 100, hardness: 100, ..Default::default() }, &[[50.0, 50.0]]);
        assert_eq!(changed(&d), 400);
    }

    #[test]
    fn erasing_and_restoring() {
        let mut d = unique();
        let original = d.image().clone();
        stroke_with(&mut d, HARD, Paint::Erase, &[[50.0, 50.0]]);
        assert_eq!(d.image().get(50, 50).unwrap()[3], 0);
        assert_eq!(d.undo_label(), Some("Eraser"));
        stroke_with(&mut d, HARD, Paint::Restore, &[[50.0, 50.0]]);
        assert_eq!(d.image(), &original);

        let mut d = Document::opaque((*original).clone());
        d.paper = [1, 2, 3];
        stroke_with(&mut d, HARD, Paint::Erase, &[[50.0, 50.0]]);
        assert_eq!(d.image().get(50, 50), Some([1, 2, 3, 255]));
    }

    #[test]
    fn spraying_adds_paint_in_place() {
        let mut d = doc();
        let brush = Brush { opacity: 10, build_up: true, ..HARD };
        let mut s = Stroke::begin(&mut d, brush, Paint::Color(RED.into()), [50.0, 50.0]);
        let green = |d: &Document| d.image().get(50, 50).unwrap()[1];
        let first = green(&d);
        (0..10).for_each(|_| s.spray(&mut d));
        assert!(first > 220 && green(&d) < 100);
        s.labelled("Airbrush").finish(&mut d);
        assert_eq!(d.undo_label(), Some("Airbrush"));
    }

    #[test]
    fn density_thins_out_paint() {
        let mut d = doc();
        let brush =
            Brush { size: 100, density: 25, tip: Tip::Square, hardness: 100, ..Default::default() };
        stroke(&mut d, brush, &[[150.0, 150.0]]);
        assert!((2000..3000).contains(&changed(&d)), "{}", changed(&d));
    }

    #[test]
    fn a_stroke_outside_the_image_leaves_no_history() {
        let mut d = doc();
        stroke(&mut d, Brush::default(), &[[-100.0, -100.0], [-50.0, -100.0]]);
        assert_eq!(d.undo_label(), None);
    }

    const HARD: Brush = Brush {
        tip: Tip::Square,
        size: 10,
        hardness: 100,
        opacity: 100,
        step: 10,
        density: 100,
        build_up: false,
    };

    /// Every pixel is different, and x = 0..200 differs from the rest.
    fn unique() -> Document {
        let mut img = Image::new(400, 300, [0; 4]);
        for y in 0..300 {
            for x in 0..400 {
                img.set(x, y, [x as u8, y as u8, (x / 256 + y / 256 * 2) as u8, 255]);
            }
        }
        Document::new(img)
    }

    #[test]
    fn cloning_copies_the_image_as_it_was() {
        let mut d = unique();
        let original = d.image().clone();
        // The source lies under what the stroke has just painted, across tiles.
        let paint = Paint::Clone { image: None, offset: [-20, -3] };
        stroke_with(&mut d, HARD, paint, &[[100.0, 130.0], [300.0, 130.0]]);
        for x in 95..305 {
            assert_eq!(d.image().get(x, 130), original.get(x - 20, 127), "{x}");
        }
        assert_eq!(d.undo_label(), Some("Clone Brush"));
        d.undo();
        assert_eq!(d.image(), &original);
    }

    #[test]
    fn cloning_between_images_ignores_what_lies_outside() {
        let mut d = doc();
        let source = Arc::new(Image::new(20, 20, RED));
        let paint = Paint::Clone { image: Some(source), offset: [-100, -100] };
        stroke_with(&mut d, HARD, paint, &[[90.0, 110.0], [130.0, 110.0]]);
        assert_eq!(d.image().get(99, 110), Some([255; 4]));
        assert_eq!(d.image().get(100, 110), Some(RED));
        assert_eq!(d.image().get(120, 110), Some([255; 4]));
        assert_eq!(changed(&d), 20 * 10);
    }

    #[test]
    fn gradients_and_textures_stay_in_place() {
        use crate::material::{GradientFill, Material, Style};
        let texture = crate::tiles::textures().iter().find(|t| t.name == "Grid").cloned();
        let style = Style::Gradient(GradientFill::new(crate::tiles::gradients()[0].clone()));
        let material = Material { style, texture };
        let mut d = Document::new(Image::new(400, 300, [0; 4]));
        let ink = material.ink([0; 3], [[0; 3], [255; 3]], d.bounds()).unwrap();
        // Both strokes cross at a place that must not get darker.
        let points = [[30.0, 5.0], [30.0, 295.0], [90.0, 150.0], [5.0, 150.0]];
        stroke_with(&mut d, HARD, Paint::Color(ink.clone()), &points);
        for (x, y) in [(30, 20), (30, 150), (32, 160), (28, 290)] {
            assert_eq!(d.image().get(x, y), Some(ink.at(x, y)), "{x}, {y}");
        }
        let values = [20, 280].map(|y| d.image().get(28, y).unwrap()[0]);
        assert!(values[0] > 230 && values[1] < 25);
        assert!(d.image().get(32, 150).unwrap()[3] < 40);
    }

    #[test]
    fn replacing_only_touches_similar_colours() {
        let mut img = Image::new(40, 10, [0, 0, 200, 255]);
        (10..20).for_each(|x| (0..10).for_each(|y| img.set(x, y, [0, 0, 190, 100])));
        (20..30).for_each(|x| (0..10).for_each(|y| img.set(x, y, [0, 90, 200, 255])));
        let paint = |tolerance| Paint::Replace { old: [0, 0, 200], new: RED.into(), tolerance };
        let after = |tolerance| {
            let mut d = Document::new(img.clone());
            stroke_with(&mut d, HARD, paint(tolerance), &[[5.0, 5.0], [30.0, 5.0]]);
            [5, 15, 25, 32, 38].map(|x| d.image().get(x, 5).unwrap())
        };
        let blue = [0, 0, 200, 255];
        assert_eq!(after(0), [RED, [0, 0, 190, 100], [0, 90, 200, 255], RED, blue]);
        assert_eq!(after(10), [RED, [255, 0, 0, 100], [0, 90, 200, 255], RED, blue]);

        let mut d = Document::new(img.clone());
        let m = Mask::shape(40, 10, Shape::Rectangle, [0.0, 0.0, 40.0, 5.0], false, 0.0);
        d.set_selection("Select", m);
        replace_color(&mut d, [0, 0, 200], &RED.into(), 10);
        assert_eq!((d.image().get(38, 4), d.image().get(38, 5)), (Some(RED), Some(blue)));
        assert_eq!(d.image().get(25, 0), Some([0, 90, 200, 255]));
    }

    #[test]
    fn a_stroke_without_effect_leaves_no_history() {
        let mut d = doc();
        let paint = Paint::Replace { old: [0, 0, 0], new: RED.into(), tolerance: 10 };
        stroke_with(&mut d, HARD, paint, &[[50.0, 50.0], [90.0, 50.0]]);
        replace_color(&mut d, [0, 0, 0], &RED.into(), 10);
        assert_eq!(d.undo_label(), None);
    }
}
