use super::{Player, Team, player_attribute_description};
use crate::{
    models::{player_markings::MarkingsSnapshot, steamid::SteamID},
    reputation::Reputation,
    tf2::logfile::{LogLine, MatchmakingIds},
    tf2bd::{models::PlayerAttribute, player_lists::ListMatches},
};
use jiff::{
    Timestamp,
    tz::{Offset, TimeZone},
};
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{self, BufWriter, Write},
    net::SocketAddr,
    path::{Path, PathBuf},
};

pub(super) struct LobbyReport {
    id: String,
    started_at: Timestamp,
    pub map: Option<String>,
    pub server: Option<SocketAddr>,
    pub matchmaking: Option<MatchmakingIds>,
    players: HashMap<SteamID, ReportPlayer>,
    present: HashSet<SteamID>,
    timeline: Vec<(Timestamp, String)>,
}

#[derive(Default)]
struct ReportPlayer {
    name: String,
    team: Team,
    kills: u32,
    deaths: u32,
    reputation: Option<Reputation>,
}

impl LobbyReport {
    pub fn new(id: String, started_at: Timestamp) -> Self {
        Self {
            id,
            started_at,
            map: None,
            server: None,
            matchmaking: None,
            players: HashMap::new(),
            present: HashSet::new(),
            timeline: Vec::new(),
        }
    }

    pub fn observe_roster(&mut self, players: &[Player], at: Timestamp) {
        let mut present = HashSet::new();
        for player in players {
            if !present.insert(player.steamid) {
                continue;
            }
            let entry = self.players.entry(player.steamid).or_default();
            entry.name.clone_from(&player.name);
            if player.team != Team::Unknown {
                entry.team = player.team;
            }
            if !self.present.contains(&player.steamid) {
                self.timeline
                    .push((at, format!("JOIN  {}", one_line(&entry.name))));
            }
        }

        let mut left: Vec<_> = self.present.difference(&present).collect();
        left.sort_by_key(|id| id.to_u64());
        for id in left {
            if let Some(player) = self.players.get(id) {
                self.timeline
                    .push((at, format!("LEAVE {}", one_line(&player.name))));
            }
        }
        self.present = present;
    }

    pub fn record_reputation(&mut self, reputation: &Reputation) {
        if let Some(player) = self.players.get_mut(&reputation.steamid) {
            player.reputation = Some(reputation.clone());
        }
    }

    pub fn record_console(&mut self, at: Timestamp, line: &LogLine) {
        let event = match line {
            LogLine::Chat {
                name,
                message,
                dead,
                team,
            } => {
                let dead = if *dead { " [Dead]" } else { "" };
                let team = if *team { " [Team]" } else { "" };
                format!("CHAT{dead}{team} {}: {}", one_line(name), one_line(message))
            }
            LogLine::Kill {
                killer,
                victim,
                weapon,
                crit,
            } => {
                if let Some(player) = self.unique_present_player(killer) {
                    player.kills += 1;
                }
                if let Some(player) = self.unique_present_player(victim) {
                    player.deaths += 1;
                }
                let crit = if *crit { " (crit)" } else { "" };
                format!(
                    "KILL  {} > {} with {}{crit}",
                    one_line(killer),
                    one_line(victim),
                    one_line(weapon)
                )
            }
            LogLine::Suicide { name } => {
                if let Some(player) = self.unique_present_player(name) {
                    player.deaths += 1;
                }
                format!("DEATH {} died by suicide", one_line(name))
            }
            _ => return,
        };
        self.timeline.push((at, event));
    }

    fn unique_present_player(&mut self, name: &str) -> Option<&mut ReportPlayer> {
        let mut matches = self.present.iter().filter(|id| {
            self.players
                .get(id)
                .is_some_and(|player| player.name == name)
        });
        let id = *matches.next()?;
        if matches.next().is_some() {
            return None;
        }
        self.players.get_mut(&id)
    }

    pub fn save(
        mut self,
        directory: &Path,
        ended_at: Timestamp,
        reason: &str,
        markings: &MarkingsSnapshot,
        lists: &ListMatches,
    ) -> io::Result<Option<PathBuf>> {
        if self.timeline.is_empty() {
            return Ok(None);
        }
        let zone = TimeZone::system();
        self.timeline.sort_by_key(|(at, _)| *at);
        let mut content = Vec::new();
        self.write_report(&mut content, ended_at, reason, &zone, markings, lists)?;
        let date = zone.to_datetime(self.started_at).date();
        let map: String = self
            .map
            .as_deref()
            .unwrap_or("unknown-map")
            .chars()
            .take(120)
            .map(|ch| {
                if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.') {
                    ch
                } else {
                    '_'
                }
            })
            .collect();
        write_unique_report(directory, &format!("{date} {map}"), &content).map(Some)
    }

    fn write_report(
        &self,
        mut out: impl Write,
        ended_at: Timestamp,
        reason: &str,
        zone: &TimeZone,
        markings: &MarkingsSnapshot,
        lists: &ListMatches,
    ) -> io::Result<()> {
        writeln!(out, "Lobby ID: {}", self.id)?;
        writeln!(out, "Map: {}", self.map.as_deref().unwrap_or("Unknown"))?;
        if let Some(server) = self.server {
            writeln!(out, "Server: {server}")?;
        }
        if let Some(ids) = self.matchmaking {
            writeln!(out, "Valve lobby ID: {}", ids.lobby_id)?;
            writeln!(out, "Valve match ID: {}", ids.match_id)?;
        }
        writeln!(
            out,
            "Started: {}",
            self.started_at
                .display_with_offset(zone.to_offset(self.started_at))
        )?;
        writeln!(
            out,
            "Ended: {} ({reason})",
            ended_at.display_with_offset(zone.to_offset(ended_at))
        )?;

        let mut players: Vec<_> = self.players.iter().collect();
        players.sort_by_key(|(id, player)| (player.name.as_str(), id.to_u64()));
        writeln!(out, "\nPLAYERS ({})", players.len())?;
        for &(id, player) in &players {
            writeln!(
                out,
                "{}  {}",
                one_line(&player.name),
                id.steam_history_url()
            )?;
            write_sourcebans(&mut out, player.reputation.as_ref(), ended_at)?;
            write_tf2bd(&mut out, *id, markings, lists)?;
        }

        writeln!(out, "\nTIMELINE (local time)")?;
        for (at, event) in &self.timeline {
            writeln!(
                out,
                "[{}] {event}",
                zone.to_datetime(*at).strftime("%H:%M:%S")
            )?;
        }

        writeln!(out, "\nFINAL SCOREBOARD (observed kills and deaths)")?;
        players.sort_by_key(|(id, player)| {
            (
                Reverse(player.kills),
                player.deaths,
                player.name.as_str(),
                id.to_u64(),
            )
        });
        for (team, title) in [
            (Team::Blue, "BLU"),
            (Team::Red, "RED"),
            (Team::Spec, "Spectators"),
            (Team::Unknown, "Unknown team"),
        ] {
            let mut rows = players
                .iter()
                .filter(|(_, player)| player.team == team)
                .peekable();
            if rows.peek().is_none() && matches!(team, Team::Spec | Team::Unknown) {
                continue;
            }
            writeln!(out, "\n{title}\nKills Deaths  Player")?;
            for &(id, player) in rows {
                let status = if self.present.contains(id) {
                    ""
                } else {
                    " (left)"
                };
                writeln!(
                    out,
                    "{:>5} {:>6}  {}{status}",
                    player.kills,
                    player.deaths,
                    one_line(&player.name)
                )?;
            }
        }
        Ok(())
    }
}

fn write_sourcebans(
    out: &mut impl Write,
    reputation: Option<&Reputation>,
    ended_at: Timestamp,
) -> io::Result<()> {
    let Some(reputation) = reputation.filter(|result| !result.source_bans.is_empty()) else {
        return Ok(());
    };
    let coverage = if reputation.complete {
        ""
    } else {
        " (partial coverage)"
    };
    writeln!(out, "  SourceBans{coverage}:")?;
    let date = Offset::UTC.to_datetime(ended_at).date();
    for ban in &reputation.source_bans {
        writeln!(
            out,
            "    {}: {} [{}; {}]",
            one_line(&ban.source),
            one_line(ban.record.reason.as_deref().unwrap_or("No reason recorded")),
            ban.record.status_on(date),
            ban.record.created_date.as_deref().unwrap_or("date unknown"),
        )?;
    }
    Ok(())
}

fn write_tf2bd(
    out: &mut impl Write,
    id: SteamID,
    markings: &MarkingsSnapshot,
    lists: &ListMatches,
) -> io::Result<()> {
    if let Some(marking) = markings
        .get(&id.to_u64())
        .filter(|marking| !marking.flags.is_empty())
    {
        writeln!(
            out,
            "  TF2BD local markings: {}",
            attributes(&marking.flags)
        )?;
    }
    for (title, url, flags) in lists.sources_for(id) {
        writeln!(
            out,
            "  TF2BD {}: {} ({})",
            one_line(title),
            attributes(&flags),
            one_line(url)
        )?;
    }
    Ok(())
}

fn attributes(flags: &[PlayerAttribute]) -> String {
    flags
        .iter()
        .map(|flag| player_attribute_description(*flag).1)
        .collect::<Vec<_>>()
        .join(", ")
}

fn one_line(value: &str) -> String {
    value
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect()
}

fn write_unique_report(directory: &Path, stem: &str, content: &[u8]) -> io::Result<PathBuf> {
    fs::create_dir_all(directory)?;
    for number in 1.. {
        let name = if number == 1 {
            format!("{stem}.txt")
        } else {
            format!("{stem} ({number}).txt")
        };
        let path = directory.join(name);
        let file = match File::create_new(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        };
        let result = {
            let mut writer = BufWriter::new(file);
            writer.write_all(content).and_then(|()| writer.flush())
        };
        if let Err(error) = result {
            if let Err(cleanup) = fs::remove_file(&path) {
                log::warn!(
                    "Could not remove incomplete lobby report {}: {cleanup}",
                    path.display()
                );
            }
            return Err(error);
        }
        return Ok(path);
    }
    unreachable!("The filename counter cannot exhaust available integers")
}
