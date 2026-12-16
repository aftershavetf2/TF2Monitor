use super::disclosure;
use crate::{
    models::steamid::SteamID,
    shadefall::{self, MatchStats},
};
use eframe::egui::{self, Ui};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    sync::{Arc, OnceLock},
    thread,
    time::{Duration, Instant},
};

const CACHE_DURATION: Duration = Duration::from_secs(300);
const ERROR_CACHE_DURATION: Duration = Duration::from_secs(30);

pub(crate) struct ShadefallStats {
    open: Cell<bool>,
    requests: RefCell<HashMap<SteamID, Arc<OnceLock<CompletedRequest>>>>,
}

impl Default for ShadefallStats {
    fn default() -> Self {
        Self {
            open: Cell::new(true),
            requests: RefCell::default(),
        }
    }
}

struct CompletedRequest {
    result: Result<Option<MatchStats>, ()>,
    expires: Instant,
}

impl ShadefallStats {
    pub(crate) fn show(&self, ui: &mut Ui, steamid: SteamID) {
        let request = self.request(steamid, ui.ctx());
        disclosure::show(
            ui,
            "shadefall_stats",
            "Shadefall",
            &self.open,
            |ui| match request.get().map(|completed| completed.result) {
                None => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Loading Shadefall stats…");
                    });
                }
                Some(Ok(None)) => {
                    ui.label("No TF2 match stats available.");
                }
                Some(Err(())) => {
                    ui.label("Could not load Shadefall stats.");
                }
                Some(Ok(Some(stats))) => show_comparison(ui, stats),
            },
        );
    }

    fn request(&self, steamid: SteamID, ctx: &egui::Context) -> Arc<OnceLock<CompletedRequest>> {
        let mut requests = self.requests.borrow_mut();
        let now = Instant::now();
        if let Some(request) = requests.get(&steamid)
            && request
                .get()
                .is_none_or(|completed| completed.expires > now)
        {
            return Arc::clone(request);
        }
        requests.retain(|_, request| {
            request
                .get()
                .is_none_or(|completed| completed.expires > now)
        });

        let request = Arc::new(OnceLock::new());
        let completed = Arc::clone(&request);
        let ctx = ctx.clone();
        let worker = thread::Builder::new()
            .name("shadefall-stats".into())
            .spawn(move || {
                let result = shadefall::fetch(steamid).map_err(|error| {
                    log::debug!("Could not fetch Shadefall stats for {steamid:?}: {error}");
                });
                let duration = if result.is_ok() {
                    CACHE_DURATION
                } else {
                    ERROR_CACHE_DURATION
                };
                let _ = completed.set(CompletedRequest {
                    result,
                    expires: Instant::now() + duration,
                });
                ctx.request_repaint();
            });
        if let Err(error) = worker {
            log::warn!("Could not start Shadefall stats request: {error}");
            let _ = request.set(CompletedRequest {
                result: Err(()),
                expires: now + ERROR_CACHE_DURATION,
            });
        }
        requests.insert(steamid, Arc::clone(&request));
        request
    }
}

fn show_comparison(ui: &mut Ui, stats: MatchStats) {
    let player = stats.player;
    let average = stats.average;
    let matches = stats.matches;
    let match_label = if matches == 1 { "match" } else { "matches" };
    ui.label(format!("{matches} analyzed TF2 {match_label}"));

    egui::Grid::new("shadefall-stats")
        .striped(true)
        .show(ui, |ui| {
            ui.label("Metric");
            ui.label("Player");
            ui.label("Average");
            ui.end_row();

            for (label, value, baseline, precision, unit) in [
                ("K/D", player.kd, average.kd, 2, ""),
                ("Accuracy", player.accuracy, average.accuracy, 1, "%"),
                (
                    "Crosshair Placement",
                    player.crosshair_degrees,
                    average.crosshair_degrees,
                    1,
                    "°",
                ),
                (
                    "Reaction Time",
                    player.reaction_ms,
                    average.reaction_ms,
                    0,
                    " ms",
                ),
            ] {
                ui.label(label);
                for number in [value, baseline] {
                    ui.label(number.map_or_else(
                        || "—".into(),
                        |number| format!("{number:.precision$}{unit}"),
                    ));
                }
                ui.end_row();
            }
        });
}
