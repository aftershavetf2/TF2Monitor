use super::{Tf2bdMsg, models::PlayerAttribute, player_lists::SharedMatches};
use crate::config::TF2BD_LOOP_DELAY;
use crate::models::player_markings::PlayerMarkings;
use crate::{
    appbus::{AppBus, AppEventMsg},
    models::{app_settings::AppSettings, steamid::SteamID},
    tf2::lobby::{AccountAge, Lobby, Player, Team, Tf2PlayMinutes, player_attribute_description},
    utils::duration_as_string,
};
use bus::BusReader;
use jiff::{
    Timestamp,
    civil::{Date, DateTime, Time},
    tz::TimeZone,
};
use regex::Regex;
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, LazyLock, Mutex},
    thread::{self, sleep},
    time::{Duration, Instant},
};

const VOTE_PERIOD_SECONDS: u64 = 10;
const PARTY_NOTIFICATION_STEAM_WAIT: Duration = Duration::from_secs(10);

pub fn start(settings: &AppSettings, bus: &Arc<Mutex<AppBus>>) -> thread::JoinHandle<()> {
    let settings = settings.clone();
    let bus = Arc::clone(bus);
    thread::spawn(move || Tf2bdThread::new(&settings, &bus).run())
}

struct Tf2bdThread {
    bus: Arc<Mutex<AppBus>>,
    shared_lobby: crate::tf2::lobby::shared_lobby::SharedLobby,
    app_event_bus_rx: BusReader<AppEventMsg>,

    app_settings: AppSettings,

    markings: Arc<PlayerMarkings>,

    last_lobby_id: String,
    last_vote_time: Instant,

    local_notifications_seen: HashSet<SteamID>,
    tf2bd_matches: SharedMatches,
    tf2bd_notifications_sent: HashSet<SteamID>,
    sourceban_notifications_sent: HashSet<SteamID>,
    pending_party_notifications: HashMap<SteamID, Instant>,
}

impl Tf2bdThread {
    fn new(settings: &AppSettings, bus: &Arc<Mutex<AppBus>>) -> Self {
        let mut events = bus.lock().unwrap();
        Self {
            bus: Arc::clone(bus),
            shared_lobby: events.shared_lobby.clone(),
            app_event_bus_rx: events.app_event_bus.add_rx(),
            tf2bd_matches: events.tf2bd_matches.clone(),
            app_settings: settings.clone(),
            markings: events.markings.clone(),

            last_lobby_id: String::new(),

            last_vote_time: Instant::now(),

            local_notifications_seen: HashSet::new(),
            tf2bd_notifications_sent: HashSet::new(),
            sourceban_notifications_sent: HashSet::new(),
            pending_party_notifications: HashMap::new(),
        }
    }

    pub fn run(&mut self) {
        log::info!("TF2BD background thread started");

        loop {
            self.process_app_event_bus();

            self.apply_rules_to_lobby();
            self.send_notifications();

            self.do_callvotes();

            sleep(TF2BD_LOOP_DELAY);
        }
    }

    fn send(&self, msg: Tf2bdMsg) {
        self.bus.lock().unwrap().tf2bd_bus.broadcast(msg);
    }

    fn process_app_event_bus(&mut self) {
        while let Ok(AppEventMsg::UpdatedSettings(settings)) = self.app_event_bus_rx.try_recv() {
            self.app_settings = settings;
        }
    }

    fn apply_rules_to_lobby(&mut self) {
        let lobby = self.shared_lobby.get();
        for player in &lobby.players {
            let data = self.markings.player_info(player.steamid);
            self.send(Tf2bdMsg::Tf2bdPlayerMarking(player.steamid, data));
        }
    }

    fn do_callvotes(&mut self) {
        if !self.app_settings.kick_cheaters && !self.app_settings.kick_bots {
            return;
        }

        let passed_time = self.last_vote_time.elapsed().as_secs();
        if passed_time < VOTE_PERIOD_SECONDS {
            // log::info!("Not time yet to call a vote");
            return;
        }

        let player_to_kick = self.find_player_to_kick();
        if player_to_kick.is_none() {
            self.last_vote_time = Instant::now();
            log::info!("Found no player to kick");
            return;
        }

        let player_to_kick = player_to_kick.unwrap();

        log::info!("Calling vote to kick player {}", player_to_kick.name);
        let cmd = format!("callvote kick \"{} cheating\"", player_to_kick.id);
        self.bus.lock().unwrap().send_rcon_cmd(cmd.as_str());

        self.last_vote_time = Instant::now();
    }

    fn find_player_to_kick(&self) -> Option<Player> {
        let lobby = self.shared_lobby.get();
        let me = lobby.get_me()?;
        let team = me.team;

        if self.app_settings.kick_bots
            && let Some(bot_to_kick) = self.find_player_in_team(&lobby, team, PlayerAttribute::Bot)
        {
            return Some(bot_to_kick);
        }

        if self.app_settings.kick_cheaters
            && let Some(cheater_to_kick) =
                self.find_player_in_team(&lobby, team, PlayerAttribute::Cheater)
        {
            return Some(cheater_to_kick);
        }

        None
    }

    fn find_player_in_team(
        &self,
        lobby: &Lobby,
        team: Team,
        player_attribute: PlayerAttribute,
    ) -> Option<Player> {
        let candidates: Vec<&Player> = lobby
            .players
            .iter()
            .filter(|player| Self::ok_to_kick(player, team, player_attribute))
            .collect();

        candidates.first().map(|p| (*p).clone())
    }

    fn ok_to_kick(player: &Player, team: Team, player_attribute: PlayerAttribute) -> bool {
        if player.team != team {
            return false;
        }

        if let Some(player_info) = &player.player_info
            && player_info.attributes.contains(&player_attribute)
        {
            return true;
        }

        false
    }

    fn send_notifications(&mut self) {
        let lobby = self.shared_lobby.get();
        if self.last_lobby_id != lobby.lobby_id {
            log::info!("New lobby detected: {}", lobby.lobby_id);
            self.local_notifications_seen.clear();
            self.tf2bd_notifications_sent.clear();
            self.sourceban_notifications_sent.clear();
            self.pending_party_notifications.clear();
            self.last_lobby_id = lobby.lobby_id.clone();
        }

        let matches = self
            .app_settings
            .notify_tf2bd
            .then(|| self.tf2bd_matches.snapshot());

        let markings = self.markings.snapshot();
        for player in &lobby.players {
            let local_flags = if !self.local_notifications_seen.contains(&player.steamid)
                && let Some(info) = markings.get(&player.steamid.to_u64())
                && !info.flags.is_empty()
            {
                let should_notify = info
                    .flags
                    .iter()
                    .any(|attr| self.app_settings.party_notifications_for.contains(attr));
                if !should_notify {
                    self.local_notifications_seen.insert(player.steamid);
                }
                should_notify.then_some(info.flags.as_slice())
            } else {
                None
            };

            let source_matches = if let Some(matches) = &matches
                && !self.tf2bd_notifications_sent.contains(&player.steamid)
            {
                matches
                    .sources_for(player.steamid)
                    .map(|(title, _, attributes)| (title, attributes))
                    .collect::<Vec<_>>()
            } else {
                Vec::new()
            };

            let sourceban_warning = self.sourceban_warning(player);
            let Some(command) = self.prepare_party_notification(
                player,
                local_flags,
                &source_matches,
                sourceban_warning,
            ) else {
                continue;
            };
            self.bus.lock().unwrap().send_rcon_cmd(&command);
        }
    }

    fn prepare_party_notification(
        &mut self,
        player: &Player,
        local_flags: Option<&[PlayerAttribute]>,
        source_matches: &[(&str, Vec<PlayerAttribute>)],
        sourceban_warning: Option<(&str, &str)>,
    ) -> Option<String> {
        if local_flags.is_none() && source_matches.is_empty() && sourceban_warning.is_none() {
            return None;
        }

        let id = player.steamid;
        if !self.app_settings.steam_api_key.is_empty()
            && (matches!(
                player.account_age,
                AccountAge::Loading | AccountAge::Private
            ) || player.tf2_play_minutes == Tf2PlayMinutes::Loading)
        {
            let started = self
                .pending_party_notifications
                .entry(id)
                .or_insert_with(Instant::now);
            if started.elapsed() < PARTY_NOTIFICATION_STEAM_WAIT {
                return None;
            }
        }
        self.pending_party_notifications.remove(&id);
        if local_flags.is_some() {
            self.local_notifications_seen.insert(id);
        }
        if !source_matches.is_empty() {
            self.tf2bd_notifications_sent.insert(id);
        }
        if sourceban_warning.is_some() {
            self.sourceban_notifications_sent.insert(id);
        }
        Some(party_notification(
            player,
            local_flags,
            source_matches,
            sourceban_warning,
        ))
    }

    fn sourceban_warning<'a>(&self, player: &'a Player) -> Option<(&'a str, &'a str)> {
        if !self.app_settings.notify_sourcebans
            || self.sourceban_notifications_sent.contains(&player.steamid)
        {
            return None;
        }
        player.reputation.as_ref()?.first_warning_ban()
    }
}

fn party_notification_player(player: &Player, now: Timestamp, zone: &TimeZone) -> String {
    let age = match player.account_age {
        AccountAge::Loaded(created) => duration_as_string(created, now, zone),
        AccountAge::Approx(created) => format!("~{}", duration_as_string(created, now, zone)),
        AccountAge::Loading | AccountAge::Private | AccountAge::Unknown => "Unknown age".into(),
    };
    let playtime = match player.tf2_play_minutes {
        Tf2PlayMinutes::PlayMinutes(minutes) => format!("{}h TF2", minutes / 60),
        Tf2PlayMinutes::Loading | Tf2PlayMinutes::Unknown => "Unknown TF2 hours".into(),
    };
    format!("{} ({}, {playtime})", player.name, age.trim_end())
}

fn party_notification(
    player: &Player,
    local_flags: Option<&[PlayerAttribute]>,
    source_matches: &[(&str, Vec<PlayerAttribute>)],
    sourceban_warning: Option<(&str, &str)>,
) -> String {
    let player_label = party_notification_player(player, Timestamp::now(), &TimeZone::system());
    let mut message = format!("Player {player_label}");
    if !source_matches.is_empty() {
        let sources = source_matches
            .iter()
            .map(|(title, attributes)| {
                let title = title_without_date(title);
                let labels = attributes
                    .iter()
                    .map(|&attribute| player_attribute_description(attribute).1)
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("{title} ({labels})")
            })
            .collect::<Vec<_>>()
            .join(", ");
        message.push_str(&format!(" matched TF2BD: {sources}"));
    }
    if let Some(flags) = local_flags {
        if !source_matches.is_empty() {
            message.push_str(" and");
        }
        message.push_str(&format!(" is marked as {flags:?}"));
    }
    if let Some((reason, community)) = sourceban_warning {
        if local_flags.is_some() || !source_matches.is_empty() {
            message.push_str(" and");
        }
        message.push_str(&format!(" has SourceBans: {reason} on {community}"));
    }

    // Keep player names, list names, and ban details inside one chat command.
    let message = message.replace(
        |c: char| c.is_control() || matches!(c, '"' | ';' | '\\' | '\u{2028}' | '\u{2029}'),
        " ",
    );
    format!("say_party \"{message}\"")
}

fn title_without_date(title: &str) -> &str {
    match title.rsplit_once(" - ") {
        Some((name, suffix)) if is_list_date_suffix(suffix.trim()) => name,
        _ => title,
    }
}

fn is_list_date_suffix(suffix: &str) -> bool {
    static RFC3339: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"^([0-9]{4}-[0-9]{2}-[0-9]{2})[Tt ]([0-9]{2}:[0-9]{2}:[0-9]{2})(?:\.[0-9]+)?(?:[Zz]|[+-](?:[01][0-9]|2[0-3]):[0-5][0-9])$",
        )
        .unwrap()
    });

    if Date::strptime("%Y-%m-%d", suffix).is_ok() {
        return true;
    }

    // List names can contain more fractional digits than Jiff stores.
    let local_time = match suffix.split_once('.') {
        Some((whole, fraction))
            if !fraction.is_empty() && fraction.bytes().all(|byte| byte.is_ascii_digit()) =>
        {
            whole
        }
        _ => suffix,
    };
    if DateTime::strptime("%Y-%m-%d %H:%M:%S", local_time).is_ok() {
        return true;
    }

    RFC3339.captures(suffix).is_some_and(|parts| {
        Date::strptime("%Y-%m-%d", &parts[1]).is_ok()
            && Time::strptime("%H:%M:%S", &parts[2]).is_ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_strips_supported_dates_and_preserves_other_suffixes() {
        for title in [
            "List A - 2026-11-18",
            "List A - 2026-11-18 11:28:14",
            "List A - 2026-11-18 11:28:14.123",
            "List A - 2026-11-18 11:28:14.123456789012",
            "List A - 2026-11-18T11:28:14.123+01:00",
            "List A - 2026-11-18T11:28:14.123456789012+01:00",
            "List A - 2026-11-18t11:28:14z",
        ] {
            assert_eq!(title_without_date(title), "List A", "{title}");
        }
        for title in [
            "List A - EU",
            "List A - 2026-02-30",
            "List A - 2026-11-18T11:28:14",
            "List A - 2026-11-18T11:28:14+01",
            "List A - 2026-11-18T11:28:14+24:00",
        ] {
            assert_eq!(title_without_date(title), title);
        }
    }

    #[test]
    fn party_notifications_include_matching_attributes_per_list_without_timestamp_suffixes() {
        use PlayerAttribute::{Bot, Cheater, Suspicious};

        let player = Player {
            name: "Example".into(),
            account_age: AccountAge::Loaded(Timestamp::now()),
            tf2_play_minutes: Tf2PlayMinutes::PlayMinutes(7_259),
            ..Player::default()
        };
        assert_eq!(
            party_notification(
                &player,
                None,
                &[
                    ("List A - 2026-11-18 11:28:14", vec![Cheater, Suspicious]),
                    ("List B - EU", vec![Bot]),
                ],
                None,
            ),
            r#"say_party "Player Example (Today, 120h TF2) matched TF2BD: List A (Cheater, Suspicious), List B - EU (Bot)""#,
        );
        assert_eq!(
            party_notification(
                &player,
                Some(&[Bot]),
                &[("List A - 2026-11-18", vec![Cheater])],
                None,
            ),
            r#"say_party "Player Example (Today, 120h TF2) matched TF2BD: List A (Cheater) and is marked as [Bot]""#,
        );
    }

    #[test]
    fn party_notification_keeps_untrusted_names_and_ban_details_inside_the_chat_message() {
        let player = Player {
            name: "Example\";\n".into(),
            ..Player::default()
        };
        assert_eq!(
            party_notification(
                &player,
                None,
                &[("List\\A\r", vec![PlayerAttribute::Bot])],
                Some(("aimbotting\n", "Skial\";")),
            ),
            r#"say_party "Player Example    (Unknown age, Unknown TF2 hours) matched TF2BD: List A  (Bot) and has SourceBans: aimbotting  on Skial  ""#,
        );
    }

    #[test]
    fn sourceban_notification_waits_for_a_warning_and_sends_once_per_lobby() {
        let bus = Arc::new(Mutex::new(AppBus::default()));
        let mut commands = bus.lock().unwrap().rcon_bus.add_rx();
        let mut thread = Tf2bdThread::new(&AppSettings::default(), &bus);
        let steamid = SteamID::from_u64(76561197960265729);
        let mut lobby = thread.shared_lobby.get();
        lobby.players.push(Player {
            steamid,
            name: "Example".into(),
            ..Player::default()
        });
        let mut record = crate::ban_data::tests::ban();
        record.reason = Some("aimbotting".into());
        let reputation = crate::reputation::Reputation {
            steamid,
            source_bans: vec![crate::reputation::SourceBan {
                source: "Skial".into(),
                record,
            }],
            complete: true,
        };
        lobby.players[0].reputation = Some(reputation.clone());
        thread.shared_lobby.set(lobby.clone());
        thread.send_notifications();
        assert!(commands.try_recv().is_err());

        let settings = AppSettings {
            notify_sourcebans: true,
            ..AppSettings::default()
        };
        bus.lock()
            .unwrap()
            .app_event_bus
            .broadcast(AppEventMsg::UpdatedSettings(settings));
        thread.process_app_event_bus();
        lobby.players[0].reputation = None;
        thread.shared_lobby.set(lobby.clone());
        thread.send_notifications();
        assert!(commands.try_recv().is_err());

        lobby.players[0].reputation = Some(reputation);
        thread.shared_lobby.set(lobby.clone());
        thread.send_notifications();
        let expected = r#"say_party "Player Example (Unknown age, Unknown TF2 hours) has SourceBans: aimbotting on Skial""#;
        assert_eq!(commands.try_recv().unwrap(), expected);
        thread.send_notifications();
        assert!(commands.try_recv().is_err());

        lobby.lobby_id = "next lobby".into();
        thread.shared_lobby.set(lobby);
        thread.send_notifications();
        assert_eq!(commands.try_recv().unwrap(), expected);
    }

    #[test]
    fn party_notification_waits_for_steam_details_until_the_deadline() {
        let bus = Arc::new(Mutex::new(AppBus::default()));
        let settings = AppSettings {
            steam_api_key: "test-key".into(),
            ..AppSettings::default()
        };
        let mut thread = Tf2bdThread::new(&settings, &bus);
        let mut player = Player {
            name: "Example".into(),
            ..Player::default()
        };
        let flags = Some([PlayerAttribute::Bot].as_slice());

        assert_eq!(
            thread.prepare_party_notification(&player, flags, &[], None),
            None
        );
        assert!(!thread.local_notifications_seen.contains(&player.steamid));

        player.account_age = AccountAge::Approx(Timestamp::now());
        player.tf2_play_minutes = Tf2PlayMinutes::PlayMinutes(0);
        assert_eq!(
            thread
                .prepare_party_notification(&player, flags, &[], None)
                .as_deref(),
            Some(r#"say_party "Player Example (~Today, 0h TF2) is marked as [Bot]""#),
        );
        assert!(thread.local_notifications_seen.contains(&player.steamid));
        assert!(thread.pending_party_notifications.is_empty());

        player.tf2_play_minutes = Tf2PlayMinutes::Loading;
        thread.pending_party_notifications.insert(
            player.steamid,
            Instant::now() - PARTY_NOTIFICATION_STEAM_WAIT,
        );
        assert_eq!(
            thread
                .prepare_party_notification(&player, None, &[], Some(("aimbotting", "Skial")))
                .as_deref(),
            Some(
                r#"say_party "Player Example (~Today, Unknown TF2 hours) has SourceBans: aimbotting on Skial""#
            ),
        );
        assert!(thread.pending_party_notifications.is_empty());
    }
}
