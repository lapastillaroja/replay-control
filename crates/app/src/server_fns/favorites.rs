use super::*;
#[cfg(feature = "ssr")]
use replay_control_core::title_utils::strip_tags;
#[cfg(feature = "ssr")]
use replay_control_core_server::favorites as marker_files;
#[cfg(feature = "ssr")]
use replay_control_core_server::library_db::{GameEntry, LibraryDb};

/// A favorite enriched with box art URL, genre, and arcade board.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FavoriteWithArt {
    #[serde(flatten)]
    pub fav: Favorite,
    pub box_art_url: Option<String>,
    /// Genre string for display (e.g., "Platform", "Beat 'em Up").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub genre: Option<String>,
    /// Curated arcade hardware board, when the favorite is an arcade game
    /// with a mapped board.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub board: Option<ArcadeBoard>,
}

/// Result of organizing favorites into subfolders.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct OrganizeResult {
    pub organized: usize,
    pub skipped: usize,
}

#[server(prefix = "/sfn", endpoint = "/get_favorites")]
pub async fn get_favorites() -> Result<Vec<FavoriteWithArt>, ServerFnError> {
    let state = super::app_state()?;
    let favs = marker_files::list_favorites(&state.storage())
        .await
        .map_err(|e| super::to_user_error("Failed to load favorites", e))?;
    Ok(enrich_favorites(&state, favs).await)
}

#[server(prefix = "/sfn")]
pub async fn get_system_favorites(system: String) -> Result<Vec<FavoriteWithArt>, ServerFnError> {
    let state = super::app_state()?;
    let favs = marker_files::list_favorites_for_system(&state.storage(), &system)
        .await
        .map_err(|e| super::to_user_error("Failed to load favorites", e))?;
    Ok(enrich_favorites(&state, favs).await)
}

/// Pair each favorite with its DB-backed `box_art_url`, `genre_group`, and
/// arcade `board`.
///
/// One batch DB read keyed by `(system, rom_filename)`. Keys are built once
/// and consumed inside the read closure so the post-read zip doesn't need a
/// second `.clone()` per favorite.
#[cfg(feature = "ssr")]
async fn enrich_favorites(
    state: &crate::api::AppState,
    favs: Vec<Favorite>,
) -> Vec<FavoriteWithArt> {
    let keys: Vec<(String, String)> = favs
        .iter()
        .map(|f| (f.game.system.clone(), f.game.rom_filename.clone()))
        .collect();
    let favs_count = favs.len();

    let art_meta = state
        .library_reader
        .read(move |conn| {
            let entries = LibraryDb::lookup_game_entries(conn, &keys).unwrap_or_default();
            keys.iter()
                .map(|k| {
                    let entry = entries.get(k);
                    let box_art_url = entry.and_then(|e| e.box_art_url.clone());
                    let genre = entry
                        .map(|e| &e.genre_group)
                        .filter(|g| !g.is_empty())
                        .cloned();
                    let board = entry.and_then(|e| e.board);
                    (box_art_url, genre, board)
                })
                .collect()
        })
        .await
        .unwrap_or_else(|| vec![(None, None, None); favs_count]);

    favs.into_iter()
        .zip(art_meta)
        .map(|(fav, (box_art_url, genre, board))| FavoriteWithArt {
            fav,
            box_art_url,
            genre,
            board,
        })
        .collect()
}

#[server(prefix = "/sfn")]
pub async fn add_favorite(
    library_key: String,
    system: String,
    rom_path: String,
    grouped: bool,
) -> Result<Favorite, ServerFnError> {
    let state = super::app_state()?;
    let storage = super::library_for_mutation(&state, "add favorites", &library_key).await?;
    let result = marker_files::add_favorite(&storage, &system, &rom_path, grouped)
        .await
        .map_err(|e| super::to_user_error("Failed to add favorite", e))?;
    state.library.invalidate_favorites().await;
    state.invalidate_user_caches().await;
    Ok(result)
}

#[server(prefix = "/sfn")]
pub async fn remove_favorite(
    library_key: String,
    filename: String,
    subfolder: Option<String>,
) -> Result<(), ServerFnError> {
    let state = super::app_state()?;
    let storage = super::library_for_mutation(&state, "remove favorites", &library_key).await?;

    match &subfolder {
        Some(s) if !s.is_empty() => {
            // Caller knows the subfolder — remove from that specific location.
            marker_files::remove_favorite(&storage, &filename, Some(s))
                .map_err(|e| super::to_user_error("Failed to remove favorite", e))?;
        }
        _ => {
            // Caller doesn't know the subfolder (e.g., game detail page).
            // Remove from all locations (root + all subfolders) since the
            // same .fav may exist in multiple places after reorganization.
            marker_files::remove_favorite_everywhere(&storage, &filename)
                .map_err(|e| super::to_user_error("Failed to remove favorite", e))?;
        }
    }

    state.library.invalidate_favorites().await;
    state.invalidate_user_caches().await;
    Ok(())
}

#[server(prefix = "/sfn")]
pub async fn organize_favorites(
    library_key: String,
    primary: OrganizeCriteria,
    secondary: Option<OrganizeCriteria>,
    keep_originals: bool,
) -> Result<OrganizeResult, ServerFnError> {
    let state = super::app_state()?;
    let storage = super::library_for_mutation(&state, "organize favorites", &library_key).await?;
    let needs_ratings =
        primary == OrganizeCriteria::Rating || secondary == Some(OrganizeCriteria::Rating);
    // Ratings now live in `game_library.rating` (denormalized at enrichment),
    // so the organizer reads them through the library pool keyed by
    // (system, rom_filename) — no normalized-title bridge needed.
    let ratings = if needs_ratings {
        state
            .library_reader
            .read(|conn| LibraryDb::all_ratings(conn).unwrap_or_default())
            .await
    } else {
        None
    };
    let result = marker_files::organize_favorites(
        &storage,
        primary,
        secondary,
        keep_originals,
        ratings.as_ref(),
    )
    .await
    .map_err(|e| super::to_user_error("Failed to organize favorites", e))?;
    state.library.invalidate_favorites().await;
    state.invalidate_user_caches().await;
    Ok(OrganizeResult {
        organized: result.organized,
        skipped: result.skipped,
    })
}

#[server(prefix = "/sfn")]
pub async fn group_favorites(library_key: String) -> Result<usize, ServerFnError> {
    let state = super::app_state()?;
    let storage = super::library_for_mutation(&state, "group favorites", &library_key).await?;
    let result = marker_files::group_by_system(&storage)
        .map_err(|e| super::to_user_error("Failed to group favorites", e))?;
    state.library.invalidate_favorites().await;
    state.invalidate_user_caches().await;
    Ok(result)
}

#[server(prefix = "/sfn")]
pub async fn flatten_favorites(library_key: String) -> Result<usize, ServerFnError> {
    let state = super::app_state()?;
    let storage = super::library_for_mutation(&state, "flatten favorites", &library_key).await?;
    let result = marker_files::flatten_favorites(&storage)
        .map_err(|e| super::to_user_error("Failed to flatten favorites", e))?;
    state.library.invalidate_favorites().await;
    state.invalidate_user_caches().await;
    Ok(result)
}

#[cfg(feature = "ssr")]
fn frequent_values<'a>(values: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let mut counts = std::collections::HashMap::new();
    for value in values.filter(|value| !value.trim().is_empty()) {
        *counts.entry(value).or_insert(0usize) += 1;
    }
    let mut ranked = counts.into_iter().collect::<Vec<_>>();
    ranked.sort_unstable_by_key(|&(value, count)| (std::cmp::Reverse(count), value));
    ranked.into_iter().take(3).map(|(value, _)| value).collect()
}

/// Recommend related games, series entries, developers and arcade boards.
#[server(prefix = "/sfn")]
pub async fn get_favorites_recommendations() -> Result<Vec<super::GameSection>, ServerFnError> {
    #[cfg(feature = "ssr")]
    let fn_start = std::time::Instant::now();
    use super::{GameSection, RecommendedGame};

    let state = super::app_state()?;

    if let Some(cached) = state.response_cache.favorites_recommendations.get() {
        #[cfg(feature = "ssr")]
        tracing::debug!(
            elapsed_ms = fn_start.elapsed().as_millis(),
            "get_favorites_recommendations cache hit"
        );
        return Ok(cached);
    }

    let storage = state.storage();

    let (region_str, region_secondary_str) = super::region_strings(&state);

    let recents = state
        .library
        .get_recents(&storage)
        .await
        .unwrap_or_default();
    let all_favorites = state
        .library
        .get_all_favorited_systems(&storage)
        .await
        .unwrap_or_default();

    // Build Vec of all favorite keys, then derive HashSet for O(1) exclusion checks.
    let fav_keys_vec: Vec<(String, String)> = all_favorites
        .iter()
        .flat_map(|(system, filenames)| filenames.iter().map(move |f| (system.clone(), f.clone())))
        .collect();
    let fav_keys: std::collections::HashSet<(String, String)> =
        fav_keys_vec.iter().cloned().collect();

    // Pick a seed game for "Because You Love..." section.
    // Prefer a favorite (user explicitly likes it, better recommendations).
    // Fall back to a recent game if no favorites.
    let seed_game: Option<(String, String)> = {
        use rand::seq::IndexedRandom;
        let mut rng = rand::rng();
        if !fav_keys_vec.is_empty() {
            fav_keys_vec.choose(&mut rng).cloned()
        } else if !recents.is_empty() {
            recents
                .choose(&mut rng)
                .map(|r| (r.game.system.clone(), r.game.rom_filename.clone()))
        } else {
            None
        }
    };

    // DB closure: run all queries under one connection.
    let db_result = state
        .library_reader
        .read(move |conn| {
            #[allow(clippy::type_complexity)]
            let mut sections: Vec<(
                String,
                Vec<String>,
                Vec<GameEntry>,
                Option<String>,
            )> = Vec::new();

            // Batch lookup: all favorites + seed game (if from recents) in one query.
            let mut all_keys = fav_keys_vec;
            if let Some(ref seed) = seed_game
                && !fav_keys.contains(seed)
            {
                all_keys.push(seed.clone());
            }
            let all_entries = LibraryDb::lookup_game_entries(conn, &all_keys).unwrap_or_default();

            // --- "Because You Love [Game]" ---
            if let Some(ref seed) = seed_game
                && let Some(seed_entry) = all_entries.get(seed)
            {
                let genre = if seed_entry.genre_group.is_empty() {
                    None
                } else {
                    Some(seed_entry.genre_group.as_str())
                };
                let developer = if seed_entry.developer.is_empty() {
                    None
                } else {
                    Some(seed_entry.developer.as_str())
                };

                // Find similar games by genre (cross-system) excluding favorites and seed.
                let mut similar = Vec::new();
                if let Some(genre) = genre {
                    let by_genre = LibraryDb::top_rated_filtered(
                        conn,
                        None,
                        Some(genre),
                        None,
                        30,
                        &region_str,
                        &region_secondary_str,
                    )
                    .unwrap_or_default();
                    for g in by_genre {
                        if !fav_keys.contains(&(g.system.clone(), g.rom_filename.clone()))
                            && g.rom_filename != seed.1
                        {
                            similar.push(g);
                        }
                    }
                }
                // Fill with developer matches if not enough genre matches.
                if similar.len() < 6
                    && let Some(dev) = developer
                {
                    let by_dev = LibraryDb::top_rated_filtered(
                        conn,
                        None,
                        None,
                        Some(dev),
                        20,
                        &region_str,
                        &region_secondary_str,
                    )
                    .unwrap_or_default();
                    let have: std::collections::HashSet<String> =
                        similar.iter().map(|g| g.rom_filename.clone()).collect();
                    for g in by_dev {
                        if similar.len() >= 12 {
                            break;
                        }
                        if !fav_keys.contains(&(g.system.clone(), g.rom_filename.clone()))
                            && g.rom_filename != seed.1
                            && !have.contains(&g.rom_filename)
                        {
                            similar.push(g);
                        }
                    }
                }

                if similar.len() >= 3 {
                    let raw_name = seed_entry
                        .display_name
                        .as_deref()
                        .unwrap_or(&seed_entry.rom_filename);
                    let display = strip_tags(raw_name);
                    sections.push((
                        "SpotlightBecauseYouLove".to_string(),
                        vec![display.to_string()],
                        similar,
                        None,
                    ));
                }
            }

            // --- "More from [Series]" ---
            if !all_entries.is_empty() {
                let mut series_map: std::collections::HashMap<String, String> =
                    std::collections::HashMap::new();
                for entry in all_entries.values() {
                    if !entry.series_key.is_empty() && !series_map.contains_key(&entry.series_key) {
                        let display =
                            LibraryDb::lookup_series_name(conn, &entry.system, &entry.base_title)
                                .unwrap_or_else(|| title_case(&entry.series_key));
                        series_map.insert(entry.series_key.clone(), display);
                    }
                }

                // Pick a random series with non-favorited siblings.
                let mut series_keys: Vec<(String, String)> = series_map.into_iter().collect();
                if !series_keys.is_empty() {
                    use rand::seq::SliceRandom;
                    series_keys.shuffle(&mut rand::rng());

                    for (skey, stitle) in &series_keys {
                        let siblings = LibraryDb::series_siblings(
                            conn,
                            skey,
                            "", // empty base_title so all series members are returned
                            &region_str,
                            &region_secondary_str,
                            30,
                        )
                        .unwrap_or_default();

                        let non_fav: Vec<_> = siblings
                            .into_iter()
                            .filter(|g| {
                                !fav_keys.contains(&(g.system.clone(), g.rom_filename.clone()))
                            })
                            .collect();

                        if non_fav.len() >= 2 {
                            sections.push((
                                "SpotlightMoreFrom".to_string(),
                                vec![stitle.clone()],
                                non_fav,
                                None,
                            ));
                            break;
                        }
                    }
                }
            }

            let mut used = fav_keys;
            for (_, _, games, _) in &mut sections {
                games.retain(|game| {
                    !used.contains(&(game.system.clone(), game.rom_filename.clone()))
                });
                games.truncate(6);
                used.extend(
                    games
                        .iter()
                        .map(|g| (g.system.clone(), g.rom_filename.clone())),
                );
            }

            let mut add_row = |key: &str, label: String, href: String, games: Vec<GameEntry>| {
                let picks: Vec<_> = games
                    .into_iter()
                    .filter(|g| !used.contains(&(g.system.clone(), g.rom_filename.clone())))
                    .take(6)
                    .collect();
                if picks.len() < 2 {
                    return false;
                }
                used.extend(
                    picks
                        .iter()
                        .map(|g| (g.system.clone(), g.rom_filename.clone())),
                );
                sections.push((key.to_owned(), vec![label], picks, Some(href)));
                true
            };
            let developers =
                frequent_values(all_entries.values().map(|entry| entry.developer.as_str()));
            for developer in developers {
                let games = LibraryDb::games_by_developer(
                    conn,
                    developer,
                    30,
                    &region_str,
                    &region_secondary_str,
                )
                .unwrap_or_default();
                let href = format!("/search?developer={}", urlencoding::encode(developer));
                if add_row("SpotlightGamesBy", developer.to_owned(), href, games) {
                    break;
                }
            }
            let boards = frequent_values(
                all_entries
                    .values()
                    .filter_map(|entry| entry.board.map(ArcadeBoard::as_tag)),
            );
            for tag in boards {
                let Some(board) = ArcadeBoard::from_tag(tag) else {
                    continue;
                };
                let games =
                    LibraryDb::games_by_board(conn, tag, 30, &region_str, &region_secondary_str)
                        .unwrap_or_default();
                if add_row(
                    "SpotlightBoard",
                    board.display_label(),
                    format!("/search?board={tag}"),
                    games,
                ) {
                    break;
                }
            }
            sections
        })
        .await;
    #[cfg(feature = "ssr")]
    tracing::debug!(
        elapsed_ms = fn_start.elapsed().as_millis(),
        "get_favorites_recommendations db_read complete"
    );

    let raw_sections = db_result.unwrap_or_default();

    // Convert GameEntry to RecommendedGame.
    // Box art comes from the DB `box_art_url` field (set by enrichment pipeline).
    let mut result_sections = Vec::new();
    for (title_key, title_args, games, see_all_href) in raw_sections {
        let picks: Vec<RecommendedGame> = games.iter().take(6).map(super::to_recommended).collect();
        if picks.is_empty() {
            continue;
        }
        result_sections.push(GameSection {
            title_key,
            title_args,
            games: picks,
            see_all_href,
        });
    }

    state
        .response_cache
        .favorites_recommendations
        .set(result_sections.clone());

    #[cfg(feature = "ssr")]
    tracing::info!(
        elapsed_ms = fn_start.elapsed().as_millis(),
        "get_favorites_recommendations complete"
    );
    Ok(result_sections)
}

/// Title-case a string: capitalize the first letter of each word.
#[cfg(feature = "ssr")]
fn title_case(s: &str) -> String {
    s.split_whitespace()
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                None => String::new(),
                Some(c) => {
                    let upper: String = c.to_uppercase().collect();
                    upper + chars.as_str()
                }
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(all(test, feature = "ssr"))]
mod tests {
    use super::frequent_values;
    #[test]
    fn recommendation_sources_rank_favourites_and_bound_lookups() {
        let sources = ["SNK", " ", "Capcom", "Taito", "SNK", "Sega", "Taito", "SNK"];
        assert_eq!(
            frequent_values(sources.into_iter()),
            ["SNK", "Taito", "Capcom"]
        );
    }
}
