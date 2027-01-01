//! The textures, patterns and gradients that come with the program. The tiles are
//! calculated, and their edges fit together.

use std::f32::consts::{PI, TAU};
use std::sync::{Arc, LazyLock};

use crate::effects::noise::{hash, random};
use crate::material::{Gradient, Stop, StopColor, Tile};
use crate::raster::{Image, Rgba};

/// The side of all tiles.
const SIDE: i32 = 128;
const S: f32 = SIDE as f32;

/// The height of a surface at a pixel, from 0 to 1.
type Height = fn(f32, f32) -> f32;

/// Smooth noise that repeats, with `across` and `down` values per tile.
fn smooth(x: f32, y: f32, across: i32, down: i32, seed: u32) -> f32 {
    let (x, y) = (x / S * across as f32, y / S * down as f32);
    let ease = |t: f32| t * t * (3.0 - 2.0 * t);
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (ease(x - x0), ease(y - y0));
    let at = |dx: i32, dy: i32| {
        random((x0 as i32 + dx).rem_euclid(across), (y0 as i32 + dy).rem_euclid(down), seed)
    };
    let row = |dy: i32| at(0, dy) + (at(1, dy) - at(0, dy)) * fx;
    row(0) + (row(1) - row(0)) * fy
}

/// Several layers of noise, each finer and weaker.
fn cloudy(x: f32, y: f32, across: i32, down: i32, octaves: u32, seed: u32) -> f32 {
    let (mut sum, mut total, mut weight) = (0.0, 0.0, 1.0);
    for i in 0..octaves {
        sum += smooth(x, y, across << i, down << i, seed + i) * weight;
        total += weight;
        weight *= 0.55;
    }
    sum / total
}

/// Stretches the values between `low` and `high` to 0..1.
fn stretch(v: f32, low: f32, high: f32) -> f32 {
    ((v - low) / (high - low)).clamp(0.0, 1.0)
}

/// Irregular cells that repeat: the distance to the nearest border in cells, and a
/// random number for the cell.
fn cells(x: f32, y: f32, count: i32, seed: u32) -> (f32, f32) {
    let (x, y) = (x / S * count as f32, y / S * count as f32);
    let (cx, cy) = (x.floor() as i32, y.floor() as i32);
    let points: Vec<[f32; 3]> = (0..25)
        .map(|i| {
            let (gx, gy) = (cx + i % 5 - 2, cy + i / 5 - 2);
            let (wx, wy) = (gx.rem_euclid(count), gy.rem_euclid(count));
            let place = |g: i32, seed| g as f32 + 0.1 + 0.8 * random(wx, wy, seed);
            [place(gx, seed), place(gy, seed + 1), random(wx, wy, seed + 2)]
        })
        .collect();
    let distance = |p: &[f32; 3]| (p[0] - x).hypot(p[1] - y);
    let own = *points.iter().min_by(|a, b| distance(a).total_cmp(&distance(b))).unwrap();
    let border = |p: &[f32; 3]| {
        let (dx, dy) = (p[0] - own[0], p[1] - own[1]);
        let length = dx.hypot(dy);
        if length < 1e-5 {
            return f32::MAX;
        }
        (((p[0] + own[0]) / 2.0 - x) * dx + ((p[1] + own[1]) / 2.0 - y) * dy) / length
    };
    (points.iter().map(border).fold(f32::MAX, f32::min).max(0.0), own[2])
}

/// The distance to the joint around a brick, and a random number for it.
fn brick(x: f32, y: f32, width: f32, height: f32) -> (f32, f32) {
    let row = (y / height).floor();
    let x = (x + if row % 2.0 == 0.0 { 0.0 } else { width / 2.0 }) % S;
    let (u, v) = (x % width, y % height);
    let id = random((x / width) as i32, row as i32, 77);
    (u.min(width - u).min(v).min(height - v), id)
}

/// Threads that go over and under each other.
fn weave(x: f32, y: f32, width: f32) -> f32 {
    let (cx, cy) = ((x / width).floor(), (y / width).floor());
    let (u, v) = (x / width - cx, y / width - cy);
    let (along, across) = if (cx + cy) % 2.0 == 0.0 { (u, v) } else { (v, u) };
    (PI * across).sin().powf(0.7) * (0.45 + 0.55 * (PI * along).sin())
}

/// Scales in rows, each hiding the upper part of the next.
fn scales(x: f32, y: f32, size: f32) -> f32 {
    let mut best = 0.0;
    for i in 0..3 {
        let row = (y / size * 2.0).floor() - i as f32;
        let shift = if row.rem_euclid(2.0) == 0.0 { 0.0 } else { size / 2.0 };
        let (u, v) = ((x + shift) % size - size / 2.0, y - row * size / 2.0);
        let d = u.hypot(v) / (size / 2.0);
        if d < 1.0 {
            best = 1.0 - d.powi(3) * 0.9;
        }
    }
    best
}

fn dither(x: f32, y: f32, parts: i32) -> f32 {
    let order = [[0, 2], [3, 1]][y as usize % 2][x as usize % 2];
    if order < parts { 1.0 } else { 0.0 }
}

/// Rings and fibres of wood that was cut lengthwise.
fn wood(x: f32, y: f32) -> f32 {
    let bend = cloudy(x, y, 2, 1, 3, 5) * 6.0;
    let rings = 0.5 + 0.5 * ((x / S * 5.0 + bend) * TAU).sin();
    let fibre = smooth(x, y, 64, 4, 9);
    (rings * 0.6 + fibre * 0.4).clamp(0.0, 1.0)
}

fn marble(x: f32, y: f32) -> f32 {
    let bend = cloudy(x, y, 3, 3, 5, 31) * 5.0;
    (((x + y) / S + bend) * PI).sin().abs().powf(0.6)
}

fn leather(x: f32, y: f32) -> f32 {
    let (d, id) = cells(x, y, 16, 3);
    stretch(d, 0.0, 0.3) * (0.8 + 0.2 * id)
}

fn stones(x: f32, y: f32) -> f32 {
    let (d, id) = cells(x, y, 6, 21);
    stretch(d, 0.03, 0.2) * (0.6 + 0.3 * id + 0.1 * smooth(x, y, 64, 64, 4))
}

fn crumpled(x: f32, y: f32) -> f32 {
    let fold = |cells: i32, seed| (cloudy(x, y, cells, cells, 2, seed) - 0.5).abs() * 4.0;
    (0.25 + fold(3, 41) * 0.5 + fold(5, 45) * 0.4).min(1.0)
}

fn canvas(x: f32, y: f32, threads: f32) -> f32 {
    let thread = |v: f32| 0.5 + 0.5 * (v / S * threads * TAU).sin();
    0.15 + 0.6 * thread(x).max(thread(y)) + 0.25 * smooth(x, y, 64, 64, 8)
}

/// Large bricks with a rough surface.
fn wall(x: f32, y: f32) -> f32 {
    let (d, id) = brick(x, y, 64.0, 32.0);
    stretch(d, 0.5, 2.5) * (0.55 + 0.25 * id + 0.2 * cloudy(x, y, 32, 32, 2, 12))
}

const TEXTURES: [(&str, Height); 34] = [
    ("Asphalt", |x, y| stretch(cloudy(x, y, 32, 32, 2, 1), 0.25, 0.85).powf(1.5)),
    ("Blocks", |x, y| {
        let id = random((x / 16.0) as i32, (y / 16.0) as i32, 3);
        let edge = (x % 16.0).min(y % 16.0) < 1.0;
        if edge { 0.15 } else { 0.35 + 0.65 * id }
    }),
    ("Bricks, Large", wall),
    ("Bricks, Medium", |x, y| stretch(brick(x, y, 32.0, 16.0).0, 0.4, 1.8)),
    ("Bricks, Small", |x, y| stretch(brick(x, y, 16.0, 8.0).0, 0.3, 1.2)),
    ("Brush Strokes", |x, y| stretch(cloudy(x, y, 6, 64, 2, 17), 0.2, 0.8)),
    ("Canvas", |x, y| canvas(x, y, 32.0)),
    ("Canvas, Coarse", |x, y| canvas(x, y, 16.0)),
    ("Canvas, Fine", |x, y| 0.3 + 0.7 * weave(x, y, 2.0) * smooth(x, y, 64, 64, 6)),
    ("Clouds", |x, y| stretch(cloudy(x, y, 3, 3, 5, 2), 0.25, 0.75)),
    ("Construction Paper", |x, y| 0.45 + 0.5 * cloudy(x, y, 32, 32, 2, 15)),
    ("Cracked Cement", |x, y| {
        let bent = (x + smooth(x, y, 16, 16, 8) * 6.0, y + smooth(x, y, 16, 16, 9) * 6.0);
        let crack = stretch(cells(bent.0, bent.1, 4, 61).0, 0.0, 0.05);
        crack * (0.6 + 0.4 * cloudy(x, y, 32, 32, 2, 10))
    }),
    ("Crumpled Paper", crumpled),
    ("Denim", |x, y| {
        let twill = 0.5 + 0.5 * ((x + y) / 4.0 * TAU).sin();
        0.15 + 0.5 * twill + 0.35 * smooth(x, y, 64, 16, 22)
    }),
    ("Dither 25 %", |x, y| dither(x, y, 1)),
    ("Dither 50 %", |x, y| dither(x, y, 2)),
    ("Dither 75 %", |x, y| dither(x, y, 3)),
    ("Fog", |x, y| 0.35 + 0.5 * cloudy(x, y, 2, 2, 3, 71)),
    ("Granite", |x, y| {
        let grain = cells(x, y, 24, 5).1;
        (0.3 + 0.5 * grain + 0.3 * smooth(x, y, 64, 64, 7)).min(1.0)
    }),
    ("Grid", |x, y| if x % 16.0 < 2.0 || y % 16.0 < 2.0 { 0.1 } else { 1.0 }),
    ("Leather", leather),
    ("Lines", |_, y| if y % 4.0 < 2.0 { 1.0 } else { 0.1 }),
    ("Lines, Diagonal", |x, y| if (x + y) % 8.0 < 4.0 { 1.0 } else { 0.1 }),
    ("Marble", marble),
    ("Parchment", |x, y| 0.65 + 0.35 * stretch(cloudy(x, y, 4, 4, 4, 91), 0.3, 0.7)),
    ("Polka Dots", |x, y| {
        let row = (y / 16.0).floor();
        let (u, v) = ((x + row % 2.0 * 16.0) % 32.0 - 16.0, y % 16.0 - 8.0);
        stretch(u.hypot(v), 6.5, 5.5)
    }),
    ("Scales", |x, y| scales(x, y, 32.0)),
    ("Sidewalk", |x, y| stretch(smooth(x, y, 64, 64, 81), 0.2, 0.55) * 0.9 + 0.1),
    ("Spheres", |x, y| {
        let (u, v) = (x % 16.0 / 8.0 - 1.0, y % 16.0 / 8.0 - 1.0);
        let z = (1.0 - u * u - v * v).max(0.0).sqrt();
        (z * 0.75 - u * 0.35 - v * 0.35).clamp(0.0, 1.0)
    }),
    ("Sponge", |x, y| stretch(cloudy(x, y, 12, 12, 3, 33), 0.36, 0.56)),
    ("Stone Wall", stones),
    ("Stucco", |x, y| stretch(cloudy(x, y, 16, 16, 2, 51), 0.3, 0.7)),
    ("Weave", |x, y| weave(x, y, 8.0)),
    ("Woodgrain", wood),
];

struct Colored {
    name: &'static str,
    height: Height,
    /// From low to high places.
    colors: &'static [[u8; 3]],
    /// How much the shape catches light from the upper left.
    relief: f32,
}

const PATTERNS: [Colored; 20] = [
    Colored {
        name: "Blue Silk",
        height: |x, y| {
            let bend = cloudy(x, y, 4, 2, 2, 11) * 3.0;
            (0.5 + 0.5 * ((x / S * 8.0 + bend) * TAU).sin()).powf(1.5)
        },
        colors: &[[0, 2, 40], [0, 10, 120], [10, 60, 220], [90, 210, 255]],
        relief: 0.0,
    },
    Colored {
        name: "Bricks",
        height: wall,
        colors: &[[176, 170, 160], [150, 120, 105], [140, 52, 38], [178, 74, 52], [205, 110, 80]],
        relief: 1.2,
    },
    Colored {
        name: "Cement",
        height: |x, y| cloudy(x, y, 8, 8, 4, 13),
        colors: &[[120, 120, 116], [168, 167, 162], [205, 204, 198]],
        relief: 1.5,
    },
    Colored {
        name: "Checkers",
        height: |x, y| ((x / 32.0).floor() + (y / 32.0).floor()) % 2.0,
        colors: &[[30, 30, 34], [235, 232, 224]],
        relief: 0.0,
    },
    Colored {
        name: "Cork",
        height: |x, y| {
            let (d, id) = cells(x, y, 20, 8);
            0.7 * id + 0.3 * stretch(d, 0.0, 0.3)
        },
        colors: &[[110, 66, 34], [178, 122, 72], [208, 158, 104], [226, 184, 132]],
        relief: 0.6,
    },
    Colored {
        name: "Cracked Emerald",
        height: |x, y| {
            let (d, id) = cells(x, y, 5, 17);
            stretch(d, 0.0, 0.08) * (0.4 + 0.4 * id + 0.2 * cloudy(x, y, 8, 8, 3, 6))
        },
        colors: &[[0, 30, 16], [0, 84, 46], [12, 140, 78], [120, 226, 164]],
        relief: 0.8,
    },
    Colored {
        name: "Fabric",
        height: |x, y| weave(x, y, 4.0) * 0.8 + 0.2 * smooth(x, y, 64, 64, 2),
        colors: &[[70, 20, 28], [150, 40, 52], [204, 92, 96]],
        relief: 0.0,
    },
    Colored {
        name: "Gold",
        height: |x, y| stretch(cloudy(x, y, 2, 5, 3, 19), 0.2, 0.8),
        colors: &[[96, 58, 4], [190, 134, 20], [246, 206, 84], [255, 246, 190], [214, 160, 36]],
        relief: 2.0,
    },
    Colored {
        name: "Granite",
        height: |x, y| 0.7 * cells(x, y, 24, 5).1 + 0.3 * smooth(x, y, 64, 64, 7),
        colors: &[[36, 34, 38], [120, 112, 116], [176, 150, 146], [222, 214, 210]],
        relief: 0.0,
    },
    Colored {
        name: "Grass",
        height: |x, y| cloudy(x + smooth(x, y, 32, 8, 4) * 6.0, y, 32, 8, 2, 27),
        colors: &[[10, 40, 6], [34, 92, 18], [84, 150, 42], [160, 206, 90]],
        relief: 1.0,
    },
    Colored {
        name: "Gravel",
        height: |x, y| {
            let (d, id) = cells(x, y, 12, 39);
            stretch(d, 0.0, 0.3) * (0.45 + 0.55 * id)
        },
        colors: &[[40, 36, 32], [110, 102, 94], [160, 150, 140], [214, 208, 200]],
        relief: 1.0,
    },
    Colored {
        name: "Leather",
        height: leather,
        colors: &[[44, 20, 10], [96, 50, 26], [130, 74, 42]],
        relief: 1.0,
    },
    Colored {
        name: "Marble",
        height: marble,
        colors: &[[92, 96, 108], [196, 198, 204], [232, 232, 234], [248, 247, 244]],
        relief: 0.0,
    },
    Colored {
        name: "Old Paper",
        height: |x, y| cloudy(x, y, 3, 3, 6, 91),
        colors: &[[172, 138, 88], [226, 204, 158], [244, 232, 200]],
        relief: 0.4,
    },
    Colored {
        name: "Pine",
        height: wood,
        colors: &[[176, 116, 58], [214, 162, 96], [236, 196, 136]],
        relief: 0.0,
    },
    Colored {
        name: "Sky",
        height: |x, y| stretch(cloudy(x, y, 2, 3, 5, 57), 0.35, 0.8),
        colors: &[[58, 120, 200], [122, 172, 228], [240, 246, 252], [255, 255, 255]],
        relief: 0.0,
    },
    Colored {
        name: "Snakeskin",
        height: |x, y| {
            let spots = cloudy(x, y, 4, 4, 2, 63);
            scales(x, y, 16.0) * (0.45 + 0.55 * stretch(spots, 0.4, 0.6))
        },
        colors: &[[24, 22, 10], [96, 84, 40], [172, 156, 84], [224, 214, 150]],
        relief: 0.0,
    },
    Colored {
        name: "Stained Wood",
        height: wood,
        colors: &[[48, 16, 6], [104, 42, 18], [156, 74, 34]],
        relief: 0.0,
    },
    Colored {
        name: "Stone Wall",
        height: stones,
        colors: &[[50, 46, 42], [104, 98, 92], [146, 138, 128], [184, 176, 164]],
        relief: 1.2,
    },
    Colored {
        name: "Water",
        height: |x, y| {
            let bend = |seed| smooth(x, y, 6, 6, seed) * 14.0;
            stretch(cells(x + bend(1), y + bend(2), 5, 47).0, 0.45, 0.0).powi(2)
        },
        colors: &[[0, 74, 130], [10, 116, 172], [70, 176, 214], [214, 246, 252]],
        relief: 0.0,
    },
];

fn image(pixel: impl Fn(f32, f32) -> Rgba) -> Image {
    let place = |i: i32| ((i % SIDE) as f32 + 0.5, (i / SIDE) as f32 + 0.5);
    let pixels = (0..SIDE * SIDE).map(|i| {
        let (x, y) = place(i);
        pixel(x, y)
    });
    Image::from_pixels(SIDE as u32, SIDE as u32, pixels.collect())
}

/// Surfaces to paint on.
pub fn textures() -> &'static [Arc<Tile>] {
    static ALL: LazyLock<Vec<Arc<Tile>>> = LazyLock::new(|| {
        let tile = |(name, height): &(&str, Height)| {
            let grey = |x, y| (height(x, y).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            Tile::texture(name, image(|x, y| [grey(x, y), grey(x, y), grey(x, y), 255]))
        };
        TEXTURES.iter().map(tile).collect()
    });
    &ALL
}

/// Colourful surfaces.
pub fn patterns() -> &'static [Arc<Tile>] {
    static ALL: LazyLock<Vec<Arc<Tile>>> = LazyLock::new(|| {
        let tile = |p: &Colored| {
            let pixel = |x: f32, y: f32| {
                let height = |x: f32, y: f32| (p.height)(x.rem_euclid(S), y.rem_euclid(S));
                let last = p.colors.len() - 1;
                let at = height(x, y).clamp(0.0, 1.0) * last as f32;
                let i = (at as usize).min(last - 1);
                let shade = if p.relief > 0.0 {
                    let slope = height(x + 1.0, y + 1.0) - height(x - 1.0, y - 1.0);
                    1.0 + (slope * p.relief).clamp(-0.5, 0.5)
                } else {
                    1.0
                };
                // A little grain, so that nothing looks like plastic.
                let grain = (hash(x as i32, y as i32, 5) % 100) as f32 / 100.0 * 6.0 - 3.0;
                let c = |c: usize| {
                    let (a, b) = (p.colors[i][c] as f32, p.colors[i + 1][c] as f32);
                    ((a + (b - a) * (at - i as f32)) * shade + grain).clamp(0.0, 255.0) as u8
                };
                [c(0), c(1), c(2), 255]
            };
            Tile::pattern(p.name, image(pixel))
        };
        PATTERNS.iter().map(tile).collect()
    });
    &ALL
}

const F: StopColor = StopColor::Foreground;
const B: StopColor = StopColor::Background;
const fn c(rgb: u32) -> StopColor {
    StopColor::Rgb([(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8])
}

const OPAQUE: &[(f32, f32)] = &[(0.0, 1.0), (1.0, 1.0)];
type Row = (&'static str, &'static [(f32, StopColor)], &'static [(f32, f32)]);

const GRADIENTS: [Row; 24] = [
    ("Foreground-Background", &[(0.0, F), (1.0, B)], OPAQUE),
    ("Fading Foreground", &[(0.0, F), (1.0, F)], &[(0.0, 1.0), (1.0, 0.0)]),
    ("Fading Background", &[(0.0, B), (1.0, B)], &[(0.0, 1.0), (1.0, 0.0)]),
    ("Black-White", &[(0.0, c(0)), (1.0, c(0xFFFFFF))], OPAQUE),
    (
        "Autumn",
        &[(0.0, c(0x4A1C08)), (0.35, c(0xB5420F)), (0.65, c(0xE89A1C)), (1.0, c(0xF6E27A))],
        OPAQUE,
    ),
    (
        "Candy",
        &[
            (0.0, c(0xFFFFFF)),
            (0.15, c(0xE0142C)),
            (0.35, c(0xE0142C)),
            (0.5, c(0xFFFFFF)),
            (0.65, c(0xE0142C)),
            (0.85, c(0xE0142C)),
            (1.0, c(0xFFFFFF)),
        ],
        OPAQUE,
    ),
    (
        "Chrome",
        &[
            (0.0, c(0x2A1E14)),
            (0.3, c(0x9C7A50)),
            (0.49, c(0xFFF6E4)),
            (0.5, c(0x1C2C48)),
            (0.8, c(0x7CA6D8)),
            (1.0, c(0xF4FAFF)),
        ],
        OPAQUE,
    ),
    (
        "Copper",
        &[(0.0, c(0x3E1508)), (0.4, c(0xC4683C)), (0.6, c(0xFFDCC4)), (1.0, c(0x8A3C1C))],
        OPAQUE,
    ),
    ("Cyan-Magenta-Yellow", &[(0.0, c(0xFFFF)), (0.5, c(0xFF00FF)), (1.0, c(0xFFFF00))], OPAQUE),
    ("Deep Sea", &[(0.0, c(0x000C24)), (0.5, c(0x005A8C)), (1.0, c(0x7CE8E0))], OPAQUE),
    (
        "Fading Spectrum",
        &[
            (0.0, c(0xFF0000)),
            (0.2, c(0xFFFF00)),
            (0.4, c(0x00FF00)),
            (0.6, c(0x00FFFF)),
            (0.8, c(0x0000FF)),
            (1.0, c(0xFF00FF)),
        ],
        &[(0.0, 0.0), (0.2, 1.0), (0.8, 1.0), (1.0, 0.0)],
    ),
    (
        "Fire",
        &[(0.0, c(0x200000)), (0.35, c(0xD01800)), (0.7, c(0xFFB000)), (1.0, c(0xFFFFD0))],
        OPAQUE,
    ),
    ("Forest", &[(0.0, c(0x0A2410)), (0.5, c(0x2E7A32)), (1.0, c(0xC2E08A))], OPAQUE),
    (
        "Gold",
        &[
            (0.0, c(0x6E4604)),
            (0.25, c(0xF0C040)),
            (0.45, c(0xFFF6C8)),
            (0.6, c(0xD49A20)),
            (1.0, c(0x7A4E08)),
        ],
        OPAQUE,
    ),
    ("Ice", &[(0.0, c(0x4C8CC8)), (0.6, c(0xC8ECFC)), (1.0, c(0xFFFFFF))], OPAQUE),
    (
        "Neon Blue",
        &[
            (0.0, c(0x000040)),
            (0.4, c(0x0030FF)),
            (0.5, c(0xE0F0FF)),
            (0.6, c(0x0030FF)),
            (1.0, c(0x000040)),
        ],
        &[(0.0, 0.0), (0.5, 1.0), (1.0, 0.0)],
    ),
    (
        "Neon Pink",
        &[
            (0.0, c(0x400020)),
            (0.4, c(0xFF0090)),
            (0.5, c(0xFFE8F6)),
            (0.6, c(0xFF0090)),
            (1.0, c(0x400020)),
        ],
        &[(0.0, 0.0), (0.5, 1.0), (1.0, 0.0)],
    ),
    ("Purple-Orange", &[(0.0, c(0x4C1C84)), (1.0, c(0xFF9A2E))], OPAQUE),
    ("Red-Green-Blue", &[(0.0, c(0xFF0000)), (0.5, c(0x00FF00)), (1.0, c(0x0000FF))], OPAQUE),
    (
        "Silver",
        &[
            (0.0, c(0x4A4E56)),
            (0.25, c(0xD8DCE2)),
            (0.45, c(0xFFFFFF)),
            (0.6, c(0x9AA0AA)),
            (1.0, c(0x565A64)),
        ],
        OPAQUE,
    ),
    (
        "Spectrum",
        &[
            (0.0, c(0xFF0000)),
            (0.167, c(0xFFFF00)),
            (0.333, c(0x00FF00)),
            (0.5, c(0x00FFFF)),
            (0.667, c(0x0000FF)),
            (0.833, c(0xFF00FF)),
            (1.0, c(0xFF0000)),
        ],
        OPAQUE,
    ),
    (
        "Sunset",
        &[
            (0.0, c(0x10143C)),
            (0.35, c(0x7A2A6C)),
            (0.55, c(0xE8583C)),
            (0.75, c(0xFFB84C)),
            (1.0, c(0x9CC8F0)),
        ],
        OPAQUE,
    ),
    (
        "Transparent Stripe",
        &[(0.0, F), (1.0, F)],
        &[(0.0, 0.0), (0.3, 1.0), (0.7, 1.0), (1.0, 0.0)],
    ),
    ("Violet Haze", &[(0.0, c(0x1E0A3C)), (0.5, c(0x8A4CD0)), (1.0, c(0xF6D8FF))], OPAQUE),
];

pub fn gradients() -> &'static [Arc<Gradient>] {
    static ALL: LazyLock<Vec<Arc<Gradient>>> = LazyLock::new(|| {
        let gradient = |(name, colors, opacities): &Row| {
            Arc::new(Gradient {
                name: (*name).into(),
                colors: colors.iter().map(|(at, c)| Stop::new(*at, *c)).collect(),
                opacities: opacities.iter().map(|(at, o)| Stop::new(*at, *o)).collect(),
            })
        };
        GRADIENTS.iter().map(gradient).collect()
    });
    &ALL
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Neighbours across the edge of a tile must not differ more than inside of it.
    #[test]
    fn tiles_have_no_visible_edges() {
        for tile in textures().iter().chain(patterns()) {
            let at = |x: i32, y: i32| tile.image.get(x % SIDE, y % SIDE).unwrap();
            let step = |a: Rgba, b: Rgba| (0..3).map(|c| a[c].abs_diff(b[c]) as i32).sum::<i32>();
            let column = |x: i32| (0..SIDE).map(|y| step(at(x, y), at(x + 1, y))).sum::<i32>();
            let row = |y: i32| (0..SIDE).map(|x| step(at(x, y), at(x, y + 1))).sum::<i32>();
            for (name, edge, inside) in [
                ("columns", column(SIDE - 1), (0..SIDE - 1).map(column).max()),
                ("rows", row(SIDE - 1), (0..SIDE - 1).map(row).max()),
            ] {
                let inside = inside.unwrap();
                assert!(edge <= inside * 6 / 5 + 100, "{} {name}: {edge}, {inside}", tile.name);
            }
        }
    }

    #[test]
    fn everything_looks_different() {
        for tiles in [textures(), patterns()] {
            for (i, tile) in tiles.iter().enumerate() {
                let first = tile.image.pixels()[0];
                assert!(tile.image.pixels().iter().any(|p| *p != first), "{}", tile.name);
                let twin =
                    |other: &&Arc<Tile>| other.name == tile.name || other.image == tile.image;
                assert!(!tiles[..i].iter().any(|t| twin(&t)), "{}", tile.name);
            }
        }
    }
}
