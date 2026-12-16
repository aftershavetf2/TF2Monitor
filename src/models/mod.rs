pub mod app_settings;
mod atomic_json;
pub mod player_markings;
pub mod player_profile;
pub mod steamid;

use self::{app_settings::AppSettings, steamid::SteamID};
use crate::{
    appbus::{AppBus, AppEventMsg},
    db::connection::DbPool,
    gui::{
        db_statistics_window::DatabaseStatisticsCache, overview_tab::OverviewState,
        player_database_window::PlayerDatabaseCache, tabs::Tab,
    },
    tf2::lobby::{Lobby, shared_lobby::SharedLobby},
    tf2bd::models::PlayerAttribute,
};
use eframe::egui::Pos2;
use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
};

pub struct AppWin {
    pub bus: Arc<Mutex<AppBus>>,

    pub app_settings: AppSettings,
    saved_settings: AppSettings,
    pub settings_save_error: Option<String>,
    pub active_tab: Tab,
    pub overview: OverviewState,

    pub markings: Arc<player_markings::PlayerMarkings>,
    marking_commands: Option<std::sync::mpsc::Sender<player_markings::MarkingCommand>>,
    pub marking_error: std::cell::RefCell<Option<String>>,
    pub marking_transfer: Option<crate::gui::marking_transfer::Transfer>,

    pub profiles: std::cell::RefCell<HashMap<SteamID, player_profile::PlayerProfile>>,
    pub profile_events: bus::BusReader<player_profile::ProfileEvent>,
    pub profile_status: HashMap<SteamID, player_profile::FetchStatus>,
    pub profile_comments_errors: HashMap<SteamID, player_profile::ProfileCommentsError>,
    pub profile_reputations: HashMap<SteamID, crate::reputation::Reputation>,
    pub match_snapshots: HashMap<SteamID, player_profile::MatchSnapshot>,
    pub lobby: Lobby,
    pub shared_lobby: SharedLobby,

    pub self_steamid: SteamID,
    pub selected_player: Option<SteamID>,
    pub open_player_details_windows: Vec<SteamID>,
    pub(crate) player_details_friends_open: Cell<bool>,
    pub(crate) player_details_comments_open: Cell<bool>,
    pub(crate) shadefall_stats: crate::gui::shadefall_stats::ShadefallStats,
    pub spectating: bool,

    // When drawing the scoreboard, we remember the center positions of each player's team indicator.
    // This is used to draw friendship indicators between players.
    pub friendship_positions: HashMap<SteamID, Pos2>,

    // Settings dialog state
    pub settings_window_open: bool,
    pub temp_settings: Option<TempSettings>,

    // Database statistics window state
    pub db_statistics_window_open: bool,
    pub(crate) db_statistics_cache: DatabaseStatisticsCache,
    pub player_database_window_open: bool,
    pub(crate) player_database_cache: PlayerDatabaseCache,
    pub player_database_filters: HashSet<PlayerAttribute>,
    pub player_database_search: String,
    pub player_database_page: usize,
    pub(crate) add_player_dialog: Option<crate::gui::add_player_dialog::AddPlayerDialog>,

    pub tf2bd_lists: crate::tf2bd::player_lists::PlayerLists,
    pub tf2bd_lists_window: crate::gui::tf2bd_lists_window::ListsWindow,

    // Database connection pool
    pub db: Arc<DbPool>,
}

/// Temporary settings used while editing in the settings dialog
pub struct TempSettings {
    pub self_steamid64: String,
    pub steam_api_key: String,
    pub log_filename: String,
    pub rcon_ip: String,
    pub rcon_port: String,
    pub rcon_password: String,
}

impl AppWin {
    pub fn new(settings: &AppSettings, bus: &Arc<Mutex<AppBus>>, db: Arc<DbPool>) -> Self {
        // Open settings window automatically if configuration is incomplete
        let settings_window_open = !settings.config_is_ok;

        let mut events = bus.lock().unwrap();
        let profile_events = events.profile_events.add_rx();
        let shared_lobby = events.shared_lobby.clone();
        let markings = events.markings.clone();
        let marking_commands = events.marking_commands.clone();
        drop(events);
        Self {
            bus: Arc::clone(bus),

            app_settings: settings.clone(),
            saved_settings: settings.clone(),
            settings_save_error: None,
            active_tab: Tab::default(),
            overview: OverviewState::default(),

            markings,
            marking_commands,
            marking_error: Default::default(),
            marking_transfer: None,
            profiles: Default::default(),
            profile_events,
            profile_status: HashMap::new(),
            profile_comments_errors: HashMap::new(),
            profile_reputations: HashMap::new(),
            match_snapshots: HashMap::new(),
            lobby: Lobby::new(settings.self_steamid64),
            shared_lobby,
            self_steamid: settings.self_steamid64,
            selected_player: None,
            open_player_details_windows: Vec::new(),
            player_details_friends_open: Cell::new(false),
            player_details_comments_open: Cell::new(true),
            shadefall_stats: Default::default(),
            spectating: false,

            friendship_positions: HashMap::new(),

            settings_window_open,
            temp_settings: None,

            db_statistics_window_open: false,
            db_statistics_cache: Default::default(),
            player_database_window_open: false,
            player_database_cache: Default::default(),
            player_database_filters: HashSet::new(),
            player_database_search: String::new(),
            player_database_page: 0,
            add_player_dialog: None,
            tf2bd_lists: Default::default(),
            tf2bd_lists_window: Default::default(),
            db,
        }
    }

    pub fn player_profile(
        &self,
        steamid: SteamID,
    ) -> Result<player_profile::PlayerProfile, Box<dyn std::error::Error>> {
        let cached = self.profiles.borrow().get(&steamid).cloned();
        let mut profile = match cached {
            Some(profile) => profile,
            None => {
                let mut conn = self.db.get()?;
                let profile = player_profile::PlayerProfile::load(&mut conn, steamid)?;
                self.profiles.borrow_mut().insert(steamid, profile.clone());
                profile
            }
        };
        let markings = self.markings.snapshot();
        if let Some(marking) = markings.get(&steamid.to_u64()) {
            profile.flags.clone_from(&marking.flags);
            if profile.name == steamid.to_u64().to_string()
                && let Some(name) = marking
                    .last_seen
                    .as_ref()
                    .and_then(|seen| seen.player_name.as_ref())
            {
                profile.name.clone_from(name);
            }
        }
        Ok(profile)
    }

    pub fn send_marking_command(
        &self,
        command: player_markings::MarkingCommand,
    ) -> Result<(), String> {
        let sender = self
            .marking_commands
            .as_ref()
            .ok_or("Player markings worker is unavailable.")?;
        sender
            .send(command)
            .map_err(|_| "Player markings worker is unavailable.".to_owned())
    }

    pub fn updated_settings(&mut self) {
        if !self.save_settings(self.app_settings.clone()) {
            self.app_settings.clone_from(&self.saved_settings);
        }
    }

    pub fn save_settings(&mut self, mut settings: AppSettings) -> bool {
        settings.config_is_ok = settings.check_config_is_ok();
        if let Err(error) = settings.save() {
            log::error!("{error}");
            self.settings_save_error = Some(error.to_string());
            return false;
        }
        self.settings_save_error = None;
        self.saved_settings.clone_from(&settings);
        self.self_steamid = settings.self_steamid64;
        self.app_settings = settings;
        self.bus
            .lock()
            .unwrap()
            .app_event_bus
            .broadcast(AppEventMsg::UpdatedSettings(self.app_settings.clone()));
        true
    }

    pub fn get_latest_lobby(&mut self) {
        // Get a copy of the current lobby state
        let lobby = self.shared_lobby.get();
        if self.lobby.session_id != lobby.session_id {
            self.match_snapshots.clear();
        }
        for player in &lobby.players {
            self.match_snapshots.insert(
                player.steamid,
                player_profile::MatchSnapshot::new(lobby.session_id, player),
            );
        }
        self.lobby = lobby;
        while let Ok(event) = self.profile_events.try_recv() {
            match event {
                player_profile::ProfileEvent::MarkingError(error) => {
                    self.marking_error.replace(Some(error));
                }
                player_profile::ProfileEvent::Changed(id) => {
                    self.profiles.borrow_mut().remove(&id);
                    self.player_database_cache.invalidate_database();
                    self.db_statistics_cache.invalidate_database();
                }
                player_profile::ProfileEvent::FetchStatus(id, status) => {
                    self.profile_status.insert(id, status);
                }
                player_profile::ProfileEvent::CommentsError(id, error) => {
                    if let Some(error) = error {
                        self.profile_comments_errors.insert(id, error);
                    } else {
                        self.profile_comments_errors.remove(&id);
                    }
                }
                player_profile::ProfileEvent::Reputation(value) => {
                    self.profile_reputations.insert(value.steamid, value);
                }
            }
        }
        let mut bus = self.bus.lock().unwrap();
        bus.profile_requests = self
            .open_player_details_windows
            .iter()
            .copied()
            .chain(self.selected_player)
            .collect();
    }

    /// The selected player is who is shown in the player details panel.
    pub fn set_selected_player(&mut self, clicked_on_steamid: SteamID) {
        self.selected_player = Some(clicked_on_steamid);
    }

    pub fn open_player_details_window(&mut self, steamid: SteamID) {
        if !self.open_player_details_windows.contains(&steamid) {
            self.open_player_details_windows.push(steamid);
        }
    }

    pub fn is_me(&self, steamid: Option<SteamID>) -> bool {
        match steamid {
            Some(steamid) => steamid == self.self_steamid,
            None => false,
        }
    }
}
