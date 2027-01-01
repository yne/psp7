//! Everything that a menu entry, button or shortcut can do.

use std::sync::Arc;

use eframe::egui::{Context, Key, KeyboardShortcut, Modifiers, ViewportCommand};
use engine::arrange::{Matte, Model, Move, Show};
use engine::effects::{self as fx, Effect, Filter};
use engine::geometry::{Operation, mirror};
use engine::layer::{Kind, Layer};
use engine::{Document, Image, palette};

use crate::app::App;
use crate::clipboard::PasteAs;
use crate::dialogs::about::AboutDialog;
use crate::dialogs::color::{
    CombineDialog, DefringeDialog, DepthDialog, PaletteDialog, TransparencyDialog,
};
use crate::dialogs::effect::{Browser, EffectDialog, Target};
use crate::dialogs::image::{ArithmeticDialog, CanvasDialog, ResizeDialog, RotateDialog};
use crate::dialogs::layer::{GridDialog, HistoryDialog, LayerDialog};
use crate::dialogs::preferences::PreferencesDialog;
use crate::dialogs::{ConfirmClose, Message, NewDialog, SaveDialog};
use crate::platform;
use crate::tools::Tool;

/// Kinds of images with fewer colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    Two,
    Sixteen,
    Palette,
    Bits15,
    Bits16,
    /// As many colours as the user wants.
    Any,
}

impl Depth {
    pub const ALL: [Depth; 6] =
        [Depth::Two, Depth::Sixteen, Depth::Palette, Depth::Bits15, Depth::Bits16, Depth::Any];

    pub fn name(self) -> &'static str {
        match self {
            Depth::Two => "2 Colors (1 bit)",
            Depth::Sixteen => "16 Colors (4 bit)",
            Depth::Palette => "256 Colors (8 bit)",
            Depth::Bits15 => "32K Colors (24 bit)",
            Depth::Bits16 => "64K Colors (24 bit)",
            Depth::Any => "X Colors (4/8 bit)",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    New,
    Open,
    Save,
    SaveAs,
    Close,
    Exit,

    Undo,
    Redo,
    Repeat,
    History,
    Cut,
    Copy,
    CopyMerged,
    Paste(PasteAs),
    Clear,
    EmptyClipboard,
    EmptyHistory,
    Preferences,
    About,

    ZoomIn,
    ZoomOut,
    ActualSize,
    Fit,
    StatusBar,
    Rulers,
    Grid,
    Guides,
    GridOptions,
    SnapToGrid,
    SnapToGuides,

    Flip,
    Mirror,
    Rotate,
    CropToSelection,
    CanvasSize,
    Resize,
    Arithmetic,

    Browser,
    /// Runs at once, or opens a dialog if the filter has settings.
    Filter(&'static Filter),

    Split(Model),
    Combine(Model),
    EditPalette,
    LoadPalette,
    SavePalette,
    PaletteTransparency,
    ViewPaletteTransparency,
    CountColors,
    Decrease(Depth),
    /// To this number of palette entries, or to full colour.
    Increase(Option<usize>),

    NewRasterLayer,
    NewVectorLayer,
    NewAdjustment(&'static Filter),
    DuplicateLayer,
    DeleteLayer,
    LayerProperties,
    Defringe,
    RemoveMatte(Matte),
    Arrange(Move),
    ShowLayers(Show),
    MergeAll,
    MergeVisible,
    ConvertToRaster,
    Promote,
    ActivateLayer(usize),

    SelectAll,
    SelectNone,
    InvertSelection,
    Float,
    Defloat,

    NextImage,
}

const NONE: Modifiers = Modifiers::NONE;
const ALT: Modifiers = Modifiers::ALT;
const SHIFT: Modifiers = Modifiers::SHIFT;
const CTRL: Modifiers = Modifiers::COMMAND;
const CTRL_SHIFT: Modifiers = CTRL.plus(SHIFT);
const CTRL_ALT: Modifiers = CTRL.plus(ALT);

const fn key(modifiers: Modifiers, key: Key) -> KeyboardShortcut {
    KeyboardShortcut::new(modifiers, key)
}

/// Those of the original. Browsers keep Ctrl+N and Ctrl+W to themselves, so those
/// have an alternative. The most specific shortcuts come first.
pub(crate) static SHORTCUTS: [(Action, KeyboardShortcut); 64] = [
    // Browsers need F12 for themselves.
    (Action::SaveAs, key(NONE, Key::F12)),
    (Action::SaveAs, key(CTRL_SHIFT, Key::S)),
    (Action::Redo, key(CTRL_ALT, Key::Z)),
    (Action::ActualSize, key(CTRL_ALT, Key::N)),
    (Action::Rulers, key(CTRL_ALT, Key::R)),
    (Action::Grid, key(CTRL_ALT, Key::G)),
    (Action::History, key(CTRL_SHIFT, Key::Z)),
    (Action::CopyMerged, key(CTRL_SHIFT, Key::C)),
    (Action::Paste(PasteAs::Transparent), key(CTRL_SHIFT, Key::E)),
    (Action::Paste(PasteAs::Into), key(CTRL_SHIFT, Key::L)),
    (Action::Filter(&fx::HISTOGRAM_ADJUSTMENT), key(CTRL_SHIFT, Key::H)),
    (Action::PaletteTransparency, key(CTRL_SHIFT, Key::V)),
    (Action::Decrease(Depth::Two), key(CTRL_SHIFT, Key::Num1)),
    (Action::Decrease(Depth::Sixteen), key(CTRL_SHIFT, Key::Num2)),
    (Action::Decrease(Depth::Palette), key(CTRL_SHIFT, Key::Num3)),
    (Action::Decrease(Depth::Bits15), key(CTRL_SHIFT, Key::Num4)),
    (Action::Decrease(Depth::Bits16), key(CTRL_SHIFT, Key::Num5)),
    (Action::Decrease(Depth::Any), key(CTRL_SHIFT, Key::Num6)),
    (Action::Increase(Some(16)), key(CTRL_SHIFT, Key::Num8)),
    (Action::Increase(Some(256)), key(CTRL_SHIFT, Key::Num9)),
    (Action::Increase(None), key(CTRL_SHIFT, Key::Num0)),
    (Action::InvertSelection, key(CTRL_SHIFT, Key::I)),
    (Action::Defloat, key(CTRL_SHIFT, Key::F)),
    (Action::Undo, key(CTRL, Key::Z)),
    (Action::Repeat, key(CTRL, Key::Y)),
    (Action::Paste(PasteAs::NewImage), key(CTRL, Key::V)),
    (Action::Paste(PasteAs::NewLayer), key(CTRL, Key::L)),
    (Action::Paste(PasteAs::NewSelection), key(CTRL, Key::E)),
    (Action::Flip, key(CTRL, Key::I)),
    (Action::Mirror, key(CTRL, Key::M)),
    (Action::Rotate, key(CTRL, Key::R)),
    (Action::New, key(CTRL, Key::N)),
    (Action::New, key(ALT, Key::N)),
    (Action::Open, key(CTRL, Key::O)),
    (Action::Save, key(CTRL, Key::S)),
    (Action::Fit, key(CTRL, Key::W)),
    (Action::Fit, key(ALT, Key::W)),
    (Action::Close, key(CTRL, Key::F4)),
    (Action::Exit, key(ALT, Key::F4)),
    (Action::NextImage, key(CTRL, Key::Tab)),
    (Action::SelectAll, key(CTRL, Key::A)),
    (Action::SelectNone, key(CTRL, Key::D)),
    (Action::Float, key(CTRL, Key::F)),
    (Action::CropToSelection, key(SHIFT, Key::R)),
    (Action::Resize, key(SHIFT, Key::S)),
    (Action::Filter(&fx::BRIGHTNESS_CONTRAST), key(SHIFT, Key::B)),
    (Action::Filter(&fx::GAMMA_CORRECTION), key(SHIFT, Key::G)),
    (Action::Filter(&fx::HIGHLIGHT_MIDTONE_SHADOW), key(SHIFT, Key::M)),
    (Action::Filter(&fx::HUE_SATURATION_LIGHTNESS), key(SHIFT, Key::H)),
    (Action::Filter(&fx::RED_GREEN_BLUE), key(SHIFT, Key::U)),
    (Action::Filter(&fx::COLORIZE), key(SHIFT, Key::L)),
    (Action::Filter(&fx::EQUALIZE), key(SHIFT, Key::E)),
    (Action::Filter(&fx::STRETCH), key(SHIFT, Key::T)),
    (Action::Filter(&fx::POSTERIZE), key(SHIFT, Key::Z)),
    (Action::EditPalette, key(SHIFT, Key::P)),
    (Action::LoadPalette, key(SHIFT, Key::O)),
    (Action::ViewPaletteTransparency, key(SHIFT, Key::V)),
    (Action::Clear, key(NONE, Key::Delete)),
    (Action::ZoomIn, key(NONE, Key::Plus)),
    (Action::ZoomIn, key(SHIFT, Key::Plus)),
    (Action::ZoomIn, key(NONE, Key::Equals)),
    (Action::ZoomOut, key(NONE, Key::Minus)),
    // These arrive as events instead of keys. They are here for the menus.
    (Action::Cut, key(CTRL, Key::X)),
    (Action::Copy, key(CTRL, Key::C)),
];

impl Action {
    pub fn shortcut(self) -> Option<&'static KeyboardShortcut> {
        SHORTCUTS.iter().find(|(a, _)| *a == self).map(|(_, s)| s)
    }

    /// Whether it opens a dialog, which menus show with an ellipsis.
    pub fn asks(self) -> bool {
        match self {
            Action::Filter(f) => !f.direct,
            Action::NewAdjustment(f) => !f.params.is_empty(),
            Action::New
            | Action::Open
            | Action::SaveAs
            | Action::History
            | Action::GridOptions
            | Action::Preferences
            | Action::About
            | Action::Rotate
            | Action::CanvasSize
            | Action::Resize
            | Action::Arithmetic
            | Action::Browser
            | Action::Combine(_)
            | Action::EditPalette
            | Action::LoadPalette
            | Action::SavePalette
            | Action::PaletteTransparency
            | Action::Decrease(_)
            | Action::LayerProperties
            | Action::Defringe => true,
            _ => false,
        }
    }

    /// Only changes how things are shown, so that work in progress can go on.
    fn is_view(self) -> bool {
        matches!(
            self,
            Action::ZoomIn
                | Action::ZoomOut
                | Action::ActualSize
                | Action::Fit
                | Action::StatusBar
                | Action::Rulers
                | Action::Grid
                | Action::Guides
                | Action::GridOptions
                | Action::Preferences
                | Action::About
                | Action::SnapToGrid
                | Action::SnapToGuides
                | Action::ViewPaletteTransparency
                | Action::NextImage
        )
    }
}

/// What Edit > Repeat does again.
#[derive(Clone)]
pub enum Repeat {
    Effect(Effect),
    Operation(Operation),
    Action(Action),
}

const NO_PIXELS: &str = "Vector layers have no pixels to change. Choose another layer, or \
                         Layers > Convert to Raster Layer.";

impl App {
    pub(crate) fn handle_shortcuts(&mut self, ctx: &Context) {
        if self.dialog.is_some() || ctx.egui_wants_keyboard_input() {
            return;
        }
        for (action, shortcut) in &SHORTCUTS {
            if ctx.input_mut(|i| i.consume_shortcut(shortcut)) {
                self.run(ctx, *action);
            }
        }
        // Changing the tool in the middle of a stroke would tear it apart.
        let busy = self.active_window().is_some_and(|w| w.view.is_busy());
        if !busy && ctx.input(|i| i.modifiers.is_none()) {
            let pressed = |tool: &Tool| ctx.input_mut(|i| i.consume_key(NONE, tool.key()));
            if let Some(tool) = Tool::ALL.into_iter().find(pressed) {
                self.select_tool(tool);
            }
        }
    }

    pub(crate) fn can(&mut self, action: Action) -> bool {
        let clipboard = self.has_clipboard();
        let windows = self.windows.len();
        match action {
            Action::New
            | Action::Open
            | Action::Exit
            | Action::StatusBar
            | Action::Rulers
            | Action::Grid
            | Action::Guides
            | Action::GridOptions
            | Action::Preferences
            | Action::About
            | Action::SnapToGrid
            | Action::SnapToGuides
            | Action::ViewPaletteTransparency => return true,
            Action::Close | Action::ZoomIn | Action::ZoomOut | Action::ActualSize | Action::Fit => {
                return self.active_window().is_some();
            }
            Action::NextImage => return windows > 1,
            Action::Paste(PasteAs::NewImage) => return clipboard,
            Action::EmptyClipboard => return self.clipboard.is_some(),
            _ => {}
        }
        let repeat = self.last.is_some();
        let unfinished = self.active_window().is_some_and(|w| w.view.is_unfinished());
        let Some(doc) = self.active_document() else {
            return false;
        };
        let (state, layers) = (doc.state(), doc.state().layers.len());
        match action {
            Action::Undo => doc.undo_label().is_some() || unfinished,
            Action::Redo => doc.redo_label().is_some(),
            Action::Repeat => repeat,
            Action::History | Action::EmptyHistory => {
                doc.undo_label().is_some() || doc.redo_label().is_some()
            }
            Action::Paste(_) => clipboard,
            Action::SelectNone | Action::InvertSelection | Action::CropToSelection => {
                doc.selection().is_some()
            }
            Action::Float => {
                doc.selection().is_some() && !doc.is_floating() && doc.layer().has_pixels()
            }
            Action::Defloat => doc.is_floating(),
            Action::EditPalette | Action::SavePalette | Action::PaletteTransparency => {
                state.palette.is_some()
            }
            Action::Increase(count) => {
                state.palette.as_ref().is_some_and(|p| count.is_none_or(|n| p.len() < n))
            }
            Action::Combine(model) => windows >= model.channels().len(),
            Action::Arrange(to) => state.target(state.active, to).is_some(),
            Action::DeleteLayer | Action::MergeAll => layers > 1,
            Action::MergeVisible => state.layers.iter().filter(|l| l.visible).count() > 1,
            Action::ConvertToRaster => {
                matches!(doc.layer().kind, Kind::Vector | Kind::Adjustment(_))
            }
            Action::Promote => doc.layer().kind == Kind::Background,
            Action::Defringe | Action::RemoveMatte(_) => {
                matches!(doc.layer().kind, Kind::Raster | Kind::Floating { .. })
            }
            _ => true,
        }
    }

    pub(crate) fn run(&mut self, ctx: &Context, action: Action) {
        self.finish_adjusting(ctx, true);
        if self.dialog.is_some() || !self.can(action) {
            return;
        }
        if !action.is_view()
            && let Some(w) = self.active_window()
        {
            w.view.settle(&mut w.doc);
        }
        let id = self.active.unwrap_or(0);
        if self.run_view(action) || self.run_layer(ctx, action) {
            return;
        }
        match action {
            Action::New => self.open_dialog(NewDialog::default()),
            Action::Open => self.loading.push(platform::open_images(ctx)),
            Action::Exit => ctx.send_viewport_cmd(ViewportCommand::Close),
            Action::Save if self.active_window().unwrap().saved.is_some() => self.save(ctx, id),
            Action::Save | Action::SaveAs => {
                let usual = self.save_options.clone();
                let w = self.active_window().unwrap();
                let (options, place) = match w.saved.clone() {
                    Some((options, place)) => (options, Some(place)),
                    None => (usual, None),
                };
                let (image, version) = (w.doc.flattened(), w.doc.version());
                let dialog = SaveDialog::new(id, options, &w.name, place, image, version);
                self.open_dialog(dialog);
            }
            Action::Close => {
                if self.active_window().unwrap().doc.is_modified() {
                    self.open_dialog(ConfirmClose(id));
                } else {
                    self.close(id);
                }
            }
            Action::NextImage => {
                let at = self.windows.iter().position(|w| w.id == id).map_or(0, |i| i + 1);
                self.active = Some(self.windows[at % self.windows.len()].id);
            }

            Action::Undo => self.document().undo(),
            Action::Redo => self.document().redo(),
            Action::Repeat => match self.last.clone() {
                Some(Repeat::Effect(effect)) => self.apply(ctx, id, effect),
                Some(Repeat::Operation(op)) => self.operate(op),
                Some(Repeat::Action(action)) if self.can(action) => self.run(ctx, action),
                _ => {}
            },
            Action::History => self.open_dialog(HistoryDialog),
            Action::EmptyHistory => self.document().clear_history(),
            Action::Cut => {
                self.copy(ctx, false);
                if self.has_pixels() {
                    self.document().clear("Cut");
                }
            }
            Action::Copy => self.copy(ctx, false),
            Action::CopyMerged => self.copy(ctx, true),
            Action::Paste(how) => self.start_paste(ctx, how),
            Action::EmptyClipboard => self.clipboard = None,
            Action::Clear => {
                if self.has_pixels() {
                    self.document().clear("Clear");
                    self.last = Some(Repeat::Action(action));
                }
            }

            Action::Flip | Action::Mirror => {
                if self.has_pixels() {
                    let across = action == Action::Mirror;
                    let doc = self.document();
                    let mask = doc.selection().cloned();
                    let area = mask.as_ref().map_or(doc.bounds(), |m| m.bounds());
                    let pixels = mirror(doc.image(), area, mask.as_deref(), across);
                    doc.replace(if across { "Mirror" } else { "Flip" }, area, &pixels);
                    self.last = Some(Repeat::Action(action));
                }
            }
            Action::Rotate => self.open_dialog(RotateDialog::default()),
            Action::CropToSelection => {
                let area = self.document().selection().unwrap().bounds();
                self.operate(Operation::Crop(area));
            }
            Action::CanvasSize => {
                let dialog = CanvasDialog::new(self.document());
                self.open_dialog(dialog);
            }
            Action::Resize => {
                let dialog = ResizeDialog::new(self.document());
                self.open_dialog(dialog);
            }
            Action::Arithmetic => self.open_dialog(ArithmeticDialog::new(id)),

            Action::Browser => {
                let dialog = Browser::new(self.document());
                self.open_dialog(dialog);
            }
            Action::Filter(filter) => self.start_filter(ctx, filter),

            Action::SelectAll => self.document().select_all(),
            Action::SelectNone | Action::Defloat => {
                // Putting it down keeps what it covers selected.
                if action == Action::Defloat {
                    self.document().change("Defloat", true, |_| {});
                } else {
                    self.document().select_none();
                }
            }
            Action::InvertSelection => self.document().invert_selection(),
            Action::Float => self.document().float_selection(),
            _ => self.run_color(ctx, action),
        }
    }

    /// Only for actions that need an image.
    fn document(&mut self) -> &mut Document {
        self.active_document().unwrap()
    }

    /// Also tells the user what is wrong with the active layer.
    fn has_pixels(&mut self) -> bool {
        let ok = self.document().layer().has_pixels();
        if !ok {
            self.problems.push(NO_PIXELS.into());
        }
        ok
    }

    pub(crate) fn operate(&mut self, op: Operation) {
        let Some(doc) = self.active_document() else {
            return;
        };
        let op = match op {
            // The image may have been smaller or larger the last time.
            Operation::Crop(r) => Operation::Crop(r.intersect(doc.bounds())),
            op => op,
        };
        if matches!(op, Operation::Crop(r) if r.is_empty()) {
            return;
        }
        let paper = doc.paper;
        doc.change(op.name(), true, |s| op.apply(s, paper));
        self.last = Some(Repeat::Operation(op));
    }

    /// The last settings that were used, or the defaults.
    pub(crate) fn remembered(&self, filter: &'static Filter) -> Effect {
        let mut effect = Effect::new(filter, self.tools.foreground, self.tools.background);
        if let Some(values) = self.settings.get(filter.name) {
            effect.values.clone_from(values);
        }
        effect
    }

    pub(crate) fn start_filter(&mut self, ctx: &Context, filter: &'static Filter) {
        if !self.has_pixels() {
            return;
        }
        let id = self.active.unwrap();
        let effect = self.remembered(filter);
        if filter.direct {
            return self.apply(ctx, id, effect);
        }
        let dialog = EffectDialog::new(id, self.document(), effect, Target::Pixels);
        self.open_dialog(dialog);
    }

    /// Returns whether it was an action of this kind.
    fn run_view(&mut self, action: Action) -> bool {
        let o = &mut self.options;
        match action {
            Action::StatusBar => o.status_bar = !o.status_bar,
            Action::Rulers => o.rulers = !o.rulers,
            Action::Grid => o.grid = !o.grid,
            Action::Guides => o.guides = !o.guides,
            Action::SnapToGrid => o.snap_to_grid = !o.snap_to_grid,
            Action::SnapToGuides => o.snap_to_guides = !o.snap_to_guides,
            Action::ViewPaletteTransparency => {
                o.palette_transparency = !o.palette_transparency;
                self.windows.iter_mut().for_each(|w| w.view.refresh());
            }
            Action::GridOptions => {
                let dialog = GridDialog::new(o);
                self.open_dialog(dialog);
            }
            Action::Preferences => {
                let dialog = PreferencesDialog::new(&self.preferences);
                self.open_dialog(dialog);
            }
            Action::About => self.open_dialog(AboutDialog),
            Action::ZoomIn => self.active_window().unwrap().view.zoom_in(),
            Action::ZoomOut => self.active_window().unwrap().view.zoom_out(),
            Action::ActualSize => self.active_window().unwrap().view.zoom = 1.0,
            Action::Fit => self.active_window().unwrap().view.fit = true,
            _ => return false,
        }
        true
    }

    /// Returns whether it was an action of this kind.
    fn run_layer(&mut self, ctx: &Context, action: Action) -> bool {
        let id = self.active.unwrap_or(0);
        let paper = self.tools.background;
        let Some(doc) = self.active_document() else {
            return false;
        };
        let (w, h) = (doc.state().width(), doc.state().height());
        let blank = move || Arc::new(Image::new(w, h, [0; 4]));
        match action {
            Action::NewRasterLayer => doc.change("New Raster Layer", true, |s| {
                s.insert(Layer::new(s.free_name("Layer"), Kind::Raster, blank()));
            }),
            Action::NewVectorLayer => doc.change("New Vector Layer", true, |s| {
                s.insert(Layer::new(s.free_name("Vector"), Kind::Vector, blank()));
            }),
            Action::NewAdjustment(filter) => {
                let effect = self.remembered(filter);
                if filter.params.is_empty() {
                    self.add_adjustment(id, effect);
                } else {
                    let doc = self.active_document().unwrap();
                    let dialog = EffectDialog::new(id, doc, effect, Target::NewLayer);
                    self.open_dialog(dialog);
                }
            }
            Action::DuplicateLayer => {
                doc.change("Duplicate Layer", true, |s| s.duplicate_layer());
            }
            // Nothing below was changed by a floating selection.
            Action::DeleteLayer if doc.float_position().is_some() => doc.clear("Delete Layer"),
            Action::DeleteLayer => doc.change("Delete Layer", true, |s| s.delete_layer()),
            Action::LayerProperties => {
                let dialog = LayerDialog::new(id, doc);
                self.open_dialog(dialog);
            }
            Action::Defringe => self.open_dialog(DefringeDialog::default()),
            Action::RemoveMatte(matte) => {
                let new = matte.apply(doc.image());
                doc.replace(matte.name(), doc.bounds(), new.pixels());
                self.last = Some(Repeat::Action(action));
            }
            Action::Arrange(to) => {
                let (from, to) = (doc.state().active, to);
                if let Some(place) = doc.state().target(from, to) {
                    doc.change_kept(to.name(), true, |s| s.move_layer(from, place));
                }
            }
            Action::ShowLayers(what) => doc.change_kept("Layer Visibility", true, |s| s.show(what)),
            Action::MergeAll => doc.change("Merge All", true, |s| s.merge_all(paper)),
            Action::MergeVisible => doc.change("Merge Visible", true, |s| s.merge_visible()),
            Action::ConvertToRaster => {
                doc.change("Convert to Raster Layer", true, |s| s.convert_to_raster());
            }
            Action::Promote => doc.change("Promote to Layer", true, |s| s.promote()),
            Action::ActivateLayer(i) => {
                if i < doc.state().layers.len() {
                    // Not worth a step in the history.
                    doc.preview(|s| s.active = i);
                }
            }
            _ => return false,
        }
        ctx.request_repaint();
        true
    }

    pub(crate) fn add_adjustment(&mut self, id: u64, effect: Effect) {
        let Some(w) = self.window(id) else {
            return;
        };
        w.doc.change("New Adjustment Layer", true, |s| {
            // It works where it is opaque, so a selection limits it.
            let mut area = Image::new(s.width(), s.height(), [255; 4]);
            if let Some(mask) = s.selection.clone() {
                let width = area.width() as i32;
                for (i, p) in area.pixels_mut().iter_mut().enumerate() {
                    p[3] = mask.get(i as i32 % width, i as i32 / width);
                }
            }
            let name = s.free_name(effect.name());
            s.insert(Layer::new(name, Kind::Adjustment(effect), Arc::new(area)));
        });
    }

    fn run_color(&mut self, ctx: &Context, action: Action) {
        let id = self.active.unwrap_or(0);
        match action {
            Action::Split(model) => {
                let w = self.active_window().unwrap();
                let stem = w.name.rsplit_once('.').map_or(&*w.name, |(stem, _)| stem).to_owned();
                let parts = model.split(w.doc.merged());
                for (image, channel) in parts.into_iter().zip(model.channels()) {
                    self.add_document(format!("{stem} {channel}"), Document::opaque(image));
                }
            }
            Action::Combine(model) => {
                let dialog = CombineDialog::new(model, self);
                self.open_dialog(dialog);
            }
            Action::EditPalette => {
                let colors = self.document().state().palette.clone().unwrap();
                self.open_dialog(PaletteDialog::new(id, colors.to_vec()));
            }
            Action::LoadPalette => {
                self.palette_file = Some(platform::open_palette(ctx));
            }
            Action::SavePalette => {
                let colors = self.document().state().palette.clone().unwrap();
                let text = palette::write(&colors).into_bytes();
                self.saving = Some(platform::save_other(ctx, "Palettes", "pal", "palette", text));
            }
            Action::PaletteTransparency => {
                let dialog = TransparencyDialog::new(self.document());
                self.open_dialog(dialog);
            }
            Action::CountColors => {
                let count = palette::count_colors(self.document().merged());
                let text = match count {
                    1 => "The image contains 1 colour.".to_owned(),
                    n => format!("The image contains {n} different colours."),
                };
                self.open_dialog(Message(text));
            }
            Action::Decrease(depth) => self.open_dialog(DepthDialog::new(depth)),
            Action::Increase(count) => {
                self.document().change("Increase Color Depth", true, |s| match count {
                    None => (s.palette, s.transparent) = (None, None),
                    Some(n) => {
                        if let Some(colors) = &mut s.palette {
                            Arc::make_mut(colors).resize(n, [0; 3]);
                        }
                    }
                });
            }
            _ => {}
        }
    }
}
