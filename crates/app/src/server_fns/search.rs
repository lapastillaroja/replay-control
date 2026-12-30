#![cfg_attr(
    target_arch = "wasm32",
    expect(
        clippy::too_many_arguments,
        reason = "Leptos generates flat client stubs for filters"
    )
)]

use super::*;
#[cfg(feature = "ssr")]
use replay_control_core::{
    arcade_board::ArcadeBoard, search_scoring::SearchText, title_utils::filename_stem,
};
#[cfg(feature = "ssr")]
use replay_control_core_server::{
    library::search_recognizer,
    library_db::{LibraryDb, SearchFilter},
};

/// Developer search result: a matched developer with their games.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeveloperSearchResult {
    pub developer_name: String,
    pub total_count: usize,
    pub games: Vec<RomListEntry>,
    pub other_developers: Vec<DeveloperMatch>,
}

/// An additional developer that matched the search query.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeveloperMatch {
    pub name: String,
    pub game_count: usize,
}

/// A group of search results for a single system.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemSearchGroup {
    pub system: String,
    pub system_display: String,
    pub total_matches: usize,
    pub top_results: Vec<RomListEntry>,
}

/// A structured filter the search recognizer extracted from the user's free-text
/// query (e.g. typing "CPS-2" auto-routes to a board filter). Surfaces to the UI
/// for the per-system pill on `RomPage`.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RecognizedFilter {
    /// `ArcadeBoard::display_label()` of the matched board, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub board: Option<String>,
    /// The query text after the recognizer consumed its tokens. Powers the
    /// pill's "remove filter" button: clicking ✕ navigates the page to the
    /// same route with `q = remaining_query`, dropping the structured term.
    #[serde(default)]
    pub remaining_query: String,
}

impl RecognizedFilter {
    pub fn is_empty(&self) -> bool {
        self.board.is_none()
    }
}

/// A board match surfaced on `/search` — name + library game count. Drives
/// both the top "Games on …" preview block and the "Other arcade boards
/// matching" list below it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoardMatch {
    /// `ArcadeBoard::as_tag()` — stable URL/storage slug.
    pub tag: String,
    /// `ArcadeBoard::display_label()` — what the user reads on the card.
    pub display_name: String,
    /// Distinct base-title count on this board in the user's library
    /// (clones / translations / hacks / specials excluded, matching the
    /// developer-count semantics on the same page).
    pub game_count: usize,
}

/// Top board search result on `/search`. Mirrors `DeveloperSearchResult`:
/// the top match includes a preview, followed by other matching boards.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoardSearchResult {
    pub board_tag: String,
    pub board_display_name: String,
    pub total_count: usize,
    pub games: Vec<RomListEntry>,
    pub other_boards: Vec<BoardMatch>,
}

/// Broad searches return system previews. Scoped searches return a ranked page.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct GlobalSearchResults {
    pub games: Vec<RomListEntry>,
    pub groups: Vec<SystemSearchGroup>,
    pub recognized: RecognizedFilter,
    pub total_results: usize,
    pub total_systems: usize,
}

/// Look up a ROM's normalized genre in the bundled catalog (arcade or
/// console). Catalog-only on purpose: the library row's own `genre` column
/// (written by enrichment) is the caller's first choice — this is the
/// fallback for rows enrichment hasn't filled yet, so it takes no state and
/// touches no pools beyond the catalog.
#[cfg(feature = "ssr")]
pub(crate) async fn catalog_genre(system: &str, rom_filename: &str) -> String {
    use replay_control_core::systems;
    use replay_control_core_server::arcade_db;
    use replay_control_core_server::game_db;

    let is_arcade = systems::is_arcade_system(system);

    let stem = filename_stem(rom_filename);
    if is_arcade {
        arcade_db::lookup_arcade_game(system, stem)
            .await
            .map(|info| info.normalized_genre.to_string())
            .unwrap_or_default()
    } else {
        let entry = game_db::lookup_game(system, stem).await;
        let game = match entry {
            Some(e) => Some(e.game),
            None => {
                let normalized = game_db::normalize_filename(stem);
                game_db::lookup_by_normalized_title(system, &normalized).await
            }
        };
        game.map(|g| g.normalized_genre.to_string())
            .unwrap_or_default()
    }
}

// clippy::too_many_arguments — Leptos server functions require flat parameter lists
// for serialization; wrapping in a struct is not supported by the #[server] macro.
#[allow(clippy::too_many_arguments)]
#[server(prefix = "/sfn")]
pub async fn global_search(
    query: String,
    hide_hacks: bool,
    hide_translations: bool,
    hide_betas: bool,
    hide_clones: bool,
    #[server(default)] multiplayer_only: bool,
    #[server(default)] coop_only: bool,
    #[server(default)] has_achievements: bool,
    #[server(default)] min_rating: Option<f32>,
    genre: String,
    per_system_limit: usize,
    #[server(default)] min_year: Option<u16>,
    #[server(default)] max_year: Option<u16>,
    #[server(default)] systems: String,
    #[server(default)] developer: String,
    #[server(default)] board: String,
    #[server(default)] offset: usize,
    #[server(default)] only_mature: bool,
    #[server(default)] recognize_board: bool,
) -> Result<GlobalSearchResults, ServerFnError> {
    use replay_control_core::systems::{self as sys_db};
    use replay_control_core_server::library_db::{GameEntry, LibraryDb};

    if SearchText::classify(&query) == SearchText::TooShort {
        return Ok(GlobalSearchResults::default());
    }
    let state = super::app_state()?;
    let region_pref = state.region_preference();
    let region_secondary = state.region_preference_secondary();

    let mut q = query.trim().to_lowercase();

    let mut board = if board.is_empty() {
        None
    } else if let Some(value) = ArcadeBoard::from_tag(&board) {
        Some(value)
    } else {
        return Ok(GlobalSearchResults::default());
    };
    let mut recognized = RecognizedFilter::default();
    if recognize_board && board.is_none() && !systems.is_empty() {
        let parsed = search_recognizer::recognize(&query);
        if let Some(value) = parsed.filters.board {
            board = Some(value);
            q = parsed.remaining_text.to_lowercase();
            recognized = RecognizedFilter {
                board: Some(value.display_label()),
                remaining_query: parsed.remaining_text,
            };
        }
    }
    let scoped = !systems.is_empty() || !developer.is_empty() || board.is_some();
    let per_system_limit = per_system_limit.clamp(1, 20);
    if !scoped
        && q.is_empty()
        && genre.is_empty()
        && !multiplayer_only
        && !coop_only
        && !has_achievements
        && min_rating.is_none()
        && min_year.is_none()
        && max_year.is_none()
    {
        return Ok(GlobalSearchResults::default());
    }

    let (candidates, total_results) = state
        .library_reader
        .read(move |conn| {
            let systems = systems.split_terminator(',').collect::<Vec<_>>();
            let filter = SearchFilter {
                hide_hacks,
                hide_translations,
                hide_betas,
                hide_clones,
                genre: &genre,
                multiplayer_only,
                coop_only,
                min_rating: min_rating.map(f64::from),
                min_year,
                max_year,
                systems: &systems,
                developer: (!developer.is_empty()).then_some(developer.as_str()),
                board,
                has_achievements,
                only_mature,
            };
            LibraryDb::search_game_library_ranked(
                conn,
                None,
                &q,
                &filter,
                if scoped { offset } else { 0 },
                if scoped { PAGE_SIZE } else { usize::MAX },
                region_pref,
                region_secondary,
            )
            .unwrap_or_default()
        })
        .await
        .unwrap_or_default();

    if scoped {
        return Ok(GlobalSearchResults {
            recognized,
            games: super::enrich_game_entries(&state, candidates).await,
            total_results,
            ..Default::default()
        });
    }

    // Group ranked results by system while preserving ranked order within each group.
    let mut system_groups: std::collections::HashMap<String, Vec<_>> =
        std::collections::HashMap::new();
    for entry in candidates {
        system_groups
            .entry(entry.system.clone())
            .or_default()
            .push(entry);
    }

    // Collect top entries per system and their metadata for batch enrichment.
    let mut system_meta: Vec<(String, String, usize)> = Vec::new(); // (system, system_display, match_count)
    let mut all_top_entries: Vec<GameEntry> = Vec::new();

    for (system, system_entries) in system_groups {
        let match_count = system_entries.len();

        let system_display = sys_db::system_display_name(&system);

        // Take top N entries for this system.
        system_meta.push((system, system_display, match_count));
        all_top_entries.extend(system_entries.into_iter().take(per_system_limit));
    }

    // Batch-enrich all top entries at once (shared box art + favorites resolution).
    let enriched = super::enrich_game_entries(&state, all_top_entries).await;

    // Re-group enriched entries by system.
    let mut enriched_by_system: std::collections::HashMap<String, Vec<RomListEntry>> =
        std::collections::HashMap::new();
    for entry in enriched {
        enriched_by_system
            .entry(entry.system.clone())
            .or_default()
            .push(entry);
    }

    // Build SystemSearchGroup results.
    let mut groups: Vec<SystemSearchGroup> = system_meta
        .into_iter()
        .map(|(system, system_display, match_count)| {
            let top_results = enriched_by_system.remove(&system).unwrap_or_default();
            SystemSearchGroup {
                system,
                system_display,
                total_matches: match_count,
                top_results,
            }
        })
        .collect();

    // Sort systems by match count descending.
    groups.sort_by_key(|g| std::cmp::Reverse(g.total_matches));
    let total_systems = groups.len();

    Ok(GlobalSearchResults {
        groups,
        total_results,
        total_systems,
        games: Vec::new(),
        recognized,
    })
}

#[server(prefix = "/sfn")]
pub async fn get_all_genres() -> Result<Vec<String>, ServerFnError> {
    let state = super::app_state()?;

    // Use a single SQL query on game_library instead of iterating all ROMs.
    let genres = state
        .library_reader
        .read(move |conn| LibraryDb::all_genre_groups(conn).unwrap_or_default())
        .await
        .unwrap_or_default();

    Ok(genres)
}

/// Get genres available for a specific system.
#[server(prefix = "/sfn")]
pub async fn get_system_genres(
    system: String,
    #[server(default)] only_mature: bool,
) -> Result<Vec<String>, ServerFnError> {
    let state = super::app_state()?;

    // Use a single SQL query on game_library instead of iterating all ROMs.
    let genres = state
        .library_reader
        .read(move |conn| {
            LibraryDb::system_genre_groups(conn, &system, only_mature).unwrap_or_default()
        })
        .await
        .unwrap_or_default();

    Ok(genres)
}

/// Search for a developer matching the query. If found, returns the developer name,
/// total game count, and up to `limit` games with box art resolved.
#[server(prefix = "/sfn")]
pub async fn search_by_developer(
    query: String,
    limit: usize,
) -> Result<Option<DeveloperSearchResult>, ServerFnError> {
    if SearchText::classify(&query) != SearchText::Ready {
        return Ok(None);
    }
    let q = query.trim().to_lowercase();

    let state = super::app_state()?;
    let (region_str, region_secondary_str) = super::region_strings(&state);
    let limit = limit.clamp(1, 30);

    // Single DB access: find matching developers, then fetch games for the top match.
    let q_owned = q.clone();
    let db_result = state
        .library_reader
        .read(move |conn| {
            let matches = LibraryDb::find_developer_matches(conn, &q_owned).unwrap_or_default();
            if matches.is_empty() {
                return None;
            }

            let (top_dev, top_count) = &matches[0];
            let games = LibraryDb::games_by_developer(
                conn,
                top_dev,
                limit,
                &region_str,
                &region_secondary_str,
            )
            .unwrap_or_default();

            let other_developers: Vec<DeveloperMatch> = matches[1..]
                .iter()
                .map(|(name, count)| DeveloperMatch {
                    name: name.clone(),
                    game_count: *count,
                })
                .collect();

            Some((top_dev.clone(), *top_count, games, other_developers))
        })
        .await;

    let Some(Some((developer_name, total_count, game_entries, other_developers))) = db_result
    else {
        return Ok(None);
    };

    if game_entries.is_empty() {
        return Ok(None);
    }

    // Enrich entries: box art, favorites (shared enrichment function).
    let games = super::enrich_game_entries(&state, game_entries).await;

    Ok(Some(DeveloperSearchResult {
        developer_name,
        total_count,
        games,
        other_developers,
    }))
}

/// Find arcade boards matching the query and surface the top one with a
/// 3-game preview + an "Other arcade boards matching" list. Mirrors
/// `search_by_developer`.
///
/// The recognizer is broader than for implicit filtering: any board whose
/// display-name / tag / synonym contains the query string scores in. Only
/// boards with at least one game in the user's library are returned.
#[server(prefix = "/sfn")]
pub async fn search_by_board(
    query: String,
    limit: usize,
) -> Result<Option<BoardSearchResult>, ServerFnError> {
    use replay_control_core_server::library::search_recognizer::find_board_matches;

    let q = query.trim();
    if SearchText::classify(q) != SearchText::Ready {
        return Ok(None);
    }

    let state = super::app_state()?;
    let (region_str, region_secondary_str) = super::region_strings(&state);
    let limit = limit.clamp(1, 30);

    // Rank-only step. No DB hit yet.
    let ranked_boards = find_board_matches(q);
    if ranked_boards.is_empty() {
        return Ok(None);
    }

    // Single DB acquire: count every candidate board in one grouped query,
    // keep those with hits (preserving the recognizer's ranking order), then
    // fetch the top-N games for the winner.
    let db_result = state
        .library_reader
        .read(move |conn| {
            let tags: Vec<&str> = ranked_boards.iter().map(|b| b.as_tag()).collect();
            let counts = LibraryDb::board_game_counts(conn, &tags).unwrap_or_default();
            let mut with_counts: Vec<(ArcadeBoard, usize)> = ranked_boards
                .into_iter()
                .filter_map(|board| {
                    counts
                        .get(board.as_tag())
                        .copied()
                        .filter(|&c| c > 0)
                        .map(|c| (board, c))
                })
                .collect();
            if with_counts.is_empty() {
                return None;
            }
            let (top_board, top_count) = with_counts.remove(0);
            let games = LibraryDb::games_by_board(
                conn,
                top_board.as_tag(),
                limit,
                &region_str,
                &region_secondary_str,
            )
            .unwrap_or_default();
            let other_boards: Vec<BoardMatch> = with_counts
                .into_iter()
                .map(|(b, c)| BoardMatch {
                    tag: b.as_tag().to_string(),
                    display_name: b.display_label(),
                    game_count: c,
                })
                .collect();
            Some((
                top_board.as_tag().to_string(),
                top_board.display_label(),
                top_count,
                games,
                other_boards,
            ))
        })
        .await;

    let Some(Some((board_tag, board_display_name, total_count, game_entries, other_boards))) =
        db_result
    else {
        return Ok(None);
    };

    if game_entries.is_empty() {
        return Ok(None);
    }

    let games = super::enrich_game_entries(&state, game_entries).await;

    Ok(Some(BoardSearchResult {
        board_tag,
        board_display_name,
        total_count,
        games,
        other_boards,
    }))
}

/// Pick a random game across all systems.
/// Weighted by system game count so larger collections get proportionally more picks.
/// Returns (system_folder_name, rom_filename).
#[server(prefix = "/sfn")]
pub async fn random_game() -> Result<(String, String), ServerFnError> {
    let state = super::app_state()?;
    let random = state
        .library_reader
        .read(LibraryDb::random_library_rom)
        .await
        .transpose()
        .map_err(|e| ServerFnError::new(e.to_string()))?
        .flatten();

    match random {
        Some((system, filename)) => Ok((system, filename)),
        None => Err(ServerFnError::new("No games available")),
    }
}

/// Pick a random game from one system.
#[server(prefix = "/sfn")]
pub async fn random_game_for_system(system: String) -> Result<(String, String), ServerFnError> {
    let state = super::app_state()?;
    let random = state
        .library_reader
        .read(move |conn| LibraryDb::random_library_rom_for_system(conn, &system))
        .await
        .transpose()
        .map_err(|e| ServerFnError::new(e.to_string()))?
        .flatten();

    match random {
        Some((system, filename)) => Ok((system, filename)),
        None => Err(ServerFnError::new("No games available for this system")),
    }
}
