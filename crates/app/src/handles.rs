//! The frame with handles that the Crop and Deformation tools show.

use eframe::egui::{Color32, CursorIcon, Modifiers, Painter, Pos2, Rect, Stroke, StrokeKind, Vec2};

use crate::canvas::Transform;

/// Corners in image pixels, clockwise from the top left.
pub type Quad = [[f32; 2]; 4];

/// The part of a frame that is being dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    Corner(usize),
    /// Between a corner and the next one: top, right, bottom and left.
    Edge(usize),
    Inside,
    Rotate,
}

impl Grip {
    pub fn cursor(self) -> CursorIcon {
        match self {
            Grip::Corner(0 | 2) => CursorIcon::ResizeNwSe,
            Grip::Corner(_) => CursorIcon::ResizeNeSw,
            Grip::Edge(0 | 2) => CursorIcon::ResizeVertical,
            Grip::Edge(_) => CursorIcon::ResizeHorizontal,
            Grip::Inside => CursorIcon::Move,
            Grip::Rotate => CursorIcon::Alias,
        }
    }
}

fn add(a: [f32; 2], b: [f32; 2], amount: f32) -> [f32; 2] {
    [a[0] + b[0] * amount, a[1] + b[1] * amount]
}
fn minus(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    add(a, b, -1.0)
}
fn length(a: [f32; 2]) -> f32 {
    a[0].hypot(a[1])
}
fn middle(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
}
fn center(q: &Quad) -> [f32; 2] {
    middle(middle(q[0], q[2]), middle(q[1], q[3]))
}

pub fn rect_quad([x0, y0, x1, y1]: [i32; 4]) -> Quad {
    let [x0, y0, x1, y1] = [x0, y0, x1, y1].map(|v| v as f32);
    [[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
}

pub fn is_inside(q: &Quad, p: [f32; 2]) -> bool {
    let side = |i: usize| {
        let (a, b) = (q[i], q[(i + 1) % 4]);
        (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
    };
    let sides = [0, 1, 2, 3].map(side);
    sides.iter().all(|s| *s >= 0.0) || sides.iter().all(|s| *s <= 0.0)
}

/// Where the handles are, the most important ones first.
fn handles(q: &Quad, rotatable: bool) -> Vec<(Grip, [f32; 2])> {
    let mut all: Vec<_> = (0..4).map(|i| (Grip::Corner(i), q[i])).collect();
    all.extend((0..4).map(|i| (Grip::Edge(i), middle(q[i], q[(i + 1) % 4]))));
    if rotatable {
        all.push((Grip::Rotate, middle(center(q), middle(q[1], q[2]))));
    }
    all
}

pub fn find(q: &Quad, rotatable: bool, t: Transform, pointer: Pos2) -> Option<Grip> {
    let near = |p: [f32; 2]| (t.point(p) - pointer).length() < 7.0;
    let handle = handles(q, rotatable).into_iter().find(|(_, p)| near(*p)).map(|(grip, _)| grip);
    handle.or_else(|| is_inside(q, t.to_image(pointer)).then_some(Grip::Inside))
}

pub fn paint(painter: &Painter, q: &Quad, rotatable: bool, t: Transform) {
    let mut points: Vec<Pos2> = q.iter().map(|p| t.point(*p)).collect();
    points.push(points[0]);
    let line = |points: Vec<Pos2>| {
        painter.add(eframe::egui::Shape::line(points.clone(), Stroke::new(3.0, Color32::WHITE)));
        painter.add(eframe::egui::Shape::line(points, Stroke::new(1.0, Color32::BLACK)));
    };
    line(points);
    if rotatable {
        line(vec![t.point(center(q)), t.point(middle(center(q), middle(q[1], q[2])))]);
        painter.circle(t.point(center(q)), 4.0, Color32::WHITE, Stroke::new(1.0, Color32::BLACK));
    }
    for (_, p) in handles(q, rotatable) {
        let handle = Rect::from_center_size(t.point(p), Vec2::splat(8.0));
        painter.rect(
            handle,
            0,
            Color32::WHITE,
            Stroke::new(1.0, Color32::BLACK),
            StrokeKind::Middle,
        );
    }
}

/// The frame after dragging a handle from one point to another.
pub fn drag(q: &Quad, grip: Grip, from: [f32; 2], to: [f32; 2], m: Modifiers) -> Quad {
    let mut out = *q;
    let d = minus(to, from);
    // The movement in terms of the upper and left edge.
    let (a, b) = (minus(q[1], q[0]), minus(q[3], q[0]));
    let area = a[0] * b[1] - a[1] * b[0];
    if area.abs() < 1e-3 {
        return out;
    }
    let along_a = (d[0] * b[1] - d[1] * b[0]) / area;
    let along_b = (a[0] * d[1] - a[1] * d[0]) / area;
    let mut shift = |corners: &[usize], edge: [f32; 2], amount: f32| {
        corners.iter().for_each(|i| out[*i] = add(out[*i], edge, amount));
    };
    match grip {
        Grip::Inside => (0..4).for_each(|i| out[i] = add(q[i], d, 1.0)),
        Grip::Rotate => {
            let c = center(q);
            let angle = |p: [f32; 2]| (p[1] - c[1]).atan2(p[0] - c[0]);
            let mut turn = angle(to) - angle(from);
            if m.shift {
                let step = 15f32.to_radians();
                turn = (turn / step).round() * step;
            }
            let (sin, cos) = turn.sin_cos();
            for p in &mut out {
                let [x, y] = minus(*p, c);
                *p = [c[0] + x * cos - y * sin, c[1] + x * sin + y * cos];
            }
        }
        Grip::Corner(i) if m.command && m.shift => out[i] = add(q[i], d, 1.0),
        Grip::Corner(i) => {
            // The neighbours on the same horizontal and vertical edge.
            let across = [1, 0, 3, 2][i];
            let down = [3, 2, 1, 0][i];
            if !m.command {
                shift(&[i, down], a, along_a);
                shift(&[i, across], b, along_b);
            } else if (along_a * length(a)).abs() > (along_b * length(b)).abs() {
                shift(&[i], a, along_a);
                shift(&[across], a, -along_a);
            } else {
                shift(&[i], b, along_b);
                shift(&[down], b, -along_b);
            }
        }
        Grip::Edge(i) => {
            let corners = [i, (i + 1) % 4];
            // The upper and lower edge move down, or sideways to skew.
            if (i % 2 == 0) != m.shift {
                shift(&corners, b, along_b);
            } else {
                shift(&corners, a, along_a);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const Q: Quad = [[10.0, 20.0], [30.0, 20.0], [30.0, 60.0], [10.0, 60.0]];
    const NONE: Modifiers = Modifiers::NONE;

    fn close(a: Quad, b: Quad) {
        for (a, b) in a.iter().zip(&b) {
            assert!((a[0] - b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3, "{a:?} {b:?}");
        }
    }

    #[test]
    fn handles_scale_against_the_opposite_side() {
        let q = drag(&Q, Grip::Corner(2), [30.0, 60.0], [40.0, 70.0], NONE);
        close(q, rect_quad([10, 20, 40, 70]));
        let q = drag(&Q, Grip::Corner(0), [10.0, 20.0], [0.0, 10.0], NONE);
        close(q, rect_quad([0, 10, 30, 60]));
        let q = drag(&Q, Grip::Edge(1), [30.0, 40.0], [50.0, 99.0], NONE);
        close(q, rect_quad([10, 20, 50, 60]));
        let q = drag(&Q, Grip::Edge(0), [20.0, 20.0], [99.0, 0.0], NONE);
        close(q, rect_quad([10, 0, 30, 60]));
        let q = drag(&Q, Grip::Inside, [20.0, 20.0], [21.0, 22.0], NONE);
        close(q, rect_quad([11, 22, 31, 62]));
    }

    #[test]
    fn modifiers_change_the_shape() {
        let q = drag(&Q, Grip::Edge(0), [20.0, 20.0], [25.0, 0.0], Modifiers::SHIFT);
        close(q, [[15.0, 20.0], [35.0, 20.0], [30.0, 60.0], [10.0, 60.0]]);
        let q = drag(&Q, Grip::Corner(0), [10.0, 20.0], [14.0, 21.0], Modifiers::COMMAND);
        close(q, [[14.0, 20.0], [26.0, 20.0], [30.0, 60.0], [10.0, 60.0]]);
        let both = Modifiers::COMMAND | Modifiers::SHIFT;
        let q = drag(&Q, Grip::Corner(1), [30.0, 20.0], [35.0, 15.0], both);
        close(q, [[10.0, 20.0], [35.0, 15.0], [30.0, 60.0], [10.0, 60.0]]);
        let q = drag(&Q, Grip::Rotate, [30.0, 40.0], [20.0, 90.0], NONE);
        close(q, [[40.0, 30.0], [40.0, 50.0], [0.0, 50.0], [0.0, 30.0]]);
    }

    #[test]
    fn the_inside_is_found_for_either_direction() {
        let mirrored = [Q[1], Q[0], Q[3], Q[2]];
        for q in [Q, mirrored] {
            assert!(is_inside(&q, [20.0, 40.0]));
            assert!(!is_inside(&q, [31.0, 40.0]));
        }
    }
}
