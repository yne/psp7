//! Everything that is asked before something happens. One dialog at a time is open
//! and blocks the rest.

pub mod about;
pub mod color;
pub mod effect;
pub mod gradient;
pub mod image;
pub mod layer;
pub mod preferences;
mod save;

use eframe::egui::{self, Context, Id, Key, Modal, Ui, ViewportCommand};
use engine::{Document, Image};

pub use save::SaveDialog;

use crate::app::App;
use crate::tools::{combo, number};

pub trait Dialog {
    /// Returns whether it is finished. It may open another dialog then.
    fn show(&mut self, ctx: &Context, app: &mut App) -> bool;
}

/// How a dialog ended in this frame.
pub enum Outcome<T> {
    Open,
    Cancelled,
    Accepted(T),
}

pub fn dialog<T>(
    ctx: &Context,
    title: &str,
    content: impl FnOnce(&mut Ui) -> Outcome<T>,
) -> Outcome<T> {
    let modal = Modal::new(Id::unique(title)).show(ctx, |ui| {
        ui.heading(title);
        ui.separator();
        content(ui)
    });
    // Escape cancels, but a stray click outside must not discard settings.
    let escape = ctx.input(|i| i.key_pressed(Key::Escape));
    if escape && matches!(modal.inner, Outcome::Open) { Outcome::Cancelled } else { modal.inner }
}

/// The OK and Cancel buttons. Enter also accepts.
pub fn buttons(ui: &mut Ui, accept: &str, enabled: bool) -> Outcome<()> {
    ui.add_space(6.0);
    ui.separator();
    ui.horizontal(|ui| {
        let enter = enabled && ui.input(|i| i.key_pressed(Key::Enter));
        if ui.add_enabled(enabled, egui::Button::new(accept)).clicked() || enter {
            Outcome::Accepted(())
        } else if ui.button("Cancel").clicked() {
            Outcome::Cancelled
        } else {
            Outcome::Open
        }
    })
    .inner
}

/// Shows a dialog with OK and Cancel. `content` tells whether the settings are
/// acceptable.
pub fn ask(ctx: &Context, title: &str, content: impl FnOnce(&mut Ui) -> bool) -> Outcome<()> {
    dialog(ctx, title, |ui| {
        let ok = content(ui);
        buttons(ui, "OK", ok)
    })
}

/// Has its final size from the start, instead of growing for a few frames.
pub fn scroll_area(height: f32) -> egui::ScrollArea {
    egui::ScrollArea::vertical().max_height(height).min_scrolled_height(height)
}

/// Rows with a label on the left and settings on the right.
pub fn rows(ui: &mut Ui, id: &str, content: impl FnOnce(&mut Ui)) {
    egui::Grid::new(id).num_columns(2).spacing([12.0, 6.0]).show(ui, content);
}

pub fn choice_row<T: Copy + PartialEq>(
    ui: &mut Ui,
    label: &str,
    value: &mut T,
    all: &[T],
    name: impl Fn(T) -> &'static str,
) {
    let label_id = ui.label(label).id;
    combo(ui, label, value, all, name).labelled_by(label_id);
    ui.end_row();
}

pub fn number_row<N: egui::emath::Numeric>(
    ui: &mut Ui,
    label: &str,
    value: &mut N,
    range: std::ops::RangeInclusive<N>,
    unit: &str,
) -> bool {
    let changed = number(ui, label, value, range, unit).changed();
    ui.end_row();
    changed
}

/// A choice between open images, by number.
pub fn image_row(ui: &mut Ui, label: &str, value: &mut u64, app: &App) {
    let label_id = ui.label(label).id;
    let name = |id: u64| app.windows.iter().find(|w| w.id == id).map_or("", |w| &*w.name);
    egui::ComboBox::from_id_salt(label)
        .selected_text(name(*value))
        .width(180.0)
        .show_ui(ui, |ui| {
            for w in &app.windows {
                ui.selectable_value(value, w.id, &w.name);
            }
        })
        .response
        .labelled_by(label_id);
    ui.end_row();
}

pub struct Message(pub String);

impl Dialog for Message {
    fn show(&mut self, ctx: &Context, _: &mut App) -> bool {
        let outcome = dialog(ctx, "Paint Shop Portable", |ui| {
            ui.set_max_width(360.0);
            ui.label(&self.0);
            ui.add_space(6.0);
            let enter = ui.input(|i| i.key_pressed(Key::Enter));
            if ui.button("OK").clicked() || enter { Outcome::Accepted(()) } else { Outcome::Open }
        });
        !matches!(outcome, Outcome::Open)
    }
}

fn confirm(ctx: &Context, text: &str, accept: &str) -> Outcome<()> {
    dialog(ctx, "Unsaved changes", |ui| {
        ui.set_max_width(360.0);
        ui.label(text);
        ui.add_space(6.0);
        // Deliberately not triggered by Enter: this discards work.
        ui.horizontal(|ui| {
            if ui.button("Cancel").clicked() {
                Outcome::Cancelled
            } else if ui.button(accept).clicked() {
                Outcome::Accepted(())
            } else {
                Outcome::Open
            }
        })
        .inner
    })
}

/// Asks before closing the window with this number.
pub struct ConfirmClose(pub u64);

impl Dialog for ConfirmClose {
    fn show(&mut self, ctx: &Context, app: &mut App) -> bool {
        let Some(w) = app.window(self.0) else {
            return true;
        };
        let text = format!("{} has changes that were not saved.", w.name);
        match confirm(ctx, &text, "Close without saving") {
            Outcome::Open => return false,
            Outcome::Cancelled => {}
            Outcome::Accepted(()) => app.close(self.0),
        }
        true
    }
}

pub struct ConfirmExit;

impl Dialog for ConfirmExit {
    fn show(&mut self, ctx: &Context, app: &mut App) -> bool {
        let text = match app.windows.iter().filter(|w| w.doc.is_modified()).count() {
            1 => "One image has changes that were not saved.".to_owned(),
            n => format!("{n} images have changes that were not saved."),
        };
        match confirm(ctx, &text, "Exit without saving") {
            Outcome::Open => return false,
            Outcome::Cancelled => {}
            Outcome::Accepted(()) => {
                app.allowed_to_exit = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
        true
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Paper {
    Background,
    White,
    Transparent,
}

pub struct NewDialog {
    width: u32,
    height: u32,
    paper: Paper,
}

impl Default for NewDialog {
    fn default() -> Self {
        Self { width: 640, height: 480, paper: Paper::White }
    }
}

impl Dialog for NewDialog {
    fn show(&mut self, ctx: &Context, app: &mut App) -> bool {
        let outcome = ask(ctx, "New Image", |ui| {
            rows(ui, "new", |ui| {
                let range = 1..=engine::raster::MAX_SIDE;
                number_row(ui, "Width:", &mut self.width, range.clone(), " px");
                number_row(ui, "Height:", &mut self.height, range, " px");
                let all = [Paper::White, Paper::Background, Paper::Transparent];
                choice_row(ui, "Background:", &mut self.paper, &all, |p| match p {
                    Paper::White => "White",
                    Paper::Background => "Background colour",
                    Paper::Transparent => "Transparent",
                });
            });
            size_ui(ui, self.width, self.height)
        });
        match outcome {
            Outcome::Open => return false,
            Outcome::Cancelled => {}
            Outcome::Accepted(()) => {
                let [r, g, b] = app.tools.background;
                let fill = match self.paper {
                    Paper::White => [255; 4],
                    Paper::Background => [r, g, b, 255],
                    Paper::Transparent => [0; 4],
                };
                let image = Image::new(self.width, self.height, fill);
                app.add_document(format!("Image{}", app.next_id), Document::new(image));
            }
        }
        true
    }
}

/// Shows how much memory an image needs, and whether that is acceptable.
pub fn size_ui(ui: &mut Ui, width: u32, height: u32) -> bool {
    let size = Image::check_size(width, height);
    let bytes = width as u64 * height as u64 * 4;
    ui.label(format!("Memory required: {}", file_size(bytes as usize)));
    if let Err(e) = &size {
        ui.colored_label(ui.visuals().error_fg_color, e);
    }
    size.is_ok()
}

pub fn file_size(bytes: usize) -> String {
    match bytes {
        0..1024 => format!("{bytes} bytes"),
        1024..1_048_576 => format!("{:.1} KB", bytes as f32 / 1024.0),
        _ => format!("{:.1} MB", bytes as f32 / 1_048_576.0),
    }
}
