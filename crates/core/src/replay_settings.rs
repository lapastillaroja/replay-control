//! Managed game overrides shared by the UI and native API validation.
use crate::replay_api::{ConfigKind, InfoResponse, ReplayConfigSnapshot, StatusResponse};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReplaySetting {
    Ambiscan,
    IntegerScale,
    DisplayFilter,
    AnalogFilter,
    Gamma,
    MonitorX,
    MonitorY,
    Volume,
}

impl ReplaySetting {
    pub const ALL: [Self; 8] = [
        Self::Ambiscan,
        Self::IntegerScale,
        Self::DisplayFilter,
        Self::AnalogFilter,
        Self::Gamma,
        Self::MonitorX,
        Self::MonitorY,
        Self::Volume,
    ];
    pub fn key(self) -> &'static str {
        match self {
            Self::Ambiscan => "replay_video_ambiscan",
            Self::IntegerScale => "replay_video_integer_scale",
            Self::DisplayFilter => "replay_video_filter",
            Self::AnalogFilter => "replay_video_analog_filter",
            Self::Gamma => "replay_video_gamma",
            Self::MonitorX => "replay_video_monitor_x",
            Self::MonitorY => "replay_video_monitor_y",
            Self::Volume => "replay_audio_system_volume",
        }
    }
    pub fn bounds(self) -> (i32, i32, i32) {
        match self {
            Self::Ambiscan => (0, 3, 1),
            Self::IntegerScale => (0, 5, 1),
            Self::AnalogFilter => (0, 4, 1),
            Self::DisplayFilter => (0, 10, 1),
            Self::Gamma => (5, 15, 1),
            Self::MonitorX | Self::MonitorY => (-64, 64, 2),
            Self::Volume => (0, 10, 1),
        }
    }

    /// Global replay.cfg names omit the override's `replay_` prefix.
    pub fn global_key(self) -> &'static str {
        match self {
            Self::Ambiscan => "video_ambiscan",
            Self::IntegerScale => "video_integer_scale",
            Self::DisplayFilter => "video_filter",
            Self::AnalogFilter => "video_analog_filter",
            Self::Gamma => "video_gamma",
            Self::MonitorX => "video_monitor_x",
            Self::MonitorY => "video_monitor_y",
            Self::Volume => "audio_system_volume",
        }
    }
    pub fn parse(self, value: &str) -> Option<i32> {
        let number = if self == Self::Gamma {
            let (whole, fraction) = value.split_once('.').unwrap_or((value, "0"));
            if fraction.len() != 1 {
                return None;
            }
            whole
                .parse::<i32>()
                .ok()?
                .checked_mul(10)?
                .checked_add(fraction.parse::<i32>().ok()?)?
        } else {
            value.parse().ok()?
        };
        let (min, max, step) = self.bounds();
        (number >= min && number <= max && (number - min) % step == 0).then_some(number)
    }
    pub fn encode(self, value: i32) -> String {
        if self == Self::Gamma {
            format!("{}.{}", value / 10, value % 10)
        } else {
            value.to_string()
        }
    }
    pub fn adjust(self, value: i32, increment: bool) -> i32 {
        let (min, max, step) = self.bounds();
        (value + if increment { step } else { -step }).clamp(min, max)
    }

    pub fn step_override(
        self,
        value: Option<i32>,
        inherited: Option<i32>,
        increment: bool,
    ) -> Option<Option<i32>> {
        if self != Self::Volume {
            let current = value.or(inherited)?;
            let next = self.adjust(current, increment);
            return (next != current).then_some(Some(next));
        }

        let (min, max, _) = self.bounds();
        let default_position = max - min + 1;
        let position = value.map_or(default_position, |number| number - min);
        let next_position = position + if increment { 1 } else { -1 };
        if !(0..=default_position).contains(&next_position) {
            return None;
        }
        Some((next_position != default_position).then_some(next_position + min))
    }

    pub fn is_filter(self) -> bool {
        matches!(self, Self::DisplayFilter | Self::AnalogFilter)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct VideoControls {
    display: VideoSettingsDisplay,
    analog: bool,
    display_filter: bool,
}

impl VideoControls {
    pub fn new(
        display: VideoSettingsDisplay,
        info: Option<&InfoResponse>,
        crt_type: Option<&str>,
    ) -> Self {
        let capable = info.is_some_and(|info| {
            info.model.starts_with("Raspberry Pi 4") || info.model.starts_with("Raspberry Pi 5")
        });
        // A multi-frequency CRT profile alone doesn't prove the active
        // game is using its high-resolution mode.
        let high_res_crt = display == VideoSettingsDisplay::Crt
            && matches!(crt_type, Some("arcade_31" | "arcade_15_25_31"))
            && info
                .and_then(|info| info.display_resolution.as_ref())
                .is_some_and(|res| res.height >= 480);
        Self {
            display,
            analog: capable,
            display_filter: capable && (display == VideoSettingsDisplay::Lcd || high_res_crt),
        }
    }

    pub fn allows(self, setting: ReplaySetting) -> bool {
        match setting {
            ReplaySetting::IntegerScale => self.display != VideoSettingsDisplay::Crt,
            ReplaySetting::DisplayFilter => self.display_filter,
            ReplaySetting::AnalogFilter => self.analog,
            _ => true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoSettingsDisplay {
    Crt,
    Lcd,
    Unknown,
}

impl VideoSettingsDisplay {
    pub fn from_status(status: &StatusResponse) -> Self {
        match status.screen_type.as_deref() {
            Some(value) if value.eq_ignore_ascii_case("crt") => Self::Crt,
            Some(value) if value.eq_ignore_ascii_case("lcd") => Self::Lcd,
            _ => Self::Unknown,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveGameIdentity {
    pub system: String,
    pub game_file: String,
}
impl ActiveGameIdentity {
    /// Library paths start at /roms; device paths also include the storage mount.
    /// Keep subdirectories: the detail-page URL intentionally uses only a filename.
    pub fn matches_library_game(&self, system: &str, rom_path: &str) -> bool {
        self.system == system
            && rom_path.starts_with(&format!("/roms/{system}/"))
            && self.game_file.ends_with(rom_path)
    }

    pub fn has_folder(&self) -> bool {
        self.game_file
            .split_once(&format!("/roms/{}/", self.system))
            .is_some_and(|(_, path)| {
                path.contains('/') && path.split('/').all(|part| !matches!(part, "" | "." | ".."))
            })
    }

    pub fn from_status(status: &StatusResponse) -> Option<Self> {
        let system = status.system.as_ref().filter(|value| !value.is_empty())?;
        let game_file = status
            .game_file
            .as_ref()
            .filter(|value| !value.is_empty())?;
        Some(Self {
            system: system.clone(),
            game_file: game_file.clone(),
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SettingOverride {
    pub setting: ReplaySetting,
    /// None uses RePlayOS's global default; numbers use the setting's units.
    pub value: Option<i32>,
    pub inherited: Option<i32>,
    pub global_default: Option<i32>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OverrideScope {
    System,
    Folder,
    Game,
}

impl OverrideScope {
    pub fn kind(self) -> ConfigKind {
        match self {
            Self::Game => ConfigKind::Game,
            Self::Folder => ConfigKind::Folder,
            Self::System => ConfigKind::Core,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActiveOverrideConfig {
    pub identity: ActiveGameIdentity,
    pub scope: OverrideScope,
    pub configured: bool,
    pub overrides: Vec<SettingOverride>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OverrideChange {
    pub setting: ReplaySetting,
    pub value: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActiveOverrideUpdate {
    pub identity: ActiveGameIdentity,
    pub scope: OverrideScope,
    pub changes: Vec<OverrideChange>,
}

impl ActiveOverrideUpdate {
    pub fn is_valid(&self) -> bool {
        !self.changes.is_empty()
            && self.changes.len() <= ReplaySetting::ALL.len()
            && self.changes.iter().all(|change| {
                ReplaySetting::ALL.contains(&change.setting)
                    && change.value.is_none_or(|value| {
                        change.setting.parse(&change.setting.encode(value)) == Some(value)
                    })
            })
            && ReplaySetting::ALL.iter().all(|setting| {
                self.changes
                    .iter()
                    .filter(|change| change.setting == *setting)
                    .count()
                    <= 1
            })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActiveOverrideConfigs {
    pub game: ActiveOverrideConfig,
    pub system: ActiveOverrideConfig,
    #[serde(default)]
    pub folder: Option<ActiveOverrideConfig>,
}

impl ActiveOverrideConfig {
    pub fn from_snapshots(
        identity: ActiveGameIdentity,
        scope: OverrideScope,
        game: &ReplayConfigSnapshot,
        folder: Option<&ReplayConfigSnapshot>,
        core: &ReplayConfigSnapshot,
        global: &ReplayConfigSnapshot,
        controls: VideoControls,
    ) -> Self {
        let selected = match scope {
            OverrideScope::Game => Some(game),
            OverrideScope::Folder => folder,
            OverrideScope::System => Some(core),
        };
        let configured = selected.is_some_and(|snapshot| snapshot.configured);
        let parent = match scope {
            OverrideScope::Game if !configured => {
                Some(folder.filter(|f| f.configured).unwrap_or(core))
            }
            OverrideScope::Folder if !configured => Some(core),
            _ => None,
        };
        let overrides = ReplaySetting::ALL
            .into_iter()
            .filter(|setting| controls.allows(*setting))
            .map(|setting| {
                let read = |snapshot: &ReplayConfigSnapshot| {
                    snapshot
                        .get_value_string(setting.key())
                        .and_then(|value| setting.parse(&value))
                };
                let global_default = global
                    .get_value_string(setting.global_key())
                    .and_then(|value| setting.parse(&value));
                SettingOverride {
                    setting,
                    value: selected.and_then(read),
                    inherited: parent.and_then(read).or(global_default),
                    global_default,
                }
            })
            .collect();
        Self {
            identity,
            scope,
            configured,
            overrides,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OverrideSettingsOutcome {
    Applied,
    GameChanged,
    InvalidValue,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SettingsOutcome {
    Applied,
    Restarting,
    InvalidMode,
    InvalidAddress,
    InvalidPort,
    InvalidToken,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LinkPlayConfig {
    pub mode: String,
    pub address: String,
    pub port: u16,
    pub lan_discovery: bool,
}

impl LinkPlayConfig {
    pub fn from_snapshot(snapshot: &ReplayConfigSnapshot) -> Self {
        Self {
            mode: snapshot
                .get_str("link_play_mode")
                .unwrap_or("disabled")
                .to_string(),
            address: snapshot
                .get_str("link_play_address")
                .unwrap_or("")
                .to_string(),
            port: snapshot
                .get_value_string("link_play_port")
                .and_then(|value| value.parse::<u16>().ok())
                .filter(|port| *port > 0)
                .unwrap_or(55_435),
            lan_discovery: snapshot
                .get_value_string("link_play_lan_discovery")
                .is_none_or(|value| !value.eq_ignore_ascii_case("false")),
        }
    }

    pub fn validation_error(&self) -> Option<SettingsOutcome> {
        let mode = self.mode.trim();
        let address = self.address.trim();
        if !matches!(mode, "disabled" | "host" | "client") {
            Some(SettingsOutcome::InvalidMode)
        } else if (mode == "client" && address.is_empty())
            || address.len() > 255
            || address.chars().any(char::is_whitespace)
            || address.chars().any(char::is_control)
        {
            Some(SettingsOutcome::InvalidAddress)
        } else if self.port == 0 {
            Some(SettingsOutcome::InvalidPort)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_steps_default_after_100_percent() {
        for inherited in [None, Some(0), Some(5), Some(10)] {
            let mut values = vec![Some(0)];
            while let Some(next) =
                ReplaySetting::Volume.step_override(*values.last().unwrap(), inherited, true)
            {
                values.push(next);
            }
            assert_eq!(values, (0..=10).map(Some).chain([None]).collect::<Vec<_>>());
            for pair in values.windows(2) {
                assert_eq!(
                    ReplaySetting::Volume.step_override(pair[1], inherited, false),
                    Some(pair[0])
                );
            }
            assert_eq!(
                ReplaySetting::Volume.step_override(None, inherited, true),
                None
            );
        }
        assert_eq!(
            ReplaySetting::MonitorX.step_override(None, Some(4), true),
            Some(Some(6))
        );
    }
    #[test]
    fn active_identity_matches_library_subdirectories_not_just_filename() {
        let identity = ActiveGameIdentity {
            system: "arcade_fbneo".into(),
            game_file: "/media/nfs/roms/arcade_fbneo/Horizontal/00 Clean Romset/punisher.zip"
                .into(),
        };
        assert!(identity.matches_library_game(
            "arcade_fbneo",
            "/roms/arcade_fbneo/Horizontal/00 Clean Romset/punisher.zip"
        ));
        assert!(!identity.matches_library_game("arcade_fbneo", "/roms/arcade_fbneo/punisher.zip"));
        assert!(
            !identity.matches_library_game("arcade_fbneo", "/roms/arcade_fbneo/Other/punisher.zip")
        );
        assert!(!identity.matches_library_game(
            "arcade_mame",
            "/roms/arcade_fbneo/Horizontal/00 Clean Romset/punisher.zip"
        ));
    }

    #[test]
    fn link_play_validation_is_shared_and_accepts_ipv6() {
        let mut config = LinkPlayConfig {
            mode: "client".into(),
            address: "::1".into(),
            port: 55435,
            lan_discovery: false,
        };
        assert_eq!(config.validation_error(), None);
        config.address.clear();
        assert_eq!(
            config.validation_error(),
            Some(SettingsOutcome::InvalidAddress)
        );
        config.mode = "host".into();
        assert_eq!(config.validation_error(), None);
        config.port = 0;
        assert_eq!(
            config.validation_error(),
            Some(SettingsOutcome::InvalidPort)
        );
    }
    #[test]
    fn link_play_snapshot_uses_current_api_values_and_beta_defaults() {
        let defaults = LinkPlayConfig::from_snapshot(&ReplayConfigSnapshot::default());
        assert_eq!(defaults.mode, "disabled");
        assert_eq!(defaults.address, "");
        assert_eq!(defaults.port, 55_435);
        assert!(defaults.lan_discovery);

        let snapshot: ReplayConfigSnapshot = serde_json::from_str(
            r#"{"config":{"link_play_mode":"client","link_play_address":"::1","link_play_port":"6000","link_play_lan_discovery":false}}"#,
        )
        .unwrap();
        let configured = LinkPlayConfig::from_snapshot(&snapshot);
        assert_eq!(configured.mode, "client");
        assert_eq!(configured.address, "::1");
        assert_eq!(configured.port, 6000);
        assert!(!configured.lan_discovery);
    }
    #[test]
    fn inheritance_resolves_core_before_global_and_requires_known_values() {
        let game = ReplayConfigSnapshot::default();
        let core: ReplayConfigSnapshot = serde_json::from_str(
            r#"{"config":{"replay_video_monitor_x":4,"replay_video_monitor_y":"default"}}"#,
        )
        .unwrap();
        let global: ReplayConfigSnapshot =
            serde_json::from_str(r#"{"config":{"video_monitor_x":0,"video_monitor_y":2}}"#)
                .unwrap();
        let identity = ActiveGameIdentity {
            system: "snes".into(),
            game_file: "/roms/snes/game.sfc".into(),
        };
        let config = ActiveOverrideConfig::from_snapshots(
            identity.clone(),
            OverrideScope::Game,
            &game,
            None,
            &core,
            &global,
            VideoControls::new(VideoSettingsDisplay::Unknown, None, None),
        );
        assert!(!config.configured);
        let x = config
            .overrides
            .iter()
            .find(|entry| entry.setting == ReplaySetting::MonitorX)
            .unwrap();
        assert_eq!((x.value, x.inherited), (None, Some(4)));
        let y = config
            .overrides
            .iter()
            .find(|entry| entry.setting == ReplaySetting::MonitorY)
            .unwrap();
        assert_eq!(y.inherited, Some(2));
        assert_eq!(config.overrides[0].inherited, None);
        let system = ActiveOverrideConfig::from_snapshots(
            identity,
            OverrideScope::System,
            &game,
            None,
            &core,
            &global,
            VideoControls::new(VideoSettingsDisplay::Unknown, None, None),
        );
        let x = system
            .overrides
            .iter()
            .find(|entry| entry.setting == ReplaySetting::MonitorX)
            .unwrap();
        assert_eq!((x.value, x.inherited), (Some(4), Some(0)));
        let mut configured_game = game.clone();
        configured_game.configured = true;
        let configured = ActiveOverrideConfig::from_snapshots(
            system.identity,
            OverrideScope::Game,
            &configured_game,
            None,
            &core,
            &global,
            VideoControls::new(VideoSettingsDisplay::Unknown, None, None),
        );
        let x = configured
            .overrides
            .iter()
            .find(|entry| entry.setting == ReplaySetting::MonitorX)
            .unwrap();
        assert_eq!((x.value, x.inherited), (None, Some(0)));
        assert!(configured.configured);
        let mut update = ActiveOverrideUpdate {
            identity: config.identity,
            scope: OverrideScope::Game,
            changes: vec![OverrideChange {
                setting: ReplaySetting::MonitorY,
                value: Some(4),
            }],
        };
        assert!(update.is_valid());
        update.changes.push(update.changes[0].clone());
        assert!(!update.is_valid());
        update.changes.pop();
        update.changes[0].value = Some(3);
        assert!(!update.is_valid());
        update.changes.clear();
        assert!(!update.is_valid());
    }
    #[test]
    fn settings_round_trip_and_reject_out_of_range_values() {
        for setting in ReplaySetting::ALL {
            let (min, max, step) = setting.bounds();
            for value in (min..=max).step_by(step as usize) {
                assert_eq!(setting.parse(&setting.encode(value)), Some(value));
            }
            assert_eq!(setting.parse(&setting.encode(min - 1)), None);
            assert_eq!(setting.parse(&setting.encode(max + 1)), None);
        }
        assert_eq!(ReplaySetting::Gamma.parse("NaN"), None);
        assert_eq!(ReplaySetting::MonitorX.parse("1"), None);
    }
    #[test]
    fn game_inheritance_uses_folder_before_system_but_saved_game_uses_global() {
        let identity = ActiveGameIdentity {
            system: "snes".into(),
            game_file: "/roms/snes/Action/game.sfc".into(),
        };
        let game = ReplayConfigSnapshot::default();
        let folder: ReplayConfigSnapshot = serde_json::from_str(
            r#"{"configured":true,"config":{"replay_video_monitor_x":6,"replay_video_monitor_y":"default"}}"#,
        )
        .unwrap();
        let core: ReplayConfigSnapshot = serde_json::from_str(
            r#"{"configured":true,"config":{"replay_video_monitor_x":4,"replay_video_monitor_y":8}}"#,
        )
        .unwrap();
        let global: ReplayConfigSnapshot =
            serde_json::from_str(r#"{"config":{"video_monitor_x":0,"video_monitor_y":2}}"#)
                .unwrap();
        let config = ActiveOverrideConfig::from_snapshots(
            identity.clone(),
            OverrideScope::Game,
            &game,
            Some(&folder),
            &core,
            &global,
            VideoControls::new(VideoSettingsDisplay::Lcd, None, None),
        );
        let inherited = |setting| {
            config
                .overrides
                .iter()
                .find(|entry| entry.setting == setting)
                .unwrap()
                .inherited
        };
        assert_eq!(inherited(ReplaySetting::MonitorX), Some(6));
        assert_eq!(inherited(ReplaySetting::MonitorY), Some(2));

        for (snapshot, expected) in [(&game, Some(4)), (&folder, Some(0))] {
            let config = ActiveOverrideConfig::from_snapshots(
                identity.clone(),
                OverrideScope::Folder,
                &game,
                Some(snapshot),
                &core,
                &global,
                VideoControls::new(VideoSettingsDisplay::Lcd, None, None),
            );
            let x = config
                .overrides
                .iter()
                .find(|e| e.setting == ReplaySetting::MonitorX)
                .unwrap();
            assert_eq!(config.configured, snapshot.configured);
            assert_eq!(x.inherited, expected);
        }

        let mut saved_game = game;
        saved_game.configured = true;
        let config = ActiveOverrideConfig::from_snapshots(
            identity,
            OverrideScope::Game,
            &saved_game,
            Some(&folder),
            &core,
            &global,
            VideoControls::new(VideoSettingsDisplay::Lcd, None, None),
        );
        let x = config
            .overrides
            .iter()
            .find(|entry| entry.setting == ReplaySetting::MonitorX)
            .unwrap();
        assert_eq!(x.inherited, Some(0));
    }
    #[test]
    fn positions_step_from_effective_value_without_entering_inheritance() {
        assert_eq!(ReplaySetting::MonitorX.adjust(0, true), 2);
        assert_eq!(ReplaySetting::MonitorX.adjust(0, false), -2);
        assert_eq!(ReplaySetting::MonitorX.adjust(-64, false), -64);
    }

    #[test]
    fn crt_hides_lcd_only_settings() {
        for setting in ReplaySetting::ALL {
            let crt = VideoControls::new(VideoSettingsDisplay::Crt, None, None);
            assert_eq!(
                crt.allows(setting),
                !setting.is_filter() && setting != ReplaySetting::IntegerScale
            );
            for display in [VideoSettingsDisplay::Unknown, VideoSettingsDisplay::Lcd] {
                assert_eq!(
                    VideoControls::new(display, None, None).allows(setting),
                    !matches!(
                        setting,
                        ReplaySetting::AnalogFilter | ReplaySetting::DisplayFilter
                    )
                );
            }
        }
        let global: ReplayConfigSnapshot =
            serde_json::from_str(r#"{"config":{"video_mode":"1"}}"#).unwrap();
        let identity = ActiveGameIdentity {
            system: "snes".into(),
            game_file: "/roms/snes/game.sfc".into(),
        };
        let config = ActiveOverrideConfig::from_snapshots(
            identity,
            OverrideScope::Game,
            &ReplayConfigSnapshot::default(),
            None,
            &ReplayConfigSnapshot::default(),
            &global,
            VideoControls::new(VideoSettingsDisplay::Crt, None, None),
        );
        assert_eq!(config.overrides.len(), 5);
    }

    #[test]
    fn display_uses_the_resolved_screen_type() {
        for (screen, expected) in [
            (Some("crt"), VideoSettingsDisplay::Crt),
            (Some("LCD"), VideoSettingsDisplay::Lcd),
            (None, VideoSettingsDisplay::Unknown),
            (Some("unknown"), VideoSettingsDisplay::Unknown),
        ] {
            let status = StatusResponse {
                screen_type: screen.map(str::to_owned),
                ..Default::default()
            };
            assert_eq!(VideoSettingsDisplay::from_status(&status), expected);
        }
    }

    #[test]
    fn missing_game_is_not_an_identity() {
        assert_eq!(
            ActiveGameIdentity::from_status(&StatusResponse::default()),
            None
        );
    }

    #[test]
    fn root_game_can_omit_folder_scope() {
        let payload = r#"{"game":{"identity":{"system":"snes","game_file":"/roms/snes/game.sfc"},"scope":"Game","configured":false,"overrides":[]},"system":{"identity":{"system":"snes","game_file":"/roms/snes/game.sfc"},"scope":"System","configured":false,"overrides":[]}}"#;
        let configs: ActiveOverrideConfigs = serde_json::from_str(payload).unwrap();
        assert!(configs.folder.is_none());
    }
    #[test]
    fn video_filters_follow_model_and_active_output() {
        let pi4: InfoResponse = serde_json::from_str(
            r#"{"model":"Raspberry Pi 4 Model B","display_resolution":{"height":480}}"#,
        )
        .unwrap();
        let pi3: InfoResponse = serde_json::from_str(r#"{"model":"Raspberry Pi 3"}"#).unwrap();
        for (display, model, profile, analog, effect) in [
            (VideoSettingsDisplay::Lcd, &pi3, None, false, false),
            (VideoSettingsDisplay::Lcd, &pi4, None, true, true),
            (
                VideoSettingsDisplay::Crt,
                &pi4,
                Some("generic_15"),
                true,
                false,
            ),
            (
                VideoSettingsDisplay::Crt,
                &pi4,
                Some("arcade_31"),
                true,
                true,
            ),
        ] {
            let controls = VideoControls::new(display, Some(model), profile);
            assert_eq!(controls.allows(ReplaySetting::AnalogFilter), analog);
            assert_eq!(controls.allows(ReplaySetting::DisplayFilter), effect);
        }
        let mut low_res = pi4;
        low_res.display_resolution.as_mut().unwrap().height = 240;
        assert!(
            !VideoControls::new(
                VideoSettingsDisplay::Crt,
                Some(&low_res),
                Some("arcade_15_25_31")
            )
            .allows(ReplaySetting::DisplayFilter)
        );
        assert_eq!(ReplaySetting::DisplayFilter.parse("10"), Some(10));
        assert_eq!(ReplaySetting::AnalogFilter.parse("5"), None);
    }
}
