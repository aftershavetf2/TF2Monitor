use super::{
    colors::{CHAT_BLU_COLOR, CHAT_RED_COLOR},
    player_name::{self, PlayerDetailsClick},
    theme,
};
use crate::{
    models::{AppWin, steamid::SteamID},
    tf2::lobby::{LobbyKill, Team},
};
use eframe::egui::{Color32, RichText, ScrollArea, TextStyle, Ui};

pub fn add_kill_feed(ui: &mut Ui, app_win: &mut AppWin) {
    ui.heading("Kill Feed");

    let mut details_click = None;
    ui.push_id("kill_feed", |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.spacing_mut().interact_size.y = ui.text_style_height(&TextStyle::Body);
        ui.spacing_mut().button_padding.y = 1.0;

        ScrollArea::vertical()
            .stick_to_bottom(true)
            .auto_shrink(false)
            .show(ui, |ui| {
                for row in &app_win.lobby.kill_feed {
                    if let Some(click) = add_kill_row(ui, app_win, row) {
                        details_click = Some(click);
                    }
                }
            });
    });
    if let Some(click) = details_click {
        click.apply(app_win, ui.ctx());
    }
}

fn add_kill_row(ui: &mut Ui, app_win: &AppWin, kill_row: &LobbyKill) -> Option<PlayerDetailsClick> {
    ui.horizontal_wrapped(|ui| {
        let killer_click = player_name_click(ui, app_win, kill_row.killer, &kill_row.killer_name);
        ui.colored_label(theme::muted_text(), "killed");
        let victim_click = player_name_click(ui, app_win, kill_row.victim, &kill_row.victim_name);
        ui.colored_label(theme::muted_text(), "with");
        ui.colored_label(Color32::LIGHT_GRAY, kill_row.weapon.replace('_', " "));
        if kill_row.crit {
            ui.colored_label(theme::muted_text(), "(crit)");
        }

        killer_click.or(victim_click)
    })
    .inner
}

fn player_name_click(
    ui: &mut Ui,
    app_win: &AppWin,
    steamid: SteamID,
    logged_name: &str,
) -> Option<PlayerDetailsClick> {
    let (name, team) = match app_win.lobby.get_player(None, Some(steamid)) {
        Some(player) => (player.name.as_str(), player.team),
        None => (logged_name, Team::Unknown),
    };
    let color = if app_win.is_me(Some(steamid)) {
        Color32::WHITE
    } else {
        match team {
            Team::Blue => CHAT_BLU_COLOR,
            Team::Red => CHAT_RED_COLOR,
            _ => theme::muted_text(),
        }
    };

    let name = player_name::show(ui, steamid, RichText::new(name).color(color));
    name.response.on_hover_text("View player details");
    name.click
}
