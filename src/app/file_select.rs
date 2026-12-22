use eframe::egui;
use librqbit::{AddTorrent, AddTorrentOptions, AddTorrentResponse, ListOnlyResponse};

use super::{App, FileSelectState};
use crate::event::Event;
use crate::file_tree::build_file_tree;

impl App {
    pub(crate) fn open_file_select(&mut self, resp: ListOnlyResponse) {
        let total_files = resp.info.iter_file_details().count();
        let subfolder = if total_files > 1 {
            resp.output_folder.file_name().map(|n| n.to_os_string())
        } else {
            None
        };
        self.file_select = Some(FileSelectState {
            tree: build_file_tree(&resp.info),
            private: resp.info.info().private,
            torrent_bytes: resp.torrent_bytes.to_vec(),
            output_folder: resp.output_folder,
            subfolder,
            start_paused: false,
        });
    }

    pub(crate) fn confirm_file_select(&mut self, ctx: &egui::Context) {
        let Some(state) = self.file_select.take() else {
            return;
        };

        // Create the output folder only when the user confirms a download.
        if let Err(e) = std::fs::create_dir_all(&state.output_folder) {
            self.status_message = format!("Could not create the downloads folder: {e}");
            return;
        }

        let mut checked_files = Vec::new();
        for node in &state.tree {
            node.collect_checked_files(&mut checked_files);
        }
        checked_files.sort_unstable();
        checked_files.dedup();

        // Explicit selection so unselected files are never requested.
        // Padding files stay outside the tree and are handled internally.
        let only_files = Some(checked_files);

        let opts = AddTorrentOptions {
            paused: state.start_paused,
            only_files,
            output_folder: Some(state.output_folder.to_string_lossy().into_owned()),
            overwrite: true,
            // Private torrents must not receive the public tracker list.
            trackers: (!state.private && !self.trackers.is_empty()).then(|| self.trackers.clone()),
            ..Default::default()
        };

        let session = self.session.clone();
        let add = AddTorrent::from_bytes(state.torrent_bytes);
        self.status_message = "Adding torrent...".into();
        self.spawn(ctx, async move {
            Event::Added(match session.add_torrent(add, Some(opts)).await {
                Ok(AddTorrentResponse::Added(id, _)) => Ok((id, false)),
                Ok(AddTorrentResponse::AlreadyManaged(id, _)) => Ok((id, true)),
                Ok(_) => Err("Unexpected response while adding the torrent.".into()),
                Err(e) => Err(format!("Failed to add torrent: {e:#}")),
            })
        });
    }
}