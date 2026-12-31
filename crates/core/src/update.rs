use semver::Version;
use serde::{Deserialize, Serialize};

/// An available update discovered in the signed catalog.
/// Asset download URLs are NOT stored — resolved fresh at download time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AvailableUpdate {
    pub version: String,
    pub tag: String,
    pub prerelease: bool,
    pub insiders: bool,
    pub release_notes_url: String,
    pub published_at: String,
}

/// One release's notes, shown in the in-app changelog (newest-first) so users
/// can read everything that landed since their running version without leaving
/// the app. `notes_html` is the release body rendered to a safe HTML subset
/// server-side (raw HTML stripped); the client injects it directly.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChangelogEntry {
    pub version: String,
    pub tag: String,
    pub prerelease: bool,
    pub insiders: bool,
    pub published_at: String,
    pub notes_html: String,
    pub release_url: String,
}

/// The in-app changelog payload: the releases newer than the running version
/// (newest first) plus the active channel, which the banner uses to decide
/// whether prerelease entries are shown by default (Beta) or hidden behind a
/// "show betas" toggle (Stable).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UpdateChangelog {
    pub channel: UpdateChannel,
    pub entries: Vec<ChangelogEntry>,
    #[serde(default)]
    pub load_failed: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UpdateCheck {
    pub installable: Option<AvailableUpdate>,
    #[serde(default)]
    pub beta_available: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum UpdateState {
    Checked(UpdateCheck),
    Restarting { expected_version: String },
}

impl Default for UpdateState {
    fn default() -> Self {
        Self::Checked(UpdateCheck::default())
    }
}

impl UpdateState {
    pub fn installable(&self) -> Option<&AvailableUpdate> {
        match self {
            Self::Checked(check) => check.installable.as_ref(),
            Self::Restarting { .. } => None,
        }
    }
}

/// Compare two semver version strings.
/// Returns true if `candidate` is strictly newer than `current`.
pub fn is_newer(current: &str, candidate: &str) -> bool {
    newer_version(current, candidate).is_some()
}

pub fn can_install_update(current: &str, tag: &str) -> bool {
    let candidate = tag.strip_prefix('v').unwrap_or(tag);
    current == candidate || is_newer(current, candidate)
}

pub fn newer_version(current: &str, candidate: &str) -> Option<Version> {
    let from = Version::parse(current).ok()?;
    let to = Version::parse(candidate).ok()?;
    (to > from).then_some(to)
}

/// Validate that a version/tag string is safe for shell interpolation.
pub fn validate_version(version: &str) -> bool {
    let v = version.strip_prefix('v').unwrap_or(version);
    !v.is_empty()
        && v.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
}

/// Early access and beta testing are independent preferences.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum UpdateChannel {
    #[default]
    Stable,
    Beta,
    Insiders,
    InsidersBeta,
}

impl UpdateChannel {
    pub fn early_access(self) -> bool {
        matches!(self, Self::Insiders | Self::InsidersBeta)
    }

    pub fn betas(self) -> bool {
        matches!(self, Self::Beta | Self::InsidersBeta)
    }

    pub fn preferences(early: bool, betas: bool) -> Self {
        match (early, betas) {
            (false, false) => Self::Stable,
            (false, true) => Self::Beta,
            (true, false) => Self::Insiders,
            (true, true) => Self::InsidersBeta,
        }
    }

    pub fn effective(self, active: bool) -> Self {
        Self::preferences(self.early_access() && active, self.betas())
    }

    pub fn accepts(self, release: &AvailableUpdate) -> bool {
        (!release.insiders || self.early_access()) && (!release.prerelease || self.betas())
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Beta => "beta",
            Self::Insiders => "insiders",
            Self::InsidersBeta => "insiders-beta",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "stable" => Some(Self::Stable),
            "beta" => Some(Self::Beta),
            "insiders" => Some(Self::Insiders),
            "insiders-beta" => Some(Self::InsidersBeta),
            _ => None,
        }
    }

    pub fn from_str_value(s: &str) -> Self {
        Self::parse(s).unwrap_or_default()
    }
}

/// Temp directory for all update runtime state.
pub const UPDATE_DIR: &str = "/var/tmp/replay-control-update";
/// Lock file outside the update directory (survives nukes).
pub const UPDATE_LOCK: &str = "/var/tmp/replay-control-update.lock";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_accepts_newer_releases_and_reinstalls_but_rejects_downgrades() {
        assert!(can_install_update("1.3.1", "v1.3.1"));
        assert!(can_install_update("1.3.1", "1.4.0-beta.1"));
        assert!(can_install_update("1.3.1", "v2.0.0-beta.1"));
        assert!(can_install_update("1.3.1", "2.0.0"));
        assert!(!can_install_update("1.3.1", "v1.3.0"));
        assert!(!can_install_update("1.3.1", "vv1.4.0"));
    }

    #[test]
    fn newer_patch() {
        assert!(is_newer("0.1.0", "0.1.1"));
    }

    #[test]
    fn newer_minor() {
        assert!(is_newer("0.1.0", "0.2.0"));
    }

    #[test]
    fn newer_major() {
        assert!(is_newer("0.1.0", "1.0.0"));
    }

    #[test]
    fn same_version() {
        assert!(!is_newer("0.1.0", "0.1.0"));
    }

    #[test]
    fn older_version() {
        assert!(!is_newer("0.2.0", "0.1.0"));
    }

    #[test]
    fn prerelease_lower_than_release() {
        assert!(!is_newer("0.1.0", "0.1.0-beta.4"));
    }

    #[test]
    fn prerelease_newer_than_older_release() {
        assert!(is_newer("0.1.0", "0.2.0-beta.1"));
    }

    #[test]
    fn prerelease_ordering() {
        assert!(is_newer("0.2.0-beta.1", "0.2.0-beta.2"));
    }

    #[test]
    fn invalid_current() {
        assert!(!is_newer("not-semver", "0.1.0"));
    }

    #[test]
    fn invalid_candidate() {
        assert!(!is_newer("0.1.0", "not-semver"));
    }

    #[test]
    fn both_invalid() {
        assert!(!is_newer("garbage", "also-garbage"));
    }

    #[test]
    fn validate_version_valid() {
        assert!(validate_version("v0.1.0"));
        assert!(validate_version("0.1.0-beta.4"));
        assert!(!validate_version("1.0.0+build123"));
    }

    #[test]
    fn validate_version_invalid() {
        assert!(!validate_version(""));
        assert!(!validate_version("v"));
        assert!(!validate_version("1.0; rm -rf /"));
        assert!(!validate_version("$(evil)"));
    }

    #[test]
    fn update_state_default_is_none() {
        assert!(UpdateState::default().installable().is_none());
    }

    #[test]
    fn update_channel_from_str() {
        assert_eq!(
            UpdateChannel::from_str_value("stable"),
            UpdateChannel::Stable
        );
        assert_eq!(UpdateChannel::from_str_value("beta"), UpdateChannel::Beta);
        assert_eq!(
            UpdateChannel::from_str_value("invalid"),
            UpdateChannel::Stable
        );
        assert_eq!(UpdateChannel::from_str_value(""), UpdateChannel::Stable);
    }

    #[test]
    fn update_channel_as_str() {
        assert_eq!(UpdateChannel::Stable.as_str(), "stable");
        assert_eq!(UpdateChannel::Beta.as_str(), "beta");
    }

    #[test]
    fn validate_version_edge_cases() {
        assert!(validate_version("0.1.0"));
        assert!(validate_version("v0.1.0"));
        assert!(validate_version("0.1.0-beta.4"));
        assert!(validate_version("1.0.0-rc1"));
        assert!(!validate_version(""));
        assert!(!validate_version("v"));
        assert!(!validate_version("1.0.0+build")); // + not allowed (shell mismatch)
        assert!(!validate_version("$(cmd)"));
        assert!(!validate_version("1.0; rm -rf /"));
        assert!(!validate_version("v1.0\"malicious"));
    }

    #[test]
    fn update_state_serialization_roundtrip() {
        let states = vec![
            UpdateState::default(),
            UpdateState::Checked(UpdateCheck {
                installable: Some(AvailableUpdate {
                    version: "0.3.0".to_string(),
                    tag: "v0.3.0".to_string(),
                    prerelease: false,
                    insiders: false,
                    release_notes_url: String::new(),
                    published_at: String::new(),
                }),
                beta_available: false,
            }),
            UpdateState::Restarting {
                expected_version: "0.3.0".to_string(),
            },
        ];
        for state in states {
            let json = serde_json::to_string(&state).unwrap();
            let deserialized: UpdateState = serde_json::from_str(&json).unwrap();
            assert_eq!(state, deserialized);
        }
    }
}
