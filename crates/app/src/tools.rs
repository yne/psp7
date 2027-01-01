//! The active tool and its options.

use eframe::egui::{self, Color32, Key, Pos2, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};
use engine::Document;
use engine::fill::{MAX_TOLERANCE, MatchMode};
use engine::material::Ink;
use engine::paint::{Brush, MAX_SIZE, Tip};
use engine::selection::Shape;

use crate::materials::Materials;
use crate::preferences::scale;
use crate::text::TextOptions;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Deformation,
    Crop,
    Selection,
    Freehand,
    MagicWand,
    Dropper,
    PaintBrush,
    CloneBrush,
    ColorReplacer,
    Eraser,
    Airbrush,
    FloodFill,
    Text,
}

impl Tool {
    /// In the order of the original.
    pub const ALL: [Tool; 13] = [
        Tool::Deformation,
        Tool::Crop,
        Tool::Selection,
        Tool::Freehand,
        Tool::MagicWand,
        Tool::Dropper,
        Tool::PaintBrush,
        Tool::CloneBrush,
        Tool::ColorReplacer,
        Tool::Eraser,
        Tool::Airbrush,
        Tool::FloodFill,
        Tool::Text,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Tool::Deformation => "Deformation",
            Tool::Crop => "Crop",
            Tool::Selection => "Selection",
            Tool::Freehand => "Freehand",
            Tool::MagicWand => "Magic Wand",
            Tool::Dropper => "Dropper",
            Tool::PaintBrush => "Paint Brush",
            Tool::CloneBrush => "Clone Brush",
            Tool::ColorReplacer => "Color Replacer",
            Tool::Eraser => "Eraser",
            Tool::Airbrush => "Airbrush",
            Tool::FloodFill => "Flood Fill",
            Tool::Text => "Text",
        }
    }

    /// Selects it. Those are the keys of the original.
    pub fn key(self) -> Key {
        match self {
            Tool::Deformation => Key::D,
            Tool::Crop => Key::R,
            Tool::Selection => Key::S,
            Tool::Freehand => Key::A,
            Tool::MagicWand => Key::M,
            Tool::Dropper => Key::Y,
            Tool::PaintBrush => Key::B,
            Tool::CloneBrush => Key::N,
            Tool::ColorReplacer => Key::Comma,
            Tool::Eraser => Key::E,
            Tool::Airbrush => Key::U,
            Tool::FloodFill => Key::F,
            Tool::Text => Key::X,
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Tool::Deformation => {
                "Drag the handles to scale, the inner one to rotate, or the inside to move. \
                 Shift+edge skews, Ctrl+corner adds perspective, Ctrl+Shift+corner distorts. \
                 Double-click applies."
            }
            Tool::Crop => {
                "Drag to choose the part to keep, then double-click it to crop the image."
            }
            Tool::Selection => {
                "Drag to select, or inside the selection to move it. Shift adds, Ctrl subtracts. \
                 Click or right-click to select none."
            }
            Tool::Freehand => {
                "Draw an outline, or click its points and double-click the last one. \
                 Shift adds, Ctrl subtracts."
            }
            Tool::MagicWand => {
                "Click to select similar pixels. Shift adds, Ctrl subtracts. \
                 Drag inside the selection to move it."
            }
            Tool::Dropper => {
                "Click to pick the foreground colour, or the background colour with the right button."
            }
            Tool::CloneBrush => {
                "Right-click or Shift+click to set the source, then drag to copy from there. \
                 Ctrl+click picks a colour."
            }
            Tool::ColorReplacer => {
                "Drag to replace the background colour with the foreground colour, or the \
                 reverse with the right button. Double-click replaces it everywhere."
            }
            Tool::PaintBrush => {
                "Drag to paint, with the right button for the background colour. \
                 Shift+click draws a straight line, Ctrl+click picks a colour."
            }
            Tool::Eraser => {
                "Drag to erase, or to bring erased pixels back with the right button. \
                 Shift+click erases a straight line."
            }
            Tool::Airbrush => {
                "Hold the button to spray, with the right button for the background colour. \
                 Ctrl+click picks a colour."
            }
            Tool::FloodFill => {
                "Click to fill, with the right button for the background colour. \
                 Ctrl+click picks a colour."
            }
            Tool::Text => {
                "Click where the text should start, and type it. Drag the text to move it."
            }
        }
    }

    /// Whether it changes the pixels of the layer, for which Ctrl picks a colour.
    pub fn paints(self) -> bool {
        matches!(
            self,
            Tool::PaintBrush
                | Tool::CloneBrush
                | Tool::ColorReplacer
                | Tool::Eraser
                | Tool::Airbrush
                | Tool::FloodFill
        )
    }
    /// Whether it can move what is selected.
    pub fn selects(self) -> bool {
        matches!(self, Tool::Selection | Tool::Freehand | Tool::MagicWand)
    }
}

/// How the Freehand tool draws an outline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lasso {
    Freehand,
    PointToPoint,
    SmartEdge,
}

impl Lasso {
    pub const ALL: [Lasso; 3] = [Lasso::Freehand, Lasso::PointToPoint, Lasso::SmartEdge];

    fn name(self) -> &'static str {
        match self {
            Lasso::Freehand => "Freehand",
            Lasso::PointToPoint => "Point to Point",
            Lasso::SmartEdge => "Smart Edge",
        }
    }
}

/// Images are identified by the number of their view.
pub struct CloneState {
    /// Whether the source keeps its distance to the brush between strokes,
    /// instead of returning to the point that was set.
    pub aligned: bool,
    pub source: Option<(u64, [i32; 2])>,
    /// From the brush to the source, for the image being painted.
    pub offset: Option<(u64, [i32; 2])>,
}

/// What to do with a crop rectangle or deformation.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Apply,
    Cancel,
}

pub struct ToolState {
    pub tool: Tool,
    pub brush: Brush,
    pub clone_brush: Brush,
    pub clone: CloneState,
    pub replacer_brush: Brush,
    pub replacer_tolerance: u32,
    pub eraser: Brush,
    pub airbrush: Brush,
    /// Sprays per second.
    pub airbrush_rate: u32,
    pub shape: Shape,
    pub feather: f32,
    pub antialias: bool,
    pub lasso: Lasso,
    pub wand_mode: MatchMode,
    pub wand_tolerance: u32,
    pub match_mode: MatchMode,
    pub tolerance: u32,
    pub fill_opacity: u32,
    pub text: TextOptions,
    /// Whether fill and wand look at all layers instead of the active one.
    pub sample_merged: bool,
    /// Left, top, right and bottom in the image with that number.
    pub crop: Option<(u64, [i32; 4])>,
    /// Whether there is something for `command`.
    pub pending: bool,
    pub command: Option<Command>,
    pub foreground: [u8; 3],
    pub background: [u8; 3],
    /// Styles and textures for both colours.
    pub materials: Materials,
    /// The colour under the pointer, if any.
    pub hovered_color: Option<[u8; 4]>,
    /// Something to tell the user.
    pub notice: Option<String>,
    /// Whether the list of tools is shown.
    picking: bool,
}

impl Default for ToolState {
    fn default() -> Self {
        Self {
            tool: Tool::PaintBrush,
            brush: Brush::default(),
            clone_brush: Brush { size: 30, hardness: 50, ..Brush::default() },
            clone: CloneState { aligned: true, source: None, offset: None },
            replacer_brush: Brush { size: 30, ..Brush::default() },
            replacer_tolerance: 20,
            eraser: Brush { size: 30, ..Brush::default() },
            airbrush: Brush {
                size: 50,
                hardness: 0,
                opacity: 15,
                build_up: true,
                ..Brush::default()
            },
            airbrush_rate: 20,
            shape: Shape::Rectangle,
            feather: 0.0,
            antialias: true,
            lasso: Lasso::Freehand,
            wand_mode: MatchMode::RgbValue,
            wand_tolerance: 20,
            match_mode: MatchMode::RgbValue,
            tolerance: 20,
            fill_opacity: 100,
            text: TextOptions::default(),
            sample_merged: false,
            crop: None,
            pending: false,
            command: None,
            foreground: [0, 0, 0],
            background: [255, 255, 255],
            materials: Materials::default(),
            hovered_color: None,
            notice: None,
            picking: false,
        }
    }
}

pub fn combo<T: Copy + PartialEq>(
    ui: &mut Ui,
    id: &str,
    value: &mut T,
    all: &[T],
    name: impl Fn(T) -> &'static str,
) -> egui::Response {
    egui::ComboBox::from_id_salt(id)
        .selected_text(name(*value))
        .show_ui(ui, |ui| {
            for &v in all {
                ui.selectable_value(value, v, name(v));
            }
        })
        .response
}

/// A labelled value that changes by dragging it, or by typing after a click.
pub fn number<N: egui::emath::Numeric>(
    ui: &mut Ui,
    label: &str,
    value: &mut N,
    range: std::ops::RangeInclusive<N>,
    unit: &str,
) -> egui::Response {
    let label_id = ui.label(label).id;
    ui.add(egui::DragValue::new(value).range(range).suffix(unit)).labelled_by(label_id)
}

fn percent(ui: &mut Ui, label: &str, value: &mut u32, min: u32) {
    number(ui, label, value, min..=100, " %");
}

fn brush_ui(ui: &mut Ui, b: &mut Brush) {
    let label_id = ui.label("Shape:").id;
    combo(ui, "tip", &mut b.tip, &Tip::ALL, Tip::name).labelled_by(label_id);
    let label_id = ui.label("Size:").id;
    ui.add(egui::Slider::new(&mut b.size, 1..=MAX_SIZE).logarithmic(true)).labelled_by(label_id);
    percent(ui, "Hardness:", &mut b.hardness, 0);
    percent(ui, "Opacity:", &mut b.opacity, 1);
    percent(ui, "Step:", &mut b.step, 1);
    percent(ui, "Density:", &mut b.density, 1);
}

fn match_ui(ui: &mut Ui, mode: &mut MatchMode, tolerance: &mut u32) {
    let label_id = ui.label("Match mode:").id;
    combo(ui, "match", mode, &MatchMode::ALL, MatchMode::name).labelled_by(label_id);
    ui.add_enabled_ui(*mode != MatchMode::None, |ui| {
        number(ui, "Tolerance:", tolerance, 0..=MAX_TOLERANCE, "");
    });
}

impl ToolState {
    /// The brush of the active tool, if it uses one.
    pub fn active_brush(&self) -> Option<&Brush> {
        match self.tool {
            Tool::PaintBrush => Some(&self.brush),
            Tool::CloneBrush => Some(&self.clone_brush),
            Tool::ColorReplacer => Some(&self.replacer_brush),
            Tool::Eraser => Some(&self.eraser),
            Tool::Airbrush => Some(&self.airbrush),
            _ => None,
        }
    }

    pub fn colors(&self) -> [[u8; 3]; 2] {
        [self.foreground, self.background]
    }

    /// The paint of the foreground (0) or background (1) for an image. Gradients
    /// span the selection, or everything if there is none.
    pub fn ink(&mut self, side: usize, doc: &Document) -> Option<Ink> {
        let area = doc.selection().map_or(doc.image().bounds(), |s| s.bounds());
        let ink = self.materials.ink(side, self.colors(), area);
        if ink.is_none() {
            let name = ["foreground", "background"][side];
            self.notice = Some(format!(
                "The {name} style is None, so there is nothing to paint with. Choose another \
                 one with the boxes below the colours."
            ));
        }
        ink
    }

    /// The active tool. Pointing at it shows all of them.
    fn picker_ui(&mut self, ui: &mut Ui) {
        let scale = scale(ui);
        let side = 18.0 * scale;
        let font = egui::TextStyle::Button.resolve(ui.style());
        let color = ui.visuals().strong_text_color();
        let name = ui.painter().layout_no_wrap(self.tool.name().to_owned(), font, color);
        let size = vec2(side + name.size().x + 24.0, 24.0 * scale);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::Button,
                true,
                format!("Tool: {}", self.tool.name()),
            )
        });
        if self.picking {
            ui.painter().rect_filled(rect, 2, ui.visuals().widgets.hovered.weak_bg_fill);
        }
        let icon_rect = Rect::from_min_size(rect.min + Vec2::splat(3.0 * scale), Vec2::splat(side));
        icon(ui.painter(), self.tool, icon_rect, color);
        let place = pos2(icon_rect.right() + 5.0, rect.center().y - name.size().y / 2.0);
        ui.painter().galley(place, name, color);
        let tip = pos2(rect.right() - 7.0, rect.center().y + 2.0);
        let arrow = vec![tip - vec2(4.0, 4.0), tip + vec2(4.0, -4.0), tip];
        ui.painter().add(egui::Shape::convex_polygon(arrow, color, Stroke::NONE));

        // Touch screens have no pointer to hover with.
        self.picking |= response.hovered() || response.clicked();
        if self.picking {
            let list = egui::Area::new(egui::Id::unique("tools"))
                .order(egui::Order::Foreground)
                .fixed_pos(rect.left_bottom())
                .show(ui.ctx(), |ui| {
                    egui::Frame::popup(ui.style()).inner_margin(2).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        Tool::ALL.into_iter().filter(|t| self.tool_ui(ui, *t)).last()
                    })
                });
            let chosen = list.inner.inner;
            self.tool = chosen.unwrap_or(self.tool);
            // Tolerates a small detour on the way from one to the other.
            let near =
                |p| rect.expand(3.0).contains(p) || list.response.rect.expand(6.0).contains(p);
            let there = ui.input(|i| i.pointer.latest_pos().is_some_and(near));
            let escape = ui.input(|i| i.key_pressed(Key::Escape));
            self.picking = there && chosen.is_none() && !escape;
        }
    }

    /// An entry of the list of tools. Returns whether it was chosen.
    fn tool_ui(&self, ui: &mut Ui, tool: Tool) -> bool {
        let scale = scale(ui);
        let (rect, response) = ui.allocate_exact_size(vec2(190.0, 26.0) * scale, Sense::click());
        let selected = self.tool == tool;
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Button, true, selected, tool.name())
        });
        let visuals = ui.style().interact_selectable(&response, selected);
        if selected || response.hovered() {
            ui.painter().rect_filled(rect, 0, visuals.bg_fill);
        }
        let color = visuals.text_color();
        let icon_rect = Rect::from_center_size(
            rect.left_center() + vec2(16.0, 0.0) * scale,
            Vec2::splat(18.0 * scale),
        );
        icon(ui.painter(), tool, icon_rect, color);
        let font = egui::TextStyle::Button.resolve(ui.style());
        let left = rect.left_center() + vec2(34.0, 0.0) * scale;
        ui.painter().text(left, egui::Align2::LEFT_CENTER, tool.name(), font.clone(), color);
        let right = rect.right_center() - vec2(8.0, 0.0);
        let faint = color.gamma_multiply(0.6);
        ui.painter().text(right, egui::Align2::RIGHT_CENTER, tool.key().name(), font, faint);
        let clicked = response.clicked();
        // Beside the list, which it would hide otherwise.
        let mut tip = egui::Tooltip::for_enabled(&response);
        tip.popup = tip.popup.align(egui::RectAlign::RIGHT_START);
        tip.show(|ui| {
            ui.strong(format!("{} ({})", tool.name(), tool.key().name()));
            ui.label(tool.hint());
        });
        clicked
    }

    /// `active` is the number of the shown image.
    pub fn options_ui(&mut self, ui: &mut Ui, active: Option<u64>) {
        // Compact enough to fit in one row, so that changing tools does not move
        // the image.
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.spacing_mut().slider_width = 70.0 * scale(ui);
        ui.spacing_mut().combo_width = 80.0 * scale(ui);
        self.picker_ui(ui);
        ui.separator();
        match self.tool {
            Tool::Dropper => {
                ui.weak("No options");
            }
            Tool::PaintBrush => {
                brush_ui(ui, &mut self.brush);
                ui.checkbox(&mut self.brush.build_up, "Build up");
            }
            Tool::Eraser => {
                brush_ui(ui, &mut self.eraser);
                ui.checkbox(&mut self.eraser.build_up, "Build up");
            }
            Tool::Airbrush => {
                brush_ui(ui, &mut self.airbrush);
                number(ui, "Rate:", &mut self.airbrush_rate, 0..=50, "");
            }
            Tool::CloneBrush => {
                brush_ui(ui, &mut self.clone_brush);
                ui.checkbox(&mut self.clone_brush.build_up, "Build up");
                let label_id = ui.label("Mode:").id;
                let name = |aligned| if aligned { "Aligned" } else { "Non-aligned" };
                combo(ui, "clone", &mut self.clone.aligned, &[true, false], name)
                    .labelled_by(label_id);
            }
            Tool::ColorReplacer => {
                brush_ui(ui, &mut self.replacer_brush);
                number(ui, "Tolerance:", &mut self.replacer_tolerance, 0..=MAX_TOLERANCE, "");
            }
            Tool::Selection => {
                let label_id = ui.label("Selection type:").id;
                combo(ui, "shape", &mut self.shape, &Shape::ALL, Shape::name).labelled_by(label_id);
                self.edge_ui(ui);
            }
            Tool::Freehand => {
                let label_id = ui.label("Selection type:").id;
                combo(ui, "lasso", &mut self.lasso, &Lasso::ALL, Lasso::name).labelled_by(label_id);
                self.edge_ui(ui);
            }
            Tool::MagicWand => {
                match_ui(ui, &mut self.wand_mode, &mut self.wand_tolerance);
                number(ui, "Feather:", &mut self.feather, 0.0..=200.0, " px");
                ui.checkbox(&mut self.sample_merged, "Sample merged");
            }
            Tool::FloodFill => {
                match_ui(ui, &mut self.match_mode, &mut self.tolerance);
                percent(ui, "Opacity:", &mut self.fill_opacity, 1);
                ui.checkbox(&mut self.sample_merged, "Sample merged");
            }
            Tool::Crop => {
                self.command_ui(ui, "Crop Image", "Clear");
                if let Some((id, r)) = &mut self.crop
                    && active == Some(*id)
                {
                    // The view keeps them inside of the image.
                    let [left, top, right, bottom] = r;
                    number(ui, "Left:", left, 0..=*right - 1, "");
                    number(ui, "Top:", top, 0..=*bottom - 1, "");
                    number(ui, "Right:", right, *left + 1..=30_000, "");
                    number(ui, "Bottom:", bottom, *top + 1..=30_000, "");
                    ui.label(format!("Size: {} × {}", *right - *left, *bottom - *top));
                }
            }
            Tool::Deformation => self.command_ui(ui, "Apply", "Cancel"),
            Tool::Text => {
                let problem = self.text.poll(ui.ctx());
                self.notice = self.notice.take().or(problem);
                self.text.ui(ui);
            }
        }
    }

    fn edge_ui(&mut self, ui: &mut Ui) {
        number(ui, "Feather:", &mut self.feather, 0.0..=200.0, " px");
        ui.checkbox(&mut self.antialias, "Antialias");
    }

    fn command_ui(&mut self, ui: &mut Ui, apply: &str, cancel: &str) {
        for (label, command) in [(apply, Command::Apply), (cancel, Command::Cancel)] {
            if ui.add_enabled(self.pending, egui::Button::new(label)).clicked() {
                self.command = Some(command);
            }
        }
    }
}

fn icon(painter: &egui::Painter, tool: Tool, r: Rect, color: Color32) {
    let at = |x: f32, y: f32| -> Pos2 { pos2(r.left() + r.width() * x, r.top() + r.height() * y) };
    let line = Stroke::new(1.5, color);
    let poly = |points: Vec<Pos2>| egui::Shape::convex_polygon(points, color, Stroke::NONE);
    match tool {
        Tool::Selection => {
            let corners =
                [at(0.0, 0.15), at(1.0, 0.15), at(1.0, 0.85), at(0.0, 0.85), at(0.0, 0.15)];
            painter.extend(egui::Shape::dashed_line(&corners, line, 3.0, 2.0));
        }
        Tool::Crop => {
            painter.line_segment([at(0.25, 0.0), at(0.25, 0.75)], line);
            painter.line_segment([at(0.25, 0.75), at(1.0, 0.75)], line);
            painter.line_segment([at(0.0, 0.25), at(0.75, 0.25)], line);
            painter.line_segment([at(0.75, 0.25), at(0.75, 1.0)], line);
        }
        // A slanted frame with handles.
        Tool::Deformation => {
            let corners = [at(0.25, 0.1), at(1.0, 0.1), at(0.75, 0.9), at(0.0, 0.9)];
            for i in 0..4 {
                painter.line_segment([corners[i], corners[(i + 1) % 4]], Stroke::new(1.0, color));
                let handle = Rect::from_center_size(corners[i], Vec2::splat(4.0));
                painter.rect_filled(handle, 0, color);
            }
        }
        // A lasso.
        Tool::Freehand => {
            let points: Vec<Pos2> = (0..=20)
                .map(|i| {
                    let (y, x) = (i as f32 / 20.0 * std::f32::consts::TAU).sin_cos();
                    at(0.5 + x * 0.48, 0.35 + y * 0.32)
                })
                .collect();
            painter.add(egui::Shape::line(points, line));
            painter.line_segment([at(0.25, 0.62), at(0.4, 0.8)], line);
            painter.line_segment([at(0.4, 0.8), at(0.2, 1.0)], line);
        }
        Tool::MagicWand => {
            painter.line_segment([at(0.0, 1.0), at(0.6, 0.4)], Stroke::new(2.5, color));
            for (from, to) in [
                (at(0.7, 0.0), at(0.7, 0.2)),
                (at(1.0, 0.3), at(0.8, 0.3)),
                (at(0.95, 0.05), at(0.83, 0.17)),
                (at(0.45, 0.05), at(0.55, 0.17)),
                (at(0.95, 0.55), at(0.83, 0.45)),
            ] {
                painter.line_segment([from, to], line);
            }
        }
        Tool::Eraser => {
            painter.add(poly(vec![at(0.35, 0.35), at(0.7, 0.0), at(1.0, 0.3), at(0.65, 0.65)]));
            let rest = [at(0.35, 0.35), at(0.05, 0.65), at(0.35, 0.95), at(0.65, 0.65)];
            painter.add(egui::Shape::line(rest.to_vec(), line));
            painter.line_segment([at(0.35, 0.98), at(1.0, 0.98)], line);
        }
        // A spray can.
        Tool::Airbrush => {
            painter.rect_filled(Rect::from_min_max(at(0.45, 0.35), at(0.95, 1.0)), 1, color);
            painter.rect_filled(Rect::from_min_max(at(0.58, 0.1), at(0.82, 0.28)), 0, color);
            for (x, y) in [(0.35, 0.18), (0.15, 0.05), (0.15, 0.2), (0.15, 0.35), (0.0, 0.2)] {
                painter.circle_filled(at(x, y), 1.0, color);
            }
        }
        Tool::Dropper => {
            painter.line_segment([at(0.6, 0.4), at(0.95, 0.05)], Stroke::new(4.0, color));
            painter.line_segment([at(0.45, 0.25), at(0.75, 0.55)], line);
            painter.line_segment([at(0.55, 0.45), at(0.1, 0.9)], Stroke::new(2.5, color));
            painter.circle_filled(at(0.05, 0.95), 1.2, color);
        }
        // A rubber stamp.
        Tool::CloneBrush => {
            painter.circle_filled(at(0.5, 0.18), r.width() * 0.2, color);
            painter.add(poly(vec![at(0.4, 0.2), at(0.6, 0.2), at(0.65, 0.6), at(0.35, 0.6)]));
            painter.rect_filled(Rect::from_min_max(at(0.05, 0.55), at(0.95, 0.8)), 0, color);
            painter.line_segment([at(0.05, 0.98), at(0.95, 0.98)], line);
        }
        // One square turning into another.
        Tool::ColorReplacer => {
            let square = |x: f32, y: f32| Rect::from_min_max(at(x, y), at(x + 0.45, y + 0.45));
            painter.rect_filled(square(0.55, 0.55), 0, color);
            painter.rect_stroke(square(0.0, 0.0), 0, line, egui::StrokeKind::Inside);
            painter.line_segment([at(0.6, 0.2), at(0.85, 0.2)], line);
            painter.line_segment([at(0.85, 0.2), at(0.85, 0.42)], line);
        }
        Tool::PaintBrush => {
            painter.line_segment([at(1.0, 0.0), at(0.5, 0.5)], Stroke::new(3.0, color));
            painter.add(poly(vec![
                at(0.55, 0.4),
                at(0.65, 0.5),
                at(0.4, 0.8),
                at(0.0, 1.0),
                at(0.2, 0.6),
            ]));
        }
        Tool::Text => {
            painter.rect_filled(Rect::from_min_max(at(0.08, 0.02), at(0.92, 0.2)), 0, color);
            painter.rect_filled(Rect::from_min_max(at(0.41, 0.02), at(0.59, 0.98)), 0, color);
            painter.rect_filled(Rect::from_min_max(at(0.28, 0.86), at(0.72, 0.98)), 0, color);
            painter.rect_filled(Rect::from_min_max(at(0.08, 0.02), at(0.18, 0.34)), 0, color);
            painter.rect_filled(Rect::from_min_max(at(0.82, 0.02), at(0.92, 0.34)), 0, color);
        }
        Tool::FloodFill => {
            painter.add(poly(vec![at(0.45, 0.1), at(0.9, 0.55), at(0.5, 0.95), at(0.05, 0.5)]));
            painter.line_segment([at(0.25, 0.0), at(0.5, 0.3)], line);
            painter.circle_filled(at(0.95, 0.85), 2.5, color);
        }
    }
}
