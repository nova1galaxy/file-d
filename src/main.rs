#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

pub mod aggregator;
pub mod drives;
pub mod executor;
pub mod models;
pub mod ollama;
pub mod safety;
pub mod scanner;
pub mod ui;

fn main() -> eframe::Result {
    eframe::run_native(
        "AI Disk Cleaner",
        eframe::NativeOptions::default(),
        Box::new(|_cc| Ok(Box::new(ui::DiskCleanerApp::default()))),
    )
}
