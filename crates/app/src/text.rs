//! The options of the Text tool and the fonts that it can use.

use eframe::egui::{self, Context, RichText, Ui};
use engine::Rect;
use engine::material::Ink;
use engine::text::{Align, CreateAs, Fonts, MAX_SIZE, Role, Text, TextStyle};

use crate::platform::{self, Loaded, Progress, Task};
use crate::tools::{combo, number};

/// Used until the user chooses a font, if they are available.
const PREFERRED: [&str; 6] =
    ["Arial", "Liberation Sans", "Helvetica", "DejaVu Sans", "Roboto", "Noto Sans"];

pub struct TextOptions {
    pub style: TextStyle,
    pub create: CreateAs,
    /// Whether the user has chosen a font.
    chosen: bool,
    fonts: Option<Fonts>,
    families: Vec<String>,
    /// Counts how often fonts were added, because that can change how text looks.
    pub version: u32,
    /// What to look for in the list of fonts.
    search: String,
    finding: Option<Task<Fonts>>,
    /// Font files on their way.
    loading: Vec<Task<Vec<Loaded>>>,
}

impl Default for TextOptions {
    fn default() -> Self {
        Self {
            style: TextStyle::default(),
            create: CreateAs::Floating,
            chosen: false,
            fonts: None,
            families: Vec::new(),
            version: 0,
            search: String::new(),
            finding: None,
            loading: Vec::new(),
        }
    }
}

impl TextOptions {
    /// Finds the fonts when they are needed for the first time. Returns what went
    /// wrong, if anything.
    pub fn poll(&mut self, ctx: &Context) -> Option<String> {
        if self.fonts.is_none() && self.finding.is_none() {
            self.finding = Some(Task::run(ctx, Fonts::installed));
            self.loading = platform::fetch_fonts(ctx);
        }
        match self.finding.as_ref().map(|t| t.poll()) {
            Some(Progress::Done(fonts)) => {
                self.finding = None;
                self.set_fonts(fonts);
            }
            Some(Progress::Failed) => {
                self.finding = None;
                self.set_fonts(Fonts::default());
            }
            _ => {}
        }
        let mut problem = None;
        if self.fonts.is_some() {
            let mut files = Vec::new();
            self.loading.retain(|task| match task.poll() {
                Progress::Pending => true,
                Progress::Done(new) => {
                    files.extend(new);
                    false
                }
                Progress::Failed => false,
            });
            for (name, content) in files {
                let added = content.map(|c| self.add_font(c));
                match added {
                    Ok(true) => {}
                    Ok(false) => problem = Some(format!("{name} is not a font.")),
                    Err(e) => problem = Some(format!("{name} could not be loaded. {e}")),
                }
            }
        }
        problem
    }

    fn set_fonts(&mut self, mut fonts: Fonts) {
        if fonts.families().is_empty() {
            // Those of the interface are better than nothing.
            for font in egui::FontDefinitions::default().font_data.values() {
                fonts.add((*font.font).as_ref().to_vec());
            }
        }
        self.fonts = Some(fonts);
        self.refresh();
    }

    fn refresh(&mut self) {
        self.version += 1;
        self.families = self.fonts.as_ref().map_or(Vec::new(), |f| f.families());
        if !self.chosen {
            let known = |name: &&str| self.families.iter().any(|f| f == name);
            let best = PREFERRED.iter().copied().find(known);
            let first = self.families.first().map(|f| &**f);
            self.style.family = best.or(first).unwrap_or_default().to_owned();
        }
    }

    /// Adds the content of a font file. Returns whether it is one.
    pub fn add_font(&mut self, file: Vec<u8>) -> bool {
        let names = self.fonts.get_or_insert_default().add(file);
        self.refresh();
        !names.is_empty()
    }

    pub fn choose(&mut self, family: &str) {
        family.clone_into(&mut self.style.family);
        self.chosen = true;
    }

    /// The names of all fonts that were found so far.
    pub fn families(&self) -> &[String] {
        &self.families
    }

    /// Whether there may be more fonts soon.
    pub fn is_loading(&self) -> bool {
        self.fonts.is_none() || !self.loading.is_empty()
    }

    /// The file of a font for the interface, if it has letters.
    pub fn file(&mut self, family: &str) -> Option<(Vec<u8>, u32)> {
        self.fonts.as_mut()?.file(family)
    }

    /// `None` while the fonts are not known yet.
    pub fn draw(
        &mut self,
        text: &str,
        ink: impl Fn(Role, Rect) -> Option<Ink>,
    ) -> Option<Result<Option<Text>, String>> {
        let fonts = self.fonts.as_mut()?;
        Some(fonts.draw(text, &self.style, ink))
    }

    pub fn ui(&mut self, ui: &mut Ui) {
        self.font_ui(ui);
        let s = &mut self.style;
        number(ui, "Size:", &mut s.size, 1.0..=MAX_SIZE, " px");
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.x = 1.0;
            for (value, text, name) in [
                (&mut s.bold, RichText::new("B").strong(), "Bold"),
                (&mut s.italic, RichText::new("I").italics(), "Italic"),
                (&mut s.underline, RichText::new("U").underline(), "Underline"),
                (&mut s.strikeout, RichText::new("S").strikethrough(), "Strikeout"),
            ] {
                let button = egui::Button::selectable(*value, text).min_size([20.0, 20.0].into());
                let response = ui.add(button).on_hover_text(name);
                if response.clicked() {
                    *value = !*value;
                }
                response.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::Button, true, *value, name)
                });
            }
        });
        combo(
            ui,
            "align",
            &mut s.align,
            &[Align::Left, Align::Center, Align::Right],
            |a| match a {
                Align::Left => "Left",
                Align::Center => "Center",
                Align::Right => "Right",
            },
        )
        .on_hover_text("Alignment");
        number(ui, "Outline:", &mut s.outline, 0.0..=255.0, " px")
            .on_hover_text("A line around the letters in the background colour");
        ui.checkbox(&mut s.auto_kern, "Auto kern");
        number(ui, "Kerning:", &mut s.kerning, -500.0..=500.0, " px")
            .on_hover_text("Additional space between letters");
        number(ui, "Leading:", &mut s.leading, -2000.0..=2000.0, " px")
            .on_hover_text("Additional space between lines");
        ui.checkbox(&mut s.antialias, "Antialias");
        combo(ui, "create", &mut self.create, &CreateAs::ALL, CreateAs::name)
            .on_hover_text("What the text becomes");
    }

    fn font_ui(&mut self, ui: &mut Ui) {
        let mut picked = None;
        let current = if self.fonts.is_some() { &*self.style.family } else { "Finding fonts…" };
        egui::ComboBox::from_id_salt("font")
            .selected_text(current)
            .width(140.0)
            .truncate()
            .height(400.0)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show_ui(ui, |ui| {
                picked = font_list(ui, &self.families, &mut self.search, &self.style.family);
                ui.separator();
                if ui.button("Load Font File…").clicked() {
                    self.loading.push(platform::open_fonts(ui.ctx()));
                    ui.close();
                }
            })
            .response
            .on_hover_text("Font");
        if let Some(name) = picked {
            self.choose(&name);
        }
    }
}

/// Lets the user search and choose a font, inside of a popup.
pub fn font_list(
    ui: &mut Ui,
    families: &[String],
    search: &mut String,
    current: &str,
) -> Option<String> {
    let mut picked = None;
    ui.set_width(240.0);
    let field = egui::TextEdit::singleline(search).hint_text("Search");
    let field = ui.add(field.desired_width(f32::INFINITY));
    if ui.memory(|m| m.focused()).is_none() {
        field.request_focus();
    }
    let wanted = search.to_lowercase();
    let found: Vec<&String> =
        families.iter().filter(|f| f.to_lowercase().contains(&wanted)).collect();
    let row = ui.spacing().interact_size.y;
    let area = egui::ScrollArea::vertical().max_height(300.0).auto_shrink(false);
    area.min_scrolled_height(300.0).show_rows(ui, row, found.len(), |ui, rows| {
        let rows_down = egui::Layout::top_down_justified(egui::Align::LEFT);
        ui.with_layout(rows_down, |ui| {
            for name in &found[rows] {
                let button = egui::Button::selectable(**name == current, *name).truncate();
                if ui.add(button).clicked() {
                    picked = Some((*name).clone());
                    ui.close();
                }
            }
        });
    });
    if picked.is_some() {
        search.clear();
    }
    picked
}
