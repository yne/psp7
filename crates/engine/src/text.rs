//! Laying out text and turning it into pixels.

use std::sync::Arc;

use cosmic_text::{
    Align as Side, Attrs, Buffer, CacheKey, CacheKeyFlags, Command, Family, FeatureTag,
    FontFeatures, FontSystem, Metrics, Shaping, Style, SwashCache, SwashContent, UnderlineStyle,
    Weight, Wrap, fontdb,
};
use zeno::{Mask as Raster, Point, Stroke};

use crate::document::{Document, State};
use crate::layer::{Float, Kind, Layer};
use crate::material::Ink;
use crate::raster::{Image, Rect, Rgba, over};
use crate::selection::{Combine, Mask};

pub const MAX_SIZE: f32 = 2000.0;

/// Pixels that a text may cover, so that a typo does not use up all memory.
const MAX_AREA: f32 = (64 << 20) as f32;

/// Where lines are placed relative to the insertion point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextStyle {
    pub family: String,
    /// In pixels.
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikeout: bool,
    pub align: Align,
    /// Whether pairs of letters are moved closer as the font suggests.
    pub auto_kern: bool,
    /// Extra pixels between letters.
    pub kerning: f32,
    /// Extra pixels between lines.
    pub leading: f32,
    pub antialias: bool,
    /// Width of the line around the letters, or 0 for none.
    pub outline: f32,
}

impl Default for TextStyle {
    fn default() -> Self {
        Self {
            family: String::new(),
            size: 48.0,
            bold: false,
            italic: false,
            underline: false,
            strikeout: false,
            align: Align::Left,
            auto_kern: true,
            kerning: 0.0,
            leading: 0.0,
            antialias: true,
            outline: 0.0,
        }
    }
}

/// Drawn text.
pub struct Text {
    pub image: Image,
    /// Where the image is, relative to the insertion point. That is on the base
    /// line of the first line.
    pub at: [i32; 2],
}

/// What becomes of a text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CreateAs {
    Floating,
    Selection,
    Layer,
}

impl CreateAs {
    pub const ALL: [CreateAs; 3] = [CreateAs::Floating, CreateAs::Selection, CreateAs::Layer];

    pub fn name(self) -> &'static str {
        match self {
            CreateAs::Floating => "Floating",
            CreateAs::Selection => "Selection",
            CreateAs::Layer => "Layer",
        }
    }
}

/// All fonts that can be used.
pub struct Fonts {
    system: FontSystem,
    glyphs: SwashCache,
}

impl Default for Fonts {
    fn default() -> Self {
        // Decides between similar Chinese and Japanese characters, for example.
        let locale = "en-US".to_owned();
        let system = FontSystem::new_with_locale_and_db(locale, fontdb::Database::new());
        Fonts { system, glyphs: SwashCache::new() }
    }
}

impl Fonts {
    /// The fonts that are installed. Finding them takes a moment.
    pub fn installed() -> Fonts {
        #[allow(unused_mut)]
        let mut fonts = Fonts { system: FontSystem::new(), glyphs: SwashCache::new() };
        // These are not found by themselves.
        #[cfg(target_os = "android")]
        fonts.system.db_mut().load_fonts_dir("/system/fonts");
        fonts
    }

    /// Adds the content of a font file, and returns the names of what is in it.
    pub fn add(&mut self, file: Vec<u8>) -> Vec<String> {
        let db = self.system.db_mut();
        let new = db.load_font_source(fontdb::Source::Binary(Arc::new(file)));
        let names = new.iter().filter_map(|id| Some(db.face(*id)?.families.first()?.0.clone()));
        let mut names: Vec<String> = names.collect();
        names.dedup();
        names
    }

    /// The file with the regular style of a family and its number in there, if it
    /// has letters.
    pub fn file(&mut self, family: &str) -> Option<(Vec<u8>, u32)> {
        let families = &[fontdb::Family::Name(family)];
        let id = self.system.db().query(&fontdb::Query { families, ..Default::default() })?;
        let font = self.system.get_font(id, Weight::NORMAL)?;
        let charmap = font.as_swash().charmap();
        if "aZ0".chars().any(|c| charmap.map(c) == 0) {
            return None;
        }
        self.system.db().with_face_data(id, |data, index| (data.to_vec(), index))
    }

    /// The names of all font families in alphabetical order.
    pub fn families(&self) -> Vec<String> {
        let faces = self.system.db().faces();
        let names = faces.filter_map(|f| f.families.first().map(|(name, _)| name.clone()));
        let mut names: Vec<String> = names.filter(|n| !n.starts_with('.')).collect();
        names.sort_by_key(|n| (n.to_lowercase(), n.clone()));
        names.dedup();
        names
    }

    /// Draws text. `ink` makes the paint for the letters, or for the line around
    /// them, in an area. The result is empty if there is nothing to see.
    pub fn draw(
        &mut self,
        text: &str,
        style: &TextStyle,
        ink: impl Fn(Role, Rect) -> Option<Ink>,
    ) -> Result<Option<Text>, String> {
        if self.system.db().is_empty() {
            return Ok(None);
        }
        let layout = self.layout(text, style);
        let area: f32 = layout.iter().map(|l| l.width + style.size * 2.0).fold(0.0, f32::max)
            * layout.last().map_or(0.0, |l| l.y + style.size * 2.0);
        if area > MAX_AREA {
            return Err("The text is too large.".into());
        }

        let mut path = Vec::new();
        let mut thin = Vec::new();
        let mut pictures = Vec::new();
        for Line { glyphs, rects, y, .. } in layout {
            for Glyph { key, x, dy } in glyphs {
                let outline = self.glyphs.get_outline_commands_uncached(&mut self.system, key);
                match outline.filter(|o| !o.is_empty()) {
                    Some(outline) => {
                        let path = if self.is_too_thin(&key) { &mut thin } else { &mut path };
                        path.extend(outline.iter().map(|c| placed(c, x, y + dy)));
                    }
                    // Colourful emoji are often stored as pictures.
                    None => {
                        let image = self.glyphs.get_image_uncached(&mut self.system, key);
                        pictures.extend(image.map(|i| (i, x, y + dy)));
                    }
                }
            }
            for [x0, y0, x1, y1] in rects {
                let corners = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]].map(Point::from);
                path.push(Command::MoveTo(corners[0]));
                path.extend(corners[1..].iter().map(|p| Command::LineTo(*p)));
                path.push(Command::Close);
            }
        }

        let mut parts = Vec::new();
        // Letters are made bold by drawing a line around them, too.
        let extra = style.size / 24.0;
        if style.outline > 0.0 {
            parts.push(shape(&path, Some(style.outline * 2.0), Role::Outline));
            parts.push(shape(&thin, Some(style.outline * 2.0 + extra), Role::Outline));
        }
        parts.push(shape(&path, None, Role::Letters));
        parts.push(shape(&thin, None, Role::Letters));
        parts.push(shape(&thin, Some(extra), Role::Letters));
        for (image, x, y) in pictures {
            let at =
                [x.round() as i32 + image.placement.left, y.round() as i32 - image.placement.top];
            let pixels = match image.content {
                SwashContent::Color => image.data.as_chunks::<4>().0.to_vec(),
                SwashContent::Mask => covered(&image.data),
                SwashContent::SubpixelMask => continue,
            };
            let role = match image.content {
                SwashContent::Color => Role::Picture,
                _ => Role::Letters,
            };
            let (w, h) = (image.placement.width, image.placement.height);
            if pixels.len() == w as usize * h as usize && w > 0 && h > 0 {
                parts.push(Some((Image::from_pixels(w, h, pixels), at, role)));
            }
        }
        Ok(join(parts.into_iter().flatten().collect(), style.antialias, ink))
    }

    /// Whether a font has no bold variant although one was asked for.
    fn is_too_thin(&mut self, key: &CacheKey) -> bool {
        let wanted = key.font_weight;
        let thin = self.system.db().face(key.font_id).is_some_and(|f| f.weight.0 < 600);
        wanted >= Weight::BOLD
            && thin
            && self.system.get_font(key.font_id, wanted).is_some_and(|font| {
                let weight = u32::from_be_bytes(*b"wght");
                font.as_swash().variations().find_by_tag(weight).is_none()
            })
    }

    fn layout(&mut self, text: &str, style: &TextStyle) -> Vec<Line> {
        let size = style.size.clamp(1.0, MAX_SIZE);
        let mut attrs = Attrs::new()
            .family(Family::Name(&style.family))
            .weight(if style.bold { Weight::BOLD } else { Weight::NORMAL })
            .style(if style.italic { Style::Italic } else { Style::Normal })
            // Exact shapes look better when drawn with soft edges.
            .cache_key_flags(CacheKeyFlags::DISABLE_HINTING);
        if style.kerning != 0.0 {
            attrs = attrs.letter_spacing(style.kerning / size);
        }
        if !style.auto_kern {
            let mut features = FontFeatures::new();
            features.disable(FeatureTag::KERNING);
            attrs = attrs.font_features(features);
        }
        if style.underline {
            attrs = attrs.underline(UnderlineStyle::Single);
        }
        if style.strikeout {
            attrs = attrs.strikethrough();
        }
        let line_height = (size * 1.2 + style.leading).max(1.0);
        let mut buffer = Buffer::new(&mut self.system, Metrics::new(size, line_height));
        buffer.set_size(None, None);
        buffer.set_wrap(Wrap::None);
        buffer.set_text(text, &attrs, Shaping::Advanced, Some(Side::Left));
        buffer.shape_until_scroll(&mut self.system, false);

        let mut first = None;
        let mut lines = Vec::new();
        for run in buffer.layout_runs() {
            let y = (run.line_y - *first.get_or_insert(run.line_y)).round();
            let start = run.glyphs.iter().map(|g| g.x).fold(f32::INFINITY, f32::min);
            let end = run.glyphs.iter().map(|g| g.x + g.w).fold(f32::NEG_INFINITY, f32::max);
            let width = (end - start).max(0.0);
            let left = match style.align {
                Align::Left => 0.0,
                Align::Center => -width / 2.0,
                Align::Right => -width,
            } - start;
            let glyphs = run.glyphs.iter().map(|g| {
                let place = (0.0, 0.0);
                let (key, ..) = CacheKey::new(
                    g.font_id,
                    g.glyph_id,
                    g.font_size,
                    place,
                    g.font_weight,
                    g.cache_key_flags,
                );
                let x = left + g.x + g.font_size * g.x_offset;
                Glyph { key, x, dy: g.y - g.font_size * g.y_offset }
            });
            let mut rects = Vec::new();
            for span in run.decorations {
                let covered = &run.glyphs[span.glyph_range.clone()];
                let x0 = covered.iter().map(|g| g.x).fold(f32::INFINITY, f32::min);
                let x1 = covered.iter().map(|g| g.x + g.w).fold(f32::NEG_INFINITY, f32::max);
                let kinds = [
                    (style.underline, span.data.underline_metrics),
                    (style.strikeout, span.data.strikethrough_metrics),
                ];
                for (_, metrics) in kinds.iter().filter(|(wanted, _)| *wanted && x1 > x0) {
                    let top = (y - metrics.offset * span.font_size).round();
                    let thickness = (metrics.thickness * span.font_size).round().max(1.0);
                    rects.push([left + x0, top, left + x1, top + thickness]);
                }
            }
            lines.push(Line { glyphs: glyphs.collect(), rects, y, width });
        }
        lines
    }
}

struct Glyph {
    key: CacheKey,
    x: f32,
    /// Distance from the base line.
    dy: f32,
}

struct Line {
    glyphs: Vec<Glyph>,
    /// Lines below or through the text: left, top, right and bottom.
    rects: Vec<[f32; 4]>,
    y: f32,
    width: f32,
}

/// Fonts count upwards from the base line, and images downwards.
fn placed(command: &Command, x: f32, y: f32) -> Command {
    let p = |p: Point| Point::new(x + p.x, y - p.y);
    match *command {
        Command::MoveTo(a) => Command::MoveTo(p(a)),
        Command::LineTo(a) => Command::LineTo(p(a)),
        Command::QuadTo(a, b) => Command::QuadTo(p(a), p(b)),
        Command::CurveTo(a, b, c) => Command::CurveTo(p(a), p(b), p(c)),
        Command::Close => Command::Close,
    }
}

/// Pixels that only have an opacity so far.
fn covered(coverage: &[u8]) -> Vec<Rgba> {
    coverage.iter().map(|&a| [0, 0, 0, a]).collect()
}

/// What a part of a text is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Letters,
    /// The line around the letters.
    Outline,
    /// Has its own colours.
    Picture,
}

type Part = (Image, [i32; 2], Role);

/// Fills outlines, or draws a line of some width along them.
fn shape(path: &[Command], width: Option<f32>, role: Role) -> Option<Part> {
    if path.is_empty() {
        return None;
    }
    let mut raster = Raster::new(path);
    if let Some(width) = width {
        raster.style(*Stroke::new(width).join(zeno::Join::Round));
    }
    let (coverage, place) = raster.render();
    (place.width > 0 && place.height > 0).then(|| {
        let image = Image::from_pixels(place.width, place.height, covered(&coverage));
        (image, [place.left, place.top], role)
    })
}

/// Puts everything on top of each other.
fn join(
    parts: Vec<Part>,
    antialias: bool,
    ink: impl Fn(Role, Rect) -> Option<Ink>,
) -> Option<Text> {
    let bounds = |(image, at, _): &Part| {
        let b = image.bounds();
        Rect::new(at[0], at[1], at[0] + b.x1, at[1] + b.y1)
    };
    let all = parts.iter().map(bounds).reduce(|a, b| a.union(b))?;
    let mut out = Image::new(all.width() as u32, all.height() as u32, [0; 4]);
    let whole = out.bounds();
    let [letters, outline] = [Role::Letters, Role::Outline].map(|r| ink(r, whole));
    for part in &parts {
        let ink = match part.2 {
            Role::Letters => &letters,
            Role::Outline => &outline,
            Role::Picture => &None,
        };
        if ink.is_none() && part.2 != Role::Picture {
            continue;
        }
        let r = bounds(part);
        for y in r.y0..r.y1 {
            let to = out.span_mut(y - all.y0, r.x0 - all.x0, r.x1 - all.x0);
            let from = part.0.span(y - r.y0, 0, r.width());
            for ((px, &new), x) in to.iter_mut().zip(from).zip(r.x0 - all.x0..) {
                let amount = match new[3] {
                    0 => continue,
                    a if antialias => a,
                    1..128 => continue,
                    _ => 255,
                };
                *px = match ink {
                    Some(ink) => over(*px, ink.at(x, y - all.y0), amount),
                    None => over(*px, [new[0], new[1], new[2], 255], amount),
                };
            }
        }
    }
    let visible = out.pixels().iter().any(|p| p[3] > 0);
    visible.then_some(Text { image: out, at: [all.x0, all.y0] })
}

impl Document {
    /// Shows `before` with a text, without recording it. The insertion point is in
    /// image pixels, and `how` tells what happens to an existing selection.
    pub fn preview_text(
        &mut self,
        before: &State,
        text: Option<&Text>,
        point: [i32; 2],
        create: CreateAs,
        how: Combine,
    ) {
        let paper = self.paper;
        self.preview(|s| {
            *s = before.clone();
            let Some(text) = text else {
                return;
            };
            s.land(paper);
            let (w, h) = (s.width(), s.height());
            let at = [point[0] + text.at[0], point[1] + text.at[1]];
            match create {
                CreateAs::Floating => {
                    let float = Arc::new(Float::new(text.image.clone()));
                    s.selection = float.mask(w, h, at).map(Arc::new);
                    s.insert(Layer::floating(float, at, w, h));
                }
                CreateAs::Selection => {
                    let new = Float::new(text.image.clone()).mask(w, h, at);
                    let mask = Mask::combine(s.selection.as_deref(), new, how);
                    s.selection = mask.map(Arc::new);
                }
                CreateAs::Layer => {
                    let image = crate::geometry::place(&text.image, w, h, at, [0; 4]);
                    let name = s.free_name("Text");
                    s.insert(Layer::new(name, Kind::Raster, Arc::new(image)));
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: [u8; 3] = [200, 0, 0];
    const BLUE: [u8; 3] = [0, 0, 200];

    fn fonts() -> Fonts {
        let mut fonts = Fonts::default();
        let files = ["Regular", "Bold", "Italic", "BoldItalic"];
        for file in files {
            let path =
                format!("{}/../app/fonts/LiberationSans-{file}.ttf", env!("CARGO_MANIFEST_DIR"));
            assert_eq!(fonts.add(std::fs::read(path).unwrap()), ["Liberation Sans"]);
        }
        fonts
    }

    fn style() -> TextStyle {
        TextStyle { family: "Liberation Sans".into(), size: 40.0, ..Default::default() }
    }

    fn plain(role: Role, _: Rect) -> Option<Ink> {
        let [r, g, b] = if role == Role::Outline { BLUE } else { RED };
        Some([r, g, b, 255].into())
    }

    fn draw(text: &str, style: &TextStyle) -> Text {
        fonts().draw(text, style, plain).unwrap().unwrap()
    }

    fn ink(t: &Text) -> u32 {
        t.image.pixels().iter().map(|p| p[3] as u32).sum::<u32>() / 255
    }

    #[test]
    fn letters_can_be_filled_with_anything() {
        use crate::material::{GradientFill, Material, Style};
        let fill = GradientFill::new(crate::tiles::gradients()[0].clone());
        let gradient = Material { style: Style::Gradient(fill), texture: None };
        let nothing = Material { style: Style::None, texture: None };
        let style = TextStyle { outline: 3.0, ..style() };
        let draw = |letters: &Material, outline: &Material| {
            let ink = |role, area| {
                let material = if role == Role::Outline { outline } else { letters };
                material.ink(RED, [[0; 3], [255; 3]], area)
            };
            fonts().draw("I", &style, ink).unwrap()
        };
        let t = draw(&gradient, &nothing).unwrap();
        let middle = t.image.width() as i32 / 2;
        let row = |y| t.image.get(middle, y).unwrap();
        // The gradient also covers the space of the missing outline.
        let last = t.image.height() as i32 - 5;
        assert!(row(5)[0] > 180 && row(last)[0] < 75 && row(last)[3] == 255);
        assert_eq!(row(0)[3], 0);
        assert!(draw(&nothing, &nothing).is_none());
        assert_eq!(
            draw(&nothing, &Material::default()).unwrap().image.get(middle, 1).unwrap()[0],
            200
        );
    }

    #[test]
    fn letters_stand_on_the_base_line() {
        let t = draw("H", &style());
        // Capital letters of this font are 0.69 of its size.
        assert_eq!(t.at[1] + t.image.height() as i32, 0);
        assert!((27..=29).contains(&t.image.height()), "{}", t.image.height());
        assert!((0..8).contains(&t.at[0]));
        let p = draw("p", &style());
        assert!(p.at[1] + p.image.height() as i32 > 5);
        // The bar of an H is in the middle, and that of a T at the top.
        let t = draw("T", &style());
        let row = |y| t.image.span(y, 0, t.image.width() as i32).iter().filter(|p| p[3] > 128);
        assert!(row(1).count() > 2 * row(20).count());
        assert!(t.image.pixels().iter().all(|p| p[3] == 0 || p[..3] == RED));
    }

    #[test]
    fn styles_change_the_look() {
        let plain = draw("Hello World", &style());
        let bold = draw("Hello World", &TextStyle { bold: true, ..style() });
        assert!(ink(&bold) > ink(&plain) * 5 / 4);
        let italic = draw("Hello World", &TextStyle { italic: true, ..style() });
        assert!(italic.image != plain.image);
        let under = draw("Hello World", &TextStyle { underline: true, ..style() });
        assert!(under.at[1] + under.image.height() as i32 > 2);
        let strike = draw("Hello World", &TextStyle { strikeout: true, ..style() });
        assert!(ink(&strike) > ink(&plain) + 50);
        let wide = draw("Hello World", &TextStyle { kerning: 5.0, ..style() });
        assert_eq!(wide.image.width(), plain.image.width() + 50);
        let kerned = |auto_kern| draw("AVAVA", &TextStyle { auto_kern, ..style() }).image.width();
        assert!(kerned(true) + 5 < kerned(false));
        let hard = draw("Hello World", &TextStyle { antialias: false, ..style() });
        assert!(hard.image.pixels().iter().all(|p| p[3] == 0 || p[3] == 255));
        let outlined = draw("Hello World", &TextStyle { outline: 3.0, ..style() });
        assert_eq!(outlined.at, [plain.at[0] - 3, plain.at[1] - 3]);
        let count = |c: [u8; 3]| outlined.image.pixels().iter().filter(|p| p[..3] == c).count();
        assert!(count(RED) > 500 && count(BLUE) > 1000);
    }

    #[test]
    fn missing_bold_and_italic_variants_are_imitated() {
        let mut fonts = Fonts::default();
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../app/fonts/LiberationSans-Regular.ttf");
        fonts.add(std::fs::read(path).unwrap());
        let mut draw = |s: TextStyle| fonts.draw("Hello", &s, plain).unwrap().unwrap();
        let plain = draw(style());
        let bold = draw(TextStyle { bold: true, ..style() });
        assert!(ink(&bold) > ink(&plain) * 5 / 4);
        let italic = draw(TextStyle { italic: true, ..style() });
        assert!(italic.image.width() > plain.image.width() + 3);
    }

    #[test]
    fn lines_are_aligned_to_the_insertion_point() {
        let ends = |align| {
            let t = draw("Long line\ni", &TextStyle { align, ..style() });
            (t.at[0], t.at[0] + t.image.width() as i32)
        };
        let (left, center, right) = (ends(Align::Left), ends(Align::Center), ends(Align::Right));
        assert!(left.0 >= 0 && left.1 > 100, "{left:?}");
        assert!((center.0 + center.1).abs() < 6, "{center:?}");
        assert!(right.0 < -100 && right.1 <= 0, "{right:?}");
        let height = |leading| draw("H\nH", &TextStyle { leading, ..style() }).image.height();
        assert_eq!(height(10.0), height(0.0) + 10);
        assert!((height(0.0) as i32 - (48 + 28)).abs() <= 1);
    }

    #[test]
    fn nothing_to_see_and_too_much() {
        let mut fonts = fonts();
        for text in ["", " ", "\n\n"] {
            assert!(fonts.draw(text, &style(), plain).unwrap().is_none());
        }
        let huge = TextStyle { size: MAX_SIZE, ..style() };
        assert!(fonts.draw(&"W".repeat(100), &huge, plain).is_err());
        assert!(Fonts::default().draw("a", &style(), plain).unwrap().is_none());
        assert!(fonts.add(b"no font".to_vec()).is_empty());
    }

    #[test]
    fn a_text_becomes_a_layer_or_a_selection() {
        let text = draw("Hi", &style());
        let mut doc = Document::new(Image::new(100, 80, [255; 4]));
        let before = doc.state().clone();
        let mut show = |create| {
            doc.preview_text(&before, Some(&text), [20, 60], create, Combine::Replace);
            let red = doc.merged().pixels().iter().filter(|p| p[1] < 50).count();
            (doc.state().clone(), red)
        };
        let (floating, red) = show(CreateAs::Floating);
        assert!(red > 200 && floating.selection.is_some());
        assert!(matches!(floating.layer().kind, Kind::Floating { .. }));
        let (layer, count) = show(CreateAs::Layer);
        assert!(count == red && layer.selection.is_none());
        assert_eq!((layer.layers.len(), &*layer.layer().name), (2, "Text1"));
        let (selection, count) = show(CreateAs::Selection);
        assert!(count == 0 && selection.layers.len() == 1);
        assert_eq!(selection.selection.unwrap().bounds().y1, 60);
    }
}
