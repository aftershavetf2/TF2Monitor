use crate::models::steamid::SteamID;
use reqwest::{StatusCode, blocking::Client};
use serde::Deserialize;
use std::time::Duration;

#[derive(Clone, Copy, Debug)]
pub(crate) struct MatchStats {
    pub matches: u64,
    pub player: Metrics,
    pub average: Metrics,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Metrics {
    pub kd: Option<f64>,
    pub accuracy: Option<f64>,
    pub crosshair_degrees: Option<f64>,
    pub reaction_ms: Option<f64>,
}

#[derive(Deserialize)]
struct BasicStats {
    per_game: Vec<GameStats>,
    #[serde(default)]
    baseline: Vec<GameStats>,
}

#[derive(Deserialize)]
struct GameStats {
    app_id: u32,
    matches_contributed: u64,
    kills: Option<f64>,
    deaths: Option<f64>,
    aimed_hits: Option<f64>,
    aimed_shots: Option<f64>,
    crosshair_deg_sum: Option<f64>,
    crosshair_samples: Option<f64>,
    ttd_ticks_sum: Option<f64>,
    ttd_samples: Option<f64>,
    tickrate: Option<f64>,
}

impl BasicStats {
    fn tf2(&self) -> Option<MatchStats> {
        const TF2: u32 = 440;
        let player = self
            .per_game
            .iter()
            .find(|stats| stats.app_id == TF2 && stats.matches_contributed > 0)?;
        let average = self
            .baseline
            .iter()
            .find(|stats| stats.app_id == TF2 && stats.matches_contributed > 0)
            .map(|stats| stats.metrics(player.tickrate))
            .unwrap_or_default();

        Some(MatchStats {
            matches: player.matches_contributed,
            player: player.metrics(None),
            average,
        })
    }
}

impl GameStats {
    fn metrics(&self, fallback_tickrate: Option<f64>) -> Metrics {
        let reaction_ticks = ratio(self.ttd_ticks_sum, self.ttd_samples);

        Metrics {
            kd: ratio(self.kills, self.deaths),
            accuracy: ratio(self.aimed_hits, self.aimed_shots).map(|ratio| ratio * 100.0),
            crosshair_degrees: ratio(self.crosshair_deg_sum, self.crosshair_samples),
            // TF2 baselines can omit the tickrate supplied with the player stats.
            reaction_ms: ratio(reaction_ticks, self.tickrate.or(fallback_tickrate))
                .map(|seconds| seconds * 1000.0),
        }
    }
}

fn ratio(numerator: Option<f64>, denominator: Option<f64>) -> Option<f64> {
    let denominator = denominator.filter(|value| *value > 0.0)?;
    Some(numerator? / denominator)
}

pub(crate) fn fetch(steamid: SteamID) -> Result<Option<MatchStats>, reqwest::Error> {
    let url = format!(
        "https://shadefall.net/api/v1/archive/profiles/{}/stats/basic",
        steamid.to_u64()
    );
    let response = Client::builder()
        .timeout(Duration::from_secs(8))
        .build()?
        .get(url)
        .send()?;
    if matches!(
        response.status(),
        StatusCode::NOT_FOUND | StatusCode::NO_CONTENT
    ) {
        return Ok(None);
    }
    let stats: BasicStats = response.error_for_status()?.json()?;
    Ok(stats.tf2())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_tf2_stats_and_handles_missing_samples() {
        let stats: BasicStats = serde_json::from_str(
            r#"{
                "per_game": [
                    {"app_id":730, "matches_contributed":10},
                    {
                        "app_id":440, "matches_contributed":21, "kills":5, "deaths":41,
                        "aimed_hits":17, "aimed_shots":84,
                        "crosshair_deg_sum":632.454, "crosshair_samples":25,
                        "ttd_ticks_sum":54, "ttd_samples":2, "tickrate":66.667
                    }
                ],
                "baseline": [
                    {"app_id":730, "matches_contributed":47},
                    {
                        "app_id":440, "matches_contributed":33025, "deaths":0,
                        "ttd_ticks_sum":75616688, "ttd_samples":2556326
                    }
                ]
            }"#,
        )
        .expect("Shadefall response fixture is valid");
        let stats = stats.tf2().expect("Fixture includes TF2 match stats");
        assert_eq!(stats.matches, 21);
        assert_eq!(
            stats
                .player
                .kd
                .map(|value| format!("{value:.2}"))
                .as_deref(),
            Some("0.12")
        );
        assert_eq!(stats.player.accuracy.map(|value| value.round()), Some(20.0));
        assert_eq!(
            stats.player.crosshair_degrees.map(|value| value.round()),
            Some(25.0)
        );
        assert_eq!(
            stats.player.reaction_ms.map(|value| value.round()),
            Some(405.0)
        );
        assert_eq!(
            stats.average.reaction_ms.map(|value| value.round()),
            Some(444.0)
        );
        assert_eq!(stats.average.kd, None);
        assert_eq!(stats.average.accuracy, None);
    }
}
