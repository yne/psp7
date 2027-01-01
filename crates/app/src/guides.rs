//! Rulers, grid and guides.

use eframe::egui::{self, Align2, Color32, FontId, Painter, Rect, Stroke, Ui, pos2, vec2};

use crate::canvas::Transform;
use crate::preferences::shade;

/// Thickness of the rulers.
pub const RULER: f32 = 18.0;

/// What the View menu switches.
#[derive(Clone, Debug, PartialEq)]
pub struct ViewOptions {
    pub status_bar: bool,
    pub rulers: bool,
    pub grid: bool,
    pub guides: bool,
    pub snap_to_grid: bool,
    pub snap_to_guides: bool,
    pub palette_transparency: bool,
    /// Distance of the grid lines in pixels, across and down.
    pub spacing: [u32; 2],
    pub grid_color: [u8; 3],
    pub guide_color: [u8; 3],
    /// How close something must be to snap, in image pixels.
    pub influence: u32,
}

impl Default for ViewOptions {
    fn default() -> Self {
        Self {
            status_bar: true,
            rulers: false,
            grid: false,
            guides: false,
            snap_to_grid: false,
            snap_to_guides: false,
            palette_transparency: true,
            spacing: [10, 10],
            grid_color: [128, 128, 128],
            guide_color: [0, 128, 255],
            influence: 8,
        }
    }
}

/// A line across the image.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Guide {
    /// 0 for a vertical line at an x position, 1 for a horizontal one.
    pub axis: usize,
    pub at: f32,
}

/// Moves a point to the closest line, if one is near.
pub fn snap(p: [f32; 2], o: &ViewOptions, guides: &[Guide]) -> [f32; 2] {
    let mut out = p;
    for axis in 0..2 {
        let mut best = o.influence as f32;
        let mut consider = |at: f32| {
            if (at - p[axis]).abs() <= best {
                best = (at - p[axis]).abs();
                out[axis] = at;
            }
        };
        if o.snap_to_grid {
            let size = o.spacing[axis] as f32;
            consider((p[axis] / size).round() * size);
        }
        if o.snap_to_guides {
            guides.iter().filter(|g| g.axis == axis).for_each(|g| consider(g.at));
        }
    }
    out
}

fn rgb([r, g, b]: [u8; 3]) -> Color32 {
    Color32::from_rgb(r, g, b)
}

pub fn paint_grid(painter: &Painter, image: Rect, t: Transform, o: &ViewOptions) {
    let visible = painter.clip_rect().intersect(image);
    let line = Stroke::new(1.0, rgb(o.grid_color).gamma_multiply(0.7));
    for axis in 0..2 {
        // Denser lines would hide the image.
        let mut step = o.spacing[axis].max(1) as f32;
        while step * t.scale < 4.0 {
            step *= 2.0;
        }
        let first = (t.to_image(visible.min)[axis] / step).ceil() as i32;
        let last = (t.to_image(visible.max)[axis] / step).floor() as i32;
        for i in first..=last {
            let mut p = [0.0; 2];
            p[axis] = i as f32 * step;
            let at = t.point(p);
            if axis == 0 {
                painter.vline(at.x, visible.y_range(), line);
            } else {
                painter.hline(visible.x_range(), at.y, line);
            }
        }
    }
}

pub fn paint_guides(painter: &Painter, t: Transform, o: &ViewOptions, guides: &[Guide]) {
    let clip = painter.clip_rect();
    for guide in guides {
        let at = t.point([guide.at; 2]);
        let line = Stroke::new(1.0, rgb(o.guide_color));
        if guide.axis == 0 {
            painter.vline(at.x, clip.y_range(), line);
        } else {
            painter.hline(clip.x_range(), at.y, line);
        }
    }
}

/// Draws both rulers around `view`, which they touch at the top and left.
pub fn paint_rulers(
    ui: &Ui,
    view: Rect,
    t: Transform,
    pointer: Option<[f32; 2]>,
    o: &ViewOptions,
    guides: &[Guide],
) {
    let outer = Rect::from_min_max(view.min - vec2(RULER, RULER), view.max);
    let painter = ui.painter();
    let (paper, dark) = (shade(ui, 255, 25), shade(ui, 90, 170));
    // A round number of pixels that leaves space for the labels.
    let steps = [1.0, 2.0, 5.0, 10.0, 20.0, 25.0, 50.0];
    let steps = (0..4).flat_map(|i| steps.map(|s| s * 100f32.powi(i)));
    let step = steps.into_iter().find(|s| s * t.scale >= 50.0).unwrap_or(1e6);
    let bars = [
        Rect::from_min_max(pos2(view.left(), outer.top()), view.right_top()),
        Rect::from_min_max(pos2(outer.left(), view.top()), view.left_bottom()),
    ];
    painter.rect_filled(Rect::from_min_size(outer.min, vec2(RULER, RULER)), 0, paper);
    for (axis, bar) in bars.into_iter().enumerate() {
        let painter = painter.with_clip_rect(bar);
        painter.rect_filled(bar, 0, paper);
        let tick = |at: f32, length: f32, color: Color32| {
            let line = Stroke::new(1.0, color);
            let at = t.point([at; 2]);
            if axis == 0 {
                painter.vline(at.x, bar.bottom() - length..=bar.bottom(), line);
            } else {
                painter.hline(bar.right() - length..=bar.right(), at.y, line);
            }
        };
        let small = step / 10.0;
        let first = (t.to_image(bar.min)[axis] / small).floor() as i32;
        let last = (t.to_image(bar.max)[axis] / small).ceil() as i32;
        for i in first..=last {
            let at = i as f32 * small;
            if i % 10 != 0 {
                tick(at, if i % 5 == 0 { 7.0 } else { 4.0 }, dark);
                continue;
            }
            tick(at, RULER, dark);
            let place = t.point([at; 2]);
            let text = format!("{}", at.round());
            let font = FontId::proportional(9.0);
            if axis == 0 {
                let place = pos2(place.x + 2.0, bar.top());
                painter.text(place, Align2::LEFT_TOP, text, font, dark);
            } else {
                // Digits below each other, as in the original.
                for (i, digit) in text.chars().enumerate() {
                    let place = pos2(bar.left() + 2.0, place.y + 1.0 + i as f32 * 8.0);
                    painter.text(place, Align2::LEFT_TOP, digit, font.clone(), dark);
                }
            }
        }
        if o.guides {
            for guide in guides.iter().filter(|g| g.axis == axis) {
                let at = t.point([guide.at; 2]);
                let middle =
                    if axis == 0 { pos2(at.x, bar.center().y) } else { pos2(bar.center().x, at.y) };
                let size = if axis == 0 { vec2(5.0, RULER) } else { vec2(RULER, 5.0) };
                painter.rect_filled(Rect::from_center_size(middle, size), 0, rgb(o.guide_color));
            }
        }
        if let Some(p) = pointer {
            tick(p[axis], RULER, Color32::RED);
        }
    }
    let line = Stroke::new(1.0, dark);
    painter.rect_stroke(view, 0, line, egui::StrokeKind::Outside);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapping_prefers_the_closest_line() {
        let mut o = ViewOptions { spacing: [20, 10], influence: 4, ..Default::default() };
        let guides = [Guide { axis: 0, at: 23.0 }];
        assert_eq!(snap([22.0, 14.0], &o, &guides), [22.0, 14.0]);
        o.snap_to_grid = true;
        assert_eq!(snap([22.0, 14.0], &o, &guides), [20.0, 10.0]);
        assert_eq!(snap([26.0, 15.0], &o, &guides), [26.0, 15.0]);
        o.snap_to_guides = true;
        assert_eq!(snap([22.0, 14.0], &o, &guides), [23.0, 10.0]);
        assert_eq!(snap([26.0, 15.0], &o, &guides), [23.0, 15.0]);
    }
}
