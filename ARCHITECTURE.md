# Architecture notes

TF2Monitor is divided into parts such as rcon communication, logfile parsing, lobby management and UI.

These larger parts runs in their own threads and is communicating with the other parts of the app using message passing. See file [`AppBus`](/src/appbus.rs) for the specifics.

The following larger parts are in TF2Monitor:

- **LogFile**: Monitors and extracts data from TF2's console.log file which is then broadcasted.

- **Lobby**: Listens to broadcasts from LogFile, RCON and SteamAPI and maintains a Lobby object. The lobby data is periodically broadcasted. This lobby object is the single truth.

- **SteamAPI**: Recieves Lobby data, examines it, fetches data from cache or Steam Web API and broadcasts complementary data such as player friends, TF2 playtime, VAC bans.

  - Has a cache, in-memory for now.

- **RCON**: Sends `g15_dumpplayer` to TF2 periodically. Also listens to votekick messages and sends those to TF2.

- **Player Markings**: A background worker saves user flags and notes in `player-markings.json` and shares the current snapshot with the UI and TF2BD.

- **TF2BD**: Reads the player markings snapshot and publishes flags for players in the lobby.

- **Ban data**: Downloads manifest and verified community snapshots from a fixed `tf2-ban-data` GitHub release, at most once per 24 hours automatically. Stores snapshots and update state in `data/ban-data/bans.sqlite`; the Tools menu can request a manual check.

- **Reputation**: Independently queries the local ban database for lobby players and broadcasts reputation updates. Refreshes after imports and UTC date changes; any recorded ban drives the SB badge, including expired and removed bans. Tooltips and player details show the status so users can assess the history themselves.

- **UI**: Listens to new Lobby data and presents it. Sends user commands such as votekick, player markings to other parts of the application. Built with `egui` and `eframe`.

- **AppSettings**: Manages application configuration and persistence. Stores settings in `settings.json` including window position/size, RCON settings, Steam API key, and various UI preferences. Window position and size are automatically saved and restored between sessions.

## General data flow when playing

This is the general dataflow inside TF2Monitor when the player is just playing TF2 and have TF2Monitor window on second monitor.

```mermaid
sequenceDiagram
    actor User

    participant UI
    participant Lobby

    participant LogFile as LogFile reader
    actor TF2 as TF2.exe

    participant RCON

    loop Periodically
        Lobby->>UI: Updated Lobby object
        UI->>User: Showing Lobby data
    end

    loop Periodically
        TF2->>LogFile: Writes to logfile
        LogFile->>Lobby: kills, deaths, chat

    end

    loop Periodically
        RCON->>TF2: "g15_dumpplayer" cmd
        TF2->>RCON: g15 Player info

        RCON->>RCON: Parse g15_dumpplayer output
        RCON->>Lobby: Player data(steamid, name, team, dead/alive)
    end
```

## Enrich Lobby data with data from SteamAPI

This is the dataflow when the user joins a new TF2 server, or when a new player is joining the game. The player who a new to the Lobby will not have some data such as account age, TF2 hours, Steam friends. The SteamAPI loop will fetch missing data and send to Lobby.

```mermaid
sequenceDiagram
    participant RCON
    participant Lobby
    participant SteamAPI
    participant SteamWebAPI

    loop Periodically
        RCON->>Lobby: Player g15 data
    end

    loop Periodically
        Lobby->>SteamAPI: Lobby data
        SteamAPI->>SteamWebAPI: Request profile, hours, friendlist
        SteamAPI->>SteamAPI: Process responses
        SteamAPI->>Lobby: Player Steam data
    end

```

## Player profiles and match sessions

Player Details resolves persistent profiles by SteamID, independently of lobby membership. It loads account details, friends, playtime, Steam bans, and cached comments from `appdata.sqlite` and reads user flags and notes from the player markings snapshot. The UI caches database profiles and invalidates the affected profile when a background database write publishes `ProfileEvent::Changed`.

Selected players and open detail windows register profile interests with `AppBus`. SteamAPI prioritizes these players and can fetch an offline profile without inserting it into the real lobby. Missing values remain distinct from confirmed empty results. Local reputation lookups also include open profiles and publish updates after ban imports.

Match information stays in the lobby. A monotonically increasing session ID separates server sessions, including changes on the same day. The UI retains only match statistics for players who leave the current session; switching sessions clears those snapshots while preserving database profiles. Kick controls require current membership and recheck session and server player ID before sending a command.

## Player markings

`player-markings.json`, stored alongside `settings.json`, is the source of truth
for user-created flags and notes. When the file is missing, TF2Monitor migrates
legacy flags and notes from `appdata.sqlite` and includes `playerlist.json` if
that list was never imported into SQLite.

Use **File → Export Player Markings** to create a complete JSON backup with
personal notes. **File → Import Player Markings** merges flags and keeps existing
notes on conflicts by default. Select **Replace All Existing Markings and Notes**
to replace the entire collection.

The markings worker updates `playerlist.tf2bd.json` after edits and imports for
use with TF2BD. The export includes players with TF2BD-compatible flags and puts
their notes in the `proof` field. The next edit or import retries a failed TF2BD
export. Saved markings stay available throughout.

```mermaid
sequenceDiagram
    participant Lobby
    participant TF2BD
    participant PlayerMarkings as Player Markings

    loop Periodically
        Lobby->>TF2BD: Lobby data
        TF2BD->>PlayerMarkings: Read flags for lobby players
        PlayerMarkings-->>TF2BD: Saved flags
        TF2BD->>Lobby: Player markings
    end
```

## Enrich Lobby data with Reputation data

The legacy SourceBans flow has been removed. On startup, before the connection pool
is created, a migration removes the old cache tables and account timestamp, then
compacts the database once. Steam bans remain in the main database.

`src/ban_data/models.rs` defines and validates the versioned manifest and export records.
`storage.rs` owns the separate SQLite schema, indexed SteamID lookups, transactional
community replacement, expected coverage, and durable check timestamps. `updater.rs`
discovers a release, downloads changed files into staging, verifies gzip/JSON hashes
and sizes, and imports each community. Existing data remains readable through WAL.

`ban_data::Control`, shared through AppBus, provides update status and a single pending
manual request. The updater runs separately from local reputation lookups. Manual
requests bypass the daily interval but are ignored while a check is queued or running.
The last attempt is persisted before network access, so failures also respect the interval.
The reputation worker invalidates its current-player results after imports and date changes.

## UI Components

The UI is built using `egui` and `eframe` and consists of several modules:

- **scoreboard**: Main scoreboard display showing both teams
- **scoreboard_team**: Individual team scoreboard with player statistics (kills, deaths, hours, weapon, etc.)
- **chat**: Chat message display with team colors, dead/team prefixes, and translation support
- **kill_feed**: Kill feed display showing recent kills with critical hit indicators
- **player_details_panel**: Right-side panel showing detailed information about selected player
- **markings**: Player flag/marking display (Cheater, Bot, etc.)
- **playtime**: Player playtime display
- **account_age**: Account age display
- **friendship_indicators**: Visual indicators for Steam friends
- **top_menu**: Top menu bar with application controls
- **window_status_row**: Status row at the bottom of the window
- **player_tooltip**: Tooltip information for players
- **player_flag_editor**: Editor for player flags/markings
- **comments**: Steam profile comments display
- **recently_left**: Display of recently left players
- **background_image**: Background image handling
- **colors**: Color scheme and styling
- **ui_utils**: Common UI utility functions (e.g., `show_empty_value`)
