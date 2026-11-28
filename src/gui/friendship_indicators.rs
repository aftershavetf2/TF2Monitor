use crate::models::AppWin;
use eframe::egui::{Color32, Pos2, Stroke, Ui};

pub(super) const FRIENDSHIP_ENDPOINT_RADIUS: f32 = 3.0;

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
                    // Draw a line between the two players
                    // The left/right direction of the line
                    // depends on the two steamids
                    let dir = 1 == (player.steamid.to_u64() ^ steamid.to_u64()) & 1;
                    draw_curve(ui, *start_pos, *end_pos, &stroke, dir);
                }
            }
        }
    }
}

fn draw_curve(ui: &mut Ui, start_pos: Pos2, end_pos: Pos2, stroke: &Stroke, dir: bool) {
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
    const PEAK_X: f32 = 9.5;
    const XES: [f32; NSEGS] = [0.0, 6.0, 9.0, PEAK_X, 9.0, 6.0];

    let y_delta = end_pos.y - start_pos.y;
    let y_delta_inc = y_delta / NSEGS as f32;

    let clip = ui
        .clip_rect()
        .shrink(stroke.width * 0.5 + 1.0 / ui.ctx().pixels_per_point());
    let (room, sign) = if dir {
        (clip.right() - start_pos.x, -1.0)
    } else {
        (start_pos.x - clip.left(), 1.0)
    };
    let x_scale = sign * (1.0 + y_delta.abs() / 150.0).min(room.max(0.0) / PEAK_X);

    let mut a = Pos2::new(0f32, 0f32);
    let mut b = Pos2::new(0f32, 0f32);
    for i in 0..NSEGS {
        a.y = start_pos.y + i as f32 * y_delta_inc;
        b.y = start_pos.y + (i + 1) as f32 * y_delta_inc;

        a.x = start_pos.x - x_scale * XES[i];
        b.x = start_pos.x - x_scale * XES[(i + 1) % NSEGS];

        ui.painter().line_segment([a, b], *stroke);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{self, Rect, pos2};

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
