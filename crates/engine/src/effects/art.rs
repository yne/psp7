//! Effects that imitate drawing and painting materials.

use super::noise::random;
use super::*;
use crate::color::luminance;

const DETAIL: Param = int("Detail", 1, 100, 90);
const OPACITY: Param = percent("Opacity", 1, 100, 100);
const BLUR: Param = int("Blur", 0, 100, 20);
const LIGHT_COLOR: Param = tint("Light color", WHITE);

/// Tones a colour brown. Measured in the original at 75 %: the hue and the
/// saturation follow from the lightness, except that strong colours keep a part
/// of their saturation.
fn aged(p: Rgba, amount: f32) -> Rgba {
    let c = color::unit(p);
    let [_, s, l] = color::to_hsl(c);
    let grey = s < 0.01;
    let s = if grey { l * l / 2.0 } else { s * s / 2.0 };
    let shade = if grey { 0.857 } else { 0.81 };
    let brown = color::from_hsl([l * 43.0 / 360.0, s, l * shade]);
    mix(p, brown, amount / 0.75)
}

pub static SEPIA: Filter = Filter::new(
    "Sepia Toning",
    &[percent("Amount to age", 1, 100, 75)],
    Run::Point(|v| {
        let amount = v.part(0);
        Box::new(move |p| aged(p, amount))
    }),
);

pub static AGED_NEWSPAPER: Filter = Filter::new(
    "Aged Newspaper",
    &[percent("Amount to age", 1, 100, 75)],
    Run::Area(
        |_| 4,
        |s, v| {
            let soft = blur::blur(s.image, &Kernel::gaussian(v.part(0) * 0.9 + 0.1));
            s.each(|x, y| aged(soft.pixels()[s.index(x, y)], v.part(0)))
        },
    ),
);

/// Strokes appear where the image gets darker in one direction. Everything else
/// is left white.
fn sketch(s: &Scene, v: &V, reach: i32, colored: bool) -> Image {
    let strength = 1.0 + v.f(0) / 20.0;
    // Averaged along the strokes, which makes them look drawn.
    let line = |x: i32, y: i32| {
        let mut sum = [0.0; 3];
        for i in -reach..=reach {
            let c = s.unit(x + i, y - i);
            (0..3).for_each(|k| sum[k] += c[k]);
        }
        sum.map(|v| v / (2 * reach + 1) as f32)
    };
    s.each(|x, y| {
        let p = s.get(x, y);
        let (a, b) = (line(x, y), line(x + reach, y + reach));
        // Pencils leave their marks on the other side than softer materials.
        let (a, b) = if reach > 1 { (b, a) } else { (a, b) };
        let c: Rgb =
            std::array::from_fn(|c| 1.0 - ((a[c] - b[c]).max(0.0) * strength * 1.6).min(1.0));
        let grain = 1.0 - 0.12 * photo::grain(x, y);
        let c = if colored { c } else { [luminance(c); 3] };
        mix(p, c.map(|v| if v < 0.95 { v * grain } else { v }), v.part(1))
    })
}

pub static BLACK_PENCIL: Filter = Filter::new(
    "Black Pencil",
    &[DETAIL, OPACITY],
    Run::Area(|_| 3, |s, v| sketch(s, v, 1, false)),
);
pub static CHARCOAL: Filter =
    Filter::new("Charcoal", &[DETAIL, OPACITY], Run::Area(|_| 5, |s, v| sketch(s, v, 2, false)));
pub static COLORED_PENCIL: Filter = Filter::new(
    "Colored Pencil",
    &[DETAIL, OPACITY],
    Run::Area(|_| 3, |s, v| sketch(s, v, 1, true)),
);
pub static COLORED_CHALK: Filter = Filter::new(
    "Colored Chalk",
    &[DETAIL, OPACITY],
    Run::Area(|_| 5, |s, v| sketch(s, v, 2, true)),
);

/// One stroke of a brush, pencil or straw.
pub(super) struct Dash {
    pub from: [f32; 2],
    pub to: [f32; 2],
    pub color: Rgb,
    pub seed: u32,
}

/// Scatters strokes and returns them in the order in which they are drawn. There
/// is one starting point per square of `spacing` pixels, tied to the position in
/// the whole image. `reach` is the length of the longest stroke.
pub(super) fn scatter(
    s: &Scene,
    spacing: f32,
    reach: f32,
    seed: u32,
    mut place: impl FnMut([f32; 2], u32) -> Dash,
) -> Vec<Dash> {
    let r = s.rect().expand(reach as i32);
    let cell = |v: i32| (v as f32 / spacing).floor() as i32;
    let mut all = Vec::new();
    for gy in cell(r.y0)..=cell(r.y1) {
        for gx in cell(r.x0)..=cell(r.x1) {
            let at = |v: i32, k: u32| (v as f32 + random(gx, gy, seed + k)) * spacing;
            let order = noise::hash(gx, gy, seed + 2);
            all.push((order, place([at(gx, 0), at(gy, 1)], order)));
        }
    }
    all.sort_by_key(|(order, dash)| (*order, dash.seed));
    all.into_iter().map(|(_, dash)| dash).collect()
}

/// Calls `f` for the pixels of a stroke with the distance from its middle line
/// relative to the width, -1..=1, and the position along it, 0..=1.
pub(super) fn draw(s: &Scene, dash: &Dash, width: f32, mut f: impl FnMut(usize, f32, f32)) {
    let (dx, dy) = (dash.to[0] - dash.from[0], dash.to[1] - dash.from[1]);
    let length = dx.hypot(dy).max(0.01);
    let half = (width / 2.0).max(0.5);
    let r = Rect::new(
        (dash.from[0].min(dash.to[0]) - half).floor() as i32,
        (dash.from[1].min(dash.to[1]) - half).floor() as i32,
        (dash.from[0].max(dash.to[0]) + half).ceil() as i32,
        (dash.from[1].max(dash.to[1]) + half).ceil() as i32,
    )
    .intersect(s.rect());
    for y in r.y0..r.y1 {
        for x in r.x0..r.x1 {
            let (px, py) = (x as f32 + 0.5 - dash.from[0], y as f32 + 0.5 - dash.from[1]);
            let along = (px * dx + py * dy) / length;
            let across = (px * dy - py * dx) / length / half;
            if across.abs() <= 1.0 && along >= -0.5 && along <= length + 0.5 {
                f(s.index(x, y), across, (along / length).clamp(0.0, 1.0));
            }
        }
    }
}

pub static BRUSH_STROKES: Filter = Filter::new(
    "Brush Strokes",
    &[
        int("Length", 1, 50, 10).on("Strokes"),
        int("Density", 1, 100, 25).on("Strokes"),
        int("Bristles", 1, 256, 160).on("Brush"),
        int("Width", 1, 50, 5).on("Brush"),
        percent("Opacity", 1, 100, 50).on("Brush"),
        int("Softness", 0, 40, 20).on("Lighting"),
        angle("Angle", 102.0).on("Lighting"),
        LIGHT_COLOR.on("Lighting"),
    ],
    Run::Area(
        |v| v.i(0) * 2 + v.i(3) * 2 + v.i(5) / 3 + 8,
        |s, v| {
            let soft = blur::blur(s.image, &Kernel::gaussian(v.f(5) / 10.0 + 0.1));
            let luma = Plane {
                data: soft.pixels().iter().map(|p| luminance(color::unit(*p))).collect(),
                width: s.width(),
            };
            let [ox, oy] = s.origin;
            let width = v.f(3) * 2.0;
            let spacing = (20.0 / v.f(1).sqrt()).max(1.0);
            let dashes = scatter(s, spacing, v.f(0) + width, 41, |at, seed| {
                let (x, y) = (at[0] as i32 - ox, at[1] as i32 - oy);
                // Along the edges of the image, not across them.
                let [gx, gy] = luma.slope(x, y);
                let wild = (seed % 100) as f32 / 100.0 * std::f32::consts::TAU;
                let a = if gx.hypot(gy) < 0.01 { wild } else { gx.atan2(-gy) + wild * 0.08 };
                let (sin, cos) = a.sin_cos();
                let half = v.f(0);
                let b = soft.bounds();
                let (cx, cy) = (x.clamp(0, b.x1 - 1), y.clamp(0, b.y1 - 1));
                Dash {
                    from: [at[0] - cos * half, at[1] - sin * half],
                    to: [at[0] + cos * half, at[1] + sin * half],
                    color: color::unit(soft.get(cx, cy).unwrap()),
                    seed,
                }
            });
            let mut paint: Vec<Rgb> = soft.pixels().iter().map(|p| color::unit(*p)).collect();
            let mut height = vec![0.0f32; paint.len()];
            let bristles = v.f(2) / 10.0;
            for dash in &dashes {
                draw(s, dash, width, |i, across, along| {
                    let hair = random((across * bristles) as i32, 0, dash.seed);
                    // Hairs run out of paint at different places.
                    if along > 0.6 + hair * 0.6 {
                        return;
                    }
                    let tone = 0.9 + 0.2 * hair;
                    paint[i] = dash.color.map(|c| c * tone);
                    height[i] = 0.5 + hair * 0.5 + (1.0 - across * across) * 0.8;
                });
            }
            let height = Plane { data: height, width: s.width() }.blurred(0.5);
            let light = Light::new(v.color(7), v.f(6), 45.0);
            s.each(|x, y| {
                let i = s.index(x, y);
                let p = color::with(s.get(x, y), paint[i]);
                let lit = light.shade(p, height.slope(x - ox, y - oy));
                mix(s.get(x, y), color::unit(lit), 0.4 + 0.6 * v.part(4))
            })
        },
    ),
);

pub static CHROME: Filter = Filter::new(
    "Chrome",
    &[
        int("Flaws", 1, 20, 4),
        int("Brightness", 0, 100, 50),
        toggle("Use original color", false),
        tint("Color", WHITE),
    ],
    Run::Area(
        |_| 4,
        |s, v| {
            let luma = s.luma().blurred(1.0);
            s.each(|x, y| {
                let p = s.get(x, y);
                let l = luma.data[s.index(x, y)];
                let fold = 0.5 - 0.5 * (l * v.f(0) * std::f32::consts::PI).cos();
                let light = (fold + v.part(1) - 0.5).clamp(0.0, 1.0);
                let c = if v.on(2) { color::unit(p) } else { v.color(3) };
                color::with(p, c.map(|c| c * light + (light - 0.8).max(0.0)))
            })
        },
    ),
);

/// How much each channel changes around a pixel.
fn edges(image: &Image, x: i32, y: i32) -> Rgb {
    let b = image.bounds();
    let get = |x: i32, y: i32| {
        let p = image.span(y.clamp(0, b.y1 - 1), 0, b.x1)[x.clamp(0, b.x1 - 1) as usize];
        color::unit(p)
    };
    let mut gx = [0.0; 3];
    let mut gy = [0.0; 3];
    for (d, w) in [(-1, 1.0), (0, 2.0), (1, 1.0)] {
        let (l, r) = (get(x - 1, y + d), get(x + 1, y + d));
        let (t, u) = (get(x + d, y - 1), get(x + d, y + 1));
        for c in 0..3 {
            gx[c] += (r[c] - l[c]) * w / 4.0;
            gy[c] += (u[c] - t[c]) * w / 4.0;
        }
    }
    std::array::from_fn(|c| gx[c].hypot(gy[c]))
}

pub static COLORED_EDGES: Filter = Filter::new(
    "Colored Edges",
    &[
        int("Luminance", -255, 255, 31),
        int("Blur", 0, 100, 7),
        tint("Color", BLACK),
        int("Intensity", 0, 100, 13),
    ],
    Run::Area(
        |v| v.i(1) / 3 + 4,
        |s, v| {
            let soft = blur::blur(s.image, &Kernel::gaussian(v.f(1) / 10.0 + 0.1));
            s.each(|x, y| {
                let i = s.index(x, y);
                let e = edges(&soft, x - s.origin[0], y - s.origin[1]);
                let amount = (luminance(e) * v.f(3) * 0.15).min(1.0);
                let p = soft.pixels()[i];
                let bright = color::with(p, color::unit(p).map(|c| c + v.f(0) / 255.0));
                mix(bright, v.color(2), amount)
            })
        },
    ),
);

pub static PENCIL: Filter = Filter::new(
    "Pencil",
    &[
        int("Luminance", -255, 255, 200),
        int("Blur", 0, 100, 7),
        tint("Color", WHITE),
        int("Intensity", 0, 100, 70),
    ],
    Run::Area(
        |v| v.i(1) / 3 + 4,
        |s, v| {
            let soft = blur::blur(s.image, &Kernel::gaussian(v.f(1) / 10.0 + 0.1));
            s.each(|x, y| {
                let e = edges(&soft, x - s.origin[0], y - s.origin[1]);
                let p = soft.pixels()[s.index(x, y)];
                let paper = v.color(2);
                let shade = (v.f(0) - 200.0) / 255.0;
                // Coloured lines on plain paper.
                let c: Rgb = std::array::from_fn(|c| {
                    let line = (e[c] * v.f(3) * 0.12).min(1.0);
                    paper[c] - line * (1.0 - 0.3 * color::unit(p)[c]) + shade
                });
                color::with(p, c)
            })
        },
    ),
);

pub static COLORED_FOIL: Filter = Filter::new(
    "Colored Foil",
    &[BLUR, int("Detail", 1, 100, 32), LIGHT_COLOR, angle("Angle", 44.0)],
    Run::Area(
        |v| v.i(0) / 3 + 6,
        |s, v| {
            let soft = blur::blur(s.image, &Kernel::gaussian(v.f(0) / 10.0 + 0.1));
            let light = Light { shine: 0.8, ..Light::new([1.0; 3], v.f(3), 40.0) };
            let tone = v.color(2);
            let detail = v.f(1) / 4.0;
            let fold = |c: u8| 0.5 - 0.5 * (c as f32 / 255.0 * detail).cos();
            s.each(|x, y| {
                let i = |x: i32, y: i32| {
                    let r = s.rect();
                    s.index(x.clamp(r.x0, r.x1 - 1), y.clamp(r.y0, r.y1 - 1))
                };
                let at = |x, y| soft.pixels()[i(x, y)];
                let p = at(x, y);
                let c: [u8; 3] = std::array::from_fn(|c| {
                    let h = |x, y| fold(at(x, y)[c]) * 6.0;
                    let slope =
                        [(h(x + 1, y) - h(x - 1, y)) / 2.0, (h(x, y + 1) - h(x, y - 1)) / 2.0];
                    let mid = (at(x, y)[c] as f32 * 0.6 + 255.0 * 0.35 * tone[c]) as u8;
                    light.shade([mid, mid, mid, 255], slope)[0]
                });
                [c[0], c[1], c[2], p[3]]
            })
        },
    ),
);

pub static CONTOURS: Filter = Filter::new(
    "Contours",
    &[
        tint("Color", BLACK),
        int("Luminance", -255, 255, 120),
        int("Blur", 0, 100, 35),
        int("Detail", 1, 100, 15),
        percent("Intensity", 0, 100, 100),
    ],
    Run::Area(
        |v| v.i(2) / 2 + 6,
        |s, v| {
            let radius = v.f(2) / 8.0 + 0.1;
            let soft = blur::blur(s.image, &Kernel::gaussian(radius));
            let luma = Plane {
                data: soft.pixels().iter().map(|p| luminance(color::unit(*p))).collect(),
                width: s.width(),
            };
            let level = |x, y| (luma.at(x, y) * v.f(3)) as i32;
            s.each(|x, y| {
                let (lx, ly) = (x - s.origin[0], y - s.origin[1]);
                let here = level(lx, ly);
                let line = level(lx + 1, ly) != here || level(lx, ly + 1) != here;
                let p = soft.pixels()[s.index(x, y)];
                let l = v.f(1) / 255.0;
                let pale = color::unit(p).map(|c| if l > 0.0 { c + (1.0 - c) * l } else { c + l });
                let pale = color::with(p, pale);
                if line { mix(pale, v.color(0), v.part(4)) } else { pale }
            })
        },
    ),
);

/// Shapes the brightness of the image into a surface and lights it.
pub(super) fn relief(
    s: &Scene,
    base: &Image,
    radius: f32,
    height: impl Fn(f32) -> f32,
    light: &Light,
) -> Image {
    let luma = s.luma().blurred(radius);
    let heights = Plane { data: luma.data.iter().map(|l| height(*l)).collect(), width: s.width() };
    s.each(|x, y| {
        let slope = heights.slope(x - s.origin[0], y - s.origin[1]);
        light.shade(base.pixels()[s.index(x, y)], slope)
    })
}

/// Flat steps with slopes between them. `steep` is the share of the slopes.
pub(super) fn terraces(l: f32, count: f32, steep: f32) -> f32 {
    let t = l * count;
    let rise = ((t.fract() - (1.0 - steep)) / steep).max(0.0);
    t.floor() + rise * rise * (3.0 - 2.0 * rise)
}

pub static ENAMEL: Filter = Filter::new(
    "Enamel",
    &[
        BLUR.on("Relief"),
        int("Detail", 1, 100, 16).on("Relief"),
        int("Density", 1, 100, 16).on("Relief"),
        angle("Angle", 45.0).on("Lighting"),
        LIGHT_COLOR.on("Lighting"),
    ],
    Run::Area(
        |v| v.i(0) / 3 + 6,
        |s, v| {
            let radius = v.f(0) / 10.0 + 0.1;
            let soft = blur::blur(s.image, &Kernel::gaussian(radius * 0.7));
            let light = Light { shine: 1.0, ..Light::new(v.color(4), v.f(3), 40.0) };
            let (detail, density) = (v.f(1) / 6.0, v.f(2) / 2.0);
            relief(s, &soft, radius, |l| terraces(l, density, 0.35) * detail, &light)
        },
    ),
);

pub static GLOWING_EDGES: Filter = Filter::new(
    "Glowing Edges",
    &[int("Intensity", 1, 50, 3), int("Sharpness", 1, 100, 20)],
    Run::Area(
        |_| 8,
        |s, v| {
            let radius = 20.0 / v.f(1).max(8.0);
            let soft = blur::blur(s.image, &Kernel::gaussian(radius));
            s.each(|x, y| {
                let p = s.get(x, y);
                let e = edges(&soft, x - s.origin[0], y - s.origin[1]);
                color::with(p, e.map(|e| (e * v.f(0) * 5.0 - 0.1).max(0.0)))
            })
        },
    ),
);

pub static HOT_WAX_COATING: Filter = Filter::new(
    "Hot Wax Coating",
    &[tint("Color", FOREGROUND)],
    Run::Area(
        |_| 6,
        |s, v| {
            let soft = blur::blur(s.image, &Kernel::gaussian(0.8));
            s.each(|x, y| {
                let p = s.get(x, y);
                let e = luminance(edges(&soft, x - s.origin[0], y - s.origin[1]));
                let (c, wax) = (color::unit(p), v.color(0));
                // The wax colours what is below, and is thicker along edges.
                let shine = (luminance(c) * 1.4 - 1.0).max(0.0);
                color::with(
                    p,
                    std::array::from_fn(|i| {
                        c[i] * (0.12 + 0.88 * wax[i]) * (1.0 - (e * 4.0).min(0.9)) + shine * 0.3
                    }),
                )
            })
        },
    ),
)
.direct();

pub static NEON_GLOW: Filter = Filter::new(
    "Neon Glow",
    &[int("Detail", 1, 100, 50), percent("Opacity", 1, 100, 50)],
    Run::Area(
        |_| 4,
        |s, v| {
            s.each(|x, y| {
                let p = s.get(x, y);
                let (a, b) = (s.unit(x + 1, y + 1), s.unit(x - 1, y - 1));
                let c = color::unit(p);
                let glow: Rgb = std::array::from_fn(|i| {
                    let edge = (a[i] - b[i]) * (0.5 + v.part(0) * 2.0);
                    1.0 - c[i] * 0.95 + edge
                });
                // Swapping channels gives the colours of neon tubes.
                mix(p, [glow[1], glow[0] * 0.8, c[2]], v.part(1))
            })
        },
    ),
);

pub static TOPOGRAPHY: Filter = Filter::new(
    "Topography",
    &[
        int("Width", 1, 100, 20).on("Levels"),
        int("Density", 1, 50, 8).on("Levels"),
        angle("Angle", 45.0).on("Lighting"),
        LIGHT_COLOR.on("Lighting"),
    ],
    Run::Area(
        |v| v.i(0) / 3 + 6,
        |s, v| {
            let radius = v.f(0) / 10.0 + 0.1;
            let soft = blur::blur(s.image, &Kernel::gaussian(radius * 0.5));
            let light = Light { shine: 0.3, ..Light::new(v.color(3), v.f(2), 45.0) };
            let count = v.f(1) * 1.5;
            relief(s, &soft, radius, |l| (l * count).floor() * 2.5, &light)
        },
    ),
);
