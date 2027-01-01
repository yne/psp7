//! An open image: its layers, selection, palette and undo history.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use crate::layer::{self, Float, Kind, Layer};
use crate::material::Ink;
use crate::palette;
use crate::raster::{Image, Rect, Rgba, mul255, over};
use crate::selection::Mask;

/// Side of the square blocks that undo works with.
pub(crate) const TILE: i32 = 128;

/// Copies of image blocks, taken before they are modified.
#[derive(Default)]
pub(crate) struct Tiles(HashMap<(i32, i32), Vec<Rgba>>);

pub(crate) fn tile_rect(key: (i32, i32), bounds: Rect) -> Rect {
    let (x, y) = (key.0 * TILE, key.1 * TILE);
    Rect::new(x, y, x + TILE, y + TILE).intersect(bounds)
}

pub(crate) fn tiles_in(r: Rect) -> impl Iterator<Item = (i32, i32)> {
    let range = |a: i32, b: i32| a.div_euclid(TILE)..(b + TILE - 1).div_euclid(TILE);
    let xs = if r.is_empty() { 0..0 } else { range(r.x0, r.x1) };
    range(r.y0, r.y1).flat_map(move |y| xs.clone().map(move |x| (x, y)))
}

impl Tiles {
    pub(crate) fn get(&self, key: (i32, i32)) -> Option<&[Rgba]> {
        self.0.get(&key).map(|t| &**t)
    }

    /// The original content of a block, copied from `image` on first use.
    pub(crate) fn keep(&mut self, image: &Image, key: (i32, i32)) -> &[Rgba] {
        self.0
            .entry(key)
            .or_insert_with(|| image.crop(tile_rect(key, image.bounds())).pixels().to_vec())
    }

    /// Exchanges the stored blocks with the image and returns the changed area.
    fn swap(&mut self, image: &mut Image) -> Rect {
        let mut dirty = Rect::default();
        for (&key, saved) in &mut self.0 {
            let r = tile_rect(key, image.bounds());
            for (row, y) in saved.chunks_exact_mut(r.width() as usize).zip(r.y0..) {
                row.swap_with_slice(image.span_mut(y, r.x0, r.x1));
            }
            dirty = dirty.union(r);
        }
        dirty
    }

    fn bytes(&self) -> usize {
        self.0.values().map(|t| t.len() * 4).sum()
    }
}

/// Everything that undo restores. Cloning is cheap, as pixels are shared.
#[derive(Clone)]
pub struct State {
    /// From bottom to top, never empty and all of the same size.
    pub layers: Vec<Layer>,
    pub active: usize,
    pub selection: Option<Arc<Mask>>,
    /// Images with a palette only contain its colours.
    pub palette: Option<Arc<Vec<[u8; 3]>>>,
    /// The palette colour that counts as transparent.
    pub transparent: Option<[u8; 3]>,
}

impl State {
    pub fn width(&self) -> u32 {
        self.layers[0].image.width()
    }
    pub fn height(&self) -> u32 {
        self.layers[0].image.height()
    }
    pub fn bounds(&self) -> Rect {
        self.layers[0].image.bounds()
    }
    pub fn layer(&self) -> &Layer {
        &self.layers[self.active]
    }
    pub fn layer_mut(&mut self) -> &mut Layer {
        &mut self.layers[self.active]
    }

    /// Merges a floating selection into the layer that it came from.
    pub fn land(&mut self, paper: [u8; 3]) {
        let Some(i) = self.layers.iter().position(|l| matches!(l.kind, Kind::Floating { .. }))
        else {
            return;
        };
        let float = self.layers.remove(i);
        // There is always a layer below.
        let below = &mut self.layers[i - 1];
        let image = Arc::make_mut(&mut below.image);
        for (px, new) in image.pixels_mut().iter_mut().zip(float.image.pixels()) {
            if new[3] > 0 {
                *px = layer::settle(&below.kind, below.locked, paper, *px, over(*px, *new, 255));
            }
        }
        if self.active >= i {
            self.active -= 1;
        }
    }

    /// Puts new pixels into the active floating selection.
    fn place_float(&mut self, float: Arc<Float>, at: [i32; 2]) {
        let (w, h) = (self.width(), self.height());
        self.selection = float.mask(w, h, at).map(Arc::new);
        *self.layer_mut() = Layer::floating(float, at, w, h);
    }

    /// Adds a layer above the active one and makes it active.
    pub fn insert(&mut self, layer: Layer) {
        self.palette = None;
        self.transparent = None;
        self.active += 1;
        self.layers.insert(self.active, layer);
    }

    /// The first unused name of the form "Layer1".
    pub fn free_name(&self, stem: &str) -> String {
        (1..)
            .map(|i| format!("{stem}{i}"))
            .find(|name| self.layers.iter().all(|l| l.name != *name))
            .unwrap()
    }
}

enum Change {
    /// The previous blocks of one layer.
    Tiles(usize, Tiles),
    State(Box<State>),
}

struct Entry {
    id: u64,
    label: &'static str,
    change: Change,
    /// Whether the picture differs, rather than only the selection.
    pixels: bool,
}

pub struct Document {
    state: State,
    undo: VecDeque<Entry>,
    redo: Vec<Entry>,
    next_id: u64,
    /// Identifies the oldest pixels that undo can still reach.
    base_id: u64,
    saved_id: Option<u64>,
    /// Changed since the display was refreshed.
    dirty: Rect,
    /// Where `merged` is out of date.
    stale: Rect,
    merged: Option<Arc<Image>>,
    pub undo_limit_bytes: usize,
    /// Shows up where a background layer is erased.
    pub paper: [u8; 3],
}

impl Document {
    /// An image with one layer that supports transparency.
    pub fn new(image: Image) -> Self {
        Self::with_kind(image, Kind::Raster)
    }

    /// An image without transparency. Erasing reveals the background colour.
    pub fn opaque(image: Image) -> Self {
        Self::with_kind(image, Kind::Background)
    }

    fn with_kind(image: Image, kind: Kind) -> Self {
        let dirty = image.bounds();
        let name = if kind == Kind::Background { "Background" } else { "Layer1" };
        let state = State {
            layers: vec![Layer::new(name.into(), kind, Arc::new(image))],
            active: 0,
            selection: None,
            palette: None,
            transparent: None,
        };
        Self {
            state,
            undo: VecDeque::new(),
            redo: Vec::new(),
            next_id: 1,
            base_id: 0,
            saved_id: Some(0),
            dirty,
            stale: dirty,
            merged: None,
            undo_limit_bytes: 1 << 30,
            paper: [255; 3],
        }
    }

    pub fn state(&self) -> &State {
        &self.state
    }
    /// The pixels of the active layer.
    pub fn image(&self) -> &Arc<Image> {
        &self.state.layer().image
    }
    pub fn layer(&self) -> &Layer {
        self.state.layer()
    }
    pub fn bounds(&self) -> Rect {
        self.state.bounds()
    }
    pub fn selection(&self) -> Option<&Arc<Mask>> {
        self.state.selection.as_ref()
    }
    pub fn is_floating(&self) -> bool {
        self.state.layers.iter().any(|l| matches!(l.kind, Kind::Floating { .. }))
    }

    /// What replaces erased pixels of the active layer.
    pub fn hole(&self) -> Rgba {
        if self.layer().kind == Kind::Background {
            [self.paper[0], self.paper[1], self.paper[2], 255]
        } else {
            [0; 4]
        }
    }

    /// All visible layers combined.
    pub fn merged(&mut self) -> &Arc<Image> {
        let layers = &self.state.layers;
        if let [only] = &layers[..]
            && only.is_plain()
        {
            self.merged = None;
            self.stale = self.state.bounds();
            return &self.state.layers[0].image;
        }
        let bounds = self.state.bounds();
        let merged = match self.merged.take() {
            Some(m) if m.bounds() == bounds => m,
            _ => {
                self.stale = bounds;
                Arc::new(Image::new(bounds.x1 as u32, bounds.y1 as u32, [0; 4]))
            }
        };
        let merged = self.merged.insert(merged);
        let stale = std::mem::take(&mut self.stale).intersect(bounds);
        if !stale.is_empty() {
            layer::composite(layers, Arc::make_mut(merged), stale);
        }
        merged
    }

    /// The picture as it is saved, with the transparent palette colour removed.
    pub fn flattened(&mut self) -> Arc<Image> {
        let transparent = self.state.transparent;
        let image = self.merged().clone();
        match transparent {
            Some(c) => Arc::new(palette::hide_color(&image, c)),
            None => image,
        }
    }

    /// Area changed since the last call, for refreshing the display.
    pub fn take_dirty(&mut self) -> Rect {
        std::mem::take(&mut self.dirty)
    }

    fn touch(&mut self, area: Rect) {
        self.dirty = self.dirty.union(area);
        self.stale = self.stale.union(area);
    }
    fn touch_all(&mut self) {
        self.touch(self.state.bounds());
    }

    pub(crate) fn image_mut(&mut self, area: Rect) -> &mut Image {
        self.touch(area);
        Arc::make_mut(&mut self.state.layer_mut().image)
    }

    fn pixels_id(&self) -> u64 {
        self.undo.iter().rev().find(|e| e.pixels).map_or(self.base_id, |e| e.id)
    }
    pub fn is_modified(&self) -> bool {
        self.saved_id != Some(self.pixels_id())
    }
    /// Identifies the current pixels, for use with [`Self::mark_saved`].
    pub fn version(&self) -> u64 {
        self.pixels_id()
    }
    pub fn mark_saved(&mut self, version: u64) {
        self.saved_id = Some(version);
    }

    /// Memory that each step keeps alive. Images shared with a later step, or
    /// with the current state, are not counted again.
    fn sizes(&self) -> Vec<usize> {
        let mut known: HashSet<*const Image> =
            self.state.layers.iter().map(|l| Arc::as_ptr(&l.image)).collect();
        let mut sizes: Vec<usize> = self
            .undo
            .iter()
            .rev()
            .map(|e| match &e.change {
                Change::Tiles(_, tiles) => tiles.bytes(),
                Change::State(state) => {
                    let new = state.layers.iter().filter(|l| known.insert(Arc::as_ptr(&l.image)));
                    let pixels: usize = new.map(|l| l.image.pixels().len()).sum();
                    pixels * 4 + state.selection.as_ref().map_or(0, |m| m.area())
                }
            })
            .collect();
        sizes.reverse();
        sizes
    }

    fn push(&mut self, label: &'static str, change: Change, pixels: bool) {
        self.redo.clear();
        self.undo.push_back(Entry { id: self.next_id, label, change, pixels });
        self.next_id += 1;
        let sizes = self.sizes();
        let mut total: usize = sizes.iter().sum();
        // The latest step can always be undone, however large it is.
        for size in sizes {
            if total <= self.undo_limit_bytes || self.undo.len() <= 1 {
                break;
            }
            total -= size;
            let old = self.undo.pop_front().unwrap();
            if old.pixels {
                self.base_id = old.id;
            }
        }
    }

    /// Records a finished edit whose original blocks were kept in `tiles`.
    pub(crate) fn push_tiles(&mut self, label: &'static str, tiles: Tiles) {
        if tiles.0.is_empty() {
            return;
        }
        if let Some(colors) = self.state.palette.clone() {
            let nearest = palette::Nearest::new(&colors);
            let bounds = self.bounds();
            for (&key, before) in &tiles.0 {
                let r = tile_rect(key, bounds);
                let image = self.image_mut(r);
                for (row, y) in before.chunks_exact(r.width() as usize).zip(r.y0..) {
                    for (px, old) in image.span_mut(y, r.x0, r.x1).iter_mut().zip(row) {
                        if px != old {
                            *px = nearest.find(*px);
                        }
                    }
                }
            }
        }
        self.push(label, Change::Tiles(self.state.active, tiles), true);
    }

    /// Replaces the pixels of `r` in the active layer as one undoable step.
    pub fn replace(&mut self, label: &'static str, r: Rect, pixels: &[Rgba]) {
        assert_eq!(r.intersect(self.bounds()), r);
        assert_eq!(pixels.len(), r.width() as usize * r.height() as usize);
        if r.is_empty() {
            return;
        }
        let mut tiles = Tiles::default();
        for key in tiles_in(r) {
            tiles.keep(self.image(), key);
        }
        let (kind, locked, paper) = (self.layer().kind.clone(), self.layer().locked, self.paper);
        let image = self.image_mut(r);
        for (row, y) in pixels.chunks_exact(r.width() as usize).zip(r.y0..) {
            for (old, new) in image.span_mut(y, r.x0, r.x1).iter_mut().zip(row) {
                *old = layer::settle(&kind, locked, paper, *old, *new);
            }
        }
        self.push_tiles(label, tiles);
    }

    /// Like [`Self::replace`], for results with many new colours: images with a
    /// palette become full-colour images.
    pub fn replace_freely(&mut self, label: &'static str, r: Rect, pixels: &[Rgba]) {
        if self.state.palette.is_none() {
            return self.replace(label, r, pixels);
        }
        let before = self.state.clone();
        self.state.palette = None;
        self.state.transparent = None;
        self.replace(label, r, pixels);
        // Both changes belong to the same step.
        if !r.is_empty() {
            self.undo.back_mut().unwrap().change = Change::State(Box::new(before));
        }
    }

    /// Paints through a mask as one undoable step.
    pub fn fill(&mut self, label: &'static str, area: &Mask, ink: &Ink, opacity: u8) {
        self.map(label, Some(area), |old, amount, x, y| {
            over(old, ink.at(x, y), mul255(amount, opacity))
        });
    }

    fn map(
        &mut self,
        label: &'static str,
        area: Option<&Mask>,
        f: impl Fn(Rgba, u8, i32, i32) -> Rgba,
    ) {
        let r = area.map_or(self.bounds(), |a| a.bounds());
        let mut pixels = self.image().crop(r);
        for (row, y) in pixels.pixels_mut().chunks_exact_mut(r.width() as usize).zip(r.y0..) {
            for (px, x) in row.iter_mut().zip(r.x0..) {
                *px = f(*px, area.map_or(255, |a| a.get(x, y)), x, y);
            }
        }
        self.replace(label, r, pixels.pixels());
    }

    /// Deletes what is selected, or everything. This leaves transparency, or the
    /// background colour on layers without transparency.
    pub fn clear(&mut self, label: &'static str) {
        if matches!(self.layer().kind, Kind::Floating { .. }) {
            // The pixels below were never touched.
            return self.change_kept(label, true, |s| {
                s.layers.remove(s.active);
                s.active -= 1;
                s.selection = None;
            });
        }
        let selection = self.selection().cloned();
        let hole = self.hole();
        self.map(label, selection.as_deref(), |old, amount, _, _| {
            if hole[3] > 0 {
                return over(old, hole, amount);
            }
            [old[0], old[1], old[2], mul255(old[3], 255 - amount)]
        });
    }

    /// Changes anything as one undoable step, after putting down a floating
    /// selection. `pixels` tells whether the picture is affected.
    pub fn change(&mut self, label: &'static str, pixels: bool, f: impl FnOnce(&mut State)) {
        let paper = self.paper;
        self.change_kept(label, pixels, |s| {
            s.land(paper);
            f(s);
        });
    }

    /// Like [`Self::change`], but leaves a floating selection alone.
    pub fn change_kept(&mut self, label: &'static str, pixels: bool, f: impl FnOnce(&mut State)) {
        let before = self.state.clone();
        self.touch_all();
        f(&mut self.state);
        self.touch_all();
        self.commit(label, before, pixels);
    }

    /// Changes something without recording it. Used while dragging, to be
    /// followed by [`Self::commit`] or [`Self::revert`] with the original state.
    pub fn preview(&mut self, f: impl FnOnce(&mut State)) {
        self.touch_all();
        f(&mut self.state);
        self.touch_all();
    }
    pub fn commit(&mut self, label: &'static str, before: State, pixels: bool) {
        self.push(label, Change::State(Box::new(before)), pixels);
    }
    pub fn revert(&mut self, before: State) {
        self.preview(|s| *s = before);
    }

    pub fn set_selection(&mut self, label: &'static str, selection: Option<Mask>) {
        if selection.as_ref() == self.selection().map(|s| &**s) && !self.is_floating() {
            return;
        }
        if self.is_floating() {
            return self.change(label, true, |s| s.selection = selection.map(Arc::new));
        }
        let before = self.state.clone();
        self.state.selection = selection.map(Arc::new);
        self.commit(label, before, false);
    }

    pub fn select_all(&mut self) {
        let mask = Mask::all(self.state.width(), self.state.height());
        self.set_selection("Select All", Some(mask));
    }
    pub fn select_none(&mut self) {
        self.set_selection("Select None", None);
    }
    /// Without a selection there is nothing to invert.
    pub fn invert_selection(&mut self) {
        if let Some(s) = self.selection() {
            let inverted = s.inverted();
            self.set_selection("Invert Selection", inverted);
        }
    }

    /// Turns the selected pixels into a floating selection that can be moved.
    /// They leave a hole behind.
    pub fn float_selection(&mut self) {
        let Some(mask) = self.selection().cloned() else {
            return;
        };
        if self.is_floating() || !self.layer().has_pixels() {
            return;
        }
        let hole = self.hole();
        self.change("Float Selection", true, |s| {
            let layer = s.layer_mut();
            let mut lifted = Image::new(mask.width(), mask.height(), [0; 4]);
            let b = mask.bounds();
            let image = Arc::make_mut(&mut layer.image);
            for y in b.y0..b.y1 {
                let to = lifted.span_mut(y, b.x0, b.x1);
                for ((px, to), x) in image.span_mut(y, b.x0, b.x1).iter_mut().zip(to).zip(b.x0..) {
                    let amount = mask.get(x, y);
                    *to = [px[0], px[1], px[2], mul255(px[3], amount)];
                    *px = if hole[3] > 0 {
                        over(*px, hole, amount)
                    } else {
                        [px[0], px[1], px[2], mul255(px[3], 255 - amount)]
                    };
                }
            }
            let palette = (s.palette.take(), s.transparent.take());
            let (float, at) = Float::lift(&lifted, &mask);
            s.insert(Layer::floating(Arc::new(float), at, mask.width(), mask.height()));
            (s.palette, s.transparent) = palette;
        });
    }

    /// Adds pixels as a floating selection, whose visible part is selected.
    pub fn paste_floating(&mut self, label: &'static str, image: &Image, at: [i32; 2]) {
        self.change(label, true, |s| {
            let (w, h) = (s.width(), s.height());
            let float = Arc::new(Float::new(image.clone()));
            s.selection = float.mask(w, h, at).map(Arc::new);
            s.insert(Layer::floating(float, at, w, h));
        });
    }

    /// Position of the floating selection, if that is the active layer.
    pub fn float_position(&self) -> Option<[i32; 2]> {
        match self.layer().kind {
            Kind::Floating { at, .. } => Some(at),
            _ => None,
        }
    }

    /// Moves the floating selection without recording it.
    pub fn move_float(&mut self, to: [i32; 2]) {
        self.preview(|s| {
            let (w, h) = (s.width(), s.height());
            let Kind::Floating { float, at } = &s.layer().kind else {
                return;
            };
            let mut float = float.clone();
            // Painting and effects change the layer, so those pixels have to be
            // taken along.
            if float.render(w, h, *at) != *s.layer().image
                && let Some(mask) = float.mask(w, h, *at)
            {
                let (new, from) = Float::lift(&s.layer().image, &mask);
                let to = [to[0] + from[0] - at[0], to[1] + from[1] - at[1]];
                float = Arc::new(new);
                return s.place_float(float, to);
            }
            s.place_float(float, to);
        });
    }

    /// Shows the active layer of `before` with the corners of `area` at `quad`,
    /// without recording it.
    pub fn preview_deform(&mut self, before: &State, area: Rect, quad: [[f32; 2]; 4], fine: bool) {
        // Smooth edges would need colours that are not in the palette.
        let smooth = fine && before.palette.is_none();
        let old = before.layer();
        let mut new = crate::geometry::deform(&old.image, area, quad, smooth);
        let paper = self.paper;
        if let Kind::Floating { .. } = old.kind {
            let alpha = new.pixels().iter().map(|p| p[3]).collect();
            // It must not vanish completely.
            if let Some(mask) = Mask::from_data(new.width(), new.height(), alpha) {
                let (float, at) = Float::lift(&new, &mask);
                self.preview(|s| s.place_float(Arc::new(float), at));
            }
            return;
        }
        for (px, old_px) in new.pixels_mut().iter_mut().zip(old.image.pixels()) {
            *px = layer::settle(&old.kind, false, paper, *old_px, *px);
        }
        self.preview(|s| s.layer_mut().image = Arc::new(new));
    }

    /// Steps that can be undone, oldest first, and redone, next one first.
    pub fn history(&self) -> (Vec<&'static str>, Vec<&'static str>) {
        let undo = self.undo.iter().map(|e| e.label).collect();
        (undo, self.redo.iter().rev().map(|e| e.label).collect())
    }
    pub fn clear_history(&mut self) {
        self.base_id = self.pixels_id();
        self.undo.clear();
        self.redo.clear();
    }
    pub fn undo_label(&self) -> Option<&'static str> {
        self.undo.back().map(|e| e.label)
    }
    pub fn redo_label(&self) -> Option<&'static str> {
        self.redo.last().map(|e| e.label)
    }

    fn exchange(&mut self, entry: &mut Entry) {
        match &mut entry.change {
            Change::Tiles(layer, tiles) => {
                let area = tiles.swap(Arc::make_mut(&mut self.state.layers[*layer].image));
                self.touch(area);
            }
            Change::State(state) => {
                if entry.pixels {
                    self.touch_all();
                }
                std::mem::swap(&mut self.state, state);
                if entry.pixels {
                    self.touch_all();
                }
            }
        }
    }
    pub fn undo(&mut self) {
        if let Some(mut entry) = self.undo.pop_back() {
            self.exchange(&mut entry);
            self.redo.push(entry);
        }
    }
    pub fn redo(&mut self) {
        if let Some(mut entry) = self.redo.pop() {
            self.exchange(&mut entry);
            self.undo.push_back(entry);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::selection::Shape;

    fn doc() -> Document {
        Document::new(Image::new(300, 200, [255; 4]))
    }

    fn paint(d: &mut Document, r: Rect, c: Rgba) {
        d.replace("Test", r, &vec![c; (r.width() * r.height()) as usize]);
    }

    #[test]
    fn undo_and_redo_restore_pixels_and_modified_state() {
        let mut d = doc();
        let original = d.image().clone();
        paint(&mut d, Rect::new(100, 100, 290, 200), [1, 2, 3, 255]);
        let painted = d.image().clone();
        assert!(d.is_modified());
        d.undo();
        assert_eq!(d.image(), &original);
        assert!(!d.is_modified());
        d.redo();
        assert_eq!(d.image(), &painted);
        d.mark_saved(d.version());
        assert!(!d.is_modified());
        d.undo();
        assert!(d.is_modified());
    }

    #[test]
    fn selecting_is_undoable_but_not_a_modification() {
        let mut d = doc();
        d.select_all();
        assert!(d.selection().is_some() && !d.is_modified());
        d.invert_selection();
        assert!(d.selection().is_none());
        d.undo();
        d.undo();
        assert!(d.selection().is_none() && d.undo_label().is_none());
    }

    #[test]
    fn history_is_limited_but_keeps_the_last_step() {
        let mut d = doc();
        d.undo_limit_bytes = 100_000;
        for i in 0..5 {
            paint(&mut d, Rect::new(0, 0, 300, 200), [i, 0, 0, 255]);
        }
        d.undo();
        assert_eq!(d.image().get(0, 0), Some([3, 0, 0, 255]));
        assert_eq!(d.undo_label(), None);
        assert!(d.is_modified(), "the saved state is no longer reachable");
    }

    #[test]
    fn fill_respects_mask_and_opacity() {
        let mut d = doc();
        let m = Mask::shape(300, 200, Shape::Rectangle, [0.0, 0.0, 10.0, 10.0], false, 0.0);
        d.fill("Fill", &m.unwrap(), &[0, 0, 0, 255].into(), 128);
        assert_eq!(d.image().get(9, 9), Some([127, 127, 127, 255]));
        assert_eq!(d.image().get(10, 9), Some([255; 4]));
    }
}
