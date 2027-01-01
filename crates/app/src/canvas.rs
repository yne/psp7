//! Shows one image: zooming, scrolling and turning pointer input into edits.

use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui::{
    self, Color32, CursorIcon, PointerButton, Pos2, Rect, Sense, Stroke, TextureHandle,
    TextureOptions, Ui, Vec2, pos2, vec2,
};
use engine::document::State;
use engine::geometry::{Operation, is_convex, opaque_area};
use engine::layer::Kind;
use engine::material::Material;
use engine::paint::{Paint, replace_color};
use engine::selection::{Combine, smart_edge};
use engine::text::{CreateAs, Role, Text, TextStyle};
use engine::{Document, Image, Mask, palette};

use crate::guides::{self, Guide, RULER, ViewOptions, snap};
use crate::handles::{self, Grip, Quad, rect_quad};
use crate::preferences::{bench, shade, squares};
use crate::tools::{Command, Lasso, Tool, ToolState};

/// Screen pixels per image pixel.
const ZOOMS: [f32; 24] = [
    1.0 / 32.0,
    1.0 / 24.0,
    1.0 / 16.0,
    1.0 / 12.0,
    1.0 / 8.0,
    1.0 / 6.0,
    1.0 / 5.0,
    1.0 / 4.0,
    1.0 / 3.0,
    1.0 / 2.0,
    1.0,
    2.0,
    3.0,
    4.0,
    5.0,
    6.0,
    8.0,
    10.0,
    12.0,
    16.0,
    20.0,
    24.0,
    28.0,
    32.0,
];

/// Side of the textures that an image is split into.
const TILE: i32 = 512;

/// Thickness of the scroll bars.
const BAR: f32 = 14.0;

struct Tile {
    texture: TextureHandle,
    stale: bool,
}

/// How far the Smart Edge selection looks for edges, in pixels.
const EDGE_WIDTH: i32 = 12;

/// What the pressed mouse button is doing.
enum Gesture {
    Pan,
    Paint {
        stroke: engine::paint::Stroke,
        button: PointerButton,
        /// Sprays per second, and how many are due.
        rate: f32,
        due: f32,
    },
    Select {
        from: [f32; 2],
        to: [f32; 2],
    },
    /// Moves the selected pixels, once the pointer has moved.
    Move {
        from: [f32; 2],
        lifted: Option<(State, [i32; 2])>,
    },
    /// Draws an outline. See [`Outline`].
    Lasso,
    Crop {
        grip: Grip,
        from: [f32; 2],
        start: Quad,
    },
    Deform {
        grip: Grip,
        from: [f32; 2],
        start: Quad,
    },
    /// Moves the text that is being written.
    MoveText {
        from: [f32; 2],
        start: [i32; 2],
    },
    Guide(usize),
}

/// A selection that is being drawn with the Freehand tool. It may take several
/// clicks.
struct Outline {
    points: Vec<[f32; 2]>,
    /// Leads from the last point to the pointer.
    ahead: Vec<[f32; 2]>,
    kind: Lasso,
    how: Combine,
}

/// A deformation that was not applied yet. The document shows it already.
struct Deform {
    before: State,
    area: engine::Rect,
    quad: Quad,
}

/// A text that is being written. The document shows it already.
struct Writing {
    before: State,
    /// Where the text starts, on its base line.
    point: [i32; 2],
    text: String,
    /// What to do with the selection if the text becomes one.
    how: Combine,
    drawn: Option<Text>,
    /// What `drawn` was made of, and what the document shows.
    look: Option<Look>,
    shown: Option<([i32; 2], CreateAs)>,
    /// Whether a list of options was open in the last frame.
    popup: bool,
    error: Option<String>,
}

/// Everything that the look of a text depends on. The number counts font changes.
type Look = (String, TextStyle, [[u8; 3]; 2], [Material; 2], u32);

impl Writing {
    /// The image area with something to see.
    fn area(&self) -> Option<engine::Rect> {
        let text = self.drawn.as_ref()?;
        let (x, y) = (self.point[0] + text.at[0], self.point[1] + text.at[1]);
        let size = text.image.bounds();
        Some(engine::Rect::new(x, y, x + size.x1, y + size.y1))
    }

    fn covers(&self, pixel: [i32; 2]) -> bool {
        self.area().is_some_and(|r| {
            let r = r.expand(3);
            (r.x0..r.x1).contains(&pixel[0]) && (r.y0..r.y1).contains(&pixel[1])
        })
    }
}

/// Everything around an image that a view works with.
pub struct Surroundings<'a> {
    pub tools: &'a mut ToolState,
    pub options: &'a mut ViewOptions,
    /// The image to clone from, if it is another one.
    pub source: Option<&'a Arc<Image>>,
    /// The image can only be viewed.
    pub locked: bool,
}

pub struct View {
    id: u64,
    pub zoom: f32,
    /// Choose a zoom that shows the whole image as soon as the space is known.
    pub fit: bool,
    /// Image position shown at the centre of the view.
    center: Vec2,
    /// Image size when last shown.
    size: Vec2,
    tiles: HashMap<(i32, i32), Tile>,
    /// Images are halved this often before they are uploaded.
    level: u32,
    /// The squares behind transparent parts, and their colours.
    checkers: Option<([Color32; 2], TextureHandle)>,
    gesture: Option<Gesture>,
    /// The button that started it.
    held: PointerButton,
    outline: Option<Outline>,
    deform: Option<Deform>,
    writing: Option<Writing>,
    /// What the Deformation tool offers to deform, and for which state.
    target: Option<(Target, Option<engine::Rect>)>,
    pub guides: Vec<Guide>,
    /// End of the previous stroke, where Shift+click continues.
    last_point: Option<[f32; 2]>,
    /// The outline of a selection.
    ants: Option<(Arc<Mask>, Segments)>,
    wheel: f32,
    /// Where a scroll bar's handle was grabbed, relative to its start.
    grabbed: Option<f32>,
    /// Where the whole image was on screen when last shown.
    pub placement: Rect,
    /// Image position under the pointer.
    pub hovered: Option<[i32; 2]>,
}

type Segments = Vec<[[i32; 2]; 2]>;

/// Identifies the pixels of a layer and the selection.
type Target = (u64, *const Image, Option<*const Mask>);

/// The largest zoom step, up to 1:1, at which an image fits.
pub fn fitting_zoom(image: Vec2, space: Vec2) -> f32 {
    let fits = |z: &&f32| **z <= 1.0 && image.x * **z <= space.x && image.y * **z <= space.y;
    ZOOMS.iter().rev().find(fits).copied().unwrap_or(ZOOMS[0])
}

pub fn zoom_label(zoom: f32) -> String {
    if zoom >= 1.0 { format!("{}:1", zoom.round()) } else { format!("1:{}", (1.0 / zoom).round()) }
}

fn image_size(doc: &Document) -> Vec2 {
    vec2(doc.state().width() as f32, doc.state().height() as f32)
}

impl View {
    pub fn new(doc: &Document, id: u64) -> View {
        let size = image_size(doc);
        View {
            id,
            zoom: 1.0,
            fit: true,
            center: size / 2.0,
            size,
            tiles: HashMap::new(),
            level: 0,
            checkers: None,
            gesture: None,
            held: PointerButton::Primary,
            outline: None,
            deform: None,
            writing: None,
            target: None,
            guides: Vec::new(),
            last_point: None,
            ants: None,
            wheel: 0.0,
            grabbed: None,
            placement: Rect::ZERO,
            hovered: None,
        }
    }

    /// While the mouse button is down, nothing else may change the image.
    pub fn is_busy(&self) -> bool {
        self.gesture.is_some()
    }

    /// Whether [`Self::settle`] is going to change something.
    pub fn is_unfinished(&self) -> bool {
        self.deform.is_some() || self.writing.as_ref().is_some_and(|w| w.drawn.is_some())
    }

    /// Brings unfinished work to an end before something else happens.
    pub fn settle(&mut self, doc: &mut Document) {
        self.outline = None;
        self.finish_deform(doc, true);
        self.finish_writing(doc, true);
    }

    /// Draws the image anew, because it looks different with other settings.
    pub fn refresh(&mut self) {
        self.tiles.clear();
    }

    /// The image position on which pasted images are centred.
    pub fn paste_place(&self, doc: &Document) -> [f32; 2] {
        let size = image_size(doc);
        [self.center.x.min(size.x), self.center.y.min(size.y)]
    }

    pub fn zoom_in(&mut self) {
        self.zoom = ZOOMS.into_iter().find(|z| *z > self.zoom * 1.001).unwrap_or(self.zoom);
    }
    pub fn zoom_out(&mut self) {
        self.zoom = ZOOMS.into_iter().rev().find(|z| *z < self.zoom * 0.999).unwrap_or(self.zoom);
    }

    /// Shows the image and handles input.
    pub fn show(&mut self, ui: &mut Ui, doc: &mut Document, mut around: Surroundings) {
        let mut space = ui.available_rect_before_wrap();
        ui.advance_cursor_after_rect(space);
        if around.options.rulers {
            space.min += vec2(RULER, RULER);
        }
        let image = image_size(doc);
        if self.size != image {
            // Keep showing the same part.
            self.center = self.center * image / self.size;
            self.size = image;
            self.tiles.clear();
            self.last_point = None;
        }
        if std::mem::take(&mut self.fit) {
            self.zoom = fitting_zoom(image, space.size() * ui.pixels_per_point());
            ui.ctx().request_repaint();
        }
        let rect = self.scroll_bars(ui, image, space);
        let response = ui.interact(rect, ui.scope_id().with("image"), Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0, bench(ui.ctx()));

        let hovering = response.contains_pointer();
        let pointer = ui.input(|i| i.pointer.latest_pos());
        if hovering {
            self.handle_wheel(ui, rect, pointer);
        }
        let transform = self.transform(ui, doc, rect);

        if around.options.rulers {
            self.drag_guides(ui, rect, around.options, transform);
        }
        if around.tools.tool != Tool::Deformation {
            self.finish_deform(doc, true);
        }
        if around.tools.tool != Tool::Freehand {
            self.outline = None;
        }
        if around.tools.tool != Tool::Text {
            self.finish_writing(doc, true);
        }
        self.handle_gesture(ui, &response, doc, &mut around, transform);
        if !around.locked {
            self.handle_commands(ui, doc, around.tools);
        }
        self.update_writing(doc, around.tools);
        self.hovered = None;
        if (hovering || self.gesture.is_some())
            && let Some(p) = pointer
        {
            let p = transform.to_image(p);
            let p = [p[0].floor() as i32, p[1].floor() as i32];
            if let Some(color) = doc.merged().get(p[0], p[1]) {
                self.hovered = Some(p);
                around.tools.hovered_color = Some(color);
            }
        }

        // Panning may have moved the image since, and cropping made it smaller.
        let transform = self.transform(ui, doc, rect);
        let Surroundings { tools, options, locked, .. } = around;
        self.placement = Rect::from_min_size(transform.origin, image_size(doc) * transform.scale);
        let hide = doc.state().transparent.filter(|_| options.palette_transparency);
        self.paint_image(ui, &painter, doc, transform, hide);
        if options.grid {
            guides::paint_grid(&painter, self.placement, transform, options);
        }
        if options.guides {
            guides::paint_guides(&painter, transform, options, &self.guides);
        }
        self.paint_selection(ui, &painter, doc, tools, transform);
        self.paint_frame(&painter, doc, tools, transform);
        if hovering && !locked {
            self.paint_cursor(ui, &painter, doc, tools, transform, pointer);
        }
        if options.rulers {
            let at = pointer.filter(|_| hovering).map(|p| transform.to_image(p));
            guides::paint_rulers(ui, rect, transform, at, options, &self.guides);
        }
        if !locked {
            self.entry_ui(ui, doc, rect, transform);
        }
    }

    /// Where the text is typed, below its place in the image.
    fn entry_ui(&mut self, ui: &Ui, doc: &mut Document, view: Rect, t: Transform) {
        let Some(writing) = &mut self.writing else {
            return;
        };
        let ctx = ui.ctx();
        // Before the text field gets to see it.
        let apply = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::Enter);
        let mut ok = ctx.input_mut(|i| i.consume_shortcut(&apply));
        // Escape has already closed it by now.
        let popup = egui::Popup::is_any_open(ctx);
        let popup = std::mem::replace(&mut writing.popup, popup) || popup;
        let mut cancel = !popup && ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let below = match writing.area() {
            Some(r) => t.to_screen([r.x0, r.y1]),
            None => t.to_screen(writing.point),
        };
        egui::Area::new(ui.scope_id().with("text entry"))
            .order(egui::Order::Middle)
            .fixed_pos(below + vec2(0.0, 10.0))
            .constrain_to(view)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(260.0);
                    let field = egui::ScrollArea::vertical().max_height(120.0).show(ui, |ui| {
                        let field = egui::TextEdit::multiline(&mut writing.text)
                            .hint_text("Type the text here")
                            .desired_rows(2)
                            .desired_width(f32::INFINITY);
                        ui.add(field)
                    });
                    let field = field.inner;
                    field.widget_info(|| {
                        let text = &writing.text;
                        egui::WidgetInfo::text_edit(true, text, text, "Text to write")
                    });
                    // After changing an option, typing goes on.
                    if ctx.memory(|m| m.focused()).is_none() && !popup {
                        field.request_focus();
                    }
                    if let Some(error) = &writing.error {
                        ui.colored_label(ui.visuals().error_fg_color, error);
                    }
                    ui.horizontal(|ui| {
                        ok |= ui.button("OK").on_hover_text("Ctrl+Enter").clicked();
                        cancel |= ui.button("Cancel").on_hover_text("Escape").clicked();
                    });
                });
            });
        if ok || cancel {
            self.finish_writing(doc, ok);
            ctx.request_repaint();
        }
    }

    /// Makes the document show the text as it is now.
    fn update_writing(&mut self, doc: &mut Document, tools: &mut ToolState) {
        let Some(w) = &mut self.writing else {
            return;
        };
        let colors = tools.colors();
        let options = &mut tools.text;
        // A selection has the shape of the letters, whatever they would look like.
        let materials = match options.create {
            CreateAs::Selection => Default::default(),
            _ => tools.materials.sides.clone(),
        };
        let look =
            (w.text.clone(), options.style.clone(), colors, materials.clone(), options.version);
        if w.look.as_ref() != Some(&look) {
            let ink = |role, area| {
                let side = (role == Role::Outline) as usize;
                materials[side].ink(colors[side], colors, area)
            };
            match options.draw(&w.text, ink) {
                // The fonts are still being loaded.
                None => return,
                Some(Ok(text)) => (w.drawn, w.error) = (text, None),
                Some(Err(e)) => (w.drawn, w.error) = (None, Some(e)),
            }
            w.look = Some(look);
            w.shown = None;
        }
        let shown = (w.point, options.create);
        if w.shown != Some(shown) {
            w.shown = Some(shown);
            doc.preview_text(&w.before, w.drawn.as_ref(), w.point, options.create, w.how);
        }
    }

    fn finish_writing(&mut self, doc: &mut Document, apply: bool) {
        let Some(w) = self.writing.take() else {
            return;
        };
        if matches!(self.gesture, Some(Gesture::MoveText { .. })) {
            self.gesture = None;
        }
        if apply && w.drawn.is_some() {
            let landed = w.before.layers.iter().any(|l| matches!(l.kind, Kind::Floating { .. }));
            let pixels = landed || !matches!(w.shown, Some((_, CreateAs::Selection)));
            doc.commit("Text", w.before, pixels);
        } else {
            doc.revert(w.before);
        }
    }

    /// Whether a click there moves something instead of starting a new text.
    fn on_text(&self, doc: &Document, pixel: [i32; 2]) -> bool {
        match &self.writing {
            Some(w) => w.covers(pixel),
            None => {
                doc.float_position().is_some()
                    && doc.selection().is_some_and(|m| m.get(pixel[0], pixel[1]) >= 128)
            }
        }
    }

    /// New guides are dragged out of the rulers, and old ones moved there.
    fn drag_guides(&mut self, ui: &Ui, view: Rect, options: &mut ViewOptions, t: Transform) {
        let bars = [
            Rect::from_min_max(view.min - vec2(0.0, RULER), view.right_top()),
            Rect::from_min_max(view.min - vec2(RULER, 0.0), view.left_bottom()),
        ];
        for (axis, bar) in bars.into_iter().enumerate() {
            let name = ["Horizontal ruler", "Vertical ruler"][axis];
            let response = ui.interact(bar, ui.scope_id().with(name), Sense::drag());
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Slider, ui.is_enabled(), name)
            });
            if self.gesture.is_none()
                && response.is_pointer_button_down_on()
                && ui.input(|i| i.pointer.primary_pressed())
                && let Some(p) = response.interact_pointer_pos()
            {
                options.guides = true;
                let old = self.guides.iter().position(|g| {
                    g.axis == axis && (t.point([g.at; 2])[axis] - p[axis]).abs() < 4.0
                });
                let index = old.unwrap_or_else(|| {
                    self.guides.push(Guide { axis: 1 - axis, at: f32::MIN });
                    self.guides.len() - 1
                });
                self.gesture = Some(Gesture::Guide(index));
            }
        }
        if let Some(Gesture::Guide(index)) = self.gesture
            && let Some(p) = ui.input(|i| i.pointer.latest_pos())
        {
            let guide = &mut self.guides[index];
            guide.at = t.to_image(p)[guide.axis].round();
            let axis = if guide.axis == 0 {
                CursorIcon::ResizeHorizontal
            } else {
                CursorIcon::ResizeVertical
            };
            ui.ctx().set_cursor_icon(axis);
            if !ui.input(|i| i.pointer.any_down()) {
                self.gesture = None;
                // Dropping it beside the image removes it.
                let guide = self.guides[index];
                let inside = (0.0..=self.size[guide.axis]).contains(&guide.at);
                if !inside || p[guide.axis] < view.min[guide.axis] {
                    self.guides.remove(index);
                }
            }
        }
    }

    /// Shows scroll bars for the directions in which the image does not fit, and
    /// returns the space that is left.
    fn scroll_bars(&mut self, ui: &Ui, image: Vec2, space: Rect) -> Rect {
        let scale = self.zoom / ui.pixels_per_point();
        let size = image * scale;
        // Tolerates rounding errors. One bar can make the other one necessary.
        let overflows = |axis: usize, bar: f32| size[axis] > space.size()[axis] - bar + 0.01;
        let mut needed = [overflows(0, 0.0), overflows(1, 0.0)];
        needed = [
            needed[0] || needed[1] && overflows(0, BAR),
            needed[1] || needed[0] && overflows(1, BAR),
        ];
        let bar = |axis: usize| if needed[axis] { BAR } else { 0.0 };
        let rect = Rect::from_min_max(space.min, space.max - vec2(bar(1), bar(0)));
        if !ui.input(|i| i.pointer.any_down()) {
            self.grabbed = None;
        }
        if needed[0] && needed[1] {
            let corner = Rect::from_min_max(rect.max, space.max);
            ui.painter().rect_filled(corner, 0, ui.visuals().panel_fill);
        }
        for axis in [0, 1] {
            if !needed[axis] {
                continue;
            }
            let track = if axis == 0 {
                Rect::from_min_max(rect.left_bottom(), pos2(rect.right(), space.bottom()))
            } else {
                Rect::from_min_max(rect.right_top(), pos2(space.right(), rect.bottom()))
            };
            let name = ["Horizontal scroll bar", "Vertical scroll bar"][axis];
            let response = ui.interact(track, ui.scope_id().with(name), Sense::click_and_drag());
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::ScrollBar, ui.is_enabled(), name)
            });

            // Everything below is in image pixels, except for the handle.
            let (start, length) = (track.min[axis], track.size()[axis]);
            let visible = length / scale;
            let range = (image[axis] - visible).max(1.0);
            let handle = (length * visible / image[axis]).max(24.0).min(length);
            let travel = (length - handle).max(1.0);
            let half = visible / 2.0;
            let place = |center: f32| ((center - half) / range).clamp(0.0, 1.0) * travel;
            if response.is_pointer_button_down_on()
                && let Some(p) = response.interact_pointer_pos()
            {
                let p = p[axis] - start;
                let at = place(self.center[axis]);
                if ui.input(|i| i.pointer.any_pressed()) {
                    if (at..at + handle).contains(&p) {
                        self.grabbed = Some(p - at);
                    } else {
                        self.center[axis] += visible * 0.9 * (p - at).signum();
                    }
                } else if let Some(grabbed) = self.grabbed {
                    self.center[axis] = (p - grabbed) / travel * range + half;
                }
            }
            let mut area = track.shrink(2.0);
            area.min[axis] = start + place(self.center[axis]);
            area.max[axis] = area.min[axis] + handle;
            let active = response.hovered() || response.is_pointer_button_down_on();
            let handle = if active { shade(ui, 130, 140) } else { shade(ui, 165, 95) };
            ui.painter().rect_filled(track, 0, shade(ui, 228, 45));
            ui.painter().rect_filled(area, 0, handle);
        }
        rect
    }

    fn handle_wheel(&mut self, ui: &Ui, rect: Rect, pointer: Option<Pos2>) {
        ui.input(|i| {
            for e in &i.events {
                if let egui::Event::MouseWheel { unit, delta, .. } = e {
                    self.wheel += match unit {
                        egui::MouseWheelUnit::Point => delta.y / 50.0,
                        egui::MouseWheelUnit::Line => delta.y,
                        egui::MouseWheelUnit::Page => delta.y * 5.0,
                    };
                }
            }
        });
        // Zooming in the middle of a stroke would tear it apart.
        if self.gesture.is_some() {
            self.wheel = 0.0;
        }
        while self.wheel.abs() >= 1.0 {
            let before = self.zoom;
            if self.wheel > 0.0 {
                self.zoom_in()
            } else {
                self.zoom_out()
            }
            self.wheel -= self.wheel.signum();
            // Keep the point under the pointer in place.
            if let Some(p) = pointer {
                let offset = (p - rect.center()) * ui.pixels_per_point();
                self.center += offset / before - offset / self.zoom;
            }
        }
    }

    /// Also keeps the image from being scrolled out of view.
    fn transform(&mut self, ui: &Ui, doc: &Document, rect: Rect) -> Transform {
        let scale = self.zoom / ui.pixels_per_point();
        let size = image_size(doc);
        for axis in 0..2 {
            let half = rect.size()[axis] / scale / 2.0;
            self.center[axis] = if size[axis] <= half * 2.0 {
                size[axis] / 2.0
            } else {
                self.center[axis].clamp(half, size[axis] - half)
            };
        }
        let origin = rect.center() - self.center * scale;
        // Whole screen pixels keep the image crisp.
        let snap = |v: f32| (v * ui.pixels_per_point()).round() / ui.pixels_per_point();
        Transform { origin: pos2(snap(origin.x), snap(origin.y)), scale }
    }

    fn handle_gesture(
        &mut self,
        ui: &Ui,
        response: &egui::Response,
        doc: &mut Document,
        around: &mut Surroundings,
        transform: Transform,
    ) {
        let modifiers = ui.input(|i| i.modifiers);
        let pressed = ui.input(|i| {
            i.events.iter().enumerate().find_map(|(n, e)| match e {
                egui::Event::PointerButton { pos, button, pressed: true, .. } => {
                    Some((n, *pos, *button))
                }
                _ => None,
            })
        });
        // A slow frame can also hold what happened before the press and after the release.
        let mut start = 0;
        if self.gesture.is_none()
            && response.contains_pointer()
            && let Some((n, pos, button)) = pressed
        {
            start = n;
            self.held = button;
            let panning =
                button == PointerButton::Middle || ui.input(|i| i.key_down(egui::Key::Space));
            if panning {
                self.gesture = Some(Gesture::Pan);
            } else if !around.locked {
                self.press(doc, around, pos, transform, button, modifiers);
            }
        }

        let mut moves = Vec::new();
        let mut released = !ui.input(|i| i.pointer.any_down());
        ui.input(|i| {
            for e in &i.events[start..] {
                match e {
                    egui::Event::PointerMoved(p) => moves.push(*p),
                    egui::Event::PointerButton { pressed: false, button, .. }
                        if *button == self.held =>
                    {
                        released = true;
                        break;
                    }
                    _ => {}
                }
            }
        });
        let moved = moves.last().map(|p| transform.to_image(*p));
        let snapped = |p: [f32; 2], guides: &[Guide]| snap(p, around.options, guides);
        match &mut self.gesture {
            Some(Gesture::Pan) => {
                self.center -= ui.input(|i| i.pointer.delta()) / transform.scale;
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            }
            Some(Gesture::Paint { stroke, button, rate, due }) => {
                for p in moves {
                    let p = transform.to_image(p);
                    stroke.line_to(doc, p);
                    self.last_point = Some(p);
                }
                // A forgotten button release must not leave a stroke hanging.
                let button = *button;
                if released || !ui.input(|i| i.pointer.button_down(button)) {
                    self.end_gesture(doc, around.tools, modifiers);
                    if around.tools.tool == Tool::ColorReplacer && double_clicked(ui, button) {
                        let (old, side) = replacement(around.tools, button);
                        if let Some(new) = around.tools.ink(side, doc) {
                            replace_color(doc, old, &new, around.tools.replacer_tolerance);
                        }
                    }
                } else if *rate > 0.0 {
                    // Slow frames must not make it worse.
                    *due += (ui.input(|i| i.stable_dt).min(0.1)) * *rate;
                    while *due >= 1.0 {
                        stroke.spray(doc);
                        *due -= 1.0;
                    }
                    ui.ctx().request_repaint();
                }
                return;
            }
            Some(Gesture::Select { to, .. }) => {
                if let Some(p) = moved {
                    *to = snapped(p, &self.guides).map(f32::round);
                }
            }
            Some(Gesture::Move { from, lifted }) => {
                if let Some(p) = moved
                    && (lifted.is_some() || p.map(f32::floor) != from.map(f32::floor))
                {
                    let (_, start) = lifted.get_or_insert_with(|| {
                        doc.float_selection();
                        (doc.state().clone(), doc.float_position().unwrap_or_default())
                    });
                    let to = [0, 1].map(|i| start[i] as f32 + (p[i] - from[i]).round());
                    let to = snapped(to, &self.guides).map(|v| v.round() as i32);
                    if doc.float_position().is_some_and(|at| at != to) {
                        doc.move_float(to);
                    }
                }
            }
            Some(Gesture::Lasso) => {
                if let Some(outline) = &mut self.outline
                    && outline.kind == Lasso::Freehand
                {
                    outline.points.extend(moves.iter().map(|p| transform.to_image(*p)));
                }
            }
            Some(Gesture::Crop { grip, from, start }) => {
                if let Some(p) = moved {
                    let p = snapped(p, &self.guides).map(f32::round);
                    let q = handles::drag(start, *grip, *from, p, egui::Modifiers::NONE);
                    let mut r = [q[0][0], q[0][1], q[2][0], q[2][1]].map(|v| v.round() as i32);
                    let size = [self.size.x as i32, self.size.y as i32];
                    for axis in 0..2 {
                        let (a, b) = (r[axis].min(r[axis + 2]), r[axis].max(r[axis + 2]));
                        (r[axis], r[axis + 2]) = if *grip == Grip::Inside {
                            let a = a.clamp(0, (size[axis] - (b - a)).max(0));
                            (a, a + r[axis + 2] - r[axis])
                        } else {
                            (a.clamp(0, size[axis]), b.clamp(0, size[axis]))
                        };
                    }
                    around.tools.crop = Some((self.id, r));
                }
            }
            Some(Gesture::Deform { grip, from, start }) => {
                if let Some(p) = moved
                    && let Some(deform) = &mut self.deform
                {
                    let quad = handles::drag(start, *grip, *from, p, modifiers);
                    if is_convex(quad) && quad != deform.quad {
                        deform.quad = quad;
                        // Fast while dragging, and precise afterwards.
                        doc.preview_deform(&deform.before, deform.area, quad, false);
                    }
                }
            }
            Some(Gesture::MoveText { from, start }) => {
                if let (Some(p), Some(w)) = (moved, &mut self.writing) {
                    let to = [0, 1].map(|i| start[i] as f32 + p[i] - from[i]);
                    w.point = snapped(to, &self.guides).map(|v| v.round() as i32);
                }
            }
            Some(Gesture::Guide(_)) => return,
            None => {}
        }
        if let Some(outline) = &mut self.outline
            && outline.kind != Lasso::Freehand
            && let (Some(p), Some(last)) = (moved, outline.points.last())
        {
            let near = (p[0] - last[0]).hypot(p[1] - last[1]) < 400.0;
            outline.ahead = if outline.kind == Lasso::SmartEdge && near {
                smart_edge(doc.merged(), *last, p, EDGE_WIDTH)
            } else {
                vec![p]
            };
        }
        if self.gesture.is_some() && released {
            self.end_gesture(doc, around.tools, modifiers);
            if double_clicked(ui, PointerButton::Primary) {
                match around.tools.tool {
                    Tool::Freehand => self.finish_outline(doc, around.tools),
                    Tool::Crop | Tool::Deformation if response.contains_pointer() => {
                        around.tools.command = Some(Command::Apply);
                    }
                    _ => {}
                }
            }
        }
    }

    fn press(
        &mut self,
        doc: &mut Document,
        around: &mut Surroundings,
        pos: Pos2,
        transform: Transform,
        button: PointerButton,
        modifiers: egui::Modifiers,
    ) {
        let Surroundings { tools, options, source, .. } = around;
        let primary = button == PointerButton::Primary;
        if !primary && button != PointerButton::Secondary {
            return;
        }
        let at = transform.to_image(pos);
        let pixel = [at[0].floor() as i32, at[1].floor() as i32];
        if tools.tool == Tool::Dropper || tools.tool.paints() && modifiers.command {
            if let Some([r, g, b, a]) = doc.merged().get(pixel[0], pixel[1])
                && a > 0
            {
                *(if primary { &mut tools.foreground } else { &mut tools.background }) = [r, g, b];
            }
            return;
        }
        if tools.tool == Tool::Text {
            if !primary {
                return;
            }
            if self.on_text(doc, pixel) {
                self.gesture = Some(match &self.writing {
                    Some(w) => Gesture::MoveText { from: at, start: w.point },
                    None => Gesture::Move { from: at, lifted: None },
                });
                return;
            }
            if let Some(w) = &mut self.writing
                && w.text.trim().is_empty()
            {
                w.point = pixel;
                return;
            }
            self.finish_writing(doc, true);
        }
        let float = tools.tool == Tool::Text && tools.text.create == CreateAs::Floating;
        if tools.tool.paints() || tools.tool == Tool::Deformation || float {
            if !doc.layer().has_pixels() {
                tools.notice = Some(
                    "Vector layers have no pixels to change. Choose another layer, or \
                     Layers > Convert to Raster Layer."
                        .into(),
                );
                return;
            }
            if !doc.layer().visible {
                tools.notice =
                    Some("The active layer is hidden. Show it, or choose another layer.".into());
                return;
            }
        }
        let side = !primary as usize;
        let background = doc.layer().kind == Kind::Background;
        let paint = match tools.tool {
            Tool::PaintBrush | Tool::Airbrush => {
                let Some(ink) = tools.ink(side, doc) else {
                    return;
                };
                Some(Paint::Color(ink))
            }
            // Nothing can be erased or brought back there, so it paints with the
            // background, or with the foreground for the right button.
            Tool::Eraser if background && !(primary && tools.materials.sides[1].is_plain()) => {
                let Some(ink) = tools.ink(primary as usize, doc) else {
                    return;
                };
                Some(Paint::Color(ink))
            }
            Tool::Eraser if primary => Some(Paint::Erase),
            Tool::Eraser => Some(Paint::Restore),
            Tool::ColorReplacer => {
                let (old, side) = replacement(tools, button);
                let Some(new) = tools.ink(side, doc) else {
                    return;
                };
                Some(Paint::Replace { old, new, tolerance: tools.replacer_tolerance })
            }
            Tool::CloneBrush if !primary || modifiers.shift => {
                if doc.image().get(pixel[0], pixel[1]).is_some() {
                    tools.clone.source = Some((self.id, pixel));
                    tools.clone.offset = None;
                }
                return;
            }
            Tool::CloneBrush => {
                let Some((from, point)) = tools.clone.source else {
                    tools.notice = Some(
                        "The clone brush needs a source. Right-click the image, or click it \
                         with the Shift key down, where you want to copy from."
                            .into(),
                    );
                    return;
                };
                let offset = match tools.clone.offset {
                    Some((id, offset)) if tools.clone.aligned && id == self.id => offset,
                    _ => [point[0] - pixel[0], point[1] - pixel[1]],
                };
                tools.clone.offset = Some((self.id, offset));
                let image = source.filter(|_| from != self.id).cloned();
                Some(Paint::Clone { image, offset })
            }
            _ => None,
        };
        if let (Some(paint), Some(brush)) = (paint, tools.active_brush()) {
            let line = modifiers.shift && tools.tool != Tool::CloneBrush;
            let start = self.last_point.filter(|_| line).unwrap_or(at);
            let stroke = engine::paint::Stroke::begin(doc, *brush, paint, start);
            let mut stroke = stroke.labelled(tools.tool.name());
            stroke.line_to(doc, at);
            self.last_point = Some(at);
            let rate = if tools.tool == Tool::Airbrush { tools.airbrush_rate as f32 } else { 0.0 };
            self.gesture = Some(Gesture::Paint { stroke, button, rate, due: 0.0 });
            return;
        }

        if tools.tool.selects() && self.outline.is_none() {
            let plain = !modifiers.shift && !modifiers.command;
            let inside = doc.selection().is_some_and(|m| m.get(pixel[0], pixel[1]) >= 128);
            if !primary {
                return doc.select_none();
            }
            if plain && inside && doc.layer().has_pixels() {
                self.gesture = Some(Gesture::Move { from: at, lifted: None });
                return;
            }
        }
        match tools.tool {
            Tool::Selection => {
                let at = snap(at, options, &self.guides).map(f32::round);
                self.gesture = Some(Gesture::Select { from: at, to: at });
            }
            Tool::Freehand if !primary => self.finish_outline(doc, tools),
            Tool::Freehand => {
                let outline = self.outline.get_or_insert_with(|| Outline {
                    points: Vec::new(),
                    ahead: Vec::new(),
                    kind: tools.lasso,
                    how: combine_mode(modifiers),
                });
                match outline.points.last() {
                    Some(last) if outline.kind == Lasso::SmartEdge => {
                        let path = smart_edge(doc.merged(), *last, at, EDGE_WIDTH);
                        outline.points.extend(path);
                    }
                    _ => outline.points.push(at),
                }
                outline.ahead.clear();
                self.gesture = Some(Gesture::Lasso);
            }
            Tool::MagicWand => wand(doc, tools, pixel, combine_mode(modifiers)),
            Tool::Text => {
                self.writing = Some(Writing {
                    before: doc.state().clone(),
                    point: pixel,
                    text: String::new(),
                    how: combine_mode(modifiers),
                    drawn: None,
                    look: None,
                    shown: None,
                    popup: false,
                    error: None,
                });
            }
            Tool::FloodFill => {
                let selection = doc.selection().cloned();
                let image = if tools.sample_merged { doc.merged() } else { doc.image() };
                let area = engine::fill::flood(
                    image,
                    selection.as_deref(),
                    pixel,
                    tools.match_mode,
                    tools.tolerance,
                );
                if let Some(area) = area
                    && let Some(ink) = tools.ink(side, doc)
                {
                    let opacity = (tools.fill_opacity * 255 / 100) as u8;
                    doc.fill("Flood Fill", &area, &ink, opacity);
                }
            }
            Tool::Crop if primary => {
                let old = tools.crop.filter(|(id, _)| *id == self.id);
                let grip = old.and_then(|(_, r)| {
                    let quad = rect_quad(r);
                    handles::find(&quad, false, transform, pos).map(|grip| (grip, quad))
                });
                let at = snap(at, options, &self.guides).map(f32::round);
                let (grip, start) = grip.unwrap_or_else(|| {
                    // Only a frame with a size can be stretched.
                    let [x, y] = at.map(|v| v as i32);
                    tools.crop = None;
                    (Grip::Corner(2), rect_quad([x, y, x + 1, y + 1]))
                });
                let from = if grip == Grip::Corner(2) { start[2] } else { at };
                self.gesture = Some(Gesture::Crop { grip, from, start });
            }
            Tool::Deformation if primary => {
                let Some(start) = self.deform_frame(doc) else {
                    return;
                };
                if let Some(grip) = handles::find(&start, true, transform, pos) {
                    if self.deform.is_none() {
                        doc.float_selection();
                        let Some(area) = self.deform_area(doc) else {
                            return;
                        };
                        let quad = rect_quad([area.x0, area.y0, area.x1, area.y1]);
                        self.deform = Some(Deform { before: doc.state().clone(), area, quad });
                    }
                    let start = self.deform.as_ref().map_or(start, |d| d.quad);
                    self.gesture = Some(Gesture::Deform { grip, from: at, start });
                }
            }
            _ => {}
        }
    }

    fn end_gesture(&mut self, doc: &mut Document, tools: &mut ToolState, m: egui::Modifiers) {
        match self.gesture.take() {
            Some(Gesture::Paint { stroke, .. }) => stroke.finish(doc),
            Some(Gesture::Select { from, to }) => {
                let how = combine_mode(m);
                if from == to {
                    if how == Combine::Replace {
                        doc.select_none();
                    }
                    return;
                }
                let (w, h) = (doc.state().width(), doc.state().height());
                let area = tools.shape.drag_box(from, to);
                let new = Mask::shape(w, h, tools.shape, area, tools.antialias, tools.feather);
                let mask = Mask::combine(doc.selection().map(|s| &**s), new, how);
                doc.set_selection("Selection", mask);
            }
            Some(Gesture::Move { lifted: Some((before, start)), .. }) => {
                if doc.float_position() != Some(start) {
                    doc.commit("Move Selection", before, true);
                }
            }
            Some(Gesture::Move { from, lifted: None }) => {
                if tools.tool == Tool::MagicWand {
                    wand(doc, tools, from.map(|v| v.floor() as i32), Combine::Replace);
                } else {
                    doc.select_none();
                }
            }
            Some(Gesture::Lasso) => {
                if self.outline.as_ref().is_some_and(|o| o.kind == Lasso::Freehand) {
                    self.finish_outline(doc, tools);
                }
            }
            Some(Gesture::Crop { .. }) => {
                // A click beside the frame removes it.
                if tools.crop.is_some_and(|(_, r)| r[0] >= r[2] || r[1] >= r[3]) {
                    tools.crop = None;
                }
            }
            Some(Gesture::Deform { start, .. }) => {
                if let Some(d) = &self.deform
                    && d.quad != start
                {
                    doc.preview_deform(&d.before, d.area, d.quad, true);
                }
            }
            Some(Gesture::Pan | Gesture::MoveText { .. } | Gesture::Guide(_)) | None => {}
        }
    }

    fn finish_outline(&mut self, doc: &mut Document, tools: &ToolState) {
        let Some(outline) = self.outline.take() else {
            return;
        };
        let (w, h) = (doc.state().width(), doc.state().height());
        let new = Mask::polygon(w, h, &outline.points, tools.antialias, tools.feather);
        if new.is_none() && outline.how == Combine::Replace {
            return doc.select_none();
        }
        let mask = Mask::combine(doc.selection().map(|s| &**s), new, outline.how);
        doc.set_selection("Freehand Selection", mask);
    }

    /// Enter and Escape, or the buttons of the option bar.
    fn handle_commands(&mut self, ui: &Ui, doc: &mut Document, tools: &mut ToolState) {
        let mut command = tools.command.take();
        if self.gesture.is_none() && !ui.ctx().egui_wants_keyboard_input() {
            if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                command = Some(Command::Apply);
            } else if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                command = Some(Command::Cancel);
            }
        }
        // The numbers in the option bar can be anything.
        if let Some((id, r)) = &mut tools.crop
            && *id == self.id
            && self.gesture.is_none()
        {
            let area = engine::Rect::new(r[0], r[1], r[2], r[3]).intersect(doc.bounds());
            *r = [area.x0, area.y0, area.x1, area.y1];
            if area.is_empty() {
                tools.crop = None;
            }
        }
        let crop = tools.crop.filter(|(id, _)| *id == self.id).map(|(_, r)| r);
        match (tools.tool, command) {
            (Tool::Crop, Some(command)) => {
                if let (Command::Apply, Some([x0, y0, x1, y1])) = (command, crop) {
                    let op = Operation::Crop(engine::Rect::new(x0, y0, x1, y1));
                    let paper = doc.paper;
                    doc.change(op.name(), true, |s| op.apply(s, paper));
                }
                tools.crop = None;
            }
            (Tool::Deformation, Some(command)) => {
                self.finish_deform(doc, command == Command::Apply);
            }
            (Tool::Freehand, Some(Command::Apply)) => self.finish_outline(doc, tools),
            (Tool::Freehand, Some(Command::Cancel)) => self.outline = None,
            (Tool::Text, Some(command)) => self.finish_writing(doc, command == Command::Apply),
            _ => {}
        }
        tools.pending = match tools.tool {
            Tool::Crop => tools.crop.is_some_and(|(id, _)| id == self.id),
            Tool::Deformation => self.deform.is_some(),
            _ => false,
        };
    }

    fn finish_deform(&mut self, doc: &mut Document, apply: bool) {
        let Some(d) = self.deform.take() else {
            return;
        };
        if matches!(self.gesture, Some(Gesture::Deform { .. })) {
            self.gesture = None;
        }
        if d.quad == rect_quad([d.area.x0, d.area.y0, d.area.x1, d.area.y1]) || !apply {
            doc.revert(d.before);
        } else {
            doc.commit("Deformation", d.before, true);
        }
    }

    /// What the Deformation tool would work on.
    fn deform_area(&mut self, doc: &Document) -> Option<engine::Rect> {
        let state: Target = (doc.version(), &**doc.image(), doc.selection().map(|s| &**s as _));
        if let Some((known, area)) = self.target
            && known == state
        {
            return area;
        }
        let area = match doc.selection() {
            Some(s) if !doc.is_floating() => Some(s.bounds()),
            _ => opaque_area(doc.image()),
        };
        self.target = Some((state, area));
        area
    }

    fn deform_frame(&mut self, doc: &Document) -> Option<Quad> {
        if let Some(d) = &self.deform {
            return Some(d.quad);
        }
        self.deform_area(doc).map(|r| rect_quad([r.x0, r.y0, r.x1, r.y1]))
    }

    /// The colour `hide` counts as transparent.
    fn paint_image(
        &mut self,
        ui: &Ui,
        painter: &egui::Painter,
        doc: &mut Document,
        t: Transform,
        hide: Option<[u8; 3]>,
    ) {
        let dirty = doc.take_dirty();
        let bounds = doc.bounds();
        let image = doc.merged();
        let whole = Rect::from_two_pos(t.to_screen([0, 0]), t.to_screen([bounds.x1, bounds.y1]));
        let colors = squares(ui.ctx());
        self.checkers.take_if(|(used, _)| *used != colors);
        let (_, checkers) = self.checkers.get_or_insert_with(|| {
            let [a, b] = colors;
            let pixels = egui::ColorImage::new([2, 2], vec![a, b, b, a]);
            let options = TextureOptions::NEAREST_REPEAT;
            (colors, ui.ctx().load_texture("checkers", pixels, options))
        });
        let uv = Rect::from_min_size(Pos2::ZERO, whole.size() / 16.0);
        painter.image(checkers.id(), whole, uv, Color32::WHITE);

        let level = (1.0 / self.zoom).log2().floor().max(0.0) as u32;
        if level != self.level {
            self.level = level;
            self.tiles.clear();
        }
        let side = TILE << level;
        for (key, tile) in &mut self.tiles {
            let area = engine::Rect::new(
                key.0 * side,
                key.1 * side,
                (key.0 + 1) * side,
                (key.1 + 1) * side,
            );
            tile.stale |= !area.intersect(dirty).is_empty();
        }

        let visible = painter.clip_rect().intersect(whole);
        if !visible.is_positive() {
            return;
        }
        let from = t.to_image(visible.min).map(|v| v.floor() as i32 / side);
        let to = t.to_image(visible.max).map(|v| v.ceil() as i32 / side);
        // Tiles far outside of the view only waste memory.
        self.tiles.retain(|k, _| {
            k.0 >= from[0] - 1 && k.1 >= from[1] - 1 && k.0 <= to[0] + 1 && k.1 <= to[1] + 1
        });
        let options = TextureOptions {
            magnification: egui::TextureFilter::Nearest,
            ..TextureOptions::LINEAR
        };
        for y in from[1]..=to[1] {
            for x in from[0]..=to[0] {
                let area = engine::Rect::new(x * side, y * side, (x + 1) * side, (y + 1) * side)
                    .intersect(bounds);
                if area.is_empty() {
                    continue;
                }
                let pixels = || {
                    let (w, h, px) = match hide {
                        None => image.downsample_premultiplied(area, level),
                        Some(c) => {
                            let part = palette::hide_color(&image.crop(area), c);
                            part.downsample_premultiplied(part.bounds(), level)
                        }
                    };
                    let colors = px
                        .iter()
                        .map(|p| Color32::from_rgba_premultiplied(p[0], p[1], p[2], p[3]))
                        .collect();
                    egui::ColorImage::new([w, h], colors)
                };
                let tile = self
                    .tiles
                    .entry((x, y))
                    .and_modify(|tile| {
                        if tile.stale {
                            tile.texture.set(pixels(), options);
                            tile.stale = false;
                        }
                    })
                    .or_insert_with(|| Tile {
                        texture: ui.ctx().load_texture("image tile", pixels(), options),
                        stale: false,
                    });
                // The last row and column of a reduced tile may be partial.
                let size = tile.texture.resolution_vec2() * (1 << level) as f32;
                let uv = vec2(area.width() as f32, area.height() as f32) / size;
                let uv = Rect::from_min_size(Pos2::ZERO, uv);
                let place = Rect::from_two_pos(
                    t.to_screen([area.x0, area.y0]),
                    t.to_screen([area.x1, area.y1]),
                );
                painter.image(tile.texture.id(), place, uv, Color32::WHITE);
            }
        }
    }

    fn paint_selection(
        &mut self,
        ui: &Ui,
        painter: &egui::Painter,
        doc: &Document,
        tools: &ToolState,
        t: Transform,
    ) {
        let rubber_band = |points: Vec<Pos2>| {
            painter.add(egui::Shape::line(points.clone(), Stroke::new(1.0, Color32::WHITE)));
            let black = Stroke::new(1.0, Color32::BLACK);
            painter.extend(egui::Shape::dashed_line(&points, black, 4.0, 4.0));
        };
        if let Some(Gesture::Select { from, to }) = &self.gesture {
            let outline = tools.shape.outline(tools.shape.drag_box(*from, *to));
            let mut points: Vec<Pos2> = outline.iter().map(|p| t.point(*p)).collect();
            points.push(points[0]);
            rubber_band(points);
        }
        if let Some(outline) = &self.outline {
            let points = outline.points.iter().chain(&outline.ahead);
            rubber_band(points.map(|p| t.point(*p)).collect());
        }
        if let Some(w) = &self.writing {
            match w.area() {
                Some(r) => {
                    let r = r.expand(2);
                    let corners = [[r.x0, r.y0], [r.x1, r.y0], [r.x1, r.y1], [r.x0, r.y1]];
                    rubber_band((0..5).map(|i| t.to_screen(corners[i % 4])).collect());
                }
                // Shows where the text is going to start.
                None => {
                    let foot = t.to_screen(w.point);
                    let height = tools.text.style.size * 0.8 * t.scale;
                    rubber_band(vec![foot, foot - vec2(0.0, height)]);
                }
            }
            // The outline of every letter would hide the text.
            if tools.text.create != CreateAs::Selection {
                return;
            }
        }
        let Some(mask) = doc.selection() else {
            self.ants = None;
            return;
        };
        if !self.ants.as_ref().is_some_and(|(m, _)| Arc::ptr_eq(m, mask)) {
            self.ants = Some((mask.clone(), mask.outline()));
        }
        let segments = &self.ants.as_ref().unwrap().1;
        const DASH: f32 = 4.0;
        // Beyond this, animated dashes cost more than they help.
        const MAX_DASHES: usize = 20_000;
        let phase = (ui.input(|i| i.time) * 8.0).floor() as f32 % (2.0 * DASH);
        let clip = painter.clip_rect().expand(1.0);
        let mut white = Vec::new();
        let mut black = Vec::new();
        for s in segments {
            let line = Rect::from_two_pos(t.to_screen(s[0]), t.to_screen(s[1]));
            if !line.intersects(clip) {
                continue;
            }
            let line = line.intersect(clip);
            let stroke = |color| Stroke::new(1.0, color);
            white.push(egui::Shape::line_segment([line.min, line.max], stroke(Color32::WHITE)));
            if black.len() > MAX_DASHES {
                continue;
            }
            let direction = if line.width() > line.height() { Vec2::X } else { Vec2::Y };
            let length = line.width().max(line.height());
            // Dashes depend on the screen position, so they line up at corners.
            let mut at = -(line.min.x + line.min.y + phase).rem_euclid(2.0 * DASH);
            while at < length {
                let (a, b) = (at.max(0.0), (at + DASH).min(length));
                if b > a {
                    let points = [line.min + direction * a, line.min + direction * b];
                    black.push(egui::Shape::line_segment(points, stroke(Color32::BLACK)));
                }
                at += 2.0 * DASH;
            }
        }
        painter.extend(white);
        painter.extend(black);
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(125));
    }

    /// The handles of the active tool, and what cropping would remove.
    fn paint_frame(
        &mut self,
        painter: &egui::Painter,
        doc: &Document,
        tools: &ToolState,
        t: Transform,
    ) {
        match (tools.tool, tools.crop) {
            (Tool::Crop, Some((id, r))) if id == self.id => {
                let quad = rect_quad(r);
                let inside = Rect::from_two_pos(t.point(quad[0]), t.point(quad[2]));
                let all = self.placement;
                let shade = Color32::from_black_alpha(100);
                for r in [
                    Rect::from_min_max(all.min, pos2(all.right(), inside.top())),
                    Rect::from_min_max(pos2(all.left(), inside.bottom()), all.max),
                    Rect::from_x_y_ranges(all.left()..=inside.left(), inside.y_range()),
                    Rect::from_x_y_ranges(inside.right()..=all.right(), inside.y_range()),
                ] {
                    painter.rect_filled(r, 0, shade);
                }
                handles::paint(painter, &quad, false, t);
            }
            (Tool::Deformation, _) if doc.layer().has_pixels() => {
                if let Some(quad) = self.deform_frame(doc) {
                    handles::paint(painter, &quad, true, t);
                }
            }
            _ => {}
        }
    }

    fn paint_cursor(
        &mut self,
        ui: &Ui,
        painter: &egui::Painter,
        doc: &Document,
        tools: &ToolState,
        t: Transform,
        pointer: Option<Pos2>,
    ) {
        if matches!(self.gesture, Some(Gesture::Pan)) {
            return;
        }
        let grip = |quad: Option<Quad>, rotatable| {
            quad.zip(pointer).and_then(|(q, p)| handles::find(&q, rotatable, t, p))
        };
        let icon = match (&self.gesture, tools.tool) {
            (Some(Gesture::Crop { grip, .. } | Gesture::Deform { grip, .. }), _) => grip.cursor(),
            (Some(Gesture::Move { .. } | Gesture::MoveText { .. }), _) => CursorIcon::Move,
            (_, Tool::Text) => {
                let over = pointer.map(|p| t.to_image(p).map(|v| v.floor() as i32));
                let movable = over.is_some_and(|p| self.on_text(doc, p));
                if movable { CursorIcon::Move } else { CursorIcon::Text }
            }
            (_, Tool::Deformation) => {
                let quad = self.deform_frame(doc);
                grip(quad, true).map_or(CursorIcon::Default, Grip::cursor)
            }
            (_, Tool::Crop) => {
                let quad = tools.crop.filter(|(id, _)| *id == self.id).map(|(_, r)| rect_quad(r));
                grip(quad, false).map_or(CursorIcon::Crosshair, Grip::cursor)
            }
            (None, tool) if tool.selects() && self.outline.is_none() => {
                let over = |p: Pos2| t.to_image(p).map(|v| v.floor() as i32);
                let inside = pointer.zip(doc.selection()).is_some_and(|(p, m)| {
                    let [x, y] = over(p);
                    m.get(x, y) >= 128 && ui.input(|i| i.modifiers.is_none())
                });
                if inside { CursorIcon::Move } else { CursorIcon::Crosshair }
            }
            _ => CursorIcon::Crosshair,
        };
        ui.ctx().set_cursor_icon(icon);
        if tools.tool == Tool::CloneBrush {
            self.paint_clone_source(painter, tools, t, pointer);
        }
        let Some(brush) = tools.active_brush() else {
            return;
        };
        let radius = brush.size as f32 * t.scale / 2.0;
        if radius < 3.0 {
            return;
        }
        if let Some(p) = pointer {
            for (r, color) in [(radius + 1.0, Color32::WHITE), (radius, Color32::BLACK)] {
                let stroke = Stroke::new(1.0, color);
                if brush.tip == engine::paint::Tip::Square {
                    let square = Rect::from_center_size(p, Vec2::splat(r * 2.0));
                    painter.rect_stroke(square, 0, stroke, egui::StrokeKind::Middle);
                } else {
                    painter.circle_stroke(p, r, stroke);
                }
            }
        }
    }
}

impl View {
    /// Marks the pixel that is being copied, or will be.
    fn paint_clone_source(
        &self,
        painter: &egui::Painter,
        tools: &ToolState,
        t: Transform,
        pointer: Option<Pos2>,
    ) {
        let Some((_, point)) = tools.clone.source.filter(|(id, _)| *id == self.id) else {
            return;
        };
        let moving = tools.clone.aligned || self.gesture.is_some();
        let at = match (tools.clone.offset, pointer) {
            (Some((id, offset)), Some(p)) if moving && id == self.id => {
                p + Vec2::from(offset.map(|v| v as f32)) * t.scale
            }
            _ => t.point(point.map(|v| v as f32 + 0.5)),
        };
        for (width, color) in [(3.0, Color32::WHITE), (1.0, Color32::BLACK)] {
            for arm in [vec2(9.0, 0.0), vec2(0.0, 9.0)] {
                painter.line_segment([at - arm, at + arm], Stroke::new(width, color));
            }
        }
    }
}

/// A click somewhere else shortly before makes it count as a triple click.
fn double_clicked(ui: &Ui, button: PointerButton) -> bool {
    ui.input(|i| i.pointer.button_double_clicked(button) || i.pointer.button_triple_clicked(button))
}

/// Selects what resembles a pixel.
fn wand(doc: &mut Document, tools: &ToolState, pixel: [i32; 2], how: Combine) {
    let image = if tools.sample_merged { doc.merged() } else { doc.image() };
    let new = engine::fill::flood(image, None, pixel, tools.wand_mode, tools.wand_tolerance);
    let Some(new) = new else {
        return;
    };
    let new = if tools.feather > 0.0 { new.feathered(tools.feather) } else { Some(new) };
    let mask = Mask::combine(doc.selection().map(|s| &**s), new, how);
    doc.set_selection("Magic Wand", mask);
}

/// The colour to look for, and the side with the paint to put in its place.
fn replacement(tools: &ToolState, button: PointerButton) -> ([u8; 3], usize) {
    if button == PointerButton::Primary { (tools.background, 0) } else { (tools.foreground, 1) }
}

fn combine_mode(modifiers: egui::Modifiers) -> Combine {
    if modifiers.shift {
        Combine::Add
    } else if modifiers.command {
        Combine::Subtract
    } else {
        Combine::Replace
    }
}

/// Converts between image pixels and interface points.
#[derive(Clone, Copy)]
pub struct Transform {
    pub origin: Pos2,
    /// Points per pixel.
    pub scale: f32,
}

impl Transform {
    pub fn to_image(self, p: Pos2) -> [f32; 2] {
        ((p - self.origin) / self.scale).into()
    }
    pub fn point(self, p: [f32; 2]) -> Pos2 {
        self.origin + Vec2::from(p) * self.scale
    }
    pub fn to_screen(self, p: [i32; 2]) -> Pos2 {
        self.point(p.map(|v| v as f32))
    }
}
