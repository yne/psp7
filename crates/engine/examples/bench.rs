//! Times effects and codecs on a 24 megapixel image: `bench [NAME...]`.
use engine::{Image, codec::*, effects::*};
use std::time::Instant;

fn main() {
    let pixels = (0..6000 * 4000u32).map(|i| {
        let (x, y) = (i % 6000, i / 6000);
        let n = i.wrapping_mul(2654435761) >> 29;
        [(x / 24 + n) as u8, (y / 16 + n) as u8, ((x + y) / 40 + n) as u8, 255]
    });
    let img = Image::from_pixels(6000, 4000, pixels.collect());
    let names: Vec<String> = std::env::args().skip(1).collect();
    let mut effects: Vec<Effect> = [filters(EFFECTS), filters(COLORS)]
        .concat()
        .into_iter()
        .map(|f| Effect::new(f, [0; 3], [255; 3]))
        .collect();
    effects.push(Effect::with(&GAUSSIAN_BLUR, &[100.0]));
    effects.push(Effect::with(&MEDIAN_FILTER, &[31.0]));
    let wanted = |name: &str| names.is_empty() || names.iter().any(|n| n == name);
    for e in effects.iter().filter(|e| wanted(e.name())) {
        let t = Instant::now();
        apply(&Source::new(&img, None), e);
        println!("{:.2} s  {}", t.elapsed().as_secs_f32(), e.name());
    }
    if !names.is_empty() {
        return;
    }
    for format in Format::ALL {
        let t = Instant::now();
        let bytes = encode(&img, &ExportOptions { format, ..Default::default() }).unwrap();
        let encoded = t.elapsed().as_secs_f32();
        let t = Instant::now();
        decode(&bytes).unwrap();
        println!("{format:?}: write {encoded:.2} s, read {:.2} s", t.elapsed().as_secs_f32());
    }
}
