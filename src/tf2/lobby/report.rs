use super::{LobbyChat, Player, Team, player_attribute_description};
use crate::{
    models::{player_markings::MarkingsSnapshot, steamid::SteamID},
    reputation::Reputation,
    tf2::{
        logfile::{LogLine, MatchmakingIds},
        weapon_classes::{CLASS_KILL_LOOKBACK, PlayerClass, infer_player_class},
    },
    tf2bd::{models::PlayerAttribute, player_lists::ListMatches},
};
use jiff::{
    Timestamp,
    tz::{Offset, TimeZone},
};
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet, VecDeque},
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
    // Pair each live chat row with its timeline row until the lobby is cleared.
    chat_rows: Vec<(usize, usize)>,
}

#[derive(Default)]
struct ReportPlayer {
    name: String,
    team: Team,
    kills: u32,
    crit_kills: u32,
    deaths: u32,
    crit_deaths: u32,
    recent_kill_weapons: VecDeque<String>,
    reputation: Option<Reputation>,
}

impl ReportPlayer {
    fn record_kill(&mut self, weapon: &str, crit: bool) {
        self.kills += 1;
        self.crit_kills += u32::from(crit);
        if self.recent_kill_weapons.len() == CLASS_KILL_LOOKBACK {
            self.recent_kill_weapons.pop_front();
        }
        self.recent_kill_weapons.push_back(weapon.to_owned());
    }

    fn record_death(&mut self, crit: bool) {
        self.deaths += 1;
        self.crit_deaths += u32::from(crit);
    }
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
            chat_rows: Vec::new(),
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

    pub fn record_chat(&mut self, at: Timestamp, chat: &LobbyChat, lobby_row: Option<usize>) {
        if let Some(row) = lobby_row {
            self.chat_rows.push((row, self.timeline.len()));
        }
        let dead = if chat.dead { " [Dead]" } else { "" };
        let team = if chat.team { " [Team]" } else { "" };
        let name = one_line(&chat.player_name);
        let message = one_line(&chat.message);
        self.timeline
            .push((at, format!("CHAT{dead}{team} {name}: {message}")));
    }

    pub fn capture_chat_translations(&mut self, chat: &[LobbyChat]) {
        for (lobby_row, timeline_row) in self.chat_rows.drain(..) {
            if let Some(translation) = chat
                .get(lobby_row)
                .and_then(|message| message.translated_message.as_deref())
            {
                let (_, event) = &mut self.timeline[timeline_row];
                event.push_str(&format!(" (Translation: {})", one_line(translation)));
            }
        }
    }

    pub fn record_console(&mut self, at: Timestamp, line: &LogLine) {
        let event = match line {
            LogLine::Kill {
                killer,
                victim,
                weapon,
                crit,
            } => {
                if let Some(player) = self.unique_present_player(killer) {
                    player.record_kill(weapon, *crit);
                }
                if let Some(player) = self.unique_present_player(victim) {
                    player.record_death(*crit);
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
                    player.record_death(false);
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
        let start = zone.to_datetime(self.started_at).strftime("%Y-%m-%d %H%M");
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
        write_unique_report(directory, &format!("{start} {map}"), &content).map(Some)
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
        self.write_report_header(&mut out, ended_at, reason, zone)?;

        let mut players: Vec<_> = self.players.iter().collect();
        players.sort_by_key(|(id, player)| (player.name.as_str(), id.to_u64()));
        write_players(&mut out, &players, ended_at, markings, lists)?;

        self.write_timeline(&mut out, zone)?;
        self.write_scoreboard(&mut out, players)
    }

    fn write_report_header(
        &self,
        out: &mut impl Write,
        ended_at: Timestamp,
        reason: &str,
        zone: &TimeZone,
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
        )
    }

    fn write_timeline(&self, out: &mut impl Write, zone: &TimeZone) -> io::Result<()> {
        writeln!(out, "\nTIMELINE (local time)")?;
        for (at, event) in &self.timeline {
            writeln!(
                out,
                "[{}] {event}",
                zone.to_datetime(*at).strftime("%H:%M:%S")
            )?;
        }

        Ok(())
    }

    fn write_scoreboard(
        &self,
        out: &mut impl Write,
        mut players: Vec<(&SteamID, &ReportPlayer)>,
    ) -> io::Result<()> {
        players.sort_by_key(|(id, player)| {
            (
                Reverse(player.kills),
                player.deaths,
                player.name.as_str(),
                id.to_u64(),
            )
        });
        let rows: Vec<_> = players
            .into_iter()
            .map(|(id, player)| {
                let mut name = one_line(&player.name);
                if !self.present.contains(id) {
                    name.push_str(" (left)");
                }
                (player, name)
            })
            .collect();
        let player_heading = "Player";
        let name_width = rows
            .iter()
            .map(|(_, name)| name.chars().count())
            .max()
            .unwrap_or_default()
            .max(player_heading.len());

        writeln!(out, "\nFINAL SCOREBOARD (observed kills and deaths)")?;
        for (team, title) in [
            (Team::Blue, "BLU"),
            (Team::Red, "RED"),
            (Team::Spec, "Spectators"),
            (Team::Unknown, "Unknown team"),
        ] {
            let mut team_rows = rows
                .iter()
                .filter(|(player, _)| player.team == team)
                .peekable();
            if team_rows.peek().is_none() && matches!(team, Team::Spec | Team::Unknown) {
                continue;
            }
            writeln!(
                out,
                "\n{title}\nKills  Crit Kills  Deaths  Crit Deaths  {player_heading:<name_width$}  Estimated Class"
            )?;
            for (player, name) in team_rows {
                let class =
                    infer_player_class(player.recent_kill_weapons.iter().map(String::as_str))
                        .map_or("Unknown", PlayerClass::name);
                writeln!(
                    out,
                    "{:>5}  {:>10}  {:>6}  {:>11}  {name:<name_width$}  {class}",
                    player.kills, player.crit_kills, player.deaths, player.crit_deaths
                )?;
            }
        }
        Ok(())
    }
}

fn write_players(
    out: &mut impl Write,
    players: &[(&SteamID, &ReportPlayer)],
    ended_at: Timestamp,
    markings: &MarkingsSnapshot,
    lists: &ListMatches,
) -> io::Result<()> {
    writeln!(out, "\nPLAYERS ({})", players.len())?;
    for &(id, player) in players {
        writeln!(
            out,
            "{}  {}",
            one_line(&player.name),
            id.steam_history_url()
        )?;
        write_sourcebans(out, player.reputation.as_ref(), ended_at)?;
        write_tf2bd(out, *id, markings, lists)?;
    }
    Ok(())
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
