use crate::models::steamid::SteamID;
use reqwest::StatusCode;
use serde::Deserialize;
use std::{collections::HashSet, io::Read};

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

    let response = reqwest::blocking::get(&url).ok()?;
    parse_friendlist(response.status(), response)
}

fn parse_friendlist(status: StatusCode, body: impl Read) -> Option<HashSet<SteamID>> {
    if status != StatusCode::OK {
        return None;
    }

    serde_json::from_reader::<_, Response>(body)
        .ok()?
        .friendslist
        .friends
        .iter()
        .map(|friend| {
            if friend.relationship != "friend" {
                return None;
            }
            SteamID::parse_steamid64(&friend.steamid)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_complete_success_can_confirm_an_empty_friend_list() {
        let empty = br#"{"friendslist":{"friends":[]}}"#;
        assert_eq!(
            parse_friendlist(StatusCode::OK, empty.as_slice()),
            Some(HashSet::new())
        );
        for status in [
            StatusCode::UNAUTHORIZED,
            StatusCode::PARTIAL_CONTENT,
            StatusCode::INTERNAL_SERVER_ERROR,
        ] {
            assert_eq!(parse_friendlist(status, empty.as_slice()), None);
        }
        for invalid in [
            r#"{"friendslist":{}}"#,
            r#"{"friendslist":{"friends":["#,
            r#"{"friendslist":{"friends":[{"steamid":"invalid","relationship":"friend"}]}}"#,
            r#"{"friendslist":{"friends":[{"steamid":"76561197960265729","relationship":"ignored"}]}}"#,
        ] {
            assert_eq!(parse_friendlist(StatusCode::OK, invalid.as_bytes()), None);
        }
        let full = br#"{"friendslist":{"friends":[{"steamid":"76561197960265729","relationship":"friend"}]}}"#;
        assert_eq!(
            parse_friendlist(StatusCode::OK, full.as_slice()),
            Some(HashSet::from([SteamID::from_u64(76561197960265729)]))
        );
    }
}
