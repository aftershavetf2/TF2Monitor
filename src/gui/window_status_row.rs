use super::background_image::ImageDescription;
use crate::models::AppWin;
use eframe::egui::{Align, Layout, Ui};

pub fn add_status_row(app_win: &AppWin, ui: &mut Ui, _image_desc: &ImageDescription) {
    ui.horizontal(|ui| {
        let lobby = &app_win.lobby;
        ui.label(format!(
            "Lobby: {} players, {} chat",
            lobby.players.len(),
            lobby.chat.len()
        ));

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
