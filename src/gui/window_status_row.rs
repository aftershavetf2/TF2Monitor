use super::background_image::ImageDescription;
use crate::{
    appbus::{LogFileStatus, RconStatus},
    models::AppWin,
};
use eframe::egui::{Align, Layout, Ui};
use std::path::PathBuf;

pub fn add_status_row(app_win: &AppWin, ui: &mut Ui, _image_desc: &ImageDescription) {
    ui.horizontal(|ui| {
        let lobby = &app_win.lobby;
        ui.label(format!(
            "Lobby: {} players, {} chat",
            lobby.players.len(),
            lobby.chat.len()
        ));

        let (logfile_status, rcon_status) = {
            let bus = app_win.bus.lock().unwrap();
            (bus.logfile_status.clone(), bus.rcon_status)
        };
        ui.separator();
        show_logfile_status(ui, logfile_status);
        show_rcon_status(ui, rcon_status);

        if !app_win.settings_window_open
            && let Some(error) = &app_win.settings_save_error
        {
            ui.colored_label(ui.visuals().error_fg_color, "Settings could not be saved")
                .on_hover_text(error);
        }

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(if cfg!(target_os = "macos") {
                "Zoom with Cmd +/-"
            } else {
                "Zoom with Ctrl +/-"
            });
            // add_image_creds(ui, image_desc);
        });
    });
}

fn show_logfile_status(ui: &mut Ui, status: Option<(PathBuf, LogFileStatus)>) {
    let Some((path, status)) = status else {
        ui.label("TF2 Log: Checking");
        return;
    };
    match status {
        LogFileStatus::Reading => ui.label("TF2 Log: Reading").on_hover_text(path.display().to_string()),
        LogFileStatus::Missing => ui
            .colored_label(ui.visuals().warn_fg_color, "TF2 Log: Missing")
            .on_hover_text(format!(
                "Check the log file path in Settings and make sure TF2 is writing a console log.\n{}",
                path.display()
            )),
        LogFileStatus::Unreadable => ui
            .colored_label(ui.visuals().error_fg_color, "TF2 Log: Unreadable")
            .on_hover_text(format!("TF2Monitor could not read this log file.\n{}", path.display())),
    };
}

fn show_rcon_status(ui: &mut Ui, status: RconStatus) {
    match status {
        RconStatus::Checking => ui.label("RCON: Checking"),
        RconStatus::Responding => ui.label("RCON: Responding"),
        RconStatus::Unavailable => ui
            .colored_label(ui.visuals().warn_fg_color, "RCON: Unavailable")
            .on_hover_text("Make sure TF2 is running and check the RCON address, port, and password in Settings."),
    };
}
