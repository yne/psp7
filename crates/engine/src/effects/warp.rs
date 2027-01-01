//! Effects that move pixels to other places.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use super::*;

/// Positions relative to the middle of the area. ±1 is at its edges.
#[derive(Clone, Copy)]
struct Frame {
    center: [f32; 2],
    half: [f32; 2],
}

impl Frame {
    fn of(r: Rect) -> Frame {
        let half = [r.width() as f32 / 2.0, r.height() as f32 / 2.0];
        Frame { center: [r.x0 as f32 + half[0], r.y0 as f32 + half[1]], half }
    }
    /// With the centre moved by percentages of the size.
    fn moved(self, x: f32, y: f32) -> Frame {
        let c = [self.center[0] + x * 2.0 * self.half[0], self.center[1] + y * 2.0 * self.half[1]];
        Frame { center: c, ..self }
    }
    fn to(&self, x: i32, y: i32) -> [f32; 2] {
        let at = |v: i32, k: usize| (v as f32 + 0.5 - self.center[k]) / self.half[k];
        [at(x, 0), at(y, 1)]
    }
    fn from(&self, u: f32, v: f32) -> [f32; 2] {
        [self.center[0] + u * self.half[0], self.center[1] + v * self.half[1]]
    }
}

/// Reads from inside of the area. Everything else shows the background.
fn inside(s: &Scene, [x, y]: [f32; 2]) -> Rgba {
    let r = s.area;
    let within = x >= r.x0 as f32 && y >= r.y0 as f32 && x <= r.x1 as f32 && y <= r.y1 as f32;
    if within { sample(s.image, r, x, y, Outside::Repeat) } else { s.paper }
}

/// Reads from the area as if it was surrounded by mirrors.
fn mirrored(s: &Scene, [x, y]: [f32; 2]) -> Rgba {
    let r = s.area;
    let fold = |v: f32, a: i32, b: i32| {
        let size = (b - a) as f32;
        let t = (v - a as f32).rem_euclid(2.0 * size);
        a as f32 + if t > size { 2.0 * size - t } else { t }
    };
    sample(s.image, r, fold(x, r.x0, r.x1), fold(y, r.y0, r.y1), Outside::Repeat)
}

/// Repeats the edge of the area.
fn near(s: &Scene, [x, y]: [f32; 2]) -> Rgba {
    sample(s.image, s.area, x, y, Outside::Repeat)
}

const EFFECT: Param = percent("Effect", 1, 100, 50);
const DIFFERENCE: Param = percent("Difference", 1, 99, 45);

/// Fitted to the original: 1.12 at 50 % and 1.8 at 100 %.
fn squeeze(t: f32, amount: f32) -> f32 {
    let k = 2.1 * amount.powf(0.85);
    (t * k).atan() / k.atan()
}
fn bulge(t: f32, amount: f32) -> f32 {
    let k = 2.8 * amount.powf(0.9);
    (t * k.atan()).tan() / k
}

pub static CIRCLE: Filter = Filter::new(
    "Circle",
    &[],
    Run::Map(|s, _| {
        let f = Frame::of(s.area);
        let radius = f.half[0].min(f.half[1]) - 1.0;
        Box::new(move |x, y| {
            let [u, v] = f.to(x, y);
            let (a, b) = (u * f.half[0] / radius, v * f.half[1] / radius);
            if a * a + b * b >= 1.0 {
                return s.paper;
            }
            inside(s, f.from(a / (1.0 - b * b).sqrt(), b / (1.0 - a * a).sqrt()))
        })
    }),
);

pub static PENTAGON: Filter = Filter::new(
    "Pentagon",
    &[],
    Run::Map(|s, _| {
        let f = Frame::of(s.area);
        // As large as fits, with one corner at the top.
        let height = 1.0 + (PI / 5.0).cos();
        let width = 2.0 * (TAU / 5.0).sin();
        let radius = (f.half[1] * 2.0 / height).min(f.half[0] * 2.0 / width);
        let top = f.center[1] - radius * height / 2.0;
        Box::new(move |x, y| {
            let down = (y as f32 + 0.5 - top) / radius;
            // Half of the width at the shoulders and at the bottom.
            let (wide, foot) = ((TAU / 5.0).sin(), (PI / 5.0).sin());
            let shoulder = 1.0 - (TAU / 5.0).cos();
            let half = if down < shoulder {
                wide * down / shoulder
            } else {
                wide + (foot - wide) * (down - shoulder) / (height - shoulder)
            };
            let u = (x as f32 + 0.5 - f.center[0]) / (half * radius);
            if !(0.0..height).contains(&down) || u.abs() > 1.0 {
                return s.paper;
            }
            inside(s, f.from(u, down / height * 2.0 - 1.0))
        })
    }),
);

pub static CYLINDER_HORIZONTAL: Filter = Filter::new(
    "Cylinder - Horizontal",
    &[EFFECT],
    Run::Map(|s, v| {
        let (f, amount) = (Frame::of(s.area), v.part(0));
        Box::new(move |x, y| {
            let [u, v] = f.to(x, y);
            near(s, f.from(u, bulge(v, amount)))
        })
    }),
);
pub static CYLINDER_VERTICAL: Filter = Filter::new(
    "Cylinder - Vertical",
    &[EFFECT],
    Run::Map(|s, v| {
        let (f, amount) = (Frame::of(s.area), v.part(0));
        Box::new(move |x, y| {
            let [u, v] = f.to(x, y);
            near(s, f.from(bulge(u, amount), v))
        })
    }),
);
pub static PINCH: Filter = Filter::new(
    "Pinch",
    &[EFFECT],
    Run::Map(|s, v| {
        let (f, amount) = (Frame::of(s.area), v.part(0));
        Box::new(move |x, y| {
            let [u, v] = f.to(x, y);
            near(s, f.from(squeeze(u, amount), squeeze(v, amount)))
        })
    }),
);
pub static PUNCH: Filter = Filter::new(
    "Punch",
    &[EFFECT],
    Run::Map(|s, v| {
        let (f, amount) = (Frame::of(s.area), v.part(0));
        Box::new(move |x, y| {
            let [u, v] = f.to(x, y);
            near(s, f.from(bulge(u, amount), bulge(v, amount)))
        })
    }),
);

pub static PERSPECTIVE_HORIZONTAL: Filter = Filter::new(
    "Perspective - Horizontal",
    &[DIFFERENCE],
    Run::Map(|s, v| {
        let (f, amount) = (Frame::of(s.area), v.part(0));
        Box::new(move |x, y| {
            let [u, v] = f.to(x, y);
            inside(s, f.from(u, v / (1.0 - amount * (u + 1.0) / 2.0)))
        })
    }),
);
pub static PERSPECTIVE_VERTICAL: Filter = Filter::new(
    "Perspective - Vertical",
    &[DIFFERENCE],
    Run::Map(|s, v| {
        let (f, amount) = (Frame::of(s.area), v.part(0));
        Box::new(move |x, y| {
            let [u, v] = f.to(x, y);
            inside(s, f.from(u / (1.0 - amount * (v + 1.0) / 2.0), v))
        })
    }),
);

pub static SKEW: Filter = Filter::new(
    "Skew",
    &[percent("Horizontal", -100, 100, 25), percent("Vertical", -100, 100, 0)],
    Run::Map(|s, v| {
        let (f, across, down) = (Frame::of(s.area), v.part(0), v.part(1));
        Box::new(move |x, y| {
            let [u, v] = f.to(x, y);
            inside(s, f.from(u + v * across, v + u * down))
        })
    }),
);

const CENTER: [Param; 2] =
    [percent("Horizontal center", 0, 100, 50), percent("Vertical center", 0, 100, 50)];

pub static RIPPLE: Filter = Filter::new(
    "Ripple",
    &[int("Amplitude", 0, 100, 10), int("Wavelength", 1, 200, 40), CENTER[0], CENTER[1]],
    Run::Map(|s, v| {
        let c = Frame::of(s.area).moved(v.part(2) - 0.5, v.part(3) - 0.5).center;
        let (height, length) = (v.f(0), v.f(1));
        Box::new(move |x, y| {
            let (dx, dy) = (x as f32 + 0.5 - c[0], y as f32 + 0.5 - c[1]);
            let r = dx.hypot(dy).max(0.01);
            let zoom = 1.0 + height * (TAU * r / length).sin() / r;
            mirrored(s, [c[0] + dx * zoom, c[1] + dy * zoom])
        })
    }),
);

pub static WAVE: Filter = Filter::new(
    "Wave",
    &[
        int("Amplitude", 0, 100, 20).on("Horizontal displacement"),
        int("Wavelength", 1, 200, 50).on("Horizontal displacement"),
        int("Amplitude", 0, 100, 20).on("Vertical displacement"),
        int("Wavelength", 1, 200, 50).on("Vertical displacement"),
    ],
    Run::Map(|s, v| {
        let (a, b) = ([v.f(0), v.f(1)], [v.f(2), v.f(3)]);
        let r = s.area;
        Box::new(move |x, y| {
            let shift = |at: i32, w: [f32; 2]| w[0] * (TAU * at as f32 / w[1]).sin();
            let (dx, dy) = (shift(y - r.y0, a), shift(x - r.x0, b));
            near(s, [x as f32 + 0.5 + dx, y as f32 + 0.5 + dy])
        })
    }),
);

/// Turns most in the middle and not at all from the distance 1 on.
fn whirl(u: f32, v: f32, radians: f32) -> [f32; 2] {
    let t = (1.0 - u.hypot(v)).max(0.0);
    let (sin, cos) = (-radians * t * t).sin_cos();
    [u * cos - v * sin, u * sin + v * cos]
}

pub static TWIRL: Filter = Filter::new(
    "Twirl",
    &[int("Degrees", -720, 720, 180).unit("°")],
    Run::Map(|s, v| {
        let (f, angle) = (Frame::of(s.area), v.f(0).to_radians());
        Box::new(move |x, y| {
            let [u, v] = f.to(x, y);
            let [u, v] = whirl(u, v, angle);
            near(s, f.from(u, v))
        })
    }),
);

pub static CURLY_QS: Filter = Filter::new(
    "CurlyQs",
    &[
        int("Number of columns", 1, 100, 10),
        int("Number of rows", 1, 100, 10),
        toggle("Symmetric", true),
        percent("Size", 1, 100, 100),
        int("Strength", 1, 100, 15),
        toggle("Clockwise", true),
    ],
    Run::Map(|s, v| {
        let rows = if v.on(2) { v.f(0) } else { v.f(1) };
        let r = s.area;
        let cell = [r.width() as f32 / v.f(0), r.height() as f32 / rows];
        let size = v.part(3);
        let turn = v.f(4) / 15.0 * TAU * if v.on(5) { 1.0 } else { -1.0 };
        Box::new(move |x, y| {
            let (px, py) = (x as f32 + 0.5 - r.x0 as f32, y as f32 + 0.5 - r.y0 as f32);
            let (cx, cy) = ((px / cell[0]).floor() + 0.5, (py / cell[1]).floor() + 0.5);
            let half = cell.map(|v| v * size / 2.0);
            let (u, v) = ((px - cx * cell[0]) / half[0], (py - cy * cell[1]) / half[1]);
            let [u, v] = whirl(u, v, turn);
            let x = r.x0 as f32 + cx * cell[0] + u * half[0];
            near(s, [x, r.y0 as f32 + cy * cell[1] + v * half[1]])
        })
    }),
);

const OFFSET: [Param; 2] =
    [percent("Horizontal offset", -100, 100, 0), percent("Vertical offset", -100, 100, 0)];

pub static WARP: Filter = Filter::new(
    "Warp",
    &[OFFSET[0], OFFSET[1], percent("Size", 1, 100, 50), int("Strength", -100, 100, 50)],
    Run::Map(|s, v| {
        let f = Frame::of(s.area);
        let c = f.moved(v.part(0) / 2.0, v.part(1) / 2.0).center;
        let radius = f.half[0].hypot(f.half[1]) * v.part(2);
        // Like a lens. Fitted at a strength of 50, where it is about 2.25.
        let power = 1.0 + v.f(3).abs() / 40.0;
        let power = if v.f(3) < 0.0 { 1.0 / power } else { power };
        Box::new(move |x, y| {
            let (dx, dy) = (x as f32 + 0.5 - c[0], y as f32 + 0.5 - c[1]);
            let t = dx.hypot(dy) / radius;
            if t >= 1.0 {
                return s.get(x, y);
            }
            let zoom = t.max(1e-3).powf(power - 1.0);
            near(s, [c[0] + dx * zoom, c[1] + dy * zoom])
        })
    }),
);

pub static SPIKY_HALO: Filter = Filter::new(
    "Spiky Halo",
    &[
        OFFSET[0].on("Source settings"),
        OFFSET[1].on("Source settings"),
        percent("Radius", 0, 100, 50).on("Source settings"),
        int("Amplitude", 0, 100, 50).on("Ray settings"),
        int("Frequency", 1, 100, 20).on("Ray settings"),
    ],
    Run::Map(|s, v| {
        let f = Frame::of(s.area).moved(v.part(0) / 2.0, v.part(1) / 2.0);
        let (radius, height, count) = (v.part(2), v.part(3), v.f(4));
        Box::new(move |x, y| {
            let [u, v] = f.to(x, y);
            let r = u.hypot(v);
            if r <= radius {
                return s.get(x, y);
            }
            // Triangles around the edge that are pulled outwards.
            let t = (v.atan2(u) / TAU * count).rem_euclid(1.0);
            let spike = 1.0 - (2.0 * t - 1.0).abs();
            let r2 = r - (r - radius) * height * spike * 0.15;
            near(s, f.from(u / r * r2, v / r * r2))
        })
    }),
);

pub static PIXELATE: Filter = Filter::new(
    "Pixelate",
    &[
        int("Block width", 1, 200, 5).unit(" px"),
        int("Block height", 1, 200, 5).unit(" px"),
        toggle("Symmetric", true),
    ],
    Run::Map(|s, v| {
        let (w, h) = (v.i(0), if v.on(2) { v.i(0) } else { v.i(1) });
        let r = s.area;
        let columns = (r.width() + w - 1) / w;
        let rows = (r.height() + h - 1) / h;
        let block = |i: i32| {
            let (x, y) = (r.x0 + i % columns * w, r.y0 + i / columns * h);
            let mut sum = [0.0f64; 4];
            let part = Rect::new(x, y, x + w, y + h).intersect(r);
            for y in part.y0..part.y1 {
                for p in s.image.span(y, part.x0, part.x1) {
                    let p = soften(*p);
                    (0..4).for_each(|c| sum[c] += p[c] as f64);
                }
            }
            let n = part.width() as f64 * part.height() as f64;
            harden(sum.map(|v| (v / n) as f32))
        };
        let blocks: Vec<Rgba> = (0..columns * rows).into_par_iter().map(block).collect();
        Box::new(move |x, y| blocks[((y - r.y0) / h * columns + (x - r.x0) / w) as usize])
    }),
);

pub static WIND: Filter = Filter::new(
    "Wind",
    &[int("Strength", 1, 100, 10), choice("Direction", &["From left", "From right"], 0)],
    Run::Map(|s, v| {
        let reach = v.i(0);
        let step = if v.i(1) == 0 { -1 } else { 1 };
        Box::new(move |x, y| {
            // Bright pixels are blown over darker ones.
            let p = s.get(x, y);
            let mut most = p;
            for i in 1..=reach {
                let from = (x + i * step).clamp(s.area.x0, s.area.x1 - 1);
                let q = s.get(from, y);
                (0..3).for_each(|c| most[c] = most[c].max(q[c]));
            }
            mix(p, color::unit(most), 0.55)
        })
    }),
);

pub static PAGE_CURL: Filter = Filter::new(
    "Page Curl",
    &[
        tint("Back color", WHITE),
        tint("Color", 0xC0C0C0 as f32),
        choice("Corner", &["Top left", "Top right", "Bottom left", "Bottom right"], 3),
        percent("Width", 5, 100, 60),
        percent("Height", 5, 100, 60),
        int("Radius", 1, 200, 40).unit(" px"),
    ],
    Run::Map(|s, v| {
        let r = s.area;
        let (w, h) = (r.width() as f32, r.height() as f32);
        let (left, top) = (v.i(2) % 2 == 0, v.i(2) < 2);
        let (back, page) = (v.color(0), v.color(1));
        // The fold runs between two points on the edges that meet in the corner.
        let (a, b) = (w * v.part(3), h * v.part(4));
        let size = a.hypot(b);
        // Points towards the corner, at a right angle to the fold.
        let to = [b / size, a / size];
        let corner = a * b / size;
        // A thicker roll than the folded part would not close.
        let radius = v.f(5).min(corner / PI);
        Box::new(move |x, y| {
            let u = if left { (r.x1 - 1 - x) as f32 } else { (x - r.x0) as f32 } + 0.5;
            let w0 = if top { (r.y1 - 1 - y) as f32 } else { (y - r.y0) as f32 } + 0.5;
            // The distance behind the fold, in the direction of the corner.
            let d = (u - w) * to[0] + (w0 - h) * to[1] + corner;
            let back_at = |along: f32| {
                // Where this point was before the page was bent.
                let (px, py) = (u + to[0] * (along - d), w0 + to[1] * (along - d));
                px >= 0.0 && py >= 0.0 && px <= w && py <= h
            };
            if d > radius {
                // The shadow of the roll fades out below the page.
                let shade = 1.0 - 0.5 * (1.0 - (d - radius) / radius.max(1.0)).clamp(0.0, 1.0);
                let c = page.map(|c| c * shade);
                return color::with([0, 0, 0, 255], c);
            }
            // The upper half of the roll shows the back of the page.
            let bend = (d / radius).clamp(-1.0, 1.0).asin();
            let along = if d >= 0.0 { radius * (PI - bend) } else { radius * PI - d };
            if along <= corner && back_at(along) {
                let light = if d >= 0.0 {
                    0.55 + 0.45 * (bend * 2.0).cos().max(0.0)
                } else {
                    0.9 + 0.1 * (d / radius).max(-1.0)
                };
                return color::with([0, 0, 0, 255], back.map(|c| c * light));
            }
            if d >= 0.0 {
                let p = near(s, unfold(x, y, radius * bend - d, to, left, top));
                let c = color::unit(p).map(|c| c * (1.0 - 0.35 * (bend / FRAC_PI_2)));
                return color::with(p, c);
            }
            s.get(x, y)
        })
    }),
);

/// Moves a position by `by` pixels towards the folded corner.
fn unfold(x: i32, y: i32, by: f32, to: [f32; 2], left: bool, top: bool) -> [f32; 2] {
    let sign = |other: bool| if other { -1.0 } else { 1.0 };
    [x as f32 + 0.5 + to[0] * by * sign(left), y as f32 + 0.5 + to[1] * by * sign(top)]
}

pub static FEEDBACK: Filter = Filter::new(
    "Feedback",
    &[
        percent("Opacity", 0, 100, 100),
        int("Intensity", 1, 100, 30),
        CENTER[0],
        CENTER[1],
        toggle("Elliptical", false),
    ],
    Run::Map(|s, v| {
        // Each reflection is this much smaller than the one around it.
        let scale = 0.06 + 0.009 * v.f(1);
        let f = Frame::of(s.area);
        let c = f.moved(v.part(2) - 0.5, v.part(3) - 0.5).center;
        let (opacity, round) = (v.part(0), v.on(4));
        Box::new(move |x, y| {
            let mut out = s.get(x, y);
            let mut at = [x as f32 + 0.5, y as f32 + 0.5];
            for _ in 0..40 {
                at = [0, 1].map(|k| c[k] + (at[k] - c[k]) / scale);
                let (u, v) = ((at[0] - f.center[0]) / f.half[0], (at[1] - f.center[1]) / f.half[1]);
                let out_of = if round { u * u + v * v > 1.0 } else { u.abs().max(v.abs()) > 1.0 };
                if out_of {
                    break;
                }
                out = lerp(out, near(s, at), (opacity * 255.0) as u8);
            }
            out
        })
    }),
);

pub static KALEIDOSCOPE: Filter = Filter::new(
    "Kaleidoscope",
    &[
        OFFSET[0].on("Image sector"),
        OFFSET[1].on("Image sector"),
        angle("Rotation angle", 0.0).on("Image sector"),
        int("Scale factor", -100, 100, 0).on("Image sector"),
        int("Number of petals", 2, 100, 10).on("Kaleidoscope"),
        int("Number of orbits", 0, 100, 0).on("Kaleidoscope"),
        int("Radial suction", -100, 100, 0).on("Kaleidoscope"),
    ],
    Run::Map(|s, v| {
        let f = Frame::of(s.area);
        let from = f.moved(v.part(0) / 2.0, v.part(1) / 2.0).center;
        let wedge = PI / v.f(4);
        let (turn, zoom) = (v.f(2).to_radians(), 2f32.powf(-v.f(3) / 50.0));
        // Rings are mirrored too. Two orbits fold the way to the edge four times.
        let ring = if v.i(5) > 0 { f.half[0] / (2.0 * v.f(5)) } else { f32::INFINITY };
        let suction = 2f32.powf(v.f(6) / 50.0);
        let reach = f.half[0].hypot(f.half[1]);
        Box::new(move |x, y| {
            let (dx, dy) = (x as f32 + 0.5 - f.center[0], y as f32 + 0.5 - f.center[1]);
            let a = dy.atan2(dx).rem_euclid(2.0 * wedge);
            let a = if a > wedge { 2.0 * wedge - a } else { a };
            let mut r = dx.hypot(dy);
            if suction != 1.0 {
                r = (r / reach).powf(suction) * reach;
            }
            if ring.is_finite() {
                let t = r.rem_euclid(2.0 * ring);
                r = if t > ring { 2.0 * ring - t } else { t };
            }
            let (sin, cos) = (a + turn).sin_cos();
            mirrored(s, [from[0] + r * zoom * cos, from[1] + r * zoom * sin])
        })
    }),
);

pub static PATTERN: Filter = Filter::new(
    "Pattern",
    &[
        OFFSET[0].on("Image area"),
        OFFSET[1].on("Image area"),
        angle("Rotation angle", 90.0).on("Image area"),
        int("Scale factor", -100, 100, 0).on("Image area"),
        int("Number of columns", 1, 50, 3).on("Pattern"),
        int("Number of rows", 1, 50, 3).on("Pattern"),
        int("Horizontal shift", -100, 100, 0).on("Pattern"),
        int("Vertical shift", -100, 100, 0).on("Pattern"),
    ],
    Run::Map(|s, v| {
        let f = Frame::of(s.area);
        let from = f.moved(v.part(0) / 2.0, v.part(1) / 2.0).center;
        let (sin, cos) = v.f(2).to_radians().sin_cos();
        let zoom = 2f32.powf(-v.f(3) / 50.0);
        let half = [f.half[0] / v.f(4), f.half[1] / v.f(5)];
        let shift = [v.part(6), v.part(7)];
        Box::new(move |x, y| {
            let [u, v] = f.to(x, y);
            // Neighbouring pieces mirror each other, so there are no seams.
            let fold = |t: f32, size: f32, shift: f32| {
                let t = (t / size + shift).rem_euclid(2.0);
                (if t > 1.0 { 2.0 - t } else { t } - 0.5) * size
            };
            let a = fold(u * f.half[0], half[0], shift[0] + 0.5) * zoom;
            let b = fold(v * f.half[1], half[1], shift[1] + 0.5) * zoom;
            mirrored(s, [from[0] + a * cos - b * sin, from[1] + a * sin + b * cos])
        })
    }),
);

pub static ROTATING_MIRROR: Filter = Filter::new(
    "Rotating Mirror",
    &[OFFSET[0], OFFSET[1], angle("Rotation angle", 0.0)],
    Run::Map(|s, v| {
        let c = Frame::of(s.area).moved(v.part(0) / 2.0, v.part(1) / 2.0).center;
        let (sin, cos) = v.f(2).to_radians().sin_cos();
        Box::new(move |x, y| {
            let (dx, dy) = (x as f32 + 0.5 - c[0], y as f32 + 0.5 - c[1]);
            // What is left of the mirror shows the other side.
            let d = dx * cos + dy * sin;
            if d >= 0.0 {
                return s.get(x, y);
            }
            mirrored(s, [c[0] + dx - 2.0 * d * cos, c[1] + dy - 2.0 * d * sin])
        })
    }),
);
