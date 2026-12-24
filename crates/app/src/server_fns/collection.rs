use leptos::prelude::*;
use replay_control_core::collection::Collection;
use serde::{Deserialize, Serialize};

#[cfg(feature = "ssr")]
use {
    replay_control_core::arcade_board::ArcadeBoard,
    replay_control_core_server::{
        collection::{excerpt, seconds},
        library_db::LibraryDb,
    },
    std::cmp::Reverse,
    std::collections::{HashMap, HashSet},
};

#[derive(Clone, Serialize, Deserialize)]
pub struct CollectionSummary {
    pub games: usize,
    pub favorites: usize,
    pub playtime: Option<u64>,
    pub related: Vec<Collection>,
    pub article: Option<OfflineArticle>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct OfflineArticle {
    pub text: String,
    pub url: String,
}

#[server(prefix = "/sfn")]
pub async fn get_collection(
    system: String,
    developer: String,
    board: String,
    language: String,
) -> Result<CollectionSummary, ServerFnError> {
    let systems: Vec<_> = (!system.is_empty()).then_some(system).into_iter().collect();
    let topic = Collection::single(&systems, &developer, &board)
        .ok_or_else(|| ServerFnError::new("Expected a single collection"))?;
    let state = super::app_state()?;
    let storage = state.storage();
    let key = topic.clone();
    let members = state
        .library_reader
        .try_read(move |conn| LibraryDb::collection_members(conn, &key))
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))?
        .map_err(|e| ServerFnError::new(e.to_string()))?;
    let favorites = state
        .library
        .get_all_favorited_systems(&storage)
        .await
        .unwrap_or_default();
    let mut games = HashSet::with_capacity(members.len());
    let mut counts = HashMap::new();
    for member in members {
        if !matches!(topic, Collection::System(_)) {
            *counts
                .entry(Collection::System(member.system.clone()))
                .or_insert(0usize) += 1;
        }
        if !matches!(topic, Collection::Developer(_)) && !member.developer.trim().is_empty() {
            *counts
                .entry(Collection::Developer(member.developer))
                .or_default() += 1;
        }
        if !matches!(topic, Collection::Board(_))
            && let Some(board) = ArcadeBoard::from_tag(&member.board)
        {
            *counts.entry(Collection::Board(board)).or_default() += 1;
        }
        games.insert((member.system, member.filename));
    }
    let favorites = favorites
        .into_iter()
        .map(|(system, files)| {
            files
                .into_iter()
                .filter(|file| games.contains(&(system.clone(), file.clone())))
                .count()
        })
        .sum();
    let mut ranked: Vec<_> = counts.into_iter().collect();
    ranked.sort_by_cached_key(|(topic, count)| (Reverse(*count), topic.label()));
    let related = ranked.into_iter().take(4).map(|(topic, _)| topic).collect();
    let article = excerpt(&topic, &language).map(|page| OfflineArticle {
        text: page.text,
        url: page.url,
    });
    let mut playtime = None;
    if let Some(api) = state.replay_api.as_ref()
        && api.status().is_active()
        && let Ok(stats) = api.client().get_playtime(None, None).await
    {
        playtime = seconds(&topic, &games, stats);
    }
    Ok(CollectionSummary {
        games: games.len(),
        favorites,
        playtime,
        related,
        article,
    })
}
