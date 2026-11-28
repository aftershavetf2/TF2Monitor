use serde::{Deserialize, Serialize};

#[derive(Default, Debug, Copy, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SteamID(u64);

pub const MIN_STEAMID64: u64 = 76561197960265728;

impl SteamID {
    pub fn parse_steamid64(input: &str) -> Option<Self> {
        let id = input.parse::<u64>().ok()?;
        let range = MIN_STEAMID64..=MIN_STEAMID64 + u64::from(u32::MAX);
        range.contains(&id).then_some(Self(id))
    }

    pub fn parse_steamid3(input: &str) -> Option<Self> {
        let account = input.strip_prefix("[U:1:")?.strip_suffix(']')?;
        Some(Self::from_account_id(account.parse().ok()?))
    }

    pub fn parse_steamid2(input: &str) -> Option<Self> {
        let (universe, rest) = input.split_once(':')?;
        let (parity, half_account) = rest.split_once(':')?;
        if !matches!(universe, "STEAM_0" | "STEAM_1") || !matches!(parity, "0" | "1") {
            return None;
        }
        let half_account = half_account.parse::<u32>().ok()?;
        let account = half_account.checked_mul(2)? + u32::from(parity == "1");
        Some(Self::from_account_id(account))
    }

    fn from_account_id(account: u32) -> Self {
        Self(MIN_STEAMID64 + u64::from(account))
    }

    pub fn from_u64(steamid64: u64) -> Self {
        Self(steamid64)
    }

    pub fn from_u64_string(steamid64: &String) -> Option<Self> {
        if let Ok(steamid64) = steamid64.parse::<u64>() {
            Some(Self::from_u64(steamid64))
        } else {
            log::debug!("Failed to parse SteamID64: '{}'", steamid64);
            None
        }
    }

    pub fn from_steam_id32(steamid32: &str) -> Self {
        if steamid32.starts_with("[U:1:") && steamid32.ends_with(']') {
            let steamid32 = steamid32
                .trim_start_matches("[U:1:")
                .trim_end_matches(']')
                .parse::<u64>()
                .unwrap();

            Self::from_u64(steamid32 + MIN_STEAMID64)
        } else {
            // This shorter form is used by the Steam API in some HTML.
            // See get_steam_comments.rs for an example.
            let steamid32 = steamid32.parse::<u64>().unwrap();
            SteamID::from_u64(steamid32 + MIN_STEAMID64)
        }
    }

    /// Converts a SteamID64 to a SteamID32
    pub fn to_steam_id32(self) -> String {
        format!("[U:1:{}]", self.0 - MIN_STEAMID64)
    }

    #[cfg(test)]
    pub fn to_steam_id(self) -> String {
        let y = self.0 % 2;
        let z = (self.0 - 76561197960265728) / 2;
        format!("STEAM_0:{}:{}", y, z)
    }

    pub fn to_u64(self) -> u64 {
        self.0
    }

    pub fn is_valid(self) -> bool {
        self.0 >= MIN_STEAMID64
    }

    pub fn steam_history_url(&self) -> String {
        format!("https://steamhistory.net/id/{}", self.0)
    }

    // steam://url/SteamIDPage/76561197999984396
    pub fn steam_community_url(&self) -> String {
        format!("https://steamcommunity.com/profiles/{}", self.0)
        // format!("steam://url/SteamIDPage/{}", self.0)
    }

    pub fn rep_tf_url(&self) -> String {
        format!("https://rep.tf/{}", self.0)
    }

    pub fn shadefall_url(&self) -> String {
        format!("https://shadefall.net/archive/{}", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_from_steamdid32() {
        assert_eq!(
            SteamID::from_steam_id32("[U:1:169802]"),
            SteamID::from_u64(76561197960435530)
        );
        assert_eq!(
            SteamID::from_steam_id32("[U:1:34093805]"),
            SteamID::from_u64(76561197994359533)
        );
        assert_eq!(
            SteamID::from_steam_id32("[U:1:1218982957]"),
            SteamID::from_u64(76561199179248685)
        );
    }

    #[test]
    fn test_to_steamdid32() {
        assert_eq!(
            SteamID::from_steam_id32("[U:1:169802]").to_steam_id32(),
            "[U:1:169802]".to_string()
        );
        assert_eq!(
            SteamID::from_steam_id32("[U:1:34093805]").to_steam_id32(),
            "[U:1:34093805]".to_string()
        );
        assert_eq!(
            SteamID::from_steam_id32("[U:1:1218982957]").to_steam_id32(),
            "[U:1:1218982957]".to_string()
        );
    }

    #[test]
    fn test_to_steamd_id() {
        assert_eq!(
            SteamID::from_u64(76561198398458549).to_steam_id(),
            "STEAM_0:1:219096410".to_string()
        );
    }
}
