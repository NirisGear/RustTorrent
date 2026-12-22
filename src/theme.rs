use eframe::egui;
use egui::{Color32, Stroke};

pub(crate) fn apply_dark_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = Color32::from_rgb(30, 30, 30);
    visuals.window_fill = Color32::from_rgb(37, 37, 38);
    visuals.extreme_bg_color = Color32::from_rgb(20, 20, 20);
    visuals.faint_bg_color = Color32::from_rgb(45, 45, 48);
    visuals.override_text_color = Some(Color32::from_rgb(224, 224, 224));
    visuals.selection.bg_fill = Color32::from_rgb(77, 107, 254);
    visuals.selection.stroke = Stroke::new(1.0_f32, Color32::from_rgb(224, 224, 224));

    // Fixa o tema para que um tema claro do sistema não substitua essas cores.
    ctx.set_theme(egui::Theme::Dark);
    ctx.set_visuals_of(egui::Theme::Dark, visuals);
}