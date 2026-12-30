//! Alternate names from TheGamesDB and LaunchBox.

use std::collections::{HashMap, HashSet};

use crate::library_db::AliasInsert;
#[cfg(test)]
use crate::library_db::GameEntry;
use replay_control_core::title_utils::{fuzzy_match_key, resolve_to_library_title};

/// Build TGDB alternate name alias tuples for a system.
///
/// Matches canonical games in the embedded TGDB data to library entries via
/// normalized title, then returns alias tuples for their alternate names.
///
/// Returns `(system, base_title, alias_name, alias_region, source)` tuples.
///
/// # Arguments
/// * `system` - The system folder name.
/// * `library_base_titles` - Set of all `base_title` values in the library.
/// * `library_fuzzy` - Map of `fuzzy_match_key(base_title)` -> `base_title`.
pub async fn build_tgdb_alias_tuples(
    system: &str,
    library_base_titles: &HashSet<&str>,
    library_fuzzy: &HashMap<String, &str>,
) -> Vec<AliasInsert> {
    use crate::game_db;
    use replay_control_core::systems;

    let is_arcade = systems::is_arcade_system(system);

    // TGDB alternates are only available for non-arcade systems with game_db coverage.
    if is_arcade || !game_db::has_system(system).await {
        return Vec::new();
    }

    let alternates = game_db::system_alternates(system).await;
    if alternates.is_empty() {
        return Vec::new();
    }

    let games = game_db::system_games_by_id(system).await;
    if games.is_empty() {
        return Vec::new();
    }

    let mut aliases: Vec<AliasInsert> = Vec::new();

    for (game_id, alt_names) in alternates {
        if let Some(game) = games.get(&game_id) {
            let resolved =
                resolve_to_library_title(&game.display_name, library_base_titles, library_fuzzy);
            if !library_base_titles.contains(resolved.as_str())
                && !library_fuzzy.contains_key(&fuzzy_match_key(&resolved))
            {
                continue; // Game not in user's library
            }
            let library_bt = resolved;

            for alt in &alt_names {
                let alt_resolved =
                    resolve_to_library_title(alt, library_base_titles, library_fuzzy);
                if alt_resolved != library_bt && !alt_resolved.is_empty() {
                    // Forward: library game -> alternate name
                    aliases.push(AliasInsert {
                        system: system.to_string(),
                        base_title: library_bt.clone(),
                        alias_name: alt_resolved.clone(),
                        alias_region: String::new(),
                        source: "tgdb".to_string(),
                    });
                    // Reverse: if the alternate is also in the library, link back
                    if library_base_titles.contains(alt_resolved.as_str())
                        || library_fuzzy.contains_key(&fuzzy_match_key(&alt_resolved))
                    {
                        aliases.push(AliasInsert {
                            system: system.to_string(),
                            base_title: alt_resolved,
                            alias_name: library_bt.clone(),
                            alias_region: String::new(),
                            source: "tgdb".to_string(),
                        });
                    }
                }
            }
        }
    }

    aliases
}

pub use super::series::build_wikidata_series_tuples;

/// Resolve LaunchBox alternate names into alias tuples.
///
/// Groups alternate names by DatabaseID, includes primary game names, then
/// resolves each group against the library's base_titles. Returns alias tuples
/// for groups where at least one name matches a library entry.
///
/// Returns `(system, base_title, alias_name, alias_region, source)` tuples.
///
/// # Arguments
/// * `alt_names` - Parsed alternate name entries from LaunchBox XML.
/// * `game_names` - DatabaseID -> primary game name mapping.
/// * `base_titles` - Map of `base_title` -> `[system, ...]` from the library DB.
pub fn resolve_launchbox_aliases(
    alt_names: &[crate::launchbox::LbAlternateName],
    game_names: &HashMap<String, String>,
    base_titles: &HashMap<String, Vec<String>>,
) -> Vec<AliasInsert> {
    if alt_names.is_empty() {
        return Vec::new();
    }

    // Group alternates by DatabaseID -> Vec<(name, region)>.
    // Include the primary game name so that alias groups contain ALL names for a game.
    let mut by_db_id: HashMap<String, Vec<(String, String)>> = HashMap::new();
    for alt in alt_names {
        by_db_id
            .entry(alt.database_id.clone())
            .or_default()
            .push((alt.alternate_name.clone(), alt.region.clone()));
    }
    // Add primary game name to each group (with empty region).
    for (db_id, primary_name) in game_names {
        by_db_id
            .entry(db_id.clone())
            .or_default()
            .push((primary_name.clone(), String::new()));
    }

    // Build lookup maps for fuzzy matching (colon/dash normalization).
    let library_exact: HashSet<&str> = base_titles.keys().map(|s| s.as_str()).collect();

    let library_fuzzy: HashMap<String, &str> = base_titles
        .keys()
        .map(|bt| (fuzzy_match_key(bt), bt.as_str()))
        .collect();

    // For each DatabaseID group, check if any alternate name resolves to a known base_title.
    // If it does, create alias entries linking the other alternates to that base_title.
    let mut aliases: Vec<AliasInsert> = Vec::new();

    for alts in by_db_id.values() {
        // Find which alternate resolves to a library base_title.
        let mut matched_bt: Option<(String, String)> = None; // (base_title, system)
        for (alt_name, _) in alts {
            let resolved = resolve_to_library_title(alt_name, &library_exact, &library_fuzzy);
            if let Some(systems) = base_titles.get(&resolved) {
                matched_bt = Some((resolved, systems[0].clone()));
                break;
            }
        }

        if let Some((bt, system)) = matched_bt {
            // Insert all other alternates as aliases of this base_title.
            for (alt_name, region) in alts {
                let resolved = resolve_to_library_title(alt_name, &library_exact, &library_fuzzy);
                if resolved != bt && !resolved.is_empty() {
                    aliases.push(AliasInsert {
                        system: system.clone(),
                        base_title: bt.clone(),
                        alias_name: resolved,
                        alias_region: region.clone(),
                        source: "launchbox".to_string(),
                    });
                }
            }
        }
    }

    aliases
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog_pool::{init_test_catalog, using_stub_data};

    fn make_entry(system: &str, base_title: &str) -> GameEntry {
        GameEntry {
            system: system.into(),
            rom_filename: format!("{base_title}.sfc"),
            rom_path: format!("/roms/{system}/{base_title}.sfc"),
            display_name: None,
            size_bytes: 1000,
            is_m3u: false,
            box_art_url: None,
            driver_status: None,
            genre: None,
            genre_group: String::new(),
            players: None,
            rating: None,
            rating_count: None,
            is_clone: false,
            base_title: base_title.into(),
            region: String::new(),
            is_translation: false,
            is_hack: false,
            is_special: false,
            crc32: None,
            hash_mtime: None,
            hash_size_bytes: None,
            hash_matched_name: None,
            identity_state: crate::library_db::IdentityState::Unknown,
            series_key: String::new(),
            developer: String::new(),
            release_date: None,
            release_precision: None,
            release_region_used: None,
            cooperative: false,
            normalized_title: String::new(),
            normalized_title_alt: String::new(),
            board: None,
            ra_id: String::new(),
            rc_hash: None,
            is_mature: false,
        }
    }

    #[tokio::test]
    async fn tgdb_aliases_empty_for_arcade() {
        let exact: HashSet<&str> = HashSet::new();
        let fuzzy: HashMap<String, &str> = HashMap::new();
        let result = build_tgdb_alias_tuples("arcade_fbneo", &exact, &fuzzy).await;
        assert!(result.is_empty());
    }

    #[tokio::test]
    async fn tgdb_aliases_empty_for_unsupported_system() {
        let exact: HashSet<&str> = HashSet::new();
        let fuzzy: HashMap<String, &str> = HashMap::new();
        let result = build_tgdb_alias_tuples("nonexistent_system", &exact, &fuzzy).await;
        assert!(result.is_empty());
    }

    #[tokio::test]
    async fn wikidata_series_works_for_arcade() {
        init_test_catalog().await;
        // "some game" won't match anything, but it shouldn't panic.
        let entries = vec![make_entry("arcade_fbneo", "some game")];
        let result = build_wikidata_series_tuples("arcade_fbneo", &entries)
            .await
            .unwrap();
        // No match expected for a fake game, but the function runs without skipping.
        assert!(result.is_empty());
    }

    #[tokio::test]
    async fn wikidata_series_empty_for_empty_library() {
        let result = build_wikidata_series_tuples("nintendo_snes", &[])
            .await
            .unwrap();
        assert!(result.is_empty());
    }

    #[tokio::test]
    async fn wikidata_series_subtitle_stripped_matching() {
        init_test_catalog().await;
        if using_stub_data() {
            return;
        }
        // ROM has "dodonpachi ii - bee storm" as base_title.
        // Wikidata has "DoDonPachi II" (no subtitle).
        // The subtitle-stripped fallback should match via "dodonpachi ii".
        let mut entry = make_entry("arcade_fbneo", "dodonpachi ii - bee storm");
        entry.display_name = Some("DoDonPachi II - Bee Storm (World, ver. 102)".to_string());
        let result = build_wikidata_series_tuples("arcade_fbneo", &[entry])
            .await
            .unwrap();
        let has_donpachi = result.iter().any(|s| s.series_name == "DonPachi");
        assert!(
            has_donpachi,
            "Should match DonPachi series via subtitle stripping, got: {:?}",
            result
        );
        // The series entry should use the ROM's actual base_title, not the stripped form.
        let donpachi_entry = result.iter().find(|s| s.series_name == "DonPachi").unwrap();
        assert_eq!(
            donpachi_entry.base_title, "dodonpachi ii - bee storm",
            "Series entry should use the full base_title"
        );
    }

    #[tokio::test]
    async fn wikidata_series_multi_base_title_per_norm_key() {
        init_test_catalog().await;
        if using_stub_data() {
            return;
        }
        // Bug fix: when multiple ROMs normalize to the same Wikidata key,
        // ALL of them should get game_series entries (not just the first one).
        //
        // ddp2j has base_title "dodonpachi ii" (direct match to Wikidata "dodonpachi ii").
        // ddp2 has base_title "dodonpachi ii - bee storm" (subtitle-stripped to "dodonpachi ii").
        // Both should appear in the series.
        let entries = vec![
            make_entry("arcade_fbneo", "dodonpachi ii"),
            make_entry("arcade_fbneo", "dodonpachi ii - bee storm"),
        ];
        let result = build_wikidata_series_tuples("arcade_fbneo", &entries)
            .await
            .unwrap();
        let donpachi_bts: Vec<&str> = result
            .iter()
            .filter(|s| s.series_name == "DonPachi")
            .map(|s| s.base_title.as_str())
            .collect();
        assert!(
            donpachi_bts.contains(&"dodonpachi ii"),
            "Should have series entry for 'dodonpachi ii', got: {:?}",
            donpachi_bts
        );
        assert!(
            donpachi_bts.contains(&"dodonpachi ii - bee storm"),
            "Should have series entry for 'dodonpachi ii - bee storm', got: {:?}",
            donpachi_bts
        );
    }

    #[tokio::test]
    async fn wikidata_series_skips_entries_without_base_title() {
        init_test_catalog().await;
        let entries = vec![make_entry("nintendo_snes", "")];
        let result = build_wikidata_series_tuples("nintendo_snes", &entries)
            .await
            .unwrap();
        // Even if there's a wikidata match, entries with empty base_title are skipped
        assert!(result.is_empty());
    }

    #[tokio::test]
    async fn tgdb_aliases_source_is_tgdb() {
        // If we get any results, verify the source field
        let exact: HashSet<&str> = ["super mario world"].into_iter().collect();
        let fuzzy: HashMap<String, &str> =
            [(fuzzy_match_key("super mario world"), "super mario world")]
                .into_iter()
                .collect();
        let result = build_tgdb_alias_tuples("nintendo_snes", &exact, &fuzzy).await;
        for a in &result {
            assert_eq!(a.source, "tgdb");
            assert_eq!(a.system, "nintendo_snes");
        }
    }

    #[tokio::test]
    async fn tgdb_aliases_uses_catalog_ids_not_vec_indexes() {
        init_test_catalog().await;
        if using_stub_data() {
            return;
        }

        let exact: HashSet<&str> = [
            "the super shinobi ii",
            "shinobi iii - return of the ninja master",
        ]
        .into_iter()
        .collect();
        let fuzzy: HashMap<String, &str> = exact
            .iter()
            .map(|title| (fuzzy_match_key(title), *title))
            .collect();

        let result = build_tgdb_alias_tuples("sega_smd", &exact, &fuzzy).await;
        assert!(
            result.iter().any(|alias| {
                alias.base_title == "the super shinobi ii"
                    && alias.alias_name == "shinobi iii - return of the ninja master"
            }),
            "expected The Super Shinobi II to link to Shinobi III, got: {result:?}"
        );
        assert!(
            result.iter().any(|alias| {
                alias.base_title == "shinobi iii - return of the ninja master"
                    && alias.alias_name == "the super shinobi ii"
            }),
            "expected Shinobi III to link back to The Super Shinobi II, got: {result:?}"
        );
    }

    // --- resolve_launchbox_aliases ---

    fn make_lb_alt(db_id: &str, name: &str, region: &str) -> crate::launchbox::LbAlternateName {
        crate::launchbox::LbAlternateName {
            database_id: db_id.into(),
            alternate_name: name.into(),
            region: region.into(),
        }
    }

    #[test]
    fn launchbox_aliases_empty_when_no_alt_names() {
        let game_names: HashMap<String, String> = HashMap::new();
        let base_titles: HashMap<String, Vec<String>> = HashMap::new();
        let result = resolve_launchbox_aliases(&[], &game_names, &base_titles);
        assert!(result.is_empty());
    }

    #[test]
    fn launchbox_aliases_no_match_returns_empty() {
        let alt_names = vec![make_lb_alt("1", "Unknown Game", "USA")];
        let game_names: HashMap<String, String> = HashMap::new();
        let base_titles: HashMap<String, Vec<String>> = HashMap::new();
        let result = resolve_launchbox_aliases(&alt_names, &game_names, &base_titles);
        assert!(result.is_empty());
    }

    #[test]
    fn launchbox_aliases_resolves_primary_to_library() {
        // base_title() normalizes "Super Mario Bros." to "super mario bros" (lowercase, no period)
        let alt_names = vec![make_lb_alt("1", "Super Mario Bros. (Japanese)", "Japan")];
        let mut game_names: HashMap<String, String> = HashMap::new();
        game_names.insert("1".into(), "Super Mario Bros.".into());

        let mut base_titles: HashMap<String, Vec<String>> = HashMap::new();
        // Use the normalized form that resolve_to_library_title would produce
        base_titles.insert("super mario bros".into(), vec!["nintendo_nes".into()]);

        let result = resolve_launchbox_aliases(&alt_names, &game_names, &base_titles);
        // The primary name resolves to "super mario bros" which matches the library.
        // The Japanese alt also resolves to "super mario bros" (same normalized form),
        // so it won't produce a separate alias (resolved == bt).
        // If they differ, an alias would be created.
        // In this case both normalize to the same thing, so no alias is emitted.
        // Let's use a truly different alternate name.
        assert!(result.is_empty()); // Same normalized form = no alias

        // Now with a genuinely different alternate name:
        let alt_names2 = vec![make_lb_alt("1", "Mario 1", "")];
        let result2 = resolve_launchbox_aliases(&alt_names2, &game_names, &base_titles);
        assert!(!result2.is_empty());
        for a in &result2 {
            assert_eq!(a.system, "nintendo_nes");
            assert_eq!(a.base_title, "super mario bros");
            assert_eq!(a.source, "launchbox");
        }
    }

    #[test]
    fn launchbox_aliases_source_is_launchbox() {
        let alt_names = vec![make_lb_alt("1", "Sonic Hedgehog", "")];
        let mut game_names: HashMap<String, String> = HashMap::new();
        game_names.insert("1".into(), "Sonic The Hedgehog".into());

        let mut base_titles: HashMap<String, Vec<String>> = HashMap::new();
        base_titles.insert("sonic the hedgehog".into(), vec!["sega_smd".into()]);

        let result = resolve_launchbox_aliases(&alt_names, &game_names, &base_titles);
        for a in &result {
            assert_eq!(a.source, "launchbox");
        }
    }

    #[tokio::test]
    async fn wikidata_series_source_is_wikidata() {
        init_test_catalog().await;
        // Build entries for games that might be in wikidata
        let entries = vec![
            make_entry("nintendo_snes", "super mario world"),
            make_entry("nintendo_snes", "the legend of zelda"),
        ];
        let result = build_wikidata_series_tuples("nintendo_snes", &entries)
            .await
            .unwrap();
        for s in &result {
            assert_eq!(s.source, "wikidata");
            assert_eq!(s.system, "nintendo_snes");
        }
    }

    #[tokio::test]
    async fn wikidata_series_donpachi_direct_match() {
        init_test_catalog().await;
        if using_stub_data() {
            return;
        }
        // These base_titles should match Wikidata entries directly (no subtitle stripping needed).
        let entries = vec![
            make_entry("arcade_fbneo", "donpachi"),
            make_entry("arcade_fbneo", "dodonpachi"),
            make_entry("arcade_fbneo", "dodonpachi dai-ou-jou"),
            make_entry("arcade_fbneo", "dodonpachi saidaioujou"),
        ];
        let result = build_wikidata_series_tuples("arcade_fbneo", &entries)
            .await
            .unwrap();
        // All 4 should match the DonPachi series
        let donpachi_count = result
            .iter()
            .filter(|s| s.series_name == "DonPachi")
            .count();
        assert!(
            donpachi_count >= 4,
            "Expected at least 4 DonPachi series matches, got {donpachi_count}. Full results: {:?}",
            result
        );
    }

    #[tokio::test]
    async fn wikidata_series_donpachi_sequel_links() {
        init_test_catalog().await;
        if using_stub_data() {
            return;
        }
        // Verify that sequel chain data is resolved for DonPachi entries.
        let entries = vec![
            make_entry("arcade_fbneo", "donpachi"),
            make_entry("arcade_fbneo", "dodonpachi"),
            make_entry("arcade_fbneo", "dodonpachi ii - bee storm"),
        ];
        let result = build_wikidata_series_tuples("arcade_fbneo", &entries)
            .await
            .unwrap();

        // DonPachi should have followed_by pointing to "dodonpachi" (resolved library base_title).
        let donpachi = result
            .iter()
            .find(|s| s.base_title == "donpachi")
            .expect("Should have donpachi entry");
        assert_eq!(
            donpachi.followed_by_base_title.as_deref(),
            Some("dodonpachi"),
            "DonPachi's followed_by should resolve to library base_title 'dodonpachi'"
        );

        // DoDonPachi should have follows = "donpachi" and followed_by = "dodonpachi ii - bee storm"
        // (or "DoDonPachi II" if not resolved to library).
        let dodonpachi = result
            .iter()
            .find(|s| s.base_title == "dodonpachi")
            .expect("Should have dodonpachi entry");
        assert_eq!(
            dodonpachi.follows_base_title.as_deref(),
            Some("donpachi"),
            "DoDonPachi's follows should resolve to 'donpachi'"
        );
        // followed_by should be either the library base_title or the raw Wikidata title
        assert!(
            dodonpachi.followed_by_base_title.is_some(),
            "DoDonPachi should have a followed_by link"
        );
    }

    #[tokio::test]
    async fn wikidata_series_cross_system_matching() {
        init_test_catalog().await;
        if using_stub_data() {
            return;
        }
        // Metal Slug 6 is on Atomiswave (arcade_dc) but Wikidata maps it to arcade_fbneo.
        let entries = vec![make_entry("arcade_dc", "metal slug 6")];
        let result = build_wikidata_series_tuples("arcade_dc", &entries)
            .await
            .unwrap();
        let ms6 = result.iter().find(|s| s.base_title == "metal slug 6");
        assert!(
            ms6.is_some(),
            "Metal Slug 6 on arcade_dc should match Wikidata entry from another system. Got: {:?}",
            result
        );
        assert_eq!(ms6.unwrap().series_name, "Metal Slug");
        assert_eq!(ms6.unwrap().system, "arcade_dc");

        // Metal Slug X has console entries but no explicit arcade platform.
        let entries = vec![make_entry(
            "arcade_fbneo",
            "metal slug x - super vehicle-001",
        )];
        let result = build_wikidata_series_tuples("arcade_fbneo", &entries)
            .await
            .unwrap();
        let msx = result
            .iter()
            .find(|s| s.base_title == "metal slug x - super vehicle-001");
        assert!(
            msx.is_some(),
            "Metal Slug X on arcade should match sony_psx Wikidata entry via subtitle stripping. Got: {:?}",
            result
        );
        assert_eq!(msx.unwrap().series_name, "Metal Slug");
    }

    #[tokio::test]
    async fn wikidata_series_roman_numeral_matching() {
        init_test_catalog().await;
        // "Streets of Rage II" (roman) should match Wikidata "Streets of Rage 2" (arabic)
        let entries = vec![make_entry("sega_smd", "streets of rage ii")];
        let result = build_wikidata_series_tuples("sega_smd", &entries)
            .await
            .unwrap();
        let sor = result.iter().find(|s| s.base_title == "streets of rage ii");
        assert!(
            sor.is_some(),
            "Roman numeral 'ii' should match Wikidata '2'. Got: {:?}",
            result
        );
        assert_eq!(sor.unwrap().series_name, "Streets of Rage");
    }
    #[tokio::test]
    async fn series_game_gear_sequel_has_both_regional_names() {
        init_test_catalog().await;
        if using_stub_data() {
            return;
        }
        let system = "sega_gg";
        let games = [
            "ecco the dolphin",
            "ecco - the tides of time",
            "ecco the dolphin ii",
        ]
        .map(|name| make_entry(system, name));
        let rows = build_wikidata_series_tuples(system, &games).await.unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].followed_by_id, "Q1967427");
        for sequel in &rows[1..] {
            assert_eq!(sequel.series_id, rows[0].series_id);
            assert_eq!(sequel.game_id.as_deref(), Some("Q1967427"));
            assert_eq!(sequel.follows_id, "Q1971610");
        }
    }

    #[tokio::test]
    async fn series_arcade_editions_and_ambiguous_aliases() {
        init_test_catalog().await;
        if using_stub_data() {
            return;
        }
        let holiday = make_entry("ibm_pc", "lemmings - holiday lemmings");
        let rows = build_wikidata_series_tuples("ibm_pc", &[holiday])
            .await
            .unwrap();
        assert!(rows.iter().any(|row| row.series_name == "Lemmings"
            && row.game_id.is_none()
            && row.series_order.is_none()
            && row.follows_id.is_empty()
            && row.followed_by_id.is_empty()));
        for (system, file, title, game) in [
            (
                "arcade_mame",
                "dfkbl.zip",
                "dodonpachi dai-fukkatsu black label",
                Some("Q2066431"),
            ),
            (
                "arcade_mame",
                "ddpdfk.zip",
                "dodonpachi dai-fukkatsu ver 1.5",
                Some("Q2066431"),
            ),
            ("arcade_mame", "ddp3.zip", "dodonpachi iii", Some("Q936011")),
            (
                "arcade_fbneo",
                "ddp2100c.zip",
                "dodonpachi - feng bao",
                Some("Q5285906"),
            ),
            ("commodore_ami", "seek.adf", "seek & destroy", None),
            (
                "nintendo_snes",
                "pocky.sfc",
                "pocky and rocky 2",
                Some("Q7206480"),
            ),
            ("sega_cd", "sonic cd.chd", "sonic cd", Some("Q579708")),
            (
                "arcade_fbneo",
                "gunbird2.zip",
                "gunbird 2",
                Some("Q3086680"),
            ),
            ("arcade_fbneo", "treahunt.zip", "treasure hunt", None),
            ("arcade_fbneo", "quantum.zip", "quantum", None),
            ("atari_2600", "football.a26", "football", None),
        ] {
            let mut rom = make_entry(system, title);
            rom.rom_filename = file.into();

            let rows = build_wikidata_series_tuples(system, &[rom]).await.unwrap();
            assert_eq!(
                rows.first().and_then(|row| row.game_id.as_deref()),
                game,
                "{file}"
            );
        }
    }
}
