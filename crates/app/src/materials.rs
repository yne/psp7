//! Styles and textures of the foreground and background: choosing, adjusting and
//! loading them.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use eframe::egui::{
    self, Color32, Context, Popup, PopupCloseBehavior, Pos2, Rect, Response, Sense, Stroke,
    StrokeKind, TextureHandle, TextureOptions, Ui, Vec2, pos2, vec2,
};
use engine::material::{Gradient, GradientFill, Ink, Material, PatternFill, Spread, Style, Tile};
use engine::{Image, tiles};

use crate::dialogs::effect::dial;
use crate::dialogs::{number_row, rows};
use crate::platform::{self, Loaded, Progress, Task};
use crate::preferences::{accent, scale};

const SIDES: [&str; 2] = ["Foreground", "Background"];
/// The side of the pictures to choose from.
const THUMB: f32 = 44.0;
const COLUMNS: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Gradient,
    Pattern,
    Texture,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Gradient, Kind::Pattern, Kind::Texture];

    pub fn plural(self) -> &'static str {
        match self {
            Kind::Gradient => "gradients",
            Kind::Pattern => "patterns",
            Kind::Texture => "textures",
        }
    }
}

/// Something that was in a file.
enum Thing {
    Gradients(Vec<Gradient>),
    Tile(Arc<Tile>),
}

/// A file's name and what was in it.
type Read = (String, Result<Thing, String>);

/// What a picture was made of: material, own colour, both colours and size.
type Look = (Material, [u8; 3], [[u8; 3]; 2], [u32; 2]);

pub struct Materials {
    /// For the foreground and background.
    pub sides: [Material; 2],
    /// What each side returns to when its style or texture is turned on again.
    last: [(GradientFill, PatternFill, Arc<Tile>); 2],
    /// Made with the gradient editor. They are kept when the program ends.
    pub made: Vec<Arc<Gradient>>,
    /// From files.
    gradients: Vec<Arc<Gradient>>,
    patterns: Vec<Arc<Tile>>,
    textures: Vec<Arc<Tile>>,
    /// Open images, which can be used as patterns.
    pub images: Vec<Arc<Tile>>,
    /// Whether the user is choosing a pattern.
    pub browsing: bool,
    /// Files on their way, and what is being made of them.
    loading: Vec<(Kind, Task<Vec<Loaded>>)>,
    reading: Vec<(Kind, Task<Vec<Read>>)>,
    pub folder: Option<(Kind, Task<Option<String>>)>,
    /// Asks for the gradient editor, for one of the sides.
    pub edit: Option<usize>,
    pictures: HashMap<(u8, usize), (Look, TextureHandle)>,
}

impl Default for Materials {
    fn default() -> Self {
        let last = || {
            (
                GradientFill::new(tiles::gradients()[0].clone()),
                PatternFill::new(tiles::patterns()[0].clone()),
                tiles::textures()[0].clone(),
            )
        };
        Self {
            sides: Default::default(),
            last: [last(), last()],
            made: Vec::new(),
            gradients: Vec::new(),
            patterns: Vec::new(),
            textures: Vec::new(),
            images: Vec::new(),
            browsing: false,
            loading: Vec::new(),
            reading: Vec::new(),
            folder: None,
            edit: None,
            pictures: HashMap::new(),
        }
    }
}

/// Takes the results of what is done.
fn finished<T: Send + 'static>(tasks: &mut Vec<(Kind, Task<T>)>) -> Vec<(Kind, T)> {
    let mut done = Vec::new();
    tasks.retain(|(kind, task)| match task.poll() {
        Progress::Pending => true,
        Progress::Done(result) => {
            done.push((*kind, result));
            false
        }
        Progress::Failed => false,
    });
    done
}

/// Reads a gradient file, or an image to use as pattern or texture.
fn read(kind: Kind, name: &str, content: &[u8]) -> Result<Thing, String> {
    if content.starts_with(b"8BGR") {
        return Gradient::parse(content).map(Thing::Gradients);
    }
    if kind == Kind::Gradient {
        return Err("It is not a gradient.".into());
    }
    let (image, _) = engine::codec::decode(content)?;
    let name = Path::new(name).file_stem().unwrap_or_default().to_string_lossy();
    Ok(Thing::Tile(match kind {
        Kind::Texture => Tile::texture(&name, image),
        _ => Tile::pattern(&name, image),
    }))
}

impl Materials {
    /// Takes over what was loaded. Returns what went wrong, if anything.
    pub fn poll(&mut self, ctx: &Context) -> Option<String> {
        for (kind, files) in finished(&mut self.loading) {
            let work = move || {
                let read = |(name, content): Loaded| {
                    let thing = content.and_then(|c| read(kind, &name, &c));
                    (name, thing)
                };
                files.into_iter().map(read).collect()
            };
            self.reading.push((kind, Task::run(ctx, work)));
        }
        let mut problems = Vec::new();
        for (kind, things) in finished(&mut self.reading) {
            for (name, thing) in things {
                match thing {
                    Ok(thing) => self.add(kind, thing),
                    Err(e) => problems.push(format!("{name} could not be loaded. {e}")),
                }
            }
        }
        let more = problems.len().saturating_sub(1);
        let first = problems.into_iter().next()?;
        Some(if more > 0 { format!("{first} The same goes for {more} more.") } else { first })
    }

    /// Something with the same name is replaced.
    fn add(&mut self, kind: Kind, thing: Thing) {
        match thing {
            Thing::Gradients(all) => {
                for g in all {
                    self.gradients.retain(|old| old.name != g.name);
                    self.gradients.push(Arc::new(g));
                }
            }
            Thing::Tile(tile) => {
                let list =
                    if kind == Kind::Texture { &mut self.textures } else { &mut self.patterns };
                list.retain(|old| old.name != tile.name);
                list.push(tile);
            }
        }
    }

    pub fn is_loading(&self) -> bool {
        !self.loading.is_empty() || !self.reading.is_empty()
    }

    pub fn load_folder(&mut self, ctx: &Context, kind: Kind, path: &str) {
        let task = platform::read_folder(ctx, path.to_owned(), kind == Kind::Gradient);
        self.loading.push((kind, task));
    }

    /// The paint of one side for an area, if there is any.
    pub fn ink(&self, side: usize, colors: [[u8; 3]; 2], area: engine::Rect) -> Option<Ink> {
        self.sides[side].ink(colors[side], colors, area)
    }

    fn remember(&mut self, side: usize) {
        let last = &mut self.last[side];
        match &self.sides[side].style {
            Style::Gradient(fill) => last.0 = fill.clone(),
            Style::Pattern(fill) => last.1 = fill.clone(),
            Style::None | Style::Color => {}
        }
        if let Some(texture) = &self.sides[side].texture {
            last.2 = texture.clone();
        }
    }

    /// The gradient that the editor starts with.
    pub fn gradient(&self, side: usize) -> &Arc<Gradient> {
        &self.last[side].0.gradient
    }

    /// Keeps a gradient from the editor, and uses it.
    pub fn keep(&mut self, side: usize, gradient: Gradient) {
        let gradient = Arc::new(gradient);
        self.made.retain(|g| g.name != gradient.name);
        self.made.push(gradient.clone());
        let fill = GradientFill { gradient, ..self.last[side].0.clone() };
        self.sides[side].style = Style::Gradient(fill);
        self.remember(side);
    }

    fn all_gradients(&self) -> Vec<Arc<Gradient>> {
        let own = self.made.iter().chain(&self.gradients);
        // Changed ones hide those that they were made of.
        let mut names = HashSet::new();
        own.chain(tiles::gradients()).filter(|g| names.insert(&g.name)).cloned().collect()
    }

    fn all_tiles(&self, kind: Kind) -> Vec<Arc<Tile>> {
        let (images, own, others) = match kind {
            Kind::Texture => (&[][..], &self.textures, tiles::textures()),
            _ => (&self.images[..], &self.patterns, tiles::patterns()),
        };
        images.iter().chain(own).chain(others).cloned().collect()
    }

    /// Sets the open images, which are only needed while the user is browsing.
    pub fn set_images(&mut self, images: Vec<Arc<Tile>>) {
        if images.is_empty() && !self.images.is_empty() {
            // Their thumbnails would keep the pixels in memory.
            self.pictures.retain(|(list, _), _| *list != 3 + Kind::Pattern as u8);
        }
        self.images = images;
    }

    /// Shows a material in a rectangle.
    fn picture(&mut self, ui: &Ui, key: (u8, usize), rect: Rect, look: Look) {
        let texture = match self.pictures.get(&key) {
            Some((old, texture)) if *old == look => texture,
            _ => {
                let (material, own, colors, [w, h]) = &look;
                let area = engine::Rect::new(0, 0, *w as i32, *h as i32);
                let ink = material.ink(*own, *colors, area);
                let pixel = |i: u32| {
                    let (x, y) = ((i % w) as i32, (i / w) as i32);
                    let grey = if (x / 5 + y / 5) % 2 == 0 { 255 } else { 204 };
                    // Paper that shows through textures is white.
                    let grey = if material.texture.is_some() { 255 } else { grey };
                    let color = ink.as_ref().map_or([0; 4], |ink| ink.at(x, y));
                    let [r, g, b, _] = engine::raster::over([grey, grey, grey, 255], color, 255);
                    Color32::from_rgb(r, g, b)
                };
                let pixels = (0..w * h).map(pixel).collect();
                let image = egui::ColorImage::new([*w as usize, *h as usize], pixels);
                let texture = ui.ctx().load_texture("material", image, TextureOptions::LINEAR);
                &self.pictures.entry(key).insert_entry((look, texture)).into_mut().1
            }
        };
        let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
        ui.painter().image(texture.id(), rect, uv, Color32::WHITE);
    }

    /// The boxes for the styles and textures, with a button between each pair that
    /// swaps them.
    pub fn boxes_ui(&mut self, ui: &mut Ui, colors: [[u8; 3]; 2], width: f32, height: f32) {
        self.browsing = false;
        for texture in [false, true] {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                self.box_ui(ui, 0, texture, colors, vec2(width, height));
                let what = if texture { "Swap textures" } else { "Swap styles" };
                if swap_button(ui, height).on_hover_text(what).clicked() {
                    let [a, b] = &mut self.sides;
                    if texture {
                        std::mem::swap(&mut a.texture, &mut b.texture);
                    } else {
                        std::mem::swap(&mut a.style, &mut b.style);
                    }
                    (0..2).for_each(|side| self.remember(side));
                }
                self.box_ui(ui, 1, texture, colors, vec2(width, height));
            });
        }
    }

    fn box_ui(
        &mut self,
        ui: &mut Ui,
        side: usize,
        texture: bool,
        colors: [[u8; 3]; 2],
        size: Vec2,
    ) {
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        let material = self.sides[side].clone();
        let (what, name, shown) = if texture {
            let tile = material.texture.as_ref();
            let shown = tile.map(|t| Style::Pattern(PatternFill::new(t.clone())));
            ("texture", tile.map_or("None", |t| &*t.name), shown)
        } else {
            let name = match &material.style {
                Style::None => "None",
                Style::Color => "Color",
                Style::Gradient(fill) => &*fill.gradient.name,
                Style::Pattern(fill) => &*fill.tile.name,
            };
            let shown = (material.style != Style::None).then(|| material.style.clone());
            ("style", name, shown)
        };
        let label = format!("{} {what}: {name}", SIDES[side]);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
        let visuals = *ui.style().interact(&response);
        let inner = rect.shrink(1.0);
        match shown {
            Some(style) => {
                let material = Material { style, texture: None };
                let pixels = [inner.width() as u32, inner.height() as u32].map(|v| v.max(1));
                let key = (texture as u8, side);
                self.picture(ui, key, inner, (material, colors[side], colors, pixels));
            }
            None => {
                ui.painter().rect_filled(rect, 0, visuals.weak_bg_fill);
                crossed(ui, rect.center(), 6.0);
            }
        }
        let line = Stroke::new(1.0, if response.hovered() { accent(ui) } else { FRAME });
        ui.painter().rect_stroke(rect, 0, line, StrokeKind::Inside);
        // Tells that there is more to see.
        let corner = rect.right_bottom() - vec2(1.0, 1.0);
        let tip = vec![corner, corner - vec2(8.0, 0.0), corner - vec2(0.0, 8.0)];
        let edge = Stroke::new(1.0, Color32::WHITE);
        ui.painter().add(egui::Shape::convex_polygon(tip, Color32::BLACK, edge));

        let popup = Popup::menu(&response)
            .align(egui::RectAlign::LEFT_START)
            // Menus hide what buttons look like.
            .style(egui::style::StyleModifier::default())
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside);
        popup.show(|ui| {
            ui.set_width((COLUMNS as f32 * (THUMB + 4.0) + 16.0) * scale(ui).max(1.0));
            ui.strong(format!("{} {what}", SIDES[side]));
            if texture {
                self.texture_ui(ui, side, colors);
            } else {
                self.style_ui(ui, side, colors);
            }
            self.remember(side);
        });
        response.on_hover_text(label);
    }

    fn texture_ui(&mut self, ui: &mut Ui, side: usize, colors: [[u8; 3]; 2]) {
        let mut on = self.sides[side].texture.is_some();
        ui.horizontal(|ui| {
            ui.selectable_value(&mut on, true, "Texture");
            ui.selectable_value(&mut on, false, "None");
        });
        if on != self.sides[side].texture.is_some() {
            self.sides[side].texture = on.then(|| self.last[side].2.clone());
        }
        let current = self.sides[side].texture.as_ref().map_or("", |t| &t.name).to_owned();
        if let Some(tile) = self.tiles_ui(ui, Kind::Texture, &current, colors) {
            self.sides[side].texture = Some(tile);
        }
    }

    fn style_ui(&mut self, ui: &mut Ui, side: usize, colors: [[u8; 3]; 2]) {
        let (gradient, pattern, _) = &self.last[side];
        let choices = [
            ("Color", Style::Color),
            ("Gradient", Style::Gradient(gradient.clone())),
            ("Pattern", Style::Pattern(pattern.clone())),
            ("None", Style::None),
        ];
        let kind = |style: &Style| std::mem::discriminant(style);
        ui.horizontal(|ui| {
            for (name, style) in choices {
                let now = &mut self.sides[side].style;
                if ui.selectable_label(kind(now) == kind(&style), name).clicked() {
                    *now = style;
                }
            }
        });
        match self.sides[side].style.clone() {
            Style::None => {
                ui.label("Leaves no paint.");
            }
            Style::Color => {
                ui.label("Paints with the plain colour.");
            }
            Style::Gradient(mut fill) => {
                let all = self.all_gradients();
                let thumbs =
                    all.iter().map(|g| (&*g.name, Style::Gradient(GradientFill::new(g.clone()))));
                let current = fill.gradient.name.clone();
                if let Some(i) =
                    self.thumbs_ui(ui, Kind::Gradient, thumbs.collect(), &current, colors)
                {
                    fill.gradient = all[i].clone();
                }
                self.gradient_ui(ui, side, &mut fill, colors);
                self.sides[side].style = Style::Gradient(fill);
            }
            Style::Pattern(mut fill) => {
                self.browsing = true;
                let current = fill.tile.name.clone();
                if let Some(tile) = self.tiles_ui(ui, Kind::Pattern, &current, colors) {
                    fill.tile = tile;
                }
                ui.horizontal_top(|ui| {
                    self.preview(ui, side, Style::Pattern(fill.clone()), colors);
                    rows(ui, "pattern settings", |ui| {
                        number_row(ui, "Scale:", &mut fill.scale, 10.0..=250.0, " %");
                        angle_rows(ui, &mut fill.angle);
                    });
                });
                self.sides[side].style = Style::Pattern(fill);
            }
        }
    }

    fn gradient_ui(
        &mut self,
        ui: &mut Ui,
        side: usize,
        fill: &mut GradientFill,
        colors: [[u8; 3]; 2],
    ) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for spread in Spread::ALL {
                ui.selectable_value(&mut fill.spread, spread, spread.name());
            }
        });
        ui.horizontal_top(|ui| {
            let response = self.preview(ui, side, Style::Gradient(fill.clone()), colors);
            let round = fill.spread != Spread::Linear;
            if !round && let Some(p) = response.interact_pointer_pos() {
                let d = p - response.rect.center();
                if d.length() > 2.0 {
                    fill.angle = d.x.atan2(-d.y).to_degrees().round().rem_euclid(360.0);
                }
            }
            if round {
                // The centre can be moved.
                let size = response.rect.size();
                if let Some(p) = response.interact_pointer_pos() {
                    let part = (p - response.rect.min) / size * 100.0;
                    fill.center = [part.x, part.y].map(|v| v.round().clamp(0.0, 100.0));
                }
                let center = response.rect.min + Vec2::from(fill.center) / 100.0 * size;
                for (width, color) in [(3.0, Color32::WHITE), (1.0, Color32::BLACK)] {
                    for arm in [vec2(6.0, 0.0), vec2(0.0, 6.0)] {
                        let line = [center - arm, center + arm];
                        ui.painter().line_segment(line, Stroke::new(width, color));
                    }
                }
            }
            rows(ui, "gradient settings", |ui| {
                if round {
                    let [x, y] = &mut fill.center;
                    number_row(ui, "Horizontal:", x, 0.0..=100.0, " %");
                    number_row(ui, "Vertical:", y, 0.0..=100.0, " %");
                } else {
                    angle_rows(ui, &mut fill.angle);
                }
                number_row(ui, "Repeats:", &mut fill.repeats, 0..=999, "");
                ui.checkbox(&mut fill.invert, "Invert");
                if ui.button("Edit…").clicked() {
                    self.edit = Some(side);
                    ui.close();
                }
            });
        });
    }

    /// Shows a style together with the texture.
    fn preview(
        &mut self,
        ui: &mut Ui,
        side: usize,
        style: Style,
        colors: [[u8; 3]; 2],
    ) -> Response {
        let (rect, response) = ui.allocate_exact_size(vec2(110.0, 90.0), Sense::click_and_drag());
        let material = Material { style, texture: self.sides[side].texture.clone() };
        self.picture(ui, (2, side), rect, (material, colors[side], colors, [110, 90]));
        response
    }

    fn tiles_ui(
        &mut self,
        ui: &mut Ui,
        kind: Kind,
        current: &str,
        colors: [[u8; 3]; 2],
    ) -> Option<Arc<Tile>> {
        let all = self.all_tiles(kind);
        let thumb = |t: &Arc<Tile>| {
            // Large images are shown as a whole.
            let side = t.image.width().max(t.image.height()) as f32;
            let scale = if side > 400.0 { THUMB / side * 100.0 } else { 100.0 };
            Style::Pattern(PatternFill { tile: t.clone(), angle: 0.0, scale })
        };
        let thumbs = all.iter().map(|t| (&*t.name, thumb(t))).collect();
        let chosen = self.thumbs_ui(ui, kind, thumbs, current, colors);
        chosen.map(|i| all[i].clone())
    }

    /// Lets the user choose one of several things, or load others.
    fn thumbs_ui(
        &mut self,
        ui: &mut Ui,
        kind: Kind,
        thumbs: Vec<(&str, Style)>,
        current: &str,
        colors: [[u8; 3]; 2],
    ) -> Option<usize> {
        let mut chosen = None;
        let height = 4.0 * (THUMB + 4.0);
        let area = egui::ScrollArea::vertical().id_salt(kind.plural()).auto_shrink(false);
        area.max_height(height).min_scrolled_height(height).show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(4.0);
            for (row, items) in thumbs.chunks(COLUMNS).enumerate() {
                ui.horizontal(|ui| {
                    for (column, (name, style)) in items.iter().enumerate() {
                        let i = row * COLUMNS + column;
                        let (rect, response) =
                            ui.allocate_exact_size(Vec2::splat(THUMB), Sense::click());
                        let selected = *name == current;
                        response.widget_info(|| {
                            egui::WidgetInfo::selected(egui::Role::Button, true, selected, *name)
                        });
                        if response.clicked() {
                            chosen = Some(i);
                        }
                        if !ui.is_rect_visible(rect) {
                            continue;
                        }
                        let material = Material { style: style.clone(), texture: None };
                        let look = (material, colors[0], colors, [THUMB as u32; 2]);
                        self.picture(ui, (3 + kind as u8, i), rect, look);
                        let (width, color) = match (selected, response.hovered()) {
                            (true, _) => (3.0, accent(ui)),
                            (_, true) => (2.0, accent(ui)),
                            _ => (1.0, FRAME),
                        };
                        let line = Stroke::new(width, color);
                        ui.painter().rect_stroke(rect, 0, line, StrokeKind::Inside);
                        response.on_hover_text(*name);
                    }
                });
            }
        });
        ui.horizontal(|ui| {
            let hint = match kind {
                Kind::Gradient => "Gradients from Paint Shop Pro (.jgd) or Photoshop (.grd)",
                _ => "Images of any kind",
            };
            if ui.button("Load Files…").on_hover_text(hint).clicked() {
                let gradients = kind == Kind::Gradient;
                self.loading.push((kind, platform::open_materials(ui.ctx(), gradients)));
            }
            if cfg!(not(target_arch = "wasm32"))
                && ui
                    .button("Add Folder…")
                    .on_hover_text("Everything in it is loaded now and whenever the program starts")
                    .clicked()
            {
                self.folder = Some((kind, platform::choose_folder(ui.ctx())));
            }
        });
        chosen
    }
}

fn angle_rows(ui: &mut Ui, angle: &mut f32) {
    number_row(ui, "Angle:", angle, 0.0..=359.0, "°");
    ui.label("");
    dial(ui, angle);
    ui.end_row();
}

const FRAME: Color32 = Color32::from_gray(140);

/// The sign for "nothing".
fn crossed(ui: &Ui, center: Pos2, radius: f32) {
    let line = Stroke::new(1.5, ui.visuals().text_color());
    ui.painter().circle_stroke(center, radius, line);
    let arm = Vec2::splat(radius * std::f32::consts::FRAC_1_SQRT_2);
    ui.painter().line_segment([center - arm, center + arm], line);
}

/// Two arrows. Its width does not depend on the font.
pub fn swap_button(ui: &mut Ui, height: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(SWAP, height), Sense::click());
    let visuals = ui.style().interact(&response);
    if response.hovered() {
        ui.painter().rect_filled(rect, 2, visuals.weak_bg_fill);
    }
    let line = Stroke::new(1.5, visuals.text_color());
    let c = rect.center();
    ui.painter().line_segment([c - vec2(6.0, 0.0), c + vec2(6.0, 0.0)], line);
    for side in [-1.0, 1.0] {
        let tip = c + vec2(6.5 * side, 0.0);
        for y in [-3.0, 3.0] {
            ui.painter().line_segment([tip, tip + vec2(-3.0 * side, y)], line);
        }
    }
    response
}

pub const SWAP: f32 = 18.0;

/// An image that others can use as a pattern.
pub fn as_pattern(name: &str, image: &Arc<Image>) -> Arc<Tile> {
    Tile::pattern(name, image.clone())
}
