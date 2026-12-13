use crate::{models::steamid::SteamID, tf2::lobby::friendships::KnownFriend};
use eframe::egui::{self, Ui};
use jiff::{Timestamp, tz::TimeZone};
use std::{borrow::Cow, collections::HashMap};

pub(super) fn show(
    ui: &mut Ui,
    steamid: SteamID,
    friends: &HashMap<SteamID, KnownFriend>,
) -> Option<SteamID> {
    if friends.is_empty() {
        ui.label("0 friends");
        return None;
    }

    egui::CollapsingHeader::new(format!("Friends ({})", friends.len()))
        .id_salt(("friend_list", steamid))
        .show(ui, |ui| {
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
                if show_friend(ui, id, friend) {
                    selected = Some(id);
                }
            }
            selected
        })
        .body_returned
        .flatten()
}

fn show_friend(ui: &mut Ui, steamid: SteamID, friend: &KnownFriend) -> bool {
    ui.horizontal_wrapped(|ui| {
        let name = friend
            .name
            .as_deref()
            .map_or_else(|| Cow::Owned(steamid.to_u64().to_string()), Cow::Borrowed);
        let link = ui.link(name);
        let clicked = link.clicked();
        if let Some(at) = friend.removal_observed_at {
            let label = ui.weak("Former Friend");
            link.union(label).on_hover_text(removed_tooltip(at));
        } else {
            link.on_hover_text("Open Player Details");
        }
        clicked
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
