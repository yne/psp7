//! Changing colours: the Colors menu.
//!
//! The formulas were measured on Paint Shop Pro 7 (see tests/psp.rs).

use super::*;
use crate::color::{from_hsl, luminance, to_hsl, with_luminance};
use crate::palette::grey_value;

type Table = [u8; 256];

fn table(f: impl Fn(f32) -> f32) -> Table {
    std::array::from_fn(|i| f(i as f32).clamp(0.0, 255.0) as u8)
}

/// Looks up each channel in its own table.
fn tables(t: [Table; 3]) -> PointFn {
    Box::new(move |[r, g, b, a]| [t[0][r as usize], t[1][g as usize], t[2][b as usize], a])
}

pub static BRIGHTNESS_CONTRAST: Filter = Filter::new(
    "Brightness/Contrast",
    &[int("Brightness", -255, 255, 0), percent("Contrast", -100, 100, 0)],
    Run::Point(|v| {
        let (b, c) = (v.f(0), v.part(1));
        let k = if c > 0.0 { 1.0 / (1.0 - c).max(0.004) } else { 1.0 + c };
        let t = if c == 0.0 { table(|x| x + b) } else { table(|x| (x + b - 127.5) * k + 127.5) };
        tables([t; 3])
    }),
);

const fn channel_mix(page: &'static str, row: usize) -> [Param; 4] {
    [
        percent("Red", -200, 200, if row == 0 { 100 } else { 0 }).on(page),
        percent("Green", -200, 200, if row == 1 { 100 } else { 0 }).on(page),
        percent("Blue", -200, 200, if row == 2 { 100 } else { 0 }).on(page),
        percent("Constant", -200, 200, 0).on(page),
    ]
}
const MIXER: [Param; 13] = {
    let mut all = [toggle("Monochrome", false); 13];
    let pages = ["Red", "Green", "Blue"];
    let mut i = 0;
    while i < 12 {
        all[i] = channel_mix(pages[i / 4], i / 4)[i % 4];
        i += 1;
    }
    all
};
pub static CHANNEL_MIXER: Filter = Filter::new(
    "Channel Mixer",
    &MIXER,
    Run::Point(|v| {
        let rows: [[f32; 4]; 3] =
            std::array::from_fn(|r| std::array::from_fn(|c| v.part(r * 4 + c)));
        let grey = v.on(12);
        Box::new(move |p| {
            let out = |c: usize| {
                let w = &rows[if grey { 0 } else { c }];
                let sum = p[0] as f32 * w[0] + p[1] as f32 * w[1] + p[2] as f32 * w[2];
                // The tolerance makes up for weights that are not exact.
                (sum + w[3] * 255.0 + 0.001).clamp(0.0, 255.0) as u8
            };
            [out(0), out(1), out(2), p[3]]
        })
    }),
);

const BALANCE: [Param; 10] = {
    let mut all = [toggle("Preserve luminosity", true); 10];
    let pages = ["Shadows", "Midtones", "Highlights"];
    let names = ["Cyan – Red", "Magenta – Green", "Yellow – Blue"];
    let mut i = 0;
    while i < 9 {
        all[i] = int(names[i % 3], -100, 100, 0).on(pages[i / 3]);
        i += 1;
    }
    all
};
pub static COLOR_BALANCE: Filter = Filter::new(
    "Color Balance",
    &BALANCE,
    Run::Point(|v| {
        let levels: [[f32; 3]; 3] =
            std::array::from_fn(|tone| std::array::from_fn(|c| v.part(tone * 3 + c)));
        let keep = v.on(9);
        // The midtones bend the curve, the others move its ends.
        let t: [[f32; 256]; 3] = std::array::from_fn(|c| {
            // Without a change of the overall brightness, channels only move
            // relative to each other.
            let [min, max] = [f32::min, f32::max].map(|f| levels[1].into_iter().reduce(f).unwrap());
            let shift = levels[1][c] - if keep { (min + max) / 2.0 } else { 0.0 };
            // Fitted to the original.
            let gamma = (-0.66 * shift + 0.084 * shift * shift).exp();
            std::array::from_fn(|i| {
                let x = i as f32 / 255.0;
                let ends = levels[0][c] * 0.4 * (1.0 - x).powi(2) + levels[2][c] * 0.4 * x * x;
                x.powf(gamma) + ends
            })
        });
        Box::new(move |p| color::with(p, std::array::from_fn(|c| t[c][p[c] as usize])))
    }),
);

/// Points that every curve has.
pub const KNOTS: usize = 5;
const CURVE_PARAMS: [Param; 4 * KNOTS * 2] = {
    let mut all = [int("", 0, 255, 0); 4 * KNOTS * 2];
    let pages = ["RGB", "Red", "Green", "Blue"];
    let mut i = 0;
    while i < all.len() {
        let position = [0, 64, 128, 192, 255][i / 2 % KNOTS];
        all[i] = int(if i % 2 == 0 { "Input" } else { "Output" }, 0, 255, position)
            .on(pages[i / (2 * KNOTS)]);
        i += 1;
    }
    all
};
/// A smooth curve through points, without overshooting them.
pub fn curve(points: &[f32]) -> [f32; 256] {
    let mut p: Vec<[f32; 2]> = points.as_chunks::<2>().0.to_vec();
    p.sort_by(|a, b| a[0].total_cmp(&b[0]));
    p.dedup_by(|a, b| a[0] - b[0] < 1.0);
    let n = p.len();
    if n == 1 {
        return [p[0][1]; 256];
    }
    let step: Vec<f32> = p.windows(2).map(|w| (w[1][1] - w[0][1]) / (w[1][0] - w[0][0])).collect();
    let slope: Vec<f32> = (0..n)
        .map(|i| match i {
            0 => step[0],
            i if i == n - 1 => step[n - 2],
            i if step[i - 1] * step[i] <= 0.0 => 0.0,
            i => 2.0 / (1.0 / step[i - 1] + 1.0 / step[i]),
        })
        .collect();
    std::array::from_fn(|x| {
        let x = (x as f32).clamp(p[0][0], p[n - 1][0]);
        let i = (0..n - 1).rfind(|i| p[*i][0] <= x).unwrap_or(0);
        let width = p[i + 1][0] - p[i][0];
        let t = (x - p[i][0]) / width;
        let (t2, t3) = (t * t, t * t * t);
        (2.0 * t3 - 3.0 * t2 + 1.0) * p[i][1]
            + (t3 - 2.0 * t2 + t) * width * slope[i]
            + (3.0 * t2 - 2.0 * t3) * p[i + 1][1]
            + (t3 - t2) * width * slope[i + 1]
    })
}
pub static CURVES: Filter = Filter::new(
    "Curves",
    &CURVE_PARAMS,
    Run::Point(|v| {
        let c: [[f32; 256]; 4] =
            std::array::from_fn(|c| curve(&v.0[c * KNOTS * 2..(c + 1) * KNOTS * 2]));
        let c = c.map(|c| table(|x| c[x as usize] + 0.5));
        tables([1, 2, 3].map(|i| c[0].map(|v| c[i][v as usize])))
    }),
);

const GAMMA: Param = real("Gamma", 0.1, 7.99, 1.0, 2).log();
pub static GAMMA_CORRECTION: Filter = Filter::new(
    "Gamma Correction",
    &[
        real("Red", 0.1, 5.0, 1.0, 2).log(),
        real("Green", 0.1, 5.0, 1.0, 2).log(),
        real("Blue", 0.1, 5.0, 1.0, 2).log(),
        toggle("Link", true),
    ],
    Run::Point(|v| {
        tables([0, 1, 2].map(|c| {
            let gamma = v.f(if v.on(3) { 0 } else { c });
            table(|x| 255.0 * (x / 255.0).powf(1.0 / gamma) + 0.5)
        }))
    }),
);

pub static HIGHLIGHT_MIDTONE_SHADOW: Filter = Filter::new(
    "Highlight/Midtone/Shadow",
    &[
        percent("Shadow", 0, 100, 0),
        percent("Midtone", 0, 100, 50),
        percent("Highlight", 0, 100, 100),
        choice("Method", &["Linear", "Dynamic"], 0),
    ],
    Run::Point(|v| {
        let (shadow, highlight) = (v.part(0), v.part(2));
        let range = (highlight - shadow).max(0.004);
        let middle = v.part(1).clamp(0.01, 0.99);
        let dynamic = v.on(3);
        let t = table(|x| {
            let x = ((x / 255.0 - shadow) / range).clamp(0.0, 1.0);
            let y = if dynamic {
                x.powf(middle.ln() / 0.5f32.ln())
            } else if x < 0.5 {
                // Straight lines through the new midtone.
                x * 2.0 * middle
            } else {
                middle + (x - 0.5) * 2.0 * (1.0 - middle)
            };
            y * 255.0 + 0.5
        });
        tables([t; 3])
    }),
);

const HSL: [Param; 22] = {
    let mut all = [toggle("Colorize", false); 22];
    let pages = ["Master", "Reds", "Yellows", "Greens", "Cyans", "Blues", "Magentas"];
    let mut i = 0;
    while i < 21 {
        let page = pages[i / 3];
        all[i] = match i % 3 {
            0 => int("Hue", -180, 180, 0).unit("°"),
            1 => int("Saturation", -100, 100, 0),
            _ => int("Lightness", -255, 255, 0),
        }
        .on(page);
        i += 1;
    }
    all
};
pub static HUE_SATURATION_LIGHTNESS: Filter = Filter::new(
    "Hue/Saturation/Lightness",
    &HSL,
    Run::Point(|v| {
        let all: [[f32; 3]; 7] = std::array::from_fn(|i| {
            [v.f(i * 3) / 360.0, v.part(i * 3 + 1), v.f(i * 3 + 2) / 255.0]
        });
        let colorize = v.on(21);
        let ranges = all[1..].iter().any(|r| *r != [0.0; 3]);
        Box::new(move |p| {
            let [h, s, l] = to_hsl(color::unit(p));
            let mut change = all[0];
            if colorize {
                let l = (l + change[2]).clamp(0.0, 1.0);
                let s = (0.5 + change[1] / 2.0).clamp(0.0, 1.0);
                return color::with(p, from_hsl([change[0].rem_euclid(1.0), s, l]));
            }
            if ranges && s > 0.0 {
                // Between two ranges, both count in part.
                let place = h * 6.0;
                let (first, part) = (place as usize % 6, place.fract());
                for (i, w) in [(first, 1.0 - part), ((first + 1) % 6, part)] {
                    (0..3).for_each(|c| change[c] += all[i + 1][c] * w);
                }
            }
            let s = (s + change[1]).clamp(0.0, 1.0);
            let l = (l + change[2]).clamp(0.0, 1.0);
            color::with(p, from_hsl([(h + change[0]).rem_euclid(1.0), s, l]))
        })
    }),
);

const HUE_MAP_PARAMS: [Param; 12] = {
    let names = ["0°", "36°", "72°", "108°", "144°", "180°", "216°", "252°", "288°", "324°"];
    let mut all = [int("Saturation shift", -255, 255, 0); 12];
    all[11] = int("Lightness shift", -255, 255, 0);
    let mut i = 0;
    while i < 10 {
        all[i] = int(names[i], 0, 360, i as i32 * 36).unit("°");
        i += 1;
    }
    all
};
pub static HUE_MAP: Filter = Filter::new(
    "Hue Map",
    &HUE_MAP_PARAMS,
    Run::Point(|v| {
        let shifts: [f32; 10] = std::array::from_fn(|i| v.f(i) - i as f32 * 36.0);
        let (sat, light) = (v.f(10) / 255.0, v.f(11) / 255.0);
        Box::new(move |p| {
            let [h, s, l] = to_hsl(color::unit(p));
            let place = h * 10.0;
            let (i, part) = (place as usize % 10, place.fract());
            let shift = shifts[i] + (shifts[(i + 1) % 10] - shifts[i]) * part;
            let s = if s > 0.0 { (s + sat).clamp(0.0, 1.0) } else { s };
            let h = (h + shift / 360.0).rem_euclid(1.0);
            color::with(p, from_hsl([h, s, (l + light).clamp(0.0, 1.0)]))
        })
    }),
);

const LEVEL_PARAMS: [Param; 20] = {
    let mut all = [GAMMA; 20];
    let pages = ["RGB", "Red", "Green", "Blue"];
    let mut i = 0;
    while i < 20 {
        all[i] = match i % 5 {
            0 => int("Input low", 0, 254, 0),
            1 => GAMMA,
            2 => int("Input high", 1, 255, 255),
            3 => int("Output low", 0, 255, 0),
            _ => int("Output high", 0, 255, 255),
        }
        .on(pages[i / 5]);
        i += 1;
    }
    all
};
pub static LEVELS: Filter = Filter::new(
    "Levels",
    &LEVEL_PARAMS,
    Run::Point(|v| {
        let level = |i: usize| {
            let (low, high) = (v.f(i), v.f(i + 2).max(v.f(i) + 1.0));
            table(|x| {
                let t = ((x - low) / (high - low)).clamp(0.0, 1.0).powf(1.0 / v.f(i + 1));
                v.f(i + 3) + (v.f(i + 4) - v.f(i + 3)) * t + 0.001
            })
        };
        let all = level(0);
        tables([5, 10, 15].map(|i| {
            let own = level(i);
            own.map(|v| all[v as usize])
        }))
    }),
);

pub static RED_GREEN_BLUE: Filter = Filter::new(
    "Red/Green/Blue",
    &[percent("Red", -100, 100, 0), percent("Green", -100, 100, 0), percent("Blue", -100, 100, 0)],
    Run::Point(|v| tables([0, 1, 2].map(|c| table(|x| x * (1.0 + v.part(c)) + 0.5)))),
);

pub static THRESHOLD: Filter = Filter::new(
    "Threshold",
    &[int("Threshold", 1, 255, 128)],
    Run::Point(|v| {
        let limit = v.i(0);
        Box::new(move |p| {
            let v = if grey_value(p) as i32 >= limit { 255 } else { 0 };
            [v, v, v, p[3]]
        })
    }),
);

pub static COLORIZE: Filter = Filter::new(
    "Colorize",
    &[int("Hue", 0, 255, 0), int("Saturation", 0, 255, 0)],
    Run::Point(|v| {
        let (h, s) = (v.f(0) / 255.0, v.f(1) / 255.0);
        Box::new(move |p| {
            let l = p[0].max(p[1]).max(p[2]) as u32 + p[0].min(p[1]).min(p[2]) as u32;
            if s == 0.0 {
                let l = l.div_ceil(2) as u8;
                return [l, l, l, p[3]];
            }
            color::with(p, from_hsl([h, s, l as f32 / 510.0]))
        })
    }),
);

pub static GREY_SCALE: Filter = Filter::new(
    "Grey Scale",
    &[],
    Run::Point(|_| {
        Box::new(|p| {
            let v = grey_value(p);
            [v, v, v, p[3]]
        })
    }),
);

pub static NEGATIVE_IMAGE: Filter = Filter::new(
    "Negative Image",
    &[],
    Run::Point(|_| Box::new(|[r, g, b, a]| [255 - r, 255 - g, 255 - b, a])),
);

pub static POSTERIZE: Filter = Filter::new(
    "Posterize",
    &[int("Levels", 2, 255, 7)],
    Run::Point(|v| {
        let steps = v.i(0) - 1;
        // Equal ranges of values, whose results reach from 0 to 255.
        tables([table(|x| (x as i32 * (steps + 1) / 256 * 255 / steps) as f32); 3])
    }),
);

pub static SOLARIZE: Filter = Filter::new(
    "Solarize",
    &[int("Threshold", 1, 254, 128)],
    Run::Point(|v| {
        let limit = v.f(0);
        tables([table(|x| if x > limit { 255.0 - x } else { x }); 3])
    }),
);

/// How many visible pixels of the selected area have each brightness.
fn brightness(s: &Scene) -> [u32; 256] {
    let r = s.area;
    (r.y0..r.y1)
        .into_par_iter()
        .fold(
            || [0; 256],
            |mut counts, y| {
                for (p, x) in s.image.span(y, r.x0, r.x1).iter().zip(r.x0..) {
                    if p[3] > 0 && s.mask.is_none_or(|m| m.get(x, y) > 0) {
                        counts[grey_value(*p) as usize] += 1;
                    }
                }
                counts
            },
        )
        .reduce(|| [0; 256], |a, b| std::array::from_fn(|i| a[i] + b[i]))
}

/// Gives every colour a new brightness.
fn remap<'a>(s: &'a Scene<'a>, new: [f32; 256]) -> PixelFn<'a> {
    Box::new(move |x, y| {
        let p = s.get(x, y);
        let old = grey_value(p) as usize;
        let shift = new[old] - old as f32;
        let c = color::unit(p);
        if shift.abs() < 0.5 {
            return p;
        }
        color::with(p, with_luminance(c, luminance(c) + shift / 255.0))
    })
}

pub static EQUALIZE: Filter = Filter::new(
    "Equalize",
    &[],
    Run::Map(|s, _| {
        let counts = brightness(s);
        let total = counts.iter().sum::<u32>().max(1) as f32;
        let mut seen = 0.0;
        remap(
            s,
            counts.map(|c| {
                seen += c as f32;
                (seen - c as f32 / 2.0) / total * 255.0
            }),
        )
    }),
);

pub static STRETCH: Filter = Filter::new(
    "Stretch",
    &[],
    Run::Map(|s, _| {
        let counts = brightness(s);
        let low = counts.iter().position(|c| *c > 0).unwrap_or(0) as f32;
        let high = counts.iter().rposition(|c| *c > 0).unwrap_or(255) as f32;
        let range = (high - low).max(1.0);
        remap(s, std::array::from_fn(|i| ((i as f32 - low) / range).clamp(0.0, 1.0) * 255.0))
    }),
);

pub static HISTOGRAM_ADJUSTMENT: Filter = Filter::new(
    "Histogram Adjustment",
    &[
        choice("Edit", &["Luminosity", "Red", "Green", "Blue"], 0),
        int("Low", 0, 254, 0),
        GAMMA,
        int("High", 1, 255, 255),
        int("Midtones", -100, 100, 0),
        int("Output min", 0, 255, 0),
        int("Output max", 0, 255, 255),
    ],
    Run::Map(|s, v| {
        let (low, high) = (v.f(1), v.f(3).max(v.f(1) + 1.0));
        let (gamma, middle) = (1.0 / v.f(2), v.part(4));
        let new: [f32; 256] = std::array::from_fn(|i| {
            let t = ((i as f32 - low) / (high - low)).clamp(0.0, 1.0).powf(gamma);
            // Positive values spread the midtones, negative ones squeeze them.
            let bend = (2.0 * t - 1.0) * t * (1.0 - t) * 2.0 * middle;
            v.f(5) + (v.f(6) - v.f(5)) * (t + bend)
        });
        let channel = v.i(0) as usize;
        if channel == 0 {
            return remap(s, new);
        }
        let t = table(|x| new[x as usize] + 0.5);
        Box::new(move |x, y| {
            let mut p = s.get(x, y);
            p[channel - 1] = t[p[channel - 1] as usize];
            p
        })
    }),
);
