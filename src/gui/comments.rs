use super::player_name::{self, PlayerDetailsClick};
use crate::tf2::steamapi::SteamProfileComment;
use eframe::egui::{self, Color32, OpenUrl, RichText, Sense, Ui};
use std::cell::Cell;

pub(super) fn add_profile_comments(
    ui: &mut Ui,
    open: &Cell<bool>,
    comments: Option<&[SteamProfileComment]>,
    placeholder: &str,
    error: Option<&str>,
) -> Option<PlayerDetailsClick> {
    let title = match comments {
        Some(comments) => format!("Profile Comments ({})", comments.len()),
        None => "Profile Comments".into(),
    };
    super::disclosure::show(ui, "profile_comments", title, open, |ui| {
        if let Some(error) = error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }

        match comments {
            Some(comments) if !comments.is_empty() => {
                return ui
                    .push_id("comments", |ui| {
                        let mut details_click = None;
                        for (index, comment) in comments.iter().enumerate() {
                            if let Some(click) =
                                ui.push_id(index, |ui| add_comment_row(ui, comment)).inner
                            {
                                details_click = Some(click);
                            }
                        }
                        details_click
                    })
                    .inner;
            }
            Some(_) if error.is_none() => {
                ui.label("No profile comments to display.");
            }
            None if error.is_none() => {
                ui.label(placeholder);
            }
            _ => {}
        }
        None
    })
    .flatten()
}

fn add_comment_row(ui: &mut Ui, row: &SteamProfileComment) -> Option<PlayerDetailsClick> {
    ui.vertical(|ui| {
        ui.horizontal_top(|ui| {
            let avatar = if row.avatar_thumb.is_empty() {
                let (rect, response) =
                    ui.allocate_exact_size(egui::vec2(24.0, 24.0), Sense::click());
                ui.painter()
                    .rect_filled(rect, 3.0, super::theme::IMAGE_BACKGROUND);
                response
            } else {
                super::theme::image(
                    ui,
                    egui::Image::new(&row.avatar_thumb)
                        .fit_to_exact_size(egui::vec2(24.0, 24.0))
                        .corner_radius(3.0)
                        .sense(Sense::click()),
                )
            };
            let name = ui
                .vertical(|ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let name = player_name::show(
                        ui,
                        row.steamid,
                        RichText::new(&row.name).color(Color32::WHITE),
                    );
                    add_comment_body(ui, &row.comment);
                    name
                })
                .inner;
            if avatar
                .on_hover_text("View player on Steam History")
                .clicked()
            {
                ui.ctx().open_url(OpenUrl {
                    url: row.steamid.steam_history_url(),
                    new_tab: true,
                });
            }
            name.response.on_hover_text("View player details");
            name.click
        })
        .inner
    })
    .inner
}

fn is_text_art(text: &str) -> bool {
    text.lines().count() >= 3
        && text
            .chars()
            .filter(|c| matches!(c, '\u{2500}'..='\u{259f}' | '\u{2800}'..='\u{28ff}'))
            .take(8)
            .count()
            >= 8
}

fn add_comment_body(ui: &mut Ui, text: &str) {
    if !is_text_art(text) {
        ui.add(egui::Label::new(RichText::new(text).color(super::theme::TEXT)).wrap());
        return;
    }

    // Drawings depend on their original rows and spacing. Fit the entire drawing
    // to the text column rather than wrapping it or introducing another scroll area.
    let width = ui.available_width().max(1.0);
    let mut size = egui::TextStyle::Monospace.resolve(ui.style()).size;
    let mut galley = ui.painter().layout_no_wrap(
        text.into(),
        egui::FontId::monospace(size),
        super::theme::TEXT,
    );
    for _ in 0..3 {
        if galley.size().x <= width {
            break;
        }
        size *= width / galley.size().x * 0.98;
        galley = ui.painter().layout_no_wrap(
            text.into(),
            egui::FontId::monospace(size),
            super::theme::TEXT,
        );
    }
    ui.add(egui::Label::new(galley).extend());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::steamid::SteamID;

    #[test]
    fn unicode_drawing_keeps_its_rows_and_fits_narrow_and_wide_panels() {
        let drawing = include_str!("testdata/new_year_comment.txt");
        assert!(is_text_art(drawing));
        assert!(!is_text_art("Hello!\nNice game.\nSee you soon."));
        for width in [220.0, 300.0, 700.0] {
            let ctx = egui::Context::default();
            super::super::theme::install(&ctx);
            let output = super::super::tests::run_ui(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 800.0),
                    )),
                    ..Default::default()
                },
                |root| {
                    egui::CentralPanel::default().show(root, |ui| {
                        add_comment_row(
                            ui,
                            &SteamProfileComment {
                                name: "Artist".into(),
                                avatar_thumb: String::new(),
                                steamid: SteamID::from_u64(1),
                                comment: drawing.into(),
                            },
                        );
                        ui.label("Next comment");
                    });
                },
            );
            let texts: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) => Some(text),
                    _ => None,
                })
                .collect();
            let art = texts
                .iter()
                .find(|text| text.galley.text() == drawing)
                .unwrap();
            assert_eq!(art.galley.rows.len(), drawing.lines().count());
            assert_eq!(
                art.galley.job.sections[0].format.font_id.family,
                egui::FontFamily::Monospace
            );
            assert!(art.pos.x + art.galley.size().x <= width - 8.0);
            let next = texts
                .iter()
                .find(|text| text.galley.text() == "Next comment")
                .unwrap();
            assert!(next.pos.y >= art.pos.y + art.galley.size().y);
        }
    }

    #[test]
    fn comments_wrap_below_author_and_before_next_entry() {
        let ctx = egui::Context::default();
        super::super::theme::install(&ctx);
        let output = super::super::tests::run_ui(
            &ctx,
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(300.0, 600.0),
                )),
                ..Default::default()
            },
            |root_ui| {
                egui::CentralPanel::default().show(root_ui, |ui| {
                for name in ["First Author", "Second Author"] {
                    add_comment_row(ui, &SteamProfileComment {
                        name: name.into(), avatar_thumb: String::new(),
                        steamid: SteamID::from_u64(1),
                        comment: "A long comment that wraps onto multiple lines in the narrow profile panel.".into(),
                    });
                }
            });
            },
        );
        let text: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text),
                _ => None,
            })
            .collect();
        assert_eq!(text.len(), 4);
        assert_eq!(text[0].galley.text(), "First Author");
        assert_eq!(text[2].galley.text(), "Second Author");
        for (author, body) in [(text[0], text[1]), (text[2], text[3])] {
            assert!(body.pos.y > author.pos.y + author.galley.size().y);
            assert!(body.galley.rows.len() > 1);
            assert!((author.pos.x - body.pos.x).abs() < 0.01);
            assert!(
                body.pos.x >= 24.0 + 8.0,
                "Text must stay beside the avatar column"
            );
            assert_eq!(
                body.galley.job.sections[0].format.color,
                super::super::theme::TEXT
            );
            assert_ne!(body.galley.job.sections[0].format.color, Color32::WHITE);
        }
        assert!(text[2].pos.y > text[1].pos.y + text[1].galley.size().y);
    }
}
