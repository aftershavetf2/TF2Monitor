mod chat_translation;
pub mod friendships;
pub mod lobby_thread;
mod report;
pub mod shared_lobby;
mod translator;

use super::steamapi::{SteamPlayerBan, SteamProfileComment};
use crate::{
    models::steamid::SteamID,
    reputation::Reputation,
    tf2bd::models::{PlayerAttribute, PlayerInfo},
};
use friendships::{Friendships, KnownFriend};
use jiff::{Timestamp, tz::TimeZone};
use std::collections::{HashMap, HashSet};

#[derive(Default, Debug, Clone)]
pub struct Lobby {
    pub lobby_id: String,
    pub session_id: u64,
    pub g15_generation: u64,
    pub self_steamid: SteamID,
    pub players: Vec<Player>,
    pub chat: Vec<LobbyChat>,
    pub kill_feed: Vec<LobbyKill>,
    pub friendships: Friendships,
    pub creation_date: Timestamp,

    /// Players who no longer show up in the status command output
    /// or in tf_lobby_debug output. Players are kept in here for 1 minute.
    pub recently_left_players: Vec<Player>,
}

#[derive(Default, Debug, Clone)]
pub struct LobbyKill {
    pub killer: SteamID,
    pub victim: SteamID,
    pub killer_name: String,
    pub victim_name: String,
    pub weapon: String,
    pub crit: bool,
}

#[derive(Default, Debug, Clone)]
pub struct LobbyChat {
    pub steamid: SteamID,

    /// The name of the player who sent the message,
    /// Used when the player has left the lobby.
    pub player_name: String,

    pub message: String,
    pub translated_message: Option<String>,
    pub dead: bool,
    pub team: bool,
}

#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub enum AccountAge {
    /// Steam info is not loaded yet
    #[default]
    Loading,

    /// Steam info has been loaded and the account age is known.
    Loaded(Timestamp),

    /// Steam info has been loaded but the profile is private.
    /// This will trigger an approximation of the account age.
    Private,

    /// Account age has been approximated
    Approx(Timestamp),

    /// Unknown account age, due to private profile and failed approximation
    Unknown,
}

#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub enum Tf2PlayMinutes {
    #[default]
    Loading,

    PlayMinutes(u32),

    /// Unknown playtime
    Unknown,
}

#[derive(Default, Debug, Clone)]
pub struct Player {
    /// The player's ID in the lobby, used when votekicking etc
    pub id: i64,
    pub steamid: SteamID,
    pub name: String,
    pub team: Team,
    pub alive: Option<bool>,
    pub ping_ms: i64,
    pub health: Option<u32>,
    pub kills: u32,
    pub deaths: u32,
    pub crit_kills: u32,
    pub crit_deaths: u32,
    pub kills_with: Vec<PlayerKill>,

    /// The last time the player was seen in the
    /// status or tf_lobby_debug command output.
    pub last_seen: Timestamp,
    pub steam_info: Option<PlayerSteamInfo>,
    pub friends: Option<HashSet<SteamID>>,
    pub former_friends: HashMap<SteamID, i64>,
    pub tf2_play_minutes: Tf2PlayMinutes,
    pub steam_bans: Option<SteamPlayerBan>,
    pub profile_comments: Option<Vec<SteamProfileComment>>,
    pub reputation: Option<Reputation>,

    pub account_age: AccountAge,

    // This is the PlayerFlags(Cheater etc) for the player
    // The String is the source of the flags.
    // The source is filename of the rules file that set the flags.
    pub player_info: Option<PlayerInfo>,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Team {
    #[default]
    Unknown,
    Spec,
    Red,
    Blue,
}

#[derive(Debug, Clone)]
pub struct PlayerKill {
    pub weapon: String,
    pub crit: bool,
}

#[derive(Debug, Clone)]
pub struct PlayerSteamInfo {
    pub steamid: SteamID,
    pub public_profile: bool,
    // pub name: String,
    pub avatar_thumb: String,
    // pub avatarmedium: String,
    pub avatar_full: String,
    pub account_age: Option<Timestamp>,
}

impl Player {
    pub fn set_known_friends(&mut self, friends: &HashMap<SteamID, KnownFriend>) {
        self.friends = Some(friends.keys().copied().collect());
        self.former_friends = friends
            .iter()
            .filter_map(|(&id, friend)| friend.removal_observed_at.map(|at| (id, at)))
            .collect();
    }

    pub fn has_steam_bans(&self) -> Option<String> {
        if let Some(steam_bans) = &self.steam_bans {
            let has_any_bans = steam_bans.community_banned
                || steam_bans.vac_banned
                || steam_bans.number_of_game_bans > 0;
            if has_any_bans {
                let mut reasons = String::new();

                reasons.push_str("Player has bans: \n");
                if steam_bans.vac_banned {
                    reasons.push_str(
                        format!("- VAC banned {} times\n", steam_bans.number_of_vac_bans).as_str(),
                    );
                    reasons.push_str(
                        format!("- {} days since last ban\n", steam_bans.days_since_last_ban)
                            .as_str(),
                    );
                }

                if steam_bans.number_of_game_bans > 0 {
                    reasons.push_str(
                        format!("- Game banned {} times\n", steam_bans.number_of_game_bans)
                            .as_str(),
                    );
                }

                if steam_bans.community_banned {
                    reasons.push_str("- Community banned\n");
                }

                return Some(reasons);
            }
        }

        None
    }

    pub fn has_vac_bans(&self) -> Option<String> {
        if let Some(steam_bans) = &self.steam_bans {
            let has_any_bans = steam_bans.vac_banned;
            if has_any_bans {
                let mut reasons = String::new();

                reasons.push_str("Player has bans: \n");
                if steam_bans.vac_banned {
                    reasons.push_str(
                        format!("- VAC banned {} times\n", steam_bans.number_of_vac_bans).as_str(),
                    );
                    reasons.push_str(
                        format!("- {} days since last ban\n", steam_bans.days_since_last_ban)
                            .as_str(),
                    );
                }

                return Some(reasons);
            }
        }

        None
    }

    pub fn has_game_bans(&self) -> Option<String> {
        if let Some(steam_bans) = &self.steam_bans {
            let has_any_bans = steam_bans.number_of_game_bans > 0;
            if has_any_bans {
                let mut reasons = String::new();

                reasons.push_str("Player has bans: \n");

                if steam_bans.number_of_game_bans > 0 {
                    reasons.push_str(
                        format!("- Game banned {} times\n", steam_bans.number_of_game_bans)
                            .as_str(),
                    );
                }

                return Some(reasons);
            }
        }

        None
    }

    pub fn clear_stats(&mut self) {
        self.kills = 0;
        self.deaths = 0;
        self.crit_kills = 0;
        self.crit_deaths = 0;
        self.kills_with.clear();
    }
}

impl PlayerSteamInfo {
    pub fn get_account_created(&self) -> String {
        let Some(account_age) = self.account_age else {
            return "Unknown".to_string();
        };

        TimeZone::system()
            .to_datetime(account_age)
            .date()
            .to_string()
    }
}

impl Lobby {
    pub fn new(self_steamid: SteamID) -> Self {
        let now = Timestamp::now();
        Self {
            session_id: 0,
            g15_generation: 0,
            lobby_id: TimeZone::system().to_datetime(now).date().to_string(),
            self_steamid,
            players: Vec::new(),
            chat: Vec::new(),
            kill_feed: Vec::new(),
            friendships: Friendships::default(),
            creation_date: now,
            recently_left_players: Vec::new(),
        }
    }

    pub fn get_me(&self) -> Option<&Player> {
        self.get_player(None, Some(self.self_steamid))
    }

    pub fn get_player(&self, name: Option<&str>, steamid: Option<SteamID>) -> Option<&Player> {
        self.players
            .iter()
            .find(|player| Some(player.name.as_str()) == name || Some(player.steamid) == steamid)
    }

    pub fn get_player_mut(
        &mut self,
        name: Option<&str>,
        steamid: Option<SteamID>,
    ) -> Option<&mut Player> {
        self.players
            .iter_mut()
            .find(|player| Some(player.name.as_str()) == name || Some(player.steamid) == steamid)
    }

    fn update_friendships(&mut self) {
        self.friendships = Friendships::from_lobby(self);
    }
}

/// Returns text and tooltip for a player attribute
pub fn player_attribute_description(
    player_attribute: PlayerAttribute,
) -> (&'static str, &'static str) {
    match player_attribute {
        PlayerAttribute::Cool => ("★", "Cool"),
        PlayerAttribute::Cheater => ("C", "Cheater"),
        PlayerAttribute::Bot => ("B", "Bot"),
        PlayerAttribute::Suspicious => ("S", "Suspicious"),
        PlayerAttribute::Toxic => ("T", "Toxic"),
        PlayerAttribute::Exploiter => ("E", "Exploiter"),
    }
}
