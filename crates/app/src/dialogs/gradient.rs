//! Makes gradients.

use eframe::egui::{self, Color32, Context, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};
use engine::material::{Gradient, Stop, StopColor};
use engine::raster::over;

use super::{Dialog, Outcome, buttons, dialog};
use crate::app::App;
use crate::platform;
use crate::preferences::accent;
use crate::tools::{combo, number};

const WIDTH: f32 = 340.0;
/// Space for the markers at both ends.
const MARGIN: f32 = 7.0;

/// A marker, or the point between it and the next one.
#[derive(Clone, Copy, PartialEq)]
enum Pick {
    Stop(usize),
    Middle(usize),
}

pub struct GradientDialog {
    side: usize,
    gradient: Gradient,
    color: Pick,
    opacity: Pick,
    /// Remembered for markers that return to a colour of their own.
    custom: [u8; 3],
}

impl GradientDialog {
    pub fn new(side: usize, gradient: Gradient) -> Self {
        let (color, opacity) = (Pick::Stop(0), Pick::Stop(0));
        Self { side, gradient, color, opacity, custom: [255, 0, 0] }
    }

    fn content(&mut self, ui: &mut Ui, app: &mut App) {
        let colors = [app.tools.foreground, app.tools.background];
        let g = &mut self.gradient;
        ui.horizontal(|ui| {
            let label_id = ui.label("Name:").id;
            ui.text_edit_singleline(&mut g.name).labelled_by(label_id);
        });
        let solid = |[r, g, b]: [u8; 3]| Color32::from_rgb(r, g, b);
        let checked = |g: &Gradient, t: f32, odd: bool| {
            let ([r, green, b], a) = (g.color_at(t, colors), g.opacity_at(t));
            let grey = if odd { 255 } else { 204 };
            let [r, g, b, _] =
                over([grey, grey, grey, 255], [r, green, b, 255], (a * 255.0).round() as u8);
            Color32::from_rgb(r, g, b)
        };
        ui.add_space(4.0);
        bar(ui, 30.0, |t, odd| checked(g, t, odd));

        ui.add_space(6.0);
        ui.strong("Colours");
        let whole = g.clone();
        bar(ui, 20.0, |t, _| solid(whole.color_at(t, colors)));
        let color = |c: StopColor| match c {
            StopColor::Foreground => solid(colors[0]),
            StopColor::Background => solid(colors[1]),
            StopColor::Rgb(c) => solid(c),
        };
        let new = |t| StopColor::Rgb(whole.color_at(t, colors));
        markers(ui, "colours", &mut g.colors, &mut self.color, new, color);
        ui.horizontal(|ui| {
            if let Pick::Stop(i) = self.color {
                let value = &mut g.colors[i].value;
                if let StopColor::Rgb(rgb) = value {
                    self.custom = *rgb;
                }
                let all =
                    [StopColor::Rgb(self.custom), StopColor::Foreground, StopColor::Background];
                combo(ui, "source", value, &all, |c| match c {
                    StopColor::Rgb(_) => "Custom",
                    StopColor::Foreground => "Foreground",
                    StopColor::Background => "Background",
                });
                if let StopColor::Rgb(rgb) = value {
                    ui.color_edit_button_srgb(rgb).on_hover_text("Colour of the marker");
                }
            }
            place_ui(ui, &mut g.colors, &mut self.color);
        });

        ui.add_space(6.0);
        ui.strong("Opacity");
        let grey = |v: f32| Color32::from_gray((v * 255.0).round() as u8);
        bar(ui, 20.0, |t, _| grey(whole.opacity_at(t)));
        let new = |t| whole.opacity_at(t);
        markers(ui, "opacities", &mut g.opacities, &mut self.opacity, new, grey);
        ui.horizontal(|ui| {
            if let Pick::Stop(i) = self.opacity {
                let mut percent = (g.opacities[i].value * 100.0).round();
                if number(ui, "Opacity:", &mut percent, 0.0..=100.0, " %").changed() {
                    g.opacities[i].value = percent / 100.0;
                }
            }
            place_ui(ui, &mut g.opacities, &mut self.opacity);
        });
        ui.weak("Click below a bar to add a marker. Drag it away to remove it.");
    }
}

/// The position of the active marker, and a button to remove it.
fn place_ui<T>(ui: &mut Ui, stops: &mut Vec<Stop<T>>, pick: &mut Pick) {
    match *pick {
        Pick::Stop(i) => {
            let low = i.checked_sub(1).map_or(0.0, |i| stops[i].at) * 100.0;
            let high = stops.get(i + 1).map_or(1.0, |s| s.at) * 100.0;
            let mut at = (stops[i].at * 100.0).round();
            if number(ui, "Location:", &mut at, low..=high, " %").changed() {
                stops[i].at = at.round() / 100.0;
            }
            let button = egui::Button::new("Remove");
            if ui.add_enabled(stops.len() > 2, button).clicked() {
                stops.remove(i);
                *pick = Pick::Stop(i.min(stops.len() - 1));
            }
        }
        Pick::Middle(i) => {
            let mut middle = (stops[i].middle * 100.0).round();
            if number(ui, "Midpoint:", &mut middle, 1.0..=99.0, " %").changed() {
                stops[i].middle = middle.round() / 100.0;
            }
        }
    }
}

/// Shows colours from left to right, on two rows of squares.
fn bar(ui: &mut Ui, height: f32, color: impl Fn(f32, bool) -> Color32) {
    let (outer, _) = ui.allocate_exact_size(vec2(WIDTH, height), Sense::hover());
    let rect = outer.shrink2(vec2(MARGIN, 0.0));
    let steps = rect.width() as i32;
    let mut mesh = egui::Mesh::default();
    for i in 0..steps {
        for row in 0..2 {
            let min = pos2(rect.left() + i as f32, rect.top() + row as f32 * height / 2.0);
            let odd = (i / (height as i32 / 2) + row) % 2 == 0;
            let part = Rect::from_min_size(min, vec2(1.0, height / 2.0));
            mesh.add_colored_rect(part, color((i as f32 + 0.5) / steps as f32, odd));
        }
    }
    ui.painter().add(mesh);
}

/// Shows markers below a bar, and lets the user move, add and remove them.
fn markers<T: Copy>(
    ui: &mut Ui,
    name: &str,
    stops: &mut Vec<Stop<T>>,
    pick: &mut Pick,
    new: impl Fn(f32) -> T,
    color: impl Fn(T) -> Color32,
) {
    let (outer, response) = ui.allocate_exact_size(vec2(WIDTH, 16.0), Sense::click_and_drag());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Slider, true, format!("Markers for {name}"))
    });
    let rect = outer.shrink2(vec2(MARGIN, 0.0));
    let x = |t: f32| rect.left() + t * rect.width();
    let middle = |stops: &[Stop<T>], i: usize| {
        stops[i].at + (stops[i + 1].at - stops[i].at) * stops[i].middle
    };
    if response.is_pointer_button_down_on()
        && let Some(p) = response.interact_pointer_pos()
    {
        let t = ((p.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
        if ui.input(|i| i.pointer.any_pressed()) {
            let near = |at: f32| (x(at) - p.x).abs() <= 6.0;
            let stop = (0..stops.len()).rev().find(|i| near(stops[*i].at));
            let between = (0..stops.len() - 1).find(|i| near(middle(stops, *i)));
            *pick = match (stop, between) {
                (Some(i), _) => Pick::Stop(i),
                (_, Some(i)) => Pick::Middle(i),
                _ => {
                    let i = stops.iter().position(|s| s.at > t).unwrap_or(stops.len());
                    stops.insert(i, Stop::new(t, new(t)));
                    Pick::Stop(i)
                }
            };
        } else {
            match *pick {
                Pick::Stop(i) if p.y > outer.bottom() + 20.0 && stops.len() > 2 => {
                    stops.remove(i);
                    *pick = Pick::Stop(i.min(stops.len() - 1));
                    // The next marker stays where it is.
                    ui.ctx().stop_dragging();
                }
                Pick::Stop(i) if response.dragged() => {
                    let low = i.checked_sub(1).map_or(0.0, |i| stops[i].at);
                    let high = stops.get(i + 1).map_or(1.0, |s| s.at);
                    stops[i].at = t.clamp(low, high);
                }
                Pick::Middle(i) if response.dragged() => {
                    let (a, b) = (stops[i].at, stops[i + 1].at);
                    stops[i].middle = ((t - a) / (b - a).max(1e-4)).clamp(0.01, 0.99);
                }
                _ => {}
            }
        }
    }
    let painter = ui.painter();
    let line = |on: bool| {
        let color = if on { accent(ui) } else { ui.visuals().text_color() };
        Stroke::new(if on { 2.0 } else { 1.0 }, color)
    };
    for i in 0..stops.len() - 1 {
        let c = pos2(x(middle(stops, i)), rect.top() + 6.0);
        let corners = [vec2(-3.5, 0.0), vec2(0.0, -3.5), vec2(3.5, 0.0), vec2(0.0, 3.5)];
        let fill = ui.visuals().panel_fill;
        let points: Vec<Pos2> = corners.iter().map(|v| c + *v).collect();
        painter.add(Shape::convex_polygon(points, fill, line(*pick == Pick::Middle(i))));
    }
    for (i, stop) in stops.iter().enumerate() {
        let tip = pos2(x(stop.at), rect.top() + 1.0);
        let corners =
            [vec2(0.0, 0.0), vec2(5.0, 5.0), vec2(5.0, 14.0), vec2(-5.0, 14.0), vec2(-5.0, 5.0)];
        let points: Vec<Pos2> = corners.iter().map(|v| tip + *v).collect();
        let edge = line(*pick == Pick::Stop(i));
        painter.add(Shape::convex_polygon(points, color(stop.value), edge));
    }
}

impl Dialog for GradientDialog {
    fn show(&mut self, ctx: &Context, app: &mut App) -> bool {
        let outcome = dialog(ctx, "Gradient Editor", |ui| {
            self.content(ui, app);
            ui.horizontal(|ui| {
                if ui.button("Save As File…").clicked() && app.saving.is_none() {
                    let name = self.gradient.name.clone();
                    app.saving = Some(platform::save_other(
                        ctx,
                        "Gradients",
                        "jgd",
                        &name,
                        self.gradient.write(),
                    ));
                }
                let made = &mut app.tools.materials.made;
                let own = made.iter().position(|g| g.name == self.gradient.name);
                if let Some(i) = own
                    && ui.button("Delete From List").clicked()
                {
                    made.remove(i);
                }
            });
            buttons(ui, "OK", !self.gradient.name.trim().is_empty())
        });
        match outcome {
            Outcome::Open => return false,
            Outcome::Cancelled => {}
            Outcome::Accepted(()) => {
                app.tools.materials.keep(self.side, self.gradient.clone());
            }
        }
        true
    }
}
