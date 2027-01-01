//! The before/after pair of small views used by dialogs.

use eframe::egui::{
    Align, Button, Color32, ColorImage, Label, Layout, Pos2, Rect, Sense, Stroke, StrokeKind,
    TextStyle, TextWrapMode, TextureHandle, TextureOptions, Ui, UiBuilder, Vec2, WidgetText, pos2,
    vec2,
};
use engine::{Image, Rgba};

use crate::preferences::{bench, squares};

/// Side of each view in screen pixels.
const SIDE: f32 = 230.0;
const ZOOMS: [f32; 6] = [1.0, 2.0, 3.0, 4.0, 6.0, 8.0];

pub struct Preview {
    /// Image position in the middle of the views.
    center: Vec2,
    zoom: usize,
    before: Option<TextureHandle>,
    after: Option<TextureHandle>,
    /// What `before` currently shows.
    shown: Option<engine::Rect>,
}

impl Preview {
    pub fn new(center: [f32; 2]) -> Self {
        Self { center: center.into(), zoom: 0, before: None, after: None, shown: None }
    }

    /// Part of the image that is visible.
    fn region(&self, image: &Image) -> engine::Rect {
        let side = (SIDE / ZOOMS[self.zoom]) as i32;
        let start = |center: f32, size: u32| {
            ((center - side as f32 / 2.0) as i32).min(size as i32 - side).max(0)
        };
        let (x, y) = (start(self.center.x, image.width()), start(self.center.y, image.height()));
        engine::Rect::new(x, y, x + side, y + side).intersect(image.bounds())
    }

    /// `changed` tells that the result differs from the last call. `render`
    /// provides the processed pixels of a region, or `None` if not ready. `notes` are
    /// shown below the views. What comes before a colon is left out if space is short.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        image: &Image,
        changed: bool,
        notes: [&str; 2],
        render: impl FnOnce(engine::Rect) -> Option<Vec<Rgba>>,
    ) {
        let scale = ZOOMS[self.zoom] / ui.pixels_per_point();
        let size = Vec2::splat(SIDE / ui.pixels_per_point());
        let mut places = [Rect::NOTHING; 2];
        ui.horizontal(|ui| {
            for place in &mut places {
                let (rect, response) = ui.allocate_exact_size(size, Sense::drag());
                let limit = vec2(image.width() as f32, image.height() as f32);
                self.center =
                    (self.center - response.drag_delta() / scale).clamp(Vec2::ZERO, limit);
                response.on_hover_text("Drag to see other parts of the image");
                *place = rect;
            }
        });

        let region = self.region(image);
        if self.shown != Some(region) {
            self.shown = Some(region);
            set(ui, &mut self.before, region, image.crop(region).pixels());
            // Never show the old part of the image next to the new one.
            self.after = None;
        }
        if (changed || self.after.is_none())
            && let Some(pixels) = render(region)
        {
            set(ui, &mut self.after, region, &pixels);
        }

        for (place, texture) in places.into_iter().zip([&self.before, &self.after]) {
            let painter = ui.painter_at(place);
            painter.rect_filled(place, 0, bench(ui.ctx()));
            if let Some(texture) = texture {
                let size = vec2(region.width() as f32, region.height() as f32) * scale;
                let min = place.min + ((place.size() - size) / 2.0).max(Vec2::ZERO);
                let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
                painter.image(texture.id(), Rect::from_min_size(min, size), uv, Color32::WHITE);
            }
            let line = Stroke::new(1.0, Color32::from_gray(90));
            painter.rect_stroke(place, 0, line, StrokeKind::Inside);
        }
        self.zoom_row(ui, places[0].union(places[1]).width(), notes);
    }

    /// The zoom in the middle, with a note on both sides.
    fn zoom_row(&mut self, ui: &mut Ui, width: f32, notes: [&str; 2]) {
        let side = ui.text_style_height(&TextStyle::Body) + 2.0;
        let (row, _) = ui.allocate_exact_size(vec2(width, side), Sense::hover());
        let part = |from: f32, width: f32| {
            Rect::from_center_size(row.center() + vec2(from * side, 0.0), vec2(width * side, side))
        };
        let button = |text| Button::new(text).small();
        if ui.put(part(-1.5, 1.0), button("−")).on_hover_text("Zoom out").clicked() {
            self.zoom = self.zoom.saturating_sub(1);
        }
        ui.put(part(0.0, 2.0), Label::new(format!("{}:1", ZOOMS[self.zoom])));
        if ui.put(part(1.5, 1.0), button("+")).on_hover_text("Zoom in").clicked() {
            self.zoom = (self.zoom + 1).min(ZOOMS.len() - 1);
        }

        let space = (width - 4.0 * side) / 2.0 - ui.spacing().item_spacing.x;
        let sides = [
            (row.with_max_x(row.min.x + space), Layout::left_to_right(Align::Center)),
            (row.with_min_x(row.max.x - space), Layout::right_to_left(Align::Center)),
        ];
        for (note, (rect, layout)) in notes.into_iter().zip(sides) {
            let text = WidgetText::from(note);
            let full = text.into_galley(ui, Some(TextWrapMode::Extend), space, TextStyle::Body);
            let fits = full.size().x <= space;
            let short = note.split_once(": ").map_or(note, |(_, value)| value);
            ui.scope_builder(UiBuilder::new().max_rect(rect).layout(layout), |ui| {
                ui.add(Label::new(if fits { note } else { short }).truncate());
            });
        }
    }
}

fn set(ui: &Ui, texture: &mut Option<TextureHandle>, r: engine::Rect, pixels: &[Rgba]) {
    let squares = squares(ui.ctx()).map(|c| c.to_array());
    let colors = pixels.iter().enumerate().map(|(i, p)| {
        let (x, y) = (i as i32 % r.width() + r.x0, i as i32 / r.width() + r.y0);
        let square = squares[((x / 8 + y / 8) % 2) as usize];
        let [r, g, b, _] = engine::raster::over(square, *p, 255);
        Color32::from_rgb(r, g, b)
    });
    let image = ColorImage::new([r.width() as usize, r.height() as usize], colors.collect());
    match texture {
        Some(texture) => texture.set(image, TextureOptions::NEAREST),
        None => *texture = Some(ui.ctx().load_texture("preview", image, TextureOptions::NEAREST)),
    }
}
