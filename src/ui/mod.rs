mod file_list;
mod torrent_table;
mod verification;
mod windows;

use std::time::{Duration, Instant};

use eframe::egui;

use crate::app::App;

impl eframe::App for App {
    // Trabalho de fundo: também roda com a janela escondida ou minimizada.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_events(ctx);
        self.refresh_torrents();
        // Sem isso, a UI só atualiza quando o mouse se move.
        ctx.request_repaint_after(Duration::from_millis(500));

        // Atualiza trackers a cada 30 minutos.
        if !self.tracker_busy && Instant::now() >= self.next_tracker_fetch {
            self.fetch_trackers(ctx);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = &ui.ctx().clone();
        let can_add = !self.resolving && self.file_select.is_none();

        egui::Panel::top("top_panel").show(ui, |ui| {
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(can_add, egui::Button::new("➕ Add Magnet"))
                    .clicked()
                {
                    self.show_magnet_window = true;
                }
                if ui
                    .add_enabled(can_add, egui::Button::new("📂 Open .torrent"))
                    .clicked()
                {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("Torrent", &["torrent"])
                        .pick_file()
                    {
                        self.add_torrent_file(ctx, &path);
                    }
                }
                if ui.button("📡 Add Trackers").clicked() {
                    self.show_tracker_window = true;
                }
                ui.separator();
                if self.resolving || self.verifying || self.tracker_busy {
                    ui.spinner();
                }
                ui.label(&self.status_message);
            });
        });

        self.tracker_window(ctx);
        self.magnet_window(ctx);
        self.file_select_window(ctx);

        egui::CentralPanel::default().show(ui, |ui| {
            ui.heading("Torrents");
            self.torrent_table(ui);
            self.file_list(ui);
            self.verification_label(ui);
        });
    }
}