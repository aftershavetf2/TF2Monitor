use crate::models::steamid::SteamID;
use serde::Deserialize;
use std::collections::HashSet;

#[derive(Debug, Deserialize)]
struct FriendInfo {
    steamid: String,
    relationship: String,
}

#[derive(Debug, Deserialize)]
struct FriendsObject {
    friends: Vec<FriendInfo>,
}

#[derive(Debug, Deserialize)]
struct Response {
    friendslist: FriendsObject,
}

/// Fetches the friends list of a SteamID
/// If there's some error, None is returned
/// Otherwise a list of SteamIDs is returned, possible an empty list
pub fn get_friendlist(steam_api_key: &str, steamid: SteamID) -> Option<HashSet<SteamID>> {
    let url = format!(
        "https://api.steampowered.com/ISteamUser/GetFriendList/v0001/?key={}&steamid={}&relationship=friend",
        steam_api_key,
        steamid.to_u64()
    );

    let response = reqwest::blocking::get(&url)
        .and_then(reqwest::blocking::Response::error_for_status)
        .and_then(|response| response.json::<Response>())
        .ok()?;
    response
        .friendslist
        .friends
        .iter()
        .filter(|friend| friend.relationship == "friend")
        .map(|friend| SteamID::parse_steamid64(&friend.steamid))
        .collect()
}
