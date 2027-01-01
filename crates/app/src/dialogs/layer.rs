//! Dialogs for layers, the history and the grid.

use eframe::egui::{self, Context, Slider};
use engine::Document;
use engine::document::State;
use engine::layer::{Blend, Kind};

use super::effect::{EffectDialog, Target};
use super::{Dialog, Outcome, ask, choice_row, dialog, number_row, rows, scroll_area};
use crate::app::App;
use crate::guides::ViewOptions;

pub struct GridDialog {
    options: ViewOptions,
}

impl GridDialog {
    pub fn new(options: &ViewOptions) -> Self {
        Self { options: options.clone() }
    }
}

impl Dialog for GridDialog {
    fn show(&mut self, ctx: &Context, app: &mut App) -> bool {
        let outcome = ask(ctx, "Grid and Guide Properties", |ui| {
            rows(ui, "grid", |ui| {
                let o = &mut self.options;
                number_row(ui, "Horizontal grid spacing:", &mut o.spacing[0], 1..=10_000, " px");
                number_row(ui, "Vertical grid spacing:", &mut o.spacing[1], 1..=10_000, " px");
                for (label, color) in
                    [("Grid colour:", &mut o.grid_color), ("Guide colour:", &mut o.guide_color)]
                {
                    let label_id = ui.label(label).id;
                    ui.color_edit_button_srgb(color).labelled_by(label_id);
                    ui.end_row();
                }
                number_row(ui, "Snap influence:", &mut o.influence, 1..=100, " px");
            });
            ui.checkbox(&mut self.options.grid, "Show grid");
            ui.checkbox(&mut self.options.guides, "Show guides");
            ui.checkbox(&mut self.options.snap_to_grid, "Snap to grid");
            ui.checkbox(&mut self.options.snap_to_guides, "Snap to guides");
            true
        });
        if let Outcome::Accepted(()) = outcome {
            app.options = self.options.clone();
        }
        !matches!(outcome, Outcome::Open)
    }
}

/// Lists all steps, to return to any of them.
pub struct HistoryDialog;

impl Dialog for HistoryDialog {
    fn show(&mut self, ctx: &Context, app: &mut App) -> bool {
        let Some(doc) = app.active_document() else {
            return true;
        };
        let (undo, redo) = doc.history();
        let outcome = dialog(ctx, "Command History", |ui| {
            ui.set_min_width(260.0);
            ui.label("Click a step to return to the state after it.");
            let mut target = None;
            scroll_area(320.0).show(ui, |ui| {
                ui.set_min_width(250.0);
                let first = "Oldest state";
                let steps = std::iter::once(first).chain(undo.iter().chain(&redo).copied());
                for (i, step) in steps.enumerate() {
                    let text = egui::RichText::new(format!("{i}  {step}"));
                    let text = if i > undo.len() { text.weak() } else { text };
                    if ui.selectable_label(i == undo.len(), text).clicked() {
                        target = Some(i);
                    }
                }
            });
            if let Some(target) = target {
                (target..undo.len()).for_each(|_| doc.undo());
                (undo.len()..target).for_each(|_| doc.redo());
            }
            ui.separator();
            let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.button("Close").clicked() || enter {
                Outcome::Accepted(())
            } else {
                Outcome::Open
            }
        });
        !matches!(outcome, Outcome::Open)
    }
}

/// The image shows changes at once.
pub struct LayerDialog {
    /// Number of the window.
    id: u64,
    before: State,
}

impl LayerDialog {
    pub fn new(id: u64, doc: &Document) -> Self {
        Self { id, before: doc.state().clone() }
    }
}

impl Dialog for LayerDialog {
    fn show(&mut self, ctx: &Context, app: &mut App) -> bool {
        let Some(w) = app.window(self.id) else {
            return true;
        };
        let old = w.doc.layer().clone();
        let mut layer = old.clone();
        let mut adjust = false;
        let outcome = ask(ctx, "Layer Properties", |ui| {
            rows(ui, "layer", |ui| {
                let label_id = ui.label("Name:").id;
                ui.text_edit_singleline(&mut layer.name).labelled_by(label_id);
                ui.end_row();
                choice_row(ui, "Blend mode:", &mut layer.blend, &Blend::ALL, Blend::name);
                let label_id = ui.label("Opacity:").id;
                ui.add(Slider::new(&mut layer.opacity, 0..=100).suffix(" %")).labelled_by(label_id);
                ui.end_row();
                number_row(ui, "Group (0 for none):", &mut layer.group, 0..=99, "");
            });
            ui.checkbox(&mut layer.visible, "Layer is visible");
            if matches!(layer.kind, Kind::Raster) {
                ui.checkbox(&mut layer.locked, "Protect transparency");
            }
            if let Kind::Adjustment(effect) = &layer.kind
                && !effect.values.is_empty()
            {
                adjust = ui.button("Adjustment Settings…").clicked();
            }
            !layer.name.trim().is_empty()
        });
        if layer != old {
            w.doc.preview(|s| *s.layer_mut() = layer);
        }
        let changed = w.doc.layer() != self.before.layer();
        if adjust || matches!(outcome, Outcome::Accepted(())) {
            if changed {
                w.doc.commit("Layer Properties", self.before.clone(), true);
            }
            if adjust && let Kind::Adjustment(effect) = w.doc.layer().kind.clone() {
                let dialog = EffectDialog::new(self.id, &mut w.doc, effect, Target::EditLayer);
                app.open_dialog(dialog);
            }
            return true;
        }
        if let Outcome::Cancelled = outcome {
            if changed {
                w.doc.revert(self.before.clone());
            }
            return true;
        }
        false
    }
}
