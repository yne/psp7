//! Repairing photographs and removing noise.

use super::noise::{random, smooth};
use super::*;
use crate::color::{from_hsl, luminance, to_hsl, with_luminance};

pub static ADD_NOISE: Filter = Filter::new(
    "Add Noise",
    &[percent("Noise", 1, 100, 50), choice("Type", &["Random", "Uniform"], 1)],
    Run::Map(|s, v| {
        let (amount, uniform) = (v.part(0), v.i(1) == 1);
        Box::new(move |x, y| {
            let p = s.get(x, y);
            let c = |c: usize| {
                let r = random(x, y, 10 + c as u32);
                if uniform {
                    (p[c] as f32 + (r - 0.5) * 255.0 * amount).clamp(0.0, 255.0) as u8
                } else if random(x, y, 20 + c as u32) < amount {
                    (r * 255.0) as u8
                } else {
                    p[c]
                }
            };
            [c(0), c(1), c(2), p[3]]
        })
    }),
);

/// The values around a pixel, sorted.
fn around(s: &Scene, x: i32, y: i32, c: usize) -> [u8; 9] {
    let mut v = std::array::from_fn(|i| s.get(x + i as i32 % 3 - 1, y + i as i32 / 3 - 1)[c]);
    v.sort_unstable();
    v
}

pub static DESPECKLE: Filter = Filter::new(
    "Despeckle",
    &[],
    Run::Area(
        |_| 1,
        |s, _| {
            s.each(|x, y| {
                let p = s.get(x, y);
                let c = |c: usize| {
                    let v = around(s, x, y, c);
                    // Only values that stand out are replaced.
                    if p[c] == v[0] || p[c] == v[8] { v[4] } else { p[c] }
                };
                [c(0), c(1), c(2), p[3]]
            })
        },
    ),
);

/// The mean of similar pixels nearby. Differences count relative to `spread`.
fn smooth_similar(s: &Scene, radius: i32, spread: f32) -> Image {
    let scale = 1.0 / (spread * spread);
    s.each(|x, y| {
        let p = s.get(x, y);
        let mut sum = [0.0f32; 3];
        let mut total = 0.0;
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                let q = s.get(x + dx, y + dy);
                let d = |c: usize| (q[c] as f32 - p[c] as f32).powi(2);
                let near = 1.0 / (1.0 + (d(0) + d(1) + d(2)) * scale).powi(4);
                let w = near * q[3] as f32;
                (0..3).for_each(|c| sum[c] += q[c] as f32 * w);
                total += w;
            }
        }
        if total == 0.0 {
            return p;
        }
        let c = |c: usize| (sum[c] / total + 0.5) as u8;
        [c(0), c(1), c(2), p[3]]
    })
}

pub static EDGE_PRESERVING_SMOOTH: Filter = Filter::new(
    "Edge Preserving Smooth",
    &[int("Amount of smoothing", 1, 30, 5)],
    Run::Area(
        |v| 1 + v.i(0).min(12) / 2,
        |s, v| smooth_similar(s, 1 + v.i(0).min(12) / 2, 15.0 + v.f(0) * 6.0),
    ),
);

pub static TEXTURE_PRESERVING_SMOOTH: Filter = Filter::new(
    "Texture Preserving Smooth",
    &[int("Amount of correction", 1, 100, 50)],
    Run::Area(
        |_| 3,
        |s, v| {
            let smoothed = smooth_similar(s, 2, 10.0 + v.f(0) * 0.6);
            let luma = s.luma();
            // Structured places keep more of their detail than flat ones.
            s.each(|x, y| {
                let (lx, ly) = (x - s.origin[0], y - s.origin[1]);
                let [dx, dy] = luma.slope(lx, ly);
                let keep = (dx.hypot(dy) * 6.0).min(1.0);
                let amount = v.part(0) * (1.0 - 0.8 * keep);
                let q = smoothed.pixels()[s.index(x, y)];
                mix(s.get(x, y), color::unit(q), amount)
            })
        },
    ),
);

pub static SALT_AND_PEPPER: Filter = Filter::new(
    "Salt and Pepper Filter",
    &[
        int("Speck size", 3, 31, 3).odd().unit(" px"),
        int("Sensitivity to specks", 1, 15, 4),
        toggle("Include all lower speck sizes", true),
        toggle("Aggressive action", false),
    ],
    Run::Area(
        |v| v.i(0),
        |s, v| {
            let mut out = s.image.clone();
            let largest = v.i(0) / 2;
            let first = if v.on(2) { 1 } else { largest };
            let limit = (16 - v.i(1)) as f32 * if v.on(3) { 0.012 } else { 0.03 };
            let mut r = first;
            loop {
                // A speck differs from the median of a window that is too large
                // for it to fill.
                let clean = blur::median(&out, r + 1);
                for (px, new) in out.pixels_mut().iter_mut().zip(clean.pixels()) {
                    let gap = luminance(color::unit(*px)) - luminance(color::unit(*new));
                    if gap.abs() > limit {
                        *px = [new[0], new[1], new[2], px[3]];
                    }
                }
                if r >= largest {
                    return out;
                }
                r = (r * 2).min(largest);
            }
        },
    ),
);

/// Statistics about the visible pixels, taken from a sample of large images.
struct Overview {
    mean: Rgb,
    /// Brightness below which 1 % and 99 % of the pixels lie, and the mean.
    dark: f32,
    bright: f32,
    luma: f32,
    saturation: f32,
}

fn overview(s: &Scene) -> Overview {
    let r = s.area;
    let count = r.width() as usize * r.height() as usize;
    let step = ((count as f32 / 200_000.0).sqrt() as usize).max(1);
    let (mut mean, mut n, mut saturation) = ([0.0f64; 3], 0.0, 0.0);
    let mut levels = [0u32; 256];
    for y in (r.y0..r.y1).step_by(step) {
        for x in (r.x0..r.x1).step_by(step) {
            let p = s.get(x, y);
            if p[3] == 0 {
                continue;
            }
            let c = color::unit(p);
            (0..3).for_each(|i| mean[i] += c[i] as f64);
            levels[(luminance(c) * 255.0) as usize] += 1;
            saturation += color::saturation(c) as f64;
            n += 1.0;
        }
    }
    let n = f64::max(n, 1.0);
    let quantile = |part: f64| {
        let mut seen = 0.0;
        for (i, c) in levels.iter().enumerate() {
            seen += *c as f64;
            if seen >= part * n && seen > 0.0 {
                return i as f32 / 255.0;
            }
        }
        1.0
    };
    let mean = mean.map(|v| (v / n) as f32);
    Overview {
        mean,
        dark: quantile(0.01),
        bright: quantile(0.99),
        luma: luminance(mean),
        saturation: (saturation / n) as f32,
    }
}

/// The colour of a glowing body, relative to daylight.
fn temperature(kelvin: f32) -> Rgb {
    let t = kelvin / 100.0;
    let (r, b) = if t <= 66.0 {
        (255.0, if t <= 19.0 { 0.0 } else { 138.52 * (t - 10.0).ln() - 305.04 })
    } else {
        (329.7 * (t - 60.0).powf(-0.1332), 255.0)
    };
    let g = if t <= 66.0 { 99.47 * t.ln() - 161.12 } else { 288.12 * (t - 60.0).powf(-0.0755) };
    [r, g, b].map(|v| (v / 255.0).clamp(0.05, 1.0))
}

pub static AUTO_COLOR_BALANCE: Filter = Filter::new(
    "Automatic Color Balance",
    &[
        int("Strength", 1, 100, 30),
        toggle("Remove color cast", false),
        int("Temperature", 2500, 9300, 6500).unit(" K"),
    ],
    Run::Map(|s, v| {
        let strength = v.part(0);
        let daylight = temperature(6500.0);
        let light = temperature(v.f(2));
        let mean = overview(s).mean;
        let grey = luminance(mean);
        let gain: Rgb = std::array::from_fn(|c| {
            let warm = light[c] / daylight[c];
            let cast = if v.on(1) { grey / mean[c].max(0.02) } else { 1.0 };
            1.0 + (warm * cast.clamp(0.4, 2.5) - 1.0) * strength
        });
        Box::new(move |x, y| {
            let p = s.get(x, y);
            let c = color::unit(p);
            let new: Rgb = std::array::from_fn(|i| c[i] * gain[i]);
            // Only the colour changes, not the brightness.
            color::with(p, with_luminance(new, luminance(c)))
        })
    }),
);

/// Changes the brightness of a colour while keeping its hue.
fn relight(p: Rgba, f: impl Fn(f32) -> f32) -> Rgba {
    let c = color::unit(p);
    let l = luminance(c);
    let gain = f(l).clamp(0.0, 1.0) / l.max(1e-3);
    color::with(p, with_luminance(c.map(|v| v * gain), f(l).clamp(0.0, 1.0)))
}

pub static AUTO_CONTRAST: Filter = Filter::new(
    "Automatic Contrast Enhancement",
    &[
        choice("Bias", &["Lighter", "Neutral", "Darker"], 1),
        choice("Strength", &["Normal", "Mild"], 1),
        choice("Appearance", &["Flat", "Natural", "Bold"], 1),
    ],
    Run::Map(|s, v| {
        let o = overview(s);
        let bias = [0.6, 0.5, 0.4][v.i(0) as usize];
        let strength = [1.0, 0.5][v.i(1) as usize];
        let curve = [-0.15, 0.1, 0.35][v.i(2) as usize];
        let (low, range) = (o.dark, (o.bright - o.dark).max(0.05));
        let middle = ((o.luma - low) / range).clamp(0.05, 0.95);
        let gamma = (f32::ln(bias) / middle.ln()).clamp(0.5, 2.0);
        Box::new(move |x, y| {
            relight(s.get(x, y), |l| {
                let t = ((l - low) / range).clamp(0.0, 1.0).powf(gamma);
                let bent = t + curve * t * (1.0 - t) * (2.0 * t - 1.0) * 2.0;
                l + (bent - l) * strength
            })
        })
    }),
);

fn is_skin(hsl: [f32; 3]) -> bool {
    (hsl[0] < 0.11 || hsl[0] > 0.96) && hsl[1] > 0.12 && hsl[1] < 0.75
}

pub static AUTO_SATURATION: Filter = Filter::new(
    "Automatic Saturation Enhancement",
    &[
        choice("Bias", &["Less colorful", "Normal", "More colorful"], 1),
        toggle("Skintones present", false),
        choice("Strength", &["Weak", "Normal", "Strong"], 1),
    ],
    Run::Map(|s, v| {
        let goal = [0.22, 0.35, 0.5][v.i(0) as usize];
        let strength = [0.3, 0.6, 1.0][v.i(2) as usize];
        let have = overview(s).saturation;
        let gain = if have < 0.01 { 1.0 } else { (goal / have).clamp(0.4, 2.5) };
        let gain = 1.0 + (gain - 1.0) * strength;
        let skin = v.on(1);
        Box::new(move |x, y| {
            let p = s.get(x, y);
            let [h, sat, l] = to_hsl(color::unit(p));
            let gain = if skin && is_skin([h, sat, l]) { 1.0 + (gain - 1.0) * 0.3 } else { gain };
            // Strong colours change less, so that they do not become garish.
            let new = if gain > 1.0 { sat + (gain - 1.0) * sat * (1.0 - sat) } else { sat * gain };
            color::with(p, from_hsl([h, new.clamp(0.0, 1.0), l]))
        })
    }),
);

pub static DEINTERLACE: Filter = Filter::new(
    "Deinterlace",
    &[choice("Scanlines to retain", &["Odd", "Even"], 0)],
    Run::Area(
        |_| 2,
        |s, v| {
            // The first line counts as odd.
            let keep = v.i(0);
            s.each(|x, y| {
                if (y & 1) == keep {
                    return s.get(x, y);
                }
                // Not every line has a neighbour on both sides.
                let r = s.rect();
                let up = if y > r.y0 { y - 1 } else { y + 1 };
                let down = if y + 1 < r.y1 { y + 1 } else { y - 1 };
                lerp(s.get(x, up), s.get(x, down), 128)
            })
        },
    ),
);

pub static JPEG_ARTIFACT_REMOVAL: Filter = Filter::new(
    "JPEG Artifact Removal",
    &[choice("Strength", &["Low", "Normal", "High", "Maximum"], 1), int("Crispness", 0, 100, 50)],
    Run::Area(
        |_| 9,
        |s, v| {
            let strength = v.i(0) as f32;
            let smooth = smooth_similar(s, 2 + v.i(0) / 2, 10.0 + 10.0 * strength);
            // JPEG compresses blocks of 8 pixels, whose borders become visible.
            let deblocked = s.each(|x, y| {
                let p = smooth.pixels()[s.index(x, y)];
                let near = |v: i32| if v & 7 == 0 { -1 } else { (v & 7 == 7) as i32 };
                let (dx, dy) = (near(x), near(y));
                if dx == 0 && dy == 0 {
                    return p;
                }
                let b = s.rect();
                let (qx, qy) = ((x + dx).clamp(b.x0, b.x1 - 1), (y + dy).clamp(b.y0, b.y1 - 1));
                let q = smooth.pixels()[s.index(qx, qy)];
                let gap = (0..3).map(|c| p[c].abs_diff(q[c])).max().unwrap() as f32;
                if gap < 8.0 + 8.0 * strength { lerp(p, q, 85) } else { p }
            });
            let crisp = Kernel::gaussian(1.0);
            blur::sharpen(&deblocked, &crisp, v.part(1) * 0.6, 3)
        },
    ),
);

pub static MOIRE_REMOVAL: Filter = Filter::new(
    "Moiré Pattern Removal",
    &[int("Fine details", 1, 30, 4), int("Remove bands", 0, 30, 0)],
    Run::Area(
        |v| v.i(0).max(v.i(1)) * 3 + 2,
        |s, v| {
            // The eye mostly sees such patterns as false colours, which can be
            // blurred without losing detail.
            let soft = blur::blur(s.image, &Kernel::gaussian(v.f(0) / 2.0));
            let bands = blur::blur(s.image, &Kernel::gaussian(v.f(1).max(0.1)));
            let fine = blur::average(s.image, &[[1; 5]; 5]);
            s.each(|x, y| {
                let i = s.index(x, y);
                let p = s.get(x, y);
                let l = luminance(color::unit(p));
                let f = luminance(color::unit(fine.pixels()[i]));
                let l = if (l - f).abs() < 0.12 { f } else { l };
                let c = if v.i(1) > 0 { bands.pixels()[i] } else { soft.pixels()[i] };
                color::with(p, with_luminance(color::unit(c), l))
            })
        },
    ),
);

pub static SCRATCH_REMOVAL: Filter = Filter::new(
    "Automatic Small Scratch Removal",
    &[
        toggle("Remove dark scratches", true),
        toggle("Remove light scratches", true),
        choice("Strength", &["Mild", "Normal", "Aggressive"], 1),
        int("Lower contrast limit", 0, 255, 10),
        int("Upper contrast limit", 0, 255, 120),
    ],
    Run::Area(
        |_| 6,
        |s, v| {
            let width = [1, 2, 3][v.i(2) as usize];
            let (low, high) = (v.f(3) / 255.0, v.f(4) / 255.0);
            let l = |x: i32, y: i32| luminance(color::unit(s.get(x, y)));
            s.each(|x, y| {
                let p = s.get(x, y);
                let here = l(x, y);
                let mut best = (0.0, p);
                // Across a scratch, both sides look alike but the middle differs.
                for (dx, dy) in [(1, 0), (0, 1), (1, 1), (1, -1)] {
                    let (dx, dy) = (dx * (width + 1), dy * (width + 1));
                    let (a, b) = (l(x - dx, y - dy), l(x + dx, y + dy));
                    let gap = here - (a + b) / 2.0;
                    let wanted = if gap < 0.0 { v.on(0) } else { v.on(1) };
                    if wanted
                        && gap.abs() > low
                        && gap.abs() < high
                        && (a - b).abs() < gap.abs() * 0.5
                        && gap.abs() > best.0
                    {
                        // Along it, the scratch goes on.
                        let along = (l(x - dy, y + dx) - here).abs();
                        let along = along.max((l(x + dy, y - dx) - here).abs());
                        if along < gap.abs() * 0.6 {
                            let mended = lerp(s.get(x - dx, y - dy), s.get(x + dx, y + dy), 128);
                            best = (gap.abs(), mended);
                        }
                    }
                }
                [best.1[0], best.1[1], best.1[2], p[3]]
            })
        },
    ),
);

pub static CLARIFY: Filter = Filter::new(
    "Clarify",
    &[int("Strength of effect", 1, 20, 2)],
    Run::Area(
        |_| 34,
        |s, v| {
            let luma = s.luma();
            let wide = luma.blurred(10.0);
            let strength = v.f(0) * 0.12;
            let gamma = 1.0 / (1.0 + v.f(0) * 0.25);
            s.each(|x, y| {
                let i = s.index(x, y);
                let local = luma.data[i] - wide.data[i];
                relight(s.get(x, y), |l| l.max(0.0).powf(gamma) + local * strength)
            })
        },
    ),
);

pub static FADE_CORRECTION: Filter = Filter::new(
    "Fade Correction",
    &[int("Amount of correction", 1, 100, 45)],
    Run::Map(|s, v| {
        let amount = v.part(0);
        let o = overview(s);
        let grey = o.luma;
        let gain = o.mean.map(|c| (grey / c.max(0.05)).clamp(0.6, 1.6));
        let (low, range) = (o.dark, (o.bright - o.dark).max(0.1));
        Box::new(move |x, y| {
            let p = s.get(x, y);
            let c = color::unit(p);
            let c: Rgb = std::array::from_fn(|i| {
                let balanced = c[i] * (1.0 + (gain[i] - 1.0) * 0.5);
                (balanced - low) / range
            });
            let l = luminance(c);
            mix(p, c.map(|v| (l + (v - l) * 1.25).clamp(0.0, 1.0)), amount)
        })
    }),
);

pub static MANUAL_COLOR_CORRECTION: Filter = Filter::new(
    "Manual Color Correction",
    &[
        tint("Source color", 0x808080 as f32),
        tint("Target color", 0xA08060 as f32),
        toggle("Preserve lightness", true),
        toggle("Preserve saturation", false),
    ],
    Run::Point(|v| {
        let (from, to) = (to_hsl(v.color(0)), to_hsl(v.color(1)));
        let (keep_light, keep_saturation) = (v.on(2), v.on(3));
        let grey_source = from[1] < 0.02;
        let (source, target) = (v.color(0), v.color(1));
        Box::new(move |p| {
            let c = color::unit(p);
            let old = to_hsl(c);
            let mut new = if grey_source {
                // Greys have no hue to turn, so the difference is added instead.
                to_hsl(std::array::from_fn(|i| {
                    let bend = 4.0 * old[2] * (1.0 - old[2]);
                    (c[i] + (target[i] - source[i]) * bend).clamp(0.0, 1.0)
                }))
            } else {
                let s = old[1] * (to[1] / from[1]).min(4.0);
                let l = old[2] + (to[2] - from[2]) * 4.0 * old[2] * (1.0 - old[2]);
                [(old[0] + to[0] - from[0]).rem_euclid(1.0), s.min(1.0), l.clamp(0.0, 1.0)]
            };
            if keep_light {
                new[2] = old[2];
            }
            if keep_saturation {
                new[1] = old[1];
            }
            color::with(p, from_hsl(new))
        })
    }),
);

/// Works on the red pixels of the selection, so the eyes have to be selected.
pub static RED_EYE_REMOVAL: Filter = Filter::new(
    "Red-eye Removal",
    &[
        int("Sensitivity", 1, 100, 50),
        percent("Pupil lightness", 0, 100, 40),
        tint("Pupil color", 0x202020 as f32),
    ],
    Run::Area(
        |_| 4,
        |s, v| {
            let limit = 2.2 - v.part(0) * 1.6;
            let redness = s.plane(|p| {
                let [r, g, b] = color::unit(p);
                let others = g.max(b).max(0.02);
                ((r / others - limit) * 3.0).clamp(0.0, 1.0) * (r * 4.0).min(1.0)
            });
            let soft = redness.blurred(1.0);
            s.each(|x, y| {
                let p = s.get(x, y);
                let i = s.index(x, y);
                let [_, g, b] = color::unit(p);
                let light = (g + b) / 2.0 * 2.0 * v.part(1);
                let c = v.color(2).map(|c| c * 0.5 + light);
                mix(p, c, redness.data[i].max(soft.data[i]))
            })
        },
    ),
);

/// Uneven paper, for the effects that need some.
pub(super) fn grain(x: i32, y: i32) -> f32 {
    smooth(x as f32 / 3.0, y as f32 / 3.0, 5) * 0.6 + random(x, y, 6) * 0.4
}
