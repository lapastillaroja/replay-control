//! Native client for the official RePlayOS REST API.
//!
//! Pure wire types live in `replay_control_core::replay_api` (re-exported
//! here); this module adds the HTTP client on top of the shared `reqwest`
//! client. All endpoints are GET; auth is the `X-RePlay-Token` header.
//!
//! Error classification keeps full fidelity (see `ApiError`): 401 means the
//! token was rejected, refused/timeout means the frontend is down or Net
//! Control is off, and other non-2xx statuses carry RePlayOS's
//! `{"error","detail"}` body as the message.
//!
//! Player commands, save states, messages, and configuration are supported.
//! Disc status is read-only; disc switching and tray commands are not exposed.

pub use replay_control_core::replay_api::*;

use std::sync::{Arc, RwLock};
use std::time::Duration;

use serde::de::DeserializeOwned;

use crate::http::shared_client;
use replay_control_core::replay_settings::{ActiveGameIdentity, OverrideScope};

const TOKEN_HEADER: &str = "X-RePlay-Token";

/// Measured localhost latencies are 0–3 ms; if the API doesn't answer within
/// this, the frontend is effectively down — that *is* the signal.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(1);

/// Client for the RePlayOS API. Cheap to clone; the token slot is shared so
/// re-onboarding can swap it in place (never auto-swapped on 401).
#[derive(Clone)]
pub struct ReplayApiClient {
    base_url: Arc<str>,
    token: Arc<RwLock<Option<String>>>,
    timeout: Duration,
}

impl ReplayApiClient {
    pub fn new(base_url: impl Into<String>, token: Option<String>) -> Self {
        Self {
            base_url: base_url.into().trim_end_matches('/').into(),
            token: Arc::new(RwLock::new(token.filter(|t| !t.is_empty()))),
            timeout: DEFAULT_TIMEOUT,
        }
    }

    /// Client for the device-local API (`http://127.0.0.1:55356/api/v1`).
    pub fn local(token: Option<String>) -> Self {
        Self::new(LOCAL_BASE_URL, token)
    }

    /// Swap the token this client sends as the `X-RePlay-Token` header —
    /// purely local, nothing is written to RePlayOS. Used only by the
    /// onboarding paths (manual verify, assisted post-restart read) — never
    /// as 401 recovery.
    pub fn swap_local_token(&self, token: Option<String>) {
        *self.token.write().expect("replay api token lock poisoned") =
            token.filter(|t| !t.is_empty());
    }

    pub fn has_token(&self) -> bool {
        self.token
            .read()
            .expect("replay api token lock poisoned")
            .is_some()
    }

    async fn get_json<T: DeserializeOwned>(
        &self,
        endpoint: &str,
        query: &[(&str, String)],
    ) -> Result<T, ApiError> {
        self.get_json_with_auth(endpoint, query, true).await
    }

    async fn get_json_with_auth<T: DeserializeOwned>(
        &self,
        endpoint: &str,
        query: &[(&str, String)],
        authenticated: bool,
    ) -> Result<T, ApiError> {
        let token = authenticated
            .then(|| {
                self.token
                    .read()
                    .expect("replay api token lock poisoned")
                    .clone()
                    .ok_or(ApiError::MissingToken)
            })
            .transpose()?;

        let url = format!("{}/{endpoint}", self.base_url);
        let mut request = shared_client().get(&url).query(query);
        if let Some(token) = token {
            request = request.header(TOKEN_HEADER, token);
        }
        let response =
            request
                .timeout(self.timeout)
                .send()
                .await
                .map_err(|e| ApiError::Unreachable {
                    reason: e.to_string(),
                })?;

        let status = response.status();
        let body = response.text().await.map_err(|e| ApiError::Unreachable {
            reason: e.to_string(),
        })?;

        if status.as_u16() == 401 {
            return Err(ApiError::Unauthorized);
        }
        if status.as_u16() == 429 {
            let message = serde_json::from_str::<ApiErrorBody>(&body)
                .ok()
                .and_then(|parsed| parsed.message())
                .unwrap_or_else(|| "Too Many Requests".to_string());
            return Err(ApiError::RateLimited { message });
        }
        if !status.is_success() {
            let message = serde_json::from_str::<ApiErrorBody>(&body)
                .ok()
                .and_then(|parsed| parsed.message())
                .unwrap_or_else(|| truncate(&body, 200));
            return Err(ApiError::BadStatus {
                status: status.as_u16(),
                message,
            });
        }

        serde_json::from_str(&body).map_err(|e| ApiError::Decode {
            reason: format!("{e}; body: {}", truncate(&body, 200)),
        })
    }

    pub async fn get_version(&self) -> Result<VersionResponse, ApiError> {
        self.get_json_with_auth("get_version", &[], false).await
    }

    pub async fn get_status(&self) -> Result<StatusResponse, ApiError> {
        self.get_json("get_status", &[]).await
    }

    /// Hardware / resource / display info, plus the running game's native
    /// resolution (`get_info`, RePlayOS ≥ 1.7.4).
    pub async fn get_info(&self) -> Result<InfoResponse, ApiError> {
        self.get_json("get_info", &[]).await
    }

    /// Read a config domain (`get_config?type=…`). RePlayOS omits sensitive
    /// `wifi_*`/`nfs_*`/password/token values from the `replay` config.
    pub async fn get_config(&self, kind: ConfigKind) -> Result<ReplayConfigSnapshot, ApiError> {
        self.get_json("get_config", &[("type", kind.as_str().to_string())])
            .await
    }

    pub async fn get_media_status(&self) -> Result<MediaStatus, ApiError> {
        self.get_json("get_media_status", &[]).await
    }

    /// Cumulative tracked play time, optionally filtered to one `system` and/or
    /// `game_file`. Older RePlayOS builds return 404; callers treat that as
    /// unavailable rather than an integration error.
    pub async fn get_playtime(
        &self,
        system: Option<&str>,
        game_file: Option<&str>,
    ) -> Result<PlaytimeResponse, ApiError> {
        let mut query: Vec<(&str, String)> = Vec::new();
        if let Some(system) = system {
            query.push(("system", system.to_string()));
        }
        if let Some(game_file) = game_file {
            query.push(("game_file", game_file.to_string()));
        }
        self.get_json("get_playtime", &query).await
    }

    /// Apply one or more config changes in a single atomic request
    /// (`set_config?type=…&option=…&value=…`, up to 64 pairs). RePlayOS
    /// validates the whole request before writing anything and owns
    /// persistence and side effects, so there is no partial-apply state.
    pub async fn set_config(
        &self,
        kind: ConfigKind,
        changes: &[(&str, &str)],
    ) -> Result<(), ApiError> {
        self.set_config_for_target(kind, changes, None).await
    }

    /// RePlayOS 2 checks the full active game identity immediately before
    /// writing. A mismatch returns `409 Target Changed` without applying changes.
    pub async fn set_override(
        &self,
        scope: OverrideScope,
        identity: &ActiveGameIdentity,
        changes: &[(&str, &str)],
    ) -> Result<(), ApiError> {
        self.set_config_for_target(scope.kind(), changes, Some(identity))
            .await
    }

    /// Only delete the profile the user confirmed. RePlayOS checks these
    /// guards on the frontend thread immediately before removing the file.
    pub async fn delete_override(
        &self,
        scope: OverrideScope,
        target: &ActiveGameIdentity,
    ) -> Result<bool, ApiError> {
        let kind = scope.kind();
        let query = Self::config_query(kind, Some(target));
        match self
            .get_json::<serde_json::Value>("delete_config", &query)
            .await
        {
            Ok(body)
                if body["command"] == "delete_config"
                    && body["type"] == kind.as_str()
                    && body["deleted"] == true =>
            {
                Ok(true)
            }
            Ok(_) => Err(ApiError::Decode {
                reason: "Unconfirmed profile deletion".into(),
            }),
            Err(ApiError::BadStatus {
                status: 404,
                message,
            }) if message == "Configuration Not Found" => Ok(false),
            Err(error) => Err(error),
        }
    }

    fn config_query(
        kind: ConfigKind,
        target: Option<&ActiveGameIdentity>,
    ) -> Vec<(&'static str, String)> {
        let mut query = vec![("type", kind.as_str().to_string())];
        if let Some(target) = target {
            query.push(("system", target.system.clone()));
            if matches!(kind, ConfigKind::Game | ConfigKind::Folder) {
                query.push(("game_file", target.game_file.clone()));
            }
        }
        query
    }

    async fn set_config_for_target(
        &self,
        kind: ConfigKind,
        changes: &[(&str, &str)],
        target: Option<&ActiveGameIdentity>,
    ) -> Result<(), ApiError> {
        let mut query = Self::config_query(kind, target);
        for (option, value) in changes {
            query.push(("option", (*option).to_string()));
            query.push(("value", (*value).to_string()));
        }
        self.get_json::<serde_json::Value>("set_config", &query)
            .await
            .map(|_| ())
    }

    /// Launch a game. `game_file` is relative to the system folder. Works from
    /// the menu and mid-game (including core swaps) without a frontend
    /// restart. Bad paths come back as `BadStatus` with RePlayOS's
    /// "Invalid Game: Game file not found" message.
    pub async fn load_game(&self, system: &str, game_file: &str) -> Result<(), ApiError> {
        self.get_json::<serde_json::Value>(
            "load_game",
            &[
                ("system", system.to_string()),
                ("game_file", game_file.to_string()),
            ],
        )
        .await
        .map(|_| ())
    }

    pub async fn set_cmd(&self, cmd: SetCommand) -> Result<(), ApiError> {
        self.get_json::<serde_json::Value>("set_cmd", &[("cmd", cmd.as_str().to_string())])
            .await
            .map(|_| ())
    }

    /// Save the running game's state. Slots are 1–18 and blind (no occupancy
    /// listing). With no game loaded RePlayOS answers `200` and silently does
    /// nothing — callers gate on play state.
    pub async fn save_state(&self, slot: u8) -> Result<(), ApiError> {
        self.get_json::<serde_json::Value>("save_state", &[("slot", slot.to_string())])
            .await
            .map(|_| ())
    }

    /// Load a saved state. Same slot semantics and silent no-op caveat as
    /// [`Self::save_state`].
    pub async fn load_state(&self, slot: u8) -> Result<(), ApiError> {
        self.get_json::<serde_json::Value>("load_state", &[("slot", slot.to_string())])
            .await
            .map(|_| ())
    }

    /// Show a popup message on the TV. Duration is clamped by RePlayOS to
    /// 1–10 seconds.
    pub async fn set_msg(&self, text: &str, duration_secs: u8) -> Result<(), ApiError> {
        self.get_json::<serde_json::Value>(
            "set_msg",
            &[
                ("text", text.to_string()),
                ("duration", duration_secs.to_string()),
            ],
        )
        .await
        .map(|_| ())
    }
}

fn truncate(text: &str, max: usize) -> String {
    let trimmed = text.trim();
    if trimmed.len() <= max {
        trimmed.to_string()
    } else {
        let mut end = max;
        while !trimmed.is_char_boundary(end) {
            end -= 1;
        }
        format!("{}…", &trimmed[..end])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_utils::{mock_replay_api as serve, refused_replay_api};

    fn client_for(base_url: String) -> ReplayApiClient {
        ReplayApiClient::new(base_url, Some("123456".to_string()))
    }

    #[tokio::test]
    async fn get_status_parses_payload() {
        let base = serve(
            "200 OK",
            r#"{"system":"sega_smd","game_file":"/media/nfs/roms/sega_smd/g.md","game_name":"g.md","paused":false,"view":"game_play","view_id":2,"core_file":"c.so","core_info":"c"}"#,
        );
        let status = client_for(base).get_status().await.unwrap();
        assert!(status.game_loaded());
        assert_eq!(status.view_kind(), Some(View::GamePlay));
    }

    #[tokio::test]
    async fn get_info_parses_payload() {
        let base = serve(
            "200 OK",
            r#"{"version":"RePlayOS v1.7.4","model":"Raspberry Pi 5","cpu_temperature_c":59.0,"available_ram_mb":1980,"display":"MORTACA DEV00, ATG","display_resolution":{"width":2560,"height":240,"refresh_hz":60.0}}"#,
        );
        let info = client_for(base).get_info().await.unwrap();
        assert_eq!(info.model, "Raspberry Pi 5");
        assert_eq!(info.display_resolution.unwrap().width, 2560);
    }

    #[tokio::test]
    async fn unauthorized_is_classified() {
        let base = serve("401 Unauthorized", r#"{"error":"Unauthorized"}"#);
        let err = client_for(base).get_status().await.unwrap_err();
        assert_eq!(err, ApiError::Unauthorized);
    }

    #[tokio::test]
    async fn rate_limit_is_classified() {
        let base = serve("429 Too Many Requests", r#"{"error":"Too Many Requests"}"#);
        let err = client_for(base).get_status().await.unwrap_err();
        assert_eq!(
            err,
            ApiError::RateLimited {
                message: "Too Many Requests".to_string()
            }
        );
    }

    #[tokio::test]
    async fn bad_status_carries_replayos_message() {
        let base = serve(
            "404 Not Found",
            r#"{"error":"Invalid Game","detail":"Game file not found"}"#,
        );
        let err = client_for(base)
            .load_game("sega_smd", "missing.md")
            .await
            .unwrap_err();
        match err {
            ApiError::BadStatus { status, message } => {
                assert_eq!(status, 404);
                assert_eq!(message, "Invalid Game: Game file not found");
            }
            other => panic!("expected BadStatus, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn set_config_accepts_success() {
        let base = serve(
            "200 OK",
            r#"{"command":"set_config","type":"replay","created":false,"updated":true}"#,
        );
        client_for(base)
            .set_config(
                ConfigKind::Replay,
                &[
                    ("rcheevos_username", "player"),
                    ("rcheevos_password", "secret"),
                ],
            )
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn folder_config_snapshot_uses_existing_config_shape() {
        let base = serve(
            "200 OK",
            r#"{"type":"folder","configured":true,"config":{"replay_video_monitor_x":"2"}}"#,
        );
        let folder = client_for(base)
            .get_config(ConfigKind::Folder)
            .await
            .unwrap();
        assert!(folder.configured);
        assert_eq!(folder.get_str("replay_video_monitor_x"), Some("2"));
    }

    #[tokio::test]
    async fn deletion_requires_positive_confirmation_and_classifies_missing_profiles() {
        let target = ActiveGameIdentity {
            system: "nintendo_gc".into(),
            game_file: "/media/nfs/roms/nintendo_gc/Disc 1.iso".into(),
        };
        let system = ReplayApiClient::config_query(ConfigKind::Core, Some(&target));
        assert_eq!(
            system,
            vec![("type", "core".into()), ("system", target.system.clone())]
        );
        let game = ReplayApiClient::config_query(ConfigKind::Game, Some(&target));
        let folder = ReplayApiClient::config_query(OverrideScope::Folder.kind(), Some(&target));
        assert_eq!(folder[0].1, "folder");
        assert_eq!(folder[1..], game[1..]);
        let base = serve(
            "200 OK",
            r#"{"command":"delete_config","type":"folder","deleted":true}"#,
        );
        assert!(
            client_for(base)
                .delete_override(OverrideScope::Folder, &target)
                .await
                .unwrap()
        );
        assert_eq!(game[2], ("game_file", target.game_file.clone()));
        for (status, body, expected) in [
            (
                "200 OK",
                r#"{"command":"delete_config","type":"game","deleted":true}"#,
                Some(true),
            ),
            (
                "200 OK",
                r#"{"command":"delete_config","type":"core","deleted":true}"#,
                None,
            ),
            (
                "200 OK",
                r#"{"command":"delete_config","type":"game","deleted":false}"#,
                None,
            ),
            (
                "404 Not Found",
                r#"{"error":"Configuration Not Found"}"#,
                Some(false),
            ),
            ("404 Not Found", r#"{"error":"Not Found"}"#, None),
            ("409 Conflict", r#"{"error":"Target Changed"}"#, None),
        ] {
            let client = client_for(serve(status, body));
            assert_eq!(
                client
                    .delete_override(OverrideScope::Game, &target)
                    .await
                    .ok(),
                expected
            );
        }
    }

    #[tokio::test]
    async fn game_config_target_is_encoded_and_target_change_is_reported() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::mpsc;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0u8; 4096];
            let length = stream.read(&mut request).unwrap();
            sender
                .send(String::from_utf8_lossy(&request[..length]).into_owned())
                .unwrap();
            let body =
                r#"{"error":"Target Changed","detail":"Active configuration target changed"}"#;
            let response = format!(
                "HTTP/1.1 409 Conflict\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(response.as_bytes()).unwrap();
        });
        let identity = ActiveGameIdentity {
            system: "arcade_fbneo".into(),
            game_file: "/media/nfs/roms/arcade_fbneo/Game One.zip".into(),
        };
        let error = client_for(format!("http://{address}/api/v1"))
            .set_override(
                OverrideScope::Game,
                &identity,
                &[("replay_video_filter", "3")],
            )
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            ApiError::BadStatus { status: 409, ref message } if message.starts_with("Target Changed")
        ));
        let request = receiver.recv_timeout(Duration::from_secs(1)).unwrap();
        let path = request.split_whitespace().nth(1).unwrap();
        let url = reqwest::Url::parse(&format!("http://{address}{path}")).unwrap();
        assert_eq!(url.path(), "/api/v1/set_config");
        let query: Vec<_> = url.query_pairs().collect();
        assert!(query.contains(&("type".into(), "game".into())));
        assert!(query.contains(&("system".into(), "arcade_fbneo".into())));
        assert!(query.contains(&("game_file".into(), identity.game_file.as_str().into())));
        assert!(query.contains(&("option".into(), "replay_video_filter".into())));
        assert!(query.contains(&("value".into(), "3".into())));
    }

    #[tokio::test]
    async fn get_playtime_parses_totals_and_systems() {
        let base = serve(
            "200 OK",
            r#"{"tracking_enabled":true,"all_seconds":7320,"session_seconds":1800,"week_seconds":3600,"games_played":18,"total_sessions":9,"most_played_game":"g.md","most_played_system":"sega_smd","average_session_seconds":813,"longest_session_seconds":3600,"systems":[{"system":"sega_smd","seconds":3600},{"system":"snes","seconds":3720}],"games":[]}"#,
        );
        let playtime = client_for(base).get_playtime(None, None).await.unwrap();
        assert!(playtime.tracking_enabled);
        assert_eq!(playtime.all_seconds, 7320);
        assert_eq!(playtime.systems.len(), 2);
        assert_eq!(playtime.systems[0].system, "sega_smd");
        assert_eq!(playtime.systems[0].seconds, 3600);
        assert_eq!(playtime.session_seconds, Some(1800));
        assert_eq!(playtime.games_played, Some(18));
        assert_eq!(playtime.most_played_system.as_deref(), Some("sega_smd"));
    }

    #[tokio::test]
    async fn legacy_get_playtime_404_is_bad_status() {
        // Older firmware 404s this endpoint; the server fn maps BadStatus to
        // "unavailable" for backward compatibility.
        let base = serve("404 Not Found", r#"{"error":"Not Found"}"#);
        let err = client_for(base)
            .get_playtime(Some("snes"), Some("g.sfc"))
            .await
            .unwrap_err();
        assert!(matches!(err, ApiError::BadStatus { status: 404, .. }));
    }

    #[tokio::test]
    async fn refused_connection_is_unreachable() {
        let client = client_for(refused_replay_api());
        let err = client.get_version().await.unwrap_err();
        assert!(matches!(err, ApiError::Unreachable { .. }), "got {err:?}");
    }

    #[tokio::test]
    async fn invalid_json_is_decode_error() {
        let base = serve("200 OK", "not json");
        let err = client_for(base).get_status().await.unwrap_err();
        assert!(matches!(err, ApiError::Decode { .. }), "got {err:?}");
    }

    #[tokio::test]
    async fn missing_token_short_circuits_without_network() {
        let client = ReplayApiClient::new("http://127.0.0.1:1/api/v1", None);
        let err = client.get_status().await.unwrap_err();
        assert_eq!(err, ApiError::MissingToken);
        client.swap_local_token(Some("123456".to_string()));
        assert!(client.has_token());
        client.swap_local_token(Some(String::new()));
        assert!(!client.has_token(), "empty tokens are treated as absent");
    }

    #[tokio::test]
    async fn get_version_does_not_require_a_token() {
        let base = serve("200 OK", r#"{"version":"RePlayOS v2.0.17"}"#);
        let client = ReplayApiClient::new(base, None);
        assert_eq!(
            client.get_version().await.unwrap().version,
            "RePlayOS v2.0.17"
        );
    }
}
