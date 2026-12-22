#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod event;
mod file_tree;
mod theme;
mod ui;
mod utils;
mod verify;

use eframe::egui;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1100.0, 750.0])
            .with_min_inner_size([800.0, 500.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Rust Torrent Client",
        options,
        Box::new(|cc| Ok(Box::new(app::App::new(cc)?))),
    )
}