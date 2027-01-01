//! Randomness that only depends on the position, so that previews and pieces of
//! an image fit together.

pub fn hash(x: i32, y: i32, seed: u32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1)
        ^ (y as u32).wrapping_mul(0x85EB_CA77)
        ^ seed.wrapping_mul(0xC2B2_AE3D);
    h = (h ^ h >> 15).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ h >> 12).wrapping_mul(0x297A_2D39);
    h ^ h >> 15
}

/// 0..1
pub fn random(x: i32, y: i32, seed: u32) -> f32 {
    (hash(x, y, seed) >> 8) as f32 / (1 << 24) as f32
}

/// Smooth noise in 0..1 with one independent value per unit.
pub fn smooth(x: f32, y: f32, seed: u32) -> f32 {
    let (x0, y0) = (x.floor(), y.floor());
    let ease = |t: f32| t * t * (3.0 - 2.0 * t);
    let (fx, fy) = (ease(x - x0), ease(y - y0));
    let (x0, y0) = (x0 as i32, y0 as i32);
    let row = |y: i32| {
        let (a, b) = (random(x0, y, seed), random(x0 + 1, y, seed));
        a + (b - a) * fx
    };
    let (a, b) = (row(y0), row(y0 + 1));
    a + (b - a) * fy
}

/// Several layers of [`smooth`] noise, each finer and weaker. 0..1
pub fn cloudy(x: f32, y: f32, octaves: u32, seed: u32) -> f32 {
    let (mut sum, mut total, mut weight, mut scale) = (0.0, 0.0, 1.0, 1.0);
    for i in 0..octaves {
        sum += smooth(x * scale, y * scale, seed + i) * weight;
        total += weight;
        weight *= 0.5;
        scale *= 2.0;
    }
    sum / total
}

/// Irregular cells of size one: the distance to the nearest border, a number that
/// identifies the cell, and its centre. `regular` 0..=1 makes a square grid.
pub fn cells(x: f32, y: f32, regular: f32, seed: u32) -> (f32, u32, [f32; 2]) {
    let (cx, cy) = (x.floor() as i32, y.floor() as i32);
    let mut best = (f32::MAX, [0.0; 2], 0);
    let mut points = [[0.0f32; 2]; 25];
    for (i, point) in points.iter_mut().enumerate() {
        let (gx, gy) = (cx + i as i32 % 5 - 2, cy + i as i32 / 5 - 2);
        let jitter = |seed| 0.5 + (random(gx, gy, seed) - 0.5) * (1.0 - regular);
        *point = [gx as f32 + jitter(seed), gy as f32 + jitter(seed + 1)];
        let d = (point[0] - x).hypot(point[1] - y);
        if d < best.0 {
            best = (d, *point, hash(gx, gy, seed + 2));
        }
    }
    let [px, py] = best.1;
    let mut border = f32::MAX;
    for q in points {
        let (dx, dy) = (q[0] - px, q[1] - py);
        let length = dx.hypot(dy);
        if length > 1e-6 {
            let (mx, my) = ((q[0] + px) / 2.0 - x, (q[1] + py) / 2.0 - y);
            border = border.min((mx * dx + my * dy) / length);
        }
    }
    (border.max(0.0), best.2, best.1)
}
