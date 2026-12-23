#![cfg(feature = "ssr")]

use replay_control_app::api::analytics::{AnalyticsClient, build_analytics_ping};
use replay_control_app::api::replay_api::ReplayApi;
use replay_control_core::replay_api::ReplayApiStatus;
use replay_control_core_server::settings::{SettingsStore, write_analytics};
use serde_json::json;
use tokio::sync::broadcast;

#[tokio::test]
async fn saved_analytics_preference_controls_delivery() {
    let temp = tempfile::tempdir().unwrap();
    let store = SettingsStore::new(temp.path());
    write_analytics(&store, false).unwrap();
    let (events, _) = broadcast::channel(1);
    let api = ReplayApi::new(None, events);
    api.set_status(ReplayApiStatus::Active {
        version: "RePlayOS v2.2.19".into(),
    });
    assert!(build_analytics_ping(&store, Some(&api)).is_none());
    assert!(store.load().install_id().is_none());

    let mut server = mockito::Server::new_async().await;
    let mock = server
        .mock("POST", "/ping")
        .match_body(mockito::Matcher::PartialJson(json!({
            "version": replay_control_app::VERSION,
            "replayos_version": "2.2.19",
        })))
        .with_status(200)
        .expect(1)
        .create_async()
        .await;
    let client = AnalyticsClient::new(reqwest::Client::new(), format!("{}/ping", server.url()));

    write_analytics(&store, true).unwrap();
    let (ping, _) = build_analytics_ping(&store, Some(&api)).unwrap();
    assert!(client.send(&ping).await);
    mock.assert_async().await;

    write_analytics(&store, false).unwrap();
    assert!(build_analytics_ping(&store, Some(&api)).is_none());
}
