use eframe::egui::{self, Color32, RichText};

use crate::app::App;

impl App {
    pub(crate) fn verification_label(&self, ui: &mut egui::Ui) {
        let Some((id, total, bad)) = self.verify_result else {
            return;
        };
        if let Some(entry) = self.find(id) {
            let name = entry.handle.name().unwrap_or_else(|| "—".into());
            let color = if bad == 0 {
                Color32::from_rgb(100, 220, 100)
            } else {
                Color32::from_rgb(255, 180, 80)
            };
            ui.separator();
            ui.label(
                RichText::new(format!(
                    "Verification for '{name}': {bad} of {total} pieces are missing or corrupted."
                ))
                .color(color),
            );
        }
    }
}