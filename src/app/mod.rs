use std::ffi::OsString;
use std::future::Future;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::Instant;

use eframe::egui;
use librqbit::{ManagedTorrent, Session, SessionOptions};
use tokio::runtime::Runtime;

use crate::event::Event;
use crate::file_tree::TreeNode;
use crate::theme::apply_dark_theme;

mod file_select;
mod torrents;
mod trackers;

pub(crate) struct TorrentEntry {
    pub(crate) id: usize,
    pub(crate) handle: Arc<ManagedTorrent>,
}

pub(crate) struct FileSelectState {
    pub(crate) torrent_bytes: Vec<u8>,
    pub(crate) tree: Vec<TreeNode>,
    pub(crate) output_folder: PathBuf,
    pub(crate) subfolder: Option<OsString>,
    pub(crate) private: bool,
    pub(crate) start_paused: bool,
}

pub(crate) struct App {
    pub(crate) runtime: Runtime,
    pub(crate) session: Arc<Session>,
    pub(crate) torrents: Vec<TorrentEntry>,
    pub(crate) selected: Option<usize>,
    pub(crate) events_tx: Sender<Event>,
    pub(crate) events_rx: Receiver<Event>,

    // Estado da UI
    pub(crate) magnet_input: String,
    pub(crate) show_magnet_window: bool,
    pub(crate) show_tracker_window: bool,
    pub(crate) tracker_url: String,
    pub(crate) tracker_source: Option<String>,
    pub(crate) trackers: Vec<String>,
    pub(crate) last_tracker_fetch: Option<Instant>,
    pub(crate) next_tracker_fetch: Instant,
    pub(crate) tracker_busy: bool,
    pub(crate) resolving: bool,
    pub(crate) verifying: bool,
    pub(crate) file_select: Option<FileSelectState>,
    pub(crate) verify_result: Option<(usize, usize, usize)>,
    pub(crate) status_message: String,
}

impl App {
    pub(crate) fn new(cc: &eframe::CreationContext<'_>) -> Result<Self, String> {
        apply_dark_theme(&cc.egui_ctx);

        let output_dir = std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join("downloads");
        Self::with_session(output_dir, SessionOptions::default())
    }

    fn with_session(output_dir: PathBuf, opts: SessionOptions) -> Result<Self, String> {
        // Do not create the downloads folder at startup.
        // It is created only when the first torrent is actually added.
        let runtime = Runtime::new().map_err(|e| format!("Tokio runtime error: {e}"))?;
        let session = runtime
            .block_on(Session::new_with_opts(output_dir, opts))
            .map_err(|e| format!("Failed to start the BitTorrent session: {e:#}"))?;
        let (events_tx, events_rx) = channel();

        Ok(Self {
            runtime,
            session,
            torrents: Vec::new(),
            selected: None,
            events_tx,
            events_rx,
            magnet_input: String::new(),
            show_magnet_window: false,
            show_tracker_window: false,
            tracker_url: String::new(),
            tracker_source: None,
            trackers: Vec::new(),
            last_tracker_fetch: None,
            next_tracker_fetch: Instant::now(),
            tracker_busy: false,
            resolving: false,
            verifying: false,
            file_select: None,
            verify_result: None,
            status_message: "Ready.".into(),
        })
    }

    /// Executa uma tarefa Tokio sem bloquear a UI.
    pub(crate) fn spawn(
        &self,
        ctx: &egui::Context,
        task: impl Future<Output = Event> + Send + 'static,
    ) {
        let tx = self.events_tx.clone();
        let ctx = ctx.clone();
        self.runtime.spawn(async move {
            let _ = tx.send(task.await);
            ctx.request_repaint();
        });
    }

    pub(crate) fn handle_events(&mut self, ctx: &egui::Context) {
        while let Ok(event) = self.events_rx.try_recv() {
            match event {
                Event::Listed(result) => {
                    self.resolving = false;
                    match result {
                        Ok(resp) => self.open_file_select(resp),
                        Err(e) => self.status_message = e,
                    }
                }
                Event::Added(Ok((id, already))) => {
                    self.selected = Some(id);
                    self.status_message = if already {
                        format!("This torrent is already in the list (ID {id}).")
                    } else {
                        format!("Torrent {id} added.")
                    };
                }
                Event::Added(Err(e)) => self.status_message = e,
                Event::Trackers(Ok(trackers)) => {
                    self.trackers = trackers;
                    self.last_tracker_fetch = Some(Instant::now());
                    self.status_message = format!("{} trackers loaded.", self.trackers.len());
                    self.apply_trackers_to_existing(ctx);
                }
                Event::Trackers(Err(e)) => {
                    self.tracker_busy = false;
                    self.status_message = e;
                }
                Event::TrackersApplied(errors) => {
                    self.tracker_busy = false;
                    if !errors.is_empty() {
                        self.status_message =
                            format!("Failed to apply trackers: {}", errors.join("; "));
                    }
                }
                Event::Verified(id, result) => {
                    self.verifying = false;
                    match result {
                        Ok((total, bad)) => {
                            self.verify_result = Some((id, total, bad));
                            self.status_message = format!(
                                "Verification: {bad} of {total} pieces are missing or corrupted."
                            );
                        }
                        Err(e) => self.status_message = format!("Verification failed: {e}"),
                    }
                }
            }
        }
    }

    pub(crate) fn refresh_torrents(&mut self) {
        let mut list: Vec<TorrentEntry> = self.session.with_torrents(|iter| {
            iter.map(|(id, handle)| TorrentEntry {
                id,
                handle: handle.clone(),
            })
            .collect()
        });
        // A sessão usa um HashMap; ordenar evita que linhas mudem de posição.
        list.sort_by_key(|t| t.id);
        self.torrents = list;
    }

    pub(crate) fn find(&self, id: usize) -> Option<&TorrentEntry> {
        self.torrents.iter().find(|t| t.id == id)
    }
}