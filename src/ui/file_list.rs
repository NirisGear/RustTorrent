use eframe::egui;
use std::collections::HashSet;

use crate::app::App;
use crate::utils::{human_bytes, percent};

impl App {
    pub(crate) fn file_list(&self, ui: &mut egui::Ui) {
        let Some(entry) = self.selected.and_then(|id| self.find(id)) else {
            return;
        };
        ui.separator();
        ui.heading("Files in Selected Torrent");

        let stats = entry.handle.stats();
        let only_files: HashSet<usize> = entry
            .handle
            .only_files()
            .unwrap_or_default()
            .into_iter()
            .collect();

        let files: Vec<(usize, String, u64, u64, bool)> = entry
            .handle
            .with_metadata(|meta| {
                meta.file_infos
                    .iter()
                    .enumerate()
                    .filter(|(_, f)| !f.attrs.padding)
                    .map(|(i, f)| {
                        let progress = stats.file_progress.get(i).copied().unwrap_or(0);
                        let name = f.relative_filename.to_string_lossy().into_owned();
                        let selected = only_files.is_empty() || only_files.contains(&i);
                        (i, name, f.len, progress, selected)
                    })
                    .collect()
            })
            .unwrap_or_default();

        egui::ScrollArea::vertical()
            .max_height(200.0)
            .show(ui, |ui| {
                egui::Grid::new("file_list")
                    .num_columns(3)
                    .striped(true)
                    .show(ui, |ui| {
                        ui.label("Name");
                        ui.label("Size");
                        ui.label("%");
                        ui.end_row();

                        for (_idx, name, len, progress, selected) in files {
                            if selected {
                                ui.label(&name);
                                ui.label(human_bytes(len));
                                ui.label(format!("{:.1}%", percent(progress, len)));
                            } else {
                                // Unselected files: never show misleading progress.
                                ui.weak(&name);
                                ui.weak(human_bytes(len));
                                ui.weak("Skipped");
                            }
                            ui.end_row();
                        }
                    });
            });
    }
}