use super::player_name::{self, PlayerDetailsClick};
use crate::{models::steamid::SteamID, tf2::lobby::friendships::KnownFriend};
use eframe::egui::Ui;
use jiff::{Timestamp, tz::TimeZone};
use std::{borrow::Cow, cell::Cell, collections::HashMap};

pub(super) fn show(
    ui: &mut Ui,
    open: &Cell<bool>,
    friends: &HashMap<SteamID, KnownFriend>,
) -> Option<PlayerDetailsClick> {
    if friends.is_empty() {
        ui.label("0 friends");
        return None;
    }

    super::disclosure::show(
        ui,
        "friend_list",
        format!("Friends ({})", friends.len()),
        open,
        |ui| show_friends(ui, friends),
    )
    .flatten()
}

fn show_friends(
    ui: &mut Ui,
    friends: &HashMap<SteamID, KnownFriend>,
) -> Option<PlayerDetailsClick> {
    let mut rows: Vec<_> = friends.iter().collect();
    rows.sort_by(|(a_id, a), (b_id, b)| {
        a.name
            .is_none()
            .cmp(&b.name.is_none())
            .then(a.name.cmp(&b.name))
            .then(a_id.to_u64().cmp(&b_id.to_u64()))
    });
    let mut selected = None;
    for (&id, friend) in rows {
        if let Some(click) = show_friend(ui, id, friend) {
            selected = Some(click);
        }
    }
    selected
}

fn show_friend(ui: &mut Ui, steamid: SteamID, friend: &KnownFriend) -> Option<PlayerDetailsClick> {
    ui.horizontal_wrapped(|ui| {
        let name = friend
            .name
            .as_deref()
            .map_or_else(|| Cow::Owned(steamid.to_u64().to_string()), Cow::Borrowed);
        let name = player_name::show(ui, steamid, name);
        if let Some(at) = friend.removal_observed_at {
            let label = ui.weak("Former Friend");
            name.response
                .union(label)
                .on_hover_text(removed_tooltip(at));
        } else {
            name.response.on_hover_text("View player details");
        }
        name.click
    })
    .inner
}

pub(super) fn removed_tooltip(observed_at: i64) -> String {
    let Ok(timestamp) = Timestamp::from_second(observed_at) else {
        return "Former friend. Detection time unavailable.".into();
    };
    let local = TimeZone::system().to_datetime(timestamp);
    format!(
        "Former friend. Removal detected {}.",
        local.strftime("%Y-%m-%d at %H:%M")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui;

    #[test]
    fn former_friend_label_shows_the_detection_time_on_hover() {
        let ctx = egui::Context::default();
        ctx.global_style_mut(|style| {
            style.interaction.tooltip_delay = 0.0;
            style.interaction.show_tooltips_only_when_still = false;
        });
        let friend = KnownFriend {
            name: Some("Player".into()),
            removal_observed_at: Some(1_700_000_000),
        };
        let frame = |events| {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            super::super::tests::run_ui(&ctx, input, |root| {
                egui::CentralPanel::default().show(root, |ui| {
                    show_friend(ui, SteamID::from_u64(76561197960265729), &friend);
                });
            })
        };
        let output = frame(vec![]);
        let marker = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == "Former Friend" => {
                    Some(text.pos + text.galley.size() / 2.0)
                }
                _ => None,
            })
            .expect("Expected a former-friend label");
        frame(vec![egui::Event::PointerMoved(marker)]);
        let tooltip = removed_tooltip(1_700_000_000);
        assert!(frame(vec![]).shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text() == tooltip)
        }));
    }
}
