//! Everything in the Effects and Colors menus.
//!
//! Each effect is described by a [`Filter`]: its name, its settings and the
//! function that computes it. Menus, dialogs, previews and tests are derived from
//! that, so a new effect only has to be added to [`EFFECTS`] or [`COLORS`].

mod adjust;
mod art;
mod blur;
mod edge;
mod light;
pub(crate) mod noise;
mod photo;
mod solid;
mod texture;
mod warp;

use rayon::prelude::*;

use crate::color::{self, Rgb};
use crate::geometry::{Outside, harden, sample, soften};
use crate::raster::{Image, Rect, Rgba, lerp, mul255, over};
use crate::selection::Mask;

pub(crate) use blur::blur_mask;
pub use blur::{MAX_APERTURE, MAX_RADIUS};

pub use adjust::*;
pub use art::*;
pub use blur::*;
pub use edge::*;
pub use light::*;
pub use photo::*;
pub use solid::*;
pub use texture::*;
pub use warp::*;

/// How a setting is chosen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Control {
    Range {
        min: f32,
        max: f32,
        decimals: usize,
        log: bool,
        odd: bool,
        unit: &'static str,
    },
    /// In degrees, clockwise from the top.
    Angle,
    Toggle,
    Choice(&'static [&'static str]),
    /// Stored as 0xRRGGBB.
    Color,
}

/// One setting of an effect.
#[derive(Clone, Copy, Debug)]
pub struct Param {
    pub name: &'static str,
    /// Settings may be spread over several pages.
    pub page: &'static str,
    pub control: Control,
    pub default: f32,
}

/// Defaults that stand for the current colours.
const FOREGROUND: f32 = -1.0;
const BACKGROUND: f32 = -2.0;

const fn real(name: &'static str, min: f32, max: f32, default: f32, decimals: usize) -> Param {
    let control = Control::Range { min, max, decimals, log: false, odd: false, unit: "" };
    Param { name, page: "", control, default }
}
const fn int(name: &'static str, min: i32, max: i32, default: i32) -> Param {
    real(name, min as f32, max as f32, default as f32, 0)
}
const fn percent(name: &'static str, min: i32, max: i32, default: i32) -> Param {
    int(name, min, max, default).unit(" %")
}
const fn angle(name: &'static str, default: f32) -> Param {
    Param { name, page: "", control: Control::Angle, default }
}
const fn toggle(name: &'static str, on: bool) -> Param {
    Param { name, page: "", control: Control::Toggle, default: on as i32 as f32 }
}
const fn choice(name: &'static str, all: &'static [&'static str], default: usize) -> Param {
    Param { name, page: "", control: Control::Choice(all), default: default as f32 }
}
/// `default` is 0xRRGGBB, [`FOREGROUND`] or [`BACKGROUND`].
const fn tint(name: &'static str, default: f32) -> Param {
    Param { name, page: "", control: Control::Color, default }
}
const WHITE: f32 = 0xFFFFFF as f32;
const BLACK: f32 = 0.0;

impl Param {
    const fn unit(mut self, text: &'static str) -> Param {
        if let Control::Range { unit, .. } = &mut self.control {
            *unit = text;
        }
        self
    }
    /// For settings where small differences matter most near zero.
    const fn log(mut self) -> Param {
        if let Control::Range { log, .. } = &mut self.control {
            *log = true;
        }
        self
    }
    const fn odd(mut self) -> Param {
        if let Control::Range { odd, .. } = &mut self.control {
            *odd = true;
        }
        self
    }
    const fn on(mut self, page: &'static str) -> Param {
        self.page = page;
        self
    }
}

/// The values of all settings, in order.
pub struct V<'a>(&'a [f32]);

impl V<'_> {
    fn f(&self, i: usize) -> f32 {
        self.0[i]
    }
    fn i(&self, i: usize) -> i32 {
        self.0[i].round() as i32
    }
    /// A percentage as a fraction.
    fn part(&self, i: usize) -> f32 {
        self.0[i] / 100.0
    }
    fn on(&self, i: usize) -> bool {
        self.0[i] != 0.0
    }
    fn color(&self, i: usize) -> Rgb {
        unpack(self.0[i]).map(|v| v as f32 / 255.0)
    }
}

pub fn unpack(v: f32) -> [u8; 3] {
    let v = v.max(0.0) as u32;
    [(v >> 16) as u8, (v >> 8) as u8, v as u8]
}
pub fn pack([r, g, b]: [u8; 3]) -> f32 {
    (r as u32 * 65536 + g as u32 * 256 + b as u32) as f32
}

/// Changes a colour without looking at others.
pub type PointFn = Box<dyn Fn(Rgba) -> Rgba + Send + Sync>;
/// Computes the pixel at a position.
type PixelFn<'a> = Box<dyn Fn(i32, i32) -> Rgba + Send + Sync + 'a>;

/// How an effect is computed.
enum Run {
    /// Each pixel for itself. These can also be adjustment layers.
    Point(fn(&V) -> PointFn),
    /// Any pixel can depend on the whole image, which is examined first.
    Map(for<'a> fn(&'a Scene<'a>, &V) -> PixelFn<'a>),
    /// Pixels depend on others up to a distance, and are computed in pieces.
    Area(fn(&V) -> i32, fn(&Scene, &V) -> Image),
    /// Like `Area`, but reaching out of the selection by that distance.
    Around(fn(&V) -> i32, fn(&Scene, &V) -> Image),
}

pub struct Filter {
    pub name: &'static str,
    pub params: &'static [Param],
    run: Run,
    /// Applied without asking for the settings.
    pub direct: bool,
}

/// There is only one of each.
impl PartialEq for Filter {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl std::fmt::Debug for Filter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name)
    }
}

impl Filter {
    const fn new(name: &'static str, params: &'static [Param], run: Run) -> Filter {
        Filter { name, params, run, direct: params.is_empty() }
    }
    const fn direct(mut self) -> Filter {
        self.direct = true;
        self
    }
    /// Whether it can be an adjustment layer.
    pub fn is_point(&self) -> bool {
        matches!(self.run, Run::Point(_))
    }
}

/// A filter together with its settings.
#[derive(Clone, PartialEq)]
pub struct Effect {
    pub filter: &'static Filter,
    pub values: Vec<f32>,
}

impl std::fmt::Debug for Effect {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {:?}", self.filter.name, self.values)
    }
}

impl Effect {
    /// The default settings. Some follow the current colours.
    pub fn new(filter: &'static Filter, foreground: [u8; 3], background: [u8; 3]) -> Effect {
        let value = |p: &Param| match p.default {
            FOREGROUND if p.control == Control::Color => pack(foreground),
            BACKGROUND if p.control == Control::Color => pack(background),
            v => v,
        };
        Effect { filter, values: filter.params.iter().map(value).collect() }
    }

    /// The default settings, except for the first ones.
    pub fn with(filter: &'static Filter, values: &[f32]) -> Effect {
        let mut effect = Effect::new(filter, [0; 3], [255; 3]);
        effect.values[..values.len()].copy_from_slice(values);
        effect
    }

    pub fn name(&self) -> &'static str {
        self.filter.name
    }

    /// The function for one pixel, if the effect is that simple.
    pub fn point(&self) -> Option<PointFn> {
        match self.filter.run {
            Run::Point(f) => Some(f(&V(&self.values))),
            _ => None,
        }
    }
}

/// What an effect is applied to.
#[derive(Clone, Copy)]
pub struct Source<'a> {
    pub image: &'a Image,
    pub mask: Option<&'a Mask>,
    /// Appears where the image is moved away.
    pub paper: Rgba,
}

impl<'a> Source<'a> {
    pub fn new(image: &'a Image, mask: Option<&'a Mask>) -> Self {
        Self { image, mask, paper: [0; 4] }
    }

    /// The part of the image that the effect can change.
    pub fn region(&self, effect: &Effect) -> Rect {
        let bounds = self.image.bounds();
        let area = self.mask.map_or(bounds, |m| m.bounds());
        match effect.filter.run {
            Run::Around(reach, _) => area.expand(reach(&V(&effect.values))).intersect(bounds),
            _ => area,
        }
    }
}

/// The view of an image that filters work with. Positions are those of the whole
/// image, even if only a part of it is present.
pub struct Scene<'a> {
    image: &'a Image,
    /// Position of the first pixel of `image`.
    origin: [i32; 2],
    mask: Option<&'a Mask>,
    /// The selected rectangle, or everything.
    area: Rect,
    paper: Rgba,
}

impl Scene<'_> {
    fn rect(&self) -> Rect {
        let b = self.image.bounds();
        let [x, y] = self.origin;
        Rect::new(x, y, x + b.x1, y + b.y1)
    }
    /// Repeats the last pixels beyond the edges.
    fn get(&self, x: i32, y: i32) -> Rgba {
        let (w, h) = (self.image.width() as i32, self.image.height() as i32);
        let x = (x - self.origin[0]).clamp(0, w - 1);
        let y = (y - self.origin[1]).clamp(0, h - 1);
        self.image.pixels()[y as usize * w as usize + x as usize]
    }
    fn unit(&self, x: i32, y: i32) -> Rgb {
        color::unit(self.get(x, y))
    }
    fn sample(&self, x: f32, y: f32) -> Rgba {
        let [ox, oy] = self.origin;
        let (x, y) = (x - ox as f32, y - oy as f32);
        sample(self.image, self.image.bounds(), x, y, Outside::Repeat)
    }
    fn width(&self) -> usize {
        self.image.width() as usize
    }
    /// Computes all pixels. Used by effects that already run in parallel pieces.
    fn each(&self, mut f: impl FnMut(i32, i32) -> Rgba) -> Image {
        let r = self.rect();
        let mut pixels = Vec::with_capacity(self.image.pixels().len());
        for y in r.y0..r.y1 {
            pixels.extend((r.x0..r.x1).map(|x| f(x, y)));
        }
        Image::from_pixels(self.image.width(), self.image.height(), pixels)
    }
    fn index(&self, x: i32, y: i32) -> usize {
        (y - self.origin[1]) as usize * self.width() + (x - self.origin[0]) as usize
    }
    fn plane(&self, f: impl Fn(Rgba) -> f32) -> Plane {
        let data = self.image.pixels().iter().map(|p| f(*p)).collect();
        Plane { data, width: self.width() }
    }
    /// Brightness in 0..=1.
    fn luma(&self) -> Plane {
        self.plane(|p| color::luminance(color::unit(p)))
    }
    /// How much of each pixel belongs to the object that an effect shapes: the
    /// selection, or else whatever is visible.
    fn object(&self) -> Plane {
        let r = self.rect();
        let mut data = Vec::with_capacity(self.image.pixels().len());
        for y in r.y0..r.y1 {
            for (x, p) in (r.x0..r.x1).zip(self.image.span(y - r.y0, 0, r.width())) {
                data.push(self.mask.map_or(p[3], |m| m.get(x, y)) as f32 / 255.0);
            }
        }
        Plane { data, width: self.width() }
    }
}

/// One value per pixel.
struct Plane {
    data: Vec<f32>,
    width: usize,
}

impl Plane {
    fn blurred(&self, radius: f32) -> Plane {
        Plane { data: blur::blur_plane(&self.data, self.width, radius), width: self.width }
    }
    /// Repeats the last values beyond the edges.
    fn at(&self, x: i32, y: i32) -> f32 {
        let h = (self.data.len() / self.width) as i32;
        let (x, y) = (x.clamp(0, self.width as i32 - 1), y.clamp(0, h - 1));
        self.data[y as usize * self.width + x as usize]
    }
    /// The change per pixel along both axes.
    fn slope(&self, x: i32, y: i32) -> [f32; 2] {
        [
            (self.at(x + 1, y) - self.at(x - 1, y)) / 2.0,
            (self.at(x, y + 1) - self.at(x, y - 1)) / 2.0,
        ]
    }
}

/// Computes the effect for `region`, which must lie inside of
/// [`Source::region`]. Partially selected pixels are mixed with the original.
pub fn render(source: &Source, region: Rect, effect: &Effect) -> Vec<Rgba> {
    let Source { image, mask, paper } = *source;
    if region.is_empty() {
        return Vec::new();
    }
    let v = V(&effect.values);
    let width = region.width() as usize;
    let mut out = vec![[0u8; 4]; width * region.height() as usize];
    let area = mask.map_or(image.bounds(), |m| m.bounds());
    let blend = |row: &mut [Rgba], y: i32| {
        let Some(mask) = mask else { return };
        let before = image.span(y, region.x0, region.x1);
        for ((px, old), x) in row.iter_mut().zip(before).zip(region.x0..) {
            *px = lerp(*old, *px, mask.get(x, y));
        }
    };
    match effect.filter.run {
        Run::Point(prepare) => {
            let f = prepare(&v);
            out.par_chunks_mut(width).zip(region.y0..region.y1).for_each(|(row, y)| {
                for (px, old) in row.iter_mut().zip(image.span(y, region.x0, region.x1)) {
                    *px = f(*old);
                }
                blend(row, y);
            });
        }
        Run::Map(prepare) => {
            let scene = Scene { image, origin: [0, 0], mask, area, paper };
            let f = prepare(&scene, &v);
            out.par_chunks_mut(width).zip(region.y0..region.y1).for_each(|(row, y)| {
                for (px, x) in row.iter_mut().zip(region.x0..) {
                    *px = f(x, y);
                }
                blend(row, y);
            });
        }
        Run::Area(reach, run) | Run::Around(reach, run) => {
            let reach = reach(&v);
            let band = (reach * 2).max(128);
            let around = matches!(effect.filter.run, Run::Around(..));
            out.par_chunks_mut(width * band as usize).enumerate().for_each(|(i, out)| {
                let y0 = region.y0 + i as i32 * band;
                let y1 = (y0 + band).min(region.y1);
                let part = Rect::new(region.x0, y0, region.x1, y1);
                let part = part.expand(reach).intersect(image.bounds());
                let origin = [part.x0, part.y0];
                let result =
                    run(&Scene { image: &image.crop(part), origin, mask, area, paper }, &v);
                for (row, y) in out.chunks_exact_mut(width).zip(y0..y1) {
                    let x0 = region.x0 - part.x0;
                    row.copy_from_slice(result.span(y - part.y0, x0, x0 + width as i32));
                    if !around {
                        blend(row, y);
                    }
                }
            });
        }
    }
    out
}

/// Applies the effect to the selection, or everything. Returns the touched area
/// and its new pixels.
pub fn apply(source: &Source, effect: &Effect) -> (Rect, Vec<Rgba>) {
    let region = source.region(effect);
    (region, render(source, region, effect))
}

/// Mixes the original with the result of an effect.
fn mix(p: Rgba, c: Rgb, amount: f32) -> Rgba {
    let old = color::unit(p);
    color::with(p, std::array::from_fn(|i| old[i] + (c[i] - old[i]) * amount))
}

/// Light that falls on a surface.
struct Light {
    color: Rgb,
    /// Where it comes from: x, y and height.
    from: [f32; 3],
    intensity: f32,
    /// Brightness that is added everywhere.
    ambience: f32,
    /// How strongly the surface reflects, 0..=1.
    shine: f32,
}

impl Light {
    /// Angles in degrees. The first one is clockwise from the top.
    fn new(color: Rgb, angle: f32, elevation: f32) -> Light {
        let ((sin, cos), (up, flat)) =
            (angle.to_radians().sin_cos(), elevation.to_radians().sin_cos());
        let from = [sin * flat, -cos * flat, up];
        Light { color, from, intensity: 1.0, ambience: 0.0, shine: 0.0 }
    }

    /// The look of a surface with the given slope. Flat ones keep their colour.
    fn shade(&self, p: Rgba, slope: [f32; 2]) -> Rgba {
        let length = (slope[0] * slope[0] + slope[1] * slope[1] + 1.0).sqrt();
        let normal = [-slope[0] / length, -slope[1] / length, 1.0 / length];
        let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let lit = dot(normal, self.from) - self.from[2];
        // Halfway between the light and the viewer, who is straight above.
        let half = [self.from[0], self.from[1], self.from[2] + 1.0];
        let size = dot(half, half).sqrt();
        let glance = (dot(normal, half) / size).max(0.0).powi(24);
        let flat = (half[2] / size).powi(24);
        let shine = self.shine * (glance - flat).max(0.0);
        let old = color::unit(p);
        color::with(
            p,
            std::array::from_fn(|c| {
                let base = old[c] * (1.0 + self.ambience);
                let light = lit * self.intensity * 2.0;
                let tinted = if light > 0.0 {
                    base + light * self.color[c] * (0.35 + 0.65 * old[c])
                } else {
                    base * (1.0 + light).max(0.0)
                };
                tinted + shine * self.color[c]
            }),
        )
    }
}

/// Entries of a menu.
pub enum Item {
    Filter(&'static Filter),
    Menu(&'static str, &'static [Item]),
}
use Item::{Filter as F, Menu};

pub static EFFECTS: &[Item] = &[
    Menu(
        "Blur",
        &[
            F(&AVERAGE),
            F(&BLUR_FILTER),
            F(&BLUR_MORE),
            F(&GAUSSIAN_BLUR),
            F(&MOTION_BLUR),
            F(&SOFTEN_FILTER),
            F(&SOFTEN_MORE),
        ],
    ),
    Menu("Sharpen", &[F(&SHARPEN_FILTER), F(&SHARPEN_MORE_FILTER), F(&UNSHARP_MASK)]),
    Menu(
        "Edge",
        &[
            F(&DILATE),
            F(&ENHANCE),
            F(&ENHANCE_MORE),
            F(&ERODE),
            F(&FIND_ALL),
            F(&FIND_HORIZONTAL),
            F(&FIND_VERTICAL),
            F(&TRACE_CONTOUR),
        ],
    ),
    Menu(
        "Noise",
        &[
            F(&ADD_NOISE),
            F(&DESPECKLE),
            F(&EDGE_PRESERVING_SMOOTH),
            F(&MEDIAN_FILTER),
            F(&SALT_AND_PEPPER),
            F(&TEXTURE_PRESERVING_SMOOTH),
        ],
    ),
    Menu(
        "Enhance Photo",
        &[
            F(&AUTO_COLOR_BALANCE),
            F(&AUTO_CONTRAST),
            F(&AUTO_SATURATION),
            F(&DEINTERLACE),
            F(&JPEG_ARTIFACT_REMOVAL),
            F(&MOIRE_REMOVAL),
            F(&SCRATCH_REMOVAL),
            F(&CLARIFY),
            F(&FADE_CORRECTION),
            F(&MANUAL_COLOR_CORRECTION),
            F(&RED_EYE_REMOVAL),
        ],
    ),
    Menu(
        "3D Effects",
        &[F(&BUTTONIZE), F(&CHISEL), F(&CUTOUT), F(&DROP_SHADOW), F(&INNER_BEVEL), F(&OUTER_BEVEL)],
    ),
    Menu(
        "Artistic Effects",
        &[
            F(&AGED_NEWSPAPER),
            F(&BLACK_PENCIL),
            F(&BRUSH_STROKES),
            F(&CHARCOAL),
            F(&CHROME),
            F(&COLORED_CHALK),
            F(&COLORED_EDGES),
            F(&COLORED_FOIL),
            F(&COLORED_PENCIL),
            F(&CONTOURS),
            F(&ENAMEL),
            F(&GLOWING_EDGES),
            F(&HOT_WAX_COATING),
            F(&NEON_GLOW),
            F(&PENCIL),
            F(&SEPIA),
            F(&TOPOGRAPHY),
        ],
    ),
    Menu(
        "Geometric Effects",
        &[
            F(&CIRCLE),
            F(&CURLY_QS),
            F(&CYLINDER_HORIZONTAL),
            F(&CYLINDER_VERTICAL),
            F(&PAGE_CURL),
            F(&PENTAGON),
            F(&PERSPECTIVE_HORIZONTAL),
            F(&PERSPECTIVE_VERTICAL),
            F(&PINCH),
            F(&PIXELATE),
            F(&PUNCH),
            F(&RIPPLE),
            F(&SKEW),
            F(&SPIKY_HALO),
            F(&TWIRL),
            F(&WARP),
            F(&WAVE),
            F(&WIND),
        ],
    ),
    Menu("Illumination Effects", &[F(&SUNBURST), F(&LIGHTS)]),
    Menu("Reflection Effects", &[F(&FEEDBACK), F(&KALEIDOSCOPE), F(&PATTERN), F(&ROTATING_MIRROR)]),
    Menu(
        "Texture Effects",
        &[
            F(&BLINDS),
            F(&EMBOSS),
            F(&FINE_LEATHER),
            F(&FUR),
            F(&MOSAIC_ANTIQUE),
            F(&MOSAIC_GLASS),
            F(&POLISHED_STONE),
            F(&ROUGH_LEATHER),
            F(&SANDSTONE),
            F(&SCULPTURE),
            F(&SOFT_PLASTIC),
            F(&STRAW_WALL),
            F(&TEXTURE),
            F(&TILES),
            F(&WEAVE),
        ],
    ),
    F(&USER_DEFINED),
];

/// The part of the Colors menu that changes pixels in a simple way.
pub static COLORS: &[Item] = &[
    Menu(
        "Adjust",
        &[
            F(&BRIGHTNESS_CONTRAST),
            F(&CHANNEL_MIXER),
            F(&COLOR_BALANCE),
            F(&CURVES),
            F(&GAMMA_CORRECTION),
            F(&HIGHLIGHT_MIDTONE_SHADOW),
            F(&HUE_SATURATION_LIGHTNESS),
            F(&HUE_MAP),
            F(&LEVELS),
            F(&RED_GREEN_BLUE),
            F(&THRESHOLD),
        ],
    ),
    F(&COLORIZE),
    F(&GREY_SCALE),
    Menu("Histogram Functions", &[F(&EQUALIZE), F(&HISTOGRAM_ADJUSTMENT), F(&STRETCH)]),
    F(&NEGATIVE_IMAGE),
    F(&POSTERIZE),
    F(&SOLARIZE),
];

/// What New Adjustment Layer offers.
pub static ADJUSTMENTS: [&Filter; 9] = [
    &BRIGHTNESS_CONTRAST,
    &CHANNEL_MIXER,
    &COLOR_BALANCE,
    &CURVES,
    &HUE_SATURATION_LIGHTNESS,
    &NEGATIVE_IMAGE,
    &LEVELS,
    &POSTERIZE,
    &THRESHOLD,
];

/// All filters of a menu, including its submenus.
pub fn filters(items: &'static [Item]) -> Vec<&'static Filter> {
    let each = |item: &'static Item| match item {
        Item::Filter(f) => vec![*f],
        Item::Menu(_, items) => filters(items),
    };
    items.iter().flat_map(each).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::selection::Shape;

    fn noise(w: u32, h: u32) -> Image {
        let mut s = 0x1234_5678u32;
        let pixels = (0..w * h)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                s.to_le_bytes()
            })
            .collect();
        Image::from_pixels(w, h, pixels)
    }

    /// The same as `apply` for one part of the image.
    fn part(image: &Image, region: Rect, effect: &Effect) -> Vec<Rgba> {
        render(&Source::new(image, None), region, effect)
    }

    /// Every filter with its default settings, and some others.
    fn all() -> Vec<Effect> {
        let mut all: Vec<Effect> = [filters(EFFECTS), filters(COLORS)]
            .concat()
            .into_iter()
            .map(|f| Effect::new(f, [200, 30, 60], [20, 90, 250]))
            .collect();
        assert!(all.len() > 110, "{}", all.len());
        all.push(Effect::with(&GAUSSIAN_BLUR, &[25.0]));
        all.push(Effect::with(&MEDIAN_FILTER, &[31.0]));
        all
    }

    #[test]
    fn settings_are_within_their_limits() {
        for e in all() {
            for (p, v) in e.filter.params.iter().zip(&e.values) {
                let ok = match p.control {
                    Control::Range { min, max, .. } => (min..=max).contains(v),
                    Control::Angle => (0.0..360.0).contains(v),
                    Control::Toggle => *v == 0.0 || *v == 1.0,
                    Control::Choice(all) => (*v as usize) < all.len(),
                    Control::Color => (0.0..=pack([255; 3])).contains(v),
                };
                assert!(ok, "{e:?}: {}", p.name);
            }
        }
        let mut names: Vec<_> = all().iter().map(|e| e.name()).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), all().len() - 2);
    }

    #[test]
    fn extreme_settings_and_tiny_images_work() {
        let sizes = [(1, 1), (2, 1), (1, 7), (37, 23)];
        for e in all() {
            for pick in 0..2 {
                let mut e = e.clone();
                for (p, v) in e.filter.params.iter().zip(&mut e.values) {
                    *v = match p.control {
                        Control::Range { min, max, .. } => [min, max][pick],
                        Control::Angle => [0.0, 359.0][pick],
                        Control::Toggle => pick as f32,
                        Control::Choice(all) => [0.0, all.len() as f32 - 1.0][pick],
                        Control::Color => [0.0, pack([255; 3])][pick],
                    };
                }
                for (w, h) in sizes {
                    let img = noise(w, h);
                    let area = [w as f32 * 0.2, 0.0, w as f32, h as f32 * 0.8];
                    let mask = Mask::shape(w, h, Shape::Ellipse, area, true, 1.0);
                    for mask in [None, mask.as_ref()] {
                        apply(&Source::new(&img, mask), &e);
                    }
                }
            }
        }
    }

    #[test]
    fn flat_images_are_unchanged() {
        let img = Image::new(40, 30, [10, 200, 77, 255]);
        for filter in [
            &AVERAGE,
            &BLUR_FILTER,
            &BLUR_MORE,
            &GAUSSIAN_BLUR,
            &MOTION_BLUR,
            &SOFTEN_FILTER,
            &SOFTEN_MORE,
            &SHARPEN_FILTER,
            &SHARPEN_MORE_FILTER,
            &UNSHARP_MASK,
            &MEDIAN_FILTER,
            &DILATE,
            &ERODE,
            &DESPECKLE,
            &EDGE_PRESERVING_SMOOTH,
            &TWIRL,
            &WAVE,
            &PINCH,
            &BRIGHTNESS_CONTRAST,
            &CHANNEL_MIXER,
            &COLOR_BALANCE,
            &CURVES,
            &GAMMA_CORRECTION,
            &HUE_SATURATION_LIGHTNESS,
            &HUE_MAP,
            &LEVELS,
            &RED_GREEN_BLUE,
        ] {
            let out = part(&img, img.bounds(), &Effect::with(filter, &[]));
            for p in out {
                assert!(
                    (0..4).all(|c| p[c].abs_diff(img.pixels()[0][c]) <= 1),
                    "{} {p:?}",
                    filter.name
                );
            }
        }
    }

    #[test]
    fn previewed_region_matches_full_result() {
        let img = noise(200, 300);
        let region = Rect::new(60, 100, 100, 160);
        for e in all() {
            let full = Image::from_pixels(200, 300, part(&img, img.bounds(), &e));
            let piece = part(&img, region, &e);
            for (a, b) in full.crop(region).pixels().iter().zip(&piece) {
                for c in 0..4 {
                    // Different summation order may round differently.
                    assert!(a[c].abs_diff(b[c]) <= 1, "{e:?} {a:?} {b:?}");
                }
            }
        }
    }

    #[test]
    fn median_matches_sorting() {
        let mut img = noise(23, 17);
        img.pixels_mut().iter_mut().for_each(|p| p[3] = if p[3] < 60 { 0 } else { p[3] });
        for aperture in [3, 5, 9, 31] {
            let r = aperture / 2;
            let out = part(&img, img.bounds(), &Effect::with(&MEDIAN_FILTER, &[aperture as f32]));
            for (i, got) in out.iter().enumerate() {
                let (x, y) = (i as i32 % 23, i as i32 / 23);
                let near: Vec<Rgba> = (y - r..=y + r)
                    .flat_map(|yy| {
                        (x - r..=x + r).map(move |xx| (blur::mirror(xx, 23), blur::mirror(yy, 17)))
                    })
                    .map(|(x, y)| img.get(x, y).unwrap())
                    .collect();
                for c in 0..4 {
                    let mut v: Vec<u8> =
                        near.iter().filter(|p| c == 3 || p[3] > 0).map(|p| p[c]).collect();
                    v.sort();
                    let want = if v.is_empty() { img.pixels()[i][c] } else { v[v.len() / 2] };
                    assert_eq!(got[c], want, "aperture {aperture} at {x},{y} channel {c}");
                }
            }
        }
    }

    #[test]
    fn both_gaussian_kernels_have_the_right_width() {
        for radius in [0.8f32, 2.9, 3.0, 10.0, 40.0] {
            let sigma = radius * 0.958;
            let mut line = vec![[0.0f32]; 601];
            line[300] = [1.0];
            blur::Kernel::gaussian(radius).filter(&mut line, &mut Vec::new());
            let sum: f32 = line.iter().map(|v| v[0]).sum();
            let var: f32 =
                line.iter().enumerate().map(|(i, v)| v[0] * (i as f32 - 300.0).powi(2)).sum();
            assert!((sum - 1.0).abs() < 1e-3, "sigma {sigma}: sum {sum}");
            assert!((var.sqrt() / sigma - 1.0).abs() < 0.03, "sigma {sigma}: {}", var.sqrt());
        }
    }

    #[test]
    fn transparent_colour_does_not_bleed() {
        let mut img = Image::new(20, 1, [255, 0, 0, 0]);
        (10..20).for_each(|x| img.set(x, 0, [0, 0, 255, 255]));
        let out = part(&img, img.bounds(), &Effect::with(&GAUSSIAN_BLUR, &[2.0]));
        assert!(out.iter().all(|p| p[3] == 0 || (p[0] == 0 && p[2] == 255)), "{out:?}");
    }

    #[test]
    fn unsharp_clipping_protects_small_differences() {
        let mut img = Image::new(9, 9, [100, 100, 100, 255]);
        img.set(4, 4, [104, 104, 104, 255]);
        let e = |clipping| Effect::with(&UNSHARP_MASK, &[1.0, 300.0, clipping]);
        assert_eq!(part(&img, img.bounds(), &e(10.0)), img.pixels());
        assert_ne!(part(&img, img.bounds(), &e(0.0)), img.pixels());
    }

    #[test]
    fn only_the_selection_changes() {
        let img = noise(50, 50);
        let area = [10.0, 10.0, 30.0, 30.0];
        let mask = Mask::shape(50, 50, Shape::Ellipse, area, true, 0.0).unwrap();
        let (rect, out) =
            apply(&Source::new(&img, Some(&mask)), &Effect::with(&GAUSSIAN_BLUR, &[5.0]));
        assert_eq!(rect, mask.bounds());
        for (i, p) in out.iter().enumerate() {
            let (x, y) = (rect.x0 + i as i32 % rect.width(), rect.y0 + i as i32 / rect.width());
            if mask.get(x, y) == 0 {
                assert_eq!(Some(*p), img.get(x, y));
            }
        }
    }
}
