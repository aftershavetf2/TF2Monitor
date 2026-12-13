use crate::{
    db::{
        connection::DbPool,
        queries::{get_community_banned_count, get_total_accounts_count, get_vac_banned_count},
    },
    models::{AppWin, player_markings::MarkingsSnapshot},
    tf2bd::models::PlayerAttribute,
};
use diesel::Connection;
use eframe::egui::{self, Ui};
use std::sync::Arc;

const FLAG_LABELS: [(&str, PlayerAttribute); 6] = [
    ("Cheaters", PlayerAttribute::Cheater),
    ("Bots", PlayerAttribute::Bot),
    ("Suspicious", PlayerAttribute::Suspicious),
    ("Toxic", PlayerAttribute::Toxic),
    ("Exploiter", PlayerAttribute::Exploiter),
    ("Cool", PlayerAttribute::Cool),
];

#[derive(Default)]
pub(crate) struct DatabaseStatisticsCache {
    database: Option<Result<DatabaseStatistics, String>>,
    markings: Option<Arc<MarkingsSnapshot>>,
    flag_counts: [usize; FLAG_LABELS.len()],
}

struct DatabaseStatistics {
    accounts: i64,
    vac_banned: i64,
    community_banned: i64,
}

impl DatabaseStatisticsCache {
    pub(crate) fn invalidate_database(&mut self) {
        self.database = None;
    }

    fn refresh(&mut self, db: &DbPool, markings: Arc<MarkingsSnapshot>) {
        self.database.get_or_insert_with(|| load_statistics(db));
        if self
            .markings
            .as_ref()
            .is_none_or(|old| !Arc::ptr_eq(old, &markings))
        {
            self.flag_counts = FLAG_LABELS.map(|(_, flag)| {
                markings
                    .values()
                    .filter(|marking| marking.flags.contains(&flag))
                    .count()
            });
            self.markings = Some(markings);
        }
    }
}

fn load_statistics(db: &DbPool) -> Result<DatabaseStatistics, String> {
    let mut conn = db.get().map_err(|error| error.to_string())?;
    conn.transaction::<_, diesel::result::Error, _>(|conn| {
        Ok(DatabaseStatistics {
            accounts: get_total_accounts_count(conn)?,
            vac_banned: get_vac_banned_count(conn)?,
            community_banned: get_community_banned_count(conn)?,
        })
    })
    .map_err(|error| error.to_string())
}

pub fn show_db_statistics_window(app_win: &mut AppWin, ctx: &egui::Context) {
    if !app_win.db_statistics_window_open {
        return;
    }

    let cache = &mut app_win.db_statistics_cache;
    super::theme::window(ctx, "Database Statistics")
        .open(&mut app_win.db_statistics_window_open)
        .resizable(true)
        .default_width(400.0)
        .default_height(500.0)
        .show(ctx, |ui| {
            cache.refresh(&app_win.db, app_win.markings.snapshot());
            match &cache.database {
                Some(Ok(statistics)) => show_statistics_content(ui, statistics, &cache.flag_counts),
                Some(Err(error)) => {
                    ui.colored_label(
                        ui.visuals().error_fg_color,
                        format!("Could not load database statistics. {error}"),
                    );
                    if ui.button("Retry").clicked() {
                        cache.invalidate_database();
                    }
                }
                None => {}
            }
        });
}

fn show_statistics_content(
    ui: &mut Ui,
    statistics: &DatabaseStatistics,
    flag_counts: &[usize; FLAG_LABELS.len()],
) {
    show_stat(ui, "Cached Players", statistics.accounts);

    ui.separator();
    ui.add_space(5.0);
    super::theme::section_heading(ui, "Player Flags");
    ui.add_space(5.0);

    for ((label, _), count) in FLAG_LABELS.iter().zip(flag_counts) {
        show_stat(ui, label, count);
    }

    ui.separator();
    ui.add_space(5.0);
    super::theme::section_heading(ui, "Steam Bans");
    ui.add_space(5.0);

    show_stat(ui, "VAC Banned", statistics.vac_banned);
    show_stat(ui, "Community Banned", statistics.community_banned);
}

fn show_stat(ui: &mut Ui, label: &str, value: impl ToString) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(value.to_string());
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{
        player_profile::{ProfileEvent, seed_account, test_app},
        steamid::SteamID,
    };

    #[test]
    fn statistics_refresh_database_and_markings_independently() {
        let mut app = test_app();
        let id = SteamID::from_u64(76561197960265729);
        let refresh = |app: &mut AppWin| {
            app.db_statistics_cache
                .refresh(&app.db, app.markings.snapshot());
            app.db_statistics_cache
                .database
                .as_ref()
                .unwrap()
                .as_ref()
                .unwrap()
                .accounts
        };

        assert_eq!(refresh(&mut app), 0);
        seed_account(&app, id, "Player");
        app.markings
            .set_flag(id, "Player", PlayerAttribute::Cheater, true)
            .unwrap();
        assert_eq!(refresh(&mut app), 0);
        assert_eq!(app.db_statistics_cache.flag_counts, [1, 0, 0, 0, 0, 0]);

        app.bus
            .lock()
            .unwrap()
            .profile_events
            .broadcast(ProfileEvent::Changed(id));
        app.get_latest_lobby();
        assert_eq!(refresh(&mut app), 1);
        assert_eq!(app.db_statistics_cache.flag_counts, [1, 0, 0, 0, 0, 0]);
    }
}
