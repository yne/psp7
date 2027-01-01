//! Smoothing, sharpening and median filters.
//!
//! The formulas were measured on Paint Shop Pro 7 (see tests/psp.rs).

use super::*;

pub const MAX_RADIUS: f32 = 100.0;
pub const MAX_APERTURE: u32 = 31;

type Weights = [[i32; 5]; 5];

const BLUR: Weights =
    [[1, 1, 2, 1, 1], [1, 2, 2, 2, 1], [2, 2, 8, 2, 2], [1, 2, 2, 2, 1], [1, 1, 2, 1, 1]];
const SHARPEN: Weights =
    [[0, 0, 0, 0, 0], [0, 0, 1, 0, 0], [0, 1, 0, 1, 0], [0, 0, 1, 0, 0], [0, 0, 0, 0, 0]];
const SHARPEN_MORE: Weights =
    [[1, 1, 1, 1, 1], [1, 2, 2, 2, 1], [1, 2, 0, 2, 1], [1, 2, 2, 2, 1], [1, 1, 1, 1, 1]];

const MEAN_3: Weights =
    [[0, 0, 0, 0, 0], [0, 1, 1, 1, 0], [0, 1, 1, 1, 0], [0, 1, 1, 1, 0], [0, 0, 0, 0, 0]];
const SOFTEN: Weights =
    [[0, 0, 0, 0, 0], [0, 6, 12, 6, 0], [0, 12, 25, 12, 0], [0, 6, 12, 6, 0], [0, 0, 0, 0, 0]];

const RADIUS: Param = real("Radius", 0.1, MAX_RADIUS, 2.0, 1).log().unit(" px");
const APERTURE: Param = int("Filter aperture", 3, MAX_APERTURE as i32, 3).odd();

pub static AVERAGE: Filter = Filter::new(
    "Average",
    &[APERTURE],
    Run::Area(|v| v.i(0) / 2, |s, v| box_mean(s.image, v.i(0) / 2)),
);
pub static BLUR_FILTER: Filter =
    Filter::new("Blur", &[], Run::Area(|_| 2, |s, _| average(s.image, &BLUR)));
pub static BLUR_MORE: Filter =
    Filter::new("Blur More", &[], Run::Area(|_| 2, |s, _| average(s.image, &[[1; 5]; 5])));
pub static GAUSSIAN_BLUR: Filter = Filter::new(
    "Gaussian Blur",
    &[RADIUS],
    Run::Area(
        |v| Kernel::gaussian(v.f(0)).reach() as i32,
        |s, v| blur(s.image, &Kernel::gaussian(v.f(0))),
    ),
);
pub static MOTION_BLUR: Filter = Filter::new(
    "Motion Blur",
    &[angle("Angle", 0.0), int("Intensity", 1, 100, 4).unit(" px")],
    Run::Area(|v| v.i(1) / 2 + 2, motion),
);
pub static SOFTEN_FILTER: Filter =
    Filter::new("Soften", &[], Run::Area(|_| 1, |s, _| average(s.image, &SOFTEN)));
pub static SOFTEN_MORE: Filter =
    Filter::new("Soften More", &[], Run::Area(|_| 1, |s, _| average(s.image, &MEAN_3)));
pub static SHARPEN_FILTER: Filter =
    Filter::new("Sharpen", &[], Run::Area(|_| 2, |s, _| contrast(s.image, &SHARPEN, 6)));
pub static SHARPEN_MORE_FILTER: Filter =
    Filter::new("Sharpen More", &[], Run::Area(|_| 2, |s, _| contrast(s.image, &SHARPEN_MORE, 32)));
/// Differences below the clipping value are left alone.
pub static UNSHARP_MASK: Filter = Filter::new(
    "Unsharp Mask",
    &[RADIUS, int("Strength", 1, 500, 100).unit(" %"), int("Clipping", 0, 100, 5)],
    Run::Area(
        |v| Kernel::gaussian(v.f(0)).reach() as i32,
        |s, v| sharpen(s.image, &Kernel::gaussian(v.f(0)), v.f(1) / 100.0, v.i(2) as u8),
    ),
);
pub static MEDIAN_FILTER: Filter = Filter::new(
    "Median Filter",
    &[APERTURE],
    Run::Area(|v| v.i(0) / 2, |s, v| median(s.image, v.i(0) / 2)),
);

/// The mean of a square window, whose cost does not depend on its size.
pub(super) fn box_mean(src: &Image, r: i32) -> Image {
    let (w, h) = (src.width() as i32, src.height() as i32);
    let weighted = |x: i32, y: i32| {
        let p = src.pixels()[(mirror(y, h) * w + mirror(x, w)) as usize].map(|v| v as u64);
        [p[0] * p[3], p[1] * p[3], p[2] * p[3], p[3]]
    };
    let add = |a: &mut [u64; 4], b: [u64; 4]| (0..4).for_each(|c| a[c] += b[c]);
    let sub = |a: &mut [u64; 4], b: [u64; 4]| (0..4).for_each(|c| a[c] -= b[c]);
    let mut columns = vec![[0u64; 4]; (w + 2 * r) as usize];
    for (x, column) in (-r..w + r).zip(&mut columns) {
        (-r..=r).for_each(|y| add(column, weighted(x, y)));
    }
    let n = ((2 * r + 1) * (2 * r + 1)) as u64;
    let mut out = src.clone();
    for y in 0..h {
        let mut sum = [0; 4];
        columns[..2 * r as usize].iter().for_each(|c| add(&mut sum, *c));
        for x in 0..w {
            add(&mut sum, columns[(x + 2 * r) as usize]);
            let a = sum[3];
            let old = src.pixels()[(y * w + x) as usize];
            let new = if a < n {
                [old[0], old[1], old[2], 0]
            } else {
                [(sum[0] / a) as u8, (sum[1] / a) as u8, (sum[2] / a) as u8, (a / n) as u8]
            };
            out.set(x, y, new);
            sub(&mut sum, columns[x as usize]);
        }
        for (x, column) in (-r..w + r).zip(&mut columns) {
            add(column, weighted(x, y + r + 1));
            sub(column, weighted(x, y - r));
        }
    }
    out
}

/// The mean along a line through every pixel. Zero degrees is upright.
fn motion(s: &Scene, v: &V) -> Image {
    let (sin, cos) = v.f(0).to_radians().sin_cos();
    let n = v.i(1).max(1);
    let offsets: Vec<[f32; 2]> =
        (0..=n).map(|i| i as f32 - n as f32 / 2.0).map(|d| [d * sin, -d * cos]).collect();
    s.each(|x, y| {
        let mut sum = [0.0; 4];
        for [dx, dy] in &offsets {
            let p = soften(s.sample(x as f32 + 0.5 + dx, y as f32 + 0.5 + dy));
            (0..4).for_each(|c| sum[c] += p[c]);
        }
        harden(sum.map(|v| v / offsets.len() as f32))
    })
}

/// One-dimensional blur, applied along both axes.
pub(super) enum Kernel {
    /// Odd number of weights that sum to one.
    Weights(Vec<f32>),
    /// Three identical box blurs, which closely approximate a Gaussian at a
    /// cost that does not depend on the radius. The pixels just outside of the
    /// box count with the weight `edge`, below one.
    Boxes { radius: usize, edge: f32 },
}

impl Kernel {
    /// A Gaussian curve that is lowered a little, so that it reaches zero at
    /// three times the radius.
    pub(super) fn gaussian(radius: f32) -> Kernel {
        let radius = radius.clamp(0.0, MAX_RADIUS);
        if radius < 3.0 {
            let r = (radius * 3.0) as i32;
            let raw: Vec<f32> = (-r..=r)
                .map(|i| (-((i * i) as f32) / (2.0 * radius * radius).max(1e-9)).exp())
                .map(|w| (w - (-4.5f32).exp()).max(0.0))
                .collect();
            let sum: f32 = raw.iter().sum();
            return Kernel::Weights(raw.iter().map(|w| w / sum).collect());
        }
        // The standard deviation of that curve.
        let sigma = radius * 0.958;
        // Give each box a third of the variance. The fractional edge makes the
        // width change smoothly instead of jumping between odd integers.
        let v = sigma * sigma / 3.0;
        let radius = (((12.0 * v + 1.0).sqrt() - 1.0) / 2.0).floor();
        let next = (radius + 1.0) * (radius + 1.0);
        let edge = (2.0 * radius + 1.0) * (radius * (radius + 1.0) - 3.0 * v) / (6.0 * (v - next));
        Kernel::Boxes { radius: radius as usize, edge }
    }

    pub(super) fn reach(&self) -> usize {
        match self {
            Kernel::Weights(w) => w.len() / 2,
            Kernel::Boxes { radius, .. } => 3 * (radius + 1),
        }
    }

    /// Filters `line` in place. Pixels beyond the ends repeat the last one.
    pub(super) fn filter<const N: usize>(
        &self,
        line: &mut Vec<[f32; N]>,
        scratch: &mut Vec<[f32; N]>,
    ) {
        let n = line.len();
        scratch.resize(n, [0.0; N]);
        match self {
            Kernel::Weights(weights) => {
                let r = weights.len() / 2;
                for (x, out) in scratch.iter_mut().enumerate() {
                    let mut acc = [0.0; N];
                    for (k, w) in weights.iter().enumerate() {
                        let p = &line[(x + k).saturating_sub(r).min(n - 1)];
                        for c in 0..N {
                            acc[c] += p[c] * w;
                        }
                    }
                    *out = acc;
                }
                std::mem::swap(line, scratch);
            }
            &Kernel::Boxes { radius: r, edge } => {
                for _ in 0..3 {
                    // f64 keeps the running sum free of visible drift.
                    let mut acc = [0.0f64; N];
                    for k in 0..=2 * r {
                        let p = &line[k.saturating_sub(r).min(n - 1)];
                        for c in 0..N {
                            acc[c] += p[c] as f64;
                        }
                    }
                    let scale = 1.0 / ((2 * r + 1) as f64 + 2.0 * edge as f64);
                    for x in 0..n {
                        let (enter, leave) =
                            (&line[(x + r + 1).min(n - 1)], &line[x.saturating_sub(r)]);
                        let before = &line[x.saturating_sub(r + 1)];
                        for c in 0..N {
                            let sides = (enter[c] + before[c]) as f64 * edge as f64;
                            scratch[x][c] = ((acc[c] + sides) * scale) as f32;
                            acc[c] += enter[c] as f64 - leave[c] as f64;
                        }
                    }
                    std::mem::swap(line, scratch);
                }
            }
        }
    }

    /// Filters all rows and transposes the result, so two calls blur in 2D.
    fn filter_transposed<const N: usize>(&self, src: &[[f32; N]], width: usize) -> Vec<[f32; N]> {
        let height = src.len() / width;
        let mut out = vec![[0.0; N]; src.len()];
        let (mut line, mut scratch) = (Vec::with_capacity(width), Vec::new());
        for (y, row) in src.chunks_exact(width).enumerate() {
            line.clear();
            line.extend_from_slice(row);
            self.filter(&mut line, &mut scratch);
            for (x, p) in line.iter().enumerate() {
                out[x * height + y] = *p;
            }
        }
        out
    }

    pub(super) fn filter_2d<const N: usize>(
        &self,
        src: &[[f32; N]],
        width: usize,
    ) -> Vec<[f32; N]> {
        let height = src.len() / width;
        self.filter_transposed(&self.filter_transposed(src, width), height)
    }
}

/// Premultiplied result, colour in 0..=255·255 and alpha in 0..=255.
fn blur_premultiplied(src: &Image, kernel: &Kernel) -> Vec<[f32; 4]> {
    let premultiplied: Vec<[f32; 4]> = src
        .pixels()
        .iter()
        .map(|p| {
            let a = p[3] as f32;
            [p[0] as f32 * a, p[1] as f32 * a, p[2] as f32 * a, a]
        })
        .collect();
    kernel.filter_2d(&premultiplied, src.width() as usize)
}

pub(super) fn blur(src: &Image, kernel: &Kernel) -> Image {
    let pixels = blur_premultiplied(src, kernel)
        .iter()
        .zip(src.pixels())
        .map(|(p, old)| {
            let a = p[3];
            if a < 0.5 {
                return [old[0], old[1], old[2], 0];
            }
            let c = |v: f32| (v / a + 0.5).clamp(0.0, 255.0) as u8;
            [c(p[0]), c(p[1]), c(p[2]), (a + 0.5).min(255.0) as u8]
        })
        .collect();
    Image::from_pixels(src.width(), src.height(), pixels)
}

/// Pushes colours away from their blurred version. Alpha is left alone.
pub(super) fn sharpen(src: &Image, kernel: &Kernel, strength: f32, clipping: u8) -> Image {
    let pixels = blur_premultiplied(src, kernel)
        .iter()
        .zip(src.pixels())
        .map(|(p, &old)| {
            if p[3] < 0.5 {
                return old;
            }
            let c = |i: usize| {
                let diff = old[i] as f32 - p[i] / p[3];
                if diff.abs() < clipping as f32 {
                    return old[i];
                }
                (old[i] as f32 + diff * strength + 0.5).clamp(0.0, 255.0) as u8
            };
            [c(0), c(1), c(2), old[3]]
        })
        .collect();
    Image::from_pixels(src.width(), src.height(), pixels)
}

/// Calls `f` with the index of every pixel and its 5×5 neighbours, row by row.
/// Beyond the borders, the last pixel repeats.
pub(super) fn neighbours(src: &Image, mut f: impl FnMut(usize, [&[Rgba; 5]; 5]) -> Rgba) -> Image {
    let (w, h) = (src.width() as usize, src.height() as usize);
    let padded: Vec<Rgba> = src
        .pixels()
        .chunks_exact(w)
        .flat_map(|row| {
            let (first, last) = (row[0], row[w - 1]);
            [first; 2].into_iter().chain(row.iter().copied()).chain([last; 2])
        })
        .collect();
    let mut out = Vec::with_capacity(w * h);
    for y in 0..h {
        let rows: [&[Rgba]; 5] = std::array::from_fn(|j| {
            let y = (y + j).saturating_sub(2).min(h - 1);
            &padded[y * (w + 4)..][..w + 4]
        });
        for x in 0..w {
            out.push(f(y * w + x, rows.map(|row| row[x..x + 5].try_into().unwrap())));
        }
    }
    Image::from_pixels(src.width(), src.height(), out)
}

/// Weighted mean, rounded down.
pub(super) fn average(src: &Image, weights: &Weights) -> Image {
    let total: i32 = weights.iter().flatten().sum();
    neighbours(src, |i, near| {
        let mut sum = [0i32; 4];
        for (row, weights) in near.iter().zip(weights) {
            for (p, w) in row.iter().zip(weights) {
                let a = w * p[3] as i32;
                for c in 0..3 {
                    sum[c] += a * p[c] as i32;
                }
                sum[3] += a;
            }
        }
        let [r, g, b, a] = sum;
        if a < total {
            let old = src.pixels()[i];
            return [old[0], old[1], old[2], 0];
        }
        [(r / a) as u8, (g / a) as u8, (b / a) as u8, (a / total) as u8]
    })
}

/// Adds the weighted differences to the neighbours, divided by `divisor` and
/// rounded down. Alpha is left alone, and transparent neighbours do not count.
fn contrast(src: &Image, weights: &Weights, divisor: i32) -> Image {
    let divisor = divisor * 255;
    neighbours(src, |i, near| {
        let old = src.pixels()[i];
        let mut sum = [0i32; 3];
        for (row, weights) in near.iter().zip(weights) {
            for (p, w) in row.iter().zip(weights) {
                let a = w * p[3] as i32;
                for c in 0..3 {
                    sum[c] += a * (old[c] as i32 - p[c] as i32);
                }
            }
        }
        let c = |c: usize| (old[c] as i32 + sum[c].div_euclid(divisor)).clamp(0, 255) as u8;
        [c(0), c(1), c(2), old[3]]
    })
}

/// Histogram that keeps track of its median (Huang's algorithm).
struct Histogram {
    bins: [u32; 256],
    total: u32,
    median: usize,
    below: u32,
}

impl Histogram {
    fn new() -> Self {
        Self { bins: [0; 256], total: 0, median: 0, below: 0 }
    }
    fn add(&mut self, v: u8) {
        self.bins[v as usize] += 1;
        self.total += 1;
        self.below += ((v as usize) < self.median) as u32;
    }
    fn remove(&mut self, v: u8) {
        self.bins[v as usize] -= 1;
        self.total -= 1;
        self.below -= ((v as usize) < self.median) as u32;
    }
    fn median(&mut self) -> Option<u8> {
        if self.total == 0 {
            return None;
        }
        let rank = self.total / 2;
        while self.below > rank {
            self.median -= 1;
            self.below -= self.bins[self.median];
        }
        while self.below + self.bins[self.median] <= rank {
            self.below += self.bins[self.median];
            self.median += 1;
        }
        Some(self.median as u8)
    }
}

/// Position inside of `0..n` after mirroring at the first and last pixel.
pub(super) fn mirror(i: i32, n: i32) -> i32 {
    let period = (2 * (n - 1)).max(1);
    let i = i.rem_euclid(period);
    i.min(period - i).min(n - 1)
}

/// Each channel is filtered separately. Fully transparent pixels have no
/// meaningful colour and only count towards alpha.
pub(super) fn median(src: &Image, r: i32) -> Image {
    let (w, h) = (src.width() as i32, src.height() as i32);
    let mut out = src.clone();
    for y in 0..h {
        let mut hist = [(); 4].map(|_| Histogram::new());
        let rows: Vec<&[Rgba]> = (y - r..=y + r).map(|y| src.span(mirror(y, h), 0, w)).collect();
        let column = |hist: &mut [Histogram; 4], x: i32, add: bool| {
            let x = mirror(x, w) as usize;
            for row in &rows {
                let p = row[x];
                for c in 0..4 {
                    if c == 3 || p[3] > 0 {
                        if add { hist[c].add(p[c]) } else { hist[c].remove(p[c]) }
                    }
                }
            }
        };
        for x in -r..r {
            column(&mut hist, x, true);
        }
        for x in 0..w {
            column(&mut hist, x + r, true);
            let old = src.pixels()[(y * w + x) as usize];
            let px = std::array::from_fn(|c| hist[c].median().unwrap_or(old[c]));
            out.set(x, y, px);
            column(&mut hist, x - r, false);
        }
    }
    out
}

/// Blurs a single channel.
pub(super) fn blur_plane(plane: &[f32], width: usize, radius: f32) -> Vec<f32> {
    if radius < 0.1 {
        return plane.to_vec();
    }
    let src: Vec<[f32; 1]> = plane.iter().map(|v| [*v]).collect();
    Kernel::gaussian(radius).filter_2d(&src, width).iter().map(|v| v[0]).collect()
}

/// Gaussian blur of a selection mask. Only `area` is updated.
pub(crate) fn blur_mask(data: &mut [u8], width: u32, height: u32, area: Rect, sigma: f32) {
    let kernel = Kernel::gaussian(sigma);
    let area = area.intersect(Rect::new(0, 0, width as i32, height as i32));
    if area.is_empty() {
        return;
    }
    let row = |y: i32| {
        let start = y as usize * width as usize;
        start + area.x0 as usize..start + area.x1 as usize
    };
    let mut src = Vec::with_capacity(area.width() as usize * area.height() as usize);
    for y in area.y0..area.y1 {
        src.extend(data[row(y)].iter().map(|&v| [v as f32]));
    }
    let out = kernel.filter_2d(&src, area.width() as usize);
    for (y, line) in (area.y0..area.y1).zip(out.chunks_exact(area.width() as usize)) {
        for (d, s) in data[row(y)].iter_mut().zip(line) {
            *d = (s[0] + 0.5) as u8;
        }
    }
}
