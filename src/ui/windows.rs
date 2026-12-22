use eframe::egui;

use crate::app::App;
use crate::file_tree::render_tree;

impl App {
    pub(crate) fn tracker_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_tracker_window;
        egui::Window::new("Trackers")
            .open(&mut open)
            .default_size([500.0, 120.0])
            .show(ctx, |ui| {
                ui.label("URL of the .txt file containing the tracker list:");
                ui.text_edit_singleline(&mut self.tracker_url);
                let button = egui::Button::new("Apply Now");
                if ui.add_enabled(!self.tracker_busy, button).clicked() {
                    let url = self.tracker_url.trim().to_string();
                    if url.is_empty() {
                        self.tracker_source = None;
                        self.status_message = "Tracker URL is empty.".into();
                    } else {
                        self.tracker_source = Some(url);
                        self.fetch_trackers(ctx);
                    }
                }
                match self.last_tracker_fetch {
                    Some(t) => ui.label(format!(
                        "Last updated: {} seconds ago",
                        t.elapsed().as_secs()
                    )),
                    None => ui.label("Not updated yet."),
                };
                if !self.trackers.is_empty() {
                    ui.label(format!("{} active trackers.", self.trackers.len()));
                }
            });
        self.show_tracker_window = open;
    }

    pub(crate) fn magnet_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_magnet_window;
        let mut submit = false;
        egui::Window::new("Add Magnet")
            .open(&mut open)
            .default_size([600.0, 150.0])
            .show(ctx, |ui| {
                ui.label("Paste the magnet link:");
                ui.text_edit_multiline(&mut self.magnet_input);
                submit = ui.button("OK").clicked();
            });
        if submit {
            let m = self.magnet_input.trim().to_string();
            if m.starts_with("magnet:") {
                open = false;
                self.magnet_input.clear();
                self.add_magnet(ctx, &m);
            } else {
                self.status_message = "Invalid magnet link.".into();
            }
        }
        self.show_magnet_window = open;
    }

    pub(crate) fn file_select_window(&mut self, ctx: &egui::Context) {
        let Some(state) = &mut self.file_select else {
            return;
        };
        let mut open = true;
        let mut confirm = false;
        let mut cancel = false;
        egui::Window::new("Select Files to Download")
            .open(&mut open)
            .default_size([700.0, 450.0])
            .show(ctx, |ui| {
                ui.label("Destination folder:");
                ui.horizontal(|ui| {
                    ui.label(state.output_folder.to_string_lossy());
                    if ui.button("Browse...").clicked() {
                        if let Some(mut dir) = rfd::FileDialog::new().pick_folder() {
                            if let Some(sub) = &state.subfolder {
                                dir.push(sub);
                            }
                            state.output_folder = dir;
                        }
                    }
                });
                ui.separator();
                ui.label("Select the files/folders you want to download:");
                egui::ScrollArea::vertical()
                    .max_height(320.0)
                    .show(ui, |ui| {
                        for node in &mut state.tree {
                            render_tree(ui, node);
                        }
                    });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.checkbox(&mut state.start_paused, "Start paused");
                    let any = state.tree.iter().any(|n| n.any_checked());
                    let ok = egui::Button::new("OK — Add Torrent");
                    confirm = ui.add_enabled(any, ok).clicked();
                    cancel = ui.button("Cancel").clicked();
                });
            });
        if confirm {
            self.confirm_file_select(ctx);
        } else if cancel || !open {
            self.file_select = None;
        }
    }
}