use replay_control_core::collection::Collection;
use replay_control_core::replay_api::PlaytimeResponse;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Excerpt {
    pub text: String,
    pub url: String,
    pub revision: String,
}

#[derive(Deserialize)]
struct Article {
    en: Excerpt,
    es: Option<Excerpt>,
    ja: Option<Excerpt>,
}

static ARTICLES: LazyLock<HashMap<String, Article>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../data/wikipedia/summaries.json"))
        .expect("invalid Wikipedia snapshot")
});

pub fn excerpt(collection: &Collection, lang: &str) -> Option<Excerpt> {
    let key = match collection {
        Collection::System(id) => format!("system:{id}"),
        Collection::Developer(name) => format!("developer:{}", name.trim().to_lowercase()),
        Collection::Board(board) => format!("board:{}", board.as_tag()),
    };
    let article = ARTICLES.get(&key)?;
    let translation = match lang {
        "es" => article.es.as_ref(),
        "ja" => article.ja.as_ref(),
        _ => None,
    };
    Some(translation.unwrap_or(&article.en).clone())
}

pub fn seconds(
    collection: &Collection,
    games: &HashSet<(String, String)>,
    stats: PlaytimeResponse,
) -> Option<u64> {
    if !stats.tracking_enabled {
        return None;
    }
    if let Collection::System(id) = collection {
        return stats
            .systems
            .into_iter()
            .find(|s| s.system == *id)
            .map(|s| s.seconds);
    }
    if stats.games.is_empty() {
        return None;
    }
    let mut total = None;
    for game in stats.games {
        if games.contains(&(game.system, game.game)) {
            *total.get_or_insert(0) += game.seconds;
        }
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;
    use replay_control_core::replay_api::PlaytimeGame;
    #[test]
    fn offline_lookup_is_exact_and_localized() {
        let topic = Collection::Developer("CAPCOM".into());
        for lang in ["en", "es", "ja"] {
            let page = excerpt(&topic, lang).unwrap();
            assert!(
                page.url
                    .starts_with(&format!("https://{lang}.wikipedia.org/wiki/"))
            );
            assert!(!page.text.is_empty());
        }
        assert!(excerpt(&Collection::Developer("Capcom clone".into()), "en").is_none());
    }
    #[test]
    fn time_uses_matching_game_and_system_and_keeps_missing_unknown() {
        let topic = Collection::Developer("Capcom".into());
        let games = HashSet::from([("arcade_fbneo".to_owned(), "game.zip".to_owned())]);
        let mut stats = PlaytimeResponse {
            tracking_enabled: true,
            ..Default::default()
        };
        assert_eq!(seconds(&topic, &games, stats.clone()), None);
        for system in ["arcade_mame", "arcade_fbneo"] {
            stats.games.push(PlaytimeGame {
                system: system.into(),
                game: "game.zip".into(),
                seconds: 42,
            });
        }
        assert_eq!(seconds(&topic, &games, stats), Some(42));
    }
}
