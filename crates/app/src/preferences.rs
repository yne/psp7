//! How the interface looks and behaves.

use eframe::egui::{self, Color32, Context, FontData, FontDefinitions, FontFamily, Id, Ui, Vec2};
use serde::{Deserialize, Serialize};

use crate::materials::Kind;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Theme {
    Light,
    Dark,
    System,
}

impl Theme {
    pub const ALL: [Theme; 3] = [Theme::Light, Theme::Dark, Theme::System];

    pub fn name(self) -> &'static str {
        match self {
            Theme::Light => "Light",
            Theme::Dark => "Dark",
            Theme::System => "Like the system",
        }
    }
}

/// Settings that are kept when the program ends. Missing ones get their default.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub theme: Theme,
    /// The colour of whatever is active.
    pub accent: [u8; 3],
    /// Around the images.
    pub bench: [u8; 3],
    /// Behind the transparent parts of images.
    pub canvas: [u8; 3],
    /// Whether every other square there has a slightly different colour.
    pub checkerboard: bool,
    /// A font family, or the built-in one.
    pub font: Option<String>,
    pub text_size: f32,
    /// Whether letters are aligned to the pixels of the screen.
    pub hinting: bool,
    /// In percent, for everything.
    pub zoom: u32,
    /// In percent, for the space around and between things.
    pub spacing: u32,
    pub rounding: u8,
    pub shadows: bool,
    /// Whether scroll bars only show up when they are needed.
    pub hidden_bars: bool,
    /// Duration in milliseconds.
    pub animation: u32,
    pub smooth_scrolling: bool,
    /// In milliseconds.
    pub tooltip_delay: u32,
    /// Where to look for gradients, patterns and textures.
    pub folders: [Vec<String>; 3],
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            theme: Theme::Light,
            accent: [49, 106, 197],
            bench: [128; 3],
            canvas: [255; 3],
            checkerboard: true,
            font: None,
            text_size: BASE,
            hinting: true,
            zoom: 100,
            spacing: 100,
            rounding: 2,
            shadows: true,
            hidden_bars: true,
            animation: 0,
            smooth_scrolling: false,
            tooltip_delay: 500,
            folders: Default::default(),
        }
    }
}

/// The usual text size, which all fixed sizes refer to.
const BASE: f32 = 13.0;

/// How much larger than usual the text is.
pub fn scale(ui: &Ui) -> f32 {
    egui::TextStyle::Body.resolve(ui.style()).size / BASE
}

/// The colour of whatever is active.
pub fn accent(ui: &Ui) -> Color32 {
    // There are no links that would need it.
    ui.visuals().hyperlink_color
}

/// The colour around the images.
pub fn bench(ctx: &Context) -> Color32 {
    backgrounds(ctx).0
}

/// The colours of the squares behind the transparent parts of images.
pub fn squares(ctx: &Context) -> [Color32; 2] {
    backgrounds(ctx).1
}

type Backgrounds = (Color32, [Color32; 2]);

fn backgrounds(ctx: &Context) -> Backgrounds {
    let known = ctx.data(|d| d.get_temp(Id::unique("backgrounds")));
    known.unwrap_or_else(|| Preferences::default().backgrounds())
}

/// A grey for the light and one for the dark theme.
pub fn shade(ui: &Ui, light: u8, dark: u8) -> Color32 {
    Color32::from_gray(if ui.visuals().dark_mode { dark } else { light })
}

/// A blue that can be seen on the paper of diagrams.
pub fn shade_blue(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(90, 130, 255)
    } else {
        Color32::from_rgb(0, 0, 230)
    }
}

/// White or black, whichever can be read better.
pub fn on_accent(ui: &Ui) -> Color32 {
    let [r, g, b, _] = accent(ui).to_array().map(u32::from);
    if r * 299 + g * 587 + b * 114 > 150_000 { Color32::BLACK } else { Color32::WHITE }
}

impl Preferences {
    pub fn folders(&mut self, kind: Kind) -> &mut Vec<String> {
        &mut self.folders[kind as usize]
    }

    fn backgrounds(&self) -> Backgrounds {
        let color = |[r, g, b]: [u8; 3]| Color32::from_rgb(r, g, b);
        let other = if !self.checkerboard {
            self.canvas
        } else if self.canvas.iter().any(|v| *v >= 128) {
            self.canvas.map(|v| (v as u32 * 4 / 5) as u8)
        } else {
            self.canvas.map(|v| v + (255 - v) / 5)
        };
        (color(self.bench), [color(self.canvas), color(other)])
    }

    /// Light, dense and square by default, in the spirit of the original.
    pub fn apply(&self, ctx: &Context) {
        ctx.set_theme(match self.theme {
            Theme::Light => egui::ThemePreference::Light,
            Theme::Dark => egui::ThemePreference::Dark,
            Theme::System => egui::ThemePreference::System,
        });
        ctx.data_mut(|d| d.insert_temp(Id::unique("backgrounds"), self.backgrounds()));
        ctx.set_zoom_factor(self.zoom.clamp(50, 300) as f32 / 100.0);
        // Ctrl+Plus would scale the interface instead of the image.
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        for theme in [egui::Theme::Light, egui::Theme::Dark] {
            ctx.style_mut_of(theme, |style| self.apply_style(theme, style));
        }
    }

    fn apply_style(&self, theme: egui::Theme, style: &mut egui::Style) {
        *style = egui::Style { visuals: theme.default_visuals(), ..Default::default() };
        style.animation_time = self.animation as f32 / 1000.0;
        if !self.smooth_scrolling {
            style.scroll_animation = egui::style::ScrollAnimation::none();
        }
        // Labels are no text to copy, and selecting them gets in the way.
        style.interaction.selectable_labels = false;
        style.interaction.tooltip_delay = self.tooltip_delay as f32 / 1000.0;

        let scale = self.text_size.clamp(8.0, 30.0) / BASE;
        style.text_styles.values_mut().for_each(|font| font.size *= scale);
        let space = scale * self.spacing.clamp(50, 200) as f32 / 100.0;
        let s = &mut style.spacing;
        let margin = |m: egui::Margin| egui::Margin::same((m.left as f32 * space).round() as i8);
        s.item_spacing *= space;
        s.button_padding *= space;
        s.window_margin = margin(s.window_margin);
        s.menu_margin = margin(s.menu_margin);
        s.interact_size = s.interact_size * Vec2::new(scale, (scale + space) / 2.0);
        s.indent *= scale;
        s.icon_width *= scale;
        s.icon_width_inner *= scale;
        s.icon_spacing *= scale;
        s.slider_width *= scale;
        s.combo_width *= scale;
        if !self.hidden_bars {
            s.scroll = egui::style::ScrollStyle::solid();
        }

        let v = &mut style.visuals;
        let dark = theme == egui::Theme::Dark;
        v.text_options.font_hinting = self.hinting;
        let [r, g, b] = self.accent;
        let accent = Color32::from_rgb(r, g, b);
        v.hyperlink_color = accent;
        if self.accent != Self::default().accent {
            let paper = if dark { Color32::BLACK } else { Color32::WHITE };
            v.selection.bg_fill = accent.lerp_to_gamma(paper, 0.55);
            v.selection.stroke.color = accent.lerp_to_gamma(v.strong_text_color(), 0.7);
        }
        let paper = Color32::from_gray(if dark { 40 } else { 244 });
        (v.panel_fill, v.window_fill) = (paper, paper);
        v.error_fg_color = if dark { Color32::from_rgb(255, 120, 110) } else { Color32::DARK_RED };
        let round = self.rounding.min(20);
        // Windows were square before the corners could be chosen.
        let outer = if round > 2 { round } else { 0 };
        v.window_corner_radius = outer.into();
        v.menu_corner_radius = outer.into();
        v.window_shadow = if self.shadows {
            egui::Shadow {
                offset: [2, 2],
                blur: 6,
                spread: 0,
                color: Color32::from_black_alpha(if dark { 140 } else { 60 }),
            }
        } else {
            egui::Shadow::NONE
        };
        v.popup_shadow = v.window_shadow;
        for w in [
            &mut v.widgets.noninteractive,
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            w.corner_radius = round.into();
        }
    }
}

/// Uses a font for the interface. Characters that it does not have come from others.
pub fn set_font(ctx: &Context, file: Option<(Vec<u8>, u32)>) {
    let mut fonts = FontDefinitions::default();
    if let Some((file, index)) = file {
        let mut data = FontData::from_owned(file);
        data.index = index;
        fonts.font_data.insert("chosen".into(), data.into());
        fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "chosen".into());
    }
    ctx.set_fonts(fonts);
}
