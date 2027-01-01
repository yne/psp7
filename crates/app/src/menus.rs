//! The menu bar.

use eframe::egui::{self, Atom, Rect, Ui, Vec2, vec2};
use engine::arrange::{Matte, Model, Move, Show};
use engine::effects::{ADJUSTMENTS, COLORS, EFFECTS, Item};

use crate::actions::{Action, Depth};
use crate::app::App;
use crate::clipboard::PasteAs;
use crate::icons;
use crate::preferences::{accent, scale};

/// Side of the pictures, and the space they take up.
const ICON: f32 = 16.0;
const SPACE: Vec2 = vec2(19.0, ICON);

/// A submenu. It has no picture, but lines up with the entries that do.
fn submenu(ui: &mut Ui, label: &str, content: impl FnOnce(&mut Ui)) {
    let space = Atom::paint(SPACE * scale(ui), |_: &Ui, _| {});
    ui.menu_button((space, label), content);
}

impl App {
    /// A menu entry. The action runs once all menus are done.
    fn item(&mut self, ui: &mut Ui, label: &str, action: Action) {
        self.entry(ui, label, action, None);
    }

    fn entry(&mut self, ui: &mut Ui, label: &str, action: Action, checked: Option<bool>) {
        let label = if action.asks() { format!("{label}…") } else { label.to_owned() };
        let enabled = self.can(action);
        let on = checked == Some(true);
        let picture = Atom::paint(SPACE * scale(ui), move |ui: &Ui, args| {
            let rect = Rect::from_min_size(args.rect.min, Vec2::splat(args.rect.height()));
            // Entries that are switched on look pressed.
            if on {
                let visuals = &ui.visuals().selection;
                let line = egui::Stroke::new(1.0, accent(ui));
                let around = rect.expand(1.5);
                ui.painter().rect(around, 2, visuals.bg_fill, line, egui::StrokeKind::Inside);
            }
            let ink = args.fallback_text_color;
            icons::draw(ui.painter(), icons::name(action), rect, ink, enabled);
        });
        let mut button = egui::Button::new((picture, label));
        if let Some(s) = action.shortcut() {
            button = button.shortcut_text(ui.ctx().format_shortcut(s));
        }
        let response = ui.add_enabled(enabled, button);
        if response.clicked() {
            self.chosen = Some(action);
            ui.close();
        }
    }

    fn filters(&mut self, ui: &mut Ui, items: &'static [Item]) {
        for item in items {
            match item {
                Item::Filter(f) => self.item(ui, f.name, Action::Filter(f)),
                Item::Menu(name, items) => {
                    submenu(ui, name, |ui| self.filters(ui, items));
                }
            }
        }
    }

    pub(crate) fn menus(&mut self, ui: &mut Ui) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("File", |ui| {
                self.item(ui, "New", Action::New);
                self.item(ui, "Open", Action::Open);
                self.item(ui, "Close", Action::Close);
                ui.separator();
                self.item(ui, "Save", Action::Save);
                self.item(ui, "Save As", Action::SaveAs);
                if !cfg!(target_arch = "wasm32") {
                    ui.separator();
                    self.item(ui, "Exit", Action::Exit);
                }
            });
            ui.menu_button("Edit", |ui| self.edit_menu(ui));
            ui.menu_button("View", |ui| self.view_menu(ui));
            ui.menu_button("Image", |ui| {
                self.item(ui, "Flip", Action::Flip);
                self.item(ui, "Mirror", Action::Mirror);
                self.item(ui, "Rotate", Action::Rotate);
                ui.separator();
                self.item(ui, "Crop to Selection", Action::CropToSelection);
                self.item(ui, "Canvas Size", Action::CanvasSize);
                self.item(ui, "Resize", Action::Resize);
                ui.separator();
                self.item(ui, "Arithmetic", Action::Arithmetic);
            });
            ui.menu_button("Effects", |ui| {
                self.item(ui, "Effect Browser", Action::Browser);
                ui.separator();
                self.filters(ui, EFFECTS);
            });
            ui.menu_button("Colors", |ui| self.colors_menu(ui));
            ui.menu_button("Layers", |ui| self.layers_menu(ui));
            ui.menu_button("Selections", |ui| {
                self.item(ui, "Select All", Action::SelectAll);
                self.item(ui, "Select None", Action::SelectNone);
                self.item(ui, "Invert", Action::InvertSelection);
                ui.separator();
                self.item(ui, "Float", Action::Float);
                self.item(ui, "Defloat", Action::Defloat);
            });
            ui.menu_button("Window", |ui| {
                self.item(ui, "Next Image", Action::NextImage);
                if !self.windows.is_empty() {
                    ui.separator();
                }
                for w in &self.windows {
                    if ui.radio(self.active == Some(w.id), &w.name).clicked() {
                        self.active = Some(w.id);
                        ui.close();
                    }
                }
            });
            ui.menu_button("Help", |ui| self.item(ui, "About", Action::About));
        });
        if let Some(action) = self.chosen.take() {
            self.run(ui.ctx(), action);
        }
    }

    fn edit_menu(&mut self, ui: &mut Ui) {
        let labels = self.active_document().map(|d| (d.undo_label(), d.redo_label()));
        let (undo, redo) = labels.unwrap_or_default();
        self.item(ui, format!("Undo {}", undo.unwrap_or("")).trim(), Action::Undo);
        self.item(ui, format!("Redo {}", redo.unwrap_or("")).trim(), Action::Redo);
        let last = self.last_name().unwrap_or("");
        self.item(ui, format!("Repeat {last}").trim(), Action::Repeat);
        self.item(ui, "Command History", Action::History);
        ui.separator();
        self.item(ui, "Cut", Action::Cut);
        self.item(ui, "Copy", Action::Copy);
        self.item(ui, "Copy Merged", Action::CopyMerged);
        submenu(ui, "Paste", |ui| {
            for how in PasteAs::ALL {
                self.item(ui, how.name(), Action::Paste(how));
            }
        });
        self.item(ui, "Clear", Action::Clear);
        ui.separator();
        submenu(ui, "Empty", |ui| {
            self.item(ui, "Clipboard", Action::EmptyClipboard);
            self.item(ui, "Command History", Action::EmptyHistory);
        });
        ui.separator();
        self.item(ui, "Preferences", Action::Preferences);
    }

    fn view_menu(&mut self, ui: &mut Ui) {
        self.item(ui, "Zoom In", Action::ZoomIn);
        self.item(ui, "Zoom Out", Action::ZoomOut);
        self.item(ui, "Normal Viewing (1:1)", Action::ActualSize);
        self.item(ui, "Fit to Window", Action::Fit);
        ui.separator();
        let o = self.options.clone();
        self.entry(ui, "Status Bar", Action::StatusBar, Some(o.status_bar));
        self.entry(ui, "Rulers", Action::Rulers, Some(o.rulers));
        self.entry(ui, "Grid", Action::Grid, Some(o.grid));
        self.entry(ui, "Guides", Action::Guides, Some(o.guides));
        self.item(ui, "Change Grid and Guide Properties", Action::GridOptions);
        ui.separator();
        self.entry(ui, "Snap To Grid", Action::SnapToGrid, Some(o.snap_to_grid));
        self.entry(ui, "Snap To Guides", Action::SnapToGuides, Some(o.snap_to_guides));
    }

    fn colors_menu(&mut self, ui: &mut Ui) {
        self.filters(ui, COLORS);
        ui.separator();
        submenu(ui, "Split Channel", |ui| {
            for model in Model::ALL {
                self.item(ui, &format!("Split to {}", model.name()), Action::Split(model));
            }
        });
        submenu(ui, "Combine Channel", |ui| {
            for model in Model::ALL {
                self.item(ui, &format!("Combine from {}", model.name()), Action::Combine(model));
            }
        });
        ui.separator();
        self.item(ui, "Edit Palette", Action::EditPalette);
        self.item(ui, "Load Palette", Action::LoadPalette);
        self.item(ui, "Save Palette", Action::SavePalette);
        self.item(ui, "Set Palette Transparency", Action::PaletteTransparency);
        let shown = self.options.palette_transparency;
        self.entry(ui, "View Palette Transparency", Action::ViewPaletteTransparency, Some(shown));
        ui.separator();
        self.item(ui, "Count Colors Used", Action::CountColors);
        submenu(ui, "Decrease Color Depth", |ui| {
            for depth in Depth::ALL {
                self.item(ui, depth.name(), Action::Decrease(depth));
            }
        });
        submenu(ui, "Increase Color Depth", |ui| {
            self.item(ui, "16 Colors (4 bit)", Action::Increase(Some(16)));
            self.item(ui, "256 Colors (8 bit)", Action::Increase(Some(256)));
            self.item(ui, "16 Million Colors (24 bit)", Action::Increase(None));
        });
    }

    fn layers_menu(&mut self, ui: &mut Ui) {
        self.item(ui, "New Raster Layer", Action::NewRasterLayer);
        self.item(ui, "New Vector Layer", Action::NewVectorLayer);
        submenu(ui, "New Adjustment Layer", |ui| {
            for f in ADJUSTMENTS {
                let name = if f.params.is_empty() { "Invert" } else { f.name };
                self.item(ui, name, Action::NewAdjustment(f));
            }
        });
        ui.separator();
        self.item(ui, "Duplicate", Action::DuplicateLayer);
        self.item(ui, "Delete", Action::DeleteLayer);
        self.item(ui, "Properties", Action::LayerProperties);
        ui.separator();
        submenu(ui, "Matting", |ui| {
            self.item(ui, "Defringe", Action::Defringe);
            for matte in [Matte::Black, Matte::White] {
                self.item(ui, matte.name(), Action::RemoveMatte(matte));
            }
        });
        submenu(ui, "Arrange", |ui| {
            for to in Move::ALL {
                self.item(ui, to.name(), Action::Arrange(to));
            }
        });
        submenu(ui, "View ", |ui| {
            for what in Show::ALL {
                self.item(ui, what.name(), Action::ShowLayers(what));
            }
        });
        submenu(ui, "Merge", |ui| {
            self.item(ui, "Merge All (Flatten)", Action::MergeAll);
            self.item(ui, "Merge Visible", Action::MergeVisible);
        });
        ui.separator();
        self.item(ui, "Convert to Raster Layer", Action::ConvertToRaster);
        self.item(ui, "Promote to Layer", Action::Promote);
        let Some(doc) = self.active_document() else {
            return;
        };
        ui.separator();
        let active = doc.state().active;
        let names: Vec<String> = doc.state().layers.iter().map(|l| l.name.clone()).collect();
        for (i, name) in names.iter().enumerate().rev() {
            if ui.radio(i == active, name).clicked() {
                self.chosen = Some(Action::ActivateLayer(i));
                ui.close();
            }
        }
    }
}
