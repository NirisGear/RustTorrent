use std::path::Path;
use std::time::Duration;

use eframe::egui;
use librqbit::{AddTorrent, AddTorrentOptions, AddTorrentResponse, ManagedTorrent};

use super::App;
use crate::event::Event;
use crate::verify::verify_integrity;

const MAGNET_TIMEOUT: Duration = Duration::from_secs(120);

impl App {
    pub(crate) fn add_magnet(&mut self, ctx: &egui::Context, magnet: &str) {
        // Acrescenta os trackers atuais para ajudar a resolver o magnet.
        let mut url = magnet.to_string();
        for tr in &self.trackers {
            url.push_str(&format!("&tr={}", urlencoding::encode(tr)));
        }
        self.status_message = "Retrieving magnet information...".into();
        self.list_torrent(ctx, AddTorrent::from_url(url));
    }

    pub(crate) fn add_torrent_file(&mut self, ctx: &egui::Context, path: &Path) {
        match std::fs::read(path) {
            Ok(bytes) => {
                self.status_message = "Reading .torrent file...".into();
                self.list_torrent(ctx, AddTorrent::from_bytes(bytes));
            }
            Err(e) => self.status_message = format!("Failed to read .torrent file: {e}"),
        }
    }

    pub(crate) fn list_torrent(&mut self, ctx: &egui::Context, add: AddTorrent<'static>) {
        self.resolving = true;
        let session = self.session.clone();
        self.spawn(ctx, async move {
            let opts = AddTorrentOptions {
                list_only: true,
                ..Default::default()
            };
            let result =
                tokio::time::timeout(MAGNET_TIMEOUT, session.add_torrent(add, Some(opts))).await;
            Event::Listed(match result {
                Ok(Ok(AddTorrentResponse::ListOnly(resp))) => Ok(resp),
                Ok(Ok(_)) => Err("Unexpected response while listing the torrent.".into()),
                Ok(Err(e)) => Err(format!("Failed to read torrent metadata: {e:#}")),
                Err(_) => Err("Timed out: no peer provided the torrent metadata.".into()),
            })
        });
    }

    pub(crate) fn pause_torrent(&mut self, id: usize) {
        if let Some(entry) = self.find(id) {
            let handle = entry.handle.clone();
            if let Err(e) = self.runtime.block_on(self.session.pause(&handle)) {
                self.status_message = format!("Failed to stop torrent: {e}");
            }
        }
    }

    pub(crate) fn unpause_torrent(&mut self, id: usize) {
        if let Some(entry) = self.find(id) {
            let handle = entry.handle.clone();
            if let Err(e) = self.runtime.block_on(self.session.unpause(&handle)) {
                self.status_message = format!("Failed to resume torrent: {e}");
            }
        }
    }

    pub(crate) fn delete_torrent(&mut self, id: usize) {
        if let Err(e) = self.runtime.block_on(self.session.delete(id.into(), false)) {
            self.status_message = format!("Failed to remove torrent: {e}");
        } else {
            self.status_message = "Torrent removed from the list (files were kept).".into();
            self.refresh_torrents();
            if self.selected == Some(id) {
                self.selected = None;
            }
            if self.verify_result.is_some_and(|(v, _, _)| v == id) {
                self.verify_result = None;
            }
        }
    }

    fn magnet_link(handle: &ManagedTorrent) -> String {
        let mut magnet = format!("magnet:?xt=urn:btih:{}", handle.info_hash().as_string());
        if let Some(name) = handle.name() {
            magnet.push_str(&format!("&dn={}", urlencoding::encode(&name)));
        }
        for tr in &handle.shared().trackers {
            magnet.push_str(&format!("&tr={}", urlencoding::encode(tr.as_str())));
        }
        magnet
    }

    pub(crate) fn copy_magnet(&mut self, ctx: &egui::Context, id: usize) {
        if let Some(entry) = self.find(id) {
            ctx.copy_text(Self::magnet_link(&entry.handle));
            self.status_message = "Magnet link copied.".into();
        }
    }

    pub(crate) fn verify_torrent(&mut self, ctx: &egui::Context, id: usize) {
        if self.verifying {
            self.status_message = "A verification is already in progress.".into();
            return;
        }
        let Some(entry) = self.find(id) else { return };
        let handle = entry.handle.clone();
        let tx = self.events_tx.clone();
        let ctx = ctx.clone();
        self.verifying = true;
        self.verify_result = None;
        self.status_message = "Verifying data integrity...".into();

        // Thread separada: ler tudo e calcular SHA-1 pode levar minutos.
        std::thread::spawn(move || {
            let result = verify_integrity(&handle);
            let _ = tx.send(Event::Verified(id, result));
            ctx.request_repaint();
        });
    }
}