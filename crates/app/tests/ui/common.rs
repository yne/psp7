//! What all tests need.

use app::App;
use eframe::egui::{Event, Key, Modifiers, PointerButton, Pos2, pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use engine::Image;
use engine::paint::{Brush, Tip};

pub fn start() -> Harness<'static, App> {
    let mut h = Harness::builder()
        .with_size(vec2(1100.0, 720.0))
        .with_step_dt(1.0 / 30.0)
        .with_theme(eframe::egui::Theme::Light)
        .wgpu()
        .build_eframe(|cc| App::new(cc));
    h.run_steps(3);
    h
}

pub fn screenshot(h: &mut Harness<'_, App>, name: &str) {
    if let Ok(dir) = std::env::var("SCREENSHOTS") {
        h.render().unwrap().save(format!("{dir}/{name}.png")).unwrap();
    }
}

pub fn sample() -> Image {
    let mut img = Image::new(500, 360, [255; 4]);
    for y in 0..360 {
        for x in 0..500 {
            let stripe = if (x / 40 + y / 40) % 2 == 0 { 40 } else { 200 };
            let alpha = if x > 440 { 0 } else { 255 };
            img.set(x, y, [(x / 2) as u8, (y * 2 / 3) as u8, stripe, alpha]);
        }
    }
    img
}

pub fn with_image() -> Harness<'static, App> {
    let mut h = start();
    h.state_mut().add_image("sample.png".into(), sample());
    h.run_steps(4);
    h
}

/// Screen position of an image position.
pub fn at(h: &mut Harness<'_, App>, p: Pos2) -> Pos2 {
    let (width, height) = {
        let image = h.state_mut().active_document().unwrap().image();
        (image.width() as f32, image.height() as f32)
    };
    let shown = h.state_mut().image_placement().unwrap();
    shown.min + p.to_vec2() * shown.size() / vec2(width, height)
}

pub fn button(
    h: &mut Harness<'_, App>,
    p: Pos2,
    button: PointerButton,
    pressed: bool,
    m: Modifiers,
) {
    h.event_modifiers(Event::PointerButton { pos: p, button, pressed, modifiers: m }, m);
    h.run_steps(1);
}

/// Drags between image positions.
pub fn drag(h: &mut Harness<'_, App>, points: &[Pos2], which: PointerButton, m: Modifiers) {
    h.run_steps(1); // Changed settings may move the image.
    let points: Vec<Pos2> = points.iter().map(|p| at(h, *p)).collect();
    drag_on_screen(h, &points, which, m);
}

pub fn drag_on_screen(
    h: &mut Harness<'_, App>,
    points: &[Pos2],
    which: PointerButton,
    m: Modifiers,
) {
    h.hover_at(points[0]);
    h.run_steps(1);
    button(h, points[0], which, true, m);
    for p in &points[1..] {
        h.event_modifiers(Event::PointerMoved(*p), m);
        h.run_steps(1);
    }
    button(h, *points.last().unwrap(), which, false, m);
    h.run_steps(2);
}

pub fn click(h: &mut Harness<'_, App>, label: &str) {
    h.get_by_label(label).click();
    h.run_steps(3);
}

/// Chooses an entry by its exact name, apart from ellipsis and shortcut.
pub fn choose(h: &mut Harness<'_, App>, path: &[&str]) {
    let mut from = 0;
    for label in path {
        let matches = |text: &str| {
            let rest = text.trim().strip_prefix(label).map(|r| r.trim_start_matches('…').trim());
            rest.is_some_and(|r| {
                let key = r.rsplit('+').next().unwrap_or(r);
                r.is_empty() || r.contains('+') || key == "Delete" || key == "F12"
            })
        };
        // The content of a menu follows its title.
        let nodes: Vec<_> = h.query_all_by_label_contains("").collect();
        let found = (from..nodes.len())
            .find(|i| matches(&nodes[*i].accesskit_node().label().unwrap_or_default()));
        from = found.unwrap_or_else(|| panic!("no menu entry {label} in {path:?}"));
        nodes[from].click();
        drop(nodes);
        from += 1;
        h.run_steps(2);
    }
    h.run_steps(1);
}

pub fn doc<'a>(h: &'a mut Harness<'_, App>) -> &'a mut engine::Document {
    h.state_mut().active_document().expect("an image that is not busy")
}

/// Presses and releases the left button at an image position.
pub fn tap(h: &mut Harness<'_, App>, p: Pos2, m: Modifiers) {
    drag(h, &[p], PointerButton::Primary, m);
}

pub fn double_tap(h: &mut Harness<'_, App>, p: Pos2) {
    h.run_steps(1);
    let place = at(h, p);
    h.hover_at(place);
    h.run_steps(1);
    for _ in 0..2 {
        button(h, place, PointerButton::Primary, true, Modifiers::NONE);
        button(h, place, PointerButton::Primary, false, Modifiers::NONE);
    }
    h.run_steps(2);
}

/// Sets a value that can be dragged, by typing it.
pub fn enter(h: &mut Harness<'_, App>, label: &str, value: &str) {
    let node = h.query_all_by_label(label).last().unwrap();
    node.click();
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.run_steps(1);
    h.event(Event::Text(value.into()));
    h.run_steps(1);
    h.key_press(Key::Tab);
    h.run_steps(2);
}

pub fn menu(h: &mut Harness<'_, App>, path: &[&str]) {
    for label in path {
        h.get_by_label_contains(label).click();
        h.run_steps(3);
    }
}

/// Waits for background work, which takes real time.
pub fn wait(h: &mut Harness<'_, App>, mut done: impl FnMut(&mut App) -> bool) {
    for _ in 0..600 {
        h.run_steps(1);
        if done(h.state_mut()) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("timed out");
}

pub fn undo_label(h: &mut Harness<'_, App>) -> Option<&'static str> {
    h.state_mut().active_document().and_then(|d| d.undo_label())
}

pub fn pixels(h: &mut Harness<'_, App>) -> Image {
    (**h.state_mut().active_document().unwrap().image()).clone()
}

pub const A: Pos2 = pos2(150.0, 110.0);
pub const B: Pos2 = pos2(280.0, 210.0);
pub const NONE: Modifiers = Modifiers::NONE;

pub fn hard_brush(size: u32) -> Brush {
    Brush { size, hardness: 100, step: 1, tip: Tip::Square, ..Default::default() }
}
