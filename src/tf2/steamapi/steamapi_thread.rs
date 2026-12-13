use super::{
    SteamApi, SteamApiPlayer, SteamPlayerBan, SteamProfileComment,
    get_steam_comments::{CommentsFetchError, get_steam_profile_comments},
};
use crate::config::{
    DB_CACHE_TTL_ACCOUNT_SECONDS, DB_CACHE_TTL_COMMENTS_SECONDS, DB_CACHE_TTL_FRIENDLIST_SECONDS,
    DB_CACHE_TTL_PLAYTIME_SECONDS, NUM_ACCOUNT_AGES_TO_APPROX, NUM_FRIENDS_TO_FETCH,
    NUM_PLAYTIMES_TO_FETCH, NUM_PROFILE_COMMENTS_TO_FETCH, STEAMAPI_LOOP_DELAY,
    STEAMAPI_RETRY_DELAY,
};
use crate::db::connection::DbPool;
use crate::db::entities::{
    Account, Game, NewAccount, NewComment, NewFriendship, NewPlaytime, NewSteamBan,
};
use crate::db::queries;
use crate::{
    appbus::AppBus,
    models::{
        app_settings::AppSettings,
        player_profile::{
            FetchStatus, PlayerProfile, ProfileCommentsError, ProfileEvent, load_cached_comments,
            load_steam_bans,
        },
        steamid::SteamID,
    },
    tf2::{
        lobby::{
            AccountAge, Lobby, Player, PlayerSteamInfo, Tf2PlayMinutes, friendships::KnownFriend,
        },
        steamapi::SteamApiMsg,
    },
};
use diesel::{Connection, QueryResult, SqliteConnection};
use jiff::Timestamp;
use reqwest::StatusCode;
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
    thread::{self, sleep},
    time::{Duration, Instant},
};

/// Start the background thread for the rcon module
pub fn start(
    settings: &AppSettings,
    bus: &Arc<Mutex<AppBus>>,
    db: &DbPool,
) -> thread::JoinHandle<()> {
    let mut steamapi_thread = SteamApiThread::new(settings, bus, db);

    thread::spawn(move || steamapi_thread.run())
}

pub struct SteamApiThread {
    bus: Arc<Mutex<AppBus>>,
    shared_lobby: crate::tf2::lobby::shared_lobby::SharedLobby,
    steam_api: SteamApi,
    db: DbPool,
    profile_dirty: std::cell::RefCell<HashSet<SteamID>>,
    detail_targets: HashMap<SteamID, Player>,
    detail_started: HashMap<SteamID, Instant>,
    detail_attempted: HashMap<SteamID, Instant>,
    detail_status: HashMap<SteamID, FetchStatus>,
    comments_pause: Option<(Instant, Duration)>,
}

struct SavedFriendList {
    known: HashMap<SteamID, KnownFriend>,
    removed: Vec<SteamID>,
}

impl SteamApiThread {
    pub fn new(settings: &AppSettings, bus: &Arc<Mutex<AppBus>>, db: &DbPool) -> Self {
        let shared_lobby = bus.lock().unwrap().shared_lobby.clone();

        Self {
            bus: Arc::clone(bus),
            shared_lobby,
            steam_api: SteamApi::new(settings),
            db: db.clone(),
            profile_dirty: Default::default(),
            detail_targets: HashMap::new(),
            detail_started: HashMap::new(),
            detail_attempted: HashMap::new(),
            detail_status: HashMap::new(),
            comments_pause: None,
        }
    }

    pub fn run(&mut self) {
        log::info!("SteamAPi background thread started");

        loop {
            self.get_latest_lobby();

            sleep(STEAMAPI_LOOP_DELAY);
        }
    }

    fn send(&mut self, msg: SteamApiMsg) {
        // Background fetch targets are separate from real server participants.
        for target in self.detail_targets.values_mut() {
            match &msg {
                SteamApiMsg::PlayerSummary(info) if info.steamid == target.steamid => {
                    target.steam_info = Some(info.clone())
                }
                SteamApiMsg::FriendsList(id, value) if *id == target.steamid => {
                    target.set_known_friends(value);
                }
                SteamApiMsg::Tf2Playtime(id, value) if *id == target.steamid => {
                    target.tf2_play_minutes = value.clone()
                }
                SteamApiMsg::SteamBans(id, value) if *id == target.steamid => {
                    target.steam_bans = Some(value.clone())
                }
                SteamApiMsg::ProfileComments(id, value) if *id == target.steamid => {
                    target.profile_comments = Some(value.clone())
                }
                _ => {}
            }
        }
        self.bus.lock().unwrap().steamapi_bus.broadcast(msg);
    }

    fn detail_state(&mut self, id: SteamID, status: FetchStatus) {
        if self.detail_status.get(&id) != Some(&status) {
            self.detail_status.insert(id, status.clone());
            self.bus
                .lock()
                .unwrap()
                .profile_events
                .broadcast(ProfileEvent::FetchStatus(id, status));
        }
    }

    fn persisted<T>(&self, id: SteamID, result: diesel::QueryResult<T>) -> diesel::QueryResult<T> {
        if result.is_ok() {
            self.profile_changed(id);
        } else {
            self.bus
                .lock()
                .unwrap()
                .profile_events
                .broadcast(ProfileEvent::FetchStatus(id, FetchStatus::CacheWriteFailed));
        }
        result
    }

    fn profile_changed(&self, id: SteamID) {
        self.profile_dirty.borrow_mut().insert(id);
        self.bus
            .lock()
            .unwrap()
            .profile_events
            .broadcast(ProfileEvent::Changed(id));
    }

    fn get_latest_lobby(&mut self) {
        let requested = self.bus.lock().unwrap().profile_requests.clone();
        self.sync_profile_requests(&requested);
        if !self.steam_api.has_key() {
            for id in requested {
                self.detail_state(id, FetchStatus::Unavailable);
            }
            return;
        }

        let mut lobby = self.shared_lobby.get();
        self.include_requested_profiles(&mut lobby, &requested);
        self.fetch_summaries(&lobby);
        self.fetch_steam_bans(&lobby, SteamApi::get_bans);
        self.fetch_friends(&lobby);
        self.fetch_playtimes(&lobby, SteamApi::get_tf2_play_minutes);
        self.fetch_comments(&lobby, get_steam_profile_comments);
        self.approximate_account_ages(&lobby);
        self.update_profile_fetch_statuses(requested);
    }

    fn sync_profile_requests(&mut self, requested: &HashSet<SteamID>) {
        self.profile_dirty
            .borrow_mut()
            .retain(|id| requested.contains(id));
        self.detail_targets.retain(|id, _| requested.contains(id));
        self.detail_started.retain(|id, _| requested.contains(id));
        self.detail_attempted.retain(|id, _| requested.contains(id));
        self.detail_status.retain(|id, _| requested.contains(id));
        for &id in requested {
            self.detail_started.entry(id).or_insert_with(Instant::now);
            if !self.detail_targets.contains_key(&id) {
                let target = self.new_profile_target(id);
                self.detail_targets.insert(id, target);
            }
        }
    }

    fn new_profile_target(&self, id: SteamID) -> Player {
        let name = self
            .db
            .get()
            .ok()
            .and_then(|mut conn| {
                queries::get_account_by_steam_id(&mut conn, id.to_u64() as i64)
                    .ok()
                    .flatten()
            })
            .map_or_else(|| id.to_u64().to_string(), |account| account.name);
        Player {
            steamid: id,
            name,
            ..Default::default()
        }
    }

    /// Add offline profiles to the local fetch list and prioritize all requested profiles.
    fn include_requested_profiles(&mut self, lobby: &mut Lobby, requested: &HashSet<SteamID>) {
        for &id in requested {
            if !self.detail_status.contains_key(&id) {
                self.detail_state(id, FetchStatus::Loading);
            }
            if lobby.get_player(None, Some(id)).is_none()
                && self
                    .detail_attempted
                    .get(&id)
                    .is_none_or(|at| at.elapsed() >= Duration::from_secs(5))
            {
                lobby.players.push(self.detail_targets[&id].clone());
                self.detail_attempted.insert(id, Instant::now());
            }
        }
        lobby
            .players
            .sort_by_key(|player| !requested.contains(&player.steamid));
    }

    fn update_profile_fetch_statuses(&mut self, requested: HashSet<SteamID>) {
        for id in requested {
            let lobby = self.shared_lobby.get();
            let player = lobby
                .get_player(None, Some(id))
                .unwrap_or_else(|| &self.detail_targets[&id]);
            let received_profile = player.steam_info.is_some()
                && player.steam_bans.is_some()
                && player.friends.is_some()
                && player.tf2_play_minutes != Tf2PlayMinutes::Loading
                && player.profile_comments.is_some();
            let changed = self.profile_dirty.borrow_mut().remove(&id);
            if received_profile {
                if changed || self.detail_status.get(&id) == Some(&FetchStatus::Loading) {
                    let status = if self.cached_profile_is_complete(id) {
                        FetchStatus::Ready
                    } else {
                        FetchStatus::CacheIncomplete
                    };
                    self.detail_state(id, status);
                }
            } else if self.detail_started[&id].elapsed() > Duration::from_secs(30) {
                self.detail_state(id, FetchStatus::TimedOut);
            }
        }
    }

    /// Responses can arrive before writes finish, so readiness depends on the cache.
    fn cached_profile_is_complete(&self, id: SteamID) -> bool {
        self.db
            .get()
            .ok()
            .and_then(|mut conn| PlayerProfile::load(&mut conn, id).ok())
            .is_some_and(|profile| {
                profile.steam_info.is_some()
                    && profile.bans.is_some()
                    && profile.friends.is_some()
                    && profile.comments.is_some()
                    && profile.playtime != Tf2PlayMinutes::Loading
            })
    }

    fn fetch_summaries(&mut self, lobby: &Lobby) {
        let mut summaries_to_fetch = Vec::new();
        let current_time = Timestamp::now().as_second();

        for player in &lobby.players {
            if player.steam_info.is_none() && !self.send_cached_summary(player, current_time) {
                summaries_to_fetch.push(player.steamid);
            }
        }

        if summaries_to_fetch.is_empty() {
            return;
        }
        let Ok(infos) = self.steam_api.get_player_summaries(summaries_to_fetch) else {
            return;
        };
        for info in infos {
            self.apply_live_summary(lobby, info);
        }
    }

    /// Sends cached profile details and returns whether they can be used without a live fetch.
    fn send_cached_summary(&mut self, player: &Player, current_time: i64) -> bool {
        let Ok(mut conn) = self.db.get() else {
            return false;
        };
        let steamid = player.steamid;
        let Ok(Some(account)) =
            queries::get_account_by_steam_id(&mut conn, steamid.to_u64() as i64)
        else {
            return false;
        };
        if account.last_updated <= 0 {
            return false;
        }

        let is_outdated = current_time - account.last_updated > DB_CACHE_TTL_ACCOUNT_SECONDS;
        if is_outdated {
            log::info!(
                "Sending outdated cached data for {}, will refresh",
                player.name
            );
        }
        self.send(SteamApiMsg::PlayerSummary(account_summary(
            steamid, account,
        )));
        !is_outdated
    }

    fn apply_live_summary(&mut self, lobby: &Lobby, info: SteamApiPlayer) {
        let Some(steamid) = SteamID::parse_steamid64(&info.steamid) else {
            return;
        };
        let account_age = info.get_account_age();
        let summary = PlayerSteamInfo {
            steamid,
            public_profile: matches!(info.communityvisibilitystate, 3),
            avatar_thumb: info.avatar.trim().to_owned(),
            avatar_full: info.avatarfull.trim().to_owned(),
            account_age,
        };
        if let Some(summary) = self.save_summary(lobby, summary, info.personaname) {
            self.send(SteamApiMsg::PlayerSummary(summary));
        }
    }

    fn save_summary(
        &self,
        lobby: &Lobby,
        summary: PlayerSteamInfo,
        name: String,
    ) -> Option<PlayerSteamInfo> {
        let mut conn = self.db.get().ok()?;
        let steamid = summary.steamid;
        let result = conn.immediate_transaction(|conn| {
            let name = if name.trim().is_empty() {
                summary_fallback_name(conn, lobby, steamid)?
            } else {
                name
            };
            let new_account = NewAccount {
                steam_id: steamid.to_u64() as i64,
                name,
                created_date: summary.account_age.map(|timestamp| timestamp.as_second()),
                avatar_thumb_url: summary.avatar_thumb,
                avatar_full_url: summary.avatar_full,
                public_profile: summary.public_profile,
                last_updated: Timestamp::now().as_second(),
                friends_fetched: None,
                comments_fetched: None,
                playtimes_fetched: None,
                steam_bans_last_fetched: None,
            };
            queries::upsert_account(conn, new_account)
        });
        match self.persisted(steamid, result) {
            Ok(account) => Some(account_summary(steamid, account)),
            Err(error) => {
                log::error!("Failed to persist account {}: {error}", steamid.to_u64());
                None
            }
        }
    }

    fn fetch_friends(&mut self, lobby: &Lobby) {
        let current_time = Timestamp::now().as_second();
        for player in self.get_players_without_friends(lobby) {
            if self.send_cached_friends(player, current_time) || player.steam_info.is_none() {
                continue;
            }

            log::info!("Fetching friends of {}", player.name);
            let friends = self.steam_api.get_friendlist(player.steamid);
            self.apply_friendlist_result(lobby, player, friends, Timestamp::now().as_second());
        }
    }

    /// Sends usable cached data and returns whether it is fresh enough to skip the live fetch.
    fn send_cached_friends(&mut self, player: &Player, current_time: i64) -> bool {
        let Ok(mut conn) = self.db.get() else {
            return false;
        };
        let steamid = player.steamid;
        let Ok(friends) = queries::get_known_friends(&mut conn, steamid) else {
            return false;
        };
        let fresh = queries::get_account_by_steam_id(&mut conn, steamid.to_u64() as i64)
            .ok()
            .flatten()
            .and_then(|account| account.friends_fetched)
            .is_some_and(|timestamp| current_time - timestamp <= DB_CACHE_TTL_FRIENDLIST_SECONDS);

        if fresh {
            self.send(SteamApiMsg::FriendsList(steamid, friends));
        } else if !friends.is_empty() {
            log::info!(
                "Sending outdated cached friends for {}, will refresh",
                player.name
            );
            self.send(SteamApiMsg::FriendsList(steamid, friends));
        }
        fresh
    }

    fn apply_friendlist_result(
        &mut self,
        lobby: &Lobby,
        player: &Player,
        result: Option<HashSet<SteamID>>,
        observed_at: i64,
    ) {
        let steamid = player.steamid;
        if let Some(friends) = result
            && player
                .steam_info
                .as_ref()
                .is_some_and(|info| info.public_profile)
        {
            match self.save_friends(lobby, steamid, &friends, observed_at) {
                Ok(Some(saved)) => {
                    for &friend in &friends {
                        self.profile_changed(friend);
                    }
                    for friend in saved.removed {
                        self.profile_changed(friend);
                    }
                    self.send(SteamApiMsg::FriendsList(steamid, saved.known));
                    return;
                }
                Err(error) => {
                    log::error!("Failed to save friends for {}: {error}", steamid.to_u64());
                }
                Ok(None) => {}
            }
        }

        // An unavailable list must not change the stored friendships or their freshness.
        if let Ok(mut conn) = self.db.get()
            && let Ok(friends) = queries::get_known_friends(&mut conn, steamid)
        {
            self.send(SteamApiMsg::FriendsList(steamid, friends));
        }
    }

    fn save_friends(
        &self,
        lobby: &Lobby,
        steamid: SteamID,
        friends: &HashSet<SteamID>,
        observed_at: i64,
    ) -> Result<Option<SavedFriendList>, Box<dyn std::error::Error>> {
        let mut conn = self.db.get()?;
        let id = steamid.to_u64() as i64;
        let result = conn.immediate_transaction(|conn| {
            // A summary may have been refreshed after the lobby snapshot was taken.
            if queries::get_account_by_steam_id(conn, id)?.is_some_and(|account| {
                (account.last_updated > 0 && !account.public_profile)
                    || account
                        .friends_fetched
                        .is_some_and(|last| last > observed_at)
            }) {
                return Ok(None);
            }
            let removed = reconcile_friendships(conn, lobby, steamid, friends, observed_at)?;
            queries::update_account_friends_fetched(conn, id, observed_at)?;
            let known = queries::get_known_friends(conn, steamid)?;
            Ok(Some(SavedFriendList { known, removed }))
        });
        if matches!(result, Ok(None)) {
            return Ok(None);
        }
        Ok(self.persisted(steamid, result)?)
    }

    fn fetch_playtimes(
        &mut self,
        lobby: &Lobby,
        mut fetch: impl FnMut(&SteamApi, SteamID) -> Option<u32>,
    ) {
        let players = self.get_players_without_playtime(lobby);
        let current_time = Timestamp::now().as_second();

        for player in players {
            let cached = self.send_cached_playtime(player, current_time);
            if cached == Some(true) {
                continue;
            }

            let steamid = player.steamid;
            log::info!("Fetching playtime for {}", player.name);
            if let Some(minutes) = fetch(&self.steam_api, steamid) {
                self.send(SteamApiMsg::Tf2Playtime(
                    steamid,
                    Tf2PlayMinutes::PlayMinutes(minutes),
                ));
                self.save_playtime(steamid, minutes);
            } else if cached.is_none() {
                self.send(SteamApiMsg::Tf2Playtime(steamid, Tf2PlayMinutes::Unknown));
            }
        }
    }

    /// Sends cached playtime if available and returns whether it is fresh.
    fn send_cached_playtime(&mut self, player: &Player, current_time: i64) -> Option<bool> {
        let mut conn = self.db.get().ok()?;
        let steamid = player.steamid;
        let name = &player.name;
        let id = steamid.to_u64();
        let Ok(Some(record)) = queries::get_playtime(&mut conn, id as i64, Game::Tf2) else {
            log::info!("No playtime found in database for {name}, will fetch from API");
            return None;
        };
        let playtime = match record.play_minutes {
            Some(minutes) => {
                log::info!("Found playtime in database for {name} ({id}): {minutes} minutes");
                Tf2PlayMinutes::PlayMinutes(minutes as u32)
            }
            None => {
                log::info!("Found Unknown playtime in database for {name} ({id})");
                Tf2PlayMinutes::Unknown
            }
        };

        // Older cache entries may lack a fetch timestamp.
        let should_refresh = match queries::get_account_by_steam_id(&mut conn, id as i64) {
            Ok(Some(account)) => match account.playtimes_fetched {
                Some(timestamp) => {
                    let age = current_time - timestamp;
                    let outdated = age > DB_CACHE_TTL_PLAYTIME_SECONDS;
                    log::info!("Playtime timestamp for {name}: age={age}s, outdated={outdated}");
                    outdated
                }
                None => {
                    log::info!("Playtime timestamp for {name} is None, not refreshing");
                    false
                }
            },
            _ => {
                log::info!("No account record for {name}, not refreshing");
                false
            }
        };
        if should_refresh {
            log::info!("Sending outdated cached playtime for {name}, will refresh");
        } else {
            log::info!("Using cached playtime from database for {name}");
        }
        self.send(SteamApiMsg::Tf2Playtime(steamid, playtime));
        Some(!should_refresh)
    }

    fn save_playtime(&self, steamid: SteamID, minutes: u32) {
        let Ok(mut conn) = self.db.get() else {
            return;
        };
        let id = steamid.to_u64();
        let current_time = Timestamp::now().as_second();
        let new_playtime = NewPlaytime {
            steam_id: id as i64,
            game: Game::Tf2,
            play_minutes: Some(i64::from(minutes)),
            last_updated: current_time,
        };

        let result = conn.transaction(|conn| {
            queries::upsert_playtime(conn, new_playtime)?;
            queries::update_account_playtimes_fetched(conn, id as i64, current_time)
        });
        if let Err(error) = self.persisted(steamid, result) {
            log::error!("Failed to persist playtime for {id}: {error}");
        } else {
            log::info!("Updated playtimes_fetched timestamp for {id}");
        }
    }

    fn fetch_steam_bans(
        &mut self,
        lobby: &Lobby,
        fetch: impl FnOnce(&SteamApi, Vec<SteamID>) -> Option<Vec<SteamPlayerBan>>,
    ) {
        let ids: Vec<_> = lobby
            .players
            .iter()
            .filter(|player| player.steam_bans.is_none())
            .map(|player| player.steamid)
            .collect();
        if ids.is_empty() {
            return;
        }

        let mut live: HashMap<_, _> = fetch(&self.steam_api, ids.clone())
            .unwrap_or_default()
            .into_iter()
            .map(|ban| (ban.steamid, ban))
            .collect();
        let current_time = Timestamp::now().as_second();
        for steamid in ids {
            if let Some(ban) = live.remove(&steamid) {
                self.save_steam_bans(&ban, current_time);
                self.send(SteamApiMsg::SteamBans(steamid, ban));
            } else if let Some(ban) = self.cached_steam_bans(steamid) {
                self.send(SteamApiMsg::SteamBans(steamid, ban));
            }
        }
    }

    fn cached_steam_bans(&self, steamid: SteamID) -> Option<SteamPlayerBan> {
        let mut conn = self.db.get().ok()?;
        load_steam_bans(&mut conn, steamid).ok().flatten()
    }

    fn save_steam_bans(&self, ban: &SteamPlayerBan, current_time: i64) {
        let Ok(mut conn) = self.db.get() else {
            return;
        };
        let id = ban.steamid.to_u64() as i64;
        let new_ban = NewSteamBan {
            steam_id: id,
            community_banned: ban.community_banned,
            vac_banned: ban.vac_banned,
            number_of_vac_bans: ban.number_of_vac_bans as i32,
            days_since_last_ban: ban.days_since_last_ban as i32,
            number_of_game_bans: ban.number_of_game_bans as i32,
            economy_ban: "none".into(),
        };
        let result = conn.transaction(|conn| {
            queries::upsert_steam_bans(conn, &new_ban)?;
            queries::update_steam_bans_last_fetched(conn, id, current_time)
        });
        if let Err(error) = self.persisted(ban.steamid, result) {
            log::error!("Failed to persist Steam bans for {id}: {error}");
        }
    }

    fn get_players_without_friends<'a>(&self, lobby: &'a Lobby) -> Vec<&'a Player> {
        lobby
            .players
            .iter()
            .filter(|p| p.friends.is_none())
            .take(NUM_FRIENDS_TO_FETCH)
            .collect()
    }

    fn get_players_without_playtime<'a>(&self, lobby: &'a Lobby) -> Vec<&'a Player> {
        lobby
            .players
            .iter()
            .filter(|p| p.tf2_play_minutes == Tf2PlayMinutes::Loading)
            .take(NUM_PLAYTIMES_TO_FETCH)
            .collect()
    }

    fn get_players_without_account_age<'a>(&self, lobby: &'a Lobby) -> Vec<&'a Player> {
        lobby
            .players
            .iter()
            .filter(|p: &&Player| p.steam_info.is_some())
            .filter(|p: &&Player| p.steam_bans.is_some())
            .filter(|p: &&Player| p.account_age == AccountAge::Private)
            .take(NUM_ACCOUNT_AGES_TO_APPROX)
            .collect()
    }

    fn approximate_account_ages(&mut self, lobby: &Lobby) {
        let players = self.get_players_without_account_age(lobby);
        for player in players {
            self.approximate_account_age(player);
        }
    }

    fn approximate_account_age(&mut self, player: &Player) {
        const NEIGHBORHOOD_SIZE: u64 = 20;

        log::info!(
            "Approximating account age for {} {}",
            player.name,
            player.steamid.to_u64()
        );
        let steamid = player.steamid.to_u64();

        let ids: Vec<SteamID> = (1..NEIGHBORHOOD_SIZE)
            .flat_map(|offset| {
                [
                    SteamID::from_u64(steamid - offset),
                    SteamID::from_u64(steamid + offset),
                ]
            })
            .collect();

        let age = match find_neighbor_account_age(
            player.steamid,
            || self.steam_api.get_player_summaries(ids.clone()),
            || sleep(STEAMAPI_RETRY_DELAY),
        ) {
            Ok(Some((neighbor, age))) => {
                log::info!(
                    "Found a creation date for a neighbor of {}: {}",
                    player.name,
                    neighbor.to_u64()
                );
                AccountAge::Approx(age)
            }
            Ok(None) => {
                log::info!(
                    "No neighbors with a usable creation date found for {}",
                    player.name
                );
                AccountAge::Unknown
            }
            Err(error) => {
                log::error!(
                    "Could not estimate account age for {}. {error}",
                    player.name
                );
                AccountAge::Unknown
            }
        };
        self.send(SteamApiMsg::ApproxAccountAge(player.steamid, age));
    }

    fn fetch_comments(
        &mut self,
        lobby: &Lobby,
        mut fetch: impl FnMut(u64) -> Result<Vec<SteamProfileComment>, CommentsFetchError>,
    ) {
        if self
            .comments_pause
            .is_some_and(|(started, delay)| started.elapsed() < delay)
        {
            return;
        }
        self.comments_pause = None;
        let current_time = Timestamp::now().as_second();
        let mut comments_to_fetch = Vec::new();
        for player in &lobby.players {
            if player.profile_comments.is_none() && !self.send_cached_comments(player, current_time)
            {
                comments_to_fetch.push(player);
            }
        }

        for player in comments_to_fetch
            .into_iter()
            .take(NUM_PROFILE_COMMENTS_TO_FETCH)
        {
            log::info!("Fetching profile comments for {}", player.name);
            let result = fetch(player.steamid.to_u64());
            self.handle_comments_result(player.steamid, result);
            if self.comments_pause.is_some() {
                break;
            }
        }
    }

    /// Marks fresh cached comments complete. The profile panel reads stale comments from the database.
    fn send_cached_comments(&mut self, player: &Player, current_time: i64) -> bool {
        let Ok(mut conn) = self.db.get() else {
            return false;
        };
        let steamid = player.steamid;
        let id = steamid.to_u64() as i64;
        let Ok(comments) = load_cached_comments(&mut conn, id) else {
            return false;
        };
        let recent = queries::get_account_by_steam_id(&mut conn, id)
            .ok()
            .flatten()
            .and_then(|account| account.comments_fetched)
            .is_some_and(|timestamp| current_time - timestamp <= DB_CACHE_TTL_COMMENTS_SECONDS);
        // Refresh comments cached before author thumbnails were available.
        let missing_avatars = comments
            .iter()
            .any(|comment| comment.avatar_thumb.is_empty());
        let fresh = DB_CACHE_TTL_COMMENTS_SECONDS > 0 && recent && !missing_avatars;
        if fresh {
            log::info!("Using cached comments from database for {}", player.name);
            self.report_comments_error(steamid, None);
            self.send(SteamApiMsg::ProfileComments(steamid, comments));
        }
        fresh
    }

    fn handle_comments_result(
        &mut self,
        steamid: SteamID,
        result: Result<Vec<SteamProfileComment>, CommentsFetchError>,
    ) {
        let comments = match result {
            Ok(comments) => comments,
            Err(CommentsFetchError::RateLimited(delay)) => {
                self.comments_pause = Some((Instant::now(), delay));
                log::info!("Steam Community rate limited comment requests for {delay:?}");
                self.report_comments_error(steamid, Some(ProfileCommentsError::RateLimited));
                return;
            }
            Err(error) => {
                let status = match error {
                    CommentsFetchError::PrivateProfile => ProfileCommentsError::PrivateProfile,
                    CommentsFetchError::Request(ref error) => {
                        log::info!("Error fetching comments for {}: {error}", steamid.to_u64());
                        ProfileCommentsError::SteamCommunity
                    }
                    _ => {
                        log::info!("Unexpected Steam comment reply for {}", steamid.to_u64());
                        ProfileCommentsError::SteamCommunity
                    }
                };
                self.report_comments_error(steamid, Some(status));
                self.send_comment_history(steamid);
                return;
            }
        };
        let error = match self.save_comments(steamid, &comments) {
            Ok(history) => {
                self.send(SteamApiMsg::ProfileComments(steamid, history));
                None
            }
            Err(error) => {
                log::error!("Could not save comments for {}: {error}", steamid.to_u64());
                self.send_comment_history(steamid);
                Some(ProfileCommentsError::CacheWrite)
            }
        };
        self.report_comments_error(steamid, error);
    }

    fn send_comment_history(&mut self, steamid: SteamID) {
        if let Ok(mut conn) = self.db.get()
            && let Ok(comments) = load_cached_comments(&mut conn, steamid.to_u64() as i64)
        {
            self.send(SteamApiMsg::ProfileComments(steamid, comments));
        }
    }

    fn report_comments_error(&self, id: SteamID, error: Option<ProfileCommentsError>) {
        self.bus
            .lock()
            .unwrap()
            .profile_events
            .broadcast(ProfileEvent::CommentsError(id, error));
    }

    fn save_comments(
        &self,
        steamid: SteamID,
        comments: &[SteamProfileComment],
    ) -> Result<Vec<SteamProfileComment>, Box<dyn std::error::Error>> {
        let mut conn = self.db.get()?;
        let id = steamid.to_u64() as i64;
        let current_time = Timestamp::now().as_second();
        let result = conn.transaction(|conn| {
            for comment in comments {
                let new_comment = NewComment {
                    steam_id: id,
                    writer_steam_id: comment.steamid.to_u64() as i64,
                    writer_name: comment.name.clone(),
                    writer_avatar_thumb: comment.avatar_thumb.clone(),
                    comment: comment.comment.clone(),
                    created_date: current_time,
                    deleted_date: None,
                };
                queries::insert_comment(conn, new_comment)?;
            }
            queries::update_account_comments_fetched(conn, id, current_time)?;
            load_cached_comments(conn, id)
        });
        Ok(self.persisted(steamid, result)?)
    }
}

fn find_neighbor_account_age(
    target: SteamID,
    mut fetch: impl FnMut() -> Result<Vec<SteamApiPlayer>, reqwest::Error>,
    mut wait_before_retry: impl FnMut(),
) -> Result<Option<(SteamID, Timestamp)>, reqwest::Error> {
    const MAX_ATTEMPTS: usize = 5;
    let mut attempt = 1;
    loop {
        match fetch() {
            Ok(accounts) => return Ok(nearest_neighbor_account_age(target, accounts)),
            Err(error) if attempt < MAX_ATTEMPTS && is_temporary_summary_error(&error) => {
                log::warn!("Could not fetch neighboring Steam accounts. Will retry. {error}");
                wait_before_retry();
                attempt += 1;
            }
            Err(error) => return Err(error),
        }
    }
}

fn nearest_neighbor_account_age(
    target: SteamID,
    accounts: Vec<SteamApiPlayer>,
) -> Option<(SteamID, Timestamp)> {
    accounts
        .into_iter()
        .filter_map(|account| {
            let neighbor = SteamID::parse_steamid64(&account.steamid)?;
            let age = account.get_account_age()?;
            (neighbor != target).then_some((neighbor, age))
        })
        .min_by_key(|(neighbor, _)| {
            let id = neighbor.to_u64();
            (target.to_u64().abs_diff(id), id)
        })
}

fn is_temporary_summary_error(error: &reqwest::Error) -> bool {
    error.is_timeout()
        || error.is_connect()
        || matches!(
            error.status(),
            Some(
                StatusCode::REQUEST_TIMEOUT
                    | StatusCode::TOO_MANY_REQUESTS
                    | StatusCode::INTERNAL_SERVER_ERROR
                    | StatusCode::BAD_GATEWAY
                    | StatusCode::SERVICE_UNAVAILABLE
                    | StatusCode::GATEWAY_TIMEOUT
            )
        )
}

fn account_summary(steamid: SteamID, account: Account) -> PlayerSteamInfo {
    PlayerSteamInfo {
        steamid,
        public_profile: account.public_profile,
        avatar_thumb: account.avatar_thumb_url,
        avatar_full: account.avatar_full_url,
        account_age: account
            .created_date
            .map(|seconds| Timestamp::from_second(seconds).unwrap_or(Timestamp::UNIX_EPOCH)),
    }
}

fn summary_fallback_name(
    conn: &mut SqliteConnection,
    lobby: &Lobby,
    steamid: SteamID,
) -> QueryResult<String> {
    if let Some(account) = queries::get_account_by_steam_id(conn, steamid.to_u64() as i64)?
        && !account.name.trim().is_empty()
        && (account.last_updated > 0 || account.name_from_server)
    {
        return Ok(account.name);
    }
    Ok(lobby
        .get_player(None, Some(steamid))
        .filter(|player| !player.name.trim().is_empty())
        .map_or_else(
            || steamid.to_u64().to_string(),
            |player| player.name.clone(),
        ))
}

fn reconcile_friendships(
    conn: &mut SqliteConnection,
    lobby: &Lobby,
    steamid: SteamID,
    friends: &HashSet<SteamID>,
    observed_at: i64,
) -> QueryResult<Vec<SteamID>> {
    let id = steamid.to_u64() as i64;
    let active = queries::get_friend_ids(conn, steamid, true)?;
    let removed: Vec<_> = active.difference(friends).copied().collect();
    for &friend in &removed {
        queries::record_friendship_removal(conn, id, friend.to_u64() as i64, observed_at)?;
    }
    for &friend in friends {
        let friend_name = lobby
            .get_player(None, Some(friend))
            .filter(|player| !player.name.trim().is_empty())
            .map(|player| player.name.clone())
            .unwrap_or_else(|| String::from("Unknown"));
        queries::upsert_friendship(
            conn,
            NewFriendship {
                steam_id: id,
                friend_steam_id: friend.to_u64() as i64,
                friend_name,
                friend_date: observed_at,
                unfriend_date: None,
            },
        )?;
    }
    Ok(removed)
}

#[cfg(test)]
mod profile_tests {
    use super::*;
    use crate::models::player_profile::{FetchStatus, ProfileEvent, seed_account, test_app};
    use crate::models::steamid::MIN_STEAMID64;

    #[test]
    fn account_age_lookup_uses_the_nearest_usable_neighbor_in_either_response_order() {
        let target = SteamID::from_u64(MIN_STEAMID64 + 100);
        let accounts = [
            (96, Some(1_000_000_000)),
            (102, Some(1_200_000_000)),
            (101, None),
            (100, Some(1_300_000_000)),
            (98, Some(1_100_000_000)),
        ]
        .map(|(offset, date)| {
            serde_json::from_value::<SteamApiPlayer>(serde_json::json!({
                "steamid": (MIN_STEAMID64 + offset).to_string(),
                "communityvisibilitystate": 3,
                "timecreated": date,
            }))
            .unwrap()
        });
        let mut reversed = accounts.clone();
        reversed.reverse();
        let expected = (
            SteamID::from_u64(MIN_STEAMID64 + 98),
            Timestamp::from_second(1_100_000_000).unwrap(),
        );
        for response in [accounts, reversed] {
            let result = find_neighbor_account_age(
                target,
                || Ok(response.to_vec()),
                || panic!("A successful response must not trigger a retry"),
            )
            .unwrap();
            assert_eq!(result, Some(expected));
        }
    }

    #[test]
    fn account_age_lookup_stops_after_a_successful_response_without_dates() {
        let mut requests = 0;
        let age = find_neighbor_account_age(
            SteamID::from_u64(MIN_STEAMID64 + 2),
            || {
                requests += 1;
                let player = serde_json::from_str(
                    r#"{"steamid":"76561197960265729","communityvisibilitystate":3}"#,
                )
                .unwrap();
                Ok(vec![player])
            },
            || panic!("A successful response must not trigger a retry"),
        )
        .unwrap();
        assert_eq!(requests, 1);
        assert!(age.is_none());
    }

    #[test]
    fn account_age_lookup_retries_temporary_errors_and_stops_on_forbidden() {
        let mut responses = [
            "503 Service Unavailable",
            "429 Too Many Requests",
            "403 Forbidden",
        ]
        .into_iter();
        let mut waits = 0;
        let error = find_neighbor_account_age(
            SteamID::from_u64(MIN_STEAMID64 + 2),
            || Err(summary_http_error(responses.next().unwrap())),
            || waits += 1,
        )
        .unwrap_err();
        assert_eq!(error.status(), Some(StatusCode::FORBIDDEN));
        assert_eq!(waits, 2);
    }

    #[test]
    fn account_age_lookup_does_not_wait_after_the_last_attempt() {
        let mut requests = 0;
        let mut waits = 0;
        let error = find_neighbor_account_age(
            SteamID::from_u64(MIN_STEAMID64 + 2),
            || {
                requests += 1;
                Err(summary_http_error("503 Service Unavailable"))
            },
            || waits += 1,
        )
        .unwrap_err();
        assert_eq!(error.status(), Some(StatusCode::SERVICE_UNAVAILABLE));
        assert_eq!(requests, 5);
        assert_eq!(waits, 4);
    }

    fn summary_http_error(status: &str) -> reqwest::Error {
        use std::{
            io::{BufRead, BufReader, Write},
            net::TcpListener,
        };

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        thread::scope(|scope| {
            scope.spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = BufReader::new(&stream);
                let mut line = String::new();
                while request.read_line(&mut line).unwrap() > 0 && line != "\r\n" {
                    line.clear();
                }
                write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                )
                .unwrap();
            });
            reqwest::blocking::Client::builder()
                .no_proxy()
                .timeout(Duration::from_secs(2))
                .build()
                .unwrap()
                .get(format!("http://{address}"))
                .send()
                .unwrap()
                .error_for_status()
                .unwrap_err()
                .without_url()
        })
    }

    #[test]
    fn open_database_profiles_become_fetch_targets_without_becoming_lobby_players() {
        let mut app = test_app();
        let id = SteamID::from_u64(crate::models::steamid::MIN_STEAMID64 + 1);
        seed_account(&app, id, "Offline profile");
        app.open_player_details_window(id);
        app.get_latest_lobby();
        let mut settings = app.app_settings.clone();
        settings.steam_api_key.clear();
        let mut worker = SteamApiThread::new(&settings, &app.bus, &app.db);
        worker.get_latest_lobby(); // No key: must not perform network requests.
        assert!(worker.detail_targets.contains_key(&id));
        assert!(app.shared_lobby.get().players.is_empty());
        worker.send(SteamApiMsg::Tf2Playtime(
            id,
            Tf2PlayMinutes::PlayMinutes(600),
        ));
        assert_eq!(
            worker.detail_targets[&id].tf2_play_minutes,
            Tf2PlayMinutes::PlayMinutes(600)
        );
        assert!(app.shared_lobby.get().players.is_empty());
        app.get_latest_lobby();
        assert_eq!(app.profile_status[&id], FetchStatus::Unavailable);
        app.open_player_details_windows.clear();
        app.get_latest_lobby();
        worker.get_latest_lobby();
        assert!(!worker.detail_targets.contains_key(&id));
    }

    #[test]
    fn a_steam_summary_for_an_uncached_requested_profile_is_saved() {
        let mut app = test_app();
        let id = SteamID::from_u64(MIN_STEAMID64 + 1);
        assert!(app.player_profile(id).unwrap().steam_info.is_none());
        app.open_player_details_window(id);
        app.get_latest_lobby();

        let requested = app.bus.lock().unwrap().profile_requests.clone();
        let mut worker = SteamApiThread::new(&app.app_settings, &app.bus, &app.db);
        worker.sync_profile_requests(&requested);
        let mut lobby = app.shared_lobby.get();
        worker.include_requested_profiles(&mut lobby, &requested);
        assert_eq!(lobby.players[0].steamid, id);
        assert!(!worker.send_cached_summary(&lobby.players[0], Timestamp::now().as_second()));

        worker.apply_live_summary(
            &lobby,
            SteamApiPlayer {
                steamid: id.to_u64().to_string(),
                personaname: "Fetched friend".into(),
                communityvisibilitystate: 3,
                avatar: String::new(),
                avatarfull: String::new(),
                timecreated: Some(50),
            },
        );

        app.get_latest_lobby();
        assert_eq!(app.player_profile(id).unwrap().name, "Fetched friend");
        assert!(app.lobby.players.is_empty());
        let account =
            queries::get_account_by_steam_id(&mut app.db.get().unwrap(), id.to_u64() as i64)
                .unwrap()
                .unwrap();
        assert_eq!(account.name, "Fetched friend");
    }

    #[test]
    fn profile_notifications_follow_successful_database_writes_only() {
        let app = test_app();
        let id = SteamID::from_u64(crate::models::steamid::MIN_STEAMID64 + 1);
        seed_account(&app, id, "Profile");
        let worker = SteamApiThread::new(&app.app_settings, &app.bus, &app.db);
        let mut events = app.bus.lock().unwrap().profile_events.add_rx();
        let mut conn = app.db.get().unwrap();
        worker
            .persisted(
                id,
                queries::update_account_comments_fetched(&mut conn, id.to_u64() as i64, 123),
            )
            .unwrap();
        assert!(matches!(events.try_recv().unwrap(), ProfileEvent::Changed(value) if value == id));
        assert_eq!(
            queries::get_account_by_steam_id(&mut conn, id.to_u64() as i64)
                .unwrap()
                .unwrap()
                .comments_fetched,
            Some(123)
        );
        let failure: diesel::QueryResult<()> = Err(diesel::result::Error::RollbackTransaction);
        assert!(worker.persisted(id, failure).is_err());
        assert!(
            matches!(events.try_recv().unwrap(), ProfileEvent::FetchStatus(value, FetchStatus::CacheWriteFailed) if value == id)
        );
        assert!(events.try_recv().is_err());
    }

    #[test]
    fn summary_cache_skips_placeholders_and_sends_stale_profiles() {
        let app = test_app();
        let steamid = SteamID::from_u64(crate::models::steamid::MIN_STEAMID64 + 1);
        seed_account(&app, steamid, "Placeholder");
        let mut worker = SteamApiThread::new(&app.app_settings, &app.bus, &app.db);
        let mut lobby = app.shared_lobby.get();
        lobby.players.push(Player {
            steamid,
            name: "Lobby player".into(),
            ..Default::default()
        });
        let player = &lobby.players[0];
        let mut messages = app.bus.lock().unwrap().steamapi_bus.add_rx();

        assert!(!worker.send_cached_summary(player, 100));
        assert!(messages.try_recv().is_err());

        worker.apply_live_summary(
            &lobby,
            SteamApiPlayer {
                steamid: steamid.to_u64().to_string(),
                personaname: String::new(),
                communityvisibilitystate: 3,
                avatar: "thumb.png".into(),
                avatarfull: "full.png".into(),
                timecreated: Some(50),
            },
        );
        let account =
            queries::get_account_by_steam_id(&mut app.db.get().unwrap(), steamid.to_u64() as i64)
                .unwrap()
                .unwrap();
        assert_eq!(account.name, "Lobby player");
        let expiry = account.last_updated + DB_CACHE_TTL_ACCOUNT_SECONDS;
        assert!(worker.send_cached_summary(player, expiry));
        assert!(!worker.send_cached_summary(player, expiry + 1));

        for _ in 0..3 {
            let SteamApiMsg::PlayerSummary(summary) = messages.try_recv().unwrap() else {
                panic!("Expected a player summary");
            };
            assert_eq!(summary.steamid, steamid);
            assert!(summary.public_profile);
            assert_eq!(summary.avatar_thumb, "thumb.png");
            assert_eq!(summary.avatar_full, "full.png");
            assert_eq!(
                summary.account_age,
                Some(Timestamp::from_second(50).unwrap())
            );
        }

        worker.apply_live_summary(
            &lobby,
            SteamApiPlayer {
                steamid: steamid.to_u64().to_string(),
                personaname: String::new(),
                communityvisibilitystate: 1,
                avatar: String::new(),
                avatarfull: String::new(),
                timecreated: None,
            },
        );
        let SteamApiMsg::PlayerSummary(summary) = messages.try_recv().unwrap() else {
            panic!("Expected a private player summary");
        };
        assert!(!summary.public_profile);
        assert_eq!(summary.avatar_thumb, "thumb.png");
        assert_eq!(summary.avatar_full, "full.png");
        assert_eq!(summary.account_age.unwrap().as_second(), 50);

        let profile = PlayerProfile::load(&mut app.db.get().unwrap(), steamid).unwrap();
        assert_eq!(profile.name, "Lobby player");
        assert_eq!(profile.steam_info.unwrap().account_age, summary.account_age);
    }

    #[test]
    fn cached_friends_include_reverse_relationships_even_when_stale() {
        let app = test_app();
        let steamid = SteamID::from_u64(crate::models::steamid::MIN_STEAMID64 + 1);
        let friend = SteamID::from_u64(steamid.to_u64() + 1);
        seed_account(&app, steamid, "Profile");
        {
            let mut conn = app.db.get().unwrap();
            queries::upsert_friendship(
                &mut conn,
                NewFriendship {
                    steam_id: friend.to_u64() as i64,
                    friend_steam_id: steamid.to_u64() as i64,
                    friend_name: "Profile".into(),
                    friend_date: 100,
                    unfriend_date: None,
                },
            )
            .unwrap();
            queries::update_account_friends_fetched(&mut conn, steamid.to_u64() as i64, 100)
                .unwrap();
        }
        let mut worker = SteamApiThread::new(&app.app_settings, &app.bus, &app.db);
        let player = Player {
            steamid,
            ..Default::default()
        };
        let mut messages = app.bus.lock().unwrap().steamapi_bus.add_rx();
        let expiry = 100 + DB_CACHE_TTL_FRIENDLIST_SECONDS;

        assert!(worker.send_cached_friends(&player, expiry));
        assert!(!worker.send_cached_friends(&player, expiry + 1));
        worker.apply_friendlist_result(&app.shared_lobby.get(), &player, None, expiry + 1);
        let profile = PlayerProfile::load(&mut app.db.get().unwrap(), steamid).unwrap();
        assert!(profile.friends.unwrap().contains_key(&friend));
        for _ in 0..3 {
            assert!(
                matches!(messages.try_recv().unwrap(), SteamApiMsg::FriendsList(id, friends)
                if id == steamid && friends.len() == 1 && friends.contains_key(&friend))
            );
        }
        let account =
            queries::get_account_by_steam_id(&mut app.db.get().unwrap(), steamid.to_u64() as i64)
                .unwrap()
                .unwrap();
        assert_eq!(account.friends_fetched, Some(100));
    }

    #[test]
    fn complete_public_friendlists_record_removals_and_keep_them_after_readding() {
        use crate::db::schema::{account, friendship_removal};
        use diesel::prelude::*;

        let app = test_app();
        let first = SteamID::from_u64(crate::models::steamid::MIN_STEAMID64 + 1);
        let second = SteamID::from_u64(first.to_u64() + 1);
        let public_player = |steamid| Player {
            steamid,
            steam_info: Some(PlayerSteamInfo {
                steamid,
                public_profile: true,
                avatar_thumb: String::new(),
                avatar_full: String::new(),
                account_age: None,
            }),
            ..Default::default()
        };
        let mut lobby = app.shared_lobby.get();
        lobby.players = vec![public_player(first), public_player(second)];
        let mut worker = SteamApiThread::new(&app.app_settings, &app.bus, &app.db);
        let public = &lobby.players[0];
        let mut private = public.clone();
        private.steam_info.as_mut().unwrap().public_profile = false;
        let first_id = first.to_u64() as i64;
        let history = || {
            friendship_removal::table
                .select(friendship_removal::observed_at)
                .order(friendship_removal::observed_at)
                .load::<i64>(&mut app.db.get().unwrap())
                .unwrap()
        };
        let friendships = |active_only| {
            queries::get_friendships(&mut app.db.get().unwrap(), first_id, active_only).unwrap()
        };

        worker.apply_friendlist_result(&lobby, public, Some(HashSet::from([second])), 100);
        worker.apply_friendlist_result(
            &lobby,
            &lobby.players[1],
            Some(HashSet::from([first])),
            101,
        );
        worker.apply_friendlist_result(&lobby, &private, Some(HashSet::new()), 110);
        worker.apply_friendlist_result(&lobby, public, None, 111);
        diesel::update(account::table.find(first_id))
            .set((
                account::public_profile.eq(false),
                account::last_updated.eq(112),
            ))
            .execute(&mut app.db.get().unwrap())
            .unwrap();
        worker.apply_friendlist_result(&lobby, public, Some(HashSet::new()), 113);
        assert!(history().is_empty());
        assert_eq!(friendships(true).len(), 2);
        diesel::update(account::table.find(first_id))
            .set(account::public_profile.eq(true))
            .execute(&mut app.db.get().unwrap())
            .unwrap();

        let mut messages = app.bus.lock().unwrap().steamapi_bus.add_rx();
        worker.apply_friendlist_result(&lobby, public, Some(HashSet::new()), 120);
        let SteamApiMsg::FriendsList(id, friends) = messages.try_recv().unwrap() else {
            panic!("Expected the list of known friends");
        };
        assert_eq!(id, first);
        assert_eq!(friends.len(), 1);
        assert_eq!(friends[&second].removal_observed_at, Some(120));
        assert!(messages.try_recv().is_err());
        let profile = PlayerProfile::load(&mut app.db.get().unwrap(), first).unwrap();
        assert_eq!(
            profile.friends.unwrap()[&second].removal_observed_at,
            Some(120)
        );
        let mut displayed_lobby = lobby.clone();
        displayed_lobby.players[0].set_known_friends(&friends);
        let graph = crate::tf2::lobby::friendships::Friendships::from_lobby(&displayed_lobby);
        assert!(graph.are_friends(first, second));
        assert!(graph.are_friends(second, first));
        assert!(friendships(true).is_empty());
        assert_eq!(
            friendships(false)
                .iter()
                .map(|row| row.unfriend_date)
                .collect::<Vec<_>>(),
            [Some(120), Some(120)]
        );
        worker.apply_friendlist_result(&lobby, public, Some(HashSet::new()), 121);
        assert_eq!(history(), [120]);

        worker.apply_friendlist_result(&lobby, public, Some(HashSet::from([second])), 130);
        let profile = PlayerProfile::load(&mut app.db.get().unwrap(), first).unwrap();
        assert_eq!(profile.friends.unwrap()[&second].removal_observed_at, None);
        assert_eq!(
            friendships(true)
                .iter()
                .map(|row| row.friend_date)
                .collect::<Vec<_>>(),
            [100, 101]
        );
        assert_eq!(history(), [120]);
        worker.apply_friendlist_result(&lobby, public, Some(HashSet::new()), 140);
        assert_eq!(history(), [120, 140]);
    }

    #[test]
    fn missing_playtime_refresh_preserves_cached_minutes_and_timestamp() {
        let app = test_app();
        let steamid = SteamID::from_u64(crate::models::steamid::MIN_STEAMID64 + 1);
        seed_account(&app, steamid, "Profile");
        let mut worker = SteamApiThread::new(&app.app_settings, &app.bus, &app.db);
        let mut lobby = app.shared_lobby.get();
        lobby.players.push(Player {
            steamid,
            ..Default::default()
        });
        let mut messages = app.bus.lock().unwrap().steamapi_bus.add_rx();
        let fetched_at = 100;
        let expiry = fetched_at + DB_CACHE_TTL_PLAYTIME_SECONDS;

        assert_eq!(worker.send_cached_playtime(&lobby.players[0], expiry), None);
        assert!(messages.try_recv().is_err());

        worker.save_playtime(steamid, 600);
        let id = steamid.to_u64() as i64;
        queries::update_account_playtimes_fetched(&mut app.db.get().unwrap(), id, fetched_at)
            .unwrap();
        assert_eq!(
            worker.send_cached_playtime(&lobby.players[0], expiry),
            Some(true)
        );
        let mut requests = Vec::new();
        worker.fetch_playtimes(&lobby, |_, id| {
            requests.push(id);
            None
        });
        assert_eq!(requests, [steamid]);
        for _ in 0..2 {
            assert!(matches!(
                messages.try_recv().unwrap(),
                SteamApiMsg::Tf2Playtime(id, Tf2PlayMinutes::PlayMinutes(600)) if id == steamid
            ));
        }
        assert!(messages.try_recv().is_err());
        let mut conn = app.db.get().unwrap();
        let account = queries::get_account_by_steam_id(&mut conn, id)
            .unwrap()
            .unwrap();
        assert_eq!(account.playtimes_fetched, Some(fetched_at));
        assert_eq!(
            PlayerProfile::load(&mut conn, steamid).unwrap().playtime,
            Tf2PlayMinutes::PlayMinutes(600)
        );
    }

    #[test]
    fn empty_or_private_comments_keep_saved_history_visible() {
        let app = test_app();
        let steamid = SteamID::from_u64(crate::models::steamid::MIN_STEAMID64 + 1);
        let mut worker = SteamApiThread::new(&app.app_settings, &app.bus, &app.db);
        worker
            .save_comments(
                steamid,
                &[SteamProfileComment {
                    steamid,
                    name: "Author".into(),
                    avatar_thumb: "avatar.png".into(),
                    comment: "Cached comment".into(),
                }],
            )
            .unwrap();
        let mut messages = app.bus.lock().unwrap().steamapi_bus.add_rx();

        for result in [Ok(Vec::new()), Err(CommentsFetchError::PrivateProfile)] {
            worker.handle_comments_result(steamid, result);
            assert!(matches!(
                messages.try_recv().unwrap(),
                SteamApiMsg::ProfileComments(id, comments)
                    if id == steamid && comments.len() == 1 && comments[0].comment == "Cached comment"
            ));
        }
        let mut conn = app.db.get().unwrap();
        assert_eq!(
            load_cached_comments(&mut conn, steamid.to_u64() as i64)
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn omitted_steam_bans_use_the_cache_but_complete_replies_can_update_it() {
        let app = test_app();
        let steamid = SteamID::from_u64(crate::models::steamid::MIN_STEAMID64 + 1);
        let mut worker = SteamApiThread::new(&app.app_settings, &app.bus, &app.db);
        let mut lobby = app.shared_lobby.get();
        lobby.players.push(Player {
            steamid,
            ..Default::default()
        });
        let no_bans = SteamPlayerBan {
            steamid,
            community_banned: false,
            vac_banned: false,
            number_of_vac_bans: 0,
            days_since_last_ban: 0,
            number_of_game_bans: 0,
        };
        worker.save_steam_bans(
            &SteamPlayerBan {
                number_of_game_bans: 1,
                ..no_bans.clone()
            },
            100,
        );
        let mut messages = app.bus.lock().unwrap().steamapi_bus.add_rx();

        for (reply, expected) in [(None, 1), (Some(Vec::new()), 1), (Some(vec![no_bans]), 0)] {
            worker.fetch_steam_bans(&lobby, |_, _| reply);
            assert!(matches!(
                messages.try_recv().unwrap(),
                SteamApiMsg::SteamBans(id, ban)
                    if id == steamid && ban.number_of_game_bans == expected
            ));
            assert_eq!(
                worker
                    .cached_steam_bans(steamid)
                    .unwrap()
                    .number_of_game_bans,
                expected
            );
        }
    }

    #[test]
    fn rate_limit_pauses_all_comment_requests_and_preserves_cached_comments() {
        let app = test_app();
        let first = SteamID::from_u64(crate::models::steamid::MIN_STEAMID64 + 1);
        let second = SteamID::from_u64(first.to_u64() + 1);
        seed_account(&app, first, "First profile");
        seed_account(&app, second, "Second profile");
        let mut worker = SteamApiThread::new(&app.app_settings, &app.bus, &app.db);
        worker
            .save_comments(
                first,
                &[SteamProfileComment {
                    steamid: second,
                    name: "Author".into(),
                    avatar_thumb: "avatar.png".into(),
                    comment: "Cached comment".into(),
                }],
            )
            .unwrap();
        let first_id = first.to_u64() as i64;
        queries::update_account_comments_fetched(&mut app.db.get().unwrap(), first_id, 100)
            .unwrap();
        let mut lobby = app.shared_lobby.get();
        for steamid in [first, second] {
            lobby.players.push(Player {
                steamid,
                ..Default::default()
            });
        }

        let mut messages = app.bus.lock().unwrap().steamapi_bus.add_rx();
        let mut requests = Vec::new();
        let delay = Duration::from_secs(60);
        let mut rate_limited = |id| {
            requests.push(id);
            Err(CommentsFetchError::RateLimited(delay))
        };
        worker.fetch_comments(&lobby, &mut rate_limited);
        worker.fetch_comments(&lobby, &mut rate_limited);
        assert_eq!(requests, [first.to_u64()]);
        assert!(messages.try_recv().is_err());
        {
            let mut conn = app.db.get().unwrap();
            let rows = queries::get_active_comments_for_account(&mut conn, first_id).unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].comment, "Cached comment");
            let account = queries::get_account_by_steam_id(&mut conn, first_id)
                .unwrap()
                .unwrap();
            assert_eq!(account.comments_fetched, Some(100));
        }

        worker.comments_pause = Some((Instant::now(), Duration::ZERO));
        requests.clear();
        worker.fetch_comments(&lobby, |id| {
            requests.push(id);
            Ok(Vec::new())
        });
        assert_eq!(requests, [first.to_u64(), second.to_u64()]);
    }

    #[test]
    fn missing_comment_avatars_trigger_refresh_even_with_a_fresh_timestamp() {
        let app = test_app();
        let steamid = SteamID::from_u64(crate::models::steamid::MIN_STEAMID64 + 1);
        seed_account(&app, steamid, "Profile");
        let mut worker = SteamApiThread::new(&app.app_settings, &app.bus, &app.db);
        let player = Player {
            steamid,
            ..Default::default()
        };
        {
            let mut conn = app.db.get().unwrap();
            queries::update_account_comments_fetched(&mut conn, steamid.to_u64() as i64, 100)
                .unwrap();
        }
        let mut messages = app.bus.lock().unwrap().steamapi_bus.add_rx();
        assert!(worker.send_cached_comments(&player, 100));
        assert!(
            matches!(messages.try_recv().unwrap(), SteamApiMsg::ProfileComments(id, comments)
            if id == steamid && comments.is_empty())
        );

        worker
            .save_comments(
                steamid,
                &[SteamProfileComment {
                    steamid,
                    name: "Profile".into(),
                    avatar_thumb: String::new(),
                    comment: "An older cached comment".into(),
                }],
            )
            .unwrap();
        assert!(!worker.send_cached_comments(&player, Timestamp::now().as_second()));
        assert!(messages.try_recv().is_err());
    }
}
