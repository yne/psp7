//! Light sources in the image.

use super::noise::{random, smooth};
use super::*;

pub static SUNBURST: Filter = Filter::new(
    "Sunburst",
    &[
        tint("Color", WHITE),
        int("Ray density", 0, 100, 25),
        int("Ray brightness", 0, 100, 50),
        int("Spot brightness", 0, 100, 80),
        percent("Horizontal", 0, 100, 27),
        percent("Vertical", 0, 100, 17),
        int("Circle brightness", 0, 100, 100),
    ],
    Run::Map(|s, v| {
        let r = s.area;
        let (w, h) = (r.width() as f32, r.height() as f32);
        let size = w.max(h);
        let at = [r.x0 as f32 + w * v.part(4), r.y0 as f32 + h * v.part(5)];
        let middle = [r.x0 as f32 + w / 2.0, r.y0 as f32 + h / 2.0];
        let color = v.color(0);
        let (density, rays, spot, circles) = (v.f(1), v.part(2), v.part(3), v.part(6));
        Box::new(move |x, y| {
            let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
            let (dx, dy) = (x - at[0], y - at[1]);
            let d = dx.hypot(dy) / size;
            let turn = dy.atan2(dx) / std::f32::consts::TAU + 0.5;
            let count = 4.0 + density * 3.0;
            // Each ray has its own strength and length.
            let ray = smooth(turn * count, 0.5, 31).powi(3);
            let length = 0.3 + 0.9 * random((turn * count) as i32, 0, 32);
            let mut light = spot * 1.5 * (-d * 2.8).exp();
            light +=
                rays * ray * (1.0 - d / length).max(0.0) * if density > 0.0 { 1.0 } else { 0.0 };
            // Reflections inside of the lens lie on the line through the middle.
            for (place, radius, strength) in
                [(0.45, 0.10, 0.18), (0.8, 0.05, 0.25), (1.35, 0.16, 0.12), (1.8, 0.08, 0.2)]
            {
                let cx = at[0] + (middle[0] - at[0]) * place * 1.2;
                let cy = at[1] + (middle[1] - at[1]) * place * 1.2;
                let d = (x - cx).hypot(y - cy) / size / radius;
                if d < 1.0 {
                    light += circles * 0.4 * strength * (0.4 + 0.6 * d * d);
                }
            }
            light += circles * 0.12 * (-((d - 0.33) * 28.0).powi(2)).exp();
            let p = s.get((x - 0.5) as i32, (y - 0.5) as i32);
            let old = color::unit(p);
            // Like two slides on top of each other, so that it never overflows.
            let light = light.min(1.0);
            color::with(p, std::array::from_fn(|c| 1.0 - (1.0 - old[c]) * (1.0 - color[c] * light)))
        })
    }),
);

const LAMP: usize = 10;
const LIGHT_PARAMS: [Param; 1 + 5 * LAMP] = {
    let mut all = [int("Darkness", 0, 100, 85); 1 + 5 * LAMP];
    let pages = ["Light 1", "Light 2", "Light 3", "Light 4", "Light 5"];
    // Four lights shine from the corners, the last one from above.
    let place = [(-70, -70), (70, -70), (-70, 70), (70, 70), (0, -90)];
    let direction = [135.0, 225.0, 45.0, 315.0, 180.0];
    let mut i = 0;
    while i < 5 {
        let lamp = [
            toggle("On", i < 4),
            tint("Color", WHITE),
            int("Intensity", 0, 100, 40),
            angle("Direction", direction[i]),
            int("Horizontal", -100, 100, place[i].0),
            int("Vertical", -100, 100, place[i].1),
            int("Smoothness", 1, 100, 28),
            int("Scale", 1, 100, 25),
            int("Cone size", 1, 89, 45),
            int("Asymmetry", 0, 1000, 500),
        ];
        let mut k = 0;
        while k < LAMP {
            all[1 + i * LAMP + k] = lamp[k].on(pages[i]);
            k += 1;
        }
        i += 1;
    }
    all
};
pub static LIGHTS: Filter = Filter::new(
    "Lights",
    &LIGHT_PARAMS,
    Run::Map(|s, v| {
        struct Lamp {
            color: Rgb,
            power: f32,
            to: [f32; 2],
            at: [f32; 2],
            soft: f32,
            reach: f32,
            cone: f32,
            squeeze: f32,
        }
        let r = s.area;
        let (w, h) = (r.width() as f32, r.height() as f32);
        let lamps: Vec<Lamp> = (0..5)
            .map(|i| V(&v.0[1 + i * LAMP..][..LAMP]))
            .filter(|v| v.on(0))
            .map(|v| {
                let (sin, cos) = v.f(3).to_radians().sin_cos();
                Lamp {
                    color: v.color(1),
                    power: v.part(2) * 1.1,
                    to: [sin, -cos],
                    at: [
                        r.x0 as f32 + w * (0.5 + v.part(4) / 2.0),
                        r.y0 as f32 + h * (0.5 + v.part(5) / 2.0),
                    ],
                    soft: v.part(6),
                    reach: w.max(h) * v.part(7) * 2.0,
                    cone: v.f(8).to_radians(),
                    squeeze: 0.5 + v.f(9) / 1000.0,
                }
            })
            .collect();
        let dark = 1.0 - v.part(0);
        Box::new(move |x, y| {
            let p = s.get(x, y);
            let mut light = [dark; 3];
            for lamp in &lamps {
                let (dx, dy) = (x as f32 + 0.5 - lamp.at[0], y as f32 + 0.5 - lamp.at[1]);
                let along = dx * lamp.to[0] + dy * lamp.to[1];
                let across = (dx * lamp.to[1] - dy * lamp.to[0]).abs() / lamp.squeeze;
                let off = across.atan2(along) / lamp.cone;
                let edge = ((1.0 - off) / lamp.soft.max(0.01)).clamp(0.0, 1.0);
                let edge = edge * edge * (3.0 - 2.0 * edge);
                let near = 1.0 / (1.0 + (dx.hypot(dy) / lamp.reach.max(1.0)).powi(2));
                (0..3).for_each(|c| light[c] += lamp.color[c] * lamp.power * edge * near);
            }
            let c = color::unit(p);
            color::with(p, std::array::from_fn(|i| c[i] * light[i]))
        })
    }),
);
