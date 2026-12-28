use crate::tf2::{
    lobby::Player,
    weapon_classes::{PlayerClass, infer_player_class},
};
use eframe::egui::{
    self, Align2, Color32, FontId, Image, ImageSource, Rect, Sense, Ui, include_image,
};
use eframe::emath::GuiRounding;

pub(super) const SYMBOL_SIZE: f32 = 25.0;

pub(super) fn inferred_class(player: &Player) -> Option<PlayerClass> {
    infer_player_class(player.kills_with.iter().map(|kill| kill.weapon.as_str()))
}

/// Draw the estimated class and return the bounds used to paint its symbol.
pub(super) fn add_player_class_symbol(ui: &mut Ui, class: Option<PlayerClass>) -> Rect {
    let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(SYMBOL_SIZE), Sense::hover());
    let rect = rect.round_to_pixels(ui.pixels_per_point());
    let tooltip = match class {
        Some(class) => format!(
            "Estimated class: {}\nBased on the last five kills",
            class.name()
        ),
        None => "Unknown class: no unambiguous weapon in the last five kills".to_owned(),
    };
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, ui.is_enabled(), &tooltip));
    if ui.is_rect_visible(rect) {
        if let Some(class) = class {
            Image::new(class_icon(class)).paint_at(ui, rect);
        } else {
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                "?",
                FontId::proportional(20.0),
                Color32::WHITE,
            );
        }
    }
    response.on_hover_text(tooltip);
    rect
}

fn class_icon(class: PlayerClass) -> ImageSource<'static> {
    match class {
        PlayerClass::Scout => include_image!("../../images/class-icons/scout.png"),
        PlayerClass::Soldier => include_image!("../../images/class-icons/soldier.png"),
        PlayerClass::Pyro => include_image!("../../images/class-icons/pyro.png"),
        PlayerClass::Demoman => include_image!("../../images/class-icons/demoman.png"),
        PlayerClass::Heavy => include_image!("../../images/class-icons/heavy.png"),
        PlayerClass::Engineer => include_image!("../../images/class-icons/engineer.png"),
        PlayerClass::Medic => include_image!("../../images/class-icons/medic.png"),
        PlayerClass::Sniper => include_image!("../../images/class-icons/sniper.png"),
        PlayerClass::Spy => include_image!("../../images/class-icons/spy.png"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tf2::lobby::PlayerKill;
    use egui::load::TexturePoll;
    use std::{
        thread,
        time::{Duration, Instant},
    };

    fn player(weapons: &[&str]) -> Player {
        Player {
            kills_with: weapons
                .iter()
                .map(|weapon| PlayerKill {
                    weapon: (*weapon).to_owned(),
                    crit: false,
                })
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn scoreboard_draws_all_nine_class_images_offline_and_marks_unknown_classes() {
        use PlayerClass::*;

        let ctx = egui::Context::default();
        super::super::theme::install(&ctx);
        egui_extras::install_image_loaders(&ctx);
        let classes = [
            Scout, Soldier, Pyro, Demoman, Heavy, Engineer, Medic, Sniper, Spy,
        ];
        for class in classes {
            let source = class_icon(class);
            assert!(matches!(source, ImageSource::Bytes { .. }));
            let image = Image::new(source);
            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                match image.load_for_size(&ctx, egui::Vec2::splat(SYMBOL_SIZE)) {
                    Ok(TexturePoll::Ready { texture }) => {
                        assert_eq!(texture.size, egui::Vec2::splat(64.0));
                        break;
                    }
                    Ok(TexturePoll::Pending { .. }) => {
                        assert!(Instant::now() < deadline, "Timed out loading {class:?}");
                        thread::sleep(Duration::from_millis(1));
                    }
                    Err(error) => panic!("Failed to load {class:?}: {error}"),
                }
            }
        }

        let mut icon_bounds = Vec::new();
        let output = super::super::tests::run_ui(&ctx, Default::default(), |ui| {
            for class in classes {
                icon_bounds.push(add_player_class_symbol(ui, Some(class)));
            }
            let unknown = add_player_class_symbol(ui, None);
            assert_eq!(unknown.size(), egui::Vec2::splat(SYMBOL_SIZE));
        });
        let mut textures = std::collections::HashSet::new();
        for bounds in icon_bounds {
            assert_eq!(bounds.size(), egui::Vec2::splat(SYMBOL_SIZE));
            let brush = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Rect(rect) if rect.rect == bounds => rect.brush.as_ref(),
                    _ => None,
                })
                .expect("Class icon should paint an image");
            assert!(textures.insert(brush.fill_texture_id));
        }
        assert!(output.shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text() == "?")
        }));
    }

    #[test]
    fn newest_unambiguous_kill_wins() {
        assert_eq!(
            inferred_class(&player(&["rocketlauncher", "iron_bomber"])),
            Some(PlayerClass::Demoman)
        );
        assert_eq!(
            inferred_class(&player(&["wrench", "pistol", "shotgun", "custom_weapon"])),
            Some(PlayerClass::Engineer)
        );
    }

    #[test]
    fn searches_exactly_five_recent_kills() {
        assert_eq!(
            inferred_class(&player(&["knife", "pistol", "shotgun", "world", "pistol"])),
            Some(PlayerClass::Spy)
        );
        assert_eq!(
            inferred_class(&player(&[
                "knife", "pistol", "shotgun", "world", "pistol", "shotgun"
            ])),
            None
        );
        assert_eq!(inferred_class(&player(&[])), None);
        assert_eq!(inferred_class(&player(&["pistol", "shotgun"])), None);
    }
}
