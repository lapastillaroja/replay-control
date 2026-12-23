use super::replay_api::ReplayApi;
use replay_control_core::replay_api::{ReplayApiStatus, parse_replayos_version};
use replay_control_core::update::UpdateChannel;
use replay_control_core_server::settings::{self, SettingsStore};

pub const ENDPOINT: &str = "https://replay-control-analytics.bubbleb.workers.dev/ping";

/// Anonymous analytics ping payload.
#[derive(Debug, serde::Serialize)]
pub struct PingRequest {
    pub event: String,
    pub install_id: String,
    pub version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replayos_version: Option<String>,
    pub arch: String,
    pub channel: String,
}

/// Pure HTTP analytics client — no settings, no storage, no UUID generation.
pub struct AnalyticsClient {
    client: reqwest::Client,
    endpoint: String,
}

impl AnalyticsClient {
    /// Production constructor — accepts a shared HTTP client and endpoint URL.
    pub fn new(client: reqwest::Client, endpoint: impl Into<String>) -> Self {
        Self {
            client,
            endpoint: endpoint.into(),
        }
    }

    #[cfg(test)]
    pub fn with_endpoint(endpoint: impl Into<String>) -> Self {
        Self {
            client: reqwest::Client::new(),
            endpoint: endpoint.into(),
        }
    }

    /// Send a POST request with the given ping payload.
    ///
    /// Returns `true` on 2xx, `false` otherwise. Errors are logged as warnings.
    pub async fn send(&self, ping: &PingRequest) -> bool {
        tracing::debug!("Analytics ping: {ping:?}");

        let result = self.client.post(&self.endpoint).json(ping).send().await;

        match result {
            Ok(resp) => resp.status().is_success(),
            Err(e) => {
                tracing::warn!("Analytics ping failed: {e}");
                false
            }
        }
    }
}

/// Report only the numeric release, never the raw status or a build label.
fn replayos_version(status: ReplayApiStatus) -> Option<String> {
    let version = match status {
        ReplayApiStatus::Active { version }
        | ReplayApiStatus::Unsupported {
            version: Some(version),
        } => version,
        _ => return None,
    };
    let (major, minor, patch) = parse_replayos_version(&version)?;
    Some(format!("{major}.{minor}.{patch}"))
}

/// Build an analytics ping from current settings, or `None` if analytics is disabled.
///
/// Returns `Some((ping, is_install))` where `is_install` is `true` when this is a new version.
/// Generates and persists a new install ID if one doesn't exist or is invalid.
pub fn build_analytics_ping(
    store: &SettingsStore,
    api: Option<&ReplayApi>,
) -> Option<(PingRequest, bool)> {
    let mut app_settings = store.load();

    if !app_settings.analytics_enabled() {
        return None;
    }

    let install_id = match app_settings
        .install_id()
        .and_then(|v| uuid::Uuid::parse_str(v).ok())
    {
        Some(id) => id.to_string(),
        None => {
            let id = uuid::Uuid::new_v4().to_string();
            app_settings.set_install_id(&id);
            let _ = store.save(&app_settings);
            id
        }
    };

    let current_version = crate::VERSION;
    let is_install = app_settings.version_last_reported() != Some(current_version);

    let channel = UpdateChannel::from_str_value(app_settings.update_channel());

    let ping = PingRequest {
        event: if is_install { "install" } else { "heartbeat" }.to_string(),
        install_id,
        version: current_version.to_string(),
        replayos_version: api.and_then(|api| replayos_version(api.status())),
        arch: std::env::consts::ARCH.to_string(),
        channel: channel.as_str().to_string(),
    };

    Some((ping, is_install))
}

/// Persist the current version as `version_last_reported`.
pub fn mark_version_reported(store: &SettingsStore) {
    let _ = settings::write_version_last_reported(store, crate::VERSION);
}

#[cfg(test)]
mod tests {
    use super::{
        AnalyticsClient, PingRequest, ReplayApiStatus, SettingsStore, build_analytics_ping,
        mark_version_reported, replayos_version, settings,
    };

    fn settings_path(store: &SettingsStore) -> std::path::PathBuf {
        store.dir().join("settings.cfg")
    }

    fn write_settings(store: &SettingsStore, content: &str) {
        let path = settings_path(store);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, content).unwrap();
    }

    fn read_settings(store: &SettingsStore) -> String {
        std::fs::read_to_string(settings_path(store)).unwrap_or_default()
    }

    fn make_store() -> SettingsStore {
        let dir =
            std::env::temp_dir().join(format!("replay-analytics-test-{}", uuid::Uuid::new_v4()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        SettingsStore::new(dir)
    }

    #[test]
    fn reports_only_known_numeric_firmware_versions() {
        for (status, expected) in [
            (
                ReplayApiStatus::Active {
                    version: "RePlayOS v2.2.19-beta".into(),
                },
                Some("2.2.19"),
            ),
            (
                ReplayApiStatus::Unsupported {
                    version: Some("v1.7.3".into()),
                },
                Some("1.7.3"),
            ),
            (
                ReplayApiStatus::Active {
                    version: "RePlayOS".into(),
                },
                None,
            ),
            (ReplayApiStatus::Unsupported { version: None }, None),
            (ReplayApiStatus::NotConfigured, None),
            (ReplayApiStatus::Unauthorized, None),
            (ReplayApiStatus::PendingRestart, None),
            (
                ReplayApiStatus::Error {
                    reason: "HTTP 500".into(),
                },
                None,
            ),
        ] {
            assert_eq!(replayos_version(status).as_deref(), expected);
        }
    }

    #[test]
    fn build_ping_returns_install_on_new_version() {
        let store = make_store();
        let (ping, is_install) = build_analytics_ping(&store, None).unwrap();
        assert!(
            serde_json::to_value(&ping)
                .unwrap()
                .get("replayos_version")
                .is_none()
        );
        assert!(is_install);
        assert_eq!(ping.event, "install");
        std::fs::remove_dir_all(store.dir()).ok();
    }

    #[test]
    fn build_ping_returns_heartbeat_after_version_reported() {
        let store = make_store();
        write_settings(
            &store,
            &format!("version_last_reported = \"{}\"\n", crate::VERSION),
        );
        let (ping, is_install) = build_analytics_ping(&store, None).unwrap();
        assert!(!is_install);
        assert_eq!(ping.event, "heartbeat");
        std::fs::remove_dir_all(store.dir()).ok();
    }

    #[test]
    fn build_ping_returns_none_when_opted_out() {
        let store = make_store();
        write_settings(&store, "analytics = \"false\"\n");
        assert!(build_analytics_ping(&store, None).is_none());
        std::fs::remove_dir_all(store.dir()).ok();
    }

    #[test]
    fn analytics_preference_can_be_enabled_after_opt_out() {
        let store = make_store();
        settings::write_analytics(&store, false).unwrap();
        assert!(build_analytics_ping(&store, None).is_none());
        settings::write_analytics(&store, true).unwrap();
        assert!(build_analytics_ping(&store, None).is_some());
        std::fs::remove_dir_all(store.dir()).ok();
    }

    #[test]
    fn build_ping_replaces_invalid_uuid() {
        let store = make_store();
        write_settings(&store, "install_id = \"not-a-uuid\"\n");
        let (ping, _) = build_analytics_ping(&store, None).unwrap();
        uuid::Uuid::parse_str(&ping.install_id).expect("install_id should be a valid UUID");
        assert!(
            !read_settings(&store).contains("not-a-uuid"),
            "invalid UUID should have been replaced"
        );
        std::fs::remove_dir_all(store.dir()).ok();
    }

    #[test]
    fn mark_version_reported_persists_version() {
        let store = make_store();
        mark_version_reported(&store);
        let content = read_settings(&store);
        assert!(content.contains("version_last_reported"));
        assert!(content.contains(crate::VERSION));
        std::fs::remove_dir_all(store.dir()).ok();
    }

    #[tokio::test]
    async fn send_returns_true_on_2xx() {
        let mut server = mockito::Server::new_async().await;
        let _mock = server
            .mock("POST", "/ping")
            .with_status(200)
            .create_async()
            .await;
        let client = AnalyticsClient::with_endpoint(format!("{}/ping", server.url()));
        let ping = PingRequest {
            event: "install".to_string(),
            install_id: "00000000-0000-0000-0000-000000000000".to_string(),
            version: crate::VERSION.to_string(),
            replayos_version: None,
            arch: std::env::consts::ARCH.to_string(),
            channel: "stable".to_string(),
        };
        assert!(client.send(&ping).await);
    }

    #[tokio::test]
    async fn send_returns_false_on_5xx() {
        let mut server = mockito::Server::new_async().await;
        let _mock = server
            .mock("POST", "/ping")
            .with_status(500)
            .create_async()
            .await;
        let client = AnalyticsClient::with_endpoint(format!("{}/ping", server.url()));
        let ping = PingRequest {
            event: "heartbeat".to_string(),
            install_id: "00000000-0000-0000-0000-000000000000".to_string(),
            version: crate::VERSION.to_string(),
            replayos_version: None,
            arch: std::env::consts::ARCH.to_string(),
            channel: "stable".to_string(),
        };
        assert!(!client.send(&ping).await);
    }
}
