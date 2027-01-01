//! Turning, scaling, cropping and combining images.

use std::sync::Arc;

use rayon::prelude::*;

use crate::document::State;
use crate::layer::Kind;
use crate::raster::{Image, Rect, Rgba, lerp};
use crate::selection::Mask;

/// Colour weighted by alpha, so that it can be averaged.
pub type Soft = [f32; 4];

pub fn soften(p: Rgba) -> Soft {
    let a = p[3] as f32 / 255.0;
    [p[0] as f32 * a, p[1] as f32 * a, p[2] as f32 * a, a]
}

pub fn harden(s: Soft) -> Rgba {
    if s[3] < 0.5 / 255.0 {
        return [0; 4];
    }
    let c = |v: f32| (v / s[3] + 0.5).clamp(0.0, 255.0) as u8;
    [c(s[0]), c(s[1]), c(s[2]), (s[3] * 255.0 + 0.5).min(255.0) as u8]
}

/// What lies beyond the edges.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Outside {
    Color(Rgba),
    /// The nearest pixel of the image.
    Repeat,
}

/// The colour at a position, interpolated between the four nearest pixels.
/// Pixel centres are at half coordinates. Only `area` of the image is used.
pub fn sample(image: &Image, area: Rect, x: f32, y: f32, outside: Outside) -> Rgba {
    let (x, y) = (x - 0.5, y - 0.5);
    // Also catches positions that are not numbers.
    if !(x.abs() < 1e6 && y.abs() < 1e6) {
        return match outside {
            Outside::Color(c) => c,
            Outside::Repeat => image.span(area.y0, area.x0, area.x1)[0],
        };
    }
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let get = |x: i32, y: i32| {
        if x >= area.x0 && y >= area.y0 && x < area.x1 && y < area.y1 {
            return image.pixels()[y as usize * image.width() as usize + x as usize];
        }
        match outside {
            Outside::Color(c) => c,
            Outside::Repeat => {
                let (x, y) = (x.clamp(area.x0, area.x1 - 1), y.clamp(area.y0, area.y1 - 1));
                image.pixels()[y as usize * image.width() as usize + x as usize]
            }
        }
    };
    let (x0, y0) = (x0 as i32, y0 as i32);
    if fx < 1e-3 && fy < 1e-3 {
        return get(x0, y0);
    }
    let mut sum = [0.0; 4];
    for (px, w) in [
        (get(x0, y0), (1.0 - fx) * (1.0 - fy)),
        (get(x0 + 1, y0), fx * (1.0 - fy)),
        (get(x0, y0 + 1), (1.0 - fx) * fy),
        (get(x0 + 1, y0 + 1), fx * fy),
    ] {
        let s = soften(px);
        for c in 0..4 {
            sum[c] += s[c] * w;
        }
    }
    harden(sum)
}

fn build(width: u32, height: u32, f: impl Fn(i32, i32) -> Rgba + Sync) -> Image {
    let mut pixels = vec![[0; 4]; width as usize * height as usize];
    pixels.par_chunks_exact_mut(width as usize).enumerate().for_each(|(y, row)| {
        row.iter_mut().enumerate().for_each(|(x, p)| *p = f(x as i32, y as i32));
    });
    Image::from_pixels(width, height, pixels)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resample {
    /// Bicubic when enlarging, otherwise the average of all covered pixels.
    Smart,
    Bicubic,
    Bilinear,
    /// Copies the nearest pixel.
    Pixel,
}

impl Resample {
    pub const ALL: [Resample; 4] =
        [Resample::Smart, Resample::Bicubic, Resample::Bilinear, Resample::Pixel];

    pub fn name(self) -> &'static str {
        match self {
            Resample::Smart => "Smart size",
            Resample::Bicubic => "Bicubic resample",
            Resample::Bilinear => "Bilinear resample",
            Resample::Pixel => "Pixel resize",
        }
    }
}

/// For every target position: the first source position and the weights.
fn weights(from: u32, to: u32, how: Resample) -> Vec<(usize, Vec<f32>)> {
    let ratio = from as f32 / to as f32;
    let (support, kernel): (f32, fn(f32) -> f32) = match how {
        Resample::Smart if to < from => (0.5 * ratio + 0.5, |_| 1.0),
        Resample::Smart | Resample::Bicubic => (2.0, |d| {
            let d = d.abs();
            if d < 1.0 {
                1.5 * d * d * d - 2.5 * d * d + 1.0
            } else if d < 2.0 {
                -0.5 * d * d * d + 2.5 * d * d - 4.0 * d + 2.0
            } else {
                0.0
            }
        }),
        Resample::Bilinear => (1.0, |d| (1.0 - d.abs()).max(0.0)),
        Resample::Pixel => (0.0, |_| 1.0),
    };
    (0..to)
        .map(|i| {
            let center = (i as f32 + 0.5) * ratio;
            if how == Resample::Pixel {
                return ((center as usize).min(from as usize - 1), vec![1.0]);
            }
            let first = (center - support).floor().max(0.0) as usize;
            let last = ((center + support).ceil() as usize).min(from as usize);
            let area = how == Resample::Smart && to < from;
            let mut w: Vec<f32> = (first..last)
                .map(|x| {
                    if area {
                        // The part of the pixel that is covered.
                        let (a, b) = (center - ratio / 2.0, center + ratio / 2.0);
                        ((x as f32 + 1.0).min(b) - (x as f32).max(a)).max(0.0)
                    } else {
                        kernel(x as f32 + 0.5 - center)
                    }
                })
                .collect();
            let sum: f32 = w.iter().sum();
            w.iter_mut().for_each(|v| *v /= sum);
            (first, w)
        })
        .collect()
}

pub fn resize(image: &Image, width: u32, height: u32, how: Resample) -> Image {
    let columns = weights(image.width(), width, how);
    let rows = weights(image.height(), height, how);
    if how == Resample::Pixel {
        return build(width, height, |x, y| {
            let row = image.span(rows[y as usize].0 as i32, 0, image.width() as i32);
            row[columns[x as usize].0]
        });
    }
    // One source row at a time is scaled horizontally. Bands of target rows share
    // these, so that memory use stays low.
    let w = width as usize;
    let mut out = vec![[0; 4]; w * height as usize];
    const BAND: usize = 32;
    out.par_chunks_mut(w * BAND).enumerate().for_each(|(band, out)| {
        let rows = &rows[band * BAND..(band * BAND + out.len() / w)];
        let first = rows.iter().map(|r| r.0).min().unwrap();
        let last = rows.iter().map(|r| r.0 + r.1.len()).max().unwrap();
        let scaled: Vec<Vec<Soft>> = (first..last)
            .map(|y| {
                let row = image.span(y as i32, 0, image.width() as i32);
                let row: Vec<Soft> = row.iter().map(|p| soften(*p)).collect();
                columns.iter().map(|(x, w)| weigh(w.iter().zip(&row[*x..]))).collect()
            })
            .collect();
        for (out, (y, weights)) in out.chunks_exact_mut(w).zip(rows) {
            let from = &scaled[y - first..];
            for (x, px) in out.iter_mut().enumerate() {
                let mut sum = [0.0; 4];
                for (w, row) in weights.iter().zip(from) {
                    for c in 0..4 {
                        sum[c] += row[x][c] * w;
                    }
                }
                *px = harden(sum);
            }
        }
    });
    Image::from_pixels(width, height, out)
}

fn weigh<'a>(pairs: impl Iterator<Item = (&'a f32, &'a Soft)>) -> Soft {
    let mut sum = [0.0; 4];
    for (w, p) in pairs {
        for c in 0..4 {
            sum[c] += p[c] * w;
        }
    }
    sum
}

/// Copies the image to an offset on a canvas of another size.
pub fn place(image: &Image, width: u32, height: u32, at: [i32; 2], paper: Rgba) -> Image {
    let mut out = Image::new(width, height, paper);
    let b = image.bounds();
    let r = Rect::new(at[0], at[1], at[0].saturating_add(b.x1), at[1].saturating_add(b.y1))
        .intersect(out.bounds());
    if !r.is_empty() {
        for y in r.y0..r.y1 {
            let from = image.span(y - at[1], r.x0 - at[0], r.x1 - at[0]);
            out.span_mut(y, r.x0, r.x1).copy_from_slice(from);
        }
    }
    out
}

/// Turns clockwise. Multiples of 90 degrees are exact. Otherwise the canvas grows
/// so that everything fits, and the corners are filled with `paper`.
pub fn rotate(image: &Image, degrees: f32, paper: Rgba) -> Image {
    let (w, h) = (image.width(), image.height());
    let (x1, y1) = (w as i32 - 1, h as i32 - 1);
    let at = |x: i32, y: i32| image.pixels()[y as usize * w as usize + x as usize];
    match degrees.rem_euclid(360.0) {
        0.0 => image.clone(),
        90.0 => build(h, w, |x, y| at(y, y1 - x)),
        180.0 => build(w, h, |x, y| at(x1 - x, y1 - y)),
        270.0 => build(h, w, |x, y| at(x1 - y, x)),
        degrees => {
            let (sin, cos) = degrees.to_radians().sin_cos();
            let (fw, fh) = (w as f32, h as f32);
            let size = |a: f32, b: f32| ((a.abs() + b.abs()) - 0.01).ceil().max(1.0) as u32;
            let (nw, nh) = (size(fw * cos, fh * sin), size(fw * sin, fh * cos));
            build(nw, nh, |x, y| {
                let dx = x as f32 + 0.5 - nw as f32 / 2.0;
                let dy = y as f32 + 0.5 - nh as f32 / 2.0;
                let (sx, sy) = (dx * cos + dy * sin + fw / 2.0, dy * cos - dx * sin + fh / 2.0);
                sample(image, image.bounds(), sx, sy, Outside::Color(paper))
            })
        }
    }
}

/// Mirrors the pixels of `area`, from left to right or from top to bottom.
pub fn mirror(image: &Image, area: Rect, mask: Option<&Mask>, horizontal: bool) -> Vec<Rgba> {
    let mut out = Vec::with_capacity(area.width() as usize * area.height() as usize);
    for y in area.y0..area.y1 {
        for x in area.x0..area.x1 {
            let (sx, sy) = if horizontal {
                (area.x0 + area.x1 - 1 - x, y)
            } else {
                (x, area.y0 + area.y1 - 1 - y)
            };
            let new = image.pixels()[sy as usize * image.width() as usize + sx as usize];
            let old = image.pixels()[y as usize * image.width() as usize + x as usize];
            out.push(lerp(old, new, mask.map_or(255, |m| m.get(x, y))));
        }
    }
    out
}

/// A projective mapping, as the first eight values of a 3×3 matrix.
#[derive(Clone, Copy, Debug)]
pub struct Projection([f64; 9]);

impl Projection {
    /// Maps the corners of the unit square, clockwise from the origin, to `q`.
    fn from_square(q: [[f32; 2]; 4]) -> Projection {
        let q = q.map(|p| p.map(|v| v as f64));
        let d = |i: usize, j: usize| [q[i][0] - q[j][0], q[i][1] - q[j][1]];
        let (d1, d2) = (d(1, 2), d(3, 2));
        let s = [q[0][0] - q[1][0] + q[2][0] - q[3][0], q[0][1] - q[1][1] + q[2][1] - q[3][1]];
        let det = d1[0] * d2[1] - d2[0] * d1[1];
        let g = (s[0] * d2[1] - d2[0] * s[1]) / det;
        let h = (d1[0] * s[1] - s[0] * d1[1]) / det;
        Projection([
            q[1][0] - q[0][0] + g * q[1][0],
            q[3][0] - q[0][0] + h * q[3][0],
            q[0][0],
            q[1][1] - q[0][1] + g * q[1][1],
            q[3][1] - q[0][1] + h * q[3][1],
            q[0][1],
            g,
            h,
            1.0,
        ])
    }

    /// The inverse mapping, up to a common factor that does not matter.
    fn inverted(self) -> Projection {
        let [a, b, c, d, e, f, g, h, i] = self.0;
        Projection([
            e * i - f * h,
            c * h - b * i,
            b * f - c * e,
            f * g - d * i,
            a * i - c * g,
            c * d - a * f,
            d * h - e * g,
            b * g - a * h,
            a * e - b * d,
        ])
    }

    fn apply(self, x: f32, y: f32) -> [f32; 2] {
        let (x, y, m) = (x as f64, y as f64, self.0);
        let w = m[6] * x + m[7] * y + m[8];
        [((m[0] * x + m[1] * y + m[2]) / w) as f32, ((m[3] * x + m[4] * y + m[5]) / w) as f32]
    }
}

/// Whether the corners form a shape that an image can be stretched to.
pub fn is_convex(q: [[f32; 2]; 4]) -> bool {
    let turn = |i: usize| {
        let (a, b, c) = (q[i], q[(i + 1) % 4], q[(i + 2) % 4]);
        (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0])
    };
    let turns = [0, 1, 2, 3].map(turn);
    turns.iter().all(|t| *t > 0.5) || turns.iter().all(|t| *t < -0.5)
}

/// Moves the pixels of `area` so that its corners, clockwise from the top left,
/// end up at `quad`. `smooth` costs more time.
pub fn deform(image: &Image, area: Rect, quad: [[f32; 2]; 4], smooth: bool) -> Image {
    let to_square = Projection::from_square(quad).inverted();
    let (w, h) = (area.width() as f32, area.height() as f32);
    // Shrinking needs several samples per pixel.
    let side = |a: [f32; 2], b: [f32; 2]| (b[0] - a[0]).hypot(b[1] - a[1]).max(1.0);
    let shrink = (w / side(quad[0], quad[1]))
        .max(w / side(quad[3], quad[2]))
        .max(h / side(quad[0], quad[3]))
        .max(h / side(quad[1], quad[2]));
    let n = if smooth { (shrink - 0.05).ceil().clamp(1.0, 4.0) as i32 } else { 1 };
    build(image.width(), image.height(), |x, y| {
        let at = |dx: f32, dy: f32| {
            let [u, v] = to_square.apply(x as f32 + dx, y as f32 + dy);
            [u * w + area.x0 as f32, v * h + area.y0 as f32]
        };
        if !smooth {
            let [x, y] = at(0.5, 0.5).map(|v| v.floor() as i32);
            let inside = x >= area.x0 && y >= area.y0 && x < area.x1 && y < area.y1;
            return if inside { image.get(x, y).unwrap_or([0; 4]) } else { [0; 4] };
        }
        if n == 1 {
            // Colours are not mixed with what is outside, as that would make every
            // edge soft. Instead, pixels on the edge are covered partially.
            let inside = |[x, y]: [f32; 2]| {
                x >= area.x0 as f32
                    && y >= area.y0 as f32
                    && x <= area.x1 as f32
                    && y <= area.y1 as f32
            };
            let count = |side: i32| {
                let offset = |i: i32| (i as f32 + 0.5) / side as f32;
                let points = (0..side * side).map(|i| at(offset(i % side), offset(i / side)));
                points.filter(|p| inside(*p)).count() as u32
            };
            let corners = [at(0.0, 0.0), at(1.0, 0.0), at(0.0, 1.0), at(1.0, 1.0)];
            let covered = match corners.into_iter().filter(|p| inside(*p)).count() {
                4 => 255,
                _ => (count(4) * 255 / 16) as u8,
            };
            if covered == 0 {
                return [0; 4];
            }
            let [x, y] = at(0.5, 0.5);
            let [r, g, b, a] = sample(image, area, x, y, Outside::Repeat);
            return [r, g, b, crate::raster::mul255(a, covered)];
        }
        let mut sum = [0.0; 4];
        for i in 0..n * n {
            let offset = |i: i32| (i as f32 + 0.5) / n as f32;
            let [x, y] = at(offset(i % n), offset(i / n));
            let inside = x >= area.x0 as f32
                && y >= area.y0 as f32
                && x <= area.x1 as f32
                && y <= area.y1 as f32;
            // Several samples make smooth edges by themselves.
            let outside = if inside { Outside::Repeat } else { Outside::Color([0; 4]) };
            let s = soften(sample(image, area, x, y, outside));
            for c in 0..4 {
                sum[c] += s[c] / (n * n) as f32;
            }
        }
        harden(sum)
    })
}

/// The smallest rectangle around all visible pixels.
pub fn opaque_area(image: &Image) -> Option<Rect> {
    let alpha = image.pixels().iter().map(|p| p[3]).collect();
    Mask::from_data(image.width(), image.height(), alpha).map(|m| m.bounds())
}

/// Changes that affect the whole image and can be repeated.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Operation {
    Rotate {
        degrees: f32,
        all_layers: bool,
    },
    /// The new size, and where the old image goes.
    Canvas {
        width: u32,
        height: u32,
        at: [i32; 2],
    },
    Resize {
        width: u32,
        height: u32,
        how: Resample,
        all_layers: bool,
    },
    Crop(Rect),
}

impl Operation {
    pub fn name(&self) -> &'static str {
        match self {
            Operation::Rotate { .. } => "Rotate",
            Operation::Canvas { .. } => "Canvas Size",
            Operation::Resize { .. } => "Resize",
            Operation::Crop(_) => "Crop",
        }
    }

    /// Changes all layers, or only the active one while keeping the canvas. The
    /// selection does not survive.
    pub fn apply(&self, state: &mut State, paper: [u8; 3]) {
        state.land(paper);
        let (width, height) = (state.width(), state.height());
        let active = state.active;
        for (i, layer) in state.layers.iter_mut().enumerate() {
            let fill = match layer.kind {
                Kind::Background => [paper[0], paper[1], paper[2], 255],
                // Adjustments go on beyond the old edges.
                Kind::Adjustment(_) => [255; 4],
                _ => [0; 4],
            };
            // Puts a changed image in the middle of the unchanged canvas.
            let center = |new: Image| {
                let at = |old: u32, new: u32| (old as i32 - new as i32).div_euclid(2);
                let at = [at(width, new.width()), at(height, new.height())];
                place(&new, width, height, at, fill)
            };
            let new = match *self {
                Operation::Rotate { all_layers: false, .. }
                | Operation::Resize { all_layers: false, .. }
                    if i != active =>
                {
                    continue;
                }
                Operation::Rotate { degrees, all_layers } => {
                    let new = rotate(&layer.image, degrees, fill);
                    if all_layers { new } else { center(new) }
                }
                Operation::Canvas { width, height, at } => {
                    place(&layer.image, width, height, at, fill)
                }
                Operation::Resize { width, height, how, all_layers } => {
                    let how = if state.palette.is_some() { Resample::Pixel } else { how };
                    let new = resize(&layer.image, width, height, how);
                    if all_layers { new } else { center(new) }
                }
                Operation::Crop(r) => layer.image.crop(r),
            };
            layer.image = Arc::new(new);
        }
        // Blended edges and the background colour may not be in the palette.
        if let Some(colors) = state.palette.clone() {
            for layer in &mut state.layers {
                let new =
                    crate::palette::apply(&layer.image, &colors, crate::palette::Method::Nearest);
                layer.image = Arc::new(new);
            }
        }
        state.selection = None;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Function {
    Add,
    Subtract,
    And,
    Multiply,
    Difference,
    Or,
    Darkest,
    Lightest,
    Average,
}

impl Function {
    pub const ALL: [Function; 9] = [
        Function::Add,
        Function::Subtract,
        Function::And,
        Function::Multiply,
        Function::Difference,
        Function::Or,
        Function::Darkest,
        Function::Lightest,
        Function::Average,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Function::Add => "Add",
            Function::Subtract => "Subtract",
            Function::And => "AND",
            Function::Multiply => "Multiply",
            Function::Difference => "Difference",
            Function::Or => "OR",
            Function::Darkest => "Darkest",
            Function::Lightest => "Lightest",
            Function::Average => "Average",
        }
    }
}

/// How two images are combined into one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arithmetic {
    pub function: Function,
    /// One channel (0 to 2) of each image, which gives a grey result, or all.
    pub channels: Option<[usize; 2]>,
    pub divisor: f32,
    pub bias: i32,
    /// Limits results to 0..=255, instead of starting over at the other end.
    pub clip: bool,
}

impl Default for Arithmetic {
    fn default() -> Self {
        Self { function: Function::Add, channels: None, divisor: 1.0, bias: 0, clip: true }
    }
}

impl Arithmetic {
    fn value(&self, a: u8, b: u8) -> u8 {
        let (x, y) = (a as i32, b as i32);
        let v = match self.function {
            Function::Add => x + y,
            Function::Subtract => x - y,
            Function::And => x & y,
            Function::Multiply => x * y,
            Function::Difference => (x - y).abs(),
            Function::Or => x | y,
            Function::Darkest => x.min(y),
            Function::Lightest => x.max(y),
            Function::Average => (x + y) / 2,
        };
        let v = (v as f32 / self.divisor) as i32 + self.bias;
        if self.clip { v.clamp(0, 255) as u8 } else { v.rem_euclid(256) as u8 }
    }

    /// The result is as large as the first image. The second one is stretched to
    /// that size.
    pub fn apply(&self, first: &Image, second: &Image) -> Image {
        let (w, h) = (first.width(), first.height());
        let stretched;
        let second = if (second.width(), second.height()) == (w, h) {
            second
        } else {
            stretched = resize(second, w, h, Resample::Smart);
            &stretched
        };
        build(w, h, |x, y| {
            let i = y as usize * w as usize + x as usize;
            let (a, b) = (first.pixels()[i], second.pixels()[i]);
            let alpha = a[3].max(b[3]);
            if let Some([i, j]) = self.channels {
                let v = self.value(a[i], b[j]);
                return [v, v, v, alpha];
            }
            let c = |c: usize| self.value(a[c], b[c]);
            [c(0), c(1), c(2), alpha]
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Document;

    fn unique(w: u32, h: u32) -> Image {
        build(w, h, |x, y| [x as u8, y as u8, (x * 7 + y * 13) as u8, 255])
    }

    #[test]
    fn right_angles_are_exact() {
        let img = unique(7, 4);
        let right = rotate(&img, 90.0, [0; 4]);
        assert_eq!((right.width(), right.height()), (4, 7));
        assert_eq!(right.get(3, 0), img.get(0, 0));
        assert_eq!(right.get(0, 6), img.get(6, 3));
        assert_eq!(rotate(&right, 270.0, [0; 4]), img);
        assert_eq!(rotate(&rotate(&img, 180.0, [0; 4]), -180.0, [0; 4]), img);
    }

    #[test]
    fn free_rotation_grows_the_canvas() {
        let img = Image::new(100, 100, [200, 10, 10, 255]);
        let out = rotate(&img, 45.0, [0; 4]);
        assert_eq!((out.width(), out.height()), (142, 142));
        assert_eq!(out.get(71, 71), Some([200, 10, 10, 255]));
        assert_eq!(out.get(2, 2), Some([0; 4]));
        // Edges keep their colour and only fade out.
        assert!(out.pixels().iter().all(|p| p[3] == 0 || p[..3] == [200, 10, 10]));
    }

    #[test]
    fn resizing_keeps_flat_colours_and_averages() {
        let flat = Image::new(30, 20, [10, 200, 77, 255]);
        for how in Resample::ALL {
            for (w, h) in [(7, 5), (90, 61), (30, 20), (1, 1)] {
                let out = resize(&flat, w, h, how);
                assert_eq!((out.width(), out.height()), (w, h));
                assert!(out.pixels().iter().all(|p| *p == [10, 200, 77, 255]), "{how:?}");
            }
        }
        let mut two = Image::new(2, 2, [0, 0, 0, 255]);
        two.set(0, 0, [255; 4]);
        assert_eq!(resize(&two, 1, 1, Resample::Smart).get(0, 0), Some([64, 64, 64, 255]));
        assert_eq!(resize(&two, 4, 4, Resample::Pixel).get(1, 1), Some([255; 4]));
        let img = unique(40, 30);
        assert_eq!(resize(&img, 40, 30, Resample::Bicubic), img);
    }

    #[test]
    fn deforming_to_the_same_place_changes_nothing() {
        let img = unique(40, 30);
        let quad = [[0.0, 0.0], [40.0, 0.0], [40.0, 30.0], [0.0, 30.0]];
        for smooth in [false, true] {
            assert_eq!(deform(&img, img.bounds(), quad, smooth), img);
        }
        let moved = quad.map(|p| [p[0] + 5.0, p[1] - 3.0]);
        let out = deform(&img, img.bounds(), moved, true);
        assert_eq!(out.get(15, 10), img.get(10, 13));
        assert_eq!(out.get(4, 10), Some([0; 4]));
        assert!(is_convex(moved) && !is_convex([quad[0], quad[2], quad[1], quad[3]]));
    }

    #[test]
    fn perspective_moves_the_corners() {
        let img = unique(40, 40);
        let quad = [[10.0, 0.0], [30.0, 0.0], [40.0, 40.0], [0.0, 40.0]];
        let p = Projection::from_square(quad);
        for (from, to) in [([0.0, 0.0], quad[0]), ([1.0, 0.0], quad[1]), ([1.0, 1.0], quad[2])] {
            let got = p.apply(from[0], from[1]);
            assert!((got[0] - to[0]).abs() < 1e-3 && (got[1] - to[1]).abs() < 1e-3, "{got:?}");
        }
        let out = deform(&img, img.bounds(), quad, true);
        assert_eq!(out.get(5, 2), Some([0; 4]));
        assert_eq!(out.get(20, 39).unwrap()[3], 255);
    }

    #[test]
    fn operations_change_every_layer_and_can_be_undone() {
        let mut d = Document::opaque(unique(60, 40));
        d.paper = [9, 8, 7];
        d.change("Layer", true, |s| {
            let image = Arc::new(Image::new(60, 40, [0; 4]));
            s.insert(crate::layer::Layer::new("Layer1".into(), Kind::Raster, image));
        });
        d.select_all();
        for op in [
            Operation::Rotate { degrees: 90.0, all_layers: true },
            Operation::Canvas { width: 80, height: 20, at: [10, -5] },
            Operation::Resize { width: 31, height: 9, how: Resample::Smart, all_layers: true },
            Operation::Crop(Rect::new(5, 6, 20, 30)),
        ] {
            let paper = d.paper;
            d.change(op.name(), true, |s| op.apply(s, paper));
            let size = d.bounds();
            assert!(d.state().layers.iter().all(|l| l.image.bounds() == size), "{op:?}");
            assert!(d.selection().is_none());
            if let Operation::Canvas { .. } = op {
                assert_eq!(d.state().layers[0].image.get(0, 0), Some([9, 8, 7, 255]));
                assert_eq!(d.state().layers[1].image.get(0, 0), Some([0; 4]));
            }
            d.undo();
            assert_eq!(d.bounds(), Rect::new(0, 0, 60, 40));
            assert!(d.selection().is_some());
        }
    }

    #[test]
    fn arithmetic_functions() {
        let (a, b) = (Image::new(4, 4, [200, 100, 5, 255]), Image::new(2, 2, [100, 60, 9, 255]));
        let run = |function, divisor, bias, clip| {
            let set = Arithmetic { function, divisor, bias, clip, channels: None };
            set.apply(&a, &b).get(3, 3).unwrap()
        };
        assert_eq!(run(Function::Add, 1.0, 0, true), [255, 160, 14, 255]);
        assert_eq!(run(Function::Add, 1.0, 0, false), [44, 160, 14, 255]);
        assert_eq!(run(Function::Add, 2.0, 1, true), [151, 81, 8, 255]);
        assert_eq!(run(Function::Subtract, 1.0, 0, true), [100, 40, 0, 255]);
        assert_eq!(run(Function::Difference, 1.0, 0, true), [100, 40, 4, 255]);
        assert_eq!(run(Function::Darkest, 1.0, 0, true), [100, 60, 5, 255]);
    }
}
