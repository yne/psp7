//! What the Layers menu does.

use std::sync::Arc;

use crate::color::{self, luminance};
use crate::document::State;
use crate::layer::{Kind, Layer, composite};
use crate::raster::{Image, Rgba, over};

/// Where Arrange moves a layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Top,
    Up,
    Down,
    Bottom,
}

impl Move {
    pub const ALL: [Move; 4] = [Move::Top, Move::Up, Move::Down, Move::Bottom];

    pub fn name(self) -> &'static str {
        match self {
            Move::Top => "Bring to Top",
            Move::Up => "Move Up",
            Move::Down => "Move Down",
            Move::Bottom => "Send to Bottom",
        }
    }
}

/// Which layers the View submenu shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Show {
    CurrentOnly,
    All,
    None,
    Invert,
    ShowGroup,
    HideGroup,
}

impl Show {
    pub const ALL: [Show; 6] =
        [Show::CurrentOnly, Show::All, Show::None, Show::Invert, Show::ShowGroup, Show::HideGroup];

    pub fn name(self) -> &'static str {
        match self {
            Show::CurrentOnly => "Current Only",
            Show::All => "All",
            Show::None => "None",
            Show::Invert => "Invert",
            Show::ShowGroup => "Show Group",
            Show::HideGroup => "Hide Group",
        }
    }
}

/// Removes what a former background left in the edges of an object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Matte {
    /// Spreads the inner colours over the edges, up to this many pixels.
    Defringe(u32),
    Black,
    White,
}

impl Matte {
    pub fn name(self) -> &'static str {
        match self {
            Matte::Defringe(_) => "Defringe",
            Matte::Black => "Remove Black Matte",
            Matte::White => "Remove White Matte",
        }
    }

    pub fn apply(self, image: &Image) -> Image {
        let mut out = image.clone();
        let back = match self {
            Matte::Defringe(width) => {
                defringe(&mut out, width);
                return out;
            }
            Matte::Black => 0.0,
            Matte::White => 255.0,
        };
        for p in out.pixels_mut().iter_mut().filter(|p| (1..255).contains(&p[3])) {
            let a = p[3] as f32 / 255.0;
            for c in &mut p[..3] {
                *c = ((*c as f32 - back * (1.0 - a)) / a + 0.5).clamp(0.0, 255.0) as u8;
            }
        }
        out
    }
}

fn defringe(image: &mut Image, width: u32) {
    let (w, h) = (image.width() as i32, image.height() as i32);
    let index = |x: i32, y: i32| y as usize * w as usize + x as usize;
    // Opaque pixels are right. Each round takes over one more ring of the others.
    let mut known: Vec<bool> = image.pixels().iter().map(|p| p[3] == 255).collect();
    for _ in 0..width {
        let mut found: Vec<(usize, [u8; 3])> = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let i = index(x, y);
                if known[i] || image.pixels()[i][3] == 0 {
                    continue;
                }
                let (mut sum, mut n) = ([0u32; 3], 0);
                for (dx, dy) in (0..9).map(|k| (k % 3 - 1, k / 3 - 1)) {
                    let (x, y) = (x + dx, y + dy);
                    if x >= 0 && y >= 0 && x < w && y < h && known[index(x, y)] {
                        let p = image.pixels()[index(x, y)];
                        (0..3).for_each(|c| sum[c] += p[c] as u32);
                        n += 1;
                    }
                }
                if n > 0 {
                    found.push((i, sum.map(|v| (v / n) as u8)));
                }
            }
        }
        if found.is_empty() {
            return;
        }
        for (i, color) in found {
            image.pixels_mut()[i][..3].copy_from_slice(&color);
            known[i] = true;
        }
    }
}

impl State {
    /// Whether a layer may be moved from one place to another. The background
    /// always stays at the bottom.
    pub fn can_move(&self, from: usize, to: usize) -> bool {
        let fixed = |i: usize| self.layers[i].kind == Kind::Background;
        from != to && to < self.layers.len() && !fixed(from) && !fixed(to)
    }

    /// The place that a layer gets when it is moved.
    pub fn target(&self, from: usize, how: Move) -> Option<usize> {
        let lowest = (self.layers[0].kind == Kind::Background) as usize;
        let to = match how {
            Move::Top => self.layers.len() - 1,
            Move::Up => from + 1,
            Move::Down => from.checked_sub(1)?,
            Move::Bottom => lowest,
        };
        self.can_move(from, to).then_some(to)
    }

    pub fn move_layer(&mut self, from: usize, to: usize) {
        if self.can_move(from, to) {
            let layer = self.layers.remove(from);
            self.layers.insert(to, layer);
            self.active = match self.active {
                i if i == from => to,
                i if from < i && i <= to => i - 1,
                i if to <= i && i < from => i + 1,
                i => i,
            };
        }
    }

    pub fn duplicate_layer(&mut self) {
        let mut copy = self.layer().clone();
        copy.name = format!("Copy of {}", copy.name);
        if copy.kind == Kind::Background {
            copy.kind = Kind::Raster;
        }
        self.insert(copy);
    }

    /// The last layer cannot be deleted.
    pub fn delete_layer(&mut self) {
        if self.layers.len() > 1 {
            self.layers.remove(self.active);
            self.active = self.active.saturating_sub(1);
        }
    }

    /// Gives the background transparency.
    pub fn promote(&mut self) {
        let name = self.free_name("Layer");
        let layer = self.layer_mut();
        if layer.kind == Kind::Background {
            layer.kind = Kind::Raster;
            layer.name = name;
        }
    }

    pub fn show(&mut self, what: Show) {
        let (active, group) = (self.active, self.layer().group);
        for (i, layer) in self.layers.iter_mut().enumerate() {
            let in_group = i == active || (group != 0 && layer.group == group);
            layer.visible = match what {
                Show::CurrentOnly => i == active,
                Show::All => true,
                Show::None => false,
                Show::Invert => !layer.visible,
                Show::ShowGroup => in_group || layer.visible,
                Show::HideGroup => !in_group && layer.visible,
            };
        }
    }

    fn combined(&self) -> Image {
        let mut out = Image::new(self.width(), self.height(), [0; 4]);
        let area = out.bounds();
        composite(&self.layers, &mut out, area);
        out
    }

    /// Turns everything visible into a single background without transparency.
    pub fn merge_all(&mut self, paper: [u8; 3]) {
        let mut image = self.combined();
        for p in image.pixels_mut().iter_mut().filter(|p| p[3] < 255) {
            *p = over([paper[0], paper[1], paper[2], 255], *p, 255);
        }
        self.layers = vec![Layer::new("Background".into(), Kind::Background, Arc::new(image))];
        self.active = 0;
    }

    /// Turns the visible layers into one, at the place of the lowest of them.
    pub fn merge_visible(&mut self) {
        let Some(first) = self.layers.iter().position(|l| l.visible) else {
            return;
        };
        let opaque = self.layers[first].kind == Kind::Background;
        let merged = if opaque {
            Layer::new("Background".into(), Kind::Background, Arc::new(self.combined()))
        } else {
            Layer::new("Merged".into(), Kind::Raster, Arc::new(self.combined()))
        };
        self.layers.retain(|l| !l.visible);
        self.layers.insert(first, merged);
        self.active = first;
    }

    /// Replaces all layers by one image, which only contains the colours of the
    /// palette, if there is one.
    pub fn flatten_to(&mut self, image: Image, palette: Option<Vec<[u8; 3]>>) {
        let first = &self.layers[0];
        let layer = Layer::new(first.name.clone(), first.kind.clone(), Arc::new(image));
        self.layers = vec![layer];
        if self.layers[0].kind != Kind::Background {
            self.layers[0].kind = Kind::Raster;
        }
        self.active = 0;
        self.palette = palette.map(Arc::new);
        self.transparent = None;
    }

    /// Makes a vector or adjustment layer paintable.
    pub fn convert_to_raster(&mut self) {
        let layer = self.layer_mut();
        if let Kind::Adjustment(_) = layer.kind {
            // Shows the area of the adjustment as greys.
            for p in Arc::make_mut(&mut layer.image).pixels_mut() {
                *p = [p[3], p[3], p[3], 255];
            }
        }
        if matches!(layer.kind, Kind::Vector | Kind::Adjustment(_)) {
            layer.kind = Kind::Raster;
        }
    }
}

/// Models whose channels can be separate images.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    Rgb,
    Hsl,
    Cmyk,
}

impl Model {
    pub const ALL: [Model; 3] = [Model::Rgb, Model::Hsl, Model::Cmyk];

    pub fn name(self) -> &'static str {
        match self {
            Model::Rgb => "RGB",
            Model::Hsl => "HSL",
            Model::Cmyk => "CMYK",
        }
    }

    pub fn channels(self) -> &'static [&'static str] {
        match self {
            Model::Rgb => &["Red", "Green", "Blue"],
            Model::Hsl => &["Hue", "Saturation", "Lightness"],
            Model::Cmyk => &["Cyan", "Magenta", "Yellow", "Black"],
        }
    }

    /// One grey image per channel.
    pub fn split(self, image: &Image) -> Vec<Image> {
        let read = |p: Rgba| -> [f32; 4] {
            let c = color::unit(p);
            let three = |[a, b, c]: [f32; 3]| [a, b, c, 0.0];
            match self {
                Model::Rgb => three(c),
                Model::Hsl => three(color::to_hsl(c)),
                // Like on film, more ink is darker.
                Model::Cmyk => color::to_cmyk(c).map(|v| 1.0 - v),
            }
        };
        let mut out = vec![image.clone(); self.channels().len()];
        for (i, p) in image.pixels().iter().enumerate() {
            let values = read(*p);
            for (image, v) in out.iter_mut().zip(values) {
                let v = color::byte(v);
                image.pixels_mut()[i] = [v, v, v, 255];
            }
        }
        out
    }

    /// The opposite of [`Self::split`]. All images must have the same size.
    pub fn combine(self, channels: &[&Image]) -> Result<Image, String> {
        assert_eq!(channels.len(), self.channels().len());
        if channels.iter().any(|c| c.bounds() != channels[0].bounds()) {
            return Err("The images must have the same size.".into());
        }
        let mut out = channels[0].clone();
        for (i, p) in out.pixels_mut().iter_mut().enumerate() {
            let v = |c: usize| luminance(color::unit(channels[c].pixels()[i]));
            let c = match self {
                Model::Rgb => [v(0), v(1), v(2)],
                Model::Hsl => color::from_hsl([v(0), v(1), v(2)]),
                Model::Cmyk => color::from_cmyk([v(0), v(1), v(2), v(3)].map(|v| 1.0 - v)),
            };
            *p = color::with([0, 0, 0, 255], c);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Document;

    const RED: Rgba = [255, 0, 0, 255];

    fn three() -> Document {
        let mut d = Document::opaque(Image::new(8, 8, [10, 20, 30, 255]));
        for name in ["a", "b"] {
            d.change("Layer", true, |s| {
                let image = Arc::new(Image::new(8, 8, [0; 4]));
                s.insert(Layer::new(name.into(), Kind::Raster, image));
            });
        }
        d
    }
    fn names(d: &Document) -> Vec<&str> {
        d.state().layers.iter().map(|l| &*l.name).collect()
    }

    #[test]
    fn the_background_stays_at_the_bottom() {
        let mut d = three();
        assert_eq!(names(&d), ["Background", "a", "b"]);
        let to = d.state().target(2, Move::Bottom).unwrap();
        d.change("Arrange", true, |s| s.move_layer(2, to));
        assert_eq!(names(&d), ["Background", "b", "a"]);
        assert_eq!(d.state().active, 1);
        assert_eq!(d.state().target(1, Move::Down), None);
        assert_eq!(d.state().target(0, Move::Up), None);
        d.change("Promote", true, |s| {
            s.active = 0;
            s.promote();
        });
        assert_eq!(names(&d), ["Layer1", "b", "a"]);
        assert_eq!(d.state().target(0, Move::Top), Some(2));
    }

    #[test]
    fn merging_looks_the_same() {
        let mut d = three();
        d.replace("Test", crate::Rect::new(2, 2, 4, 4), &[[255, 0, 0, 128]; 4]);
        d.change("Opacity", true, |s| s.layer_mut().opacity = 50);
        let before = d.merged().clone();
        d.change("Merge", true, |s| s.merge_visible());
        assert_eq!(names(&d), ["Background"]);
        assert_eq!(d.merged(), &before);
        d.undo();
        assert_eq!(names(&d).len(), 3);
        d.change("Merge", true, |s| s.merge_all([255; 3]));
        assert_eq!(d.merged(), &before);
        assert_eq!(d.layer().kind, Kind::Background);
    }

    #[test]
    fn channels_go_back_and_forth() {
        let mut img = Image::new(64, 64, [0; 4]);
        for y in 0..64 {
            for x in 0..64 {
                img.set(x, y, [x as u8 * 4, y as u8 * 4, (x * y % 256) as u8, 255]);
            }
        }
        for model in Model::ALL {
            let parts = model.split(&img);
            let back = model.combine(&parts.iter().collect::<Vec<_>>()).unwrap();
            let limit = if model == Model::Rgb { 0 } else { 4 };
            for (a, b) in img.pixels().iter().zip(back.pixels()) {
                assert!((0..3).all(|c| a[c].abs_diff(b[c]) <= limit), "{model:?} {a:?} {b:?}");
            }
        }
        let small = Image::new(2, 2, RED);
        assert!(Model::Rgb.combine(&[&img, &img, &small]).is_err());
    }

    #[test]
    fn matting_removes_the_old_background() {
        let mut img = Image::new(5, 1, [0; 4]);
        img.set(0, 0, RED);
        // Red that was antialiased against white and against black.
        img.set(1, 0, [255, 128, 128, 127]);
        let out = Matte::White.apply(&img);
        assert!(out.get(1, 0).unwrap()[1] < 3 && out.get(0, 0) == Some(RED));
        img.set(1, 0, [127, 0, 0, 127]);
        assert_eq!(Matte::Black.apply(&img).get(1, 0), Some([255, 0, 0, 127]));
        img.set(1, 0, [9, 200, 9, 100]);
        assert_eq!(Matte::Defringe(1).apply(&img).get(1, 0), Some([255, 0, 0, 100]));
    }
}
