//! Reducing an image to a small palette.

use std::collections::HashMap;

use crate::raster::{Image, Rgba};

pub struct Indexed {
    pub palette: Vec<Rgba>,
    pub indices: Vec<u8>,
}

/// Reduces to at most `max_colors` (2..=256). Images that already have few
/// enough colours are converted without loss.
pub fn quantize(image: &Image, max_colors: usize, dither: bool) -> Indexed {
    let max_colors = max_colors.clamp(2, 256);
    exact(image, max_colors).unwrap_or_else(|| reduce(image, max_colors, dither))
}

/// All invisible pixels count as one colour.
fn normalize(p: Rgba) -> Rgba {
    if p[3] == 0 { [0; 4] } else { p }
}

fn exact(image: &Image, max_colors: usize) -> Option<Indexed> {
    let mut known: HashMap<Rgba, u8> = HashMap::new();
    let mut palette = Vec::new();
    let mut indices = Vec::with_capacity(image.pixels().len());
    let mut last = None;
    for &p in image.pixels() {
        let p = normalize(p);
        let index = match last {
            Some((color, index)) if color == p => index,
            _ => match known.get(&p) {
                Some(&index) => index,
                None if palette.len() == max_colors => return None,
                None => {
                    palette.push(p);
                    known.insert(p, (palette.len() - 1) as u8);
                    (palette.len() - 1) as u8
                }
            },
        };
        last = Some((p, index));
        indices.push(index);
    }
    Some(Indexed { palette, indices })
}

/// Colours are grouped into cells of 5 bits per channel.
const CELLS: usize = 1 << 20;

fn cell(p: Rgba) -> usize {
    p.iter().fold(0, |k, &c| k << 5 | (c >> 3) as usize)
}

#[derive(Clone, Copy)]
struct Bucket {
    color: Rgba,
    count: u64,
}

fn reduce(image: &Image, max_colors: usize, dither: bool) -> Indexed {
    let mut sums = vec![[0u64; 5]; CELLS];
    let mut transparent = false;
    for &p in image.pixels() {
        if p[3] == 0 {
            transparent = true;
            continue;
        }
        let s = &mut sums[cell(p)];
        for c in 0..4 {
            s[c] += p[c] as u64;
        }
        s[4] += 1;
    }
    let buckets: Vec<Bucket> = sums
        .iter()
        .filter(|s| s[4] > 0)
        .map(|s| Bucket { color: std::array::from_fn(|c| (s[c] / s[4]) as u8), count: s[4] })
        .collect();
    drop(sums);

    let mut palette = Vec::new();
    if transparent {
        palette.push([0; 4]);
    }
    let solid_from = palette.len();
    palette.extend(median_cut(buckets, max_colors - solid_from));

    let mut cache = vec![u16::MAX; CELLS];
    let mut nearest = |p: Rgba| -> u8 {
        let slot = &mut cache[cell(p)];
        if *slot == u16::MAX {
            let best =
                palette[solid_from..].iter().enumerate().min_by_key(|(_, q)| distance(p, **q));
            *slot = (best.unwrap().0 + solid_from) as u16;
        }
        *slot as u8
    };

    let width = image.width() as usize;
    let mut indices = Vec::with_capacity(image.pixels().len());
    // Floyd–Steinberg error for this row and the next, in sixteenths, with a
    // spare column on both sides.
    let mut errors = vec![[0i32; 4]; width + 2];
    let mut below = errors.clone();
    for row in image.pixels().chunks_exact(width) {
        below.fill([0; 4]);
        for (x, &p) in row.iter().enumerate() {
            if p[3] == 0 {
                indices.push(0);
                continue;
            }
            if !dither {
                indices.push(nearest(p));
                continue;
            }
            let e = errors[x + 1];
            let want: Rgba = std::array::from_fn(|c| (p[c] as i32 + e[c] / 16).clamp(0, 255) as u8);
            let index = nearest(want);
            indices.push(index);
            let got = palette[index as usize];
            for c in 0..4 {
                let d = want[c] as i32 - got[c] as i32;
                errors[x + 2][c] += d * 7;
                below[x][c] += d * 3;
                below[x + 1][c] += d * 5;
                below[x + 2][c] += d;
            }
        }
        std::mem::swap(&mut errors, &mut below);
    }
    Indexed { palette, indices }
}

fn distance(a: Rgba, b: Rgba) -> i32 {
    // Weighted roughly by how sensitive the eye is to each channel.
    let d = |c: usize, weight: i32| (a[c] as i32 - b[c] as i32).pow(2) * weight;
    d(0, 3) + d(1, 6) + d(2, 1) + d(3, 4)
}

/// Repeatedly splits the group with the largest spread at its median.
fn median_cut(mut buckets: Vec<Bucket>, max_colors: usize) -> Vec<Rgba> {
    // (range of `buckets`, widest channel, priority)
    let measure = |all: &[Bucket], start: usize, end: usize| {
        let group = &all[start..end];
        let spread = |c: usize| {
            let values = group.iter().map(|b| b.color[c]);
            (values.clone().max().unwrap() - values.min().unwrap()) as u64
        };
        let channel = (0..4).max_by_key(|&c| spread(c)).unwrap();
        let count: u64 = group.iter().map(|b| b.count).sum();
        (start, end, channel, spread(channel) * spread(channel) * count)
    };
    let mut groups = vec![measure(&buckets, 0, buckets.len())];
    while groups.len() < max_colors {
        let splittable = groups.iter().enumerate().filter(|(_, g)| g.1 - g.0 > 1);
        let Some((i, _)) = splittable.max_by_key(|(_, g)| g.3) else {
            break;
        };
        let (start, end, channel, _) = groups.swap_remove(i);
        buckets[start..end].sort_unstable_by_key(|b| b.color[channel]);
        let half = buckets[start..end].iter().map(|b| b.count).sum::<u64>() / 2;
        let mut seen = 0;
        let mut split = start + 1;
        for (j, b) in buckets[start..end - 1].iter().enumerate() {
            seen += b.count;
            split = start + j + 1;
            if seen >= half {
                break;
            }
        }
        groups.push(measure(&buckets, start, split));
        groups.push(measure(&buckets, split, end));
    }
    groups
        .iter()
        .map(|g| {
            let group = &buckets[g.0..g.1];
            let count: u64 = group.iter().map(|b| b.count).sum();
            std::array::from_fn(|c| {
                let sum: u64 = group.iter().map(|b| b.color[c] as u64 * b.count).sum();
                ((sum + count / 2) / count) as u8
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient() -> Image {
        let pixels = (0..64 * 64).map(|i| [(i % 64 * 4) as u8, (i / 64 * 4) as u8, 90, 255]);
        Image::from_pixels(64, 64, pixels.collect())
    }

    #[test]
    fn few_colours_are_kept_exactly() {
        let mut img = Image::new(4, 4, [1, 2, 3, 255]);
        img.set(1, 1, [200, 0, 0, 128]);
        img.set(2, 2, [9, 9, 9, 0]);
        let q = quantize(&img, 3, true);
        assert_eq!(q.palette, [[1, 2, 3, 255], [200, 0, 0, 128], [0; 4]]);
        assert_eq!(q.indices[5], 1);
    }

    #[test]
    fn reduces_to_the_requested_size() {
        for n in [2, 16, 256] {
            for dither in [false, true] {
                let q = quantize(&gradient(), n, dither);
                assert_eq!(q.palette.len(), n);
                assert!(q.indices.iter().all(|&i| (i as usize) < n));
            }
        }
    }

    #[test]
    fn many_colours_stay_close() {
        let img = gradient();
        let q = quantize(&img, 256, false);
        for (p, &i) in img.pixels().iter().zip(&q.indices) {
            let got = q.palette[i as usize];
            assert!((0..4).all(|c| p[c].abs_diff(got[c]) < 24), "{p:?} {got:?}");
        }
    }

    #[test]
    fn transparency_gets_its_own_entry() {
        let mut img = gradient();
        img.set(3, 3, [80, 80, 80, 0]);
        let q = quantize(&img, 8, true);
        assert_eq!(q.palette[q.indices[3 * 64 + 3] as usize][3], 0);
        assert_eq!(q.palette.iter().filter(|p| p[3] == 0).count(), 1);
    }
}
