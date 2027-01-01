//! Edge filters and filters defined by the user.
//!
//! The formulas were measured on Paint Shop Pro 7 (see tests/psp.rs).

use super::*;

type Matrix = [[i32; 3]; 3];

/// The weighted sum of the neighbours plus a constant.
fn weigh(s: &Scene, m: Matrix, bias: i32) -> Image {
    s.each(|x, y| {
        let mut sum = [bias; 3];
        for (row, dy) in m.iter().zip(-1..) {
            for (w, dx) in row.iter().zip(-1..) {
                if *w != 0 {
                    let q = s.get(x + dx, y + dy);
                    (0..3).for_each(|c| sum[c] += w * q[c] as i32);
                }
            }
        }
        let [r, g, b] = sum.map(|v| v.clamp(0, 255) as u8);
        [r, g, b, s.get(x, y)[3]]
    })
}

/// The largest or smallest value around each pixel.
fn extreme(s: &Scene, pick: fn(u8, u8) -> u8) -> Image {
    s.each(|x, y| {
        let mut best = s.get(x, y);
        for dy in -1..=1 {
            for dx in -1..=1 {
                let q = s.get(x + dx, y + dy);
                // Invisible colours must not spread.
                if q[3] > 0 || best[3] == 0 {
                    best = std::array::from_fn(|c| pick(best[c], q[c]));
                }
            }
        }
        best
    })
}

const fn matrix(name: &'static str, run: fn(&Scene, &V) -> Image) -> Filter {
    Filter::new(name, &[], Run::Area(|_| 1, run))
}

pub static DILATE: Filter = matrix("Dilate", |s, _| extreme(s, u8::max));
pub static ERODE: Filter = matrix("Erode", |s, _| extreme(s, u8::min));
pub static ENHANCE: Filter =
    matrix("Enhance", |s, _| weigh(s, [[0, -1, 0], [-1, 5, -1], [0, -1, 0]], 0));
pub static ENHANCE_MORE: Filter =
    matrix("Enhance More", |s, _| weigh(s, [[-1, -1, -1], [-1, 9, -1], [-1, -1, -1]], 0));
pub static FIND_ALL: Filter =
    matrix("Find All", |s, _| weigh(s, [[-1, -1, -1], [-1, 8, -1], [-1, -1, -1]], 0));
pub static FIND_HORIZONTAL: Filter =
    matrix("Find Horizontal", |s, _| weigh(s, [[1, 1, 1], [0, 0, 0], [-1, -1, -1]], 0));
pub static FIND_VERTICAL: Filter =
    matrix("Find Vertical", |s, _| weigh(s, [[-1, 0, 1], [-1, 0, 1], [-1, 0, 1]], 0));
pub static EMBOSS: Filter =
    matrix("Emboss", |s, _| weigh(s, [[0, 0, 1], [0, 0, 0], [-1, 0, 0]], 128));

/// Draws a thin line where a channel crosses the middle of its range.
pub static TRACE_CONTOUR: Filter = matrix("Trace Contour", |s, _| {
    s.each(|x, y| {
        let p = s.get(x, y);
        let c = |c: usize| {
            let lowest = [(0, -1), (-1, 0), (1, 0), (0, 1)]
                .iter()
                .map(|(dx, dy)| s.get(x + dx, y + dy)[c])
                .min()
                .unwrap();
            if p[c] >= 128 && lowest < 128 { lowest } else { 255 }
        };
        [c(0), c(1), c(2), p[3]]
    })
});

const CELLS: usize = 49;
/// Seven rows of seven weights, the division factor, the bias and the channels.
const USER_PARAMS: [Param; CELLS + 5] = {
    let mut all = [int("", -99, 99, 0); CELLS + 5];
    all[CELLS / 2].default = 1.0;
    all[CELLS] = int("Division factor", 1, 999, 1);
    all[CELLS + 1] = int("Bias", -255, 255, 0);
    all[CELLS + 2] = toggle("Red", true);
    all[CELLS + 3] = toggle("Green", true);
    all[CELLS + 4] = toggle("Blue", true);
    all
};
pub static USER_DEFINED: Filter = Filter::new(
    "User Defined Filter",
    &USER_PARAMS,
    Run::Area(
        |_| 3,
        |s, v| {
            let weights: Vec<(i32, i32, i32)> = (0..CELLS as i32)
                .map(|i| (i % 7 - 3, i / 7 - 3, v.i(i as usize)))
                .filter(|(.., w)| *w != 0)
                .collect();
            let divisor = v.i(CELLS).max(1);
            s.each(|x, y| {
                let p = s.get(x, y);
                let mut sum = [0; 3];
                for (dx, dy, w) in &weights {
                    let q = s.get(x + dx, y + dy);
                    (0..3).for_each(|c| sum[c] += w * q[c] as i32);
                }
                let c = |c: usize| {
                    if v.on(CELLS + 2 + c) {
                        (sum[c] / divisor + v.i(CELLS + 1)).clamp(0, 255) as u8
                    } else {
                        p[c]
                    }
                };
                [c(0), c(1), c(2), p[3]]
            })
        },
    ),
);
