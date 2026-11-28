use super::markings::add_new_player_value;
use crate::{
    tf2::lobby::{
        AccountAge::{Approx, Loaded, Loading, Private, Unknown},
        Player,
    },
    utils::duration_as_string,
};
use eframe::egui::Ui;
use jiff::{Timestamp, tz::TimeZone};

const NEW_ACCOUNT_HOURS: i64 = 365 * 24;

pub fn add_account_age(player: &Player, ui: &mut Ui) {
    match player.account_age {
        Loading => {
            ui.spinner();
        }
        Loaded(when) => {
            let now = Timestamp::now();
            let zone = TimeZone::system();
            add_new_player_value(
                ui,
                duration_as_string(when, now, &zone),
                now.duration_since(when).as_hours() < NEW_ACCOUNT_HOURS,
            )
            .on_hover_text(format!(
                "Account created: {}",
                zone.to_datetime(when).date()
            ));
        }
        Private => {
            ui.label("Private").on_hover_text(
                "Profile is private. Will approximate account age by looking at neighboring SteamIDs",
            );
        }
        Approx(when) => {
            let now = Timestamp::now();
            add_new_player_value(
                ui,
                format!("~{}", duration_as_string(when, now, &TimeZone::system())),
                now.duration_since(when).as_hours() < NEW_ACCOUNT_HOURS,
            )
            .on_hover_text("Approximated by looking at neighboring SteamIDs");
        }
        Unknown => {
            ui.label("Unknown")
                .on_hover_text("Could not approximate account age");
        }
    }
}
