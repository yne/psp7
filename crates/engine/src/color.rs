//! Colour models. Values are in 0..=1 unless noted otherwise.

pub type Rgb = [f32; 3];

pub fn unit(p: [u8; 4]) -> Rgb {
    [p[0], p[1], p[2]].map(|v| v as f32 / 255.0)
}

pub fn byte(v: f32) -> u8 {
    (v * 255.0 + 0.5).clamp(0.0, 255.0) as u8
}

/// Replaces the colour of `p` and keeps its alpha.
pub fn with(p: [u8; 4], c: Rgb) -> [u8; 4] {
    [byte(c[0]), byte(c[1]), byte(c[2]), p[3]]
}

pub fn luminance(c: Rgb) -> f32 {
    c[0] * 0.299 + c[1] * 0.587 + c[2] * 0.114
}

pub fn saturation(c: Rgb) -> f32 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}

/// Shifts a colour to the given luminance, desaturating it when necessary.
pub fn with_luminance(c: Rgb, to: f32) -> Rgb {
    let d = to - luminance(c);
    let c = c.map(|v| v + d);
    let l = luminance(c);
    let (min, max) = (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
    if min < 0.0 {
        return c.map(|v| l + (v - l) * l / (l - min));
    }
    if max > 1.0 {
        return c.map(|v| l + (v - l) * (1.0 - l) / (max - l));
    }
    c
}

/// Gives `c` the same distance between channels as `like`.
pub fn with_saturation(c: Rgb, like: Rgb) -> Rgb {
    let (min, spread) = (c[0].min(c[1]).min(c[2]), saturation(c));
    if spread == 0.0 {
        return [0.0; 3];
    }
    let s = saturation(like);
    c.map(|v| (v - min) / spread * s)
}

/// Hue in 0..1, saturation and lightness.
pub fn to_hsl(c: Rgb) -> [f32; 3] {
    let (max, min) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
    let l = (max + min) / 2.0;
    let d = max - min;
    if d <= 1e-6 {
        return [0.0, 0.0, l];
    }
    let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
    let h = if max == c[0] {
        (c[1] - c[2]) / d
    } else if max == c[1] {
        (c[2] - c[0]) / d + 2.0
    } else {
        (c[0] - c[1]) / d + 4.0
    };
    [(h / 6.0).rem_euclid(1.0), s, l]
}

pub fn from_hsl([h, s, l]: [f32; 3]) -> Rgb {
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    [1.0 / 3.0, 0.0, -1.0 / 3.0].map(|shift| {
        let t = (h + shift).rem_euclid(1.0);
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    })
}

/// Cyan, magenta, yellow and black, with as much black as possible.
pub fn to_cmyk(c: Rgb) -> [f32; 4] {
    let k = 1.0 - c[0].max(c[1]).max(c[2]);
    if k >= 1.0 {
        return [0.0, 0.0, 0.0, 1.0];
    }
    let ink = |v: f32| (1.0 - v - k) / (1.0 - k);
    [ink(c[0]), ink(c[1]), ink(c[2]), k]
}

pub fn from_cmyk([c, m, y, k]: [f32; 4]) -> Rgb {
    [c, m, y].map(|v| (1.0 - v) * (1.0 - k))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn models_convert_back_and_forth() {
        for i in 0..4096u32 {
            let c = [i / 256, i / 16 % 16, i % 16].map(|v| v as f32 / 15.0);
            for back in [from_hsl(to_hsl(c)), from_cmyk(to_cmyk(c))] {
                assert!((0..3).all(|k| (back[k] - c[k]).abs() < 1e-4), "{c:?} {back:?}");
            }
        }
    }
}
