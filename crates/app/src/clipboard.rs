//! Copying to and pasting from the clipboard of the system.

use std::sync::Arc;

use eframe::egui::{Color32, ColorImage, Context, Event};
use engine::{Document, Image, palette};

use crate::actions::Action;
use crate::app::App;
use crate::platform::{self, Progress, Task};

/// The entries of the Paste submenu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PasteAs {
    NewImage,
    NewLayer,
    NewSelection,
    /// Without the pixels that have the background colour.
    Transparent,
    /// Stretched to the size of the selection.
    Into,
}

impl PasteAs {
    pub const ALL: [PasteAs; 5] = [
        PasteAs::NewImage,
        PasteAs::NewLayer,
        PasteAs::NewSelection,
        PasteAs::Transparent,
        PasteAs::Into,
    ];

    pub fn name(self) -> &'static str {
        match self {
            PasteAs::NewImage => "As New Image",
            PasteAs::NewLayer => "As New Layer",
            PasteAs::NewSelection => "As New Selection",
            PasteAs::Transparent => "As Transparent Selection",
            PasteAs::Into => "Into Selection",
        }
    }
}

/// Waiting for the system to deliver what is on its clipboard.
pub struct Pasting {
    how: PasteAs,
    /// Frames until it is assumed that there is no image.
    patience: u32,
    /// Browsers answer in their own time.
    task: Option<Task<Option<Image>>>,
}

pub(crate) fn to_egui(image: &Image) -> ColorImage {
    let size = [image.width() as usize, image.height() as usize];
    let color = |p: &[u8; 4]| {
        if cfg!(target_arch = "wasm32") {
            // eframe 0.38 writes the bytes to a PNG file as they are, which must
            // not be multiplied by alpha.
            Color32::from_rgba_premultiplied(p[0], p[1], p[2], p[3])
        } else {
            Color32::from_rgba_unmultiplied(p[0], p[1], p[2], p[3])
        }
    };
    ColorImage::new(size, image.pixels().iter().map(color).collect())
}

fn from_egui(image: &ColorImage) -> Option<Image> {
    let [w, h] = image.resolution().map(|v| v as u32);
    Image::check_size(w, h).ok()?;
    let pixels = image.pixels().iter().map(|c| c.to_srgba_unmultiplied()).collect();
    Some(Image::from_pixels(w, h, pixels))
}

impl App {
    /// Whether pasting could work. Only asking for it tells what other programs
    /// have copied, so on most systems this is always possible.
    pub(crate) fn has_clipboard(&self) -> bool {
        self.clipboard.is_some() || self.system_clipboard
    }

    pub(crate) fn copy(&mut self, ctx: &Context, merged: bool) {
        if let Some(doc) = self.active_document() {
            let image = doc.copied(merged);
            ctx.copy_image(to_egui(&image));
            self.clipboard = Some(Arc::new(image));
        }
    }

    pub(crate) fn start_paste(&mut self, ctx: &Context, how: PasteAs) {
        if self.pasting.is_none() {
            let task = platform::read_clipboard(ctx);
            self.pasting = Some(Pasting { how, patience: 3, task });
            ctx.request_repaint();
        }
    }

    /// Handles what the system sends for Ctrl+X, Ctrl+C and Ctrl+V.
    pub(crate) fn poll_clipboard(&mut self, ctx: &Context) {
        if self.dialog.is_some() || ctx.egui_wants_keyboard_input() {
            return;
        }
        let mut received = None;
        for event in ctx.input(|i| i.events.clone()) {
            match event {
                Event::Cut => self.run(ctx, Action::Cut),
                Event::Copy => self.run(ctx, Action::Copy),
                Event::Paste(_) => received = received.or(Some(None)),
                Event::PasteImage(image) => received = Some(from_egui(&image)),
                _ => {}
            }
        }
        let Some(pasting) = &mut self.pasting else {
            if let Some(image) = received {
                self.finish_paste(PasteAs::NewImage, image);
            }
            return;
        };
        let how = pasting.how;
        match pasting.task.as_ref().map(|t| t.poll()) {
            Some(Progress::Pending) => return,
            Some(Progress::Done(image)) => received = Some(image),
            Some(Progress::Failed) => received = Some(None),
            None => {}
        }
        if received.is_none() && pasting.patience > 0 {
            pasting.patience -= 1;
            ctx.request_repaint();
            return;
        }
        self.pasting = None;
        self.finish_paste(how, received.flatten());
    }

    fn finish_paste(&mut self, how: PasteAs, received: Option<Image>) {
        // Our own copy is more precise than what comes back from the system.
        let own = self.clipboard.clone().filter(|own| {
            received.as_ref().is_none_or(|image| {
                image.bounds() == own.bounds()
                    && image.pixels().iter().zip(own.pixels()).all(|(a, b)| {
                        let near = |c: usize| {
                            let dim = |p: &[u8; 4]| p[c] as i32 * p[3] as i32 / 255;
                            (dim(a) - dim(b)).abs() < 5
                        };
                        a[3].abs_diff(b[3]) < 3 && (0..3).all(near)
                    })
            })
        });
        let Some(image) = own.or(received.map(Arc::new)) else {
            self.problems.push("There is no image on the clipboard.".into());
            return;
        };
        let background = self.tools.background;
        if how == PasteAs::NewImage {
            let name = format!("Image{}", self.next_id);
            let doc = Document::new((*image).clone());
            return self.add_document(name, doc);
        }
        let Some(w) = self.active_window() else {
            return;
        };
        let place = w.view.paste_place(&w.doc);
        let at = w.doc.paste_position(&image, place);
        match how {
            PasteAs::NewLayer => w.doc.paste_layer("Paste As New Layer", &image, at),
            PasteAs::NewSelection => w.doc.paste_floating("Paste As New Selection", &image, at),
            PasteAs::Transparent => {
                let image = palette::hide_color(&image, background);
                w.doc.paste_floating("Paste As Transparent Selection", &image, at);
            }
            PasteAs::Into if w.doc.layer().has_pixels() => {
                w.doc.paste_into("Paste Into Selection", &image);
            }
            PasteAs::Into => self.problems.push("Vector layers have no pixels.".into()),
            PasteAs::NewImage => unreachable!(),
        }
        if matches!(how, PasteAs::NewSelection | PasteAs::Transparent) {
            // Ready to be moved.
            self.tools.tool = crate::tools::Tool::Selection;
        }
    }
}
