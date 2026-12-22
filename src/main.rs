#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod event;
mod file_tree;
mod theme;
mod ui;
mod utils;
mod verify;

use eframe::egui;
use std::sync::Arc;

fn load_icon() -> Option<egui::IconData> {
    let bytes = include_bytes!("../assets/icon.ico");
    let img = image::load_from_memory(bytes).ok()?.into_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

fn main() -> eframe::Result<()> {
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1100.0, 750.0])
        .with_min_inner_size([800.0, 500.0]);

    if let Some(icon) = load_icon() {
        viewport = viewport.with_icon(Arc::new(icon));
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "Rust Torrent Client",
        options,
        Box::new(|cc| Ok(Box::new(app::App::new(cc)?))),
    )
}