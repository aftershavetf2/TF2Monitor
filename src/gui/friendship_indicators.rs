use super::player_class_symbol::SYMBOL_SIZE;
use crate::models::AppWin;
use eframe::egui::{Color32, Pos2, Stroke, Ui};

const FRIENDSHIP_ENDPOINT_RADIUS: f32 = 3.0;
const FRIENDSHIP_CURVE_WIDTH: f32 = SYMBOL_SIZE * 0.5 + 6.0;

pub fn add_friendship_indicators(app_win: &mut AppWin, ui: &mut Ui) {
    let indicator_color = Color32::WHITE;
    let stroke = Stroke::new(0.6f32 + 1.0 / ui.ctx().pixels_per_point(), indicator_color);

    let me = app_win.self_steamid;
    let my_friends = app_win.lobby.friendships.get_friends(me);

    // Loop through all players and draw lines between their friends
    for player in app_win.lobby.players.iter() {
        // Lines from me are not drawn
        if player.steamid == me {
            continue;
        }

        let friends = app_win.lobby.friendships.get_friends(player.steamid);

        if let Some(start_pos) = app_win.friendship_positions.get(&player.steamid) {
            for steamid in friends {
                // Friendship is bidirectional, so only draw the line one way,
                if steamid.to_u64() > player.steamid.to_u64() {
                    continue;
                }

                // Lines to me are not drawn
                if *steamid == me {
                    continue;
                }

                // Lines between two of my friends are not drawn
                if my_friends.contains(steamid) && my_friends.contains(&player.steamid) {
                    continue;
                }

                if let Some(end_pos) = app_win.friendship_positions.get(steamid) {
                    // Different low bits mean the sum of the SteamID64 values is odd.
                    let bend_right = (player.steamid.to_u64() ^ steamid.to_u64()) & 1 != 0;
                    draw_curve(ui, *start_pos, *end_pos, &stroke, bend_right);
                }
            }
        }
    }
}

fn draw_curve(ui: &mut Ui, start_pos: Pos2, end_pos: Pos2, stroke: &Stroke, bend_right: bool) {
    for position in [start_pos, end_pos] {
        ui.painter()
            .circle_filled(position, FRIENDSHIP_ENDPOINT_RADIUS, stroke.color);
    }

    if start_pos.x != end_pos.x {
        // These are lines that are between players in different teams
        ui.painter().line_segment([start_pos, end_pos], *stroke);
        return;
    }

    // These are lines between players in the same team
    const NSEGS: usize = 6;
    const XES: [f32; NSEGS] = [0.0, 0.65, 0.95, 1.0, 0.95, 0.65];

    let y_delta = end_pos.y - start_pos.y;
    let y_delta_inc = y_delta / NSEGS as f32;

    let clip = ui
        .clip_rect()
        .shrink(stroke.width * 0.5 + 1.0 / ui.ctx().pixels_per_point());
    let (room, sign) = if bend_right {
        (clip.right() - start_pos.x, 1.0)
    } else {
        (start_pos.x - clip.left(), -1.0)
    };
    let x_scale = sign * room.clamp(0.0, FRIENDSHIP_CURVE_WIDTH);

    let mut a = Pos2::new(0f32, 0f32);
    let mut b = Pos2::new(0f32, 0f32);
    for i in 0..NSEGS {
        a.y = start_pos.y + i as f32 * y_delta_inc;
        b.y = start_pos.y + (i + 1) as f32 * y_delta_inc;

        a.x = start_pos.x + x_scale * XES[i];
        b.x = start_pos.x + x_scale * XES[(i + 1) % NSEGS];

        ui.painter().line_segment([a, b], *stroke);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        gui::{game_tab, theme},
        models::{
            player_profile::test_app,
            steamid::{MIN_STEAMID64, SteamID},
        },
        tf2::lobby::{Player, Team, friendships::Friendships},
    };
    use eframe::egui::{self, Rect, epaint::ClippedShape, pos2};

    #[test]
    fn scoreboard_friendships_center_endpoints_over_icons_and_bend_by_steam_id() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut app = scoreboard_with_friendships();

        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_max(Pos2::ZERO, pos2(1280.0, 800.0))),
            ..Default::default()
        };
        let output = super::super::tests::run_ui(&ctx, input, |root| {
            egui::CentralPanel::default().show(root, |ui| {
                game_tab::show(&mut app, ui);
            });
        });

        assert_friendship_endpoints_over_icons(&app, &output.shapes);
        for (first, second, direction) in [(0, 1, 1.0), (2, 4, -1.0)] {
            let start = app.friendship_positions[&player_id(first)];
            let end = app.friendship_positions[&player_id(second)];
            assert_friendship_curve_bend(&output.shapes, start, end, direction);
        }
    }

    fn player_id(offset: u64) -> SteamID {
        SteamID::from_u64(MIN_STEAMID64 + offset)
    }

    fn scoreboard_with_friendships() -> AppWin {
        let mut app = test_app();
        app.self_steamid = player_id(8);
        app.lobby.players = [
            (0, Team::Blue),
            (1, Team::Blue),
            (2, Team::Blue),
            (4, Team::Blue),
            (8, Team::Red),
        ]
        .into_iter()
        .map(|(offset, team)| Player {
            steamid: player_id(offset),
            name: format!("Player {offset}"),
            team,
            friends: match offset {
                0 => Some([player_id(1), app.self_steamid].into_iter().collect()),
                2 => Some([player_id(4)].into_iter().collect()),
                _ => None,
            },
            ..Default::default()
        })
        .collect();
        app.lobby.friendships = Friendships::from_lobby(&app.lobby);
        app
    }

    fn assert_friendship_endpoints_over_icons(app: &AppWin, shapes: &[ClippedShape]) {
        let mut class_centers: Vec<_> = shapes
            .iter()
            .enumerate()
            .filter_map(|(index, shape)| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == "?" => {
                    Some((index, text.galley.rect.center() + text.pos.to_vec2()))
                }
                _ => None,
            })
            .collect();
        class_centers.sort_by(|(_, a), (_, b)| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
        assert_eq!(class_centers.len(), 5);
        for (offset, (icon_index, icon_center)) in [0, 1, 2, 4].into_iter().zip(class_centers) {
            let anchor = app.friendship_positions[&player_id(offset)];
            assert!(anchor.distance(icon_center) <= 1.0);
            let shapes_above_icon = &shapes[icon_index + 1..];
            assert!(shapes_above_icon.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::Circle(circle)
                    if circle.center == anchor && circle.radius == FRIENDSHIP_ENDPOINT_RADIUS)
            }));
            assert!(shapes_above_icon.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::LineSegment { points, .. }
                    if points.iter().any(|point| point.distance(anchor) < 0.01))
            }));
        }
    }

    fn assert_friendship_curve_bend(
        shapes: &[ClippedShape],
        start: Pos2,
        end: Pos2,
        direction: f32,
    ) {
        assert_eq!(start.x, end.x);
        let mut greatest_bend: f32 = 0.0;
        for shape in shapes {
            let egui::Shape::LineSegment { points, .. } = &shape.shape else {
                continue;
            };
            if !points
                .iter()
                .all(|point| point.y >= start.y && point.y <= end.y)
            {
                continue;
            }
            for point in points {
                let offset = (point.x - start.x) * direction;
                assert!(offset >= 0.0);
                greatest_bend = greatest_bend.max(offset);
            }
        }
        assert!(greatest_bend >= SYMBOL_SIZE * 0.5 + FRIENDSHIP_ENDPOINT_RADIUS);
    }

    #[test]
    fn friendship_curves_stay_inside_both_horizontal_edges() {
        let ctx = egui::Context::default();
        let mut clip = Rect::NOTHING;
        let output = super::super::tests::run_ui(&ctx, egui::RawInput::default(), |root| {
            egui::CentralPanel::default().show(root, |ui| {
                clip = ui.clip_rect();
                let stroke = Stroke::new(2.0, Color32::WHITE);
                for (x, dir) in [(clip.left() + 8.0, false), (clip.right() - 8.0, true)] {
                    draw_curve(ui, pos2(x, 30.0), pos2(x, 600.0), &stroke, dir);
                }
            });
        });
        let mut segment_count = 0;
        for shape in &output.shapes {
            if let egui::Shape::LineSegment { points, stroke } = shape.shape {
                for point in points {
                    assert!(point.x - stroke.width * 0.5 >= clip.left());
                    assert!(point.x + stroke.width * 0.5 <= clip.right());
                }
                segment_count += 1;
            }
        }
        assert_eq!(segment_count, 12);
    }
}
