use super::{
    account_age::add_account_age,
    colors::{TEAM_BLU_COLOR, TEAM_RED_COLOR},
    markings::add_reputation,
    player_class_symbol::{add_player_class_symbol, inferred_class},
    player_tooltip::add_player_tooltip,
    playtime::add_playtime,
    scoreboard_health_badge::{self, HealthBadge},
    ui_utils::show_empty_value,
};
use crate::{
    models::{AppWin, app_settings::AppSettings, steamid::SteamID},
    tf2::{
        lobby::{Player, Team},
        weapon_classes::PlayerClass,
    },
};
use eframe::egui::{
    self, Align, Color32, CursorIcon, Grid, Layout, Sense, TextFormat, Ui, text::LayoutJob,
};

const COLUMN_SPACING: f32 = 7.0;
const TEAM_SIDE_MARGIN_PX: f32 = 8.0;
const ROW_SIDE_PADDING_PX: f32 = 2.0;
const PLAYER_COLUMN_MAX_FRACTION: f32 = 0.25;
const INFO_COLUMN_RESERVED_WIDTH: f32 = 40.0;
const KILLS_COLUMN_MIN_WIDTH: f32 = 50.0;
const DEATHS_COLUMN_MIN_WIDTH: f32 = 50.0;
const HOURS_COLUMN_MIN_WIDTH: f32 = 60.0;

/// Draws a team scoreboard and returns the grid bounds.
pub fn scoreboard_team(
    app_win: &mut AppWin,
    ui: &mut Ui,
    title: &str,
    players: &[&Player],
) -> egui::Response {
    let margin = TEAM_SIDE_MARGIN_PX / ui.ctx().pixels_per_point();
    let bounds = ui
        .available_rect_before_wrap()
        .shrink2(egui::vec2(margin, 0.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(bounds), |ui| {
        show_team_scoreboard(app_win, ui, title, players)
    })
    .inner
}

fn show_team_scoreboard(
    app_win: &mut AppWin,
    ui: &mut Ui,
    title: &str,
    players: &[&Player],
) -> egui::Response {
    ui.heading(format!("{} - {} players", title, players.len()));
    show_team_totals(ui, players, app_win.app_settings.show_crits);

    // Base columns: team, player, kills, deaths, age, hours, info.
    let num_columns = 7
        + usize::from(app_win.app_settings.show_ping)
        + usize::from(app_win.app_settings.show_health);
    let margin = ROW_SIDE_PADDING_PX / ui.ctx().pixels_per_point();
    let outer_bounds = ui.available_rect_before_wrap();
    let bounds = outer_bounds.shrink2(egui::vec2(margin, 0.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(bounds), |ui| {
        ui.set_clip_rect(ui.clip_rect().intersect(outer_bounds));
        let team_right = ui.max_rect().right();
        Grid::new(title)
            .striped(false)
            .spacing(egui::vec2(COLUMN_SPACING, ui.spacing().item_spacing.y))
            .min_col_width(0.0)
            .num_columns(num_columns)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = COLUMN_SPACING;
                let column_widths =
                    show_scoreboard_header(ui, &app_win.app_settings, team_right, outer_bounds);
                for (index, player) in players.iter().enumerate() {
                    show_player_row(app_win, ui, player, index + 1, column_widths, outer_bounds);
                }
                show_empty_rows(ui, players.len(), num_columns, outer_bounds);
            })
            .response
    })
    .inner
}

fn show_team_totals(ui: &mut Ui, players: &[&Player], show_crits: bool) {
    ui.horizontal(|ui| {
        let total_kills = players.iter().map(|p| p.kills).sum::<u32>();
        let total_crit_kills = players.iter().map(|p| p.crit_kills).sum::<u32>();
        let total_deaths = players.iter().map(|p| p.deaths).sum::<u32>();
        let total_crits_deaths = players.iter().map(|p| p.crit_deaths).sum::<u32>();

        ui.label(format!("Kills: {}", total_kills));
        if show_crits {
            ui.colored_label(
                super::theme::muted_text(),
                format!("({})", total_crit_kills),
            );
        }

        ui.label(format!("Deaths: {}", total_deaths));
        if show_crits {
            ui.colored_label(
                super::theme::muted_text(),
                format!("({})", total_crits_deaths),
            );
        }
    });
}

#[derive(Clone, Copy)]
struct WrappingColumnWidths {
    player: f32,
    info: f32,
}

/// Draw the headers after measuring the row and determine the space for wrapping cells.
fn show_scoreboard_header(
    ui: &mut Ui,
    settings: &AppSettings,
    team_right: f32,
    outer_bounds: egui::Rect,
) -> WrappingColumnWidths {
    let header_top = ui.cursor().top();
    let header_background = ui.painter().add(egui::Shape::Noop);
    let mut headings = Vec::new();
    ui.with_layout(Layout::top_down(Align::RIGHT), |ui| {
        header_label(ui, &mut headings, "");
    });
    let player_left = ui.cursor().left();
    let player_heading = ui.with_layout(Layout::top_down(Align::LEFT), |ui| {
        header_label(ui, &mut headings, "Player");
    });
    let measured_player_width = ui.cursor().left() - player_left - COLUMN_SPACING;
    ui.with_layout(Layout::top_down(Align::RIGHT), |ui| {
        ui.set_min_width(KILLS_COLUMN_MIN_WIDTH);
        header_label(ui, &mut headings, "Kills");
    });
    ui.with_layout(Layout::top_down(Align::RIGHT), |ui| {
        ui.set_min_width(DEATHS_COLUMN_MIN_WIDTH);
        header_label(ui, &mut headings, "Deaths");
    });
    ui.with_layout(Layout::top_down(Align::RIGHT), |ui| {
        // Age must measure its full text width, including on Grid's
        // first measuring frame when the offered width can be zero.
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
        header_label(ui, &mut headings, "Age").on_hover_text("Account age");
    });
    ui.with_layout(Layout::top_down(Align::RIGHT), |ui| {
        ui.set_min_width(HOURS_COLUMN_MIN_WIDTH);
        header_label(ui, &mut headings, "Hours").on_hover_text("TF2 hours played");
    });
    if settings.show_ping {
        ui.with_layout(Layout::top_down(Align::RIGHT), |ui| {
            header_label(ui, &mut headings, "Ping").on_hover_text("Ping in milliseconds");
        });
    }
    if settings.show_health {
        ui.with_layout(Layout::top_down(Align::RIGHT), |ui| {
            header_label(ui, &mut headings, "Health").on_hover_text("Current health");
        });
    }
    // Measure from inside the final cell so its left margin does not inflate the width.
    let remaining_width = team_right - ui.available_rect_before_wrap().left();
    let info_width = remaining_width.max(0.0);
    // Grid advances by the measured column widths from the previous pass.
    // Add back the Player width to budget for it without squeezing the Info column.
    let player_width = (remaining_width + measured_player_width - INFO_COLUMN_RESERVED_WIDTH)
        .min(outer_bounds.width() * PLAYER_COLUMN_MAX_FRACTION)
        .max(player_heading.response.rect.width());
    wrapped_cell(ui, info_width, |ui| {
        header_label(ui, &mut headings, "Info")
            .on_hover_text("Last weapon used, bans, flags, and TF2BD list matches");
    });

    end_padded_row(ui, header_background, header_top, 0, outer_bounds, false);
    let header_center_y = (header_top + ui.cursor().top()) / 2.0;
    for heading in headings {
        ui.painter().set(
            heading.shape,
            egui::Shape::galley(
                egui::pos2(
                    heading.rect.left(),
                    header_center_y - heading.text.size().y / 2.0,
                ),
                heading.text,
                ui.visuals().text_color(),
            ),
        );
    }
    WrappingColumnWidths {
        player: player_width,
        info: info_width,
    }
}

fn show_player_row(
    app_win: &mut AppWin,
    ui: &mut Ui,
    player: &Player,
    row_index: usize,
    column_widths: WrappingColumnWidths,
    outer_bounds: egui::Rect,
) {
    let row_top = ui.cursor().top();
    let background = ui.painter().add(egui::Shape::Noop);
    let class = inferred_class(player);
    add_team_symbol(app_win, ui, app_win.self_steamid, player, class);
    add_player_name(
        app_win,
        ui,
        player,
        column_widths.player,
        HealthBadge::for_player(player, class),
    );

    show_kills(ui, player, app_win.app_settings.show_crits);
    show_deaths(ui, player, app_win.app_settings.show_crits);

    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
        add_account_age(player, ui);
    });

    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.set_min_width(HOURS_COLUMN_MIN_WIDTH);
        add_playtime(ui, player);
    });

    if app_win.app_settings.show_ping {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(format!("{}", player.ping_ms))
                .on_hover_text_at_pointer("ms");
        });
    }

    if app_win.app_settings.show_health {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if player.alive == Some(true)
                && let Some(health) = player.health
            {
                ui.label(format!("{}", health))
                    .on_hover_text_at_pointer("Current health");
            } else {
                show_empty_value(ui);
            }
        });
    }

    show_player_info(app_win, ui, player, column_widths.info);

    end_padded_row(
        ui,
        background,
        row_top,
        row_index,
        outer_bounds,
        player.steamid == app_win.self_steamid,
    );
}

fn show_kills(ui: &mut Ui, player: &Player, show_crits: bool) {
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.set_min_width(KILLS_COLUMN_MIN_WIDTH);
        let mut job = LayoutJob {
            break_on_newline: false,
            ..Default::default()
        };

        job.append(
            format!("{:3}", player.kills).as_str(),
            0.0,
            TextFormat {
                color: ui.style().visuals.text_color(),
                ..Default::default()
            },
        );

        if show_crits {
            job.append(
                format!("({})", player.crit_kills).as_str(),
                6.0,
                TextFormat {
                    color: super::theme::muted_text(),
                    ..Default::default()
                },
            );
        }
        ui.label(job).on_hover_text("Number of kills (crit kills)");
    });
}

fn show_deaths(ui: &mut Ui, player: &Player, show_crits: bool) {
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.set_min_width(DEATHS_COLUMN_MIN_WIDTH);
        let mut job = LayoutJob::default();

        job.append(
            format!("{}", player.deaths).as_str(),
            0.0,
            TextFormat {
                color: ui.style().visuals.text_color(),
                ..Default::default()
            },
        );

        if show_crits {
            job.append(
                format!(" ({})", player.crit_deaths).as_str(),
                0.0,
                TextFormat {
                    color: super::theme::muted_text(),
                    ..Default::default()
                },
            );
        }
        ui.label(job)
            .on_hover_text("Number of deaths (crit deaths)");
    });
}

fn show_player_info(app_win: &AppWin, ui: &mut Ui, player: &Player, info_width: f32) {
    wrapped_cell(ui, info_width, |ui| {
        ui.horizontal_wrapped(|ui| {
            if app_win.app_settings.show_weapons {
                if let Some(last_weapon) = player.kills_with.last() {
                    ui.add(egui::Label::new(last_weapon.weapon.replace('_', " ")).wrap())
                        .on_hover_text_at_pointer("Last weapon used");
                } else {
                    show_empty_value(ui);
                }
            }
            add_reputation(ui, player, &app_win.tf2bd_lists);
        });
    });
}

fn show_empty_rows(ui: &mut Ui, player_count: usize, num_columns: usize, outer_bounds: egui::Rect) {
    for row_index in (player_count + 1)..=12 {
        let top = ui.cursor().top();
        let background = ui.painter().add(egui::Shape::Noop);
        for _ in 0..num_columns {
            ui.label("");
        }
        end_padded_row(ui, background, top, row_index, outer_bounds, false);
    }
}

struct HeaderLabel {
    shape: egui::layers::ShapeIdx,
    rect: egui::Rect,
    text: std::sync::Arc<egui::Galley>,
}

/// Measure each heading now, then paint it once the entire row's height is known.
fn header_label(ui: &mut Ui, headings: &mut Vec<HeaderLabel>, label: &str) -> egui::Response {
    let wrap_width = if ui.style().wrap_mode == Some(egui::TextWrapMode::Wrap) {
        ui.available_width()
    } else {
        f32::INFINITY
    };
    let text = ui.painter().layout(
        label.to_owned(),
        egui::TextStyle::Body.resolve(ui.style()),
        ui.visuals().text_color(),
        wrap_width,
    );
    let size = egui::vec2(
        text.size().x,
        text.size().y.max(ui.spacing().interact_size.y),
    );
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    headings.push(HeaderLabel {
        shape: ui.painter().add(egui::Shape::Noop),
        rect,
        text,
    });
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, ui.is_enabled(), label));
    response
}

/// Row backgrounds span the entire team width; content stays padded on both sides.
fn end_padded_row(
    ui: &mut Ui,
    background: egui::layers::ShapeIdx,
    top: f32,
    row: usize,
    outer: egui::Rect,
    is_self: bool,
) {
    ui.end_row();
    let rect = egui::Rect::from_min_max(
        egui::pos2(outer.left(), top),
        egui::pos2(outer.right(), ui.cursor().top()),
    );
    let color = if is_self {
        super::theme::TABLE_ROW_SELF
    } else if row.is_multiple_of(2) {
        super::theme::TABLE_ROW_LIGHT
    } else {
        super::theme::TABLE_ROW_DARK
    };
    ui.painter()
        .set(background, egui::Shape::rect_filled(rect, 2.0, color));
}

fn wrapped_cell(ui: &mut Ui, width: f32, contents: impl FnOnce(&mut Ui)) {
    ui.with_layout(Layout::top_down(Align::LEFT), |ui| {
        ui.set_width(width);
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
        contents(ui);
    });
}

fn add_player_name(
    app_win: &mut AppWin,
    ui: &mut Ui,
    player: &Player,
    max_width: f32,
    health_badge: Option<HealthBadge>,
) {
    // Player icon and name
    ui.horizontal(|ui| {
        ui.push_id(player.steamid.to_u64(), |ui| {
            ui.scope(|ui| {
                // Mark selected player and friends of selected player
                if let Some(steamid) = app_win.selected_player
                    && (steamid == player.steamid
                        || app_win
                            .lobby
                            .friendships
                            .are_friends(player.steamid, steamid))
                {
                    let marked_color = Some(Color32::YELLOW);
                    ui.visuals_mut().override_text_color = marked_color;
                    ui.style_mut().visuals.override_text_color = marked_color;
                }

                let column_right = ui.cursor().left() + max_width;
                show_player_avatar(app_win, ui, player);

                if player.alive == Some(false) {
                    ui.colored_label(Color32::WHITE, egui::RichText::new("🕱").size(18.0))
                        .on_hover_text("Dead");
                }

                let name_width = (column_right - ui.cursor().left()).max(1.0);
                let name = layout_player_name(ui, player, name_width);
                let response = match health_badge {
                    Some(badge) => scoreboard_health_badge::show(ui, name, name_width, badge),
                    None => ui.add(egui::Label::new(name)),
                };
                let response = response
                    .on_hover_cursor(CursorIcon::Default)
                    .on_hover_ui_at_pointer(|ui| {
                        add_player_tooltip(ui, player, &app_win.tf2bd_lists)
                    });

                handle_player_click(app_win, player.steamid, &response);
            });
        });
    });
}

fn layout_player_name(ui: &Ui, player: &Player, max_width: f32) -> std::sync::Arc<egui::Galley> {
    let job = LayoutJob::simple(
        player.name.clone(),
        egui::TextStyle::Body.resolve(ui.style()),
        player_name_color(player),
        max_width,
    );
    // Pass a galley so Label uses the column's width even during Grid's sizing pass.
    ui.painter().layout_job(job)
}

fn show_player_avatar(app_win: &mut AppWin, ui: &mut Ui, player: &Player) {
    let Some(steam_info) = &player.steam_info else {
        return;
    };
    let response = super::theme::image(ui, egui::Image::new(&steam_info.avatar_thumb))
        .on_hover_cursor(CursorIcon::Help)
        .on_hover_ui_at_pointer(|ui| add_player_tooltip(ui, player, &app_win.tf2bd_lists));
    handle_player_click(app_win, player.steamid, &response);
}

fn player_name_color(player: &Player) -> Color32 {
    match player.team {
        Team::Blue => TEAM_BLU_COLOR,
        Team::Red => TEAM_RED_COLOR,
        _ if player.alive == Some(true) => Color32::WHITE,
        _ => super::theme::muted_text(),
    }
}

fn handle_player_click(app_win: &mut AppWin, steamid: SteamID, response: &egui::Response) {
    if response.clicked() {
        app_win.set_selected_player(steamid);
    }
    if response.double_clicked() {
        app_win.open_player_details_window(steamid);
    }
}

fn add_team_symbol(
    app_win: &mut AppWin,
    ui: &mut Ui,
    self_steamid: SteamID,
    player: &Player,
    class: Option<PlayerClass>,
) {
    ui.with_layout(Layout::top_down(Align::LEFT), |ui| {
        ui.horizontal(|ui| {
            let icon_bounds = add_player_class_symbol(ui, class);
            if app_win.app_settings.show_friendship_indicators {
                app_win
                    .friendship_positions
                    .insert(player.steamid, icon_bounds.center());
            }

            if app_win
                .lobby
                .friendships
                .are_friends(self_steamid, player.steamid)
            {
                ui.colored_label(Color32::RED, "❤")
                    .on_hover_text(format!("{} is in your friendlist", player.name));
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{appbus::AppBus, models::app_settings::AppSettings};
    use diesel::{
        SqliteConnection,
        r2d2::{ConnectionManager, Pool},
    };
    use std::sync::{Arc, Mutex};

    const LONG_PLAYER_NAME: &str = "WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW";

    #[test]
    fn team_grids_fill_their_columns_with_each_optional_column_combination() {
        let settings = AppSettings::default();
        let bus = Arc::new(Mutex::new(AppBus::new(settings.self_steamid64)));
        let pool = Pool::builder()
            .max_size(1)
            .build(ConnectionManager::<SqliteConnection>::new(":memory:"))
            .unwrap();
        let mut app = AppWin::new(&settings, &bus, Arc::new(pool));
        let team = scoreboard_test_players();
        for scale in [1.0, 1.25, 1.5] {
            let ctx = egui::Context::default();
            super::super::theme::install(&ctx);
            for flags in 0..8 {
                app.app_settings.show_ping = flags & 1 != 0;
                app.app_settings.show_health = flags & 2 != 0;
                app.app_settings.show_weapons = flags & 4 != 0;
                for count in [0, 1, 12] {
                    let players: Vec<_> = team.iter().take(count).collect();
                    let mut bounds = [(egui::Rect::NOTHING, egui::Rect::NOTHING); 2];
                    // Grid measures its contents across frames; also exercise resizing in place.
                    for width in [1000.0, 1280.0, 1800.0, 2200.0, 1000.0] {
                        for frame in 0..4 {
                            let output = render_scoreboard_frame(
                                &mut app,
                                &ctx,
                                &players,
                                width,
                                scale,
                                &mut bounds,
                            );
                            assert_account_age_does_not_wrap(&output);
                            if frame == 3 {
                                assert_centered_headings(&output);
                                assert_full_width_stripes(&output, &bounds, ctx.pixels_per_point());
                                assert_death_indicators(&output, count.min(1) * 2);
                                let badges = output.shapes.iter().filter(|shape| {
                                    matches!(&shape.shape, egui::Shape::Text(text)
                                        if text.galley.text() == "245"
                                            && text.galley.job.sections[0].format.font_id.size
                                                == egui::TextStyle::Small.resolve(&ctx.global_style()).size)
                                });
                                assert_eq!(badges.count(), if count > 1 { 2 } else { 0 });
                                if count > 0 && width == 1000.0 {
                                    assert_player_names_wrap_when_needed(&output);
                                }
                                if count > 0 && app.app_settings.show_weapons && width == 1000.0 {
                                    assert_weapon_wraps_and_badges_stay_intact(&output);
                                }
                            }
                        }
                        for (grid, expected) in bounds {
                            assert!(
                                (grid.right() - expected.right()).abs() <= 1.0
                                    && (grid.left() - expected.left()).abs() <= 1.0,
                                "flags={flags}, count={count}, width={width}, scale={scale}: grid={grid:?}, expected={expected:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    fn scoreboard_test_players() -> Vec<Player> {
        let now = jiff::Timestamp::now();
        let recent_account = now - jiff::SignedDuration::from_hours(30 * 24);
        let older_account = now - jiff::SignedDuration::from_hours(3650 * 24);
        let mut players: Vec<_> = (0..12)
            .map(|index| Player {
                name: if index == 0 {
                    LONG_PLAYER_NAME.to_owned()
                } else {
                    format!("Player {index}")
                },
                steamid: SteamID::from_u64(index + 1),
                team: Team::Blue,
                alive: match index {
                    0 => Some(false),
                    1 => Some(true),
                    _ => None,
                },
                account_age: match index % 4 {
                    0 => crate::tf2::lobby::AccountAge::Unknown,
                    1 => crate::tf2::lobby::AccountAge::Private,
                    2 => crate::tf2::lobby::AccountAge::Loaded(if index < 4 {
                        recent_account
                    } else {
                        older_account
                    }),
                    _ => crate::tf2::lobby::AccountAge::Approx(if index < 4 {
                        recent_account
                    } else {
                        older_account
                    }),
                },
                tf2_play_minutes: match index % 3 {
                    0 => crate::tf2::lobby::Tf2PlayMinutes::Unknown,
                    1 => crate::tf2::lobby::Tf2PlayMinutes::PlayMinutes(60 * 100),
                    _ => crate::tf2::lobby::Tf2PlayMinutes::PlayMinutes(60 * 500),
                },
                player_info: Some(crate::tf2bd::models::PlayerInfo {
                    attributes: vec![
                        crate::tf2bd::models::PlayerAttribute::Cool,
                        crate::tf2bd::models::PlayerAttribute::Cheater,
                        crate::tf2bd::models::PlayerAttribute::Bot,
                        crate::tf2bd::models::PlayerAttribute::Suspicious,
                        crate::tf2bd::models::PlayerAttribute::Toxic,
                        crate::tf2bd::models::PlayerAttribute::Exploiter,
                    ],
                    ..Default::default()
                }),
                kills_with: vec![crate::tf2::lobby::PlayerKill {
                    weapon: "a_very_long_weapon_name_that_must_wrap_inside_the_team_column".into(),
                    crit: false,
                }],
                ..Default::default()
            })
            .collect();
        players[1].health = Some(245);
        players[1].kills_with.insert(
            0,
            crate::tf2::lobby::PlayerKill {
                weapon: "rocketlauncher".into(),
                crit: false,
            },
        );
        players
    }

    fn render_scoreboard_frame(
        app: &mut AppWin,
        ctx: &egui::Context,
        players: &[&Player],
        width: f32,
        scale: f32,
        bounds: &mut [(egui::Rect, egui::Rect); 2],
    ) -> egui::FullOutput {
        let mut input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width, 900.0),
            )),
            ..Default::default()
        };
        input
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(scale);
        super::super::tests::run_ui(ctx, input, |root_ui| {
            let ctx = &root_ui.ctx().clone();
            egui::CentralPanel::default().show(root_ui, |ui| {
                ui.columns(2, |columns| {
                    for (index, ui) in columns.iter_mut().enumerate() {
                        let expected = ui
                            .max_rect()
                            .shrink2(egui::vec2(10.0 / ctx.pixels_per_point(), 0.0));
                        let response = scoreboard_team(
                            app,
                            ui,
                            if index == 0 { "Blu" } else { "Red" },
                            players,
                        );
                        bounds[index] = (response.rect, expected);
                    }
                });
            });
        })
    }

    fn assert_centered_headings(output: &egui::FullOutput) {
        let header_center = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Rect(rect) if rect.fill == super::super::theme::TABLE_ROW_LIGHT => {
                    Some(rect.rect.center().y)
                }
                _ => None,
            })
            .unwrap();
        for shape in &output.shapes {
            if let egui::Shape::Text(text) = &shape.shape
                && [
                    "Player", "Kills", "Deaths", "Age", "Hours", "Ping", "Health", "Info",
                ]
                .contains(&text.galley.text())
            {
                assert!(
                    (text.pos.y + text.galley.size().y / 2.0 - header_center).abs() < 0.01,
                    "Heading must be vertically centered: {}",
                    text.galley.text()
                );
            }
        }
    }

    fn assert_full_width_stripes(
        output: &egui::FullOutput,
        bounds: &[(egui::Rect, egui::Rect); 2],
        pixels: f32,
    ) {
        let mut stripe_count = 0;
        for shape in &output.shapes {
            if let egui::Shape::Rect(stripe) = &shape.shape
                && [
                    super::super::theme::TABLE_ROW_LIGHT,
                    super::super::theme::TABLE_ROW_DARK,
                ]
                .contains(&stripe.fill)
            {
                let (grid, content) = bounds
                    .iter()
                    .min_by(|a, b| {
                        (a.1.center().x - stripe.rect.center().x)
                            .abs()
                            .total_cmp(&(b.1.center().x - stripe.rect.center().x).abs())
                    })
                    .unwrap();
                assert!(
                    ((content.left() - stripe.rect.left()) * pixels - 2.0).abs() <= 0.5
                        && ((stripe.rect.right() - content.right()) * pixels - 2.0).abs() <= 0.5,
                    "grid={grid:?}, content={content:?}, stripe={:?}, scale={pixels}",
                    stripe.rect
                );
                stripe_count += 1;
            }
        }
        assert!(stripe_count >= 2);
    }

    fn assert_account_age_does_not_wrap(output: &egui::FullOutput) {
        for shape in &output.shapes {
            if let egui::Shape::Text(text) = &shape.shape
                && ["Age", "Unknown", "Private"].contains(&text.galley.text())
            {
                assert_eq!(
                    text.galley.rows.len(),
                    1,
                    "Age must never wrap: {}",
                    text.galley.text()
                );
            }
        }
    }

    fn assert_death_indicators(output: &egui::FullOutput, expected_count: usize) {
        let mut skulls = 0;
        for shape in &output.shapes {
            let egui::Shape::Text(skull) = &shape.shape else {
                continue;
            };
            if skull.galley.text() != "🕱" {
                continue;
            }

            let skull_rect = egui::Rect::from_min_size(skull.pos, skull.galley.size());
            assert!(output.shapes.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::Rect(row)
                    if row.fill == super::super::theme::TABLE_ROW_DARK
                        && row.rect.contains_rect(skull_rect))
            }));
            assert!(output.shapes.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::Text(name)
                    if name.galley.text() == LONG_PLAYER_NAME
                        && skull.galley.job.sections[0].format.font_id.size
                            > name.galley.job.sections[0].format.font_id.size
                        && skull.pos.x + skull.galley.size().x <= name.pos.x
                        && name.pos.x - skull.pos.x <= skull.galley.size().x + COLUMN_SPACING + 1.0)
            }));
            skulls += 1;
        }
        assert_eq!(skulls, expected_count);
    }

    fn assert_player_names_wrap_when_needed(output: &egui::FullOutput) {
        let mut long_names = 0;
        for shape in &output.shapes {
            if let egui::Shape::Text(text) = &shape.shape {
                match text.galley.text() {
                    LONG_PLAYER_NAME => {
                        assert!(text.galley.rows.len() > 1);
                        assert!(!text.galley.elided);
                        let name_rect = egui::Rect::from_min_size(text.pos, text.galley.size());
                        assert!(output.shapes.iter().any(|shape| {
                            matches!(&shape.shape, egui::Shape::Rect(row)
                                if row.fill == super::super::theme::TABLE_ROW_DARK
                                    && row.rect.contains_rect(name_rect))
                        }));
                        long_names += 1;
                    }
                    "Player 1" => assert_eq!(text.galley.rows.len(), 1),
                    _ => {}
                }
            }
        }
        assert_eq!(long_names, 2);
    }

    fn assert_weapon_wraps_and_badges_stay_intact(output: &egui::FullOutput) {
        let weapons: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text().starts_with("a very long weapon") => {
                    Some(text)
                }
                _ => None,
            })
            .collect();
        assert!(!weapons.is_empty());
        for weapon in weapons {
            assert!(weapon.galley.rows.len() > 1);
        }
        // Compact badges may fit on one line, but each stays intact.
        let badges: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text)
                    if ["C", "B", "S", "T", "E"].contains(&text.galley.text()) =>
                {
                    Some(text)
                }
                _ => None,
            })
            .collect();
        assert!(!badges.is_empty());
        assert!(badges.iter().all(|badge| badge.galley.rows.len() == 1));
    }
}
