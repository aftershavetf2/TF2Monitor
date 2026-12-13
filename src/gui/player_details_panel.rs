use super::{
    colors::hex_to_rgb, comments::add_profile_comments, player_flag_editor::add_player_flag_editor,
    playtime::add_playtime,
};
use crate::{
    models::{
        AppWin,
        player_profile::{FetchStatus, PlayerProfile, ProfileCommentsError},
        steamid::SteamID,
    },
    tf2::lobby::{Player, PlayerKill, Tf2PlayMinutes},
};
use eframe::egui::{self, Image, OpenUrl, ScrollArea, Ui, Vec2};

pub fn add_player_details_panel(app_win: &mut AppWin, ui: &mut Ui) {
    ui.heading("Player Details");

    let steamid = app_win.selected_player;
    if steamid.is_none() {
        ui.centered_and_justified(|ui| {
            ui.label("Select a player to see their details.");
        });
        return;
    }

    ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            add_player_details_for_steamid(app_win, ui, steamid.unwrap());
        });
}

pub fn show_player_details_windows(app_win: &mut AppWin, ctx: &egui::Context) {
    if app_win.open_player_details_windows.is_empty() {
        return;
    }

    let open_windows = app_win.open_player_details_windows.clone();
    let mut still_open = Vec::with_capacity(open_windows.len());

    for steamid in open_windows {
        let mut window_open = true;
        let window_title = player_window_title(app_win, steamid);

        super::theme::window(ctx, window_title)
            .id(egui::Id::unique((
                "player_details_window",
                steamid.to_u64(),
            )))
            .open(&mut window_open)
            .resizable(true)
            .default_width(420.0)
            .default_height(640.0)
            .show(ctx, |ui| {
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        add_player_details_for_steamid(app_win, ui, steamid);
                    });
            });

        if window_open {
            still_open.push(steamid);
        }
    }

    app_win.open_player_details_windows = still_open;
}

pub fn add_player_details_for_steamid(app_win: &AppWin, ui: &mut Ui, steamid: SteamID) {
    let profile = match app_win.player_profile(steamid) {
        Ok(profile) => profile,
        Err(error) => {
            ui.colored_label(
                ui.visuals().error_fg_color,
                format!("Could not load the player profile from the local database. {error}"),
            );
            return;
        }
    };
    let live = app_win.lobby.get_player(None, Some(steamid));
    let display = prepare_display_player(app_win, &profile, live);
    let player = &display;
    let status = app_win.profile_status.get(&steamid);

    if let Some(live) = live {
        add_player_kick_buttons(app_win, live, ui);
    }
    ui.add_space(8.0);

    add_profile_summary(player, ui, status);

    ui.label("");

    add_player_community_links(player, ui);

    ui.label("");

    add_player_flag_editor(app_win, ui, player);

    ui.add_space(12.0);
    super::player_notes::show(app_win, ui, steamid);

    ui.label("");

    if app_win.tf2bd_lists.has_match(steamid) {
        ui.heading("TF2BD");
        ui.scope(|ui| super::markings::add_tf2bd_sources(ui, steamid, &app_win.tf2bd_lists));
        ui.add_space(12.0);
    }

    add_player_sourcebans(player, ui);

    ui.label("");

    add_session_activity(app_win, ui, steamid, live.is_some());

    ui.label("");

    add_player_comments(
        player,
        ui,
        status,
        app_win.profile_comments_errors.get(&steamid),
    );
}

fn prepare_display_player(
    app_win: &AppWin,
    profile: &PlayerProfile,
    live: Option<&Player>,
) -> Player {
    let mut player = profile.display_player();
    if let Some(live) = live.filter(|player| !player.name.trim().is_empty()) {
        player.name = live.name.clone();
    }
    player.reputation = app_win
        .profile_reputations
        .get(&profile.steamid)
        .cloned()
        .or_else(|| live.and_then(|player| player.reputation.clone()));
    player
}

fn add_player_comments(
    player: &Player,
    ui: &mut Ui,
    status: Option<&FetchStatus>,
    error: Option<&ProfileCommentsError>,
) {
    let comments_error = error.map(|error| match error {
        ProfileCommentsError::SteamCommunity => "Could not fetch comments from Steam Community.",
        ProfileCommentsError::PrivateProfile => "This Steam profile is private.",
        ProfileCommentsError::RateLimited => {
            "Steam Community is limiting comment requests. Retrying later."
        }
        ProfileCommentsError::CacheWrite => "Could not save comments to the local database.",
    });
    let comments_placeholder = match status {
        None | Some(FetchStatus::Loading) => "Loading comments from Steam Community…",
        Some(FetchStatus::Unavailable) => "A Steam Web API key is required to fetch comments.",
        Some(FetchStatus::TimedOut) => "Timed out waiting for profile data.",
        _ => "No comments available in the local database.",
    };
    add_profile_comments(player, ui, comments_placeholder, comments_error);
}

fn profile_summary_status(status: Option<&FetchStatus>) -> (bool, &'static str) {
    match status {
        None | Some(FetchStatus::Loading) => (true, "Loading…"),
        Some(FetchStatus::TimedOut) => (false, "Profile update timed out"),
        Some(FetchStatus::CacheIncomplete) => (false, "Missing from the local database"),
        Some(FetchStatus::CacheWriteFailed) => (false, "Could not update the local database"),
        Some(FetchStatus::Unavailable) => (false, "Steam Web API key is missing"),
        Some(FetchStatus::Ready) => (false, "Not available"),
    }
}

fn add_profile_summary(player: &Player, ui: &mut Ui, status: Option<&FetchStatus>) {
    let (loading, missing) = profile_summary_status(status);
    ui.horizontal(|ui| {
        if let Some(steam_info) = &player.steam_info {
            add_player_avatar(ui, &steam_info.avatar_full);
        } else {
            ui.label(missing);
        }

        ui.vertical(|ui| {
            ui.heading(player.name.as_str());

            if let Some(steam_info) = &player.steam_info {
                ui.label(if steam_info.public_profile {
                    "Public profile"
                } else {
                    "Private profile"
                });

                ui.label(format!(
                    "Account created: {}",
                    steam_info.get_account_created()
                ));
            }

            ui.label(format!("SteamID64: {}", player.steamid.to_u64()));
            ui.label(format!("SteamID32: {}", player.steamid.to_steam_id32()));

            if player.tf2_play_minutes == Tf2PlayMinutes::Loading && !loading {
                ui.label(format!("TF2 playtime: {missing}"));
            } else {
                add_playtime(ui, player);
            }

            if let Some(friends) = &player.friends {
                ui.label(format!("{} friends", friends.len()));
            } else {
                ui.label(format!("Friends: {missing}"));
            }

            if let Some(reason) = player.has_steam_bans() {
                ui.label(reason);
            } else if player.steam_bans.is_none() {
                ui.label(format!("Steam bans: {missing}"));
            } else {
                ui.label("No Steam bans");
            }
        });
    });
}

fn add_session_activity(app_win: &AppWin, ui: &mut Ui, steamid: SteamID, is_live: bool) {
    if let Some(session) = app_win
        .match_snapshots
        .get(&steamid)
        .filter(|s| s.session_id == app_win.lobby.session_id)
    {
        if !is_live {
            ui.heading("Last seen in this session");
        }
        add_player_kills(&session.kills_with, ui);
    } else {
        ui.label("Not on the current server");
    }
}

fn player_window_title(app_win: &AppWin, steamid: SteamID) -> String {
    if let Some(live) = app_win
        .lobby
        .get_player(None, Some(steamid))
        .filter(|player| !player.name.trim().is_empty())
    {
        return format!("Player Details - {}", live.name);
    }
    let name = app_win
        .player_profile(steamid)
        .map(|p| p.name)
        .unwrap_or_else(|_| steamid.to_u64().to_string());
    format!("Player Details - {name}")
}

fn add_player_avatar(ui: &mut Ui, avatar_url: &str) {
    let image = Image::from_uri(avatar_url)
        .fit_to_exact_size(Vec2::new(100.0, 100.0))
        .corner_radius(3.0);
    super::theme::image(ui, image);
}

fn add_player_kills(kills_with: &[PlayerKill], ui: &mut Ui) {
    ui.heading("Kills");

    if kills_with.is_empty() {
        ui.label("No kills yet");
        return;
    }

    let kills: Vec<&PlayerKill> = kills_with.iter().rev().take(20).collect();

    let names = kills
        .iter()
        .map(|k| {
            format!(
                "{}{}",
                k.weapon.replace('_', " "),
                if k.crit { " (crit)" } else { "" }
            )
        })
        .collect::<Vec<String>>()
        .join(", ");

    ui.label(names);
}

fn add_player_community_links(player: &Player, ui: &mut Ui) {
    fn make_link(ui: &mut Ui, url: String, text: &str) {
        if ui.button(text).clicked() {
            ui.ctx().open_url(OpenUrl {
                url: url.clone(),
                new_tab: true,
            });
        }
    }

    ui.scope(|ui| {
        ui.style_mut().visuals.widgets.inactive.weak_bg_fill = hex_to_rgb(0x89661D);

        ui.horizontal_wrapped(|ui| {
            // ui.label("View on");
            make_link(ui, player.steamid.steam_community_url(), "Steam");
            make_link(ui, player.steamid.steam_history_url(), "SteamHistory");
            // make_link(ui, player.steamid.steam_rep_url(), "SteamRep");
            // make_link(ui, player.steamid.steam_id_url(), "SteamID");
            make_link(ui, player.steamid.shadefall_url(), "Shadefall");
            make_link(ui, player.steamid.rep_tf_url(), "Rep.TF");
        });
    });
}

fn add_player_kick_buttons(app_win: &AppWin, player: &Player, ui: &mut Ui) {
    ui.horizontal_wrapped(|ui| {
        ui.scope(|ui| {
            ui.style_mut().visuals.widgets.inactive.weak_bg_fill = hex_to_rgb(0x89161D);
            ui.style_mut().visuals.widgets.hovered.weak_bg_fill = hex_to_rgb(0x631016);

            if ui.button("Kick for Cheating").clicked() {
                log::info!("Voting to kick player '{}' for cheating", player.name);
                let cmd = format!("callvote kick \"{} cheating\"", player.id);
                let current = app_win.shared_lobby.get();
                if current.session_id == app_win.lobby.session_id
                    && current
                        .get_player(None, Some(player.steamid))
                        .is_some_and(|p| p.id == player.id)
                {
                    app_win.bus.lock().unwrap().send_rcon_cmd(cmd.as_str());
                }
            }
        });

        ui.scope(|ui| {
            ui.style_mut().visuals.widgets.inactive.weak_bg_fill = hex_to_rgb(0x89161D);
            ui.style_mut().visuals.widgets.hovered.weak_bg_fill = hex_to_rgb(0x631016);

            if ui.button("Kick for Idle").clicked() {
                log::info!("Voting to kick player '{}' for idling", player.name);
                let cmd = format!("callvote kick \"{} idle\"", player.id);
                let current = app_win.shared_lobby.get();
                if current.session_id == app_win.lobby.session_id
                    && current
                        .get_player(None, Some(player.steamid))
                        .is_some_and(|p| p.id == player.id)
                {
                    app_win.bus.lock().unwrap().send_rcon_cmd(cmd.as_str());
                }
            }
        });

        ui.scope(|ui| {
            ui.style_mut().visuals.widgets.inactive.weak_bg_fill = hex_to_rgb(0x89161D);
            ui.style_mut().visuals.widgets.hovered.weak_bg_fill = hex_to_rgb(0x631016);

            if ui.button("Kick for Scamming").clicked() {
                log::info!("Voting to kick player '{}' for scamming", player.name);
                let cmd = format!("callvote kick \"{} scamming\"", player.id);
                let current = app_win.shared_lobby.get();
                if current.session_id == app_win.lobby.session_id
                    && current
                        .get_player(None, Some(player.steamid))
                        .is_some_and(|p| p.id == player.id)
                {
                    app_win.bus.lock().unwrap().send_rcon_cmd(cmd.as_str());
                }
            }
        });
    });
}

fn add_player_sourcebans(player: &Player, ui: &mut Ui) {
    ui.heading("SourceBans");
    let Some(reputation) = &player.reputation else {
        ui.label("Community ban data is not available yet");
        return;
    };
    if reputation.source_bans.is_empty() {
        ui.label("No bans found in available data");
    }
    let today = crate::utils::utc_today();
    let details_color = ui.visuals().weak_text_color();
    for ban in &reputation.source_bans {
        super::markings::add_sourceban_row(ui, ban, today, details_color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        models::player_profile::{
            FetchStatus, ProfileCommentsError, ProfileEvent, seed_account, test_app,
        },
        tf2::lobby::Player,
    };

    fn render(app: &AppWin, id: SteamID) -> String {
        let ctx = egui::Context::default();
        super::super::theme::install(&ctx);
        let output = super::super::tests::run_ui(
            &ctx,
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(650.0, 1600.0),
                )),
                ..Default::default()
            },
            |root| {
                egui::CentralPanel::default()
                    .show(root, |ui| add_player_details_for_steamid(app, ui, id));
            },
        );
        output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn profile_comments_show_the_failed_source() {
        let mut app = test_app();
        let id = SteamID::from_u64(crate::models::steamid::MIN_STEAMID64 + 1);
        for (error, message) in [
            (
                ProfileCommentsError::SteamCommunity,
                "Could not fetch comments from Steam Community.",
            ),
            (
                ProfileCommentsError::PrivateProfile,
                "This Steam profile is private.",
            ),
            (
                ProfileCommentsError::RateLimited,
                "Steam Community is limiting comment requests. Retrying later.",
            ),
            (
                ProfileCommentsError::CacheWrite,
                "Could not save comments to the local database.",
            ),
        ] {
            app.bus
                .lock()
                .unwrap()
                .profile_events
                .broadcast(ProfileEvent::CommentsError(id, Some(error)));
            app.get_latest_lobby();
            assert!(render(&app, id).contains(message));
        }

        app.bus
            .lock()
            .unwrap()
            .profile_events
            .broadcast(ProfileEvent::CommentsError(id, None));
        app.get_latest_lobby();
        assert!(render(&app, id).contains("Loading comments from Steam Community"));
    }

    #[test]
    fn player_markings_and_notes_are_visible_without_cached_account_or_lobby_membership() {
        use crate::tf2bd::models::PlayerAttribute;

        let mut app = test_app();
        let id = SteamID::from_u64(crate::models::steamid::MIN_STEAMID64 + 1);
        app.profile_status.insert(id, FetchStatus::Unavailable);
        app.markings
            .set_flag(id, "Offline player", PlayerAttribute::Cheater, true)
            .unwrap();
        app.markings
            .save_note(id, "Reason for flag".into())
            .unwrap();
        let text = render(&app, id);
        assert!(text.contains("Offline player"));
        assert_eq!(
            app.player_profile(id).unwrap().flags,
            [PlayerAttribute::Cheater]
        );
        assert!(text.contains("Flags:"));
        assert!(text.contains("Notes"));
        assert!(text.contains("Reason for flag"));
        assert!(text.contains("SteamHistory\nShadefall\nRep.TF"));
        assert!(text.contains("Not on the current server"));
        assert!(!text.contains("Kick for "));
        assert!(!text.contains("not found"));
        assert!(!text.contains("Loading friends"));
    }

    #[test]
    fn kick_controls_require_current_membership_and_stats_do_not_cross_sessions() {
        let mut app = test_app();
        let id = SteamID::from_u64(crate::models::steamid::MIN_STEAMID64 + 1);
        seed_account(&app, id, "Player");
        let mut lobby = app.shared_lobby.get();
        lobby.players.push(Player {
            steamid: id,
            id: 7,
            kills: 9,
            deaths: 2,
            kills_with: vec![PlayerKill {
                weapon: "old_session_weapon".into(),
                crit: false,
            }],
            ..Default::default()
        });
        app.shared_lobby.set(lobby.clone());
        app.get_latest_lobby();
        let text = render(&app, id);
        assert!(text.contains("Kick for "));
        assert!(text.contains("old session weapon"));
        assert_eq!(app.match_snapshots[&id].kills, 9);
        assert_eq!(app.match_snapshots[&id].deaths, 2);
        lobby.players.clear();
        app.shared_lobby.set(lobby.clone());
        app.get_latest_lobby();
        let text = render(&app, id);
        assert!(!text.contains("Kick for "));
        assert!(text.contains("Last seen in this session"));
        assert!(text.contains("old session weapon"));
        lobby.session_id += 1;
        app.shared_lobby.set(lobby);
        app.get_latest_lobby();
        let text = render(&app, id);
        assert!(!text.contains("old session weapon"));
        assert!(text.contains("Not on the current server"));

        let mut lobby = app.shared_lobby.get();
        lobby.players.push(Player {
            steamid: id,
            id: 12,
            kills_with: vec![PlayerKill {
                weapon: "new_session_weapon".into(),
                crit: true,
            }],
            ..Default::default()
        });
        app.shared_lobby.set(lobby);
        app.get_latest_lobby();
        let text = render(&app, id);
        assert!(text.contains("Kick for "));
        assert!(text.contains("new session weapon (crit)"));
        assert!(!text.contains("old session weapon"));
    }
}
