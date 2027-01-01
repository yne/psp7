//! The panel on the right: colours, histogram and layers.

use eframe::egui::{
    self, Color32, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};
use engine::histogram::Histogram;
use engine::layer::{Blend, Kind, Layer};
use engine::{Mask, Rgba};

use crate::actions::Action;
use crate::app::App;
use crate::materials::{SWAP, swap_button};
use crate::preferences::{accent, on_accent, scale, shade, shade_blue};

/// Identifies a picture: window, version and selection.
type Key = (u64, u64, Option<*const Mask>);

pub struct HistogramView {
    /// Red, green, blue and grey.
    shown: [bool; 4],
    /// Counting takes a moment, so it is only done for changes.
    counted: Option<(Key, Histogram)>,
}

impl Default for HistogramView {
    fn default() -> Self {
        Self { shown: [true; 4], counted: None }
    }
}

fn colors(ui: &Ui) -> [Color32; 4] {
    let (red, green) = if ui.visuals().dark_mode {
        (Color32::from_rgb(255, 80, 80), Color32::from_rgb(40, 200, 40))
    } else {
        (Color32::from_rgb(220, 0, 0), Color32::from_rgb(0, 150, 0))
    };
    [red, green, shade_blue(ui), shade(ui, 60, 190)]
}

impl HistogramView {
    fn show(&mut self, ui: &mut Ui) {
        let colors = colors(ui);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.spacing_mut().icon_spacing = 3.0;
            let names = ["Red", "Green", "Blue", "Luminance"];
            for ((shown, name), color) in self.shown.iter_mut().zip(names).zip(colors) {
                let text = egui::RichText::new(&name[..1]).color(color).strong();
                ui.checkbox(shown, text).on_hover_text(name);
            }
        });
        let size = vec2(ui.available_width(), 90.0);
        let (outer, response) = ui.allocate_exact_size(size, Sense::hover());
        let rect = outer.shrink(1.0);
        let painter = ui.painter_at(outer);
        let grey = Stroke::new(1.0, shade(ui, 150, 90));
        painter.rect_filled(outer, 0, shade(ui, 255, 25));
        painter.rect_stroke(outer, 0, grey, StrokeKind::Inside);
        let Some((_, histogram)) = &self.counted else {
            return;
        };
        let shown = || (0..4).filter(|c| self.shown[*c]);
        // Few colours make huge spikes, which must not flatten the rest.
        let mut all: Vec<u32> = shown().flat_map(|c| histogram.counts[c]).collect();
        all.sort_unstable();
        let top = all.last().copied().unwrap_or(0);
        let usual = all.get(all.len() * 98 / 100).copied().unwrap_or(0);
        let limit = if usual > 0 { top.min(usual * 3 / 2) } else { top }.max(1) as f32;
        let x = |value: usize| rect.left() + (value as f32 + 0.5) / 256.0 * rect.width();
        for c in shown() {
            let point = |(value, count): (usize, &u32)| {
                let height = (*count as f32 / limit).min(1.0) * (rect.height() - 2.0);
                pos2(x(value), rect.bottom() - height)
            };
            let line: Vec<Pos2> = histogram.counts[c].iter().enumerate().map(point).collect();
            painter.add(Shape::line(line, Stroke::new(1.0, colors[c])));
        }
        if let Some(p) = response.hover_pos() {
            let value = ((p.x - rect.left()) / rect.width() * 256.0).clamp(0.0, 255.0) as usize;
            painter.vline(x(value), rect.y_range(), grey);
            response.on_hover_ui_at_pointer(|ui| {
                ui.label(format!("Value: {value}"));
                for c in shown() {
                    let count = histogram.counts[c][value];
                    let percent = count as f32 * 100.0 / histogram.pixels.max(1) as f32;
                    let name = ["Red", "Green", "Blue", "Luminance"][c];
                    ui.label(format!("{name}: {count} ({percent:.2} %)"));
                }
            });
        }
    }
}

/// The colour under the pointer. There is always space for it, so that nothing
/// moves when it appears.
fn readout(ui: &mut Ui, color: Option<Rgba>) {
    let size = vec2(ui.available_width(), 16.0 * scale(ui));
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let Some([r, g, b, a]) = color else {
        return;
    };
    response.widget_info(|| {
        let text = format!("Colour here: {r}, {g}, {b}, {a}");
        egui::WidgetInfo::labeled(egui::Role::Label, true, text)
    });
    let painter = ui.painter();
    let swatch = Rect::from_min_size(rect.min, vec2(size.y, size.y)).shrink(1.0);
    if a > 0 {
        painter.rect_filled(swatch, 0, Color32::from_rgb(r, g, b));
    }
    painter.rect_stroke(swatch, 0, Stroke::new(1.0, shade(ui, 90, 170)), StrokeKind::Inside);
    // Each value has its place, so that they do not jump around.
    let left = swatch.right() + 4.0;
    let step = (rect.right() - left) / 4.0;
    let mut font = egui::FontId::proportional(11.0 * scale(ui));
    let widest = painter.layout_no_wrap("G255".into(), font.clone(), Color32::WHITE).size().x;
    font.size *= ((step - 3.0) / widest).min(1.0);
    for (i, (name, value)) in ["R", "G", "B", "A"].into_iter().zip([r, g, b, a]).enumerate() {
        let place = pos2(left + i as f32 * step, rect.center().y);
        let text = format!("{name}{value}");
        let color = ui.visuals().strong_text_color();
        painter.text(place, egui::Align2::LEFT_CENTER, text, font.clone(), color);
    }
}

fn section(ui: &mut Ui, title: &str) {
    ui.add_space(2.0);
    ui.separator();
    ui.strong(title);
}

impl App {
    pub(crate) fn right_panel(&mut self, ui: &mut Ui) {
        self.finish_adjusting(ui.ctx(), false);
        // Low windows would cut off the layers.
        let height = 440.0 * scale(ui);
        if ui.available_height() >= height {
            return self.sections(ui);
        }
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.set_height(height);
            self.sections(ui);
        });
    }

    fn sections(&mut self, ui: &mut Ui) {
        self.colors(ui);
        if self.active_window().is_none() {
            return;
        }
        section(ui, "Histogram");
        self.count(ui);
        self.histogram.show(ui);
        section(ui, "Layers");
        self.layers(ui);
        if let Some(action) = self.chosen.take() {
            self.run(ui.ctx(), action);
        }
    }

    /// The boxes for colours, styles and textures below each other.
    fn colors(&mut self, ui: &mut Ui) {
        let scale = scale(ui);
        ui.spacing_mut().item_spacing.y = 4.0;
        let width = ((ui.available_width() - SWAP - 8.0) / 2.0).floor();
        let tools = &mut self.tools;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let size = vec2(width, 30.0 * scale);
            let color = |ui: &mut Ui, color: &mut [u8; 3], hint: &str| {
                ui.scope(|ui| {
                    ui.spacing_mut().interact_size = size;
                    ui.color_edit_button_srgb(color).on_hover_text(hint);
                });
            };
            color(ui, &mut tools.foreground, "Foreground colour");
            if swap_button(ui, size.y).on_hover_text("Swap colours").clicked() {
                std::mem::swap(&mut tools.foreground, &mut tools.background);
            }
            color(ui, &mut tools.background, "Background colour");
        });
        readout(ui, tools.hovered_color);
        let colors = tools.colors();
        tools.materials.boxes_ui(ui, colors, width, 24.0 * scale);
    }

    /// Updates the histogram when the image has changed.
    fn count(&mut self, ui: &Ui) {
        let old = self.histogram.counted.as_ref().map(|(key, _)| *key);
        let Some(w) = self.active_window() else {
            return;
        };
        let mask = w.doc.selection().cloned();
        let key: Key = (w.id, w.doc.version(), mask.as_ref().map(|m| &**m as _));
        // Not in the middle of a stroke, which has to be fast.
        if old == Some(key) || w.view.is_busy() || ui.input(|i| i.pointer.any_down()) {
            return;
        }
        let histogram = Histogram::of(w.doc.merged(), mask.as_deref());
        self.histogram.counted = Some((key, histogram));
    }

    /// Records a layer setting that was changed by dragging it. That is done when
    /// the button is up, or by `force`.
    pub(crate) fn finish_adjusting(&mut self, ctx: &egui::Context, force: bool) {
        if !force && ctx.input(|i| i.pointer.any_down()) {
            return;
        }
        if let Some((id, before)) = self.adjusting.take()
            && let Some(w) = self.window(id)
        {
            w.doc.commit("Layer Opacity", before, true);
        }
    }

    fn layers(&mut self, ui: &mut Ui) {
        let locked = self.dialog.is_some();
        let id = self.active.unwrap_or(0);
        let adjusting = self.adjusting.is_some();
        let Some(doc) = self.active_document() else {
            return;
        };
        let mut before = None;
        let old = doc.layer().clone();
        let (mut blend, mut opacity) = (old.blend, old.opacity);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            // Both fit, however wide the font is.
            ui.spacing_mut().button_padding.x *= 0.5;
            let font = egui::TextStyle::Button.resolve(ui.style());
            let text = ui.painter().layout_no_wrap("100%".into(), font, Color32::WHITE).size().x;
            let width = (text + 2.0 * ui.spacing().button_padding.x).ceil() + 1.0;
            let size = vec2(width, ui.spacing().interact_size.y);
            let width = ui.available_width() - size.x - 4.0;
            ui.scope(|ui| {
                // Long names are shortened to this, and not to the whole row.
                ui.set_max_width(width);
                egui::ComboBox::from_id_salt("blend")
                    .selected_text(blend.name())
                    .width(width)
                    .truncate()
                    .show_ui(ui, |ui| {
                        for b in Blend::ALL {
                            ui.selectable_value(&mut blend, b, b.name());
                        }
                    })
                    .response
                    .on_hover_text("Blend mode of the active layer");
            });
            let value = egui::DragValue::new(&mut opacity)
                .range(0..=100)
                .suffix("%")
                .update_while_editing(false);
            ui.add_sized(size, value).on_hover_text("Opacity of the active layer");
        });
        if blend != old.blend {
            doc.change_kept("Blend Mode", true, |s| s.layer_mut().blend = blend);
        } else if opacity != old.opacity {
            if !adjusting {
                before = Some(doc.state().clone());
            }
            doc.preview(|s| s.layer_mut().opacity = opacity);
        }

        let state = doc.state().clone();
        let mut chosen = None;
        let mut change: Option<(usize, Layer, &'static str)> = None;
        let mut moved = None;
        let height = (ui.available_height() - 34.0).max(60.0);
        egui::Frame::new().fill(shade(ui, 255, 25)).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).max_height(height).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (i, layer) in state.layers.iter().enumerate().rev() {
                    let row = layer_row(ui, i, layer, i == state.active);
                    if row.eye.clicked() {
                        let new = Layer { visible: !layer.visible, ..layer.clone() };
                        change = Some((i, new, "Layer Visibility"));
                    } else if row.lock.as_ref().is_some_and(|r| r.clicked()) {
                        let new = Layer { locked: !layer.locked, ..layer.clone() };
                        change = Some((i, new, "Protect Transparency"));
                    } else if row.all.double_clicked() {
                        chosen = Some(Action::LayerProperties);
                    } else if row.all.clicked() || row.all.drag_started() {
                        chosen = Some(Action::ActivateLayer(i));
                    }
                    row.all.dnd_set_drag_payload(i);
                    let above = ui
                        .input(|i| i.pointer.latest_pos())
                        .is_some_and(|p| p.y < row.all.rect.center().y);
                    let place = |from: usize| match (above, from > i) {
                        (true, true) => i + 1,
                        (false, false) => i.saturating_sub(1),
                        _ => i,
                    };
                    if let Some(from) = row.all.dnd_hover_payload::<usize>()
                        && state.can_move(*from, place(*from))
                    {
                        let r = row.all.rect;
                        let y = if above { r.top() } else { r.bottom() };
                        ui.painter().hline(
                            r.x_range(),
                            y,
                            Stroke::new(2.0, ui.visuals().strong_text_color()),
                        );
                    }
                    if let Some(from) = row.all.dnd_release_payload::<usize>() {
                        moved = Some((*from, place(*from)));
                    }
                }
            });
        });
        if let Some((i, layer, label)) = change
            && !locked
        {
            doc.change_kept(label, true, |s| s.layers[i] = layer);
        }
        if let Some((from, to)) = moved
            && from != to
            && doc.state().can_move(from, to)
        {
            doc.change_kept("Move Layer", true, |s| s.move_layer(from, to));
        }
        if let Some(before) = before {
            self.adjusting = Some((id, before));
        }
        if let Some(action) = chosen {
            self.chosen = Some(action);
        }

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let size = vec2((ui.available_width() - 8.0) / 5.0, 22.0 * scale(ui));
            use engine::arrange::Move;
            for (label, action, hint) in [
                ("New", Action::NewRasterLayer, "New raster layer"),
                ("Copy", Action::DuplicateLayer, "Duplicate the active layer"),
                ("Delete", Action::DeleteLayer, "Delete the active layer"),
                ("Up", Action::Arrange(Move::Up), "Move the active layer up"),
                ("Down", Action::Arrange(Move::Down), "Move the active layer down"),
            ] {
                let enabled = self.can(action);
                let button = ui.add_enabled(enabled, egui::Button::new("").min_size(size));
                button
                    .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
                let color = ui.style().interact(&button).text_color();
                let color = if enabled { color } else { ui.visuals().weak_text_color() };
                icon(ui.painter(), label, button.rect.center(), color);
                if button.on_hover_text(hint).clicked() {
                    self.chosen = Some(action);
                }
            }
        });
    }
}

/// Draws the picture of a layer button.
fn icon(painter: &egui::Painter, name: &str, c: Pos2, color: Color32) {
    let line = Stroke::new(1.4, color);
    let lines = |points: &[[f32; 2]]| {
        let points = points.iter().map(|p| c + Vec2::from(*p)).collect();
        painter.add(Shape::line(points, line));
    };
    let square = |x: f32, y: f32| {
        let rect = Rect::from_center_size(c + vec2(x, y), vec2(8.0, 9.0));
        painter.rect_stroke(rect, 0, line, StrokeKind::Middle);
    };
    match name {
        "New" => {
            lines(&[[-5.5, 0.0], [5.5, 0.0]]);
            lines(&[[0.0, -5.5], [0.0, 5.5]]);
        }
        "Copy" => {
            square(-2.0, -1.5);
            lines(&[[4.5, -3.0], [6.0, -3.0], [6.0, 6.0], [-1.5, 6.0], [-1.5, 4.5]]);
        }
        // A bin.
        "Delete" => {
            lines(&[[-6.0, -4.0], [6.0, -4.0]]);
            lines(&[[-2.0, -4.0], [-2.0, -6.0], [2.0, -6.0], [2.0, -4.0]]);
            lines(&[[-4.5, -4.0], [-3.5, 6.0], [3.5, 6.0], [4.5, -4.0]]);
        }
        "Up" => {
            lines(&[[0.0, 5.5], [0.0, -5.0]]);
            lines(&[[-4.0, -1.0], [0.0, -5.0], [4.0, -1.0]]);
        }
        _ => {
            lines(&[[0.0, -5.5], [0.0, 5.0]]);
            lines(&[[-4.0, 1.0], [0.0, 5.0], [4.0, 1.0]]);
        }
    }
}

struct Row {
    all: Response,
    eye: Response,
    lock: Option<Response>,
}

fn layer_row(ui: &mut Ui, index: usize, layer: &Layer, active: bool) -> Row {
    let size = vec2(ui.available_width(), 22.0 * scale(ui));
    let (_, rect) = ui.allocate_space(size);
    let id = ui.scope_id().with(("layer", index));
    let all = ui.interact(rect, id, Sense::click_and_drag());
    all.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, &layer.name));
    let place = |x: f32| Rect::from_center_size(pos2(x, rect.center().y), Vec2::splat(18.0));
    let icon = |rect: Rect, name: &str, on: bool| {
        let response = ui.interact(rect, id.with(name), Sense::click());
        response.widget_info(|| {
            let label = format!("{name} {}", layer.name);
            egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, label)
        });
        response
    };
    let painter = ui.painter_at(rect);
    let text = if active {
        painter.rect_filled(rect, 0, accent(ui));
        on_accent(ui)
    } else {
        if all.hovered() {
            painter.rect_filled(rect, 0, shade(ui, 232, 50));
        }
        ui.visuals().strong_text_color()
    };
    let line = Stroke::new(1.2, text);

    let eye = icon(place(rect.left() + 11.0), "Show", layer.visible);
    let c = eye.rect.center();
    let shape = |sign: f32| -> Vec<Pos2> {
        let bend = |i: i32| {
            let t = i as f32 / 8.0;
            c + vec2((t - 0.5) * 14.0, sign * (t * std::f32::consts::PI).sin() * 4.5)
        };
        (0..=8).map(bend).collect()
    };
    if layer.visible {
        painter.add(Shape::line(shape(1.0), line));
        painter.add(Shape::line(shape(-1.0), line));
        painter.circle_filled(c, 2.2, text);
    } else {
        painter.add(Shape::line(shape(1.0), Stroke::new(1.2, text.gamma_multiply(0.5))));
    }
    let eye = eye.on_hover_text("Show or hide this layer");

    let mut right = rect.right() - 2.0;
    let lock = matches!(layer.kind, Kind::Raster).then(|| {
        let lock = icon(place(right - 9.0), "Protect transparency of", layer.locked);
        right -= 18.0;
        let c = lock.rect.center();
        let color = if layer.locked { text } else { text.gamma_multiply(0.3) };
        painter.rect_filled(Rect::from_min_size(c + vec2(-4.0, -0.5), vec2(8.0, 5.5)), 0, color);
        painter.circle_stroke(c + vec2(0.0, -1.5), 2.8, Stroke::new(1.3, color));
        lock.on_hover_text("Protect transparency")
    });
    let mut note = String::new();
    match layer.kind {
        Kind::Adjustment(_) => note += "adjust",
        Kind::Vector => note += "vector",
        Kind::Floating { .. } => note += "float",
        Kind::Background | Kind::Raster => {}
    }
    if layer.group > 0 {
        note = format!("{note} G{}", layer.group);
    }
    let note = painter.text(
        pos2(right, rect.center().y),
        egui::Align2::RIGHT_CENTER,
        note.trim(),
        egui::FontId::proportional(10.0),
        text.gamma_multiply(0.7),
    );
    let place = Rect::from_min_max(pos2(rect.left() + 24.0, rect.top()), note.left_bottom());
    let font = egui::TextStyle::Body.resolve(ui.style());
    painter.with_clip_rect(place.with_max_y(rect.bottom()).intersect(rect)).text(
        pos2(rect.left() + 24.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        &layer.name,
        font,
        text,
    );
    Row { all, eye, lock }
}
