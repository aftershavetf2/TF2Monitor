use super::{player_name, player_tooltip::add_player_tooltip};
use crate::models::AppWin;
use eframe::egui::Ui;

pub fn add_recently_left_players(app_win: &mut AppWin, ui: &mut Ui) {
    if app_win.lobby.recently_left_players.is_empty() {
        return;
    }

    ui.separator();

    ui.horizontal_wrapped(|ui| {
        ui.label(format!(
            "Recent players ({}):\n",
            app_win.lobby.recently_left_players.len(),
        ));
        ui.separator();

        for player in &app_win.lobby.recently_left_players.clone() {
            // ui.horizontal_wrapped(|ui| {
            if let Some(steam_info) = &player.steam_info {
                super::theme::image(ui, eframe::egui::Image::new(&steam_info.avatar_thumb))
                    .on_hover_ui_at_pointer(|ui| {
                        add_player_tooltip(ui, player, &app_win.tf2bd_lists)
                    });
            }

            let name = player_name::show(ui, player.steamid, player.name.as_str());
            name.response
                .on_hover_ui_at_pointer(|ui| add_player_tooltip(ui, player, &app_win.tf2bd_lists));
            if let Some(click) = name.click {
                click.apply(app_win, ui.ctx());
            }
        }
    });
}
