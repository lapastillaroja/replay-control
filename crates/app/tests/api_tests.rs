#![cfg(feature = "ssr")]

mod common;

use axum::body::Body;
use axum::http::Request;
use tower::ServiceExt;

use common::{TestEnv, assert_json_ok, test_api_router};

#[tokio::test(flavor = "multi_thread")]
async fn api_systems_returns_ok_with_json() {
    let env = TestEnv::new().await;
    let app = test_api_router(env.state.clone());

    let resp = app
        .oneshot(
            Request::builder()
                .uri("/api/systems")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    let json = assert_json_ok(resp).await;
    let systems = json.as_array().expect("should be an array");

    assert!(
        systems
            .iter()
            .any(|s| s["game_count"].as_u64().unwrap() > 0),
        "at least one system should have games"
    );

    let nes = systems
        .iter()
        .find(|s| s["folder_name"] == "nintendo_nes")
        .expect("nintendo_nes should be in systems list");
    assert_eq!(nes["game_count"].as_u64().unwrap(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn api_system_roms_returns_roms_for_valid_system() {
    let env = TestEnv::new().await;
    let app = test_api_router(env.state.clone());

    let resp = app
        .oneshot(
            Request::builder()
                .uri("/api/systems/nintendo_nes/roms")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    let json = assert_json_ok(resp).await;
    let roms = json.as_array().expect("should be an array");
    assert_eq!(roms.len(), 2, "nintendo_nes should have 2 ROMs");

    let filenames: Vec<&str> = roms
        .iter()
        .map(|r| r["rom_filename"].as_str().unwrap())
        .collect();
    assert!(filenames.contains(&"TestGame.nes"));
    assert!(filenames.contains(&"AnotherGame (USA).nes"));
}

#[tokio::test(flavor = "multi_thread")]
async fn api_system_roms_returns_empty_for_nonexistent_system() {
    // The handler is read-only (L2-only) since the write-isolation work:
    // an unknown system has no L2 rows and the handler returns an empty
    // list rather than 404. Clients distinguish "no roms" from "system
    // doesn't exist" via /api/systems.
    let env = TestEnv::new().await;
    let app = test_api_router(env.state.clone());

    let resp = app
        .oneshot(
            Request::builder()
                .uri("/api/systems/nonexistent_system/roms")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    let json = assert_json_ok(resp).await;
    let roms = json.as_array().expect("should be an array");
    assert!(roms.is_empty(), "unknown system should produce empty list");
}

#[tokio::test(flavor = "multi_thread")]
async fn api_info_returns_system_info() {
    let env = TestEnv::new().await;
    let app = test_api_router(env.state.clone());

    let resp = app
        .oneshot(
            Request::builder()
                .uri("/api/info")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    let json = assert_json_ok(resp).await;

    // Standalone mode (--storage-path was given) always reports "folder";
    // sd/usb/nvme/nfs are RePlayOS-only kinds resolved from the device's mount table.
    assert_eq!(json["storage_kind"].as_str().unwrap(), "folder");
    assert!(
        json["storage_root"]
            .as_str()
            .unwrap()
            .contains("replay-integ-")
    );
    assert!(json["total_systems"].as_u64().unwrap() > 0);
    assert_eq!(json["total_games"].as_u64().unwrap(), 3);
    assert_eq!(json["total_favorites"].as_u64().unwrap(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn api_favorites_empty_initially() {
    let env = TestEnv::new().await;
    let app = test_api_router(env.state.clone());

    let resp = app
        .oneshot(
            Request::builder()
                .uri("/api/favorites")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    let json = assert_json_ok(resp).await;
    let favs = json.as_array().expect("should be an array");
    assert!(favs.is_empty(), "favorites should be empty initially");
}

#[tokio::test(flavor = "multi_thread")]
async fn api_recents_empty_initially() {
    let env = TestEnv::new().await;
    let app = test_api_router(env.state.clone());

    let resp = app
        .oneshot(
            Request::builder()
                .uri("/api/recents")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    let json = assert_json_ok(resp).await;
    let recents = json.as_array().expect("should be an array");
    assert!(recents.is_empty(), "recents should be empty initially");
}

#[tokio::test(flavor = "multi_thread")]
async fn api_systems_includes_multiple_systems() {
    let env = TestEnv::new().await;
    let app = test_api_router(env.state.clone());

    let resp = app
        .oneshot(
            Request::builder()
                .uri("/api/systems")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    let json = assert_json_ok(resp).await;
    let systems = json.as_array().unwrap();

    let with_games: Vec<&str> = systems
        .iter()
        .filter(|s| s["game_count"].as_u64().unwrap() > 0)
        .map(|s| s["folder_name"].as_str().unwrap())
        .collect();
    assert!(with_games.contains(&"nintendo_nes"));
    assert!(with_games.contains(&"sega_smd"));
}

/// The library CSV export returns a per-ROM, attachment-headed CSV with one
/// data row per ROM in the requested system, prefixed by the column header.
#[tokio::test(flavor = "multi_thread")]
async fn api_export_library_csv_returns_per_rom_rows() {
    use replay_control_core_server::coverage_export::{CSV_COLUMNS, csv_header_line};

    let env = TestEnv::new().await;
    let app = axum::Router::new()
        .nest("/api", replay_control_app::api::export::routes())
        .with_state(env.state.clone());

    let resp = app
        .oneshot(
            Request::builder()
                .uri("/api/export/library.csv?system=nintendo_nes")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(resp.status(), 200);
    assert_eq!(
        resp.headers().get("content-type").unwrap(),
        "text/csv; charset=utf-8"
    );
    let disposition = resp
        .headers()
        .get("content-disposition")
        .unwrap()
        .to_str()
        .unwrap();
    // Filename carries an ISO-basic UTC timestamp, e.g.
    // library-metadata-nintendo_nes-20260628T143005Z.csv
    assert!(
        disposition.starts_with("attachment; filename=\"library-metadata-nintendo_nes-"),
        "unexpected disposition: {disposition}"
    );
    assert!(disposition.ends_with(".csv\""));

    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .unwrap();
    let csv = String::from_utf8(bytes.to_vec()).unwrap();

    // Header first, then one CRLF-terminated row per seeded ROM.
    assert!(csv.starts_with(&csv_header_line()));
    assert!(csv.contains("TestGame.nes"));
    assert!(csv.contains("roms/nintendo_nes/TestGame.nes"));
    assert!(csv.contains("AnotherGame (USA).nes"));

    let lines: Vec<&str> = csv.lines().filter(|l| !l.is_empty()).collect();
    assert_eq!(lines.len(), 3, "header + 2 ROM rows");
    assert_eq!(CSV_COLUMNS[2], "rom_path");
    // Every row carries the full column set.
    for line in &lines[1..] {
        assert_eq!(line.split(',').count(), CSV_COLUMNS.len());
    }
}

/// "All systems" export (no `system` param, or an empty one) covers every
/// active system — a regression guard for the empty-string `?system=` that the
/// "All systems" <option> submits being mistaken for a system named "".
#[tokio::test(flavor = "multi_thread")]
async fn api_export_library_csv_all_systems_covers_every_rom() {
    let env = TestEnv::new().await;

    let data_line_count = |csv: &str| csv.lines().filter(|l| !l.is_empty()).count();

    for uri in ["/api/export/library.csv", "/api/export/library.csv?system="] {
        let app = axum::Router::new()
            .nest("/api", replay_control_app::api::export::routes())
            .with_state(env.state.clone());

        let resp = app
            .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
            .await
            .unwrap();

        assert_eq!(resp.status(), 200, "uri={uri}");
        let disposition = resp
            .headers()
            .get("content-disposition")
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        assert!(
            disposition.starts_with("attachment; filename=\"library-metadata-all-"),
            "uri={uri} disposition={disposition}"
        );

        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        let csv = String::from_utf8(bytes.to_vec()).unwrap();

        // Header + one row per ROM across all seeded systems (total_games == 3).
        assert_eq!(data_line_count(&csv), 4, "uri={uri}: header + 3 ROM rows");
        assert!(csv.contains("nintendo_nes"), "uri={uri}");
        assert!(csv.contains("sega_smd"), "uri={uri}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn external_marker_edits_refresh_both_layouts() {
    use replay_control_app::api::background::spawn_rom_watcher;
    use replay_control_app::types::RomWatcherStatus;
    use replay_control_core_server::storage::{StorageKind, StorageLocation};
    use std::fs;
    use tokio::time::{Duration, sleep, timeout};

    for kind in [StorageKind::Folder, StorageKind::Usb, StorageKind::Nfs] {
        let env = TestEnv::new().await;
        let state = &env.state;
        let storage = if kind != StorageKind::Folder {
            let roms = StorageLocation::from_path(env.tmp.clone(), kind);
            let data = if kind == StorageKind::Nfs {
                StorageLocation::from_path(env.tmp.join("sd"), StorageKind::Sd)
            } else {
                // Exercise both recursive roots with more directories than
                // the original watcher's event channel could hold.
                for n in 0..256 {
                    fs::create_dir_all(roms.roms_dir().join(format!("system{n}"))).unwrap();
                }
                roms.clone()
            };
            fs::create_dir_all(data.root.join("library/favorites")).unwrap();
            fs::create_dir_all(data.root.join("library/recent")).unwrap();
            roms.resolve_library(&data).unwrap()
        } else {
            state.storage()
        };
        *state.storage.write().unwrap() = Some(storage.clone());
        assert_eq!(state.library.get_favorites_count(&storage).await, 0);
        assert!(
            state
                .library
                .get_recents(&storage)
                .await
                .unwrap()
                .is_empty()
        );
        spawn_rom_watcher(state);
        timeout(Duration::from_secs(5), async {
            while state.rom_watcher_status() != RomWatcherStatus::Active {
                sleep(Duration::from_millis(25)).await;
            }
        })
        .await
        .expect("watcher startup");

        let group = storage.favorites_dir().join("Action");
        fs::create_dir(&group).unwrap();
        let rom = "roms/nintendo_nes/TestGame.nes";
        fs::write(group.join("nintendo_nes@TestGame.nes.fav"), rom).unwrap();
        fs::write(
            storage.recents_dir().join("nintendo_nes@TestGame.nes.rec"),
            rom,
        )
        .unwrap();
        timeout(Duration::from_secs(12), async {
            while state.library.get_favorites_count(&storage).await != 1
                || state.library.get_recents(&storage).await.unwrap().len() != 1
            {
                sleep(Duration::from_millis(100)).await;
            }
        })
        .await
        .expect("external changes must invalidate cached lists");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn rename_preserves_nested_rom_paths_and_unrelated_favourites() {
    use std::fs;
    let env = TestEnv::new().await;
    let storage = env.state.storage();
    let parent = storage.roms_dir().join("nintendo_nes/USA");
    let root = storage.favorites_dir();
    fs::create_dir_all(&parent).unwrap();
    fs::create_dir_all(root.join("Family/Top")).unwrap();
    fs::write(parent.join("Game.nes"), b"rom").unwrap();
    let marker = "nintendo_nes@Game.nes.fav";
    let original = "/roms/nintendo_nes/USA/Game.nes";
    let unrelated = "/roms/nintendo_nes/Japan/Game.nes";
    fs::write(root.join(marker), unrelated).unwrap();
    fs::write(root.join("Family/Top").join(marker), original).unwrap();

    let app = test_api_router(env.state.clone());
    let request = Request::put("/api/roms/rename")
        .header("content-type", "application/json")
        .body(Body::from(
            serde_json::json!({
                "relative_path": original,
                "new_filename": "New.nes"
            })
            .to_string(),
        ))
        .unwrap();
    assert_json_ok(app.oneshot(request).await.unwrap()).await;

    assert!(parent.join("New.nes").is_file());
    assert_eq!(fs::read_to_string(root.join(marker)).unwrap(), unrelated);
    assert!(!root.join("Family/Top").join(marker).exists());
    assert_eq!(
        fs::read_to_string(root.join("Family/Top/nintendo_nes@New.nes.fav")).unwrap(),
        "/roms/nintendo_nes/USA/New.nes"
    );
}

fn favorites_import_body(library: &str, boundary: &str, files: &[(&str, &str)]) -> String {
    let mut body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"library\"\r\n\r\n{library}\r\n"
    );
    for (filename, content) in files {
        body.push_str(&format!(
            "--{boundary}\r\n\
Content-Disposition: form-data; name=\"import\"; filename=\"{filename}\"\r\n\
Content-Type: text/plain\r\n\r\n\
{content}\r\n"
        ));
    }
    body.push_str(&format!("--{boundary}--\r\n"));
    body
}

fn favorites_import_request(body: String, boundary: &str) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri("/api/favorites/import")
        .header(
            "content-type",
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(Body::from(body))
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn api_favorites_import_adds_matching_markers_and_reports_skips() {
    let env = TestEnv::new().await;
    let app = test_api_router(env.state.clone());
    let boundary = "replay-fav-import-boundary";
    let storage = env.state.storage();

    // Warm the favorites cache before importing so the post-import count
    // proves invalidation rather than a cold read.
    assert_eq!(env.state.library.get_favorites_count(&storage).await, 0);

    let body = favorites_import_body(
        &storage.library_key(),
        boundary,
        &[
            (
                "nintendo_nes@TestGame.nes.fav",
                "/roms/nintendo_nes/TestGame.nes",
            ),
            (
                "sega_smd@Sonic The Hedgehog (USA).md.FAV",
                "sega_smd/Sonic The Hedgehog (USA).md",
            ),
            (
                "nintendo_nes@Missing Game.nes.fav",
                "nintendo_nes/Missing Game.nes",
            ),
            ("nintendo_nes@TestGame.nes.fav", "duplicate in batch"),
            ("not-a-marker.fav", "whatever"),
            (
                "nintendo_nes@AnotherGame (USA).nes.fav",
                "/roms/nintendo_nes/AnotherGame (USA).nes",
            ),
            ("nintendo_nes@sub/Evil.nes.fav", "nested path"),
            ("nintendo_nes@Empty.nes.fav", "   \n"),
            ("sega_smd@Almost.md.fav", "sega_smd/Almost.md"),
        ],
    );

    let preview = body.replace("name=\"import\"", "name=\"preview\"");
    let resp = app
        .clone()
        .oneshot(favorites_import_request(preview, boundary))
        .await
        .unwrap();
    assert_eq!(assert_json_ok(resp).await["ready"], 3);
    assert!(
        !storage
            .favorites_dir()
            .join("nintendo_nes@TestGame.nes.fav")
            .exists()
    );

    let resp = app
        .clone()
        .oneshot(favorites_import_request(body.clone(), boundary))
        .await
        .unwrap();
    let summary = assert_json_ok(resp).await;
    assert_eq!(summary["ready"], 3);
    assert_eq!(summary["missing_games"].as_array().unwrap().len(), 2);
    assert_eq!(summary["missing"], 2);
    assert_eq!(summary["duplicate"], 1);
    assert_eq!(summary["invalid"], 3);

    let favs_dir = storage.favorites_dir();
    assert_eq!(
        std::fs::read_to_string(favs_dir.join("nintendo_nes@TestGame.nes.fav")).unwrap(),
        "/roms/nintendo_nes/TestGame.nes"
    );
    assert_eq!(
        std::fs::read_to_string(favs_dir.join("sega_smd@Sonic The Hedgehog (USA).md.fav")).unwrap(),
        "/roms/sega_smd/Sonic The Hedgehog (USA).md"
    );
    assert_eq!(
        std::fs::read_to_string(favs_dir.join("nintendo_nes@AnotherGame (USA).nes.fav")).unwrap(),
        "/roms/nintendo_nes/AnotherGame (USA).nes"
    );
    for absent in [
        "sega_smd@Sonic The Hedgehog (USA).md.FAV",
        "nintendo_nes@Missing Game.nes.fav",
        "sega_smd@Almost.md.fav",
        "Empty.nes.fav",
        "Evil.nes.fav",
    ] {
        assert!(
            !favs_dir.join(absent).exists(),
            "{absent} must not be written"
        );
    }
    let fav_count = std::fs::read_dir(&favs_dir)
        .unwrap()
        .flatten()
        .filter(|entry| entry.path().is_file())
        .count();
    assert_eq!(fav_count, 3, "only the matching markers are written");

    // Favorites cache invalidated immediately and the API reports the imports.
    assert_eq!(env.state.library.get_favorites_count(&storage).await, 3);
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/favorites")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let favorites = assert_json_ok(resp).await;
    assert_eq!(favorites.as_array().unwrap().len(), 3);
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/favorites/check/nintendo_nes/TestGame.nes")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(assert_json_ok(resp).await["is_favorite"], true);

    let folder = favs_dir.join("Nested");
    std::fs::create_dir(&folder).unwrap();
    let sonic = "sega_smd@Sonic The Hedgehog (USA).md.fav";
    std::fs::rename(favs_dir.join(sonic), folder.join(sonic)).unwrap();

    // Re-importing the same pack is idempotent: nothing added, existing
    // favorites untouched.
    let resp = app
        .oneshot(favorites_import_request(body, boundary))
        .await
        .unwrap();
    let summary = assert_json_ok(resp).await;
    assert_eq!(summary["ready"], 0);

    assert_eq!(summary["duplicate"], 4);
    assert!(!favs_dir.join(sonic).exists());
    assert_eq!(summary["missing"], 2);
    assert_eq!(summary["invalid"], 3);
    assert_eq!(env.state.library.get_favorites_count(&storage).await, 3);
    assert_eq!(
        std::fs::read_to_string(favs_dir.join("nintendo_nes@TestGame.nes.fav")).unwrap(),
        "/roms/nintendo_nes/TestGame.nes"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn api_favorites_import_rejects_missing_files_and_oversized_markers() {
    let env = TestEnv::new().await;
    let app = test_api_router(env.state.clone());
    let boundary = "replay-fav-import-empty";
    let storage = env.state.storage();

    // No multipart file part at all.
    let empty = favorites_import_body(&storage.library_key(), boundary, &[]);
    let resp = app
        .clone()
        .oneshot(favorites_import_request(empty, boundary))
        .await
        .unwrap();
    assert_eq!(resp.status(), 400);

    for (library, files, status) in [
        (
            "other-library",
            vec![("nintendo_nes@TestGame.nes.fav", "x")],
            409,
        ),
        (
            &*storage.library_key(),
            vec![
                ("nintendo_nes@TestGame.nes.fav", "x"),
                ("backup.zip", "zip"),
            ],
            400,
        ),
    ] {
        let body = favorites_import_body(library, boundary, &files);
        let response = app
            .clone()
            .oneshot(favorites_import_request(body, boundary))
            .await
            .unwrap();
        assert_eq!(response.status(), status);
    }

    // A single marker over the per-file cap is rejected with 413. The body is
    // also larger than axum's 2 MiB default, proving the route's explicit body
    // limit lets the streaming cap (not a body-limit stream error) decide.
    let oversized = "a".repeat(2_500_000);
    let body = favorites_import_body(
        &storage.library_key(),
        boundary,
        &[("nintendo_nes@TestGame.nes.fav", oversized.as_str())],
    );
    let resp = app
        .clone()
        .oneshot(favorites_import_request(body, boundary))
        .await
        .unwrap();
    assert_eq!(resp.status(), 413);

    // Content over the core path-length cap but under the upload cap is
    // reported as an invalid marker, not persisted.
    let too_long_path = "/roms/nintendo_nes/".to_string() + &"a".repeat(5_000);
    let body = favorites_import_body(
        &storage.library_key(),
        boundary,
        &[("nintendo_nes@TestGame.nes.fav", too_long_path.as_str())],
    );
    let resp = app
        .oneshot(favorites_import_request(body, boundary))
        .await
        .unwrap();
    let summary = assert_json_ok(resp).await;
    assert_eq!(summary["ready"], 0);
    assert_eq!(summary["invalid"], 1);
    assert!(
        !storage
            .favorites_dir()
            .join("nintendo_nes@TestGame.nes.fav")
            .exists()
    );
}
