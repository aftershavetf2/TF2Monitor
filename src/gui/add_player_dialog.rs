use super::theme;
use crate::{
    db::{connection::DbPool, queries::add_player_manually},
    models::{AppWin, steamid::SteamID},
    tf2::steamapi::resolve_vanity_url::resolve_vanity_url,
};
use eframe::egui::{self, Ui};
use reqwest::Url;
use std::{
    sync::{Arc, mpsc},
    thread,
};

#[derive(Default)]
pub(crate) struct AddPlayerDialog {
    input: String,
    error: Option<String>,
    pending: Option<mpsc::Receiver<Result<SteamID, String>>>,
    focused: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum PlayerInput {
    SteamId(SteamID),
    CustomProfile(String),
}

fn parse_player_input(input: &str) -> Option<PlayerInput> {
    let input = input.trim();
    if let Some(steamid) = SteamID::parse_steamid64(input)
        .or_else(|| SteamID::parse_steamid3(input))
        .or_else(|| SteamID::parse_steamid2(input))
    {
        return Some(PlayerInput::SteamId(steamid));
    }

    let url = parse_steam_profile_url(input)?;
    parse_steam_profile_path(url.path())
}

fn parse_steam_profile_url(input: &str) -> Option<Url> {
    let url = if input.contains("://") {
        Url::parse(input).ok()?
    } else {
        Url::parse(&format!("https://{input}")).ok()?
    };
    if !matches!(url.scheme(), "http" | "https")
        || !matches!(
            url.host_str(),
            Some("steamcommunity.com" | "www.steamcommunity.com")
        )
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
    {
        return None;
    }
    Some(url)
}

fn parse_steam_profile_path(path: &str) -> Option<PlayerInput> {
    let path = path.strip_prefix('/')?;
    let path = path.strip_suffix('/').unwrap_or(path);
    let (kind, value) = path.split_once('/')?;
    match kind {
        "profiles" => SteamID::parse_steamid64(value).map(PlayerInput::SteamId),
        "id" if !value.is_empty()
            && value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte)) =>
        {
            Some(PlayerInput::CustomProfile(value.to_owned()))
        }
        _ => None,
    }
}

pub(super) fn show(app: &mut AppWin, ctx: &egui::Context) {
    let Some(mut dialog) = app.add_player_dialog.take() else {
        return;
    };
    if let Some(steamid) = dialog.poll() {
        app.player_database_cache.invalidate_database();
        app.open_player_details_window(steamid);
        return;
    }

    let modal = egui::Modal::new(egui::Id::unique("add_player_dialog"))
        .show(ctx, |ui| dialog.render(ui, app));
    if dialog.pending.is_some() || !modal.should_close() {
        app.add_player_dialog = Some(dialog);
    }
}

impl AddPlayerDialog {
    fn render(&mut self, ui: &mut Ui, app: &AppWin) {
        let waiting = self.pending.is_some();
        ui.set_width(360.0_f32.min(ui.ctx().content_rect().width() * 0.85));
        theme::section_heading(ui, "Add Player");
        ui.label("Enter a Steam ID or Steam Community profile URL.");
        let input = ui.add_enabled(
            !waiting,
            egui::TextEdit::singleline(&mut self.input).desired_width(f32::INFINITY),
        );
        if !self.focused {
            input.request_focus();
            self.focused = true;
        }
        if input.changed() {
            self.error = None;
        }
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        if waiting {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Adding player…");
            });
        }

        let can_submit = !waiting && !self.input.trim().is_empty();
        let mut submit = can_submit
            && input.lost_focus()
            && ui.input(|input| input.key_pressed(egui::Key::Enter));
        ui.horizontal(|ui| {
            submit |= ui
                .add_enabled(can_submit, egui::Button::new("Add Player"))
                .clicked();
            if ui
                .add_enabled(!waiting, theme::secondary_button("Cancel"))
                .clicked()
            {
                ui.close();
            }
        });
        if submit {
            self.submit(app, ui.ctx());
        }
    }

    fn submit(&mut self, app: &AppWin, ctx: &egui::Context) {
        let Some(input) = parse_player_input(&self.input) else {
            self.error = Some("Enter a valid Steam ID or Steam Community profile URL.".into());
            self.focused = false;
            return;
        };
        self.error = None;
        let key = app.app_settings.steam_api_key.clone();
        let db = Arc::clone(&app.db);
        let ctx = ctx.clone();
        let (sender, receiver) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("add-player".into())
            .spawn(move || {
                let _ = sender.send(save_player(input, &key, &db));
                ctx.request_repaint();
            });
        match worker {
            Ok(_) => self.pending = Some(receiver),
            Err(_) => self.fail("Could not start adding the player. Try again.".into()),
        }
    }

    fn poll(&mut self) -> Option<SteamID> {
        match self.pending.as_ref()?.try_recv() {
            Ok(Ok(steamid)) => return Some(steamid),
            Ok(Err(error)) => self.fail(error),
            Err(mpsc::TryRecvError::Empty) => (),
            Err(mpsc::TryRecvError::Disconnected) => {
                self.fail("Could not finish adding the player. Try again.".into())
            }
        }
        None
    }

    fn fail(&mut self, error: String) {
        self.pending = None;
        self.error = Some(error);
        self.focused = false;
    }
}

fn save_player(input: PlayerInput, key: &str, db: &DbPool) -> Result<SteamID, String> {
    let steamid = match input {
        PlayerInput::SteamId(steamid) => steamid,
        PlayerInput::CustomProfile(name) => resolve_vanity_url(key, &name)?,
    };
    let mut conn = db
        .get()
        .map_err(|error| format!("Could not open the player database. {error}"))?;
    add_player_manually(&mut conn, steamid)
        .map_err(|error| format!("Could not save the player. {error}"))?;
    Ok(steamid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_steam_ids_and_both_steam_community_profile_links() {
        let id = SteamID::from_u64(76561197960278073);
        for input in [
            "  76561197960278073  ",
            "[U:1:12345]",
            "STEAM_0:1:6172",
            "STEAM_1:1:6172",
            "https://steamcommunity.com/profiles/76561197960278073/",
            "steamcommunity.com/profiles/76561197960278073?l=english",
        ] {
            assert_eq!(
                parse_player_input(input),
                Some(PlayerInput::SteamId(id)),
                "{input}"
            );
        }
        assert_eq!(
            parse_player_input("https://steamcommunity.com/id/Player_42/#profile"),
            Some(PlayerInput::CustomProfile("Player_42".into())),
        );
    }

    #[test]
    fn rejects_invalid_ids_and_non_profile_links() {
        for input in [
            "76561197960265727",
            "[U:1:4294967296]",
            "[G:1:12345]",
            "STEAM_0:2:6172",
            "STEAM_0:1:2147483648",
            "STEAM_2:1:6172",
            "https://steamcommunity.com.example.com/id/player",
            "https://steamcommunity.com@other.example/id/player",
            "https://steamcommunity.com/groups/player",
            "https://steamcommunity.com/id/",
            "https://steamcommunity.com/id/player/friends",
            "https://steamcommunity.com/profiles/12345",
            "ftp://steamcommunity.com/id/player",
        ] {
            assert_eq!(parse_player_input(input), None, "{input}");
        }
    }

    #[test]
    fn steam_id_can_be_added_from_the_database_window_without_an_api_key() {
        use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape};

        let mut app = crate::models::player_profile::test_app();
        app.app_settings.steam_api_key.clear();
        app.player_database_window_open = true;
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let frame = |app: &mut AppWin, events| {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1200.0, 800.0))),
                events,
                ..Default::default()
            };
            super::super::tests::run_ui(&ctx, input, |_| {
                super::super::player_database_window::show_player_database_window(app, &ctx);
            })
        };
        frame(&mut app, vec![]);
        let button = frame(&mut app, vec![])
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                Shape::Text(text) if text.galley.text() == "Add Player" => {
                    Some(Rect::from_min_size(text.pos, text.galley.size()).center())
                }
                _ => None,
            })
            .expect("Add Player button");
        for pressed in [true, false] {
            frame(
                &mut app,
                vec![
                    Event::PointerMoved(button),
                    Event::PointerButton {
                        pos: button,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
        }
        assert!(app.add_player_dialog.is_some());
        frame(&mut app, vec![]);
        frame(&mut app, vec![Event::Paste("[U:1:12345]".into())]);
        frame(
            &mut app,
            vec![Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while app.add_player_dialog.is_some() && std::time::Instant::now() < deadline {
            thread::sleep(std::time::Duration::from_millis(10));
            frame(&mut app, vec![]);
        }
        let id = SteamID::from_u64(76561197960278073);
        assert!(app.add_player_dialog.is_none());
        assert_eq!(app.open_player_details_windows, [id]);
        let ids = crate::db::queries::get_manually_added_player_ids(&mut app.db.get().unwrap());
        assert_eq!(ids.unwrap(), [id.to_u64()]);
        let output = frame(&mut app, vec![]);
        assert!(output.shapes.iter().any(|shape| matches!(
            &shape.shape, Shape::Text(text) if text.galley.text() == "Showing 1–1 of 1 players"
        )));
    }

    #[test]
    fn custom_links_report_a_missing_api_key() {
        let app = crate::models::player_profile::test_app();
        let result = save_player(PlayerInput::CustomProfile("player".into()), "", &app.db);
        assert!(result.unwrap_err().contains("require a Steam Web API key"));
    }
}
