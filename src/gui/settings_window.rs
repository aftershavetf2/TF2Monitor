use super::theme;
use crate::models::{
    AppWin, TempSettings,
    app_settings::{AppSettings, DEFAULT_LOG_FILENAME},
    steamid::SteamID,
};
use eframe::egui::{self, TextEdit, Ui};

pub fn show_settings_window(app_win: &mut AppWin, ctx: &egui::Context) {
    if !app_win.settings_window_open {
        return;
    }

    let settings = &app_win.app_settings;
    let temp = app_win.temp_settings.get_or_insert_with(|| TempSettings {
        self_steamid64: settings.self_steamid64.to_u64().to_string(),
        steam_api_key: settings.steam_api_key.clone(),
        log_filename: settings.log_filename.clone(),
        rcon_ip: settings.rcon_ip.clone(),
        rcon_port: settings.rcon_port.to_string(),
        rcon_password: settings.rcon_password.clone(),
    });

    let mut window_open = true;
    let mut cancel = false;
    let mut validated_settings = None;
    theme::window(ctx, "Settings")
        .open(&mut window_open)
        .default_width(500.0)
        .default_height(520.0)
        .show(ctx, |ui| {
            if let Some(error) = &app_win.settings_save_error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            ui.weak("Restart TF2Monitor after changing the log file path, Steam API key, or RCON settings.");
            let spacing = ui.spacing().item_spacing.y;
            let footer_height = ui.spacing().interact_size.y + 2.0 * spacing;
            let form_height = (ui.available_height() - footer_height).max(0.0);
            let validated = theme::vertical_scroll_area_with_gutter(ui)
                .max_height(form_height)
                .show(ui, |ui| show_settings_content(ui, temp))
                .inner;

            ui.add_space(spacing);
            egui::containers::Sides::new().show(
                ui,
                |_| {},
                |ui| {
                    if ui
                        .add_enabled(validated.is_some(), egui::Button::new("Save"))
                        .clicked()
                    {
                        validated_settings = validated;
                    }
                    cancel = ui.add(theme::secondary_button("Cancel")).clicked();
                },
            );
        });

    if let Some((steamid, rcon_port)) = validated_settings
        && let Some(temp) = app_win.temp_settings.as_ref()
    {
        let settings = settings_from_form(&app_win.app_settings, temp, steamid, rcon_port);
        if app_win.save_settings(settings) {
            app_win.settings_window_open = false;
            app_win.temp_settings = None;
        }
    } else if cancel || !window_open {
        app_win.settings_window_open = false;
        app_win.temp_settings = None;
    }
}

fn show_settings_content(ui: &mut Ui, temp: &mut TempSettings) -> Option<(SteamID, u16)> {
    theme::section_heading(ui, "Steam");
    ui.label("Your Steam ID").on_hover_text(
        "Use the Steam account you play TF2 with. This identifies you on the scoreboard.",
    );
    ui.add(TextEdit::singleline(&mut temp.self_steamid64).desired_width(f32::INFINITY));
    let steamid = parse_steam_id(&temp.self_steamid64);
    if let Some(steamid) = steamid {
        ui.hyperlink_to("View Steam Profile", steamid.steam_community_url());
    } else {
        ui.colored_label(
            ui.visuals().error_fg_color,
            "Enter your SteamID64 or SteamID3 (for example, [U:1:12345]).",
        );
    }

    ui.add_space(ui.spacing().item_spacing.y);
    ui.label("Steam API Key")
        .on_hover_text("Optional. Enables profile information from Steam Community.");
    ui.add(
        TextEdit::singleline(&mut temp.steam_api_key)
            .password(true)
            .desired_width(f32::INFINITY),
    );
    ui.hyperlink_to(
        "Get a Steam API Key",
        "https://steamcommunity.com/dev/apikey",
    );

    ui.add_space(ui.spacing().item_spacing.y);
    theme::section_heading(ui, "Team Fortress 2");
    field_label_with_default(ui, "Log File", &mut temp.log_filename, DEFAULT_LOG_FILENAME);
    ui.add(TextEdit::singleline(&mut temp.log_filename).desired_width(f32::INFINITY));

    ui.add_space(ui.spacing().item_spacing.y);
    steamid.zip(show_rcon_fields(ui, temp))
}

fn show_rcon_fields(ui: &mut Ui, temp: &mut TempSettings) -> Option<u16> {
    theme::section_heading(ui, "RCON");
    ui.label("RCON IP Address")
        .on_hover_text("Use 127.0.0.1 when TF2 runs on this computer.");
    ui.add(TextEdit::singleline(&mut temp.rcon_ip).desired_width(f32::INFINITY));
    let address_missing = temp.rcon_ip.trim().is_empty();
    if address_missing {
        ui.colored_label(ui.visuals().error_fg_color, "Enter the RCON address.");
    }

    ui.label("RCON Port")
        .on_hover_text("Match the hostport value in TF2's launch options.");
    ui.add(TextEdit::singleline(&mut temp.rcon_port).desired_width(f32::INFINITY));
    let port = temp
        .rcon_port
        .trim()
        .parse::<u16>()
        .ok()
        .filter(|&port| port > 0);
    if port.is_none() {
        ui.colored_label(ui.visuals().error_fg_color, "Enter a port from 1 to 65535.");
    }

    ui.label("RCON Password")
        .on_hover_text("Match the rcon_password value in TF2's launch options.");
    ui.add(
        TextEdit::singleline(&mut temp.rcon_password)
            .password(true)
            .desired_width(f32::INFINITY),
    );
    let password_missing = temp.rcon_password.trim().is_empty();
    if password_missing {
        ui.colored_label(ui.visuals().error_fg_color, "Enter the RCON password.");
    }

    if address_missing || password_missing {
        return None;
    }
    port
}

fn field_label_with_default(ui: &mut Ui, label: &str, value: &mut String, default: &str) {
    egui::containers::Sides::new().shrink_left().wrap().show(
        ui,
        |ui| ui.label(label),
        |ui| {
            if ui
                .add_enabled(value != default, theme::secondary_button("Set Default"))
                .clicked()
            {
                value.replace_range(.., default);
            }
        },
    );
}

fn parse_steam_id(input: &str) -> Option<SteamID> {
    let input = input.trim();
    SteamID::parse_steamid64(input).or_else(|| SteamID::parse_steamid3(input))
}

fn settings_from_form(
    current: &AppSettings,
    temp: &TempSettings,
    steamid: SteamID,
    rcon_port: u16,
) -> AppSettings {
    AppSettings {
        self_steamid64: steamid,
        steam_api_key: temp.steam_api_key.clone(),
        log_filename: temp.log_filename.clone(),
        rcon_ip: temp.rcon_ip.trim().to_owned(),
        rcon_port,
        rcon_password: temp.rcon_password.clone(),
        ..current.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::steamid::MIN_STEAMID64;

    #[test]
    fn steam_id_field_accepts_both_formats_and_rejects_incomplete_input() {
        let expected = SteamID::from_u64(MIN_STEAMID64 + 12345);
        assert_eq!(
            parse_steam_id(&format!("  {}  ", expected.to_u64())),
            Some(expected)
        );
        assert_eq!(parse_steam_id("[U:1:12345]"), Some(expected));

        for invalid in [
            "",
            "0",
            "[U:1:",
            "[U:1:12345",
            "[U:1:abc]",
            "[U:1:4294967296]",
            "18446744073709551615",
        ] {
            assert_eq!(parse_steam_id(invalid), None, "{invalid}");
        }
    }
}
