use super::player_details_panel::player_details_window_id;
use crate::models::{AppWin, steamid::SteamID};
use eframe::egui::{
    self, Color32, CursorIcon, Galley, Label, Rect, Response, Sense, Ui, WidgetText,
};
use std::sync::Arc;

pub(super) struct PlayerNameResponse {
    pub response: Response,
    pub click: Option<PlayerDetailsClick>,
}

fn name_response(steamid: SteamID, response: Response) -> PlayerNameResponse {
    let response = response.on_hover_cursor(CursorIcon::Default);
    let click = PlayerDetailsClick::from_response(steamid, &response);
    PlayerNameResponse { response, click }
}

pub(super) fn show(
    ui: &mut Ui,
    steamid: SteamID,
    text: impl Into<WidgetText>,
) -> PlayerNameResponse {
    let response = ui.add(Label::new(text).sense(Sense::click()));
    name_response(steamid, response)
}

// The Overview card shares the name's click target with the drag surface.
pub(super) fn paint_on_card(
    ui: &Ui,
    steamid: SteamID,
    card: Rect,
    position: egui::Pos2,
    name: Arc<Galley>,
    color: Color32,
) -> PlayerNameResponse {
    let response = ui.interact(
        card,
        ui.scope_id().with(steamid.to_u64()),
        Sense::click_and_drag(),
    );
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, ui.is_enabled(), name.text()));
    ui.painter().galley(position, name, color);
    name_response(steamid, response)
}

#[derive(Clone, Copy)]
pub(super) struct PlayerDetailsClick {
    pub(super) steamid: SteamID,
    pub(super) open_window: bool,
}

impl PlayerDetailsClick {
    pub(super) fn from_response(steamid: SteamID, response: &egui::Response) -> Option<Self> {
        if !response.clicked() {
            return None;
        }
        let last_click = egui::Id::unique("last_player_details_click");
        let target = (response.id, steamid);
        let repeated = response.double_clicked() || response.triple_clicked();
        let open_window = response.ctx.data_mut(|data| {
            let previous = data.get_temp::<(egui::Id, SteamID)>(last_click);
            data.insert_temp(last_click, target);
            // egui counts recent clicks near this position even if an earlier
            // click was on another widget. Match the clicked name as well.
            previous == Some(target) && repeated
        });
        Some(Self {
            steamid,
            open_window,
        })
    }

    pub(super) fn apply(self, app_win: &mut AppWin, ctx: &egui::Context) {
        app_win.set_selected_player(self.steamid);
        if self.open_window {
            app_win.open_player_details_window(self.steamid);
            ctx.move_to_top(egui::LayerId::new(
                egui::Order::Middle,
                player_details_window_id(self.steamid),
            ));
        }
        ctx.request_repaint();
    }
}
