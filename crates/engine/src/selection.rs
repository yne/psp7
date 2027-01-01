//! Pixel selections: an 8-bit coverage mask with cached bounds.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use crate::raster::{Image, Rect};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Rectangle,
    Square,
    RoundedRectangle,
    Ellipse,
    Circle,
}

impl Shape {
    pub const ALL: [Shape; 5] =
        [Shape::Rectangle, Shape::Square, Shape::RoundedRectangle, Shape::Ellipse, Shape::Circle];

    pub fn name(self) -> &'static str {
        match self {
            Shape::Rectangle => "Rectangle",
            Shape::Square => "Square",
            Shape::RoundedRectangle => "Rounded Rectangle",
            Shape::Ellipse => "Ellipse",
            Shape::Circle => "Circle",
        }
    }

    /// Bounding box `[x0, y0, x1, y1]` for a drag. Like the original, circles
    /// and ellipses grow from their centre, the others from a corner.
    pub fn drag_box(self, from: [f32; 2], to: [f32; 2]) -> [f32; 4] {
        let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
        match self {
            Shape::Rectangle | Shape::RoundedRectangle => {
                [from[0].min(to[0]), from[1].min(to[1]), from[0].max(to[0]), from[1].max(to[1])]
            }
            Shape::Square => {
                let s = dx.abs().max(dy.abs());
                let (x, y) = (from[0] + s.copysign(dx), from[1] + s.copysign(dy));
                [from[0].min(x), from[1].min(y), from[0].max(x), from[1].max(y)]
            }
            Shape::Ellipse => {
                let (rx, ry) = (dx.abs(), dy.abs());
                [from[0] - rx, from[1] - ry, from[0] + rx, from[1] + ry]
            }
            Shape::Circle => {
                let r = dx.hypot(dy);
                [from[0] - r, from[1] - r, from[0] + r, from[1] + r]
            }
        }
    }

    fn corner_radius(self, w: f32, h: f32) -> f32 {
        if self == Shape::RoundedRectangle { w.min(h) * 0.25 } else { 0.0 }
    }

    fn is_round(self) -> bool {
        matches!(self, Shape::Ellipse | Shape::Circle)
    }

    /// Outline as a closed polygon, for the rubber band while dragging.
    pub fn outline(self, b: [f32; 4]) -> Vec<[f32; 2]> {
        let [x0, y0, x1, y1] = b;
        let (w, h) = (x1 - x0, y1 - y0);
        let (rx, ry) = if self.is_round() {
            (w / 2.0, h / 2.0)
        } else {
            let r = self.corner_radius(w, h);
            (r, r)
        };
        if rx <= 0.0 || ry <= 0.0 {
            return vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
        }
        let corners = [
            (x1 - rx, y1 - ry, 0.0f32),
            (x0 + rx, y1 - ry, 90.0),
            (x0 + rx, y0 + ry, 180.0),
            (x1 - rx, y0 + ry, 270.0),
        ];
        let mut points = Vec::new();
        for (cx, cy, start) in corners {
            for i in 0..=16 {
                let a = (start + i as f32 * 90.0 / 16.0).to_radians();
                points.push([cx + rx * a.cos(), cy + ry * a.sin()]);
            }
        }
        points
    }

    fn contains(self, b: [f32; 4], x: f32, y: f32) -> bool {
        let [x0, y0, x1, y1] = b;
        if x < x0 || x >= x1 || y < y0 || y >= y1 {
            return false;
        }
        let (w, h) = (x1 - x0, y1 - y0);
        if self.is_round() {
            let nx = (x - x0) / w * 2.0 - 1.0;
            let ny = (y - y0) / h * 2.0 - 1.0;
            return nx * nx + ny * ny <= 1.0;
        }
        let r = self.corner_radius(w, h);
        let dx = (x0 + r - x).max(x - (x1 - r)).max(0.0);
        let dy = (y0 + r - y).max(y - (y1 - r)).max(0.0);
        dx * dx + dy * dy <= r * r || r == 0.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Combine {
    Replace,
    Add,
    Subtract,
}

/// Coverage per pixel. Never entirely zero: "nothing selected" is represented
/// by the absence of a mask, which means the whole image is editable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mask {
    width: u32,
    height: u32,
    data: Vec<u8>,
    bounds: Rect,
}

impl Mask {
    /// Returns `None` when nothing is covered.
    pub fn from_data(width: u32, height: u32, data: Vec<u8>) -> Option<Mask> {
        assert_eq!(data.len(), width as usize * height as usize);
        let mut b = Rect::new(i32::MAX, i32::MAX, 0, 0);
        for (y, row) in data.chunks_exact(width as usize).enumerate() {
            if let Some(first) = row.iter().position(|&v| v != 0) {
                let last = row.iter().rposition(|&v| v != 0).unwrap();
                b.x0 = b.x0.min(first as i32);
                b.x1 = b.x1.max(last as i32 + 1);
                b.y0 = b.y0.min(y as i32);
                b.y1 = y as i32 + 1;
            }
        }
        (!b.is_empty()).then_some(Mask { width, height, data, bounds: b })
    }

    pub fn all(width: u32, height: u32) -> Mask {
        Mask {
            width,
            height,
            data: vec![255; width as usize * height as usize],
            bounds: Rect::new(0, 0, width as i32, height as i32),
        }
    }

    pub fn shape(
        width: u32,
        height: u32,
        shape: Shape,
        area: [f32; 4],
        antialias: bool,
        feather: f32,
    ) -> Option<Mask> {
        let mut data = vec![0u8; width as usize * height as usize];
        let clip = Rect::new(0, 0, width as i32, height as i32).intersect(Rect::new(
            area[0].floor() as i32,
            area[1].floor() as i32,
            area[2].ceil() as i32,
            area[3].ceil() as i32,
        ));
        let n = if antialias { 4 } else { 1 };
        for y in clip.y0..clip.y1 {
            for x in clip.x0..clip.x1 {
                // Shapes are convex: with all corners inside, so is the pixel.
                let (fx, fy) = (x as f32, y as f32);
                let near = 0.999;
                if [(0.0, 0.0), (near, 0.0), (0.0, near), (near, near)]
                    .iter()
                    .all(|c| shape.contains(area, fx + c.0, fy + c.1))
                {
                    data[y as usize * width as usize + x as usize] = 255;
                    continue;
                }
                let mut hits = 0;
                for sy in 0..n {
                    for sx in 0..n {
                        let px = x as f32 + (sx as f32 + 0.5) / n as f32;
                        let py = y as f32 + (sy as f32 + 0.5) / n as f32;
                        hits += shape.contains(area, px, py) as u32;
                    }
                }
                data[y as usize * width as usize + x as usize] = (hits * 255 / (n * n)) as u8;
            }
        }
        Mask::from_data(width, height, data)?.feathered(feather)
    }

    /// The inside of a closed polygon.
    pub fn polygon(
        width: u32,
        height: u32,
        points: &[[f32; 2]],
        antialias: bool,
        feather: f32,
    ) -> Option<Mask> {
        let w = width as usize;
        let mut data = vec![0u8; w * height as usize];
        let rows = if antialias { 4 } else { 1 };
        let mut sums = vec![0.0f32; w + 1];
        for (y, out) in data.chunks_exact_mut(w).enumerate() {
            sums.fill(0.0);
            for i in 0..rows {
                let y = y as f32 + (i as f32 + 0.5) / rows as f32;
                let mut hits: Vec<(f32, i32)> = Vec::new();
                for (a, b) in points.iter().zip(points.iter().cycle().skip(1)) {
                    if (a[1] <= y) != (b[1] <= y) {
                        let x = a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
                        hits.push((x, if a[1] < b[1] { 1 } else { -1 }));
                    }
                }
                hits.sort_by(|a, b| a.0.total_cmp(&b.0));
                let mut depth = 0;
                for pair in hits.windows(2) {
                    depth += pair[0].1;
                    if depth == 0 {
                        continue;
                    }
                    let [mut x0, mut x1] = [pair[0].0, pair[1].0].map(|x| x.clamp(0.0, w as f32));
                    if !antialias {
                        // Pixels belong to the polygon if their centre does.
                        [x0, x1] = [x0, x1].map(|x| (x - 0.5).ceil().max(0.0));
                    }
                    // Partly covered pixels at both ends, and full ones between.
                    let (first, last) = (x0 as usize, x1 as usize);
                    if first == last {
                        sums[first] += x1 - x0;
                        continue;
                    }
                    sums[first] += first as f32 + 1.0 - x0;
                    sums[first + 1..last].iter_mut().for_each(|v| *v += 1.0);
                    sums[last] += x1 - last as f32;
                }
            }
            for (v, sum) in out.iter_mut().zip(&sums) {
                *v = (sum / rows as f32 * 255.0 + 0.5).min(255.0) as u8;
            }
        }
        Mask::from_data(width, height, data)?.feathered(feather)
    }

    /// Makes the edges soft over a distance of `feather` pixels.
    pub fn feathered(mut self, feather: f32) -> Option<Mask> {
        if feather <= 0.0 {
            return Some(self);
        }
        // The falloff straddles the edge, so half of the distance is outside.
        let sigma = feather / 2.0;
        let touched = self.bounds.expand((sigma * 4.0).ceil() as i32 + 1).intersect(Rect::new(
            0,
            0,
            self.width as i32,
            self.height as i32,
        ));
        crate::effects::blur_mask(&mut self.data, self.width, self.height, touched, sigma);
        Mask::from_data(self.width, self.height, self.data)
    }

    /// Memory use in bytes.
    pub(crate) fn area(&self) -> usize {
        self.data.len()
    }

    pub fn width(&self) -> u32 {
        self.width
    }
    pub fn height(&self) -> u32 {
        self.height
    }
    pub fn bounds(&self) -> Rect {
        self.bounds
    }
    pub fn get(&self, x: i32, y: i32) -> u8 {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return 0;
        }
        self.data[y as usize * self.width as usize + x as usize]
    }

    pub fn inverted(&self) -> Option<Mask> {
        Mask::from_data(self.width, self.height, self.data.iter().map(|v| 255 - v).collect())
    }

    pub fn combine(old: Option<&Mask>, new: Option<Mask>, how: Combine) -> Option<Mask> {
        match (how, old, new) {
            (Combine::Replace, _, new) | (Combine::Add, None, new) => new,
            (Combine::Add, Some(old), None) | (Combine::Subtract, Some(old), None) => {
                Some(old.clone())
            }
            (Combine::Subtract, None, _) => None,
            (Combine::Add, Some(old), Some(new)) => {
                let data = old.data.iter().zip(&new.data).map(|(a, b)| *a.max(b)).collect();
                Mask::from_data(old.width, old.height, data)
            }
            (Combine::Subtract, Some(old), Some(new)) => {
                let data =
                    old.data.iter().zip(&new.data).map(|(a, b)| *a.min(&(255 - b))).collect();
                Mask::from_data(old.width, old.height, data)
            }
        }
    }

    /// Edges between pixels that are at least half selected and the rest, as
    /// axis-aligned segments merged into the longest possible runs.
    pub fn outline(&self) -> Vec<[[i32; 2]; 2]> {
        let b = self.bounds;
        let on = |x: i32, y: i32| self.get(x, y) >= 128;
        let mut segments = Vec::new();
        for y in b.y0..=b.y1 {
            let mut start = None;
            for x in b.x0..=b.x1 {
                // `Some(side)` where an edge runs along the top of this pixel.
                let edge = (x < b.x1 && on(x, y) != on(x, y - 1)).then(|| on(x, y));
                if let Some((x0, side)) = start
                    && edge != Some(side)
                {
                    segments.push([[x0, y], [x, y]]);
                    start = None;
                }
                if start.is_none() {
                    start = edge.map(|side| (x, side));
                }
            }
        }
        for x in b.x0..=b.x1 {
            let mut start = None;
            for y in b.y0..=b.y1 {
                let edge = (y < b.y1 && on(x, y) != on(x - 1, y)).then(|| on(x, y));
                if let Some((y0, side)) = start
                    && edge != Some(side)
                {
                    segments.push([[x, y0], [x, y]]);
                    start = None;
                }
                if start.is_none() {
                    start = edge.map(|side| (y, side));
                }
            }
        }
        segments
    }
}

/// The path between two points that follows the edges in the image, for the
/// Smart Edge selection. It leaves the direct line by at most `width` pixels.
pub fn smart_edge(image: &Image, from: [f32; 2], to: [f32; 2], width: i32) -> Vec<[f32; 2]> {
    let limit = |p: [f32; 2]| {
        [
            (p[0] as i32).clamp(0, image.width() as i32 - 1),
            (p[1] as i32).clamp(0, image.height() as i32 - 1),
        ]
    };
    let (a, b) = (limit(from), limit(to));
    let area = Rect::new(a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]) + 1, a[1].max(b[1]) + 1)
        .expand(width)
        .intersect(image.bounds());
    let w = area.width() as usize;
    let index = |p: [i32; 2]| (p[1] - area.y0) as usize * w + (p[0] - area.x0) as usize;
    let get = |x: i32, y: i32| {
        let (x, y) = (x.clamp(area.x0, area.x1 - 1), y.clamp(area.y0, area.y1 - 1));
        crate::palette::grey_value(image.span(y, x, x + 1)[0]) as i32
    };
    // Strong edges are cheap to follow.
    let mut cost = Vec::with_capacity(w * area.height() as usize);
    for y in area.y0..area.y1 {
        for x in area.x0..area.x1 {
            let dx = get(x + 1, y) - get(x - 1, y);
            let dy = get(x, y + 1) - get(x, y - 1);
            let edge = ((dx * dx + dy * dy) as f32).sqrt().min(255.0) as u32;
            cost.push(4 + (255 - edge) / 4);
        }
    }
    let mut best = vec![u32::MAX; cost.len()];
    let mut back = vec![0u32; cost.len()];
    let mut queue = BinaryHeap::from([Reverse((0u32, a))]);
    best[index(a)] = 0;
    // Pixels far from the direct line are not worth looking at.
    let (dx, dy) = ((b[0] - a[0]) as f32, (b[1] - a[1]) as f32);
    let length = dx.hypot(dy).max(1.0);
    let far = |p: [i32; 2]| {
        let (x, y) = ((p[0] - a[0]) as f32, (p[1] - a[1]) as f32);
        ((x * dy - y * dx) / length).abs() > width as f32
    };
    while let Some(Reverse((sum, p))) = queue.pop() {
        if p == b {
            break;
        }
        if sum > best[index(p)] {
            continue;
        }
        for (dx, dy) in (0..9).filter(|k| *k != 4).map(|k| (k % 3 - 1, k / 3 - 1)) {
            let q = [p[0] + dx, p[1] + dy];
            if q[0] < area.x0 || q[1] < area.y0 || q[0] >= area.x1 || q[1] >= area.y1 || far(q) {
                continue;
            }
            let step = if dx != 0 && dy != 0 { 14 } else { 10 };
            let next = sum + cost[index(q)] * step;
            if next < best[index(q)] {
                best[index(q)] = next;
                back[index(q)] = index(p) as u32;
                queue.push(Reverse((next, q)));
            }
        }
    }
    let mut path = Vec::new();
    let mut i = index(b);
    while i != index(a) {
        path.push([area.x0 as f32 + (i % w) as f32 + 0.5, area.y0 as f32 + (i / w) as f32 + 0.5]);
        i = back[i] as usize;
    }
    path.push(from);
    path.reverse();
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polygons_cover_the_right_pixels() {
        let square = [[2.0, 3.0], [5.0, 3.0], [5.0, 7.0], [2.0, 7.0]];
        for antialias in [false, true] {
            let m = Mask::polygon(20, 20, &square, antialias, 0.0);
            assert_eq!(m, rect([2.0, 3.0, 5.0, 7.0]));
        }
        let half = [[2.5, 3.0], [5.0, 3.0], [5.0, 7.5], [2.5, 7.5]];
        let m = Mask::polygon(20, 20, &half, true, 0.0).unwrap();
        assert_eq!((m.get(2, 4), m.get(3, 4), m.get(3, 7), m.get(2, 7)), (128, 255, 128, 64));
        // Partly outside, crossing itself, and in both directions.
        let wild = [[-9.0, -9.0], [30.0, 25.0], [30.0, -9.0], [-9.0, 25.0]];
        assert!(Mask::polygon(20, 20, &wild, true, 2.0).is_some());
        assert_eq!(Mask::polygon(20, 20, &[[1.0, 1.0], [9.0, 9.0]], true, 0.0), None);
    }

    #[test]
    fn smart_edges_follow_the_contour() {
        let mut img = Image::new(60, 60, [255; 4]);
        for y in 0..60 {
            for x in 0..60 {
                if (x - 30i32).pow(2) + (y - 60i32).pow(2) < 40 * 40 {
                    img.set(x, y, [0, 0, 0, 255]);
                }
            }
        }
        let path = smart_edge(&img, [2.0, 32.0], [58.0, 32.0], 15);
        assert_eq!(path[0], [2.0, 32.0]);
        assert!(path.len() > 50);
        for p in &path[1..] {
            let r = (p[0] - 30.0).hypot(p[1] - 60.0);
            assert!((r - 40.0).abs() < 2.0, "{p:?}");
        }
    }

    fn rect(b: [f32; 4]) -> Option<Mask> {
        Mask::shape(20, 20, Shape::Rectangle, b, true, 0.0)
    }

    #[test]
    fn rectangle_is_exact() {
        let m = rect([2.0, 3.0, 5.0, 7.0]).unwrap();
        assert_eq!(m.bounds(), Rect::new(2, 3, 5, 7));
        assert_eq!((m.get(2, 3), m.get(4, 6), m.get(5, 6), m.get(1, 3)), (255, 255, 0, 0));
        let mut o = m.outline();
        o.sort();
        assert_eq!(o, vec![[[2, 3], [2, 7]], [[2, 3], [5, 3]], [[2, 7], [5, 7]], [[5, 3], [5, 7]]]);
    }

    #[test]
    fn combining() {
        let a = rect([0.0, 0.0, 10.0, 10.0]);
        let b = rect([5.0, 0.0, 15.0, 10.0]);
        let sum = Mask::combine(a.as_ref(), b.clone(), Combine::Add).unwrap();
        assert_eq!(sum.bounds(), Rect::new(0, 0, 15, 10));
        let diff = Mask::combine(a.as_ref(), b, Combine::Subtract).unwrap();
        assert_eq!(diff.bounds(), Rect::new(0, 0, 5, 10));
        assert_eq!(Mask::combine(a.as_ref(), a.clone(), Combine::Subtract), None);
    }

    #[test]
    fn inverting() {
        assert_eq!(Mask::all(4, 4).inverted(), None);
        let m = rect([2.0, 2.0, 5.0, 5.0]).unwrap();
        assert_eq!(m.inverted().unwrap().inverted().unwrap(), m);
    }

    #[test]
    fn selection_outside_the_image_is_empty() {
        assert_eq!(rect([-9.0, -9.0, -1.0, -1.0]), None);
    }

    #[test]
    fn feather_softens_both_sides_of_the_edge() {
        let m = Mask::shape(40, 40, Shape::Rectangle, [10.0, 10.0, 30.0, 30.0], true, 4.0).unwrap();
        assert!(m.get(9, 20) > 0 && m.get(9, 20) < 128);
        assert!(m.get(10, 20) > 127 && m.get(10, 20) < 255);
        assert_eq!(m.get(20, 20), 255);
    }

    #[test]
    fn circle_drags_from_centre() {
        assert_eq!(Shape::Circle.drag_box([10.0, 10.0], [13.0, 14.0]), [5.0, 5.0, 15.0, 15.0]);
        assert_eq!(Shape::Square.drag_box([10.0, 10.0], [8.0, 14.0]), [6.0, 10.0, 10.0, 14.0]);
    }
}
