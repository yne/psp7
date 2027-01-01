//! The tools that select, change shapes and erase.

use app::tools::{Lasso, Tool};
use eframe::egui::{Event, Key, Modifiers, PointerButton, pos2, vec2};
use egui_kittest::kittest::Queryable as _;
use engine::fill::MatchMode;
use engine::{Document, Image, Rgba};

use crate::common::*;

const RED: Rgba = [255, 0, 0, 255];
const BLUE: Rgba = [0, 0, 255, 255];
const CLEAR: u8 = 0;

/// A blue image with a red square from 50 to 100.
fn square() -> Image {
    let mut image = Image::new(300, 200, BLUE);
    (50..100).for_each(|y| (50..100).for_each(|x| image.set(x, y, RED)));
    image
}

fn count(image: &Image, f: impl Fn(&Rgba) -> bool) -> usize {
    image.pixels().iter().filter(|p| f(p)).count()
}

#[test]
fn deleting_leaves_transparency() {
    let mut h = with_image();
    h.state_mut().select_tool(Tool::Selection);
    drag(&mut h, &[A, B], PointerButton::Primary, NONE);
    let before = pixels(&mut h);
    h.key_press(Key::Delete);
    h.run_steps(2);
    let after = pixels(&mut h);
    screenshot(&mut h, "deleted");
    assert_eq!(after.get(200, 150).unwrap()[3], CLEAR);
    assert_eq!(after.get(100, 150), before.get(100, 150));
    assert_eq!(undo_label(&mut h), Some("Clear"));

    // Images without transparency show the background colour instead.
    h.state_mut().add_document("photo.jpg".into(), Document::opaque(square()));
    h.state_mut().tools.background = [1, 2, 3];
    h.run_steps(3);
    drag(&mut h, &[pos2(10.0, 10.0), pos2(30.0, 40.0)], PointerButton::Primary, NONE);
    h.key_press(Key::Delete);
    h.run_steps(2);
    assert_eq!(count(&pixels(&mut h), |p| *p == [1, 2, 3, 255]), 20 * 30);
}

#[test]
fn slow_frames_only_paint_while_the_button_is_down() {
    let mut h = with_image();
    h.state_mut().select_tool(Tool::Eraser);
    h.state_mut().tools.eraser = hard_brush(5);
    h.run_steps(1);
    let at = [50.0, 100.0, 200.0, 300.0].map(|x| at(&mut h, pos2(x, 100.0)));
    let button = |n: usize, pressed| {
        let (button, modifiers) = (PointerButton::Primary, NONE);
        Event::PointerButton { pos: at[n], button, pressed, modifiers }
    };
    let moved = |n: usize| Event::PointerMoved(at[n]);
    h.hover_at(at[0]);
    h.run_steps(1);
    // All of this within one frame.
    let events = [moved(0), moved(1), button(1, true), moved(2), button(2, false), moved(3)];
    h.input_mut().events.extend(events);
    h.run_steps(3);
    let after = pixels(&mut h);
    let erased = [75, 150, 250].map(|x| after.get(x, 100).unwrap()[3] == CLEAR);
    assert_eq!(erased, [false, true, false]);
}

#[test]
fn eraser_works_in_both_directions() {
    let mut h = with_image();
    let before = pixels(&mut h);
    h.state_mut().select_tool(Tool::Eraser);
    h.state_mut().tools.eraser = hard_brush(21);
    drag(&mut h, &[A, B], PointerButton::Primary, NONE);
    screenshot(&mut h, "eraser");
    assert_eq!(undo_label(&mut h), Some("Eraser"));
    let holes = |i: &Image| count(i, |p| p[3] == 0);
    assert!(holes(&pixels(&mut h)) > holes(&before) + 3000);
    drag(&mut h, &[A, B], PointerButton::Secondary, NONE);
    assert_eq!(pixels(&mut h), before);
}

#[test]
fn airbrush_sprays_while_held() {
    let mut h = with_image();
    h.state_mut().select_tool(Tool::Airbrush);
    h.state_mut().tools.foreground = [255, 255, 255];
    h.state_mut().tools.airbrush.opacity = 5;
    h.run_steps(1);
    let place = at(&mut h, A);
    h.hover_at(place);
    h.run_steps(1);
    let mut results = Vec::new();
    for frames in [2, 30] {
        button(&mut h, place, PointerButton::Primary, true, NONE);
        h.run_steps(frames);
        button(&mut h, place, PointerButton::Primary, false, NONE);
        assert_eq!(undo_label(&mut h), Some("Airbrush"));
        results.push(pixels(&mut h).get(150, 110).unwrap()[0]);
        h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        h.run_steps(2);
    }
    assert!(results[1] > results[0] + 40, "{results:?}");
}

#[test]
fn wand_selects_and_moves() {
    let mut h = start();
    h.state_mut().add_image("square.png".into(), square());
    h.run_steps(3);
    h.state_mut().select_tool(Tool::MagicWand);
    tap(&mut h, pos2(70.0, 70.0), NONE);
    let b = doc(&mut h).selection().unwrap().bounds();
    assert_eq!((b.x0, b.y0, b.x1, b.y1), (50, 50, 100, 100));
    // Dragging the selection takes the pixels along, and leaves a hole.
    drag(
        &mut h,
        &[pos2(70.0, 70.0), pos2(90.0, 80.0), pos2(170.0, 80.0)],
        PointerButton::Primary,
        NONE,
    );
    assert_eq!(undo_label(&mut h), Some("Move Selection"));
    assert!(doc(&mut h).is_floating());
    screenshot(&mut h, "moved");
    let merged = (**doc(&mut h).merged()).clone();
    assert_eq!((merged.get(150, 60), merged.get(199, 109)), (Some(RED), Some(RED)));
    assert_eq!(count(&merged, |p| p[3] == 0), 50 * 50);
    // Shift adds what is around it.
    tap(&mut h, pos2(10.0, 10.0), Modifiers::SHIFT);
    assert!(!doc(&mut h).is_floating());
    let b = doc(&mut h).selection().unwrap().bounds();
    assert_eq!((b.width(), b.height()), (300, 200));
    assert_eq!(doc(&mut h).image().get(160, 70), Some(RED));
}

#[test]
fn freehand_selections() {
    let mut h = with_image();
    h.state_mut().select_tool(Tool::Freehand);
    h.state_mut().tools.antialias = false;
    let (a, b, c) = (pos2(100.0, 100.0), pos2(300.0, 100.0), pos2(100.0, 300.0));
    let size = |h: &mut _| {
        let mask = doc(h).selection().unwrap().clone();
        let inside = (0..360).flat_map(|y| (0..500).map(move |x| (x, y)));
        inside.filter(|(x, y)| mask.get(*x, *y) > 0).count() as i32
    };
    drag(&mut h, &[a, b, c], PointerButton::Primary, NONE);
    assert!((size(&mut h) - 20_000).abs() < 400);
    h.key_press_modifiers(Modifiers::COMMAND, Key::D);
    h.run_steps(2);

    // The same with single clicks, the last of which is a double click.
    h.state_mut().tools.lasso = Lasso::PointToPoint;
    tap(&mut h, a, NONE);
    let place = at(&mut h, pos2(200.0, 180.0));
    tap(&mut h, b, NONE);
    h.hover_at(place);
    h.run_steps(2);
    screenshot(&mut h, "point to point");
    assert!(doc(&mut h).selection().is_none());
    double_tap(&mut h, c);
    assert!((size(&mut h) - 20_000).abs() < 400);

    // Escape gives up. Enter finishes.
    tap(&mut h, a, Modifiers::COMMAND);
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert!((size(&mut h) - 20_000).abs() < 400);

    // Smart edges follow the border of the square.
    h.state_mut().add_image("square.png".into(), square());
    h.state_mut().tools.lasso = Lasso::SmartEdge;
    h.run_steps(3);
    for p in [pos2(52.0, 53.0), pos2(98.0, 46.0), pos2(103.0, 98.0), pos2(47.0, 101.0)] {
        tap(&mut h, p, NONE);
    }
    tap(&mut h, pos2(51.0, 48.0), NONE);
    h.key_press(Key::Enter);
    h.run_steps(2);
    screenshot(&mut h, "smart edge");
    let b = doc(&mut h).selection().unwrap().bounds();
    let near = |v: i32, to: i32| (v - to).abs() <= 3;
    assert!(near(b.x0, 50) && near(b.y0, 50) && near(b.x1, 100) && near(b.y1, 100), "{b:?}");
}

#[test]
fn cropping() {
    let mut h = with_image();
    let before = pixels(&mut h);
    h.state_mut().select_tool(Tool::Crop);
    drag(&mut h, &[A, B], PointerButton::Primary, NONE);
    let crop = |h: &mut egui_kittest::Harness<'_, app::App>| h.state_mut().tools.crop.map(|c| c.1);
    assert_eq!(crop(&mut h), Some([150, 110, 280, 210]));
    // The left edge, a corner and the inside can be dragged.
    drag(&mut h, &[pos2(150.0, 160.0), pos2(100.0, 170.0)], PointerButton::Primary, NONE);
    drag(&mut h, &[pos2(280.0, 210.0), pos2(300.0, 250.0)], PointerButton::Primary, NONE);
    assert_eq!(crop(&mut h), Some([100, 110, 300, 250]));
    drag(&mut h, &[pos2(200.0, 200.0), pos2(190.0, 0.0)], PointerButton::Primary, NONE);
    assert_eq!(crop(&mut h), Some([90, 0, 290, 140]));
    enter(&mut h, "Right:", "250");
    assert_eq!(crop(&mut h), Some([90, 0, 250, 140]));
    screenshot(&mut h, "crop");
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert_eq!(crop(&mut h), None);

    drag(&mut h, &[A, B], PointerButton::Primary, NONE);
    double_tap(&mut h, pos2(200.0, 150.0));
    let after = pixels(&mut h);
    assert_eq!((after.width(), after.height()), (130, 100));
    assert_eq!(after.get(0, 0), before.get(150, 110));
    assert_eq!(crop(&mut h), None);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(2);
    assert_eq!(pixels(&mut h), before);
    // The button does the same.
    drag(&mut h, &[A, B], PointerButton::Primary, NONE);
    click(&mut h, "Crop Image");
    assert_eq!(pixels(&mut h), after);
}

#[test]
fn deformation() {
    let mut h = start();
    let mut image = Image::new(400, 300, [0; 4]);
    (50..100).for_each(|y| (50..150).for_each(|x| image.set(x, y, RED)));
    h.state_mut().add_image("object.png".into(), image.clone());
    h.run_steps(3);
    h.state_mut().select_tool(Tool::Deformation);
    let visible = |i: &Image| engine::geometry::opaque_area(i).unwrap();
    // Twice as wide and high.
    let corner = [pos2(150.0, 100.0), pos2(200.0, 120.0), pos2(250.0, 150.0)];
    drag(&mut h, &corner, PointerButton::Primary, NONE);
    let r = visible(&pixels(&mut h));
    assert_eq!((r.x0, r.y0, r.x1, r.y1), (50, 50, 250, 150));
    assert_eq!(undo_label(&mut h), None);
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert_eq!(pixels(&mut h), image);

    // A quarter turn, with the handle halfway to the right edge.
    drag(
        &mut h,
        &[pos2(125.0, 75.0), pos2(120.0, 100.0), pos2(100.0, 125.0)],
        PointerButton::Primary,
        NONE,
    );
    let r = visible(&pixels(&mut h));
    assert_eq!((r.width(), r.height()), (50, 100));
    // Perspective on top of that.
    let corner = [pos2(125.0, 25.0), pos2(127.0, 40.0)];
    drag(&mut h, &corner, PointerButton::Primary, Modifiers::COMMAND);
    screenshot(&mut h, "deformation");
    click(&mut h, "Apply");
    assert_eq!(undo_label(&mut h), Some("Deformation"));
    let deformed = pixels(&mut h);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(2);
    assert_eq!(pixels(&mut h), image);
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::ALT, Key::Z);
    h.run_steps(2);
    assert_eq!(pixels(&mut h), deformed);

    // Choosing another tool applies it as well.
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(2);
    drag(&mut h, &[pos2(80.0, 70.0), pos2(100.0, 90.0)], PointerButton::Primary, NONE);
    h.key_press(Tool::PaintBrush.key());
    h.run_steps(2);
    assert_eq!(undo_label(&mut h), Some("Deformation"));
    let r = visible(&pixels(&mut h));
    assert_eq!((r.x0, r.y0, r.x1, r.y1), (70, 70, 170, 120));
}

#[test]
fn deforming_a_selection() {
    let mut h = start();
    h.state_mut().add_image("square.png".into(), square());
    h.run_steps(3);
    h.state_mut().select_tool(Tool::MagicWand);
    tap(&mut h, pos2(70.0, 70.0), NONE);
    h.state_mut().select_tool(Tool::Deformation);
    drag(&mut h, &[pos2(100.0, 100.0), pos2(150.0, 150.0)], PointerButton::Primary, NONE);
    h.key_press(Key::Enter);
    h.run_steps(2);
    let merged = (**doc(&mut h).merged()).clone();
    assert_eq!(count(&merged, |p| *p == RED), 100 * 100);
    let b = doc(&mut h).selection().unwrap().bounds();
    assert_eq!((b.x0, b.y0, b.x1, b.y1), (50, 50, 150, 150));
}

#[test]
fn tolerances_are_plain_values() {
    let mut h = with_image();
    for (tool, name) in [
        (Tool::FloodFill, "fill"),
        (Tool::ColorReplacer, "replacer options"),
        (Tool::MagicWand, "wand"),
        (Tool::Airbrush, "airbrush"),
        (Tool::Freehand, "freehand"),
    ] {
        h.state_mut().select_tool(tool);
        h.run_steps(2);
        screenshot(&mut h, name);
    }
    h.state_mut().select_tool(Tool::FloodFill);
    h.run_steps(2);
    // Only the value itself has the name, and dragging it changes it.
    let field = h.query_all_by_label("Tolerance:").last().unwrap().rect();
    assert!(field.width() < 60.0);
    let from = field.center();
    drag_on_screen(
        &mut h,
        &[from, from + vec2(20.0, 0.0), from + vec2(40.0, 0.0)],
        PointerButton::Primary,
        NONE,
    );
    assert!(h.state_mut().tools.tolerance > 20);
    enter(&mut h, "Tolerance:", "7");
    assert_eq!(h.state_mut().tools.tolerance, 7);
}

#[test]
fn filling_can_look_at_all_layers() {
    let mut h = start();
    h.state_mut().add_image("square.png".into(), square());
    h.run_steps(3);
    choose(&mut h, &["Layers", "New Raster Layer"]);
    h.state_mut().select_tool(Tool::FloodFill);
    h.state_mut().tools.foreground = [0, 255, 0];
    h.state_mut().tools.match_mode = MatchMode::RgbValue;
    h.state_mut().tools.sample_merged = true;
    tap(&mut h, pos2(70.0, 70.0), NONE);
    assert_eq!(count(&pixels(&mut h), |p| *p == [0, 255, 0, 255]), 2500);
}

#[test]
fn colour_values_only_appear_over_the_image() {
    let mut h = with_image();
    let place = at(&mut h, A);
    h.hover_at(place);
    h.run_steps(3);
    let before = h.state_mut().image_placement();
    h.get_by_label("Colour here: 75, 73, 200, 255");
    h.hover_at(pos2(600.0, 5.0));
    h.run_steps(3);
    assert!(h.query_by_label_contains("Colour here").is_none());
    // Nothing moves because of that.
    assert_eq!(h.state_mut().image_placement(), before);
}

#[test]
fn guides_come_from_the_rulers() {
    let mut h = with_image();
    choose(&mut h, &["View", "Rulers"]);
    choose(&mut h, &["View", "Grid"]);
    choose(&mut h, &["View", "Snap To Guides"]);
    let ruler = h.get_by_label("Vertical ruler").rect().center();
    let to = at(&mut h, pos2(120.0, 90.0));
    drag_on_screen(&mut h, &[ruler, to], PointerButton::Primary, NONE);
    assert!(h.state_mut().options.guides);
    // The selection starts exactly there.
    h.state_mut().select_tool(Tool::Selection);
    drag(&mut h, &[pos2(124.0, 60.0), pos2(200.0, 100.0)], PointerButton::Primary, NONE);
    assert_eq!(doc(&mut h).selection().unwrap().bounds().x0, 120);
    screenshot(&mut h, "rulers");
    // Dropping it outside removes it.
    let bar = h.get_by_label("Horizontal ruler").rect();
    let handle = pos2(at(&mut h, pos2(120.0, 0.0)).x, bar.center().y);
    drag_on_screen(&mut h, &[handle, pos2(5.0, 300.0)], PointerButton::Primary, NONE);
    drag(
        &mut h,
        &[pos2(124.0, 60.0), pos2(200.0, 100.0)],
        PointerButton::Primary,
        Modifiers::SHIFT,
    );
    h.key_press_modifiers(Modifiers::COMMAND, Key::D);
    h.run_steps(2);
    drag(&mut h, &[pos2(124.0, 60.0), pos2(200.0, 100.0)], PointerButton::Primary, NONE);
    assert_eq!(doc(&mut h).selection().unwrap().bounds().x0, 124);
}
