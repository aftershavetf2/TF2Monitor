use crate::models::steamid::SteamID;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct Game {
    appid: u32,
    playtime_forever: u32,
}

#[derive(Debug, Deserialize)]
struct Payload {
    games: Vec<Game>,
}

#[derive(Debug, Deserialize)]
struct Envelope {
    response: Payload,
}

pub fn get_tf2_play_minutes(steam_api_key: &str, steamid: SteamID) -> Option<u32> {
    let url = format!(
        "https://api.steampowered.com/IPlayerService/GetRecentlyPlayedGames/v0001/?key={}&steamid={}&count=50&format=json",
        steam_api_key,
        steamid.to_u64()
    );

    let reply = reqwest::blocking::get(&url)
        .and_then(reqwest::blocking::Response::error_for_status)
        .and_then(|response| response.json::<Envelope>())
        .ok()?;
    reply
        .response
        .games
        .into_iter()
        .find(|game| game.appid == 440)
        .map(|game| game.playtime_forever)
}
