//! Saving, with a preview of the result and its size.

use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui::{self, Context, Slider, Ui};
use engine::Image;
use engine::codec::{
    BmpDepth, Effort, ExportOptions, Format, HeifOptions, PngColors, PngCompression, Subsampling,
};

use super::{Dialog, Outcome, buttons, dialog, file_size};
use crate::app::App;
use crate::platform::{Placed, Progress, Task, encode, save_file};
use crate::preview::Preview;
use crate::tools::combo;

type Encoding = Task<Result<Vec<u8>, String>>;

/// An encoded file and how it looks when opened again.
struct Encoded {
    options: ExportOptions,
    result: Result<(Arc<Vec<u8>>, Image), String>,
}

pub struct SaveDialog {
    /// Number of the window.
    id: u64,
    options: ExportOptions,
    /// File name without the extension. Only browsers need to ask for it, as they
    /// have no dialog of their own.
    stem: String,
    /// Where the image was saved before.
    place: Option<PathBuf>,
    image: Arc<Image>,
    has_transparency: bool,
    /// The document state that is being saved.
    version: u64,
    preview: Preview,
    encoding: Option<(ExportOptions, Encoding)>,
    decoding: Option<Task<Encoded>>,
    encoded: Option<Encoded>,
    saving: Option<Task<Placed>>,
    error: Option<String>,
}

impl SaveDialog {
    pub fn new(
        id: u64,
        options: ExportOptions,
        name: &str,
        place: Option<PathBuf>,
        image: Arc<Image>,
        version: u64,
    ) -> Self {
        let stem = match name.rsplit_once('.') {
            Some((stem, e)) if !stem.is_empty() && Format::from_extension(e).is_some() => stem,
            _ => name,
        };
        Self {
            id,
            options,
            stem: stem.to_owned(),
            place,
            has_transparency: image.has_transparency(),
            version,
            preview: Preview::new([image.width() as f32 / 2.0, image.height() as f32 / 2.0]),
            image,
            encoding: None,
            decoding: None,
            encoded: None,
            saving: None,
            error: None,
        }
    }

    /// Returns the place of the file once the image was saved.
    fn update(&mut self, ctx: &Context) -> Option<PathBuf> {
        if let Some(task) = &self.saving {
            match task.poll() {
                Progress::Pending => {}
                Progress::Done(result) => {
                    self.saving = None;
                    match result {
                        Ok(Some(place)) => return Some(place),
                        Ok(None) => {}
                        Err(e) => self.error = Some(e),
                    }
                }
                Progress::Failed => {
                    self.saving = None;
                    self.error = Some("The image could not be saved.".into());
                }
            }
        }
        if let Some((options, task)) = &self.encoding {
            let result = match task.poll() {
                Progress::Pending => return None,
                Progress::Done(result) => result,
                Progress::Failed => Err("The image could not be encoded.".into()),
            };
            let options = options.clone();
            self.encoding = None;
            self.decoding = Some(Task::run(ctx, move || {
                // Reading the file back proves that it is intact.
                let result =
                    result.and_then(|b| engine::codec::decode(&b).map(|(i, _)| (Arc::new(b), i)));
                Encoded { options, result }
            }));
        }
        if let Some(task) = &self.decoding {
            match task.poll() {
                Progress::Pending => return None,
                Progress::Done(encoded) => self.encoded = Some(encoded),
                Progress::Failed => {
                    let result = Err("The image could not be encoded.".into());
                    self.encoded = Some(Encoded { options: self.options.clone(), result });
                }
            }
            self.decoding = None;
        }
        // While a slider is being dragged, wait for its final value.
        if !self.is_current() && !ctx.input(|i| i.pointer.any_down()) {
            let options = self.options.clone();
            let task = encode(ctx, self.image.clone(), options.clone());
            self.encoding = Some((options, task));
        }
        None
    }

    fn is_current(&self) -> bool {
        self.encoded.as_ref().is_some_and(|e| e.options == self.options)
    }

    fn content(&mut self, ui: &mut Ui) -> Outcome<()> {
        let decoded = self.encoded.as_ref().and_then(|e| e.result.as_ref().ok());
        let stamp = decoded.map_or(0, |(bytes, _)| Arc::as_ptr(bytes) as usize);
        let stamp_id = ui.scope_id().with("stamp");
        let changed = ui.data_mut(|d| d.get_temp::<usize>(stamp_id)) != Some(stamp);
        ui.data_mut(|d| d.insert_temp(stamp_id, stamp));
        let original = self.image.bytes().len();
        let before = format!("Uncompressed: {}", file_size(original));
        let after = match decoded {
            _ if !self.is_current() => "Compressing…".to_owned(),
            Some((bytes, _)) => {
                let percent = bytes.len() as f32 / original as f32 * 100.0;
                format!("Compressed: {} ({percent:.1} %)", file_size(bytes.len()))
            }
            None => String::new(),
        };
        self.preview.show(ui, &self.image, changed, [&before, &after], |r| {
            decoded.map(|(_, image)| image.crop(r).pixels().to_vec())
        });
        if let Some(Encoded { result: Err(e), .. }) = &self.encoded
            && self.is_current()
        {
            ui.colored_label(ui.visuals().error_fg_color, e);
        }
        ui.separator();

        ui.add_enabled_ui(self.saving.is_none(), |ui| {
            egui::Grid::new("options").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                if cfg!(target_arch = "wasm32") {
                    let label_id = ui.label("File name:").id;
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut self.stem).desired_width(220.0))
                            .labelled_by(label_id);
                        ui.label(format!(".{}", self.options.format.extensions()[0]));
                    });
                    ui.end_row();
                }
                ui.label("Format:");
                ui.horizontal(|ui| {
                    for f in Format::ALL {
                        ui.selectable_value(&mut self.options.format, f, f.name());
                    }
                });
                ui.end_row();
                options_ui(ui, &mut self.options, self.has_transparency);
            });
        });
        if let Some(e) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, e);
        }

        let ready = self.encoded.as_ref().filter(|_| self.is_current() && self.saving.is_none());
        let bytes = ready.and_then(|e| e.result.as_ref().ok()).map(|(b, _)| b.clone());
        let accept = if cfg!(target_arch = "wasm32") { "Download" } else { "Save…" };
        let named = !self.stem.trim().is_empty();
        match (buttons(ui, accept, bytes.is_some() && named), bytes) {
            // The system's save dialog cannot be taken back.
            (Outcome::Cancelled, _) if self.saving.is_none() => Outcome::Cancelled,
            (Outcome::Accepted(()), Some(bytes)) => {
                let format = self.options.format;
                let name = format!("{}.{}", self.stem.trim(), format.extensions()[0]);
                self.error = None;
                self.saving = Some(save_file(ui.ctx(), name, &self.place, format, bytes));
                Outcome::Open
            }
            _ => Outcome::Open,
        }
    }
}

fn subsampling_row(ui: &mut Ui, value: &mut Subsampling, enabled: bool) {
    let label_id = ui.label("Colour detail:").id;
    let all = [Subsampling::None, Subsampling::Horizontal, Subsampling::Both];
    ui.add_enabled_ui(enabled, |ui| {
        combo(ui, "subsampling", value, &all, |s| match s {
            Subsampling::None => "Full (4:4:4)",
            Subsampling::Horizontal => "Half (4:2:2)",
            Subsampling::Both => "Quarter (4:2:0)",
        })
        .labelled_by(label_id);
    });
    ui.end_row();
}

/// For HEIF and AVIF.
fn heif_ui(ui: &mut Ui, o: &mut HeifOptions) {
    ui.label("Compression:");
    ui.horizontal(|ui| {
        ui.selectable_value(&mut o.lossless, false, "Lossy");
        ui.selectable_value(&mut o.lossless, true, "Lossless");
        ui.separator();
        ui.selectable_value(&mut o.effort, Effort::Fast, "Fast");
        ui.selectable_value(&mut o.effort, Effort::Balanced, "Smaller");
    });
    ui.end_row();
    let label_id = ui.label("Quality:").id;
    ui.add_enabled(!o.lossless, Slider::new(&mut o.quality, 0..=100)).labelled_by(label_id);
    ui.end_row();
    subsampling_row(ui, &mut o.subsampling, !o.lossless);
    if o.lossless || o.subsampling != Subsampling::Both {
        ui.label("");
        ui.weak("Some programs can only open lossy files with quarter colour detail.");
        ui.end_row();
    }
}

fn options_ui(ui: &mut Ui, o: &mut ExportOptions, has_transparency: bool) {
    let mut palette = false;
    match o.format {
        Format::Png => {
            ui.label("Colours:");
            ui.horizontal(|ui| {
                ui.selectable_value(&mut o.png_colors, PngColors::TrueColor, "16 million");
                ui.selectable_value(&mut o.png_colors, PngColors::Palette, "Palette");
                ui.selectable_value(&mut o.png_colors, PngColors::Grey, "Greyscale");
            });
            ui.end_row();
            palette = o.png_colors == PngColors::Palette;
            ui.label("Compression:");
            ui.horizontal(|ui| {
                ui.selectable_value(&mut o.png_compression, PngCompression::Fast, "Fast");
                ui.selectable_value(&mut o.png_compression, PngCompression::Balanced, "Balanced");
                ui.selectable_value(&mut o.png_compression, PngCompression::High, "Smallest");
            });
            ui.end_row();
        }
        Format::Jpeg => {
            let label_id = ui.label("Quality:").id;
            ui.add(Slider::new(&mut o.jpeg_quality, 1..=100)).labelled_by(label_id);
            ui.end_row();
            subsampling_row(ui, &mut o.jpeg_subsampling, !o.jpeg_grey);
            ui.label("Encoding:");
            ui.horizontal(|ui| {
                ui.selectable_value(&mut o.jpeg_progressive, false, "Standard");
                ui.selectable_value(&mut o.jpeg_progressive, true, "Progressive");
                ui.checkbox(&mut o.jpeg_grey, "Greyscale");
            });
            ui.end_row();
        }
        Format::WebP => {
            ui.label("Compression:");
            ui.horizontal(|ui| {
                ui.selectable_value(&mut o.webp_lossless, false, "Lossy");
                ui.selectable_value(&mut o.webp_lossless, true, "Lossless");
            });
            ui.end_row();
            let label_id = ui.label("Quality:").id;
            ui.add_enabled(!o.webp_lossless, Slider::new(&mut o.webp_quality, 0..=100))
                .labelled_by(label_id);
            ui.end_row();
        }
        Format::Heif => heif_ui(ui, &mut o.heif),
        Format::Avif => heif_ui(ui, &mut o.avif),
        Format::Bmp => {
            ui.label("Bit depth:");
            ui.horizontal(|ui| {
                ui.selectable_value(&mut o.bmp_depth, BmpDepth::Bits24, "24 bits");
                ui.selectable_value(&mut o.bmp_depth, BmpDepth::Bits32, "32 bits (alpha)");
                ui.selectable_value(&mut o.bmp_depth, BmpDepth::Palette, "8 bits");
                ui.selectable_value(&mut o.bmp_depth, BmpDepth::Grey, "8 bits grey");
            });
            ui.end_row();
            palette = o.bmp_depth == BmpDepth::Palette;
        }
    }
    if palette {
        let label_id = ui.label("Palette:").id;
        ui.horizontal(|ui| {
            ui.add(Slider::new(&mut o.palette_size, 2..=256).suffix(" colours"))
                .labelled_by(label_id);
            ui.checkbox(&mut o.dither, "Dithering");
        });
        ui.end_row();
    }
    if has_transparency {
        ui.label("Transparency:");
        ui.horizontal(|ui| {
            let supported = o.supports_transparency();
            ui.add_enabled_ui(supported, |ui| {
                let mut keep = o.keeps_transparency();
                if ui.checkbox(&mut keep, "Keep").changed() {
                    o.transparency = keep;
                }
            });
            if !o.keeps_transparency() {
                ui.label("Replace with:");
                ui.color_edit_button_srgb(&mut o.matte);
            }
        });
        ui.end_row();
    }
}

impl Dialog for SaveDialog {
    fn show(&mut self, ctx: &Context, app: &mut App) -> bool {
        if let Some(place) = self.update(ctx) {
            app.was_saved(self.id, self.version, place, self.options.clone());
        } else if let Outcome::Open = dialog(ctx, "Save As", |ui| self.content(ui)) {
            return false;
        }
        app.save_options = self.options.clone();
        true
    }
}
