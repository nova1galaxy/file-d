#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

pub mod aggregator;
pub mod executor;
pub mod models;
pub mod ollama;
pub mod safety;
pub mod scanner;
pub mod ui;

fn main() {
    // Point d'entrée UI branché au Jalon 2
}
