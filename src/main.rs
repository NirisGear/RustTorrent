#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;
use egui::{Color32, RichText};
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, ByteBufOwned, ListOnlyResponse,
    ManagedTorrent, Session, SessionOptions, TorrentStatsState, ValidatedTorrentMetaV1Info,
};
use sha1::{Digest, Sha1};
use std::collections::BTreeSet;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::runtime::Runtime;

const TRACKER_INTERVAL: Duration = Duration::from_secs(30 * 60);
const MAGNET_TIMEOUT: Duration = Duration::from_secs(120);

// ============================================================
// Dark theme (AI chat-inspired style)
// ============================================================
fn apply_dark_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = Color32::from_rgb(30, 30, 30);
    visuals.window_fill = Color32::from_rgb(37, 37, 38);
    visuals.extreme_bg_color = Color32::from_rgb(20, 20, 20);
    visuals.faint_bg_color = Color32::from_rgb(45, 45, 48);
    visuals.override_text_color = Some(Color32::from_rgb(224, 224, 224));
    visuals.selection.bg_fill = Color32::from_rgb(77, 107, 254);
    visuals.selection.stroke = egui::Stroke::new(1.0_f32, Color32::from_rgb(224, 224, 224));
    // Fix the theme so a light system theme does not replace these colors
    ctx.set_theme(egui::Theme::Dark);
    ctx.set_visuals_of(egui::Theme::Dark, visuals);
}

// ============================================================
// File tree for the selection window
// ============================================================
struct TreeNode {
    name: String,
    is_dir: bool,
    size: u64,
    file_index: Option<usize>,
    children: Vec<TreeNode>,
    checked: bool,
}

impl TreeNode {
    fn new(name: String, is_dir: bool, size: u64, file_index: Option<usize>) -> Self {
        Self {
            name,
            is_dir,
            size,
            file_index,
            children: Vec::new(),
            checked: true,
        }
    }

    fn set_checked(&mut self, value: bool) {
        self.checked = value;
        for child in &mut self.children {
            child.set_checked(value);
        }
    }

    fn collect_checked_files(&self, out: &mut Vec<usize>) {
        if let Some(idx) = self.file_index {
            if self.checked {
                out.push(idx);
            }
        }
        for child in &self.children {
            child.collect_checked_files(out);
        }
    }

    fn any_checked(&self) -> bool {
        if self.file_index.is_some() {
            return self.checked;
        }
        self.children.iter().any(|c| c.any_checked())
    }

    fn all_checked(&self) -> bool {
        if self.file_index.is_some() {
            return self.checked;
        }
        self.children.iter().all(|c| c.all_checked())
    }
}

fn build_file_tree(info: &ValidatedTorrentMetaV1Info<ByteBufOwned>) -> Vec<TreeNode> {
    let mut root = TreeNode::new(String::new(), true, 0, None);
    for (idx, file) in info.iter_file_details().enumerate() {
        // Padding files (BEP 47) are not relevant to users.
        if file.attrs().padding {
            continue;
        }
        insert_file(&mut root, &file.filename.to_vec(), file.len, idx);
    }
    root.children
}

fn insert_file(node: &mut TreeNode, components: &[String], size: u64, file_idx: usize) {
    let Some((name, rest)) = components.split_first() else {
        return;
    };
    if rest.is_empty() {
        node.children
            .push(TreeNode::new(name.clone(), false, size, Some(file_idx)));
        return;
    }

    // Intermediate directory
    let pos = match node
        .children
        .iter()
        .position(|c| c.is_dir && c.name == *name)
    {
        Some(pos) => pos,
        None => {
            node.children
                .push(TreeNode::new(name.clone(), true, 0, None));
            node.children.len() - 1
        }
    };
    let dir = &mut node.children[pos];
    dir.size += size;
    insert_file(dir, rest, size, file_idx);
}

// ============================================================
// File selection window state
// ============================================================
struct FileSelectState {
    /// .torrent contents (also used for resolved magnet links)
    torrent_bytes: Vec<u8>,
    tree: Vec<TreeNode>,
    output_folder: PathBuf,
    /// Subfolder used for multi-file torrents
    subfolder: Option<std::ffi::OsString>,
    private: bool,
    start_paused: bool,
}

/// Result of a background task.
enum Event {
    Listed(Result<ListOnlyResponse, String>),
    Added(Result<(usize, bool), String>),
    Trackers(Result<Vec<String>, String>),
    TrackersApplied(Vec<String>),
    Verified(usize, Result<(usize, usize), String>),
}

// ============================================================
// App principal
// ============================================================
struct App {
    runtime: Runtime,
    session: Arc<Session>,
    torrents: Vec<TorrentEntry>,
    /// Selected torrent ID (not its position in the list)
    selected: Option<usize>,
    events_tx: Sender<Event>,
    events_rx: Receiver<Event>,
    // User interface
    magnet_input: String,
    show_magnet_window: bool,
    show_tracker_window: bool,
    tracker_url: String,
    /// URL confirmed by the user and used for automatic updates
    tracker_source: Option<String>,
    trackers: Vec<String>,
    last_tracker_fetch: Option<Instant>,
    next_tracker_fetch: Instant,
    tracker_busy: bool,
    resolving: bool,
    verifying: bool,
    file_select: Option<FileSelectState>,
    verify_result: Option<(usize, usize, usize)>, // (torrent_id, total, com problema)
    status_message: String,
}

struct TorrentEntry {
    id: usize,
    handle: Arc<ManagedTorrent>,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Result<Self, String> {
        apply_dark_theme(&cc.egui_ctx);

        let output_dir = std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join("downloads");
        Self::with_session(output_dir, SessionOptions::default())
    }

    fn with_session(output_dir: PathBuf, opts: SessionOptions) -> Result<Self, String> {
        std::fs::create_dir_all(&output_dir)
            .map_err(|e| format!("Could not create the downloads folder: {e}"))?;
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

    /// Runs a Tokio task without blocking the UI.
    fn spawn(&self, ctx: &egui::Context, task: impl Future<Output = Event> + Send + 'static) {
        let tx = self.events_tx.clone();
        let ctx = ctx.clone();
        self.runtime.spawn(async move {
            let _ = tx.send(task.await);
            ctx.request_repaint();
        });
    }

    fn handle_events(&mut self, ctx: &egui::Context) {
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

    fn refresh_torrents(&mut self) {
        let mut list: Vec<TorrentEntry> = self.session.with_torrents(|iter| {
            iter.map(|(id, handle)| TorrentEntry {
                id,
                handle: handle.clone(),
            })
            .collect()
        });
        // The session uses a HashMap; sorting prevents rows from changing positions.
        list.sort_by_key(|t| t.id);
        self.torrents = list;
    }

    fn find(&self, id: usize) -> Option<&TorrentEntry> {
        self.torrents.iter().find(|t| t.id == id)
    }

    fn add_magnet(&mut self, ctx: &egui::Context, magnet: &str) {
        // Append the current trackers to help resolve the magnet link
        let mut url = magnet.to_string();
        for tr in &self.trackers {
            url.push_str(&format!("&tr={}", urlencoding::encode(tr)));
        }
        self.status_message = "Retrieving magnet information...".into();
        self.list_torrent(ctx, AddTorrent::from_url(url));
    }

    fn add_torrent_file(&mut self, ctx: &egui::Context, path: &Path) {
        match std::fs::read(path) {
            Ok(bytes) => {
                self.status_message = "Reading .torrent file...".into();
                self.list_torrent(ctx, AddTorrent::from_bytes(bytes));
            }
            Err(e) => self.status_message = format!("Failed to read .torrent file: {e}"),
        }
    }

    fn list_torrent(&mut self, ctx: &egui::Context, add: AddTorrent<'static>) {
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

    fn open_file_select(&mut self, resp: ListOnlyResponse) {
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

    fn confirm_file_select(&mut self, ctx: &egui::Context) {
        let Some(state) = self.file_select.take() else {
            return;
        };

        let mut checked_files = Vec::new();
        for node in &state.tree {
            node.collect_checked_files(&mut checked_files);
        }
        checked_files.sort_unstable();

        // Always pass the explicit selection so unselected files are never requested.
        // Padding files are excluded from the selection tree and handled internally.
        let only_files = Some(checked_files);

        let opts = AddTorrentOptions {
            paused: state.start_paused,
            only_files,
            output_folder: Some(state.output_folder.to_string_lossy().into_owned()),
            overwrite: true,
            // Private torrents must not receive public trackers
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

    fn pause_torrent(&mut self, id: usize) {
        if let Some(entry) = self.find(id) {
            let handle = entry.handle.clone();
            if let Err(e) = self.runtime.block_on(self.session.pause(&handle)) {
                self.status_message = format!("Failed to stop torrent: {e}");
            }
        }
    }

    fn unpause_torrent(&mut self, id: usize) {
        if let Some(entry) = self.find(id) {
            let handle = entry.handle.clone();
            if let Err(e) = self.runtime.block_on(self.session.unpause(&handle)) {
                self.status_message = format!("Failed to resume torrent: {e}");
            }
        }
    }

    fn delete_torrent(&mut self, id: usize) {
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

    fn copy_magnet(&mut self, ctx: &egui::Context, id: usize) {
        if let Some(entry) = self.find(id) {
            ctx.copy_text(Self::magnet_link(&entry.handle));
            self.status_message = "Magnet link copied.".into();
        }
    }

    fn verify_torrent(&mut self, ctx: &egui::Context, id: usize) {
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

        // Separate thread: reading everything and calculating SHA-1 hashes may take minutes.
        std::thread::spawn(move || {
            let result = verify_integrity(&handle);
            let _ = tx.send(Event::Verified(id, result));
            ctx.request_repaint();
        });
    }

    fn fetch_trackers(&mut self, ctx: &egui::Context) {
        let Some(url) = self.tracker_source.clone() else {
            return;
        };
        self.tracker_busy = true;
        // Schedule the next attempt now so failures are not retried every frame.
        self.next_tracker_fetch = Instant::now() + TRACKER_INTERVAL;
        self.status_message = "Fetching trackers...".into();
        self.spawn(ctx, async move {
            let text = async {
                reqwest::Client::builder()
                    .timeout(Duration::from_secs(20))
                    .build()?
                    .get(&url)
                    .send()
                    .await?
                    .error_for_status()?
                    .text()
                    .await
            };
            Event::Trackers(match text.await {
                Ok(text) => {
                    let trackers = parse_trackers(&text);
                    if trackers.is_empty() {
                        Err("No valid trackers were found.".into())
                    } else {
                        Ok(trackers)
                    }
                }
                Err(e) => Err(format!("Failed to fetch trackers: {e}")),
            })
        });
    }

    /// librqbit does not allow changing trackers on an active torrent: it must be
    /// removed (without deleting files) and added again, preserving its folder,
    /// file selection, and ID.
    fn apply_trackers_to_existing(&mut self, ctx: &egui::Context) {
        self.refresh_torrents();
        let mut jobs = Vec::new();
        for t in &self.torrents {
            let stats = t.handle.stats();
            if stats.finished || !matches!(stats.state, TorrentStatsState::Live) {
                continue;
            }
            let Ok((bytes, private)) = t
                .handle
                .with_metadata(|m| (m.torrent_bytes.clone(), m.info.info().private))
            else {
                continue;
            };
            if private {
                continue;
            }
            let old: BTreeSet<String> = t
                .handle
                .shared()
                .trackers
                .iter()
                .map(|u| u.to_string())
                .collect();
            let mut all = old.clone();
            all.extend(self.trackers.iter().cloned());
            if all.len() == old.len() {
                continue; // No new trackers for this torrent
            }
            let opts = |trackers: BTreeSet<String>| AddTorrentOptions {
                only_files: t.handle.only_files(),
                output_folder: Some(t.handle.output_folder().to_string_lossy().into_owned()),
                overwrite: true,
                preferred_id: Some(t.id),
                trackers: Some(trackers.into_iter().collect()),
                ..Default::default()
            };
            jobs.push((t.id, bytes, opts(all), opts(old)));
        }

        let session = self.session.clone();
        self.spawn(ctx, async move {
            let mut errors = Vec::new();
            for (id, bytes, new_opts, old_opts) in jobs {
                if let Err(e) = session.delete(id.into(), false).await {
                    errors.push(format!("Torrent {id}: {e:#}"));
                    continue;
                }
                let add = AddTorrent::from_bytes(bytes.clone());
                if let Err(e) = session.add_torrent(add, Some(new_opts)).await {
                    errors.push(format!("Torrent {id}: {e:#}"));
                    // Attempt to restore the previous configuration
                    let add = AddTorrent::from_bytes(bytes);
                    if let Err(e) = session.add_torrent(add, Some(old_opts)).await {
                        errors.push(format!("Torrent {id} could not be restored: {e:#}"));
                    }
                }
            }
            Event::TrackersApplied(errors)
        });
    }
}

fn parse_trackers(text: &str) -> Vec<String> {
    let mut seen = BTreeSet::new();
    text.lines()
        .map(str::trim)
        .filter(|l| {
            ["http://", "https://", "udp://"]
                .iter()
                .any(|p| l.starts_with(p))
        })
        .filter(|l| seen.insert(l.to_string()))
        .map(String::from)
        .collect()
}

// ============================================================
// Integrity verification (reads files and compares SHA-1 hashes)
// ============================================================
/// Returns (verified pieces, missing or corrupted pieces).
/// Considers only pieces belonging to files selected for download.
fn verify_integrity(handle: &ManagedTorrent) -> Result<(usize, usize), String> {
    use std::io::{Read, Seek, SeekFrom};

    let metadata = handle
        .with_metadata(Clone::clone)
        .map_err(|e| e.to_string())?;
    let info = metadata.info.info();
    let lengths = metadata.info.lengths();
    let output = handle.output_folder();
    let only_files = handle.only_files();

    let mut total = 0;
    let mut bad = 0;
    for piece_idx in 0..lengths.total_pieces() {
        let piece = lengths
            .validate_piece_index(piece_idx)
            .ok_or("Invalid piece index")?;
        let start = lengths.piece_offset(piece);
        let end = start + u64::from(lengths.piece_length(piece));

        // Files (and their respective portions) that make up this piece
        let parts = || {
            metadata
                .file_infos
                .iter()
                .enumerate()
                .filter(move |(_, f)| {
                    f.len > 0 && f.offset_in_torrent < end && f.offset_in_torrent + f.len > start
                })
        };
        let wanted = parts()
            .any(|(i, f)| !f.attrs.padding && only_files.as_ref().map_or(true, |s| s.contains(&i)));
        if !wanted {
            continue;
        }
        total += 1;

        let mut hasher = Sha1::new();
        let ok = parts().try_for_each(|(_, f)| -> std::io::Result<()> {
            let from = start.max(f.offset_in_torrent);
            let to = end.min(f.offset_in_torrent + f.len);
            let mut buf = vec![0u8; (to - from) as usize];
            if !f.attrs.padding {
                let mut file = std::fs::File::open(output.join(&f.relative_filename))?;
                file.seek(SeekFrom::Start(from - f.offset_in_torrent))?;
                file.read_exact(&mut buf)?;
            }
            hasher.update(&buf);
            Ok(())
        });
        if ok.is_err() || info.compare_hash(piece_idx, hasher.finalize().into()) != Some(true) {
            bad += 1;
        }
    }

    Ok((total, bad))
}

// ============================================================
// User interface
// ============================================================
impl eframe::App for App {
    // Background work: also runs while the window is hidden or minimized
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_events(ctx);
        self.refresh_torrents();
        // Without this, the UI only refreshes when the mouse moves
        ctx.request_repaint_after(Duration::from_millis(500));

        // Refresh trackers every 30 minutes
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

impl App {
    fn tracker_window(&mut self, ctx: &egui::Context) {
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

    fn magnet_window(&mut self, ctx: &egui::Context) {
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

    fn file_select_window(&mut self, ctx: &egui::Context) {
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

    fn torrent_table(&mut self, ui: &mut egui::Ui) {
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
                    // Despite its name, librqbit's `mbps` field is measured in MiB/s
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

    fn file_list(&self, ui: &mut egui::Ui) {
        let Some(entry) = self.selected.and_then(|id| self.find(id)) else {
            return;
        };
        ui.separator();
        ui.heading("Files in Selected Torrent");
        let stats = entry.handle.stats();
        let files: Vec<(String, u64, u64)> = entry
            .handle
            .with_metadata(|meta| {
                meta.file_infos
                    .iter()
                    .enumerate()
                    .filter(|(_, f)| !f.attrs.padding)
                    .map(|(i, f)| {
                        let progress = stats.file_progress.get(i).copied().unwrap_or(0);
                        let name = f.relative_filename.to_string_lossy().into_owned();
                        (name, f.len, progress)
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
                        for (name, len, progress) in files {
                            ui.label(name);
                            ui.label(human_bytes(len));
                            ui.label(format!("{:.1}%", percent(progress, len)));
                            ui.end_row();
                        }
                    });
            });
    }

    fn verification_label(&self, ui: &mut egui::Ui) {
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

fn render_tree(ui: &mut egui::Ui, node: &mut TreeNode) {
    if !node.is_dir {
        ui.horizontal(|ui| {
            ui.checkbox(&mut node.checked, "");
            ui.label(format!("📄 {}  ({})", node.name, human_bytes(node.size)));
        });
        return;
    }

    let id = ui.make_persistent_id(("folder", &node.name));
    egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false)
        .show_header(ui, |ui| {
            let any = node.any_checked();
            let all = node.all_checked();
            let mut checked = all;
            let checkbox = egui::Checkbox::new(&mut checked, "").indeterminate(any && !all);
            if ui.add(checkbox).changed() {
                node.set_checked(checked);
            }
            ui.label(format!("📁 {}  ({})", node.name, human_bytes(node.size)));
        })
        .body(|ui| {
            for child in &mut node.children {
                render_tree(ui, child);
            }
        });
}

fn percent(done: u64, total: u64) -> f64 {
    if total > 0 {
        done as f64 / total as f64 * 100.0
    } else {
        0.0
    }
}

fn human_bytes(bytes: u64) -> String {
    const UNITS: &[&str] = &["B", "KB", "MB", "GB", "TB"];
    let mut size = bytes as f64;
    let mut unit = 0;
    while size >= 1024.0 && unit < UNITS.len() - 1 {
        size /= 1024.0;
        unit += 1;
    }
    format!("{:.1} {}", size, UNITS[unit])
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1100.0, 750.0])
            .with_min_inner_size([800.0, 500.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Rust Torrent Client",
        options,
        Box::new(|cc| Ok(Box::new(App::new(cc)?))),
    )
}