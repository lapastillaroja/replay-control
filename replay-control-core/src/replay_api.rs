//! Pure wire types for the official RePlayOS REST API.
//!
//! RePlayOS ≥ 1.8.0 (minimum supported) serves `http://<device>:55356/api/v1` from the frontend
//! process, gated on the `system_net_control` config option and authenticated
//! with the `X-RePlay-Token` header (the "Net Control code"). The native
//! client lives in `replay_control_core_server::replay_api`; this module holds
//! the request/response shapes and the integration status enum so both the
//! SSR server and the hydrate client can name them.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

/// API base URL when Replay Control runs on the RePlayOS device itself.
pub const LOCAL_BASE_URL: &str = "http://127.0.0.1:55356/api/v1";

/// RePlayOS UI views as reported by `get_status.view_id`.
///
/// Menu views are *not* reliable for "is a game running": with a game loaded,
/// menu screens report 0, 1, or 3 depending on navigation history. Map play
/// state off `game_file` instead (see `replay-control-app` now-playing).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum View {
    SystemList,
    SystemOptions,
    GamePlay,
    GameOptions,
    Achievements,
    Leaderboards,
    Unknown(u8),
}

impl View {
    pub fn from_id(id: u8) -> View {
        match id {
            0 => View::SystemList,
            1 => View::SystemOptions,
            2 => View::GamePlay,
            3 => View::GameOptions,
            4 => View::Achievements,
            5 => View::Leaderboards,
            other => View::Unknown(other),
        }
    }
}

/// `get_status` payload.
///
/// Every field is optional: during UI transitions RePlayOS can return a `200`
/// with fields missing entirely (measured 2026-06-07). Callers hold their
/// previous state on such degenerate payloads instead of flapping.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StatusResponse {
    #[serde(default)]
    pub system: Option<String>,
    #[serde(default)]
    pub game_file: Option<String>,
    #[serde(default)]
    pub game_name: Option<String>,
    #[serde(default)]
    pub paused: Option<bool>,
    #[serde(default)]
    pub view: Option<String>,
    #[serde(default)]
    pub view_id: Option<u8>,
    #[serde(default)]
    pub core_file: Option<String>,
    #[serde(default)]
    pub core_info: Option<String>,
    /// Resolved CRT/LCD mode of the active display (RePlayOS 2.1+).
    #[serde(default)]
    pub screen_type: Option<String>,
    /// CRT-photo freeze state (`halted` in `get_status`, official since 1.7.4).
    /// Optional only because transient transition payloads omit it.
    #[serde(default)]
    pub halted: Option<bool>,
}

impl StatusResponse {
    /// Transient transition payload with the load-bearing fields missing —
    /// hold the previous state rather than interpreting it.
    pub fn is_degenerate(&self) -> bool {
        self.view_id.is_none() && self.halted.is_none()
    }

    pub fn view_kind(&self) -> Option<View> {
        self.view_id.map(View::from_id)
    }

    /// A game is loaded. RePlayOS has no "exit a game" concept: once loaded,
    /// `game_file` stays set until shutdown/restart or another launch.
    pub fn game_loaded(&self) -> bool {
        self.game_file.as_deref().is_some_and(|f| !f.is_empty())
    }

    pub fn is_halted(&self) -> bool {
        self.halted.unwrap_or(false)
    }
}

/// `get_version` payload, e.g. `{"version": "RePlayOS v1.7.4"}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VersionResponse {
    pub version: String,
}

/// `get_playtime` payload: cumulative tracked play time, optionally filtered to
/// one `system` and/or `game_file`.
///
/// We read the raw `*_seconds` counts and format them ourselves; RePlayOS's
/// preformatted `all`/`time` strings are intentionally ignored.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PlaytimeResponse {
    /// Whether RePlayOS is tracking play time at all. When `false`, the counts
    /// are meaningless and the UI shows the unavailable placeholder.
    #[serde(default)]
    pub tracking_enabled: bool,
    /// Global total; query filters affect only the systems and games arrays.
    #[serde(default)]
    pub all_seconds: u64,
    #[serde(default)]
    pub current_game_seconds: Option<u64>,
    #[serde(default)]
    pub session_seconds: Option<u64>,
    #[serde(default)]
    pub week_seconds: Option<u64>,
    #[serde(default)]
    pub games_played: Option<u64>,
    #[serde(default)]
    pub total_sessions: Option<u64>,
    #[serde(default)]
    pub most_played_game: Option<String>,
    #[serde(default)]
    pub most_played_system: Option<String>,
    #[serde(default)]
    pub average_session_seconds: Option<u64>,
    #[serde(default)]
    pub longest_session_seconds: Option<u64>,
    #[serde(default)]
    pub systems: Vec<PlaytimeSystem>,
    #[serde(default)]
    pub games: Vec<PlaytimeGame>,
}

/// Per-system entry in [`PlaytimeResponse::systems`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PlaytimeSystem {
    #[serde(default)]
    pub system: String,
    #[serde(default)]
    pub seconds: u64,
}

/// Per-game entry in [`PlaytimeResponse::games`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PlaytimeGame {
    #[serde(default)]
    pub system: String,
    #[serde(default)]
    pub game: String,
    #[serde(default)]
    pub seconds: u64,
}

/// Minimum RePlayOS version Replay Control supports as `(major, minor, patch)`.
///
/// 1.8.0 introduced the named skin configuration Replay Control uses for skin
/// sync, in addition to the stable typed config API introduced in 1.7.4.
/// Gating on this floor keeps those contracts unconditional.
pub const MIN_SUPPORTED: (u32, u32, u32) = (1, 8, 0);

/// Parse a RePlayOS version string into a comparable `(major, minor, patch)`.
///
/// Tolerant by design: it scans for the first run of `\d+(\.\d+)*` anywhere in
/// the string, so `"RePlayOS v1.7.4"`, `"v1.7.10"`, `"1.8"`, and
/// `"RePlayOS v2.0.0-beta"` all parse. Missing minor/patch default to 0. A
/// string with no numeric version (`""`, `"RePlayOS"`, `"unknown"`) returns
/// `None`.
pub fn parse_replayos_version(version: &str) -> Option<(u32, u32, u32)> {
    // Find the first character that starts a numeric component.
    let start = version.find(|c: char| c.is_ascii_digit())?;
    let rest = &version[start..];
    // Take the leading dotted-number run (stop at the first non-digit/non-dot).
    let end = rest
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(rest.len());
    let mut parts = rest[..end].split('.').filter(|p| !p.is_empty());

    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    let patch = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    Some((major, minor, patch))
}

/// Whether a reported RePlayOS version meets the [`MIN_SUPPORTED`] floor.
///
/// Fail-OPEN on unparseable input: if the version string carries no recognizable
/// version number we treat the device as supported. RePlayOS could change its
/// version string format in a future release, and locking working users out on
/// a parse miss is worse than letting a config call surface its own error. Only
/// a *successfully parsed* version below the floor is reported as unsupported.
pub fn is_supported_replayos_version(version: &str) -> bool {
    match parse_replayos_version(version) {
        Some(parsed) => parsed >= MIN_SUPPORTED,
        None => true,
    }
}

/// [`MIN_SUPPORTED`] rendered as `"major.minor.patch"` for user-facing messages.
/// The single source of truth for the displayed minimum version — derive it from
/// the constant rather than hardcoding the number in copy.
pub fn min_supported_version_str() -> String {
    let (major, minor, patch) = MIN_SUPPORTED;
    format!("{major}.{minor}.{patch}")
}

/// A `width × height @ refresh_hz` mode from `get_info`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Resolution {
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    #[serde(default)]
    pub refresh_hz: f64,
}

/// `get_info` payload (RePlayOS ≥ 1.7.4): hardware, resources, the connected
/// display, and the running game's native resolution.
///
/// `game_resolution` can describe the boot-menu core and is `null` only while
/// no core has valid geometry (such as unload and failed-load transitions).
/// Fields are `#[serde(default)]` so partial payloads still deserialize.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct InfoResponse {
    #[serde(flatten)]
    pub insider: InsiderCapabilities,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub eeprom: String,
    #[serde(default)]
    pub cpu_frequency_mhz: u32,
    #[serde(default)]
    pub gpu_frequency_mhz: u32,
    #[serde(default)]
    pub cpu_temperature_c: f64,
    #[serde(default)]
    pub available_ram_mb: u64,
    #[serde(default)]
    pub available_space_bytes: u64,
    #[serde(default)]
    pub display: String,
    #[serde(default)]
    pub display_resolution: Option<Resolution>,
    #[serde(default)]
    pub game_resolution: Option<Resolution>,
}

/// Build/hardware feature IDs reported independently of Insider activation.
/// RC's current policy gates known experimental systems when their ID is listed;
/// an unlisted ID is treated as public once its minimum version is met.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InsiderCapabilities {
    #[serde(default)]
    pub insider_enabled: Option<bool>,
    #[serde(default)]
    pub insider_features: Vec<String>,
}

impl InsiderCapabilities {
    pub fn feature_locked(&self, feature: &str) -> bool {
        self.insider_enabled != Some(true)
            && self.insider_features.iter().any(|name| name == feature)
    }
}

/// RC features whose availability depends on the connected RePlayOS build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplayFeature {
    GameSettings,
    BasicPlaytime,
    GameCube,
    Wii,
    Triforce,
    VirtualBoy,
    PlayStation2,
    LinkPlay,
}

impl ReplayFeature {
    pub fn requires_vulkan(self) -> bool {
        matches!(
            self,
            Self::GameCube | Self::Wii | Self::Triforce | Self::PlayStation2
        )
    }

    pub fn for_system(system: &str) -> Option<Self> {
        match system {
            "nintendo_gc" => Some(Self::GameCube),
            "nintendo_wii" => Some(Self::Wii),
            "arcade_triforce" => Some(Self::Triforce),
            "nintendo_vb" => Some(Self::VirtualBoy),
            "sony_ps2" => Some(Self::PlayStation2),
            _ => None,
        }
    }

    pub fn minimum_version(self) -> (u32, u32, u32) {
        match self {
            Self::GameSettings | Self::BasicPlaytime => MIN_SUPPORTED,
            Self::GameCube | Self::PlayStation2 | Self::LinkPlay => (2, 0, 0),
            Self::Wii | Self::Triforce | Self::VirtualBoy => (2, 0, 52),
        }
    }

    fn insider_key(self) -> Option<&'static str> {
        match self {
            Self::GameCube | Self::Wii | Self::Triforce => Some("gamecube"),
            Self::PlayStation2 => Some("playstation2"),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeatureRestriction {
    RequiresVersion(u32, u32, u32),
    UnknownVersion,
    InsiderRequired,
    VulkanUnavailable,
    VulkanRequired,
}

/// Version support and Insider access are separate requirements.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceCapabilities {
    #[serde(default)]
    pub version: String,
    #[serde(flatten)]
    pub insider: InsiderCapabilities,
    #[serde(default)]
    pub vulkan_available: bool,
    #[serde(default)]
    pub video_engine: Option<String>,
}

impl From<InfoResponse> for DeviceCapabilities {
    fn from(info: InfoResponse) -> Self {
        Self {
            version: info.version,
            insider: info.insider,
            vulkan_available: info.model.starts_with("Raspberry Pi 5"),
            video_engine: None,
        }
    }
}

impl DeviceCapabilities {
    pub fn restriction(&self, feature: ReplayFeature) -> Option<FeatureRestriction> {
        let Some(version) = parse_replayos_version(&self.version) else {
            return Some(FeatureRestriction::UnknownVersion);
        };
        let minimum = feature.minimum_version();
        if version < minimum {
            return Some(FeatureRestriction::RequiresVersion(
                minimum.0, minimum.1, minimum.2,
            ));
        }
        if feature
            .insider_key()
            .is_some_and(|key| self.insider.feature_locked(key))
        {
            return Some(FeatureRestriction::InsiderRequired);
        }
        if feature.requires_vulkan() {
            if !self.vulkan_available {
                return Some(FeatureRestriction::VulkanUnavailable);
            }
            if self.insider.feature_locked("vulkan") {
                return Some(FeatureRestriction::InsiderRequired);
            }
            if self.video_engine.as_deref() != Some("vulkan") {
                return Some(FeatureRestriction::VulkanRequired);
            }
        }
        None
    }
}

/// One disc entry in `get_media_status.images`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaImage {
    pub index: u32,
    pub number: u32,
    #[serde(default)]
    pub label: String,
}

/// `get_media_status` payload (disk control for multi-disc games).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MediaStatus {
    #[serde(default)]
    pub available: bool,
    #[serde(default)]
    pub tray_open: bool,
    #[serde(default)]
    pub current_index: u32,
    #[serde(default)]
    pub current_number: u32,
    #[serde(default)]
    pub count: u32,
    #[serde(default)]
    pub images: Vec<MediaImage>,
}

impl MediaStatus {
    /// Current-disc summary for now-playing surfaces, `None` when the loaded
    /// game has no disc control (cartridges, ScummVM, menu).
    pub fn disc_info(&self) -> Option<DiscInfo> {
        (self.available && self.count > 0).then_some(DiscInfo {
            number: self.current_number,
            count: self.count,
        })
    }
}

/// Current disc of a multi-disc game ("Disc 2/4") carried inside the
/// now-playing state and refreshed on every detection poll.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscInfo {
    pub number: u32,
    pub count: u32,
}

/// `get_config?type=…` payload.
///
/// `modification_num` is a session-local change counter (resets on frontend
/// restart). The `wifi_*`/`nfs_*` families, passwords, and tokens are absent
/// from `config` entirely — those stay readable only from replay.cfg.
///
/// NOTE: the official docs (replayos.com/rest_api) describe this body as
/// `{"type","configured","config"}`, but the 1.7.4 device actually returns
/// `modification_num` + `config` — verified on the dev Pi 2026-06-14. The only
/// real 1.7.4 change was the endpoint rename (`get_replay_config` →
/// `get_config?type=…`, old names now 404), not the body. The documented shape
/// still deserializes (unknown fields ignored), so a future firmware that
/// matches the docs is tolerated too.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReplayConfigSnapshot {
    #[serde(default, rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub configured: bool,
    #[serde(default)]
    pub modification_num: u64,
    #[serde(default)]
    pub config: BTreeMap<String, serde_json::Value>,
}

impl ReplayConfigSnapshot {
    pub fn get_str(&self, key: &str) -> Option<&str> {
        self.config.get(key).and_then(|value| value.as_str())
    }

    pub fn get_value_string(&self, key: &str) -> Option<String> {
        match self.config.get(key)? {
            serde_json::Value::String(value) => Some(value.clone()),
            serde_json::Value::Number(value) => Some(value.to_string()),
            serde_json::Value::Bool(value) => Some(value.to_string()),
            _ => None,
        }
    }

    /// The RePlayOS UI log verbosity (`system_log_level`), if present. Coerces
    /// both the string (`"1"`) and numeric (`1`) JSON encodings RePlayOS may
    /// use for the value.
    pub fn replay_log_level(&self) -> Option<ReplayLogLevel> {
        let raw = match self.config.get("system_log_level")? {
            serde_json::Value::String(s) => s.clone(),
            serde_json::Value::Number(n) => n.to_string(),
            _ => return None,
        };
        Some(ReplayLogLevel::from_system_value(&raw))
    }
}

/// RePlayOS UI log verbosity, from the `system_log_level` key in the `replay`
/// config. Numeric on the wire and **inverted** — a lower number is more
/// verbose. `Debug` (`"0"`) is not user-selectable in the RePlayOS menu, and
/// the API rejects writes to this key, so it can only be changed on the TV
/// (SYSTEM > LOG LEVEL) and read back here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReplayLogLevel {
    Debug,
    Info,
    Warn,
    Error,
    Disabled,
    /// Present, but not one of the documented `0`–`4` values.
    Unknown,
}

impl ReplayLogLevel {
    /// Map the raw `system_log_level` value (`"0"`–`"4"`) to a level.
    pub fn from_system_value(value: &str) -> Self {
        match value.trim() {
            "0" => Self::Debug,
            "1" => Self::Info,
            "2" => Self::Warn,
            "3" => Self::Error,
            "4" => Self::Disabled,
            _ => Self::Unknown,
        }
    }
}

/// Config domain selected by the `type=` query parameter of
/// `get_config` / `set_config` (RePlayOS ≥ 1.7.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConfigKind {
    Replay,
    Core,
    /// Active game's containing-folder overrides (RePlayOS 2.1+).
    Folder,
    Game,
}

impl ConfigKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ConfigKind::Replay => "replay",
            ConfigKind::Core => "core",
            ConfigKind::Folder => "folder",
            ConfigKind::Game => "game",
        }
    }
}

/// Error body RePlayOS returns on failures: `{"error": "...", "detail": "..."}`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ApiErrorBody {
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub detail: Option<String>,
}

impl ApiErrorBody {
    /// "Invalid Game: Game file not found" style message, or `None` when the
    /// body carried neither field.
    pub fn message(&self) -> Option<String> {
        match (self.error.as_deref(), self.detail.as_deref()) {
            (Some(error), Some(detail)) => Some(format!("{error}: {detail}")),
            (Some(error), None) => Some(error.to_string()),
            (None, Some(detail)) => Some(detail.to_string()),
            (None, None) => None,
        }
    }
}

/// Commands accepted by `set_cmd`.
///
/// `Halt` is the CRT-photo freeze-frame; its state is reported by
/// `get_status.halted`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SetCommand {
    Reboot,
    PowerOff,
    GameReset,
    GameRestart,
    Screenshot,
    Halt,
    VolumeUp,
    VolumeDown,
    Mute,
}

impl SetCommand {
    pub fn as_str(self) -> &'static str {
        match self {
            SetCommand::Reboot => "reboot",
            SetCommand::PowerOff => "power_off",
            SetCommand::GameReset => "game_reset",
            SetCommand::GameRestart => "game_restart",
            SetCommand::Screenshot => "screenshot",
            SetCommand::Halt => "halt",
            SetCommand::VolumeUp => "volume_up",
            SetCommand::VolumeDown => "volume_down",
            SetCommand::Mute => "mute",
        }
    }
}

/// Classified client-side error for RePlayOS API calls.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ApiError {
    /// The client has no token configured — onboarding hasn't happened.
    MissingToken,
    /// Token rejected (401). Manual-only rotation: the user reset the code on
    /// the TV. Never auto-recovered; surfaces as `ReplayApiStatus::Unauthorized`.
    Unauthorized,
    /// Too many invalid authentication attempts (429). RePlayOS temporarily
    /// rate-limits further attempts; callers should wait instead of retrying.
    RateLimited { message: String },
    /// Connection refused / timed out. With the measured 0–3 ms localhost
    /// latencies, "slow" means the frontend is down or Net Control is off.
    Unreachable { reason: String },
    /// Non-2xx other than 401 (e.g. `404 Invalid Game`).
    BadStatus { status: u16, message: String },
    /// `200` body that didn't parse as the expected shape.
    Decode { reason: String },
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ApiError::MissingToken => write!(f, "RePlayOS API token is not configured"),
            ApiError::Unauthorized => write!(f, "RePlayOS rejected the Net Control code"),
            ApiError::RateLimited { message } => {
                write!(f, "RePlayOS temporarily rate-limited access: {message}")
            }
            ApiError::Unreachable { reason } => write!(f, "RePlayOS API unreachable: {reason}"),
            ApiError::BadStatus { status, message } => {
                write!(f, "RePlayOS API error (HTTP {status}): {message}")
            }
            ApiError::Decode { reason } => {
                write!(f, "RePlayOS API returned an unexpected response: {reason}")
            }
        }
    }
}

impl std::error::Error for ApiError {}

/// Replay Control's connection state to the RePlayOS API. Broadcast to the
/// client over the events SSE stream and rendered by the onboarding surfaces
/// and the `ReplayApiStatusBanner`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum ReplayApiStatus {
    /// No token stored — onboarding hasn't completed. Setup checklist and the
    /// Net Control settings page own this state; no banner.
    #[default]
    NotConfigured,
    /// Assisted enable is mid-flight; the API being down is expected.
    PendingRestart,
    Active {
        version: String,
    },
    /// Stored token rejected (the code was reset on the TV) — user re-onboards.
    Unauthorized,
    /// RePlayOS can't be remote-controlled. Two causes:
    /// - No Net Control API at all (RePlayOS older than 1.7.x or the feature
    ///   off): detected pre-onboarding by the absence of the
    ///   `system_net_control` key in replay.cfg (`version: None`).
    /// - API present but the firmware is below the [`MIN_SUPPORTED`] floor
    ///   (e.g. 1.7.3, whose config endpoints 404): detected after a successful
    ///   `get_version` whose value parses below 1.7.4 (`version: Some(...)`).
    ///
    /// Either way the user must update RePlayOS on the TV.
    Unsupported {
        version: Option<String>,
    },
    /// Transient: API unreachable while it should be up. Polling keeps
    /// retrying with backoff and self-recovers to `Active` — no user action.
    Error {
        reason: String,
    },
}

impl ReplayApiStatus {
    pub fn is_active(&self) -> bool {
        matches!(self, ReplayApiStatus::Active { .. })
    }
}

/// Sub-state of a loaded game for now-playing surfaces. Derived from
/// `get_status` per the measured mapping: `game_file` empty ⇒ no game (menu);
/// otherwise `halt` ⇒ `Halted`, `view == game_play` ⇒ `Playing`, `paused` ⇒
/// `Paused`, any other view ⇒ `InMenu` (the game stays loaded behind RePlayOS
/// menus — running or paused per the `system_ui_pauses_core` setting).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlayState {
    Playing,
    Paused,
    Halted,
    InMenu,
}

impl PlayState {
    pub fn from_status(view: Option<View>, paused: bool, halted: bool) -> PlayState {
        match (view, halted) {
            (_, true) => PlayState::Halted,
            (Some(View::GamePlay), false) if !paused => PlayState::Playing,
            _ if paused => PlayState::Paused,
            _ => PlayState::InMenu,
        }
    }
}

/// What a `get_status` payload means for now-playing, before library
/// resolution. Pure reduction of a [`StatusResponse`] into a semantic state.
#[derive(Debug, Clone, PartialEq)]
pub enum Classification {
    /// Transient degenerate payload — keep the previous state.
    Hold,
    /// No game loaded (fresh boot, nothing launched since).
    Menu,
    Loaded {
        system: String,
        /// The launched entry's filename — primary resolution key.
        game_name: String,
        /// Absolute path — fallback resolution key.
        game_file: String,
        play_state: PlayState,
    },
}

/// Classify a `get_status` payload into a now-playing [`Classification`].
pub fn classify(status: &StatusResponse) -> Classification {
    if status.is_degenerate() {
        return Classification::Hold;
    }
    if !status.game_loaded() {
        return Classification::Menu;
    }
    let game_file = status.game_file.clone().unwrap_or_default();
    let game_name = status
        .game_name
        .clone()
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| game_file.rsplit('/').next().unwrap_or_default().to_string());
    Classification::Loaded {
        system: status.system.clone().unwrap_or_default(),
        game_name,
        game_file,
        play_state: PlayState::from_status(
            status.view_kind(),
            status.paused.unwrap_or(false),
            status.is_halted(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Captured from the dev Pi, 2026-06-06.
    const REAL_STATUS: &str = r#"{"system":"sega_smd","game_file":"/media/nfs/roms/sega_smd/00 Clean Romset/3 Ninjas Kick Back (USA).md","game_name":"3 Ninjas Kick Back (USA).md","paused":false,"view":"game_play","view_id":2,"core_file":"genesis_plus_gx_libretro.so","core_info":"Genesis Plus  v1.7.4"}"#;

    #[test]
    fn status_parses_real_payload() {
        let status: StatusResponse = serde_json::from_str(REAL_STATUS).unwrap();
        assert!(!status.is_degenerate());
        assert!(status.game_loaded());
        assert_eq!(status.view_kind(), Some(View::GamePlay));
        assert_eq!(
            status.game_name.as_deref(),
            Some("3 Ninjas Kick Back (USA).md")
        );
        assert_eq!(status.paused, Some(false));
    }

    #[test]
    fn status_tolerates_degenerate_payload() {
        // Observed during UI transitions: 200 with fields missing entirely.
        let status: StatusResponse = serde_json::from_str(r#"{"game_file":""}"#).unwrap();
        assert!(status.is_degenerate());
        assert!(!status.game_loaded());
        assert_eq!(status.view_kind(), None);
    }

    #[test]
    fn replay_log_level_reads_string_and_number_encodings() {
        // Device returns it as a JSON string ("1"); tolerate a numeric form too.
        let from_str: ReplayConfigSnapshot =
            serde_json::from_str(r#"{"config":{"system_log_level":"3"}}"#).unwrap();
        assert_eq!(from_str.replay_log_level(), Some(ReplayLogLevel::Error));

        let from_num: ReplayConfigSnapshot =
            serde_json::from_str(r#"{"config":{"system_log_level":1}}"#).unwrap();
        assert_eq!(from_num.replay_log_level(), Some(ReplayLogLevel::Info));

        // Key absent → None (can't show a level).
        let absent: ReplayConfigSnapshot = serde_json::from_str(r#"{"config":{}}"#).unwrap();
        assert_eq!(absent.replay_log_level(), None);
    }

    #[test]
    fn replay_log_level_maps_all_documented_values() {
        use ReplayLogLevel::*;
        assert_eq!(ReplayLogLevel::from_system_value("0"), Debug);
        assert_eq!(ReplayLogLevel::from_system_value("1"), Info);
        assert_eq!(ReplayLogLevel::from_system_value("2"), Warn);
        assert_eq!(ReplayLogLevel::from_system_value("3"), Error);
        assert_eq!(ReplayLogLevel::from_system_value("4"), Disabled);
        assert_eq!(ReplayLogLevel::from_system_value("9"), Unknown);
    }

    #[test]
    fn status_halted_field() {
        let status: StatusResponse =
            serde_json::from_str(r#"{"view_id":2,"halted":true}"#).unwrap();
        assert!(!status.is_degenerate());
        assert!(status.is_halted());

        let status: StatusResponse =
            serde_json::from_str(r#"{"view_id":2,"halted":false}"#).unwrap();
        assert!(!status.is_halted());
    }

    #[test]
    fn status_parses_real_1_7_4_menu_payload() {
        // Captured from the dev Pi on RePlayOS 1.7.4 (menu, no game loaded):
        // `halted` is now a real field and maps onto `halt` via the alias.
        let status: StatusResponse = serde_json::from_str(
            r#"{"system":"replay_menu","game_file":"","game_name":"","paused":false,"halted":false,"view":"system_options","view_id":1,"core_file":"replay_libretro.so","core_info":"RePlay Menu 2.3"}"#,
        )
        .unwrap();
        assert!(!status.game_loaded());
        assert!(!status.is_halted());
        assert_eq!(status.view_kind(), Some(View::SystemOptions));
    }

    #[test]
    fn empty_game_file_means_no_game() {
        let status: StatusResponse =
            serde_json::from_str(r#"{"game_file":"","view_id":0,"paused":false}"#).unwrap();
        assert!(!status.is_degenerate());
        assert!(!status.game_loaded());
    }

    #[test]
    fn config_snapshot_models_nesting() {
        // Real 1.7.4 `get_config?type=replay` body (verified on the dev Pi):
        // {modification_num, config} — NOT the {type,configured,config} the docs claim.
        let snapshot: ReplayConfigSnapshot = serde_json::from_str(
            r#"{"modification_num":0,"config":{"system_storage":"nfs","rcheevos_enabled":"true"}}"#,
        )
        .unwrap();
        assert_eq!(snapshot.modification_num, 0);
        assert_eq!(snapshot.get_str("system_storage"), Some("nfs"));
        assert_eq!(snapshot.get_str("missing"), None);
    }

    #[test]
    fn config_snapshot_tolerates_documented_shape() {
        // Current documented shape; the older modification counter remains
        // optional for compatibility with deployed 1.7/1.8 builds.
        let snapshot: ReplayConfigSnapshot = serde_json::from_str(
            r#"{"type":"replay","configured":true,"config":{"system_storage":"nfs"}}"#,
        )
        .unwrap();
        assert_eq!(snapshot.kind, "replay");
        assert!(snapshot.configured);
        assert_eq!(snapshot.get_str("system_storage"), Some("nfs"));
    }

    #[test]
    fn info_parses_real_1_7_4_payload() {
        // Captured from the dev Pi on RePlayOS 1.7.4 (game loaded).
        let info: InfoResponse = serde_json::from_str(
            r#"{"version":"RePlayOS v1.7.4","model":"Raspberry Pi 5","eeprom":"2025-11-05","cpu_frequency_mhz":2600,"gpu_frequency_mhz":1060,"cpu_temperature_c":59.0,"available_ram_mb":1980,"available_space_bytes":2918821920768,"display":"MORTACA DEV00, ATG","display_resolution":{"width":2560,"height":240,"refresh_hz":60.00},"game_resolution":{"width":320,"height":240,"refresh_hz":60.00}}"#,
        )
        .unwrap();
        assert_eq!(info.model, "Raspberry Pi 5");
        assert_eq!(info.cpu_temperature_c, 59.0);
        assert_eq!(info.available_ram_mb, 1980);
        assert_eq!(
            info.display_resolution,
            Some(Resolution {
                width: 2560,
                height: 240,
                refresh_hz: 60.0
            })
        );
        assert_eq!(info.game_resolution.map(|r| r.width), Some(320));
    }

    #[test]
    fn info_game_resolution_null_at_menu() {
        let info: InfoResponse =
            serde_json::from_str(r#"{"version":"RePlayOS v1.7.4","game_resolution":null}"#)
                .unwrap();
        assert_eq!(info.game_resolution, None);
    }

    #[test]
    fn listed_features_require_active_insider_access() {
        let mut info: InfoResponse = serde_json::from_str(
            r#"{"insider_enabled":false,"insider_features":["gamecube","playstation2","future_feature"]}"#,
        ).unwrap();
        assert!(info.insider.feature_locked("gamecube"));
        assert!(info.insider.feature_locked("playstation2"));
        assert!(!info.insider.feature_locked("dreamcast"));
        assert!(info.insider.feature_locked("future_feature"));
        info.insider.insider_enabled = Some(true);
        assert!(!info.insider.feature_locked("gamecube"));
        assert!(!info.insider.feature_locked("playstation2"));
    }

    #[test]
    fn absent_insider_fields_and_unlisted_features_do_not_require_insider() {
        for payload in [
            "{}",
            r#"{"insider_enabled":false}"#,
            r#"{"insider_features":["gamecube"]}"#,
            r#"{"insider_enabled":false,"insider_features":["replays","update_channel"]}"#,
        ] {
            let info: InfoResponse = serde_json::from_str(payload).unwrap();
            assert!(!info.insider.feature_locked("playstation2"), "{payload}");
        }
    }

    #[test]
    fn media_status_disc_info() {
        // Captured shape from the 4-disc Slam City session, 2026-06-07.
        let media: MediaStatus = serde_json::from_str(
            r#"{"available":true,"tray_open":false,"current_index":1,"current_number":2,"count":4,"images":[{"index":0,"number":1,"label":"Disc 1"},{"index":1,"number":2,"label":"Disc 2"},{"index":2,"number":3,"label":"Disc 3"},{"index":3,"number":4,"label":"Disc 4"}]}"#,
        )
        .unwrap();
        assert_eq!(
            media.disc_info(),
            Some(DiscInfo {
                number: 2,
                count: 4
            })
        );

        let unavailable: MediaStatus =
            serde_json::from_str(r#"{"available":false,"count":0}"#).unwrap();
        assert_eq!(unavailable.disc_info(), None);
    }

    #[test]
    fn version_support_precedes_insider_access() {
        let mut capabilities = DeviceCapabilities {
            version: "RePlayOS v1.8.0".into(),
            insider: InsiderCapabilities {
                insider_enabled: Some(true),
                insider_features: vec!["vulkan".into()],
            },
            vulkan_available: true,
            video_engine: Some("vulkan".into()),
        };
        for feature in [
            ReplayFeature::GameCube,
            ReplayFeature::PlayStation2,
            ReplayFeature::LinkPlay,
        ] {
            assert_eq!(
                capabilities.restriction(feature),
                Some(FeatureRestriction::RequiresVersion(2, 0, 0))
            );
        }
        assert_eq!(capabilities.restriction(ReplayFeature::GameSettings), None);
        assert_eq!(capabilities.restriction(ReplayFeature::BasicPlaytime), None);
        for version in ["2.0", "RePlayOS v2.0.0-beta", "2.0.47", "3.0.0"] {
            capabilities.version = version.into();
            assert_eq!(capabilities.restriction(ReplayFeature::GameCube), None);
            assert_eq!(capabilities.restriction(ReplayFeature::LinkPlay), None);
        }
        capabilities.insider.insider_enabled = Some(false);
        capabilities.insider.insider_features = vec!["gamecube".into(), "vulkan".into()];
        assert_eq!(
            capabilities.restriction(ReplayFeature::GameCube),
            Some(FeatureRestriction::InsiderRequired)
        );
        assert_eq!(
            capabilities.restriction(ReplayFeature::PlayStation2),
            Some(FeatureRestriction::InsiderRequired)
        );
        capabilities.insider.insider_enabled = Some(true);
        assert_eq!(capabilities.restriction(ReplayFeature::GameCube), None);
        assert_eq!(capabilities.restriction(ReplayFeature::PlayStation2), None);
        capabilities.insider.insider_enabled = None;
        assert_eq!(
            capabilities.restriction(ReplayFeature::GameCube),
            Some(FeatureRestriction::InsiderRequired)
        );
        capabilities.version = "unknown".into();
        assert_eq!(
            capabilities.restriction(ReplayFeature::LinkPlay),
            Some(FeatureRestriction::UnknownVersion)
        );
    }

    #[test]
    fn replayos_2_0_52_systems_have_version_and_dolphin_gates() {
        let mut capabilities = DeviceCapabilities {
            version: "RePlayOS v2.0.51".into(),
            insider: InsiderCapabilities {
                insider_enabled: Some(true),
                insider_features: vec!["gamecube".into(), "vulkan".into()],
            },
            vulkan_available: true,
            video_engine: Some("vulkan".into()),
        };
        for feature in [
            ReplayFeature::Wii,
            ReplayFeature::Triforce,
            ReplayFeature::VirtualBoy,
        ] {
            assert_eq!(
                capabilities.restriction(feature),
                Some(FeatureRestriction::RequiresVersion(2, 0, 52))
            );
        }
        capabilities.version = "RePlayOS v2.0.52".into();
        capabilities.insider.insider_enabled = Some(false);
        for feature in [ReplayFeature::Wii, ReplayFeature::Triforce] {
            assert_eq!(
                capabilities.restriction(feature),
                Some(FeatureRestriction::InsiderRequired)
            );
        }
        assert_eq!(capabilities.restriction(ReplayFeature::VirtualBoy), None);
        capabilities.insider.insider_enabled = Some(true);
        assert_eq!(capabilities.restriction(ReplayFeature::Wii), None);
        assert_eq!(capabilities.restriction(ReplayFeature::Triforce), None);
    }

    #[test]
    fn vulkan_launch_gate_accepts_public_vulkan_and_checks_selected_renderer() {
        let mut capabilities = DeviceCapabilities {
            version: "RePlayOS v2.0.59".into(),
            insider: InsiderCapabilities {
                insider_enabled: Some(false),
                insider_features: vec![],
            },
            vulkan_available: true,
            video_engine: Some("opengles".into()),
        };
        for feature in [
            ReplayFeature::GameCube,
            ReplayFeature::Wii,
            ReplayFeature::Triforce,
            ReplayFeature::PlayStation2,
        ] {
            assert_eq!(
                capabilities.restriction(feature),
                Some(FeatureRestriction::VulkanRequired)
            );
        }
        capabilities.video_engine = Some("vulkan".into());
        for feature in [
            ReplayFeature::GameCube,
            ReplayFeature::Wii,
            ReplayFeature::Triforce,
            ReplayFeature::PlayStation2,
        ] {
            assert_eq!(capabilities.restriction(feature), None);
        }
        capabilities.insider.insider_features.push("vulkan".into());
        assert_eq!(
            capabilities.restriction(ReplayFeature::Wii),
            Some(FeatureRestriction::InsiderRequired)
        );
        capabilities.insider.insider_enabled = Some(true);
        assert_eq!(capabilities.restriction(ReplayFeature::Wii), None);
        assert_eq!(capabilities.restriction(ReplayFeature::VirtualBoy), None);
        capabilities.vulkan_available = false;
        assert_eq!(
            capabilities.restriction(ReplayFeature::Wii),
            Some(FeatureRestriction::VulkanUnavailable)
        );
        assert_eq!(capabilities.restriction(ReplayFeature::VirtualBoy), None);
    }

    #[test]
    fn vulkan_hardware_gate_uses_model_not_insider_feature_membership() {
        let info: InfoResponse = serde_json::from_str(
            r#"{"version":"RePlayOS v2.0.59","model":"Raspberry Pi 5","insider_enabled":false,"insider_features":[]}"#,
        )
        .unwrap();
        let mut capabilities = DeviceCapabilities::from(info);
        assert!(capabilities.vulkan_available);
        capabilities.video_engine = Some("vulkan".into());
        assert_eq!(capabilities.restriction(ReplayFeature::GameCube), None);

        let pi4: InfoResponse = serde_json::from_str(
            r#"{"version":"RePlayOS v2.0.59","model":"Raspberry Pi 4 Model B Rev 1.5","insider_enabled":true,"insider_features":["vulkan"]}"#,
        )
        .unwrap();
        let mut capabilities = DeviceCapabilities::from(pi4);
        assert!(!capabilities.vulkan_available);
        capabilities.video_engine = Some("vulkan".into());
        assert_eq!(
            capabilities.restriction(ReplayFeature::GameCube),
            Some(FeatureRestriction::VulkanUnavailable)
        );
    }

    #[test]
    fn replayos_2_1_public_dolphin_and_insider_ps2() {
        let info: InfoResponse = serde_json::from_str(
            r#"{"version":"RePlayOS v2.1.0","model":"Raspberry Pi 5","insider_enabled":false,"insider_features":["playstation2"]}"#,
        )
        .unwrap();
        let mut capabilities = DeviceCapabilities::from(info);
        capabilities.video_engine = Some("vulkan".into());
        for feature in [
            ReplayFeature::GameCube,
            ReplayFeature::Wii,
            ReplayFeature::Triforce,
        ] {
            assert_eq!(capabilities.restriction(feature), None);
        }
        assert_eq!(
            capabilities.restriction(ReplayFeature::PlayStation2),
            Some(FeatureRestriction::InsiderRequired)
        );
        capabilities.video_engine = Some("opengles".into());
        assert_eq!(
            capabilities.restriction(ReplayFeature::GameCube),
            Some(FeatureRestriction::VulkanRequired)
        );
        capabilities.video_engine = Some("vulkan".into());
        capabilities.vulkan_available = false;
        assert_eq!(
            capabilities.restriction(ReplayFeature::GameCube),
            Some(FeatureRestriction::VulkanUnavailable)
        );
    }

    #[test]
    fn replayos_2_1_folder_config_kind_uses_api_value() {
        assert_eq!(ConfigKind::Folder.as_str(), "folder");
    }

    #[test]
    fn expanded_playtime_preserves_missing_and_zero_values() {
        let old: PlaytimeResponse =
            serde_json::from_str(r#"{"tracking_enabled":true,"all_seconds":42}"#).unwrap();
        assert_eq!(old.all_seconds, 42);
        assert_eq!(old.session_seconds, None);
        assert_eq!(old.week_seconds, None);
        assert_eq!(old.games_played, None);
        assert_eq!(old.longest_session_seconds, None);
        let partial: PlaytimeResponse = serde_json::from_str(
            r#"{"tracking_enabled":true,"session_seconds":0,"games_played":0,"week_seconds":null}"#,
        )
        .unwrap();
        assert_eq!(partial.session_seconds, Some(0));
        assert_eq!(partial.games_played, Some(0));
        assert_eq!(partial.week_seconds, None);
        assert_eq!(partial.longest_session_seconds, None);
    }

    #[test]
    fn play_state_mapping() {
        use PlayState::*;
        assert_eq!(
            PlayState::from_status(Some(View::GamePlay), false, false),
            Playing
        );
        assert_eq!(
            PlayState::from_status(Some(View::GamePlay), true, false),
            Paused
        );
        assert_eq!(
            PlayState::from_status(Some(View::GamePlay), true, true),
            Halted
        );
        assert_eq!(
            PlayState::from_status(Some(View::GameOptions), true, false),
            Paused
        );
        assert_eq!(
            PlayState::from_status(Some(View::SystemList), false, false),
            InMenu
        );
        assert_eq!(PlayState::from_status(None, false, false), InMenu);
    }

    #[test]
    fn api_error_body_message() {
        let body: ApiErrorBody =
            serde_json::from_str(r#"{"error":"Invalid Game","detail":"Game file not found"}"#)
                .unwrap();
        assert_eq!(
            body.message().as_deref(),
            Some("Invalid Game: Game file not found")
        );
        assert_eq!(ApiErrorBody::default().message(), None);
    }

    #[test]
    fn version_parses_standard_and_padded_forms() {
        assert_eq!(parse_replayos_version("RePlayOS v1.7.4"), Some((1, 7, 4)));
        assert_eq!(parse_replayos_version("v1.7.10"), Some((1, 7, 10)));
        assert_eq!(parse_replayos_version("1.8.0"), Some((1, 8, 0)));
        assert_eq!(parse_replayos_version("2.0.0"), Some((2, 0, 0)));
        // Missing components default to 0.
        assert_eq!(parse_replayos_version("RePlayOS v1.8"), Some((1, 8, 0)));
        assert_eq!(parse_replayos_version("v2"), Some((2, 0, 0)));
        // Trailing suffixes are ignored.
        assert_eq!(
            parse_replayos_version("RePlayOS v2.0.0-beta"),
            Some((2, 0, 0))
        );
        assert_eq!(parse_replayos_version("1.7.4 (dev)"), Some((1, 7, 4)));
    }

    #[test]
    fn version_parse_rejects_unparseable() {
        assert_eq!(parse_replayos_version(""), None);
        assert_eq!(parse_replayos_version("RePlayOS"), None);
        assert_eq!(parse_replayos_version("unknown"), None);
        assert_eq!(parse_replayos_version("v.x.y"), None);
    }

    #[test]
    fn is_supported_at_exact_minimum() {
        assert!(is_supported_replayos_version("RePlayOS v1.8.0"));
    }

    #[test]
    fn is_supported_above_minimum() {
        assert!(is_supported_replayos_version("RePlayOS v1.8.1"));
        assert!(is_supported_replayos_version("RePlayOS v2.0.0"));
    }

    #[test]
    fn is_unsupported_below_minimum() {
        assert!(!is_supported_replayos_version("RePlayOS v1.7.10"));
        assert!(!is_supported_replayos_version("RePlayOS v1.7.3"));
        assert!(!is_supported_replayos_version("RePlayOS v1.6.9"));
        assert!(!is_supported_replayos_version("RePlayOS v1.0.0"));
        assert!(!is_supported_replayos_version("v0.9"));
    }

    #[test]
    fn unparseable_version_fails_open() {
        // A version string we can't parse is treated as supported so a future
        // format change doesn't lock users out.
        assert!(is_supported_replayos_version("RePlayOS"));
        assert!(is_supported_replayos_version(""));
        assert!(is_supported_replayos_version("unknown"));
    }

    #[test]
    fn replay_api_status_serde_round_trip() {
        for status in [
            ReplayApiStatus::NotConfigured,
            ReplayApiStatus::PendingRestart,
            ReplayApiStatus::Active {
                version: "RePlayOS v1.7.4".into(),
            },
            ReplayApiStatus::Unauthorized,
            ReplayApiStatus::Unsupported { version: None },
            ReplayApiStatus::Error {
                reason: "down".into(),
            },
        ] {
            let json = serde_json::to_string(&status).unwrap();
            let back: ReplayApiStatus = serde_json::from_str(&json).unwrap();
            assert_eq!(back, status);
        }
    }

    // ── classify ─────────────────────────────────────────────────────

    fn status(json: &str) -> StatusResponse {
        serde_json::from_str(json).expect("status json")
    }

    #[test]
    fn degenerate_payload_holds_previous_state() {
        // Observed during UI transitions: 200 with fields missing entirely.
        assert_eq!(
            classify(&status(r#"{"game_file":""}"#)),
            Classification::Hold
        );
        assert_eq!(classify(&StatusResponse::default()), Classification::Hold);
    }

    #[test]
    fn empty_game_file_is_menu() {
        // Fresh boot baseline (measured): nothing launched yet.
        let s = status(
            r#"{"system":"replay_menu","game_file":"","game_name":"","paused":false,"view":"system_list","view_id":0}"#,
        );
        assert_eq!(classify(&s), Classification::Menu);
    }

    #[test]
    fn game_play_maps_to_playing() {
        let s = status(
            r#"{"system":"sega_smd","game_file":"/media/nfs/roms/sega_smd/00 Clean Romset/Sonic 2.md","game_name":"Sonic 2.md","paused":false,"view":"game_play","view_id":2}"#,
        );
        match classify(&s) {
            Classification::Loaded {
                system,
                game_name,
                play_state,
                ..
            } => {
                assert_eq!(system, "sega_smd");
                assert_eq!(game_name, "Sonic 2.md");
                assert_eq!(play_state, PlayState::Playing);
            }
            other => panic!("expected Loaded, got {other:?}"),
        }
    }

    #[test]
    fn paused_wins_over_view() {
        // ui_pauses_core on: backgrounded game reports paused=true in menus.
        let s = status(
            r#"{"system":"sega_smd","game_file":"/media/nfs/roms/sega_smd/g.md","game_name":"g.md","paused":true,"view":"system_options","view_id":1}"#,
        );
        assert!(matches!(
            classify(&s),
            Classification::Loaded {
                play_state: PlayState::Paused,
                ..
            }
        ));
    }

    #[test]
    fn halted_wins_over_paused() {
        let s = status(
            r#"{"system":"sega_smd","game_file":"/media/nfs/roms/sega_smd/g.md","game_name":"g.md","paused":true,"halted":true,"view":"game_play","view_id":2}"#,
        );
        assert!(matches!(
            classify(&s),
            Classification::Loaded {
                play_state: PlayState::Halted,
                ..
            }
        ));
    }

    #[test]
    fn menu_views_with_loaded_game_are_in_menu() {
        // Measured: with a loaded game the menu flips between views 0/1/3 —
        // game_file decides "loaded", the non-game_play view decides InMenu.
        for view_id in [0, 1, 3] {
            let s = status(&format!(
                r#"{{"system":"sega_smd","game_file":"/media/nfs/roms/sega_smd/g.md","game_name":"g.md","paused":false,"view":"x","view_id":{view_id}}}"#,
            ));
            assert!(
                matches!(
                    classify(&s),
                    Classification::Loaded {
                        play_state: PlayState::InMenu,
                        ..
                    }
                ),
                "view {view_id} should be InMenu"
            );
        }
    }

    #[test]
    fn scummvm_resolution_key_is_game_name() {
        // Measured: ScummVM's game_file is the inner .svm, but game_name is
        // the launched .m3u — the (system, game_name) key needs no special case.
        let s = status(
            r#"{"system":"scummvm","game_file":"/media/nfs/roms/scummvm/3 Skulls (CD Spanish)/3 Skulls (CD Spanish).svm","game_name":"3 Skulls (CD Spanish).m3u","paused":false,"view":"game_play","view_id":2}"#,
        );
        match classify(&s) {
            Classification::Loaded { game_name, .. } => {
                assert_eq!(game_name, "3 Skulls (CD Spanish).m3u");
            }
            other => panic!("expected Loaded, got {other:?}"),
        }
    }

    #[test]
    fn missing_game_name_falls_back_to_game_file_basename() {
        let s = status(
            r#"{"system":"sega_smd","game_file":"/media/nfs/roms/sega_smd/sub/Game.md","paused":false,"view":"game_play","view_id":2}"#,
        );
        assert!(matches!(
            classify(&s),
            Classification::Loaded { game_name, .. } if game_name == "Game.md"
        ));
    }
}
