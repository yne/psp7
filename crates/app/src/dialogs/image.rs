//! Dialogs of the Image menu.

use eframe::egui::{Context, Ui};
use engine::Document;
use engine::geometry::{Arithmetic, Function, Operation, Resample};
use engine::raster::MAX_SIDE;

use super::{Dialog, Outcome, ask, choice_row, image_row, number_row, rows, size_ui};
use crate::app::App;

/// Runs an operation if the user agreed. Returns whether the dialog is done.
fn finish(outcome: Outcome<()>, app: &mut App, op: impl FnOnce() -> Operation) -> bool {
    if let Outcome::Accepted(()) = outcome {
        app.operate(op());
    }
    !matches!(outcome, Outcome::Open)
}

pub struct RotateDialog {
    clockwise: bool,
    /// `None` stands for `free`.
    fixed: Option<u32>,
    free: f32,
    all_layers: bool,
}

impl Default for RotateDialog {
    fn default() -> Self {
        Self { clockwise: true, fixed: Some(90), free: 45.0, all_layers: true }
    }
}

impl Dialog for RotateDialog {
    fn show(&mut self, ctx: &Context, app: &mut App) -> bool {
        let outcome = ask(ctx, "Rotate", |ui| {
            rows(ui, "rotate", |ui| {
                ui.label("Direction:");
                ui.horizontal(|ui| {
                    ui.radio_value(&mut self.clockwise, true, "Right");
                    ui.radio_value(&mut self.clockwise, false, "Left");
                });
                ui.end_row();
                ui.label("Degrees:");
                ui.horizontal(|ui| {
                    for fixed in [90, 180, 270] {
                        ui.radio_value(&mut self.fixed, Some(fixed), fixed.to_string());
                    }
                    ui.radio_value(&mut self.fixed, None, "Free:");
                    let free = eframe::egui::DragValue::new(&mut self.free)
                        .range(0.0..=359.99)
                        .max_decimals(2);
                    if ui.add(free).changed() {
                        self.fixed = None;
                    }
                });
                ui.end_row();
            });
            ui.checkbox(&mut self.all_layers, "All layers");
            true
        });
        finish(outcome, app, || {
            let degrees = self.fixed.map_or(self.free, |d| d as f32);
            let degrees = if self.clockwise { degrees } else { -degrees };
            Operation::Rotate { degrees, all_layers: self.all_layers }
        })
    }
}

pub struct CanvasDialog {
    old: [u32; 2],
    size: [u32; 2],
    center: [bool; 2],
    /// Where the image goes in directions that are not centred.
    at: [i32; 2],
}

impl CanvasDialog {
    pub fn new(doc: &Document) -> Self {
        let size = [doc.state().width(), doc.state().height()];
        Self { old: size, size, center: [true; 2], at: [0; 2] }
    }
}

impl Dialog for CanvasDialog {
    fn show(&mut self, ctx: &Context, app: &mut App) -> bool {
        let outcome = ask(ctx, "Canvas Size", |ui| {
            ui.label(format!("Current size: {} × {}", self.old[0], self.old[1]));
            rows(ui, "canvas", |ui| {
                for (axis, label) in ["New width:", "New height:"].into_iter().enumerate() {
                    number_row(ui, label, &mut self.size[axis], 1..=MAX_SIDE, " px");
                }
                let labels = ["Centre horizontally", "Centre vertically"];
                for (axis, label) in labels.into_iter().enumerate() {
                    if self.center[axis] {
                        let room = self.size[axis] as i32 - self.old[axis] as i32;
                        self.at[axis] = room.div_euclid(2);
                    }
                    ui.label("");
                    ui.checkbox(&mut self.center[axis], label);
                    ui.end_row();
                }
                for (axis, label) in ["Left:", "Top:"].into_iter().enumerate() {
                    let limit = MAX_SIDE as i32;
                    if number_row(ui, label, &mut self.at[axis], -limit..=limit, " px") {
                        self.center[axis] = false;
                    }
                }
            });
            size_ui(ui, self.size[0], self.size[1])
        });
        finish(outcome, app, || {
            let [width, height] = self.size;
            Operation::Canvas { width, height, at: self.at }
        })
    }
}

pub struct ResizeDialog {
    old: [u32; 2],
    size: [u32; 2],
    how: Resample,
    all_layers: bool,
    keep_ratio: bool,
    has_palette: bool,
}

impl ResizeDialog {
    pub fn new(doc: &Document) -> Self {
        let size = [doc.state().width(), doc.state().height()];
        Self {
            old: size,
            size,
            how: Resample::Smart,
            all_layers: true,
            keep_ratio: true,
            has_palette: doc.state().palette.is_some(),
        }
    }

    fn size_rows(&mut self, ui: &mut Ui) {
        let mut changed = None;
        for (axis, label) in ["Width:", "Height:"].into_iter().enumerate() {
            let label_id = ui.label(label).id;
            ui.horizontal(|ui| {
                let pixels = eframe::egui::DragValue::new(&mut self.size[axis])
                    .range(1..=MAX_SIDE)
                    .suffix(" px");
                if ui.add(pixels).labelled_by(label_id).changed() {
                    changed = Some(axis);
                }
                let old = self.old[axis] as f64;
                let mut percent = self.size[axis] as f64 / old * 100.0;
                let part = eframe::egui::DragValue::new(&mut percent)
                    .range(100.0 / old..=MAX_SIDE as f64 / old * 100.0)
                    .max_decimals(1)
                    .suffix(" %");
                if ui.add(part).labelled_by(label_id).changed() {
                    self.size[axis] = (percent / 100.0 * old).round().max(1.0) as u32;
                    changed = Some(axis);
                }
            });
            ui.end_row();
        }
        if let (true, Some(axis)) = (self.keep_ratio, changed) {
            let ratio = self.size[axis] as f64 / self.old[axis] as f64;
            let other = (self.old[1 - axis] as f64 * ratio).round();
            self.size[1 - axis] = other.clamp(1.0, MAX_SIDE as f64) as u32;
        }
    }
}

impl Dialog for ResizeDialog {
    fn show(&mut self, ctx: &Context, app: &mut App) -> bool {
        let outcome = ask(ctx, "Resize", |ui| {
            ui.label(format!("Current size: {} × {}", self.old[0], self.old[1]));
            rows(ui, "resize", |ui| {
                self.size_rows(ui);
                if !self.has_palette {
                    choice_row(ui, "Resize type:", &mut self.how, &Resample::ALL, Resample::name);
                }
            });
            ui.checkbox(&mut self.all_layers, "Resize all layers");
            ui.checkbox(&mut self.keep_ratio, "Maintain aspect ratio");
            size_ui(ui, self.size[0], self.size[1])
        });
        finish(outcome, app, || {
            let [width, height] = self.size;
            Operation::Resize { width, height, how: self.how, all_layers: self.all_layers }
        })
    }
}

pub struct ArithmeticDialog {
    /// Numbers of the windows.
    images: [u64; 2],
    all_channels: bool,
    channels: [usize; 2],
    settings: Arithmetic,
}

impl ArithmeticDialog {
    pub fn new(id: u64) -> Self {
        Self {
            images: [id; 2],
            all_channels: true,
            channels: [0; 2],
            settings: Arithmetic::default(),
        }
    }
}

impl Dialog for ArithmeticDialog {
    fn show(&mut self, ctx: &Context, app: &mut App) -> bool {
        let outcome = ask(ctx, "Image Arithmetic", |ui| {
            rows(ui, "arithmetic", |ui| {
                image_row(ui, "Image #1:", &mut self.images[0], app);
                image_row(ui, "Image #2:", &mut self.images[1], app);
                let s = &mut self.settings;
                choice_row(ui, "Function:", &mut s.function, &Function::ALL, Function::name);
                ui.label("");
                ui.checkbox(&mut self.all_channels, "All channels");
                ui.end_row();
                if !self.all_channels {
                    let name = |c: usize| ["Red", "Green", "Blue"][c];
                    let labels = ["Channel of #1:", "Channel of #2:"];
                    for (label, channel) in labels.into_iter().zip(&mut self.channels) {
                        choice_row(ui, label, channel, &[0, 1, 2], name);
                    }
                }
                number_row(ui, "Divisor:", &mut s.divisor, 0.01..=1000.0, "");
                number_row(ui, "Bias:", &mut s.bias, -255..=255, "");
            });
            ui.checkbox(&mut self.settings.clip, "Clip colour values");
            true
        });
        match outcome {
            Outcome::Open => return false,
            Outcome::Cancelled => {}
            Outcome::Accepted(()) => {
                self.settings.channels = (!self.all_channels).then_some(self.channels);
                let images = self.images.map(|id| app.window(id).map(|w| w.doc.merged().clone()));
                if let [Some(a), Some(b)] = images {
                    let doc = Document::new(self.settings.apply(&a, &b));
                    app.add_document(format!("Image{}", app.next_id), doc);
                }
            }
        }
        true
    }
}
