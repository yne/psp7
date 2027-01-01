//! Everything in the menus.

use app::App;
use app::tools::Tool;
use eframe::egui::{Event, Key, Modifiers, PointerButton, pos2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use engine::effects::{COLORS, EFFECTS, Item};
use engine::layer::Kind;
use engine::{Document, Image};

use crate::common::*;

type H = Harness<'static, App>;

fn select(h: &mut H) {
    h.state_mut().select_tool(Tool::Selection);
    drag(h, &[A, B], PointerButton::Primary, NONE);
}

fn size(h: &mut H) -> (u32, u32) {
    let image = pixels(h);
    (image.width(), image.height())
}

fn names(h: &mut H) -> Vec<String> {
    doc(h).state().layers.iter().map(|l| l.name.clone()).collect()
}

fn small() -> H {
    let mut h = start();
    let image = sample().crop(engine::Rect::new(350, 100, 490, 200));
    h.state_mut().add_image("small.png".into(), image);
    h.run_steps(3);
    h
}

/// Runs every filter of a menu once, with its default settings.
fn run_all(items: &'static [Item], menu: &str, part: usize, parts: usize) {
    let mut paths = Vec::new();
    for item in items {
        match item {
            Item::Filter(f) => paths.push((vec![menu, f.name], *f)),
            Item::Menu(name, items) => {
                let filters = engine::effects::filters(items);
                paths.extend(filters.into_iter().map(|f| (vec![menu, name, f.name], f)));
            }
        }
    }
    let mut h = small();
    for (path, filter) in paths.into_iter().skip(part).step_by(parts) {
        choose(&mut h, &path);
        if !filter.direct {
            assert!(h.query_by_label("Cancel").is_some(), "no dialog for {}", filter.name);
            h.run_steps(2);
            screenshot(&mut h, &format!("dialog {}", filter.name.replace('/', "-")));
            click(&mut h, "OK");
        }
        let done =
            |app: &mut App| app.active_document().and_then(|d| d.undo_label()) == Some(filter.name);
        wait(&mut h, done);
        h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        h.run_steps(2);
        assert_eq!(undo_label(&mut h), None, "{}", filter.name);
    }
}

#[test]
fn effects_1() {
    run_all(EFFECTS, "Effects", 0, 4);
}
#[test]
fn effects_2() {
    run_all(EFFECTS, "Effects", 1, 4);
}
#[test]
fn effects_3() {
    run_all(EFFECTS, "Effects", 2, 4);
}
#[test]
fn effects_4() {
    run_all(EFFECTS, "Effects", 3, 4);
}
#[test]
fn colors() {
    run_all(COLORS, "Colors", 0, 1);
}

#[test]
fn effect_browser() {
    let mut h = small();
    choose(&mut h, &["Effects", "Effect Browser"]);
    h.run_steps(40);
    screenshot(&mut h, "browser");
    click(&mut h, "Blur");
    wait(&mut h, |app| app.active_document().and_then(|d| d.undo_label()) == Some("Blur"));
}

#[test]
fn copy_and_paste() {
    let mut h = with_image();
    let before = pixels(&mut h);
    select(&mut h);
    // Ctrl+C arrives as an event.
    h.event(Event::Copy);
    h.run_steps(2);
    choose(&mut h, &["Edit", "Paste", "As New Image"]);
    h.run_steps(5);
    assert_eq!(size(&mut h), (130, 100));
    assert_eq!(pixels(&mut h).get(0, 0), before.get(150, 110));
    menu(&mut h, &["File", "Close Ctrl"]);
    click(&mut h, "sample.png [1:1]");
    assert_eq!(size(&mut h), (500, 360));

    choose(&mut h, &["Edit", "Paste", "As New Layer"]);
    h.run_steps(5);
    assert_eq!(names(&mut h).len(), 2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(2);

    for how in ["As New Selection", "As Transparent Selection"] {
        choose(&mut h, &["Edit", "Paste", how]);
        h.run_steps(5);
        assert!(doc(&mut h).is_floating(), "{how}");
        choose(&mut h, &["Selections", "Defloat"]);
        assert!(!doc(&mut h).is_floating());
        h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        h.run_steps(2);
        assert_eq!(pixels(&mut h), before);
    }

    h.event(Event::Cut);
    h.run_steps(2);
    assert_eq!(undo_label(&mut h), Some("Cut"));
    assert_eq!(pixels(&mut h).get(200, 150).unwrap()[3], 0);
    choose(&mut h, &["Edit", "Paste", "Into Selection"]);
    h.run_steps(5);
    assert_eq!(pixels(&mut h), before);
    assert_eq!(undo_label(&mut h), Some("Paste Into Selection"));
}

#[test]
fn repeat_and_history() {
    let mut h = with_image();
    let before = pixels(&mut h);
    choose(&mut h, &["Image", "Flip"]);
    let flipped = pixels(&mut h);
    assert_ne!(flipped, before);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Y);
    h.run_steps(2);
    assert_eq!(pixels(&mut h), before);
    choose(&mut h, &["Image", "Mirror"]);
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
    h.run_steps(3);
    screenshot(&mut h, "history");
    h.query_all_by_label_contains("1  Flip").next().unwrap().click();
    h.run_steps(3);
    click(&mut h, "Close");
    assert_eq!(pixels(&mut h), flipped);
    assert_eq!(doc(&mut h).history().1, ["Flip", "Mirror"]);
    choose(&mut h, &["Edit", "Empty", "Command History"]);
    assert_eq!(undo_label(&mut h), None);
}

#[test]
fn image_menu() {
    let mut h = with_image();
    choose(&mut h, &["Image", "Rotate"]);
    screenshot(&mut h, "rotate");
    click(&mut h, "OK");
    assert_eq!(size(&mut h), (360, 500));
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(2);

    choose(&mut h, &["Image", "Canvas Size"]);
    enter(&mut h, "New width:", "600");
    enter(&mut h, "New height:", "400");
    screenshot(&mut h, "canvas");
    click(&mut h, "OK");
    assert_eq!(size(&mut h), (600, 400));
    // In the middle, and surrounded by transparency.
    assert_eq!(pixels(&mut h).get(49, 100).unwrap()[3], 0);
    assert_eq!(pixels(&mut h).get(50, 20), sample().get(0, 0));
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(2);

    choose(&mut h, &["Image", "Resize"]);
    // The second field is the percentage.
    enter(&mut h, "Width:", "50");
    screenshot(&mut h, "resize");
    click(&mut h, "OK");
    assert_eq!(size(&mut h), (250, 180));
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(2);

    select(&mut h);
    choose(&mut h, &["Image", "Crop to Selection"]);
    assert_eq!(size(&mut h), (130, 100));

    choose(&mut h, &["Image", "Arithmetic"]);
    screenshot(&mut h, "arithmetic");
    click(&mut h, "OK");
    assert_eq!(size(&mut h), (130, 100));
    assert!(h.query_by_label_contains("Image2").is_some());
}

#[test]
fn view_menu() {
    let mut h = with_image();
    let status = "Image: 500";
    assert!(h.query_by_label_contains(status).is_some());
    choose(&mut h, &["View", "Status Bar"]);
    assert!(h.query_by_label_contains(status).is_none());
    choose(&mut h, &["View", "Change Grid and Guide Properties"]);
    enter(&mut h, "Horizontal grid spacing:", "50");
    enter(&mut h, "Vertical grid spacing:", "25");
    screenshot(&mut h, "grid properties");
    click(&mut h, "Show grid");
    click(&mut h, "OK");
    screenshot(&mut h, "grid");
    let o = &h.state_mut().options;
    assert_eq!((o.grid, o.spacing), (true, [50, 25]));
    click(&mut h, "View");
    screenshot(&mut h, "view menu");
}

#[test]
fn decreasing_the_colour_depth() {
    let mut h = with_image();
    let full = pixels(&mut h);
    for (name, limit) in [
        ("2 Colors (1 bit)", 2),
        ("16 Colors (4 bit)", 16),
        ("256 Colors (8 bit)", 256),
        ("32K Colors (24 bit)", 32768),
        ("64K Colors (24 bit)", 65536),
        ("X Colors (4/8 bit)", 16),
    ] {
        choose(&mut h, &["Colors", "Decrease Color Depth", name]);
        h.run_steps(2);
        screenshot(&mut h, &format!("depth {}", &name[..2]));
        click(&mut h, "OK");
        let new = pixels(&mut h);
        assert_ne!(new, full, "{name}");
        let used = engine::palette::count_colors(&new);
        assert!(used <= limit && used > 1, "{name}: {used}");
        assert_eq!(doc(&mut h).state().palette.is_some(), limit <= 256);
        h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        h.run_steps(2);
    }
}

#[test]
fn palettes() {
    let mut h = start();
    let mut image = Image::new(200, 100, [255, 0, 0, 255]);
    (0..100).for_each(|y| (0..50).for_each(|x| image.set(x, y, [0, 0, 255, 255])));
    h.state_mut().add_document("two.bmp".into(), Document::opaque(image));
    h.run_steps(3);
    choose(&mut h, &["Colors", "Count Colors Used"]);
    h.get_by_label_contains("2 different colours");
    click(&mut h, "OK");
    choose(&mut h, &["Colors", "Decrease Color Depth", "256 Colors (8 bit)"]);
    click(&mut h, "OK");
    let palette = doc(&mut h).state().palette.clone().unwrap();
    let red = palette.iter().position(|c| *c == [255, 0, 0]).unwrap();

    choose(&mut h, &["Colors", "Edit Palette"]);
    click(&mut h, &format!("Colour {red}"));
    enter(&mut h, "G", "200");
    screenshot(&mut h, "palette");
    click(&mut h, "OK");
    assert_eq!(pixels(&mut h).get(100, 50), Some([255, 200, 0, 255]));

    choose(&mut h, &["Colors", "Set Palette Transparency"]);
    click(&mut h, &format!("Colour {red}"));
    screenshot(&mut h, "transparency");
    click(&mut h, "OK");
    screenshot(&mut h, "transparent");
    assert_eq!(doc(&mut h).flattened().get(100, 50).unwrap()[3], 0);
    assert_eq!(doc(&mut h).state().transparent, Some([255, 200, 0]));
    choose(&mut h, &["Colors", "View Palette Transparency"]);
    assert!(!h.state_mut().options.palette_transparency);

    choose(&mut h, &["Colors", "Increase Color Depth", "16 Million Colors (24 bit)"]);
    assert!(doc(&mut h).state().palette.is_none());
}

#[test]
fn channels_can_be_split_and_combined() {
    for (model, tolerance) in [("RGB", 0), ("CMYK", 3), ("HSL", 6)] {
        let mut h = with_image();
        let before = pixels(&mut h);
        choose(&mut h, &["Colors", "Split Channel", &format!("Split to {model}")]);
        choose(&mut h, &["Colors", "Combine Channel", &format!("Combine from {model}")]);
        screenshot(&mut h, &format!("combine {model}"));
        click(&mut h, "OK");
        let after = pixels(&mut h);
        for (a, b) in before.pixels().iter().zip(after.pixels()).filter(|(a, _)| a[3] > 0) {
            let near = (0..3).all(|c| a[c].abs_diff(b[c]) <= tolerance);
            assert!(near, "{model}: {a:?} {b:?}");
        }
    }
}

#[test]
fn layers_menu() {
    let mut h = with_image();
    choose(&mut h, &["Layers", "New Raster Layer"]);
    choose(&mut h, &["Layers", "New Vector Layer"]);
    assert_eq!(names(&mut h), ["Layer1", "Layer2", "Vector1"]);
    // Nothing can be painted there.
    drag(&mut h, &[A, B], PointerButton::Primary, NONE);
    h.get_by_label_contains("Vector layers have no pixels");
    click(&mut h, "OK");
    choose(&mut h, &["Layers", "Convert to Raster Layer"]);
    assert_eq!(doc(&mut h).layer().kind, Kind::Raster);
    choose(&mut h, &["Layers", "Arrange", "Send to Bottom"]);
    assert_eq!(names(&mut h), ["Vector1", "Layer1", "Layer2"]);
    choose(&mut h, &["Layers", "Delete"]);
    choose(&mut h, &["Layers", "Duplicate"]);
    assert_eq!(names(&mut h).len(), 3);
    choose(&mut h, &["Layers", "View", "Current Only"]);
    let shown = |h: &mut H| doc(h).state().layers.iter().filter(|l| l.visible).count();
    assert_eq!(shown(&mut h), 1);
    choose(&mut h, &["Layers", "View", "All"]);
    assert_eq!(shown(&mut h), 3);
    choose(&mut h, &["Layers", "Merge", "Merge Visible"]);
    assert_eq!(names(&mut h).len(), 1);
    choose(&mut h, &["Layers", "Duplicate"]);
    choose(&mut h, &["Layers", "Merge", "Merge All (Flatten)"]);
    assert_eq!(doc(&mut h).layer().kind, Kind::Background);
    choose(&mut h, &["Layers", "Promote to Layer"]);
    assert_eq!(doc(&mut h).layer().kind, Kind::Raster);
    for matte in ["Remove Black Matte", "Remove White Matte", "Defringe"] {
        choose(&mut h, &["Layers", "Matting", matte]);
        if matte == "Defringe" {
            click(&mut h, "OK");
        }
        assert_eq!(undo_label(&mut h), Some(matte));
    }
}

#[test]
fn adjustment_layers() {
    let mut h = with_image();
    let before = (**doc(&mut h).merged()).clone();
    choose(&mut h, &["Layers", "New Adjustment Layer", "Curves"]);
    screenshot(&mut h, "curves");
    click(&mut h, "OK");
    choose(&mut h, &["Layers", "New Adjustment Layer", "Invert"]);
    let after = (**doc(&mut h).merged()).clone();
    let (a, b) = (before.get(10, 10).unwrap(), after.get(10, 10).unwrap());
    assert_eq!([255 - a[0], 255 - a[1], 255 - a[2]], b[..3]);
    choose(&mut h, &["Layers", "New Adjustment Layer", "Brightness/Contrast"]);
    click(&mut h, "OK");
    choose(&mut h, &["Layers", "Properties"]);
    screenshot(&mut h, "layer properties");
    click(&mut h, "Adjustment Settings…");
    enter(&mut h, "Brightness:", "-255");
    screenshot(&mut h, "adjustment settings");
    click(&mut h, "OK");
    assert_eq!(doc(&mut h).merged().get(10, 10), Some([0, 0, 0, 255]));
    // Painting black on it removes the effect there.
    h.state_mut().select_tool(Tool::PaintBrush);
    h.state_mut().tools.brush = hard_brush(30);
    tap(&mut h, pos2(100.0, 100.0), NONE);
    assert_eq!(doc(&mut h).merged().get(100, 100), after.get(100, 100));
    screenshot(&mut h, "adjustment layers");
}

#[test]
fn layer_panel() {
    let mut h = with_image();
    click(&mut h, "New");
    click(&mut h, "New");
    assert_eq!(names(&mut h), ["Layer1", "Layer2", "Layer3"]);
    click(&mut h, "Layer1");
    assert_eq!(doc(&mut h).state().active, 0);
    click(&mut h, "Show Layer1");
    assert_eq!(doc(&mut h).merged().get(0, 0), Some([0; 4]));
    // Painting on it would not be visible.
    h.state_mut().select_tool(Tool::PaintBrush);
    tap(&mut h, A, NONE);
    h.get_by_label_contains("hidden");
    click(&mut h, "OK");
    click(&mut h, "Show Layer1");
    click(&mut h, "Protect transparency of Layer1");
    assert!(doc(&mut h).layer().locked);

    // Dragging the opacity is a single step.
    let steps = doc(&mut h).history().0.len();
    let field = h.get_by_label("%").rect().center();
    let path = [0.0, 20.0, 40.0, 60.0].map(|x| field - eframe::egui::vec2(x, 0.0));
    drag_on_screen(&mut h, &path, PointerButton::Primary, NONE);
    assert!(doc(&mut h).layer().opacity < 90);
    assert_eq!(doc(&mut h).history().0.len(), steps + 1);
    screenshot(&mut h, "layer panel");
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(2);
    assert_eq!(doc(&mut h).layer().opacity, 100);

    // The lowest layer goes to the top.
    let row = |h: &H, name: &str| h.get_by_label(name).rect();
    let (from, to) = (row(&h, "Layer1").center(), row(&h, "Layer3").center());
    let to = to - eframe::egui::vec2(0.0, 6.0);
    drag_on_screen(
        &mut h,
        &[from, from - eframe::egui::vec2(0.0, 12.0), to],
        PointerButton::Primary,
        NONE,
    );
    assert_eq!(names(&mut h), ["Layer2", "Layer3", "Layer1"]);
}

#[test]
fn images_of_other_programs_can_be_pasted() {
    use eframe::egui::{Color32, ColorImage};
    let mut h = with_image();
    let half = Color32::from_rgba_unmultiplied(255, 255, 255, 128);
    let image = ColorImage::new([2, 1], vec![Color32::RED, half]);
    h.event(Event::PasteImage(std::sync::Arc::new(image)));
    h.run_steps(3);
    assert_eq!(pixels(&mut h).pixels(), [[255, 0, 0, 255], [255, 255, 255, 128]]);
    // Text is not an image.
    h.event(Event::Paste("text".into()));
    h.run_steps(3);
    h.get_by_label_contains("no image on the clipboard");
}

#[test]
fn pictures() {
    for dark in [false, true] {
        let mut h = egui_kittest::Harness::builder()
            .with_size(eframe::egui::vec2(1100.0, 760.0))
            .wgpu()
            .build_ui(move |ui| {
                use eframe::egui::Color32;
                let grey = |v| Color32::from_gray(v);
                let (paper, ink) = if dark { (40, 200) } else { (244, 60) };
                let area = ui.ctx().content_rect();
                ui.painter().rect_filled(area, 0, grey(paper));
                app::icons::overview(ui.painter(), area.shrink(6.0), 48.0, grey(ink));
            });
        h.run_steps(2);
        let picture = h.render().unwrap();
        if let Ok(dir) = std::env::var("SCREENSHOTS") {
            picture.save(format!("{dir}/icons {}.png", ["light", "dark"][dark as usize])).unwrap();
        }
    }
    let mut h = with_image();
    for (path, name) in [
        (&["Effects", "Blur"][..], "effects"),
        (&["Edit"], "edit"),
        (&["View"], "view"),
        (&["Layers", "Arrange"], "layers"),
    ] {
        choose(&mut h, path);
        h.run_steps(3);
        screenshot(&mut h, &format!("menu {name}"));
        h.key_press(Key::Escape);
        h.run_steps(3);
        h.key_press(Key::Escape);
        h.run_steps(3);
    }
}
