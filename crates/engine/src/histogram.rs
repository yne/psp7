//! How often each brightness occurs.

use rayon::prelude::*;

use crate::palette::grey_value;
use crate::raster::{Image, Rect};
use crate::selection::Mask;

#[derive(Clone, Debug, PartialEq)]
pub struct Histogram {
    /// Red, green, blue and grey, for the values from 0 to 255.
    pub counts: Box<[[u32; 256]; 4]>,
    pub pixels: u32,
}

impl Histogram {
    /// Only counts visible pixels, and selected ones if there is a selection.
    pub fn of(image: &Image, mask: Option<&Mask>) -> Histogram {
        let r: Rect = mask.map_or(image.bounds(), |m| m.bounds());
        // Boxed, as many of them on the stacks of busy threads would be too much.
        let empty = || Histogram { counts: Box::new([[0; 256]; 4]), pixels: 0 };
        (r.y0..r.y1)
            .into_par_iter()
            .fold(empty, |mut h, y| {
                for (p, x) in image.span(y, r.x0, r.x1).iter().zip(r.x0..) {
                    if p[3] == 0 || mask.is_some_and(|m| m.get(x, y) < 128) {
                        continue;
                    }
                    h.pixels += 1;
                    for (counts, v) in h.counts.iter_mut().zip([p[0], p[1], p[2], grey_value(*p)]) {
                        counts[v as usize] += 1;
                    }
                }
                h
            })
            .reduce(empty, |mut a, b| {
                a.pixels += b.pixels;
                for (a, b) in a.counts.iter_mut().flatten().zip(b.counts.iter().flatten()) {
                    *a += b;
                }
                a
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::selection::Shape;

    #[test]
    fn counts_visible_and_selected_pixels() {
        let mut img = Image::new(10, 10, [10, 20, 30, 255]);
        img.set(0, 0, [255, 255, 255, 0]);
        let h = Histogram::of(&img, None);
        assert_eq!((h.pixels, h.counts[0][10], h.counts[2][30], h.counts[0][255]), (99, 99, 99, 0));
        let m = Mask::shape(10, 10, Shape::Rectangle, [0.0, 0.0, 5.0, 2.0], false, 0.0);
        assert_eq!(Histogram::of(&img, m.as_ref()).counts[1][20], 9);
    }
}
