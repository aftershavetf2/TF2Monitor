pub mod lobby;
pub mod logfile;
pub mod rcon;
pub mod steamapi;
pub mod weapon_classes;

use crate::{appbus::AppBus, db::connection::DbPool, models::app_settings::AppSettings};
use std::sync::{Arc, Mutex, mpsc};

/// Starts the TF2 workers and returns the shutdown operation for lobby recording.
pub fn start(
    settings: &AppSettings,
    bus: &Arc<Mutex<AppBus>>,
    db: &DbPool,
) -> impl FnOnce() + use<> {
    let (stop_lobby, lobby_stop) = mpsc::channel();
    let (stop_logfile, logfile_stop) = mpsc::channel();
    let _rcon_thread = rcon::rcon_thread::start(settings, bus);
    let lobby_thread = lobby::lobby_thread::start(settings, bus, db, lobby_stop);
    let _steamapi_thread = steamapi::steamapi_thread::start(settings, bus, db);
    let logfile_thread = logfile::logfile_watcher::start(settings, bus, logfile_stop);

    move || {
        // Deliver the last console events before the lobby worker saves its report.
        let _ = stop_logfile.send(());
        if logfile_thread.join().is_err() {
            log::error!("Logfile watcher stopped unexpectedly.");
        }
        let _ = stop_lobby.send(());
        if lobby_thread.join().is_err() {
            log::error!("Lobby worker stopped unexpectedly.");
        }
    }
}
