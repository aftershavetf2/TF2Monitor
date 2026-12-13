use crate::{
    appbus::AppBus,
    ban_data::{self, models::ExportBan, storage},
    models::{player_profile::ProfileEvent, steamid::SteamID},
    tf2::{lobby::Player, steamapi::SteamApiMsg},
    utils::utc_today,
};
use diesel::{Connection, SqliteConnection};
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

pub mod etf2l;

#[derive(Debug, Clone)]
pub struct SourceBan {
    pub source: String,
    pub record: ExportBan,
}

#[derive(Debug, Clone)]
pub struct Reputation {
    pub steamid: SteamID,
    pub source_bans: Vec<SourceBan>,
    pub complete: bool,
}

const SOURCEBAN_CHEATING_KEYWORDS: &[&str] = &[
    "smac",
    "aimbot",
    "cheat",
    "hack",
    "wallhack",
    "speedhack",
    "triggerbot",
];

fn contains_cheating_keyword(lower_reason: &str) -> bool {
    SOURCEBAN_CHEATING_KEYWORDS
        .iter()
        .any(|keyword| lower_reason.contains(keyword))
}

impl Reputation {
    pub fn has_cheating_ban(&self) -> bool {
        self.source_bans.iter().any(|ban| {
            ban.record
                .reason
                .as_deref()
                .is_some_and(|reason| contains_cheating_keyword(&reason.to_ascii_lowercase()))
        })
    }

    pub fn has_warning_ban(&self) -> bool {
        self.first_warning_ban().is_some()
    }

    /// Return the recorded reason and community for the first match in the ban history.
    pub fn first_warning_ban(&self) -> Option<(&str, &str)> {
        self.source_bans.iter().find_map(|ban| {
            let reason = ban.record.reason.as_deref()?;
            let lower_reason = reason.to_ascii_lowercase();
            (contains_cheating_keyword(&lower_reason) || lower_reason.contains("crash"))
                .then_some((reason, ban.source.as_str()))
        })
    }
}

fn lookup(conn: &mut SqliteConnection, steamid: SteamID) -> ban_data::Result<Option<Reputation>> {
    conn.transaction::<_, Box<dyn std::error::Error + Send + Sync>, _>(|conn| {
        let Some(complete) = storage::coverage(conn)? else {
            return Ok(None);
        };
        let source_bans = storage::lookup(conn, steamid.to_u64() as i64)?
            .into_iter()
            .map(|row| {
                Ok(SourceBan {
                    source: row.source,
                    record: serde_json::from_str(&row.record)?,
                })
            })
            .collect::<ban_data::Result<Vec<_>>>()?;
        Ok(Some(Reputation {
            steamid,
            source_bans,
            complete,
        }))
    })
}

/// Local lookups run independently of network checks and imports.
pub fn start(
    bus: &Arc<Mutex<AppBus>>,
    path: PathBuf,
    control: ban_data::Control,
) -> ban_data::Result<()> {
    let bus = Arc::clone(bus);
    let lobby = bus.lock().unwrap().shared_lobby.clone();
    let mut conn = storage::open(&path)?;
    std::thread::Builder::new()
        .name("community-reputation".into())
        .spawn(move || {
            let mut sent = HashSet::new();
            let mut generation = (control.revision(), utc_today());
            loop {
                let current = (control.revision(), utc_today());
                if current != generation {
                    sent.clear();
                    generation = current;
                }
                refresh_reputations(&bus, &mut conn, &lobby.get().players, &mut sent);
                std::thread::sleep(Duration::from_millis(500));
            }
        })?;
    Ok(())
}

fn refresh_reputations(
    bus: &Mutex<AppBus>,
    conn: &mut SqliteConnection,
    players: &[Player],
    sent: &mut HashSet<SteamID>,
) {
    let requested = bus.lock().unwrap().profile_requests.clone();
    let present: HashSet<_> = players
        .iter()
        .map(|player| player.steamid)
        .chain(requested)
        .collect();
    sent.retain(|steamid| present.contains(steamid));
    for steamid in present {
        if sent.contains(&steamid)
            && players
                .iter()
                .find(|player| player.steamid == steamid)
                .is_none_or(|player| player.reputation.is_some())
        {
            continue;
        }
        match lookup(conn, steamid) {
            Ok(Some(reputation)) => {
                let mut bus = bus.lock().unwrap();
                bus.profile_events
                    .broadcast(ProfileEvent::Reputation(reputation.clone()));
                bus.steamapi_bus
                    .broadcast(SteamApiMsg::Reputation(reputation));
                sent.insert(steamid);
            }
            Ok(None) => {}
            Err(error) => log::warn!("Local ban lookup failed: {error}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ban_data::tests::{ban, community};

    #[test]
    fn refresh_resends_reputation_when_a_requested_player_joins() {
        let mut conn = storage::open(std::path::Path::new(":memory:")).unwrap();
        let record = ban();
        let steamid = SteamID::from_u64(record.steam_id().unwrap() as u64);
        storage::expect_communities(&mut conn, &[community()]).unwrap();
        storage::import(&mut conn, &community(), &[record]).unwrap();

        let mut bus = AppBus::default();
        bus.profile_requests.insert(steamid);
        let mut profiles = bus.profile_events.add_rx();
        let mut lobby_updates = bus.steamapi_bus.add_rx();
        let bus = Mutex::new(bus);
        let mut sent = HashSet::new();
        let mut players = Vec::new();

        refresh_reputations(&bus, &mut conn, &players, &mut sent);
        assert!(matches!(
            profiles.try_recv().unwrap(),
            ProfileEvent::Reputation(reputation) if reputation.steamid == steamid
        ));
        assert!(matches!(
            lobby_updates.try_recv().unwrap(),
            SteamApiMsg::Reputation(reputation) if reputation.steamid == steamid
        ));
        refresh_reputations(&bus, &mut conn, &players, &mut sent);
        assert!(profiles.try_recv().is_err());
        assert!(lobby_updates.try_recv().is_err());

        players.push(Player {
            steamid,
            ..Default::default()
        });
        refresh_reputations(&bus, &mut conn, &players, &mut sent);
        assert!(matches!(
            profiles.try_recv().unwrap(),
            ProfileEvent::Reputation(reputation) if reputation.steamid == steamid
        ));
        let SteamApiMsg::Reputation(reputation) = lobby_updates.try_recv().unwrap() else {
            panic!("Expected reputation for the player who joined");
        };
        assert_eq!(reputation.steamid, steamid);
        players[0].reputation = Some(reputation);
        refresh_reputations(&bus, &mut conn, &players, &mut sent);
        assert!(profiles.try_recv().is_err());
        assert!(lobby_updates.try_recv().is_err());
    }

    #[test]
    fn warning_keywords_match_any_ban_reason_case_insensitively_including_history() {
        let mut reputation = Reputation {
            steamid: SteamID::from_u64(76561197960265729),
            source_bans: vec![],
            complete: true,
        };
        assert!(!reputation.has_warning_ban());
        let mut record = ban();
        record.reason = Some("Spam".into());
        reputation.source_bans.push(SourceBan {
            source: "SMAC community".into(),
            record,
        });
        assert!(!reputation.has_warning_ban()); // Match reasons, not community names.
        let mut historical = ban();
        historical.expires_at = Some("2020-01-01".into());
        historical.removed_at = Some("2020-01-01".into());
        reputation.source_bans.push(SourceBan {
            source: "Example".into(),
            record: historical,
        });
        for reason in [
            "SMAC 0.8 detection",
            "Suspected AiMbOt",
            "Cheating",
            "Hacking",
            "Wallhack",
            "Speedhack",
            "Triggerbot",
        ] {
            reputation.source_bans[1].record.reason = Some(reason.into());
            assert_eq!(reputation.first_warning_ban(), Some((reason, "Example")));
            assert!(reputation.has_cheating_ban());
        }
        let crash_reason = "Server CrAsH attempt";
        reputation.source_bans[1].record.reason = Some(crash_reason.into());
        assert_eq!(
            reputation.first_warning_ban(),
            Some((crash_reason, "Example"))
        );
        assert!(!reputation.has_cheating_ban());
        for reason in [None, Some(""), Some("Spam"), Some("Map EXPLOITing")] {
            reputation.source_bans[1].record.reason = reason.map(str::to_owned);
            assert!(!reputation.has_warning_ban());
            assert!(!reputation.has_cheating_ban());
        }
    }

    #[test]
    fn local_lookup_keeps_active_expired_and_removed_bans() {
        let mut conn = storage::open(std::path::Path::new(":memory:")).unwrap();
        let mut record = ban();
        let steamid = SteamID::from_u64(record.steam_id().unwrap() as u64);
        assert!(lookup(&mut conn, steamid).unwrap().is_none());
        storage::expect_communities(&mut conn, &[community()]).unwrap();
        storage::import(&mut conn, &community(), &[record.clone()]).unwrap();
        let rep = lookup(&mut conn, steamid).unwrap().unwrap();
        assert!(!rep.source_bans.is_empty());
        assert!(rep.complete);
        record.expires_at = Some("2020-01-01".into());
        storage::import(&mut conn, &community(), &[record.clone()]).unwrap();
        let rep = lookup(&mut conn, steamid).unwrap().unwrap();
        assert_eq!(rep.source_bans.len(), 1);
        assert_eq!(
            rep.source_bans[0].record.expires_at.as_deref(),
            Some("2020-01-01")
        );
        record.removed_at = Some("2026-11-01".into());
        storage::import(&mut conn, &community(), &[record]).unwrap();
        let rep = lookup(&mut conn, steamid).unwrap().unwrap();
        assert_eq!(rep.source_bans.len(), 1);
        let empty = lookup(&mut conn, SteamID::from_u64(76561197960265730))
            .unwrap()
            .unwrap();
        assert!(empty.source_bans.is_empty());
    }
}
