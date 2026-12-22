use eframe::egui;
use librqbit::TorrentStatsState;

use crate::app::App;
use crate::utils::{human_bytes, percent};

impl App {
    pub(crate) fn torrent_table(&mut self, ui: &mut egui::Ui) {
        let mut selected = self.selected;
        let mut pause = None;
        let mut unpause = None;
        let mut delete = None;
        let mut verify = None;
        let mut copy = None;

        egui::Grid::new("torrent_table")
            .num_columns(7)
            .striped(true)
            .show(ui, |ui| {
                let titles = [
                    "Name", "Status", "Size", "%", "Download", "Upload", "Actions",
                ];
                for title in titles {
                    ui.label(title);
                }
                ui.end_row();

                for entry in &self.torrents {
                    let id = entry.id;
                    let stats = entry.handle.stats();
                    let name = entry.handle.name().unwrap_or_else(|| "—".into());
                    let status = match stats.state {
                        TorrentStatsState::Initializing { .. } => "Initializing",
                        TorrentStatsState::Paused => "Stopped",
                        TorrentStatsState::Live if stats.finished => "Seeding",
                        TorrentStatsState::Live => "Downloading",
                        TorrentStatsState::Error => "Error",
                    };
                    let pct = percent(stats.progress_bytes, stats.total_bytes);
                    // Apesar do nome, `mbps` do librqbit é medido em MiB/s.
                    let download = stats
                        .live
                        .as_ref()
                        .map(|l| format!("{:.2} MiB/s", l.download_speed.mbps))
                        .unwrap_or_else(|| "—".into());
                    let upload = stats
                        .live
                        .as_ref()
                        .map(|l| format!("{:.2} MiB/s", l.upload_speed.mbps))
                        .unwrap_or_else(|| "—".into());

                    let resp = ui.selectable_label(selected == Some(id), name);
                    if resp.clicked() {
                        selected = Some(id);
                    }
                    resp.context_menu(|ui| {
                        for (text, action) in [
                            ("Stop", &mut pause),
                            ("Resume", &mut unpause),
                            ("Verify Data", &mut verify),
                            ("Copy Magnet Link", &mut copy),
                            ("Remove Torrent", &mut delete),
                        ] {
                            if ui.button(text).clicked() {
                                *action = Some(id);
                                ui.close();
                            }
                        }
                    });

                    let status_label = ui.label(status);
                    if let Some(error) = &stats.error {
                        status_label.on_hover_text(error);
                    }
                    ui.label(human_bytes(stats.total_bytes));
                    ui.label(format!("{pct:.1}%"));
                    ui.label(download);
                    ui.label(upload);
                    ui.horizontal(|ui| {
                        if ui.button("Stop").clicked() {
                            pause = Some(id);
                        }
                        if ui.button("Resume").clicked() {
                            unpause = Some(id);
                        }
                        if ui.button("Remove").clicked() {
                            delete = Some(id);
                        }
                    });
                    ui.end_row();
                }
            });

        self.selected = selected;
        if let Some(id) = pause {
            self.pause_torrent(id);
        }
        if let Some(id) = unpause {
            self.unpause_torrent(id);
        }
        if let Some(id) = delete {
            self.delete_torrent(id);
        }
        if let Some(id) = verify {
            self.verify_torrent(ui.ctx(), id);
        }
        if let Some(id) = copy {
            self.copy_magnet(ui.ctx(), id);
        }
    }
}