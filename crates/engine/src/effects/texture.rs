//! Effects that put the image on a surface or build it from pieces.

use super::art::{Dash, draw, relief, scatter, terraces};
use super::noise::{cells, cloudy, random, smooth};
use super::*;
use crate::color::{luminance, with_luminance};

const BLUR: Param = int("Blur", 0, 100, 20);
const LIGHT_COLOR: Param = tint("Light color", WHITE);

pub static BLINDS: Filter = Filter::new(
    "Blinds",
    &[
        int("Width", 1, 200, 20).unit(" px"),
        percent("Opacity", 0, 100, 100),
        tint("Color", BLACK),
        toggle("Horizontal", true),
        toggle("Light from left/top", true),
    ],
    Run::Map(|s, v| {
        let (width, opacity, color) = (v.f(0), v.part(1), v.color(2));
        let (horizontal, left) = (v.on(3), v.on(4));
        Box::new(move |x, y| {
            let at = if horizontal { y - s.area.y0 } else { x - s.area.x0 };
            let t = (at as f32 + 0.5) / width;
            let t = if left { t.fract() } else { 1.0 - t.fract() };
            mix(s.get(x, y), color, t * opacity)
        })
    }),
);

/// Lines pressed into leather. Returns the height at a position.
fn furrows(x: f32, y: f32, scale: f32, length: f32, seed: u32) -> f32 {
    let bend = smooth(x / 9.0, y / 9.0, seed + 5) * 2.0;
    let along = smooth(x / scale + bend, y / (scale * length) + bend, seed);
    let across = smooth(x / (scale * length) + bend, y / scale + bend, seed + 9);
    (along - 0.5).abs().min((across - 0.5).abs()) * 2.0
}

pub static FINE_LEATHER: Filter = Filter::new(
    "Fine Leather",
    &[
        LIGHT_COLOR,
        angle("Angle", 30.0),
        int("Blur", 0, 100, 40),
        int("Number of furrows", 1, 100, 40),
        int("Length of furrows", 1, 20, 4),
        int("Transparency", 0, 255, 250),
    ],
    Run::Area(
        |v| v.i(2) / 3 + 4,
        |s, v| {
            let soft = blur::blur(s.image, &Kernel::gaussian(v.f(2) / 10.0 + 0.1));
            let light = Light { shine: 0.5, ..Light::new(v.color(0), v.f(1), 40.0) };
            let scale = 60.0 / (v.f(3) + 10.0);
            let length = 1.0 + v.f(4) / 4.0;
            let h = |x: i32, y: i32| furrows(x as f32, y as f32, scale, length, 71);
            s.each(|x, y| {
                let p = soft.pixels()[s.index(x, y)];
                // Hides the image below plain leather.
                let p = mix(p, [0.35, 0.22, 0.12], 1.0 - v.f(5) / 255.0);
                let slope = [h(x + 1, y) - h(x - 1, y), h(x, y + 1) - h(x, y - 1)];
                light.shade(p, slope.map(|v| v * 1.8))
            })
        },
    ),
);

/// Strokes that follow the brightness of the image.
fn hairs(s: &Scene, soft: &Image, length: f32, spacing: f32, seed: u32) -> Vec<Dash> {
    let luma = Plane {
        data: soft.pixels().iter().map(|p| luminance(color::unit(*p))).collect(),
        width: s.width(),
    };
    let [ox, oy] = s.origin;
    let b = soft.bounds();
    scatter(s, spacing, length, seed, |at, seed| {
        let (x, y) = (at[0] as i32 - ox, at[1] as i32 - oy);
        let [gx, gy] = luma.slope(x, y);
        let wild = (seed % 1000) as f32 / 1000.0 - 0.5;
        let flat = gx.hypot(gy) < 0.002;
        // From bright to dark places, like fur that stands out from the middle.
        let a = if flat { wild * std::f32::consts::TAU } else { (-gy).atan2(-gx) + wild };
        let (sin, cos) = a.sin_cos();
        let (cx, cy) = (x.clamp(0, b.x1 - 1), y.clamp(0, b.y1 - 1));
        let tone = 0.85 + 0.3 * (seed / 1000 % 100) as f32 / 100.0;
        let long = length * (0.6 + 0.4 * (seed / 7 % 100) as f32 / 100.0);
        Dash {
            from: at,
            to: [at[0] + cos * long, at[1] + sin * long],
            color: color::unit(soft.get(cx, cy).unwrap()).map(|c| c * tone),
            seed,
        }
    })
}

pub static FUR: Filter = Filter::new(
    "Fur",
    &[
        int("Blur", 0, 100, 25),
        int("Density", 1, 100, 90),
        int("Length", 1, 50, 11),
        int("Transparency", 0, 255, 44),
    ],
    Run::Area(
        |v| v.i(0) / 3 + v.i(2) + 6,
        |s, v| {
            let soft = blur::blur(s.image, &Kernel::gaussian(v.f(0) / 10.0 + 0.1));
            let spacing = (12.0 / v.f(1).sqrt()).max(1.0);
            let mut paint: Vec<Rgb> = soft.pixels().iter().map(|p| color::unit(*p)).collect();
            for dash in hairs(s, &soft, v.f(2), spacing, 51) {
                draw(s, &dash, 1.0, |i, _, along| {
                    let old = paint[i];
                    let amount = 0.9 - 0.5 * along;
                    paint[i] = std::array::from_fn(|c| old[c] + (dash.color[c] - old[c]) * amount);
                });
            }
            let keep = v.f(3) / 255.0;
            s.each(|x, y| {
                let p = s.get(x, y);
                mix(p, paint[s.index(x, y)], 1.0 - keep)
            })
        },
    ),
);

pub static STRAW_WALL: Filter = Filter::new(
    "Straw-wall",
    &[
        LIGHT_COLOR,
        angle("Angle", 100.0),
        int("Blur", 0, 100, 40),
        int("Density", 1, 100, 15),
        int("Length", 1, 50, 14),
        int("Width", 1, 10, 1),
        int("Transparency", 0, 255, 0),
    ],
    Run::Area(
        |v| v.i(2) / 3 + v.i(4) + v.i(5) + 6,
        |s, v| {
            let soft = blur::blur(s.image, &Kernel::gaussian(v.f(2) / 10.0 + 0.1));
            let width = v.f(5) + 1.5;
            let spacing = (14.0 / v.f(3).sqrt()).max(1.0) * (width / 2.5);
            let [ox, oy] = s.origin;
            let mut paint: Vec<Rgb> = soft.pixels().iter().map(|p| color::unit(*p)).collect();
            let mut height = vec![0.0f32; paint.len()];
            let b = soft.bounds();
            let dashes = scatter(s, spacing, v.f(4), 61, |at, seed| {
                let a = (seed % 1000) as f32 / 1000.0 * std::f32::consts::TAU;
                let (sin, cos) = a.sin_cos();
                let (x, y) = (at[0] as i32 - ox, at[1] as i32 - oy);
                let (cx, cy) = (x.clamp(0, b.x1 - 1), y.clamp(0, b.y1 - 1));
                Dash {
                    from: at,
                    to: [at[0] + cos * v.f(4), at[1] + sin * v.f(4)],
                    color: color::unit(soft.get(cx, cy).unwrap()),
                    seed,
                }
            });
            for dash in &dashes {
                let level = random(dash.seed as i32, 1, 62);
                draw(s, dash, width, |i, across, _| {
                    paint[i] = dash.color;
                    height[i] = level + (1.0 - across * across).sqrt() * width / 2.0;
                });
            }
            let height = Plane { data: height, width: s.width() };
            let light = Light { shine: 0.4, ..Light::new(v.color(0), v.f(1), 45.0) };
            s.each(|x, y| {
                let p = color::with(s.get(x, y), paint[s.index(x, y)]);
                let lit = light.shade(p, height.slope(x - ox, y - oy));
                mix(lit, s.unit(x, y), v.f(6) / 255.0)
            })
        },
    ),
);

/// The average colour of a rectangle, taken from at most 64 of its pixels.
pub(super) fn average_of(s: &Scene, r: Rect) -> Rgba {
    let r = r.intersect(s.rect());
    if r.is_empty() {
        return [0; 4];
    }
    let (nx, ny) = (r.width().min(8), r.height().min(8));
    let mut sum = [0.0; 4];
    for j in 0..ny {
        for i in 0..nx {
            let p = s.get(
                r.x0 + (2 * i + 1) * r.width() / (2 * nx),
                r.y0 + (2 * j + 1) * r.height() / (2 * ny),
            );
            let p = soften(p);
            (0..4).for_each(|c| sum[c] += p[c]);
        }
    }
    harden(sum.map(|v| v / (nx * ny) as f32))
}

/// The cell of a grid that contains a position, and where in the cell it is.
struct Grid {
    area: Rect,
    size: [f32; 2],
}

impl Grid {
    fn new(area: Rect, columns: i32, rows: i32) -> Grid {
        let size = [area.width() as f32 / columns as f32, area.height() as f32 / rows as f32];
        Grid { area, size: size.map(|v| v.max(1.0)) }
    }
    fn cell(&self, x: i32, y: i32) -> ([i32; 2], [f32; 2]) {
        let u = (x - self.area.x0) as f32 + 0.5;
        let v = (y - self.area.y0) as f32 + 0.5;
        let c = [(u / self.size[0]) as i32, (v / self.size[1]) as i32];
        (c, [u - c[0] as f32 * self.size[0], v - c[1] as f32 * self.size[1]])
    }
    fn rect(&self, c: [i32; 2]) -> Rect {
        let at = |i: i32, k: usize| (i as f32 * self.size[k]).round() as i32;
        let a = self.area;
        Rect::new(
            a.x0 + at(c[0], 0),
            a.y0 + at(c[1], 1),
            (a.x0 + at(c[0] + 1, 0)).min(a.x1),
            (a.y0 + at(c[1] + 1, 1)).min(a.y1),
        )
    }
}

const COLUMNS: Param = int("Number of columns", 1, 100, 50);
const ROWS: Param = int("Number of rows", 1, 100, 50);
const SYMMETRIC: Param = toggle("Symmetric", true);

fn rows(v: &V) -> i32 {
    if v.on(2) { v.i(0) } else { v.i(1) }
}

pub static MOSAIC_ANTIQUE: Filter = Filter::new(
    "Mosaic - Antique",
    &[
        COLUMNS,
        ROWS,
        SYMMETRIC,
        percent("Tile opacity", 0, 100, 70),
        int("Grout width", 0, 20, 2).unit(" px"),
        percent("Grout opacity", 0, 100, 50),
    ],
    Run::Map(|s, v| {
        let grid = Grid::new(s.area, v.i(0), rows(v));
        let (tile, grout, dirt) = (v.part(3), v.f(4), v.part(5));
        Box::new(move |x, y| {
            let p = s.get(x, y);
            let (c, [u, w]) = grid.cell(x, y);
            // Old tiles are not quite straight.
            let skew = |k: u32| (random(c[0], c[1], 81 + k) - 0.5) * grout;
            let edge = (u - grout / 2.0 + skew(0))
                .min(grid.size[0] - u - grout / 2.0 + skew(1))
                .min(w - grout / 2.0 + skew(2))
                .min(grid.size[1] - w - grout / 2.0 + skew(3));
            if edge < 0.0 {
                let speck = random(x, y, 85);
                return mix(p, [speck * 0.6; 3], dirt);
            }
            let tone = 0.9 + 0.2 * random(c[0], c[1], 86);
            let color = color::unit(average_of(s, grid.rect(c))).map(|c| c * tone);
            mix(p, color, tile)
        })
    }),
);

pub static MOSAIC_GLASS: Filter = Filter::new(
    "Mosaic - Glass",
    &[
        COLUMNS,
        ROWS,
        SYMMETRIC,
        percent("Glass curvature", 0, 100, 50),
        percent("Edge curvature", 0, 100, 0),
        int("Grout width", 0, 20, 2).unit(" px"),
        percent("Grout opacity", 0, 100, 80),
    ],
    Run::Map(|s, v| {
        let grid = Grid::new(s.area, v.i(0), rows(v));
        let (bend, round, grout, dark) = (v.part(3), v.part(4), v.f(5) / 2.0, v.part(6));
        // Leaves something of small tiles.
        let grout = grout.min(grid.size[0] / 6.0).min(grid.size[1] / 6.0);
        Box::new(move |x, y| {
            let (c, [u, w]) = grid.cell(x, y);
            let half = grid.size.map(|v| v / 2.0);
            let (dx, dy) = ((u - half[0]) / half[0], (w - half[1]) / half[1]);
            // Each tile shows its surroundings like a lens.
            let d2 = (dx * dx + dy * dy) / 2.0;
            let zoom = 1.0 + bend * d2 * 1.5;
            let r = grid.rect(c);
            let cx = r.x0 as f32 + half[0] + dx * half[0] * zoom;
            let cy = r.y0 as f32 + half[1] + dy * half[1] * zoom;
            let p = s.sample(cx, cy);
            // Rounded corners.
            let corner = half[0].min(half[1]) * round;
            let qx = (half[0] - (u - half[0]).abs() - grout).min(corner);
            let qy = (half[1] - (w - half[1]).abs() - grout).min(corner);
            let outside = if corner > 0.0 {
                (corner - qx).hypot(corner - qy) > corner
            } else {
                qx < 0.0 || qy < 0.0
            };
            if outside { mix(p, [0.0; 3], dark) } else { p }
        })
    }),
);

const RELIEF_LIGHT: [Param; 2] = [angle("Angle", 45.0).on("Lighting"), LIGHT_COLOR.on("Lighting")];

pub static POLISHED_STONE: Filter = Filter::new(
    "Polished Stone",
    &[
        BLUR.on("Relief"),
        int("Detail", 1, 255, 145).on("Relief"),
        int("Polishing", 0, 100, 15).on("Relief"),
        RELIEF_LIGHT[0],
        RELIEF_LIGHT[1],
    ],
    Run::Area(
        |v| v.i(0) / 3 + 8,
        |s, v| {
            let radius = v.f(0) / 10.0 + 0.1;
            let soft = blur::blur(s.image, &Kernel::gaussian(radius));
            let light = Light { shine: 1.6, ..Light::new(v.color(4), v.f(3), 40.0) };
            let (count, steep) = (v.f(1) / 30.0, 0.25 + v.part(2) * 0.75);
            relief(s, &soft, radius, |l| terraces(l, count, steep) * 6.0, &light)
        },
    ),
);

pub static ROUGH_LEATHER: Filter = Filter::new(
    "Rough Leather",
    &[
        tint("Leather color", 0xC0A0C8 as f32),
        angle("Angle", 45.0),
        int("Luminance", -255, 255, 135),
        int("Contrast", 1, 50, 5),
        int("Sharpness", 1, 100, 14),
        int("Blur", 0, 100, 10),
        LIGHT_COLOR,
    ],
    Run::Area(
        |v| v.i(5) / 3 + 6,
        |s, v| {
            let soft = blur::blur(s.image, &Kernel::gaussian(v.f(5) / 10.0 + 0.1));
            let light = Light { shine: 0.6, ..Light::new(v.color(6), v.f(1), 45.0) };
            let image = s.luma().blurred(v.f(5) / 10.0 + 0.1);
            let rough = v.f(3) / 14.0;
            let grain = |x: i32, y: i32| {
                let (x, y) = (x as f32, y as f32);
                (cloudy(x / 7.0, y / 7.0, 3, 91) + furrows(x, y, 6.0, 2.0, 95)) * rough
            };
            s.each(|x, y| {
                let (lx, ly) = (x - s.origin[0], y - s.origin[1]);
                let p = soft.pixels()[s.index(x, y)];
                let hide = mix(p, v.color(0), 0.45);
                let l = (v.f(2) - 135.0) / 255.0;
                let hide = color::with(hide, color::unit(hide).map(|c| c + l));
                let mut slope = image.slope(lx, ly).map(|d| d * v.f(4));
                slope[0] += (grain(x + 1, y) - grain(x - 1, y)) / 2.0;
                slope[1] += (grain(x, y + 1) - grain(x, y - 1)) / 2.0;
                light.shade(hide, slope)
            })
        },
    ),
);

pub static SANDSTONE: Filter = Filter::new(
    "Sandstone",
    &[
        BLUR.on("Relief"),
        int("Detail", 1, 255, 80).on("Relief"),
        int("Luminance", -255, 255, 13).on("Relief"),
        RELIEF_LIGHT[0],
        RELIEF_LIGHT[1],
    ],
    Run::Area(
        |v| v.i(0) / 3 + 8,
        |s, v| {
            let radius = v.f(0) / 10.0 + 0.1;
            let soft = blur::blur(s.image, &Kernel::gaussian(radius));
            let base = s.each(|x, y| {
                let p = soft.pixels()[s.index(x, y)];
                let sand = (random(x, y, 101) - 0.5) * 0.12 + v.f(2) / 255.0;
                color::with(p, color::unit(p).map(|c| c + sand))
            });
            let light = Light { intensity: 1.4, ..Light::new(v.color(4), v.f(3), 40.0) };
            let depth = v.f(1) / 3.0;
            relief(s, &base, radius, |l| l * depth, &light)
        },
    ),
);

pub static SOFT_PLASTIC: Filter = Filter::new(
    "Soft Plastic",
    &[
        BLUR.on("Relief"),
        int("Detail", 1, 100, 14).on("Relief"),
        int("Density", 1, 100, 32).on("Relief"),
        RELIEF_LIGHT[0],
        RELIEF_LIGHT[1],
    ],
    Run::Area(
        |v| v.i(0) / 3 + 8,
        |s, v| {
            let radius = v.f(0) / 10.0 + 0.1;
            let soft = blur::blur(s.image, &Kernel::gaussian(radius));
            let light = Light { shine: 1.2, ..Light::new(v.color(4), v.f(3), 40.0) };
            let (detail, density) = (v.f(1) / 10.0, v.f(2) * 1.6);
            relief(s, &soft, radius, |l| (l * density).sin() * detail, &light)
        },
    ),
);

const SURFACES: [&str; 9] =
    ["Canvas", "Concrete", "Paper", "Wood", "Bricks", "Hammered", "Ripples", "Cells", "Woven"];

/// Height of a surface pattern, 0..=1, whose size is about 100 pixels.
fn surface(kind: i32, x: f32, y: f32) -> f32 {
    match kind {
        0 => 0.5 + 0.25 * ((x * 1.2).sin() + (y * 1.2).sin()) + (cloudy(x, y, 2, 111) - 0.5) * 0.3,
        1 => cloudy(x / 14.0, y / 14.0, 4, 112),
        2 => cloudy(x / 3.0, y / 3.0, 3, 113) * 0.6 + smooth(x / 9.0, y / 2.0, 114) * 0.2,
        3 => {
            let ring = x / 9.0 + cloudy(x / 40.0, y / 120.0, 3, 115) * 9.0;
            0.7 * (0.5 + 0.5 * (ring * std::f32::consts::TAU).sin())
                + 0.3 * smooth(x / 1.5, y / 25.0, 116)
        }
        4 => {
            let row = (y / 12.0).floor();
            let (u, v) = ((x / 30.0 + row * 0.5).rem_euclid(1.0) * 30.0, y.rem_euclid(12.0));
            let edge = u.min(30.0 - u).min(v).min(12.0 - v);
            (edge / 2.0).min(1.0) * (0.85 + 0.15 * cloudy(x / 4.0, y / 4.0, 2, 117))
        }
        5 => 1.0 - (cells(x / 14.0, y / 14.0, 0.0, 118).0 * 2.0 - 1.0).powi(2),
        6 => {
            let bend = cloudy(x / 30.0, y / 30.0, 2, 119) * 3.0;
            0.5 + 0.5 * (y / 2.5 + bend * 3.0).sin()
        }
        7 => (cells(x / 16.0, y / 16.0, 0.0, 120).0 * 5.0).min(1.0),
        _ => {
            let (u, v) = (x / 8.0, y / 8.0);
            let over = (u.floor() + v.floor()).rem_euclid(2.0) == 0.0;
            let t = if over { v.fract() } else { u.fract() };
            (t * std::f32::consts::PI).sin()
        }
    }
}

const SURFACE_PARAMS: [Param; 10] = [
    choice("Texture", &SURFACES, 1),
    percent("Size", 10, 400, 100),
    int("Smoothness", 0, 100, 0),
    int("Depth", 1, 50, 5),
    int("Ambience", -50, 50, 0),
    int("Shininess", 0, 100, 0),
    LIGHT_COLOR,
    angle("Angle", 315.0),
    int("Intensity", 0, 100, 50),
    int("Elevation", 1, 90, 30),
];

fn textured(s: &Scene, v: &V, carve: bool) -> Image {
    let scale = v.part(1);
    let heights = {
        let r = s.rect();
        let mut data = Vec::with_capacity(s.image.pixels().len());
        for y in r.y0..r.y1 {
            data.extend((r.x0..r.x1).map(|x| surface(v.i(0), x as f32 / scale, y as f32 / scale)));
        }
        Plane { data, width: s.width() }.blurred(v.f(2) / 25.0)
    };
    // The image itself is only raised by Sculpture.
    let image = if carve { Some(s.luma().blurred(1.5)) } else { None };
    let light = Light {
        intensity: v.part(8) * 2.0,
        ambience: v.part(4),
        shine: v.part(5),
        ..Light::new(v.color(6), v.f(7), v.f(9))
    };
    let depth = v.f(3) * 0.6;
    s.each(|x, y| {
        let (lx, ly) = (x - s.origin[0], y - s.origin[1]);
        let mut slope = heights.slope(lx, ly).map(|v| v * depth);
        let mut p = s.get(x, y);
        if let Some(image) = &image {
            let raised = image.slope(lx, ly);
            slope = [slope[0] + raised[0] * depth * 4.0, slope[1] + raised[1] * depth * 4.0];
            // The material shows, coloured by the image.
            let tone = 0.35 + 0.55 * heights.at(lx, ly);
            p = mix(p, with_luminance(color::unit(p), tone), 0.7);
        }
        light.shade(p, slope)
    })
}

pub static TEXTURE: Filter = Filter::new(
    "Texture",
    &SURFACE_PARAMS,
    Run::Area(|v| v.i(2) / 8 + 2, |s, v| textured(s, v, false)),
);
pub static SCULPTURE: Filter = Filter::new(
    "Sculpture",
    &SURFACE_PARAMS,
    Run::Area(|v| v.i(2) / 8 + 7, |s, v| textured(s, v, true)),
);

pub static TILES: Filter = Filter::new(
    "Tiles",
    &[
        choice("Tile shape", &["Square", "Hexagon", "Triangle"], 1),
        percent("Tile angularity", 0, 100, 75),
        int("Tile size", 2, 200, 15).unit(" px"),
        int("Border size", 0, 20, 1).unit(" px"),
        int("Smoothness", 0, 100, 25),
        int("Depth", 1, 20, 3),
        int("Ambience", -50, 50, 0),
        int("Shininess", 0, 100, 50),
        LIGHT_COLOR,
        angle("Angle", 315.0),
        int("Intensity", 0, 100, 50),
        int("Elevation", 1, 90, 30),
    ],
    Run::Area(
        |v| v.i(2) * 3 + 3,
        |s, v| {
            let size = v.f(2);
            let regular = v.part(1);
            let shape = v.i(0);
            // Distance to the border, the cell and its centre, all in pixels.
            let cell = |x: f32, y: f32| {
                let (x, y) = (x / size, y / size);
                let (d, id, c) = match shape {
                    // Moving every other row makes hexagons out of squares.
                    1 => {
                        let row = y.floor();
                        let shift = if row.rem_euclid(2.0) == 0.0 { 0.25 } else { -0.25 };
                        let (d, id, c) = hexagons(x, y, regular);
                        let _ = shift;
                        (d, id, c)
                    }
                    2 => {
                        let (d, id, c) = cells(x, y, regular, 131);
                        let (dx, dy) = (x - c[0], y - c[1]);
                        let split = dx - dy;
                        let id = if split > 0.0 { id } else { !id };
                        let sign = split.signum() * 0.2;
                        (d.min(split.abs() / 1.5), id, [c[0] + sign, c[1] - sign])
                    }
                    _ => cells(x, y, regular, 131),
                };
                (d * size, id, c.map(|v| v * size))
            };
            let bevel = 1.0 + size * (0.05 + v.part(4) * 0.4);
            let light = Light {
                intensity: v.part(10) * 2.0,
                ambience: v.part(6),
                shine: v.part(7),
                ..Light::new(v.color(8), v.f(9), v.f(11))
            };
            let border = v.f(3) / 2.0;
            let height = |x: f32, y: f32| {
                let t = ((cell(x, y).0 - border) / bevel).clamp(0.0, 1.0);
                (t * (2.0 - t)).sqrt() * v.f(5) * bevel / 6.0
            };
            s.each(|x, y| {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let (d, _, c) = cell(fx, fy);
                let r = (size * 0.3) as i32 + 1;
                let (cx, cy) = (c[0] as i32, c[1] as i32);
                let p = average_of(s, Rect::new(cx - r, cy - r, cx + r, cy + r));
                let p = if p[3] == 0 { s.get(x, y) } else { p };
                if d < border {
                    return color::with(p, color::unit(p).map(|c| c * 0.25));
                }
                let slope = [
                    (height(fx + 1.0, fy) - height(fx - 1.0, fy)) / 2.0,
                    (height(fx, fy + 1.0) - height(fx, fy - 1.0)) / 2.0,
                ];
                light.shade(p, slope)
            })
        },
    ),
);

/// Like [`cells`], with the points of every other row moved by half a cell.
fn hexagons(x: f32, y: f32, regular: f32) -> (f32, u32, [f32; 2]) {
    let row_height = 0.866;
    let y = y / row_height;
    let (cx, cy) = (x.floor() as i32, y.floor() as i32);
    let mut points = [[0.0f32; 2]; 25];
    let mut best = (f32::MAX, [0.0; 2], 0);
    for (i, point) in points.iter_mut().enumerate() {
        let (gx, gy) = (cx + i as i32 % 5 - 2, cy + i as i32 / 5 - 2);
        let jitter = |seed| (random(gx, gy, seed) - 0.5) * (1.0 - regular) * 1.4;
        let shift = (gy & 1) as f32 * 0.5;
        *point =
            [gx as f32 + 0.25 + shift + jitter(141), (gy as f32 + 0.5 + jitter(142)) * row_height];
        let d = (point[0] - x).hypot(point[1] - y * row_height);
        if d < best.0 {
            best = (d, *point, noise::hash(gx, gy, 143));
        }
    }
    let y = y * row_height;
    let [px, py] = best.1;
    let mut border = f32::MAX;
    for q in points {
        let (dx, dy) = (q[0] - px, q[1] - py);
        let length = dx.hypot(dy);
        if length > 1e-6 {
            border =
                border.min((((q[0] + px) / 2.0 - x) * dx + ((q[1] + py) / 2.0 - y) * dy) / length);
        }
    }
    (border.max(0.0), best.2, best.1)
}

pub static WEAVE: Filter = Filter::new(
    "Weave",
    &[
        int("Gap size", 0, 100, 25).unit(" px"),
        int("Width", 1, 200, 75).unit(" px"),
        percent("Opacity", 0, 100, 100),
        tint("Weave color", BLACK),
        tint("Gap color", BLACK),
        toggle("Fill gaps", true),
    ],
    Run::Map(|s, v| {
        let (gap, width, opacity) = (v.f(0), v.f(1), v.part(2));
        let (shade, hole, fill) = (v.color(3), v.color(4), v.on(5));
        Box::new(move |x, y| {
            let p = s.get(x, y);
            let pitch = gap + width;
            let split = |v: i32| {
                let t = v as f32 + 0.5;
                ((t / pitch).floor() as i32, t.rem_euclid(pitch) - width / 2.0)
            };
            let ((cx, u), (cy, w)) = (split(x - s.area.x0), split(y - s.area.y0));
            let (on_x, on_y) = (u.abs() <= width / 2.0, w.abs() <= width / 2.0);
            if !on_x && !on_y {
                return if fill { mix(p, hole, opacity) } else { p };
            }
            // Strands take turns lying on top. They get darker where they dive
            // below another one.
            let upright = if on_x && on_y { (cx + cy) & 1 == 0 } else { on_x };
            let (along, across) = if upright { (w, u) } else { (u, w) };
            let above = on_x && on_y;
            let t = if above {
                along.abs() / (width / 2.0)
            } else {
                // In the gap, on the way to the next crossing.
                0.8
            };
            let round = (across.abs() / (width / 2.0)).powi(3);
            mix(p, shade, (0.3 * t * t + 0.25 * round).min(1.0) * opacity)
        })
    }),
);
