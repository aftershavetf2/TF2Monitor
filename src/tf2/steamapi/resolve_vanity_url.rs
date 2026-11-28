use crate::models::steamid::SteamID;
use reqwest::{StatusCode, blocking::Client};
use serde::Deserialize;
use std::time::Duration;

#[derive(Deserialize)]
struct SteamResponse {
    response: VanityResult,
}

#[derive(Deserialize)]
struct VanityResult {
    success: u32,
    steamid: Option<String>,
}

pub fn resolve_vanity_url(key: &str, profile_name: &str) -> Result<SteamID, &'static str> {
    if key.trim().is_empty() {
        return Err(
            "Custom profile links require a Steam Web API key. Enter a Steam ID or a /profiles/ link instead.",
        );
    }

    const REQUEST_FAILED: &str = "Could not reach Steam. Try again.";
    const INVALID_RESPONSE: &str = "Steam returned an unexpected response. Try again.";
    let client = Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|_| REQUEST_FAILED)?;
    let response = client
        .get("https://api.steampowered.com/ISteamUser/ResolveVanityURL/v1/")
        .query(&[("key", key.trim()), ("vanityurl", profile_name)])
        .send()
        .map_err(|_| REQUEST_FAILED)?;
    if matches!(
        response.status(),
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
    ) {
        return Err("Steam rejected the request. Check your Steam Web API key in Settings.");
    }
    let result = response
        .error_for_status()
        .and_then(|response| response.json::<SteamResponse>())
        .map_err(|_| INVALID_RESPONSE)?
        .response;

    match result.success {
        1 => result
            .steamid
            .as_deref()
            .and_then(SteamID::parse_steamid64)
            .ok_or(INVALID_RESPONSE),
        42 => Err("Steam could not find a player for that profile link."),
        _ => Err(INVALID_RESPONSE),
    }
}
