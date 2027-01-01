//! Compares effects with the output of Paint Shop Pro 7, which is recorded in
//! the folders of tests/psp by tools/psp/run.sh.
//!
//! Recordings are named after the filter and the values of its first settings.
//! With PSP_DUMP=DIR in the environment, our own results are written to DIR.

use engine::codec::{ExportOptions, Format, decode, encode};
use engine::effects::{COLORS, EFFECTS, Effect, Filter, Source, apply, filters};

/// The colours that PSP had when this was recorded.
const FOREGROUND: [u8; 3] = [221, 30, 0];
const BACKGROUND: [u8; 3] = [248, 191, 36];

fn normal(name: &str) -> String {
    name.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_lowercase()
}

fn effect(file: &str) -> Effect {
    let mut words = file.split('_');
    let name = words.next().unwrap();
    let all = [filters(EFFECTS), filters(COLORS)].concat();
    let filter: &'static Filter =
        all.into_iter().find(|f| normal(f.name) == name).unwrap_or_else(|| panic!("{name}?"));
    let mut effect = Effect::new(filter, FOREGROUND, BACKGROUND);
    for (value, word) in effect.values.iter_mut().zip(words) {
        *value = word.parse().unwrap();
    }
    effect
}

/// Compares a folder. `limit` is the highest allowed mean difference, if the
/// effect is supposed to give the same result.
fn compare(folder: &str, limit: impl Fn(&str, &Effect) -> Option<f64>) {
    let dir = format!("{}/tests/psp/{folder}/", env!("CARGO_MANIFEST_DIR"));
    let read = |name: &str| {
        let path = format!("{dir}{name}.bmp");
        decode(&std::fs::read(&path).expect(&path)).expect(&path).0
    };
    let input = read("input");
    let mut failed = Vec::new();
    for job in std::fs::read_to_string(format!("{dir}jobs.txt")).unwrap().lines() {
        let name = job.split(' ').next().unwrap();
        let effect = effect(name);
        let mut source = Source::new(&input, None);
        source.paper = [BACKGROUND[0], BACKGROUND[1], BACKGROUND[2], 255];
        let (area, ours) = apply(&source, &effect);
        assert_eq!(area, input.bounds());
        if let Ok(to) = std::env::var("PSP_DUMP") {
            let image = engine::Image::from_pixels(input.width(), input.height(), ours.clone());
            let options = ExportOptions { format: Format::Bmp, ..Default::default() };
            std::fs::create_dir_all(format!("{to}/{folder}")).unwrap();
            let bytes = encode(&image, &options).unwrap();
            std::fs::write(format!("{to}/{folder}/{name}.bmp"), bytes).unwrap();
        }
        let theirs = read(name);
        assert_eq!(theirs.bounds(), area, "{name}");
        let diffs: Vec<f64> = ours
            .iter()
            .zip(theirs.pixels())
            .flat_map(|(a, b)| [0, 1, 2].map(|c| a[c] as f64 - b[c] as f64))
            .collect();
        let n = diffs.len() as f64;
        let mean = diffs.iter().map(|d| d.abs()).sum::<f64>() / n;
        let bias = diffs.iter().sum::<f64>() / n;
        let max = diffs.iter().fold(0.0f64, |a, d| a.max(d.abs()));
        let limit = limit(effect.name(), &effect);
        println!("{name:34} mean {mean:7.3}  bias {bias:7.2}  max {max:3}  limit {limit:?}");
        if limit.is_some_and(|l| mean > l) {
            failed.push(name.to_string());
        }
    }
    assert!(failed.is_empty(), "too different: {failed:?}");
}

#[test]
fn precise() {
    // PSP computes Gaussians with small integers, whose rounding errors are
    // not worth copying: they darken the image and, for large radii, leave a
    // faint ghost of the original. Unsharp Mask builds on that.
    compare("precise", |name, effect| {
        Some(match name {
            "Gaussian Blur" => 1.0 + 0.2 * effect.values[0] as f64,
            "Unsharp Mask" => 1.0,
            // In the top right corner, PSP does not mirror the image correctly.
            "Median Filter" => 0.01 * (effect.values[0] as f64 - 3.0),
            _ => 0.0,
        })
    });
}

/// Effects whose method is known, so that they have to match.
#[test]
fn colors() {
    compare("colors", |name, _| match name {
        "Hot Wax Coating" => None,
        "Equalize" => Some(3.0),
        _ => Some(1.5),
    });
}

/// The input contains its own coordinates, so this measures by how many pixels
/// the positions differ.
#[test]
fn geometry() {
    compare("geometry", |name, _| match name {
        "Pattern" | "Blinds" | "Wind" => None,
        _ => Some(2.5),
    });
}

/// Many of these only imitate the look, so that numbers mean nothing.
#[test]
fn defaults() {
    compare("defaults", |name, effect| match name {
        "Blur" | "Blur More" | "Soften" | "Soften More" | "Sharpen" | "Sharpen More" => Some(0.0),
        "Dilate" | "Erode" | "Enhance" | "Enhance More" | "Emboss" => Some(0.0),
        "Find All" | "Find Horizontal" | "Find Vertical" => Some(0.0),
        "Average" | "Deinterlace" => Some(0.2),
        "Manual Color Correction" => None,
        _ if effect.filter.is_point() => Some(1.4),
        _ => None,
    });
}
