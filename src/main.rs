#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

pub mod aggregator;
pub mod drives;
pub mod executor;
pub mod models;
pub mod ollama;
pub mod safety;
pub mod scanner;
pub mod ui;

fn load_window_icon() -> Option<eframe::egui::IconData> {
    let bytes = include_bytes!("../assets/logo.ico");
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (width, height) = img.dimensions();
    Some(eframe::egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

fn main() -> eframe::Result {
    eframe::run_native(
        "FileD",
        eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default().with_icon(load_window_icon().unwrap_or_default()),
        ..Default::default()
    },
        Box::new(|_cc| Ok(Box::new(ui::DiskCleanerApp::default()))),
    )
}
