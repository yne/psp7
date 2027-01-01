//! Dialogs of the Colors menu, and for matting.

use std::sync::Arc;

use eframe::egui::{self, Color32, Context, Sense, Stroke, StrokeKind, Ui, Vec2};
use engine::arrange::{Matte, Model};
use engine::palette::{self, Color, Component, Method};
use engine::{Document, Image};

use super::{Dialog, Outcome, ask, choice_row, image_row, number_row, rows, scroll_area};
use crate::actions::Depth;
use crate::app::App;
use crate::preferences::accent;
use crate::preview::Preview;

/// Turns grey images into the channels of a new one.
pub struct CombineDialog {
    model: Model,
    /// Numbers of the windows.
    sources: Vec<u64>,
    new_image: bool,
    error: Option<String>,
}

impl CombineDialog {
    pub fn new(model: Model, app: &App) -> Self {
        // Split Channel has put the channels into the names.
        let pick = |(i, channel): (usize, &&str)| {
            let named = app.windows.iter().rev().find(|w| w.name.ends_with(*channel));
            named.unwrap_or(&app.windows[i % app.windows.len()]).id
        };
        let sources = model.channels().iter().enumerate().map(pick).collect();
        Self { model, sources, new_image: true, error: None }
    }
}

impl Dialog for CombineDialog {
    fn show(&mut self, ctx: &Context, app: &mut App) -> bool {
        let title = format!("Combine from {}", self.model.name());
        let outcome = ask(ctx, &title, |ui| {
            rows(ui, "combine", |ui| {
                for (channel, id) in self.model.channels().iter().zip(&mut self.sources) {
                    image_row(ui, &format!("{channel}:"), id, app);
                }
            });
            if let Some(e) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
            self.new_image
        });
        match outcome {
            Outcome::Open => return false,
            Outcome::Cancelled => return true,
            Outcome::Accepted(()) => {}
        }
        let sources =
            self.sources.iter().filter_map(|id| app.window(*id).map(|w| w.doc.merged().clone()));
        let images: Vec<Arc<Image>> = sources.collect();
        let images: Vec<&Image> = images.iter().map(|i| &**i).collect();
        match self.model.combine(&images) {
            Ok(image) => {
                app.add_document(format!("Image{}", app.next_id), Document::opaque(image));
                true
            }
            Err(e) => {
                self.error = Some(e);
                false
            }
        }
    }
}

pub struct DefringeDialog {
    width: u32,
}

impl Default for DefringeDialog {
    fn default() -> Self {
        Self { width: 1 }
    }
}

impl Dialog for DefringeDialog {
    fn show(&mut self, ctx: &Context, app: &mut App) -> bool {
        let outcome = ask(ctx, "Defringe", |ui| {
            rows(ui, "defringe", |ui| {
                number_row(ui, "Width:", &mut self.width, 1..=20, " px");
            });
            true
        });
        if let Outcome::Accepted(()) = outcome
            && let Some(doc) = app.active_document()
        {
            let matte = Matte::Defringe(self.width);
            let new = matte.apply(doc.image());
            doc.replace(matte.name(), doc.bounds(), new.pixels());
        }
        !matches!(outcome, Outcome::Open)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Optimized,
    Windows,
    WebSafe,
}

/// Reduces an image to fewer colours, with a preview.
pub struct DepthDialog {
    depth: Depth,
    settings: Settings,
    result: Option<(Settings, Image, Option<Vec<Color>>)>,
    preview: Option<Preview>,
}

#[derive(Clone, Copy, PartialEq)]
struct Settings {
    source: Source,
    count: usize,
    component: Component,
    method: Method,
}

impl DepthDialog {
    pub fn new(depth: Depth) -> Self {
        let settings = Settings {
            source: Source::Optimized,
            count: 16,
            component: Component::ALL[0],
            method: if depth == Depth::Two { Method::ErrorDiffusion } else { Method::Nearest },
        };
        Self { depth, settings, result: None, preview: None }
    }

    /// The new image, and its palette if it has one.
    fn reduce(&self, image: &Image) -> (Image, Option<Vec<Color>>) {
        let s = &self.settings;
        let count = match self.depth {
            Depth::Two => {
                let new = palette::black_and_white(image, s.component, s.method);
                return (new, Some(vec![[0; 3], [255; 3]]));
            }
            Depth::Bits15 => return (palette::limit_bits(image, [5, 5, 5], s.method), None),
            Depth::Bits16 => return (palette::limit_bits(image, [5, 6, 5], s.method), None),
            Depth::Sixteen => 16,
            Depth::Palette => 256,
            Depth::Any => s.count,
        };
        let colors = match s.source {
            Source::Optimized => palette::optimized(image, count),
            Source::Windows => palette::WINDOWS.to_vec(),
            Source::WebSafe => palette::web_safe(),
        };
        (palette::apply(image, &colors, s.method), Some(colors))
    }

    fn settings_ui(&mut self, ui: &mut Ui) {
        let s = &mut self.settings;
        let sources: &[Source] = match self.depth {
            Depth::Two => {
                let all = &Component::ALL;
                choice_row(ui, "Palette component:", &mut s.component, all, Component::name);
                &[]
            }
            Depth::Sixteen => &[Source::Optimized, Source::Windows],
            Depth::Palette => &[Source::Optimized, Source::WebSafe],
            Depth::Any => {
                number_row(ui, "Number of colours:", &mut s.count, 2..=256, "");
                &[]
            }
            Depth::Bits15 | Depth::Bits16 => &[],
        };
        if !sources.is_empty() {
            choice_row(ui, "Palette:", &mut s.source, sources, |s| match s {
                Source::Optimized => "Optimized",
                Source::Windows => "Windows",
                Source::WebSafe => "Web-safe",
            });
        }
        choice_row(ui, "Reduction method:", &mut s.method, &Method::ALL, Method::name);
    }
}

impl Dialog for DepthDialog {
    fn show(&mut self, ctx: &Context, app: &mut App) -> bool {
        let Some(doc) = app.active_document() else {
            return true;
        };
        let image = doc.merged().clone();
        // While a value is being dragged, wait for the final one.
        let dragging = ctx.input(|i| i.pointer.any_down());
        let mut changed = false;
        if self.result.as_ref().is_none_or(|(s, ..)| *s != self.settings && !dragging) {
            let (new, colors) = self.reduce(&image);
            self.result = Some((self.settings, new, colors));
            changed = true;
        }
        let title = format!("Decrease Color Depth – {}", self.depth.name());
        let outcome = ask(ctx, &title, |ui| {
            let center = [image.width() as f32 / 2.0, image.height() as f32 / 2.0];
            let preview = self.preview.get_or_insert_with(|| Preview::new(center));
            preview.show(ui, &image, changed, [""; 2], |r| {
                self.result.as_ref().map(|(_, new, _)| new.crop(r).pixels().to_vec())
            });
            ui.separator();
            rows(ui, "depth", |ui| self.settings_ui(ui));
            if doc.state().layers.len() > 1 {
                ui.label("All layers will be merged.");
            }
            true
        });
        if let Outcome::Accepted(()) = outcome {
            let (new, colors) = match self.result.take() {
                Some((s, new, colors)) if s == self.settings => (new, colors),
                _ => self.reduce(&image),
            };
            doc.change("Decrease Color Depth", true, |s| s.flatten_to(new, colors));
        }
        !matches!(outcome, Outcome::Open)
    }
}

/// Shows a palette. Returns the entry that was clicked.
fn swatches(ui: &mut Ui, colors: &[Color], selected: usize) -> Option<usize> {
    let mut clicked = None;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(2.0);
        scroll_area(300.0).show(ui, |ui| {
            egui::Grid::new("palette").min_col_width(0.0).show(ui, |ui| {
                for (i, c) in colors.iter().enumerate() {
                    let (rect, response) =
                        ui.allocate_exact_size(Vec2::splat(18.0), Sense::click());
                    response.widget_info(|| {
                        let name = format!("Colour {i}");
                        egui::WidgetInfo::labeled(egui::Role::Button, true, name)
                    });
                    ui.painter().rect_filled(rect, 0, Color32::from_rgb(c[0], c[1], c[2]));
                    let line = if i == selected {
                        Stroke::new(2.0, accent(ui))
                    } else {
                        Stroke::new(1.0, Color32::from_gray(150))
                    };
                    ui.painter().rect_stroke(rect, 0, line, StrokeKind::Outside);
                    if response.clicked() {
                        clicked = Some(i);
                    }
                    response.on_hover_text(format!("{i}: {}, {}, {}", c[0], c[1], c[2]));
                    if i % 16 == 15 {
                        ui.end_row();
                    }
                }
            });
        });
    });
    clicked
}

pub struct PaletteDialog {
    /// Number of the window.
    id: u64,
    old: Vec<Color>,
    colors: Vec<Color>,
    selected: usize,
}

impl PaletteDialog {
    pub fn new(id: u64, colors: Vec<Color>) -> Self {
        Self { id, old: colors.clone(), colors, selected: 0 }
    }
}

impl Dialog for PaletteDialog {
    fn show(&mut self, ctx: &Context, app: &mut App) -> bool {
        let outcome = ask(ctx, "Edit Palette", |ui| {
            if let Some(i) = swatches(ui, &self.colors, self.selected) {
                self.selected = i;
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(format!("Entry {}:", self.selected));
                let color = &mut self.colors[self.selected];
                ui.color_edit_button_srgb(color);
                for (value, name) in color.iter_mut().zip(["R", "G", "B"]) {
                    crate::tools::number(ui, name, value, 0..=255, "");
                }
                if ui.button("Revert").clicked() {
                    self.colors.clone_from(&self.old);
                }
            });
            true
        });
        if let Outcome::Accepted(()) = outcome
            && self.colors != self.old
            && let Some(w) = app.window(self.id)
        {
            w.doc.change("Edit Palette", true, |s| replace_palette(s, &self.old, &self.colors));
        }
        !matches!(outcome, Outcome::Open)
    }
}

/// Every pixel keeps its palette entry.
fn replace_palette(s: &mut engine::document::State, old: &[Color], new: &[Color]) {
    for layer in &mut s.layers {
        layer.image = Arc::new(palette::recolor(&layer.image, old, new));
    }
    let entry = s.transparent.and_then(|c| old.iter().position(|o| *o == c));
    s.transparent = entry.and_then(|i| new.get(i).copied());
    s.palette = Some(Arc::new(new.to_vec()));
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fit {
    Method(Method),
    /// Keep the number of every entry.
    Entries,
}

/// Asks how the colours of a loaded palette replace those of the image.
pub struct LoadDialog {
    colors: Vec<Color>,
    fit: Fit,
}

impl LoadDialog {
    pub fn new(colors: Vec<Color>) -> Self {
        Self { colors, fit: Fit::Method(Method::Nearest) }
    }
}

impl Dialog for LoadDialog {
    fn show(&mut self, ctx: &Context, app: &mut App) -> bool {
        let Some(doc) = app.active_document() else {
            return true;
        };
        let old = doc.state().palette.clone();
        let outcome = ask(ctx, "Load Palette", |ui| {
            swatches(ui, &self.colors, usize::MAX);
            ui.add_space(4.0);
            for method in Method::ALL {
                ui.radio_value(&mut self.fit, Fit::Method(method), method.name());
            }
            let entries = egui::RadioButton::new(self.fit == Fit::Entries, "Maintain indexes");
            if ui.add_enabled(old.is_some(), entries).clicked() {
                self.fit = Fit::Entries;
            }
            true
        });
        if let Outcome::Accepted(()) = outcome {
            match (self.fit, old) {
                (Fit::Entries, Some(old)) => {
                    // Entries that the new palette lacks become black.
                    let mut new = self.colors.clone();
                    new.resize(new.len().max(old.len()), [0; 3]);
                    doc.change("Load Palette", true, |s| replace_palette(s, &old, &new));
                }
                (fit, _) => {
                    let method = if let Fit::Method(m) = fit { m } else { Method::Nearest };
                    let image = palette::apply(doc.merged(), &self.colors, method);
                    let colors = self.colors.clone();
                    doc.change("Load Palette", true, |s| s.flatten_to(image, Some(colors)));
                }
            }
        }
        !matches!(outcome, Outcome::Open)
    }
}

pub struct TransparencyDialog {
    colors: Vec<Color>,
    enabled: bool,
    selected: usize,
}

impl TransparencyDialog {
    pub fn new(doc: &Document) -> Self {
        let state = doc.state();
        let colors = state.palette.as_ref().map_or(Vec::new(), |p| p.to_vec());
        let entry = state.transparent.and_then(|c| colors.iter().position(|o| *o == c));
        Self { colors, enabled: true, selected: entry.unwrap_or(0) }
    }
}

impl Dialog for TransparencyDialog {
    fn show(&mut self, ctx: &Context, app: &mut App) -> bool {
        let background = app.tools.background;
        let outcome = ask(ctx, "Set Palette Transparency", |ui| {
            ui.radio_value(&mut self.enabled, false, "No transparency");
            ui.radio_value(&mut self.enabled, true, "Make this colour transparent:");
            let selected = if self.enabled { self.selected } else { usize::MAX };
            if let Some(i) = swatches(ui, &self.colors, selected) {
                (self.selected, self.enabled) = (i, true);
            }
            let current = self.colors.iter().position(|c| *c == background);
            let button = egui::Button::new("Use the background colour");
            if ui.add_enabled(current.is_some(), button).clicked() {
                (self.selected, self.enabled) = (current.unwrap_or(0), true);
            }
            true
        });
        if let Outcome::Accepted(()) = outcome
            && let Some(doc) = app.active_document()
        {
            let color = self.colors.get(self.selected).copied().filter(|_| self.enabled);
            doc.change("Set Palette Transparency", true, |s| s.transparent = color);
        }
        !matches!(outcome, Outcome::Open)
    }
}
