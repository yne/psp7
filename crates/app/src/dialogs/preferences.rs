//! Edit > Preferences.

use std::path::Path;

use eframe::egui::{self, Context, Ui};

use super::{Dialog, Outcome, buttons, choice_row, dialog, number_row, rows};
use crate::app::App;
use crate::materials::Kind;
use crate::platform::place_name;
use crate::preferences::{Preferences, Theme};
use crate::text::font_list;

/// Shows every change right away.
pub struct PreferencesDialog {
    before: Preferences,
    search: String,
}

impl PreferencesDialog {
    pub fn new(preferences: &Preferences) -> Self {
        Self { before: preferences.clone(), search: String::new() }
    }

    fn content(&mut self, ui: &mut Ui, app: &mut App) {
        let p = &mut app.preferences;
        ui.strong("Look");
        rows(ui, "look", |ui| {
            choice_row(ui, "Theme:", &mut p.theme, &Theme::ALL, Theme::name);
            let label_id = ui.label("Highlight colour:").id;
            ui.color_edit_button_srgb(&mut p.accent).labelled_by(label_id);
            ui.end_row();
            let label_id =
                ui.label("Bench background:").on_hover_text("The colour around the images").id;
            ui.color_edit_button_srgb(&mut p.bench).labelled_by(label_id);
            ui.end_row();
            let label_id = ui
                .label("Canvas background:")
                .on_hover_text("The colour behind the transparent parts of images")
                .id;
            ui.horizontal(|ui| {
                ui.color_edit_button_srgb(&mut p.canvas).labelled_by(label_id);
                ui.checkbox(&mut p.checkerboard, "Checkerboard");
            });
            ui.end_row();

            let label_id = ui.label("Font:").id;
            let name = p.font.as_deref().unwrap_or("Built-in");
            egui::ComboBox::from_id_salt("interface font")
                .selected_text(name)
                .width(170.0)
                .truncate()
                .height(400.0)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show_ui(ui, |ui| {
                    if ui.selectable_label(p.font.is_none(), "Built-in").clicked() {
                        p.font = None;
                        ui.close();
                    }
                    let current = p.font.clone().unwrap_or_default();
                    let families = app.tools.text.families();
                    if let Some(name) = font_list(ui, families, &mut self.search, &current) {
                        p.font = Some(name);
                    }
                })
                .response
                .labelled_by(label_id);
            ui.end_row();
            number_row(ui, "Text size:", &mut p.text_size, 9.0..=24.0, " pt");
            ui.label("");
            ui.checkbox(&mut p.hinting, "Sharpen letters")
                .on_hover_text("Aligns letters to the pixels of the screen");
            ui.end_row();

            let label_id = ui.label("Scale everything:").id;
            egui::ComboBox::from_id_salt("zoom")
                .selected_text(format!("{} %", p.zoom))
                .show_ui(ui, |ui| {
                    for zoom in [75, 90, 100, 110, 125, 150, 175, 200] {
                        ui.selectable_value(&mut p.zoom, zoom, format!("{zoom} %"));
                    }
                })
                .response
                .labelled_by(label_id);
            ui.end_row();
            number_row(ui, "Spacing:", &mut p.spacing, 60..=180, " %");
            number_row(ui, "Rounded corners:", &mut p.rounding, 0..=12, " px");
            ui.label("");
            ui.checkbox(&mut p.shadows, "Shadows");
            ui.end_row();
        });
        ui.separator();
        ui.strong("Behaviour");
        rows(ui, "behaviour", |ui| {
            number_row(ui, "Animations:", &mut p.animation, 0..=1000, " ms");
            ui.label("");
            ui.checkbox(&mut p.smooth_scrolling, "Smooth scrolling");
            ui.end_row();
            number_row(ui, "Tooltips after:", &mut p.tooltip_delay, 0..=3000, " ms");
            ui.label("");
            ui.checkbox(&mut p.hidden_bars, "Hide scroll bars of lists");
            ui.end_row();
        });
        if p.folders.iter().any(|f| !f.is_empty()) {
            ui.separator();
            ui.strong("Folders");
            for kind in Kind::ALL {
                p.folders(kind).retain(|path| {
                    ui.horizontal(|ui| {
                        let remove = ui.small_button("×").on_hover_text("No longer load it");
                        ui.add(
                            egui::Label::new(format!(
                                "{} ({})",
                                place_name(Path::new(path)),
                                kind.plural()
                            ))
                            .truncate(),
                        );
                        !remove.clicked()
                    })
                    .inner
                });
            }
        }
    }
}

impl Dialog for PreferencesDialog {
    fn show(&mut self, ctx: &Context, app: &mut App) -> bool {
        // Finds the fonts.
        app.problems.extend(app.tools.text.poll(ctx));
        let outcome = dialog(ctx, "Preferences", |ui| {
            ui.set_width(320.0);
            super::scroll_area((ctx.content_rect().height() - 130.0).min(460.0))
                .auto_shrink([false, true])
                .show(ui, |ui| self.content(ui, app));
            if ui.button("Reset to Defaults").clicked() {
                let folders = std::mem::take(&mut app.preferences.folders);
                app.preferences = Preferences { folders, ..Default::default() };
            }
            // Enter also ends the search for a font.
            buttons(ui, "OK", !egui::Popup::is_any_open(ctx))
        });
        match outcome {
            Outcome::Open => return false,
            Outcome::Cancelled => app.preferences = self.before.clone(),
            Outcome::Accepted(()) => {}
        }
        true
    }
}
