use super::{recently_left::add_recently_left_players, scoreboard_team::scoreboard_team};
use crate::{
    models::AppWin,
    tf2::lobby::{Player, Team},
};
use eframe::egui::{Color32, Direction, Layout, Ui, vec2};

const EMPTY_SCOREBOARD_HEIGHT: f32 = 160.0;

pub fn add_scoreboard(app_win: &mut AppWin, ui: &mut Ui) {
    if app_win.lobby.players.is_empty() {
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), EMPTY_SCOREBOARD_HEIGHT),
            Layout::centered_and_justified(Direction::TopDown),
            |ui| ui.label("No players to show. Join a server."),
        );
        add_recently_left_players(app_win, ui);
        return;
    }

    // Player list, also check if there are teams at all
    let mut sorted_players: Vec<Player> = app_win.lobby.players.clone();
    sorted_players.sort_by(cmp_for_scoreboard);

    let blu_players: Vec<&Player> = sorted_players
        .iter()
        .filter(|p| p.team == Team::Blue)
        .collect();
    let red_players: Vec<&Player> = sorted_players
        .iter()
        .filter(|p| p.team == Team::Red)
        .collect();
    let spectator_players: Vec<&Player> = sorted_players
        .iter()
        .filter(|p| p.team == Team::Spec)
        .collect();
    let unknown_players: Vec<&Player> = sorted_players
        .iter()
        .filter(|p| p.team == Team::Unknown)
        .collect();

    // If there's a lobby with red/blu teams, show the scoreboard
    if !blu_players.is_empty() || !red_players.is_empty() {
        ui.columns(2, |ui| {
            scoreboard_team(app_win, &mut ui[0], "Blu", &blu_players);
            scoreboard_team(app_win, &mut ui[1], "Red", &red_players);
        });
    } else if !unknown_players.is_empty() {
        // Make two teams of a maximum of 12 players each,
        // the player list is sorted so after 24 players there are players
        // with low scores
        let team1: Vec<&Player> = unknown_players.iter().take(12).copied().collect();
        let team2: Vec<&Player> = unknown_players.iter().skip(12).take(12).copied().collect();
        let rest_team: Vec<&Player> = unknown_players.iter().skip(24).copied().collect();
        ui.columns(2, |ui| {
            scoreboard_team(app_win, &mut ui[0], "Players 1-12", &team1);
            scoreboard_team(app_win, &mut ui[1], "Players 13-24", &team2);
        });

        if !rest_team.is_empty() {
            ui.separator();
            let player_names: String = rest_team
                .iter()
                .map(|p| p.name.clone())
                .collect::<Vec<String>>()
                .join(", ");
            ui.colored_label(
                super::theme::muted_text(),
                format!("Unknown team: {}", player_names),
            );
        }
    }

    if !spectator_players.is_empty() {
        let player_names: String = spectator_players
            .iter()
            .map(|p| p.name.clone())
            .collect::<Vec<String>>()
            .join(", ");
        ui.colored_label(Color32::WHITE, format!("Spectators: {}", player_names));

        if !unknown_players.is_empty() {
            ui.separator();
        }
    }

    add_recently_left_players(app_win, ui);
}

fn cmp_for_scoreboard(a: &Player, b: &Player) -> std::cmp::Ordering {
    // Sort by team first, then by kills, then by secondary criteria
    if a.team != b.team {
        return a.team.cmp(&b.team);
    }

    // Sort by kills (descending)
    if a.kills != b.kills {
        return a.kills.cmp(&b.kills).reverse();
    }

    // If kills are equal, sort by deaths (ascending), then name
    if a.deaths != b.deaths {
        return a.deaths.cmp(&b.deaths);
    }

    a.name.cmp(&b.name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{gui::theme, models::player_profile::test_app};
    use eframe::egui::{self, Pos2, Rect};

    #[test]
    fn empty_scoreboard_reserves_height_and_centers_the_message() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut app = test_app();
        let mut bounds = Rect::NOTHING;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
            ..Default::default()
        };
        let output = super::super::tests::run_ui(&ctx, input, |root| {
            egui::CentralPanel::default().show(root, |ui| {
                let area = ui.available_rect_before_wrap();
                add_scoreboard(&mut app, ui);
                let bottom = ui.cursor().top() - ui.spacing().item_spacing.y;
                bounds = Rect::from_min_max(area.min, egui::pos2(area.right(), bottom));
                super::super::player_details_panel::add_player_details_panel(&mut app, ui);
            });
        });
        let find_text = |label| {
            output.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == label => Some(text),
                _ => None,
            })
        };
        let message = find_text("No players to show. Join a server.").unwrap();
        let player_details = find_text("Select a player to see their details.").unwrap();
        let text_center = message.galley.rect.center() + message.pos.to_vec2();
        assert_eq!(bounds.height(), EMPTY_SCOREBOARD_HEIGHT);
        assert!(text_center.distance(bounds.center()) <= 1.0);
        assert_eq!(message.fallback_color, player_details.fallback_color);
    }
}
