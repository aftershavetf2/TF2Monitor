use super::{ConsoleEvent, LogLine, MatchmakingIds};
use jiff::{Timestamp, civil::DateTime, tz::TimeZone};
use regex::Regex;

pub struct LogLineParser {
    timestamped_line_rx: Regex,
    killed_rx: Regex,
    suicided_rx: Regex,
    chat_rx: Regex,
    differing_lobby_rx: Regex,
    map_loaded_rx: Regex,
}

impl Default for LogLineParser {
    fn default() -> Self {
        Self::new()
    }
}

impl LogLineParser {
    pub fn new() -> Self {
        Self {
            timestamped_line_rx: Regex::new(r"^\d{2}/\d{2}/\d{4} - \d{2}:\d{2}:\d{2}: ").unwrap(),
            killed_rx: Regex::new(r"^(.+?) killed (.+) with (.+?)(\.|\. \(crit\))$").unwrap(),
            suicided_rx: Regex::new(r"^(.+?) suicided.$").unwrap(),
            chat_rx: Regex::new(r"^(.+?) :  (.+)$").unwrap(),

            differing_lobby_rx: Regex::new(concat!(
                r"^Differing lobby received\. Lobby: \[A:1:\d+:\d+\]/Match(\d+)/Lobby(\d+)",
                r" CurrentlyAssigned: (?:\[A:1:\d+:\d+\]|\[I:0:0\])/Match\d+/Lobby\d+",
                r"(?: ConnectedToMatchServer: [01] HasLobby: [01] AssignedMatchEnded: [01])?$",
            ))
            .unwrap(),
            map_loaded_rx: Regex::new(r"^Map: ([A-Za-z0-9_./-]+)$").unwrap(),
        }
    }

    pub fn parse_event(&self, line: &str) -> Option<ConsoleEvent> {
        let (prefix, body) = self
            .timestamped_line_rx
            .find(line)
            .map_or(("", line), |prefix| line.split_at(prefix.end()));
        let line = self.parse_body(body)?;
        let at = prefix
            .strip_suffix(": ")
            .and_then(|value| DateTime::strptime("%m/%d/%Y - %H:%M:%S", value).ok())
            .and_then(|local| TimeZone::system().to_timestamp(local).ok())
            .unwrap_or_else(Timestamp::now);
        Some(ConsoleEvent { at, line })
    }

    #[cfg(test)]
    pub fn parse_line(&self, line: &str) -> Option<LogLine> {
        self.parse_event(line).map(|event| event.line)
    }

    fn parse_body(&self, line: &str) -> Option<LogLine> {
        let logobj = self.parse_killed_line(line);
        if logobj.is_some() {
            return logobj;
        }

        let logobj = self.parse_lobby_status_line(line);
        if logobj.is_some() {
            return logobj;
        }

        let logobj = self.parse_chat_line(line);
        if logobj.is_some() {
            return logobj;
        }

        let logobj = self.parse_suicided_line(line);
        if logobj.is_some() {
            return logobj;
        }

        None
    }

    pub fn parse_killed_line(&self, line: &str) -> Option<LogLine> {
        let caps = self.killed_rx.captures(line);

        match caps {
            Some(caps) => {
                let killer = caps.get(1).unwrap().as_str().to_string();
                let victim = caps.get(2).unwrap().as_str().to_string();
                let weapon = caps.get(3).unwrap().as_str().to_string();
                let crit = caps.get(4).unwrap().as_str().ends_with(". (crit)");

                Some(LogLine::Kill {
                    killer,
                    victim,
                    weapon,
                    crit,
                })
            }
            None => None,
        }
    }

    pub fn parse_suicided_line(&self, line: &str) -> Option<LogLine> {
        let caps = self.suicided_rx.captures(line);

        match caps {
            Some(caps) => {
                let name = caps.get(1).unwrap().as_str().to_string();
                Some(LogLine::Suicide { name })
            }
            None => None,
        }
    }

    pub fn parse_lobby_status_line(&self, line: &str) -> Option<LogLine> {
        if line == "Lobby created" {
            return Some(LogLine::LobbyCreated);
        }

        if line == "Lobby destroyed" {
            return Some(LogLine::LobbyDestroyed);
        }

        if let Some(ids) = self.differing_lobby_rx.captures(line) {
            return Some(LogLine::MatchmakingAssigned(MatchmakingIds {
                match_id: ids[1].parse().ok()?,
                lobby_id: ids[2].parse().ok()?,
            }));
        }

        if let Some(map) = self.map_loaded_rx.captures(line) {
            return Some(LogLine::MapLoaded(map[1].to_string()));
        }

        if let Some(address) = line.strip_prefix("Connected to ") {
            return address
                .trim_end_matches('.')
                .parse()
                .ok()
                .map(LogLine::Connected);
        }

        if line == "Disconnect by user."
            || line == "Disconnected."
            || line == "Disconnected from server."
            || line.starts_with("Disconnect: ")
        {
            return Some(LogLine::Disconnected);
        }

        None
    }

    pub fn parse_chat_line(&self, line: &str) -> Option<LogLine> {
        let caps = self.chat_rx.captures(line);
        match caps {
            Some(caps) => {
                let mut dead = false;
                let mut team = false;

                let mut name = caps.get(1).unwrap().as_str().to_string();
                let message = caps.get(2).unwrap().as_str().to_string();

                if name.starts_with("*DEAD*(TEAM) ") {
                    name = name.trim_start_matches("*DEAD*(TEAM) ").to_string();
                    dead = true;
                    team = true;
                } else if name.starts_with("*DEAD* ") {
                    name = name.trim_start_matches("*DEAD* ").to_string();
                    dead = true;
                } else if name.starts_with("(TEAM) ") {
                    name = name.trim_start_matches("(TEAM) ").to_string();
                    team = true;
                }

                Some(LogLine::Chat {
                    name,
                    message,
                    dead,
                    team,
                })
            }
            None => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_kill_line() {
        let parser = LogLineParser::default();

        let line = "Player1 killed Player2 with iron_bomber. (crit)";
        let result = parser.parse_line(line).unwrap();
        assert_eq!(
            result,
            LogLine::Kill {
                killer: "Player1".to_string(),
                victim: "Player2".to_string(),
                weapon: "iron_bomber".to_string(),
                crit: true,
            }
        );

        let line = "Player1 killed Player2 with iron_bomber.";
        let result = parser.parse_line(line).unwrap();
        assert_eq!(
            result,
            LogLine::Kill {
                killer: "Player1".to_string(),
                victim: "Player2".to_string(),
                weapon: "iron_bomber".to_string(),
                crit: false,
            }
        );

        let line = "1Pleaseburger killed used to facetime with your mom with obj_sentrygun3.";
        let result = parser.parse_line(line).unwrap();
        assert_eq!(
            result,
            LogLine::Kill {
                killer: "1Pleaseburger".to_string(),
                victim: "used to facetime with your mom".to_string(),
                weapon: "obj_sentrygun3".to_string(),
                crit: false,
            }
        );

        let line = "used to facetime with your mom killed used to facetime with your mom with obj_sentrygun3.";
        let result = parser.parse_line(line).unwrap();
        assert_eq!(
            result,
            LogLine::Kill {
                killer: "used to facetime with your mom".to_string(),
                victim: "used to facetime with your mom".to_string(),
                weapon: "obj_sentrygun3".to_string(),
                crit: false,
            }
        );
    }

    #[test]
    fn test_parse_suicided_line() {
        let parser = LogLineParser::default();

        let line = "Player1 suicided.";
        let result = parser.parse_line(line).unwrap();
        assert_eq!(
            result,
            LogLine::Suicide {
                name: "Player1".to_string(),
            }
        );
    }

    #[test]
    fn test_parse_lobby_status_line() {
        let parser = LogLineParser::default();

        let line = r#"Lobby created"#;
        let result = parser.parse_line(line).unwrap();
        assert_eq!(result, LogLine::LobbyCreated);

        let line = r#"Lobby destroyed"#;
        let result = parser.parse_line(line).unwrap();
        assert_eq!(result, LogLine::LobbyDestroyed);
    }

    #[test]
    fn test_parse_chat_line() {
        let parser = LogLineParser::default();

        let line = "Player1 :  hello";
        let result = parser.parse_line(line).unwrap();
        assert_eq!(
            result,
            LogLine::Chat {
                name: "Player1".to_string(),
                message: "hello".to_string(),
                dead: false,
                team: false,
            }
        );

        let line = "(TEAM) Player1 :  hello again";
        let result = parser.parse_line(line).unwrap();
        assert_eq!(
            result,
            LogLine::Chat {
                name: "Player1".to_string(),
                message: "hello again".to_string(),
                dead: false,
                team: true,
            }
        );

        let line = "*DEAD* Player1 :  hello dead";
        let result = parser.parse_line(line).unwrap();
        assert_eq!(
            result,
            LogLine::Chat {
                name: "Player1".to_string(),
                message: "hello dead".to_string(),
                dead: true,
                team: false,
            }
        );

        let line = "*DEAD*(TEAM) Player1 :  hello again dead";
        let result = parser.parse_line(line).unwrap();
        assert_eq!(
            result,
            LogLine::Chat {
                name: "Player1".to_string(),
                message: "hello again dead".to_string(),
                dead: true,
                team: true,
            }
        );
    }

    #[test]
    fn test_lines_with_timestamp_are_stripped() {
        let parser = LogLineParser::default();

        let line = "05/08/2024 - 13:30:42: Player1 suicided.";
        let result = parser.parse_line(line).unwrap();
        assert_eq!(
            result,
            LogLine::Suicide {
                name: "Player1".to_string()
            }
        );
    }

    #[test]
    fn test_parse_order() {
        let parser = LogLineParser::default();

        let line = r#"Player1 suicided."#;
        let result = parser.parse_line(line).unwrap();
        assert_eq!(
            result,
            LogLine::Suicide {
                name: "Player1".to_string()
            }
        );

        let line = r#"Player1 :  suicided."#;
        let result = parser.parse_line(line).unwrap();
        assert_eq!(
            result,
            LogLine::Chat {
                name: "Player1".to_string(),
                message: "suicided.".to_string(),
                dead: false,
                team: false
            }
        );
    }

    // Differing lobby received. Lobby: [A:1:3982432273:50775]/Match117694416/Lobby713780413559521 CurrentlyAssigned: [A:1:3982432273:50775]/Match117693976/Lobby713780413559521
    #[test]
    fn test_new_lobby() {
        let parser = LogLineParser::default();

        let line = "Differing lobby received. Lobby: [A:1:3982432273:50775]/Match117694416/Lobby713780413559521 CurrentlyAssigned: [A:1:3982432273:50775]/Match117693976/Lobby713780413559521";
        let result = parser.parse_line(line).unwrap();
        assert_eq!(
            result,
            LogLine::MatchmakingAssigned(MatchmakingIds {
                match_id: 117694416,
                lobby_id: 713780413559521
            })
        );

        let line = concat!(
            "11/19/2026 - 18:00:00: Differing lobby received. ",
            "Lobby: [A:1:123:456]/Match2/Lobby3 CurrentlyAssigned: [I:0:0]/Match0/Lobby0 ",
            "ConnectedToMatchServer: 0 HasLobby: 1 AssignedMatchEnded: 0",
        );
        assert_eq!(
            parser.parse_line(line),
            Some(LogLine::MatchmakingAssigned(MatchmakingIds {
                match_id: 2,
                lobby_id: 3
            }))
        );
    }

    #[test]
    fn recognizes_map_loads_and_ignores_status_map_lines() {
        let parser = LogLineParser::default();
        assert_eq!(
            parser.parse_line("Map: pl_badwater"),
            Some(LogLine::MapLoaded("pl_badwater".into()))
        );
        assert_eq!(
            parser.parse_line("11/19/2026 - 18:00:00: Map: workshop/pl_example.ugc123"),
            Some(LogLine::MapLoaded("workshop/pl_example.ugc123".into())),
        );
        assert_eq!(
            parser.parse_line("map     : pl_badwater at: 0 x, 0 y, 0 z"),
            None
        );
    }

    #[test]
    fn preserves_timestamps_and_distinguishes_connecting_from_connected() {
        let parser = LogLineParser::default();
        let event = parser
            .parse_event("11/19/2026 - 18:00:00: Connected to 192.0.2.10:27015")
            .unwrap();
        assert_eq!(
            event.line,
            LogLine::Connected("192.0.2.10:27015".parse().unwrap())
        );
        assert_eq!(
            TimeZone::system().to_datetime(event.at),
            "2026-11-19T18:00:00".parse().unwrap()
        );
        assert_eq!(parser.parse_line("Connecting to 192.0.2.10:27015..."), None);
        assert_eq!(
            parser.parse_line("Disconnect: Client disconnect."),
            Some(LogLine::Disconnected)
        );
    }
}
