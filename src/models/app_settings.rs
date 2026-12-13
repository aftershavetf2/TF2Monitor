use super::{atomic_json::write_json_atomically, steamid::SteamID};
use crate::tf2bd::models::PlayerAttribute;
use serde::{Deserialize, Serialize};
use std::{io, path::Path};

pub(super) const SETTINGS_FILENAME: &str = "settings.json";

fn get_true() -> bool {
    true
}

fn get_false() -> bool {
    false
}

fn default_party_notifications_for() -> Vec<PlayerAttribute> {
    vec![PlayerAttribute::Cheater, PlayerAttribute::Bot]
}

#[cfg(target_os = "windows")]
pub const DEFAULT_LOG_FILENAME: &str =
    "C:\\Program Files (x86)\\Steam\\steamapps\\common\\Team Fortress 2\\tf\\console.log";

#[cfg(target_os = "linux")]
pub const DEFAULT_LOG_FILENAME: &str =
    "~/.local/share/Steam/steamapps/common/Team Fortress 2/tf/console.log";

#[derive(Serialize, Deserialize, Debug, Default, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TranslationMode {
    #[default]
    Fast,
    Beam,
}

#[derive(Serialize, Deserialize, Debug, Default, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TranslationModel {
    #[default]
    Standard,
    Large,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TranslationOptions {
    pub mode: TranslationMode,
    pub model: TranslationModel,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct AppSettings {
    pub log_filename: String,

    pub self_steamid64: SteamID,

    /// Steam API key
    /// Used for fetching info about players from Steam
    /// Go here to crate a new key: https://steamcommunity.com/dev/apikey
    pub steam_api_key: String,

    /// TF2 RCON settings
    pub rcon_password: String,
    pub rcon_ip: String,
    pub rcon_port: u16,

    // View settings
    #[serde(default = "get_true")]
    pub show_friendship_indicators: bool,

    #[serde(default = "get_true")]
    pub show_crits: bool,

    #[serde(default = "get_false")]
    pub show_health: bool,

    #[serde(default = "get_true")]
    pub show_ping: bool,

    #[serde(default = "get_true")]
    pub show_weapons: bool,

    #[serde(default)]
    pub translate_chat: bool,
    #[serde(default)]
    pub chat_translation_mode: TranslationMode,
    #[serde(default)]
    pub chat_translation_model: TranslationModel,

    // Auto actions
    #[serde(default = "bool::default")]
    pub kick_cheaters: bool,

    #[serde(default = "get_true")]
    pub kick_bots: bool,

    #[serde(default = "default_party_notifications_for")]
    pub party_notifications_for: Vec<PlayerAttribute>,

    #[serde(default)]
    pub notify_tf2bd: bool,

    #[serde(default)]
    pub notify_sourcebans: bool,

    /// Flag indicating if configuration is complete and valid.
    /// Not saved to settings.json - computed at runtime.
    #[serde(skip)]
    pub config_is_ok: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        let self_steamid64 = get_current_user_steamid().unwrap_or(SteamID::from_u64(0));

        Self {
            log_filename: get_log_filename(),

            self_steamid64,

            steam_api_key: "".to_string(),

            rcon_password: "rconpwd".to_string(),
            rcon_ip: "127.0.0.1".to_string(),
            rcon_port: 40434,

            show_friendship_indicators: true,
            show_crits: true,
            show_health: false,
            show_ping: false,
            show_weapons: true,
            translate_chat: false,
            chat_translation_mode: TranslationMode::default(),
            chat_translation_model: TranslationModel::default(),

            kick_cheaters: false,
            kick_bots: true,

            party_notifications_for: default_party_notifications_for(),
            notify_tf2bd: false,
            notify_sourcebans: false,

            config_is_ok: false,
        }
    }
}

impl AppSettings {
    pub fn chat_translation_options(&self) -> Option<TranslationOptions> {
        self.translate_chat.then_some(TranslationOptions {
            mode: self.chat_translation_mode,
            model: self.chat_translation_model,
        })
    }

    pub fn load_or_default() -> io::Result<Self> {
        Self::load_or_create(Path::new(SETTINGS_FILENAME))
    }

    fn load_or_create(path: &Path) -> io::Result<Self> {
        let contents = match fs_err::read(path) {
            Ok(contents) => contents,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let mut defaults = Self::default();
                defaults.config_is_ok = defaults.check_config_is_ok();
                match defaults.write(path, false) {
                    Ok(()) => return Ok(defaults),
                    // Another instance may have created the file after the initial read.
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                        fs_err::read(path)?
                    }
                    Err(error) => return Err(error),
                }
            }
            Err(error) => return Err(error),
        };

        let mut settings: Self = serde_json::from_slice(&contents).map_err(|error| {
            // Serde errors can include the original value, which may contain a credential.
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "Invalid settings in {} at line {}, column {}. Repair the file or restore a backup.",
                    path.display(),
                    error.line(),
                    error.column()
                ),
            )
        })?;
        settings.config_is_ok = settings.check_config_is_ok();
        log::info!("Settings loaded from {}", path.display());
        Ok(settings)
    }

    pub fn save(&self) -> io::Result<()> {
        self.write(Path::new(SETTINGS_FILENAME), true)
    }

    fn write(&self, path: &Path, replace: bool) -> io::Result<()> {
        write_json_atomically(path, self, replace).map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("Could not save {}. {error}", path.display()),
            )
        })?;
        log::info!("Settings saved to {}", path.display());
        Ok(())
    }

    /// Checks if the configuration is complete enough to run the application.
    pub fn check_config_is_ok(&self) -> bool {
        // Must have valid SteamID
        if !self.self_steamid64.is_valid() {
            return false;
        }

        // Must have RCON password
        if self.rcon_password.trim().is_empty() {
            return false;
        }

        true
    }
}

//
// Platform specific functions
// - Try to find the SteadID for the current user
// - To get the default log filename
//

#[cfg(target_os = "windows")]
fn get_log_filename() -> String {
    r"C:\Program Files (x86)\Steam\steamapps\common\Team Fortress 2\tf\console.log".to_string()
}

#[cfg(target_os = "linux")]
fn get_log_filename() -> String {
    DEFAULT_LOG_FILENAME.to_string()
}

/// Get the SteamID for the current user, if possible.
/// This is used to show the current user in the scoreboard.
#[cfg(target_os = "windows")]
pub fn get_current_user_steamid() -> Option<SteamID> {
    use winreg::RegKey;
    use winreg::enums::*;

    log::info!("Trying to find the SteamID for the current user using the Windows registry.");
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);

    let Ok(steam_root) = hkcu.open_subkey(r"Software\Valve\Steam\ActiveProcess") else {
        log::warn!("Could not find the Steam registry key. Are you sure Steam is running?");
        return None;
    };

    let mut active_user: Option<String> = None;
    for k in steam_root.enum_values().flatten() {
        if k.0 == "ActiveUser" {
            active_user = Some(format!("{}", k.1));
            continue;
        }
    }

    if active_user.is_none() {
        log::warn!("Could not find the ActiveUser registry key. Are you sure Steam is running?");
        return None;
    }

    let active_user = active_user.unwrap();

    if active_user == "0" {
        log::warn!("Could not find the ActiveUser registry key. Are you sure Steam is running?");
        return None;
    }

    let s = format!("[U:1:{}]", active_user);
    Some(SteamID::from_steam_id32(&s))
}

/// Get the SteamID for the current user, if possible.
/// This is used to show the current user in the scoreboard.
#[cfg(target_os = "linux")]
pub fn get_current_user_steamid() -> Option<SteamID> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::PathBuf};

    struct SettingsDirectory(PathBuf);

    impl SettingsDirectory {
        fn new() -> Self {
            use std::sync::atomic::{AtomicU64, Ordering};
            static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);
            let directory = std::env::temp_dir().join(format!(
                "tf2monitor-settings-{}-{}",
                std::process::id(),
                NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&directory).unwrap();
            Self(directory)
        }

        fn path(&self) -> PathBuf {
            self.0.join(SETTINGS_FILENAME)
        }
    }

    impl Drop for SettingsDirectory {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn invalid_settings_are_preserved_and_errors_exclude_credentials() {
        let directory = SettingsDirectory::new();
        let path = directory.path();
        let contents = br#"{"log_filename":"console.log","self_steamid64":"private-value"}"#;
        fs::write(&path, contents).unwrap();

        let Err(error) = AppSettings::load_or_create(&path) else {
            panic!("Expected invalid settings to fail to load");
        };
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(!error.to_string().contains("private-value"));
        assert_eq!(fs::read(path).unwrap(), contents);
    }

    #[test]
    fn settings_are_created_once_and_replaced_only_on_save() {
        let directory = SettingsDirectory::new();
        let path = directory.path();
        let mut settings = AppSettings::load_or_create(&path).unwrap();
        let mut original = fs::read(&path).unwrap();
        original.extend_from_slice(b"  \n");
        fs::write(&path, &original).unwrap();

        AppSettings::load_or_create(&path).unwrap();
        assert_eq!(fs::read(&path).unwrap(), original);
        settings.steam_api_key = "test-key".into();
        let error = settings.write(&path, false).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&path).unwrap(), original);

        settings.write(&path, true).unwrap();
        assert_eq!(
            AppSettings::load_or_create(&path).unwrap().steam_api_key,
            "test-key"
        );
        assert_eq!(fs::read_dir(&directory.0).unwrap().count(), 1);
    }

    #[test]
    fn a_steam_api_key_is_optional_for_a_complete_configuration() {
        let mut settings = AppSettings {
            self_steamid64: SteamID::from_u64(crate::models::steamid::MIN_STEAMID64 + 1),
            steam_api_key: String::new(),
            ..AppSettings::default()
        };
        assert!(settings.check_config_is_ok());

        settings.rcon_password.clear();
        assert!(!settings.check_config_is_ok());
    }

    #[test]
    fn legacy_tf2_launch_settings_are_removed_on_save_without_changing_other_settings() {
        let settings = AppSettings {
            rcon_ip: "127.0.0.2".into(),
            rcon_port: 12345,
            rcon_password: "test-password".into(),
            steam_api_key: "test-key".into(),
            ..AppSettings::default()
        };
        let expected = serde_json::to_value(&settings).unwrap();
        assert!(expected.get("exe_filename").is_none());
        assert!(expected.get("launch_options").is_none());
        let mut legacy = expected.clone();
        legacy["exe_filename"] = serde_json::json!("C:\\Old Steam Folder\\tf_win64.exe");
        legacy["launch_options"] = serde_json::json!("custom launch options");
        let loaded: AppSettings =
            serde_json::from_str(&serde_json::to_string(&legacy).unwrap()).unwrap();
        let saved = serde_json::to_value(&loaded).unwrap();
        assert_eq!(saved, expected);
    }
}
