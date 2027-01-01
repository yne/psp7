//! Everything that is only needed on Android. The counterpart in Java is
//! `MainActivity.java` in `crates/android`.
//!
//! winit only knows fingers and keys there. So input comes from Java instead, which
//! makes a mouse work like on other systems.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use eframe::egui::epaint::MarginF32;
use eframe::egui::{
    self, Context, CursorIcon, Event, FullOutput, Key, Modifiers, MouseWheelSource, MouseWheelUnit,
    OutputCommand, PointerButton, RawInput, SafeAreaInsets, TouchPhase, pos2, vec2,
};
use jni::objects::{JByteArray, JClass, JObject, JString, JValue};
use jni::sys::{jboolean, jfloat, jint};
use jni::{JNIEnv, JavaVM};
pub use winit::platform::android::activity::AndroidApp;

static ACTIVITY: OnceLock<AndroidApp> = OnceLock::new();
static CONTEXT: OnceLock<Context> = OnceLock::new();
static INPUT: Mutex<Input> = Mutex::new(Input {
    events: Vec::new(),
    buttons: 0,
    modifiers: Modifiers::NONE,
    insets: [0; 4],
    opened: Vec::new(),
});

/// What came from Java since the last frame.
struct Input {
    events: Vec<Received>,
    buttons: i32,
    modifiers: Modifiers,
    insets: [i32; 4],
    /// Addresses of images that other programs want to open here.
    opened: Vec<String>,
}

enum Received {
    Event(Event),
    /// In pixels.
    Moved(f32, f32),
    Button(f32, f32, PointerButton, bool, Modifiers),
    Paste,
}

pub fn main(activity: AndroidApp) {
    let options = eframe::NativeOptions {
        persistence_path: activity.internal_data_path().map(|p| p.join("app.ron")),
        android_app: Some(activity.clone()),
        ..Default::default()
    };
    ACTIVITY.set(activity).ok();
    let result = eframe::run_native(
        "Paint Shop Portable",
        options,
        Box::new(|cc| {
            CONTEXT.set(cc.egui_ctx.clone()).ok();
            Ok(Box::new(crate::App::new(cc)))
        }),
    );
    if let Err(e) = result {
        eprintln!("Paint Shop Portable could not start: {e}");
    }
    call("quit", "", &[]).ok();
}

/// Ends the program when it is dropped, which happens after the settings were written.
/// The event loop would go on without a window.
pub struct Quit;

impl Drop for Quit {
    fn drop(&mut self) {
        call("quit", "", &[]).ok();
    }
}

/// Calls `MainActivity.call`.
fn call(what: &str, text: &str, data: &[u8]) -> Result<Vec<u8>, String> {
    let activity = ACTIVITY.get().ok_or("not started")?;
    let run = || -> jni::errors::Result<Vec<u8>> {
        // SAFETY: both pointers are valid as long as the program runs.
        let vm = unsafe { JavaVM::from_raw(activity.vm_as_ptr().cast()) }?;
        let object = unsafe { JObject::from_raw(activity.activity_as_ptr().cast()) };
        let mut env = vm.attach_current_thread()?;
        env.with_local_frame(8, |env| {
            let (what, text) = (env.new_string(what)?, env.new_string(text)?);
            let data = env.byte_array_from_slice(data)?;
            let arguments = [JValue::Object(&what), JValue::Object(&text), JValue::Object(&data)];
            let signature = "(Ljava/lang/String;Ljava/lang/String;[B)[B";
            let result = env.call_method(&object, "call", signature, &arguments)?.l()?;
            env.convert_byte_array(JByteArray::from(result))
        })
    };
    let mut result = run().map_err(|e| e.to_string())?;
    let failed = result.first() != Some(&0);
    result.drain(..1.min(result.len()));
    if failed { Err(String::from_utf8_lossy(&result).into_owned()) } else { Ok(result) }
}

fn ask(what: &str, text: &str) -> Result<String, String> {
    call(what, text, &[]).map(|b| String::from_utf8_lossy(&b).into_owned())
}

// Files. Instead of paths, Android has addresses, which look nothing like the name.

pub fn read(place: &Path) -> Result<Vec<u8>, String> {
    call("read", &place.to_string_lossy(), &[])
}

pub fn write(place: &Path, content: &[u8]) -> Result<(), String> {
    call("write", &place.to_string_lossy(), content).map(drop)
}

pub fn delete(place: &Path) {
    call("delete", &place.to_string_lossy(), &[]).ok();
}

pub fn file_name(place: &Path) -> String {
    let place = place.to_string_lossy();
    ask("name", &place).unwrap_or_else(|_| place.into_owned())
}

/// The same, but remembered, so that it can be asked for in every frame.
pub fn place_name(place: &Path) -> String {
    static KNOWN: Mutex<BTreeMap<PathBuf, String>> = Mutex::new(BTreeMap::new());
    let mut known = KNOWN.lock().unwrap();
    known.entry(place.to_owned()).or_insert_with(|| file_name(place)).clone()
}

/// The places and names of all files in a folder.
pub fn list(folder: &str) -> Result<Vec<(PathBuf, String)>, String> {
    let lines = ask("list", folder)?;
    let file = |line: &str| line.split_once('\t').map(|(a, b)| (a.into(), b.to_owned()));
    Ok(lines.lines().filter_map(file).collect())
}

/// Images that other programs want to open here.
pub fn take_opened() -> Vec<PathBuf> {
    let opened = std::mem::take(&mut INPUT.lock().unwrap().opened);
    opened.into_iter().map(PathBuf::from).collect()
}

/// An image that another program has copied.
pub fn copied_image() -> Option<engine::Image> {
    let file = call("copied image", "", &[]).ok().filter(|f| !f.is_empty())?;
    engine::codec::decode(&file).ok().map(|(image, _)| image)
}

/// The same as in the crate `rfd`, which does not know Android.
pub mod rfd {
    use super::*;
    use engine::codec::Format;

    #[derive(Default)]
    pub struct AsyncFileDialog {
        kind: Option<&'static str>,
        name: String,
    }

    pub struct FileHandle(PathBuf);

    impl FileHandle {
        pub fn path(&self) -> &Path {
            &self.0
        }
        pub fn file_name(&self) -> String {
            file_name(&self.0)
        }
        pub async fn read(&self) -> Vec<u8> {
            super::read(&self.0).unwrap_or_default()
        }
    }

    impl AsyncFileDialog {
        pub fn new() -> Self {
            Self::default()
        }
        /// Only the first one counts.
        pub fn add_filter(mut self, _: &str, extensions: &[impl AsRef<str>]) -> Self {
            let format = extensions.first().and_then(|e| Format::from_extension(e.as_ref()));
            self.kind.get_or_insert(format.map_or("application/octet-stream", |f| f.mime()));
            self
        }
        pub fn set_file_name(mut self, name: impl Into<String>) -> Self {
            self.name = name.into();
            self
        }
        /// Android goes back to the last folder by itself.
        pub fn set_directory(self, _: impl AsRef<Path>) -> Self {
            self
        }
        pub async fn pick_files(self) -> Option<Vec<FileHandle>> {
            let images = self.kind.is_some_and(|k| k.starts_with("image/"));
            let places = ask("open", if images { "image/*" } else { "*/*" }).ok()?;
            Some(places.lines().map(|p| FileHandle(p.into())).collect())
        }
        pub async fn pick_file(self) -> Option<FileHandle> {
            self.pick_files().await?.into_iter().next()
        }
        pub async fn pick_folder(self) -> Option<FileHandle> {
            let place = ask("folder", "").ok().filter(|p| !p.is_empty())?;
            Some(FileHandle(place.into()))
        }
        pub async fn save_file(self) -> Option<FileHandle> {
            let kind = self.kind.unwrap_or("application/octet-stream");
            let place = ask("create", &format!("{kind}\n{}", self.name)).ok()?;
            (!place.is_empty()).then(|| FileHandle(place.into()))
        }
    }
}

// Input

/// Adds what came from Java.
pub fn add_input(ctx: &Context, raw: &mut RawInput) {
    let (events, insets) = {
        let mut input = INPUT.lock().unwrap();
        (std::mem::take(&mut input.events), input.insets)
    };
    let scale = ctx.pixels_per_point();
    let [left, top, right, bottom] = insets.map(|v| v as f32 / scale);
    raw.safe_area_insets = Some(SafeAreaInsets(MarginF32 { left, right, top, bottom }));
    for event in events {
        raw.events.push(match event {
            Received::Event(event) => event,
            Received::Moved(x, y) => Event::PointerMoved(pos2(x, y) / scale),
            Received::Button(x, y, button, pressed, modifiers) => {
                Event::PointerButton { pos: pos2(x, y) / scale, button, pressed, modifiers }
            }
            Received::Paste => match copied_image() {
                Some(image) => Event::PasteImage(crate::clipboard::to_egui(&image).into()),
                None => Event::Paste(ask("copied text", "").unwrap_or_default()),
            },
        });
    }
}

/// Does what egui asks of the system, as far as winit cannot.
pub fn take_output(output: &FullOutput) {
    for command in &output.platform_output.commands {
        match command {
            OutputCommand::CopyText(text) => drop(ask("copy", text)),
            // The program keeps the image itself. What was copied before must not get
            // in its way.
            OutputCommand::CopyImage(_) => drop(ask("forget", "")),
            _ => {}
        }
    }
    static LAST: Mutex<CursorIcon> = Mutex::new(CursorIcon::Default);
    let icon = output.platform_output.cursor_icon;
    let mut last = LAST.lock().unwrap();
    if *last != icon {
        *last = icon;
        ask("cursor", &cursor(icon).to_string()).ok();
    }
}

/// The constants of `PointerIcon`.
fn cursor(icon: CursorIcon) -> i32 {
    match icon {
        CursorIcon::None => 0,
        CursorIcon::PointingHand => 1002,
        CursorIcon::Help => 1003,
        CursorIcon::Wait | CursorIcon::Progress => 1004,
        CursorIcon::Cell => 1006,
        CursorIcon::Crosshair => 1007,
        CursorIcon::Text => 1008,
        CursorIcon::VerticalText => 1009,
        CursorIcon::Alias => 1010,
        CursorIcon::Copy => 1011,
        CursorIcon::NoDrop | CursorIcon::NotAllowed => 1012,
        CursorIcon::AllScroll | CursorIcon::Move => 1013,
        CursorIcon::ResizeHorizontal
        | CursorIcon::ResizeEast
        | CursorIcon::ResizeWest
        | CursorIcon::ResizeColumn => 1014,
        CursorIcon::ResizeVertical
        | CursorIcon::ResizeNorth
        | CursorIcon::ResizeSouth
        | CursorIcon::ResizeRow => 1015,
        CursorIcon::ResizeNeSw | CursorIcon::ResizeNorthEast | CursorIcon::ResizeSouthWest => 1016,
        CursorIcon::ResizeNwSe | CursorIcon::ResizeNorthWest | CursorIcon::ResizeSouthEast => 1017,
        CursorIcon::ZoomIn => 1018,
        CursorIcon::ZoomOut => 1019,
        CursorIcon::Grab => 1020,
        CursorIcon::Grabbing => 1021,
        _ => 1000,
    }
}

fn modifiers(meta: i32) -> Modifiers {
    let has = |bits: i32| meta & bits != 0;
    // The right Alt key types other characters.
    let alt = has(0x10) || has(0x02) && !has(0x20);
    let ctrl = has(0x1000);
    Modifiers { alt, ctrl, shift: has(0x01), mac_cmd: false, command: ctrl }
}

fn receive(meta: i32, add: impl FnOnce(&mut Input, Modifiers)) {
    let mut input = INPUT.lock().unwrap();
    let modifiers = modifiers(meta);
    if input.modifiers != modifiers {
        input.modifiers = modifiers;
        input.events.push(Received::Event(Event::ModifiersChanged(modifiers)));
    }
    add(&mut input, modifiers);
    drop(input);
    if let Some(ctx) = CONTEXT.get() {
        ctx.request_repaint();
    }
}

#[unsafe(no_mangle)]
extern "system" fn Java_psp_MainActivity_pointer(
    _: JNIEnv<'_>,
    _: JClass<'_>,
    action: jint,
    x: jfloat,
    y: jfloat,
    buttons: jint,
    meta: jint,
) {
    const DOWN: i32 = 0;
    const UP: i32 = 1;
    const MOVE: i32 = 2;
    const CANCEL: i32 = 3;
    const EXIT: i32 = 10;
    receive(meta, |input, modifiers| {
        // Both buttons of a pen count like the right one of a mouse.
        let right = if buttons & (2 | 32 | 64) != 0 { 2 } else { 0 };
        let buttons = match action {
            UP | CANCEL => 0,
            // Fingers and pens have no button for touching the screen.
            DOWN | MOVE if buttons & 7 == 0 && right == 0 => 1,
            _ => buttons & 5 | right,
        };
        input.events.push(Received::Moved(x, y));
        let all = [
            (1, PointerButton::Primary),
            (2, PointerButton::Secondary),
            (4, PointerButton::Middle),
        ];
        for (bit, button) in all {
            let pressed = buttons & bit != 0;
            if pressed != (input.buttons & bit != 0) {
                input.events.push(Received::Button(x, y, button, pressed, modifiers));
            }
        }
        input.buttons = buttons;
        if action == EXIT && buttons == 0 {
            input.events.push(Received::Event(Event::PointerGone));
        }
    });
}

#[unsafe(no_mangle)]
extern "system" fn Java_psp_MainActivity_wheel(
    _: JNIEnv<'_>,
    _: JClass<'_>,
    x: jfloat,
    y: jfloat,
    meta: jint,
) {
    receive(meta, |input, modifiers| {
        input.events.push(Received::Event(Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(-x, y),
            phase: TouchPhase::Move,
            source: MouseWheelSource::Unknown,
            modifiers,
        }));
    });
}

/// `plain` is the character without any modifier, `typed` the one with them.
#[unsafe(no_mangle)]
extern "system" fn Java_psp_MainActivity_key(
    _: JNIEnv<'_>,
    _: JClass<'_>,
    down: jboolean,
    code: jint,
    plain: jint,
    typed: jint,
    meta: jint,
    repeat: jboolean,
) {
    let (pressed, repeat) = (down != 0, repeat != 0);
    receive(meta, |input, modifiers| {
        let key = key(code, plain);
        if pressed && modifiers.command && !modifiers.alt && !modifiers.shift {
            let event = match key {
                Some(Key::C) => Some(Received::Event(Event::Copy)),
                Some(Key::X) => Some(Received::Event(Event::Cut)),
                Some(Key::V) => Some(Received::Paste),
                _ => None,
            };
            if let Some(event) = event {
                return input.events.push(event);
            }
        }
        if let Some(key) = key {
            let physical_key = None;
            let event = Event::Key { key, physical_key, pressed, repeat, modifiers };
            input.events.push(Received::Event(event));
        }
        let typed = char::from_u32(typed as u32).filter(|c| !c.is_control());
        if let Some(c) = typed
            && pressed
            && !modifiers.ctrl
            && !modifiers.alt
        {
            input.events.push(Received::Event(Event::Text(c.to_string())));
        }
    });
}

/// From the constants of `KeyEvent`, or else from the character.
fn key(code: i32, plain: i32) -> Option<Key> {
    const FUNCTIONS: [Key; 12] = [
        Key::F1,
        Key::F2,
        Key::F3,
        Key::F4,
        Key::F5,
        Key::F6,
        Key::F7,
        Key::F8,
        Key::F9,
        Key::F10,
        Key::F11,
        Key::F12,
    ];
    Some(match code {
        // The back button of the system closes what Escape closes.
        4 | 111 => Key::Escape,
        19 => Key::ArrowUp,
        20 => Key::ArrowDown,
        21 => Key::ArrowLeft,
        22 => Key::ArrowRight,
        61 => Key::Tab,
        62 => Key::Space,
        66 | 160 => Key::Enter,
        67 => Key::Backspace,
        92 => Key::PageUp,
        93 => Key::PageDown,
        112 => Key::Delete,
        122 => Key::Home,
        123 => Key::End,
        124 => Key::Insert,
        131..=142 => FUNCTIONS[code as usize - 131],
        _ => {
            let character = char::from_u32(plain as u32).filter(|c| *c > ' ')?;
            return egui::Key::from_name(&character.to_uppercase().to_string());
        }
    })
}

#[unsafe(no_mangle)]
extern "system" fn Java_psp_MainActivity_insets(
    _: JNIEnv<'_>,
    _: JClass<'_>,
    left: jint,
    top: jint,
    right: jint,
    bottom: jint,
) {
    INPUT.lock().unwrap().insets = [left, top, right, bottom];
    if let Some(ctx) = CONTEXT.get() {
        ctx.request_repaint();
    }
}

#[unsafe(no_mangle)]
extern "system" fn Java_psp_MainActivity_opened(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    uri: JString<'_>,
) {
    if let Ok(uri) = env.get_string(&uri) {
        INPUT.lock().unwrap().opened.push(uri.into());
    }
    if let Some(ctx) = CONTEXT.get() {
        ctx.request_repaint();
    }
}
