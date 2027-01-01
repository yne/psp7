//! Effects that make a selection or layer look three-dimensional.

use super::*;

pub static BUTTONIZE: Filter = Filter::new(
    "Buttonize",
    &[
        int("Height", 1, 256, 20).unit(" px"),
        int("Width", 1, 256, 20).unit(" px"),
        percent("Opacity", 0, 100, 75),
        choice("Edge", &["Solid", "Transparent"], 1),
        tint("Edge color", BACKGROUND),
    ],
    Run::Map(|s, v| {
        let (h, w, opacity) = (v.f(0), v.f(1), v.part(2));
        let (solid, color) = (v.i(3) == 0, v.color(4));
        let r = s.area;
        Box::new(move |x, y| {
            let p = s.get(x, y);
            // The side that is closest, relative to the size of the edges.
            let distances = [
                (y - r.y0) as f32 / h,
                (x - r.x0) as f32 / w,
                (r.x1 - 1 - x) as f32 / w,
                (r.y1 - 1 - y) as f32 / h,
            ];
            let side = (0..4).min_by(|a, b| distances[*a].total_cmp(&distances[*b])).unwrap();
            let depth = distances[side];
            if depth >= 1.0 {
                return p;
            }
            let light = [1.0, 0.75, 0.35, 0.15][side];
            if solid {
                let c = color.map(|c| c * (0.35 + 0.65 * light));
                return mix(p, c, opacity);
            }
            let target = if side < 2 { [1.0; 3] } else { [0.0; 3] };
            mix(p, target, opacity * (1.0 - depth) * if side % 3 == 0 { 1.0 } else { 0.7 })
        })
    }),
);

const OFFSET: Param = int("Vertical offset", -100, 100, 10).unit(" px");
const OFFSET_X: Param = int("Horizontal offset", -100, 100, 10).unit(" px");

/// The blurred shape of the object, moved by the offset.
fn shadow(s: &Scene, blur: f32) -> Plane {
    s.object().blurred(blur / 3.0)
}

pub static CUTOUT: Filter = Filter::new(
    "Cutout",
    &[
        OFFSET,
        OFFSET_X,
        percent("Opacity", 0, 100, 100),
        int("Blur", 0, 100, 10),
        tint("Shadow color", BLACK),
        toggle("Fill interior with color", false),
        tint("Interior color", WHITE),
    ],
    Run::Area(
        |v| v.i(0).abs().max(v.i(1).abs()) + v.i(3) + 4,
        |s, v| {
            let shape = shadow(s, v.f(3));
            let [ox, oy] = s.origin;
            s.each(|x, y| {
                let p = s.get(x, y);
                let p = if v.on(5) { color::with([0, 0, 0, 255], v.color(6)) } else { p };
                let (sx, sy) = (x - v.i(1) - ox, y - v.i(0) - oy);
                let b = s.image.bounds();
                let inside = sx >= 0 && sy >= 0 && sx < b.x1 && sy < b.y1;
                let hole = if inside { shape.at(sx, sy) } else { 0.0 };
                mix(p, v.color(4), (1.0 - hole) * v.part(2))
            })
        },
    ),
);

pub static DROP_SHADOW: Filter = Filter::new(
    "Drop Shadow",
    &[
        OFFSET,
        OFFSET_X,
        percent("Opacity", 0, 100, 80),
        int("Blur", 0, 100, 10),
        tint("Color", BLACK),
    ],
    Run::Around(
        |v| v.i(0).abs().max(v.i(1).abs()) + v.i(3) + 4,
        |s, v| {
            let object = s.object();
            let shape = shadow(s, v.f(3));
            let c = color::with([0, 0, 0, 255], v.color(4));
            let [ox, oy] = s.origin;
            let b = s.image.bounds();
            s.each(|x, y| {
                let p = s.get(x, y);
                let (sx, sy) = (x - v.i(1) - ox, y - v.i(0) - oy);
                let inside = sx >= 0 && sy >= 0 && sx < b.x1 && sy < b.y1;
                let dark = if inside { shape.at(sx, sy) * v.part(2) } else { 0.0 };
                let dark = (dark * 255.0) as u8;
                if s.mask.is_none() {
                    // Behind the visible pixels of a layer.
                    return over([c[0], c[1], c[2], dark], p, 255);
                }
                let own = (object.at(x - ox, y - oy) * 255.0) as u8;
                over(p, c, mul255(dark, 255 - own))
            })
        },
    ),
);

/// Distance in pixels from every pixel to the nearest one where `edge` holds,
/// up to `limit`. The outside of the image counts as an edge if `border` is set.
fn distances(s: &Scene, limit: i32, border: bool, edge: impl Fn(f32) -> bool) -> Plane {
    let object = s.object();
    let (w, h) = (s.width() as i32, s.image.height() as i32);
    let far = (limit + 1) as f32;
    // First along the rows, then across them.
    let mut rows = vec![far; object.data.len()];
    for y in 0..h {
        let row = &mut rows[(y * w) as usize..][..w as usize];
        let from = &object.data[(y * w) as usize..][..w as usize];
        let start = if border && s.origin[0] == 0 { 0.0 } else { far };
        let mut d = start;
        for x in 0..w as usize {
            d = if edge(from[x]) { 0.0 } else { (d + 1.0).min(far) };
            row[x] = d;
        }
        let mut d = far;
        for x in (0..w as usize).rev() {
            d = if edge(from[x]) { 0.0 } else { (d + 1.0).min(far) };
            row[x] = row[x].min(d);
        }
    }
    let mut out = vec![far; rows.len()];
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as usize;
            let mut best = rows[i] * rows[i];
            for dy in 1..=limit {
                if (dy * dy) as f32 >= best {
                    break;
                }
                for y in [y - dy, y + dy] {
                    if y >= 0 && y < h {
                        let d = rows[(y * w + x) as usize];
                        best = best.min(d * d + (dy * dy) as f32);
                    }
                }
            }
            out[i] = best.sqrt().min(far);
        }
    }
    Plane { data: out, width: s.width() }
}

const PROFILES: [&str; 5] = ["Slope", "Round", "Hollow", "Step", "Ridge"];

/// Height of a bevel, from 0 at the edge to 1 at its inner end.
fn profile(kind: i32, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    match kind {
        0 => t,
        1 => (t * (2.0 - t)).max(0.0).sqrt(),
        2 => 1.0 - (1.0 - t * t).max(0.0).sqrt(),
        3 => (t * 2.0).min(1.0).powi(2) * 0.5 + (t * 2.0 - 1.0).max(0.0).powi(2) * 0.5,
        _ => 1.0 - (2.0 * t - 1.0).abs(),
    }
}

const BEVEL: [Param; 10] = [
    choice("Bevel", &PROFILES, 1),
    int("Width", 1, 100, 12).unit(" px"),
    int("Smoothness", 0, 100, 10),
    int("Depth", 1, 30, 6),
    int("Ambience", -50, 50, 0),
    int("Shininess", 0, 100, 25),
    tint("Light color", WHITE),
    angle("Angle", 315.0),
    int("Intensity", 0, 100, 50),
    int("Elevation", 1, 90, 30),
];

fn bevel(s: &Scene, v: &V, outside: bool) -> Image {
    let width = v.i(1);
    let distance = if outside {
        distances(s, width, false, |a| a >= 0.5)
    } else {
        distances(s, width, s.mask.is_none(), |a| a < 0.5)
    };
    // The outside slopes down from the object.
    let height = |d: f32| {
        let t = d / width as f32;
        profile(v.i(0), if outside { 1.0 - t } else { t }) * width as f32
    };
    let heights =
        Plane { data: distance.data.iter().map(|d| height(*d)).collect(), width: s.width() };
    let heights = heights.blurred(v.f(2) / 100.0 * width as f32 / 4.0);
    let light = Light {
        intensity: v.part(8) * 2.0,
        ambience: v.part(4),
        shine: v.part(5),
        ..Light::new(v.color(6), v.f(7), v.f(9))
    };
    let depth = v.f(3) / 6.0;
    s.each(|x, y| {
        let p = s.get(x, y);
        let (lx, ly) = (x - s.origin[0], y - s.origin[1]);
        let d = distance.at(lx, ly);
        if outside && (d == 0.0 || d > width as f32) {
            return p;
        }
        light.shade(p, heights.slope(lx, ly).map(|v| v * depth))
    })
}

pub static INNER_BEVEL: Filter =
    Filter::new("Inner Bevel", &BEVEL, Run::Area(|v| v.i(1) * 2 + 2, |s, v| bevel(s, v, false)));
pub static OUTER_BEVEL: Filter =
    Filter::new("Outer Bevel", &BEVEL, Run::Around(|v| v.i(1) * 2 + 2, |s, v| bevel(s, v, true)));

pub static CHISEL: Filter = Filter::new(
    "Chisel",
    &[
        int("Size", 1, 100, 10).unit(" px"),
        choice("Fill", &["Transparent", "Background color"], 0),
        tint("Color", BACKGROUND),
    ],
    Run::Around(
        |v| v.i(0) + 2,
        |s, v| {
            let size = v.f(0);
            let d = distances(s, v.i(0), false, |a| a >= 0.5);
            s.each(|x, y| {
                let p = s.get(x, y);
                let (lx, ly) = (x - s.origin[0], y - s.origin[1]);
                let depth = d.at(lx, ly);
                if depth == 0.0 || depth > size {
                    return p;
                }
                let [dx, dy] = d.slope(lx, ly);
                // Sides that face the top left are bright.
                let light = -(dx + dy) * std::f32::consts::FRAC_1_SQRT_2;
                let base = if v.i(1) == 1 { mix([0, 0, 0, 255], v.color(2), 1.0) } else { p };
                let fade = 0.85 - 0.45 * depth / size;
                let target = if light > 0.0 { [1.0; 3] } else { [0.0; 3] };
                mix(base, target, light.abs() * fade)
            })
        },
    ),
);
