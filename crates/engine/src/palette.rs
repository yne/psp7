//! Images with few colours, and Paint Shop Pro's palette files.

use std::cell::RefCell;
use std::collections::HashMap;

use crate::raster::{Image, Rgba};

pub type Color = [u8; 3];

/// The 16 colours of Windows.
pub const WINDOWS: [Color; 16] = [
    [0, 0, 0],
    [128, 0, 0],
    [0, 128, 0],
    [128, 128, 0],
    [0, 0, 128],
    [128, 0, 128],
    [0, 128, 128],
    [192, 192, 192],
    [128, 128, 128],
    [255, 0, 0],
    [0, 255, 0],
    [255, 255, 0],
    [0, 0, 255],
    [255, 0, 255],
    [0, 255, 255],
    [255, 255, 255],
];

/// The 216 colours that are safe to use on the web.
pub fn web_safe() -> Vec<Color> {
    let step = |i: usize| (i * 51) as u8;
    (0..216).map(|i| [step(i / 36), step(i / 6 % 6), step(i % 6)]).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Nearest,
    Ordered,
    ErrorDiffusion,
}

impl Method {
    pub const ALL: [Method; 3] = [Method::Nearest, Method::Ordered, Method::ErrorDiffusion];

    pub fn name(self) -> &'static str {
        match self {
            Method::Nearest => "Nearest color",
            Method::Ordered => "Ordered dither",
            Method::ErrorDiffusion => "Error diffusion",
        }
    }
}

/// Finds palette colours. Palette colours find themselves.
pub struct Nearest<'a> {
    colors: &'a [Color],
    exact: HashMap<Color, Color>,
    /// Results for similar colours, 5 bits per channel.
    cache: RefCell<Vec<u16>>,
}

impl<'a> Nearest<'a> {
    pub fn new(colors: &'a [Color]) -> Self {
        assert!(!colors.is_empty() && colors.len() <= 256);
        let exact = colors.iter().map(|c| (*c, *c)).collect();
        Self { colors, exact, cache: RefCell::new(vec![u16::MAX; 1 << 15]) }
    }

    /// Alpha becomes either 0 or 255.
    pub fn find(&self, p: Rgba) -> Rgba {
        let alpha = if p[3] < 128 { 0 } else { 255 };
        let c = [p[0], p[1], p[2]];
        let [r, g, b] = self.exact.get(&c).copied().unwrap_or_else(|| {
            let cell = c.iter().fold(0, |k, v| k << 5 | (v >> 3) as usize);
            let known = &mut self.cache.borrow_mut()[cell];
            if *known == u16::MAX {
                let distance = |q: &Color| {
                    let d = |i: usize, w: i32| (c[i] as i32 - q[i] as i32).pow(2) * w;
                    d(0, 3) + d(1, 6) + d(2, 1)
                };
                let best = self.colors.iter().enumerate().min_by_key(|(_, q)| distance(q));
                *known = best.unwrap().0 as u16;
            }
            self.colors[*known as usize]
        });
        [r, g, b, alpha]
    }
}

/// Limits the colours of an image. `find` returns the closest allowed colour and
/// `step` is the typical distance between those.
fn limit(image: &Image, method: Method, step: f32, find: impl Fn(Rgba) -> Rgba) -> Image {
    const BAYER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
    let width = image.width() as usize;
    let mut out = Vec::with_capacity(image.pixels().len());
    let mut errors = vec![[0i32; 3]; width + 2];
    let mut below = errors.clone();
    for (y, row) in image.pixels().chunks_exact(width).enumerate() {
        below.fill([0; 3]);
        for (x, &p) in row.iter().enumerate() {
            let add = |f: &dyn Fn(usize) -> i32| {
                let c = |c: usize| (p[c] as i32 + f(c)).clamp(0, 255) as u8;
                [c(0), c(1), c(2), p[3]]
            };
            match method {
                Method::Nearest => out.push(find(p)),
                Method::Ordered => {
                    let level = (BAYER[y % 4][x % 4] as f32 + 0.5) / 16.0 - 0.5;
                    out.push(find(add(&|_| (level * step) as i32)));
                }
                Method::ErrorDiffusion => {
                    let want = add(&|c| errors[x + 1][c] / 16);
                    let got = find(want);
                    out.push(got);
                    for c in 0..3 {
                        let d = want[c] as i32 - got[c] as i32;
                        errors[x + 2][c] += d * 7;
                        below[x][c] += d * 3;
                        below[x + 1][c] += d * 5;
                        below[x + 2][c] += d;
                    }
                }
            }
        }
        std::mem::swap(&mut errors, &mut below);
    }
    Image::from_pixels(image.width(), image.height(), out)
}

/// Converts an image to the colours of a palette.
pub fn apply(image: &Image, colors: &[Color], method: Method) -> Image {
    let nearest = Nearest::new(colors);
    let step = 255.0 / ((colors.len() as f32).cbrt() - 1.0).max(1.0);
    limit(image, method, step, |p| nearest.find(p))
}

/// Which brightness decides between black and white.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Component {
    Grey,
    Red,
    Green,
    Blue,
}

impl Component {
    pub const ALL: [Component; 4] =
        [Component::Grey, Component::Red, Component::Green, Component::Blue];

    pub fn name(self) -> &'static str {
        match self {
            Component::Grey => "Grey values",
            Component::Red => "Red components",
            Component::Green => "Green components",
            Component::Blue => "Blue components",
        }
    }
}

pub fn black_and_white(image: &Image, component: Component, method: Method) -> Image {
    let mut grey = image.clone();
    for p in grey.pixels_mut() {
        let v = match component {
            Component::Grey => grey_value(*p),
            Component::Red => p[0],
            Component::Green => p[1],
            Component::Blue => p[2],
        };
        *p = [v, v, v, p[3]];
    }
    apply(&grey, &[[0; 3], [255; 3]], method)
}

/// The brightness of a colour, as Paint Shop Pro computes it.
pub fn grey_value(p: Rgba) -> u8 {
    ((p[0] as u32 * 30 + p[1] as u32 * 59 + p[2] as u32 * 11) / 100) as u8
}

/// Keeps only the upper `bits` of red, green and blue.
pub fn limit_bits(image: &Image, bits: [u32; 3], method: Method) -> Image {
    limit(image, method, 255.0 / ((1 << bits[0]) - 1) as f32, |p| {
        let c = |c: usize| {
            let levels = (1 << bits[c]) - 1;
            let v = (p[c] as u32 * levels + 127) / 255;
            ((v * 255 + levels / 2) / levels) as u8
        };
        [c(0), c(1), c(2), p[3]]
    })
}

/// The best palette for an image, with at most `count` colours.
pub fn optimized(image: &Image, count: usize) -> Vec<Color> {
    let mut opaque = image.clone();
    opaque.pixels_mut().iter_mut().for_each(|p| p[3] = 255);
    let mut colors: Vec<Color> = crate::quantize::quantize(&opaque, count, false)
        .palette
        .iter()
        .map(|p| [p[0], p[1], p[2]])
        .collect();
    colors.sort_by_key(|c| grey_value([c[0], c[1], c[2], 255]));
    colors
}

/// Number of different colours among the visible pixels.
pub fn count_colors(image: &Image) -> usize {
    let mut seen = vec![0u64; 1 << 18];
    for p in image.pixels().iter().filter(|p| p[3] > 0) {
        let i = p[..3].iter().fold(0, |k, v| k << 8 | *v as usize);
        seen[i / 64] |= 1 << (i % 64);
    }
    seen.iter().map(|w| w.count_ones() as usize).sum()
}

/// Makes the pixels of one colour transparent.
pub fn hide_color(image: &Image, color: Color) -> Image {
    let mut out = image.clone();
    out.pixels_mut().iter_mut().filter(|p| p[..3] == color).for_each(|p| p[3] = 0);
    out
}

/// Replaces palette colours by the ones at the same place in `new`.
pub fn recolor(image: &Image, old: &[Color], new: &[Color]) -> Image {
    // The first of several equal entries counts.
    let map: HashMap<Color, Color> =
        old.iter().zip(new).rev().map(|(from, to)| (*from, *to)).collect();
    let mut out = image.clone();
    for p in out.pixels_mut() {
        if let Some(c) = map.get(&p[..3]) {
            p[..3].copy_from_slice(c);
        }
    }
    out
}

/// Reads a JASC-PAL file.
pub fn parse(text: &str) -> Result<Vec<Color>, String> {
    let bad = || "This is not a palette file.".to_owned();
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    if lines.next() != Some("JASC-PAL") {
        return Err(bad());
    }
    let count: usize = lines.nth(1).and_then(|l| l.parse().ok()).ok_or_else(bad)?;
    if !(1..=256).contains(&count) {
        return Err(bad());
    }
    let colors: Vec<Color> = lines
        .take(count)
        .map(|l| {
            let v: Vec<u8> = l.split_whitespace().take(3).filter_map(|w| w.parse().ok()).collect();
            v.try_into().map_err(|_| bad())
        })
        .collect::<Result<_, _>>()?;
    if colors.len() == count { Ok(colors) } else { Err(bad()) }
}

pub fn write(colors: &[Color]) -> String {
    let mut text = format!("JASC-PAL\r\n0100\r\n{}\r\n", colors.len());
    for [r, g, b] in colors {
        text += &format!("{r} {g} {b}\r\n");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient() -> Image {
        let pixels = (0..64 * 64).map(|i| [(i % 64 * 4) as u8, (i / 64 * 4) as u8, 90, 255]);
        Image::from_pixels(64, 64, pixels.collect())
    }

    #[test]
    fn files_survive_a_round_trip() {
        let colors = web_safe();
        assert_eq!(parse(&write(&colors)), Ok(colors));
        for bad in ["", "JASC-PAL\n0100\n2\n1 2 3\n", "JASC-PAL\n0100\n1\n1 2 300\n", "RIFF"] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn only_palette_colours_remain() {
        for method in Method::ALL {
            for colors in [WINDOWS.to_vec(), web_safe(), optimized(&gradient(), 20)] {
                let out = apply(&gradient(), &colors, method);
                assert!(out.pixels().iter().all(|p| colors.contains(&[p[0], p[1], p[2]])));
                // Doing it again changes nothing.
                assert_eq!(apply(&out, &colors, Method::Nearest), out);
            }
        }
    }

    #[test]
    fn dithering_keeps_the_average() {
        let grey = Image::new(64, 64, [100, 100, 100, 255]);
        for method in [Method::Ordered, Method::ErrorDiffusion] {
            let out = black_and_white(&grey, Component::Grey, method);
            let mean = out.pixels().iter().map(|p| p[0] as f32).sum::<f32>() / 4096.0;
            assert!((mean - 100.0).abs() < 10.0, "{method:?}: {mean}");
        }
    }

    #[test]
    fn counting_ignores_invisible_colours() {
        let mut img = gradient();
        assert_eq!(count_colors(&img), 4096);
        img.pixels_mut()[..64].iter_mut().for_each(|p| p[3] = 0);
        assert_eq!(count_colors(&img), 4096 - 64);
    }

    #[test]
    fn recolouring() {
        let img = Image::new(2, 2, [1, 2, 3, 255]);
        let out = recolor(&img, &[[1, 2, 3], [4, 4, 4]], &[[9, 9, 9], [1, 2, 3]]);
        assert_eq!(out.get(0, 0), Some([9, 9, 9, 255]));
    }
}
