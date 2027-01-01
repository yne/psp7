//! The main window: open images, running work and what is around them.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui::{self, Context, Frame, Id, Panel, Rect, Ui, ViewportCommand};
use engine::codec::{ExportOptions, Format};
use engine::document::State;
use engine::effects::{Effect, Source};
use engine::material::Gradient;
use engine::{Document, Image, Rgba, palette};

use crate::actions::{Action, Repeat};
use crate::canvas::{Surroundings, View, zoom_label};
use crate::clipboard::Pasting;
use crate::dialogs::gradient::GradientDialog;
use crate::dialogs::{ConfirmExit, Dialog, Message, file_size};
use crate::guides::ViewOptions;
use crate::materials::{Kind, as_pattern};
use crate::panel::HistogramView;
use crate::platform::{self, Loaded, Progress, Saved, Task};
use crate::preferences::{self, Preferences, accent, bench, on_accent, scale, shade};
use crate::tools::{Tool, ToolState};

/// Names in the storage.
const PREFERENCES: &str = "preferences";
const GRADIENTS: &str = "gradients";

type EffectResult = (engine::Rect, Vec<Rgba>);
type Decoding = Task<Result<(Image, Format), String>>;

/// One open image.
pub(crate) struct Window {
    pub id: u64,
    pub name: String,
    pub doc: Document,
    pub view: View,
    pub working: Option<(Effect, Task<EffectResult>)>,
    /// How and where it was saved last, since it was opened.
    pub saved: Option<(ExportOptions, PathBuf)>,
}

/// An image on its way to a file.
struct Writing {
    window: u64,
    version: u64,
    options: ExportOptions,
    place: PathBuf,
    step: Step,
    /// Whether the user wants to save once more after this.
    again: bool,
}

enum Step {
    Encoding(Task<Result<Vec<u8>, String>>),
    Writing(Task<Result<(), String>>),
}

pub struct App {
    pub(crate) windows: Vec<Window>,
    pub(crate) active: Option<u64>,
    pub(crate) next_id: u64,
    pub tools: ToolState,
    pub options: ViewOptions,
    pub preferences: Preferences,
    /// What the interface looks like at the moment.
    applied: Preferences,
    /// The font of the interface, and how many fonts were known then.
    font: (Option<String>, u32),
    /// What will be there after the next start.
    stored: (Preferences, Vec<Arc<Gradient>>),
    /// At most one is open, and it blocks everything else.
    pub(crate) dialog: Option<Box<dyn Dialog>>,
    /// Picked from a menu or panel in this frame.
    pub(crate) chosen: Option<Action>,
    pub(crate) last: Option<Repeat>,
    /// Settings are remembered between uses.
    pub(crate) save_options: ExportOptions,
    pub(crate) settings: HashMap<&'static str, Vec<f32>>,
    pub(crate) clipboard: Option<Arc<Image>>,
    /// Whether other programs may have copied an image.
    pub(crate) system_clipboard: bool,
    pub(crate) pasting: Option<Pasting>,
    pub(crate) histogram: HistogramView,
    /// The state before a layer setting is being dragged.
    pub(crate) adjusting: Option<(u64, State)>,
    pub(crate) loading: Vec<Task<Vec<Loaded>>>,
    pub(crate) palette_file: Option<Task<Vec<Loaded>>>,
    pub(crate) saving: Option<Task<Saved>>,
    writing: Vec<Writing>,
    decoding: Vec<(String, Decoding)>,
    pub(crate) problems: Vec<String>,
    pub(crate) allowed_to_exit: bool,
    /// What draws the interface.
    pub(crate) graphics: String,
    #[cfg(target_arch = "wasm32")]
    warned: bool,
    #[cfg(target_os = "android")]
    _quit: crate::android::Quit,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let stored = |key| cc.storage.and_then(|s| eframe::get_value(s, key));
        let mut preferences: Preferences = stored(PREFERENCES).unwrap_or_default();
        preferences.apply(&cc.egui_ctx);
        let mut tools = ToolState::default();
        let made = cc.storage.and_then(|s| eframe::get_value::<Vec<Vec<u8>>>(s, GRADIENTS));
        let made = made.unwrap_or_default().into_iter().flat_map(|g| Gradient::parse(&g));
        tools.materials.made = made.flatten().map(Arc::new).collect();
        for kind in Kind::ALL {
            for folder in preferences.folders(kind) {
                tools.materials.load_folder(&cc.egui_ctx, kind, folder);
            }
        }
        let graphics = cc.wgpu_render_state.as_ref().map_or("Unknown".into(), |state| {
            let info = state.adapter.get_info();
            format!("{:?} {}", info.backend, info.name).trim().to_owned()
        });
        Self {
            stored: (preferences.clone(), tools.materials.made.clone()),
            applied: preferences.clone(),
            font: (None, 0),
            preferences,
            windows: Vec::new(),
            active: None,
            next_id: 1,
            tools,
            options: ViewOptions::default(),
            dialog: None,
            chosen: None,
            last: None,
            save_options: ExportOptions::default(),
            settings: HashMap::new(),
            clipboard: None,
            system_clipboard: true,
            pasting: None,
            histogram: HistogramView::default(),
            adjusting: None,
            loading: Vec::new(),
            palette_file: None,
            saving: None,
            writing: Vec::new(),
            decoding: Vec::new(),
            problems: Vec::new(),
            allowed_to_exit: false,
            graphics,
            #[cfg(target_arch = "wasm32")]
            warned: false,
            #[cfg(target_os = "android")]
            _quit: crate::android::Quit,
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn open_path(&mut self, ctx: &Context, path: PathBuf) {
        self.loading.push(platform::read_file(ctx, path));
    }

    pub fn add_image(&mut self, name: String, image: Image) {
        self.add_document(name, Document::new(image));
    }

    pub fn add_document(&mut self, name: String, mut doc: Document) {
        if cfg!(target_arch = "wasm32") {
            doc.undo_limit_bytes = 256 << 20;
        }
        let id = self.next_id;
        self.next_id += 1;
        let view = View::new(&doc, id);
        self.windows.push(Window { id, name, doc, view, working: None, saved: None });
        self.active = Some(id);
    }

    pub(crate) fn window(&mut self, id: u64) -> Option<&mut Window> {
        self.windows.iter_mut().find(|w| w.id == id)
    }

    pub(crate) fn active_window(&mut self) -> Option<&mut Window> {
        let id = self.active?;
        self.window(id)
    }

    /// The document of the active window, unless something is in progress.
    pub fn active_document(&mut self) -> Option<&mut Document> {
        let w = self.active_window()?;
        (w.working.is_none() && !w.view.is_busy()).then_some(&mut w.doc)
    }

    /// Where the active image is on screen, including parts scrolled out of view.
    pub fn image_placement(&mut self) -> Option<Rect> {
        self.active_window().map(|w| w.view.placement)
    }

    pub(crate) fn open_dialog(&mut self, dialog: impl Dialog + 'static) {
        self.dialog = Some(Box::new(dialog));
    }

    /// What Edit > Repeat would do.
    pub(crate) fn last_name(&self) -> Option<&'static str> {
        Some(match self.last.as_ref()? {
            Repeat::Effect(e) => e.name(),
            Repeat::Operation(op) => op.name(),
            Repeat::Action(Action::Flip) => "Flip",
            Repeat::Action(Action::Mirror) => "Mirror",
            Repeat::Action(Action::Clear) => "Clear",
            Repeat::Action(Action::RemoveMatte(m)) => m.name(),
            Repeat::Action(_) => "",
        })
    }

    /// Remembers what the next File > Save does.
    pub fn was_saved(&mut self, id: u64, version: u64, place: PathBuf, options: ExportOptions) {
        let name = platform::file_name(&place);
        if let Some(w) = self.window(id) {
            w.doc.mark_saved(version);
            w.name = name;
            w.saved = Some((options, place));
        }
    }

    /// Saves in the same way and to the same place as the last time.
    pub(crate) fn save(&mut self, ctx: &Context, id: u64) {
        if let Some(writing) = self.writing.iter_mut().find(|w| w.window == id) {
            writing.again = true;
            return;
        }
        let Some(w) = self.window(id) else {
            return;
        };
        let Some((options, place)) = w.saved.clone() else {
            return;
        };
        let version = w.doc.version();
        let step = Step::Encoding(platform::encode(ctx, w.doc.flattened(), options.clone()));
        self.writing.push(Writing { window: id, version, options, place, step, again: false });
    }

    fn poll_writing(&mut self, ctx: &Context) {
        for mut writing in std::mem::take(&mut self.writing) {
            let result = match &writing.step {
                Step::Encoding(task) => match task.poll() {
                    Progress::Pending => None,
                    Progress::Done(Ok(content)) => {
                        let (place, format) = (writing.place.clone(), writing.options.format);
                        let task = platform::write_file(ctx, place, format, content);
                        writing.step = Step::Writing(task);
                        ctx.request_repaint();
                        None
                    }
                    Progress::Done(Err(e)) => Some(Err(e)),
                    Progress::Failed => Some(Err("It could not be encoded.".into())),
                },
                Step::Writing(task) => match task.poll() {
                    Progress::Pending => None,
                    Progress::Done(result) => Some(result),
                    Progress::Failed => Some(Err(String::new())),
                },
            };
            match result {
                None => self.writing.push(writing),
                Some(Ok(())) => {
                    let Writing { window, version, place, options, again, .. } = writing;
                    self.was_saved(window, version, place, options);
                    if again {
                        self.save(ctx, window);
                    }
                }
                Some(Err(e)) => {
                    let place = platform::place_name(&writing.place);
                    self.problems.push(format!("{place} could not be saved. {e}"));
                }
            }
        }
    }

    fn poll_tasks(&mut self, ctx: &Context) {
        self.poll_writing(ctx);
        let mut loaded = Vec::new();
        self.loading.retain(|task| match task.poll() {
            Progress::Pending => true,
            Progress::Done(files) => {
                loaded.extend(files);
                false
            }
            Progress::Failed => false,
        });
        for (name, content) in loaded {
            match content {
                Ok(bytes) => {
                    let task = Task::run(ctx, move || engine::codec::decode(&bytes));
                    self.decoding.push((name, task));
                }
                Err(e) => self.problems.push(format!("{name} could not be read. {e}")),
            }
        }
        let mut decoded = Vec::new();
        self.decoding.retain(|(name, task)| match task.poll() {
            Progress::Pending => true,
            Progress::Done(result) => {
                decoded.push((name.clone(), result));
                false
            }
            Progress::Failed => {
                decoded.push((name.clone(), Err("The file may be damaged.".into())));
                false
            }
        });
        for (name, result) in decoded {
            match result {
                Ok((image, format)) => {
                    self.save_options.format = format;
                    // Some files cannot store transparency, so there is none.
                    let opaque = match format {
                        Format::Jpeg => true,
                        Format::Bmp => !image.has_transparency(),
                        Format::Png | Format::WebP | Format::Heif | Format::Avif => false,
                    };
                    let doc = if opaque { Document::opaque(image) } else { Document::new(image) };
                    self.add_document(name, doc);
                }
                Err(e) => self.problems.push(format!("{name} could not be opened. {e}")),
            }
        }
        for w in &mut self.windows {
            let Some((effect, task)) = &w.working else {
                continue;
            };
            match task.poll() {
                Progress::Pending => continue,
                Progress::Done((area, pixels)) => {
                    w.doc.replace_freely(effect.name(), area, &pixels);
                }
                Progress::Failed => {
                    self.problems.push(format!("{} could not be applied.", effect.name()));
                }
            }
            w.working = None;
        }
        if let Some(task) = &self.saving {
            match task.poll() {
                Progress::Pending => {}
                Progress::Done(result) => {
                    self.saving = None;
                    self.problems.extend(result.err());
                }
                Progress::Failed => self.saving = None,
            }
        }
        if let Some(task) = &self.palette_file {
            match task.poll() {
                Progress::Pending => {}
                Progress::Done(files) => {
                    self.palette_file = None;
                    for (name, content) in files {
                        self.load_palette(&name, content);
                    }
                }
                Progress::Failed => self.palette_file = None,
            }
        }
    }

    fn load_palette(&mut self, name: &str, content: Result<Vec<u8>, String>) {
        let colors = content.and_then(|c| palette::parse(&String::from_utf8_lossy(&c)));
        match colors {
            Ok(colors) => self.open_dialog(crate::dialogs::color::LoadDialog::new(colors)),
            Err(e) => self.problems.push(format!("{name} could not be loaded. {e}")),
        }
    }

    pub(crate) fn apply(&mut self, ctx: &Context, id: u64, effect: Effect) {
        self.last = Some(Repeat::Effect(effect.clone()));
        if let Some(w) = self.window(id) {
            let (image, mask) = (w.doc.image().clone(), w.doc.selection().cloned());
            let paper = w.doc.hole();
            let run = effect.clone();
            let task = Task::run(ctx, move || {
                let source = Source { image: &image, mask: mask.as_deref(), paper };
                engine::effects::apply(&source, &run)
            });
            w.working = Some((effect, task));
        }
    }

    pub(crate) fn close(&mut self, id: u64) {
        self.windows.retain(|w| w.id != id);
        if self.tools.clone.source.is_some_and(|(source, _)| source == id) {
            self.tools.clone.source = None;
            self.tools.clone.offset = None;
        }
        if self.active == Some(id) {
            self.active = self.windows.last().map(|w| w.id);
        }
    }

    fn unsaved(&self) -> usize {
        self.windows.iter().filter(|w| w.doc.is_modified()).count()
    }

    fn status_bar(&mut self, ui: &mut Ui) {
        let working = self.windows.iter().find_map(|w| w.working.as_ref());
        let hint = match working {
            Some((effect, _)) => format!("{}…", effect.name()),
            None if !self.writing.is_empty() => "Saving…".to_owned(),
            None if !self.decoding.is_empty() => "Opening…".to_owned(),
            None if self.windows.is_empty() => {
                "Open an image with File > Open, or drop one here.".to_owned()
            }
            None => self.tools.tool.hint().to_owned(),
        };
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            self.image_status(ui);
            // Whatever space is left.
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add(egui::Label::new(hint).truncate());
            });
        });
    }

    /// From right to left.
    fn image_status(&mut self, ui: &mut Ui) {
        let Some(w) = self.active_window() else {
            ui.label("Image: None");
            return;
        };
        let state = w.doc.state();
        let colors = match &state.palette {
            Some(p) => format!("{} colours", p.len()),
            None => file_size(w.doc.image().bytes().len() * state.layers.len()),
        };
        ui.label(format!("Image: {} × {} — {colors}", state.width(), state.height()));
        if let Some([x, y]) = w.view.hovered {
            ui.separator();
            ui.label(format!("({x}, {y})"));
        }
        if let Some(s) = w.doc.selection() {
            ui.separator();
            let b = s.bounds();
            ui.label(format!("Selection: {} × {}", b.width(), b.height()));
        }
        ui.separator();
    }

    /// One tab per image, above the active image.
    fn tabs(&mut self, ui: &mut Ui) {
        let mut closing = None;
        for w in &self.windows {
            let active = self.active == Some(w.id);
            let (bar, text) = if active {
                (accent(ui), on_accent(ui))
            } else {
                (shade(ui, 200, 65), shade(ui, 60, 200))
            };
            Frame::new().fill(bar).inner_margin(egui::Margin::symmetric(6, 3)).show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.set_height(20.0 * scale(ui));
                let changed = if w.doc.is_modified() { "*" } else { "" };
                let title = format!("{}{changed} [{}]", w.name, zoom_label(w.view.zoom));
                let title = egui::Label::new(egui::RichText::new(title).color(text))
                    .wrap_mode(egui::TextWrapMode::Extend)
                    .sense(egui::Sense::click());
                let tab = ui.add(title);
                if tab.clicked() {
                    self.active = Some(w.id);
                }
                let cross = egui::Button::new(egui::RichText::new("×").color(text)).frame(false);
                let cross = ui.add(cross).on_hover_text("Close");
                if cross.clicked() || tab.middle_clicked() {
                    closing = Some(w.id);
                }
            });
        }
        if let Some(id) = closing {
            self.active = Some(id);
            self.run(ui.ctx(), Action::Close);
        }
    }

    fn bench(&mut self, ui: &mut Ui) {
        if self.windows.is_empty() {
            return;
        }
        let strip = Frame::new().fill(shade(ui, 225, 30));
        Panel::top("tabs").frame(strip).show_separator_line(false).show(ui, |ui| {
            egui::ScrollArea::horizontal().show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    self.tabs(ui);
                });
            });
        });
        let from = self.tools.clone.source.map(|(id, _)| id).filter(|id| self.active != Some(*id));
        // Only borrowed for this frame: a lasting copy would make edits slow.
        let source = from.and_then(|id| self.window(id)).map(|w| w.doc.merged().clone());
        let blocked = self.dialog.is_some();
        let active = self.active;
        for w in self.windows.iter_mut().filter(|w| Some(w.id) != active) {
            w.view.settle(&mut w.doc);
        }
        let Some(w) = self.windows.iter_mut().find(|w| self.active == Some(w.id)) else {
            return;
        };
        let around = Surroundings {
            tools: &mut self.tools,
            options: &mut self.options,
            source: source.as_ref(),
            locked: w.working.is_some() || blocked,
        };
        ui.push_id(w.id, |ui| w.view.show(ui, &mut w.doc, around));
        self.problems.extend(self.tools.notice.take());
    }

    fn show_dialog(&mut self, ctx: &Context) {
        if self.dialog.is_none()
            && let Some(problem) = self.problems.pop()
        {
            self.open_dialog(Message(problem));
        }
        // Dialogs get access to everything else, and may open another one.
        if let Some(mut dialog) = self.dialog.take()
            && !dialog.show(ctx, self)
        {
            self.dialog = Some(dialog);
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.apply_preferences(&ctx);
        self.store(frame);
        self.poll_materials(&ctx);
        self.poll_tasks(&ctx);
        for w in &mut self.windows {
            w.doc.paper = self.tools.background;
        }
        for file in ctx.input(|i| i.raw.dropped_files.clone()) {
            self.loading.push(platform::read_dropped(&ctx, file));
        }
        if ctx.input(|i| i.viewport().close_requested())
            && !self.allowed_to_exit
            && self.unsaved() > 0
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            // An open dialog comes first; closing can be tried again after it.
            self.dialog.get_or_insert(Box::new(ConfirmExit));
        }
        #[cfg(target_arch = "wasm32")]
        if self.warned != (self.unsaved() > 0) {
            self.warned = !self.warned;
            platform::warn_before_leaving(self.warned);
        }
        self.handle_shortcuts(&ctx);
        self.poll_clipboard(&ctx);

        // The system shows its own bars in front of the edges, in white.
        #[cfg(target_os = "android")]
        let ui = {
            ui.painter().rect_filled(ctx.viewport_rect(), 0.0, egui::Color32::BLACK);
            &mut ui.new_child(egui::UiBuilder::new().max_rect(ctx.content_rect()))
        };

        self.tools.hovered_color = None;
        Panel::top("menu").show(ui, |ui| self.menus(ui));
        Panel::top("options").show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.set_min_height(24.0 * scale(ui));
                self.tools.options_ui(ui, self.active);
            });
        });
        if self.options.status_bar {
            Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
        }
        // Drawn by the windows below, so the colour is known one frame later.
        let hovered = Id::unique("hovered colour");
        self.tools.hovered_color = ctx.data(|d| d.get_temp(hovered));
        Panel::right("panel").resizable(false).exact_size(151.0 * scale(ui)).show(ui, |ui| {
            ui.add_space(4.0);
            self.right_panel(ui);
        });
        self.tools.hovered_color = None;
        egui::CentralPanel::default()
            .frame(Frame::new().fill(bench(ui.ctx())))
            .show(ui, |ui| self.bench(ui));
        ctx.data_mut(|d| match self.tools.hovered_color {
            Some(c) => {
                d.insert_temp(hovered, c);
            }
            None => {
                d.remove_temp::<Rgba>(hovered);
            }
        });
        self.show_dialog(&ctx);
    }

    #[cfg(target_os = "android")]
    fn raw_input_hook(&mut self, ctx: &Context, input: &mut egui::RawInput) {
        crate::android::add_input(ctx, input);
        for place in crate::android::take_opened() {
            self.open_path(ctx, place);
        }
    }

    #[cfg(target_os = "android")]
    fn output_hook(&mut self, _: &Context, output: &mut egui::FullOutput) {
        crate::android::take_output(output);
    }

    /// Whatever has to be kept was stored already.
    fn persist_egui_memory(&self) -> bool {
        false
    }
}

impl App {
    fn apply_preferences(&mut self, ctx: &Context) {
        if self.applied != self.preferences {
            self.preferences.apply(ctx);
            self.applied = self.preferences.clone();
        }
        let wanted = &self.preferences.font;
        if self.font.0 == *wanted {
            return;
        }
        let Some(family) = wanted else {
            preferences::set_font(ctx, None);
            self.font = (None, 0);
            return;
        };
        self.problems.extend(self.tools.text.poll(ctx));
        let version = self.tools.text.version;
        // Looks again when there are more fonts.
        if self.font.1 == version && self.tools.text.is_loading() {
            return;
        }
        self.font.1 = version;
        let file = self.tools.text.file(family);
        if file.is_some() || !self.tools.text.is_loading() {
            // A font that is gone stays chosen, in case it comes back.
            preferences::set_font(ctx, file);
            self.font.0 = Some(family.clone());
        }
    }

    /// Keeps the preferences and gradients, as soon as the user is done with them.
    fn store(&mut self, frame: &mut eframe::Frame) {
        let made = &self.tools.materials.made;
        let same = self.stored.0 == self.preferences && self.stored.1 == *made;
        if self.dialog.is_some() || same {
            return;
        }
        self.stored = (self.preferences.clone(), made.clone());
        if let Some(storage) = frame.storage_mut() {
            eframe::set_value(storage, PREFERENCES, &self.preferences);
            let files: Vec<Vec<u8>> = made.iter().map(|g| g.write()).collect();
            eframe::set_value(storage, GRADIENTS, &files);
            storage.flush();
        }
    }

    fn poll_materials(&mut self, ctx: &Context) {
        self.problems.extend(self.tools.materials.poll(ctx));
        if let Some((kind, task)) = &self.tools.materials.folder {
            let kind = *kind;
            match task.poll() {
                Progress::Pending => {}
                Progress::Done(Some(path)) => {
                    self.tools.materials.folder = None;
                    let known = self.preferences.folders(kind);
                    if !known.contains(&path) {
                        known.push(path.clone());
                    }
                    self.tools.materials.load_folder(ctx, kind, &path);
                }
                _ => self.tools.materials.folder = None,
            }
        }
        if let Some(side) = self.tools.materials.edit.take() {
            let gradient = (**self.tools.materials.gradient(side)).clone();
            self.open_dialog(GradientDialog::new(side, gradient));
        }
        // Only while they are shown: lasting copies would make edits slow.
        let browsing = self.tools.materials.browsing;
        if browsing && self.tools.materials.images.len() != self.windows.len() {
            ctx.request_repaint();
        }
        let images = self.windows.iter_mut().filter(|_| browsing);
        let images = images.map(|w| as_pattern(&w.name, w.doc.merged())).collect();
        self.tools.materials.set_images(images);
    }

    pub fn select_tool(&mut self, tool: Tool) {
        self.tools.tool = tool;
    }
}
