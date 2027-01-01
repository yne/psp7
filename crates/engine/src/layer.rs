//! Layers and how they are combined.

use std::sync::Arc;

use rayon::prelude::*;

use crate::color::{luminance, with_luminance, with_saturation};
use crate::effects::Effect;
use crate::raster::{Image, Rect, Rgba, lerp, mul255, over};
use crate::selection::Mask;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blend {
    Normal,
    Darken,
    Lighten,
    Hue,
    Saturation,
    Color,
    Luminance,
    Multiply,
    Screen,
    Dissolve,
    Overlay,
    HardLight,
    SoftLight,
    Difference,
    Dodge,
    Burn,
    Exclusion,
}

impl Blend {
    pub const ALL: [Blend; 17] = [
        Blend::Normal,
        Blend::Darken,
        Blend::Lighten,
        Blend::Hue,
        Blend::Saturation,
        Blend::Color,
        Blend::Luminance,
        Blend::Multiply,
        Blend::Screen,
        Blend::Dissolve,
        Blend::Overlay,
        Blend::HardLight,
        Blend::SoftLight,
        Blend::Difference,
        Blend::Dodge,
        Blend::Burn,
        Blend::Exclusion,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Blend::Normal => "Normal",
            Blend::Darken => "Darken",
            Blend::Lighten => "Lighten",
            Blend::Hue => "Hue",
            Blend::Saturation => "Saturation",
            Blend::Color => "Color",
            Blend::Luminance => "Luminance",
            Blend::Multiply => "Multiply",
            Blend::Screen => "Screen",
            Blend::Dissolve => "Dissolve",
            Blend::Overlay => "Overlay",
            Blend::HardLight => "Hard Light",
            Blend::SoftLight => "Soft Light",
            Blend::Difference => "Difference",
            Blend::Dodge => "Dodge",
            Blend::Burn => "Burn",
            Blend::Exclusion => "Exclusion",
        }
    }

    /// The colour of `top` on an opaque `bottom`, in 0..=1.
    fn mix(self, bottom: [f32; 3], top: [f32; 3]) -> [f32; 3] {
        let each = |f: fn(f32, f32) -> f32| std::array::from_fn(|c| f(bottom[c], top[c]));
        fn hard_light(b: f32, t: f32) -> f32 {
            if t < 0.5 { 2.0 * b * t } else { 1.0 - 2.0 * (1.0 - b) * (1.0 - t) }
        }
        match self {
            Blend::Normal | Blend::Dissolve => top,
            Blend::Darken => each(f32::min),
            Blend::Lighten => each(f32::max),
            Blend::Multiply => each(|b, t| b * t),
            Blend::Screen => each(|b, t| b + t - b * t),
            Blend::Overlay => each(|b, t| hard_light(t, b)),
            Blend::HardLight => each(hard_light),
            Blend::SoftLight => each(|b, t| {
                if t < 0.5 {
                    b - (1.0 - 2.0 * t) * b * (1.0 - b)
                } else {
                    b + (2.0 * t - 1.0) * (b.sqrt() - b)
                }
            }),
            Blend::Difference => each(|b, t| (b - t).abs()),
            Blend::Exclusion => each(|b, t| b + t - 2.0 * b * t),
            Blend::Dodge => each(|b, t| match (b, t) {
                (0.0, _) => 0.0,
                (b, t) if t < 1.0 => (b / (1.0 - t)).min(1.0),
                _ => 1.0,
            }),
            Blend::Burn => each(|b, t| match (b, t) {
                (1.0, _) => 1.0,
                (b, t) if t > 0.0 => 1.0 - ((1.0 - b) / t).min(1.0),
                _ => 0.0,
            }),
            Blend::Hue => with_luminance(with_saturation(top, bottom), luminance(bottom)),
            Blend::Saturation => with_luminance(with_saturation(bottom, top), luminance(bottom)),
            Blend::Color => with_luminance(top, luminance(bottom)),
            Blend::Luminance => with_luminance(bottom, luminance(top)),
        }
    }

    /// Puts `top` onto `bottom`. The position is only used for dissolving.
    pub fn apply(self, bottom: Rgba, top: Rgba, opacity: u8, x: i32, y: i32) -> Rgba {
        if top[3] == 0 || opacity == 0 {
            return bottom;
        }
        match self {
            Blend::Normal => return over(bottom, top, opacity),
            Blend::Dissolve => {
                let amount = mul255(top[3], opacity);
                let visible = crate::effects::noise::hash(x, y, 77) % 255 < amount as u32;
                return if visible { [top[0], top[1], top[2], 255] } else { bottom };
            }
            _ if bottom[3] == 0 => return over(bottom, top, opacity),
            _ => {}
        }
        let unit = |p: Rgba| [p[0], p[1], p[2]].map(|v| v as f32 / 255.0);
        let mixed = self.mix(unit(bottom), unit(top));
        // Where the bottom is transparent, there is nothing to mix with.
        let share = bottom[3] as f32 / 255.0;
        let color: [u8; 3] = std::array::from_fn(|c| {
            let v = mixed[c].clamp(0.0, 1.0) * share + top[c] as f32 / 255.0 * (1.0 - share);
            (v * 255.0 + 0.5) as u8
        });
        over(bottom, [color[0], color[1], color[2], top[3]], opacity)
    }
}

/// The pixels of a floating selection, including parts outside of the canvas.
#[derive(Debug, PartialEq, Eq)]
pub struct Float {
    image: Image,
    /// How much of each pixel is selected.
    mask: Vec<u8>,
}

impl Float {
    pub fn new(image: Image) -> Float {
        let mask = image.pixels().iter().map(|p| p[3]).collect();
        Float { image, mask }
    }

    /// Takes the selected part of a layer.
    pub fn lift(image: &Image, mask: &Mask) -> (Float, [i32; 2]) {
        let b = mask.bounds();
        let amounts = (b.y0..b.y1).flat_map(|y| (b.x0..b.x1).map(move |x| mask.get(x, y)));
        (Float { image: image.crop(b), mask: amounts.collect() }, [b.x0, b.y0])
    }

    /// The part that is on the canvas, and the rows of both.
    fn visible(&self, width: u32, height: u32, at: [i32; 2]) -> Rect {
        let b = self.image.bounds();
        Rect::new(at[0], at[1], at[0] + b.x1, at[1] + b.y1).intersect(Rect::new(
            0,
            0,
            width as i32,
            height as i32,
        ))
    }

    pub fn render(&self, width: u32, height: u32, at: [i32; 2]) -> Image {
        let mut out = Image::new(width, height, [0; 4]);
        let r = self.visible(width, height, at);
        if !r.is_empty() {
            for y in r.y0..r.y1 {
                out.span_mut(y, r.x0, r.x1).copy_from_slice(self.image.span(
                    y - at[1],
                    r.x0 - at[0],
                    r.x1 - at[0],
                ));
            }
        }
        out
    }

    pub fn mask(&self, width: u32, height: u32, at: [i32; 2]) -> Option<Mask> {
        let mut data = vec![0; width as usize * height as usize];
        let r = self.visible(width, height, at);
        for y in r.y0..r.y1 {
            for x in r.x0..r.x1 {
                let from = (y - at[1]) as usize * self.image.width() as usize;
                data[y as usize * width as usize + x as usize] =
                    self.mask[from + (x - at[0]) as usize];
            }
        }
        Mask::from_data(width, height, data)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// The bottom layer of an image without transparency.
    Background,
    Raster,
    /// Holds objects instead of pixels. There are no tools for those yet.
    Vector,
    /// Changes everything below, as far as its own pixels are opaque. Those are
    /// always white.
    Adjustment(Effect),
    /// Selected pixels that are being moved.
    Floating {
        float: Arc<Float>,
        at: [i32; 2],
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub name: String,
    pub kind: Kind,
    pub image: Arc<Image>,
    pub visible: bool,
    /// In percent.
    pub opacity: u32,
    pub blend: Blend,
    /// Whether transparency is protected.
    pub locked: bool,
    /// Layers with the same number belong together, 0 stands for none.
    pub group: u32,
}

impl Layer {
    pub fn new(name: String, kind: Kind, image: Arc<Image>) -> Layer {
        Layer {
            name,
            kind,
            image,
            visible: true,
            opacity: 100,
            blend: Blend::Normal,
            locked: false,
            group: 0,
        }
    }

    /// A floating selection on a canvas of the given size.
    pub(crate) fn floating(float: Arc<Float>, at: [i32; 2], width: u32, height: u32) -> Layer {
        let image = Arc::new(float.render(width, height, at));
        Layer::new("Floating Selection".into(), Kind::Floating { float, at }, image)
    }

    /// Looks exactly like its pixels.
    pub(crate) fn is_plain(&self) -> bool {
        self.visible
            && self.opacity == 100
            && matches!(self.blend, Blend::Normal)
            && !matches!(self.kind, Kind::Adjustment(_))
    }

    /// Whether it can be painted on, or changed by effects.
    pub fn has_pixels(&self) -> bool {
        self.kind != Kind::Vector
    }
}

/// Decides what a layer really stores when `new` is put in place of `old`.
pub(crate) fn settle(kind: &Kind, locked: bool, paper: [u8; 3], old: Rgba, new: Rgba) -> Rgba {
    if *kind == Kind::Background {
        return if new[3] == 255 {
            new
        } else {
            over([paper[0], paper[1], paper[2], 255], new, 255)
        };
    }
    if let Kind::Adjustment(_) = kind {
        // Black stands for no effect, and white for the full one.
        return [255, 255, 255, mul255(new[3], crate::palette::grey_value(new))];
    }
    if locked {
        return if old[3] == 0 || new[3] == 0 { old } else { [new[0], new[1], new[2], old[3]] };
    }
    new
}

/// Combines layers from bottom to top into `area` of `out`.
pub fn composite(layers: &[Layer], out: &mut Image, area: Rect) {
    let layers: Vec<_> = layers
        .iter()
        .filter(|l| l.visible && l.opacity > 0)
        .map(|l| {
            let adjust = match &l.kind {
                Kind::Adjustment(effect) => effect.point(),
                _ => None,
            };
            (l, (l.opacity * 255 / 100) as u8, adjust)
        })
        .collect();
    let width = out.width() as usize;
    let rows = area.y0 as usize * width..area.y1 as usize * width;
    out.pixels_mut()[rows].par_chunks_exact_mut(width).zip(area.y0..area.y1).for_each(
        |(row, y)| {
            let row = &mut row[area.x0 as usize..area.x1 as usize];
            row.fill([0; 4]);
            for (layer, opacity, adjust) in &layers {
                let from = layer.image.span(y, area.x0, area.x1);
                for ((px, &top), x) in row.iter_mut().zip(from).zip(area.x0..) {
                    *px = match (&layer.kind, adjust) {
                        (Kind::Adjustment(_), None) => *px,
                        (_, None) => layer.blend.apply(*px, top, *opacity, x, y),
                        (_, Some(f)) if px[3] > 0 => lerp(*px, f(*px), mul255(top[3], *opacity)),
                        _ => *px,
                    };
                }
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blend_modes_have_their_neutral_colours() {
        let bottom = [30, 140, 220, 255];
        for (mode, neutral) in [
            (Blend::Darken, 255),
            (Blend::Lighten, 0),
            (Blend::Multiply, 255),
            (Blend::Screen, 0),
            (Blend::Difference, 0),
            (Blend::Exclusion, 0),
            (Blend::Dodge, 0),
            (Blend::Burn, 255),
        ] {
            let top = [neutral, neutral, neutral, 255];
            assert_eq!(mode.apply(bottom, top, 255, 0, 0), bottom, "{mode:?}");
        }
        assert_eq!(Blend::Multiply.apply([255; 4], bottom, 255, 0, 0), bottom);
        let grey = Blend::Saturation.apply(bottom, [90, 90, 90, 255], 255, 0, 0);
        assert!(grey[0] == grey[1] && grey[1] == grey[2]);
    }

    #[test]
    fn every_mode_respects_transparency() {
        for mode in Blend::ALL {
            let (bottom, top) = ([10, 200, 90, 255], [200, 30, 60, 0]);
            assert_eq!(mode.apply(bottom, top, 255, 3, 4), bottom);
            assert_eq!(mode.apply(bottom, [200, 30, 60, 255], 0, 3, 4), bottom);
            let alone = mode.apply([0; 4], [200, 30, 60, 255], 255, 3, 4);
            assert_eq!(alone, [200, 30, 60, 255], "{mode:?}");
        }
    }
}
