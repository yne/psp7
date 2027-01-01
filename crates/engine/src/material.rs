//! What paint looks like: a plain colour, a gradient or a pattern, optionally on a
//! rough surface that takes less paint in some places.

use std::sync::Arc;

use crate::color::{byte, luminance, unit};
use crate::raster::{Image, Rect, Rgba, mul255};

/// A small image that repeats in all directions.
#[derive(Debug, PartialEq, Eq)]
pub struct Tile {
    pub name: String,
    pub image: Arc<Image>,
}

impl Tile {
    pub fn pattern(name: &str, image: impl Into<Arc<Image>>) -> Arc<Tile> {
        Arc::new(Tile { name: name.into(), image: image.into() })
    }

    /// Bright places take more paint.
    pub fn texture(name: &str, mut image: Image) -> Arc<Tile> {
        for p in image.pixels_mut() {
            let v = mul255(byte(luminance(unit(*p))), p[3]);
            *p = [v, v, v, 255];
        }
        Tile::pattern(name, image)
    }

    fn get(&self, x: i32, y: i32) -> Rgba {
        let (w, h) = (self.image.width() as i32, self.image.height() as i32);
        self.image.pixels()[(y.rem_euclid(h) * w + x.rem_euclid(w)) as usize]
    }
}

/// Gradients can depend on the colours that are in use when they are applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopColor {
    Foreground,
    Background,
    Rgb([u8; 3]),
}

/// Something at a place along a gradient, from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stop<T> {
    pub at: f32,
    /// Where on the way to the next stop both are equally strong, from 0 to 1.
    pub middle: f32,
    pub value: T,
}

impl<T> Stop<T> {
    pub const fn new(at: f32, value: T) -> Self {
        Stop { at, middle: 0.5, value }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Gradient {
    pub name: String,
    /// At least one of each, in order.
    pub colors: Vec<Stop<StopColor>>,
    /// Opacities from 0 to 1.
    pub opacities: Vec<Stop<f32>>,
}

/// The stops around a place, and how far it is from one to the other.
fn between<T: Copy>(stops: &[Stop<T>], t: f32) -> (T, T, f32) {
    let next = stops.iter().position(|s| s.at > t).unwrap_or(stops.len());
    let (Some(a), Some(b)) = (next.checked_sub(1).map(|i| stops[i]), stops.get(next)) else {
        // Before the first or after the last one.
        let only = stops[next.min(stops.len() - 1)].value;
        return (only, only, 0.0);
    };
    let (part, middle) = ((t - a.at) / (b.at - a.at), a.middle.clamp(0.001, 0.999));
    let part = if part < middle {
        part / middle / 2.0
    } else {
        0.5 + (part - middle) / (1.0 - middle) / 2.0
    };
    (a.value, b.value, part)
}

impl Gradient {
    pub fn color_at(&self, t: f32, [fore, back]: [[u8; 3]; 2]) -> [u8; 3] {
        let (a, b, part) = between(&self.colors, t);
        let [a, b] = [a, b].map(|c| match c {
            StopColor::Foreground => fore,
            StopColor::Background => back,
            StopColor::Rgb(c) => c,
        });
        std::array::from_fn(|c| {
            (a[c] as f32 + (b[c] as f32 - a[c] as f32) * part + 0.5).clamp(0.0, 255.0) as u8
        })
    }

    pub fn opacity_at(&self, t: f32) -> f32 {
        let (a, b, part) = between(&self.opacities, t);
        a + (b - a) * part
    }

    /// Reads all gradients in a file from Paint Shop Pro (.jgd) or Photoshop (.grd).
    pub fn parse(file: &[u8]) -> Result<Vec<Gradient>, String> {
        if !file.starts_with(b"8BGR") {
            return Err("This is not a gradient file.".into());
        }
        let mut r = Reader(&file[4..]);
        let version = r.u16()?;
        if version != 3 {
            return Err(format!("Gradient files of version {version} are not supported."));
        }
        let count = r.u16()?;
        (0..count).map(|_| r.gradient()).collect()
    }

    /// The content of a file that the original program can read, too.
    pub fn write(&self) -> Vec<u8> {
        let mut out = b"8BGR\0\x03\0\x01".to_vec();
        let mut end = self.name.len().min(255);
        while !self.name.is_char_boundary(end) {
            end -= 1;
        }
        out.push(end as u8);
        out.extend(&self.name.as_bytes()[..end]);
        let place = |out: &mut Vec<u8>, at: f32, middle: f32| {
            out.extend(((at * 4096.0).round() as u32).to_be_bytes());
            out.extend(((middle * 100.0).round() as u32).to_be_bytes());
        };
        out.extend((self.colors.len() as u16).to_be_bytes());
        for stop in &self.colors {
            place(&mut out, stop.at, stop.middle);
            let (rgb, kind) = match stop.value {
                StopColor::Rgb(rgb) => (rgb, 0u16),
                StopColor::Foreground => ([0; 3], 1),
                StopColor::Background => ([0; 3], 2),
            };
            out.extend([0, 0]);
            // Sixteen bits per channel.
            rgb.iter().for_each(|&v| out.extend([v, v]));
            out.extend([0, 0]);
            out.extend(kind.to_be_bytes());
        }
        out.extend((self.opacities.len() as u16).to_be_bytes());
        for stop in &self.opacities {
            place(&mut out, stop.at, stop.middle);
            out.extend(((stop.value * 255.0).round() as u16).to_be_bytes());
        }
        out.extend([0; 6]);
        out
    }
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let (now, rest) = self.0.split_at_checked(n).ok_or("The gradient file is damaged.")?;
        self.0 = rest;
        Ok(now)
    }
    fn u16(&mut self) -> Result<u16, String> {
        self.take(2).map(|b| u16::from_be_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Result<u32, String> {
        self.take(4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn stops<T>(
        &mut self,
        mut value: impl FnMut(&mut Self) -> Result<T, String>,
    ) -> Result<Vec<Stop<T>>, String> {
        let count = self.u16()?;
        let mut stops = Vec::new();
        for _ in 0..count {
            let at = (self.u32()? as f32 / 4096.0).min(1.0);
            let middle = (self.u32()? as f32 / 100.0).min(1.0);
            stops.push(Stop { at, middle, value: value(self)? });
        }
        if stops.is_empty() {
            return Err("The gradient file is damaged.".into());
        }
        stops.sort_by(|a, b| a.at.total_cmp(&b.at));
        Ok(stops)
    }

    fn gradient(&mut self) -> Result<Gradient, String> {
        let length = self.take(1)?[0] as usize;
        let name = String::from_utf8_lossy(self.take(length)?).into_owned();
        let colors = self.stops(|r| {
            let model = r.u16()?;
            let c = [r.u16()?, r.u16()?, r.u16()?, r.u16()?].map(|v| v as f32 / 65535.0);
            Ok(match r.u16()? {
                1 => StopColor::Foreground,
                2 => StopColor::Background,
                _ => StopColor::Rgb(rgb(model, c)?),
            })
        })?;
        let opacities = self.stops(|r| Ok((r.u16()? as f32 / 255.0).min(1.0)))?;
        // Reserved. The last ones may be missing.
        self.take(self.0.len().min(6))?;
        Ok(Gradient { name, colors, opacities })
    }
}

/// Converts from one of Photoshop's colour models.
fn rgb(model: u16, [a, b, c, d]: [f32; 4]) -> Result<[u8; 3], String> {
    let color = match model {
        0 => [a, b, c],
        // Hue, saturation and brightness.
        1 => [5.0, 3.0, 1.0].map(|n| {
            let k = (n + a * 6.0) % 6.0;
            c - c * b * k.min(4.0 - k).clamp(0.0, 1.0)
        }),
        // Inks, where full strength is zero.
        2 => [a, b, c].map(|v| v * d),
        // Grey, up to 10000.
        8 => [a * 6.5535; 3],
        _ => return Err("The gradient uses a colour model that is not supported.".into()),
    };
    Ok(color.map(|v| (v * 255.0 + 0.5).clamp(0.0, 255.0) as u8))
}

/// The way a gradient spreads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spread {
    Linear,
    Rectangular,
    Sunburst,
    Radial,
}

impl Spread {
    pub const ALL: [Spread; 4] =
        [Spread::Linear, Spread::Rectangular, Spread::Sunburst, Spread::Radial];

    pub fn name(self) -> &'static str {
        match self {
            Spread::Linear => "Linear",
            Spread::Rectangular => "Rectangular",
            Spread::Sunburst => "Sunburst",
            Spread::Radial => "Radial",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct GradientFill {
    pub gradient: Arc<Gradient>,
    pub spread: Spread,
    /// Clockwise in degrees, where 0 goes up. Only for the linear kind.
    pub angle: f32,
    /// In percent, for the other kinds.
    pub center: [f32; 2],
    /// How often it goes back and forth.
    pub repeats: u32,
    pub invert: bool,
}

impl GradientFill {
    pub fn new(gradient: Arc<Gradient>) -> Self {
        let center = [50.0; 2];
        Self { gradient, spread: Spread::Linear, angle: 0.0, center, repeats: 0, invert: false }
    }

    /// The part of the gradient at a position in an area of some size.
    fn part(&self, [x, y]: [f32; 2], [w, h]: [f32; 2]) -> f32 {
        let (cx, cy) = (w * self.center[0] / 100.0, h * self.center[1] / 100.0);
        let (dx, dy) = (x - cx, y - cy);
        let (far_x, far_y) = (cx.max(w - cx), cy.max(h - cy));
        let t = match self.spread {
            // The ends touch opposite corners.
            Spread::Linear => {
                let (sin, cos) = self.angle.to_radians().sin_cos();
                let length = w * sin.abs() + h * cos.abs();
                0.5 + ((x - w / 2.0) * sin - (y - h / 2.0) * cos) / length
            }
            Spread::Rectangular => (dx.abs() / far_x).max(dy.abs() / far_y),
            Spread::Sunburst => dx.hypot(dy) / far_x.hypot(far_y),
            // Clockwise from the left.
            Spread::Radial => dy.atan2(dx) / std::f32::consts::TAU + 0.5,
        };
        let t = t.clamp(0.0, 1.0) * (self.repeats + 1) as f32;
        let t = if t % 2.0 <= 1.0 { t % 2.0 } else { 2.0 - t % 2.0 };
        if self.invert { 1.0 - t } else { t }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PatternFill {
    pub tile: Arc<Tile>,
    /// Clockwise in degrees.
    pub angle: f32,
    /// In percent.
    pub scale: f32,
}

impl PatternFill {
    pub fn new(tile: Arc<Tile>) -> Self {
        Self { tile, angle: 0.0, scale: 100.0 }
    }

    fn at(&self, x: i32, y: i32) -> Rgba {
        if self.angle == 0.0 && self.scale == 100.0 {
            return self.tile.get(x, y);
        }
        let (sin, cos) = self.angle.to_radians().sin_cos();
        let scale = self.scale.max(1.0) / 100.0;
        // Several samples per pixel when it shrinks.
        let n = (1.0 / scale).ceil().clamp(1.0, 4.0) as i32;
        let mut sum = [0.0; 4];
        for i in 0..n * n {
            let sub = |i: i32| (i as f32 + 0.5) / n as f32;
            let (px, py) = (x as f32 + sub(i % n), y as f32 + sub(i / n));
            let u = (px * cos + py * sin) / scale - 0.5;
            let v = (py * cos - px * sin) / scale - 0.5;
            let (fx, fy) = (u - u.floor(), v - v.floor());
            let (x0, y0) = (u.floor() as i32, v.floor() as i32);
            for (dx, dy, weight) in [
                (0, 0, (1.0 - fx) * (1.0 - fy)),
                (1, 0, fx * (1.0 - fy)),
                (0, 1, (1.0 - fx) * fy),
                (1, 1, fx * fy),
            ] {
                let p = self.tile.get(x0 + dx, y0 + dy);
                let alpha = p[3] as f32 * weight;
                (0..3).for_each(|c| sum[c] += p[c] as f32 * alpha);
                sum[3] += alpha;
            }
        }
        if sum[3] <= 0.0 {
            return [0; 4];
        }
        let c = |i: usize| (sum[i] / sum[3] + 0.5) as u8;
        [c(0), c(1), c(2), (sum[3] / (n * n) as f32 + 0.5) as u8]
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Style {
    /// Leaves no paint at all.
    None,
    #[default]
    Color,
    Gradient(GradientFill),
    Pattern(PatternFill),
}

/// Everything about paint apart from its plain colour.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Material {
    pub style: Style,
    pub texture: Option<Arc<Tile>>,
}

impl Material {
    /// Paint for an area, across which gradients stretch. `own` is used by the plain
    /// style, `colors` are the foreground and background colour. Empty if there
    /// is no paint.
    pub fn ink(&self, own: [u8; 3], colors: [[u8; 3]; 2], area: Rect) -> Option<Ink> {
        let source = match &self.style {
            Style::None => return None,
            Style::Color => Source::Color([own[0], own[1], own[2], 255]),
            Style::Gradient(fill) => {
                let color = |i: usize| {
                    let t = i as f32 / STEPS as f32;
                    let [r, g, b] = fill.gradient.color_at(t, colors);
                    [r, g, b, (fill.gradient.opacity_at(t) * 255.0 + 0.5) as u8]
                };
                Source::Gradient(fill.clone(), (0..=STEPS).map(color).collect(), area)
            }
            Style::Pattern(fill) => Source::Pattern(fill.clone()),
        };
        Some(Ink { source, texture: self.texture.clone() })
    }

    /// Whether every pixel gets the same colour.
    pub fn is_plain(&self) -> bool {
        self.style == Style::Color && self.texture.is_none()
    }
}

/// Fine enough for gradients across large images.
const STEPS: usize = 4096;

#[derive(Clone)]
enum Source {
    Color(Rgba),
    Gradient(GradientFill, Vec<Rgba>, Rect),
    Pattern(PatternFill),
}

/// A material that is ready for use.
#[derive(Clone)]
pub struct Ink {
    source: Source,
    texture: Option<Arc<Tile>>,
}

impl From<Rgba> for Ink {
    fn from(color: Rgba) -> Ink {
        Ink { source: Source::Color(color), texture: None }
    }
}

impl Ink {
    /// The paint for one pixel, where transparency means less of it.
    pub fn at(&self, x: i32, y: i32) -> Rgba {
        let mut color = match &self.source {
            Source::Color(color) => *color,
            Source::Gradient(fill, colors, area) => {
                let at = [(x - area.x0) as f32 + 0.5, (y - area.y0) as f32 + 0.5];
                let size = [area.width().max(1) as f32, area.height().max(1) as f32];
                colors[(fill.part(at, size) * STEPS as f32 + 0.5) as usize]
            }
            Source::Pattern(fill) => fill.at(x, y),
        };
        if let Some(texture) = &self.texture {
            color[3] = mul255(color[3], texture.get(x, y)[0]);
        }
        color
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tiles;

    const BLACK: [u8; 3] = [0; 3];
    const WHITE: [u8; 3] = [255; 3];
    const AREA: Rect = Rect { x0: 0, y0: 0, x1: 400, y1: 300 };

    fn plain() -> Arc<Gradient> {
        tiles::gradients()[0].clone()
    }

    fn ink(fill: GradientFill) -> Ink {
        let material = Material { style: Style::Gradient(fill), texture: None };
        material.ink([9; 3], [BLACK, WHITE], AREA).unwrap()
    }

    /// Compares with what the original makes of the same settings. Its darkest value
    /// was 4, and it has fewer steps.
    fn check(fill: GradientFill, expected: &[([i32; 2], u8)]) {
        let ink = ink(fill);
        for &([x, y], value) in expected {
            let ours = 4.0 + ink.at(x, y)[0] as f32 * 251.0 / 255.0;
            assert!((ours - value as f32).abs() <= 4.0, "{x}, {y}: {ours} instead of {value}");
        }
    }

    #[test]
    fn gradients_match_the_original() {
        let fill = GradientFill::new(plain());
        let linear = |angle| GradientFill { angle, ..fill.clone() };
        check(linear(0.0), &[([9, 0], 255), ([50, 50], 213), ([0, 200], 88), ([399, 299], 4)]);
        check(linear(90.0), &[([0, 0], 4), ([50, 299], 35), ([250, 9], 162), ([399, 0], 255)]);
        let corners = [([0, 0], 146), ([399, 0], 255), ([200, 150], 130), ([399, 299], 114)];
        check(linear(30.0), &corners);
        let twice = GradientFill { repeats: 2, ..fill.clone() };
        check(twice, &[([0, 0], 255), ([0, 50], 130), ([0, 100], 6), ([0, 200], 255)]);

        let spread = |spread| GradientFill { spread, ..fill.clone() };
        let inner = [([50, 50], 195), ([100, 50], 174), ([199, 149], 5), ([250, 150], 69)];
        check(spread(Spread::Rectangular), &inner);
        let round = [([0, 0], 255), ([50, 0], 217), ([199, 0], 155), ([100, 150], 105)];
        check(spread(Spread::Sunburst), &round);
        let turn = [([0, 0], 30), ([0, 149], 4), ([199, 0], 67), ([399, 149], 130)];
        check(spread(Spread::Radial), &turn);
        check(spread(Spread::Radial), &[([0, 150], 255), ([200, 299], 193), ([50, 299], 224)]);
    }

    #[test]
    fn inverted_gradients_and_colours() {
        let fill = GradientFill { invert: true, ..GradientFill::new(plain()) };
        assert!(ink(fill).at(0, 0)[0] < 2);
        let fading = tiles::gradients().iter().find(|g| g.name == "Fading Foreground").cloned();
        let fill = GradientFill::new(fading.unwrap());
        let material = Material { style: Style::Gradient(fill), texture: None };
        let ink = material.ink(BLACK, [[200, 0, 0], WHITE], AREA).unwrap();
        assert_eq!((ink.at(0, 299)[0], ink.at(0, 0)[3]), (200, 0));
        assert!(ink.at(0, 299)[3] > 250);
    }

    #[test]
    fn midpoints_shift_the_blend() {
        let mut g = (*plain()).clone();
        g.colors[0].middle = 0.8;
        assert_eq!(g.color_at(0.8, [BLACK, WHITE]), [128; 3]);
        assert_eq!(g.color_at(0.4, [BLACK, WHITE]), [64; 3]);
        assert_eq!(g.color_at(1.0, [BLACK, WHITE]), WHITE);
    }

    #[test]
    fn gradient_files_survive() {
        // "Black-White" of the original.
        let mut file = b"8BGR\0\x03\0\x01\x0bBlack-White\0\x02".to_vec();
        file.extend([0, 0, 0, 0, 0, 0, 0, 0x32, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        file.extend([0, 0, 0x10, 0, 0, 0, 0, 0x32, 0, 0, 255, 255, 255, 255, 255, 255]);
        file.extend([0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0x50, 0, 0xff]);
        file.extend([0, 0, 0x10, 0, 0, 0, 0, 0x32, 0, 0xff, 0, 0, 0, 0, 0, 0]);
        let read = Gradient::parse(&file).unwrap();
        assert_eq!(read.len(), 1);
        assert_eq!(read[0].name, "Black-White");
        assert_eq!(read[0].colors[1], Stop::new(1.0, StopColor::Rgb(WHITE)));
        assert_eq!(read[0].opacities[0].middle, 0.8);
        assert_eq!(read[0].write(), file);
        for end in 0..file.len() - 6 {
            assert!(Gradient::parse(&file[..end]).is_err());
        }
        for g in tiles::gradients() {
            let back = Gradient::parse(&g.write()).unwrap().remove(0);
            for t in [0.0, 0.3, 0.77, 1.0] {
                let colors = |g: &Gradient| g.color_at(t, [[1, 2, 3], WHITE]);
                assert!(colors(&back).iter().zip(colors(g)).all(|(a, b)| a.abs_diff(b) < 3));
            }
        }
    }

    #[test]
    fn patterns_repeat_turn_and_scale() {
        let mut image = Image::new(4, 4, [0, 0, 0, 255]);
        image.set(3, 0, [255; 4]);
        let tile = Tile::pattern("test", image);
        let bright = |angle: f32, scale: f32, at: [i32; 2]| {
            let fill = PatternFill { tile: tile.clone(), angle, scale };
            fill.at(at[0], at[1])[0] > 128
        };
        assert!(bright(0.0, 100.0, [3, 0]) && bright(0.0, 100.0, [7, 8]));
        assert!(!bright(0.0, 100.0, [2, 0]));
        assert!(bright(0.0, 200.0, [6, 0]) && !bright(0.0, 200.0, [5, 3]));
        // What is on the right goes down.
        assert!(bright(90.0, 100.0, [-1, 3]) && !bright(90.0, 100.0, [3, 0]));
    }

    #[test]
    fn textures_thin_out_paint() {
        let mut image = Image::new(2, 1, [255; 4]);
        image.set(1, 0, [64, 64, 64, 255]);
        let texture = Some(Tile::texture("test", image));
        let material = Material { style: Style::Color, texture };
        let ink = material.ink([1, 2, 3], [BLACK, WHITE], AREA).unwrap();
        assert_eq!([ink.at(4, 0), ink.at(5, 7)], [[1, 2, 3, 255], [1, 2, 3, 64]]);
        assert!(
            Material { style: Style::None, texture: None }
                .ink(BLACK, [BLACK, WHITE], AREA)
                .is_none()
        );
    }
}
