use super::RomListEntry;
use crate::components::search_params::SearchParams;
use leptos::prelude::*;
use replay_control_core::{
    playlist::{Artwork, Edit, GameKey, Playlist},
    systems::find_system,
};
use serde::{Deserialize, Serialize};
use server_fn::codec::Json;

#[cfg(feature = "ssr")]
use {
    crate::api::AppState,
    replay_control_core::{
        arcade_board::ArcadeBoard, error::Error as CoreError, systems::system_display_name,
    },
    replay_control_core_server::{
        db_pool::rusqlite,
        library_db::{GameEntry, LibraryDb, PlaylistItem, SearchFilter},
        storage::StorageKind,
        user_data::{artwork, playlists as db},
    },
    std::{
        cmp::Reverse,
        collections::{BTreeSet, HashMap, HashSet},
    },
};

#[derive(Clone, Serialize, Deserialize)]
pub struct PlaylistCard {
    pub playlist: Playlist,
    pub count: usize,
    pub covers: Vec<String>,
    pub member: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct PlaylistRow {
    pub key: GameKey,
    pub name: String,
    pub game: Option<RomListEntry>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct PlaylistPageData {
    pub card: PlaylistCard,
    pub systems: Vec<(String, usize)>,
    pub choices: Vec<CoverChoice>,
    pub genres: Vec<String>,
    pub rows: Vec<PlaylistRow>,
    pub total: usize,
    pub random: Option<GameKey>,
    pub nfs: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct CoverChoice {
    pub key: GameKey,
    pub title: String,
    pub url: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaylistFilter {
    pub search: SearchParams,
    pub editing: bool,
    pub sort: String,
    pub offset: usize,
}

#[cfg(feature = "ssr")]
fn db_error(error: impl std::fmt::Display) -> ServerFnError {
    tracing::warn!("Playlist operation failed: {error}");
    ServerFnError::new("Playlist unavailable")
}

#[cfg(feature = "ssr")]
fn definition(query: &str) -> Result<SearchParams, ServerFnError> {
    let search: SearchParams = serde_json::from_str(query).map_err(db_error)?;
    if !search.has_criteria()
        || search.scope.systems.len() > 256
        || query.len() > 8192
        || (!search.scope.board.is_empty() && ArcadeBoard::from_tag(&search.scope.board).is_none())
    {
        return Err(ServerFnError::new("Invalid search"));
    }
    Ok(search)
}

#[cfg(feature = "ssr")]
async fn matching_items(
    state: &AppState,
    mut p: SearchParams,
) -> Result<Vec<PlaylistItem>, ServerFnError> {
    use replay_control_core_server::library::search_recognizer;
    let primary = state.region_preference();
    let secondary = state.region_preference_secondary();
    if !p.scope.systems.is_empty() && p.scope.board.is_empty() {
        let parsed = search_recognizer::recognize(&p.query);
        if let Some(board) = parsed.filters.board {
            p.scope.board = board.as_tag().to_owned();
            p.query = parsed.remaining_text;
        }
    }
    if p.scope.systems.len() > 256 {
        return Err(ServerFnError::new("Invalid search"));
    }
    state
        .library_reader
        .try_read(move |conn| {
            let systems = p
                .scope
                .systems
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>();
            let filter = SearchFilter {
                systems: &systems,
                developer: (!p.scope.developer.is_empty()).then_some(&p.scope.developer),
                board: ArcadeBoard::from_tag(&p.scope.board),
                hide_hacks: p.hide_hacks,
                hide_translations: p.hide_translations,
                hide_clones: p.hide_clones,
                hide_betas: p.hide_betas,
                multiplayer_only: p.multiplayer_only,
                coop_only: p.coop_only,
                genre: &p.genre,
                min_year: p.min_year,
                max_year: p.max_year,
                min_rating: p.min_rating.map(f64::from),
                has_achievements: p.has_achievements,
                only_mature: p.only_mature,
            };
            let q = &p.query;
            if q.trim().is_empty() {
                return LibraryDb::playlist_index(conn, &filter);
            }
            let (games, _) = LibraryDb::search_game_library_ranked(
                conn,
                None,
                q,
                &filter,
                0,
                usize::MAX,
                primary,
                secondary,
            )?;
            Ok(games
                .into_iter()
                .map(|g| PlaylistItem::from_game(g, 0))
                .collect())
        })
        .await
        .map_err(db_error)?
        .map_err(db_error)
}

#[cfg(feature = "ssr")]
async fn lookup(state: &AppState, game: GameKey) -> Result<GameEntry, ServerFnError> {
    state
        .library_reader
        .try_read(move |conn| LibraryDb::lookup_game_entries(conn, &[(game.system, game.filename)]))
        .await
        .map_err(db_error)?
        .map_err(db_error)?
        .into_values()
        .next()
        .ok_or_else(|| ServerFnError::new("Game unavailable"))
}

#[cfg(feature = "ssr")]
fn system_counts(items: &[PlaylistItem]) -> Vec<(String, usize)> {
    let mut counts = HashMap::new();
    for item in items.iter().filter(|item| item.available) {
        *counts.entry(item.key.system.clone()).or_default() += 1;
    }
    let mut systems = counts.into_iter().collect::<Vec<_>>();
    systems.sort_by_cached_key(|(id, count)| {
        (
            Reverse(*count),
            system_display_name(id).to_lowercase(),
            id.clone(),
        )
    });
    systems
}

#[cfg(feature = "ssr")]
fn card(playlist: Playlist, items: &[PlaylistItem], systems: &[(String, usize)]) -> PlaylistCard {
    let covers = artwork_urls(
        &playlist.artwork,
        &playlist.id,
        systems,
        items
            .iter()
            .filter_map(|item| Some((&item.key, item.cover.as_deref()?))),
    );
    PlaylistCard {
        playlist,
        count: items.len(),
        covers,
        member: false,
    }
}

pub fn artwork_urls<'a>(
    artwork: &Artwork,
    id: &str,
    systems: &[(String, usize)],
    covers: impl Iterator<Item = (&'a GameKey, &'a str)> + Clone,
) -> Vec<String> {
    match artwork {
        Artwork::Icon(_) | Artwork::Systems => {
            let selected = systems
                .iter()
                .find(|(id, _)| matches!(artwork,Artwork::Icon(pin) if pin==id));
            let icons = selected.map(std::slice::from_ref).unwrap_or(systems);
            icons
                .iter()
                .filter(|(id, _)| find_system(id).is_some())
                .take(3)
                .map(|(id, _)| format!("/static/icons/systems/{id}.png"))
                .collect()
        }
        Artwork::Upload => vec![format!("/api/playlists/{id}/art")],
        art => {
            let pinned = art
                .pin()
                .and_then(|key| covers.clone().find(|(game, _)| *game == key));
            pinned
                .into_iter()
                .chain(covers.filter(|(game, _)| Some(*game) != art.pin()))
                .take(3)
                .map(|(_, url)| url.to_owned())
                .collect()
        }
    }
}

#[server(prefix = "/sfn")]
pub async fn get_playlist_shortcuts() -> Result<Vec<(String, String)>, ServerFnError> {
    super::app_state()?
        .user_data_reader
        .try_read(db::shortcuts)
        .await
        .map_err(db_error)?
        .map_err(db_error)
}

#[server(prefix = "/sfn", input = Json)]
pub async fn get_playlist_name(id: String) -> Result<String, ServerFnError> {
    super::app_state()?
        .user_data_reader
        .try_read(move |conn| db::get(conn, &id))
        .await
        .map_err(db_error)?
        .map(|playlist| playlist.name)
        .map_err(db_error)
}

#[server(prefix="/sfn",input=Json)]
pub async fn get_playlists(
    game: Option<GameKey>,
    home: bool,
) -> Result<Vec<PlaylistCard>, ServerFnError> {
    let state = super::app_state()?;
    let lists = state
        .user_data_reader
        .try_read(db::list)
        .await
        .map_err(db_error)?
        .map_err(db_error)?;
    if let Some(game) = game {
        let ids = state
            .user_data_reader
            .try_read(move |c| db::memberships(c, &game))
            .await
            .map_err(db_error)?
            .map_err(db_error)?;
        return Ok(lists
            .into_iter()
            .filter(|p| p.search.is_none())
            .map(|playlist| PlaylistCard {
                member: ids.contains(&playlist.id),
                playlist,
                covers: Vec::new(),
                count: 0,
            })
            .collect());
    }
    let mut result = Vec::new();
    for playlist in lists.into_iter().filter(|p| !home || p.visible) {
        let entries = items(&state, &playlist).await?;
        result.push(card(playlist, &entries, &system_counts(&entries)));
    }
    Ok(result)
}

#[server(prefix="/sfn",input=Json)]
pub async fn change_playlist(
    library_key: String,
    id: String,
    edit: Edit,
) -> Result<Option<String>, ServerFnError> {
    let state = super::app_state()?;
    let storage = super::library_for_mutation(&state, "edit playlists", &library_key).await?;
    let generation = state.storage_generation();
    if storage.library_key() != state.library_key() {
        return Err(ServerFnError::new("Library changed"));
    }
    let insider = state.insiders.status().is_insider();
    let mut game = None;
    match &edit {
        Edit::Create {
            search: Some(query),
            ..
        }
        | Edit::Search { query, .. } => {
            if !definition(query)?.searchable() {
                return Err(ServerFnError::new("Invalid search"));
            }
        }
        Edit::Create {
            game: Some(key), ..
        }
        | Edit::Add(key) => game = Some(lookup(&state, key.clone()).await?),
        Edit::Artwork(art) if art.pin().is_some() || matches!(art, Artwork::Icon(_)) => {
            if !insider {
                return Err(ServerFnError::new("Insider access required"));
            }
            let target = id.clone();
            let playlist = state
                .user_data_reader
                .try_read(move |conn| db::get(conn, &target))
                .await
                .map_err(db_error)?
                .map_err(db_error)?;
            let valid = items(&state, &playlist)
                .await?
                .iter()
                .any(|item| match art {
                    Artwork::Icon(id) => {
                        item.available && item.key.system == *id && find_system(id).is_some()
                    }
                    _ => item.cover.is_some() && Some(&item.key) == art.pin(),
                });
            if !valid {
                return Err(ServerFnError::new("Invalid artwork"));
            }
        }
        Edit::Artwork(Artwork::Upload) => return Err(ServerFnError::new("Use upload")),
        _ => {}
    }
    let current = state.clone();
    let remove = matches!(edit, Edit::Delete);
    let result = state
        .user_data_writer
        .transaction(move |tx| {
            if current.ensure_storage_generation(generation).is_err() {
                return Err(rusqlite::Error::InvalidQuery);
            }
            db::change(tx, &id, edit, game.as_ref(), insider)
        })
        .await
        .map_err(db_error)?;
    if remove
        && let Some(id) = &result
        && let Ok(path) = artwork::location(&storage.rc_dir(), id)
    {
        let _ = tokio::fs::remove_file(path).await;
    }
    Ok(result)
}

#[server(prefix="/sfn",input=Json)]
pub async fn random_search_match(params: SearchParams) -> Result<(String, String), ServerFnError> {
    use rand::seq::IteratorRandom;
    let state = super::app_state()?;
    if !params.searchable() {
        return Err(ServerFnError::new("Invalid search"));
    }
    let item = matching_items(&state, params)
        .await?
        .into_iter()
        .choose(&mut rand::rng())
        .ok_or_else(|| ServerFnError::new("No matches"))?;
    Ok((item.key.system, item.key.filename))
}

#[cfg(feature = "ssr")]
async fn items(state: &AppState, playlist: &Playlist) -> Result<Vec<PlaylistItem>, ServerFnError> {
    if let Some(query) = &playlist.search {
        return matching_items(state, definition(query)?).await;
    }
    let id = playlist.id.clone();
    let members = state
        .user_data_reader
        .try_read(move |conn| db::members(conn, &id, -1))
        .await
        .map_err(db_error)?
        .map_err(db_error)?;
    state
        .library_reader
        .try_read(move |conn| {
            let mut result = Vec::with_capacity(members.len());
            for chunk in members.chunks(500) {
                let keys = chunk
                    .iter()
                    .map(|m| (m.game.system.clone(), m.game.filename.clone()))
                    .collect::<Vec<_>>();
                let mut found = LibraryDb::lookup_game_entries(conn, &keys)?;
                for (member, key) in chunk.iter().zip(keys) {
                    let entry = found.remove(&key).filter(|g| member.matches(g));
                    result.push(match entry {
                        Some(game) => PlaylistItem::from_game(game, member.added),
                        None => PlaylistItem {
                            key: member.game.clone(),
                            name: member.title.clone(),
                            added: member.added,
                            genre: String::new(),
                            year: None,
                            available: false,
                            cover: None,
                        },
                    });
                }
            }
            Ok::<_, CoreError>(result)
        })
        .await
        .map_err(db_error)?
        .map_err(db_error)
}

#[server(prefix="/sfn",input=Json)]
pub async fn get_playlist(
    id: String,
    filter: PlaylistFilter,
) -> Result<PlaylistPageData, ServerFnError> {
    use rand::seq::IteratorRandom;
    let state = super::app_state()?;
    let playlist = state
        .user_data_reader
        .try_read(move |conn| db::get(conn, &id))
        .await
        .map_err(db_error)?
        .map_err(db_error)?;
    let mut items = items(&state, &playlist).await?;
    let systems = system_counts(&items);
    let choices = if filter.editing && filter.offset == 0 && state.insiders.status().is_insider() {
        items
            .iter()
            .filter_map(|item| {
                Some(CoverChoice {
                    url: item.cover.clone()?,
                    key: item.key.clone(),
                    title: item.name.clone(),
                })
            })
            .collect()
    } else {
        Vec::new()
    };
    let card = card(playlist, &items, &systems);
    let genres = items
        .iter()
        .map(|i| i.genre.clone())
        .filter(|s| !s.is_empty())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if filter.search != SearchParams::default() {
        let matched = matching_items(&state, filter.search)
            .await?
            .into_iter()
            .map(|item| item.key)
            .collect::<HashSet<_>>();
        items.retain(|item| item.available && matched.contains(&item.key));
    }
    match filter.sort.as_str() {
        "name" => items.sort_by_cached_key(|i| i.name.to_lowercase()),
        "system" => items.sort_by(|a, b| a.key.system.cmp(&b.key.system)),
        "year" => items.sort_by_key(|i| i.year.unwrap_or(u16::MAX)),
        "added" => items.sort_by_key(|item| Reverse(item.added)),
        _ => {}
    }
    let random = items
        .iter()
        .filter(|i| i.available)
        .choose(&mut rand::rng())
        .map(|i| i.key.clone());
    let total = items.len();
    let page = items
        .into_iter()
        .skip(filter.offset)
        .take(super::PAGE_SIZE)
        .collect::<Vec<_>>();
    let keys = page
        .iter()
        .filter(|i| i.available)
        .map(|i| (i.key.system.clone(), i.key.filename.clone()))
        .collect::<Vec<_>>();
    let entries = state
        .library_reader
        .try_read(move |conn| LibraryDb::lookup_game_entries(conn, &keys))
        .await
        .map_err(db_error)?
        .map_err(db_error)?;
    let mut games = super::enrich_game_entries(&state, entries.into_values().collect())
        .await
        .into_iter()
        .map(|g| {
            (
                GameKey {
                    system: g.system.clone(),
                    filename: g.rom_filename.clone(),
                },
                g,
            )
        })
        .collect::<std::collections::HashMap<_, _>>();
    let rows = page
        .into_iter()
        .map(|i| PlaylistRow {
            game: games.remove(&i.key),
            key: i.key,
            name: i.name,
        })
        .collect();
    Ok(PlaylistPageData {
        card,
        choices,
        systems,
        genres,
        rows,
        total,
        random,
        nfs: state.storage().kind == StorageKind::Nfs,
    })
}
