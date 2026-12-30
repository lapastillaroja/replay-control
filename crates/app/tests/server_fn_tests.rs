#![cfg(feature = "ssr")]

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use replay_control_core::arcade_board::ArcadeBoard;
use replay_control_core_server::favorites;
use replay_control_core_server::user_data_db::{ManualOrigin, UserDataDb};
use server_fn::ServerFn;
use tower::ServiceExt;

use common::{TestEnv, arcade_entry, init_executor, register_server_fns, test_router};
use replay_control_app::server_fns;

/// Server function tests require the Leptos executor and server function
/// registration. These are process-global and safe to call multiple times.
fn setup() {
    init_executor();
    register_server_fns();
}

fn form_body(params: &[(&str, &str)]) -> String {
    params
        .iter()
        .map(|(key, value)| format!("{key}={}", urlencoding::encode(value)))
        .collect::<Vec<_>>()
        .join("&")
}

fn manual_upload_body(boundary: &str, filename: &str, content_type: &str, content: &str) -> String {
    format!(
        "--{boundary}\r\n\
Content-Disposition: form-data; name=\"rom_filename\"\r\n\r\n\
TestGame.nes\r\n\
--{boundary}\r\n\
Content-Disposition: form-data; name=\"base_title\"\r\n\r\n\
testgame\r\n\
--{boundary}\r\n\
Content-Disposition: form-data; name=\"title\"\r\n\r\n\
Uploaded Manual\r\n\
--{boundary}\r\n\
Content-Disposition: form-data; name=\"file\"; filename=\"{filename}\"\r\n\
Content-Type: {content_type}\r\n\r\n\
{content}\r\n\
--{boundary}--\r\n"
    )
}

async fn invoke_server_fn<F: ServerFn>(app: axum::Router, body: String) -> StatusCode {
    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(F::PATH)
                .header("content-type", "application/x-www-form-urlencoded")
                .header("accept", "application/x-www-form-urlencoded")
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    resp.status()
}

async fn invoke_server_fn_response<F: ServerFn>(
    app: axum::Router,
    body: String,
) -> (StatusCode, String) {
    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(F::PATH)
                .header("content-type", "application/x-www-form-urlencoded")
                .header("accept", "application/x-www-form-urlencoded")
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = resp.status();
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8_lossy(&body).into_owned())
}

fn seed_retroachievements_config(env: &TestEnv, username: &str, password: &str) {
    std::fs::write(
        env.tmp.join("config/replay.cfg"),
        format!("rcheevos_username = \"{username}\"\nrcheevos_password = \"{password}\"\n"),
    )
    .unwrap();
    assert!(
        env.state.reload_replay_config(),
        "seeded replay.cfg should be adopted as the in-memory config"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn sfn_get_systems_returns_test_systems() {
    setup();
    let env = TestEnv::new().await;
    let app = test_router(env.state.clone());

    let path = <server_fns::GetSystems as ServerFn>::PATH;

    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(path)
                .header("content-type", "application/x-www-form-urlencoded")
                .header("accept", "application/x-www-form-urlencoded")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(
        resp.status(),
        StatusCode::OK,
        "GetSystems should return 200"
    );

    let body = resp.into_body().collect().await.unwrap().to_bytes();
    assert!(!body.is_empty(), "response body should not be empty");
}

#[tokio::test(flavor = "multi_thread")]
async fn sfn_get_roms_page_returns_roms() {
    setup();
    let env = TestEnv::new().await;
    let app = test_router(env.state.clone());

    let path = <server_fns::GetRomsPage as ServerFn>::PATH;
    let params = "system=nintendo_nes&offset=0&limit=50&search=";

    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(path)
                .header("content-type", "application/x-www-form-urlencoded")
                .header("accept", "application/x-www-form-urlencoded")
                .body(Body::from(params))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(
        resp.status(),
        StatusCode::OK,
        "GetRomsPage should return 200"
    );

    let body = resp.into_body().collect().await.unwrap().to_bytes();
    assert!(!body.is_empty(), "response body should not be empty");
}

#[tokio::test(flavor = "multi_thread")]
async fn sfn_get_roms_page_carries_arcade_board_and_omits_it_when_unknown() {
    setup();
    let env = TestEnv::new().await;
    common::seed_system(
        &env.state,
        "arcade_fbneo",
        vec![
            arcade_entry(
                "ssf2.zip",
                "Super Street Fighter II",
                "Capcom",
                Some(ArcadeBoard::Cps2),
            ),
            arcade_entry(
                "mslug.zip",
                "Metal Slug",
                "SNK",
                Some(ArcadeBoard::NeoGeoMvs),
            ),
            arcade_entry("unmapped.zip", "Unmapped Arcade", "Unknown", None),
        ],
    )
    .await;
    let app = test_router(env.state.clone());

    let page = post_json::<server_fns::GetRomsPage>(
        app.clone(),
        form_body(&[
            ("system", "arcade_fbneo"),
            ("offset", "0"),
            ("limit", "50"),
            ("search", ""),
        ]),
    )
    .await;

    let roms = page["roms"].as_array().expect("roms array");
    let find = |filename: &str| {
        roms.iter()
            .find(|r| r["rom_filename"] == filename)
            .unwrap_or_else(|| panic!("missing row for {filename}"))
    };
    assert_eq!(find("ssf2.zip")["board"], "Cps2");
    assert_eq!(find("mslug.zip")["board"], "NeoGeoMvs");
    assert!(
        find("unmapped.zip").get("board").is_none(),
        "a game without a mapped board omits the board field"
    );

    // Console rows never carry an arcade board.
    let nes = post_json::<server_fns::GetRomsPage>(
        app,
        form_body(&[
            ("system", "nintendo_nes"),
            ("offset", "0"),
            ("limit", "50"),
            ("search", ""),
        ]),
    )
    .await;
    let nes_roms = nes["roms"].as_array().expect("NES roms array");
    assert!(!nes_roms.is_empty());
    assert!(
        nes_roms.iter().all(|r| r.get("board").is_none()),
        "console rows should not expose a board: {nes_roms:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn sfn_get_favorites_carries_arcade_board() {
    setup();
    let env = TestEnv::new().await;
    common::seed_system(
        &env.state,
        "arcade_fbneo",
        vec![arcade_entry(
            "ssf2.zip",
            "Super Street Fighter II",
            "Capcom",
            Some(ArcadeBoard::Cps2),
        )],
    )
    .await;
    favorites::add_favorite(
        &env.state.storage(),
        "arcade_fbneo",
        "roms/arcade_fbneo/ssf2.zip",
        false,
    )
    .await
    .expect("seed favorite marker");
    let app = test_router(env.state.clone());

    let favorites = post_json::<server_fns::GetFavorites>(app, String::new()).await;
    let list = favorites.as_array().expect("favorites array");
    assert_eq!(list.len(), 1, "one favorite expected: {favorites}");
    assert_eq!(list[0]["board"], "Cps2");
}

/// POST a server function (form-encoded) and parse its JSON response.
async fn post_json<F: ServerFn>(app: axum::Router, body: String) -> serde_json::Value {
    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(F::PATH)
                .header("content-type", "application/x-www-form-urlencoded")
                .header("accept", "application/json")
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        resp.status(),
        StatusCode::OK,
        "{} should return 200",
        F::PATH
    );
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap_or_else(|e| panic!("invalid JSON from {}: {e}", F::PATH))
}

// The per-system metadata audit link uses `only_mature=true` to show only
// rows flagged by arcade category data as mature. Normal browsing is not
// filtered by the mature flag.
#[tokio::test(flavor = "multi_thread")]
async fn sfn_get_roms_page_only_mature_audit_filter() {
    setup();
    let env = TestEnv::new().await;
    common::seed_system(
        &env.state,
        "nintendo_nes",
        vec![
            common::nes_entry("CleanGame.nes", "Clean Game", "Puzzle", false),
            common::nes_entry("MatureGame.nes", "Mature Game", "Puzzle", true),
        ],
    )
    .await;
    let app = test_router(env.state.clone());

    let filenames = |v: &serde_json::Value| -> Vec<String> {
        v["roms"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|r| r["rom_filename"].as_str().map(str::to_string))
            .collect()
    };

    // Default browsing shows both clean and mature rows.
    let v = post_json::<server_fns::GetRomsPage>(
        app.clone(),
        form_body(&[
            ("system", "nintendo_nes"),
            ("offset", "0"),
            ("limit", "200"),
            ("search", ""),
        ]),
    )
    .await;
    let all = filenames(&v);
    assert!(all.contains(&"CleanGame.nes".to_string()), "{all:?}");
    assert!(all.contains(&"MatureGame.nes".to_string()), "{all:?}");

    // Audit mode shows only mature rows.
    let v = post_json::<server_fns::GetRomsPage>(
        app,
        form_body(&[
            ("system", "nintendo_nes"),
            ("offset", "0"),
            ("limit", "200"),
            ("search", ""),
            ("only_mature", "true"),
        ]),
    )
    .await;
    let mature = filenames(&v);
    assert!(
        !mature.contains(&"CleanGame.nes".to_string()),
        "only_mature excludes clean games: {mature:?}"
    );
    assert!(
        mature.contains(&"MatureGame.nes".to_string()),
        "only_mature shows mature games: {mature:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn sfn_random_game_for_system_returns_requested_system() {
    setup();
    let env = TestEnv::new().await;
    let app = test_router(env.state.clone());

    let (status, body) = invoke_server_fn_response::<server_fns::RandomGameForSystem>(
        app,
        form_body(&[("system", "nintendo_nes")]),
    )
    .await;

    assert_eq!(
        status,
        StatusCode::OK,
        "RandomGameForSystem should return 200"
    );
    assert!(
        body.contains("nintendo_nes"),
        "response should include the requested system, got: {body}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn sfn_delete_user_capture_removes_only_owned_png() {
    setup();
    let env = TestEnv::new().await;
    let captures_dir = env.tmp.join("captures/nintendo_nes");
    std::fs::create_dir_all(&captures_dir).unwrap();
    let owned = captures_dir.join("TestGame.nes_20260310_015805.png");
    let neighbor = captures_dir.join("TestGame.nes2_20260310_015805.png");
    std::fs::write(&owned, b"png").unwrap();
    std::fs::write(&neighbor, b"png").unwrap();

    let app = test_router(env.state.clone());
    let status = invoke_server_fn::<server_fns::DeleteUserCapture>(
        app,
        form_body(&[
            ("system", "nintendo_nes"),
            ("rom_filename", "TestGame.nes"),
            ("screenshot_filename", "TestGame.nes_20260310_015805.png"),
        ]),
    )
    .await;

    assert_eq!(status, StatusCode::OK, "delete capture should succeed");
    assert!(!owned.exists(), "owned capture should be deleted");
    assert!(neighbor.exists(), "neighbor capture should remain");

    let app = test_router(env.state.clone());
    let status = invoke_server_fn::<server_fns::DeleteUserCapture>(
        app,
        form_body(&[
            ("system", "nintendo_nes"),
            ("rom_filename", "TestGame.nes"),
            ("screenshot_filename", "TestGame.nes2_20260310_015805.png"),
        ]),
    )
    .await;

    assert_ne!(
        status,
        StatusCode::OK,
        "delete capture should reject another ROM's prefix"
    );
    assert!(neighbor.exists(), "rejected capture should remain");
}

#[tokio::test(flavor = "multi_thread")]
async fn sfn_global_search_whitespace_query_returns_empty_results() {
    setup();
    let env = TestEnv::new().await;
    let app = test_router(env.state.clone());

    let (status, body) = invoke_server_fn_response::<server_fns::GlobalSearch>(
        app,
        form_body(&[
            ("query", "   "),
            ("hide_hacks", "false"),
            ("hide_translations", "false"),
            ("hide_betas", "false"),
            ("hide_clones", "false"),
            ("genre", ""),
            ("per_system_limit", "3"),
        ]),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert!(
        body.contains("total_results") && body.contains('0'),
        "response should report zero results, got: {body}"
    );
    assert!(
        !body.contains("TestGame") && !body.contains("AnotherGame") && !body.contains("Sonic"),
        "whitespace-only global search must not return library rows, got: {body}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn sfn_get_info_returns_system_info() {
    setup();
    let env = TestEnv::new().await;
    let app = test_router(env.state.clone());

    let path = <server_fns::GetInfo as ServerFn>::PATH;

    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(path)
                .header("content-type", "application/x-www-form-urlencoded")
                .header("accept", "application/x-www-form-urlencoded")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK, "GetInfo should return 200");

    let body = resp.into_body().collect().await.unwrap().to_bytes();
    assert!(!body.is_empty(), "response body should not be empty");
}

#[tokio::test(flavor = "multi_thread")]
async fn sfn_rescan_game_library_is_registered() {
    setup();
    let env = TestEnv::new().await;
    let app = test_router(env.state.clone());

    let path = <server_fns::RescanGameLibrary as ServerFn>::PATH;

    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(path)
                .header("content-type", "application/x-www-form-urlencoded")
                .header("accept", "application/x-www-form-urlencoded")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(
        resp.status(),
        StatusCode::OK,
        "RescanGameLibrary should be explicitly registered"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn sfn_nonexistent_function_returns_error() {
    setup();
    let env = TestEnv::new().await;
    let app = test_router(env.state.clone());

    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/sfn/no_such_function")
                .header("content-type", "application/x-www-form-urlencoded")
                .header("accept", "application/x-www-form-urlencoded")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert!(
        resp.status() == StatusCode::BAD_REQUEST || resp.status() == StatusCode::NOT_FOUND,
        "non-existent server function should return 400 or 404, got {}",
        resp.status()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn sfn_get_setup_status_returns_200() {
    setup();
    let env = TestEnv::new().await;
    let app = test_router(env.state.clone());

    let path = <server_fns::GetSetupStatus as ServerFn>::PATH;

    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(path)
                .header("content-type", "application/x-www-form-urlencoded")
                .header("accept", "application/x-www-form-urlencoded")
                .body(Body::from("force=false"))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(
        resp.status(),
        StatusCode::OK,
        "GetSetupStatus should return 200"
    );

    let body = resp.into_body().collect().await.unwrap().to_bytes();
    assert!(!body.is_empty(), "response body should not be empty");
}

#[tokio::test(flavor = "multi_thread")]
async fn sfn_dismiss_setup_returns_200() {
    setup();
    let env = TestEnv::new().await;
    let app = test_router(env.state.clone());

    let path = <server_fns::DismissSetup as ServerFn>::PATH;

    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(path)
                .header("content-type", "application/x-www-form-urlencoded")
                .header("accept", "application/x-www-form-urlencoded")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(
        resp.status(),
        StatusCode::OK,
        "DismissSetup should return 200"
    );
}

/// In Standalone mode (TestEnv runs with `--storage-path`), system-mutation
/// server fns must skip the write entirely — there's no `replay.service` to
/// restart and the OS doesn't own `replay.cfg` off-device. The response is
/// the dedicated "Save skipped (standalone mode)" string; the file on disk
/// must remain unchanged.
#[tokio::test(flavor = "multi_thread")]
async fn sfn_wifi_save_in_standalone_skips_write_and_restart() {
    setup();
    let env = TestEnv::new().await;
    let app = test_router(env.state.clone());

    let cfg_path = env.tmp.join("config/replay.cfg");
    let pre = std::fs::read_to_string(&cfg_path).unwrap();

    let (status, body) = invoke_server_fn_response::<server_fns::SaveWifiConfig>(
        app,
        form_body(&[
            ("ssid", "ReplayNet"),
            ("password", "wifi-secret"),
            ("country", "US"),
            ("hidden", "false"),
        ]),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert!(
        body.contains("Save skipped (standalone mode)"),
        "Standalone save must skip RePlayOS API config writes; got: {body}"
    );
    let post = std::fs::read_to_string(&cfg_path).unwrap();
    assert_eq!(
        pre, post,
        "Standalone must not mutate replay.cfg — the OS owns that file"
    );
    assert!(
        !post.contains("ReplayNet") && !post.contains("wifi-secret"),
        "Standalone wifi save must not write any credentials to replay.cfg"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn sfn_nfs_save_in_standalone_skips_write_and_restart() {
    setup();
    let env = TestEnv::new().await;
    let app = test_router(env.state.clone());

    let cfg_path = env.tmp.join("config/replay.cfg");
    let pre = std::fs::read_to_string(&cfg_path).unwrap();

    let (status, body) = invoke_server_fn_response::<server_fns::SaveNfsConfig>(
        app,
        form_body(&[
            ("server", "192.168.1.10"),
            ("share", "/exports/roms"),
            ("version", "4"),
        ]),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert!(
        body.contains("Save skipped (standalone mode)"),
        "Standalone save must skip RePlayOS API config writes; got: {body}"
    );
    let post = std::fs::read_to_string(&cfg_path).unwrap();
    assert_eq!(pre, post, "Standalone must not mutate replay.cfg");
    assert!(
        !post.contains("192.168.1.10") && !post.contains("/exports/roms"),
        "Standalone NFS save must not write any values to replay.cfg"
    );
}

/// Regression: `get_retroachievements_config` reads fresh from disk so
/// out-of-band changes (RePlayOS UI on the TV, manual edits) reflect
/// immediately. The empty-file reject in `ReplayConfig::from_file` means a
/// transient zero-byte window mid-atomic-rewrite would have surfaced as an
/// error to the user — instead the GET path falls back to the in-memory
/// last-known-good config so the settings page never blanks mid-save.
#[tokio::test(flavor = "multi_thread")]
async fn sfn_retroachievements_read_falls_back_to_lkg_when_disk_unreadable() {
    setup();
    let env = TestEnv::new().await;
    seed_retroachievements_config(&env, "player", "supersecret");

    // Simulate the mid-atomic-rewrite window: replay.cfg is briefly empty.
    let cfg_path = env.tmp.join("config/replay.cfg");
    std::fs::write(&cfg_path, b"").unwrap();

    let app = test_router(env.state.clone());
    let (status, body) =
        invoke_server_fn_response::<server_fns::GetRetroachievementsConfig>(app, String::new())
            .await;

    assert_eq!(status, StatusCode::OK, "transient empty file must not 500");
    assert!(
        body.contains("player"),
        "must fall back to in-memory last-known-good username; got: {body}"
    );
    assert!(
        body.contains("true"),
        "in-memory LKG still reports a password is configured"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn sfn_retroachievements_read_never_returns_password() {
    setup();
    let env = TestEnv::new().await;
    seed_retroachievements_config(&env, "player", "supersecret");
    let app = test_router(env.state.clone());

    let (status, body) =
        invoke_server_fn_response::<server_fns::GetRetroachievementsConfig>(app, String::new())
            .await;

    assert_eq!(status, StatusCode::OK);
    assert!(
        body.contains("player"),
        "response should include configured username"
    );
    assert!(
        body.contains("true"),
        "response should include password-present state"
    );
    assert!(
        !body.contains("supersecret"),
        "response must never include the stored password"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn sfn_retroachievements_rejects_username_without_password() {
    setup();
    let env = TestEnv::new().await;
    let app = test_router(env.state.clone());

    let status = invoke_server_fn::<server_fns::SaveRetroachievementsConfigAndRestart>(
        app,
        form_body(&[("username", "player"), ("password", "")]),
    )
    .await;

    assert_ne!(status, StatusCode::OK);
    let config = std::fs::read_to_string(env.tmp.join("config/replay.cfg")).unwrap();
    assert!(
        !config.contains("rcheevos_username"),
        "partial credentials must not be written"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn sfn_retroachievements_rejects_password_without_username() {
    setup();
    let env = TestEnv::new().await;
    let app = test_router(env.state.clone());

    let status = invoke_server_fn::<server_fns::SaveRetroachievementsConfigAndRestart>(
        app,
        form_body(&[("username", ""), ("password", "secret")]),
    )
    .await;

    assert_ne!(status, StatusCode::OK);
    let config = std::fs::read_to_string(env.tmp.join("config/replay.cfg")).unwrap();
    assert!(
        !config.contains("rcheevos_password"),
        "partial credentials must not be written"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn sfn_retroachievements_username_change_requires_password() {
    setup();
    let env = TestEnv::new().await;
    seed_retroachievements_config(&env, "player1", "secret1");
    let app = test_router(env.state.clone());

    let status = invoke_server_fn::<server_fns::SaveRetroachievementsConfigAndRestart>(
        app,
        form_body(&[("username", "player2"), ("password", "")]),
    )
    .await;

    assert_ne!(status, StatusCode::OK);
    let config = std::fs::read_to_string(env.tmp.join("config/replay.cfg")).unwrap();
    assert!(config.contains("rcheevos_username = \"player1\""));
    assert!(config.contains("rcheevos_password = \"secret1\""));
    assert!(!config.contains("player2"));
}

#[tokio::test(flavor = "multi_thread")]
async fn sfn_retroachievements_save_in_standalone_skips_write_and_restart() {
    setup();
    let env = TestEnv::new().await;
    let app = test_router(env.state.clone());

    let cfg_path = env.tmp.join("config/replay.cfg");
    let pre = std::fs::read_to_string(&cfg_path).unwrap();

    let (status, body) =
        invoke_server_fn_response::<server_fns::SaveRetroachievementsConfigAndRestart>(
            app,
            form_body(&[("username", "player"), ("password", "secret")]),
        )
        .await;

    assert_eq!(status, StatusCode::OK);
    assert!(
        body.contains("Save skipped (standalone mode)"),
        "Standalone save must skip RePlayOS API config writes; got: {body}"
    );
    let post = std::fs::read_to_string(&cfg_path).unwrap();
    assert_eq!(pre, post, "Standalone must not mutate replay.cfg");
    assert!(
        !post.contains("rcheevos_username") && !post.contains("rcheevos_password"),
        "Standalone RA save must not write any credentials to replay.cfg"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn sfn_manual_download_delete_and_redownload_preserves_provider() {
    setup();
    let env = TestEnv::new().await;
    let app = test_router(env.state.clone());
    let mut server = mockito::Server::new_async().await;
    let _mock = server
        .mock("GET", "/manual.pdf")
        .with_status(200)
        .with_header("content-type", "application/pdf")
        .with_body(b"%PDF-1.4\n% test manual\n")
        .expect(2)
        .create_async()
        .await;

    let url = format!("{}/manual.pdf", server.url());
    let system = "nintendo_nes";
    let rom_filename = "TestGame.nes";
    let base_title = "testgame";

    for attempt in 0..2 {
        let status = invoke_server_fn::<server_fns::DownloadManual>(
            app.clone(),
            form_body(&[
                ("system", system),
                ("rom_filename", rom_filename),
                ("base_title", base_title),
                ("url", &url),
                ("language", "en"),
                ("title", "Test Manual"),
                ("source", "retrokit"),
            ]),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::OK,
            "download attempt {attempt} should succeed"
        );

        assert!(
            env.tmp
                .join(".replay-control/manuals")
                .join(system)
                .exists(),
            "owned manuals directory should exist"
        );

        let rows = env
            .state
            .user_data_reader
            .read({
                let system = system.to_string();
                let base_title = base_title.to_string();
                move |conn| UserDataDb::get_game_manuals(conn, &system, &[&base_title]).unwrap()
            })
            .await
            .expect("user data read should run");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].title.as_deref(), Some("Test Manual"));
        assert_eq!(rows[0].origin, ManualOrigin::Downloaded);
        assert_eq!(rows[0].provider.as_deref(), Some("retrokit"));
        assert_eq!(rows[0].url.as_deref(), Some(url.as_str()));
        assert_eq!(rows[0].languages, "en");

        let storage_path = rows[0]
            .storage_path
            .as_deref()
            .expect("downloaded manual should have a storage path");
        let manual_path = env.tmp.join(".replay-control/manuals").join(storage_path);
        assert!(manual_path.exists(), "owned manual file should exist");

        let delete_id = rows[0].manual_id.clone();
        let status = invoke_server_fn::<server_fns::DeleteManual>(
            app.clone(),
            form_body(&[("system", system), ("manual_id", &delete_id)]),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "delete should succeed");

        let rows = env
            .state
            .user_data_reader
            .read({
                let system = system.to_string();
                let base_title = base_title.to_string();
                move |conn| UserDataDb::get_game_manuals(conn, &system, &[&base_title]).unwrap()
            })
            .await
            .expect("user data read should run");
        assert!(rows.is_empty(), "manual row should disappear after delete");
        assert!(!manual_path.exists(), "owned manual file should be deleted");
        let files_left = std::fs::read_dir(env.tmp.join(".replay-control/manuals").join(system))
            .map(|entries| entries.count())
            .unwrap_or(0);
        assert_eq!(files_left, 0, "owned manual file should be deleted");
    }

    _mock.assert_async().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn api_manual_upload_save_and_delete_uses_upload_origin() {
    setup();
    let env = TestEnv::new().await;
    let app = test_router(env.state.clone());
    let boundary = "replay-test-boundary";
    let body = manual_upload_body(boundary, "manual.txt", "text/plain", "manual text");

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/manuals/upload/nintendo_nes")
                .header(
                    "content-type",
                    format!("multipart/form-data; boundary={boundary}"),
                )
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        resp.status(),
        StatusCode::OK,
        "manual upload should succeed"
    );

    let rows = env
        .state
        .user_data_reader
        .read(|conn| UserDataDb::get_game_manuals(conn, "nintendo_nes", &["testgame"]).unwrap())
        .await
        .expect("user data read should run");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].title.as_deref(), Some("Uploaded Manual"));
    assert_eq!(rows[0].origin, ManualOrigin::Upload);
    assert_eq!(rows[0].provider.as_deref(), Some("user_upload"));
    assert!(rows[0].url.is_none(), "uploaded manuals must not have URL");
    assert_eq!(rows[0].mime_type, "text/plain");

    let storage_path = rows[0]
        .storage_path
        .as_deref()
        .expect("uploaded manual should have a storage path");
    let manual_path = env.tmp.join(".replay-control/manuals").join(storage_path);
    assert!(manual_path.exists(), "uploaded manual file should exist");

    let status = invoke_server_fn::<server_fns::DeleteManual>(
        app,
        form_body(&[
            ("system", "nintendo_nes"),
            ("manual_id", &rows[0].manual_id),
        ]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "delete should succeed");
    assert!(
        !manual_path.exists(),
        "uploaded manual file should be deleted"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn api_manual_upload_rejects_disallowed_extensions() {
    setup();
    let env = TestEnv::new().await;
    let app = test_router(env.state.clone());
    let boundary = "replay-test-boundary";
    let body = manual_upload_body(boundary, "manual.html", "text/html", "<p>manual text</p>");

    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/manuals/upload/nintendo_nes")
                .header(
                    "content-type",
                    format!("multipart/form-data; boundary={boundary}"),
                )
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        resp.status(),
        StatusCode::BAD_REQUEST,
        "manual upload should reject non-PDF/non-text filenames"
    );

    let rows = env
        .state
        .user_data_reader
        .read(|conn| UserDataDb::get_game_manuals(conn, "nintendo_nes", &["testgame"]).unwrap())
        .await
        .expect("user data read should run");
    assert!(rows.is_empty(), "rejected uploads must not create rows");
}

// ── RePlayOS Net Control integration (standalone gating) ───────────────────
//
// TestEnv runs in standalone mode, where `AppState.replay_api` is `None` by
// construction — these tests pin the structural-absence behavior. The status
// machine itself (Active/Unauthorized/Unsupported/restart-window transitions)
// is unit-tested against a mock API in `api/replay_api.rs`.

#[tokio::test(flavor = "multi_thread")]
async fn sfn_replay_api_status_in_standalone_is_not_configured() {
    setup();
    let env = TestEnv::new().await;
    let app = test_router(env.state.clone());

    let (status, body) =
        invoke_server_fn_response::<server_fns::GetReplayApiStatus>(app, String::new()).await;

    assert_eq!(status, StatusCode::OK);
    assert!(
        body.contains("NotConfigured"),
        "standalone reports the default status, got: {body}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn sfn_replay_api_verify_token_in_standalone_is_rejected() {
    setup();
    let env = TestEnv::new().await;
    let app = test_router(env.state.clone());

    let (status, body) = invoke_server_fn_response::<server_fns::VerifyReplayApiToken>(
        app,
        form_body(&[("code", "123456")]),
    )
    .await;

    assert_ne!(status, StatusCode::OK);
    assert!(
        body.contains("only available on the device"),
        "manual onboarding must be device-only, got: {body}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn sfn_replay_api_assisted_in_standalone_is_rejected() {
    setup();
    let env = TestEnv::new().await;
    let app = test_router(env.state.clone());

    let (status, body) =
        invoke_server_fn_response::<server_fns::EnableReplayApiAssisted>(app, String::new()).await;

    assert_ne!(status, StatusCode::OK);
    assert!(
        body.contains("only available on the device"),
        "assisted onboarding must be device-only, got: {body}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn sfn_launch_game_in_standalone_stays_simulated() {
    setup();
    let env = TestEnv::new().await;
    let app = test_router(env.state.clone());

    let (status, body) = invoke_server_fn_response::<server_fns::LaunchGame>(
        app,
        form_body(&[
            ("rom_path", "/roms/nintendo_nes/game.nes"),
            ("return_to", "/"),
        ]),
    )
    .await;

    // Standalone never reaches the RePlayOS API path (and thus never demands
    // Net Control onboarding) — the launch is simulated, as before.
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("Launch simulated"), "got: {body}");
}

#[tokio::test(flavor = "multi_thread")]
async fn sfn_get_rom_detail_renders_alpha_player_movie_without_error() {
    setup();
    let env = TestEnv::new().await;

    // Alpha Player is a hidden multimedia system: its movies are never scanned
    // into the library, but the device writes Recents/Favorites markers for
    // them. Opening one used to fail with "ROM not found"; it must now render a
    // minimal detail page instead.
    let storage = env.state.storage();
    let dir = storage.roms_dir().join("alpha_player");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("Willow.mkv"), b"fake-movie").unwrap();

    let app = test_router(env.state.clone());
    let (status, body) = invoke_server_fn_response::<server_fns::GetRomDetail>(
        app,
        form_body(&[("system", "alpha_player"), ("filename", "Willow.mkv")]),
    )
    .await;

    assert_eq!(
        status,
        StatusCode::OK,
        "alpha_player detail must not error: {body}"
    );
    assert!(
        body.contains("Willow"),
        "movie title should be present: {body}"
    );
    assert!(
        body.contains("alpha_player"),
        "system should be present: {body}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn sfn_get_rom_detail_still_errors_for_missing_real_game() {
    setup();
    let env = TestEnv::new().await;
    let app = test_router(env.state.clone());

    // A non-multimedia system that misses the library keeps the existing
    // not-found behavior — the graceful branch is scoped to multimedia only.
    let status = invoke_server_fn::<server_fns::GetRomDetail>(
        app,
        form_body(&[("system", "nintendo_nes"), ("filename", "DoesNotExist.nes")]),
    )
    .await;

    assert_ne!(
        status,
        StatusCode::OK,
        "missing real game should still error"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn resume_launches_then_waits_for_the_right_game_before_loading() {
    use axum::{Router, http::Uri, routing::get};
    use replay_control_app::api::replay_api::ReplayApi;
    use replay_control_core::{replay_api::ReplayApiStatus, runtime_env::HostKind};
    use replay_control_core_server::replay_api::ReplayApiClient;
    use std::{
        fs,
        sync::{Arc, Mutex},
    };
    use tokio::{net::TcpListener, sync::broadcast};

    setup();
    let mut env = TestEnv::new().await;
    env.state.host = HostKind::ReplayOs;
    let system = "nintendo_nes";
    let saves = env.state.replay_data_storage().saves_dir().join(system);
    let roms = env.state.storage().roms_dir().join(system);
    fs::create_dir_all(&saves).unwrap();
    fs::create_dir_all(&roms).unwrap();
    fs::write(saves.join("game.sst2"), b"save").unwrap();
    fs::write(roms.join("game.nes"), b"rom").unwrap();

    let calls = Arc::new(Mutex::new(Vec::new()));
    let requests = calls.clone();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let router = Router::new().fallback(get(move |uri: Uri| {
        let requests = requests.clone();
        async move {
            let mut log = requests.lock().unwrap();
            log.push(uri.to_string());
            match uri.path() {
                "/get_status" if log.len() >= 4 => r#"{"system":"nintendo_nes","game_file":"/media/sd/roms/nintendo_nes/game.nes"}"#,
                "/get_status" => r#"{"system":"nintendo_nes","game_file":"/media/sd/roms/nintendo_nes/other.nes"}"#,
                _ => "{}",
            }
        }
    }));
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let api = ReplayApi::from_client(
        ReplayApiClient::new(url, Some("123456".into())),
        broadcast::channel(4).0,
    );
    api.set_status(ReplayApiStatus::Active {
        version: "RePlayOS v2.5.2".into(),
    });
    env.state.replay_api = Some(Arc::new(api));
    let app = test_router(env.state.clone());
    let request = |slot| form_body(&[("rom_path", "/roms/nintendo_nes/game.nes"), ("slot", slot)]);
    let (status, _) =
        invoke_server_fn_response::<server_fns::ResumeGame>(app.clone(), request("1")).await;
    assert_ne!(status, StatusCode::OK);
    assert!(calls.lock().unwrap().is_empty());
    let (status, body) =
        invoke_server_fn_response::<server_fns::ResumeGame>(app, request("2")).await;
    server.abort();
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        *calls.lock().unwrap(),
        [
            "/get_status",
            "/load_game?system=nintendo_nes&game_file=game.nes",
            "/get_status",
            "/get_status",
            "/load_state?slot=2"
        ]
    );
}

async fn playlist_call<F: ServerFn>(
    app: &axum::Router,
    body: serde_json::Value,
) -> serde_json::Value {
    let response = app
        .clone()
        .oneshot(
            Request::post(F::PATH)
                .header("content-type", "application/json")
                .header("accept", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(
        status,
        StatusCode::OK,
        "{}: {}",
        F::PATH,
        String::from_utf8_lossy(&bytes)
    );
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn playlist_quotas_and_rebuild_preserve_manual_entries() {
    use serde_json::json;
    use server_fns::{ChangePlaylist, GetPlaylist, GetPlaylists};
    setup();
    let env = TestEnv::new().await;
    let app = test_router(env.state.clone());
    let game = json!({"system":"nintendo_nes","filename":"TestGame.nes"});
    let create = |name: &str, search: Option<&str>| {
        let request = json!({"library_key":env.state.library_key(),"id":"","edit":{"Create":{
            "name":name,"game":if search.is_some(){serde_json::Value::Null}else{game.clone()},"search":search
        }}});
        playlist_call::<ChangePlaylist>(&app, request)
    };
    let first = create("Trip", None).await;
    let (b, c, d) = tokio::join!(
        create("Two", None),
        create("Three", None),
        create("Four", None)
    );
    assert_eq!([b, c, d].iter().filter(|id| id.is_string()).count(), 2);
    let smart = create("NES", Some(r#"{"scope":{"systems":["nintendo_nes"]}}"#)).await;
    let detail = |id: &serde_json::Value| {
        playlist_call::<GetPlaylist>(
            &app,
            json!({"id":id,"filter":{"search":{},"sort":"","offset":0}}),
        )
    };
    assert_eq!(detail(&smart).await["total"], 2);
    for id in [&smart, &first] {
        let empty = playlist_call::<GetPlaylist>(
            &app,
            json!({"id":id,"filter":{"search":{"scope":{"systems":["sega_smd"]}}}}),
        )
        .await;
        assert_eq!(empty["total"], 0);
        assert!(empty["random"].is_null());
        assert_eq!(empty["systems"][0][0], "nintendo_nes");
        let matching = playlist_call::<GetPlaylist>(
            &app, json!({"id":id,"filter":{"search":{"query":"TestGame","scope":{"systems":["nintendo_nes"]}}}}),
        ).await;
        assert_eq!(matching["total"], 1);
        assert_eq!(matching["random"], game);
    }
    let memberships = playlist_call::<GetPlaylists>(&app, json!({"game":game,"home":false})).await;
    assert_eq!(memberships.as_array().unwrap().len(), 3);
    assert!(
        memberships
            .as_array()
            .unwrap()
            .iter()
            .all(|m| m["member"] == true)
    );
    let href = format!("/playlists/{}", first.as_str().unwrap());
    let editor = format!("{href}?edit=true");
    let render = async |url: &str| {
        let response = app
            .clone()
            .oneshot(Request::get(url).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        String::from_utf8(bytes.to_vec()).unwrap()
    };
    for (url, marker) in [
        (editor.as_str(), "pl-edit"),
        ("/", "pl-card"),
        ("/search", "pl-links"),
        ("/playlists", "pl-manager"),
        (href.as_str(), "pl-row"),
    ] {
        let html = render(url).await;
        assert!(
            html.contains(marker) && html.contains("Trip"),
            "Missing SSR playlist on {url}"
        );
    }
    let before = detail(&first).await;
    assert!(before["rows"][0]["game"].is_object());
    common::seed_system(&env.state, "nintendo_nes", vec![]).await;
    let after = detail(&first).await;
    assert_eq!(before["rows"][0]["name"], after["rows"][0]["name"]);
    assert!(after["rows"][0]["game"].is_null());
    assert!(after["random"].is_null());
    for url in [&href, &editor] {
        let html = render(url).await;
        let (_, row) = html.split_once("game-list-item pl-unavailable").unwrap();
        let (content, _) = row.split_once("pl-danger").unwrap();
        assert!(content.contains("rom-thumb-frame"));
        assert!(content.contains("rom-name") && content.contains("game-list-system"));
        assert!(content.contains("pl-status"));
        assert!(!content.contains("game-list-row-link"));
        assert_eq!(content.contains("pl-reorder"), url == &editor);
    }
    assert_eq!(detail(&smart).await["total"], 0);
}

#[test]
fn playlist_artwork_follows_membership_and_restores_pins() {
    use replay_control_core::playlist::{Artwork, GameKey};
    use server_fns::artwork_urls;
    let games: Vec<_> = ["Red", "Blue", "Green", "Gold"]
        .map(|name| GameKey {
            system: "nintendo_nes".into(),
            filename: name.into(),
        })
        .into();
    let pinned = Artwork::Panorama(Some(games[3].clone()));
    let preview = |art: &Artwork, len| {
        artwork_urls(
            art,
            "id",
            &[],
            games[..len].iter().map(|key| (key, key.filename.as_str())),
        )
    };
    assert_eq!(preview(&pinned, 4), ["Gold", "Red", "Blue"]);
    assert_eq!(preview(&pinned, 3), ["Red", "Blue", "Green"]);
    assert_eq!(preview(&pinned, 4), ["Gold", "Red", "Blue"]);
    assert_eq!(preview(&pinned.with_pin(None), 2), ["Red", "Blue"]);
    let systems = [("nintendo_nes".into(), 4), ("sega_smd".into(), 2)];
    let icons = |art: &Artwork| artwork_urls(art, "id", &systems, std::iter::empty());
    assert_eq!(icons(&Artwork::Systems).len(), 2);
    assert_eq!(
        icons(&Artwork::Icon("sega_smd".into())),
        ["/static/icons/systems/sega_smd.png"]
    );
    assert_eq!(
        icons(&Artwork::Icon("not_in_list".into())),
        icons(&Artwork::Systems)
    );
}
