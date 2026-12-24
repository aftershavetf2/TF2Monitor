use super::{
    add_player_dialog,
    player_name::{self, PlayerDetailsClick},
    theme,
};
use crate::{
    db::{
        connection::DbPool,
        queries::{get_account_names, get_manually_added_player_ids},
    },
    models::{AppWin, player_markings::MarkingsSnapshot, steamid::SteamID},
    tf2bd::{models::PlayerAttribute, player_lists::PlayerLists},
};
use eframe::egui::{self, Grid, ScrollArea, TextEdit, Ui};
use std::{collections::HashSet, sync::Arc};

const PAGE_SIZE: usize = 50;

const PLAYER_DATABASE_FILTERS: [PlayerAttribute; 6] = [
    PlayerAttribute::Cheater,
    PlayerAttribute::Bot,
    PlayerAttribute::Suspicious,
    PlayerAttribute::Toxic,
    PlayerAttribute::Exploiter,
    PlayerAttribute::Cool,
];

#[derive(Default)]
pub(crate) struct PlayerDatabaseCache {
    database: Option<Result<DatabasePlayers, String>>,
    database_dirty: bool,
    markings: Option<Arc<MarkingsSnapshot>>,
    players: Vec<DatabasePlayer>,
    filtered: Option<FilteredPlayers>,
}

#[derive(PartialEq, Eq)]
struct DatabasePlayers {
    accounts: Vec<(i64, String)>,
    added_ids: Vec<u64>,
}

struct FilteredPlayers {
    search: String,
    flags: HashSet<PlayerAttribute>,
    indices: Vec<usize>,
}

impl PlayerDatabaseCache {
    pub(crate) fn invalidate_database(&mut self) {
        self.database_dirty = true;
    }

    fn refresh(&mut self, db: &DbPool, markings: Arc<MarkingsSnapshot>) -> Result<(), &str> {
        if self.database_dirty || self.database.is_none() {
            self.database_dirty = false;
            let database = load_database_players(db);
            if self.database.as_ref() != Some(&database) {
                self.database = Some(database);
                self.markings = None;
            }
        }

        if let Some(Ok(database)) = &self.database
            && self
                .markings
                .as_ref()
                .is_none_or(|old| !Arc::ptr_eq(old, &markings))
        {
            self.players =
                merge_database_players(&database.accounts, &markings, &database.added_ids);
            self.markings = Some(markings);
            self.filtered = None;
        }
        match &self.database {
            Some(Err(error)) => Err(error),
            _ => Ok(()),
        }
    }

    fn refresh_filter(&mut self, search: &str, flags: &HashSet<PlayerAttribute>) {
        if self
            .filtered
            .as_ref()
            .is_some_and(|filter| filter.search == search && filter.flags == *flags)
        {
            return;
        }

        let query = search.trim().to_ascii_lowercase();
        let indices = self
            .players
            .iter()
            .enumerate()
            .filter(|(_, player)| player_matches_filters(player, &query, flags))
            .map(|(index, _)| index)
            .collect();
        self.filtered = Some(FilteredPlayers {
            search: search.to_owned(),
            flags: flags.clone(),
            indices,
        });
    }
}

pub fn show_player_database_window(app_win: &mut AppWin, ctx: &egui::Context) {
    if !app_win.player_database_window_open {
        return;
    }

    let mut window_open = app_win.player_database_window_open;

    super::theme::window(ctx, "Player Database")
        .open(&mut window_open)
        .resizable(true)
        .default_width(980.0)
        .default_height(700.0)
        .show(ctx, |ui| {
            // Fill the height allocated by the resizable window, including empty results.
            ui.set_min_height(ui.available_height());
            show_player_database_content(ui, app_win);
        });

    if !window_open {
        app_win.player_database_window_open = false;
    }
    add_player_dialog::show(app_win, ctx);
}

fn show_player_database_content(ui: &mut Ui, app_win: &mut AppWin) {
    show_player_database_filters(ui, app_win);
    let cache = &mut app_win.player_database_cache;
    if let Err(error) = cache.refresh(&app_win.db, app_win.markings.snapshot()) {
        ui.colored_label(ui.visuals().error_fg_color, error);
        if ui.button("Retry").clicked() {
            cache.invalidate_database();
        }
        return;
    }

    cache.refresh_filter(
        &app_win.player_database_search,
        &app_win.player_database_filters,
    );
    if let Some(click) = show_player_database_results(
        ui,
        cache,
        &mut app_win.player_database_page,
        &app_win.tf2bd_lists,
    ) {
        click.apply(app_win, ui.ctx());
    }
}

fn load_database_players(db: &DbPool) -> Result<DatabasePlayers, String> {
    let mut conn = db
        .get()
        .map_err(|error| format!("Database error: {error}"))?;
    let accounts = get_account_names(&mut conn)
        .map_err(|error| format!("Failed to load accounts: {error}"))?;
    let added_ids = get_manually_added_player_ids(&mut conn)
        .map_err(|error| format!("Failed to load manually added players: {error}"))?;
    Ok(DatabasePlayers {
        accounts,
        added_ids,
    })
}

struct DatabasePlayer {
    steamid: SteamID,
    name: String,
    flags: Vec<PlayerAttribute>,
}

fn merge_database_players(
    accounts: &[(i64, String)],
    markings: &MarkingsSnapshot,
    added_ids: &[u64],
) -> Vec<DatabasePlayer> {
    let mut included_ids: HashSet<_> = accounts.iter().map(|&(id, _)| id as u64).collect();
    let mut players: Vec<_> = accounts
        .iter()
        .map(|(id, name)| {
            let id = *id as u64;
            DatabasePlayer {
                steamid: SteamID::from_u64(id),
                name: name.clone(),
                flags: markings
                    .get(&id)
                    .map_or_else(Vec::new, |marking| marking.flags.clone()),
            }
        })
        .collect();

    let cached_count = players.len();
    for id in markings.keys().chain(added_ids).copied() {
        if !included_ids.insert(id) {
            continue;
        }
        let marking = markings.get(&id);
        let name = marking
            .and_then(|marking| marking.last_seen.as_ref())
            .and_then(|seen| seen.player_name.clone())
            .unwrap_or_else(|| id.to_string());
        players.push(DatabasePlayer {
            steamid: SteamID::from_u64(id),
            name,
            flags: marking.map_or_else(Vec::new, |marking| marking.flags.clone()),
        });
    }

    // Cached accounts already arrive in display order.
    if players.len() > cached_count {
        players.sort_unstable_by(|a, b| {
            a.name
                .cmp(&b.name)
                .then_with(|| a.steamid.to_u64().cmp(&b.steamid.to_u64()))
        });
    }
    players
}

fn show_player_database_filters(ui: &mut Ui, app_win: &mut AppWin) {
    egui::containers::Sides::new().shrink_left().wrap().show(
        ui,
        |ui| theme::section_heading(ui, "Filters"),
        |ui| {
            if ui.button("Add Player").clicked() {
                app_win.add_player_dialog = Some(add_player_dialog::AddPlayerDialog::default());
            }
        },
    );

    if ui
        .add(
            TextEdit::singleline(&mut app_win.player_database_search)
                .hint_text("Filter by name or SteamID64")
                .desired_width(280.0),
        )
        .changed()
    {
        app_win.player_database_page = 0;
    }

    ui.horizontal_wrapped(|ui| {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
        for player_attribute in PLAYER_DATABASE_FILTERS {
            let mut enabled = app_win.player_database_filters.contains(&player_attribute);
            if theme::flag_checkbox(ui, &mut enabled, player_attribute).changed() {
                app_win.player_database_page = 0;
                if enabled {
                    app_win.player_database_filters.insert(player_attribute);
                } else {
                    app_win.player_database_filters.remove(&player_attribute);
                }
            }
        }

        let has_filters = !app_win.player_database_filters.is_empty()
            || !app_win.player_database_search.is_empty();
        if ui
            .add_enabled(has_filters, theme::secondary_button("Clear Filters"))
            .clicked()
        {
            app_win.player_database_filters.clear();
            app_win.player_database_search.clear();
            app_win.player_database_page = 0;
        }
    });
}

fn show_player_database_results(
    ui: &mut Ui,
    cache: &PlayerDatabaseCache,
    current_page: &mut usize,
    lists: &PlayerLists,
) -> Option<PlayerDetailsClick> {
    let total_count = cache.players.len();
    let filtered = &cache.filtered.as_ref()?.indices;
    ui.add_space(ui.spacing().item_spacing.y);
    theme::section_heading(ui, "Results");

    let matching_count = filtered.len();
    if matching_count == 0 {
        *current_page = 0;
        ui.label(if total_count == 0 {
            "No players in the database."
        } else {
            "No players match your filters."
        });
        return None;
    }

    let page_count = matching_count.div_ceil(PAGE_SIZE);
    let page = (*current_page).min(page_count - 1);
    let start = page * PAGE_SIZE;
    let end = (start + PAGE_SIZE).min(matching_count);
    let first = start + 1;
    let count = if matching_count == total_count {
        format!("Showing {first}–{end} of {total_count} players")
    } else {
        format!("Showing {first}–{end} of {matching_count} matching players ({total_count} total)")
    };
    let (_, selected_page) = egui::containers::Sides::new().shrink_left().wrap().show(
        ui,
        |ui| ui.label(count),
        |ui| show_pagination(ui, page, page_count),
    );
    *current_page = selected_page;
    let players = filtered[start..end]
        .iter()
        .map(|&index| &cache.players[index]);
    show_player_grid(ui, page, players, lists)
}

fn show_player_grid<'a>(
    ui: &mut Ui,
    page: usize,
    players: impl Iterator<Item = &'a DatabasePlayer>,
    lists: &PlayerLists,
) -> Option<PlayerDetailsClick> {
    ScrollArea::both()
        .id_salt(("player_database_scroll", page))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let column_width =
                ((ui.available_width() - 2.0 * ui.spacing().item_spacing.x) / 3.0).max(180.0);
            Grid::new("player_database_grid")
                .min_col_width(column_width)
                .max_col_width(column_width)
                .with_row_color(|row, _style| {
                    Some(if row.is_multiple_of(2) {
                        super::theme::TABLE_ROW_LIGHT
                    } else {
                        super::theme::TABLE_ROW_DARK
                    })
                })
                .num_columns(3)
                .show(ui, |ui| {
                    ui.strong("Name");
                    ui.strong("SteamID64");
                    ui.strong("Flags");
                    ui.end_row();

                    let mut details_click = None;
                    for player in players {
                        if let Some(click) = show_player_row(ui, player, lists) {
                            details_click = Some(click);
                        }
                    }
                    details_click
                })
                .inner
        })
        .inner
}

fn show_player_row(
    ui: &mut Ui,
    player: &DatabasePlayer,
    lists: &PlayerLists,
) -> Option<PlayerDetailsClick> {
    let name = player_name::show(ui, player.steamid, &player.name);
    let steam_id =
        ui.add(egui::Label::new(player.steamid.to_u64().to_string()).sense(egui::Sense::click()));
    ui.horizontal_wrapped(|ui| {
        for flag in PLAYER_DATABASE_FILTERS {
            if player.flags.contains(&flag) {
                super::markings::add_flag(ui, flag);
            }
        }
        if player.flags.is_empty() && !lists.has_match(player.steamid) {
            ui.weak("—");
        }
        super::markings::add_tf2bd_badge(ui, player.steamid, lists);
    });
    ui.end_row();
    name.click
        .or_else(|| PlayerDetailsClick::from_response(player.steamid, &steam_id))
}

fn show_pagination(ui: &mut Ui, page: usize, page_count: usize) -> usize {
    if page_count == 1 {
        return page;
    }

    let next = ui
        .add_enabled(page + 1 < page_count, theme::secondary_button("Next"))
        .clicked();
    ui.label(format!("Page {} of {page_count}", page + 1));
    let previous = ui
        .add_enabled(page > 0, theme::secondary_button("Previous"))
        .clicked();
    page + usize::from(next) - usize::from(previous)
}

fn player_matches_filters(
    player: &DatabasePlayer,
    search: &str,
    flags: &HashSet<PlayerAttribute>,
) -> bool {
    if !search.is_empty()
        && !player.name.to_ascii_lowercase().contains(search)
        && !player.steamid.to_u64().to_string().contains(search)
    {
        return false;
    }
    flags.iter().all(|flag| player.flags.contains(flag))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::player_profile::{seed_account, test_app};

    #[test]
    fn flag_filters_wrap_between_checkboxes_at_narrow_widths() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut app = test_app();
        let width = 310.0;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width, 600.0),
            )),
            ..Default::default()
        };
        let output = super::super::tests::run_ui(&ctx, input, |root| {
            egui::CentralPanel::default().show(root, |ui| {
                show_player_database_filters(ui, &mut app);
            });
        });

        let rows = PLAYER_DATABASE_FILTERS.map(|flag| {
            let (_, label) = crate::tf2::lobby::player_attribute_description(flag);
            let text = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => Some(text),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("Missing flag filter {label}"));
            assert_eq!(text.galley.rows.len(), 1, "{label}");
            assert!(text.pos.x + text.galley.size().x <= width, "{label}");
            text.pos.y
        });
        assert!(rows[5] > rows[0], "Flag filters use multiple rows");
    }

    #[test]
    fn player_database_reuses_rows_and_filters_until_their_inputs_change() {
        use crate::models::player_profile::ProfileEvent;

        let mut app = test_app();
        let alice = SteamID::from_u64(76561197960265729);
        let bob = SteamID::from_u64(76561197960265730);
        seed_account(&app, alice, "Alice");

        let refresh = |app: &mut AppWin| {
            let cache = &mut app.player_database_cache;
            cache.refresh(&app.db, app.markings.snapshot()).unwrap();
            cache.refresh_filter(&app.player_database_search, &app.player_database_filters);
        };
        refresh(&mut app);
        let cached_rows = app.player_database_cache.players.as_ptr();
        let cached_matches = app
            .player_database_cache
            .filtered
            .as_ref()
            .unwrap()
            .indices
            .as_ptr();
        seed_account(&app, bob, "Bob");
        refresh(&mut app);
        assert_eq!(app.player_database_cache.players.as_ptr(), cached_rows);
        assert_eq!(
            app.player_database_cache
                .filtered
                .as_ref()
                .unwrap()
                .indices
                .as_ptr(),
            cached_matches
        );
        assert_eq!(app.player_database_cache.players.len(), 1);

        app.player_database_search = "ALICE".into();
        app.player_database_filters.insert(PlayerAttribute::Cool);
        refresh(&mut app);
        assert_eq!(app.player_database_cache.players.as_ptr(), cached_rows);
        assert!(
            app.player_database_cache
                .filtered
                .as_ref()
                .unwrap()
                .indices
                .is_empty()
        );
        app.markings
            .set_flag(alice, "Alice", PlayerAttribute::Cool, true)
            .unwrap();
        refresh(&mut app);
        assert_eq!(
            app.player_database_cache.filtered.as_ref().unwrap().indices,
            [0]
        );
        assert_eq!(app.player_database_cache.players.len(), 1);

        app.bus
            .lock()
            .unwrap()
            .profile_events
            .broadcast(ProfileEvent::Changed(bob));
        app.get_latest_lobby();
        refresh(&mut app);
        assert_eq!(app.player_database_cache.players.len(), 2);
        assert_eq!(
            app.player_database_cache.filtered.as_ref().unwrap().indices,
            [0]
        );
    }

    #[test]
    fn manually_added_ids_survive_reopening_and_merge_with_profiles_and_markings() {
        use crate::{db::connection::setup_schema, db::queries::add_player_manually};
        use diesel::{Connection, SqliteConnection};

        let path = std::env::temp_dir().join(format!(
            "tf2monitor-manually-added-{}.sqlite",
            std::process::id()
        ));
        let database_url = path.to_str().unwrap();
        let id = SteamID::parse_steamid3("[U:1:12345]").unwrap();
        {
            let mut conn = SqliteConnection::establish(database_url).unwrap();
            setup_schema(&mut conn).unwrap();
            add_player_manually(&mut conn, id).unwrap();
            let duplicate = SteamID::parse_steamid2("STEAM_0:1:6172").unwrap();
            add_player_manually(&mut conn, duplicate).unwrap();
        }

        let mut conn = SqliteConnection::establish(database_url).unwrap();
        setup_schema(&mut conn).unwrap();
        let ids = get_manually_added_player_ids(&mut conn).unwrap();
        assert_eq!(ids, [id.to_u64()]);
        drop(conn);
        std::fs::remove_file(path).unwrap();

        let app = test_app();
        let markings = app.markings.snapshot();
        let players = merge_database_players(&[], &markings, &ids);
        assert_eq!(players.len(), 1);
        assert_eq!(players[0].name, id.to_u64().to_string());

        app.markings
            .set_flag(id, "Offline Name", PlayerAttribute::Cool, true)
            .unwrap();
        let markings = app.markings.snapshot();
        let players = merge_database_players(&[], &markings, &ids);
        assert_eq!(players.len(), 1);
        assert_eq!(players[0].name, "Offline Name");
        assert_eq!(players[0].flags, [PlayerAttribute::Cool]);

        seed_account(&app, id, "Steam Name");
        let accounts = get_account_names(&mut app.db.get().unwrap()).unwrap();
        let players = merge_database_players(&accounts, &markings, &ids);
        assert_eq!(players.len(), 1);
        assert_eq!(players[0].name, "Steam Name");
        assert_eq!(players[0].flags, [PlayerAttribute::Cool]);
    }

    #[test]
    fn database_window_keeps_the_height_set_by_the_user() {
        let mut app = test_app();
        app.player_database_window_open = true;
        seed_account(&app, SteamID::from_u64(76561197960265729), "Player");

        let ctx = egui::Context::default();
        theme::install(&ctx);
        let render = |app: &mut AppWin, events| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1400.0, 1000.0),
                )),
                events,
                ..Default::default()
            };
            super::super::tests::run_ui(&ctx, input, |_| {
                show_player_database_window(app, &ctx);
            });
            let layer = ctx.top_layer_id().expect("Player Database window is open");
            ctx.memory(|memory| memory.area_rect(layer.id))
                .expect("Player Database window has bounds")
        };

        render(&mut app, vec![]);
        let initial = render(&mut app, vec![]);
        app.player_database_search = "no matching players".into();
        let empty = render(&mut app, vec![]);
        assert!((empty.height() - initial.height()).abs() < 1.0);

        let bottom = empty.center_bottom();
        let destination = bottom - egui::vec2(0.0, 160.0);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        render(&mut app, vec![egui::Event::PointerMoved(bottom)]);
        render(&mut app, vec![button(bottom, true)]);
        render(&mut app, vec![egui::Event::PointerMoved(destination)]);
        render(&mut app, vec![button(destination, false)]);
        let resized = render(&mut app, vec![]);
        assert!(resized.height() < empty.height() - 100.0);

        app.player_database_search.clear();
        let with_results = render(&mut app, vec![]);
        assert!((with_results.height() - resized.height()).abs() < 1.0);
    }

    #[test]
    fn flag_filter_requires_every_selected_flag() {
        use PlayerAttribute::{Cheater, Cool, Suspicious};

        let mut flags = HashSet::new();
        let mut player = DatabasePlayer {
            steamid: SteamID::from_u64(76561197960265729),
            name: "Player".into(),
            flags: vec![],
        };
        assert!(player_matches_filters(&player, "", &flags));

        flags.extend([Cheater, Suspicious]);
        assert!(!player_matches_filters(&player, "", &flags));
        player.flags = vec![Cheater];
        assert!(!player_matches_filters(&player, "", &flags));
        player.flags = vec![Suspicious];
        assert!(!player_matches_filters(&player, "", &flags));
        player.flags = vec![Cheater, Suspicious];
        assert!(player_matches_filters(&player, "", &flags));
        player.flags = vec![Cheater, Suspicious, Cool];
        assert!(player_matches_filters(&player, "", &flags));
    }
}
