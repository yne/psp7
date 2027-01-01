//! The pictures in the menus. `icons.txt` describes them.

use std::collections::HashMap;
use std::sync::LazyLock;

use eframe::egui::epaint::{Hsva, Mesh, Vertex, WHITE_UV};
use eframe::egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2, pos2, vec2};
use engine::arrange::{Matte, Model, Move, Show};

use crate::actions::{Action, Depth};
use crate::clipboard::PasteAs;

/// Side of the grid that the pictures are made for.
const GRID: f32 = 16.0;

struct Part {
    kind: char,
    colors: [char; 2],
    numbers: Vec<f32>,
    /// What to repeat here, for `@`.
    name: &'static str,
}

static ICONS: LazyLock<HashMap<&'static str, Vec<Part>>> = LazyLock::new(|| {
    let lines = include_str!("icons.txt").lines().filter(|l| !l.starts_with('#'));
    let icon = |line: &'static str| {
        let (name, parts) = line.split_once(" = ")?;
        Some((name, parts.split("; ").filter_map(part).collect()))
    };
    lines.filter_map(icon).collect()
});

fn part(text: &'static str) -> Option<Part> {
    let text = text.trim();
    let kind = text.chars().next()?;
    let (mut colors, mut name) = (['k'; 2], "");
    let start = text.find(|c: char| c.is_ascii_digit() || c == '-')?;
    let (head, numbers) = text.split_at(start);
    if kind == '@' {
        name = head[1..].trim();
    } else {
        for (i, c) in head.chars().skip(1).filter(|c| *c != ' ').take(2).enumerate() {
            colors[i] = c;
        }
    }
    let numbers = numbers.split_whitespace().map(|n| n.parse().ok()).collect::<Option<_>>()?;
    Some(Part { kind, colors, numbers, name })
}

/// `ink` is the colour of the text.
fn color(letter: char, ink: Color32) -> Color32 {
    let (r, g, b) = match letter {
        'K' => (0, 0, 0),
        'w' => (255, 255, 255),
        's' => (192, 196, 204),
        'd' => (120, 124, 132),
        'r' => (224, 40, 40),
        'g' => (40, 170, 60),
        'b' => (50, 100, 225),
        'n' => (30, 45, 110),
        'c' => (100, 205, 240),
        't' => (20, 140, 150),
        'm' => (225, 60, 190),
        'v' => (130, 70, 200),
        'y' => (255, 222, 60),
        'a' => (240, 160, 20),
        'o' => (240, 212, 130),
        'e' => (150, 125, 50),
        'p' => (176, 128, 84),
        _ => return ink,
    };
    Color32::from_rgb(r, g, b)
}

/// Everything that stays the same within a picture.
struct Pen<'a> {
    painter: &'a Painter,
    ink: Color32,
    opacity: f32,
    /// Points per unit of the whole picture, for the lines.
    scale: f32,
}

/// Draws a picture. Those of entries that cannot be used are fainter.
pub fn draw(painter: &Painter, name: &str, rect: Rect, ink: Color32, enabled: bool) {
    let scale = rect.width() / GRID;
    let pen = Pen { painter, ink, opacity: if enabled { 1.0 } else { 0.35 }, scale };
    pen.draw(name, rect.min, scale);
}

impl Pen<'_> {
    fn color(&self, letter: char) -> Color32 {
        // What is not enabled has a fainter ink already.
        let color = color(letter, self.ink);
        if color == self.ink { color } else { color.gamma_multiply(self.opacity) }
    }

    fn draw(&self, name: &str, origin: Pos2, scale: f32) {
        for part in ICONS.get(name).into_iter().flatten() {
            self.part(part, origin, scale);
        }
    }

    fn part(&self, part: &Part, origin: Pos2, scale: f32) {
        let n = &part.numbers;
        let at = |x: f32, y: f32| origin + vec2(x, y) * scale;
        if part.kind == '@' {
            let [x, y, size] = n[..] else { return };
            return self.draw(part.name, at(x, y), scale * size / GRID);
        }
        let fill = self.color(part.colors[0]);
        let line = Stroke::new(self.scale.max(0.9), fill);
        let thick = Stroke::new(1.9 * scale.max(0.4), fill);
        let edge = Stroke::new((0.8 * self.scale).max(0.7), self.color('k'));
        let (pairs, _) = n.as_chunks::<2>();
        let points = || pairs.iter().map(|[x, y]| at(*x, *y)).collect::<Vec<_>>();
        let rect = || Rect::from_min_max(at(n[0], n[1]), at(n[2], n[3]));
        let p = self.painter;
        match part.kind {
            'F' => drop(p.add(Shape::convex_polygon(points(), fill, Stroke::NONE))),
            'B' => drop(p.add(Shape::convex_polygon(points(), fill, edge))),
            'L' => drop(p.add(Shape::line(points(), line))),
            'T' => drop(p.add(Shape::line(points(), thick))),
            'S' => drop(p.rect_filled(rect(), 0, fill)),
            'R' => drop(p.rect(rect(), 0, fill, edge, StrokeKind::Middle)),
            'N' => drop(p.rect_stroke(rect(), 0, line, StrokeKind::Middle)),
            'D' => drop(p.circle_filled(at(n[0], n[1]), n[2] * scale, fill)),
            'Q' => drop(p.circle(at(n[0], n[1]), n[2] * scale, fill, edge)),
            'O' => drop(p.circle_stroke(at(n[0], n[1]), n[2] * scale, line)),
            'A' => {
                let steps = ((n[4] - n[3]).abs() / 15.0).ceil();
                let point = |i: u32| {
                    let angle = (n[3] + (n[4] - n[3]) * i as f32 / steps).to_radians();
                    at(n[0], n[1]) + Vec2::angled(angle) * n[2] * scale
                };
                p.add(Shape::line((0..=steps as u32).map(point).collect(), line));
            }
            'V' | 'Z' => {
                let (from, to) = (at(n[0], n[1]), at(n[2], n[3]));
                let way = (to - from).normalized() * 3.2 * scale;
                let side = way.rot90() * 0.75;
                let head = |tip: Pos2, way: Vec2| {
                    let points = vec![tip, tip - way + side, tip - way - side];
                    p.add(Shape::convex_polygon(points, fill, Stroke::NONE));
                };
                head(to, way);
                let start = if part.kind == 'Z' {
                    head(from, -way);
                    from + way
                } else {
                    from
                };
                p.line_segment([start, to - way], line);
            }
            'M' => {
                let r = rect();
                let corners =
                    [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
                p.extend(Shape::dashed_line(&corners, line, 2.2 * scale, 1.4 * scale));
            }
            'G' | 'H' => {
                let r = rect();
                let last = self.color(part.colors[1]);
                let (right, bottom) = if part.kind == 'G' { (last, fill) } else { (fill, last) };
                let mut mesh = Mesh::default();
                mesh.colored_vertex(r.left_top(), fill);
                mesh.colored_vertex(r.right_top(), right);
                mesh.colored_vertex(r.right_bottom(), last);
                mesh.colored_vertex(r.left_bottom(), bottom);
                mesh.add_triangle(0, 1, 2);
                mesh.add_triangle(0, 2, 3);
                p.add(mesh);
            }
            'W' => {
                let center = at(n[0], n[1]);
                let mut mesh = Mesh::default();
                mesh.colored_vertex(center, Color32::WHITE.gamma_multiply(self.opacity));
                for i in 0..=24 {
                    let hue = (i % 24) as f32 / 24.0;
                    let pos = center + Vec2::angled(hue * std::f32::consts::TAU) * n[2] * scale;
                    let color = Color32::from(Hsva::new(hue, 0.9, 0.95, 1.0));
                    let color = color.gamma_multiply(self.opacity);
                    mesh.vertices.push(Vertex { pos, uv: WHITE_UV, color });
                    if i > 0 {
                        mesh.add_triangle(0, i, i + 1);
                    }
                }
                p.add(mesh);
                p.circle_stroke(center, n[2] * scale, edge);
            }
            _ => {}
        }
    }
}

/// The name of the picture of a menu entry.
pub fn name(action: Action) -> &'static str {
    match action {
        Action::Filter(f) | Action::NewAdjustment(f) => f.name,
        Action::New => "New",
        Action::Open => "Open",
        Action::Save => "Save",
        Action::SaveAs => "Save As",
        Action::Close => "Close",
        Action::Exit => "Exit",
        Action::Undo => "Undo",
        Action::Redo => "Redo",
        Action::Repeat => "Repeat",
        Action::History => "History",
        Action::Cut => "Cut",
        Action::Copy => "Copy",
        Action::CopyMerged => "Copy Merged",
        Action::Paste(how) => match how {
            PasteAs::NewImage => "Paste New Image",
            PasteAs::NewLayer => "Paste New Layer",
            PasteAs::NewSelection => "Paste New Selection",
            PasteAs::Transparent => "Paste Transparent",
            PasteAs::Into => "Paste Into",
        },
        Action::Clear => "Clear",
        Action::EmptyClipboard => "Empty Clipboard",
        Action::EmptyHistory => "Empty History",
        Action::Preferences => "Preferences",
        Action::About => "About",
        Action::ZoomIn => "Zoom In",
        Action::ZoomOut => "Zoom Out",
        Action::ActualSize => "Actual Size",
        Action::Fit => "Fit",
        Action::StatusBar => "Status Bar",
        Action::Rulers => "Rulers",
        Action::Grid => "Grid",
        Action::Guides => "Guides",
        Action::GridOptions => "Grid Options",
        Action::SnapToGrid => "Snap To Grid",
        Action::SnapToGuides => "Snap To Guides",
        Action::Flip => "Flip",
        Action::Mirror => "Mirror",
        Action::Rotate => "Rotate",
        Action::CropToSelection => "Crop",
        Action::CanvasSize => "Canvas Size",
        Action::Resize => "Resize",
        Action::Arithmetic => "Arithmetic",
        Action::Browser => "Effect Browser",
        Action::Split(Model::Rgb) => "Split RGB",
        Action::Split(Model::Hsl) => "Split HSL",
        Action::Split(Model::Cmyk) => "Split CMYK",
        Action::Combine(Model::Rgb) => "Combine RGB",
        Action::Combine(Model::Hsl) => "Combine HSL",
        Action::Combine(Model::Cmyk) => "Combine CMYK",
        Action::EditPalette => "Edit Palette",
        Action::LoadPalette => "Load Palette",
        Action::SavePalette => "Save Palette",
        Action::PaletteTransparency => "Palette Transparency",
        Action::ViewPaletteTransparency => "View Palette Transparency",
        Action::CountColors => "Count Colors",
        Action::Decrease(depth) => match depth {
            Depth::Two => "Decrease 2",
            Depth::Sixteen => "Decrease 16",
            Depth::Palette => "Decrease 256",
            Depth::Bits15 => "Decrease 32K",
            Depth::Bits16 => "Decrease 64K",
            Depth::Any => "Decrease Any",
        },
        Action::Increase(Some(16)) => "Increase 16",
        Action::Increase(Some(_)) => "Increase 256",
        Action::Increase(None) => "Increase 16M",
        Action::NewRasterLayer => "New Raster Layer",
        Action::NewVectorLayer => "New Vector Layer",
        Action::DuplicateLayer => "Duplicate Layer",
        Action::DeleteLayer => "Delete Layer",
        Action::LayerProperties => "Layer Properties",
        Action::Defringe | Action::RemoveMatte(Matte::Defringe(_)) => "Defringe",
        Action::RemoveMatte(Matte::Black) => "Remove Black Matte",
        Action::RemoveMatte(Matte::White) => "Remove White Matte",
        Action::Arrange(Move::Top) => "Bring to Top",
        Action::Arrange(Move::Up) => "Move Up",
        Action::Arrange(Move::Down) => "Move Down",
        Action::Arrange(Move::Bottom) => "Send to Bottom",
        Action::ShowLayers(what) => match what {
            Show::CurrentOnly => "Current Only",
            Show::All => "All",
            Show::None => "None",
            Show::Invert => "Invert",
            Show::ShowGroup => "Show Group",
            Show::HideGroup => "Hide Group",
        },
        Action::MergeAll => "Merge All",
        Action::MergeVisible => "Merge Visible",
        Action::ConvertToRaster => "Convert to Raster",
        Action::Promote => "Promote",
        Action::ActivateLayer(_) => "",
        Action::SelectAll => "Select All",
        Action::SelectNone => "Select None",
        Action::InvertSelection => "Invert Selection",
        Action::Float => "Float",
        Action::Defloat => "Defloat",
        Action::NextImage => "Next Image",
    }
}

/// Draws all pictures side by side, to look at them.
pub fn overview(painter: &Painter, area: Rect, side: f32, ink: Color32) {
    let names = include_str!("icons.txt").lines().filter(|l| !l.starts_with('#'));
    let names = names.filter_map(|l| l.split_once(" = ")).map(|(name, _)| name);
    let step = side * 1.25;
    let columns = (area.width() / step) as usize;
    for (i, name) in names.enumerate() {
        let at = pos2((i % columns) as f32, (i / columns) as f32).to_vec2() * step;
        draw(painter, name, Rect::from_min_size(area.min + at, Vec2::splat(side)), ink, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::effects::{COLORS, EFFECTS, filters};

    #[test]
    fn every_picture_is_complete() {
        let text =
            include_str!("icons.txt").lines().filter(|l| !l.starts_with('#') && !l.is_empty());
        for line in text.clone() {
            let (name, parts) = line.split_once(" = ").unwrap_or_else(|| panic!("{line}"));
            for text in parts.split(';') {
                let part = part(text).unwrap_or_else(|| panic!("{name}: {text}"));
                let count = part.numbers.len();
                let ok = match part.kind {
                    '@' => count == 3 && ICONS.contains_key(part.name),
                    'F' | 'B' => count >= 6 && count.is_multiple_of(2),
                    'L' | 'T' => count >= 4 && count.is_multiple_of(2),
                    'S' | 'R' | 'N' | 'V' | 'Z' | 'M' | 'G' | 'H' => count == 4,
                    'D' | 'Q' | 'O' | 'W' => count == 3,
                    'A' => count == 5,
                    _ => false,
                };
                assert!(ok, "{name}: {text}");
            }
        }
        assert_eq!(text.count(), ICONS.len(), "a name is used twice");
    }

    #[test]
    fn every_entry_has_a_picture() {
        let filters = [filters(EFFECTS), filters(COLORS)].concat().into_iter().map(Action::Filter);
        let shortcuts = crate::actions::SHORTCUTS.iter().map(|(action, _)| *action);
        let paste = PasteAs::ALL.map(Action::Paste);
        let others = Model::ALL.iter().flat_map(|m| [Action::Split(*m), Action::Combine(*m)]);
        for action in filters.chain(shortcuts).chain(paste).chain(others) {
            assert!(ICONS.contains_key(name(action)), "{action:?}");
        }
        // The same for all those that are spelled out above.
        let source = include_str!("icons.rs").split("pub fn name(").nth(1).unwrap();
        let source = source.split("\n}\n").next().unwrap();
        for name in source.split("=> \"").skip(1).map(|s| s.split('"').next().unwrap()) {
            assert!(name.is_empty() || ICONS.contains_key(name), "{name}");
        }
    }
}
