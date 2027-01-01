//! The user interface, shared by the desktop and browser versions.

mod actions;
#[cfg(target_os = "android")]
pub mod android;
pub mod app;
mod canvas;
mod clipboard;
mod dialogs;
pub mod guides;
mod handles;
pub mod icons;
pub mod materials;
mod menus;
mod panel;
mod platform;
pub mod preferences;
mod preview;
pub mod text;
pub mod tools;

pub use app::App;
