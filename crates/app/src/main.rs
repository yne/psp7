#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

/// Android loads a library instead, from `crates/android`.
#[cfg(target_os = "android")]
fn main() {}

#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn main() -> eframe::Result {
    use eframe::egui;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1200.0, 800.0])
            // Names the folder of the settings.
            .with_app_id("psp"),
        ..Default::default()
    };
    eframe::run_native(
        "Paint Shop Portable",
        options,
        Box::new(|cc| {
            let mut app = app::App::new(cc);
            for path in std::env::args_os().skip(1) {
                app.open_path(&cc.egui_ctx, path.into());
            }
            Ok(Box::new(app))
        }),
    )
}

#[cfg(target_arch = "wasm32")]
fn main() {
    use wasm_bindgen::JsCast as _;
    // Workers run the same program, but only to call one of its functions.
    if web_sys::window().is_none() {
        return;
    }
    wasm_bindgen_futures::spawn_local(async {
        let document = web_sys::window().unwrap().document().unwrap();
        let canvas = document.get_element_by_id("app").unwrap().unchecked_into();
        let result = eframe::WebRunner::new()
            .start(
                canvas,
                eframe::WebOptions::default(),
                Box::new(|cc| Ok(Box::new(app::App::new(cc)))),
            )
            .await;
        if let Some(status) = document.get_element_by_id("status") {
            match result {
                Ok(()) => status.remove(),
                Err(e) => status
                    .set_text_content(Some(&format!("Paint Shop Portable could not start: {e:?}"))),
            }
        }
    });
}
