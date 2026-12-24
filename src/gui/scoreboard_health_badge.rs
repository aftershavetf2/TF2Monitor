use super::{
    player_name::{self, PlayerNameResponse},
    theme,
};
use crate::{
    models::steamid::SteamID,
    tf2::{lobby::Player, weapon_classes::PlayerClass},
};
use eframe::egui::{self, Align, Color32, Galley, Layout, Pos2, Rect, Sense, Ui, Vec2};
use std::sync::Arc;

const MINT: Color32 = Color32::from_rgb(157, 241, 203);
const OVERHEAL_FILL: Color32 = Color32::from_rgb(33, 72, 59);
const LOW_HEALTH_TEXT: Color32 = Color32::from_rgb(255, 215, 94);
const LOW_HEALTH_FILL: Color32 = Color32::from_rgb(150, 59, 37);
const NEUTRAL_FILL: Color32 = Color32::from_gray(76);
const BADGE_GAP: f32 = 4.0;

#[derive(Clone, Copy)]
pub(super) struct HealthBadge {
    health: u32,
    comparison: Option<(PlayerClass, i64)>,
}

impl HealthBadge {
    pub(super) fn for_player(player: &Player, class: Option<PlayerClass>) -> Option<Self> {
        if player.alive != Some(true) {
            return None;
        }
        let health = player.health?;
        let comparison =
            class.map(|class| (class, i64::from(health) - i64::from(class.base_health())));
        Some(Self { health, comparison })
    }

    fn tooltip(self) -> String {
        let Some((class, amount)) = self.comparison else {
            return format!("{} HP · Class unknown", self.health);
        };
        if amount == 0 {
            return format!(
                "{} HP · At estimated {} base health",
                self.health,
                class.name()
            );
        }
        let direction = if amount > 0 { "above" } else { "below" };
        format!(
            "{} HP · {} {direction} estimated {} base health",
            self.health,
            amount.unsigned_abs(),
            class.name()
        )
    }
}

pub(super) fn show(
    ui: &mut Ui,
    steamid: SteamID,
    name: Arc<Galley>,
    width: f32,
    health_badge: HealthBadge,
) -> PlayerNameResponse {
    let above_base = matches!(health_badge.comparison, Some((_, amount)) if amount > 0);
    let (text_color, fill) = match health_badge.comparison {
        Some((_, amount)) if amount > 0 => (MINT, OVERHEAL_FILL),
        Some((_, amount)) if amount < 0 => (LOW_HEALTH_TEXT, LOW_HEALTH_FILL),
        _ => (theme::TEXT, NEUTRAL_FILL),
    };
    let badge_text = ui.painter().layout_no_wrap(
        health_badge.health.to_string(),
        egui::TextStyle::Small.resolve(ui.style()),
        text_color,
    );
    let badge_size = badge_text.size() + egui::vec2(8.0, 2.0);
    let badge = badge_rect(&name, width, badge_size);
    let size = name.size().max(badge.max.to_vec2());

    ui.allocate_ui_with_layout(size, Layout::top_down(Align::LEFT), |ui| {
        ui.set_min_size(size);
        let glow = above_base.then(|| ui.painter().add(egui::Shape::Noop));
        let player_name = player_name::show(ui, steamid, Arc::clone(&name));
        let response = &player_name.response;
        let badge = badge.translate(response.rect.min.to_vec2());

        if let Some(glow) = glow
            && ui.is_rect_visible(response.rect)
        {
            paint_glow(ui, glow, response.rect.min, &name);
        }
        if ui.is_rect_visible(badge) {
            add_badge_tooltip(ui, badge, response.id.with("health_badge"), health_badge);
            ui.painter().rect_filled(badge, 5.0, fill);
            ui.painter().galley(
                badge.center() - badge_text.size() / 2.0,
                badge_text,
                text_color,
            );
        }
        player_name
    })
    .inner
}

fn badge_rect(name: &Galley, width: f32, badge_size: Vec2) -> Rect {
    let last_line = name.rows.last().map_or_else(
        || Rect::from_min_size(Pos2::ZERO, name.size()),
        |row| row.rect(),
    );
    let badge_left = last_line.right() + BADGE_GAP;
    let badge_pos = if badge_left + badge_size.x <= width {
        egui::pos2(
            badge_left,
            (last_line.center().y - badge_size.y / 2.0).max(0.0),
        )
    } else {
        egui::pos2(0.0, name.size().y + 2.0)
    };
    Rect::from_min_size(badge_pos, badge_size)
}

fn add_badge_tooltip(ui: &Ui, rect: Rect, id: egui::Id, health_badge: HealthBadge) {
    let tooltip = health_badge.tooltip();
    let response = ui.interact(rect, id, Sense::hover());
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, ui.is_enabled(), &tooltip));
    response.on_hover_text_at_pointer(tooltip);
}

fn paint_glow(ui: &Ui, index: egui::layers::ShapeIdx, pos: Pos2, name: &Arc<Galley>) {
    let opacity = if ui.style().animation_time > 0.0 {
        let time = ui.input(|input| input.time);
        0.16 + 0.08 * (time * std::f64::consts::PI).sin() as f32
    } else {
        0.16
    };
    let shadows = [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)]
        .into_iter()
        .map(|(x, y)| {
            egui::epaint::TextShape::new(pos + egui::vec2(x, y), Arc::clone(name), MINT)
                .with_override_text_color(MINT)
                .with_opacity_factor(opacity)
                .into()
        })
        .collect();
    ui.painter().set(index, egui::Shape::Vec(shadows));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_health_with_the_estimated_class_baseline_for_living_players() {
        for (alive, health, class, expected) in [
            (
                Some(true),
                Some(245),
                Some(PlayerClass::Soldier),
                Some(Some(45)),
            ),
            (
                Some(true),
                Some(245),
                Some(PlayerClass::Heavy),
                Some(Some(-55)),
            ),
            (
                Some(true),
                Some(200),
                Some(PlayerClass::Soldier),
                Some(Some(0)),
            ),
            (Some(false), Some(245), Some(PlayerClass::Soldier), None),
            (None, Some(245), Some(PlayerClass::Soldier), None),
            (Some(true), None, Some(PlayerClass::Soldier), None),
            (Some(true), Some(245), None, Some(None)),
            (Some(true), None, None, None),
        ] {
            let player = Player {
                alive,
                health,
                ..Player::default()
            };
            assert_eq!(
                HealthBadge::for_player(&player, class)
                    .map(|badge| badge.comparison.map(|(_, amount)| amount)),
                expected
            );
        }
    }

    #[test]
    fn badge_stays_after_the_name_and_moves_as_a_unit_when_space_runs_out() {
        let ctx = egui::Context::default();
        super::super::theme::install(&ctx);
        for (width, fits_inline, fill, text_color, health, amount) in [
            (160.0, true, OVERHEAL_FILL, MINT, 245, Some(45)),
            (50.0, false, OVERHEAL_FILL, MINT, 245, Some(45)),
            (
                160.0,
                true,
                LOW_HEALTH_FILL,
                LOW_HEALTH_TEXT,
                155,
                Some(-45),
            ),
            (
                50.0,
                false,
                LOW_HEALTH_FILL,
                LOW_HEALTH_TEXT,
                155,
                Some(-45),
            ),
            (160.0, true, NEUTRAL_FILL, theme::TEXT, 200, Some(0)),
            (160.0, true, NEUTRAL_FILL, theme::TEXT, 245, None),
            (50.0, false, NEUTRAL_FILL, theme::TEXT, 245, None),
        ] {
            let label = health.to_string();
            let mut last_line = Rect::NOTHING;
            let output = super::super::tests::run_ui(&ctx, Default::default(), |root_ui| {
                egui::CentralPanel::default().show(root_ui, |ui| {
                    let name = ui.painter().layout(
                        "WWWWW".into(),
                        egui::TextStyle::Body.resolve(ui.style()),
                        Color32::WHITE,
                        width,
                    );
                    let line = name.rows.last().unwrap().rect();
                    let response = show(
                        ui,
                        SteamID::default(),
                        name,
                        width,
                        HealthBadge {
                            health,
                            comparison: amount.map(|amount| (PlayerClass::Soldier, amount)),
                        },
                    );
                    last_line = line.translate(response.response.rect.min.to_vec2());
                });
            });
            let badge = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Rect(rect) if rect.fill == fill => Some(rect.rect),
                    _ => None,
                })
                .unwrap();
            assert!(output.shapes.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::Text(text)
                    if text.galley.text() == label && text.galley.job.sections[0].format.color == text_color)
            }));
            if fits_inline {
                assert_eq!(badge.left(), last_line.right() + BADGE_GAP);
                assert!((badge.center().y - last_line.center().y).abs() <= 1.0);
            } else {
                assert!(badge.top() >= last_line.bottom());
            }
        }
    }
}
