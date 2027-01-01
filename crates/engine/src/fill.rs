//! Finding the area for the Flood Fill tool.

use crate::raster::{Image, Rgba};
use crate::selection::Mask;

pub const MAX_TOLERANCE: u32 = 200;

/// What makes a pixel similar to the one that was clicked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MatchMode {
    /// Everything matches.
    None,
    RgbValue,
    Hue,
    Brightness,
    Opacity,
}

impl MatchMode {
    pub const ALL: [MatchMode; 5] = [
        MatchMode::None,
        MatchMode::RgbValue,
        MatchMode::Hue,
        MatchMode::Brightness,
        MatchMode::Opacity,
    ];

    pub fn name(self) -> &'static str {
        match self {
            MatchMode::None => "None",
            MatchMode::RgbValue => "RGB Value",
            MatchMode::Hue => "Hue",
            MatchMode::Brightness => "Brightness",
            MatchMode::Opacity => "Opacity",
        }
    }

    /// 0 for identical pixels, up to 255.
    pub(crate) fn difference(self, a: Rgba, b: Rgba) -> u32 {
        // Invisible pixels only ever resemble each other.
        if self != MatchMode::None && self != MatchMode::Opacity && (a[3] == 0) != (b[3] == 0) {
            return 255;
        }
        let max_diff = |n: usize| (0..n).map(|c| a[c].abs_diff(b[c]) as u32).max().unwrap();
        match self {
            MatchMode::None => 0,
            MatchMode::Opacity => a[3].abs_diff(b[3]) as u32,
            _ if a[3] == 0 => 0,
            MatchMode::RgbValue => max_diff(4),
            MatchMode::Brightness => luma(a).abs_diff(luma(b)),
            MatchMode::Hue => match (hue(a), hue(b)) {
                (Some(x), Some(y)) => {
                    let d = (x - y).abs();
                    (d.min(360.0 - d) / 180.0 * 255.0) as u32
                }
                // Greys have no hue; compare them by brightness instead.
                (None, None) => luma(a).abs_diff(luma(b)),
                _ => 255,
            },
        }
    }
}

fn luma(p: Rgba) -> u32 {
    (p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114 + 500) / 1000
}

/// Degrees, or `None` for greys.
fn hue(p: Rgba) -> Option<f32> {
    let [r, g, b, _] = p.map(|v| v as f32);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    if d == 0.0 {
        return None;
    }
    let h = if max == r {
        (g - b) / d
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    Some((h * 60.0).rem_euclid(360.0))
}

/// The connected area around a pixel, limited to and weighted by the selection.
pub fn flood(
    image: &Image,
    selection: Option<&Mask>,
    at: [i32; 2],
    mode: MatchMode,
    tolerance: u32,
) -> Option<Mask> {
    let (w, h) = (image.width() as i32, image.height() as i32);
    let seed = image.get(at[0], at[1])?;
    let selected = |x: i32, y: i32| selection.map_or(255, |s| s.get(x, y));
    let mut out = vec![0u8; w as usize * h as usize];
    let index = |x: i32, y: i32| y as usize * w as usize + x as usize;
    let fits = |out: &[u8], x: i32, y: i32| {
        let i = index(x, y);
        out[i] == 0 && selected(x, y) > 0 && mode.difference(seed, image.pixels()[i]) <= tolerance
    };
    if !fits(&out, at[0], at[1]) {
        return None;
    }
    let mut pending = vec![(at[0], at[1])];
    while let Some((x, y)) = pending.pop() {
        if !fits(&out, x, y) {
            continue;
        }
        let (mut x0, mut x1) = (x, x + 1);
        while x0 > 0 && fits(&out, x0 - 1, y) {
            x0 -= 1;
        }
        while x1 < w && fits(&out, x1, y) {
            x1 += 1;
        }
        for x in x0..x1 {
            out[index(x, y)] = selected(x, y);
        }
        for ny in [y - 1, y + 1] {
            if ny < 0 || ny >= h {
                continue;
            }
            // One starting point per run of matching pixels is enough.
            let mut previous = false;
            for x in x0..x1 {
                let now = fits(&out, x, ny);
                if now && !previous {
                    pending.push((x, ny));
                }
                previous = now;
            }
        }
    }
    Mask::from_data(w as u32, h as u32, out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::selection::Shape;

    /// A white image split by a black vertical line at x = 5.
    fn split() -> Image {
        let mut img = Image::new(11, 8, [255; 4]);
        (0..8).for_each(|y| img.set(5, y, [0, 0, 0, 255]));
        img
    }

    #[test]
    fn stops_at_borders() {
        let m = flood(&split(), None, [2, 2], MatchMode::RgbValue, 20).unwrap();
        assert_eq!((m.bounds().x0, m.bounds().x1), (0, 5));
        assert_eq!((m.get(4, 7), m.get(5, 7), m.get(6, 7)), (255, 0, 0));
    }

    #[test]
    fn mode_none_ignores_colours_but_not_the_selection() {
        let sel = Mask::shape(11, 8, Shape::Rectangle, [3.0, 1.0, 9.0, 4.0], false, 0.0);
        let m = flood(&split(), sel.as_ref(), [4, 2], MatchMode::None, 0);
        assert_eq!(m, sel);
        assert_eq!(flood(&split(), sel.as_ref(), [0, 0], MatchMode::None, 0), None);
    }

    #[test]
    fn follows_winding_paths() {
        // A comb: teeth on every other column, joined by the bottom row.
        let mut img = Image::new(9, 9, [0, 0, 0, 255]);
        for x in 0..9 {
            img.set(x, 8, [255; 4]);
            (0..8).filter(|_| x % 2 == 0).for_each(|y| img.set(x, y, [255; 4]));
        }
        let m = flood(&img, None, [0, 0], MatchMode::RgbValue, 0).unwrap();
        for y in 0..9 {
            for x in 0..9 {
                assert_eq!(m.get(x, y) == 255, img.get(x, y) == Some([255; 4]), "{x},{y}");
            }
        }
    }

    #[test]
    fn differences() {
        use MatchMode::*;
        assert_eq!(RgbValue.difference([10, 0, 0, 255], [0, 0, 30, 255]), 30);
        assert_eq!(Hue.difference([200, 0, 0, 255], [90, 0, 0, 255]), 0);
        assert!(Hue.difference([255, 0, 10, 255], [255, 10, 0, 255]) < 10);
        assert_eq!(RgbValue.difference([1, 1, 1, 0], [9, 9, 9, 0]), 0);
        assert_eq!(RgbValue.difference([1, 1, 1, 0], [1, 1, 1, 255]), 255);
    }
}
