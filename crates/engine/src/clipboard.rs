//! Copying and pasting pixels.

use std::sync::Arc;

use crate::document::Document;
use crate::geometry::{Resample, resize};
use crate::layer::{Kind, Layer};
use crate::raster::{Image, mul255, over};

impl Document {
    /// The selected pixels of the active layer, or of all visible layers.
    pub fn copied(&mut self, all_layers: bool) -> Image {
        let image = if all_layers { self.merged().clone() } else { self.image().clone() };
        let Some(mask) = self.selection() else {
            return (*image).clone();
        };
        let b = mask.bounds();
        let mut out = image.crop(b);
        for (row, y) in out.pixels_mut().chunks_exact_mut(b.width() as usize).zip(b.y0..) {
            for (p, x) in row.iter_mut().zip(b.x0..) {
                p[3] = mul255(p[3], mask.get(x, y));
            }
        }
        out
    }

    /// Where a pasted image goes so that it is centred on a point, but does not
    /// leave the canvas if it fits.
    pub fn paste_position(&self, image: &Image, center: [f32; 2]) -> [i32; 2] {
        let b = self.bounds();
        let at = |c: f32, size: u32, canvas: i32| {
            let free = canvas - size as i32;
            if free < 0 {
                return free / 2;
            }
            ((c - size as f32 / 2.0).round() as i32).clamp(0, free)
        };
        [at(center[0], image.width(), b.x1), at(center[1], image.height(), b.y1)]
    }

    pub fn paste_layer(&mut self, label: &'static str, image: &Image, at: [i32; 2]) {
        let (w, h) = (self.state().width(), self.state().height());
        let placed = Arc::new(crate::geometry::place(image, w, h, at, [0; 4]));
        self.change(label, true, |s| {
            let name = s.free_name("Layer");
            s.insert(Layer::new(name, Kind::Raster, placed));
        });
    }

    /// Stretches an image to the selection and paints it there.
    pub fn paste_into(&mut self, label: &'static str, image: &Image) {
        let mask = self.selection().cloned();
        let r = mask.as_ref().map_or(self.bounds(), |m| m.bounds());
        let new = resize(image, r.width() as u32, r.height() as u32, Resample::Smart);
        let mut pixels = self.image().crop(r);
        let positions = (r.y0..r.y1).flat_map(|y| (r.x0..r.x1).map(move |x| (x, y)));
        for ((p, new), (x, y)) in pixels.pixels_mut().iter_mut().zip(new.pixels()).zip(positions) {
            *p = over(*p, *new, mask.as_ref().map_or(255, |m| m.get(x, y)));
        }
        self.replace(label, r, pixels.pixels());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Rect;
    use crate::selection::{Mask, Shape};

    fn doc() -> Document {
        let mut img = Image::new(40, 30, [0; 4]);
        for y in 0..30 {
            for x in 0..40 {
                img.set(x, y, [x as u8, y as u8, 9, 255]);
            }
        }
        let mut d = Document::new(img);
        let area = [5.0, 6.0, 15.0, 12.0];
        d.set_selection("Select", Mask::shape(40, 30, Shape::Rectangle, area, false, 0.0));
        d
    }

    #[test]
    fn pasting_puts_the_copy_where_it_belongs() {
        let mut d = doc();
        let copy = d.copied(false);
        assert_eq!((copy.width(), copy.height()), (10, 6));
        let before = d.merged().clone();

        d.paste_layer("Paste", &copy, [20, 20]);
        assert_eq!(d.merged().get(20, 20), Some([5, 6, 9, 255]));
        assert_eq!(d.state().layers.len(), 2);
        d.undo();
        assert_eq!(d.merged(), &before);

        d.paste_floating("Paste", &copy, [35, 20]);
        assert!(d.is_floating());
        assert_eq!(d.merged().get(35, 20), Some([5, 6, 9, 255]));
        assert_eq!(d.selection().unwrap().bounds(), Rect::new(35, 20, 40, 26));
        d.select_none();
        assert!(!d.is_floating() && d.state().layers.len() == 1);
        assert_eq!(d.image().get(35, 20), Some([5, 6, 9, 255]));
        assert_eq!(d.image().get(34, 20), before.get(34, 20));
    }

    #[test]
    fn pasting_into_the_selection_fills_exactly_that() {
        let mut d = doc();
        d.paste_into("Paste", &Image::new(3, 3, [200, 0, 0, 255]));
        let count = d.image().pixels().iter().filter(|p| **p == [200, 0, 0, 255]).count();
        assert_eq!(count, 60);
    }

    #[test]
    fn a_floating_selection_moves_without_losing_pixels() {
        let mut d = doc();
        let before = d.image().clone();
        d.float_selection();
        assert_eq!(d.merged(), &before);
        assert_eq!(d.state().layers[0].image.get(5, 6).unwrap()[3], 0);
        // Partly out of the canvas and back again.
        let start = d.state().clone();
        d.move_float([-5, 6]);
        assert_eq!(d.merged().get(0, 6), Some([10, 6, 9, 255]));
        d.move_float([5, 6]);
        d.commit("Move Selection", start, true);
        d.select_none();
        assert_eq!(d.image(), &before);
        while d.undo_label().is_some() {
            d.undo();
        }
        assert_eq!(d.image(), &before);
    }

    #[test]
    fn the_paste_position_stays_on_the_canvas() {
        let d = doc();
        let img = Image::new(10, 10, [0; 4]);
        assert_eq!(d.paste_position(&img, [20.0, 15.0]), [15, 10]);
        assert_eq!(d.paste_position(&img, [0.0, 99.0]), [0, 20]);
        assert_eq!(d.paste_position(&Image::new(60, 10, [0; 4]), [0.0, 0.0]), [-10, 0]);
    }
}
