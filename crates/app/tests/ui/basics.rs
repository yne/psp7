//! Windows, painting and saving.

use app::tools::Tool;
use eframe::egui::{Event, Key, Modifiers, PointerButton, pos2, vec2};
use egui_kittest::kittest::Queryable as _;
use engine::Image;

use crate::common::*;

#[test]
fn painting_and_undo() {
    let mut h = with_image();
    let before = pixels(&mut h);
    h.state_mut().tools.foreground = [255, 0, 0];
    h.state_mut().tools.background = [0, 255, 0];
    drag(&mut h, &[A, pos2(210.0, 120.0), B], PointerButton::Primary, NONE);
    assert_eq!(undo_label(&mut h), Some("Paint Brush"));
    let red = pixels(&mut h);
    assert!(red.pixels().iter().filter(|p| **p == [255, 0, 0, 255]).count() > 1000);
    drag(&mut h, &[B, A], PointerButton::Secondary, NONE);
    assert!(pixels(&mut h).pixels().contains(&[0, 255, 0, 255]));
    screenshot(&mut h, "paint");
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(2);
    assert_eq!(pixels(&mut h), red);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(2);
    assert_eq!(pixels(&mut h), before);
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::ALT, Key::Z);
    h.run_steps(2);
    assert_eq!(pixels(&mut h), red);
}

#[test]
fn selecting_then_filling_inside() {
    let mut h = with_image();
    let before = pixels(&mut h);
    h.state_mut().select_tool(Tool::Selection);
    drag(&mut h, &[A, B], PointerButton::Primary, NONE);
    let bounds = h.state_mut().active_document().unwrap().selection().unwrap().bounds();
    assert_eq!((bounds.width(), bounds.height()), (130, 100));
    // Shift adds a second area, Ctrl removes a part of it.
    drag(
        &mut h,
        &[pos2(280.0, 160.0), pos2(350.0, 250.0)],
        PointerButton::Primary,
        Modifiers::SHIFT,
    );
    drag(
        &mut h,
        &[pos2(150.0, 110.0), pos2(180.0, 310.0)],
        PointerButton::Primary,
        Modifiers::COMMAND,
    );
    let bounds = h.state_mut().active_document().unwrap().selection().unwrap().bounds();
    assert_eq!((bounds.width(), bounds.height()), (170, 140));

    h.state_mut().select_tool(Tool::FloodFill);
    h.state_mut().tools.foreground = [255, 0, 255];
    h.state_mut().tools.match_mode = engine::fill::MatchMode::None;
    drag(&mut h, &[pos2(250.0, 190.0)], PointerButton::Primary, NONE);
    let after = pixels(&mut h);
    let filled = after.pixels().iter().filter(|p| **p == [255, 0, 255, 255]).count();
    assert_eq!(filled, 100 * 100 + 70 * 90);
    assert_ne!(before, after);
    screenshot(&mut h, "selection");

    h.key_press_modifiers(Modifiers::COMMAND, Key::D);
    h.run_steps(2);
    assert!(h.state_mut().active_document().unwrap().selection().is_none());
}

#[test]
fn ctrl_click_picks_a_colour() {
    let mut h = with_image();
    drag(&mut h, &[A], PointerButton::Primary, Modifiers::COMMAND);
    let picked = h.state_mut().tools.foreground;
    assert_ne!(picked, [0, 0, 0]);
    assert!(pixels(&mut h).pixels().iter().any(|p| p[..3] == picked));
    assert_eq!(undo_label(&mut h), None);
}

#[test]
fn effects_from_the_menu() {
    let mut h = with_image();
    menu(&mut h, &["Effects", "Blur", "Blur More"]);
    wait(&mut h, |app| app.active_document().and_then(|d| d.undo_label()) == Some("Blur More"));

    for (path, name) in [
        (["Effects", "Blur", "Gaussian"], "Gaussian Blur"),
        (["Effects", "Sharpen", "Unsharp"], "Unsharp Mask"),
        (["Effects", "Noise", "Median"], "Median Filter"),
    ] {
        menu(&mut h, &path);
        h.run_steps(3);
        screenshot(&mut h, name);
        click(&mut h, "OK");
        wait(&mut h, |app| app.active_document().and_then(|d| d.undo_label()) == Some(name));
    }
}

#[test]
fn cancelled_effects_change_nothing() {
    let mut h = with_image();
    menu(&mut h, &["Effects", "Noise", "Median"]);
    click(&mut h, "Cancel");
    h.run_steps(5);
    assert_eq!(undo_label(&mut h), None);
}

#[test]
fn save_dialog_shows_the_size_for_every_format() {
    let mut h = with_image();
    h.key_press_modifiers(Modifiers::COMMAND, Key::S);
    h.run_steps(3);
    for format in ["PNG", "JPEG", "WebP", "HEIF", "AVIF", "BMP"] {
        click(&mut h, format);
        for _ in 0..600 {
            h.run_steps(1);
            if h.query_by_label_contains("Compressed: ").is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        h.get_by_label_contains("Compressed: ");
        h.run_steps(2);
        screenshot(&mut h, &format!("save {format}"));
    }
    // The dialog of the system asks for the name.
    assert!(h.query_by_label_contains("File name").is_none());
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert!(h.query_by_label_contains("Compressed: ").is_none());
}

#[test]
fn saving_again_does_not_ask() {
    use engine::codec::{ExportOptions, Format, decode};
    let folder = std::env::temp_dir().join(format!("paint-save-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let place = folder.join("picture.jpg");
    let asks = |h: &egui_kittest::Harness<'_, app::App>| h.query_by_label("Save As").is_some();

    let mut h = with_image();
    // Both are the same until there is a file.
    for key in [Key::S, Key::F12] {
        let modifiers = if key == Key::S { Modifiers::COMMAND } else { NONE };
        h.key_press_modifiers(modifiers, key);
        h.run_steps(3);
        assert!(asks(&h));
        h.key_press(Key::Escape);
        h.run_steps(3);
        assert!(!asks(&h));
    }

    // What the dialog does once the system has told the place.
    let options = ExportOptions { format: Format::Jpeg, ..Default::default() };
    let version = h.state_mut().active_document().unwrap().version();
    h.state_mut().was_saved(1, version, place.clone(), options);
    h.run_steps(2);
    h.get_by_label_contains("picture.jpg [");
    h.state_mut().tools.foreground = [255, 0, 0];
    h.state_mut().tools.brush.size = 60;
    drag(&mut h, &[pos2(100.0, 100.0)], PointerButton::Primary, NONE);
    assert!(h.state_mut().active_document().unwrap().is_modified());
    h.key_press_modifiers(Modifiers::COMMAND, Key::S);
    h.run_steps(1);
    assert!(!asks(&h));
    wait(&mut h, |app| !app.active_document().unwrap().is_modified());
    let (image, format) = decode(&std::fs::read(&place).unwrap()).unwrap();
    assert_eq!((format, image.width()), (Format::Jpeg, 500));
    let [r, g, b, _] = image.get(100, 100).unwrap();
    assert!(r > 240 && g < 15 && b < 15, "{r} {g} {b}");

    // Save As still asks, and starts with the same format.
    h.key_press(Key::F12);
    h.run_steps(3);
    assert!(asks(&h));
    h.get_by_label("Progressive");
    h.key_press(Key::Escape);
    h.run_steps(3);

    // A place that is gone is reported, and nothing counts as saved.
    std::fs::remove_dir_all(&folder).unwrap();
    drag(&mut h, &[pos2(200.0, 200.0)], PointerButton::Primary, NONE);
    h.key_press_modifiers(Modifiers::COMMAND, Key::S);
    for _ in 0..600 {
        h.run_steps(1);
        if h.query_by_label_contains("could not be saved").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    h.get_by_label_contains("could not be saved");
    click(&mut h, "OK");
    assert!(h.state_mut().active_document().unwrap().is_modified());
}

#[test]
fn sizes_beside_the_zoom() {
    let mut h = with_image();
    h.key_press_modifiers(Modifiers::COMMAND, Key::S);
    // One size below each view, and the zoom between them.
    let check = |h: &mut egui_kittest::Harness<'_, app::App>, before: &str, after: &str| {
        h.run_steps(3);
        for _ in 0..600 {
            if h.query_by_label_contains(after).is_some() {
                break;
            }
            h.run_steps(1);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let place = |label: &str| h.get_by_label_contains(label).rect();
        let (left, right) = (h.get_by_label(before).rect(), place(after));
        let (out, zoom, into) =
            (place("−"), h.get_by_label("1:1").rect(), h.get_by_label("+").rect());
        assert!(left.max.x < out.min.x && into.max.x < right.min.x);
        let middle = (left.min.x + right.max.x) / 2.0;
        assert!((zoom.center().x - middle).abs() < 1.5, "{zoom} {middle}");
    };
    check(&mut h, "Uncompressed: 703.1 KB", "Compressed: ");
    // Without space for the words, only the sizes are left.
    h.state_mut().preferences.text_size = 24.0;
    check(&mut h, "703.1 KB", " %)");
    screenshot(&mut h, "save large");
}

#[test]
fn about() {
    let mut h = start();
    menu(&mut h, &["Help", "About"]);
    h.run_steps(2);
    for text in ["egui 0.", "wgpu ", "winit ", "Git HEAD:"] {
        h.get_by_label_contains(text);
    }
    screenshot(&mut h, "about");
    click(&mut h, "OK");
    h.run_steps(2);
    assert!(h.query_by_label("Git HEAD:").is_none());
}

#[test]
fn new_image_and_unsaved_warning() {
    let mut h = start();
    screenshot(&mut h, "empty");
    h.key_press_modifiers(Modifiers::COMMAND, Key::N);
    h.run_steps(3);
    screenshot(&mut h, "new");
    h.key_press(Key::Enter);
    h.run_steps(4);
    assert_eq!(pixels(&mut h).width(), 640);
    drag(&mut h, &[pos2(250.0, 210.0), pos2(350.0, 210.0)], PointerButton::Primary, NONE);
    menu(&mut h, &["File", "Close Ctrl"]);
    screenshot(&mut h, "unsaved");
    click(&mut h, "Cancel");
    assert!(h.state_mut().active_document().is_some());
    menu(&mut h, &["File", "Close Ctrl"]);
    click(&mut h, "Close without saving");
    assert!(h.state_mut().active_document().is_none());
}

#[test]
fn zooming_with_the_wheel_keeps_painting_accurate() {
    let mut h = with_image();
    let place = at(&mut h, A);
    h.hover_at(place);
    h.run_steps(1);
    for _ in 0..3 {
        h.event(Event::MouseWheel {
            unit: eframe::egui::MouseWheelUnit::Line,
            delta: vec2(0.0, 1.0),
            phase: eframe::egui::TouchPhase::Move,
            source: eframe::egui::MouseWheelSource::Unknown,
            modifiers: NONE,
        });
        h.run_steps(1);
    }
    h.state_mut().tools.brush.size = 1;
    h.state_mut().tools.foreground = [1, 2, 3];
    drag(&mut h, &[A], PointerButton::Primary, NONE);
    let painted = pixels(&mut h).pixels().iter().filter(|p| **p == [1, 2, 3, 255]).count();
    assert_eq!(painted, 1);
    screenshot(&mut h, "zoomed");
}

#[test]
fn the_image_uses_the_whole_bench() {
    let mut h = with_image();
    let shown = h.state_mut().image_placement().unwrap();
    assert_eq!(shown.size(), vec2(500.0, 360.0));
    // Centred beside the panel, and without scroll bars.
    assert!((shown.center().x - 474.5).abs() < 3.0, "{shown:?}");
    assert!(h.query_by_label("Vertical scroll bar").is_none());

    // Larger images are reduced until they fit.
    h.state_mut().add_image("large.png".into(), Image::new(3000, 1000, [90, 120, 40, 255]));
    h.run_steps(3);
    let shown = h.state_mut().image_placement().unwrap();
    assert_eq!(shown.width(), 750.0);
    assert!(h.query_by_label("Horizontal scroll bar").is_none());
}

#[test]
fn scroll_bars_move_a_large_image() {
    let mut h = start();
    h.state_mut().add_image("large.png".into(), Image::new(2000, 300, [90, 120, 40, 255]));
    h.run_steps(3);
    menu(&mut h, &["View", "Normal"]);
    // Only the direction that does not fit has a bar.
    assert!(h.query_by_label("Vertical scroll bar").is_none());
    let bar = h.get_by_label("Horizontal scroll bar").rect();
    let before = h.state_mut().image_placement().unwrap();
    let from = bar.center();
    drag_on_screen(&mut h, &[from, from - vec2(50.0, 0.0)], PointerButton::Primary, NONE);
    let after = h.state_mut().image_placement().unwrap();
    let expected = 50.0 * 2000.0 / bar.width();
    assert!((after.min.x - before.min.x - expected).abs() < 3.0, "{before:?} {after:?}");
    assert_eq!(undo_label(&mut h), None);

    // The ends are reached exactly, also when dragging too far.
    let grab = from - vec2(50.0, 0.0);
    drag_on_screen(&mut h, &[grab, pos2(-500.0, grab.y)], PointerButton::Primary, NONE);
    assert_eq!(h.state_mut().image_placement().unwrap().min.x, bar.min.x);
    // A click beside the handle moves by almost a whole view.
    let end = bar.right_center() - vec2(3.0, 0.0);
    for _ in 0..3 {
        drag_on_screen(&mut h, &[end], PointerButton::Primary, NONE);
    }
    assert_eq!(h.state_mut().image_placement().unwrap().max.x, bar.max.x);

    h.key_press(Key::Plus);
    h.run_steps(2);
    h.key_press(Key::Plus);
    h.run_steps(2);
    h.get_by_label("Vertical scroll bar");
    screenshot(&mut h, "scroll bars");
}

#[test]
fn tabs_switch_between_images() {
    let mut h = with_image();
    h.state_mut().add_image("second.png".into(), Image::new(40, 30, [9, 9, 9, 255]));
    h.run_steps(3);
    screenshot(&mut h, "tabs");
    assert_eq!(pixels(&mut h).width(), 40);
    h.get_by_label_contains("sample.png").click();
    h.run_steps(2);
    assert_eq!(pixels(&mut h).width(), 500);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Tab);
    h.run_steps(2);
    assert_eq!(pixels(&mut h).width(), 40);
    menu(&mut h, &["File", "Close Ctrl"]);
    assert_eq!(pixels(&mut h).width(), 500);
}

#[test]
fn dropper_picks_both_colours() {
    let mut h = with_image();
    let image = pixels(&mut h);
    let color = |x, y| image.get(x, y).map(|p| [p[0], p[1], p[2]]).unwrap();
    h.state_mut().select_tool(Tool::Dropper);
    drag(&mut h, &[pos2(100.5, 50.5)], PointerButton::Primary, NONE);
    drag(&mut h, &[pos2(300.5, 200.5)], PointerButton::Secondary, NONE);
    let tools = &h.state_mut().tools;
    assert_eq!((tools.foreground, tools.background), (color(100, 50), color(300, 200)));
    assert_eq!(undo_label(&mut h), None);
}

#[test]
fn cloning_needs_a_source() {
    let mut h = with_image();
    h.state_mut().select_tool(Tool::CloneBrush);
    drag(&mut h, &[A, B], PointerButton::Primary, NONE);
    assert_eq!(undo_label(&mut h), None);
    h.get_by_label_contains("needs a source");
}

#[test]
fn clone_modes() {
    for aligned in [true, false] {
        let mut h = with_image();
        let image = pixels(&mut h);
        h.state_mut().select_tool(Tool::CloneBrush);
        h.state_mut().tools.clone_brush = hard_brush(11);
        h.state_mut().tools.clone.aligned = aligned;
        drag(&mut h, &[pos2(50.5, 60.5)], PointerButton::Secondary, NONE);
        assert_eq!(undo_label(&mut h), None);
        drag(&mut h, &[pos2(200.5, 160.5), pos2(230.5, 160.5)], PointerButton::Primary, NONE);
        drag(&mut h, &[pos2(300.5, 260.5)], PointerButton::Primary, NONE);
        screenshot(&mut h, if aligned { "clone aligned" } else { "clone" });
        let after = pixels(&mut h);
        assert_eq!(after.get(200, 160), image.get(50, 60));
        assert_eq!(after.get(230, 163), image.get(80, 63));
        // The second stroke continues at the same distance, or starts over.
        let source = if aligned { image.get(150, 160) } else { image.get(50, 60) };
        assert_eq!(after.get(300, 260), source);
        assert_eq!(undo_label(&mut h), Some("Clone Brush"));
    }
}

#[test]
fn cloning_from_another_image() {
    let mut h = with_image();
    let image = pixels(&mut h);
    h.state_mut().select_tool(Tool::CloneBrush);
    h.state_mut().tools.clone_brush = hard_brush(5);
    drag(&mut h, &[pos2(120.5, 90.5)], PointerButton::Primary, Modifiers::SHIFT);
    h.state_mut().add_image("second.png".into(), Image::new(200, 200, [9, 9, 9, 255]));
    h.run_steps(3);
    drag(&mut h, &[pos2(30.5, 30.5)], PointerButton::Primary, NONE);
    let after = pixels(&mut h);
    assert_eq!(after.get(30, 30), image.get(120, 90));
    assert_eq!(after.pixels().iter().filter(|p| **p != [9, 9, 9, 255]).count(), 25);

    // Closing the source image forgets the source.
    h.get_by_label_contains("sample.png").click();
    h.run_steps(2);
    menu(&mut h, &["File", "Close Ctrl"]);
    drag(&mut h, &[pos2(90.5, 90.5)], PointerButton::Primary, NONE);
    h.get_by_label_contains("needs a source");
}

#[test]
fn replacing_a_colour() {
    let (red, blue) = ([255, 0, 0, 255], [0, 0, 255, 255]);
    let mut image = Image::new(300, 200, blue);
    (0..200).for_each(|y| image.set(150, y, red));
    let mut h = start();
    h.state_mut().add_image("blue.png".into(), image);
    h.run_steps(3);
    h.state_mut().select_tool(Tool::ColorReplacer);
    h.state_mut().tools.replacer_brush = hard_brush(10);
    h.state_mut().tools.foreground = [0, 255, 0];
    h.state_mut().tools.background = [0, 0, 255];
    drag(&mut h, &[pos2(100.0, 100.0), pos2(200.0, 100.0)], PointerButton::Primary, NONE);
    let after = pixels(&mut h);
    let count = |i: &Image, c| i.pixels().iter().filter(|p| **p == c).count();
    assert_eq!(count(&after, [0, 255, 0, 255]), 110 * 10 - 10);
    assert_eq!(count(&after, red), 200);
    screenshot(&mut h, "replacer");

    // The right button goes the other way, and a double click does it all.
    drag(&mut h, &[pos2(100.0, 100.0)], PointerButton::Secondary, NONE);
    assert_eq!(count(&pixels(&mut h), [0, 255, 0, 255]), 1000 - 10);
    let place = at(&mut h, pos2(20.0, 20.0));
    h.hover_at(place);
    h.run_steps(1);
    for _ in 0..2 {
        button(&mut h, place, PointerButton::Primary, true, NONE);
        button(&mut h, place, PointerButton::Primary, false, NONE);
    }
    let after = pixels(&mut h);
    assert_eq!((count(&after, blue), count(&after, red)), (0, 200));
}
