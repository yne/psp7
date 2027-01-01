//! Choosing tools, and writing text.

use app::App;
use app::tools::Tool;
use eframe::egui::{Event, Key, Modifiers, PointerButton, pos2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use engine::layer::Kind;
use engine::text::{Align, CreateAs};
use engine::{Document, Image};

use crate::common::*;

fn add_font(h: &mut Harness<'_, App>) {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/fonts/LiberationSans-Regular.ttf");
    let text = &mut h.state_mut().tools.text;
    assert!(text.add_font(std::fs::read(path).unwrap()));
    text.choose("Liberation Sans");
}

/// A white image, and the Text tool with a font that is always there.
fn writer() -> Harness<'static, App> {
    let mut h = start();
    h.state_mut().add_image("white.png".into(), Image::new(500, 300, [255; 4]));
    h.state_mut().select_tool(Tool::Text);
    add_font(&mut h);
    h.run_steps(4);
    h
}

fn write(h: &mut Harness<'_, App>, text: &str) {
    h.event(Event::Text(text.into()));
    h.run_steps(3);
}

/// The area that is not white.
fn ink(h: &mut Harness<'_, App>) -> Option<(i32, i32, i32, i32)> {
    let image = (**doc(h).merged()).clone();
    let width = image.width() as i32;
    let dark = image.pixels().iter().enumerate().filter(|(_, p)| p[0] < 128 && p[3] > 0);
    let places = dark.map(|(i, _)| (i as i32 % width, i as i32 / width));
    places.fold(None, |area, (x, y)| {
        let (a, b, c, d) = area.unwrap_or((x, y, x, y));
        Some((a.min(x), b.min(y), c.max(x), d.max(y)))
    })
}

#[test]
fn every_tool_has_its_key() {
    let mut h = with_image();
    let mut keys = std::collections::HashSet::new();
    for tool in Tool::ALL {
        assert!(keys.insert(tool.key()), "{tool:?}");
        h.key_press(tool.key());
        h.run_steps(2);
        assert_eq!(h.state_mut().tools.tool, tool);
    }
    // Together with other keys they mean something else.
    h.state_mut().select_tool(Tool::Crop);
    h.key_press_modifiers(Modifiers::SHIFT, Key::D);
    h.key_press_modifiers(Modifiers::ALT, Key::B);
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.run_steps(2);
    assert_eq!(h.state_mut().tools.tool, Tool::Crop);
    // Not while painting, and not while typing.
    h.state_mut().select_tool(Tool::PaintBrush);
    let place = at(&mut h, A);
    h.hover_at(place);
    h.run_steps(1);
    button(&mut h, place, PointerButton::Primary, true, NONE);
    h.key_press(Key::E);
    h.run_steps(1);
    assert_eq!(h.state_mut().tools.tool, Tool::PaintBrush);
    button(&mut h, place, PointerButton::Primary, false, NONE);
    assert_eq!(undo_label(&mut h), Some("Paint Brush"));
    // The original's key for cropping to the selection.
    h.state_mut().select_tool(Tool::Selection);
    drag(&mut h, &[A, B], PointerButton::Primary, NONE);
    h.key_press_modifiers(Modifiers::SHIFT, Key::R);
    h.run_steps(2);
    assert_eq!(undo_label(&mut h), Some("Crop"));
}

#[test]
fn pointing_at_the_tool_shows_all_of_them() {
    let mut h = with_image();
    assert!(h.query_by_label("Eraser").is_none());
    let place = h.get_by_label("Tool: Paint Brush").rect().center();
    screenshot(&mut h, "no tool list");
    h.hover_at(place);
    h.run_steps(3);
    let names: Vec<_> = Tool::ALL.iter().filter(|t| h.query_by_label(t.name()).is_some()).collect();
    assert_eq!(names.len(), Tool::ALL.len());
    // It stays open on the way to a tool, which tells its key.
    let eraser = h.get_by_label("Eraser").rect().center();
    for i in 1..=8 {
        h.hover_at(place + (eraser - place) * (i as f32 / 8.0));
        h.run_steps(1);
    }
    h.run_steps(40);
    screenshot(&mut h, "tool list");
    h.get_by_label("Eraser (E)");
    let before = pixels(&mut h);
    button(&mut h, eraser, PointerButton::Primary, true, NONE);
    button(&mut h, eraser, PointerButton::Primary, false, NONE);
    h.run_steps(2);
    assert_eq!(h.state_mut().tools.tool, Tool::Eraser);
    assert!(h.query_by_label("Airbrush").is_none());
    // The image below is not touched.
    assert_eq!(pixels(&mut h), before);

    let place = h.get_by_label("Tool: Eraser").rect().center();
    h.hover_at(place);
    h.run_steps(2);
    assert!(h.query_by_label("Airbrush").is_some());
    h.hover_at(pos2(700.0, 500.0));
    h.run_steps(2);
    assert!(h.query_by_label("Airbrush").is_none());
}

#[test]
fn text_is_shown_while_it_is_typed() {
    let mut h = writer();
    h.state_mut().tools.foreground = [0, 0, 0];
    tap(&mut h, pos2(100.0, 150.0), NONE);
    screenshot(&mut h, "text empty");
    assert_eq!(undo_label(&mut h), None);
    // Letters are typed instead of choosing tools.
    h.key_press(Key::B);
    write(&mut h, "Hbig");
    assert_eq!(h.state_mut().tools.tool, Tool::Text);
    let (left, top, right, bottom) = ink(&mut h).unwrap();
    assert!((100..110).contains(&left) && right > 170, "{left} {right}");
    assert!((110..120).contains(&top) && (150..165).contains(&bottom), "{top} {bottom}");
    screenshot(&mut h, "text typed");

    // Options change it at once, and typing goes on afterwards.
    click(&mut h, "Bold");
    assert!(h.state_mut().tools.text.style.bold);
    let bold = ink(&mut h).unwrap();
    assert!(bold.2 >= right);
    write(&mut h, "!");
    assert!(ink(&mut h).unwrap().2 > bold.2);

    // Dragging it moves it.
    let before = ink(&mut h).unwrap();
    drag(&mut h, &[pos2(110.0, 135.0), pos2(150.0, 175.0)], PointerButton::Primary, NONE);
    let after = ink(&mut h).unwrap();
    assert_eq!((after.0 - before.0, after.1 - before.1), (40, 40));
    screenshot(&mut h, "text moved");

    click(&mut h, "OK");
    assert_eq!(undo_label(&mut h), Some("Text"));
    assert!(doc(&mut h).is_floating());
    assert_eq!(ink(&mut h).unwrap(), after);
    screenshot(&mut h, "text floating");
    // It can still be moved.
    drag(&mut h, &[pos2(147.0, 175.0), pos2(127.0, 175.0)], PointerButton::Primary, NONE);
    assert_eq!(ink(&mut h).unwrap().0, after.0 - 20);
    for _ in 0..2 {
        h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        h.run_steps(2);
    }
    assert_eq!((ink(&mut h), undo_label(&mut h)), (None, None));
}

#[test]
fn text_can_be_cancelled_or_become_something_else() {
    let mut h = writer();
    let place = pos2(200.0, 150.0);
    tap(&mut h, place, NONE);
    write(&mut h, "Hello");
    assert!(ink(&mut h).is_some());
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert!(ink(&mut h).is_none() && undo_label(&mut h).is_none());
    assert_eq!(doc(&mut h).state().layers.len(), 1);

    // A new layer, confirmed with the keyboard.
    h.state_mut().tools.text.create = CreateAs::Layer;
    h.state_mut().tools.text.style.align = Align::Center;
    tap(&mut h, place, NONE);
    write(&mut h, "Hello");
    h.key_press(Key::Enter);
    h.run_steps(1);
    write(&mut h, "World");
    h.key_press_modifiers(Modifiers::COMMAND, Key::Enter);
    h.run_steps(3);
    screenshot(&mut h, "text layer");
    assert!(h.query_by_label("OK").is_none());
    let (left, _, right, _) = ink(&mut h).unwrap();
    assert!((left + right - 400).abs() < 10, "{left} {right}");
    assert_eq!(doc(&mut h).state().layers.len(), 2);
    assert_eq!(doc(&mut h).layer().kind, Kind::Raster);

    // Clicking somewhere else finishes one text and starts the next one.
    h.state_mut().tools.text.create = CreateAs::Selection;
    tap(&mut h, pos2(60.0, 60.0), NONE);
    write(&mut h, "One");
    tap(&mut h, pos2(60.0, 280.0), NONE);
    assert_eq!(undo_label(&mut h), Some("Text"));
    let first = doc(&mut h).selection().unwrap().bounds();
    screenshot(&mut h, "text selection");
    // So does another tool.
    write(&mut h, "Two");
    h.state_mut().select_tool(Tool::PaintBrush);
    h.run_steps(3);
    let second = doc(&mut h).selection().unwrap().bounds();
    assert!(first.y1 <= 62 && second.y0 > 200, "{first:?} {second:?}");
    assert_eq!(doc(&mut h).state().layers.len(), 2);
}

#[test]
fn menus_finish_the_text_first() {
    let mut h = writer();
    h.state_mut().tools.background = [255, 255, 255];
    tap(&mut h, pos2(100.0, 150.0), NONE);
    write(&mut h, "Hello");
    let before = ink(&mut h).unwrap();
    menu(&mut h, &["Edit", "Undo"]);
    assert!(ink(&mut h).is_none());
    tap(&mut h, pos2(100.0, 150.0), NONE);
    write(&mut h, "Hello");
    choose(&mut h, &["Layers", "Merge", "Merge All (Flatten)"]);
    assert_eq!(doc(&mut h).state().layers.len(), 1);
    assert_eq!(ink(&mut h).unwrap(), before);
    assert_eq!(undo_label(&mut h), Some("Merge All"));
}

#[test]
fn text_on_other_kinds_of_images() {
    let mut h = writer();
    // Without transparency, and with a vector layer that has no pixels.
    let photo = Document::opaque(Image::new(400, 300, [255; 4]));
    h.state_mut().add_document("photo.jpg".into(), photo);
    h.run_steps(3);
    tap(&mut h, pos2(50.0, 150.0), NONE);
    write(&mut h, "Photo");
    h.state_mut().select_tool(Tool::Selection);
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::D);
    h.run_steps(2);
    assert!(!doc(&mut h).is_floating() && ink(&mut h).is_some());
    assert_eq!(doc(&mut h).layer().kind, Kind::Background);
    h.state_mut().select_tool(Tool::Text);
    choose(&mut h, &["Layers", "New Vector Layer"]);
    tap(&mut h, pos2(50.0, 250.0), NONE);
    assert!(h.query_by_label_contains("Vector layers have no pixels").is_some());
}

fn open_fonts(h: &mut Harness<'_, App>) {
    let boxes = h.query_all_by_role(eframe::egui::Role::ComboBox);
    let font = boxes.min_by_key(|n| n.rect().left() as i32);
    font.unwrap().click();
    h.run_steps(3);
    h.get_by_label("Load Font File…");
}

#[test]
fn fonts_can_be_searched() {
    let mut h = writer();
    tap(&mut h, pos2(100.0, 150.0), NONE);
    write(&mut h, "a");
    let width = ink(&mut h).unwrap().2;
    open_fonts(&mut h);
    screenshot(&mut h, "font list");
    // Closing the list does not give up the text.
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert!(h.query_by_label("Load Font File…").is_none());
    write(&mut h, "bc");
    assert!(ink(&mut h).unwrap().2 > width);

    open_fonts(&mut h);
    write(&mut h, "liberation sa");
    screenshot(&mut h, "font search");
    h.query_all_by_label("Liberation Sans").last().unwrap().click();
    h.run_steps(3);
    assert_eq!(h.state_mut().tools.text.style.family, "Liberation Sans");
    assert!(h.query_by_label("Load Font File…").is_none());
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert!(ink(&mut h).is_none());
}

#[test]
fn installed_fonts_are_found() {
    let mut h = start();
    // Like the real program, for what is typed into the box.
    let provider = egui_system_font_provider::SystemFontProvider::new();
    h.ctx.add_font_provider(std::sync::Arc::new(provider));
    h.state_mut().add_image("white.png".into(), Image::new(700, 300, [255; 4]));
    h.state_mut().select_tool(Tool::Text);
    wait(&mut h, |app| !app.tools.text.families().is_empty());
    let options = &mut h.state_mut().tools.text;
    assert!(options.families().contains(&options.style.family));
    (options.style.italic, options.style.outline) = (true, 2.0);
    options.style.underline = true;
    h.state_mut().tools.background = [255, 160, 0];
    tap(&mut h, pos2(30.0, 100.0), NONE);
    // Characters that the font does not have come from others.
    write(&mut h, "Grüße ΔЖ שלום مرحبا\n你好 😀 fine");
    assert!(ink(&mut h).unwrap().2 > 250);
    screenshot(&mut h, "text scripts");
    open_fonts(&mut h);
    screenshot(&mut h, "installed fonts");
}
