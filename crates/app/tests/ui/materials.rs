//! Styles, textures, gradients and preferences.

use app::App;
use app::materials::Kind;
use app::preferences::{Preferences, Theme};
use app::tools::Tool;
use eframe::egui::{Key, PointerButton, TextStyle, pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use engine::Image;
use engine::material::{Spread, Style};
use std::collections::HashSet;

use crate::common::*;

fn white() -> Harness<'static, App> {
    let mut h = start();
    h.state_mut().add_image("white.png".into(), Image::new(300, 200, [255; 4]));
    h.run_steps(4);
    h
}

fn fill(h: &mut Harness<'_, App>) -> Image {
    h.state_mut().select_tool(Tool::FloodFill);
    tap(h, pos2(150.0, 100.0), NONE);
    pixels(h)
}

/// Opens or closes a box, whatever is chosen there.
fn toggle(h: &mut Harness<'_, App>, name: &str) {
    h.get_by_label_contains(name).click();
    h.run_steps(3);
}

fn close(h: &mut Harness<'_, App>) {
    h.key_press(Key::Escape);
    h.run_steps(3);
}

#[test]
fn filling_with_a_gradient() {
    let mut h = white();
    toggle(&mut h, "Foreground style");
    click(&mut h, "Gradient");
    screenshot(&mut h, "gradient popup");
    let Style::Gradient(gradient) = h.state_mut().tools.materials.sides[0].style.clone() else {
        panic!("no gradient");
    };
    assert_eq!(gradient.spread, Spread::Linear);
    // Dragging in the preview, which is above the settings and left of them, turns it.
    let field = h.get_by_label("Repeats:").rect();
    let center = field.left_top() + vec2(-127.0, -27.0);
    drag_on_screen(&mut h, &[center, center + vec2(40.0, 0.0)], PointerButton::Primary, NONE);
    let style = h.state_mut().tools.materials.sides[0].style.clone();
    screenshot(&mut h, "turned gradient");
    assert!(matches!(style, Style::Gradient(g) if (80.0..100.0).contains(&g.angle)));
    close(&mut h);
    // From black at the bottom to white at the top.
    h.state_mut().tools.materials.sides[0].style =
        Style::Gradient(engine::material::GradientFill::new(engine::tiles::gradients()[0].clone()));
    let image = fill(&mut h);
    let grey = |y| image.get(150, y).unwrap()[0];
    assert!(grey(5) > 240 && grey(195) < 15 && (110..145).contains(&grey(100)), "{}", grey(100));

    // Within a selection it only spans that.
    h.state_mut().select_tool(Tool::Selection);
    drag(&mut h, &[pos2(100.0, 50.0), pos2(200.0, 100.0)], PointerButton::Primary, NONE);
    h.state_mut().tools.match_mode = engine::fill::MatchMode::None;
    h.state_mut().select_tool(Tool::FloodFill);
    tap(&mut h, pos2(150.0, 75.0), NONE);
    let image = pixels(&mut h);
    assert!(image.get(150, 51).unwrap()[0] > 235 && image.get(150, 98).unwrap()[0] < 20);
}

#[test]
fn settings_of_gradients() {
    let mut h = white();
    toggle(&mut h, "Background style");
    click(&mut h, "Gradient");
    click(&mut h, "Radial");
    enter(&mut h, "Horizontal:", "20");
    enter(&mut h, "Repeats:", "3");
    click(&mut h, "Invert");
    screenshot(&mut h, "radial gradient");
    let Style::Gradient(g) = &h.state_mut().tools.materials.sides[1].style else {
        panic!("no gradient");
    };
    assert_eq!((g.spread, g.center, g.repeats, g.invert), (Spread::Radial, [20.0, 50.0], 3, true));
    // Both sides are independent until they are swapped, and settings survive
    // switching to something else.
    h.query_all_by_label("Color").last().unwrap().click();
    h.run_steps(3);
    assert_eq!(h.state_mut().tools.materials.sides[1].style, Style::Color);
    click(&mut h, "Gradient");
    close(&mut h);
    let before = h.state_mut().tools.materials.sides.clone();
    assert!(matches!(&before[1].style, Style::Gradient(g) if g.repeats == 3));
    assert_eq!(before[0].style, Style::Color);
}

#[test]
fn patterns_textures_and_open_images() {
    let mut h = white();
    let mut other = Image::new(8, 8, [255, 0, 0, 255]);
    (0..8).for_each(|i| other.set(i, i, [0, 0, 255, 255]));
    h.state_mut().add_image("tile.png".into(), other);
    h.run_steps(2);
    h.key_press(Key::Escape);
    toggle(&mut h, "Foreground style");
    click(&mut h, "Pattern");
    h.run_steps(3);
    screenshot(&mut h, "pattern popup");
    click(&mut h, "tile.png");
    close(&mut h);
    choose(&mut h, &["Window", "Next Image"]);
    h.run_steps(3);
    let image = fill(&mut h);
    assert_eq!(image.get(16, 8), Some([0, 0, 255, 255]));
    assert_eq!(image.get(17, 8), Some([255, 0, 0, 255]));
    // The image that it came from can still change.
    assert!(h.state_mut().tools.materials.images.is_empty());

    toggle(&mut h, "Foreground texture");
    click(&mut h, "Texture");
    screenshot(&mut h, "texture popup");
    close(&mut h);
    assert!(h.state_mut().tools.materials.sides[0].texture.is_some());
    h.state_mut().tools.materials.sides[0].style = Style::Color;
    click(&mut h, "Swap textures");
    let sides = &h.state_mut().tools.materials.sides;
    assert!(sides[0].texture.is_none() && sides[1].texture.is_some());

    // The texture only lets a part of the background colour through.
    h.state_mut().tools.background = [0, 0, 0];
    h.state_mut().select_tool(Tool::PaintBrush);
    h.state_mut().tools.brush = hard_brush(80);
    doc(&mut h).undo();
    let right = PointerButton::Secondary;
    drag(&mut h, &[pos2(60.0, 60.0), pos2(200.0, 60.0)], right, NONE);
    let image = pixels(&mut h);
    let area = (70..190).flat_map(|x| (30..90).map(move |y| (x, y)));
    let greys: HashSet<u8> = area.map(|(x, y)| image.get(x, y).unwrap()[0]).collect();
    assert!(greys.len() > 5, "{greys:?}");
    screenshot(&mut h, "textured stroke");
}

#[test]
fn nothing_to_paint_with() {
    let mut h = white();
    toggle(&mut h, "Foreground style");
    click(&mut h, "None");
    close(&mut h);
    let image = fill(&mut h);
    assert!(image.pixels().iter().all(|p| *p == [255; 4]));
    h.get_by_label_contains("nothing to paint with");
    click(&mut h, "OK");
    // The other side still works.
    click(&mut h, "Swap styles");
    h.state_mut().tools.foreground = [0, 200, 0];
    assert_eq!(fill(&mut h).get(3, 3), Some([0, 200, 0, 255]));
}

#[test]
fn making_a_gradient() {
    let mut h = white();
    toggle(&mut h, "Foreground style");
    click(&mut h, "Gradient");
    click(&mut h, "Edit…");
    h.get_by_label("Gradient Editor");
    // A new marker in the middle, in a colour of its own.
    let bar = h.get_by_label("Markers for colours").rect();
    drag_on_screen(
        &mut h,
        &[bar.center() + vec2(60.0, 0.0), bar.center() + vec2(-60.0, 0.0)],
        PointerButton::Primary,
        NONE,
    );
    screenshot(&mut h, "gradient editor");
    enter(&mut h, "Name:", "Mine");
    click(&mut h, "OK");
    let materials = &h.state_mut().tools.materials;
    assert_eq!(materials.made.len(), 1);
    let gradient = &materials.made[0];
    assert_eq!(gradient.name, "Mine");
    let places: Vec<f32> = gradient.colors.iter().map(|s| s.at).collect();
    assert_eq!(places.len(), 3, "{places:?}");
    assert!((0.28..0.36).contains(&places[1]), "{places:?}");
    assert!(matches!(&materials.sides[0].style, Style::Gradient(g) if g.gradient.name == "Mine"));
    // Dragging it away removes it.
    toggle(&mut h, "Foreground style");
    click(&mut h, "Edit…");
    let bar = h.get_by_label("Markers for colours").rect();
    let marker = pos2(bar.left() + 7.0 + (bar.width() - 14.0) * places[1], bar.center().y);
    let away = marker + vec2(0.0, 80.0);
    drag_on_screen(&mut h, &[marker, away, away], PointerButton::Primary, NONE);
    click(&mut h, "OK");
    assert_eq!(h.state_mut().tools.materials.made[0].colors.len(), 2);
}

#[test]
fn loading_a_folder() {
    let dir = std::env::temp_dir().join(format!("paint-materials-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut tile = Image::new(4, 4, [0, 0, 0, 255]);
    tile.set(0, 0, [255; 4]);
    let options = engine::codec::ExportOptions::default();
    let png = engine::codec::encode(&tile, &options).unwrap();
    std::fs::write(dir.join("Dots.png"), png).unwrap();
    std::fs::write(dir.join("notes.txt"), "no image").unwrap();
    std::fs::write(dir.join("two.jgd"), engine::tiles::gradients()[3].write()).unwrap();
    let mut h = white();
    let ctx = h.ctx.clone();
    for kind in Kind::ALL {
        h.state_mut().tools.materials.load_folder(&ctx, kind, dir.to_str().unwrap());
    }
    wait(&mut h, |app| !app.tools.materials.is_loading());
    std::fs::remove_dir_all(&dir).unwrap();
    toggle(&mut h, "Background texture");
    click(&mut h, "Dots");
    close(&mut h);
    let texture = h.state_mut().tools.materials.sides[1].texture.clone().unwrap();
    assert_eq!((texture.name.as_str(), texture.image.width()), ("Dots", 4));
    // Something that cannot be read is reported.
    h.state_mut().tools.materials.load_folder(&ctx, Kind::Pattern, "/none/here");
    wait(&mut h, |app| !app.tools.materials.is_loading());
    h.run_steps(3);
    h.get_by_label_contains("/none/here could not be loaded");
}

#[test]
fn colour_below_the_pointer() {
    let mut h = with_image();
    let place = at(&mut h, pos2(100.0, 100.0));
    assert!(h.query_by_label_contains("Colour here").is_none());
    h.hover_at(place);
    h.run_steps(3);
    let line = h.get_by_label_contains("Colour here: 50, 66").rect();
    let swap = h.get_by_label_contains("Foreground style").rect();
    // Between the colours and the styles.
    assert!(line.bottom() <= swap.top() && line.top() > 30.0);
    screenshot(&mut h, "narrow panel");
    // The panel used to take 216 points.
    let shown = h.state_mut().image_placement().unwrap();
    assert!((shown.center().x - (1100.0 - 151.0) / 2.0).abs() < 1.5, "{shown:?}");
}

/// Checks that nothing is cut off in the panel, whose margin is empty.
fn panel_fits(h: &Harness<'_, App>, width: f32) {
    for name in ["Foreground style", "Background style", "New", "Down"] {
        let rect = h.get_all_by_label_contains(name).last().unwrap().rect();
        let inside = rect.left() >= 1100.0 - width + 5.0 && rect.right() <= 1100.0 - 5.0;
        assert!(inside, "{name} {rect:?}");
    }
}

fn text_size(h: &Harness<'_, App>) -> f32 {
    TextStyle::Body.resolve(&h.ctx.global_style()).size
}

#[test]
fn preferences_show_at_once() {
    let mut h = with_image();
    choose(&mut h, &["Edit", "Preferences"]);
    screenshot(&mut h, "preferences");
    enter(&mut h, "Text size:", "16");
    assert_eq!(text_size(&h), 16.0);
    enter(&mut h, "Animations:", "200");
    assert_eq!(h.ctx.global_style().animation_time, 0.2);
    screenshot(&mut h, "preferences large");
    click(&mut h, "Cancel");
    h.run_steps(2);
    assert_eq!(text_size(&h), 13.0);
    assert_eq!(h.state_mut().preferences, Preferences::default());

    choose(&mut h, &["Edit", "Preferences"]);
    h.state_mut().preferences.theme = Theme::Dark;
    h.state_mut().preferences.accent = [200, 90, 0];
    click(&mut h, "OK");
    assert!(h.ctx.global_style().visuals.dark_mode);
    let place = at(&mut h, pos2(100.0, 100.0));
    h.state_mut().options.rulers = true;
    h.hover_at(place);
    h.run_steps(3);
    screenshot(&mut h, "dark");
    toggle(&mut h, "Foreground style");
    click(&mut h, "Gradient");
    screenshot(&mut h, "dark popup");
    close(&mut h);

    choose(&mut h, &["Edit", "Preferences"]);
    h.state_mut().preferences.folders[0].push("/somewhere".into());
    h.run_steps(3);
    screenshot(&mut h, "dark preferences");
    click(&mut h, "Reset to Defaults");
    click(&mut h, "OK");
    let p = &h.state_mut().preferences;
    assert_eq!((p.theme, p.folders[0].len()), (Theme::Light, 1));
}

#[test]
fn backgrounds() {
    let mut h = with_image();
    // Two neighbouring squares behind the transparent part, and beside the image.
    let left = at(&mut h, pos2(440.0, 0.0));
    let shown = h.state_mut().image_placement().unwrap();
    let inside = |x: f32| {
        let cell = ((left.x - shown.min.x) / 8.0).ceil() + x;
        shown.min + vec2(cell * 8.0 + 4.0, 4.0)
    };
    let places = [inside(0.0), inside(1.0), shown.min - vec2(6.0, 6.0)];
    let colors = |h: &mut Harness<'_, App>| {
        h.run_steps(3);
        let picture = h.render().unwrap();
        let mut colors = places.map(|p| {
            let [r, g, b, _] = picture.get_pixel(p.x as u32, p.y as u32).0;
            [r, g, b]
        });
        // Which square comes first does not matter.
        colors[..2].sort();
        colors
    };
    let usual = [[204; 3], [255; 3], [128; 3]];
    assert_eq!(colors(&mut h), usual);

    // The dialog covers the places.
    choose(&mut h, &["Edit", "Preferences"]);
    h.state_mut().preferences.bench = [20, 40, 60];
    h.state_mut().preferences.canvas = [250, 100, 0];
    h.run_steps(3);
    screenshot(&mut h, "backgrounds");
    click(&mut h, "OK");
    assert_eq!(colors(&mut h), [[200, 80, 0], [250, 100, 0], [20, 40, 60]]);
    choose(&mut h, &["Edit", "Preferences"]);
    click(&mut h, "Checkerboard");
    click(&mut h, "OK");
    assert_eq!(colors(&mut h), [[250, 100, 0], [250, 100, 0], [20, 40, 60]]);
    choose(&mut h, &["Edit", "Preferences"]);
    click(&mut h, "Reset to Defaults");
    click(&mut h, "OK");
    assert_eq!(colors(&mut h), usual);
}

#[test]
fn larger_interface() {
    let mut h = with_image();
    h.state_mut().preferences =
        Preferences { text_size: 18.0, spacing: 130, rounding: 8, ..Default::default() };
    h.run_steps(4);
    let place = at(&mut h, pos2(100.0, 100.0));
    h.hover_at(place);
    h.run_steps(3);
    screenshot(&mut h, "large interface");
    panel_fits(&h, 151.0 * 18.0 / 13.0);
    h.state_mut().preferences.zoom = 150;
    h.run_steps(4);
    // There is no space for everything, but it can be scrolled to.
    h.hover_at(pos2(650.0, 300.0));
    let unit = eframe::egui::MouseWheelUnit::Page;
    let (phase, modifiers) = (eframe::egui::TouchPhase::Move, NONE);
    let delta = vec2(0.0, -3.0);
    h.event(eframe::egui::Event::MouseWheel {
        unit,
        delta,
        phase,
        modifiers,
        source: eframe::egui::MouseWheelSource::Unknown,
    });
    h.run_steps(20);
    assert!(h.get_by_label("New").rect().bottom() < 480.0);
    screenshot(&mut h, "zoomed interface");
}

#[test]
fn font_of_the_interface() {
    let mut h = with_image();
    let width = |h: &Harness<'_, App>| h.get_by_label("Effects").rect().width();
    let before = width(&h);
    choose(&mut h, &["Edit", "Preferences"]);
    wait(&mut h, |app| !app.tools.text.families().is_empty());
    let mono = h.state_mut().tools.text.families().iter().find(|f| f.contains("Mono")).cloned();
    let Some(mono) = mono else {
        return;
    };
    h.state_mut().preferences.font = Some(mono);
    h.run_steps(5);
    screenshot(&mut h, "other font");
    assert_ne!(width(&h), before);
    panel_fits(&h, 151.0);
    // Neither with other fonts, nor with the longest name.
    doc(&mut h).change_kept("Blend Mode", true, |s| {
        s.layer_mut().blend = engine::layer::Blend::Luminance;
    });
    let chosen = h.state_mut().preferences.font.clone();
    let families = h.state_mut().tools.text.families().to_vec();
    for wide in families.iter().filter(|f| f.contains("Serif") || f.contains("DejaVu")).take(6) {
        h.state_mut().preferences.font = Some(wide.clone());
        h.run_steps(5);
        panel_fits(&h, 151.0);
        screenshot(&mut h, &format!("panel in {wide}"));
    }
    h.state_mut().preferences.font = chosen;
    h.run_steps(5);
    let place = at(&mut h, pos2(480.0, 100.0));
    h.hover_at(place);
    click(&mut h, "OK");
    h.hover_at(place);
    h.run_steps(3);
    screenshot(&mut h, "wide font");
    choose(&mut h, &["Edit", "Preferences"]);
    click(&mut h, "Reset to Defaults");
    click(&mut h, "OK");
    h.run_steps(2);
    assert_eq!(width(&h), before);
}
