//! Everything that differs between desktop and browser: background work, file
//! dialogs and warnings about unsaved changes.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use eframe::egui;
use engine::Image;
use engine::codec::{ExportOptions, Format};

#[cfg(target_os = "android")]
pub use crate::android::{file_name, place_name};
#[cfg(target_os = "android")]
use crate::android::{list, read, rfd, write};

// Android has its own versions of these.

#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn read(place: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(place).map_err(|e| e.to_string())
}

#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn write(place: &Path, content: &[u8]) -> Result<(), String> {
    std::fs::write(place, content).map_err(|e| e.to_string())
}

/// The places and names of all files in a folder.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn list(folder: &str) -> Result<Vec<(PathBuf, String)>, String> {
    let entries = std::fs::read_dir(folder).map_err(|e| e.to_string())?;
    let files = entries.flatten().map(|e| e.path()).filter(|f| f.is_file());
    Ok(files.map(|f| (f.clone(), file_name(&f))).collect())
}

/// How a file or folder is called.
#[cfg(not(target_os = "android"))]
pub fn file_name(place: &Path) -> String {
    place.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// How the place of a file or folder is shown.
#[cfg(not(target_os = "android"))]
pub fn place_name(place: &Path) -> String {
    place.display().to_string()
}

/// Work whose result arrives in a later frame.
pub struct Task<T>(Receiver<T>);

pub enum Progress<T> {
    Pending,
    Done(T),
    /// The work ended without a result.
    Failed,
}

impl<T: Send + 'static> Task<T> {
    /// Runs on another thread, or right away in the browser, which has none.
    pub fn run(ctx: &egui::Context, work: impl FnOnce() -> T + Send + 'static) -> Task<T> {
        let (sender, receiver) = channel();
        let ctx = ctx.clone();
        let work = move || {
            // Wakes the interface even if the work panics.
            let _wake = Wake(ctx);
            sender.send(work()).ok();
        };
        #[cfg(not(target_arch = "wasm32"))]
        std::thread::spawn(work);
        #[cfg(target_arch = "wasm32")]
        work();
        Task(receiver)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn run_async(
        ctx: &egui::Context,
        work: impl Future<Output = T> + Send + 'static,
    ) -> Task<T> {
        Task::run(ctx, move || pollster::block_on(work))
    }

    #[cfg(target_arch = "wasm32")]
    pub fn run_async(ctx: &egui::Context, work: impl Future<Output = T> + 'static) -> Task<T> {
        let (sender, receiver) = channel();
        let ctx = ctx.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let _wake = Wake(ctx);
            sender.send(work.await).ok();
        });
        Task(receiver)
    }

    pub fn poll(&self) -> Progress<T> {
        match self.0.try_recv() {
            Ok(value) => Progress::Done(value),
            Err(TryRecvError::Empty) => Progress::Pending,
            Err(TryRecvError::Disconnected) => Progress::Failed,
        }
    }
}

/// Compresses an image in the background.
#[cfg(not(target_arch = "wasm32"))]
pub fn encode(
    ctx: &egui::Context,
    image: Arc<Image>,
    options: ExportOptions,
) -> Task<Result<Vec<u8>, String>> {
    Task::run(ctx, move || engine::codec::encode(&image, &options))
}

#[cfg(target_arch = "wasm32")]
pub fn encode(
    ctx: &egui::Context,
    image: Arc<Image>,
    options: ExportOptions,
) -> Task<Result<Vec<u8>, String>> {
    Task::run_async(ctx, async move {
        if options.format == Format::WebP && !options.webp_lossless {
            let image = engine::codec::prepare(&image, &options);
            // Not every browser can do this; the engine always can, if not as well.
            if let Ok(Some(bytes)) = browser_webp(&image, options.webp_quality).await {
                return Ok(bytes);
            }
        }
        if matches!(options.format, Format::Heif | Format::Avif) {
            let image = engine::codec::prepare(&image, &options);
            if let Ok(result) = worker::encode(&image, &options).await {
                return result;
            }
        }
        engine::codec::encode(&image, &options)
    })
}

/// Does the slow work of compressing HEIF and AVIF beside the interface, which
/// would freeze otherwise. The worker runs this same program.
#[cfg(target_arch = "wasm32")]
mod worker {
    use engine::Image;
    use engine::codec::{self, Effort, ExportOptions, Format, HeifOptions, Subsampling};
    use js_sys::{Array, Promise, Reflect, Uint8Array};
    use wasm_bindgen::prelude::*;
    use wasm_bindgen_futures::JsFuture;

    #[wasm_bindgen]
    extern "C" {
        #[wasm_bindgen(thread_local_v2, js_namespace = ["import", "meta"], js_name = url)]
        static SCRIPT: String;
    }

    const SUBSAMPLINGS: [Subsampling; 3] =
        [Subsampling::None, Subsampling::Horizontal, Subsampling::Both];

    /// Called by the worker, with what [`encode`] sent.
    #[wasm_bindgen]
    pub fn encode_in_worker(
        avif: bool,
        width: u32,
        pixels: &[u8],
        lossless: bool,
        quality: u8,
        subsampling: usize,
        fast: bool,
    ) -> Result<Vec<u8>, String> {
        let effort = if fast { Effort::Fast } else { Effort::Balanced };
        let settings =
            HeifOptions { lossless, quality, subsampling: SUBSAMPLINGS[subsampling], effort };
        let format = if avif { Format::Avif } else { Format::Heif };
        let options =
            ExportOptions { format, heif: settings, avif: settings, ..Default::default() };
        let (pixels, _) = pixels.as_chunks::<4>();
        let height = pixels.len() as u32 / width;
        codec::encode(&Image::from_pixels(width, height, pixels.to_vec()), &options)
    }

    /// The outer error means that there is no worker. The image must be ready to be
    /// stored.
    pub async fn encode(
        image: &Image,
        options: &ExportOptions,
    ) -> Result<Result<Vec<u8>, String>, JsValue> {
        let avif = options.format == Format::Avif;
        let settings = if avif { &options.avif } else { &options.heif };
        let document = web_sys::window().and_then(|w| w.document()).ok_or("no document")?;
        let program = document
            .query_selector("link[rel=preload][as=fetch]")?
            .and_then(|link| link.get_attribute("href"))
            .ok_or("unknown program address")?;
        let program =
            web_sys::Url::new_with_base(&program, &document.base_uri()?.ok_or("no address")?)?;
        let script = format!(
            "import init, {{ encode_in_worker }} from {:?};
            onmessage = async (e) => {{
                try {{
                    await init({{ module_or_path: {:?} }});
                    postMessage({{ file: encode_in_worker(...e.data) }});
                }} catch (error) {{
                    postMessage({{ error: String(error) }});
                }}
            }};",
            SCRIPT.with(String::clone),
            program.href(),
        );
        let kind = web_sys::BlobPropertyBag::new();
        kind.set_type("text/javascript");
        let script = Array::of1(&script.into());
        let script = web_sys::Blob::new_with_str_sequence_and_options(&script, &kind)?;
        let url = web_sys::Url::create_object_url_with_blob(&script)?;
        let module = web_sys::WorkerOptions::new();
        module.set_type(web_sys::WorkerType::Module);
        let worker = web_sys::Worker::new_with_options(&url, &module)?;

        let subsampling = SUBSAMPLINGS.iter().position(|s| *s == settings.subsampling);
        let message = Array::new();
        for part in [
            avif.into(),
            image.width().into(),
            Uint8Array::from(image.bytes()).into(),
            settings.lossless.into(),
            settings.quality.into(),
            (subsampling.unwrap_or(0) as u32).into(),
            (settings.effort == Effort::Fast).into(),
        ] {
            message.push(&part);
        }
        let answer = Promise::new(&mut |resolve, reject| {
            worker.set_onmessage(Some(&resolve));
            worker.set_onerror(Some(&reject));
        });
        let sent = worker.post_message(&message);
        let answer = match sent {
            Ok(()) => JsFuture::from(answer).await,
            Err(e) => Err(e),
        };
        worker.terminate();
        web_sys::Url::revoke_object_url(&url)?;
        let answer = answer?.unchecked_into::<web_sys::MessageEvent>().data();
        let file = Reflect::get(&answer, &"file".into())?;
        if file.is_undefined() {
            let error = Reflect::get(&answer, &"error".into())?;
            return Ok(Err(error.as_string().unwrap_or_default()));
        }
        Ok(Ok(Uint8Array::new(&file).to_vec()))
    }
}

#[cfg(target_arch = "wasm32")]
async fn browser_webp(
    image: &Image,
    quality: u8,
) -> Result<Option<Vec<u8>>, wasm_bindgen::JsValue> {
    use wasm_bindgen::{Clamped, JsCast as _};
    use wasm_bindgen_futures::JsFuture;
    let (w, h) = (image.width(), image.height());
    let canvas = web_sys::OffscreenCanvas::new(w, h)?;
    let context: web_sys::OffscreenCanvasRenderingContext2d =
        canvas.get_context("2d")?.ok_or("no 2D canvas")?.unchecked_into();
    let data = web_sys::ImageData::new_with_u8_clamped_array_and_sh(Clamped(image.bytes()), w, h)?;
    context.put_image_data(&data, 0.0, 0.0)?;
    let options = web_sys::ImageEncodeOptions::new();
    options.set_type("image/webp");
    options.set_quality(quality as f64 / 100.0);
    let blob = JsFuture::from(canvas.convert_to_blob_with_options(&options)?).await?;
    let blob: web_sys::Blob = blob.unchecked_into();
    // Browsers silently fall back to PNG for formats that they cannot write.
    if blob.type_() != "image/webp" {
        return Ok(None);
    }
    let buffer = JsFuture::from(blob.array_buffer()).await?;
    Ok(Some(js_sys::Uint8Array::new(&buffer).to_vec()))
}

struct Wake(egui::Context);

impl Drop for Wake {
    fn drop(&mut self) {
        self.0.request_repaint();
    }
}

/// A file's name and its content, or what went wrong while reading it.
pub type Loaded = (String, Result<Vec<u8>, String>);

/// Lets the user choose images. The list is empty when they cancel.
pub fn open_images(ctx: &egui::Context) -> Task<Vec<Loaded>> {
    let all: Vec<&str> = Format::ALL.iter().flat_map(|f| f.extensions()).copied().collect();
    let mut dialog = rfd::AsyncFileDialog::new().add_filter("Images", &all);
    for f in Format::ALL {
        dialog = dialog.add_filter(f.name(), f.extensions());
    }
    let picked = dialog.pick_files();
    Task::run_async(ctx, async move {
        let mut files = Vec::new();
        for file in picked.await.unwrap_or_default() {
            #[cfg(not(target_arch = "wasm32"))]
            let content = read(file.path());
            #[cfg(target_arch = "wasm32")]
            let content = Ok(file.read().await);
            files.push((file.file_name(), content));
        }
        files
    })
}

/// Reads a file that was chosen elsewhere.
#[cfg(not(target_arch = "wasm32"))]
pub fn read_file(ctx: &egui::Context, place: PathBuf) -> Task<Vec<Loaded>> {
    Task::run(ctx, move || vec![(file_name(&place), read(&place))])
}

/// Lets the user choose font files.
pub fn open_fonts(ctx: &egui::Context) -> Task<Vec<Loaded>> {
    let picked =
        rfd::AsyncFileDialog::new().add_filter("Fonts", &["ttf", "otf", "ttc", "otc"]).pick_files();
    Task::run_async(ctx, async move {
        let mut files = Vec::new();
        for file in picked.await.unwrap_or_default() {
            files.push((file.file_name(), Ok(file.read().await)));
        }
        files
    })
}

/// Loads fonts that belong to the program, where those of the system are out of
/// reach.
#[cfg(not(target_arch = "wasm32"))]
pub fn fetch_fonts(_: &egui::Context) -> Vec<Task<Vec<Loaded>>> {
    Vec::new()
}

#[cfg(target_arch = "wasm32")]
pub fn fetch_fonts(ctx: &egui::Context) -> Vec<Task<Vec<Loaded>>> {
    let mut tasks = Vec::new();
    for family in ["Sans", "Serif", "Mono"] {
        for style in ["Regular", "Bold", "Italic", "BoldItalic"] {
            let name = format!("Liberation{family}-{style}.ttf");
            tasks.push(Task::run_async(ctx, async move {
                let content = fetch(&format!("fonts/{name}")).await;
                vec![(name, content.map_err(|_| "Check the connection.".to_owned()))]
            }));
        }
    }
    tasks
}

#[cfg(target_arch = "wasm32")]
async fn fetch(url: &str) -> Result<Vec<u8>, wasm_bindgen::JsValue> {
    use wasm_bindgen::JsCast as _;
    use wasm_bindgen_futures::JsFuture;
    let window = web_sys::window().ok_or("no window")?;
    let response = JsFuture::from(window.fetch_with_str(url)).await?;
    let response: web_sys::Response = response.unchecked_into();
    if !response.ok() {
        return Err(response.status_text().into());
    }
    let buffer = JsFuture::from(response.array_buffer()?).await?;
    Ok(js_sys::Uint8Array::new(&buffer).to_vec())
}

/// Lets the user choose files with gradients, or images.
pub fn open_materials(ctx: &egui::Context, gradients: bool) -> Task<Vec<Loaded>> {
    let images: Vec<&str> = Format::ALL.iter().flat_map(|f| f.extensions()).copied().collect();
    let dialog = rfd::AsyncFileDialog::new();
    let dialog = if gradients {
        dialog.add_filter("Gradients", &["jgd", "grd"])
    } else {
        dialog.add_filter("Images", &images)
    };
    let picked = dialog.pick_files();
    Task::run_async(ctx, async move {
        let mut files = Vec::new();
        for file in picked.await.unwrap_or_default() {
            files.push((file.file_name(), Ok(file.read().await)));
        }
        files
    })
}

#[cfg(not(target_arch = "wasm32"))]
pub fn choose_folder(ctx: &egui::Context) -> Task<Option<String>> {
    let picked = rfd::AsyncFileDialog::new().pick_folder();
    Task::run_async(ctx, async move {
        picked.await.map(|folder| folder.path().to_string_lossy().into_owned())
    })
}

/// Browsers have no folders to come back to.
#[cfg(target_arch = "wasm32")]
pub fn choose_folder(ctx: &egui::Context) -> Task<Option<String>> {
    Task::run(ctx, || None)
}

/// Reads the gradients or images in a folder.
#[cfg(not(target_arch = "wasm32"))]
pub fn read_folder(ctx: &egui::Context, path: String, gradients: bool) -> Task<Vec<Loaded>> {
    let wanted = move |file: &Path| {
        let extension = file.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        if gradients {
            matches!(&*extension, "jgd" | "grd")
        } else {
            Format::from_extension(&extension).is_some()
        }
    };
    Task::run(ctx, move || {
        let mut files = match list(&path) {
            Ok(files) => files,
            Err(e) => return vec![(place_name(Path::new(&path)), Err(e))],
        };
        files.retain(|(_, name)| wanted(Path::new(name)));
        files.sort();
        files.into_iter().map(|(place, name)| (name, read(&place))).collect()
    })
}

#[cfg(target_arch = "wasm32")]
pub fn read_folder(ctx: &egui::Context, _: String, _: bool) -> Task<Vec<Loaded>> {
    Task::run(ctx, Vec::new)
}

/// Lets the user choose a palette file.
pub fn open_palette(ctx: &egui::Context) -> Task<Vec<Loaded>> {
    let picked = rfd::AsyncFileDialog::new().add_filter("Palettes", &["pal"]).pick_file();
    Task::run_async(ctx, async move {
        let Some(file) = picked.await else {
            return Vec::new();
        };
        vec![(file.file_name(), Ok(file.read().await))]
    })
}

/// Saves something that is no image.
#[cfg(not(target_arch = "wasm32"))]
pub fn save_other(
    ctx: &egui::Context,
    kind: &str,
    extension: &str,
    name: &str,
    content: Vec<u8>,
) -> Task<Saved> {
    let picked = rfd::AsyncFileDialog::new()
        .add_filter(kind, &[extension])
        .set_file_name(format!("{name}.{extension}"))
        .save_file();
    Task::run_async(ctx, async move {
        let Some(file) = picked.await else {
            return Ok(None);
        };
        write(file.path(), &content)?;
        Ok(Some(file.file_name()))
    })
}

#[cfg(target_arch = "wasm32")]
pub fn save_other(
    ctx: &egui::Context,
    _: &str,
    extension: &str,
    name: &str,
    content: Vec<u8>,
) -> Task<Saved> {
    let name = format!("{name}.{extension}");
    let result = download(&name, "application/octet-stream", &content)
        .map(|()| Some(name))
        .map_err(|_| "The browser refused the download.".to_owned());
    Task::run(ctx, move || result)
}

/// Asks the system for the image on its clipboard. On desktop the answer arrives
/// as an event.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
pub fn read_clipboard(ctx: &egui::Context) -> Option<Task<Option<Image>>> {
    ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
    None
}

#[cfg(target_os = "android")]
pub fn read_clipboard(ctx: &egui::Context) -> Option<Task<Option<Image>>> {
    Some(Task::run(ctx, crate::android::copied_image))
}

#[cfg(target_arch = "wasm32")]
pub fn read_clipboard(ctx: &egui::Context) -> Option<Task<Option<Image>>> {
    // The user may refuse, or the browser may not support it.
    Some(Task::run_async(ctx, async { clipboard_image().await.ok().flatten() }))
}

#[cfg(target_arch = "wasm32")]
async fn clipboard_image() -> Result<Option<Image>, wasm_bindgen::JsValue> {
    use wasm_bindgen::JsCast as _;
    use wasm_bindgen_futures::JsFuture;
    let window = web_sys::window().ok_or("no window")?;
    let items = JsFuture::from(window.navigator().clipboard().read()).await?;
    for item in js_sys::Array::from(&items).iter() {
        let item: web_sys::ClipboardItem = item.unchecked_into();
        for kind in js_sys::Array::from(&item.types()).iter().filter_map(|t| t.as_string()) {
            if !kind.starts_with("image/") {
                continue;
            }
            let blob = JsFuture::from(item.get_type(&kind)).await?;
            let blob: web_sys::Blob = blob.unchecked_into();
            let buffer = JsFuture::from(blob.array_buffer()).await?;
            let bytes = js_sys::Uint8Array::new(&buffer).to_vec();
            if let Ok((image, _)) = engine::codec::decode(&bytes) {
                return Ok(Some(image));
            }
        }
    }
    Ok(None)
}

pub fn read_dropped(ctx: &egui::Context, file: egui::DroppedFileHandle) -> Task<Vec<Loaded>> {
    let name = file_name(file.path());
    #[cfg(not(target_arch = "wasm32"))]
    return Task::run(ctx, move || vec![(name, file.bytes())]);
    #[cfg(target_arch = "wasm32")]
    return Task::run_async(ctx, async move {
        let content = file.bytes_async().await;
        vec![(name, content)]
    });
}

/// `Ok(None)` means that the user cancelled, otherwise returns the final name.
pub type Saved = Result<Option<String>, String>;

/// `Ok(None)` means that the user cancelled, otherwise returns the final place. In
/// the browser it is only a name.
pub type Placed = Result<Option<PathBuf>, String>;

/// Asks where to save on desktop, or downloads in the browser. The dialog starts
/// where the image was saved `before`.
#[cfg(not(target_arch = "wasm32"))]
pub fn save_file(
    ctx: &egui::Context,
    name: String,
    before: &Option<PathBuf>,
    format: Format,
    content: Arc<Vec<u8>>,
) -> Task<Placed> {
    let mut dialog = rfd::AsyncFileDialog::new()
        .add_filter(format.name(), format.extensions())
        .set_file_name(name);
    if let Some(folder) = before.as_ref().and_then(|p| p.parent()) {
        dialog = dialog.set_directory(folder);
    }
    let picked = dialog.save_file();
    Task::run_async(ctx, async move {
        let Some(file) = picked.await else {
            return Ok(None);
        };
        let path = check_path(file.path(), format)?;
        write(&path, &content)?;
        Ok(Some(path))
    })
}

/// Saves to a known place, without asking.
#[cfg(not(target_arch = "wasm32"))]
pub fn write_file(
    ctx: &egui::Context,
    place: PathBuf,
    _: Format,
    content: Vec<u8>,
) -> Task<Result<(), String>> {
    Task::run(ctx, move || write(&place, &content))
}

#[cfg(target_arch = "wasm32")]
pub fn write_file(
    ctx: &egui::Context,
    place: PathBuf,
    format: Format,
    content: Vec<u8>,
) -> Task<Result<(), String>> {
    let result = download(&place.to_string_lossy(), format.mime(), &content)
        .map_err(|_| "The browser refused the download.".to_owned());
    Task::run(ctx, move || result)
}

#[cfg(not(target_arch = "wasm32"))]
fn wrong_extension(extension: &str, other: Format, format: Format) -> String {
    format!(
        "The name ends in “.{extension}”, which is for {} images, but the chosen format is {}.",
        other.name(),
        format.name()
    )
}

/// Android adds a missing extension itself, and has created the file already.
#[cfg(target_os = "android")]
fn check_path(path: &Path, format: Format) -> Result<PathBuf, String> {
    let name = PathBuf::from(file_name(path));
    let extension = name.extension().unwrap_or_default().to_string_lossy().into_owned();
    match Format::from_extension(&extension) {
        Some(other) if other != format => {
            crate::android::delete(path);
            Err(wrong_extension(&extension, other, format))
        }
        _ => Ok(path.to_owned()),
    }
}

/// Makes sure that the extension and the content agree.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn check_path(path: &Path, format: Format) -> Result<PathBuf, String> {
    let extension = path.extension().unwrap_or_default().to_string_lossy().into_owned();
    match Format::from_extension(&extension) {
        Some(f) if f == format => return Ok(path.to_owned()),
        Some(f) => return Err(wrong_extension(&extension, f, format)),
        None => {}
    }
    let mut full = path.as_os_str().to_owned();
    full.push(".");
    full.push(format.extensions()[0]);
    let full = PathBuf::from(full);
    // The save dialog only asked about the name without the extension.
    if full.exists() {
        return Err(format!("{} already exists. Please choose another name.", full.display()));
    }
    Ok(full)
}

#[cfg(target_arch = "wasm32")]
pub fn save_file(
    ctx: &egui::Context,
    name: String,
    _: &Option<PathBuf>,
    format: Format,
    content: Arc<Vec<u8>>,
) -> Task<Placed> {
    let result = download(&name, format.mime(), &content)
        .map(|()| Some(name.into()))
        .map_err(|_| "The browser refused the download.".to_owned());
    Task::run(ctx, move || result)
}

#[cfg(target_arch = "wasm32")]
fn download(name: &str, mime: &str, content: &[u8]) -> Result<(), wasm_bindgen::JsValue> {
    use wasm_bindgen::JsCast as _;
    let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(content));
    let options = web_sys::BlobPropertyBag::new();
    options.set_type(mime);
    let blob = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &options)?;
    let url = web_sys::Url::create_object_url_with_blob(&blob)?;
    let document = web_sys::window().and_then(|w| w.document()).ok_or("no document")?;
    let link: web_sys::HtmlAnchorElement = document.create_element("a")?.unchecked_into();
    link.set_href(&url);
    link.set_download(name);
    link.click();
    // Revoking the URL right away could cancel the download in some browsers.
    let revoke = wasm_bindgen::closure::Closure::once_into_js(move || {
        web_sys::Url::revoke_object_url(&url).ok();
    });
    web_sys::window()
        .ok_or("no window")?
        .set_timeout_with_callback_and_timeout_and_arguments_0(revoke.unchecked_ref(), 60_000)?;
    Ok(())
}

/// Makes the browser ask before the page is closed.
#[cfg(target_arch = "wasm32")]
pub fn warn_before_leaving(unsaved: bool) {
    use wasm_bindgen::{JsCast as _, closure::Closure};
    thread_local! {
        static HANDLER: Closure<dyn FnMut(web_sys::Event)> =
            Closure::new(|e: web_sys::Event| e.prevent_default());
    }
    if let Some(window) = web_sys::window() {
        HANDLER.with(|h| window.set_onbeforeunload(unsaved.then(|| h.as_ref().unchecked_ref())));
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn extensions_must_match_the_format() {
        let ok = |p, f| check_path(Path::new(p), f).unwrap().to_string_lossy().into_owned();
        assert_eq!(ok("/none/a.JPEG", Format::Jpeg), "/none/a.JPEG");
        assert_eq!(ok("/none/a", Format::Png), "/none/a.png");
        assert_eq!(ok("/none/v1.2", Format::WebP), "/none/v1.2.webp");
        assert!(check_path(Path::new("/none/a.jpg"), Format::Png).is_err());
    }

    #[test]
    fn tasks_report_results_and_crashes() {
        let ctx = egui::Context::default();
        let wait = |t: Task<i32>| loop {
            match t.poll() {
                Progress::Pending => std::thread::yield_now(),
                Progress::Done(v) => return Some(v),
                Progress::Failed => return None,
            }
        };
        assert_eq!(wait(Task::run(&ctx, || 7)), Some(7));
        assert_eq!(wait(Task::run(&ctx, || panic!("expected by the test"))), None);
    }
}
