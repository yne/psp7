//! Help > About.

use eframe::egui::{Context, Key, Label, Ui};

use super::{Dialog, Outcome, dialog, rows};
use crate::app::App;

pub struct AboutDialog;

fn row(ui: &mut Ui, label: &str, value: &str) {
    ui.label(label);
    // For bug reports.
    ui.add(Label::new(value).selectable(true));
    ui.end_row();
}

impl Dialog for AboutDialog {
    fn show(&mut self, ctx: &Context, app: &mut App) -> bool {
        let outcome = dialog(ctx, "About Paint Shop Portable", |ui| {
            ui.set_max_width(400.0);
            rows(ui, "about", |ui| {
                row(ui, "Version:", env!("CARGO_PKG_VERSION"));
                let head = env!("GIT_HEAD");
                row(ui, "Git HEAD:", if head.is_empty() { "None (no repository)" } else { head });
                row(ui, "Interface:", concat!("egui ", env!("EGUI_VERSION")));
                row(ui, "Drawing:", concat!("wgpu ", env!("WGPU_VERSION")));
                if !cfg!(target_arch = "wasm32") {
                    row(ui, "Windows and input:", concat!("winit ", env!("WINIT_VERSION")));
                }
                row(ui, "Graphics device:", &app.graphics);
            });
            ui.add_space(6.0);
            ui.separator();
            let enter = ui.input(|i| i.key_pressed(Key::Enter));
            if ui.button("OK").clicked() || enter { Outcome::Accepted(()) } else { Outcome::Open }
        });
        !matches!(outcome, Outcome::Open)
    }
}
