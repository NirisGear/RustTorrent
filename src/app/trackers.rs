use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use eframe::egui;
use librqbit::AddTorrentOptions;

use super::App;
use crate::event::Event;

const TRACKER_INTERVAL: Duration = Duration::from_secs(30 * 60);

impl App {
    pub(crate) fn fetch_trackers(&mut self, ctx: &egui::Context) {
        let Some(url) = self.tracker_source.clone() else {
            return;
        };
        self.tracker_busy = true;
        // Agenda a próxima tentativa agora, para que falhas não sejam
        // refeitas a cada frame.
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

    /// librqbit não permite alterar trackers de um torrent ativo: precisa ser
    /// removido (sem apagar arquivos) e adicionado de novo, preservando pasta,
    /// seleção de arquivos e ID.
    pub(crate) fn apply_trackers_to_existing(&mut self, ctx: &egui::Context) {
        self.refresh_torrents();
        let mut jobs = Vec::new();

        for t in &self.torrents {
            let stats = t.handle.stats();
            if stats.finished || !matches!(stats.state, librqbit::TorrentStatsState::Live) {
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
                continue; // Nenhum tracker novo para este torrent.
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
                let add = librqbit::AddTorrent::from_bytes(bytes.clone());
                if let Err(e) = session.add_torrent(add, Some(new_opts)).await {
                    errors.push(format!("Torrent {id}: {e:#}"));
                    // Tenta restaurar a configuração anterior.
                    let add = librqbit::AddTorrent::from_bytes(bytes);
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