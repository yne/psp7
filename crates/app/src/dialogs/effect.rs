//! Settings of effects, generated from their descriptions, and the effect browser.

use std::sync::Arc;

use eframe::egui::{
    self, Color32, ColorImage, Context, DragValue, Pos2, Rect, Sense, Slider, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Ui, Vec2, pos2, vec2,
};
use engine::effects::{self, CURVES, Control, Effect, Filter, KNOTS, Param, Source, USER_DEFINED};
use engine::geometry::{Resample, resize};
use engine::layer::{Kind, composite};
use engine::{Document, Image, Mask, Rgba};

use super::{Dialog, Outcome, ask, dialog, scroll_area};
use crate::app::App;
use crate::preferences::{accent, shade, shade_blue};
use crate::preview::Preview;

/// What the settings are for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// The active layer.
    Pixels,
    /// A new adjustment layer.
    NewLayer,
    /// The active adjustment layer.
    EditLayer,
}

pub struct EffectDialog {
    /// Number of the window.
    id: u64,
    effect: Effect,
    target: Target,
    image: Arc<Image>,
    mask: Option<Arc<Mask>>,
    paper: Rgba,
    preview: Preview,
    page: usize,
    /// The settings differ from what the preview shows.
    changed: bool,
}

impl EffectDialog {
    pub fn new(id: u64, doc: &mut Document, effect: Effect, target: Target) -> Self {
        let state = doc.state();
        let below = |count: usize| {
            let mut image = Image::new(state.width(), state.height(), [0; 4]);
            composite(&state.layers[..count], &mut image, state.bounds());
            Arc::new(image)
        };
        let image = match target {
            Target::Pixels => doc.image().clone(),
            Target::NewLayer => below(state.active + 1),
            Target::EditLayer => below(state.active),
        };
        let mask = doc.selection().filter(|_| target != Target::EditLayer).cloned();
        let r = mask.as_ref().map_or(image.bounds(), |m| m.bounds());
        let center = [(r.x0 + r.x1) as f32 / 2.0, (r.y0 + r.y1) as f32 / 2.0];
        Self {
            id,
            effect,
            target,
            image,
            mask,
            paper: doc.hole(),
            preview: Preview::new(center),
            page: 0,
            changed: true,
        }
    }

    fn content(&mut self, ui: &mut Ui, defaults: &Effect) {
        let source = Source { image: &self.image, mask: self.mask.as_deref(), paper: self.paper };
        let effect = &self.effect;
        self.preview.show(ui, &self.image, std::mem::take(&mut self.changed), [""; 2], |region| {
            // The selection limits where there is something to compute.
            let mut pixels = self.image.crop(region).pixels().to_vec();
            let part = region.intersect(source.region(effect));
            if !part.is_empty() {
                let width = region.width() as usize;
                let new = effects::render(&source, part, effect);
                for (row, y) in new.chunks_exact(part.width() as usize).zip(part.y0..) {
                    let at = (y - region.y0) as usize * width + (part.x0 - region.x0) as usize;
                    pixels[at..at + row.len()].copy_from_slice(row);
                }
            }
            Some(pixels)
        });
        ui.separator();
        // The settings come after the preview, whose size is fixed, but take
        // effect one frame later.
        let before = self.effect.values.clone();
        let space = (ui.ctx().content_rect().height() - 410.0).clamp(120.0, 310.0);
        scroll_area(space).show(ui, |ui| self.settings(ui));
        if ui.add_enabled(self.effect != *defaults, egui::Button::new("Reset")).clicked() {
            self.effect = defaults.clone();
        }
        if self.effect.values != before {
            self.changed = true;
            ui.ctx().request_repaint();
        }
    }

    fn settings(&mut self, ui: &mut Ui) {
        let filter = self.effect.filter;
        let mut pages: Vec<&str> = Vec::new();
        for p in filter.params {
            if !p.page.is_empty() && !pages.contains(&p.page) {
                pages.push(p.page);
            }
        }
        if pages.len() > 1 {
            ui.horizontal(|ui| {
                for (i, page) in pages.iter().enumerate() {
                    ui.selectable_value(&mut self.page, i, *page);
                }
            });
        }
        let values = &mut self.effect.values;
        if *filter == CURVES {
            let channel = self.page * KNOTS * 2;
            return curve_ui(ui, &mut values[channel..channel + KNOTS * 2], self.page);
        }
        let mut first = 0;
        if *filter == USER_DEFINED {
            first = 49;
            matrix_ui(ui, &mut values[..first]);
        }
        let page = pages.get(self.page).copied().unwrap_or("");
        egui::Grid::new("settings").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            for (param, value) in filter.params.iter().zip(values.iter_mut()).skip(first) {
                if param.page.is_empty() || param.page == page {
                    param_row(ui, param, value);
                    ui.end_row();
                }
            }
        });
    }
}

impl Dialog for EffectDialog {
    fn show(&mut self, ctx: &Context, app: &mut App) -> bool {
        let defaults = Effect::new(self.effect.filter, app.tools.foreground, app.tools.background);
        let outcome = ask(ctx, self.effect.name(), |ui| {
            self.content(ui, &defaults);
            true
        });
        match outcome {
            Outcome::Open => return false,
            Outcome::Cancelled => {}
            Outcome::Accepted(()) => {
                let effect = self.effect.clone();
                app.settings.insert(effect.name(), effect.values.clone());
                match self.target {
                    Target::Pixels => app.apply(ctx, self.id, effect),
                    Target::NewLayer => app.add_adjustment(self.id, effect),
                    Target::EditLayer => {
                        if let Some(w) = app.window(self.id) {
                            w.doc.change_kept("Adjustment Settings", true, |s| {
                                s.layer_mut().kind = Kind::Adjustment(effect);
                            });
                        }
                    }
                }
            }
        }
        true
    }
}

fn param_row(ui: &mut Ui, param: &Param, value: &mut f32) {
    if param.control == Control::Toggle {
        ui.label("");
        let mut on = *value != 0.0;
        ui.checkbox(&mut on, param.name);
        *value = on as i32 as f32;
        return;
    }
    let label_id = ui.label(format!("{}:", param.name)).id;
    match param.control {
        Control::Range { min, max, decimals, log, odd, unit } => {
            if odd {
                let mut half = ((*value - 1.0) / 2.0).round();
                let slider = Slider::new(&mut half, (min - 1.0) / 2.0..=(max - 1.0) / 2.0)
                    .step_by(1.0)
                    .custom_formatter(|v, _| format!("{}", v * 2.0 + 1.0))
                    .custom_parser(|s| s.parse::<f64>().ok().map(|v| ((v - 1.0) / 2.0).round()));
                ui.add(slider).labelled_by(label_id);
                *value = half * 2.0 + 1.0;
            } else {
                let slider = Slider::new(value, min..=max)
                    .logarithmic(log)
                    .fixed_decimals(decimals)
                    .suffix(unit);
                let slider = if decimals == 0 { slider.step_by(1.0) } else { slider };
                ui.add(slider).labelled_by(label_id);
            }
        }
        Control::Angle => {
            ui.horizontal(|ui| {
                dial(ui, value);
                ui.add(DragValue::new(value).range(0.0..=359.0).fixed_decimals(0).suffix("°"))
                    .labelled_by(label_id);
            });
        }
        Control::Choice(all) => {
            let index = (*value as usize).min(all.len() - 1);
            egui::ComboBox::from_id_salt(param.name)
                .selected_text(all[index])
                .show_ui(ui, |ui| {
                    for (i, name) in all.iter().enumerate() {
                        ui.selectable_value(value, i as f32, *name);
                    }
                })
                .response
                .labelled_by(label_id);
        }
        Control::Color => {
            let mut color = effects::unpack(*value);
            if ui.color_edit_button_srgb(&mut color).labelled_by(label_id).changed() {
                *value = effects::pack(color);
            }
        }
        Control::Toggle => {}
    }
}

/// A clock hand for angles.
pub fn dial(ui: &mut Ui, degrees: &mut f32) {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::click_and_drag());
    if response.is_pointer_button_down_on()
        && let Some(p) = response.interact_pointer_pos()
    {
        let d = p - rect.center();
        if d.length() > 2.0 {
            *degrees = d.x.atan2(-d.y).to_degrees().rem_euclid(360.0).round() % 360.0;
        }
    }
    let (sin, cos) = degrees.to_radians().sin_cos();
    let line = Stroke::new(1.0, shade(ui, 90, 150));
    ui.painter().circle(rect.center(), 18.0, shade(ui, 255, 25), line);
    let hand = [rect.center(), rect.center() + vec2(sin, -cos) * 16.0];
    ui.painter().line_segment(hand, Stroke::new(2.0, accent(ui)));
}

fn matrix_ui(ui: &mut Ui, values: &mut [f32]) {
    egui::Grid::new("matrix").spacing([3.0, 3.0]).show(ui, |ui| {
        for row in values.as_chunks_mut::<7>().0 {
            for value in row {
                let cell = DragValue::new(value).range(-99.0..=99.0).fixed_decimals(0).speed(0.1);
                ui.add_sized([36.0, 18.0], cell);
            }
            ui.end_row();
        }
    });
}

/// Points that bend a curve. Input is on the horizontal axis.
fn curve_ui(ui: &mut Ui, points: &mut [f32], channel: usize) {
    const SIDE: f32 = 220.0;
    const RADIUS: f32 = 6.0;
    let size = Vec2::splat(SIDE + 2.0 * RADIUS);
    let (outer, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let rect = outer.shrink(RADIUS);
    let place =
        |x: f32, y: f32| pos2(rect.left() + x / 255.0 * SIDE, rect.bottom() - y / 255.0 * SIDE);
    let grabbed_id = response.id.with("point");
    let mut grabbed: Option<usize> = ui.data(|d| d.get_temp(grabbed_id)).flatten();
    if !response.is_pointer_button_down_on() {
        grabbed = None;
    } else if let Some(p) = response.interact_pointer_pos() {
        if grabbed.is_none() {
            let distance = |i: &usize| (place(points[i * 2], points[i * 2 + 1]) - p).length();
            grabbed = (0..KNOTS).min_by(|a, b| distance(a).total_cmp(&distance(b)));
        }
        if let Some(i) = grabbed {
            // Points cannot pass each other.
            let low = if i == 0 { 0.0 } else { points[i * 2 - 2] + 1.0 };
            let high = if i == KNOTS - 1 { 255.0 } else { points[i * 2 + 2] - 1.0 };
            let x = ((p.x - rect.left()) / SIDE * 255.0).round();
            let y = ((rect.bottom() - p.y) / SIDE * 255.0).round();
            points[i * 2] = x.clamp(low, high);
            points[i * 2 + 1] = y.clamp(0.0, 255.0);
        }
    }
    ui.data_mut(|d| d.insert_temp(grabbed_id, grabbed));

    let painter = ui.painter();
    painter.rect_filled(rect, 0, shade(ui, 255, 25));
    let grey = Stroke::new(1.0, shade(ui, 215, 60));
    for i in 1..4 {
        let at = i as f32 * 255.0 / 4.0;
        painter.line_segment([place(at, 0.0), place(at, 255.0)], grey);
        painter.line_segment([place(0.0, at), place(255.0, at)], grey);
    }
    painter.line_segment([place(0.0, 0.0), place(255.0, 255.0)], grey);
    painter.rect_stroke(rect, 0, Stroke::new(1.0, shade(ui, 90, 150)), StrokeKind::Outside);
    let colors = [
        ui.visuals().strong_text_color(),
        Color32::from_rgb(210, 20, 20),
        Color32::from_rgb(0, 140, 0),
        shade_blue(ui),
    ];
    let color = colors[channel.min(3)];
    let curve = effects::curve(points);
    let line: Vec<Pos2> =
        curve.iter().enumerate().map(|(x, y)| place(x as f32, y.clamp(0.0, 255.0))).collect();
    painter.add(egui::Shape::line(line, Stroke::new(1.5, color)));
    for (i, p) in points.as_chunks::<2>().0.iter().enumerate() {
        let handle = Rect::from_center_size(place(p[0], p[1]), Vec2::splat(7.0));
        let fill = if grabbed == Some(i) { color } else { shade(ui, 255, 25) };
        painter.rect(handle, 0, fill, Stroke::new(1.0, color), StrokeKind::Middle);
    }
    let shown = grabbed.map_or("Drag the points to bend the curve.".to_owned(), |i| {
        format!("Input: {}  Output: {}", points[i * 2], points[i * 2 + 1])
    });
    ui.label(shown);
}

/// Side of the pictures in the browser.
const THUMBNAIL: u32 = 100;

/// Shows what every effect does to the image.
pub struct Browser {
    small: Image,
    filters: Vec<(&'static Filter, Option<TextureHandle>)>,
}

impl Browser {
    pub fn new(doc: &mut Document) -> Self {
        let image = doc.image();
        let scale = THUMBNAIL as f32 / image.width().max(image.height()) as f32;
        let side = |v: u32| ((v as f32 * scale).round() as u32).max(1);
        let (w, h) = (side(image.width()), side(image.height()));
        let small = resize(image, w, h, Resample::Smart);
        let filters = effects::filters(effects::EFFECTS).into_iter().map(|f| (f, None)).collect();
        Self { small, filters }
    }

    fn thumbnail(&self, ctx: &Context, effect: &Effect) -> TextureHandle {
        let source = Source::new(&self.small, None);
        let pixels = effects::render(&source, self.small.bounds(), effect);
        let over_grey = |p: &Rgba| {
            let [r, g, b, _] = engine::raster::over([230, 230, 230, 255], *p, 255);
            Color32::from_rgb(r, g, b)
        };
        let size = [self.small.width() as usize, self.small.height() as usize];
        let image = ColorImage::new(size, pixels.iter().map(over_grey).collect());
        ctx.load_texture("thumbnail", image, TextureOptions::LINEAR)
    }
}

impl Dialog for Browser {
    fn show(&mut self, ctx: &Context, app: &mut App) -> bool {
        // A few at a time, so that the dialog appears at once.
        for _ in 0..3 {
            if let Some(i) = self.filters.iter().position(|(_, t)| t.is_none()) {
                let effect = app.remembered(self.filters[i].0);
                self.filters[i].1 = Some(self.thumbnail(ctx, &effect));
                ctx.request_repaint();
            }
        }
        let outcome = dialog(ctx, "Effect Browser", |ui| {
            let mut chosen = None;
            let cell = Vec2::new(THUMBNAIL as f32 + 26.0, THUMBNAIL as f32 + 24.0);
            scroll_area(450.0).show(ui, |ui| {
                egui::Grid::new("effects").spacing([4.0, 4.0]).show(ui, |ui| {
                    for (i, (filter, texture)) in self.filters.iter().enumerate() {
                        let (rect, response) = ui.allocate_exact_size(cell, Sense::click());
                        response.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::Button, true, filter.name)
                        });
                        if ui.is_rect_visible(rect) {
                            let hover = response.hovered();
                            let fill = if hover { shade(ui, 210, 80) } else { shade(ui, 255, 30) };
                            ui.painter().rect_filled(rect, 0, fill);
                            if let Some(texture) = texture {
                                let middle = pos2(rect.center().x, rect.top() + 54.0);
                                let place =
                                    Rect::from_center_size(middle, texture.resolution_vec2());
                                let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
                                ui.painter().image(texture.id(), place, uv, Color32::WHITE);
                            }
                            ui.painter().text(
                                pos2(rect.center().x, rect.bottom() - 2.0),
                                egui::Align2::CENTER_BOTTOM,
                                filter.name,
                                egui::FontId::proportional(11.0),
                                ui.visuals().strong_text_color(),
                            );
                        }
                        if response.clicked() {
                            chosen = Some(*filter);
                        }
                        if i % 5 == 4 {
                            ui.end_row();
                        }
                    }
                });
            });
            ui.separator();
            match chosen {
                Some(filter) => Outcome::Accepted(filter),
                None if ui.button("Cancel").clicked() => Outcome::Cancelled,
                None => Outcome::Open,
            }
        });
        match outcome {
            Outcome::Open => return false,
            Outcome::Cancelled => {}
            Outcome::Accepted(filter) => app.start_filter(ctx, filter),
        }
        true
    }
}
